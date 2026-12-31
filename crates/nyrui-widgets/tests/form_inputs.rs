//! Headless `TestBackend` integration tests for `nyrui-widgets` form input widgets:
//! `TextInput`, `TextArea`, `Checkbox`, `RadioGroup<T>`, and `Select<T>`.

use nyrui_core::callback::Callback;
use nyrui_core::events::{
    KeyCode, KeyEvent, KeyModifiers, KeyScope, Keymap, MouseButton, MouseEvent, MouseEventKind,
    UiEvent, is_editing_text,
};
use nyrui_core::forms::{FieldState, ValidationTrigger, non_empty};
use nyrui_core::layout::{Column, Constraint, Direction, Rect};
use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;
use nyrui_widgets::{
    Checkbox, FieldBinding, RadioGroup, Select, SelectOption, TextArea, TextInput,
};

use ratatui::style::Modifier;
use std::cell::RefCell;
use std::rc::Rc;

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

// -----------------------------------------------------------------------------
// 1. `TextInput`: Graphemes, Word Jumps, Selection, Paste, Masking, Keymap & FieldState
// -----------------------------------------------------------------------------

#[test]
fn text_input_grapheme_editing_word_jumps_selection_paste_and_field_state() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());

    let field = FieldBinding::new(
        FieldState::new(String::new())
            .with_trigger(ValidationTrigger::OnBlur)
            .with_validator(non_empty("Username required")),
    );
    let submitted: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted_clone = submitted.clone();

    let root = runtime.mount_root(
        Column::new()
            .child_with(
                Constraint::Length(1),
                TextInput::new()
                    .placeholder("Enter name...")
                    .field(field.clone())
                    .on_submit(Callback::new(move |val| {
                        submitted_clone.borrow_mut().push(val);
                    })),
            )
            .child_with(Constraint::Length(1), Checkbox::new("Other"))
            .into_descriptor(),
    );

    let children = runtime.arena.get(root).expect("root").children.clone();
    let input_id = children[0];
    let other_id = children[1];

    // Before typing, placeholder is rendered in TestBackend.
    let renderer = RatatuiRenderer::new();
    let buf0 = renderer
        .render_to_buffer(&mut runtime, root, 20, 2)
        .expect("render placeholder");
    assert!(buffer_to_string(&buf0).starts_with("Enter name..."));
    assert_eq!(
        buf0.cell((0, 0)).expect("ph cell").fg,
        Theme::dark().components.input_placeholder.fg.expect("fg")
    );

    // Focus TextInput -> NodeFlags::TEXT_INPUT suppresses single-char Keymap bindings!
    runtime.focus_node(input_id).expect("focus input");
    assert!(is_editing_text(&runtime.arena, runtime.active_focus()));

    let keymap = Keymap::new()
        .bind("q", "quit")
        .bind_in(KeyScope::View("form"), "d", "delete")
        .bind("ctrl+p", "palette")
        .bind("esc", "escape");

    // Unmodified 'd' and 'q' are suppressed while TextInput is focused; ctrl+p and esc still match!
    assert_eq!(
        keymap.resolve_in_runtime(
            &runtime,
            Some("form"),
            false,
            &KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
        ),
        None
    );
    assert_eq!(
        keymap.resolve_in_runtime(
            &runtime,
            Some("form"),
            false,
            &KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
        ),
        None
    );
    assert_eq!(
        keymap.resolve_in_runtime(
            &runtime,
            Some("form"),
            false,
            &KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
        ),
        Some(&"palette")
    );

    // Paste multi-byte UTF-8 containing combining mark ("e\u{0301}"), ZWJ emoji, and newline.
    runtime.handle_event(root, &UiEvent::paste("cafe\u{0301}\n👩\u{200d}💻 world"));
    assert_eq!(field.value(), "cafe\u{0301} 👩\u{200d}💻 world");
    assert!(field.is_dirty());
    assert!(!field.is_touched());

    // Ctrl+Left jumps over "world", then Shift+Ctrl+Right selects "world", typing replaces it!
    runtime.handle_event(root, &key_mod(KeyCode::Left, KeyModifiers::CONTROL));
    runtime.handle_event(
        root,
        &key_mod(KeyCode::Right, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
    );
    runtime.handle_event(root, &key(KeyCode::Char('r')));
    runtime.handle_event(root, &key(KeyCode::Char('s')));
    assert_eq!(field.value(), "cafe\u{0301} 👩\u{200d}💻 rs");

    // Home -> Right 3 times -> Right 1 more moves cleanly past combining "e\u{0301}" cluster,
    // Backspace deletes the ENTIRE "e\u{0301}" grapheme cluster as one unit!
    runtime.handle_event(root, &key(KeyCode::Home));
    for _ in 0..4 {
        runtime.handle_event(root, &key(KeyCode::Right));
    }
    runtime.handle_event(root, &key(KeyCode::Backspace));
    assert_eq!(field.value(), "caf 👩\u{200d}💻 rs");

    // Enter emits on_submit with current text.
    runtime.handle_event(root, &key(KeyCode::Enter));
    assert_eq!(*submitted.borrow(), vec!["caf 👩\u{200d}💻 rs".to_string()]);

    // Select all (Ctrl+A) and Backspace empties the input; blurring triggers FieldState OnBlur validation!
    runtime.handle_event(root, &key_mod(KeyCode::Char('a'), KeyModifiers::CONTROL));
    runtime.handle_event(root, &key(KeyCode::Backspace));
    assert_eq!(field.value(), "");
    assert!(!field.has_errors()); // OnBlur has not fired yet

    runtime.focus_node(other_id).expect("blur input to other");
    assert!(!is_editing_text(&runtime.arena, runtime.active_focus()));
    assert!(field.is_touched());
    assert!(field.has_errors());
    assert_eq!(field.borrow().first_error(), Some("Username required"));

    // Error styling is rendered on TestBackend using Theme::styles.input_error.
    runtime.flush();
    let buf_err = renderer
        .render_to_buffer(&mut runtime, root, 20, 2)
        .expect("render error input");
    assert_eq!(
        buf_err.cell((19, 0)).expect("err cell").fg,
        Theme::dark().components.input_error.fg.expect("err fg")
    );
}

