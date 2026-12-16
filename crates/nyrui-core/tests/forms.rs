//! Integration tests for `nyrui_core::forms`: `FieldState<V>`, `FormState<T: Validate>`,
//! `ValidationTrigger` policies (`OnChange`, `OnBlur`, `OnSubmit`), dependent field
//! invalidation, reset/commit lifecycles, `ActionDispatcher` `ValidationErrors` binding,
//! and router `BeforeLeave` dirty-form integration (**RFC-0001 §11.3 & §11.4**, **RFC-0002 §4.4**).

use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, Validate, ValidationErrors,
};
use nyrui_core::forms::{FieldState, FormState, ValidationTrigger, non_empty};
use nyrui_core::node::UiNode;
use nyrui_core::router::{NavigationDecision, Routable, Router};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// -----------------------------------------------------------------------------
// Domain Input + Shared Action Fixture (RFC-0002 §4.4)
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CreateIdentityInput {
    name: String,
    host: String,
    port: u16,
    passphrase: String,
    confirm_passphrase: String,
}

impl Validate for CreateIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errs = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errs.add("name", "Identity name is required");
        }
        if self.host.trim().is_empty() {
            errs.add("host", "Hostname is required");
        }
        if self.port == 0 {
            errs.add("port", "Port must be between 1 and 65535");
        }
        if !self.passphrase.is_empty() && self.passphrase.len() < 6 {
            errs.add("passphrase", "Passphrase must be at least 6 characters");
        }
        if self.confirm_passphrase != self.passphrase {
            errs.add("confirm_passphrase", "Passphrases must match");
        }
        errs.into_result()
    }
}

#[derive(Default)]
struct IdentityStore {
    names: Mutex<Vec<String>>,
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
            let mut names = store.names.lock().expect("store lock");
            if names.contains(&input.name) {
                return Err(AppError::validation(
                    ValidationErrors::new()
                        .with_error("name", "An identity with this name already exists"),
                ));
            }
            names.push(input.name.clone());
            Ok(format!("{}@{}:{}", input.name, input.host, input.port))
        })
    }
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

#[tokio::test]
async fn action_dispatcher_validation_errors_map_directly_into_form_state() {
    let app_ctx = Arc::new(AppContext::new().with_service(IdentityStore::default()));

    let mut form = FormState::new(CreateIdentityInput {
        port: 0,
        ..CreateIdentityInput::default()
    })
    .with_trigger(ValidationTrigger::OnSubmit)
    .with_fields(&["name", "host", "port", "passphrase", "confirm_passphrase"]);

    // 1. Dispatch invalid input directly through ActionDispatcher -> fails pre-execution Validate.
    let res1 =
        ActionDispatcher::dispatch::<CreateIdentityAction>(&app_ctx, form.values().clone()).await;
    assert!(form.apply_action_result(res1).is_none());
    assert_eq!(
        form.first_field_error("name"),
        Some("Identity name is required")
    );
    assert_eq!(form.first_field_error("host"), Some("Hostname is required"));
    assert_eq!(
        form.first_field_error("port"),
        Some("Port must be between 1 and 65535")
    );

    // 2. Populate valid fields and dispatch -> succeeds and clears errors.
    form.set_field("name", |v| &v.name, |v| &mut v.name, "prod".into());
    form.set_field("host", |v| &v.host, |v| &mut v.host, "prod.internal".into());
    form.set_field("port", |v| &v.port, |v| &mut v.port, 22);

    let valid_input = form.submit().expect("form must be valid").clone();
    let res2 = ActionDispatcher::dispatch::<CreateIdentityAction>(&app_ctx, valid_input).await;
    assert_eq!(
        form.apply_action_result(res2),
        Some("prod@prod.internal:22".to_string())
    );
    assert!(form.is_valid());
    form.commit_initial();
    assert!(!form.is_dirty());

    // 3. Re-submitting duplicate name triggers domain ValidationError inside Action::execute,
    //    which maps automatically to the `name` field in FormState!
    let res3 =
        ActionDispatcher::dispatch::<CreateIdentityAction>(&app_ctx, form.values().clone()).await;
    assert!(form.apply_action_result(res3).is_none());
    assert_eq!(
        form.first_field_error("name"),
        Some("An identity with this name already exists")
    );
}

