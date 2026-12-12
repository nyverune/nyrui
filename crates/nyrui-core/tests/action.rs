//! Integration tests for `nyrui_core::action` (**RFC-0002 §4.2, §4.4 & §5.2**).

use nyrui_core::SharedStr;
use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, ErrorKind, Validate,
    ValidationErrors,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct IdentityStore {
    items: Mutex<Vec<String>>,
    execute_calls: AtomicUsize,
}

impl IdentityStore {
    fn new() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
            execute_calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.execute_calls.load(Ordering::SeqCst)
    }

    fn snapshot(&self) -> Vec<String> {
        self.items
            .lock()
            .expect("identity store lock not poisoned")
            .clone()
    }
}

struct CreateIdentityInput {
    name: String,
    email: String,
}

impl Validate for CreateIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errors.add("name", "must not be empty");
        }
        if self.name.contains(' ') {
            errors.add("name", "must not contain spaces");
        }
        if !self.email.contains('@') {
            errors.add("email", format!("invalid email address: {}", self.email));
        }
        errors.into_result()
    }
}

struct CreateIdentity;

impl Action for CreateIdentity {
    const ID: &'static str = "identity.create";
    type Input = CreateIdentityInput;
    type Output = String;

    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx
                .service::<IdentityStore>()
                .ok_or_else(|| AppError::external("IdentityStore not registered"))?;
            store.execute_calls.fetch_add(1, Ordering::SeqCst);

            // Verify borrowing `&AppContext` works seamlessly across `.await` points.
            tokio::task::yield_now().await;

            let mut guard = store
                .items
                .lock()
                .expect("identity store lock not poisoned");
            if guard.iter().any(|existing| existing == &input.name) {
                return Err(AppError::conflict(format!(
                    "identity `{}` already exists",
                    input.name
                )));
            }
            guard.push(input.name.clone());
            Ok(format!("{} <{}>", input.name, input.email))
        })
    }
}

struct ListIdentities;

impl Action for ListIdentities {
    const ID: &'static str = "identity.list";
    type Input = ();
    type Output = Vec<String>;

    fn execute<'a>(
        ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx.require_service::<IdentityStore>()?;
            Ok(store.snapshot())
        })
    }
}

#[test]
fn core_action_types_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<AppContext>();
    assert_send_sync::<ValidationErrors>();
    assert_send_sync::<AppError>();
    assert_send_sync::<ErrorKind>();
    assert_send_sync::<ActionDispatcher>();
    assert_send_sync::<CreateIdentity>();
}

#[tokio::test]
async fn dispatch_short_circuits_execute_when_validation_fails() {
    let store = Arc::new(IdentityStore::new());
    let ctx = AppContext::new().with_arc_service(Arc::clone(&store));

    let invalid = CreateIdentityInput {
        name: "   ".to_owned(),
        email: "not-an-email".to_owned(),
    };

    let err = ActionDispatcher::dispatch::<CreateIdentity>(&ctx, invalid)
        .await
        .expect_err("invalid input must fail validation");

    // Critical invariant: Action::execute MUST NOT have been invoked.
    assert_eq!(store.calls(), 0);
    assert!(store.snapshot().is_empty());
    assert_eq!(err.exit_code(), 65);

    let validation_errs = match err.kind() {
        ErrorKind::Validation(v) => v,
        other => panic!("expected ErrorKind::Validation, got {other:?}"),
    };

    let mut expected = BTreeMap::new();
    expected.insert(
        "email",
        vec![SharedStr::from(String::from(
            "invalid email address: not-an-email",
        ))],
    );
    expected.insert(
        "name",
        vec![
            SharedStr::from("must not be empty"),
            SharedStr::from("must not contain spaces"),
        ],
    );
    assert_eq!(validation_errs.field_errors, expected);
}

#[tokio::test]
async fn dispatch_executes_action_on_valid_input_and_propagates_domain_errors() {
    let store = Arc::new(IdentityStore::new());
    let ctx = AppContext::new().with_arc_service(Arc::clone(&store));

    assert_eq!(CreateIdentity::ID, "identity.create");
    assert_eq!(ListIdentities::ID, "identity.list");

    let output = ActionDispatcher::dispatch::<CreateIdentity>(
        &ctx,
        CreateIdentityInput {
            name: "work".to_owned(),
            email: "work@example.com".to_owned(),
        },
    )
    .await
    .expect("valid input should succeed");

    assert_eq!(output, "work <work@example.com>");
    assert_eq!(store.calls(), 1);

    // Duplicate triggers domain Conflict error from Action::execute.
    let conflict = ActionDispatcher::dispatch::<CreateIdentity>(
        &ctx,
        CreateIdentityInput {
            name: "work".to_owned(),
            email: "work@example.com".to_owned(),
        },
    )
    .await
    .expect_err("duplicate identity should conflict");

    assert_eq!(store.calls(), 2);
    assert_eq!(conflict.exit_code(), 3);
    assert!(matches!(conflict.kind(), ErrorKind::Conflict(_)));

    // Unit input action validates and reads shared store.
    let list = ActionDispatcher::dispatch::<ListIdentities>(&ctx, ())
        .await
        .expect("list identities should succeed");
    assert_eq!(list, vec!["work".to_owned()]);
}

