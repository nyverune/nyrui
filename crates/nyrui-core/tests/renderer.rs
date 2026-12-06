//! Integration and headless `TestBackend` snapshot tests for `nyrui_core::renderer`
//! (Phase 5 Terminal Draw Pass & RAII `TerminalGuard`).

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::NodeKey;
use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Grid, Padding, Rect, Row, ScrollArea, ScrollAreaMsg,
    Spacer, SplitPane, SplitPaneMsg, Stack,
};
use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{
    CanvasDraw, NativeWidget, RatatuiRenderer, TerminalGuard, TerminalGuardConfig,
    buffer_to_string, install_panic_hook, is_panic_hook_installed,
};
use nyrui_core::runtime::Runtime;

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, List, ListItem, ListState, Sparkline, Widget};
use ratatui::{Frame, Viewport};
use std::cell::{Cell, RefCell};
use std::io::{self, Write};
use std::panic;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// -----------------------------------------------------------------------------
// Custom primitive component demonstrating `Component::draw` + child `render`
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct BorderedBoxProps {
    title: SharedStr,
    body: SharedStr,
}

impl Props for BorderedBoxProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct BorderedBox;

impl Component for BorderedBox {
    type Props = BorderedBoxProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        Container::new()
            .padding(Padding::all(1))
            .child(UiNode::text(props.body.clone()))
            .into_node()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::bordered().title(props.title.as_str());
        frame.render_widget(block, area);
    }
}

// -----------------------------------------------------------------------------
// Headless `TestBackend` Snapshot Tests
// -----------------------------------------------------------------------------

#[test]
fn headless_test_backend_nested_layout_tree_snapshot() {
    let mut runtime = Runtime::new();

    let header_style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
    let footer_style = Style::new().fg(Color::DarkGray);

    // 32 × 9 nested dashboard layout:
    // - Header Row (height 1): "NYRUI" | Spacer | "v0.1"
    // - Body Row (Fill 1, height 7):
    //   - Left Sidebar Container (width 10, padding 1): Column of "Nav", "Home", "Logs"
    //   - Right Main Column (Fill 1, width 22):
    //     - Top BorderedBox (height 4): title "Stats", body "CPU: 12%"
    //     - Bottom 2×1 Grid (Fill 1, height 3): "A: 1", "B: 2"
    // - Footer Row (height 1): "Ready"
    let root = runtime.mount_root(
        Column::new()
            .child(
                Row::new()
                    .constraint(Constraint::Length(1))
                    .child_with(
                        Constraint::Length(5),
                        TextNode::new("NYRUI").style(header_style),
                    )
                    .child(Spacer::new())
                    .child_with(Constraint::Length(4), UiNode::text("v0.1")),
            )
            .child(
                Row::new()
                    .constraint(Constraint::Fill(1))
                    .child(
                        Container::new()
                            .width(Constraint::Length(10))
                            .padding(Padding::all(1))
                            .child(
                                Column::new()
                                    .child_with(Constraint::Length(1), UiNode::text("Nav"))
                                    .child_with(Constraint::Length(1), UiNode::text("Home"))
                                    .child_with(Constraint::Length(1), UiNode::text("Logs")),
                            ),
                    )
                    .child(
                        Column::new()
                            .constraint(Constraint::Fill(1))
                            .child_with(
                                Constraint::Length(4),
                                UiNode::Component(ComponentDescriptor::of::<BorderedBox>(
                                    BorderedBoxProps {
                                        title: SharedStr::from("Stats"),
                                        body: SharedStr::from("CPU: 12%"),
                                    },
                                    NodeKey::explicit("stats_box"),
                                )),
                            )
                            .child(
                                Grid::new()
                                    .constraint(Constraint::Fill(1))
                                    .columns([Constraint::Length(11), Constraint::Length(11)])
                                    .rows([Constraint::Fill(1)])
                                    .child(UiNode::text("A: 1"))
                                    .child(UiNode::text("B: 2")),
                            ),
                    ),
            )
            .child(Row::new().constraint(Constraint::Length(1)).child_with(
                Constraint::Fill(1),
                TextNode::new("Ready").style(footer_style),
            ))
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(32, 9).expect("create TestBackend terminal");
    let stats = renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("render nested layout frame");

    assert_eq!(stats.area, Rect::new(0, 0, 32, 9));
    assert_eq!(stats.nodes_culled, 0);
    assert!(stats.nodes_visited >= 15);

    let expected_lines = [
        "NYRUI                       v0.1",
        "          ┌Stats───────────────┐",
        " Nav      │CPU: 12%            │",
        " Home     │                    │",
        " Logs     └────────────────────┘",
        "          A: 1       B: 2       ",
        "                                ",
        "                                ",
        "Ready                           ",
    ];
    let expected_snapshot = expected_lines.join("\n");
    let buffer = terminal.backend().buffer();

    assert_eq!(buffer_to_string(buffer), expected_snapshot);

    // Verify styles propagated onto exact cells
    let n_cell = buffer.cell((0, 0)).expect("header cell");
    assert_eq!(n_cell.symbol(), "N");
    assert_eq!(n_cell.fg, Color::Cyan);
    assert!(n_cell.modifier.contains(Modifier::BOLD));

    let r_cell = buffer.cell((0, 8)).expect("footer cell");
    assert_eq!(r_cell.symbol(), "R");
    assert_eq!(r_cell.fg, Color::DarkGray);
}

#[test]
fn reactive_signal_update_rerenders_test_backend_buffer() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct CounterProps {
        count: Signal<u32>,
    }
    impl Props for CounterProps {
        fn props_eq(&self, other: &Self) -> bool {
            self == other
        }
    }

    #[derive(Debug)]
    struct CounterView;
    impl Component for CounterView {
        type Props = CounterProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            let value = props.count.get(ctx);
            Row::new()
                .child_with(Constraint::Length(7), UiNode::text("Count: "))
                .child_with(Constraint::Fill(1), UiNode::text(value.to_string()))
                .into_node()
        }
    }

    let mut runtime = Runtime::new();
    let count = runtime.reactive_graph.create_signal(1u32);
    let root = runtime.mount_root(ComponentDescriptor::of::<CounterView>(
        CounterProps { count },
        NodeKey::explicit("counter"),
    ));

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(14, 1).expect("test terminal");

    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("initial draw");
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "Count: 1      "
    );

    runtime.batch(|cx| {
        count.set(cx, 42);
    });

    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("updated draw");
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "Count: 42     "
    );
}

