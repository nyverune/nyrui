//! Milestone 4 Verification Example: Declarative `ui!` Macro, `#[derive(Props)]`,
//! `#[component]`, Control Flow with Branch Scopes, and Named/Scoped Slots.
//!
//! Demonstrates all Phase 4 subsystems working together (**RFC-0001 §5, §6.1, §6.3 & §14**):
//! - `#[derive(Props)]` typestate builders with required, default, and optional props.
//! - `#[component]` stateless functional components (including generics and reactive signals).
//! - `ui!` declarative syntax with positional args, named props, and explicit `key:`s.
//! - Native Rust `if`/`else`, `match`, and `for` control flow with compile-time `scope: u16`
//!   branch isolation (proving `if`/`else` branches with identical component types never alias state).
//! - Default children, named slots (`slot header { ... }`, `slot footer { ... }`), and scoped
//!   slots (`slot row |item: &ServiceItem| { ... }`) rendered on Ratatui's `TestBackend` or
//!   interactively via `CrosstermBackend` + `TerminalGuard`.
//!
//! Run headless verification:
//! ```bash
//! cargo run -p m4_declarative_macro
//! ```
//!
//! Run interactive terminal UI:
//! ```bash
//! cargo run -p m4_declarative_macro -- --interactive
//! ```

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::events::{KeyCode, KeyEvent, KeyModifiers, Keymap, UiEvent};
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{Column, Constraint, Padding, Rect, Row, Spacer};
use nyrui_core::node::{Children, ComponentDescriptor, SlotFn, TextNode, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{RatatuiRenderer, TerminalGuard, buffer_to_string};
use nyrui_core::runtime::Runtime;
use nyrui_macros::{Props, component, ui};

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::style::{Color, Modifier, Style};
use std::cell::Cell;
use std::io;

// -----------------------------------------------------------------------------
// 1. Contextual Keybinding Actions
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum AppAction {
    Quit,
    ToggleEditMode,
    ToggleFilter,
    RotateServices,
    ToggleAllHealthy,
}

fn build_keymap() -> Keymap<AppAction> {
    Keymap::new()
        .bind("q", AppAction::Quit)
        .bind("ctrl+q", AppAction::Quit)
        .bind("esc", AppAction::Quit)
        .bind("e", AppAction::ToggleEditMode)
        .bind("f", AppAction::ToggleFilter)
        .bind("r", AppAction::RotateServices)
        .bind("h", AppAction::ToggleAllHealthy)
}

// -----------------------------------------------------------------------------
// 2. Domain Model & `#[derive(Props)]` / `#[component]` Definitions
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
enum ServiceStatus {
    #[default]
    Healthy,
    Degraded,
    Offline,
}

impl ServiceStatus {
    fn tag(self) -> &'static str {
        match self {
            Self::Healthy => "OK",
            Self::Degraded => "WARN",
            Self::Offline => "DOWN",
        }
    }

    fn style(self) -> Style {
        let color = match self {
            Self::Healthy => Color::Green,
            Self::Degraded => Color::Yellow,
            Self::Offline => Color::Red,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ServiceItem {
    id: u64,
    name: SharedStr,
    status: ServiceStatus,
    latency_ms: u16,
}

/// Functional badge component generated via `#[component]` (**RFC-0001 §6.1**).
#[component]
fn StatusBadge(
    label: SharedStr,
    #[prop(default)] status: ServiceStatus,
    #[prop(optional)] suffix: Option<SharedStr>,
) -> UiNode {
    let tail = suffix.map_or_else(String::new, |s| format!(" ({s})"));
    ui! {
        TextNode(
            format!("[{}] {}{}", status.tag(), label, tail),
            style: status.style(),
            constraint: Constraint::Length(22),
        )
    }
}

/// Generic `#[component]` accepting a scoped `SlotFn<T>` row template (**RFC-0001 §5.3**).
#[component]
fn DataTable<T: Clone + 'static>(
    rows: Vec<T>,
    slot_row: SlotFn<T>,
    #[prop(optional)] slot_empty: Option<SlotFn<()>>,
) -> UiNode {
    if rows.is_empty() {
        return slot_empty.map_or_else(UiNode::empty, |empty| empty.render(&()));
    }

    let mut col = Column::new();
    for row in &rows {
        col = col.child(slot_row.render(row));
    }
    col.into_node()
}

/// Container builder supporting default children + named `header` and `footer` slots.
struct SectionCard {
    title: SharedStr,
    header: Option<UiNode>,
    children: Children,
    footer: Option<UiNode>,
}

impl SectionCard {
    fn new() -> Self {
        Self {
            title: SharedStr::from(""),
            header: None,
            children: Children::new(),
            footer: None,
        }
    }

    fn title(mut self, title: impl Into<SharedStr>) -> Self {
        self.title = title.into();
        self
    }

    fn slot_header(mut self, header: impl Into<UiNode>) -> Self {
        self.header = Some(header.into());
        self
    }

    fn children(mut self, children: impl Into<Children>) -> Self {
        self.children = children.into();
        self
    }

    fn slot_footer(mut self, footer: impl Into<UiNode>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    fn into_node(self) -> UiNode {
        let mut col = Column::new().padding(Padding::horizontal(1)).child(
            TextNode::new(format!("== {} ==", self.title))
                .style(
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )
                .constraint(Constraint::Length(1)),
        );
        if let Some(header) = self.header {
            col = col.child_with(Constraint::Length(1), header);
        }
        col = col.children(self.children);
        if let Some(footer) = self.footer {
            col = col.child_with(Constraint::Length(1), footer);
        }
        col.into_node()
    }
}

// -----------------------------------------------------------------------------
// 3. Stateful Component Proving `if`/`else` Branch Scope Isolation
// -----------------------------------------------------------------------------

#[derive(Props, Clone, Debug, PartialEq)]
struct ModeBannerProps {
    pub label: SharedStr,
}

thread_local! {
    static NEXT_BANNER_INSTANCE: Cell<usize> = const { Cell::new(0) };
}

struct ModeBanner {
    instance_id: usize,
}

impl ModeBanner {
    #[allow(clippy::new_ret_no_self)]
    fn new() -> ModeBannerBuilder {
        ModeBannerBuilder {
            inner: ModeBannerProps::builder(),
        }
    }
}

struct ModeBannerBuilder {
    inner: ModeBannerPropsBuilder<__ModeBannerPropsBuilderUnset>,
}

struct ModeBannerReadyBuilder {
    inner: ModeBannerPropsBuilder<SharedStr>,
}

impl ModeBannerBuilder {
    fn label(self, value: impl Into<SharedStr>) -> ModeBannerReadyBuilder {
        ModeBannerReadyBuilder {
            inner: self.inner.label(value),
        }
    }
}

impl ModeBannerReadyBuilder {
    fn into_node(self) -> UiNode {
        UiNode::component_of::<ModeBanner>(self.inner.build())
    }
}

impl Component for ModeBanner {
    type Props = ModeBannerProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let instance_id = NEXT_BANNER_INSTANCE.with(|c| {
            let next = c.get() + 1;
            c.set(next);
            next
        });
        Self { instance_id }
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        ui! {
            TextNode(
                format!("Mode: {} (instance #{})", props.label, self.instance_id),
                constraint: Constraint::Length(1),
            )
        }
    }
}

// -----------------------------------------------------------------------------
// 4. Root Dashboard Component Using `ui!` End-to-End
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FilterMode {
    All,
    DegradedOnly,
}

#[derive(Props, Clone)]
struct DashboardProps {
    pub editing: Signal<bool>,
    pub filter: Signal<FilterMode>,
    pub services: Signal<Vec<ServiceItem>>,
}

struct Dashboard;

impl Component for Dashboard {
    type Props = DashboardProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let editing = props.editing.get(ctx);
        let filter = props.filter.get(ctx);
        let services = props.services.get(ctx);

        let visible: Vec<ServiceItem> = match filter {
            FilterMode::All => services.clone(),
            FilterMode::DegradedOnly => services
                .iter()
                .filter(|s| s.status != ServiceStatus::Healthy)
                .cloned()
                .collect(),
        };
        let total = visible.len();

        ui! {
            SectionCard(title: "Nyrui M4 Declarative Dashboard", key: "card") {
                slot header {
                    if editing {
                        ModeBanner(label: "EDIT")
                    } else {
                        ModeBanner(label: "VIEW")
                    }
                }

                match filter {
                    FilterMode::All => TextNode("Filter: All Services", constraint: Constraint::Length(1)),
                    FilterMode::DegradedOnly => TextNode("Filter: Issues Only", constraint: Constraint::Length(1)),
                }

                DataTable(rows: visible, key: "service_table") {
                    slot row |svc: &ServiceItem| {
                        Row(spacing: 1, constraint: Constraint::Length(1), key: svc.id) {
                            StatusBadge(label: svc.name.clone(), status: svc.status)
                            Spacer
                            TextNode(format!("{}ms", svc.latency_ms), constraint: Constraint::Length(6))
                        }
                    }
                    slot empty |_| {
                        TextNode("All services healthy!", constraint: Constraint::Length(1))
                    }
                }

                slot footer {
                    Row(spacing: 1, constraint: Constraint::Length(1)) {
                        TextNode(format!("Visible: {total}"), constraint: Constraint::Length(11))
                        for hint in ["[e]Mode", "[f]Filter", "[r]Rotate", "[h]Health", "[q]Quit"] {
                            TextNode(hint, key: hint, constraint: Constraint::Length(10))
                        }
                    }
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// 5. Application Controller
// -----------------------------------------------------------------------------

fn default_services() -> Vec<ServiceItem> {
    vec![
        ServiceItem {
            id: 101,
            name: SharedStr::from("api-gateway"),
            status: ServiceStatus::Healthy,
            latency_ms: 12,
        },
        ServiceItem {
            id: 102,
            name: SharedStr::from("auth-worker"),
            status: ServiceStatus::Degraded,
            latency_ms: 245,
        },
        ServiceItem {
            id: 103,
            name: SharedStr::from("billing-db"),
            status: ServiceStatus::Offline,
            latency_ms: 0,
        },
    ]
}

struct DashboardApp {
    runtime: Runtime,
    keymap: Keymap<AppAction>,
    root: NodeId,
    editing: Signal<bool>,
    filter: Signal<FilterMode>,
    services: Signal<Vec<ServiceItem>>,
    all_healthy: bool,
    should_quit: bool,
}

impl DashboardApp {
    fn new() -> Self {
        let mut runtime = Runtime::new();
        let editing = runtime.reactive_graph.create_signal(false);
        let filter = runtime.reactive_graph.create_signal(FilterMode::All);
        let services = runtime.reactive_graph.create_signal(default_services());

        let root = runtime.mount_root(ComponentDescriptor::of::<Dashboard>(
            DashboardProps::builder()
                .editing(editing)
                .filter(filter)
                .services(services)
                .build(),
            NodeKey::explicit("dashboard_root"),
        ));

        Self {
            runtime,
            keymap: build_keymap(),
            root,
            editing,
            filter,
            services,
            all_healthy: false,
            should_quit: false,
        }
    }

    fn handle_event(&mut self, event: &UiEvent, viewport: &mut Rect) {
        match event {
            UiEvent::Key(key) => {
                if let Some(&action) =
                    self.keymap
                        .resolve_in_runtime(&self.runtime, None, false, key)
                {
                    self.execute_action(action);
                }
            }
            UiEvent::Resize { width, height } => {
                *viewport = Rect::new(0, 0, *width, *height);
                self.runtime.layout(self.root, *viewport);
            }
            UiEvent::Mouse(_) | UiEvent::Paste(_) => {}
        }

        self.runtime.flush();
    }

    fn execute_action(&mut self, action: AppAction) {
        match action {
            AppAction::Quit => self.should_quit = true,
            AppAction::ToggleEditMode => {
                let next = !self.editing.get(&self.runtime);
                self.editing.set(&self.runtime, next);
            }
            AppAction::ToggleFilter => {
                let next = match self.filter.get(&self.runtime) {
                    FilterMode::All => FilterMode::DegradedOnly,
                    FilterMode::DegradedOnly => FilterMode::All,
                };
                self.filter.set(&self.runtime, next);
            }
            AppAction::RotateServices => {
                let mut list = self.services.get(&self.runtime);
                if list.len() > 1 {
                    list.rotate_left(1);
                    self.services.set(&self.runtime, list);
                }
            }
            AppAction::ToggleAllHealthy => {
                self.all_healthy = !self.all_healthy;
                if self.all_healthy {
                    let healthy = self
                        .services
                        .get(&self.runtime)
                        .into_iter()
                        .map(|mut s| {
                            s.status = ServiceStatus::Healthy;
                            s.latency_ms = 9;
                            s
                        })
                        .collect();
                    self.services.set(&self.runtime, healthy);
                } else {
                    self.services.set(&self.runtime, default_services());
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// 6. Headless TestBackend Verification & Interactive Entry Point
// -----------------------------------------------------------------------------

fn run_headless_verification() -> io::Result<()> {
    println!("=== Nyrui Milestone 4 Verification: Declarative `ui!` Macro & Props ===");

    // 1. Verify `#[derive(Props)]` typestate builder & `props_eq` bailout
    print!("[1/6] Verifying #[derive(Props)] typestate builder and props_eq... ");
    let p1 = ModeBannerProps::builder().label("VIEW").build();
    let p2 = ModeBannerProps::builder()
        .label(String::from("VIEW"))
        .build();
    assert!(p1.props_eq(&p2));
    println!("OK");

    let mut app = DashboardApp::new();
    let renderer = RatatuiRenderer::new();
    let mut viewport = Rect::new(0, 0, 68, 7);

    // 2. Initial render: default children + named slots + scoped DataTable slot + for loop
    print!("[2/6] Rendering initial `ui!` tree with named & scoped slots... ");
    let buf1 = renderer.render_to_buffer(&mut app.runtime, app.root, 68, 7)?;
    let snap1 = buffer_to_string(&buf1);
    assert!(snap1.contains("== Nyrui M4 Declarative Dashboard =="));
    assert!(snap1.contains("Mode: VIEW (instance #1)"));
    assert!(snap1.contains("Filter: All Services"));
    assert!(snap1.contains("[OK] api-gateway"));
    assert!(snap1.contains("[WARN] auth-worker"));
    assert!(snap1.contains("[DOWN] billing-db"));
    assert!(snap1.contains("Visible: 3"));
    assert!(snap1.contains("[e]Mode"));
    println!("OK");

    // 3. Press 'e' -> `if`/`else` branch switch: identical `ModeBanner` type mounts fresh instance #2
    print!("[3/6] Verifying `if`/`else` branch-scope isolation via 'e' key... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE)),
        &mut viewport,
    );
    let buf2 = renderer.render_to_buffer(&mut app.runtime, app.root, 68, 7)?;
    let snap2 = buffer_to_string(&buf2);
    assert!(
        snap2.contains("Mode: EDIT (instance #2)"),
        "switching if/else branches must mount a fresh ModeBanner instance:\n{snap2}"
    );
    println!("OK");

    // 4. Press 'f' -> `match` filter arm switches to `DegradedOnly`
    print!("[4/6] Verifying `match` filter arm and scoped DataTable update via 'f' key... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE)),
        &mut viewport,
    );
    let buf3 = renderer.render_to_buffer(&mut app.runtime, app.root, 68, 6)?;
    let snap3 = buffer_to_string(&buf3);
    assert!(snap3.contains("Filter: Issues Only"));
    assert!(!snap3.contains("api-gateway"));
    assert!(snap3.contains("[WARN] auth-worker"));
    assert!(snap3.contains("[DOWN] billing-db"));
    assert!(snap3.contains("Visible: 2"));
    println!("OK");

    // 5. Press 'h' -> all services healthy -> scoped `slot empty |_| { ... }` fallback renders
    print!("[5/6] Verifying optional scoped `slot empty` fallback via 'h' key... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE)),
        &mut viewport,
    );
    let buf4 = renderer.render_to_buffer(&mut app.runtime, app.root, 68, 5)?;
    let snap4 = buffer_to_string(&buf4);
    assert!(snap4.contains("All services healthy!"));
    assert!(snap4.contains("Visible: 0"));
    println!("OK");

    // 6. Press 'q' -> clean exit flag
    print!("[6/6] Verifying clean quit action via 'q' key... ");
    app.handle_event(
        &UiEvent::key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
        &mut viewport,
    );
    assert!(app.should_quit);
    println!("OK");

    println!("\nRendered TestBackend Snapshot (Filter: Issues Only, 68x6):");
    println!("+{}+", "-".repeat(68));
    for line in snap3.lines() {
        println!("|{line}|");
    }
    println!("+{}+", "-".repeat(68));
    println!("\nAll Milestone 4 verification scenarios passed successfully!");
    Ok(())
}

fn run_interactive() -> io::Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let renderer = RatatuiRenderer::new();

    let mut app = DashboardApp::new();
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
