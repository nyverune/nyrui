//! Spatial mouse hit-testing, ancestor path resolution, and target lookup (**RFC-0001 §8.1**).

use crate::events::types::{OverlayLayer, UiEvent};
use crate::id::NodeId;
use crate::layout::{LayoutKind, ScrollAreaState};
use crate::runtime::{Arena, NodeFlags};

use ratatui::layout::Rect;

/// Returns `true` if `rect` is non-empty and contains terminal cell `(col, row)`.
#[inline]
#[must_use]
pub const fn rect_contains_point(rect: Rect, col: u16, row: u16) -> bool {
    !rect.is_empty()
        && col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

/// Performs top-down spatial mouse hit-testing against cached [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
/// values in `arena`, returning the deepest visible mounted [`NodeId`] containing `(col, row)`.
///
/// # Visibility & Z-Order Rules
///
/// - Unmounted nodes and nodes whose visible clipped [`Rect`] is empty or does not contain
///   `(col, row)` are pruned immediately ($O(\text{depth})$ for non-overlapping layouts).
/// - Sibling children are inspected in reverse order (`children.iter().rev()`) so higher
///   z-order siblings (such as later layers in a `Stack`) take precedence over earlier ones.
/// - [`LayoutKind::ScrollArea`] tightens child hit-test bounds to its inner padded viewport
///   so scrolled-offscreen descendants cannot intercept clicks outside the viewport.
#[must_use]
pub fn hit_test(arena: &Arena, root: NodeId, col: u16, row: u16) -> Option<NodeId> {
    hit_test_clipped(arena, root, col, row, None)
}

fn hit_test_clipped(
    arena: &Arena,
    node_id: NodeId,
    col: u16,
    row: u16,
    clip: Option<Rect>,
) -> Option<NodeId> {
    let node = arena.get(node_id)?;
    if !node.flags.contains(NodeFlags::MOUNTED) || node.flags.contains(NodeFlags::SUSPENDED) {
        return None;
    }

    let visible_rect = match clip {
        Some(bounds) => node.rect.intersection(bounds),
        None => node.rect,
    };

    if !rect_contains_point(visible_rect, col, row) {
        return None;
    }

    // Match Phase 5 draw clipping for ScrollArea viewports so offscreen children are culled.
    let child_clip = match &node.layout {
        Some(LayoutKind::ScrollArea(fallback)) => {
            let padding = node
                .instance
                .as_ref()
                .and_then(|inst| inst.as_any().downcast_ref::<ScrollAreaState>())
                .map_or(fallback.padding, ScrollAreaState::padding);
            padding.apply(node.rect).intersection(visible_rect)
        }
        _ => visible_rect,
    };

    // Inspect children in reverse order (topmost z-order first).
    for &child_id in node.children.iter().rev() {
        if let Some(hit) = hit_test_clipped(arena, child_id, col, row, Some(child_clip)) {
            return Some(hit);
        }
    }

    Some(node_id)
}

/// Performs spatial mouse hit-testing respecting overlay stacking order (**RFC-0001 §8.1 & §9.2**).
///
/// Overlays are tested from topmost (`overlays.last()`) down to bottommost (`overlays.first()`),
/// before falling back to `main_root`. If an overlay with `blocks_backdrop == true` does not
/// match `(col, row)`, hit-testing stops immediately and returns `None` so clicks cannot fall
/// through a modal backdrop onto underlying views.
#[must_use]
pub fn hit_test_with_overlays(
    arena: &Arena,
    main_root: NodeId,
    overlays: &[OverlayLayer],
    col: u16,
    row: u16,
) -> Option<NodeId> {
    for layer in overlays.iter().rev() {
        if let Some(hit) = hit_test(arena, layer.root, col, row) {
            return Some(hit);
        }
        if layer.blocks_backdrop {
            return None;
        }
    }

    hit_test(arena, main_root, col, row)
}

/// Computes the ancestor path `[root, ..., parent, target]` for `target` in `arena`.
///
/// Returns an empty `Vec` if `target` is not present or not mounted in `arena`.
#[must_use]
pub fn ancestor_path(arena: &Arena, target: NodeId) -> Vec<NodeId> {
    let Some(start) = arena.get(target) else {
        return Vec::new();
    };
    if !start.flags.contains(NodeFlags::MOUNTED) || start.flags.contains(NodeFlags::SUSPENDED) {
        return Vec::new();
    }

    let mut path = Vec::with_capacity(usize::from(start.depth).saturating_add(1));
    let mut curr = Some(target);
    let max_steps = arena.len().saturating_add(1);

    while let Some(id) = curr {
        if path.len() >= max_steps {
            break;
        }
        let Some(node) = arena.get(id) else {
            break;
        };
        if !node.flags.contains(NodeFlags::MOUNTED) || node.flags.contains(NodeFlags::SUSPENDED) {
            return Vec::new();
        }
        path.push(id);
        curr = node.parent;
    }

    path.reverse();
    path
}

/// Searches the mounted subtree rooted at `root` in pre-order for the first node marked
/// [`NodeFlags::FOCUSED`].
#[must_use]
pub fn find_focused_node(arena: &Arena, root: NodeId) -> Option<NodeId> {
    let node = arena.get(root)?;
    if !node.flags.contains(NodeFlags::MOUNTED) || node.flags.contains(NodeFlags::SUSPENDED) {
        return None;
    }
    if node.flags.contains(NodeFlags::FOCUSED) {
        return Some(root);
    }
    for &child_id in &node.children {
        if let Some(found) = find_focused_node(arena, child_id) {
            return Some(found);
        }
    }
    None
}

/// Resolves the target [`NodeId`] for `event` according to **RFC-0001 §8.1**:
///
/// - **`UiEvent::Key` & `UiEvent::Paste`:** Uses `focused` if mounted; otherwise searches the
///   active overlay (or `root`) for a node marked [`NodeFlags::FOCUSED`]; otherwise falls back
///   to the topmost mounted overlay root, or `root` if no overlay is active.
/// - **`UiEvent::Mouse`:** Performs spatial hit-testing at `(mouse.column, mouse.row)` via
///   [`hit_test_with_overlays`].
/// - **`UiEvent::Resize`:** Targets `root` if mounted.
#[must_use]
pub fn resolve_event_target(
    arena: &Arena,
    root: NodeId,
    focused: Option<NodeId>,
    overlays: &[OverlayLayer],
    event: &UiEvent,
) -> Option<NodeId> {
    match event {
        UiEvent::Key(_) | UiEvent::Paste(_) => {
            if let Some(id) = focused {
                if is_mounted(arena, id) {
                    return Some(id);
                }
            }

            let active_overlay = overlays
                .iter()
                .rev()
                .map(|layer| layer.root)
                .find(|&id| is_mounted(arena, id));

            if let Some(overlay_root) = active_overlay {
                find_focused_node(arena, overlay_root).or(Some(overlay_root))
            } else if is_mounted(arena, root) {
                find_focused_node(arena, root).or(Some(root))
            } else {
                None
            }
        }
        UiEvent::Mouse(mouse) => {
            hit_test_with_overlays(arena, root, overlays, mouse.column, mouse.row)
        }
        UiEvent::Resize { .. } => is_mounted(arena, root).then_some(root),
    }
}

#[inline]
fn is_mounted(arena: &Arena, id: NodeId) -> bool {
    arena.get(id).is_some_and(|node| {
        node.flags.contains(NodeFlags::MOUNTED) && !node.flags.contains(NodeFlags::SUSPENDED)
    })
}
