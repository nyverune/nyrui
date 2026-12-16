//! Headless `TestBackend` integration tests for the `CommandPalette` composite overlay widget:
//! opening via `Ctrl+P` (and custom `Keymap` bindings), focus trapping, live fuzzy filtering,
//! keybinding hint rendering, `Action` dispatch on `Enter`, `Esc` dismissal, and focus
//! restoration.

use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, Validate, ValidationErrors,
};
use nyrui_core::callback::Callback;
use nyrui_core::events::{
    KeyChord, KeyCode, KeyEvent, KeyModifiers, KeyResolveContext, KeyScope, Keymap, MouseButton,
    MouseEvent, MouseEventKind, UiEvent, is_editing_text,
};
use nyrui_core::layout::{Column, Constraint, Rect};
use nyrui_core::node::TextNode;
use nyrui_core::props::SharedStr;
use nyrui_core::renderer::RatatuiRenderer;
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;
use nyrui_widgets::{Checkbox, CommandEntry, CommandPalette, CommandRegistry};

use ratatui::buffer::Buffer;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Sample Action + Service for end-to-end CommandPalette -> ActionDispatcher test
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct IdentityStore {
    created: Arc<Mutex<Vec<String>>>,
}

struct CreateIdentityInput {
    label: String,
}

impl Validate for CreateIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errs = ValidationErrors::new();
        if self.label.trim().is_empty() {
            errs.add("label", "must not be empty");
        }
        errs.into_result()
    }
}

struct CreateIdentityAction;

impl Action for CreateIdentityAction {
    const ID: &'static str = "identities.create";
    type Input = CreateIdentityInput;
    type Output = String;

    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx.require_service::<IdentityStore>()?;
            if let Ok(mut guard) = store.created.lock() {
                guard.push(input.label.clone());
            }
            Ok(input.label)
        })
    }
}

struct DeleteIdentityAction;

impl Action for DeleteIdentityAction {
    const ID: &'static str = "identities.delete";
    type Input = ();
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move { Ok(()) })
    }
}

struct ToggleThemeAction;

impl Action for ToggleThemeAction {
    const ID: &'static str = "theme.toggle";
    type Input = ();
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move { Ok(()) })
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum AppShortcut {
    OpenPalette,
    CreateIdentity,
    ToggleTheme,
}

fn key(code: KeyCode) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn key_mod(code: KeyCode, modifiers: KeyModifiers) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, modifiers))
}