#[test]
fn text_input_password_masking_and_mouse_cursor_click() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());
    let field = FieldBinding::new(FieldState::new(String::new()));

    let root = runtime.mount_root(
        TextInput::new()
            .password(true)
            .mask_char('*')
            .field(field.clone())
            .into_descriptor(),
    );
    runtime.focus_node(root).expect("focus password input");

    // Paste 4 grapheme clusters ("e\u{0301}" counts as 1 cluster, "a", "b", "c" => 4 masks).
    runtime.handle_event(root, &UiEvent::paste("abce\u{0301}"));
    assert_eq!(field.value(), "abce\u{0301}");

    let renderer = RatatuiRenderer::new();
    let buf = renderer
        .render_to_buffer(&mut runtime, root, 10, 1)
        .expect("render masked input");
    assert_eq!(buffer_to_string(&buf), "****      ");
    // Cursor is rendered at column 4 with REVERSED modifier.
    assert!(
        buf.cell((4, 0))
            .expect("cursor cell")
            .modifier
            .contains(Modifier::REVERSED)
    );

    // Click column 1 -> cursor moves between 'a' and 'b'; typing 'Z' inserts at index 1!
    runtime.handle_event(root, &left_click(1, 0));
    runtime.handle_event(root, &key(KeyCode::Char('Z')));
    assert_eq!(field.value(), "aZbce\u{0301}");
}

// -----------------------------------------------------------------------------
// 2. `TextArea`: Multi-line Editing, 2D Selection, Line Numbers & FieldState
// -----------------------------------------------------------------------------

