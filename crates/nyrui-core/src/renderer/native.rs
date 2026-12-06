//! Direct Ratatui interoperability escape hatches (`NativeWidget<W>` and `CanvasDraw`).
//!
//! Implements the Ratatui escape hatches specified in **RFC-0001 §10.2**:
//! - [`NativeWidget`]: Wraps any [`ratatui::widgets::Widget`] so it can be embedded directly
//!   anywhere in a [`UiNode`] tree, respecting parent layout constraints, keys, and clipping.
//! - [`CanvasDraw`]: Wraps a synchronous drawing closure `Fn(&mut ratatui::Frame<'_>, Rect)`
//!   executed during Phase 5 (Terminal Draw Pass) without storing `Frame` lifetimes in the arena.

use crate::component::{Component, ComponentContext, RenderContext};
use crate::id::{Key, NodeKey};
use crate::node::{ComponentDescriptor, UiNode};
use crate::props::Props;

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::widgets::Widget;
use std::any::type_name;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

// -----------------------------------------------------------------------------
// NativeWidget<W>
// -----------------------------------------------------------------------------

/// Declarative escape-hatch builder wrapping any [`ratatui::widgets::Widget`] so it can be
/// placed directly inside a Nyrui [`UiNode`] tree (**RFC-0001 §10.2**).
///
/// During Phase 4 (Layout Pass), `NativeWidget<W>` participates in layout using its optional
/// [`Constraint`]. During Phase 5 (Terminal Draw Pass), its inner Ratatui widget is rendered
/// directly into [`ratatui::Frame`] at the node's cached and clipped
/// [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
///
/// Two rendering strategies are supported:
/// - **Clone-based (default):** [`NativeWidget::into_node`], [`NativeWidget::into_descriptor`],
///   and `From<NativeWidget<W>> for UiNode` work for any `W: Widget + Clone + 'static` (covering
///   all built-in Ratatui widgets such as `Sparkline`, `Block`, `Paragraph`, `Gauge`, `List`,
///   `Table`, `BarChart`, `Chart`, and `Tabs`, as well as cloneable custom widgets).
/// - **Zero-clone reference-based:** [`NativeWidget::into_node_by_ref`] and
///   [`NativeWidget::into_descriptor_by_ref`] work for any `W: 'static` where `&W: Widget`
///   (including all built-in Ratatui widgets and non-`Clone` widgets such as `Canvas`).
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::{Column, Constraint};
/// use nyrui_core::renderer::{NativeWidget, RatatuiRenderer, buffer_to_string};
/// use nyrui_core::runtime::Runtime;
/// use ratatui::widgets::{Block, Sparkline};
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(
///     Column::new()
///         .child(
///             NativeWidget::new(Block::bordered().title("CPU"))
///                 .constraint(Constraint::Length(3)),
///         )
///         .child(
///             NativeWidget::new(Sparkline::default().data([0, 4, 8]).max(8))
///                 .constraint(Constraint::Length(1)),
///         )
///         .into_descriptor(),
/// );
///
/// let buffer = RatatuiRenderer::new()
///     .render_to_buffer(&mut runtime, root, 10, 4)
///     .expect("render frame");
/// assert!(buffer_to_string(&buffer).contains("CPU"));
/// ```
pub struct NativeWidget<W> {
    widget: W,
    constraint: Option<Constraint>,
    key: NodeKey,
}

impl<W> NativeWidget<W> {
    /// Wraps a Ratatui widget `W` in a [`NativeWidget`] builder with default positional identity.
    #[inline]
    #[must_use]
    pub const fn new(widget: W) -> Self {
        Self {
            widget,
            constraint: None,
            key: NodeKey::positional(0, 0),
        }
    }

    /// Attaches a layout [`Constraint`] applied when placed inside a linear layout (`Row` / `Column`).
    #[inline]
    #[must_use]
    pub const fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this widget node.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Assigns an explicit or positional [`NodeKey`] to this widget node.
    #[inline]
    #[must_use]
    pub fn with_node_key(mut self, key: NodeKey) -> Self {
        self.key = key;
        self
    }

    /// Returns a shared reference to the wrapped Ratatui widget.
    #[inline]
    #[must_use]
    pub const fn widget(&self) -> &W {
        &self.widget
    }

    /// Unwraps and returns the inner Ratatui widget.
    #[inline]
    #[must_use]
    pub fn into_inner(self) -> W {
        self.widget
    }
}

impl<W: Widget + Clone + 'static> NativeWidget<W> {
    /// Converts this [`NativeWidget`] into a [`ComponentDescriptor`] backed by
    /// [`NativeWidgetComponent`], cloning the widget on each Phase 5 draw pass so the
    /// mounted node can be redrawn across arbitrary frames.
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let mut desc = ComponentDescriptor::of::<NativeWidgetComponent<W>>(
            NativeWidgetProps {
                widget: self.widget,
            },
            self.key,
        );
        desc.constraint = self.constraint;
        desc
    }

    /// Converts this [`NativeWidget`] into a [`UiNode::Component`] ready to embed in any layout.
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl<W: 'static> NativeWidget<W>
where
    for<'a> &'a W: Widget,
{
    /// Converts this [`NativeWidget`] into a [`ComponentDescriptor`] backed by
    /// [`NativeWidgetRefComponent`], drawing `&self.widget` directly with zero per-frame cloning.
    ///
    /// Works for all built-in Ratatui widgets and any custom widget implementing `Widget` for `&W`,
    /// even when `W` does not implement [`Clone`].
    #[inline]
    #[must_use]
    pub fn into_descriptor_by_ref(self) -> ComponentDescriptor {
        let mut desc = ComponentDescriptor::of::<NativeWidgetRefComponent<W>>(
            NativeWidgetProps {
                widget: self.widget,
            },
            self.key,
        );
        desc.constraint = self.constraint;
        desc
    }

    /// Converts this [`NativeWidget`] into a [`UiNode::Component`] rendered by reference without
    /// cloning on each frame.
    #[inline]
    #[must_use]
    pub fn into_node_by_ref(self) -> UiNode {
        UiNode::Component(self.into_descriptor_by_ref())
    }
}

