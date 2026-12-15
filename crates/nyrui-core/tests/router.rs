//! Integration tests for `nyrui_core::router`: typed `Routable` navigation, history stack
//! (`push`, `replace`, `back`, `forward`), `BeforeLeave` dirty-form cancellation guards,
//! `keep_alive` subtree state retention & suspension, focus restoration, and reactive route
//! signals (**RFC-0001 §11.4**).

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind, UiEvent,
};
use nyrui_core::focus::FocusError;
use nyrui_core::id::NodeId;
use nyrui_core::layout::{Column, Constraint};
use nyrui_core::node::UiNode;
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
use nyrui_core::router::{
    BeforeLeave, NavigationContext, NavigationDecision, NavigationKind, NavigationOutcome,
    Routable, Router,
};
use nyrui_core::runtime::{NodeFlags, Runtime};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Shared Test Fixtures
// -----------------------------------------------------------------------------

type TraceLog = Rc<RefCell<Vec<String>>>;

fn new_trace() -> TraceLog {
    Rc::new(RefCell::new(Vec::new()))
}

fn left_click(col: u16, row: u16) -> UiEvent {
    UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

#[derive(Clone)]
struct StatefulRouteViewProps {
    name: &'static str,
    banner: Signal<String>,
    trace: TraceLog,
    render_count: Rc<Cell<usize>>,
    focus_target: Rc<RefCell<Option<NodeId>>>,
}

impl Props for StatefulRouteViewProps {}

struct StatefulRouteView {
    name: &'static str,
    local_counter: usize,
    trace: TraceLog,
    render_count: Rc<Cell<usize>>,
}

impl Component for StatefulRouteView {
    type Props = StatefulRouteViewProps;
    type Message = usize;

    fn create(props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
        *props.focus_target.borrow_mut() = Some(ctx.node_id());
        Self {
            name: props.name,
            local_counter: 0,
            trace: props.trace.clone(),
            render_count: props.render_count.clone(),
        }
    }

    fn on_mount(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("mount:{}", self.name));
    }

    fn on_unmount(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace
            .borrow_mut()
            .push(format!("unmount:{}", self.name));
    }

    fn on_focus(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("focus:{}", self.name));
    }

    fn on_blur(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("blur:{}", self.name));
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        _ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase == EventPhase::Target {
            match event {
                UiEvent::Mouse(m) if matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) => {
                    self.trace.borrow_mut().push(format!("click:{}", self.name));
                    return EventPropagation::Stop;
                }
                UiEvent::Key(k) if k.code == KeyCode::Char('x') => {
                    self.trace.borrow_mut().push(format!("key:{}", self.name));
                    return EventPropagation::Stop;
                }
                _ => {}
            }
        }
        EventPropagation::Continue
    }

    fn update(&mut self, delta: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        self.local_counter += delta;
        ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        self.render_count.set(self.render_count.get() + 1);
        let banner = props.banner.get(ctx);
        Column::new()
            .child_with(
                Constraint::Length(1),
                UiNode::text(format!("{}:{}", self.name, self.local_counter)),
            )
            .child_with(Constraint::Length(1), UiNode::text(banner))
            .into_node()
    }
}

