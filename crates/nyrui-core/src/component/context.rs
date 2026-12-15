//! Execution and render contexts exposed to components during their lifecycle.

use super::Component;
use crate::action::{Action, ActionDispatcher, AppContext, AppError};
use crate::callback::Callback;
use crate::id::NodeId;
use crate::overlays::OverlayHandle;
use crate::reactivity::{ReactiveContext, ReactiveGraph, Signal};
use crate::runtime::arena::Arena;
use crate::runtime::channel::UiSender;
use crate::runtime::message::MessageQueue;
use crate::runtime::task::TaskTracker;
use crate::theme::Theme;

use std::any::TypeId;
use std::cell::Cell;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

/// Mutable execution context passed to [`super::Component`] lifecycle and update methods.
///
/// Provides access to the component's unique arena [`NodeId`], attached scoped contexts,
/// and enables manual invalidation to schedule re-renders.
pub struct ComponentContext<'a, C: ?Sized> {
    node_id: NodeId,
    invalidated: Option<&'a Cell<bool>>,
    message_queue: Option<MessageQueue>,
    arena: Option<&'a Arena>,
    reactive_graph: Option<&'a ReactiveGraph>,
    ui_sender: Option<UiSender>,
    task_tracker: Option<TaskTracker>,
    app_context: Option<Arc<AppContext>>,
    overlays: Option<OverlayHandle>,
    _marker: PhantomData<fn() -> C>,
}