impl<W: Widget + Clone + 'static> From<NativeWidget<W>> for UiNode {
    #[inline]
    fn from(native: NativeWidget<W>) -> Self {
        native.into_node()
    }
}

impl<W: Clone> Clone for NativeWidget<W> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            widget: self.widget.clone(),
            constraint: self.constraint,
            key: self.key.clone(),
        }
    }
}

impl<W> fmt::Debug for NativeWidget<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWidget")
            .field("widget_type", &type_name::<W>())
            .field("constraint", &self.constraint)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// Properties stored in the arena for [`NativeWidgetComponent`] and [`NativeWidgetRefComponent`].
pub struct NativeWidgetProps<W: 'static> {
    /// The owned Ratatui widget drawn during Phase 5.
    pub widget: W,
}

impl<W: 'static> Props for NativeWidgetProps<W> {}

impl<W: Clone + 'static> Clone for NativeWidgetProps<W> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            widget: self.widget.clone(),
        }
    }
}

impl<W: 'static> fmt::Debug for NativeWidgetProps<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWidgetProps")
            .field("widget_type", &type_name::<W>())
            .finish_non_exhaustive()
    }
}

/// Mounted leaf component backing [`NativeWidget::into_node`] for `W: Widget + Clone + 'static`.
pub struct NativeWidgetComponent<W: Widget + Clone + 'static> {
    _marker: PhantomData<fn() -> W>,
}

impl<W: Widget + Clone + 'static> fmt::Debug for NativeWidgetComponent<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWidgetComponent")
            .field("widget_type", &type_name::<W>())
            .finish()
    }
}

impl<W: Widget + Clone + 'static> Component for NativeWidgetComponent<W> {
    type Props = NativeWidgetProps<W>;
    type Message = ();

    #[inline]
    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            _marker: PhantomData,
        }
    }

    #[inline]
    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::Empty
    }

    #[inline]
    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        frame.render_widget(props.widget.clone(), area);
    }
}

/// Mounted leaf component backing [`NativeWidget::into_node_by_ref`] for widgets implementing
/// `Widget` on `&W` (zero per-frame cloning).
pub struct NativeWidgetRefComponent<W: 'static>
where
    for<'a> &'a W: Widget,
{
    _marker: PhantomData<fn() -> W>,
}

impl<W: 'static> fmt::Debug for NativeWidgetRefComponent<W>
where
    for<'a> &'a W: Widget,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWidgetRefComponent")
            .field("widget_type", &type_name::<W>())
            .finish()
    }
}