#[test]
fn split_pane_resize_updates_rendered_snapshot() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        SplitPane::horizontal(0.5)
            .divider_size(2)
            .first(UiNode::text("LEFT"))
            .second(UiNode::text("RIGHT"))
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(20, 2).expect("test terminal");

    // Initial 0.5 split with divider 2 => usable 18 => first [0..9), divider [9..11), second [11..20)
    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("initial split draw");
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "LEFT       RIGHT    \n                    "
    );

    // Resize to ratio 0.25 => usable 18 * 0.25 = 4.5 -> 5 => first [0..5), divider [5..7), second [7..20)
    runtime.send_message(root, SplitPaneMsg::SetRatio(0.25));
    runtime.flush();

    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("resized split draw");
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "LEFT   RIGHT        \n                    "
    );
}

#[test]
fn scroll_area_culls_offscreen_children_and_updates_on_scroll() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        ScrollArea::new()
            .content_height(6)
            .child(
                Column::new()
                    .child_with(Constraint::Length(1), UiNode::text("Line 0"))
                    .child_with(Constraint::Length(1), UiNode::text("Line 1"))
                    .child_with(Constraint::Length(1), UiNode::text("Line 2"))
                    .child_with(Constraint::Length(1), UiNode::text("Line 3"))
                    .child_with(Constraint::Length(1), UiNode::text("Line 4"))
                    .child_with(Constraint::Length(1), UiNode::text("Line 5")),
            )
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(10, 3).expect("test terminal");

    // Offset (0, 0): Lines 0..=2 visible, Lines 3..=5 culled
    let stats = renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("initial scroll draw");
    assert_eq!(stats.nodes_culled, 3);
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "Line 0    \nLine 1    \nLine 2    "
    );

    // Scroll down by 2: Lines 2..=4 visible, Lines 0, 1, 5 culled
    runtime.send_message(root, ScrollAreaMsg::ScrollBy { dx: 0, dy: 2 });
    runtime.flush();

    let stats_scrolled = renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("scrolled draw");
    assert_eq!(stats_scrolled.nodes_culled, 3);
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "Line 2    \nLine 3    \nLine 4    "
    );
}

