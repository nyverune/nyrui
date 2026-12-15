//! Phase 5 Terminal Draw Pass walking the active component tree into `ratatui::Frame`.
//!
//! Implements Phase 5 of the frame lifecycle specified in **RFC-0001 §4.2**:
//! - Traverses mounted nodes in pre-order (parent before children, siblings in z-order).
//! - Intersects each node's cached [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
//!   with the active clip viewport (initially `frame.area()`) to guarantee bounds safety.
//! - Clears background cells via [`ratatui::widgets::Clear`] for [`LayoutKind::Stack`] nodes
//!   with `clear_background == true` and for overlay roots.
//! - Invokes [`ErasedComponent::draw_erased`](crate::runtime::ErasedComponent::draw_erased)
//!   for primitive/leaf components (such as [`TextComponent`](crate::node::TextComponent)).
//! - Supports both interactive [`CrosstermBackend`](ratatui::backend::CrosstermBackend) and
//!   headless [`TestBackend`] terminals via generic [`ratatui::backend::Backend`] methods.

use crate::id::NodeId;
use crate::layout::{LayoutKind, ScrollAreaState};
use crate::overlays::OverlayManager;
use crate::runtime::{Arena, NodeFlags, Runtime};

use ratatui::backend::{Backend, TestBackend};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Clear;
use ratatui::{Frame, Terminal};
use std::io;

/// Summary metrics produced by a Phase 5 Terminal Draw Pass.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawResult {
    /// Number of mounted nodes visited with a non-empty clipped draw rectangle.
    pub nodes_visited: usize,
    /// Number of mounted nodes skipped because their cached or clipped [`Rect`] was empty.
    pub nodes_culled: usize,
    /// Viewport [`Rect`] of the [`Frame`] drawn into.
    pub area: Rect,
}

/// Stateless Ratatui renderer executing Phase 5 of the Nyrui frame lifecycle (**RFC-0001 §4.2**).
///
/// Walks the active component tree in the [`Arena`] and renders primitive nodes into a
/// [`ratatui::Frame`] using the cached [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
/// computed during Phase 4.
///
/// Works identically with interactive [`CrosstermBackend`](ratatui::backend::CrosstermBackend)
/// terminals and headless [`TestBackend`] terminals for snapshot testing.
#[derive(Copy, Clone, Debug, Default)]
pub struct RatatuiRenderer;

impl RatatuiRenderer {
    /// Creates a new [`RatatuiRenderer`].
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Executes the Phase 5 Terminal Draw Pass for the subtree rooted at `root` into `frame`,
    /// reading cached geometry from [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
    ///
    /// Designed to be invoked inside [`Terminal::draw`]:
    ///
    /// ```rust
    /// use nyrui_core::layout::{Column, Constraint};
    /// use nyrui_core::node::UiNode;
    /// use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
    /// use nyrui_core::runtime::Runtime;
    ///
    /// let mut runtime = Runtime::new();
    /// let root = runtime.mount_root(
    ///     Column::new()
    ///         .child_with(Constraint::Length(1), UiNode::text("Header"))
    ///         .child_with(Constraint::Fill(1), UiNode::text("Body"))
    ///         .into_descriptor(),
    /// );
    ///
    /// let renderer = RatatuiRenderer::new();
    /// let mut terminal = RatatuiRenderer::test_terminal(10, 3).expect("test terminal");
    /// terminal
    ///     .draw(|frame| {
    ///         runtime.layout(root, frame.area());
    ///         renderer.draw(frame, &runtime.arena, root);
    ///     })
    ///     .expect("draw frame");
    ///
    /// assert_eq!(
    ///     buffer_to_string(terminal.backend().buffer()),
    ///     "Header    \nBody      \n          "
    /// );
    /// ```
    pub fn draw(&self, frame: &mut Frame<'_>, arena: &Arena, root: NodeId) -> DrawResult {
        let frame_area = frame.area();
        let mut result = DrawResult {
            nodes_visited: 0,
            nodes_culled: 0,
            area: frame_area,
        };
        draw_subtree(frame, arena, root, frame_area, &mut result);
        result
    }

