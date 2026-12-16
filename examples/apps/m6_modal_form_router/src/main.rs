//! Milestone 6 Verification Example: Semantic Theme, `OverlayManager` Modals,
//! Typed `Router<R>`, and `FormState<T: Validate>` integrated with `Action`.
//!
//! Run headless verification (`TestBackend`):
//! ```bash
//! cargo run -p m6_modal_form_router
//! ```
//!
//! Run interactive terminal UI (`CrosstermBackend` + `TerminalGuard`):
//! ```bash
//! cargo run -p m6_modal_form_router -- --interactive
//! ```

use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, Validate, ValidationErrors,
};
use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::events::{KeyCode, KeyEvent, KeyModifiers, UiEvent};
use nyrui_core::forms::{FormState, ValidationTrigger};
use nyrui_core::id::NodeKey;
use nyrui_core::layout::{Alignment, Column, Constraint, Container, Padding, Rect, Row};
use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
use nyrui_core::overlays::ModalConfig;
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{RatatuiRenderer, TerminalGuard, buffer_to_string};
use nyrui_core::router::{NavigationDecision, NavigationOutcome, Routable, Router};
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;

use crossterm::event::{self, Event as CrosstermEvent};
use ratatui::backend::CrosstermBackend;
use ratatui::style::Style;
use ratatui::widgets::Block;
use ratatui::{Frame, Terminal};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

// -----------------------------------------------------------------------------
// 1. Domain Model, `Validate`, and `Action` (RFC-0002 §4.4)
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CreateIdentityInput {
    name: String,
    host: String,
    passphrase: String,
    confirm_passphrase: String,
}

impl Validate for CreateIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errs = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errs.add("name", "Name is required");
        }
        if self.host.trim().is_empty() {
            errs.add("host", "Host is required");
        }
        if !self.passphrase.is_empty() && self.passphrase.len() < 6 {
            errs.add("passphrase", "Passphrase must be >= 6 chars");
        }
        if self.confirm_passphrase != self.passphrase {
            errs.add("confirm_passphrase", "Passphrases must match");
        }
        errs.into_result()
    }
}

#[derive(Default)]
struct IdentityStore {
    identities: Mutex<Vec<String>>,
}

impl IdentityStore {
    fn snapshot(&self) -> Vec<String> {
        self.identities.lock().expect("store lock").clone()
    }
}

struct CreateIdentityAction;

impl Action for CreateIdentityAction {
    type Input = CreateIdentityInput;
    type Output = String;

    const ID: &'static str = "identities.create";

    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx.require_service::<IdentityStore>()?;
            let mut list = store.identities.lock().expect("store lock");
            let entry = format!("{} ({})", input.name, input.host);
            if list
                .iter()
                .any(|existing| existing.starts_with(&input.name))
            {
                return Err(AppError::validation(
                    ValidationErrors::new().with_error("name", "Identity name already exists"),
                ));
            }
            list.push(entry.clone());
            Ok(entry)
        })
    }
}

// -----------------------------------------------------------------------------
// 2. Shared Reactive UI State & Typed `Routable` Enum (RFC-0001 §11.4)
// -----------------------------------------------------------------------------

#[derive(Clone)]
struct SharedUiSignals {
    identities: Signal<Vec<String>>,
    form_snapshot: Signal<FormSnapshot>,
    status: Signal<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FormSnapshot {
    name: String,
    host: String,
    dirty: bool,
    name_err: Option<SharedStr>,
    host_err: Option<SharedStr>,
    confirm_err: Option<SharedStr>,
}

impl FormSnapshot {
    fn from_form(form: &FormState<CreateIdentityInput>) -> Self {
        Self {
            name: form.values().name.clone(),
            host: form.values().host.clone(),
            dirty: form.is_dirty(),
            name_err: form.field_errors("name").first().cloned(),
            host_err: form.field_errors("host").first().cloned(),
            confirm_err: form.field_errors("confirm_passphrase").first().cloned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    IdentityList,
    CreateIdentity,
    Settings,
}

thread_local! {
    static UI_SIGNALS: RefCell<Option<SharedUiSignals>> = const { RefCell::new(None) };
}

fn current_signals() -> SharedUiSignals {
    UI_SIGNALS.with(|s| s.borrow().clone().expect("UI signals initialized"))
}

impl Routable for AppRoute {
    fn render(&self) -> UiNode {
        let signals = current_signals();
        match self {
            Self::IdentityList => UiNode::component_of::<IdentityListView>(IdentityListProps {
                identities: signals.identities,
                status: signals.status,
            }),
            Self::CreateIdentity => UiNode::component_of::<CreateFormView>(CreateFormProps {
                form_snapshot: signals.form_snapshot,
                status: signals.status,
            }),
            Self::Settings => UiNode::component_of::<SettingsView>(SettingsProps {
                status: signals.status,
            }),
        }
    }

    fn keep_alive(&self) -> bool {
        matches!(self, Self::IdentityList)
    }

    fn view_name(&self) -> Option<&'static str> {
        Some(match self {
            Self::IdentityList => "identities",
            Self::CreateIdentity => "create_identity",
            Self::Settings => "settings",
        })
    }
}

// -----------------------------------------------------------------------------
// 3. Views & Bordered Confirmation Modal Component
// -----------------------------------------------------------------------------

#[derive(Clone)]
struct IdentityListProps {
    identities: Signal<Vec<String>>,
    status: Signal<String>,
}
impl Props for IdentityListProps {}

/// Stateful `keep_alive` route view holding a local `visit_counter` to prove retention.
struct IdentityListView {
    local_selection: usize,
}

impl Component for IdentityListView {
    type Props = IdentityListProps;
    type Message = usize;

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self { local_selection: 0 }
    }

