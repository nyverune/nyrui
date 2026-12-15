//! Typed history-stack router with `BeforeLeave` guards, focus restoration, and `keep_alive`
//! subtree suspension (**RFC-0001 §11.4**).

use super::guard::{
    BeforeLeave, GuardId, NavigationContext, NavigationDecision, NavigationKind, NavigationOutcome,
};
use super::routable::Routable;
use crate::id::NodeId;
use crate::layout::Stack;
use crate::node::{ComponentDescriptor, UiNode};
use crate::reactivity::{ReactiveGraph, Signal};
use crate::runtime::arena::{Arena, NodeFlags};
use crate::runtime::engine::Runtime;
use crate::runtime::reconcile::{flatten_ui_nodes, mount_node, unmount_subtree};

use std::fmt;
use std::num::NonZeroU64;
use std::rc::Rc;

/// A single entry on [`Router`]'s navigation history stack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryEntry<R> {
    /// Route value stored at this history position.
    pub route: R,
    /// Last focused [`NodeId`] captured on the base focus layer before leaving this entry,
    /// restored automatically when returning via `back()` / `forward()` (if still mounted).
    pub saved_focus: Option<NodeId>,
}

impl<R> HistoryEntry<R> {
    /// Creates a new [`HistoryEntry`] for `route` with no saved focus.
    #[inline]
    #[must_use]
    pub const fn new(route: R) -> Self {
        Self {
            route,
            saved_focus: None,
        }
    }
}

#[derive(Clone, Debug)]
struct MountedRoute<R> {
    route: R,
    root: NodeId,
    history_index: usize,
}

#[derive(Clone, Debug)]
struct KeepAliveEntry<R> {
    route: R,
    root: NodeId,
    last_focus: Option<NodeId>,
}

struct GuardEntry<R> {
    id: GuardId,
    scoped_route: Option<R>,
    guard: Box<dyn BeforeLeave<R>>,
}

struct BoundRouteSignal<R: 'static> {
    signal: Signal<R>,
    graph: Rc<ReactiveGraph>,
}

/// Typed view router managing history navigation, [`BeforeLeave`] guards, focus restoration,
/// and `keep_alive` subtree retention (**RFC-0001 §11.4**).
///
/// # Lifecycle Model
///
/// - **History Operations (`push`, `replace`, `back`, `forward`):** Synchronously evaluate
///   registered [`BeforeLeave`] guards and update the history stack, returning a
///   [`NavigationOutcome`].
/// - **Arena Synchronization (`mount`, `sync`, or `navigate_*`):** Reconciles the active
///   [`Runtime`] arena tree with `self.current()`:
///   - Outgoing routes with [`Routable::keep_alive`] returning `false` (default) are unmounted
///     via [`unmount_subtree`].
///   - Outgoing routes with [`Routable::keep_alive`] returning `true` remain mounted in the
///     [`Arena`] with [`NodeFlags::SUSPENDED`] applied across their subtree so rendering,
///     focus, and event dispatch are suspended while all component state is retained.
///   - Returning to a `keep_alive` route clears [`NodeFlags::SUSPENDED`], enqueues any nodes
///     dirtied by reactive signals while hidden, and restores focus (`on_focus`) to the saved
///     [`NodeId`] (if still mounted).
///
/// # Example
///
/// ```rust
/// use nyrui_core::node::UiNode;
/// use nyrui_core::router::{NavigationDecision, Routable, Router};
///
/// #[derive(Clone, Debug, PartialEq, Eq)]
/// enum Route {
///     List,
///     Edit,
///     Settings,
/// }
///
/// impl Routable for Route {
///     fn render(&self) -> UiNode {
///         match self {
///             Self::List => UiNode::text("List"),
///             Self::Edit => UiNode::text("Edit"),
///             Self::Settings => UiNode::text("Settings"),
///         }
///     }
///
///     fn keep_alive(&self) -> bool {
///         matches!(self, Self::List)
///     }
/// }
///
/// let mut router = Router::new(Route::List);
/// assert!(router.push(Route::Edit).is_navigated());
/// assert_eq!(router.current(), &Route::Edit);
/// assert!(router.back().is_navigated());
/// assert_eq!(router.current(), &Route::List);
/// assert!(router.forward().is_navigated());
/// assert_eq!(router.current(), &Route::Edit);
/// ```
pub struct Router<R: Routable> {
    history: Vec<HistoryEntry<R>>,
    cursor: usize,
    max_history: Option<usize>,
    mounted: Option<MountedRoute<R>>,
    keep_alive: Vec<KeepAliveEntry<R>>,
    guards: Vec<GuardEntry<R>>,
    next_guard_id: u64,
    bound_signal: Option<BoundRouteSignal<R>>,
}