#[test]
fn draw_with_overlays_clears_modal_region_and_draws_on_top() {
    let mut runtime = Runtime::new();

    let main_root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("11111111111111111111"))
            .child_with(Constraint::Length(1), UiNode::text("22222222222222222222"))
            .child_with(Constraint::Length(1), UiNode::text("33333333333333333333"))
            .child_with(Constraint::Length(1), UiNode::text("44444444444444444444"))
            .child_with(Constraint::Length(1), UiNode::text("55555555555555555555"))
            .into_descriptor(),
    );

    let modal_root = runtime.mount_root(
        Container::new()
            .width(Constraint::Length(12))
            .height(Constraint::Length(3))
            .alignment(Alignment::CENTER)
            .child(UiNode::Component(ComponentDescriptor::of::<BorderedBox>(
                BorderedBoxProps {
                    title: SharedStr::from("Modal"),
                    body: SharedStr::from("Confirm?"),
                },
                NodeKey::explicit("modal"),
            )))
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(20, 5).expect("test terminal");

    terminal
        .draw(|frame| {
            let viewport = frame.area();
            runtime.layout(main_root, viewport);
            runtime.layout(modal_root, viewport);
            renderer.draw_with_overlays(frame, &runtime.arena, main_root, &[modal_root]);
        })
        .expect("draw with overlay");

    let expected = Buffer::with_lines([
        "11111111111111111111",
        "2222┌Modal─────┐2222",
        "3333│Confirm?  │3333",
        "4444└──────────┘4444",
        "55555555555555555555",
    ]);

    assert_eq!(terminal.backend().buffer(), &expected);
}

#[test]
fn draw_terminal_clips_safely_when_frame_smaller_than_cached_layout() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("ABCDEFGHIJ"))
            .child_with(Constraint::Length(1), UiNode::text("0123456789"))
            .child_with(Constraint::Length(1), UiNode::text("OFFSCREEN!"))
            .into_descriptor(),
    );

    // Lay out for 10×3, then draw into a smaller 5×2 frame without re-running layout.
    runtime.layout(root, Rect::new(0, 0, 10, 3));

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(5, 2).expect("small test terminal");
    let stats = renderer
        .draw_terminal(&mut terminal, &runtime.arena, root)
        .expect("clipped draw");

    assert_eq!(stats.nodes_culled, 1);
    assert_eq!(
        buffer_to_string(terminal.backend().buffer()),
        "ABCDE\n01234"
    );
}

#[test]
fn draw_runtime_method_and_stale_node_safety() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(Stack::new().child(UiNode::text("Direct")).into_descriptor());

    let mut terminal = RatatuiRenderer::test_terminal(8, 1).expect("test terminal");
    terminal
        .draw(|frame| {
            runtime.layout(root, frame.area());
            let stats = runtime.draw(frame, root);
            assert_eq!(stats.nodes_visited, 2);
        })
        .expect("runtime.draw");

    assert_eq!(buffer_to_string(terminal.backend().buffer()), "Direct  ");

    // Unmount root and verify stale NodeId draws cleanly as a no-op.
    runtime.arena.remove(root);
    terminal
        .draw(|frame| {
            let stats = runtime.draw(frame, root);
            assert_eq!(stats.nodes_visited, 0);
            assert_eq!(stats.nodes_culled, 0);
        })
        .expect("stale draw");
}

// -----------------------------------------------------------------------------
// `CrosstermBackend` + `TerminalGuard` Integration Tests
// -----------------------------------------------------------------------------

#[derive(Clone, Default)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl CaptureWriter {
    fn output(&self) -> String {
        let guard = self.0.lock().expect("capture mutex");
        String::from_utf8_lossy(&guard).into_owned()
    }
}

impl Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("capture mutex").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn crossterm_backend_renders_tree_through_terminal_guard_and_restores_on_drop() {
    let sink = CaptureWriter::default();
    let config = TerminalGuardConfig::interactive()
        .raw_mode(false)
        .install_panic_hook(false)
        .viewport(Viewport::Fixed(Rect::new(0, 0, 20, 2)));

    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("Nyrui Crossterm"))
            .child_with(Constraint::Length(1), UiNode::text("Phase 5 Active"))
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();

    {
        let mut guard =
            TerminalGuard::with_writer(sink.clone(), config).expect("enter guard with writer");
        let stats = renderer
            .render_frame(guard.terminal_mut(), &mut runtime, root)
            .expect("render onto CrosstermBackend");
        assert_eq!(stats.area, Rect::new(0, 0, 20, 2));
        assert_eq!(stats.nodes_visited, 3);
    }

    let emitted = sink.output();
    // Entered alternate screen & hid cursor
    assert!(emitted.contains("\x1b[?1049h"));
    assert!(emitted.contains("\x1b[?25l"));
    // Rendered frame contents reached CrosstermBackend writer (Ratatui's buffer diff may skip
    // unchanged space cells with cursor-move sequences between words).
    assert!(emitted.contains("Nyrui"));
    assert!(emitted.contains("Crossterm"));
    assert!(emitted.contains("Phase"));
    assert!(emitted.contains("Active"));
    // Cleanly restored cursor & exited alternate screen on drop
    assert!(emitted.contains("\x1b[?25h"));
    assert!(emitted.contains("\x1b[?1049l"));
}

