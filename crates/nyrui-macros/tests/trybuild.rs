//! Compile-time diagnostic test suite using `trybuild` (**RFC-0001 §13.3**).
//!
//! Verifies that `#[derive(Props)]`, `#[component]`, and `ui!` produce clear, span-accurate
//! compiler diagnostics for missing required props, unknown prop names, type mismatches,
//! invalid keys, invalid control flow, and invalid slot syntax.

#[test]
fn macro_diagnostics() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass_valid_ui.rs");

    // Missing required props (typestate builder enforcement)
    t.compile_fail("tests/ui/missing_required_prop.rs");
    t.compile_fail("tests/ui/missing_required_derive_prop.rs");

    // Unknown prop names & prop/positional/key type mismatches
    t.compile_fail("tests/ui/unknown_prop_name.rs");
    t.compile_fail("tests/ui/prop_type_mismatch.rs");
    t.compile_fail("tests/ui/positional_type_mismatch.rs");
    t.compile_fail("tests/ui/positional_after_named.rs");
    t.compile_fail("tests/ui/invalid_key_type.rs");
    t.compile_fail("tests/ui/duplicate_key.rs");

    // Invalid slot syntax & scoped slot type mismatches
    t.compile_fail("tests/ui/invalid_slot_unknown.rs");
    t.compile_fail("tests/ui/invalid_slot_duplicate.rs");
    t.compile_fail("tests/ui/invalid_slot_outside_component.rs");
    t.compile_fail("tests/ui/invalid_slot_scoped_type_mismatch.rs");
    t.compile_fail("tests/ui/invalid_slot_missing_body.rs");

    // Control-flow type & exhaustiveness diagnostics
    t.compile_fail("tests/ui/control_flow_non_bool_if.rs");
    t.compile_fail("tests/ui/control_flow_non_exhaustive_match.rs");

    // #[action] & #[derive(Validate)] pass & compile-fail diagnostics (RFC-0002 §4.5)
    t.pass("tests/ui/pass_valid_action.rs");
    t.compile_fail("tests/ui/action_non_async.rs");
    t.compile_fail("tests/ui/action_missing_id.rs");
    t.compile_fail("tests/ui/action_aliases_without_cli.rs");
    t.compile_fail("tests/ui/action_arg_without_cli.rs");
    t.compile_fail("tests/ui/action_invalid_return_type.rs");
    t.compile_fail("tests/ui/action_wrong_error_type.rs");
    t.compile_fail("tests/ui/action_mut_ctx.rs");
    t.compile_fail("tests/ui/action_unknown_attr.rs");
    t.compile_fail("tests/ui/action_duplicate_alias.rs");
    t.compile_fail("tests/ui/action_missing_cli_output.rs");
}