impl<W: 'static> Component for NativeWidgetRefComponent<W>
where
    for<'a> &'a W: Widget,
{
    type Props = NativeWidgetProps<W>;
    type Message = ();

    #[inline]
    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            _marker: PhantomData,
        }
    }

    #[inline]
    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::Empty
    }

    #[inline]
    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        frame.render_widget(&props.widget, area);
    }
}

// -----------------------------------------------------------------------------
// CanvasDraw
// -----------------------------------------------------------------------------

/// Shared single-threaded drawing callback invoked synchronously during Phase 5.
pub type CanvasDrawFn = Rc<dyn Fn(&mut Frame<'_>, Rect)>;

/// Declarative escape-hatch node executing a custom `Fn(&mut ratatui::Frame<'_>, Rect)` closure
/// synchronously during Phase 5 (Terminal Draw Pass) (**RFC-0001 §10.2**).
///
/// Because the closure is invoked only inside the active draw pass with a higher-ranked
/// `for<'a> Fn(&mut Frame<'a>, Rect)` signature, `ratatui::Frame<'_>` lifetimes never leak into
/// [`UiNode`] or the persistent component arena.
///
/// Useful for embedding custom Ratatui drawing logic, stateful widgets (`render_stateful_widget`),
/// or direct `frame.buffer_mut()` manipulation while still participating in Nyrui's layout and
/// clipping pipeline.
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::{Column, Constraint};
/// use nyrui_core::renderer::{CanvasDraw, RatatuiRenderer, buffer_to_string};
/// use nyrui_core::runtime::Runtime;
/// use ratatui::widgets::Block;
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(
///     Column::new()
///         .child(
///             CanvasDraw::new(|frame, area| {
///                 frame.render_widget(Block::bordered().title("Custom"), area);
///             })
///             .constraint(Constraint::Length(3)),
///         )
///         .into_descriptor(),
/// );
///
/// let buffer = RatatuiRenderer::new()
///     .render_to_buffer(&mut runtime, root, 10, 3)
///     .expect("render frame");
/// assert!(buffer_to_string(&buffer).contains("Custom"));
/// ```
#[derive(Clone)]
pub struct CanvasDraw {
    draw_fn: CanvasDrawFn,
    constraint: Option<Constraint>,
    key: NodeKey,
}

impl CanvasDraw {
    /// Creates a new [`CanvasDraw`] node from any `'static` drawing closure.
    #[inline]
    #[must_use]
    pub fn new<F>(draw_fn: F) -> Self
    where
        F: Fn(&mut Frame<'_>, Rect) + 'static,
    {
        Self {
            draw_fn: Rc::new(draw_fn),
            constraint: None,
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a [`CanvasDraw`] node from an existing reference-counted [`CanvasDrawFn`].
    #[inline]
    #[must_use]
    pub const fn from_rc(draw_fn: CanvasDrawFn) -> Self {
        Self {
            draw_fn,
            constraint: None,
            key: NodeKey::positional(0, 0),
        }
    }

    /// Attaches a layout [`Constraint`] applied when placed inside a linear layout (`Row` / `Column`).
    #[inline]
    #[must_use]
    pub const fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this canvas node.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Assigns an explicit or positional [`NodeKey`] to this canvas node.
    #[inline]
    #[must_use]
    pub fn with_node_key(mut self, key: NodeKey) -> Self {
        self.key = key;
        self
    }

    /// Converts this [`CanvasDraw`] node into a [`ComponentDescriptor`] backed by
    /// [`CanvasDrawComponent`].
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let mut desc = ComponentDescriptor::of::<CanvasDrawComponent>(
            CanvasDrawProps {
                draw_fn: self.draw_fn,
            },
            self.key,
        );
        desc.constraint = self.constraint;
        desc
    }

    /// Converts this [`CanvasDraw`] node into a [`UiNode::Component`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl From<CanvasDraw> for UiNode {
    #[inline]
    fn from(canvas: CanvasDraw) -> Self {
        canvas.into_node()
    }
}

impl fmt::Debug for CanvasDraw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanvasDraw")
            .field("draw_fn", &Rc::as_ptr(&self.draw_fn))
            .field("constraint", &self.constraint)
            .field("key", &self.key)
            .finish()
    }
}

/// Properties stored in the arena for [`CanvasDrawComponent`].
#[derive(Clone)]
pub struct CanvasDrawProps {
    /// Closure executed synchronously during Phase 5 with `&mut Frame<'_>` and cached `Rect`.
    pub draw_fn: CanvasDrawFn,
}

impl Props for CanvasDrawProps {
    #[inline]
    fn props_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.draw_fn, &other.draw_fn)
    }
}