    fn update(
        &mut self,
        next_sel: Self::Message,
        _ctx: &mut ComponentContext<Self>,
    ) -> nyrui_core::component::ShouldRender {
        self.local_selection = next_sel;
        nyrui_core::component::ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let items = props.identities.get(ctx);
        let status = props.status.get(ctx);

        let header = TextNode::new(format!(
            "[Identities] count={} selected=#{} (keep_alive)",
            items.len(),
            self.local_selection
        ))
        .style(Style::new().fg(theme.palette.accent));

        let mut col = Column::new().child_with(Constraint::Length(1), header);
        for (idx, item) in items.iter().enumerate() {
            let marker = if idx == self.local_selection {
                ">"
            } else {
                " "
            };
            col = col.child_with(
                Constraint::Length(1),
                UiNode::text(format!("{marker} {item}"))
                    .with_key(idx as u64)
                    .focusable(true),
            );
        }
        col = col.child_with(
            Constraint::Length(1),
            TextNode::new(format!("Status: {status}"))
                .style(Style::new().fg(theme.palette.fg_muted)),
        );
        col.into_node()
    }
}

#[derive(Clone)]
struct CreateFormProps {
    form_snapshot: Signal<FormSnapshot>,
    status: Signal<String>,
}
impl Props for CreateFormProps {}

struct CreateFormView;

impl Component for CreateFormView {
    type Props = CreateFormProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let snap = props.form_snapshot.get(ctx);
        let status = props.status.get(ctx);

        let dirty_badge = if snap.dirty { "DIRTY" } else { "clean" };
        let name_line = match &snap.name_err {
            Some(err) => format!("Name: [{}]  ! {err}", snap.name),
            None => format!("Name: [{}]", snap.name),
        };
        let host_line = match &snap.host_err {
            Some(err) => format!("Host: [{}]  ! {err}", snap.host),
            None => format!("Host: [{}]", snap.host),
        };
        let confirm_line = match &snap.confirm_err {
            Some(err) => format!("Confirm: ! {err}"),
            None => String::from("Confirm: ok"),
        };

        Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new(format!("[Create Identity] ({dirty_badge})"))
                    .style(Style::new().fg(theme.palette.accent)),
            )
            .child_with(
                Constraint::Length(1),
                UiNode::text(name_line).focusable(true),
            )
            .child_with(
                Constraint::Length(1),
                UiNode::text(host_line).focusable(true),
            )
            .child_with(
                Constraint::Length(1),
                UiNode::text(confirm_line).focusable(true),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new(format!("Status: {status}"))
                    .style(Style::new().fg(theme.palette.fg_muted)),
            )
            .into_node()
    }
}

#[derive(Clone)]
struct SettingsProps {
    status: Signal<String>,
}
impl Props for SettingsProps {}

struct SettingsView;

impl Component for SettingsView {
    type Props = SettingsProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let status = props.status.get(ctx);
        Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new("[Settings] Press 't' to toggle Dark/Light theme")
                    .style(Style::new().fg(theme.palette.accent)),
            )
            .child_with(
                Constraint::Length(1),
                UiNode::text(format!(
                    "Accent: {:?} | Status: {status}",
                    theme.palette.accent
                ))
                .focusable(true),
            )
            .into_node()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiscardModalProps {
    reason: SharedStr,
}
impl Props for DiscardModalProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

struct DiscardModal;

