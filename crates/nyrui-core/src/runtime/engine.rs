//! Primary runtime container coordinating arena storage, reactivity, messaging, and scheduling.
//!
//! Implements the frame lifecycle and batch mutation execution specified in **RFC-0001 §4.2 and §7.2**.

use super::arena::Arena;
use super::channel::{UiReceiver, UiSender};
use super::flags::NodeFlags;
use super::message::MessageQueue;
use super::reconcile::mount_node;
use super::scheduler::Scheduler;
use super::task::TaskTracker;
use crate::action::AppContext;
use crate::events::{
    DispatchResult, EventDispatcher, EventPropagation, KeyCode, KeyEventKind, KeyModifiers,
    MouseEventKind, OverlayLayer, UiEvent, hit_test, hit_test_with_overlays,
};
use crate::focus::{FocusContext, FocusDirection, FocusError, FocusManager, FocusTransition};
use crate::id::NodeId;
use crate::layout::{LayoutResult, Rect, compute_layout_with_dirty};
use crate::node::UiNode;
use crate::node::component::ComponentDescriptor;
use crate::overlays::{ModalConfig, OverlayId, OverlayManager, OverlayReconcileResult};
use crate::reactivity::{ReactiveContext, ReactiveGraph, Signal};
use crate::renderer::{DrawResult, RatatuiRenderer};
use crate::theme::{ColorCapability, Theme};

use ratatui::Frame;
use std::cell::Cell;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

/// The primary Nyrui UI runtime managing components, reactivity, messaging, and scheduling.
pub struct Runtime {
    /// Generational arena holding mounted component instances.
    pub arena: Arena,
    /// Shared reactive graph managing signals and derived computations.
    pub reactive_graph: Rc<ReactiveGraph>,
    /// Asynchronous action and event message queue.
    pub message_queue: MessageQueue,
    /// Min-heap depth-ordered dirty node scheduler.
    pub scheduler: Scheduler,
    /// Invalidation flag cell indicating pending UI reconciliation passes.
    pub dirty_cell: Cell<bool>,
    /// Thread-safe sender delivering cross-thread background messages to the UI thread.
    pub ui_sender: UiSender,
    /// Receiver draining cross-thread background messages into the arena.
    pub ui_receiver: UiReceiver,
    /// Tracker managing active Tokio background tasks scoped to components.
    pub task_tracker: TaskTracker,
    /// 3-phase Capture / Target / Bubble event dispatcher (**RFC-0001 §8.1**).
    pub events: EventDispatcher,
    /// Focus stack and keyboard Tab traversal manager (**RFC-0001 §9.1**).
    pub focus: FocusManager,
    /// Overlay stack manager coordinating modals, floating layers, and focus trapping
    /// (**RFC-0001 §9.2**).
    pub overlays: OverlayManager,
    /// Shared application context cloned into `ComponentContext::dispatch` tasks
    /// (**RFC-0002 §6.2**).
    pub app_context: Arc<AppContext>,
    /// Root reactive theme signal automatically provided in root component contexts
    /// (**RFC-0001 §11.1**).
    pub theme_signal: Signal<Theme>,
}

impl Default for Runtime {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    /// Creates a new [`Runtime`] with a fresh [`ReactiveGraph`], [`Arena`], [`MessageQueue`], and [`Scheduler`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        let reactive_graph = Rc::new(ReactiveGraph::new());
        let (ui_sender, ui_receiver) = UiSender::unbounded();
        let task_tracker = TaskTracker::new();
        let message_queue = MessageQueue::new();
        let app_context = Arc::new(AppContext::new());
        let theme_signal = reactive_graph.create_signal(Theme::default());
        let overlays = OverlayManager::new();
        let arena = Arena::new()
            .with_reactive_graph(reactive_graph.clone())
            .with_task_tracker(task_tracker.clone())
            .with_ui_sender(ui_sender.clone())
            .with_message_queue(message_queue.clone())
            .with_app_context(app_context.clone())
            .with_theme_signal(theme_signal)
            .with_overlay_handle(overlays.handle());
        let scheduler = Scheduler::new();
        let dirty_cell = Cell::new(false);
        let events = EventDispatcher::new();
        let focus = FocusManager::new();