impl fmt::Debug for CanvasDrawProps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanvasDrawProps")
            .field("draw_fn", &Rc::as_ptr(&self.draw_fn))
            .finish()
    }
}

/// Mounted leaf component executing a [`CanvasDraw`] closure during Phase 5.
#[derive(Copy, Clone, Debug, Default)]
pub struct CanvasDrawComponent;

impl Component for CanvasDrawComponent {
    type Props = CanvasDrawProps;
    type Message = ();

    #[inline]
    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    #[inline]
    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::Empty
    }

    #[inline]
    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        (props.draw_fn)(frame, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Column, Row};
    use crate::renderer::{RatatuiRenderer, buffer_to_string};
    use crate::runtime::Runtime;
    use ratatui::buffer::Buffer;
    use ratatui::widgets::{Block, Borders, Paragraph, Sparkline};
    use std::cell::Cell;

    #[test]
    fn native_widget_renders_sparkline_and_block_on_test_backend() {
        let mut runtime = Runtime::new();
        let metrics = [0u64, 2, 4, 6, 8];

        let root = runtime.mount_root(
            Column::new()
                .child(
                    NativeWidget::new(Block::bordered().title("Metrics"))
                        .constraint(Constraint::Length(3)),
                )
                .child(
                    NativeWidget::new(Sparkline::default().data(metrics).max(8))
                        .constraint(Constraint::Length(1)),
                )
                .into_descriptor(),
        );

        let renderer = RatatuiRenderer::new();
        let buffer = renderer
            .render_to_buffer(&mut runtime, root, 12, 4)
            .expect("render native widgets");

        // Compare directly against ratatui's own Sparkline and Block rendering for exact parity.
        let mut expected = Buffer::empty(Rect::new(0, 0, 12, 4));
        Block::bordered()
            .title("Metrics")
            .render(Rect::new(0, 0, 12, 3), &mut expected);
        Sparkline::default()
            .data(metrics)
            .max(8)
            .render(Rect::new(0, 3, 12, 1), &mut expected);

        assert_eq!(buffer, expected);
    }

    #[test]
    fn native_widget_by_ref_draws_non_clone_widget_across_multiple_frames() {
        struct NonCloneBanner(&'static str);

        impl Widget for &NonCloneBanner {
            fn render(self, area: Rect, buf: &mut Buffer) {
                Paragraph::new(self.0).render(area, buf);
            }
        }

        let mut runtime = Runtime::new();
        let root = runtime.mount_root(
            NativeWidget::new(NonCloneBanner("ZeroClone"))
                .with_key("banner")
                .into_descriptor_by_ref(),
        );

        let renderer = RatatuiRenderer::new();
        let mut terminal = RatatuiRenderer::test_terminal(12, 1).expect("test terminal");

        // Render two consecutive frames without re-reconciling to verify zero-clone persistence.
        renderer
            .render_frame(&mut terminal, &mut runtime, root)
            .expect("frame 1");
        assert_eq!(
            buffer_to_string(terminal.backend().buffer()),
            "ZeroClone   "
        );

        renderer
            .render_frame(&mut terminal, &mut runtime, root)
            .expect("frame 2");
        assert_eq!(
            buffer_to_string(terminal.backend().buffer()),
            "ZeroClone   "
        );
    }

    #[test]
    fn canvas_draw_executes_synchronously_with_cached_layout_rect() {
        let recorded_area = Rc::new(Cell::new(Rect::ZERO));
        let recorded_clone = recorded_area.clone();

        let mut runtime = Runtime::new();
        let root = runtime.mount_root(
            Row::new()
                .child_with(Constraint::Length(4), UiNode::text("Left"))
                .child(
                    CanvasDraw::new(move |frame, area| {
                        recorded_clone.set(area);
                        let block = Block::default().borders(Borders::ALL).title("Draw");
                        frame.render_widget(block, area);
                    })
                    .constraint(Constraint::Fill(1)),
                )
                .into_descriptor(),
        );

        let renderer = RatatuiRenderer::new();
        let buffer = renderer
            .render_to_buffer(&mut runtime, root, 12, 3)
            .expect("render canvas draw");

        assert_eq!(recorded_area.get(), Rect::new(4, 0, 8, 3));
        assert_eq!(
            buffer_to_string(&buffer),
            "Left┌Draw──┐\n    │      │\n    └──────┘"
        );
    }
}