    /// Convenience wrapper calling [`RatatuiRenderer::draw_with_overlay_manager`] against a
    /// [`Runtime`], drawing the main view tree followed by all active overlays in stacking order.
    #[inline]
    pub fn draw_runtime(
        &self,
        frame: &mut Frame<'_>,
        runtime: &Runtime,
        root: NodeId,
    ) -> DrawResult {
        self.draw_with_overlay_manager(frame, &runtime.arena, root, &runtime.overlays)
    }

    /// Draws the main view tree rooted at `root` followed by each overlay subtree in `overlays`
    /// in stacking order (**RFC-0001 §9.2**).
    ///
    /// Before each overlay subtree is drawn, its non-empty visible bounding rectangle is cleared
    /// with [`ratatui::widgets::Clear`] so underlying view cells do not bleed through.
    pub fn draw_with_overlays(
        &self,
        frame: &mut Frame<'_>,
        arena: &Arena,
        root: NodeId,
        overlays: &[NodeId],
    ) -> DrawResult {
        let frame_area = frame.area();
        let mut result = DrawResult {
            nodes_visited: 0,
            nodes_culled: 0,
            area: frame_area,
        };

        draw_subtree(frame, arena, root, frame_area, &mut result);

        for &overlay_root in overlays {
            if let Some(node) = arena.get(overlay_root) {
                let clear_rect = node.rect.intersection(frame_area);
                if !clear_rect.is_empty() {
                    frame.render_widget(Clear, clear_rect);
                }
            }
            draw_subtree(frame, arena, overlay_root, frame_area, &mut result);
        }

        result
    }

    /// Draws the main view tree rooted at `root` followed by all active overlays managed by
    /// `overlays` in stacking order (**RFC-0001 §9.2**).
    ///
    /// For each overlay whose [`ModalConfig::clear_background`](crate::overlays::ModalConfig::clear_background)
    /// is `true`, renders [`ratatui::widgets::Clear`] over its cached bounding [`Rect`] before
    /// drawing the overlay subtree so underlying text and cell styles do not bleed through.
    pub fn draw_with_overlay_manager(
        &self,
        frame: &mut Frame<'_>,
        arena: &Arena,
        root: NodeId,
        overlays: &OverlayManager,
    ) -> DrawResult {
        let frame_area = frame.area();
        let mut result = DrawResult {
            nodes_visited: 0,
            nodes_culled: 0,
            area: frame_area,
        };

        draw_subtree(frame, arena, root, frame_area, &mut result);

        for entry in overlays.entries() {
            if entry.config.clear_background {
                if let Some(node) = arena.get(entry.root) {
                    let clear_rect = node.rect.intersection(frame_area);
                    if !clear_rect.is_empty() {
                        frame.render_widget(Clear, clear_rect);
                    }
                }
            }
            draw_subtree(frame, arena, entry.root, frame_area, &mut result);
        }

        result
    }

    /// Runs Phase 5 directly against any Ratatui [`Terminal`] using the already-cached
    /// [`InstanceNode::rect`](crate::runtime::InstanceNode::rect) values in `arena`.
    ///
    /// Callers must ensure Phase 4 layout (`runtime.layout(root, viewport)`) has already been
    /// executed before calling this method, or use [`RatatuiRenderer::render_frame`] to run
    /// both phases together.
    ///
    /// # Errors
    ///
    /// Propagates any [`io::Error`] returned by [`Terminal::draw`].
    pub fn draw_terminal<B: Backend>(
        &self,
        terminal: &mut Terminal<B>,
        arena: &Arena,
        root: NodeId,
    ) -> io::Result<DrawResult> {
        let mut draw_result = DrawResult::default();
        terminal.draw(|frame| {
            draw_result = self.draw(frame, arena, root);
        })?;
        Ok(draw_result)
    }