impl<'a, C: ?Sized> ComponentContext<'a, C> {
    /// Creates a new [`ComponentContext`] bound to a runtime node and an invalidation cell.
    #[inline]
    #[must_use]
    pub fn new(node_id: NodeId, invalidated: &'a Cell<bool>) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: None,
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a new [`ComponentContext`] bound to an invalidation cell and a [`MessageQueue`].
    #[inline]
    #[must_use]
    pub fn with_queue(
        node_id: NodeId,
        invalidated: &'a Cell<bool>,
        message_queue: MessageQueue,
    ) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: Some(message_queue),
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a new [`ComponentContext`] bound to an invalidation cell and a runtime [`Arena`].
    #[inline]
    #[must_use]
    pub fn with_arena(node_id: NodeId, invalidated: &'a Cell<bool>, arena: &'a Arena) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: arena.message_queue.clone(),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Creates a new [`ComponentContext`] bound to an invalidation cell, [`Arena`], and [`MessageQueue`].
    #[inline]
    #[must_use]
    pub fn with_arena_and_queue(
        node_id: NodeId,
        invalidated: &'a Cell<bool>,
        arena: &'a Arena,
        message_queue: MessageQueue,
    ) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: Some(message_queue),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Creates a standalone [`ComponentContext`] for testing without an external runtime.
    #[inline]
    #[must_use]
    pub fn for_node(node_id: NodeId) -> ComponentContext<'static, C> {
        ComponentContext {
            node_id,
            invalidated: None,
            message_queue: None,
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a [`ComponentContext`] bound to a runtime [`Arena`] without an invalidation cell.
    #[inline]
    #[must_use]
    pub fn for_arena(node_id: NodeId, arena: &'a Arena) -> Self {
        Self {
            node_id,
            invalidated: None,
            message_queue: arena.message_queue.clone(),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Attaches an active [`ReactiveGraph`] to this execution context.
    #[inline]
    #[must_use]
    pub fn with_reactive_graph(mut self, reactive_graph: &'a ReactiveGraph) -> Self {
        self.reactive_graph = Some(reactive_graph);
        self
    }

    /// Attaches a [`UiSender`] to this execution context.
    #[inline]
    #[must_use]
    pub fn with_ui_sender(mut self, sender: UiSender) -> Self {
        self.ui_sender = Some(sender);
        self
    }

    /// Attaches a [`TaskTracker`] to this execution context.
    #[inline]
    #[must_use]
    pub fn with_task_tracker(mut self, tracker: TaskTracker) -> Self {
        self.task_tracker = Some(tracker);
        self
    }

    /// Attaches a shared [`Arc<AppContext>`] to this execution context for
    /// [`ComponentContext::dispatch`].
    #[inline]
    #[must_use]
    pub fn with_app_context(mut self, app_context: Arc<AppContext>) -> Self {
        self.app_context = Some(app_context);
        self
    }

    /// Attaches a shared [`OverlayHandle`] to this execution context (**RFC-0001 §9.2**).
    #[inline]
    #[must_use]
    pub fn with_overlays(mut self, overlays: OverlayHandle) -> Self {
        self.overlays = Some(overlays);
        self
    }

    /// Returns a handle to the runtime's [`OverlayManager`](crate::overlays::OverlayManager)
    /// for opening, updating, and closing modal and floating overlays (**RFC-0001 §9.2**).
    ///
    /// If this context is not bound to a runtime [`Arena`], returns a fresh detached
    /// [`OverlayHandle`] so callers can invoke `ctx.overlays().open_modal(...)` without
    /// panicking in standalone unit tests.
    #[inline]
    #[must_use]
    pub fn overlays(&self) -> OverlayHandle {
        self.overlays.clone().unwrap_or_default()
    }

    /// Returns the shared [`Arc<AppContext>`] bound to this context (or provided via an
    /// ancestor's scoped context), if any.
    #[inline]
    #[must_use]
    pub fn app_context(&self) -> Option<Arc<AppContext>> {
        self.app_context
            .clone()
            .or_else(|| self.use_context::<Arc<AppContext>>())
    }

    /// Returns the attached [`UiSender`], if any.
    #[inline]
    #[must_use]
    pub fn ui_sender(&self) -> Option<UiSender> {
        self.ui_sender.clone()
    }

    /// Returns the attached [`UiSender`], if any.
    #[inline]
    #[must_use]
    pub fn sender(&self) -> Option<UiSender> {
        self.ui_sender.clone()
    }

    /// Returns the attached [`ReactiveGraph`], if any.
    #[inline]
    #[must_use]
    pub fn reactive_graph(&self) -> Option<&'a ReactiveGraph> {
        self.reactive_graph
    }

    /// Returns the unique [`NodeId`] of the component instance in the arena.
    #[inline]
    #[must_use]
    pub fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// Marks this component instance as dirty, scheduling it for re-rendering in the next frame.
    #[inline]
    pub fn invalidate(&mut self) {
        if let Some(cell) = self.invalidated {
            cell.set(true);
        }
        if let Some(graph) = self.reactive_graph {
            graph.mark_node_dirty(self.node_id);
        }
    }

    /// Returns whether this context has been marked dirty for re-rendering.
    #[inline]
    #[must_use]
    pub fn is_invalidated(&self) -> bool {
        self.invalidated.is_some_and(|c| c.get())
    }

    /// Returns `true` if this component instance currently holds keyboard focus
    /// ([`NodeFlags::FOCUSED`](crate::runtime::NodeFlags::FOCUSED)).
    #[inline]
    #[must_use]
    pub fn is_focused(&self) -> bool {
        self.arena
            .and_then(|arena| arena.get(self.node_id))
            .is_some_and(crate::runtime::InstanceNode::is_focused)
    }

    /// Attaches a typed context value to this component's instance node.
    ///
    /// The context is accessible to this component and all its descendants via
    /// [`ComponentContext::use_context`] or [`RenderContext::use_context`] in $O(\text{depth})$.
    pub fn provide_context<T: Clone + 'static>(&self, value: T) {
        if let Some(arena) = self.arena {
            arena.provide_context(self.node_id, value);
        }
    }

    /// Retrieves a cloned context value of type `T` from this node or its nearest ancestor.
    ///
    /// Walks up the tree hierarchy in $O(\text{depth})$ and returns the first matching context
    /// value, supporting subtree shadowing. Returns `None` if no matching context is provided
    /// in the ancestor chain or if this context is not bound to a runtime arena.
    #[must_use]
    pub fn use_context<T: Clone + 'static>(&self) -> Option<T> {
        self.arena.and_then(|arena| arena.use_context(self.node_id))
    }

    /// Retrieves the nearest [`Signal<Theme>`] provided in the ancestor context chain
    /// (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub fn theme_signal(&self) -> Option<Signal<Theme>> {
        self.use_context::<Signal<Theme>>()
    }

