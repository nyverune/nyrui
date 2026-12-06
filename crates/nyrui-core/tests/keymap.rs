//! Unit and integration tests for `nyrui_core::events::keymap` (`KeyChord`, `ChordParseError`,
//! `KeyScope`, `KeyResolveContext`, `Keymap`, and automatic text-input suppression per
//! **RFC-0001 §8.3**).

use nyrui_core::events::keymap::{
    ChordParseError, KeyChord, KeyResolveContext, KeyScope, Keymap, is_editing_text,
};
use nyrui_core::events::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use nyrui_core::layout::Column;
use nyrui_core::node::UiNode;
use nyrui_core::runtime::Runtime;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Action {
    OpenPalette,
    Quit,
    Cancel,
    Submit,
    FocusPrev,
    DeleteSelected,
    CreateNew,
    GlobalChar,
    GlobalSpace,
    GlobalPlus,
    ViewEnter,
    OverlayEnter,
    ComponentEnter,
    OverlayChar,
    ComponentChar,
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn release(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Release,
        state: KeyEventState::NONE,
    }
}

fn repeat(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Repeat,
        state: KeyEventState::NONE,
    }
}

// -----------------------------------------------------------------------------
// 1. Chord Parsing & Canonicalization
// -----------------------------------------------------------------------------

