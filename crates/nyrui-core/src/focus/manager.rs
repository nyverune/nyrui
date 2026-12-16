//! Stack-based focus manager implementing Tab traversal, lifecycle transitions,
//! focus trapping, and unmount recovery (**RFC-0001 §9.1 & §9.2**).

use crate::focus::context::{
    FocusAncestor, FocusContext, FocusDirection, FocusError, FocusTransition,
};
use crate::id::NodeId;
use crate::runtime::{Arena, NodeFlags};

use std::cell::Cell;

/// Focus stack and traversal manager coordinating active keyboard focus (**RFC-0001 §9.1**).
///
/// # Invariants
///
/// - The internal stack of [`FocusContext`] layers is never empty; layer `0` represents the
///   base application view, and higher layers represent stacked modal / focus-trapped overlays.
/// - At most one mounted node in the [`Arena`] holds [`NodeFlags::FOCUSED`] at any point
///   (matching the top layer's `active_focus`).
/// - Focus transitions invoke [`Component::on_blur`](crate::component::Component::on_blur) on
///   the outgoing node before invoking [`Component::on_focus`](crate::component::Component::on_focus)
///   on the incoming node.
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::Column;
/// use nyrui_core::node::UiNode;
/// use nyrui_core::runtime::Runtime;
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(
///     Column::new()
///         .child(UiNode::text("Second").focusable(true).tab_index(2))
///         .child(UiNode::text("First").focusable(true).tab_index(1))
///         .child(UiNode::text("Disabled").focusable(true).disabled(true))
///         .into_descriptor(),
/// );
///
/// let children = runtime.arena.get(root).expect("root").children.clone();
/// let t1 = runtime.focus_next();
/// assert_eq!(t1.current, Some(children[1]));
///
/// let t2 = runtime.focus_next();
/// assert_eq!(t2.current, Some(children[0]));
///
/// let t3 = runtime.focus_prev();
/// assert_eq!(t3.current, Some(children[1]));
/// ```
#[derive(Clone, Debug)]
pub struct FocusManager {
    stack: Vec<FocusContext>,
}

impl Default for FocusManager {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl FocusManager {
    /// Creates a new [`FocusManager`] with a single empty base [`FocusContext`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            stack: vec![FocusContext::default()],
        }
    }

    /// Creates a new [`FocusManager`] whose base [`FocusContext`] is rooted at `root`.
    #[inline]
    #[must_use]
    pub fn with_root(root: NodeId) -> Self {
        Self {
            stack: vec![FocusContext::new(Some(root))],
        }
    }

    /// Returns the currently focused [`NodeId`] in the active (top) [`FocusContext`].
    #[inline]
    #[must_use]
    pub fn active_focus(&self) -> Option<NodeId> {
        self.active_context().active_focus
    }

    /// Returns `true` if `id` currently holds active keyboard focus.
    #[inline]
    #[must_use]
    pub fn is_focused(&self, id: NodeId) -> bool {
        self.active_focus() == Some(id)
    }

    /// Returns a reference to the active (top) [`FocusContext`] layer.
    #[inline]
    #[must_use]
    pub fn active_context(&self) -> &FocusContext {
        self.stack
            .last()
            .expect("FocusManager stack invariant: at least one base context always exists")
    }

    /// Returns a mutable reference to the active (top) [`FocusContext`] layer.
    #[inline]
    #[must_use]
    pub fn active_context_mut(&mut self) -> &mut FocusContext {
        self.stack
            .last_mut()
            .expect("FocusManager stack invariant: at least one base context always exists")
    }

    /// Returns all [`FocusContext`] layers from base (`index 0`) to active top.
    #[inline]
    #[must_use]
    pub fn stack(&self) -> &[FocusContext] {
        &self.stack
    }

    /// Returns the number of layers currently on the focus stack (always `>= 1`).
    #[inline]
    #[must_use]
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Returns the ordered slice of focusable [`NodeId`]s in the active [`FocusContext`].
    #[inline]
    #[must_use]
    pub fn focusables(&self) -> &[NodeId] {
        &self.active_context().focusables
    }

    /// Sets or updates the subtree `root` of the active (top) [`FocusContext`].
    #[inline]
    pub fn set_root(&mut self, root: Option<NodeId>) {
        self.active_context_mut().root = root;
    }

    /// Sets or updates the subtree `root` of the base (bottom) [`FocusContext`].
    #[inline]
    pub fn set_base_root(&mut self, root: Option<NodeId>) {
        self.stack[0].root = root;
    }

    /// Explicitly sets the ordered focusables list on the active [`FocusContext`].
    ///
    /// Useful when driving [`FocusManager`] without a single subtree root.
    pub fn set_focusables(&mut self, arena: &Arena, focusables: Vec<NodeId>) {
        let ctx = self.active_context_mut();
        ctx.focusables = focusables;
        refresh_active_metadata(arena, ctx);
    }

    /// Re-collects focusable [`NodeId`]s for the active [`FocusContext`] from its `root`
    /// in `(tab_index, pre_order)` order.
    ///
    /// If the active context has `root == None`, filters its existing `focusables` to
    /// currently eligible nodes and stably orders them by `tab_index`.
    pub fn rebuild_focusables(&mut self, arena: &Arena) {
        let ctx = self.active_context_mut();
        refresh_context_focusables(arena, ctx);
    }

    /// Moves focus explicitly to `target`, firing `on_blur` on any previously focused node
    /// and `on_focus` on `target`.
    ///
    /// Focusing the node that already holds active focus is a no-op and does not re-fire hooks.
    ///
    /// # Errors
    ///
    /// Returns a [`FocusError`] if `target` is unmounted, disabled (or inside a disabled
    /// subtree), not marked [`NodeFlags::FOCUSABLE`], or outside the active context's `root`.
    pub fn focus(
        &mut self,
        arena: &mut Arena,
        target: NodeId,
        dirty_cell: &Cell<bool>,
    ) -> Result<FocusTransition, FocusError> {
        validate_focus_target(arena, target, self.active_context().root)?;

        let previous = self.active_context().active_focus;
        if previous == Some(target) {
            if let Some(node) = arena.get_mut(target) {
                node.flags.insert(NodeFlags::FOCUSED);
            }
            refresh_active_metadata(arena, self.active_context_mut());
            return Ok(FocusTransition::new(previous, Some(target)));
        }

        self.apply_focus_transition(arena, Some(target), dirty_cell);
        Ok(FocusTransition::new(previous, Some(target)))
    }

    /// Clears active keyboard focus on the top [`FocusContext`], firing `on_blur` if a
    /// mounted node currently holds focus.
    pub fn blur(&mut self, arena: &mut Arena, dirty_cell: &Cell<bool>) -> FocusTransition {
        let previous = self.active_context().active_focus;
        if previous.is_none() {
            return FocusTransition::new(None, None);
        }
        self.apply_focus_transition(arena, None, dirty_cell);
        FocusTransition::new(previous, None)
    }

    /// Advances focus cyclically in `direction` (`Tab` = [`FocusDirection::Forward`],
    /// `Shift+Tab` = [`FocusDirection::Backward`]).
    ///
    /// Nodes are visited in ascending `tab_index` order, with ties broken by pre-order
    /// tree position, skipping disabled and non-focusable nodes (**RFC-0001 §9.1**).
    ///
    /// - If nothing is currently focused, `Forward` focuses the first node and `Backward`
    ///   focuses the last node.
    /// - Reaching either end wraps cyclically around to the opposite end.
    /// - If no focusable nodes exist, clears any stale focus and returns `current: None`.
    pub fn traverse(
        &mut self,
        arena: &mut Arena,
        direction: FocusDirection,
        dirty_cell: &Cell<bool>,
    ) -> FocusTransition {
        self.rebuild_focusables(arena);

        let previous = self.active_context().active_focus;
        let focusables = &self.active_context().focusables;

        if focusables.is_empty() {
            if previous.is_some() {
                self.apply_focus_transition(arena, None, dirty_cell);
            }
            return FocusTransition::new(previous, None);
        }

        let len = focusables.len();
        let current_pos = previous.and_then(|id| focusables.iter().position(|&f| f == id));

        let next_idx = match (current_pos, direction) {
            (Some(idx), FocusDirection::Forward) => (idx + 1) % len,
            (Some(idx), FocusDirection::Backward) => {
                if idx == 0 {
                    len - 1
                } else {
                    idx - 1
                }
            }
            (None, FocusDirection::Forward) => 0,
            (None, FocusDirection::Backward) => len - 1,
        };

        let target = focusables[next_idx];
        if previous == Some(target) {
            if let Some(node) = arena.get_mut(target) {
                node.flags.insert(NodeFlags::FOCUSED);
            }
            refresh_active_metadata(arena, self.active_context_mut());
            return FocusTransition::new(previous, Some(target));
        }

        self.apply_focus_transition(arena, Some(target), dirty_cell);
        FocusTransition::new(previous, Some(target))
    }

    /// Moves focus to the next focusable node (`Tab`), wrapping cyclically.
    #[inline]
    pub fn focus_next(&mut self, arena: &mut Arena, dirty_cell: &Cell<bool>) -> FocusTransition {
        self.traverse(arena, FocusDirection::Forward, dirty_cell)
    }

    /// Moves focus to the previous focusable node (`Shift+Tab`), wrapping cyclically.
    #[inline]
    pub fn focus_prev(&mut self, arena: &mut Arena, dirty_cell: &Cell<bool>) -> FocusTransition {
        self.traverse(arena, FocusDirection::Backward, dirty_cell)
    }

    /// Pushes a new [`FocusContext`] layer onto the focus stack (e.g. when opening a
    /// focus-trapping modal overlay, **RFC-0001 §9.1 & §9.2**).
    ///
    /// The previous top layer's `active_focus` is preserved so it can be restored when this
    /// layer is popped, while [`Component::on_blur`](crate::component::Component::on_blur)
    /// is invoked and [`NodeFlags::FOCUSED`] is cleared on it immediately.
    pub fn push_context(
        &mut self,
        arena: &mut Arena,
        root: Option<NodeId>,
        dirty_cell: &Cell<bool>,
    ) -> FocusTransition {
        let previous = self.active_context().active_focus;

        if let Some(prev_id) = previous {
            invoke_blur(arena, prev_id, dirty_cell);
        }

        let mut new_ctx = FocusContext::new(root);
        refresh_context_focusables(arena, &mut new_ctx);
        self.stack.push(new_ctx);

        FocusTransition::new(previous, None)
    }

    /// Pops the top [`FocusContext`] layer from the focus stack and restores focus to the
    /// underlying layer's saved `active_focus` (or evacuates to its nearest fallback if the
    /// saved node was unmounted or disabled while covered).
    ///
    /// Returns `None` if only the base layer remains on the stack (the base layer cannot be
    /// popped).
    pub fn pop_context(
        &mut self,
        arena: &mut Arena,
        dirty_cell: &Cell<bool>,
    ) -> Option<(FocusContext, FocusTransition)> {
        if self.stack.len() <= 1 {
            return None;
        }

        let popped = self
            .stack
            .pop()
            .expect("FocusManager stack length checked > 1");
        let previous = popped.active_focus;

        if let Some(prev_id) = previous {
            invoke_blur(arena, prev_id, dirty_cell);
        }

        let restored = {
            let exposed = self.active_context_mut();
            refresh_context_focusables(arena, exposed);

            match exposed.active_focus {
                Some(saved) if is_eligible_in_context(arena, saved, exposed.root, None) => {
                    Some(saved)
                }
                Some(saved) => find_fallback_focus(arena, exposed, saved, None),
                None => None,
            }
        };

        {
            let exposed = self.active_context_mut();
            exposed.active_focus = restored;
            refresh_active_metadata(arena, exposed);
        }

        if let Some(restored_id) = restored {
            invoke_focus(arena, restored_id, dirty_cell);
        }

        Some((popped, FocusTransition::new(previous, restored)))
    }

    /// Removes the [`FocusContext`] layer rooted at `root` from the focus stack (never
    /// removing the base layer at index `0`).
    ///
    /// - If the matching layer is on top of the stack, delegates to [`FocusManager::pop_context`]
    ///   so active focus is blurred and restored to the underlying layer.
    /// - If the matching layer is covered beneath another modal layer (out-of-order overlay
    ///   dismissal), removes it silently without disturbing the active top layer.
    pub fn remove_context_by_root(
        &mut self,
        arena: &mut Arena,
        root: NodeId,
        dirty_cell: &Cell<bool>,
    ) -> Option<(FocusContext, FocusTransition)> {
        if self.stack.len() <= 1 {
            return None;
        }

        if self.active_context().root == Some(root) {
            return self.pop_context(arena, dirty_cell);
        }

        let idx = (1..self.stack.len())
            .rev()
            .find(|&i| self.stack[i].root == Some(root))?;

        let removed = self.stack.remove(idx);
        let active = self.active_focus();
        Some((removed, FocusTransition::new(active, active)))
    }

    /// Updates the subtree `root` of a stacked non-base [`FocusContext`] layer from `old_root`
    /// to `new_root` and refreshes its collected focusables.
    ///
    /// Returns `true` if a matching layer was found and updated.
    pub fn replace_context_root(
        &mut self,
        arena: &Arena,
        old_root: NodeId,
        new_root: NodeId,
    ) -> bool {
        let Some(idx) = (1..self.stack.len())
            .rev()
            .find(|&i| self.stack[i].root == Some(old_root))
        else {
            return false;
        };

        let ctx = &mut self.stack[idx];
        ctx.root = Some(new_root);
        refresh_context_focusables(arena, ctx);
        true
    }

    /// Notifies the focus manager that `unmounted_id` (and its subtree) is being or has been
    /// unmounted, evacuating focus to the nearest focusable sibling or parent focus group
    /// if the currently focused node is affected (**RFC-0001 §9.1**).
    ///
    /// This method is safe to call either **before** or **after** `unmounted_id` is removed
    /// from `arena`.
    pub fn on_node_unmounted(
        &mut self,
        arena: &mut Arena,
        unmounted_id: NodeId,
        dirty_cell: &Cell<bool>,
    ) -> FocusTransition {
        let still_in_arena = arena.contains(unmounted_id);
        let excluding = still_in_arena.then_some(unmounted_id);

        // Update background (inactive) layers silently so their saved focus stays valid
        // without firing hooks while covered.
        let top_idx = self.stack.len() - 1;
        for layer in &mut self.stack[..top_idx] {
            if let Some(saved) = layer.active_focus {
                let affected = is_affected_by_unmount(arena, layer, saved, unmounted_id);
                if affected {
                    let fallback = find_fallback_focus(arena, layer, saved, excluding);
                    layer.active_focus = fallback;
                    refresh_context_focusables_excluding(arena, layer, excluding);
                    refresh_active_metadata(arena, layer);
                }
            }
        }

        // Handle active (top) layer with full blur/focus lifecycle dispatch.
        let previous = self.active_context().active_focus;
        let active_affected = previous.is_some_and(|active| {
            is_affected_by_unmount(arena, self.active_context(), active, unmounted_id)
        });

        if !active_affected {
            let ctx = self.active_context_mut();
            refresh_context_focusables_excluding(arena, ctx, excluding);
            refresh_active_metadata(arena, ctx);
            return FocusTransition::new(previous, previous);
        }

        let Some(old_active) = previous else {
            return FocusTransition::new(None, None);
        };

        let fallback = {
            let ctx = self.active_context();
            find_fallback_focus(arena, ctx, old_active, excluding)
        };

        // Blur the outgoing node if it is still mounted and marked FOCUSED.
        invoke_blur(arena, old_active, dirty_cell);

        {
            let ctx = self.active_context_mut();
            ctx.active_focus = fallback;
            refresh_context_focusables_excluding(arena, ctx, excluding);
            refresh_active_metadata(arena, ctx);
        }

        if let Some(new_id) = fallback {
            invoke_focus(arena, new_id, dirty_cell);
        }

        FocusTransition::new(previous, fallback)
    }

    /// Synchronizes the active [`FocusContext`] (and any lower layers) with the current
    /// arena tree, evacuating focus if the currently focused node was unmounted, disabled,
    /// lost [`NodeFlags::FOCUSABLE`], or moved outside its context root.
    pub fn sync(&mut self, arena: &mut Arena, dirty_cell: &Cell<bool>) -> FocusTransition {
        // Silently reconcile any covered background layers whose saved node became invalid.
        let top_idx = self.stack.len() - 1;
        for layer in &mut self.stack[..top_idx] {
            if let Some(saved) = layer.active_focus {
                if !is_eligible_in_context(arena, saved, layer.root, None) {
                    let fallback = find_fallback_focus(arena, layer, saved, None);
                    layer.active_focus = fallback;
                }
            }
            refresh_context_focusables(arena, layer);
        }

        // Reconcile the active top layer.
        let previous = self.active_context().active_focus;
        let needs_evacuation = match previous {
            Some(id) => !is_eligible_in_context(arena, id, self.active_context().root, None),
            None => false,
        };

        if !needs_evacuation {
            let ctx = self.active_context_mut();
            refresh_context_focusables(arena, ctx);
            return FocusTransition::new(previous, previous);
        }

        let Some(old_id) = previous else {
            return FocusTransition::new(None, None);
        };

        let fallback = find_fallback_focus(arena, self.active_context(), old_id, None);

        // If the outgoing node is still mounted (e.g. became disabled or non-focusable),
        // blur it before moving focus to the fallback.
        invoke_blur(arena, old_id, dirty_cell);

        {
            let ctx = self.active_context_mut();
            ctx.active_focus = fallback;
            refresh_context_focusables(arena, ctx);
        }

        if let Some(new_id) = fallback {
            invoke_focus(arena, new_id, dirty_cell);
        }

        FocusTransition::new(previous, fallback)
    }

    /// Updates the active context's `root` to `root` and synchronizes focusables and
    /// active focus against the arena tree.
    #[inline]
    pub fn sync_tree(
        &mut self,
        arena: &mut Arena,
        root: NodeId,
        dirty_cell: &Cell<bool>,
    ) -> FocusTransition {
        self.active_context_mut().root = Some(root);
        self.sync(arena, dirty_cell)
    }

    /// Evacuates focus on the active layer if the currently focused node is no longer
    /// mounted or focus-eligible.
    ///
    /// Alias for [`FocusManager::sync`].
    #[inline]
    pub fn evacuate_focus(
        &mut self,
        arena: &mut Arena,
        dirty_cell: &Cell<bool>,
    ) -> FocusTransition {
        self.sync(arena, dirty_cell)
    }

    /// Internal helper executing a `previous -> next` focus transition on the active layer.
    fn apply_focus_transition(
        &mut self,
        arena: &mut Arena,
        next: Option<NodeId>,
        dirty_cell: &Cell<bool>,
    ) {
        let previous = self.active_context().active_focus;

        if let Some(prev_id) = previous {
            invoke_blur(arena, prev_id, dirty_cell);
        }

        {
            let ctx = self.active_context_mut();
            ctx.active_focus = next;
            refresh_active_metadata(arena, ctx);
        }

        if let Some(next_id) = next {
            invoke_focus(arena, next_id, dirty_cell);
        }
    }
}

