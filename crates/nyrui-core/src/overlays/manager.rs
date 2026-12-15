//! Overlay stack manager coordinating mounting, focus trapping, layout, and hit-test layers
//! (**RFC-0001 §9.2**).

use super::config::{ModalConfig, OverlayId};
use super::handle::{OverlayCommand, OverlayHandle};
use crate::events::OverlayLayer;
use crate::focus::{FocusManager, FocusTransition};
use crate::id::NodeId;
use crate::layout::{LayoutResult, Rect, Stack, compute_layout_with_dirty};
use crate::node::{ComponentDescriptor, UiNode};
use crate::runtime::arena::Arena;
use crate::runtime::reconcile::{
    flatten_ui_nodes, mount_node, reconcile_children, unmount_subtree,
};

use std::cell::Cell;

/// Maximum queued overlay commands processed in a single [`OverlayManager::reconcile`] pass
/// before guarding against cyclic re-entrant `on_mount` / `on_unmount` loops.
const MAX_RECONCILE_COMMANDS: usize = 10_000;

/// Read-only metadata describing an active mounted overlay in [`OverlayManager`]'s stack.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct OverlayEntry {
    /// Unique identifier for this overlay instance.
    pub id: OverlayId,
    /// Root [`NodeId`] of this overlay's mounted subtree in the [`Arena`].
    pub root: NodeId,
    /// Configuration controlling focus trapping, backdrop blocking, Escape dismissal,
    /// clearing, and layout positioning.
    pub config: ModalConfig,
}

impl OverlayEntry {
    /// Converts this entry into an [`OverlayLayer`] descriptor for spatial hit-testing and
    /// event target resolution.
    #[inline]
    #[must_use]
    pub const fn as_layer(&self) -> OverlayLayer {
        OverlayLayer {
            root: self.root,
            blocks_backdrop: self.config.backdrop,
        }
    }
}

/// Summary of overlay lifecycle changes applied during [`OverlayManager::reconcile`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OverlayReconcileResult {
    /// Overlay IDs newly mounted during this reconciliation pass.
    pub opened: Vec<OverlayId>,
    /// Overlay IDs updated in-place during this reconciliation pass.
    pub updated: Vec<OverlayId>,
    /// Overlay IDs unmounted and dismissed during this reconciliation pass.
    pub closed: Vec<OverlayId>,
    /// Focus transitions produced by pushing or popping trapped [`FocusContext`](crate::focus::FocusContext) layers.
    pub focus_transitions: Vec<FocusTransition>,
}

impl OverlayReconcileResult {
    /// Returns `true` if any overlay was opened, updated, or closed.
    #[inline]
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.opened.is_empty() || !self.updated.is_empty() || !self.closed.is_empty()
    }
}

/// Manages stacked modal and floating overlay subtrees independently of the main view tree
/// (**RFC-0001 §9.2**).
///
/// # Responsibilities
///
/// - **Stacking Order:** Maintains active overlays from bottommost (`index 0`) to topmost
///   (`last()`), reconciled as independent root branches in the [`Arena`].
/// - **Focus Trapping & Restoration:** Opening an overlay with `config.trap_focus == true`
///   pushes a new [`FocusContext`](crate::focus::FocusContext) onto [`FocusManager`], confining
///   `Tab` / `Shift+Tab` traversal to the overlay subtree. Closing it removes its focus context
///   and restores focus (`on_focus`) to the exact previously focused node (even under nested
///   or out-of-order closes).
/// - **Backdrop Hit-Test Blocking:** Exposes [`OverlayManager::layers`] mapping each overlay's
///   `config.backdrop` flag to [`OverlayLayer::blocks_backdrop`] so clicks cannot fall through
///   a modal backdrop to underlying views.
/// - **Layout & `Clear` Geometry:** Resolves each overlay's target [`Rect`] within the terminal
///   viewport and runs Phase 4 layout on every active overlay subtree.
#[derive(Debug, Default)]
pub struct OverlayManager {
    handle: OverlayHandle,
    entries: Vec<OverlayEntry>,
}