#[test]
fn chord_parser_parses_modifiers_special_keys_and_aliases() {
    assert_eq!(
        KeyChord::parse("ctrl+p"),
        Ok(KeyChord::new(KeyCode::Char('p'), KeyModifiers::CONTROL))
    );
    assert_eq!(
        KeyChord::parse("control+p"),
        Ok(KeyChord::new(KeyCode::Char('p'), KeyModifiers::CONTROL))
    );
    assert_eq!(
        KeyChord::parse("alt+enter"),
        Ok(KeyChord::new(KeyCode::Enter, KeyModifiers::ALT))
    );
    assert_eq!(
        KeyChord::parse("opt+return"),
        Ok(KeyChord::new(KeyCode::Enter, KeyModifiers::ALT))
    );
    assert_eq!(
        KeyChord::parse("shift+tab"),
        Ok(KeyChord::new(KeyCode::BackTab, KeyModifiers::SHIFT))
    );
    assert_eq!(
        KeyChord::parse("backtab"),
        Ok(KeyChord::new(KeyCode::BackTab, KeyModifiers::SHIFT))
    );
    assert_eq!(
        KeyChord::parse("d"),
        Ok(KeyChord::new(KeyCode::Char('d'), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("esc"),
        Ok(KeyChord::new(KeyCode::Esc, KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("escape"),
        Ok(KeyChord::new(KeyCode::Esc, KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("space"),
        Ok(KeyChord::new(KeyCode::Char(' '), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse(" "),
        Ok(KeyChord::new(KeyCode::Char(' '), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("+"),
        Ok(KeyChord::new(KeyCode::Char('+'), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("plus"),
        Ok(KeyChord::new(KeyCode::Char('+'), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("-"),
        Ok(KeyChord::new(KeyCode::Char('-'), KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("ctrl++"),
        Ok(KeyChord::new(KeyCode::Char('+'), KeyModifiers::CONTROL))
    );
    assert_eq!(
        KeyChord::parse("ctrl+shift++"),
        Ok(KeyChord::new(
            KeyCode::Char('+'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        ))
    );
    assert_eq!(
        KeyChord::parse(" ctrl + alt + f12 "),
        Ok(KeyChord::new(
            KeyCode::F(12),
            KeyModifiers::CONTROL | KeyModifiers::ALT
        ))
    );
    assert_eq!(
        KeyChord::parse("super+k"),
        Ok(KeyChord::new(KeyCode::Char('k'), KeyModifiers::SUPER))
    );
    assert_eq!(
        KeyChord::parse("cmd+k"),
        Ok(KeyChord::new(KeyCode::Char('k'), KeyModifiers::SUPER))
    );
    assert_eq!(
        KeyChord::parse("meta+x"),
        Ok(KeyChord::new(KeyCode::Char('x'), KeyModifiers::META))
    );
    assert_eq!(
        KeyChord::parse("pgup"),
        Ok(KeyChord::new(KeyCode::PageUp, KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("pgdn"),
        Ok(KeyChord::new(KeyCode::PageDown, KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("bs"),
        Ok(KeyChord::new(KeyCode::Backspace, KeyModifiers::NONE))
    );
    assert_eq!(
        KeyChord::parse("del"),
        Ok(KeyChord::new(KeyCode::Delete, KeyModifiers::NONE))
    );
}

#[test]
fn chord_canonicalization_and_display_roundtrip() {
    // Shift+Tab canonicalizes identically across terminal representations
    let parsed_shift_tab = KeyChord::parse("shift+tab").expect("shift+tab");
    assert_eq!(
        parsed_shift_tab,
        KeyChord::from_key_event(&press(KeyCode::BackTab, KeyModifiers::SHIFT))
    );
    assert_eq!(
        parsed_shift_tab,
        KeyChord::from_key_event(&press(KeyCode::BackTab, KeyModifiers::NONE))
    );
    assert_eq!(
        parsed_shift_tab,
        KeyChord::from_key_event(&press(KeyCode::Tab, KeyModifiers::SHIFT))
    );
    assert_eq!(parsed_shift_tab.to_string(), "shift+tab");

    // Uppercase ASCII letters canonicalize to lowercase + SHIFT
    let parsed_upper_d = KeyChord::parse("D").expect("D");
    let parsed_shift_d = KeyChord::parse("shift+d").expect("shift+d");
    assert_eq!(parsed_upper_d, parsed_shift_d);
    assert_eq!(
        parsed_upper_d,
        KeyChord::from_key_event(&press(KeyCode::Char('D'), KeyModifiers::NONE))
    );
    assert_eq!(
        parsed_upper_d,
        KeyChord::from_key_event(&press(KeyCode::Char('D'), KeyModifiers::SHIFT))
    );
    assert_eq!(parsed_upper_d.to_string(), "shift+d");

    // Display round-trips back to identical KeyChord
    for raw in [
        "ctrl+p",
        "alt+enter",
        "shift+tab",
        "d",
        "space",
        "esc",
        "ctrl+shift+f5",
        "ctrl++",
    ] {
        let chord: KeyChord = raw.parse().expect("valid chord");
        let reparsed = KeyChord::parse(&chord.to_string()).expect("roundtrip display");
        assert_eq!(chord, reparsed, "roundtrip mismatch for `{raw}`");
    }
}

#[test]
fn chord_parser_rejects_malformed_inputs() {
    assert_eq!(KeyChord::parse(""), Err(ChordParseError::Empty));
    assert_eq!(KeyChord::parse("   "), Err(ChordParseError::Empty));

    assert_eq!(KeyChord::parse("ctrl"), Err(ChordParseError::MissingKey));
    assert_eq!(
        KeyChord::parse("ctrl+shift"),
        Err(ChordParseError::MissingKey)
    );

    assert!(matches!(
        KeyChord::parse("+a"),
        Err(ChordParseError::InvalidSyntax(_))
    ));
    assert!(matches!(
        KeyChord::parse("ctrl+"),
        Err(ChordParseError::InvalidSyntax(_))
    ));
    assert!(matches!(
        KeyChord::parse("++"),
        Err(ChordParseError::InvalidSyntax(_))
    ));
    assert!(matches!(
        KeyChord::parse("ctrl++a"),
        Err(ChordParseError::InvalidSyntax(_))
    ));

    assert!(matches!(
        KeyChord::parse("ctrl+ctrl+p"),
        Err(ChordParseError::DuplicateModifier(_))
    ));
    assert!(matches!(
        KeyChord::parse("control+ctrl+p"),
        Err(ChordParseError::DuplicateModifier(_))
    ));

    assert!(matches!(
        KeyChord::parse("hyperx+p"),
        Err(ChordParseError::UnknownModifier(_))
    ));

    assert!(matches!(
        KeyChord::parse("ctrl+foobar"),
        Err(ChordParseError::UnknownKey(_))
    ));
    assert!(matches!(
        KeyChord::parse("f0"),
        Err(ChordParseError::UnknownKey(_))
    ));
    assert!(matches!(
        KeyChord::parse("f25"),
        Err(ChordParseError::UnknownKey(_))
    ));
}

// -----------------------------------------------------------------------------
// 2. Scope Precedence (Component > Overlay > View > Global)
// -----------------------------------------------------------------------------

#[test]
fn scope_precedence_resolves_most_specific_active_scope() {
    let keymap = Keymap::new()
        .bind("enter", Action::Submit)
        .bind_in(KeyScope::View("identities"), "enter", Action::ViewEnter)
        .bind_in(KeyScope::Overlay, "enter", Action::OverlayEnter)
        .bind_in(KeyScope::Component, "enter", Action::ComponentEnter);

    let enter = press(KeyCode::Enter, KeyModifiers::NONE);

    // 1. Only Global active
    assert_eq!(
        keymap.resolve_key_event_with_scope(&enter, KeyResolveContext::new()),
        Some((KeyScope::Global, &Action::Submit))
    );

    // 2. Unrelated view falls back to Global
    assert_eq!(
        keymap.resolve_key_event_with_scope(&enter, KeyResolveContext::new().with_view("settings")),
        Some((KeyScope::Global, &Action::Submit))
    );

    // 3. Matching View overrides Global
    assert_eq!(
        keymap
            .resolve_key_event_with_scope(&enter, KeyResolveContext::new().with_view("identities")),
        Some((KeyScope::View("identities"), &Action::ViewEnter))
    );

    // 4. Overlay overrides View and Global
    assert_eq!(
        keymap.resolve_key_event_with_scope(
            &enter,
            KeyResolveContext::new()
                .with_view("identities")
                .with_overlay(true),
        ),
        Some((KeyScope::Overlay, &Action::OverlayEnter))
    );

    // 5. Component overrides Overlay, View, and Global
    assert_eq!(
        keymap.resolve_key_event_with_scope(
            &enter,
            KeyResolveContext::new()
                .with_view("identities")
                .with_overlay(true)
                .with_component(true),
        ),
        Some((KeyScope::Component, &Action::ComponentEnter))
    );
}

// -----------------------------------------------------------------------------
// 3. Automatic Text-Input Suppression (RFC-0001 §8.3)
// -----------------------------------------------------------------------------

#[test]
fn text_input_editing_suppresses_unmodified_printable_view_and_global_bindings() {
    let keymap = Keymap::new()
        .bind("ctrl+p", Action::OpenPalette)
        .bind("alt+enter", Action::Submit)
        .bind("shift+tab", Action::FocusPrev)
        .bind("esc", Action::Cancel)
        .bind("q", Action::GlobalChar)
        .bind("space", Action::GlobalSpace)
        .bind("+", Action::GlobalPlus)
        .bind_in(KeyScope::View("identities"), "d", Action::DeleteSelected)
        .bind_in(KeyScope::View("identities"), "a", Action::CreateNew)
        .bind_in(KeyScope::Overlay, "x", Action::OverlayChar)
        .bind_in(KeyScope::Component, "c", Action::ComponentChar);

    let normal_ctx = KeyResolveContext::new()
        .with_view("identities")
        .with_overlay(true)
        .with_component(true)
        .with_editing_text(false);

    // Without text editing, all printable single-character bindings match normally
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('d'), KeyModifiers::NONE), normal_ctx),
        Some(&Action::DeleteSelected)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('a'), KeyModifiers::NONE), normal_ctx),
        Some(&Action::CreateNew)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('q'), KeyModifiers::NONE), normal_ctx),
        Some(&Action::GlobalChar)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char(' '), KeyModifiers::NONE), normal_ctx),
        Some(&Action::GlobalSpace)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('+'), KeyModifiers::NONE), normal_ctx),
        Some(&Action::GlobalPlus)
    );

    // While actively editing text:
    let editing_ctx = normal_ctx.with_editing_text(true);

    // Unmodified printable chars in View and Global scopes are suppressed
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('d'), KeyModifiers::NONE), editing_ctx),
        None
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('a'), KeyModifiers::NONE), editing_ctx),
        None
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('q'), KeyModifiers::NONE), editing_ctx),
        None
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char(' '), KeyModifiers::NONE), editing_ctx),
        None
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('+'), KeyModifiers::NONE), editing_ctx),
        None
    );

    // Modified chords and non-printable control keys still match in Global/View
    assert_eq!(
        keymap.resolve_key_event(
            &press(KeyCode::Char('p'), KeyModifiers::CONTROL),
            editing_ctx
        ),
        Some(&Action::OpenPalette)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Enter, KeyModifiers::ALT), editing_ctx),
        Some(&Action::Submit)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::BackTab, KeyModifiers::SHIFT), editing_ctx),
        Some(&Action::FocusPrev)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Esc, KeyModifiers::NONE), editing_ctx),
        Some(&Action::Cancel)
    );

    // Component and Overlay scopes remain active even when editing text
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('c'), KeyModifiers::NONE), editing_ctx),
        Some(&Action::ComponentChar)
    );
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('x'), KeyModifiers::NONE), editing_ctx),
        Some(&Action::OverlayChar)
    );
}