#[test]
fn text_area_multiline_editing_selection_paste_and_snapshot() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());
    let field = FieldBinding::new(
        FieldState::new(String::from("hello"))
            .with_trigger(ValidationTrigger::OnChange)
            .with_validator(non_empty("Notes cannot be empty")),
    );

    let root = runtime.mount_root(
        TextArea::new()
            .line_numbers(true)
            .field(field.clone())
            .into_descriptor(),
    );
    runtime.focus_node(root).expect("focus text area");
    assert!(is_editing_text(&runtime.arena, runtime.active_focus()));

    // Enter splits line, paste inserts multi-line UTF-8 with CRLF normalization.
    runtime.handle_event(root, &key(KeyCode::Enter));
    runtime.handle_event(root, &UiEvent::paste("cafe\u{0301}\r\nthird line"));
    assert_eq!(field.value(), "hello\ncafe\u{0301}\nthird line");
    assert!(field.is_dirty());

    let renderer = RatatuiRenderer::new();
    let buf = renderer
        .render_to_buffer(&mut runtime, root, 16, 3)
        .expect("render textarea");
    let snap = buffer_to_string(&buf);
    let lines: Vec<&str> = snap.lines().collect();
    assert_eq!(lines[0], "1 hello         ");
    assert_eq!(lines[1], "2 cafe\u{0301}          ");
    assert_eq!(lines[2], "3 third line    ");

    // Up -> Home -> Backspace merges line 2 ("café") onto line 1 ("hello").
    runtime.handle_event(root, &key(KeyCode::Up));
    runtime.handle_event(root, &key(KeyCode::Home));
    runtime.handle_event(root, &key(KeyCode::Backspace));
    assert_eq!(field.value(), "hellocafe\u{0301}\nthird line");

    // Ctrl+A + Delete clears entire TextArea -> OnChange validator immediately flags error!
    runtime.handle_event(root, &key_mod(KeyCode::Char('a'), KeyModifiers::CONTROL));
    runtime.handle_event(root, &key(KeyCode::Delete));
    assert_eq!(field.value(), "");
    assert_eq!(field.borrow().first_error(), Some("Notes cannot be empty"));
}

// -----------------------------------------------------------------------------
// 3. `Checkbox`: Keyboard/Mouse Toggling, `FieldState<bool>` & Live Theme
// -----------------------------------------------------------------------------

#[test]
fn checkbox_keyboard_mouse_field_binding_and_theme_snapshot() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());
    let field = FieldBinding::new(
        FieldState::new(false)
            .with_trigger(ValidationTrigger::OnBlur)
            .with_rule(|&checked| {
                if checked {
                    Ok(())
                } else {
                    Err("Must accept terms".into())
                }
            }),
    );

    let root = runtime.mount_root(
        Checkbox::new("Accept terms")
            .field(field.clone())
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let buf0 = renderer
        .render_to_buffer(&mut runtime, root, 20, 1)
        .expect("render unchecked");
    assert_eq!(buffer_to_string(&buf0), "[ ] Accept terms    ");
    assert!(!field.value());
    assert!(!field.is_dirty());

    // Focus and press Space -> checks the box and updates FieldState<bool>.
    runtime.focus_node(root).expect("focus checkbox");
    // Checkbox is NOT a text input, so global single-char keybindings remain active.
    assert!(!is_editing_text(&runtime.arena, runtime.active_focus()));

    runtime.handle_event(root, &key(KeyCode::Char(' ')));
    assert!(field.value());
    assert!(field.is_dirty());

    let buf1 = renderer
        .render_to_buffer(&mut runtime, root, 20, 1)
        .expect("render checked");
    assert_eq!(buffer_to_string(&buf1), "[x] Accept terms    ");
    assert_eq!(
        buf1.cell((0, 0)).expect("focused cell").bg,
        Theme::dark().components.selection.bg.expect("selection bg")
    );

    // Mouse left-click toggles back to unchecked -> dirty clears back to false!
    runtime.handle_event(root, &left_click(2, 0));
    assert!(!field.value());
    assert!(!field.is_dirty());

    // Blur while unchecked triggers OnBlur validation rule on FieldState<bool>.
    runtime.blur_focus();
    assert!(field.is_touched());
    assert_eq!(field.borrow().first_error(), Some("Must accept terms"));

    // Live theme switch to Light updates rendered colors.
    runtime.set_theme(Theme::light());
    runtime.flush();
    let buf_light = renderer
        .render_to_buffer(&mut runtime, root, 20, 1)
        .expect("render light theme");
    assert_eq!(
        buf_light.cell((0, 0)).expect("light err cell").fg,
        Theme::light()
            .components
            .input_error
            .fg
            .expect("light err fg")
    );
}