// -----------------------------------------------------------------------------
// Free Functions & Tree Traversal Helpers
// -----------------------------------------------------------------------------

/// Returns `true` if `id` is currently mounted, marked [`NodeFlags::FOCUSABLE`], and
/// neither `id` nor any of its ancestors is marked [`NodeFlags::DISABLED`] or unmounted.
#[must_use]
pub fn is_node_focusable(arena: &Arena, id: NodeId) -> bool {
    let Some(node) = arena.get(id) else {
        return false;
    };
    if !node.flags.is_focus_eligible() {
        return false;
    }

    let mut curr = node.parent;
    while let Some(anc_id) = curr {
        let Some(anc) = arena.get(anc_id) else {
            return false;
        };
        if !anc.flags.contains(NodeFlags::MOUNTED)
            || anc.flags.contains(NodeFlags::DISABLED)
            || anc.flags.contains(NodeFlags::SUSPENDED)
        {
            return false;
        }
        curr = anc.parent;
    }

    true
}

/// Returns `true` if `target` equals `root` or is a descendant of `root` in `arena`.
#[must_use]
pub fn is_in_subtree(arena: &Arena, target: NodeId, root: NodeId) -> bool {
    let mut curr = Some(target);
    while let Some(id) = curr {
        if id == root {
            return true;
        }
        curr = arena.get(id).and_then(|n| n.parent);
    }
    false
}