    /// Reads the active [`Theme`] from the nearest [`Signal<Theme>`] in context, falling back
    /// to [`Theme::default`] when unbound (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub fn theme(&self) -> Theme {
        match (self.theme_signal(), self.reactive_graph) {
            (Some(sig), Some(graph)) => sig.get(graph),
            _ => Theme::default(),
        }
    }

    /// Borrows the active [`Theme`] without cloning via a closure, falling back to
    /// [`Theme::default`] when unbound (**RFC-0001 §11.1**).
    #[inline]
    pub fn with_theme<R>(&self, f: impl FnOnce(&Theme) -> R) -> R {
        match (self.theme_signal(), self.reactive_graph) {
            (Some(sig), Some(graph)) => sig.with(graph, f),
            _ => f(&Theme::default()),
        }
    }

    /// Updates the nearest [`Signal<Theme>`] in context, triggering automatic re-rendering of
    /// all subscribed components.
    ///
    /// Returns `true` if a [`Signal<Theme>`] and [`ReactiveGraph`] were bound and updated.
    #[inline]
    pub fn set_theme(&self, theme: Theme) -> bool {
        match (self.theme_signal(), self.reactive_graph) {
            (Some(sig), Some(graph)) => {
                sig.set(graph, theme);
                true
            }
            _ => false,
        }
    }

    /// Re-binds this execution context to another component type without changing the underlying state.
    #[inline]
    #[must_use]
    pub fn rebind<NewC: ?Sized>(&mut self) -> ComponentContext<'_, NewC> {
        ComponentContext {
            node_id: self.node_id,
            invalidated: self.invalidated,
            message_queue: self.message_queue.clone(),
            arena: self.arena,
            reactive_graph: self.reactive_graph,
            ui_sender: self.ui_sender.clone(),
            task_tracker: self.task_tracker.clone(),
            app_context: self.app_context.clone(),
            overlays: self.overlays.clone(),
            _marker: PhantomData,
        }
    }
}

impl<C: ?Sized> ReactiveContext for ComponentContext<'_, C> {
    #[inline]
    fn reactive_graph(&self) -> &ReactiveGraph {
        self.reactive_graph
            .expect("ComponentContext has no active ReactiveGraph bound")
    }
}