/// Concrete `BeforeLeave` guard struct modelling a dirty form check (**RFC-0001 §11.4**).
struct DirtyFormGuard {
    is_dirty: Rc<Cell<bool>>,
    invocations: Rc<RefCell<Vec<(NavigationKind, &'static str)>>>,
}

impl BeforeLeave<AppRoute> for DirtyFormGuard {
    fn before_leave(&self, ctx: &NavigationContext<'_, AppRoute>) -> NavigationDecision {
        self.invocations
            .borrow_mut()
            .push((ctx.kind, ctx.to.view_name().unwrap_or("unknown")));
        if self.is_dirty.get() {
            NavigationDecision::cancel_with("Discard unsaved edits?")
        } else {
            NavigationDecision::Allow
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    IdentityList,
    IdentityDetail { id: u64 },
    Settings,
}

thread_local! {
    static SHARED_BANNER: RefCell<Option<Signal<String>>> = const { RefCell::new(None) };
    static SHARED_TRACE: RefCell<TraceLog> = RefCell::new(new_trace());
    static LIST_RENDERS: RefCell<Rc<Cell<usize>>> = RefCell::new(Rc::new(Cell::new(0)));
    static LIST_NODE: RefCell<Rc<RefCell<Option<NodeId>>>> = RefCell::new(Rc::new(RefCell::new(None)));
    static SETTINGS_RENDERS: RefCell<Rc<Cell<usize>>> = RefCell::new(Rc::new(Cell::new(0)));
    static SETTINGS_NODE: RefCell<Rc<RefCell<Option<NodeId>>>> = RefCell::new(Rc::new(RefCell::new(None)));
}

impl Routable for AppRoute {
    fn render(&self) -> UiNode {
        let banner = SHARED_BANNER.with(|b| b.borrow().expect("test banner signal initialized"));
        let trace = SHARED_TRACE.with(|t| t.borrow().clone());

        match self {
            Self::IdentityList => {
                let render_count = LIST_RENDERS.with(|r| r.borrow().clone());
                let focus_target = LIST_NODE.with(|n| n.borrow().clone());
                UiNode::component_of::<StatefulRouteView>(StatefulRouteViewProps {
                    name: "identities",
                    banner,
                    trace,
                    render_count,
                    focus_target,
                })
                .focusable(true)
            }
            Self::IdentityDetail { id } => UiNode::text(format!("Detail #{id}")).focusable(true),
            Self::Settings => {
                let render_count = SETTINGS_RENDERS.with(|r| r.borrow().clone());
                let focus_target = SETTINGS_NODE.with(|n| n.borrow().clone());
                UiNode::component_of::<StatefulRouteView>(StatefulRouteViewProps {
                    name: "settings",
                    banner,
                    trace,
                    render_count,
                    focus_target,
                })
                .focusable(true)
            }
        }
    }

    fn keep_alive(&self) -> bool {
        matches!(self, Self::IdentityList)
    }

    fn view_name(&self) -> Option<&'static str> {
        Some(match self {
            Self::IdentityList => "identities",
            Self::IdentityDetail { .. } => "identity_detail",
            Self::Settings => "settings",
        })
    }
}

fn init_test_env(runtime: &Runtime) -> (Signal<String>, TraceLog, Rc<Cell<usize>>) {
    let banner = runtime.reactive_graph.create_signal("v1".to_string());
    let trace = new_trace();
    let list_renders = Rc::new(Cell::new(0));
    let settings_renders = Rc::new(Cell::new(0));

    SHARED_BANNER.with(|b| *b.borrow_mut() = Some(banner));
    SHARED_TRACE.with(|t| *t.borrow_mut() = trace.clone());
    LIST_RENDERS.with(|r| *r.borrow_mut() = list_renders.clone());
    LIST_NODE.with(|n| *n.borrow_mut() = Rc::new(RefCell::new(None)));
    SETTINGS_RENDERS.with(|r| *r.borrow_mut() = settings_renders);
    SETTINGS_NODE.with(|n| *n.borrow_mut() = Rc::new(RefCell::new(None)));

    (banner, trace, list_renders)
}

// -----------------------------------------------------------------------------
// 1. `keep_alive` Suspension (Rendering, Events, Focus) & State Retention
// -----------------------------------------------------------------------------

#[test]
fn keep_alive_suspends_rendering_and_events_then_resumes_with_state_and_focus() {
    let mut runtime = Runtime::new();
    let (banner, trace, list_renders) = init_test_env(&runtime);

    let mut router = Router::new(AppRoute::IdentityList);
    let list_root = router.mount(&mut runtime);

    // Focus the IdentityList view and increment its local state counter to 7.
    runtime.focus_node(list_root).expect("focus IdentityList");
    runtime.send_message(list_root, 7usize);
    runtime.flush();

    let renderer = RatatuiRenderer::new();
    let buf_list = renderer
        .render_to_buffer(&mut runtime, list_root, 16, 2)
        .expect("render IdentityList");
    assert_eq!(
        buffer_to_string(&buf_list),
        "identities:7    \nv1              "
    );

    let renders_before_leave = list_renders.get();

    // Navigate to Settings (non-keep_alive). IdentityList is kept alive & suspended!
    let nav_out = router.navigate_push(&mut runtime, AppRoute::Settings);
    assert_eq!(
        nav_out,
        NavigationOutcome::Navigated {
            resumed_from_keep_alive: false,
        }
    );
    let settings_root = router.active_root().expect("settings root");

    // 1. IdentityList stays mounted in the arena with NodeFlags::SUSPENDED.
    assert!(runtime.arena.contains(list_root));
    assert!(router.is_kept_alive(&AppRoute::IdentityList));
    assert!(
        runtime
            .arena
            .get(list_root)
            .expect("list_root")
            .flags
            .contains(NodeFlags::SUSPENDED)
    );
    // Its focus was blurred on departure.
    assert!(
        !runtime
            .arena
            .get(list_root)
            .expect("list_root")
            .is_focused()
    );
    assert!(trace.borrow().contains(&"blur:identities".to_string()));

    // 2. Suspended route cannot receive focus, hit-test, or dispatched events.
    assert_eq!(
        runtime.focus_node(list_root),
        Err(FocusError::Suspended(list_root))
    );
    assert_eq!(runtime.hit_test(list_root, 1, 0), None);
    let key_x = UiEvent::key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    let suspended_dispatch = runtime.dispatch_event(list_root, Some(list_root), &[], &key_x);
    assert_eq!(suspended_dispatch.target, None);
    assert!(!trace.borrow().contains(&"key:identities".to_string()));

    // 3. Signal mutations while suspended do NOT re-render the suspended subtree!
    banner.set(&runtime, "v2-updated".to_string());
    runtime.flush();
    assert_eq!(list_renders.get(), renders_before_leave);

    // Settings (the active route) DOES render with the updated banner.
    let buf_settings = renderer
        .render_to_buffer(&mut runtime, settings_root, 16, 2)
        .expect("render Settings");
    assert_eq!(
        buffer_to_string(&buf_settings),
        "settings:0      \nv2-updated      "
    );

    // 4. Navigate back to IdentityList -> Settings unmounts; IdentityList resumes!
    trace.borrow_mut().clear();
    let back_out = router.navigate_back(&mut runtime);
    assert_eq!(
        back_out,
        NavigationOutcome::Navigated {
            resumed_from_keep_alive: true,
        }
    );
    assert!(!runtime.arena.contains(settings_root));
    assert!(trace.borrow().contains(&"unmount:settings".to_string()));
    assert_eq!(router.active_root(), Some(list_root));

    // Focus was automatically restored (`on_focus`) to exact `list_root` NodeId!
    assert_eq!(runtime.active_focus(), Some(list_root));
    assert!(
        runtime
            .arena
            .get(list_root)
            .expect("list_root")
            .is_focused()
    );
    assert!(trace.borrow().contains(&"focus:identities".to_string()));

    // Flush catches up the signal mutation ("v2-updated") while preserving local_counter == 7!
    assert!(runtime.flush() >= 1);
    assert_eq!(list_renders.get(), renders_before_leave + 1);

    let buf_resumed = renderer
        .render_to_buffer(&mut runtime, list_root, 16, 2)
        .expect("render resumed IdentityList");
    assert_eq!(
        buffer_to_string(&buf_resumed),
        "identities:7    \nv2-updated      "
    );

    // Events dispatch normally again on the resumed route.
    let resumed_dispatch = runtime.handle_event(list_root, &key_x);
    assert!(resumed_dispatch.is_stopped());
    assert!(trace.borrow().contains(&"key:identities".to_string()));
    let _ = left_click(0, 0);
}

// -----------------------------------------------------------------------------
// 2. Dirty-Form `BeforeLeave` Guard Struct & Cancellation
// -----------------------------------------------------------------------------

#[test]
fn dirty_form_before_leave_guard_cancels_all_navigation_without_mutating_tree() {
    let mut runtime = Runtime::new();
    let (_banner, _trace, _list_renders) = init_test_env(&runtime);

    let mut router = Router::new(AppRoute::IdentityList);
    router.mount(&mut runtime);
    assert!(
        router
            .navigate_push(&mut runtime, AppRoute::Settings)
            .is_navigated()
    );
    let settings_root = router.active_root().expect("settings root");
    runtime.focus_node(settings_root).expect("focus settings");

    let is_dirty = Rc::new(Cell::new(true));
    let invocations = Rc::new(RefCell::new(Vec::new()));
    let guard_id = router.add_before_leave_for(
        AppRoute::Settings,
        DirtyFormGuard {
            is_dirty: is_dirty.clone(),
            invocations: invocations.clone(),
        },
    );

    // Every navigation operation away from Settings is blocked while dirty.
    let r_push = router.navigate_push(&mut runtime, AppRoute::IdentityDetail { id: 42 });
    assert_eq!(
        r_push,
        NavigationOutcome::Cancelled {
            guard_id,
            reason: Some("Discard unsaved edits?".into()),
        }
    );
    let r_replace = router.navigate_replace(&mut runtime, AppRoute::IdentityDetail { id: 99 });
    assert!(r_replace.is_cancelled());
    let r_back = router.navigate_back(&mut runtime);
    assert!(r_back.is_cancelled());

    // Settings remains mounted, active, and focused; history untouched.
    assert_eq!(router.current(), &AppRoute::Settings);
    assert_eq!(router.active_root(), Some(settings_root));
    assert_eq!(runtime.active_focus(), Some(settings_root));
    assert!(runtime.arena.contains(settings_root));
    assert_eq!(
        *invocations.borrow(),
        vec![
            (NavigationKind::Push, "identity_detail"),
            (NavigationKind::Replace, "identity_detail"),
            (NavigationKind::Back, "identities"),
        ]
    );

    // Mark form clean -> back() succeeds and restores IdentityList.
    is_dirty.set(false);
    let ok_back = router.navigate_back(&mut runtime);
    assert_eq!(
        ok_back,
        NavigationOutcome::Navigated {
            resumed_from_keep_alive: true,
        }
    );
    assert_eq!(router.current(), &AppRoute::IdentityList);
    assert!(!runtime.arena.contains(settings_root));
}

// -----------------------------------------------------------------------------
// 3. Reactive Route Signal & `keep_alive` Eviction / Teardown
// -----------------------------------------------------------------------------

#[test]
fn bound_route_signal_tracks_navigation_and_skips_cancelled_transitions() {
    let mut runtime = Runtime::new();
    let (_banner, _trace, _list_renders) = init_test_env(&runtime);

    let mut router = Router::new(AppRoute::IdentityList);
    let route_sig = router.bind_signal(&runtime);
    assert_eq!(router.signal(), Some(route_sig));
    assert_eq!(route_sig.get_untracked(&runtime), AppRoute::IdentityList);

    router.mount(&mut runtime);

    assert!(
        router
            .navigate_push(&mut runtime, AppRoute::IdentityDetail { id: 7 })
            .is_navigated()
    );
    assert_eq!(
        route_sig.get_untracked(&runtime),
        AppRoute::IdentityDetail { id: 7 }
    );

    // Block leaving IdentityDetail { id: 7 }
    let block_id = router.before_leave(|_| NavigationDecision::Cancel);
    assert!(
        router
            .navigate_push(&mut runtime, AppRoute::Settings)
            .is_cancelled()
    );
    assert_eq!(
        route_sig.get_untracked(&runtime),
        AppRoute::IdentityDetail { id: 7 }
    );

    router.remove_before_leave(block_id);
    assert!(router.navigate_back(&mut runtime).is_navigated());
    assert_eq!(route_sig.get_untracked(&runtime), AppRoute::IdentityList);
    assert!(router.navigate_forward(&mut runtime).is_navigated());
    assert_eq!(
        route_sig.get_untracked(&runtime),
        AppRoute::IdentityDetail { id: 7 }
    );
}

#[test]
fn evict_clear_and_unmount_reclaim_all_keep_alive_and_active_arena_slots() {
    let mut runtime = Runtime::new();
    let (_banner, trace, _list_renders) = init_test_env(&runtime);

    let mut router = Router::new(AppRoute::IdentityList);
    let list_root = router.mount(&mut runtime);

    // Push Settings -> IdentityList is cached in keep_alive.
    router.navigate_push(&mut runtime, AppRoute::Settings);
    assert_eq!(router.keep_alive_len(), 1);
    assert!(runtime.arena.contains(list_root));

    // Explicitly evicting IdentityList unmounts its retained subtree.
    assert!(router.evict_keep_alive(&mut runtime, &AppRoute::IdentityList));
    assert_eq!(router.keep_alive_len(), 0);
    assert!(!runtime.arena.contains(list_root));
    assert!(trace.borrow().contains(&"unmount:identities".to_string()));
    assert!(!router.evict_keep_alive(&mut runtime, &AppRoute::IdentityList));

    // Navigating back mounts IdentityList freshly, then pushing Settings caches it again.
    let fresh_list_root = {
        let out = router.navigate_back(&mut runtime);
        assert_eq!(
            out,
            NavigationOutcome::Navigated {
                resumed_from_keep_alive: false,
            }
        );
        router.active_root().expect("fresh list root")
    };
    assert_ne!(fresh_list_root, list_root);
    router.navigate_push(&mut runtime, AppRoute::Settings);
    assert_eq!(router.keep_alive_len(), 1);

    // Unmounting the router cleans up BOTH the active route and all keep_alive routes.
    router.unmount(&mut runtime);
    assert_eq!(router.active_root(), None);
    assert_eq!(router.keep_alive_len(), 0);
    assert!(runtime.arena.is_empty());
}
