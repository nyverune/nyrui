//! 3-phase Capture -> Target -> Bubble event dispatcher (**RFC-0001 §8.1**).

use crate::events::hit_test::{ancestor_path, resolve_event_target};
use crate::events::types::{
    DispatchResult, EventContext, EventListener, EventPhase, EventPropagation, OverlayLayer,
    UiEvent,
};
use crate::id::NodeId;
use crate::runtime::{Arena, NodeFlags};

use crossterm::event::Event as CrosstermEvent;
use std::cell::Cell;
use std::collections::HashMap;

/// Coordinator for the 3-phase Capture / Target / Bubble event propagation pipeline
/// (**RFC-0001 §8.1**).
///
/// Dispatches normalized [`UiEvent`]s to both:
/// 1. Component lifecycle event hooks ([`Component::on_event_capture`](crate::component::Component::on_event_capture)
///    and [`Component::on_event`](crate::component::Component::on_event)), executed safely via
///    the arena's Take-and-Restore pattern.
/// 2. Optional per-node [`EventListener`] closures attached to any node (including stateless
///    layout containers such as `Row`, `Column`, `Container`, and `Stack`).
///
/// # Propagation Order
///
/// Given ancestor path `[root, ..., parent, target]`:
/// 1. **Capture (`root -> parent`):** Strict ancestors inspect the event top-down.
/// 2. **Target (`target`):** The resolved target node handles the event.
/// 3. **Bubble (`parent -> root`):** Strict ancestors inspect the event bottom-up.
///
/// Returning [`EventPropagation::Stop`] from any handler immediately halts all subsequent
/// listeners and phases.
///
/// # Example
///
/// ```rust
/// use nyrui_core::events::{EventPropagation, MouseButton, MouseEvent, MouseEventKind, KeyModifiers, UiEvent};
/// use nyrui_core::layout::{Constraint, Rect, Row};
/// use nyrui_core::node::UiNode;
/// use nyrui_core::runtime::Runtime;
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(
///     Row::new()
///         .child_with(Constraint::Length(10), UiNode::text("Left"))
///         .child_with(Constraint::Fill(1), UiNode::text("Right"))
///         .into_descriptor(),
/// );
/// runtime.layout(root, Rect::new(0, 0, 30, 5));
///
/// let children = runtime.arena.get(root).expect("root").children.clone();
/// let click = UiEvent::mouse(MouseEvent {
///     kind: MouseEventKind::Down(MouseButton::Left),
///     column: 15,
///     row: 2,
///     modifiers: KeyModifiers::NONE,
/// });
///
/// let result = runtime.dispatch_event(root, None, &[], &click);
/// assert_eq!(result.target, Some(children[1]));
/// assert_eq!(result.propagation, EventPropagation::Continue);
/// ```
#[derive(Clone, Debug, Default)]
pub struct EventDispatcher {
    capture_listeners: HashMap<NodeId, Vec<EventListener>>,
    bubble_listeners: HashMap<NodeId, Vec<EventListener>>,
}

impl EventDispatcher {
    /// Creates a new empty [`EventDispatcher`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a Capture-phase listener closure on `node` (invoked during `root -> parent`).
    pub fn add_capture_listener(
        &mut self,
        node: NodeId,
        listener: impl Fn(&UiEvent, EventContext) -> EventPropagation + 'static,
    ) {
        self.add_capture_listener_handle(node, EventListener::new(listener));
    }

    /// Registers a pre-built Capture-phase [`EventListener`] handle on `node`.
    pub fn add_capture_listener_handle(&mut self, node: NodeId, listener: EventListener) {
        self.capture_listeners
            .entry(node)
            .or_default()
            .push(listener);
    }

    /// Registers a Target/Bubble-phase listener closure on `node` (invoked during `target` and
    /// `parent -> root`).
    pub fn add_bubble_listener(
        &mut self,
        node: NodeId,
        listener: impl Fn(&UiEvent, EventContext) -> EventPropagation + 'static,
    ) {
        self.add_bubble_listener_handle(node, EventListener::new(listener));
    }

    /// Registers a pre-built Target/Bubble-phase [`EventListener`] handle on `node`.
    pub fn add_bubble_listener_handle(&mut self, node: NodeId, listener: EventListener) {
        self.bubble_listeners
            .entry(node)
            .or_default()
            .push(listener);
    }

    /// Removes all capture and bubble listeners attached to `node`.
    pub fn clear_node_listeners(&mut self, node: NodeId) {
        self.capture_listeners.remove(&node);
        self.bubble_listeners.remove(&node);
    }

    /// Removes all registered capture and bubble listeners across all nodes.
    pub fn clear_all_listeners(&mut self) {
        self.capture_listeners.clear();
        self.bubble_listeners.clear();
    }

    /// Prunes listeners registered for nodes that are no longer mounted in `arena`.
    pub fn prune_unmounted_listeners(&mut self, arena: &Arena) {
        self.capture_listeners.retain(|&id, _| arena.contains(id));
        self.bubble_listeners.retain(|&id, _| arena.contains(id));
    }

    /// Resolves the target [`NodeId`] for `event` and dispatches it through the
    /// Capture -> Target -> Bubble pipeline (**RFC-0001 §8.1**).
    pub fn dispatch(
        &self,
        arena: &mut Arena,
        root: NodeId,
        focused: Option<NodeId>,
        overlays: &[OverlayLayer],
        event: &UiEvent,
        dirty_cell: &Cell<bool>,
    ) -> DispatchResult {
        let Some(target) = resolve_event_target(arena, root, focused, overlays, event) else {
            return DispatchResult::default();
        };

        self.dispatch_to_target(arena, target, event, dirty_cell)
    }

    /// Normalizes a raw [`crossterm::event::Event`] into a [`UiEvent`] and dispatches it.
    ///
    /// Returns `None` if `event` is a terminal window focus notification (`FocusGained` /
    /// `FocusLost`) that does not normalize to a [`UiEvent`].
    pub fn dispatch_crossterm(
        &self,
        arena: &mut Arena,
        root: NodeId,
        focused: Option<NodeId>,
        overlays: &[OverlayLayer],
        event: CrosstermEvent,
        dirty_cell: &Cell<bool>,
    ) -> Option<DispatchResult> {
        let ui_event = UiEvent::from_crossterm(event)?;
        Some(self.dispatch(arena, root, focused, overlays, &ui_event, dirty_cell))
    }

    /// Dispatches `event` directly to an already-resolved `target`, traversing its ancestor
    /// path `[root, ..., parent, target]` in Capture, Target, and Bubble phases.
    pub fn dispatch_to_target(
        &self,
        arena: &mut Arena,
        target: NodeId,
        event: &UiEvent,
        dirty_cell: &Cell<bool>,
    ) -> DispatchResult {
        let path = ancestor_path(arena, target);
        if path.is_empty() {
            return DispatchResult::default();
        }

        let mut result = DispatchResult {
            target: Some(target),
            path: path.clone(),
            propagation: EventPropagation::Continue,
            stopped_at: None,
            stopped_phase: None,
            invalidated_nodes: Vec::new(),
        };

        let ancestors = &path[..path.len() - 1];

        // ---------------------------------------------------------------------
        // Phase 1: Capture (root -> parent)
        // ---------------------------------------------------------------------
        for &anc_id in ancestors {
            if !arena.contains(anc_id) {
                continue;
            }
            let decision =
                self.invoke_capture(arena, anc_id, target, event, dirty_cell, &mut result);
            if decision.is_stopped() {
                result.propagation = EventPropagation::Stop;
                result.stopped_at = Some(anc_id);
                result.stopped_phase = Some(EventPhase::Capture);
                return result;
            }
        }

        // ---------------------------------------------------------------------
        // Phase 2: Target (target)
        // ---------------------------------------------------------------------
        if arena.contains(target) {
            let decision = self.invoke_target_or_bubble(
                arena,
                target,
                target,
                EventPhase::Target,
                event,
                dirty_cell,
                &mut result,
            );
            if decision.is_stopped() {
                result.propagation = EventPropagation::Stop;
                result.stopped_at = Some(target);
                result.stopped_phase = Some(EventPhase::Target);
                return result;
            }
        }

        // ---------------------------------------------------------------------
        // Phase 3: Bubble (parent -> root)
        // ---------------------------------------------------------------------
        for &anc_id in ancestors.iter().rev() {
            if !arena.contains(anc_id) {
                continue;
            }
            let decision = self.invoke_target_or_bubble(
                arena,
                anc_id,
                target,
                EventPhase::Bubble,
                event,
                dirty_cell,
                &mut result,
            );
            if decision.is_stopped() {
                result.propagation = EventPropagation::Stop;
                result.stopped_at = Some(anc_id);
                result.stopped_phase = Some(EventPhase::Bubble);
                return result;
            }
        }

        result
    }

    fn invoke_capture(
        &self,
        arena: &mut Arena,
        node_id: NodeId,
        target: NodeId,
        event: &UiEvent,
        dirty_cell: &Cell<bool>,
        result: &mut DispatchResult,
    ) -> EventPropagation {
        if arena
            .get(node_id)
            .is_some_and(|node| node.instance.is_some())
        {
            let call_dirty = Cell::new(false);
            let decision = arena
                .on_event_capture(node_id, event, &call_dirty)
                .unwrap_or(EventPropagation::Continue);
            record_invalidation(arena, node_id, &call_dirty, dirty_cell, result);
            if decision.is_stopped() {
                return EventPropagation::Stop;
            }
        }

        if let Some(listeners) = self.capture_listeners.get(&node_id) {
            let ctx = EventContext {
                target,
                current_node: node_id,
                phase: EventPhase::Capture,
            };
            for listener in listeners {
                if listener.call(event, ctx).is_stopped() {
                    return EventPropagation::Stop;
                }
            }
        }

        EventPropagation::Continue
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_target_or_bubble(
        &self,
        arena: &mut Arena,
        node_id: NodeId,
        target: NodeId,
        phase: EventPhase,
        event: &UiEvent,
        dirty_cell: &Cell<bool>,
        result: &mut DispatchResult,
    ) -> EventPropagation {
        if arena
            .get(node_id)
            .is_some_and(|node| node.instance.is_some())
        {
            let call_dirty = Cell::new(false);
            let decision = arena
                .on_event(node_id, event, phase, &call_dirty)
                .unwrap_or(EventPropagation::Continue);
            record_invalidation(arena, node_id, &call_dirty, dirty_cell, result);
            if decision.is_stopped() {
                return EventPropagation::Stop;
            }
        }

        if let Some(listeners) = self.bubble_listeners.get(&node_id) {
            let ctx = EventContext {
                target,
                current_node: node_id,
                phase,
            };
            for listener in listeners {
                if listener.call(event, ctx).is_stopped() {
                    return EventPropagation::Stop;
                }
            }
        }

        EventPropagation::Continue
    }
}

/// Stateless convenience helper dispatching `event` through component event hooks
/// (`Component::on_event_capture` and `Component::on_event`) without external listeners.
pub fn dispatch_event(
    arena: &mut Arena,
    root: NodeId,
    focused: Option<NodeId>,
    overlays: &[OverlayLayer],
    event: &UiEvent,
    dirty_cell: &Cell<bool>,
) -> DispatchResult {
    EventDispatcher::new().dispatch(arena, root, focused, overlays, event, dirty_cell)
}

fn record_invalidation(
    arena: &mut Arena,
    node_id: NodeId,
    call_dirty: &Cell<bool>,
    dirty_cell: &Cell<bool>,
    result: &mut DispatchResult,
) {
    if call_dirty.get() {
        dirty_cell.set(true);
        if let Some(node) = arena.get_mut(node_id) {
            node.flags.insert(NodeFlags::DIRTY);
        }
        if !result.invalidated_nodes.contains(&node_id) {
            result.invalidated_nodes.push(node_id);
        }
    }
}