// -----------------------------------------------------------------------------
// 4. Runtime & FocusManager Integration (NodeFlags::TEXT_INPUT Auto-Detection)
// -----------------------------------------------------------------------------

#[test]
fn runtime_focus_text_input_flag_automatically_toggles_suppression() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .child(UiNode::text("IdentityList").focusable(true))
            .child(UiNode::text("FilterInput").focusable(true).text_input(true))
            .into_descriptor(),
    );

    let children = runtime.arena.get(root).expect("root").children.clone();
    let list_id = children[0];
    let input_id = children[1];

    let keymap = Keymap::new()
        .bind("ctrl+p", Action::OpenPalette)
        .bind("esc", Action::Cancel)
        .bind_in(KeyScope::View("identities"), "d", Action::DeleteSelected)
        .bind_in(KeyScope::View("identities"), "a", Action::CreateNew);

    let d_key = press(KeyCode::Char('d'), KeyModifiers::NONE);
    let ctrl_p = press(KeyCode::Char('p'), KeyModifiers::CONTROL);
    let esc = press(KeyCode::Esc, KeyModifiers::NONE);

    // Focus list_id (not editing text) -> 'd' matches DeleteSelected
    runtime.focus_node(list_id).expect("focus list");
    assert!(!is_editing_text(&runtime.arena, runtime.active_focus()));
    assert_eq!(
        keymap.resolve_in_runtime(&runtime, Some("identities"), false, &d_key),
        Some(&Action::DeleteSelected)
    );

    // Tab to FilterInput (has NodeFlags::TEXT_INPUT) -> 'd' suppressed, ctrl+p & esc still match
    runtime.focus_next();
    assert_eq!(runtime.active_focus(), Some(input_id));
    assert!(is_editing_text(&runtime.arena, runtime.active_focus()));
    assert_eq!(
        keymap.resolve_in_runtime(&runtime, Some("identities"), false, &d_key),
        None
    );
    assert_eq!(
        keymap.resolve_in_runtime(&runtime, Some("identities"), false, &ctrl_p),
        Some(&Action::OpenPalette)
    );
    assert_eq!(
        keymap.resolve_in_runtime(&runtime, Some("identities"), false, &esc),
        Some(&Action::Cancel)
    );

    // Exiting text-edit mode restores 'd' shortcut immediately
    runtime.arena.set_text_input(input_id, false);
    assert!(!is_editing_text(&runtime.arena, runtime.active_focus()));
    assert_eq!(
        keymap.resolve_in_runtime(&runtime, Some("identities"), false, &d_key),
        Some(&Action::DeleteSelected)
    );
}