impl<C: Component> ComponentContext<'_, C> {
    /// Creates a callback that sends a message to this component's `update` method.
    ///
    /// The callback captures only the component's [`NodeId`] and a shared handle to the
    /// runtime's local message queue, avoiding lifetime contagion and allowing the callback
    /// to satisfy `'static` for component props (RFC-0001 §8.2).
    #[must_use]
    pub fn callback<In: 'static>(&self, f: impl Fn(In) -> C::Message + 'static) -> Callback<In> {
        let target = self.node_id;
        let queue = self.message_queue.clone();
        Callback::new(move |input: In| {
            if let Some(q) = &queue {
                let msg = f(input);
                q.push_typed(target, msg);
            }
        })
    }

    /// Spawns an asynchronous Tokio background task scoped to this component instance.
    ///
    /// The task is registered with the runtime's [`TaskTracker`]. If this component
    /// unmounts before the task completes, the task is automatically aborted.
    ///
    /// If the future produces an output type that is non-`()`, the result is automatically
    /// boxed and sent to this component's `update` method via [`UiSender`]. If the component
    /// has unmounted by the time the message arrives, it is safely dropped.
    pub fn spawn<F>(&mut self, future: F) -> tokio::task::JoinHandle<()>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let node_id = self.node_id;
        let ui_sender = self.ui_sender.clone();
        let tracker = self.task_tracker.clone();

        let handle = tokio::spawn(async move {
            let output = future.await;
            if TypeId::of::<F::Output>() != TypeId::of::<()>() {
                if let Some(sender) = ui_sender {
                    let boxed: Box<dyn std::any::Any + Send> = Box::new(output);
                    let _ = sender.send(node_id, boxed);
                }
            }
        });

        if let Some(t) = &tracker {
            t.register(node_id, handle.abort_handle());
        }

        handle
    }

    /// Dispatches a typed [`Action`] asynchronously on the Tokio runtime and delivers the
    /// mapped [`Component::Message`] back to this component's [`NodeId`] on the UI thread
    /// (**RFC-0002 §6.2**).
    ///
    /// Executes [`ActionDispatcher::dispatch`] against a cloned [`Arc<AppContext>`], so
    /// [`Validate::validate`](crate::action::Validate::validate) always runs before
    /// [`Action::execute`]. The spawned task is registered with the runtime's [`TaskTracker`]
    /// and is automatically aborted if this component unmounts before completion; any in-flight
    /// message targeting an unmounted generation is safely discarded on the UI thread.
    ///
    /// Use [`ComponentContext::dispatch_with`] when `map_result` needs to capture local state.
    pub fn dispatch<A: Action>(
        &mut self,
        input: A::Input,
        map_result: fn(Result<A::Output, AppError>) -> C::Message,
    ) -> tokio::task::JoinHandle<()>
    where
        C::Message: Send + 'static,
    {
        self.dispatch_with::<A, _>(input, map_result)
    }

    /// Closure-capturing counterpart to [`ComponentContext::dispatch`] (**RFC-0002 §6.2**).
    ///
    /// Accepts any `FnOnce(Result<A::Output, AppError>) -> C::Message + Send + 'static` mapper
    /// so callers can attach request metadata (such as a row ID or correlation token) to the
    /// delivered component message.
    pub fn dispatch_with<A: Action, F>(
        &mut self,
        input: A::Input,
        map_result: F,
    ) -> tokio::task::JoinHandle<()>
    where
        F: FnOnce(Result<A::Output, AppError>) -> C::Message + Send + 'static,
        C::Message: Send + 'static,
    {
        let node_id = self.node_id;
        let app_ctx = self
            .app_context()
            .unwrap_or_else(|| Arc::new(AppContext::new()));
        let ui_sender = self.ui_sender.clone();
        let tracker = self.task_tracker.clone();

        let handle = tokio::spawn(async move {
            let result = ActionDispatcher::dispatch::<A>(&app_ctx, input).await;
            let msg = map_result(result);
            if let Some(sender) = ui_sender {
                let _ = sender.send_typed(node_id, msg);
            }
        });

        if let Some(t) = &tracker {
            t.register(node_id, handle.abort_handle());
        }

        handle
    }
}

impl<C: ?Sized> fmt::Debug for ComponentContext<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComponentContext")
            .field("node_id", &self.node_id)
            .field("is_invalidated", &self.is_invalidated())
            .field("has_arena", &self.arena.is_some())
            .field("has_ui_sender", &self.ui_sender.is_some())
            .field("has_app_context", &self.app_context.is_some())
            .field("has_overlays", &self.overlays.is_some())
            .finish()
    }
}