// -----------------------------------------------------------------------------
// 4. `RadioGroup<T>`: Vertical/Horizontal Keyboard & Mouse Selection + FieldState
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum AuthMethod {
    SshKey,
    Agent,
    Password,
}

#[test]
fn radio_group_keyboard_mouse_skips_disabled_and_updates_field_state() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());
    let field = FieldBinding::new(FieldState::new(AuthMethod::SshKey));

    let root = runtime.mount_root(
        RadioGroup::new()
            .option("SSH Key", AuthMethod::SshKey)
            .push_option(SelectOption::new("Agent", AuthMethod::Agent).disabled(true))
            .option("Password", AuthMethod::Password)
            .direction(Direction::Vertical)
            .field(field.clone())
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let buf0 = renderer
        .render_to_buffer(&mut runtime, root, 16, 3)
        .expect("render radio group");
    assert_eq!(
        buffer_to_string(&buf0),
        "(•) SSH Key     \n( ) Agent       \n( ) Password    "
    );

    // Focus and press Down -> skips disabled "Agent" and selects "Password"!
    runtime.focus_node(root).expect("focus radio group");
    runtime.handle_event(root, &key(KeyCode::Down));
    assert_eq!(field.value(), AuthMethod::Password);
    assert!(field.is_dirty());

    let buf1 = renderer
        .render_to_buffer(&mut runtime, root, 16, 3)
        .expect("render password selected");
    assert_eq!(
        buffer_to_string(&buf1),
        "( ) SSH Key     \n( ) Agent       \n(•) Password    "
    );

    // Clicking disabled row 1 ("Agent") is ignored; clicking row 0 selects "SSH Key".
    runtime.layout(root, Rect::new(0, 0, 16, 3));
    runtime.handle_event(root, &left_click(2, 1));
    assert_eq!(field.value(), AuthMethod::Password);

    runtime.handle_event(root, &left_click(2, 0));
    assert_eq!(field.value(), AuthMethod::SshKey);
    assert!(!field.is_dirty());

    runtime.blur_focus();
    assert!(field.is_touched());
}

// -----------------------------------------------------------------------------
// 5. `Select<T>`: Expand/Collapse, Keyboard/Mouse Commit, Esc & FieldState
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Region {
    UsEast,
    EuCentral,
    ApSouth,
}

#[test]
fn select_dropdown_keyboard_mouse_escape_and_field_state() {
    let mut runtime = Runtime::new().with_theme(Theme::dark());
    let field: FieldBinding<Option<Region>> = FieldBinding::new(
        FieldState::new(None)
            .with_trigger(ValidationTrigger::OnBlur)
            .with_rule(|val| {
                if val.is_some() {
                    Ok(())
                } else {
                    Err("Select a region".into())
                }
            }),
    );

    let root = runtime.mount_root(
        Select::new()
            .placeholder("Choose region")
            .option("US East", Region::UsEast)
            .push_option(SelectOption::new("EU Central", Region::EuCentral).disabled(true))
            .option("AP South", Region::ApSouth)
            .field_opt(field.clone())
            .into_descriptor(),
    );

    let renderer = RatatuiRenderer::new();
    let buf_closed = renderer
        .render_to_buffer(&mut runtime, root, 18, 4)
        .expect("render closed select");
    let closed_lines: Vec<String> = buffer_to_string(&buf_closed)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(closed_lines[0], "Choose region    ▾");
    assert_eq!(closed_lines[1], "                  ");

    // Focus and press Enter to open dropdown -> highlights US East, shows options below!
    runtime.focus_node(root).expect("focus select");
    runtime.handle_event(root, &key(KeyCode::Enter));

    let buf_open = renderer
        .render_to_buffer(&mut runtime, root, 18, 4)
        .expect("render open select");
    let open_lines: Vec<String> = buffer_to_string(&buf_open)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(open_lines[0], "Choose region    ▴");
    assert_eq!(open_lines[1], "  US East         ");
    assert_eq!(open_lines[2], "  EU Central      ");
    assert_eq!(open_lines[3], "  AP South        ");

    // Down skips disabled EU Central -> highlights AP South; Esc cancels without committing!
    runtime.handle_event(root, &key(KeyCode::Down));
    runtime.handle_event(root, &key(KeyCode::Esc));
    assert_eq!(field.value(), None);

    // Click header row 0 to open again, then click row 3 ("AP South") to commit!
    runtime.handle_event(root, &left_click(4, 0));
    runtime.handle_event(root, &left_click(4, 3));
    assert_eq!(field.value(), Some(Region::ApSouth));
    assert!(field.is_dirty());

    let buf_selected = renderer
        .render_to_buffer(&mut runtime, root, 18, 4)
        .expect("render selected select");
    let sel_lines: Vec<String> = buffer_to_string(&buf_selected)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(sel_lines[0], "AP South         ▾");
    assert_eq!(sel_lines[1], "                  ");

    // Blur validates field -> valid because Region::ApSouth is selected!
    runtime.blur_focus();
    assert!(field.is_touched());
    assert!(!field.has_errors());
}