#[tokio::test]
async fn dispatch_future_is_send_and_runs_concurrently_on_tokio_spawn() {
    let ctx = Arc::new(AppContext::new().with_service(IdentityStore::new()));

    let mut handles = Vec::new();
    for idx in 0..8 {
        let ctx_clone = Arc::clone(&ctx);
        handles.push(tokio::spawn(async move {
            ActionDispatcher::dispatch::<CreateIdentity>(
                &ctx_clone,
                CreateIdentityInput {
                    name: format!("id-{idx}"),
                    email: format!("id-{idx}@example.com"),
                },
            )
            .await
        }));
    }

    for handle in handles {
        let res = handle.await.expect("spawned task should not panic");
        assert!(res.is_ok());
    }

    let items = ActionDispatcher::dispatch::<ListIdentities>(&ctx, ())
        .await
        .expect("list should succeed");
    assert_eq!(items.len(), 8);
    assert_eq!(
        ctx.service::<IdentityStore>()
            .expect("IdentityStore present")
            .calls(),
        8
    );
}

#[test]
fn app_context_clone_shares_underlying_service_arcs() {
    let ctx1 = AppContext::new().with_service(IdentityStore::new());
    let ctx2 = ctx1.clone();

    let arc1 = ctx1.service_arc::<IdentityStore>().expect("arc1");
    let arc2 = ctx2.service_arc::<IdentityStore>().expect("arc2");
    assert!(Arc::ptr_eq(&arc1, &arc2));
}

#[test]
fn app_error_and_error_kind_exit_code_taxonomy() {
    use std::process::ExitCode;

    let variants: [(ErrorKind, u8); 6] = [
        (ErrorKind::Validation(ValidationErrors::new()), 65),
        (ErrorKind::NotFound("missing".to_owned()), 2),
        (ErrorKind::Conflict("exists".to_owned()), 3),
        (ErrorKind::PermissionDenied("denied".to_owned()), 77),
        (ErrorKind::External("io failure".into()), 1),
        (ErrorKind::Usage("bad flag".to_owned()), 64),
    ];

    for (kind, expected) in variants {
        assert_eq!(
            format!("{:?}", kind.to_exit_code()),
            format!("{:?}", ExitCode::from(expected))
        );
        let err = AppError::from(kind);
        assert_eq!(
            format!("{:?}", err.to_exit_code()),
            format!("{:?}", ExitCode::from(expected))
        );
        assert!(!err.to_string().is_empty());
    }
}