impl Component for DiscardModal {
    type Props = DiscardModalProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        Container::new()
            .padding(Padding::all(1))
            .child(
                Column::new()
                    .child_with(Constraint::Length(1), UiNode::text(props.reason.clone()))
                    .child_with(
                        Constraint::Length(1),
                        Row::new()
                            .child_with(
                                Constraint::Length(10),
                                UiNode::text("[Stay]").focusable(true).tab_index(1),
                            )
                            .child_with(
                                Constraint::Fill(1),
                                UiNode::text("[Discard]").focusable(true).tab_index(2),
                            ),
                    ),
            )
            .into_node()
    }

    fn draw(&self, _props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::bordered().title("Unsaved Changes");
        frame.render_widget(block, area);
    }
}

// -----------------------------------------------------------------------------
// 4. Headless Verification Harness (`TestBackend`)
// -----------------------------------------------------------------------------

async fn run_headless_verification() -> io::Result<()> {
    let store = IdentityStore::default();
    store
        .identities
        .lock()
        .expect("store lock")
        .push(String::from("bastion (10.0.0.1)"));
    let app_ctx = Arc::new(AppContext::new().with_service(store));

    let mut runtime = Runtime::new()
        .with_app_context(app_ctx.clone())
        .with_theme(Theme::dark());

    let form = Rc::new(RefCell::new(
        FormState::new(CreateIdentityInput::default())
            .with_trigger(ValidationTrigger::OnBlur)
            .with_fields(&["name", "host", "passphrase", "confirm_passphrase"])
            .with_dependency("passphrase", "confirm_passphrase"),
    ));

    let signals = SharedUiSignals {
        identities: runtime.reactive_graph.create_signal(
            app_ctx
                .require_service::<IdentityStore>()
                .expect("store")
                .snapshot(),
        ),
        form_snapshot: runtime
            .reactive_graph
            .create_signal(FormSnapshot::from_form(&form.borrow())),
        status: runtime.reactive_graph.create_signal(String::from("Ready")),
    };
    UI_SIGNALS.with(|s| *s.borrow_mut() = Some(signals.clone()));

    let mut router = Router::new(AppRoute::IdentityList);
    let form_guard_ref = form.clone();
    router.before_leave_for(AppRoute::CreateIdentity, move |_| {
        if form_guard_ref.borrow().is_dirty() {
            NavigationDecision::cancel_with("Discard unsaved edits?")
        } else {
            NavigationDecision::Allow
        }
    });

    // 1. Mount keep_alive IdentityList, select item #0, and mutate local selection state to #1.
    let list_root = router.mount(&mut runtime);
    runtime.send_message(list_root, 1usize);
    runtime.flush();

    let renderer = RatatuiRenderer::new();
    let initial_buf = renderer.render_to_buffer(&mut runtime, list_root, 48, 6)?;
    assert!(buffer_to_string(&initial_buf).contains("selected=#1 (keep_alive)"));

    // 2. Navigate to CreateIdentity form; IdentityList stays mounted & suspended.
    assert!(
        router
            .navigate_push(&mut runtime, AppRoute::CreateIdentity)
            .is_navigated()
    );
    assert!(router.is_kept_alive(&AppRoute::IdentityList));
    let form_root = router.active_root().expect("form root");
    let first_field_focus = runtime.focus_next().current.expect("first form field");

    // 3. Edit form with invalid passphrase mismatch -> dependent invalidation + Action errors.
    let invalid_input = {
        let mut f = form.borrow_mut();
        f.set_field("name", |v| &v.name, |v| &mut v.name, String::from("prod"));
        f.set_field(
            "passphrase",
            |v| &v.passphrase,
            |v| &mut v.passphrase,
            String::from("secret123"),
        );
        f.blur_field("confirm_passphrase");
        assert_eq!(
            f.first_field_error("confirm_passphrase"),
            Some("Passphrases must match")
        );
        f.values().clone()
    };
    let res = ActionDispatcher::dispatch::<CreateIdentityAction>(&app_ctx, invalid_input).await;
    {
        let mut f = form.borrow_mut();
        assert!(f.apply_action_result(res).is_none());
        assert_eq!(f.first_field_error("host"), Some("Host is required"));
        signals
            .form_snapshot
            .set(&runtime, FormSnapshot::from_form(&f));
    }
    runtime.flush();

    // 4. Attempting router.back() while form is dirty is cancelled by BeforeLeave guard!
    let blocked = router.navigate_back(&mut runtime);
    assert!(blocked.is_cancelled());
    let reason = blocked.cancel_reason().expect("cancel reason").to_string();

    // Open focus-trapping confirmation modal via OverlayManager over the dirty form.
    let modal_id = runtime.open_modal(
        ModalConfig::new()
            .trap_focus(true)
            .close_on_escape(true)
            .backdrop(true)
            .width(Constraint::Length(30))
            .height(Constraint::Length(4))
            .alignment(Alignment::CENTER),
        UiNode::Component(ComponentDescriptor::of::<DiscardModal>(
            DiscardModalProps {
                reason: SharedStr::from(reason),
            },
            NodeKey::explicit("discard_modal"),
        )),
    );

    let modal_buf = renderer.render_to_buffer(&mut runtime, form_root, 48, 6)?;
    let modal_snapshot = buffer_to_string(&modal_buf);
    assert!(modal_snapshot.contains("Unsaved Changes"));
    assert!(modal_snapshot.contains("Discard unsaved edits?"));

    // Tab stays trapped inside the modal; Esc closes modal and restores `first_field_focus`.
    let tab = UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    let esc = UiEvent::key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(runtime.handle_event(form_root, &tab).is_stopped());
    let stay_btn = runtime.active_focus().expect("[Stay]");
    assert_ne!(stay_btn, first_field_focus);
    assert!(runtime.handle_event(form_root, &tab).is_stopped());
    let discard_btn = runtime.active_focus().expect("[Discard]");
    assert_ne!(discard_btn, stay_btn);
    assert!(runtime.handle_event(form_root, &tab).is_stopped());
    assert_eq!(runtime.active_focus(), Some(stay_btn));

    assert!(runtime.handle_event(form_root, &esc).is_stopped());
    assert!(!runtime.overlays.is_open(modal_id));
    assert_eq!(runtime.active_focus(), Some(first_field_focus));

    // 5. Fix form fields, submit valid Action, commit_initial(), and navigate back cleanly.
    let valid = {
        let mut f = form.borrow_mut();
        f.set_field(
            "host",
            |v| &v.host,
            |v| &mut v.host,
            String::from("prod.nyverune.io"),
        );
        f.set_field(
            "confirm_passphrase",
            |v| &v.confirm_passphrase,
            |v| &mut v.confirm_passphrase,
            String::from("secret123"),
        );
        f.submit().expect("valid form").clone()
    };
    let created = ActionDispatcher::dispatch::<CreateIdentityAction>(&app_ctx, valid).await;
    {
        let mut f = form.borrow_mut();
        let entry = f.apply_action_result(created).expect("action succeeded");
        f.commit_initial();
        assert!(!f.is_dirty());
        signals.status.set(&runtime, format!("Created {entry}"));
        signals.identities.set(
            &runtime,
            app_ctx
                .require_service::<IdentityStore>()
                .expect("store")
                .snapshot(),
        );
        signals
            .form_snapshot
            .set(&runtime, FormSnapshot::from_form(&f));
    }

    let returned = router.navigate_back(&mut runtime);
    assert_eq!(
        returned,
        NavigationOutcome::Navigated {
            resumed_from_keep_alive: true,
        }
    );
    assert_eq!(router.active_root(), Some(list_root));
    runtime.flush();

    let final_buf = renderer.render_to_buffer(&mut runtime, list_root, 48, 6)?;
    let final_snapshot = buffer_to_string(&final_buf);
    assert!(final_snapshot.contains("count=2 selected=#1 (keep_alive)"));
    assert!(final_snapshot.contains("prod (prod.nyverune.io)"));

    println!("=== Milestone 6 Headless Verification Passed ===\n");
    println!("-- Dirty Form + Clear Modal Overlay Snapshot --");
    println!("{modal_snapshot}\n");
    println!("-- Resumed keep_alive IdentityList Snapshot --");
    println!("{final_snapshot}");

    Ok(())
}

