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