// -----------------------------------------------------------------------------
// 5. Key Release Filtering & Mutation APIs
// -----------------------------------------------------------------------------

#[test]
fn key_release_events_are_ignored_and_mutations_work() {
    let mut keymap = Keymap::new();
    assert!(keymap.is_empty());

    let prev = keymap
        .try_bind(KeyScope::Global, "ctrl+q", Action::Quit)
        .expect("valid chord");
    assert_eq!(prev, None);
    assert_eq!(keymap.len(), 1);
    assert!(!keymap.is_empty());

    let ctx = KeyResolveContext::new();
    assert_eq!(
        keymap.resolve_key_event(&press(KeyCode::Char('q'), KeyModifiers::CONTROL), ctx),
        Some(&Action::Quit)
    );
    assert_eq!(
        keymap.resolve_key_event(&repeat(KeyCode::Char('q'), KeyModifiers::CONTROL), ctx),
        Some(&Action::Quit)
    );
    assert_eq!(
        keymap.resolve_key_event(&release(KeyCode::Char('q'), KeyModifiers::CONTROL), ctx),
        None
    );

    let chord = KeyChord::parse("ctrl+q").expect("ctrl+q");
    assert_eq!(keymap.get(KeyScope::Global, chord), Some(&Action::Quit));
    assert_eq!(keymap.unbind(KeyScope::Global, chord), Some(Action::Quit));
    assert!(keymap.is_empty());

    assert!(
        keymap
            .try_bind(KeyScope::Global, "bad+key", Action::Quit)
            .is_err()
    );
}