/// Collects all focus-eligible [`NodeId`]s under `root` in cyclic `Tab` traversal order:
/// ascending `tab_index: i16`, breaking ties by pre-order tree position (**RFC-0001 §9.1**).
///
/// Unmounted nodes, non-focusable nodes, and disabled nodes (along with their subtrees)
/// are excluded from the returned list.
#[must_use]
pub fn collect_focusables(arena: &Arena, root: NodeId) -> Vec<NodeId> {
    collect_focusables_excluding(arena, root, None)
}

#[derive(Copy, Clone)]
struct FocusCandidate {
    id: NodeId,
    tab_index: i16,
    pre_order: usize,
}

fn collect_focusables_excluding(
    arena: &Arena,
    root: NodeId,
    excluding: Option<NodeId>,
) -> Vec<NodeId> {
    let mut candidates = Vec::new();
    collect_preorder(arena, root, excluding, &mut candidates);
    candidates.sort_by_key(|c| (c.tab_index, c.pre_order));
    candidates.into_iter().map(|c| c.id).collect()
}

fn collect_preorder(
    arena: &Arena,
    id: NodeId,
    excluding: Option<NodeId>,
    out: &mut Vec<FocusCandidate>,
) {
    if excluding == Some(id) {
        return;
    }
    let Some(node) = arena.get(id) else {
        return;
    };
    if !node.flags.contains(NodeFlags::MOUNTED)
        || node.flags.contains(NodeFlags::DISABLED)
        || node.flags.contains(NodeFlags::SUSPENDED)
    {
        return;
    }

    if node.flags.contains(NodeFlags::FOCUSABLE) {
        let pre_order = out.len();
        out.push(FocusCandidate {
            id,
            tab_index: node.tab_index,
            pre_order,
        });
    }

    for &child_id in &node.children {
        collect_preorder(arena, child_id, excluding, out);
    }
}

