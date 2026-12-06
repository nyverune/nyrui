//! Milestone 3 Example & Verification Binary: Interactive Split-Pane Counter.
//!
//! Demonstrates all Phase 3 subsystems working together (**RFC-0001 §8, §9, §10 & §14**):
//! - Multi-pane resizable [`SplitPane`] layout with cached [`Rect`] geometry.
//! - [`NativeWidget`] Ratatui escape hatch (`Block` borders with live focus styling).
//! - [`nyrui_core::focus::FocusManager`] cyclic `Tab` / `Shift+Tab` traversal with `on_focus` / `on_blur` hooks.
//! - 3-phase Capture / Target / Bubble [`nyrui_core::events::EventDispatcher`] and spatial mouse [`hit_test`](nyrui_core::events::hit_test()).
//! - Centralized contextual [`Keymap`] with automatic [`nyrui_core::runtime::NodeFlags::TEXT_INPUT`] suppression.
//! - Dual execution: deterministic headless [`TestBackend`](ratatui::backend::TestBackend)
//!   verification by default, or live terminal UI with `--interactive` via [`TerminalGuard`].
//!
//! Run headless verification:
//! ```bash
//! cargo run -p m3_interactive_split_counter
//! ```
//!
//! Run interactive terminal UI:
//! ```bash
//! cargo run -p m3_interactive_split_counter -- --interactive
//! ```

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEvent, KeyModifiers, KeyScope, Keymap, MouseButton,
    MouseEvent, MouseEventKind, UiEvent,
};
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{Column, Constraint, Padding, Rect, Row, SplitPane, SplitPaneMsg};
use nyrui_core::node::{TextNode, UiNode};
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{NativeWidget, RatatuiRenderer, TerminalGuard, buffer_to_string};
use nyrui_core::runtime::Runtime;

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders};
use std::io;

// -----------------------------------------------------------------------------
// Contextual Keybinding Actions (RFC-0001 §8.3)
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum AppAction {
    Quit,
    ResetCounter,
    FocusNext,
    FocusPrev,
    ShrinkLeftPane,
    GrowLeftPane,
    Increment,
    Decrement,
}

fn build_keymap() -> Keymap<AppAction> {
    Keymap::new()
        .bind("ctrl+q", AppAction::Quit)
        .bind("ctrl+r", AppAction::ResetCounter)
        .bind("tab", AppAction::FocusNext)
        .bind("shift+tab", AppAction::FocusPrev)
        .bind("ctrl+left", AppAction::ShrinkLeftPane)
        .bind("ctrl+right", AppAction::GrowLeftPane)
        .bind_in(KeyScope::View("counter"), "+", AppAction::Increment)
        .bind_in(KeyScope::View("counter"), "k", AppAction::Increment)
        .bind_in(KeyScope::View("counter"), "-", AppAction::Decrement)
        .bind_in(KeyScope::View("counter"), "j", AppAction::Decrement)
}

// -----------------------------------------------------------------------------
// Interactive Components
// -----------------------------------------------------------------------------

#[derive(Clone)]
struct CounterButtonProps {
    label: &'static str,
    delta: i32,
    counter: Signal<i32>,
}

impl Props for CounterButtonProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.label == other.label && self.delta == other.delta && self.counter == other.counter
    }
}

struct CounterButton {
    delta: i32,
    counter: Signal<i32>,
}

impl Component for CounterButton {
    type Props = CounterButtonProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            delta: props.delta,
            counter: props.counter,
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.delta = new_props.delta;
        self.counter = new_props.counter;
        ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::Text(
            TextNode::new(props.label).style(Style::default().fg(Color::Black).bg(Color::Cyan)),
        )
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if matches!(phase, EventPhase::Target | EventPhase::Bubble) {
            if let UiEvent::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                ..
            }) = event
            {
                let delta = self.delta;
                self.counter.update(ctx, |val| *val += delta);
                return EventPropagation::Stop;
            }
        }
        EventPropagation::Continue
    }
}

#[derive(Clone)]
struct CounterPaneProps {
    counter: Signal<i32>,
}

impl Props for CounterPaneProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.counter == other.counter
    }
}

struct CounterPane;

impl Component for CounterPane {
    type Props = CounterPaneProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let count = props.counter.get(ctx);
        let focused = ctx.is_focused();
        let title = if focused {
            " Counter [FOCUSED] "
        } else {
            " Counter "
        };
        let border_style = if focused {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };

        let header = Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
            .border_style(border_style)
            .title(title);