fn left_click(col: u16, row: u16) -> UiEvent {
    UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn type_str(rt: &mut Runtime, root: nyrui_core::id::NodeId, text: &str) {
    for ch in text.chars() {
        rt.handle_event(root, &key(KeyCode::Char(ch)));
    }
    rt.flush();
}

fn buffer_lines(buf: &Buffer) -> Vec<String> {
    let area = *buf.area();
    let mut out = Vec::with_capacity(usize::from(area.height));
    for y in area.y..area.y + area.height {
        let mut line = String::new();
        for x in area.x..area.x + area.width {
            if let Some(cell) = buf.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        out.push(line.trim_end().to_string());
    }
    out
}

fn render(rt: &mut Runtime, root: nyrui_core::id::NodeId, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    rt.flush();
    rt.layout(root, area);
    rt.flush();
    let renderer = RatatuiRenderer::new();
    match renderer.render_to_buffer(rt, root, width, height) {
        Ok(buf) => buf,
        Err(e) => panic!("render_to_buffer failed: {e}"),
    }
}

// ---------------------------------------------------------------------------
// 1. End-to-end: Ctrl+P -> trap focus -> fuzzy filter -> Enter dispatches Action
// ---------------------------------------------------------------------------

#[test]
fn command_palette_opens_on_ctrl_p_filters_fuzzy_and_executes_action() {
    let store = IdentityStore::default();
    let app_ctx = Arc::new(AppContext::new().with_service(store.clone()));

    // Keymap with default Ctrl+P trigger plus action shortcuts displayed as hints in the palette.
    let keymap = CommandPalette::default_keymap(AppShortcut::OpenPalette)
        .bind_in(KeyScope::Global, "ctrl+n", AppShortcut::CreateIdentity)
        .bind_in(KeyScope::Global, "ctrl+t", AppShortcut::ToggleTheme);

    let executed_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let exec_log = Rc::clone(&executed_ids);

    // Build a Tokio current-thread runtime to execute the real async `Action` when triggered.
    let tokio_rt = match tokio::runtime::Builder::new_current_thread().build() {
        Ok(r) => Rc::new(r),
        Err(e) => panic!("failed to create tokio runtime: {e}"),
    };
    let tokio_ref = Rc::clone(&tokio_rt);
    let ctx_ref = Arc::clone(&app_ctx);

    let mut registry = CommandRegistry::new()
        .with_action::<CreateIdentityAction>(
            "Create Identity",
            Callback::new(move |()| {
                let res = tokio_ref.block_on(ActionDispatcher::dispatch::<CreateIdentityAction>(
                    &ctx_ref,
                    CreateIdentityInput {
                        label: "alice@example.com".to_string(),
                    },
                ));
                assert!(res.is_ok(), "CreateIdentityAction should succeed: {res:?}");
            }),
        )
        .with_action::<DeleteIdentityAction>("Delete Identity", Callback::new(|()| {}))
        .with_action::<ToggleThemeAction>("Toggle Theme", Callback::new(|()| {}));

    // Attach keybinding hints automatically from the active Keymap.
    registry.attach_keymap_hints(&keymap, |a| match a {
        AppShortcut::OpenPalette => "palette.open",
        AppShortcut::CreateIdentity => CreateIdentityAction::ID,
        AppShortcut::ToggleTheme => ToggleThemeAction::ID,
    });

    // Mount a main view with underlying text and two focusable checkboxes.
    let mut rt = Runtime::new().with_theme(Theme::dark());
    let root = rt.mount_root(
        Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new("UNDERLYING BACKGROUND TEXT THAT MUST BE CLEARED"),
            )
            .child_with(Constraint::Length(1), Checkbox::new("Main Checkbox A"))
            .child_with(Constraint::Length(1), Checkbox::new("Main Checkbox B"))
            .into_descriptor(),
    );
    let children = rt
        .arena
        .get(root)
        .map(|n| n.children.clone())
        .unwrap_or_default();
    let checkbox_a = children[1];
    assert!(rt.focus_node(checkbox_a).is_ok());
    assert_eq!(rt.active_focus(), Some(checkbox_a));

    // Press Ctrl+P -> resolve via Keymap -> open CommandPalette via OverlayManager.
    let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
    let resolve_ctx = KeyResolveContext {
        active_view: None,
        has_overlay: !rt.overlays.is_empty(),
        has_component: false,
        is_editing_text: is_editing_text(&rt.arena, rt.active_focus()),
    };
    assert_eq!(
        keymap.resolve(KeyChord::from_key_event(&ctrl_p), resolve_ctx),
        Some(&AppShortcut::OpenPalette)
    );

    let palette =
        CommandPalette::from_registry(registry).on_execute(Callback::new(move |id: SharedStr| {
            exec_log.borrow_mut().push(id.as_str().to_string());
        }));
    let _overlay_id = palette.open_in_runtime(&mut rt);

    // Focus must be trapped inside the palette overlay and immediately focused on its TextInput!
    assert!(!rt.overlays.is_empty());
    let input_focus = rt.active_focus();
    assert!(input_focus.is_some());
    assert_ne!(input_focus, Some(checkbox_a));
    assert!(
        is_editing_text(&rt.arena, input_focus),
        "CommandPalette auto_focus should land on its inner TextInput (NodeFlags::TEXT_INPUT)"
    );

    // Pressing Tab must stay trapped inside the overlay and never jump back to Main Checkbox A/B.
    rt.handle_event(root, &key(KeyCode::Tab));
    assert_eq!(rt.active_focus(), input_focus);

    // Render initial open palette and verify Clear + all 3 commands + keybinding hints.
    let buf = render(&mut rt, root, 72, 16);
    let joined = buffer_lines(&buf).join("\n");
    assert!(
        joined.contains("Command Palette"),
        "missing modal title:\n{joined}"
    );
    assert!(
        joined.contains("Create Identity"),
        "missing Create Identity:\n{joined}"
    );
    assert!(
        joined.contains("Delete Identity"),
        "missing Delete Identity:\n{joined}"
    );
    assert!(
        joined.contains("Toggle Theme"),
        "missing Toggle Theme:\n{joined}"
    );
    assert!(joined.contains("Ctrl+N"), "missing Ctrl+N hint:\n{joined}");
    assert!(joined.contains("Ctrl+T"), "missing Ctrl+T hint:\n{joined}");
    assert!(joined.contains("3/3"), "missing 3/3 match count:\n{joined}");

    // Type fuzzy query "crid" -> filters down to "Create Identity" (1/3).
    type_str(&mut rt, root, "crid");
    let buf = render(&mut rt, root, 72, 16);
    let joined = buffer_lines(&buf).join("\n");
    assert!(
        joined.contains("1/3"),
        "expected 1/3 match count:\n{joined}"
    );
    assert!(joined.contains("Create Identity"));
    assert!(!joined.contains("Delete Identity"));
    assert!(!joined.contains("Toggle Theme"));

    // Press Enter -> dispatches CreateIdentityAction, closes overlay, and restores focus!
    rt.handle_event(root, &key(KeyCode::Enter));
    rt.flush();

    assert!(
        rt.overlays.is_empty(),
        "CommandPalette should close automatically after executing a command"
    );
    assert_eq!(
        rt.active_focus(),
        Some(checkbox_a),
        "closing CommandPalette must restore focus to the previously focused NodeId"
    );
    assert_eq!(
        *executed_ids.borrow(),
        vec!["identities.create".to_string()]
    );
    let created = store.created.lock().map(|g| g.clone()).unwrap_or_default();
    assert_eq!(created, vec!["alice@example.com".to_string()]);
}

// ---------------------------------------------------------------------------
// 2. Navigation (Down/Up/Ctrl+N), Escape dismissal, and custom Keymap binding
// ---------------------------------------------------------------------------

#[test]
fn command_palette_navigation_escape_restores_focus_and_custom_keymap_works() {
    let custom_keymap = Keymap::new().bind_in(KeyScope::Global, "alt+x", AppShortcut::OpenPalette);
    let alt_x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT);
    assert_eq!(
        custom_keymap.resolve(
            KeyChord::from_key_event(&alt_x),
            KeyResolveContext::default()
        ),
        Some(&AppShortcut::OpenPalette)
    );

    let executed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let exec_ref = Rc::clone(&executed);

    let mut rt = Runtime::new();
    let root = rt.mount_root(Checkbox::new("Anchor").into_descriptor());
    assert!(rt.focus_node(root).is_ok());

    let palette_commands = vec![
        CommandEntry::new("cmd.one", "Open Settings").shortcut("Ctrl+,"),
        CommandEntry::new("cmd.two", "Open Terminal").shortcut("Ctrl+`"),
        CommandEntry::new("cmd.three", "Open Logs"),
    ];

    // Open palette, press Down once to highlight "Open Terminal", then press Esc -> no execution!
    let _id = CommandPalette::new()
        .commands(palette_commands.clone())
        .on_execute(Callback::new(move |id: SharedStr| {
            exec_ref.borrow_mut().push(id.as_str().to_string());
        }))
        .open_in_runtime(&mut rt);

    let _ = render(&mut rt, root, 60, 14);
    rt.handle_event(root, &key(KeyCode::Down));
    rt.flush();
    rt.handle_event(root, &key(KeyCode::Esc));
    rt.flush();

    assert!(rt.overlays.is_empty());
    assert_eq!(rt.active_focus(), Some(root));
    assert!(executed.borrow().is_empty());

    // Re-open, navigate with Ctrl+N to second command ("Open Terminal"), press Enter -> executes cmd.two.
    let exec_ref2 = Rc::clone(&executed);
    let _id = CommandPalette::new()
        .commands(palette_commands)
        .on_execute(Callback::new(move |id: SharedStr| {
            exec_ref2.borrow_mut().push(id.as_str().to_string());
        }))
        .open_in_runtime(&mut rt);

    let _ = render(&mut rt, root, 60, 14);
    rt.handle_event(root, &key_mod(KeyCode::Char('n'), KeyModifiers::CONTROL));
    rt.handle_event(root, &key(KeyCode::Enter));
    rt.flush();

    assert!(rt.overlays.is_empty());
    assert_eq!(rt.active_focus(), Some(root));
    assert_eq!(*executed.borrow(), vec!["cmd.two".to_string()]);
}