impl<R: Routable> Router<R> {
    /// Creates a new [`Router`] positioned at `initial` with an unbounded history stack.
    #[inline]
    #[must_use]
    pub fn new(initial: R) -> Self {
        Self {
            history: vec![HistoryEntry::new(initial)],
            cursor: 0,
            max_history: None,
            mounted: None,
            keep_alive: Vec::new(),
            guards: Vec::new(),
            next_guard_id: 1,
            bound_signal: None,
        }
    }

    /// Creates a new [`Router`] positioned at `initial` with history capped to at most
    /// `max_history` entries (clamped to at least `1`).
    #[inline]
    #[must_use]
    pub fn with_max_history(initial: R, max_history: usize) -> Self {
        Self {
            history: vec![HistoryEntry::new(initial)],
            cursor: 0,
            max_history: Some(max_history.max(1)),
            mounted: None,
            keep_alive: Vec::new(),
            guards: Vec::new(),
            next_guard_id: 1,
            bound_signal: None,
        }
    }

    /// Returns a reference to the currently active route.
    #[inline]
    #[must_use]
    pub fn current(&self) -> &R {
        &self.history[self.cursor].route
    }

    /// Returns the full history stack slice (oldest first).
    #[inline]
    #[must_use]
    pub fn history(&self) -> &[HistoryEntry<R>] {
        &self.history
    }

    /// Returns an iterator over all route values in the history stack (oldest first).
    #[inline]
    pub fn history_routes(&self) -> impl Iterator<Item = &R> {
        self.history.iter().map(|entry| &entry.route)
    }

    /// Returns the zero-based index of the active route within [`Router::history`].
    #[inline]
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns the total number of entries currently on the history stack (always `>= 1`).
    #[inline]
    #[must_use]
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Returns `true` if [`Router::back`] has a previous history entry to navigate to.
    #[inline]
    #[must_use]
    pub const fn can_back(&self) -> bool {
        self.cursor > 0
    }

    /// Returns `true` if [`Router::forward`] has a subsequent history entry to navigate to.
    #[inline]
    #[must_use]
    pub fn can_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    /// Returns the mounted root [`NodeId`] of the currently active route, if synced with a
    /// [`Runtime`].
    #[inline]
    #[must_use]
    pub fn active_root(&self) -> Option<NodeId> {
        self.mounted.as_ref().map(|m| m.root)
    }

    /// Returns the retained root [`NodeId`] for a suspended `keep_alive` route, if cached.
    #[inline]
    #[must_use]
    pub fn keep_alive_root(&self, route: &R) -> Option<NodeId> {
        self.keep_alive
            .iter()
            .find(|entry| &entry.route == route)
            .map(|entry| entry.root)
    }

    /// Returns `true` if `route` currently has a suspended `keep_alive` subtree retained in
    /// the cache.
    #[inline]
    #[must_use]
    pub fn is_kept_alive(&self, route: &R) -> bool {
        self.keep_alive_root(route).is_some()
    }

    /// Returns the number of inactive `keep_alive` route subtrees currently retained.
    #[inline]
    #[must_use]
    pub fn keep_alive_len(&self) -> usize {
        self.keep_alive.len()
    }

    /// Returns `true` if [`Router::sync`] needs to mount, resume, or switch the active route
    /// subtree in the [`Runtime`].
    #[inline]
    #[must_use]
    pub fn needs_sync(&self) -> bool {
        match &self.mounted {
            None => true,
            Some(m) => &m.route != self.current(),
        }
    }

    /// Creates and binds a reactive [`Signal<R>`] in `runtime`'s [`ReactiveGraph`] that
    /// automatically updates whenever navigation changes the active route.
    pub fn bind_signal(&mut self, runtime: &Runtime) -> Signal<R> {
        let signal = runtime.reactive_graph.create_signal(self.current().clone());
        self.bound_signal = Some(BoundRouteSignal {
            signal,
            graph: runtime.reactive_graph.clone(),
        });
        signal
    }

    /// Returns the bound reactive [`Signal<R>`], if [`Router::bind_signal`] was called.
    #[inline]
    #[must_use]
    pub fn signal(&self) -> Option<Signal<R>> {
        self.bound_signal.as_ref().map(|b| b.signal)
    }

    // -------------------------------------------------------------------------
    // Navigation Guards (`BeforeLeave`)
    // -------------------------------------------------------------------------