    /// Executes pending overlay reconciliation, Phase 4 (Layout Pass) for the main tree and
    /// active overlays against `frame.area()`, followed immediately by Phase 5 (Terminal Draw
    /// Pass) on any Ratatui [`Terminal`] (`TestBackend` or `CrosstermBackend`).
    ///
    /// # Errors
    ///
    /// Propagates any [`io::Error`] returned by [`Terminal::draw`].
    pub fn render_frame<B: Backend>(
        &self,
        terminal: &mut Terminal<B>,
        runtime: &mut Runtime,
        root: NodeId,
    ) -> io::Result<DrawResult> {
        if runtime.overlays.has_pending() {
            runtime.reconcile_overlays();
        }
        let mut draw_result = DrawResult::default();
        terminal.draw(|frame| {
            let viewport = frame.area();
            runtime.layout(root, viewport);
            draw_result =
                self.draw_with_overlay_manager(frame, &runtime.arena, root, &runtime.overlays);
        })?;
        Ok(draw_result)
    }

    /// Creates a headless [`Terminal`] backed by [`TestBackend`] of dimensions `width × height`
    /// for deterministic snapshot and integration testing.
    ///
    /// # Errors
    ///
    /// Propagates any [`io::Error`] returned by [`Terminal::new`].
    #[inline]
    pub fn test_terminal(width: u16, height: u16) -> io::Result<Terminal<TestBackend>> {
        Terminal::new(TestBackend::new(width, height))
    }

    /// Headless convenience helper that runs Phase 4 layout and Phase 5 draw into a fresh
    /// [`TestBackend`] of size `width × height` and returns the rendered [`Buffer`].
    ///
    /// # Errors
    ///
    /// Propagates any [`io::Error`] returned by [`Terminal::new`] or [`Terminal::draw`].
    pub fn render_to_buffer(
        &self,
        runtime: &mut Runtime,
        root: NodeId,
        width: u16,
        height: u16,
    ) -> io::Result<Buffer> {
        let mut terminal = Self::test_terminal(width, height)?;
        self.render_frame(&mut terminal, runtime, root)?;
        Ok(terminal.backend().buffer().clone())
    }
}

/// Recursively draws `node_id` and its children in pre-order (parent before children,
/// siblings in z-order), strictly clipped to `clip`.
fn draw_subtree(
    frame: &mut Frame<'_>,
    arena: &Arena,
    node_id: NodeId,
    clip: Rect,
    result: &mut DrawResult,
) {
    let Some(node) = arena.get(node_id) else {
        return;
    };

    if node.flags.contains(NodeFlags::SUSPENDED) {
        result.nodes_culled += 1;
        return;
    }

    let draw_rect = node.rect.intersection(clip);
    if draw_rect.is_empty() {
        result.nodes_culled += 1;
        return;
    }

    result.nodes_visited += 1;

    // Clear stack background region before drawing layered children when configured.
    if let Some(LayoutKind::Stack(spec)) = &node.layout {
        if spec.clear_background {
            frame.render_widget(Clear, draw_rect);
        }
    }

    // Draw primitive/leaf component content (no-op for composite components).
    if let Some(instance) = &node.instance {
        instance.draw_erased(frame, draw_rect);
    }

    // Derive child clip bounds (tightened to inner padded viewport for ScrollArea).
    let child_clip = match &node.layout {
        Some(LayoutKind::ScrollArea(fallback)) => {
            let padding = node
                .instance
                .as_ref()
                .and_then(|inst| inst.as_any().downcast_ref::<ScrollAreaState>())
                .map_or(fallback.padding, ScrollAreaState::padding);
            padding.apply(node.rect).intersection(draw_rect)
        }
        _ => draw_rect,
    };

    for &child_id in &node.children {
        draw_subtree(frame, arena, child_id, child_clip, result);
    }
}