        Column::new()
            .padding(Padding::horizontal(1))
            .child_with(Constraint::Length(2), NativeWidget::new(header).into_node())
            .child_with(
                Constraint::Length(1),
                UiNode::text(format!("Count: {count}")),
            )
            .child_with(
                Constraint::Length(1),
                Row::new()
                    .spacing(2)
                    .child_with(
                        Constraint::Length(7),
                        UiNode::component_of::<CounterButton>(CounterButtonProps {
                            label: " [ + ] ",
                            delta: 1,
                            counter: props.counter,
                        })
                        .with_key("inc_btn"),
                    )
                    .child_with(
                        Constraint::Length(7),
                        UiNode::component_of::<CounterButton>(CounterButtonProps {
                            label: " [ - ] ",
                            delta: -1,
                            counter: props.counter,
                        })
                        .with_key("dec_btn"),
                    )
                    .into_node(),
            )
            .child_with(Constraint::Fill(1), UiNode::text("Keys: k/+ inc, j/- dec"))
            .into_node()
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        ctx.invalidate();
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        ctx.invalidate();
    }
}

#[derive(Clone)]
struct NoteInputProps {
    note: Signal<String>,
}

impl Props for NoteInputProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.note == other.note
    }
}

struct NoteInput {
    note: Signal<String>,
}

impl Component for NoteInput {
    type Props = NoteInputProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self { note: props.note }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.note = new_props.note;
        ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let text = props.note.get(ctx);
        let focused = ctx.is_focused();
        let title = if focused {
            " Note Input [EDITING] "
        } else {
            " Note Input "
        };
        let border_style = if focused {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };

        let header = Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
            .border_style(border_style)
            .title(title);

        let display = if focused {
            format!("Note: {text}_")
        } else {
            format!("Note: {text}")
        };

        Column::new()
            .padding(Padding::horizontal(1))
            .child_with(Constraint::Length(2), NativeWidget::new(header).into_node())
            .child_with(Constraint::Length(1), UiNode::text(display))
            .child_with(
                Constraint::Fill(1),
                UiNode::text("Typing suppresses j/k/+/-"),
            )
            .into_node()
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        ctx.invalidate();
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        ctx.invalidate();
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase == EventPhase::Target {
            if let UiEvent::Key(KeyEvent {
                code, modifiers, ..
            }) = event
            {
                match code {
                    KeyCode::Char(c)
                        if modifiers.is_empty() || *modifiers == KeyModifiers::SHIFT =>
                    {
                        let ch = *c;
                        self.note.update(ctx, |s| s.push(ch));
                        return EventPropagation::Stop;
                    }
                    KeyCode::Backspace => {
                        self.note.update(ctx, |s| {
                            s.pop();
                        });
                        return EventPropagation::Stop;
                    }
                    _ => {}
                }
            }
        }
        EventPropagation::Continue
    }
}

// -----------------------------------------------------------------------------
// Application Controller
// -----------------------------------------------------------------------------

struct SplitCounterApp {
    runtime: Runtime,
    keymap: Keymap<AppAction>,
    root: NodeId,
    split_pane_id: NodeId,
    counter_pane_id: NodeId,
    note_input_id: NodeId,
    inc_btn_id: NodeId,
    counter: Signal<i32>,
    note: Signal<String>,
    should_quit: bool,
}

impl SplitCounterApp {
    fn new() -> Self {
        let mut runtime = Runtime::new();
        let counter = runtime.reactive_graph.create_signal(0i32);
        let note = runtime.reactive_graph.create_signal(String::new());

        let root = runtime.mount_root(
            Column::new()
                .child_with(
                    Constraint::Length(1),
                    UiNode::Text(
                        TextNode::new(" Nyrui M3: Split-Pane Counter & Contextual Keymap ")
                            .style(Style::default().fg(Color::White).bg(Color::Blue)),
                    ),
                )
                .child_with(
                    Constraint::Fill(1),
                    SplitPane::horizontal(0.5)
                        .divider_size(1)
                        .panes(
                            UiNode::component_of::<CounterPane>(CounterPaneProps { counter })
                                .with_key("counter_pane")
                                .focusable(true)
                                .tab_index(1),
                            UiNode::component_of::<NoteInput>(NoteInputProps { note })
                                .with_key("note_input")
                                .focusable(true)
                                .text_input(true)
                                .tab_index(2),
                        )
                        .with_key("main_split")
                        .into_node(),
                )
                .child_with(
                    Constraint::Length(1),
                    UiNode::text(
                        " Tab: focus | k/+ j/-: count | Ctrl+R: reset | Ctrl+Arrows: resize | Ctrl+Q: quit",
                    ),
                )
                .into_descriptor(),
        );

        let split_pane_id = find_by_key(&runtime, "main_split");
        let counter_pane_id = find_by_key(&runtime, "counter_pane");
        let note_input_id = find_by_key(&runtime, "note_input");
        let inc_btn_id = find_by_key(&runtime, "inc_btn");

        Self {
            runtime,
            keymap: build_keymap(),
            root,
            split_pane_id,
            counter_pane_id,
            note_input_id,
            inc_btn_id,
            counter,
            note,
            should_quit: false,
        }
    }