    /// Registers a global [`BeforeLeave`] navigation guard invoked before leaving any active
    /// route (**RFC-0001 §11.4**).
    ///
    /// Guards run in registration order; the first guard returning a cancel decision aborts
    /// navigation immediately.
    pub fn add_before_leave(&mut self, guard: impl BeforeLeave<R>) -> GuardId {
        let id = self.alloc_guard_id();
        self.guards.push(GuardEntry {
            id,
            scoped_route: None,
            guard: Box::new(guard),
        });
        id
    }

    /// Registers a [`BeforeLeave`] guard scoped to a specific `route`, invoked only when
    /// navigating away from `route`.
    pub fn add_before_leave_for(&mut self, route: R, guard: impl BeforeLeave<R>) -> GuardId {
        let id = self.alloc_guard_id();
        self.guards.push(GuardEntry {
            id,
            scoped_route: Some(route),
            guard: Box::new(guard),
        });
        id
    }

    /// Registers a closure-based global [`BeforeLeave`] navigation guard with automatic
    /// closure parameter type inference (**RFC-0001 §11.4**).
    #[inline]
    pub fn before_leave<F>(&mut self, guard: F) -> GuardId
    where
        F: Fn(&NavigationContext<'_, R>) -> NavigationDecision + 'static,
    {
        self.add_before_leave(guard)
    }

    /// Registers a closure-based [`BeforeLeave`] guard scoped to a specific `route`, with
    /// automatic closure parameter type inference.
    #[inline]
    pub fn before_leave_for<F>(&mut self, route: R, guard: F) -> GuardId
    where
        F: Fn(&NavigationContext<'_, R>) -> NavigationDecision + 'static,
    {
        self.add_before_leave_for(route, guard)
    }

    /// Unregisters a previously registered [`BeforeLeave`] guard by its [`GuardId`].
    ///
    /// Returns `true` if the guard was found and removed.
    pub fn remove_before_leave(&mut self, id: GuardId) -> bool {
        let Some(idx) = self.guards.iter().position(|g| g.id == id) else {
            return false;
        };
        self.guards.remove(idx);
        true
    }

    /// Removes all registered [`BeforeLeave`] navigation guards.
    pub fn clear_before_leave(&mut self) {
        self.guards.clear();
    }

    /// Returns the number of registered [`BeforeLeave`] guards.
    #[inline]
    #[must_use]
    pub fn guard_count(&self) -> usize {
        self.guards.len()
    }

    // -------------------------------------------------------------------------
    // History Stack Navigation (`push`, `replace`, `back`, `forward`)
    // -------------------------------------------------------------------------

    /// Pushes `route` onto the history stack, truncating any forward entries ahead of the
    /// current cursor (**RFC-0001 §11.4**).
    ///
    /// - Returns [`NavigationOutcome::Unchanged`] if `route` equals the currently active route.
    /// - Evaluates all applicable [`BeforeLeave`] guards before mutating history; returns
    ///   [`NavigationOutcome::Cancelled`] if any guard cancels.
    pub fn push(&mut self, route: R) -> NavigationOutcome {
        if self.current() == &route {
            return NavigationOutcome::Unchanged;
        }

        if let Some(cancelled) = self.run_before_leave_guards(&route, NavigationKind::Push) {
            return cancelled;
        }

        let resumed_from_keep_alive = self.is_kept_alive(&route);

        self.history.truncate(self.cursor + 1);
        self.history.push(HistoryEntry::new(route));
        self.cursor += 1;

        if let Some(cap) = self.max_history {
            if self.history.len() > cap {
                let overflow = self.history.len() - cap;
                self.history.drain(0..overflow);
                self.cursor = self.cursor.saturating_sub(overflow);
                if let Some(mounted) = &mut self.mounted {
                    mounted.history_index = mounted.history_index.saturating_sub(overflow);
                }
            }
        }

        self.notify_signal();
        NavigationOutcome::Navigated {
            resumed_from_keep_alive,
        }
    }

    /// Replaces the currently active history entry in place with `route` (**RFC-0001 §11.4**).
    ///
    /// - Returns [`NavigationOutcome::Unchanged`] if `route` equals the currently active route.
    /// - Evaluates all applicable [`BeforeLeave`] guards before replacing; returns
    ///   [`NavigationOutcome::Cancelled`] if any guard cancels.
    pub fn replace(&mut self, route: R) -> NavigationOutcome {
        if self.current() == &route {
            return NavigationOutcome::Unchanged;
        }

        if let Some(cancelled) = self.run_before_leave_guards(&route, NavigationKind::Replace) {
            return cancelled;
        }

        let resumed_from_keep_alive = self.is_kept_alive(&route);
        self.history[self.cursor] = HistoryEntry::new(route);
        self.notify_signal();

        NavigationOutcome::Navigated {
            resumed_from_keep_alive,
        }
    }

    /// Navigates backward one entry in the history stack (**RFC-0001 §11.4**).
    ///
    /// - Returns [`NavigationOutcome::Unchanged`] when already at the oldest history entry.
    /// - Evaluates all applicable [`BeforeLeave`] guards before stepping back; returns
    ///   [`NavigationOutcome::Cancelled`] if any guard cancels.
    pub fn back(&mut self) -> NavigationOutcome {
        if !self.can_back() {
            return NavigationOutcome::Unchanged;
        }

        let target = self.history[self.cursor - 1].route.clone();
        if let Some(cancelled) = self.run_before_leave_guards(&target, NavigationKind::Back) {
            return cancelled;
        }

        let resumed_from_keep_alive = self.is_kept_alive(&target);
        self.cursor -= 1;
        self.notify_signal();

        NavigationOutcome::Navigated {
            resumed_from_keep_alive,
        }
    }

    /// Navigates forward one entry in the history stack (**RFC-0001 §11.4**).
    ///
    /// - Returns [`NavigationOutcome::Unchanged`] when already at the newest history entry.
    /// - Evaluates all applicable [`BeforeLeave`] guards before stepping forward; returns
    ///   [`NavigationOutcome::Cancelled`] if any guard cancels.
    pub fn forward(&mut self) -> NavigationOutcome {
        if !self.can_forward() {
            return NavigationOutcome::Unchanged;
        }

        let target = self.history[self.cursor + 1].route.clone();
        if let Some(cancelled) = self.run_before_leave_guards(&target, NavigationKind::Forward) {
            return cancelled;
        }

        let resumed_from_keep_alive = self.is_kept_alive(&target);
        self.cursor += 1;
        self.notify_signal();

        NavigationOutcome::Navigated {
            resumed_from_keep_alive,
        }
    }

    // -------------------------------------------------------------------------
    // Runtime & Arena Lifecycle Synchronization (`keep_alive`, Focus Restore)
    // -------------------------------------------------------------------------

    /// Mounts the current route into `runtime` (or synchronizes if already mounted) and
    /// returns the active route's root [`NodeId`].
    #[inline]
    pub fn mount(&mut self, runtime: &mut Runtime) -> NodeId {
        self.sync(runtime)
    }

    /// Synchronizes `runtime`'s arena, focus manager, and scheduler with `self.current()`,
    /// returning the active route's root [`NodeId`] (**RFC-0001 §11.4**).
    ///
    /// - If the active route is already mounted and current, returns its [`NodeId`] without
    ///   re-mounting.
    /// - Outgoing routes with `keep_alive() == true` stay mounted in `runtime.arena` with
    ///   [`NodeFlags::SUSPENDED`] set on their subtree; non-`keep_alive` routes are unmounted.
    /// - Incoming routes present in the `keep_alive` cache resume their retained subtree
    ///   (clearing [`NodeFlags::SUSPENDED`] and scheduling any nodes dirtied while hidden)
    ///   and restore focus (`on_focus`) to their saved [`NodeId`] if still mounted.
    pub fn sync(&mut self, runtime: &mut Runtime) -> NodeId {
        let target_route = self.current().clone();

        if let Some(mounted) = &mut self.mounted {
            if mounted.route == target_route && runtime.arena.contains(mounted.root) {
                mounted.history_index = self.cursor;
                return mounted.root;
            }
        }

        // 1. Deactivate or unmount the outgoing route subtree, saving its base focus target.
        if let Some(old_mounted) = self.mounted.take() {
            let captured_focus = runtime.focus.stack()[0].active_focus();

            if let Some(entry) = self.history.get_mut(old_mounted.history_index) {
                if entry.route == old_mounted.route {
                    entry.saved_focus = captured_focus;
                }
            }

            // Blur active base focus cleanly before suspending or unmounting the outgoing tree.
            if runtime.focus.depth() == 1 && captured_focus.is_some() {
                runtime.blur_focus();
            }

            if runtime.arena.contains(old_mounted.root) {
                if old_mounted.route.keep_alive() {
                    set_suspended_subtree(&mut runtime.arena, old_mounted.root, true);
                    self.store_keep_alive(old_mounted.route, old_mounted.root, captured_focus);
                } else {
                    unmount_subtree(&mut runtime.arena, old_mounted.root, &runtime.dirty_cell);
                    runtime.events.prune_unmounted_listeners(&runtime.arena);
                }
            }
        }

        // 2. Resume cached `keep_alive` subtree or freshly mount the incoming route.
        let cached = self.take_keep_alive(&target_route);
        let (new_root, fallback_focus) = match cached {
            Some(entry) if runtime.arena.contains(entry.root) => {
                set_suspended_subtree(&mut runtime.arena, entry.root, false);
                enqueue_dirty_resumed_subtree(runtime, entry.root);
                (entry.root, entry.last_focus)
            }
            _ => {
                let descriptor = ui_node_into_root_descriptor(target_route.render());
                let root = mount_node(&mut runtime.arena, None, 0, descriptor, &runtime.dirty_cell);
                (root, None)
            }
        };

        // 3. Bind the active route root to the base FocusContext and restore saved focus.
        runtime.focus.set_base_root(Some(new_root));
        let target_focus = self.history[self.cursor].saved_focus.or(fallback_focus);

        if runtime.focus.depth() == 1 {
            runtime.focus.rebuild_focusables(&runtime.arena);
            if let Some(saved_id) = target_focus {
                let _ = runtime.focus_node(saved_id);
            }
        } else {
            // An overlay modal is currently trapping focus above the base layer; refresh base
            // focus metadata silently without disturbing the active modal focus.
            runtime.focus.sync(&mut runtime.arena, &runtime.dirty_cell);
        }

        runtime.dirty_cell.set(true);
        self.mounted = Some(MountedRoute {
            route: target_route,
            root: new_root,
            history_index: self.cursor,
        });

        new_root
    }

    /// Convenience helper calling [`Router::push`] followed immediately by [`Router::sync`]
    /// if navigation succeeded.
    pub fn navigate_push(&mut self, runtime: &mut Runtime, route: R) -> NavigationOutcome {
        let outcome = self.push(route);
        if outcome.is_navigated() {
            self.sync(runtime);
        }
        outcome
    }

    /// Convenience helper calling [`Router::replace`] followed immediately by [`Router::sync`]
    /// if navigation succeeded.
    pub fn navigate_replace(&mut self, runtime: &mut Runtime, route: R) -> NavigationOutcome {
        let outcome = self.replace(route);
        if outcome.is_navigated() {
            self.sync(runtime);
        }
        outcome
    }

    /// Convenience helper calling [`Router::back`] followed immediately by [`Router::sync`]
    /// if navigation succeeded.
    pub fn navigate_back(&mut self, runtime: &mut Runtime) -> NavigationOutcome {
        let outcome = self.back();
        if outcome.is_navigated() {
            self.sync(runtime);
        }
        outcome
    }

    /// Convenience helper calling [`Router::forward`] followed immediately by [`Router::sync`]
    /// if navigation succeeded.
    pub fn navigate_forward(&mut self, runtime: &mut Runtime) -> NavigationOutcome {
        let outcome = self.forward();
        if outcome.is_navigated() {
            self.sync(runtime);
        }
        outcome
    }

    /// Explicitly evicts and unmounts a suspended `keep_alive` route subtree from `runtime`.
    ///
    /// Returns `true` if a cached subtree matching `route` was found and unmounted.
    pub fn evict_keep_alive(&mut self, runtime: &mut Runtime, route: &R) -> bool {
        let Some(entry) = self.take_keep_alive(route) else {
            return false;
        };
        if runtime.arena.contains(entry.root) {
            unmount_subtree(&mut runtime.arena, entry.root, &runtime.dirty_cell);
            runtime.events.prune_unmounted_listeners(&runtime.arena);
        }
        true
    }

    /// Evicts and unmounts all suspended `keep_alive` route subtrees from `runtime`,
    /// returning the number of evicted routes.
    pub fn clear_keep_alive(&mut self, runtime: &mut Runtime) -> usize {
        let entries = std::mem::take(&mut self.keep_alive);
        let count = entries.len();
        for entry in entries {
            if runtime.arena.contains(entry.root) {
                unmount_subtree(&mut runtime.arena, entry.root, &runtime.dirty_cell);
            }
        }
        if count > 0 {
            runtime.events.prune_unmounted_listeners(&runtime.arena);
        }
        count
    }

    /// Unmounts both the currently active route and all suspended `keep_alive` routes from
    /// `runtime`, resetting router mount state.
    pub fn unmount(&mut self, runtime: &mut Runtime) {
        if let Some(active) = self.mounted.take() {
            if runtime.arena.contains(active.root) {
                unmount_subtree(&mut runtime.arena, active.root, &runtime.dirty_cell);
            }
        }
        self.clear_keep_alive(runtime);
        runtime.focus.set_base_root(None);
        runtime.focus.sync(&mut runtime.arena, &runtime.dirty_cell);
        runtime.events.prune_unmounted_listeners(&runtime.arena);
    }

    // -------------------------------------------------------------------------
    // Internal Helpers
    // -------------------------------------------------------------------------

    fn alloc_guard_id(&mut self) -> GuardId {
        let raw = self.next_guard_id;
        self.next_guard_id = self
            .next_guard_id
            .checked_add(1)
            .expect("GuardId counter overflow");
        GuardId::new(NonZeroU64::new(raw).expect("GuardId counter starts at 1"))
    }

    fn run_before_leave_guards(&self, to: &R, kind: NavigationKind) -> Option<NavigationOutcome> {
        let from = self.current();
        let ctx = NavigationContext { from, to, kind };

        for entry in &self.guards {
            if let Some(scoped) = &entry.scoped_route {
                if scoped != from {
                    continue;
                }
            }
            match entry.guard.before_leave(&ctx) {
                NavigationDecision::Allow => {}
                NavigationDecision::Cancel => {
                    return Some(NavigationOutcome::Cancelled {
                        guard_id: entry.id,
                        reason: None,
                    });
                }
                NavigationDecision::CancelWithReason(reason) => {
                    return Some(NavigationOutcome::Cancelled {
                        guard_id: entry.id,
                        reason: Some(reason),
                    });
                }
            }
        }

        None
    }

    fn store_keep_alive(&mut self, route: R, root: NodeId, last_focus: Option<NodeId>) {
        if let Some(existing) = self.keep_alive.iter_mut().find(|e| e.route == route) {
            existing.root = root;
            existing.last_focus = last_focus;
        } else {
            self.keep_alive.push(KeepAliveEntry {
                route,
                root,
                last_focus,
            });
        }
    }

    fn take_keep_alive(&mut self, route: &R) -> Option<KeepAliveEntry<R>> {
        let idx = self.keep_alive.iter().position(|e| &e.route == route)?;
        Some(self.keep_alive.remove(idx))
    }

    fn notify_signal(&self) {
        if let Some(bound) = &self.bound_signal {
            bound.signal.set(&bound.graph, self.current().clone());
        }
    }
}

impl<R: Routable + fmt::Debug> fmt::Debug for Router<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Router")
            .field("current", self.current())
            .field("cursor", &self.cursor)
            .field("history_len", &self.history.len())
            .field("mounted", &self.mounted)
            .field("keep_alive_len", &self.keep_alive.len())
            .field("guard_count", &self.guards.len())
            .finish()
    }
}