impl OverlayManager {
    /// Creates a new empty [`OverlayManager`] with a fresh [`OverlayHandle`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            handle: OverlayHandle::new(),
            entries: Vec::new(),
        }
    }

    /// Creates a new empty [`OverlayManager`] backed by an existing [`OverlayHandle`].
    #[inline]
    #[must_use]
    pub fn with_handle(handle: OverlayHandle) -> Self {
        Self {
            handle,
            entries: Vec::new(),
        }
    }

    /// Returns a cloned [`OverlayHandle`] connected to this manager's command queue.
    #[inline]
    #[must_use]
    pub fn handle(&self) -> OverlayHandle {
        self.handle.clone()
    }

    /// Queues a modal overlay to be opened during the next [`OverlayManager::reconcile`] pass
    /// and returns its [`OverlayId`].
    #[inline]
    pub fn open_modal(&self, config: ModalConfig, node: impl Into<UiNode>) -> OverlayId {
        self.handle.open_modal(config, node)
    }

    /// Queues a non-blocking floating overlay (`ModalConfig::floating()`) and returns its
    /// [`OverlayId`].
    #[inline]
    pub fn open_floating(&self, node: impl Into<UiNode>) -> OverlayId {
        self.handle.open_floating(node)
    }

    /// Queues an in-place root update for an existing overlay.
    #[inline]
    pub fn update(&self, id: OverlayId, node: impl Into<UiNode>) {
        self.handle.update(id, node);
    }

    /// Queues dismissal of the overlay identified by `id`.
    #[inline]
    pub fn close(&self, id: OverlayId) {
        self.handle.close(id);
    }

    /// Queues dismissal of the topmost active overlay, if any.
    #[inline]
    pub fn close_top(&self) {
        self.handle.close_top();
    }

    /// Queues dismissal of all active overlays in LIFO order.
    #[inline]
    pub fn close_all(&self) {
        self.handle.close_all();
    }

    /// Returns `true` if there are queued commands awaiting [`OverlayManager::reconcile`].
    #[inline]
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.handle.has_pending()
    }

    /// Returns the number of currently mounted active overlays.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no overlays are currently mounted.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns all currently mounted [`OverlayEntry`] items in stacking order
    /// (bottommost first, topmost last).
    #[inline]
    #[must_use]
    pub fn entries(&self) -> &[OverlayEntry] {
        &self.entries
    }

    /// Returns the topmost currently mounted [`OverlayEntry`], if any.
    #[inline]
    #[must_use]
    pub fn top(&self) -> Option<&OverlayEntry> {
        self.entries.last()
    }

    /// Returns the topmost currently mounted [`OverlayEntry`] with `config.backdrop == true`,
    /// if any.
    #[inline]
    #[must_use]
    pub fn top_blocking(&self) -> Option<&OverlayEntry> {
        self.entries.iter().rev().find(|e| e.config.backdrop)
    }

    /// Returns the topmost currently mounted [`OverlayEntry`] with `config.trap_focus == true`,
    /// if any.
    #[inline]
    #[must_use]
    pub fn top_focus_trap(&self) -> Option<&OverlayEntry> {
        self.entries.iter().rev().find(|e| e.config.trap_focus)
    }

    /// Returns the topmost overlay eligible to be dismissed by an `Escape` key press
    /// (**RFC-0001 §9.2**).
    ///
    /// Walks from topmost down to bottommost, skipping passive non-blocking, non-trapping
    /// floating overlays (`!backdrop && !trap_focus && !close_on_escape`, such as toast
    /// notifications). Stops immediately if a blocking or focus-trapping modal has
    /// `close_on_escape == false` so `Escape` cannot leak past a non-dismissible modal.
    #[must_use]
    pub fn top_escapable(&self) -> Option<&OverlayEntry> {
        for entry in self.entries.iter().rev() {
            if entry.config.close_on_escape {
                return Some(entry);
            }
            if entry.config.backdrop || entry.config.trap_focus {
                return None;
            }
        }
        None
    }

    /// Returns `true` if any active overlay currently traps keyboard focus.
    #[inline]
    #[must_use]
    pub fn has_focus_trap(&self) -> bool {
        self.entries.iter().any(|e| e.config.trap_focus)
    }

    /// Looks up an active [`OverlayEntry`] by its [`OverlayId`].
    #[inline]
    #[must_use]
    pub fn get(&self, id: OverlayId) -> Option<&OverlayEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Returns `true` if `id` corresponds to a currently mounted overlay.
    #[inline]
    #[must_use]
    pub fn is_open(&self, id: OverlayId) -> bool {
        self.get(id).is_some()
    }

    /// Returns the mounted root [`NodeId`] for `id`, if active.
    #[inline]
    #[must_use]
    pub fn root_of(&self, id: OverlayId) -> Option<NodeId> {
        self.get(id).map(|e| e.root)
    }

    /// Returns `true` if any active overlay has `config.backdrop == true`.
    #[inline]
    #[must_use]
    pub fn has_blocking_backdrop(&self) -> bool {
        self.entries.iter().any(|e| e.config.backdrop)
    }

    /// Returns [`OverlayLayer`] descriptors for all active overlays in stacking order
    /// (bottommost first, topmost last) for [`hit_test_with_overlays`](crate::events::hit_test_with_overlays)
    /// and [`EventDispatcher`](crate::events::EventDispatcher).
    #[must_use]
    pub fn layers(&self) -> Vec<OverlayLayer> {
        self.entries.iter().map(OverlayEntry::as_layer).collect()
    }

    /// Returns the mounted root [`NodeId`]s of all active overlays in stacking order
    /// (bottommost first, topmost last).
    #[must_use]
    pub fn roots(&self) -> Vec<NodeId> {
        self.entries.iter().map(|e| e.root).collect()
    }

    /// Drains all queued overlay commands in FIFO order, mounting new overlay subtrees,
    /// updating existing ones, unmounting closed ones, and updating [`FocusManager`]
    /// (**RFC-0001 §9.2**).
    ///
    /// # Panics
    ///
    /// Panics if more than `10_000` commands are recursively queued within a single reconcile
    /// pass, indicating an infinite `on_mount` / `on_unmount` overlay loop.
    pub fn reconcile(
        &mut self,
        arena: &mut Arena,
        focus: &mut FocusManager,
        dirty_cell: &Cell<bool>,
    ) -> OverlayReconcileResult {
        let mut result = OverlayReconcileResult::default();
        let mut processed = 0usize;

        while let Some(cmd) = self.handle.pop_command() {
            processed += 1;
            assert!(
                processed <= MAX_RECONCILE_COMMANDS,
                "Exceeded maximum overlay reconcile commands ({MAX_RECONCILE_COMMANDS}); possible cyclic overlay open/close loop detected"
            );

            match cmd {
                OverlayCommand::Open { id, config, node } => {
                    self.apply_open(arena, focus, id, config, node, dirty_cell, &mut result);
                }
                OverlayCommand::Update { id, node } => {
                    self.apply_update(arena, focus, id, node, dirty_cell, &mut result);
                }
                OverlayCommand::Close(id) => {
                    self.apply_close(arena, focus, id, dirty_cell, &mut result);
                }
                OverlayCommand::CloseTop => {
                    if let Some(top_id) = self.entries.last().map(|e| e.id) {
                        self.apply_close(arena, focus, top_id, dirty_cell, &mut result);
                    }
                }
                OverlayCommand::CloseAll => {
                    while let Some(top_id) = self.entries.last().map(|e| e.id) {
                        self.apply_close(arena, focus, top_id, dirty_cell, &mut result);
                    }
                }
            }
        }

        result
    }

    /// Runs Phase 4 layout for all active overlay subtrees within `viewport`, resolving each
    /// overlay's configured size/alignment bounds and caching every node's [`Rect`].
    ///
    /// For composite wrapper components opened without explicit [`ModalConfig`] bounds whose
    /// rendered child is a sized [`Container`](crate::layout::Container), tightens the wrapper
    /// chain's cached [`Rect`] to match the inner container so [`ratatui::widgets::Clear`] and
    /// mouse hit-testing respect the modal's visual box rather than covering the full viewport.
    pub fn layout_all(
        &self,
        arena: &mut Arena,
        viewport: Rect,
        dirty_cell: &Cell<bool>,
    ) -> LayoutResult {
        let mut combined = LayoutResult::default();

        for entry in &self.entries {
            let target_rect = entry.config.resolve_rect(viewport);
            let res = compute_layout_with_dirty(arena, entry.root, target_rect, dirty_cell);

            if !entry.config.has_explicit_bounds() {
                tighten_wrapper_overlay_rect(arena, entry.root);
            }

            combined.nodes_laid_out += res.nodes_laid_out;
            combined.resized_nodes.extend(res.resized_nodes);
            for id in res.invalidated_nodes {
                if !combined.invalidated_nodes.contains(&id) {
                    combined.invalidated_nodes.push(id);
                }
            }
        }

        combined
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_open(
        &mut self,
        arena: &mut Arena,
        focus: &mut FocusManager,
        id: OverlayId,
        config: ModalConfig,
        node: UiNode,
        dirty_cell: &Cell<bool>,
        result: &mut OverlayReconcileResult,
    ) {
        let descriptor = ui_node_into_root_descriptor(node);
        let root = mount_node(arena, None, 0, descriptor, dirty_cell);

        self.entries.push(OverlayEntry { id, root, config });

        if config.trap_focus {
            let push_transition = focus.push_context(arena, Some(root), dirty_cell);
            result.focus_transitions.push(push_transition);

            if config.auto_focus && !focus.focusables().is_empty() {
                let focus_transition = focus.focus_next(arena, dirty_cell);
                result.focus_transitions.push(focus_transition);
            }
        }

        dirty_cell.set(true);
        result.opened.push(id);
    }

    fn apply_update(
        &mut self,
        arena: &mut Arena,
        focus: &mut FocusManager,
        id: OverlayId,
        node: UiNode,
        dirty_cell: &Cell<bool>,
        result: &mut OverlayReconcileResult,
    ) {
        let Some(idx) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };

        let old_root = self.entries[idx].root;
        let traps_focus = self.entries[idx].config.trap_focus;
        let descriptor = ui_node_into_root_descriptor(node);

        let recon = reconcile_children(
            arena,
            None,
            0,
            &[old_root],
            vec![UiNode::Component(descriptor)],
            dirty_cell,
        );

        if let Some(&new_root) = recon.children.first() {
            if new_root != old_root {
                self.entries[idx].root = new_root;
                if traps_focus {
                    focus.replace_context_root(arena, old_root, new_root);
                }
            } else if traps_focus {
                focus.rebuild_focusables(arena);
            }
        }

        let sync_transition = focus.sync(arena, dirty_cell);
        if sync_transition.changed() {
            result.focus_transitions.push(sync_transition);
        }

        dirty_cell.set(true);
        result.updated.push(id);
    }

    fn apply_close(
        &mut self,
        arena: &mut Arena,
        focus: &mut FocusManager,
        id: OverlayId,
        dirty_cell: &Cell<bool>,
        result: &mut OverlayReconcileResult,
    ) {
        let Some(idx) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };

        let entry = self.entries.remove(idx);

        // Pop/remove the trapped focus context before unmounting so `on_blur` executes on the
        // outgoing modal node while still mounted and prior focus is restored cleanly.
        if entry.config.trap_focus {
            if let Some((_, transition)) =
                focus.remove_context_by_root(arena, entry.root, dirty_cell)
            {
                result.focus_transitions.push(transition);
            }
        }

        unmount_subtree(arena, entry.root, dirty_cell);

        // If the closed overlay did not push a trapped focus context (e.g. floating panel),
        // synchronize focus in case a node inside it held focus.
        if !entry.config.trap_focus {
            let sync_transition = focus.sync(arena, dirty_cell);
            if sync_transition.changed() {
                result.focus_transitions.push(sync_transition);
            }
        }

        dirty_cell.set(true);
        result.closed.push(id);
    }
}