/// Read-only rendering context passed to [`super::Component::render`].
///
/// Exposes the component's [`NodeId`], attached scoped contexts, and allows the component
/// or its children to schedule re-renders if necessary during layout or render evaluation.
pub struct RenderContext<'a, C: ?Sized> {
    node_id: NodeId,
    invalidated: Option<&'a Cell<bool>>,
    message_queue: Option<MessageQueue>,
    arena: Option<&'a Arena>,
    reactive_graph: Option<&'a ReactiveGraph>,
    ui_sender: Option<UiSender>,
    task_tracker: Option<TaskTracker>,
    app_context: Option<Arc<AppContext>>,
    overlays: Option<OverlayHandle>,
    _marker: PhantomData<fn() -> C>,
}

impl<'a, C: ?Sized> RenderContext<'a, C> {
    /// Creates a new [`RenderContext`] bound to a runtime node and an invalidation cell.
    #[inline]
    #[must_use]
    pub fn new(node_id: NodeId, invalidated: &'a Cell<bool>) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: None,
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a new [`RenderContext`] bound to an invalidation cell and a [`MessageQueue`].
    #[inline]
    #[must_use]
    pub fn with_queue(
        node_id: NodeId,
        invalidated: &'a Cell<bool>,
        message_queue: MessageQueue,
    ) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: Some(message_queue),
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a new [`RenderContext`] bound to an invalidation cell and a runtime [`Arena`].
    #[inline]
    #[must_use]
    pub fn with_arena(node_id: NodeId, invalidated: &'a Cell<bool>, arena: &'a Arena) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: arena.message_queue.clone(),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Creates a new [`RenderContext`] bound to an invalidation cell, [`Arena`], and [`MessageQueue`].
    #[inline]
    #[must_use]
    pub fn with_arena_and_queue(
        node_id: NodeId,
        invalidated: &'a Cell<bool>,
        arena: &'a Arena,
        message_queue: MessageQueue,
    ) -> Self {
        Self {
            node_id,
            invalidated: Some(invalidated),
            message_queue: Some(message_queue),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Creates a standalone [`RenderContext`] for testing without an external runtime.
    #[inline]
    #[must_use]
    pub fn for_node(node_id: NodeId) -> RenderContext<'static, C> {
        RenderContext {
            node_id,
            invalidated: None,
            message_queue: None,
            arena: None,
            reactive_graph: None,
            ui_sender: None,
            task_tracker: None,
            app_context: None,
            overlays: None,
            _marker: PhantomData,
        }
    }

    /// Creates a [`RenderContext`] bound to a runtime [`Arena`] without an invalidation cell.
    #[inline]
    #[must_use]
    pub fn for_arena(node_id: NodeId, arena: &'a Arena) -> Self {
        Self {
            node_id,
            invalidated: None,
            message_queue: arena.message_queue.clone(),
            arena: Some(arena),
            reactive_graph: arena.reactive_graph.as_deref(),
            ui_sender: arena.ui_sender.clone(),
            task_tracker: arena.task_tracker.clone(),
            app_context: arena.app_context.clone(),
            overlays: arena.overlay_handle.clone(),
            _marker: PhantomData,
        }
    }

    /// Attaches an active [`ReactiveGraph`] to this rendering context.
    #[inline]
    #[must_use]
    pub fn with_reactive_graph(mut self, reactive_graph: &'a ReactiveGraph) -> Self {
        self.reactive_graph = Some(reactive_graph);
        self
    }

    /// Attaches a [`UiSender`] to this rendering context.
    #[inline]
    #[must_use]
    pub fn with_ui_sender(mut self, sender: UiSender) -> Self {
        self.ui_sender = Some(sender);
        self
    }

    /// Attaches a [`TaskTracker`] to this rendering context.
    #[inline]
    #[must_use]
    pub fn with_task_tracker(mut self, tracker: TaskTracker) -> Self {
        self.task_tracker = Some(tracker);
        self
    }

    /// Attaches a shared [`Arc<AppContext>`] to this rendering context.
    #[inline]
    #[must_use]
    pub fn with_app_context(mut self, app_context: Arc<AppContext>) -> Self {
        self.app_context = Some(app_context);
        self
    }

    /// Attaches a shared [`OverlayHandle`] to this rendering context (**RFC-0001 §9.2**).
    #[inline]
    #[must_use]
    pub fn with_overlays(mut self, overlays: OverlayHandle) -> Self {
        self.overlays = Some(overlays);
        self
    }

    /// Returns a handle to the runtime's [`OverlayManager`](crate::overlays::OverlayManager)
    /// for opening, updating, and closing modal and floating overlays (**RFC-0001 §9.2**).
    #[inline]
    #[must_use]
    pub fn overlays(&self) -> OverlayHandle {
        self.overlays.clone().unwrap_or_default()
    }

    /// Returns the shared [`Arc<AppContext>`] bound to this context (or provided via an
    /// ancestor's scoped context), if any.
    #[inline]
    #[must_use]
    pub fn app_context(&self) -> Option<Arc<AppContext>> {
        self.app_context
            .clone()
            .or_else(|| self.use_context::<Arc<AppContext>>())
    }

    /// Returns the attached [`UiSender`], if any.
    #[inline]
    #[must_use]
    pub fn ui_sender(&self) -> Option<UiSender> {
        self.ui_sender.clone()
    }

    /// Returns the attached [`UiSender`], if any.
    #[inline]
    #[must_use]
    pub fn sender(&self) -> Option<UiSender> {
        self.ui_sender.clone()
    }

    /// Returns the attached [`ReactiveGraph`], if any.
    #[inline]
    #[must_use]
    pub fn reactive_graph(&self) -> Option<&'a ReactiveGraph> {
        self.reactive_graph
    }

    /// Returns the unique [`NodeId`] of the component being rendered.
    #[inline]
    #[must_use]
    pub fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// Marks this component instance as dirty, scheduling it for re-rendering in the next frame.
    #[inline]
    pub fn invalidate(&self) {
        if let Some(cell) = self.invalidated {
            cell.set(true);
        }
        if let Some(graph) = self.reactive_graph {
            graph.mark_node_dirty(self.node_id);
        }
    }

    /// Returns whether this context has been marked dirty for re-rendering.
    #[inline]
    #[must_use]
    pub fn is_invalidated(&self) -> bool {
        self.invalidated.is_some_and(|c| c.get())
    }

    /// Returns `true` if this component instance currently holds keyboard focus
    /// ([`NodeFlags::FOCUSED`](crate::runtime::NodeFlags::FOCUSED)).
    #[inline]
    #[must_use]
    pub fn is_focused(&self) -> bool {
        self.arena
            .and_then(|arena| arena.get(self.node_id))
            .is_some_and(crate::runtime::InstanceNode::is_focused)
    }

    /// Attaches a typed context value to this component's instance node.
    ///
    /// The context is accessible to this component and all its descendants via
    /// [`ComponentContext::use_context`] or [`RenderContext::use_context`] in $O(\text{depth})$.
    pub fn provide_context<T: Clone + 'static>(&self, value: T) {
        if let Some(arena) = self.arena {
            arena.provide_context(self.node_id, value);
        }
    }