/// Recursively sets or clears [`NodeFlags::SUSPENDED`] on `root` and all descendants.
fn set_suspended_subtree(arena: &mut Arena, root: NodeId, suspended: bool) {
    let children = match arena.get_mut(root) {
        Some(node) => {
            node.flags.set(NodeFlags::SUSPENDED, suspended);
            node.children.clone()
        }
        None => return,
    };

    for child in children {
        set_suspended_subtree(arena, child, suspended);
    }
}

/// Recursively re-enqueues any component instances in `root`'s subtree that became
/// [`NodeFlags::DIRTY`] while suspended so they re-render on the next `runtime.flush()`.
fn enqueue_dirty_resumed_subtree(runtime: &mut Runtime, root: NodeId) {
    let (is_dirty_component, children) = match runtime.arena.get(root) {
        Some(node) => (
            node.flags.contains(NodeFlags::DIRTY) && node.instance.is_some(),
            node.children.clone(),
        ),
        None => return,
    };

    if is_dirty_component {
        runtime.scheduler.enqueue(&runtime.arena, root);
        runtime.dirty_cell.set(true);
    }

    for child in children {
        enqueue_dirty_resumed_subtree(runtime, child);
    }
}

/// Converts any [`UiNode`] into a single root [`ComponentDescriptor`] mountable in [`Arena`].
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::{Component, ComponentContext, RenderContext, ShouldRender};
    use crate::props::Props;
    use std::cell::Cell;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum TestRoute {
        Home,
        Form,
        Detail { id: u64 },
        Settings,
    }

    #[derive(Clone)]
    struct CounterViewProps {
        label: &'static str,
        value: Rc<Cell<usize>>,
    }

    impl Props for CounterViewProps {}

    struct CounterView {
        count: usize,
        shared: Rc<Cell<usize>>,
    }

    impl Component for CounterView {
        type Props = CounterViewProps;
        type Message = usize;

        fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self {
                count: props.value.get(),
                shared: props.value.clone(),
            }
        }

        fn update(
            &mut self,
            delta: Self::Message,
            _ctx: &mut ComponentContext<Self>,
        ) -> ShouldRender {
            self.count += delta;
            self.shared.set(self.count);
            ShouldRender::Yes
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            UiNode::text(format!("{}:{}", props.label, self.count))
        }
    }

    impl Routable for TestRoute {
        fn render(&self) -> UiNode {
            match self {
                Self::Home => UiNode::text("Home"),
                Self::Form => UiNode::text("Form"),
                Self::Detail { id } => UiNode::text(format!("Detail:{id}")),
                Self::Settings => UiNode::text("Settings"),
            }
        }

        fn keep_alive(&self) -> bool {
            matches!(self, Self::Home | Self::Form)
        }
    }

    #[test]
    fn push_replace_back_forward_history_semantics() {
        let mut router = Router::new(TestRoute::Home);
        assert_eq!(router.current(), &TestRoute::Home);
        assert!(!router.can_back());
        assert!(!router.can_forward());
        assert!(router.back().is_unchanged());
        assert!(router.forward().is_unchanged());

        // Pushing the currently active route is a no-op.
        assert!(router.push(TestRoute::Home).is_unchanged());
        assert_eq!(router.history_len(), 1);

        // Push Form -> Detail(1) -> Settings
        assert!(router.push(TestRoute::Form).is_navigated());
        assert!(router.push(TestRoute::Detail { id: 1 }).is_navigated());
        assert!(router.push(TestRoute::Settings).is_navigated());
        assert_eq!(router.cursor(), 3);
        assert_eq!(router.history_len(), 4);
        assert!(router.can_back());
        assert!(!router.can_forward());

        // Back twice -> Form
        assert!(router.back().is_navigated());
        assert_eq!(router.current(), &TestRoute::Detail { id: 1 });
        assert!(router.back().is_navigated());
        assert_eq!(router.current(), &TestRoute::Form);
        assert!(router.can_back());
        assert!(router.can_forward());

        // Forward once -> Detail(1)
        assert!(router.forward().is_navigated());
        assert_eq!(router.current(), &TestRoute::Detail { id: 1 });

        // Replace in place -> Detail(2), preserving surrounding history
        assert!(router.replace(TestRoute::Detail { id: 2 }).is_navigated());
        assert_eq!(router.current(), &TestRoute::Detail { id: 2 });
        assert_eq!(router.history_len(), 4);
        assert!(router.can_forward());

        // Pushing a new route truncates forward history (Settings)
        assert!(router.push(TestRoute::Home).is_navigated());
        assert_eq!(router.history_len(), 4);
        assert!(!router.can_forward());
        let routes: Vec<_> = router.history_routes().cloned().collect();
        assert_eq!(
            routes,
            vec![
                TestRoute::Home,
                TestRoute::Form,
                TestRoute::Detail { id: 2 },
                TestRoute::Home,
            ]
        );
    }

    #[test]
    fn max_history_caps_stack_length() {
        let mut router = Router::with_max_history(TestRoute::Home, 2);
        assert!(router.push(TestRoute::Form).is_navigated());
        assert!(router.push(TestRoute::Settings).is_navigated());

        assert_eq!(router.history_len(), 2);
        assert_eq!(router.cursor(), 1);
        let routes: Vec<_> = router.history_routes().cloned().collect();
        assert_eq!(routes, vec![TestRoute::Form, TestRoute::Settings]);
    }

    #[test]
    fn before_leave_guard_cancels_when_form_is_dirty_and_allows_when_clean() {
        let form_dirty = Rc::new(Cell::new(true));
        let dirty_flag = form_dirty.clone();

        let mut router = Router::new(TestRoute::Home);
        assert!(router.push(TestRoute::Form).is_navigated());

        let guard_id = router.before_leave_for(TestRoute::Form, move |ctx| {
            assert_eq!(ctx.from, &TestRoute::Form);
            if dirty_flag.get() {
                NavigationDecision::cancel_with("Unsaved form changes")
            } else {
                NavigationDecision::Allow
            }
        });

        // While dirty, push, replace, and back are all cancelled without mutating history.
        let cancelled_push = router.push(TestRoute::Settings);
        assert!(cancelled_push.is_cancelled());
        assert_eq!(cancelled_push.cancel_reason(), Some("Unsaved form changes"));
        assert_eq!(
            cancelled_push,
            NavigationOutcome::Cancelled {
                guard_id,
                reason: Some("Unsaved form changes".into()),
            }
        );
        assert_eq!(router.current(), &TestRoute::Form);
        assert_eq!(router.history_len(), 2);

        assert!(router.replace(TestRoute::Settings).is_cancelled());
        assert!(router.back().is_cancelled());
        assert_eq!(router.current(), &TestRoute::Form);

        // Once form is saved (clean), navigation proceeds normally.
        form_dirty.set(false);
        assert!(router.back().is_navigated());
        assert_eq!(router.current(), &TestRoute::Home);

        // Guard can also be removed cleanly.
        assert!(router.remove_before_leave(guard_id));
        assert!(!router.remove_before_leave(guard_id));
        assert_eq!(router.guard_count(), 0);
    }

    #[test]
    fn keep_alive_retains_component_state_while_non_keep_alive_unmounts() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        enum StatefulRoute {
            Kept,
            Transient,
        }

        thread_local! {
            static KEPT_INITIAL: Rc<Cell<usize>> = Rc::new(Cell::new(0));
            static TRANSIENT_INITIAL: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        }

        impl Routable for StatefulRoute {
            fn render(&self) -> UiNode {
                match self {
                    Self::Kept => {
                        let shared = KEPT_INITIAL.with(Rc::clone);
                        UiNode::component_of::<CounterView>(CounterViewProps {
                            label: "kept",
                            value: shared,
                        })
                    }
                    Self::Transient => {
                        let shared = TRANSIENT_INITIAL.with(Rc::clone);
                        UiNode::component_of::<CounterView>(CounterViewProps {
                            label: "transient",
                            value: shared,
                        })
                    }
                }
            }

            fn keep_alive(&self) -> bool {
                matches!(self, Self::Kept)
            }
        }

        KEPT_INITIAL.with(|c| c.set(10));
        TRANSIENT_INITIAL.with(|c| c.set(1));

        let mut runtime = Runtime::new();
        let mut router = Router::new(StatefulRoute::Kept);
        let kept_root = router.mount(&mut runtime);

        // Mutate internal state of `Kept` component to 15.
        runtime.send_message(kept_root, 5usize);
        runtime.flush();
        assert_eq!(KEPT_INITIAL.with(|c| c.get()), 15);

        // Reset initial seed so if `Kept` were remounted fresh it would read 0 instead of 15.
        KEPT_INITIAL.with(|c| c.set(0));

        // Navigate to Transient -> Kept stays mounted & suspended.
        assert!(
            router
                .navigate_push(&mut runtime, StatefulRoute::Transient)
                .is_navigated()
        );
        let transient_root = router.active_root().expect("transient root");
        assert!(runtime.arena.contains(kept_root));
        assert!(router.is_kept_alive(&StatefulRoute::Kept));
        assert!(
            runtime
                .arena
                .get(kept_root)
                .expect("kept_root")
                .flags
                .contains(NodeFlags::SUSPENDED)
        );

        // Mutate Transient component state to 100.
        runtime.send_message(transient_root, 99usize);
        runtime.flush();
        assert_eq!(TRANSIENT_INITIAL.with(|c| c.get()), 100);
        TRANSIENT_INITIAL.with(|c| c.set(1));

        // Navigate back to Kept -> Transient is unmounted; Kept resumes with same NodeId & state!
        let back_outcome = router.navigate_back(&mut runtime);
        assert_eq!(
            back_outcome,
            NavigationOutcome::Navigated {
                resumed_from_keep_alive: true,
            }
        );
        assert!(!runtime.arena.contains(transient_root));
        assert_eq!(router.active_root(), Some(kept_root));
        assert!(
            !runtime
                .arena
                .get(kept_root)
                .expect("kept_root")
                .flags
                .contains(NodeFlags::SUSPENDED)
        );

        // Increment Kept by 2 -> proves internal `self.count` was retained as 15 (15 + 2 = 17)!
        runtime.send_message(kept_root, 2usize);
        runtime.flush();
        assert_eq!(KEPT_INITIAL.with(|c| c.get()), 17);

        // Navigate forward to Transient -> freshly mounted with seed 1 (not 100!).
        let fwd_outcome = router.navigate_forward(&mut runtime);
        assert_eq!(
            fwd_outcome,
            NavigationOutcome::Navigated {
                resumed_from_keep_alive: false,
            }
        );
        let fresh_transient = router.active_root().expect("fresh transient");
        runtime.send_message(fresh_transient, 0usize);
        runtime.flush();
        assert_eq!(TRANSIENT_INITIAL.with(|c| c.get()), 1);
    }
}