fn validate_focus_target(
    arena: &Arena,
    target: NodeId,
    context_root: Option<NodeId>,
) -> Result<(), FocusError> {
    let Some(node) = arena.get(target) else {
        return Err(FocusError::NodeNotMounted(target));
    };
    if !node.flags.contains(NodeFlags::MOUNTED) {
        return Err(FocusError::NodeNotMounted(target));
    }
    if node.flags.contains(NodeFlags::DISABLED) {
        return Err(FocusError::Disabled(target));
    }
    if node.flags.contains(NodeFlags::SUSPENDED) {
        return Err(FocusError::Suspended(target));
    }

    // Check ancestor chain for disabled, suspended, or unmounted ancestors.
    let mut curr = node.parent;
    while let Some(anc_id) = curr {
        let Some(anc) = arena.get(anc_id) else {
            return Err(FocusError::NodeNotMounted(target));
        };
        if !anc.flags.contains(NodeFlags::MOUNTED) {
            return Err(FocusError::NodeNotMounted(target));
        }
        if anc.flags.contains(NodeFlags::DISABLED) {
            return Err(FocusError::Disabled(target));
        }
        if anc.flags.contains(NodeFlags::SUSPENDED) {
            return Err(FocusError::Suspended(target));
        }
        curr = anc.parent;
    }

    if !node.flags.contains(NodeFlags::FOCUSABLE) {
        return Err(FocusError::NotFocusable(target));
    }

    if let Some(root) = context_root {
        if !is_in_subtree(arena, target, root) {
            return Err(FocusError::OutsideActiveContext { target, root });
        }
    }

    Ok(())
}