    fn handle_event(&mut self, event: &UiEvent, viewport: &mut Rect) {
        match event {
            UiEvent::Key(key) => {
                if let Some(&action) =
                    self.keymap
                        .resolve_in_runtime(&self.runtime, Some("counter"), false, key)
                {
                    self.execute_action(action);
                } else {
                    self.runtime
                        .dispatch_event(self.root, self.runtime.active_focus(), &[], event);
                }
            }
            UiEvent::Mouse(mouse) => {
                if let MouseEventKind::Down(MouseButton::Left) = mouse.kind {
                    if let Some(hit) = self.runtime.hit_test(self.root, mouse.column, mouse.row) {
                        if nyrui_core::focus::is_in_subtree(
                            &self.runtime.arena,
                            hit,
                            self.note_input_id,
                        ) {
                            let _ = self.runtime.focus_node(self.note_input_id);
                        } else if nyrui_core::focus::is_in_subtree(
                            &self.runtime.arena,
                            hit,
                            self.counter_pane_id,
                        ) {
                            let _ = self.runtime.focus_node(self.counter_pane_id);
                        }
                    }
                }
                self.runtime
                    .dispatch_event(self.root, self.runtime.active_focus(), &[], event);
            }
            UiEvent::Resize { width, height } => {
                *viewport = Rect::new(0, 0, *width, *height);
                self.runtime.layout(self.root, *viewport);
            }
            UiEvent::Paste(text) => {
                if self.runtime.active_focus() == Some(self.note_input_id) {
                    let appended = text.clone();
                    self.note.update(&self.runtime, |s| s.push_str(&appended));
                }
            }
        }

        self.runtime.flush();
    }

    fn execute_action(&mut self, action: AppAction) {
        match action {
            AppAction::Quit => self.should_quit = true,
            AppAction::ResetCounter => self.counter.set(&self.runtime, 0),
            AppAction::FocusNext => {
                self.runtime.focus_next();
            }
            AppAction::FocusPrev => {
                self.runtime.focus_prev();
            }
            AppAction::ShrinkLeftPane => {
                self.runtime
                    .send_message(self.split_pane_id, SplitPaneMsg::AdjustRatio(-0.1));
            }
            AppAction::GrowLeftPane => {
                self.runtime
                    .send_message(self.split_pane_id, SplitPaneMsg::AdjustRatio(0.1));
            }
            AppAction::Increment => {
                self.counter.update(&self.runtime, |v| *v += 1);
            }
            AppAction::Decrement => {
                self.counter.update(&self.runtime, |v| *v -= 1);
            }
        }
    }
}

fn find_by_key(runtime: &Runtime, name: &'static str) -> NodeId {
    let expected = NodeKey::explicit(name);
    runtime
        .arena
        .iter()
        .find_map(|(id, node)| (node.key == expected).then_some(id))
        .unwrap_or_else(|| panic!("expected node `{name}` to be mounted"))
}

// -----------------------------------------------------------------------------
// Headless TestBackend Verification & Interactive Entry Point
// -----------------------------------------------------------------------------