        Self {
            arena,
            reactive_graph,
            message_queue,
            scheduler,
            dirty_cell,
            ui_sender,
            ui_receiver,
            task_tracker,
            events,
            focus,
            overlays,
            app_context,
            theme_signal,
        }
    }

    /// Creates a new [`Runtime`] with pre-allocated slot and scheduler capacity.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let reactive_graph = Rc::new(ReactiveGraph::with_capacity(capacity));
        let (ui_sender, ui_receiver) = UiSender::unbounded();
        let task_tracker = TaskTracker::new();
        let message_queue = MessageQueue::new();
        let app_context = Arc::new(AppContext::new());
        let theme_signal = reactive_graph.create_signal(Theme::default());
        let overlays = OverlayManager::new();
        let arena = Arena::with_capacity(capacity)
            .with_reactive_graph(reactive_graph.clone())
            .with_task_tracker(task_tracker.clone())
            .with_ui_sender(ui_sender.clone())
            .with_message_queue(message_queue.clone())
            .with_app_context(app_context.clone())
            .with_theme_signal(theme_signal)
            .with_overlay_handle(overlays.handle());
        let scheduler = Scheduler::with_capacity(capacity);
        let dirty_cell = Cell::new(false);
        let events = EventDispatcher::new();
        let focus = FocusManager::new();

        Self {
            arena,
            reactive_graph,
            message_queue,
            scheduler,
            dirty_cell,
            ui_sender,
            ui_receiver,
            task_tracker,
            events,
            focus,
            overlays,
            app_context,
            theme_signal,
        }
    }

    /// Attaches a shared [`Arc<AppContext>`] to this runtime and its arena so components
    /// can execute typed actions via [`ComponentContext::dispatch`](crate::component::ComponentContext::dispatch)
    /// (**RFC-0002 §6.2**).
    #[inline]
    #[must_use]
    pub fn with_app_context(mut self, app_context: Arc<AppContext>) -> Self {
        self.set_app_context(app_context);
        self
    }

    /// Replaces the shared [`Arc<AppContext>`] attached to this runtime and its arena.
    #[inline]
    pub fn set_app_context(&mut self, app_context: Arc<AppContext>) {
        self.arena.set_app_context(app_context.clone());
        self.app_context = app_context;
    }

    /// Returns a reference to the shared [`Arc<AppContext>`] attached to this runtime.
    #[inline]
    #[must_use]
    pub const fn app_context(&self) -> &Arc<AppContext> {
        &self.app_context
    }

    /// Sets the initial [`Theme`] stored in the root [`Signal<Theme>`] (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub fn with_theme(self, theme: Theme) -> Self {
        self.set_theme(theme);
        self
    }

    /// Degrades the active root [`Theme`] to fit within the specified [`ColorCapability`]
    /// (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub fn with_color_capability(self, capability: ColorCapability) -> Self {
        let resolved = self.theme().resolve(capability);
        self.set_theme(resolved);
        self
    }

    /// Detects the terminal's [`ColorCapability`] from the environment and degrades the active
    /// root [`Theme`] to match it, returning the detected capability (**RFC-0001 §11.1**).
    #[inline]
    pub fn adapt_theme_for_terminal(&self) -> ColorCapability {
        let capability = ColorCapability::detect();
        let resolved = self.theme().resolve(capability);
        self.set_theme_if_changed(resolved);
        capability
    }

    /// Returns the root [`Signal<Theme>`] handle provided to mounted component trees
    /// (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub const fn theme_signal(&self) -> Signal<Theme> {
        self.theme_signal
    }

    /// Returns a clone of the current root [`Theme`] without registering a reactive dependency.
    #[inline]
    #[must_use]
    pub fn theme(&self) -> Theme {
        self.theme_signal.get_untracked(&self.reactive_graph)
    }

    /// Updates the root [`Theme`], automatically invalidating all components subscribed to
    /// [`Runtime::theme_signal`] (**RFC-0001 §11.1**).
    #[inline]
    pub fn set_theme(&self, theme: Theme) {
        self.theme_signal.set(&self.reactive_graph, theme);
    }

    /// Updates the root [`Theme`] only if it differs from the current theme, returning `true`
    /// when subscribers were invalidated (**RFC-0001 §11.1**).
    #[inline]
    pub fn set_theme_if_changed(&self, theme: Theme) -> bool {
        self.theme_signal
            .set_if_changed(&self.reactive_graph, theme)
    }

    /// Mounts a root component into the arena at depth 0, executing initial lifecycle and render passes.
    ///
    /// Also binds the root to the base [`FocusContext`] layer and collects initial focusable nodes.
    /// Returns the allocated [`NodeId`] of the mounted root instance.
    pub fn mount_root(&mut self, descriptor: ComponentDescriptor) -> NodeId {
        let root_id = mount_node(&mut self.arena, None, 0, descriptor, &self.dirty_cell);
        self.focus.set_base_root(Some(root_id));
        self.focus.rebuild_focusables(&self.arena);
        root_id
    }

    /// Opens a modal overlay on top of the overlay stack and immediately reconciles it,
    /// mounting its subtree and pushing a trapped [`FocusContext`] when `config.trap_focus`
    /// is `true` (**RFC-0001 §9.2**).
    pub fn open_modal(&mut self, config: ModalConfig, node: impl Into<UiNode>) -> OverlayId {
        let id = self.overlays.open_modal(config, node);
        self.reconcile_overlays();
        id
    }

    /// Opens a non-blocking floating overlay (`ModalConfig::floating()`) and immediately
    /// reconciles it.
    pub fn open_floating(&mut self, node: impl Into<UiNode>) -> OverlayId {
        self.open_modal(ModalConfig::floating(), node)
    }

    /// Closes the overlay identified by `id` and immediately reconciles its unmount and
    /// focus restoration. Returns `true` if the overlay was active and closed.
    pub fn close_overlay(&mut self, id: OverlayId) -> bool {
        self.overlays.close(id);
        let res = self.reconcile_overlays();
        res.closed.contains(&id)
    }

    /// Closes the topmost active overlay and immediately reconciles its unmount and focus
    /// restoration. Returns the closed [`OverlayId`], or `None` if no overlays were active.
    pub fn close_top_overlay(&mut self) -> Option<OverlayId> {
        self.overlays.close_top();
        let res = self.reconcile_overlays();
        res.closed.into_iter().next()
    }

    /// Closes all active overlays in LIFO order and returns their dismissed [`OverlayId`]s.
    pub fn close_all_overlays(&mut self) -> Vec<OverlayId> {
        self.overlays.close_all();
        self.reconcile_overlays().closed
    }

    /// Drains and applies all queued overlay commands (such as those issued via
    /// `ctx.overlays().open_modal(...)` / `ctx.overlays().close(id)`), updating the [`Arena`],
    /// [`FocusManager`], and [`Scheduler`] (**RFC-0001 §9.2**).
    pub fn reconcile_overlays(&mut self) -> OverlayReconcileResult {
        let result = self
            .overlays
            .reconcile(&mut self.arena, &mut self.focus, &self.dirty_cell);

        for &transition in &result.focus_transitions {
            self.enqueue_focus_dirty(transition);
        }

        for &updated_id in &result.updated {
            if let Some(root) = self.overlays.root_of(updated_id) {
                self.enqueue_dirty_subtree(root);
            }
        }

        if !result.closed.is_empty() {
            self.events.prune_unmounted_listeners(&self.arena);
        }

        result
    }

    /// Returns [`OverlayLayer`] descriptors for all active overlays in stacking order
    /// (bottommost first, topmost last).
    #[inline]
    #[must_use]
    pub fn overlay_layers(&self) -> Vec<OverlayLayer> {
        self.overlays.layers()
    }

    /// Returns the mounted root [`NodeId`]s of all active overlays in stacking order
    /// (bottommost first, topmost last).
    #[inline]
    #[must_use]
    pub fn overlay_roots(&self) -> Vec<NodeId> {
        self.overlays.roots()
    }

    /// Executes the Phase 4 Layout Pass for all currently active overlay subtrees within
    /// `viewport` (**RFC-0001 §9.2 & §10.1**).
    pub fn layout_overlays(&mut self, viewport: Rect) -> LayoutResult {
        let result = self
            .overlays
            .layout_all(&mut self.arena, viewport, &self.dirty_cell);
        for &id in &result.invalidated_nodes {
            self.scheduler.enqueue(&self.arena, id);
        }
        result
    }

    /// Executes the Phase 4 top-down Layout Pass (**RFC-0001 §4.2, §9.2, & §10.1**) for the
    /// subtree rooted at `root` (and any active overlays in `self.overlays`) within `viewport`,
    /// caching every mounted node's [`Rect`] in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
    /// and invoking [`Component::on_resize`](crate::component::Component::on_resize) for resized components.
    ///
    /// Any component that calls `ctx.invalidate()` inside its `on_resize` hook is automatically
    /// enqueued into the dirty scheduler.
    pub fn layout(&mut self, root: NodeId, viewport: Rect) -> LayoutResult {
        let mut result =
            compute_layout_with_dirty(&mut self.arena, root, viewport, &self.dirty_cell);
        for &id in &result.invalidated_nodes {
            self.scheduler.enqueue(&self.arena, id);
        }

        if !self.overlays.is_empty() {
            let overlay_layout = self.layout_overlays(viewport);
            result.nodes_laid_out += overlay_layout.nodes_laid_out;
            result.resized_nodes.extend(overlay_layout.resized_nodes);
            for id in overlay_layout.invalidated_nodes {
                if !result.invalidated_nodes.contains(&id) {
                    result.invalidated_nodes.push(id);
                }
            }
        }

        result
    }

    /// Returns the cached layout [`Rect`] for `id`, if currently mounted.
    #[inline]
    #[must_use]
    pub fn rect(&self, id: NodeId) -> Option<Rect> {
        self.arena.rect(id)
    }

    /// Executes the Phase 5 Terminal Draw Pass (**RFC-0001 §4.2 & §9.2**) for the subtree
    /// rooted at `root` followed by all active overlays (clearing each overlay's [`Rect`] with
    /// [`ratatui::widgets::Clear`] before drawing it).
    #[inline]
    pub fn draw(&self, frame: &mut Frame<'_>, root: NodeId) -> DrawResult {
        RatatuiRenderer::new().draw_with_overlay_manager(frame, &self.arena, root, &self.overlays)
    }

    /// Performs spatial mouse hit-testing against cached layout [`Rect`]s under `root`,
    /// automatically respecting active overlays in `self.overlays` and blocking underlying
    /// layers when an active modal has `backdrop: true` (**RFC-0001 §8.1 & §9.2**).
    #[inline]
    #[must_use]
    pub fn hit_test(&self, root: NodeId, col: u16, row: u16) -> Option<NodeId> {
        if self.overlays.is_empty() {
            hit_test(&self.arena, root, col, row)
        } else {
            let layers = self.overlays.layers();
            hit_test_with_overlays(&self.arena, root, &layers, col, row)
        }
    }

    /// Performs spatial mouse hit-testing respecting overlay stacking order and blocking
    /// modal backdrops (**RFC-0001 §8.1 & §9.2**).
    #[inline]
    #[must_use]
    pub fn hit_test_with_overlays(
        &self,
        root: NodeId,
        overlays: &[OverlayLayer],
        col: u16,
        row: u16,
    ) -> Option<NodeId> {
        hit_test_with_overlays(&self.arena, root, overlays, col, row)
    }

    /// Dispatches a normalized [`UiEvent`] through the 3-phase Capture -> Target -> Bubble
    /// pipeline (**RFC-0001 §8.1**), scheduling any nodes invalidated during event handling.
    ///
    /// If `overlays` is empty and `self.overlays` contains active overlays, automatically
    /// supplies `self.overlays.layers()` so modal backdrops and overlay target resolution
    /// take effect.
    pub fn dispatch_event(
        &mut self,
        root: NodeId,
        focused: Option<NodeId>,
        overlays: &[OverlayLayer],
        event: &UiEvent,
    ) -> DispatchResult {
        let managed_layers;
        let effective_overlays = if overlays.is_empty() && !self.overlays.is_empty() {
            managed_layers = self.overlays.layers();
            managed_layers.as_slice()
        } else {
            overlays
        };

        let result = self.events.dispatch(
            &mut self.arena,
            root,
            focused,
            effective_overlays,
            event,
            &self.dirty_cell,
        );
        for &id in &result.invalidated_nodes {
            self.scheduler.enqueue(&self.arena, id);
        }
        result
    }

    /// Dispatches a normalized [`UiEvent`] using the runtime's active focus and active
    /// [`OverlayManager`] stack, handling `Tab` / `Shift+Tab` focus traversal (trapped inside
    /// any active focus-trapping overlay) as well as modal `close_on_escape` and
    /// `close_on_backdrop_click` policies (**RFC-0001 §8.1, §9.1, & §9.2**).
    pub fn handle_event(&mut self, root: NodeId, event: &UiEvent) -> DispatchResult {
        let layers = self.overlays.layers();
        let focused = self.active_focus();
        let escapable_before = self.overlays.top_escapable().copied();
        let top_blocking_before = self.overlays.top_blocking().copied();

        let mut result = self.dispatch_event(root, focused, &layers, event);

        if !result.is_stopped() {
            match event {
                UiEvent::Key(key) if matches!(key.kind, KeyEventKind::Press) => match key.code {
                    KeyCode::Tab if key.modifiers.is_empty() => {
                        self.focus_next();
                        result.propagation = EventPropagation::Stop;
                    }
                    KeyCode::BackTab => {
                        self.focus_prev();
                        result.propagation = EventPropagation::Stop;
                    }
                    KeyCode::Tab if key.modifiers == KeyModifiers::SHIFT => {
                        self.focus_prev();
                        result.propagation = EventPropagation::Stop;
                    }
                    KeyCode::Esc if key.modifiers.is_empty() => {
                        if let Some(escapable) = escapable_before {
                            self.close_overlay(escapable.id);
                            result.propagation = EventPropagation::Stop;
                        }
                    }
                    _ => {}
                },
                UiEvent::Mouse(mouse)
                    if result.target.is_none() && matches!(mouse.kind, MouseEventKind::Down(_)) =>
                {
                    if let Some(blocking) = top_blocking_before {
                        if blocking.config.close_on_backdrop_click {
                            self.close_overlay(blocking.id);
                            result.propagation = EventPropagation::Stop;
                        }
                    }
                }
                _ => {}
            }
        }

        result
    }

    /// Normalizes a raw [`crossterm::event::Event`] into a [`UiEvent`] and dispatches it
    /// via [`Runtime::handle_event`].
    ///
    /// Returns `None` if `event` is a terminal window focus event (`FocusGained` / `FocusLost`).
    pub fn handle_crossterm_event(
        &mut self,
        root: NodeId,
        event: crossterm::event::Event,
    ) -> Option<DispatchResult> {
        let ui_event = UiEvent::from_crossterm(event)?;
        Some(self.handle_event(root, &ui_event))
    }

    /// Normalizes a raw [`crossterm::event::Event`] into a [`UiEvent`] and dispatches it
    /// through the 3-phase event pipeline.
    ///
    /// Returns `None` if `event` is a terminal window focus event (`FocusGained` / `FocusLost`).
    pub fn dispatch_crossterm_event(
        &mut self,
        root: NodeId,
        focused: Option<NodeId>,
        overlays: &[OverlayLayer],
        event: crossterm::event::Event,
    ) -> Option<DispatchResult> {
        let ui_event = UiEvent::from_crossterm(event)?;
        Some(self.dispatch_event(root, focused, overlays, &ui_event))
    }

    /// Drains pending action messages, reconciles queued overlay commands, flushes all dirty
    /// nodes in top-down depth order, and synchronizes the [`FocusManager`] (evacuating focus
    /// if the focused node was unmounted or disabled during reconciliation).
    ///
    /// Returns the total number of components rendered during this flush pass.
    pub fn flush(&mut self) -> usize {
        let _ = self
            .ui_receiver
            .drain_messages(&mut self.arena, &self.dirty_cell);
        let _ = self
            .message_queue
            .process_messages(&mut self.arena, &self.dirty_cell);
        if self.overlays.has_pending() {
            self.reconcile_overlays();
        }
        let mut rendered =
            self.scheduler
                .flush(&mut self.arena, &self.reactive_graph, &self.dirty_cell);
        if self.overlays.has_pending() {
            self.reconcile_overlays();
            rendered +=
                self.scheduler
                    .flush(&mut self.arena, &self.reactive_graph, &self.dirty_cell);
        }
        let transition = self.focus.sync(&mut self.arena, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        rendered
    }

    /// Returns the currently focused [`NodeId`] in the active [`FocusContext`], if any.
    #[inline]
    #[must_use]
    pub fn active_focus(&self) -> Option<NodeId> {
        self.focus.active_focus()
    }

    /// Moves focus explicitly to `target`, firing `on_blur` / `on_focus` lifecycle hooks
    /// and scheduling any invalidated nodes.
    ///
    /// # Errors
    ///
    /// Returns a [`FocusError`] if `target` is unmounted, disabled, not focusable, or
    /// outside the active [`FocusContext`] root.
    pub fn focus_node(&mut self, target: NodeId) -> Result<FocusTransition, FocusError> {
        let transition = self
            .focus
            .focus(&mut self.arena, target, &self.dirty_cell)?;
        self.enqueue_focus_dirty(transition);
        Ok(transition)
    }

    /// Clears active keyboard focus on the top [`FocusContext`], firing `on_blur`.
    pub fn blur_focus(&mut self) -> FocusTransition {
        let transition = self.focus.blur(&mut self.arena, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        transition
    }

    /// Advances keyboard focus cyclically in `direction` (`Tab` / `Shift+Tab`).
    pub fn traverse_focus(&mut self, direction: FocusDirection) -> FocusTransition {
        let transition = self
            .focus
            .traverse(&mut self.arena, direction, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        transition
    }

    /// Advances focus to the next focusable node (`Tab`), wrapping cyclically.
    pub fn focus_next(&mut self) -> FocusTransition {
        let transition = self.focus.focus_next(&mut self.arena, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        transition
    }

    /// Moves focus to the previous focusable node (`Shift+Tab`), wrapping cyclically.
    pub fn focus_prev(&mut self) -> FocusTransition {
        let transition = self.focus.focus_prev(&mut self.arena, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        transition
    }

    /// Pushes a new [`FocusContext`] layer onto the focus stack (e.g. for a modal overlay).
    pub fn push_focus_context(&mut self, root: Option<NodeId>) -> FocusTransition {
        let transition = self
            .focus
            .push_context(&mut self.arena, root, &self.dirty_cell);
        self.enqueue_focus_dirty(transition);
        transition
    }

    /// Pops the top [`FocusContext`] layer and restores focus to the underlying layer.
    pub fn pop_focus_context(&mut self) -> Option<(FocusContext, FocusTransition)> {
        let (popped, transition) = self.focus.pop_context(&mut self.arena, &self.dirty_cell)?;
        self.enqueue_focus_dirty(transition);
        Some((popped, transition))
    }

    /// Enqueues nodes dirtied by `on_blur` or `on_focus` lifecycle hooks into the scheduler.
    fn enqueue_focus_dirty(&mut self, transition: FocusTransition) {
        for id in [transition.previous, transition.current]
            .into_iter()
            .flatten()
        {
            if self
                .arena
                .get(id)
                .is_some_and(|node| node.flags.contains(NodeFlags::DIRTY))
            {
                self.scheduler.enqueue(&self.arena, id);
            }
        }
    }

    /// Recursively enqueues any component instances marked [`NodeFlags::DIRTY`] inside `root`
    /// (descending through stateless layout wrappers).
    fn enqueue_dirty_subtree(&mut self, root: NodeId) {
        let Some(node) = self.arena.get(root) else {
            return;
        };
        let is_dirty_component = node.flags.contains(NodeFlags::DIRTY) && node.instance.is_some();
        let layout_children = if node.layout.is_some() {
            node.children.clone()
        } else {
            Vec::new()
        };

        if is_dirty_component {
            self.scheduler.enqueue(&self.arena, root);
        }
        for child_id in layout_children {
            self.enqueue_dirty_subtree(child_id);
        }
    }

    /// Drains and processes all currently pending cross-thread background messages.
    ///
    /// Returns the number of successfully delivered messages.
    pub fn process_async_messages(&mut self) -> usize {
        self.ui_receiver
            .drain_messages(&mut self.arena, &self.dirty_cell)
    }

    /// Returns a clone of the thread-safe cross-thread UI message sender.
    #[must_use]
    pub fn ui_sender(&self) -> UiSender {
        self.ui_sender.clone()
    }

    /// Returns a clone of the thread-safe cross-thread UI message sender.
    #[must_use]
    pub fn sender(&self) -> UiSender {
        self.ui_sender.clone()
    }

    /// Returns `true` if there are pending dirty nodes, messages, overlay commands, or active invalidations.
    #[inline]
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty_cell.get()
            || !self.scheduler.is_empty()
            || self.reactive_graph.has_dirty_nodes()
            || !self.message_queue.is_empty()
            || !self.ui_receiver.is_empty()
            || self.overlays.has_pending()
    }

    /// Marks a specific node as dirty and enqueues it into the scheduler.
    pub fn invalidate(&mut self, id: NodeId) {
        if let Some(node) = self.arena.get_mut(id) {
            node.flags.insert(NodeFlags::DIRTY);
            self.scheduler.enqueue(&self.arena, id);
            self.dirty_cell.set(true);
        }
    }

    /// Sends an action message to a target component instance in the arena.
    #[inline]
    pub fn send_message<M: 'static>(&self, target: NodeId, msg: M) {
        self.message_queue.push_typed(target, msg);
    }

    /// Executes a batch closure grouping multiple state/signal mutations, then runs
    /// a single depth-ordered flush pass.
    ///
    /// # Example
    ///
    /// ```rust
    /// use nyrui_core::runtime::Runtime;
    ///
    /// let mut runtime = Runtime::new();
    /// let sig = runtime.reactive_graph.create_signal(10);
    ///
    /// runtime.batch(|cx| {
    ///     sig.set(cx, 20);
    ///     sig.set(cx, 30);
    /// });
    /// ```
    pub fn batch<R>(&mut self, f: impl FnOnce(&mut RuntimeBatchContext<'_>) -> R) -> R {
        let mut ctx = RuntimeBatchContext { runtime: self };
        let result = f(&mut ctx);
        self.flush();
        result
    }
}

impl ReactiveContext for Runtime {
    #[inline]
    fn reactive_graph(&self) -> &ReactiveGraph {
        &self.reactive_graph
    }
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("arena_len", &self.arena.len())
            .field("scheduler_len", &self.scheduler.len())
            .field("message_queue_len", &self.message_queue.len())
            .field("active_focus", &self.focus.active_focus())
            .field("focus_depth", &self.focus.depth())
            .field("overlay_count", &self.overlays.len())
            .field("dirty", &self.is_dirty())
            .finish()
    }
}

/// Execution context passed to [`Runtime::batch`] providing signal access and component dispatch.
#[derive(Debug)]
pub struct RuntimeBatchContext<'a> {
    runtime: &'a mut Runtime,
}

impl Deref for RuntimeBatchContext<'_> {
    type Target = Runtime;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.runtime
    }
}

impl DerefMut for RuntimeBatchContext<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.runtime
    }
}

impl ReactiveContext for RuntimeBatchContext<'_> {
    #[inline]
    fn reactive_graph(&self) -> &ReactiveGraph {
        &self.runtime.reactive_graph
    }
}

impl RuntimeBatchContext<'_> {
    /// Invalidates a target node, marking it dirty and scheduling it in the min-heap.
    #[inline]
    pub fn invalidate(&mut self, id: NodeId) {
        self.runtime.invalidate(id);
    }

    /// Sends an action message to a target component instance in the arena.
    #[inline]
    pub fn send_message<M: 'static>(&self, target: NodeId, msg: M) {
        self.runtime.send_message(target, msg);
    }
}