fn is_eligible_in_context(
    arena: &Arena,
    candidate: NodeId,
    context_root: Option<NodeId>,
    excluding: Option<NodeId>,
) -> bool {
    if let Some(excl) = excluding {
        if is_in_subtree(arena, candidate, excl) {
            return false;
        }
    }
    if !is_node_focusable(arena, candidate) {
        return false;
    }
    if let Some(root) = context_root {
        if !is_in_subtree(arena, candidate, root) {
            return false;
        }
    }
    true
}

fn is_affected_by_unmount(
    arena: &Arena,
    ctx: &FocusContext,
    active_id: NodeId,
    unmounted_id: NodeId,
) -> bool {
    if active_id == unmounted_id {
        return true;
    }
    if !is_eligible_in_context(arena, active_id, ctx.root, Some(unmounted_id)) {
        return true;
    }
    ctx.focus_ancestors.iter().any(|anc| anc.id == unmounted_id)
}

fn capture_ancestors(arena: &Arena, id: NodeId, stop_at: Option<NodeId>) -> Vec<FocusAncestor> {
    let mut ancestors = Vec::new();
    let mut child = id;

    loop {
        if stop_at == Some(child) {
            break;
        }
        let Some(parent_id) = arena.get(child).and_then(|n| n.parent) else {
            break;
        };
        let Some(parent) = arena.get(parent_id) else {
            break;
        };
        let child_index = parent
            .children
            .iter()
            .position(|&c| c == child)
            .unwrap_or(0);
        ancestors.push(FocusAncestor {
            id: parent_id,
            child_index,
        });
        child = parent_id;
    }

    ancestors
}