/// Converts a Ratatui [`Buffer`] into a deterministic multi-line [`String`] snapshot.
///
/// Each row `y` in `area.top()..area.bottom()` becomes one line containing the cell symbols
/// across `area.left()..area.right()`, joined by `'\n'`. Returns an empty string for empty buffers.
#[must_use]
pub fn buffer_to_string(buffer: &Buffer) -> String {
    let area = *buffer.area();
    if area.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(
        usize::from(area.width)
            .saturating_add(1)
            .saturating_mul(usize::from(area.height)),
    );

    for row in 0..area.height {
        if row > 0 {
            out.push('\n');
        }
        let y = area.y + row;
        for col in 0..area.width {
            let x = area.x + col;
            if let Some(cell) = buffer.cell((x, y)) {
                out.push_str(cell.symbol());
            } else {
                out.push(' ');
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Column, Constraint, Container, Padding, Row, Spacer, Stack};
    use crate::node::{TextNode, UiNode};
    use ratatui::style::{Color, Modifier, Style};

    #[test]
    fn buffer_to_string_empty_and_populated() {
        let empty = Buffer::empty(Rect::ZERO);
        assert_eq!(buffer_to_string(&empty), "");

        let buf = Buffer::with_lines(["Hello", "World"]);
        assert_eq!(buffer_to_string(&buf), "Hello\nWorld");
    }

    #[test]
    fn draw_skips_unlaid_out_nodes_without_panicking() {
        let mut runtime = Runtime::new();
        let root = runtime.mount_root(
            Column::new()
                .child_with(Constraint::Length(1), UiNode::text("Hidden"))
                .into_descriptor(),
        );

        let renderer = RatatuiRenderer::new();
        let mut terminal = RatatuiRenderer::test_terminal(10, 2).expect("test terminal");
        let stats = renderer
            .draw_terminal(&mut terminal, &runtime.arena, root)
            .expect("draw terminal");

        assert_eq!(stats.nodes_visited, 0);
        assert_eq!(stats.nodes_culled, 1);
        assert_eq!(
            buffer_to_string(terminal.backend().buffer()),
            "          \n          "
        );
    }

    #[test]
    fn draw_styled_text_and_stack_clear_background() {
        let mut runtime = Runtime::new();
        let highlight = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);

        let root = runtime.mount_root(
            Stack::new()
                .child(UiNode::text("XXXXXXXXXX"))
                .child(
                    Container::new().padding(Padding::horizontal(2)).child(
                        Stack::new()
                            .clear_background(true)
                            .child(TextNode::new("Hi").style(highlight)),
                    ),
                )
                .into_descriptor(),
        );

        let renderer = RatatuiRenderer::new();
        let buffer = renderer
            .render_to_buffer(&mut runtime, root, 10, 1)
            .expect("render to buffer");

        // Columns 0..2 retain "XX", 2..8 are cleared by inner Stack with "Hi" at 2..4, 8..10 retain "XX".
        assert_eq!(buffer_to_string(&buffer), "XXHi    XX");
        let cell = buffer.cell((2, 0)).expect("cell at (2, 0)");
        assert_eq!(cell.symbol(), "H");
        assert_eq!(cell.fg, Color::Yellow);
        assert!(cell.modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn draw_row_with_spacer_and_styled_children() {
        let mut runtime = Runtime::new();
        let root = runtime.mount_root(
            Row::new()
                .child_with(Constraint::Length(3), UiNode::text("ABC"))
                .child(Spacer::new())
                .child_with(Constraint::Length(2), UiNode::text("YZ"))
                .into_descriptor(),
        );

        let renderer = RatatuiRenderer::new();
        let buffer = renderer
            .render_to_buffer(&mut runtime, root, 10, 1)
            .expect("render to buffer");

        assert_eq!(buffer_to_string(&buffer), "ABC     YZ");
    }
}