    /// Retrieves a cloned context value of type `T` from this node or its nearest ancestor.
    ///
    /// Walks up the tree hierarchy in $O(\text{depth})$ and returns the first matching context
    /// value, supporting subtree shadowing. Returns `None` if no matching context is provided
    /// in the ancestor chain or if this context is not bound to a runtime arena.
    #[must_use]
    pub fn use_context<T: Clone + 'static>(&self) -> Option<T> {
        self.arena.and_then(|arena| arena.use_context(self.node_id))
    }

    /// Retrieves the nearest [`Signal<Theme>`] provided in the ancestor context chain
    /// (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub fn theme_signal(&self) -> Option<Signal<Theme>> {
        self.use_context::<Signal<Theme>>()
    }

    /// Reads the active [`Theme`] from the nearest [`Signal<Theme>`] in context, automatically
    /// subscribing this component to live theme updates during rendering (**RFC-0001 §11.1**).
    ///
    /// Falls back to [`Theme::default`] if no [`Signal<Theme>`] or [`ReactiveGraph`] is bound.
    #[inline]
    #[must_use]
    pub fn theme(&self) -> Theme {
        match (self.theme_signal(), self.reactive_graph) {
            (Some(sig), Some(graph)) => sig.get(graph),
            _ => Theme::default(),
        }
    }

    /// Borrows the active [`Theme`] without cloning via a closure, automatically subscribing
    /// this component to live theme updates during rendering (**RFC-0001 §11.1**).
    ///
    /// Falls back to [`Theme::default`] if no [`Signal<Theme>`] or [`ReactiveGraph`] is bound.
    #[inline]
    pub fn with_theme<R>(&self, f: impl FnOnce(&Theme) -> R) -> R {
        match (self.theme_signal(), self.reactive_graph) {
            (Some(sig), Some(graph)) => sig.with(graph, f),
            _ => f(&Theme::default()),
        }
    }

    /// Re-binds this render context to another component type without changing the underlying state.
    #[inline]
    #[must_use]
    pub fn rebind<NewC: ?Sized>(&self) -> RenderContext<'_, NewC> {
        RenderContext {
            node_id: self.node_id,
            invalidated: self.invalidated,
            message_queue: self.message_queue.clone(),
            arena: self.arena,
            reactive_graph: self.reactive_graph,
            ui_sender: self.ui_sender.clone(),
            task_tracker: self.task_tracker.clone(),
            app_context: self.app_context.clone(),
            overlays: self.overlays.clone(),
            _marker: PhantomData,
        }
    }
}