#[test]
fn transitive_dependent_field_invalidation_handles_cycles_safely() {
    let mut form = FormState::new(CreateIdentityInput {
        name: "dev".into(),
        host: "dev.local".into(),
        port: 22,
        passphrase: "password1".into(),
        confirm_passphrase: "password1".into(),
    })
    .with_trigger(ValidationTrigger::OnChange)
    // Intentionally create a mutual dependency cycle to verify cycle-safe BFS invalidation.
    .with_dependency("passphrase", "confirm_passphrase")
    .with_dependency("confirm_passphrase", "passphrase");

    form.set_field(
        "passphrase",
        |v| &v.passphrase,
        |v| &mut v.passphrase,
        "short".into(),
    );
    assert_eq!(
        form.first_field_error("passphrase"),
        Some("Passphrase must be at least 6 characters")
    );
    assert_eq!(
        form.first_field_error("confirm_passphrase"),
        Some("Passphrases must match")
    );

    form.set_field(
        "passphrase",
        |v| &v.passphrase,
        |v| &mut v.passphrase,
        "longpass".into(),
    );
    assert!(form.field_errors("passphrase").is_empty());
    assert_eq!(
        form.first_field_error("confirm_passphrase"),
        Some("Passphrases must match")
    );

    form.set_field(
        "confirm_passphrase",
        |v| &v.confirm_passphrase,
        |v| &mut v.confirm_passphrase,
        "longpass".into(),
    );
    assert!(form.is_valid());
}

#[test]
fn field_state_projection_and_sync_roundtrip() {
    let mut form = FormState::new(CreateIdentityInput {
        name: "initial".into(),
        host: "host.local".into(),
        port: 22,
        ..CreateIdentityInput::default()
    })
    .with_trigger(ValidationTrigger::OnBlur)
    .with_fields(&["name", "host"]);

    let mut name_field: FieldState<String> = form.field_state("name", |v| &v.name);
    name_field.add_validator(non_empty("Name required"));
    assert_eq!(name_field.value(), "initial");
    assert!(!name_field.is_dirty());

    name_field.set_value("staging".into());
    name_field.blur();
    assert!(name_field.is_dirty());
    assert!(name_field.is_touched());

    form.sync_field("name", &name_field, |v| &v.name, |v| &mut v.name);
    assert_eq!(form.values().name, "staging");
    assert!(form.is_field_dirty("name"));
    assert!(form.is_field_touched("name"));
}

#[test]
fn dirty_form_state_drives_router_before_leave_guard_and_clears_on_reset() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Route {
        List,
        Edit,
    }

    impl Routable for Route {
        fn render(&self) -> UiNode {
            match self {
                Self::List => UiNode::text("List"),
                Self::Edit => UiNode::text("Edit"),
            }
        }
    }

    let form = Rc::new(RefCell::new(FormState::new(CreateIdentityInput {
        name: "prod".into(),
        host: "prod.local".into(),
        port: 22,
        ..CreateIdentityInput::default()
    })));

    let mut router = Router::new(Route::List);
    assert!(router.push(Route::Edit).is_navigated());

    let form_ref = form.clone();
    router.before_leave_for(Route::Edit, move |_| {
        if form_ref.borrow().is_dirty() {
            NavigationDecision::cancel_with("Form has unsaved changes")
        } else {
            NavigationDecision::Allow
        }
    });

    // Clean form permits leaving immediately.
    assert!(router.back().is_navigated());
    assert!(router.forward().is_navigated());

    // Mutate form -> dirty -> router guard cancels back().
    form.borrow_mut()
        .update_field("host", |v| v.host = "new.local".into());
    assert!(form.borrow().is_dirty());
    let blocked = router.back();
    assert!(blocked.is_cancelled());
    assert_eq!(blocked.cancel_reason(), Some("Form has unsaved changes"));
    assert_eq!(router.current(), &Route::Edit);

    // Resetting the form clears dirty -> router guard allows back().
    form.borrow_mut().reset();
    assert!(!form.borrow().is_dirty());
    assert!(router.back().is_navigated());
    assert_eq!(router.current(), &Route::List);
}