// -----------------------------------------------------------------------------
// 5. Interactive Terminal Loop (`--interactive`)
// -----------------------------------------------------------------------------

async fn run_interactive() -> io::Result<()> {
    let store = IdentityStore::default();
    store
        .identities
        .lock()
        .expect("store lock")
        .push(String::from("bastion (10.0.0.1)"));
    let app_ctx = Arc::new(AppContext::new().with_service(store));

    let mut runtime = Runtime::new()
        .with_app_context(app_ctx.clone())
        .with_theme(Theme::dark());
    let mut is_dark = true;

    let form = Rc::new(RefCell::new(
        FormState::new(CreateIdentityInput::default())
            .with_trigger(ValidationTrigger::OnBlur)
            .with_fields(&["name", "host", "passphrase", "confirm_passphrase"])
            .with_dependency("passphrase", "confirm_passphrase"),
    ));

    let signals = SharedUiSignals {
        identities: runtime.reactive_graph.create_signal(
            app_ctx
                .require_service::<IdentityStore>()
                .expect("store")
                .snapshot(),
        ),
        form_snapshot: runtime
            .reactive_graph
            .create_signal(FormSnapshot::from_form(&form.borrow())),
        status: runtime.reactive_graph.create_signal(String::from(
            "n:new  e:edit  s:submit/settings  b:back  t:theme  q:quit",
        )),
    };
    UI_SIGNALS.with(|s| *s.borrow_mut() = Some(signals.clone()));

    let mut router = Router::new(AppRoute::IdentityList);
    let form_guard = form.clone();
    router.before_leave_for(AppRoute::CreateIdentity, move |_| {
        if form_guard.borrow().is_dirty() {
            NavigationDecision::cancel_with("Discard unsaved edits?")
        } else {
            NavigationDecision::Allow
        }
    });
    router.mount(&mut runtime);

    let _guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let renderer = RatatuiRenderer::new();

    loop {
        let active_root = router.sync(&mut runtime);
        runtime.flush();
        renderer.render_frame(&mut terminal, &mut runtime, active_root)?;

        if event::poll(Duration::from_millis(50))? {
            if let CrosstermEvent::Key(key) = event::read()? {
                let ui_event = UiEvent::key(key);
                match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Char('t') => {
                        is_dark = !is_dark;
                        runtime.set_theme(if is_dark {
                            Theme::dark()
                        } else {
                            Theme::light()
                        });
                    }
                    KeyCode::Char('n') if runtime.overlays.is_empty() => {
                        router.navigate_push(&mut runtime, AppRoute::CreateIdentity);
                    }
                    KeyCode::Char('e')
                        if runtime.overlays.is_empty()
                            && *router.current() == AppRoute::CreateIdentity =>
                    {
                        let mut f = form.borrow_mut();
                        f.set_field("name", |v| &v.name, |v| &mut v.name, String::from("demo"));
                        f.set_field(
                            "host",
                            |v| &v.host,
                            |v| &mut v.host,
                            String::from("demo.local"),
                        );
                        signals
                            .form_snapshot
                            .set(&runtime, FormSnapshot::from_form(&f));
                    }
                    KeyCode::Char('s') if runtime.overlays.is_empty() => {
                        if *router.current() == AppRoute::CreateIdentity {
                            let payload = form.borrow().values().clone();
                            let res = ActionDispatcher::dispatch::<CreateIdentityAction>(
                                &app_ctx, payload,
                            )
                            .await;
                            let saved = {
                                let mut f = form.borrow_mut();
                                if let Some(created) = f.apply_action_result(res) {
                                    f.commit_initial();
                                    signals.status.set(&runtime, format!("Saved {created}"));
                                    signals.identities.set(
                                        &runtime,
                                        app_ctx
                                            .require_service::<IdentityStore>()
                                            .expect("store")
                                            .snapshot(),
                                    );
                                    true
                                } else {
                                    signals
                                        .form_snapshot
                                        .set(&runtime, FormSnapshot::from_form(&f));
                                    false
                                }
                            };
                            if saved {
                                router.navigate_back(&mut runtime);
                            }
                        } else {
                            router.navigate_push(&mut runtime, AppRoute::Settings);
                        }
                    }
                    KeyCode::Char('b') if runtime.overlays.is_empty() => {
                        let out = router.navigate_back(&mut runtime);
                        if let Some(reason) = out.cancel_reason() {
                            runtime.open_modal(
                                ModalConfig::new()
                                    .trap_focus(true)
                                    .close_on_escape(true)
                                    .backdrop(true)
                                    .width(Constraint::Length(34))
                                    .height(Constraint::Length(4))
                                    .alignment(Alignment::CENTER),
                                UiNode::Component(ComponentDescriptor::of::<DiscardModal>(
                                    DiscardModalProps {
                                        reason: SharedStr::from(reason.to_string()),
                                    },
                                    NodeKey::explicit("discard_modal"),
                                )),
                            );
                        }
                    }
                    KeyCode::Char('d') if !runtime.overlays.is_empty() => {
                        runtime.close_all_overlays();
                        form.borrow_mut().reset();
                        signals
                            .form_snapshot
                            .set(&runtime, FormSnapshot::from_form(&form.borrow()));
                        router.navigate_back(&mut runtime);
                    }
                    KeyCode::Esc if runtime.overlays.is_empty() => break,
                    _ => {
                        runtime.handle_event(active_root, &ui_event);
                    }
                }
            }
        }
    }

    Ok(())
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let interactive = std::env::args().any(|arg| arg == "--interactive");
    if interactive {
        run_interactive().await
    } else {
        run_headless_verification().await
    }
}