impl<C: ?Sized> ReactiveContext for RenderContext<'_, C> {
    #[inline]
    fn reactive_graph(&self) -> &ReactiveGraph {
        self.reactive_graph
            .expect("RenderContext has no active ReactiveGraph bound")
    }
}

impl<C: Component> RenderContext<'_, C> {
    /// Creates a callback that sends a message to this component's `update` method.
    ///
    /// Useful for passing event callbacks to child components created during `render`.
    #[must_use]
    pub fn callback<In: 'static>(&self, f: impl Fn(In) -> C::Message + 'static) -> Callback<In> {
        let target = self.node_id;
        let queue = self.message_queue.clone();
        Callback::new(move |input: In| {
            if let Some(q) = &queue {
                let msg = f(input);
                q.push_typed(target, msg);
            }
        })
    }

    /// Spawns an asynchronous Tokio background task scoped to this component instance.
    pub fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<()>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let node_id = self.node_id;
        let ui_sender = self.ui_sender.clone();
        let tracker = self.task_tracker.clone();

        let handle = tokio::spawn(async move {
            let output = future.await;
            if TypeId::of::<F::Output>() != TypeId::of::<()>() {
                if let Some(sender) = ui_sender {
                    let boxed: Box<dyn std::any::Any + Send> = Box::new(output);
                    let _ = sender.send(node_id, boxed);
                }
            }
        });

        if let Some(t) = &tracker {
            t.register(node_id, handle.abort_handle());
        }

        handle
    }
}