/// Converts any [`UiNode`] into a single root [`ComponentDescriptor`] mountable in the [`Arena`].
fn ui_node_into_root_descriptor(node: UiNode) -> ComponentDescriptor {
    match node {
        UiNode::Component(desc) => desc,
        UiNode::Text(text) => text.into_descriptor(),
        UiNode::Layout(layout) => layout.into_descriptor(),
        UiNode::Fragment(children) => {
            let mut flattened = flatten_ui_nodes(children);
            match flattened.len() {
                0 => Stack::new().into_descriptor(),
                1 => flattened.pop().expect("flattened length checked to be 1"),
                _ => Stack::new()
                    .children(flattened.into_iter().map(UiNode::Component))
                    .into_descriptor(),
            }
        }
        UiNode::Empty => Stack::new().into_descriptor(),
    }
}

/// Walks down a single-child chain of layout-less wrapper components (e.g. a modal [`Component`]
/// whose `render()` returns a centered [`Container`](crate::layout::Container)) and tightens
/// those wrapper nodes' cached [`Rect`] to match the inner laid-out box.
fn tighten_wrapper_overlay_rect(arena: &mut Arena, root: NodeId) {
    let mut wrapper_chain = Vec::new();
    let mut curr = root;

    let resolved_rect = loop {
        let Some(node) = arena.get(curr) else {
            return;
        };
        if node.layout.is_some() || node.children.len() != 1 {
            break node.rect;
        }
        wrapper_chain.push(curr);
        curr = node.children[0];
    };

    if wrapper_chain.is_empty() {
        return;
    }

    for id in wrapper_chain {
        if let Some(node) = arena.get_mut(id) {
            node.rect = resolved_rect;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{KeyCode, KeyEvent, KeyModifiers, UiEvent};
    use crate::layout::Column;
    use crate::runtime::Runtime;

    #[test]
    fn tab_and_shift_tab_stay_inside_modal_and_esc_restores_previous_focus() {
        let mut runtime = Runtime::new();
        let main_root = runtime.mount_root(
            Column::new()
                .child(UiNode::text("Base A").focusable(true))
                .child(UiNode::text("Base B").focusable(true))
                .into_descriptor(),
        );

        let base_children = runtime
            .arena
            .get(main_root)
            .expect("main_root")
            .children
            .clone();
        let base_b = base_children[1];

        runtime.focus_node(base_b).expect("focus Base B");
        assert_eq!(runtime.active_focus(), Some(base_b));
        assert_eq!(runtime.focus.depth(), 1);

        let modal_id = runtime.open_modal(
            ModalConfig::new().trap_focus(true).close_on_escape(true),
            Column::new()
                .child(UiNode::text("Modal Second").focusable(true).tab_index(2))
                .child(UiNode::text("Modal First").focusable(true).tab_index(1))
                .child(
                    UiNode::text("Modal Disabled")
                        .focusable(true)
                        .disabled(true),
                ),
        );
        let modal_root = runtime.overlays.root_of(modal_id).expect("modal root");
        let modal_children = runtime
            .arena
            .get(modal_root)
            .expect("modal_root")
            .children
            .clone();
        let modal_second = modal_children[0];
        let modal_first = modal_children[1];

        assert!(runtime.overlays.has_focus_trap());
        assert_eq!(runtime.focus.depth(), 2);
        assert_eq!(runtime.active_focus(), None);
        assert!(!runtime.arena.get(base_b).expect("base_b").is_focused());

        let tab = UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let back_tab = UiEvent::key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        let shift_tab = UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::SHIFT));
        let esc = UiEvent::key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        // Tab cycles strictly within the modal (respecting tab_index, skipping disabled).
        assert!(runtime.handle_event(main_root, &tab).is_stopped());
        assert_eq!(runtime.active_focus(), Some(modal_first));

        assert!(runtime.handle_event(main_root, &tab).is_stopped());
        assert_eq!(runtime.active_focus(), Some(modal_second));

        // Wrapping around stays inside the modal and never reaches Base A / Base B.
        assert!(runtime.handle_event(main_root, &tab).is_stopped());
        assert_eq!(runtime.active_focus(), Some(modal_first));

        // Shift+Tab (both BackTab and Tab+SHIFT) cycles backward strictly within the modal.
        assert!(runtime.handle_event(main_root, &back_tab).is_stopped());
        assert_eq!(runtime.active_focus(), Some(modal_second));

        assert!(runtime.handle_event(main_root, &shift_tab).is_stopped());
        assert_eq!(runtime.active_focus(), Some(modal_first));

        // Esc closes the modal, pops FocusContext, and restores exact previous NodeId (base_b).
        assert!(runtime.handle_event(main_root, &esc).is_stopped());
        assert!(runtime.overlays.is_empty());
        assert!(!runtime.overlays.has_focus_trap());
        assert_eq!(runtime.focus.depth(), 1);
        assert_eq!(runtime.active_focus(), Some(base_b));
        assert!(runtime.arena.get(base_b).expect("base_b").is_focused());
    }

    #[test]
    fn standalone_overlay_manager_and_focus_manager_trap_and_restore() {
        let mut arena = Arena::new();
        let dirty = Cell::new(false);

        let base_root = mount_node(
            &mut arena,
            None,
            0,
            Column::new()
                .child(UiNode::text("Base 1").focusable(true))
                .child(UiNode::text("Base 2").focusable(true))
                .into_descriptor(),
            &dirty,
        );
        let base_1 = arena.get(base_root).expect("base_root").children[0];

        let mut focus = FocusManager::with_root(base_root);
        focus.rebuild_focusables(&arena);
        focus
            .focus(&mut arena, base_1, &dirty)
            .expect("focus base_1");
        assert_eq!(focus.active_focus(), Some(base_1));

        let mut overlays = OverlayManager::new();
        let modal_id = overlays.open_modal(
            ModalConfig::new().trap_focus(true),
            Column::new()
                .child(UiNode::text("Ok").focusable(true))
                .child(UiNode::text("Cancel").focusable(true)),
        );
        let opened = overlays.reconcile(&mut arena, &mut focus, &dirty);
        assert_eq!(opened.opened, vec![modal_id]);
        assert_eq!(focus.depth(), 2);

        let modal_root = overlays.root_of(modal_id).expect("modal root");
        let modal_children = arena.get(modal_root).expect("modal_root").children.clone();
        assert_eq!(
            focus.focus_next(&mut arena, &dirty).current,
            Some(modal_children[0])
        );
        assert_eq!(
            focus.focus_next(&mut arena, &dirty).current,
            Some(modal_children[1])
        );
        assert_eq!(
            focus.focus_next(&mut arena, &dirty).current,
            Some(modal_children[0])
        );

        // Close modal -> pops FocusContext and restores base_1.
        overlays.close(modal_id);
        let closed = overlays.reconcile(&mut arena, &mut focus, &dirty);
        assert_eq!(closed.closed, vec![modal_id]);
        assert_eq!(focus.depth(), 1);
        assert_eq!(focus.active_focus(), Some(base_1));
        assert!(!arena.contains(modal_root));
    }

    #[test]
    fn modal_without_focusables_traps_tab_and_restores_prior_focus() {
        let mut runtime = Runtime::new();
        let main_root = runtime.mount_root(
            Column::new()
                .child(UiNode::text("Base Focusable").focusable(true))
                .into_descriptor(),
        );
        let base_node = runtime.arena.get(main_root).expect("main").children[0];
        runtime.focus_node(base_node).expect("focus base_node");

        let modal_id = runtime.open_modal(
            ModalConfig::new().trap_focus(true),
            UiNode::text("Read-only notice"),
        );
        assert_eq!(runtime.focus.depth(), 2);
        assert_eq!(runtime.active_focus(), None);

        // Tab / Shift+Tab must NOT leak back to base_node.
        assert_eq!(runtime.focus_next().current, None);
        assert_eq!(runtime.focus_prev().current, None);
        assert!(
            !runtime
                .arena
                .get(base_node)
                .expect("base_node")
                .is_focused()
        );

        assert!(runtime.close_overlay(modal_id));
        assert_eq!(runtime.focus.depth(), 1);
        assert_eq!(runtime.active_focus(), Some(base_node));
        assert!(
            runtime
                .arena
                .get(base_node)
                .expect("base_node")
                .is_focused()
        );
    }

    #[test]
    fn top_escapable_skips_passive_toast_but_stops_at_persistent_modal() {
        let mut runtime = Runtime::new();
        let _main = runtime.mount_root(UiNode::text("Main").into_descriptor_for_test());

        let dismissible = runtime.open_modal(
            ModalConfig::new().close_on_escape(true),
            UiNode::text("Dismissible"),
        );
        let toast = runtime.open_floating(UiNode::text("Toast"));

        // Passive toast on top does not shadow the escapable modal beneath it.
        assert_eq!(runtime.overlays.top().map(|e| e.id), Some(toast));
        assert_eq!(
            runtime.overlays.top_escapable().map(|e| e.id),
            Some(dismissible)
        );

        // Adding a persistent blocking modal on top stops Escape from reaching dismissible.
        let _persistent = runtime.open_modal(
            ModalConfig::new().close_on_escape(false),
            UiNode::text("Saving..."),
        );
        assert_eq!(runtime.overlays.top_escapable(), None);
    }

    trait TestDescriptorExt {
        fn into_descriptor_for_test(self) -> ComponentDescriptor;
    }

    impl TestDescriptorExt for UiNode {
        fn into_descriptor_for_test(self) -> ComponentDescriptor {
            ui_node_into_root_descriptor(self)
        }
    }
}