#[test]
fn text_input_and_text_area_support_ctrl_c_x_v_clipboard_shortcuts() {
    use nyrui_core::action::AppContext;
    use nyrui_core::clipboard::{Clipboard, ClipboardProvider, MemoryClipboard};
    use std::sync::Arc;

    let mem = MemoryClipboard::with_text("git@ejemplo:nyverune/nyscope.git");
    let app_ctx = Arc::new(AppContext::new().with_service(Clipboard::new(mem.clone())));
    let mut runtime = Runtime::new().with_app_context(app_ctx.clone());

    let field = FieldBinding::new(FieldState::new(String::new()));
    let root = runtime.mount_root(TextInput::new().field(field.clone()).into_descriptor());
    runtime.flush();
    runtime.focus_node(root).expect("focus text input");

    // Ctrl+V pastes from clipboard into TextInput
    let res = runtime.handle_event(root, &key_mod(KeyCode::Char('v'), KeyModifiers::CONTROL));
    assert!(res.is_stopped());
    assert_eq!(field.value(), "git@ejemplo:nyverune/nyscope.git");

    // Ctrl+C copies full field when nothing is selected
    mem.set_text("").expect("clear clipboard");
    runtime.handle_event(root, &key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(mem.snapshot(), "git@ejemplo:nyverune/nyscope.git");

    // Select last word (`git`) with Shift+Left*3 and Ctrl+X cuts only selection
    for _ in 0..3 {
        runtime.handle_event(root, &key_mod(KeyCode::Left, KeyModifiers::SHIFT));
    }
    runtime.handle_event(root, &key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!(mem.snapshot(), "git");
    assert_eq!(field.value(), "git@ejemplo:nyverune/nyscope.");

    // Password TextInput must never leak value on Ctrl+C or Ctrl+X
    let secret = FieldBinding::new(FieldState::new(String::from("super-secret")));
    let pw_root = runtime.mount_root(
        TextInput::new()
            .password(true)
            .field(secret.clone())
            .into_descriptor(),
    );
    runtime.flush();
    runtime.focus_node(pw_root).expect("focus password input");
    runtime.handle_event(pw_root, &key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(mem.snapshot(), "git");
    runtime.handle_event(pw_root, &key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!(mem.snapshot(), "git");
    assert_eq!(secret.value(), "super-secret");

    // Multi-line TextArea supports Ctrl+V, Ctrl+C, Ctrl+X
    let area_field = FieldBinding::new(FieldState::new(String::new()));
    let area_root = runtime.mount_root(TextArea::new().field(area_field.clone()).into_descriptor());
    runtime.flush();
    runtime.focus_node(area_root).expect("focus text area");

    mem.set_text("line1\nline2").expect("seed clipboard");
    runtime.handle_event(
        area_root,
        &key_mod(KeyCode::Char('v'), KeyModifiers::CONTROL),
    );
    assert_eq!(area_field.value(), "line1\nline2");

    mem.set_text("").expect("clear clipboard");
    runtime.handle_event(
        area_root,
        &key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert_eq!(mem.snapshot(), "line1\nline2");

    runtime.handle_event(
        area_root,
        &key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL),
    );
    assert_eq!(mem.snapshot(), "line1\nline2");
    assert_eq!(area_field.value(), "");
}