fn refresh_active_metadata(arena: &Arena, ctx: &mut FocusContext) {
    if let Some(active) = ctx.active_focus {
        if arena.contains(active) {
            ctx.focus_ancestors = capture_ancestors(arena, active, ctx.root);
        }
        ctx.last_focus_index = ctx.focusables.iter().position(|&id| id == active);
    } else {
        ctx.focus_ancestors.clear();
        ctx.last_focus_index = None;
    }
}

fn refresh_context_focusables(arena: &Arena, ctx: &mut FocusContext) {
    refresh_context_focusables_excluding(arena, ctx, None);
}

fn refresh_context_focusables_excluding(
    arena: &Arena,
    ctx: &mut FocusContext,
    excluding: Option<NodeId>,
) {
    if let Some(root) = ctx.root {
        ctx.focusables = collect_focusables_excluding(arena, root, excluding);
    } else {
        let mut retained: Vec<(NodeId, i16, usize)> = ctx
            .focusables
            .iter()
            .enumerate()
            .filter_map(|(pos, &id)| {
                if is_eligible_in_context(arena, id, None, excluding) {
                    let tab_index = arena.get(id).map_or(0, |n| n.tab_index);
                    Some((id, tab_index, pos))
                } else {
                    None
                }
            })
            .collect();
        retained.sort_by_key(|&(_, tab_index, pos)| (tab_index, pos));
        ctx.focusables = retained.into_iter().map(|(id, _, _)| id).collect();
    }

    refresh_active_metadata(arena, ctx);
}