impl<C: ?Sized> fmt::Debug for RenderContext<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderContext")
            .field("node_id", &self.node_id)
            .field("is_invalidated", &self.is_invalidated())
            .field("has_arena", &self.arena.is_some())
            .field("has_ui_sender", &self.ui_sender.is_some())
            .field("has_app_context", &self.app_context.is_some())
            .field("has_overlays", &self.overlays.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    struct Dummy;

    fn test_node_id() -> NodeId {
        NodeId::new(42, NonZeroU32::new(1).expect("non-zero"))
    }

    #[test]
    fn component_context_invalidation() {
        let flag = Cell::new(false);
        let id = test_node_id();
        let mut ctx = ComponentContext::<Dummy>::new(id, &flag);

        assert_eq!(ctx.node_id(), id);
        assert!(!ctx.is_invalidated());

        ctx.invalidate();
        assert!(ctx.is_invalidated());
        assert!(flag.get());
    }

    #[test]
    fn render_context_invalidation() {
        let flag = Cell::new(false);
        let id = test_node_id();
        let ctx = RenderContext::<Dummy>::new(id, &flag);

        assert_eq!(ctx.node_id(), id);
        assert!(!ctx.is_invalidated());

        ctx.invalidate();
        assert!(ctx.is_invalidated());
        assert!(flag.get());
    }

    #[test]
    fn standalone_context_without_cell() {
        let id = test_node_id();
        let mut comp_ctx = ComponentContext::<Dummy>::for_node(id);
        assert_eq!(comp_ctx.node_id(), id);
        assert!(!comp_ctx.is_invalidated());
        comp_ctx.invalidate();
        assert!(!comp_ctx.is_invalidated());

        let render_ctx = RenderContext::<Dummy>::for_node(id);
        assert_eq!(render_ctx.node_id(), id);
        assert!(!render_ctx.is_invalidated());
        render_ctx.invalidate();
        assert!(!render_ctx.is_invalidated());
    }

    #[test]
    fn context_rebind_preserves_identity_and_invalidation() {
        struct OtherComponent;

        let flag = Cell::new(false);
        let id = test_node_id();

        // 1. ComponentContext rebind
        let mut comp_ctx = ComponentContext::<Dummy>::new(id, &flag);
        assert_eq!(comp_ctx.node_id(), id);
        {
            let mut rebound = comp_ctx.rebind::<OtherComponent>();
            assert_eq!(rebound.node_id(), id);
            assert!(!rebound.is_invalidated());
            rebound.invalidate();
            assert!(rebound.is_invalidated());
        }
        assert!(comp_ctx.is_invalidated());
        assert!(flag.get());

        // 2. RenderContext rebind
        let render_flag = Cell::new(false);
        let render_ctx = RenderContext::<Dummy>::new(id, &render_flag);
        assert_eq!(render_ctx.node_id(), id);
        {
            let rebound_render = render_ctx.rebind::<OtherComponent>();
            assert_eq!(rebound_render.node_id(), id);
            assert!(!rebound_render.is_invalidated());
            rebound_render.invalidate();
            assert!(rebound_render.is_invalidated());
        }
        assert!(render_ctx.is_invalidated());
        assert!(render_flag.get());
    }

    #[test]
    fn context_provisioning_and_lookup() {
        use crate::id::NodeKey;
        use crate::runtime::arena::InstanceNode;

        #[derive(Clone, PartialEq, Debug)]
        struct MyTheme(String);

        let mut arena = Arena::new();
        let root_id = arena.allocate(|id| {
            InstanceNode::placeholder(
                id,
                None,
                0,
                NodeKey::Positional { scope: 0, index: 0 },
                std::any::TypeId::of::<Dummy>(),
            )
        });
        let child_id = arena.allocate(|id| {
            InstanceNode::placeholder(
                id,
                Some(root_id),
                1,
                NodeKey::Positional { scope: 0, index: 1 },
                std::any::TypeId::of::<Dummy>(),
            )
        });

        let root_ctx = ComponentContext::<Dummy>::for_arena(root_id, &arena);
        root_ctx.provide_context(MyTheme("nord".to_string()));

        let child_ctx = ComponentContext::<Dummy>::for_arena(child_id, &arena);
        assert_eq!(
            child_ctx.use_context::<MyTheme>(),
            Some(MyTheme("nord".to_string()))
        );

        let child_render = RenderContext::<Dummy>::for_arena(child_id, &arena);
        assert_eq!(
            child_render.use_context::<MyTheme>(),
            Some(MyTheme("nord".to_string()))
        );
        assert_eq!(child_render.use_context::<i32>(), None);
    }
}