// ---------------------------------------------------------------------------
// 3. Mouse click on a filtered result row executes command & closes palette
// ---------------------------------------------------------------------------

#[test]
fn command_palette_mouse_click_executes_clicked_row() {
    let executed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let exec_ref = Rc::clone(&executed);

    let mut rt = Runtime::new();
    let root = rt.mount_root(Checkbox::new("Background").into_descriptor());
    assert!(rt.focus_node(root).is_ok());

    let _id = CommandPalette::new()
        .command(CommandEntry::new("first", "Alpha Command"))
        .command(CommandEntry::new("second", "Beta Command"))
        .on_execute(Callback::new(move |id: SharedStr| {
            exec_ref.borrow_mut().push(id.as_str().to_string());
        }))
        .open_in_runtime(&mut rt);

    let buf = render(&mut rt, root, 60, 14);
    let lines = buffer_lines(&buf);

    // Find the screen row where "Beta Command" was rendered and click on it.
    let beta_row = lines
        .iter()
        .position(|line| line.contains("Beta Command"))
        .expect("Beta Command should be rendered in palette");
    let beta_col = lines[beta_row]
        .find("Beta Command")
        .expect("Beta Command column");

    rt.handle_event(root, &left_click(beta_col as u16, beta_row as u16));
    rt.flush();

    assert!(rt.overlays.is_empty());
    assert_eq!(rt.active_focus(), Some(root));
    assert_eq!(*executed.borrow(), vec!["second".to_string()]);
}