/// Resolves the fallback focus target when `active_id` is unmounted or disabled:
///
/// 1. Nearest focusable sibling (checking outward by distance, preferring next sibling
///    then previous sibling at each distance step, descending into sibling subtrees).
/// 2. Parent focus group (or any focusable ancestor) walking up toward `ctx.root`.
/// 3. Secondary fallback using the layer's surviving focusables near `last_focus_index`.
fn find_fallback_focus(
    arena: &Arena,
    ctx: &FocusContext,
    active_id: NodeId,
    excluding: Option<NodeId>,
) -> Option<NodeId> {
    let ancestors = if arena.contains(active_id) {
        capture_ancestors(arena, active_id, ctx.root)
    } else {
        ctx.focus_ancestors.clone()
    };

    let mut branch_id = active_id;
    for anc in &ancestors {
        let Some(parent_node) = arena.get(anc.id) else {
            branch_id = anc.id;
            continue;
        };
        if !parent_node.flags.contains(NodeFlags::MOUNTED)
            || parent_node.flags.contains(NodeFlags::DISABLED)
        {
            branch_id = anc.id;
            continue;
        }
        if let Some(excl) = excluding {
            if is_in_subtree(arena, anc.id, excl) {
                branch_id = anc.id;
                continue;
            }
        }
        if let Some(root) = ctx.root {
            if !is_in_subtree(arena, anc.id, root) {
                break;
            }
        }

        // Step A: Search nearest focusable sibling under `anc.id`.
        if let Some(sibling_target) = find_nearest_sibling_focus(
            arena,
            &parent_node.children,
            anc.child_index,
            branch_id,
            ctx.root,
            excluding,
        ) {
            return Some(sibling_target);
        }

        // Step B: Fall back to the parent focus group (or focusable parent) itself.
        if is_eligible_in_context(arena, anc.id, ctx.root, excluding) {
            return Some(anc.id);
        }

        branch_id = anc.id;
    }

    // Step C: Fallback to nearest surviving focusable in the active layer.
    let surviving = if let Some(root) = ctx.root {
        collect_focusables_excluding(arena, root, excluding)
    } else {
        ctx.focusables
            .iter()
            .copied()
            .filter(|&id| id != active_id && is_eligible_in_context(arena, id, None, excluding))
            .collect()
    };

    if surviving.is_empty() {
        return None;
    }

    let idx = ctx
        .last_focus_index
        .map_or(0, |i| i.min(surviving.len() - 1));
    Some(surviving[idx])
}