#[test]
fn terminal_guard_restores_on_panic_and_panic_hook_is_installed() {
    install_panic_hook();
    assert!(is_panic_hook_installed());

    let sink = CaptureWriter::default();
    let sink_inner = sink.clone();

    let result = panic::catch_unwind(panic::AssertUnwindSafe(move || {
        let config = TerminalGuardConfig::interactive()
            .raw_mode(false)
            .install_panic_hook(false)
            .viewport(Viewport::Fixed(Rect::new(0, 0, 10, 2)));
        let _guard = TerminalGuard::with_writer(sink_inner, config).expect("enter guard");
        panic!("intentional panic inside active TerminalGuard");
    }));

    assert!(result.is_err());

    let emitted = sink.output();
    assert!(emitted.contains("\x1b[?1049h"));
    assert!(emitted.contains("\x1b[?25l"));
    assert!(emitted.contains("\x1b[?25h"));
    assert!(emitted.contains("\x1b[?1049l"));
}

// -----------------------------------------------------------------------------
// Direct Ratatui Escape Hatch Tests (`NativeWidget<W>` & `CanvasDraw`)
// -----------------------------------------------------------------------------

#[test]
fn native_widget_sparkline_and_block_in_nested_layout_tree() {
    let mut runtime = Runtime::new();
    let metrics = [0u64, 2, 4, 6, 8, 6, 4, 2];
    let spark_style = Style::new().fg(Color::Green);

    // 20 × 5 layout:
    // - Top Stack (height 4): Block::bordered().title("CPU") layered behind padded Sparkline
    // - Bottom Row (height 1): label + UiNode::canvas_draw badge
    let root = runtime.mount_root(
        Column::new()
            .child(
                Stack::new()
                    .constraint(Constraint::Length(4))
                    .child(NativeWidget::new(Block::bordered().title("CPU")))
                    .child(
                        Container::new().padding(Padding::all(1)).child(
                            NativeWidget::new(
                                Sparkline::default().data(metrics).max(8).style(spark_style),
                            )
                            .with_key("cpu_sparkline"),
                        ),
                    ),
            )
            .child(
                Row::new()
                    .constraint(Constraint::Length(1))
                    .child_with(Constraint::Length(8), UiNode::text("Status: "))
                    .child(
                        CanvasDraw::new(|frame, area| {
                            frame.render_widget(
                                ratatui::text::Span::styled("OK", Style::new().fg(Color::Cyan)),
                                area,
                            );
                        })
                        .constraint(Constraint::Fill(1)),
                    ),
            )
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let buffer = renderer
        .render_to_buffer(&mut runtime, root, 20, 5)
        .expect("render escape-hatch tree");

    // Build expected buffer using native Ratatui widgets directly.
    let mut expected = Buffer::empty(Rect::new(0, 0, 20, 5));
    Block::bordered()
        .title("CPU")
        .render(Rect::new(0, 0, 20, 4), &mut expected);
    Sparkline::default()
        .data(metrics)
        .max(8)
        .style(spark_style)
        .render(Rect::new(1, 1, 18, 2), &mut expected);
    ratatui::text::Text::raw("Status: ").render(Rect::new(0, 4, 8, 1), &mut expected);
    ratatui::text::Span::styled("OK", Style::new().fg(Color::Cyan))
        .render(Rect::new(8, 4, 12, 1), &mut expected);

    assert_eq!(buffer, expected);
}

#[test]
fn reactive_signal_updates_native_widget_sparkline_preserving_node_id() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct MetricsProps {
        data: Signal<Vec<u64>>,
    }
    impl Props for MetricsProps {
        fn props_eq(&self, other: &Self) -> bool {
            self == other
        }
    }

    #[derive(Debug)]
    struct MetricsPanel;
    impl Component for MetricsPanel {
        type Props = MetricsProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            let values = props.data.get(ctx);
            UiNode::native_widget(
                Sparkline::default()
                    .block(Block::bordered().title("Load"))
                    .data(values)
                    .max(8),
            )
            .with_key("spark")
        }
    }

    let mut runtime = Runtime::new();
    let data = runtime.reactive_graph.create_signal(vec![0u64, 0, 8, 8]);
    let root = runtime.mount_root(ComponentDescriptor::of::<MetricsPanel>(
        MetricsProps { data },
        NodeKey::explicit("metrics_panel"),
    ));

    let spark_id_before = runtime.arena.get(root).expect("root").children[0];

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(10, 3).expect("test terminal");
    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("frame 1");

    let mut expected_1 = Buffer::empty(Rect::new(0, 0, 10, 3));
    Sparkline::default()
        .block(Block::bordered().title("Load"))
        .data([0u64, 0, 8, 8])
        .max(8)
        .render(Rect::new(0, 0, 10, 3), &mut expected_1);
    assert_eq!(terminal.backend().buffer(), &expected_1);

    // Update signal and verify in-place reconciliation preserves NodeId and updates Sparkline bars.
    runtime.batch(|cx| {
        data.set(cx, vec![8, 8, 0, 0]);
    });

    let spark_id_after = runtime.arena.get(root).expect("root").children[0];
    assert_eq!(spark_id_before, spark_id_after);

    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("frame 2");

    let mut expected_2 = Buffer::empty(Rect::new(0, 0, 10, 3));
    Sparkline::default()
        .block(Block::bordered().title("Load"))
        .data([8u64, 8, 0, 0])
        .max(8)
        .render(Rect::new(0, 0, 10, 3), &mut expected_2);
    assert_eq!(terminal.backend().buffer(), &expected_2);
}