// -----------------------------------------------------------------------------
// TUI ComponentContext::dispatch integration tests (RFC-0002 §6.2)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn component_context_dispatch_executes_action_and_updates_ui_thread() {
    use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
    use nyrui_core::id::{Key, NodeKey};
    use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
    use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
    use nyrui_core::runtime::Runtime;
    use std::time::Duration;

    enum IdentityMsg {
        TriggerCreate(CreateIdentityInput),
        Created(Result<String, AppError>),
    }

    struct IdentityFormComponent {
        status: String,
    }

    impl Component for IdentityFormComponent {
        type Props = ();
        type Message = IdentityMsg;

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self {
                status: String::from("idle"),
            }
        }

        fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
            match msg {
                IdentityMsg::TriggerCreate(input) => {
                    self.status = String::from("submitting");
                    ctx.dispatch::<CreateIdentity>(input, IdentityMsg::Created);
                    ShouldRender::Yes
                }
                IdentityMsg::Created(Ok(created)) => {
                    self.status = format!("ok:{created}");
                    ShouldRender::Yes
                }
                IdentityMsg::Created(Err(err)) => {
                    self.status = format!("err:{:?}", err.exit_code());
                    ShouldRender::Yes
                }
            }
        }

        fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            UiNode::Text(TextNode::new(self.status.clone()))
        }
    }

    let app_ctx = Arc::new(AppContext::new().with_service(IdentityStore::new()));
    let mut runtime = Runtime::new().with_app_context(Arc::clone(&app_ctx));
    let root = runtime.mount_root(ComponentDescriptor::of::<IdentityFormComponent>(
        (),
        NodeKey::Explicit(Key::from("identity_form")),
    ));
    let renderer = RatatuiRenderer::new();

    // 1. Dispatch a valid action from Component::update via single-turbofish ctx.dispatch::<A>.
    runtime.send_message(
        root,
        IdentityMsg::TriggerCreate(CreateIdentityInput {
            name: String::from("work-laptop"),
            email: String::from("dev@example.com"),
        }),
    );
    runtime.flush();

    let buf_submitting = renderer
        .render_to_buffer(&mut runtime, root, 48, 1)
        .expect("render submitting");
    assert_eq!(buffer_to_string(&buf_submitting).trim_end(), "submitting");

    // Wait for background Tokio task to complete and deliver message to ui_receiver.
    for _ in 0..50 {
        if !runtime.ui_receiver.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!runtime.ui_receiver.is_empty());

    let rendered = runtime.flush();
    assert!(
        rendered >= 1,
        "ShouldRender::Yes from async update must trigger reconciliation"
    );

    let buf_done = renderer
        .render_to_buffer(&mut runtime, root, 48, 1)
        .expect("render done");
    assert_eq!(
        buffer_to_string(&buf_done).trim_end(),
        "ok:work-laptop <dev@example.com>"
    );
    assert_eq!(
        app_ctx
            .service::<IdentityStore>()
            .expect("IdentityStore")
            .calls(),
        1
    );

    // 2. Dispatch an invalid input: Validate short-circuits before execute and delivers exit 65.
    runtime.send_message(
        root,
        IdentityMsg::TriggerCreate(CreateIdentityInput {
            name: String::from("   "),
            email: String::from("bad-email"),
        }),
    );
    runtime.flush();

    for _ in 0..50 {
        if !runtime.ui_receiver.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    runtime.flush();

    let buf_err = renderer
        .render_to_buffer(&mut runtime, root, 48, 1)
        .expect("render validation error");
    assert_eq!(buffer_to_string(&buf_err).trim_end(), "err:65");
    assert_eq!(
        app_ctx
            .service::<IdentityStore>()
            .expect("IdentityStore")
            .calls(),
        1,
        "validation failure must not invoke Action::execute"
    );
}

#[tokio::test]
async fn component_context_dispatch_with_aborts_on_unmount() {
    use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
    use nyrui_core::id::{Key, NodeKey};
    use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
    use nyrui_core::runtime::{Runtime, unmount_subtree};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    struct SlowService {
        completed: AtomicBool,
    }

    struct SlowAction;

    impl Action for SlowAction {
        const ID: &'static str = "test.slow";
        type Input = ();
        type Output = u32;

        fn execute<'a>(
            ctx: &'a AppContext,
            _input: Self::Input,
        ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
            Box::pin(async move {
                let svc = ctx.require_service::<SlowService>()?;
                tokio::time::sleep(Duration::from_secs(5)).await;
                svc.completed.store(true, Ordering::SeqCst);
                Ok(99)
            })
        }
    }

    enum SlowMsg {
        Finished {
            req_id: u64,
            res: Result<u32, AppError>,
        },
    }

    struct SlowComponent {
        last: Option<(u64, u32)>,
    }

    impl Component for SlowComponent {
        type Props = ();
        type Message = SlowMsg;

        fn create(_props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
            let req_id = 7u64;
            ctx.dispatch_with::<SlowAction, _>((), move |res| SlowMsg::Finished { req_id, res });
            Self { last: None }
        }

        fn update(
            &mut self,
            msg: Self::Message,
            _ctx: &mut ComponentContext<Self>,
        ) -> ShouldRender {
            let SlowMsg::Finished { req_id, res } = msg;
            if let Ok(val) = res {
                self.last = Some((req_id, val));
            }
            ShouldRender::Yes
        }

        fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            UiNode::Text(TextNode::new(format!("{:?}", self.last)))
        }
    }

    let app_ctx = Arc::new(AppContext::new().with_service(SlowService {
        completed: AtomicBool::new(false),
    }));
    let mut runtime = Runtime::new().with_app_context(Arc::clone(&app_ctx));
    let root = runtime.mount_root(ComponentDescriptor::of::<SlowComponent>(
        (),
        NodeKey::Explicit(Key::from("slow")),
    ));

    assert_eq!(runtime.task_tracker.task_count(root), 1);

    // Unmounting must immediately abort the dispatched action task.
    unmount_subtree(&mut runtime.arena, root, &runtime.dirty_cell);
    assert_eq!(runtime.task_tracker.task_count(root), 0);

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(
        !app_ctx
            .service::<SlowService>()
            .expect("SlowService")
            .completed
            .load(Ordering::SeqCst)
    );
    assert!(runtime.ui_receiver.is_empty());
}