fn find_nearest_sibling_focus(
    arena: &Arena,
    children: &[NodeId],
    child_index: usize,
    branch_id: NodeId,
    context_root: Option<NodeId>,
    excluding: Option<NodeId>,
) -> Option<NodeId> {
    if children.is_empty() {
        return None;
    }

    // Determine whether the removed/disabled branch is still occupying `child_index`
    // (pre-unmount, disabled, or non-compacted removal) or has already been shifted out
    // by reconciliation.
    let slot_still_present = children.get(child_index).is_some_and(|&cid| {
        cid == branch_id
            || excluding.is_some_and(|excl| cid == excl)
            || !arena.contains(cid)
            || arena
                .get(cid)
                .is_some_and(|n| !n.flags.contains(NodeFlags::MOUNTED))
    });

    let after_start = if slot_still_present {
        child_index + 1
    } else {
        child_index
    };
    let before_count = child_index.min(children.len());

    let mut dist = 0usize;
    loop {
        let has_after = after_start + dist < children.len();
        let has_before = dist < before_count;
        if !has_after && !has_before {
            break;
        }

        // Prefer next sibling at distance `dist` (first focusable in its subtree).
        if has_after {
            let sibling_id = children[after_start + dist];
            if sibling_id != branch_id {
                if let Some(found) =
                    find_first_eligible_in_subtree(arena, sibling_id, context_root, excluding)
                {
                    return Some(found);
                }
            }
        }

        // Then previous sibling at distance `dist` (last focusable in its subtree,
        // which is closest in tree order to the removed node).
        if has_before {
            let before_idx = before_count - 1 - dist;
            let sibling_id = children[before_idx];
            if sibling_id != branch_id {
                if let Some(found) =
                    find_last_eligible_in_subtree(arena, sibling_id, context_root, excluding)
                {
                    return Some(found);
                }
            }
        }

        dist += 1;
    }

    None
}

fn find_first_eligible_in_subtree(
    arena: &Arena,
    id: NodeId,
    context_root: Option<NodeId>,
    excluding: Option<NodeId>,
) -> Option<NodeId> {
    if excluding == Some(id) {
        return None;
    }
    let node = arena.get(id)?;
    if !node.flags.contains(NodeFlags::MOUNTED) || node.flags.contains(NodeFlags::DISABLED) {
        return None;
    }
    if is_eligible_in_context(arena, id, context_root, excluding) {
        return Some(id);
    }
    for &child_id in &node.children {
        if let Some(found) =
            find_first_eligible_in_subtree(arena, child_id, context_root, excluding)
        {
            return Some(found);
        }
    }
    None
}

fn find_last_eligible_in_subtree(
    arena: &Arena,
    id: NodeId,
    context_root: Option<NodeId>,
    excluding: Option<NodeId>,
) -> Option<NodeId> {
    if excluding == Some(id) {
        return None;
    }
    let node = arena.get(id)?;
    if !node.flags.contains(NodeFlags::MOUNTED) || node.flags.contains(NodeFlags::DISABLED) {
        return None;
    }
    for &child_id in node.children.iter().rev() {
        if let Some(found) = find_last_eligible_in_subtree(arena, child_id, context_root, excluding)
        {
            return Some(found);
        }
    }
    if is_eligible_in_context(arena, id, context_root, excluding) {
        return Some(id);
    }
    None
}

fn invoke_blur(arena: &mut Arena, id: NodeId, dirty_cell: &Cell<bool>) {
    let (was_focused, has_instance) = match arena.get_mut(id) {
        Some(node) => {
            let was_focused = node.flags.contains(NodeFlags::FOCUSED);
            node.flags.remove(NodeFlags::FOCUSED);
            (was_focused, node.instance.is_some())
        }
        None => return,
    };

    if was_focused && has_instance {
        let call_dirty = Cell::new(false);
        let _ = arena.on_blur(id, &call_dirty);
        if call_dirty.get() {
            dirty_cell.set(true);
            if let Some(node) = arena.get_mut(id) {
                node.flags.insert(NodeFlags::DIRTY);
            }
        }
    }
}

fn invoke_focus(arena: &mut Arena, id: NodeId, dirty_cell: &Cell<bool>) {
    let has_instance = match arena.get_mut(id) {
        Some(node) => {
            node.flags.insert(NodeFlags::FOCUSED);
            node.instance.is_some()
        }
        None => return,
    };

    if has_instance {
        let call_dirty = Cell::new(false);
        let _ = arena.on_focus(id, &call_dirty);
        if call_dirty.get() {
            dirty_cell.set(true);
            if let Some(node) = arena.get_mut(id) {
                node.flags.insert(NodeFlags::DIRTY);
            }
        }
    }
}