#[test]
fn canvas_draw_renders_stateful_ratatui_list_without_frame_lifetime_leak() {
    let state = Rc::new(RefCell::new(ListState::default().with_selected(Some(1))));
    let state_for_draw = state.clone();

    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        UiNode::canvas_draw(move |frame, area| {
            let list = List::new([
                ListItem::new("Alpha"),
                ListItem::new("Beta"),
                ListItem::new("Gamma"),
            ])
            .highlight_symbol("> ");
            frame.render_stateful_widget(list, area, &mut state_for_draw.borrow_mut());
        })
        .into_descriptor_for_test(),
    );

    let renderer = RatatuiRenderer::new();
    let buffer = renderer
        .render_to_buffer(&mut runtime, root, 10, 3)
        .expect("render stateful list via CanvasDraw");

    assert_eq!(
        buffer_to_string(&buffer),
        "  Alpha   \n> Beta    \n  Gamma   "
    );
}

#[test]
fn scroll_area_culls_offscreen_canvas_draw_and_native_widget() {
    let draw_calls = Rc::new(Cell::new(0usize));
    let draw_calls_clone = draw_calls.clone();

    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        ScrollArea::new()
            .content_height(6)
            .child(
                Column::new()
                    .child(
                        NativeWidget::new(Block::bordered().title("Top"))
                            .constraint(Constraint::Length(3)),
                    )
                    .child(
                        CanvasDraw::new(move |frame, area| {
                            draw_calls_clone.set(draw_calls_clone.get() + 1);
                            frame.render_widget(Block::bordered().title("Bot"), area);
                        })
                        .constraint(Constraint::Length(3)),
                    ),
            )
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(10, 3).expect("test terminal");

    // At offset (0, 0), only "Top" is visible; "Bot" CanvasDraw is culled and never invoked.
    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("top scroll frame");
    assert_eq!(draw_calls.get(), 0);
    assert!(buffer_to_string(terminal.backend().buffer()).contains("Top"));

    // Scroll down by 3 rows: "Bot" enters viewport and its CanvasDraw closure runs.
    runtime.send_message(root, ScrollAreaMsg::ScrollBy { dx: 0, dy: 3 });
    runtime.flush();

    renderer
        .render_frame(&mut terminal, &mut runtime, root)
        .expect("bottom scroll frame");
    assert_eq!(draw_calls.get(), 1);
    assert!(buffer_to_string(terminal.backend().buffer()).contains("Bot"));
}

trait UiNodeTestExt {
    fn into_descriptor_for_test(self) -> ComponentDescriptor;
}

impl UiNodeTestExt for UiNode {
    fn into_descriptor_for_test(self) -> ComponentDescriptor {
        match self {
            UiNode::Component(desc) => desc,
            other => panic!("expected UiNode::Component, got {other:?}"),
        }
    }
}