fn run_headless_verification() -> io::Result<()> {
    println!("=== Nyrui Milestone 3 Verification: Interactive Split Counter ===");

    let mut app = SplitCounterApp::new();
    let renderer = RatatuiRenderer::new();
    let mut terminal = RatatuiRenderer::test_terminal(66, 10)?;
    let mut viewport = Rect::new(0, 0, 66, 10);

    // 1. Initial layout & draw on TestBackend
    print!("[1/7] Rendering initial SplitPane layout on TestBackend... ");
    renderer.render_frame(&mut terminal, &mut app.runtime, app.root)?;
    let initial_buf = buffer_to_string(terminal.backend().buffer());
    assert!(initial_buf.contains("Count: 0"));
    assert!(initial_buf.contains("Note: "));
    let left_rect = app.runtime.rect(app.counter_pane_id).expect("left rect");
    let right_rect = app.runtime.rect(app.note_input_id).expect("right rect");
    assert_eq!(left_rect.width + 1 + right_rect.width, 66);
    println!("OK");

    // 2. Tab focus traversal -> CounterPane, then keymap increment/decrement
    print!("[2/7] Verifying Tab focus traversal and View(\"counter\") keybindings... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        &mut viewport,
    );
    assert_eq!(app.runtime.active_focus(), Some(app.counter_pane_id));

    for key in ['k', '+', 'j', '+'] {
        app.handle_event(
            &UiEvent::key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)),
            &mut viewport,
        );
    }
    assert_eq!(app.counter.get(&app.runtime), 2);
    println!("OK");

    // 3. Spatial mouse click directly onto the `[ + ]` button
    print!("[3/7] Verifying spatial mouse hit-test click routing to IncButton... ");
    renderer.render_frame(&mut terminal, &mut app.runtime, app.root)?;
    let inc_rect = app.runtime.rect(app.inc_btn_id).expect("inc button rect");
    assert!(!inc_rect.is_empty());
    let click = UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: inc_rect.x + inc_rect.width / 2,
        row: inc_rect.y,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_event(&click, &mut viewport);
    assert_eq!(app.counter.get(&app.runtime), 3);
    println!("OK");

    // 4. Tab to NoteInput (TEXT_INPUT): typing 'k', '+', 'j', '-' is suppressed in Keymap
    print!("[4/7] Verifying TEXT_INPUT suppression while typing into NoteInput... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        &mut viewport,
    );
    assert_eq!(app.runtime.active_focus(), Some(app.note_input_id));

    for ch in ['k', '+', 'j', '-'] {
        app.handle_event(
            &UiEvent::key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            &mut viewport,
        );
    }
    assert_eq!(
        app.counter.get(&app.runtime),
        3,
        "counter shortcuts must be suppressed while typing in NoteInput"
    );
    assert_eq!(app.note.get(&app.runtime), "k+j-");
    println!("OK");

    // 5. Modified chord (Ctrl+R) still fires while NoteInput is focused
    print!("[5/7] Verifying modified chord (Ctrl+R) bypasses text-input suppression... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)),
        &mut viewport,
    );
    assert_eq!(app.counter.get(&app.runtime), 0);
    println!("OK");

    // 6. Ctrl+Right resizes SplitPane ratio dynamically
    print!("[6/7] Verifying SplitPane dynamic ratio resize via Ctrl+Right... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL)),
        &mut viewport,
    );
    renderer.render_frame(&mut terminal, &mut app.runtime, app.root)?;
    let resized_left = app
        .runtime
        .rect(app.counter_pane_id)
        .expect("resized left rect");
    assert!(
        resized_left.width > left_rect.width,
        "left pane width must grow after Ctrl+Right"
    );
    println!("OK");

    // 7. Shift+Tab returns focus to CounterPane, Ctrl+Q quits cleanly
    print!("[7/7] Verifying Shift+Tab reverse focus and Ctrl+Q quit chord... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        &mut viewport,
    );
    assert_eq!(app.runtime.active_focus(), Some(app.counter_pane_id));
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE)),
        &mut viewport,
    );
    assert_eq!(app.counter.get(&app.runtime), 1);

    renderer.render_frame(&mut terminal, &mut app.runtime, app.root)?;
    let final_snapshot = buffer_to_string(terminal.backend().buffer());
    assert!(final_snapshot.contains("Counter [FOCUSED]"));
    assert!(final_snapshot.contains("Count: 1"));
    assert!(final_snapshot.contains("Note: k+j-"));

    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)),
        &mut viewport,
    );
    assert!(app.should_quit);
    println!("OK");

    println!("\nFinal Rendered TestBackend Snapshot (66x10):");
    println!("+{}+", "-".repeat(66));
    for line in final_snapshot.lines() {
        println!("|{line}|");
    }
    println!("+{}+", "-".repeat(66));
    println!("\nAll Milestone 3 verification scenarios passed successfully!");
    Ok(())
}

fn run_interactive() -> io::Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let renderer = RatatuiRenderer::new();

    let mut app = SplitCounterApp::new();
    app.runtime.focus_next();
    let mut viewport = terminal.size()?;
    let mut rect = Rect::new(0, 0, viewport.width, viewport.height);

    while !app.should_quit {
        renderer.render_frame(&mut terminal, &mut app.runtime, app.root)?;
        let raw = crossterm::event::read()?;
        if let Some(ui_event) = UiEvent::from_crossterm(raw) {
            app.handle_event(&ui_event, &mut rect);
            viewport = ratatui::layout::Size::new(rect.width, rect.height);
        }
    }

    let _ = viewport;
    Ok(())
}

fn main() -> io::Result<()> {
    let interactive = std::env::args().any(|arg| arg == "--interactive");
    if interactive {
        run_interactive()
    } else {
        run_headless_verification()
    }
}
