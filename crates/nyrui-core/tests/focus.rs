//! Integration tests for `nyrui_core::focus` (`FocusManager`, `FocusContext`, Tab traversal,
//! `tab_index` priority, `on_focus`/`on_blur` lifecycle hooks, focus trapping, and unmount recovery).

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::focus::{
    FocusDirection, FocusError, FocusManager, collect_focusables, is_node_focusable,
};
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{Column, Row};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::runtime::{NodeFlags, Runtime, mount_node, unmount_subtree};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Test Fixtures & Lifecycle Tracer
// -----------------------------------------------------------------------------

type TraceLog = Rc<RefCell<Vec<String>>>;

fn new_trace() -> TraceLog {
    Rc::new(RefCell::new(Vec::new()))
}

#[derive(Clone)]
struct FocusItemProps {
    name: &'static str,
    trace: TraceLog,
    invalidate_on_focus: bool,
    invalidate_on_blur: bool,
    children: Vec<FocusChildSpec>,
}

#[derive(Clone)]
struct FocusChildSpec {
    name: &'static str,
    focusable: bool,
    disabled: bool,
    focus_group: bool,
    tab_index: i16,
    children: Vec<FocusChildSpec>,
}

impl FocusChildSpec {
    fn leaf(name: &'static str) -> Self {
        Self {
            name,
            focusable: true,
            disabled: false,
            focus_group: false,
            tab_index: 0,
            children: Vec::new(),
        }
    }

    fn non_focusable(name: &'static str) -> Self {
        Self {
            name,
            focusable: false,
            disabled: false,
            focus_group: false,
            tab_index: 0,
            children: Vec::new(),
        }
    }

    fn with_tab_index(mut self, tab_index: i16) -> Self {
        self.tab_index = tab_index;
        self
    }

    fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn with_focus_group(mut self, focus_group: bool) -> Self {
        self.focus_group = focus_group;
        self
    }

    fn with_children(mut self, children: Vec<FocusChildSpec>) -> Self {
        self.children = children;
        self
    }
}

impl Props for FocusItemProps {}

struct FocusItem {
    name: &'static str,
    trace: TraceLog,
    invalidate_on_focus: bool,
    invalidate_on_blur: bool,
    focused_seen_in_render: Rc<Cell<bool>>,
    render_count: Rc<Cell<usize>>,
}

impl Component for FocusItem {
    type Props = FocusItemProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            name: props.name,
            trace: props.trace.clone(),
            invalidate_on_focus: props.invalidate_on_focus,
            invalidate_on_blur: props.invalidate_on_blur,
            focused_seen_in_render: Rc::new(Cell::new(false)),
            render_count: Rc::new(Cell::new(0)),
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.name = new_props.name;
        self.invalidate_on_focus = new_props.invalidate_on_focus;
        self.invalidate_on_blur = new_props.invalidate_on_blur;
        ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        self.render_count.set(self.render_count.get() + 1);
        self.focused_seen_in_render.set(ctx.is_focused());

        if props.children.is_empty() {
            UiNode::empty()
        } else {
            let nodes = props
                .children
                .iter()
                .map(|spec| build_spec_node(spec, &self.trace))
                .collect::<Vec<_>>();
            UiNode::fragment(nodes)
        }
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("focus:{}", self.name));
        if self.invalidate_on_focus {
            ctx.invalidate();
        }
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("blur:{}", self.name));
        if self.invalidate_on_blur {
            ctx.invalidate();
        }
    }

    fn on_unmount(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace
            .borrow_mut()
            .push(format!("unmount:{}", self.name));
    }
}

fn build_spec_node(spec: &FocusChildSpec, trace: &TraceLog) -> UiNode {
    UiNode::component_of::<FocusItem>(FocusItemProps {
        name: spec.name,
        trace: trace.clone(),
        invalidate_on_focus: false,
        invalidate_on_blur: false,
        children: spec.children.clone(),
    })
    .with_key(spec.name)
    .focusable(spec.focusable)
    .disabled(spec.disabled)
    .focus_group(spec.focus_group)
    .tab_index(spec.tab_index)
}

#[derive(Clone)]
struct ReactiveTreeProps {
    specs: Signal<Vec<FocusChildSpec>>,
    trace: TraceLog,
}

impl Props for ReactiveTreeProps {}

struct ReactiveTree;

impl Component for ReactiveTree {
    type Props = ReactiveTreeProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let specs = props.specs.get(ctx);
        UiNode::fragment(
            specs
                .iter()
                .map(|spec| build_spec_node(spec, &props.trace))
                .collect::<Vec<_>>(),
        )
    }
}

fn find_node_by_name(runtime: &Runtime, name: &'static str) -> Option<NodeId> {
    let expected = NodeKey::explicit(name);
    runtime
        .arena
        .iter()
        .find_map(|(id, node)| (node.key == expected).then_some(id))
}

fn require_node(runtime: &Runtime, name: &'static str) -> NodeId {
    find_node_by_name(runtime, name).expect("named node must be mounted in arena")
}

// -----------------------------------------------------------------------------
// 1. Pre-Order Tab / Shift+Tab Traversal & Wrapping
// -----------------------------------------------------------------------------

#[test]
fn tab_and_shift_tab_preorder_cycle_and_wrapping() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    // Tree structure (all tab_index == 0):
    // Root (Column, non-focusable)
    //  ├── NonFocusableLabel (Text, not focusable)
    //  ├── GroupA (Row, non-focusable)
    //  │    ├── A1 (focusable)
    //  │    └── A2 (focusable)
    //  ├── PanelB (focusable parent)
    //  │    ├── B1 (focusable child)
    //  │    └── B2 (focusable child)
    //  └── C1 (focusable)
    let root = runtime.mount_root(
        Column::new()
            .child(UiNode::text("Header"))
            .child(
                Row::new()
                    .child(build_spec_node(&FocusChildSpec::leaf("A1"), &trace))
                    .child(build_spec_node(&FocusChildSpec::leaf("A2"), &trace))
                    .into_node(),
            )
            .child(build_spec_node(
                &FocusChildSpec::leaf("PanelB")
                    .with_children(vec![FocusChildSpec::leaf("B1"), FocusChildSpec::leaf("B2")]),
                &trace,
            ))
            .child(build_spec_node(&FocusChildSpec::leaf("C1"), &trace))
            .into_descriptor(),
    );

    let a1 = require_node(&runtime, "A1");
    let a2 = require_node(&runtime, "A2");
    let panel_b = require_node(&runtime, "PanelB");
    let b1 = require_node(&runtime, "B1");
    let b2 = require_node(&runtime, "B2");
    let c1 = require_node(&runtime, "C1");

    let expected_order = vec![a1, a2, panel_b, b1, b2, c1];
    assert_eq!(collect_focusables(&runtime.arena, root), expected_order);

    // Forward Tab from None -> visits all in pre-order, then wraps back to A1
    for &expected in &expected_order {
        let t = runtime.focus_next();
        assert_eq!(t.current, Some(expected));
        assert_eq!(runtime.active_focus(), Some(expected));
        assert!(runtime.arena.get(expected).expect("mounted").is_focused());
    }
    let wrap_forward = runtime.focus_next();
    assert_eq!(wrap_forward.previous, Some(c1));
    assert_eq!(wrap_forward.current, Some(a1));

    // Shift+Tab from A1 wraps backward to C1, then traverses reverse pre-order
    let wrap_back = runtime.focus_prev();
    assert_eq!(wrap_back.previous, Some(a1));
    assert_eq!(wrap_back.current, Some(c1));

    for &expected in expected_order.iter().rev().skip(1) {
        let t = runtime.focus_prev();
        assert_eq!(t.current, Some(expected));
    }

    // Blurring and pressing Shift+Tab from None focuses the LAST node in order (C1)
    runtime.blur_focus();
    assert_eq!(runtime.active_focus(), None);
    let from_none_back = runtime.focus_prev();
    assert_eq!(from_none_back.previous, None);
    assert_eq!(from_none_back.current, Some(c1));
}

// -----------------------------------------------------------------------------
// 2. tab_index Priority Ordering & Pre-Order Tie-Breaking
// -----------------------------------------------------------------------------

#[test]
fn tab_index_priority_and_preorder_tie_breaking() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        Column::new()
            .child(build_spec_node(
                &FocusChildSpec::leaf("zero_first").with_tab_index(0),
                &trace,
            ))
            .child(build_spec_node(
                &FocusChildSpec::leaf("pos2_first").with_tab_index(2),
                &trace,
            ))
            .child(build_spec_node(
                &FocusChildSpec::leaf("neg1_first").with_tab_index(-1),
                &trace,
            ))
            .child(
                Row::new()
                    .child(build_spec_node(
                        &FocusChildSpec::leaf("pos1").with_tab_index(1),
                        &trace,
                    ))
                    .child(build_spec_node(
                        &FocusChildSpec::leaf("neg10").with_tab_index(-10),
                        &trace,
                    ))
                    .child(build_spec_node(
                        &FocusChildSpec::leaf("zero_second").with_tab_index(0),
                        &trace,
                    ))
                    .into_node(),
            )
            .child(build_spec_node(
                &FocusChildSpec::leaf("pos2_second").with_tab_index(2),
                &trace,
            ))
            .child(build_spec_node(
                &FocusChildSpec::leaf("neg1_second").with_tab_index(-1),
                &trace,
            ))
            .into_descriptor(),
    );

    let expected_names = [
        "neg10",
        "neg1_first",
        "neg1_second",
        "zero_first",
        "zero_second",
        "pos1",
        "pos2_first",
        "pos2_second",
    ];
    let expected_ids: Vec<NodeId> = expected_names
        .iter()
        .map(|&name| require_node(&runtime, name))
        .collect();

    assert_eq!(collect_focusables(&runtime.arena, root), expected_ids);

    // Full forward Tab cycle
    for &id in &expected_ids {
        assert_eq!(runtime.focus_next().current, Some(id));
    }
    // Wraps to first (-10)
    assert_eq!(runtime.focus_next().current, Some(expected_ids[0]));

    // Full backward Shift+Tab cycle
    for &id in expected_ids.iter().rev() {
        assert_eq!(runtime.focus_prev().current, Some(id));
    }
}

// -----------------------------------------------------------------------------
// 3. Disabled Nodes & Disabled Subtrees Skipped
// -----------------------------------------------------------------------------

#[test]
fn disabled_nodes_and_subtrees_are_skipped_and_rejected() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("enabled_1"), &trace))
            .child(build_spec_node(
                &FocusChildSpec::leaf("disabled_leaf").with_disabled(true),
                &trace,
            ))
            .child(build_spec_node(
                &FocusChildSpec::non_focusable("disabled_section")
                    .with_disabled(true)
                    .with_children(vec![
                        FocusChildSpec::leaf("inside_disabled_a"),
                        FocusChildSpec::leaf("inside_disabled_b"),
                    ]),
                &trace,
            ))
            .child(build_spec_node(
                &FocusChildSpec::non_focusable("decorative"),
                &trace,
            ))
            .child(build_spec_node(&FocusChildSpec::leaf("enabled_2"), &trace))
            .into_descriptor(),
    );

    let e1 = require_node(&runtime, "enabled_1");
    let d_leaf = require_node(&runtime, "disabled_leaf");
    let d_child = require_node(&runtime, "inside_disabled_a");
    let deco = require_node(&runtime, "decorative");
    let e2 = require_node(&runtime, "enabled_2");

    assert_eq!(collect_focusables(&runtime.arena, root), vec![e1, e2]);
    assert!(is_node_focusable(&runtime.arena, e1));
    assert!(!is_node_focusable(&runtime.arena, d_leaf));
    assert!(!is_node_focusable(&runtime.arena, d_child));
    assert!(!is_node_focusable(&runtime.arena, deco));

    // Direct focus attempts fail with structured errors
    assert_eq!(
        runtime.focus_node(d_leaf),
        Err(FocusError::Disabled(d_leaf))
    );
    assert_eq!(
        runtime.focus_node(d_child),
        Err(FocusError::Disabled(d_child))
    );
    assert_eq!(
        runtime.focus_node(deco),
        Err(FocusError::NotFocusable(deco))
    );

    // Tab cycles only enabled_1 <-> enabled_2
    assert_eq!(runtime.focus_next().current, Some(e1));
    assert_eq!(runtime.focus_next().current, Some(e2));
    assert_eq!(runtime.focus_next().current, Some(e1));

    // Re-enabling disabled_leaf brings it back into traversal immediately
    runtime.arena.set_disabled(d_leaf, false);
    assert_eq!(runtime.focus_next().current, Some(d_leaf));
    assert_eq!(runtime.focus_next().current, Some(e2));
}

// -----------------------------------------------------------------------------
// 4. on_focus / on_blur Lifecycle Hooks, Flags, and Invalidation
// -----------------------------------------------------------------------------

#[test]
fn on_focus_and_on_blur_hooks_fire_in_order_and_propagate_invalidation() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let make_item = |name: &'static str, inv_f: bool, inv_b: bool| {
        UiNode::component_of::<FocusItem>(FocusItemProps {
            name,
            trace: trace.clone(),
            invalidate_on_focus: inv_f,
            invalidate_on_blur: inv_b,
            children: Vec::new(),
        })
        .with_key(name)
        .focusable(true)
    };

    let _root = runtime.mount_root(
        Row::new()
            .child(make_item("alpha", true, true))
            .child(make_item("beta", true, false))
            .into_descriptor(),
    );

    let alpha = require_node(&runtime, "alpha");
    let beta = require_node(&runtime, "beta");

    // Clear initial mount dirty flags so we can observe hook-driven invalidation cleanly
    runtime.flush();
    assert!(!runtime.is_dirty());

    // Focus alpha -> fires focus:alpha, marks alpha FOCUSED and DIRTY
    let t1 = runtime.focus_node(alpha).expect("focus alpha");
    assert!(t1.changed());
    assert_eq!(t1.previous, None);
    assert_eq!(t1.current, Some(alpha));
    assert_eq!(*trace.borrow(), vec!["focus:alpha"]);
    assert!(runtime.arena.get(alpha).expect("alpha").is_focused());
    assert!(runtime.is_dirty());

    // Flush renders alpha and verifies ctx.is_focused() == true during render
    let rendered = runtime.flush();
    assert_eq!(rendered, 1);
    let alpha_saw_focused = runtime
        .arena
        .get(alpha)
        .and_then(|n| n.instance.as_ref())
        .and_then(|i| i.as_any().downcast_ref::<FocusItem>())
        .expect("FocusItem")
        .focused_seen_in_render
        .get();
    assert!(alpha_saw_focused);

    // Re-focusing already-focused alpha is a no-op (no duplicate hooks)
    let noop = runtime.focus_node(alpha).expect("re-focus alpha");
    assert!(!noop.changed());
    assert_eq!(*trace.borrow(), vec!["focus:alpha"]);

    // Transition alpha -> beta via Tab: blur:alpha fires BEFORE focus:beta
    let t2 = runtime.focus_next();
    assert!(t2.changed());
    assert_eq!(t2.previous, Some(alpha));
    assert_eq!(t2.current, Some(beta));
    assert_eq!(
        *trace.borrow(),
        vec!["focus:alpha", "blur:alpha", "focus:beta"]
    );
    assert!(!runtime.arena.get(alpha).expect("alpha").is_focused());
    assert!(runtime.arena.get(beta).expect("beta").is_focused());

    // Both alpha (invalidate_on_blur) and beta (invalidate_on_focus) are scheduled
    let rendered_both = runtime.flush();
    assert_eq!(rendered_both, 2);

    // Explicit blur clears focus and invokes blur:beta
    let t3 = runtime.blur_focus();
    assert!(t3.changed());
    assert_eq!(t3.previous, Some(beta));
    assert_eq!(t3.current, None);
    assert!(!runtime.arena.get(beta).expect("beta").is_focused());
    assert_eq!(
        *trace.borrow(),
        vec!["focus:alpha", "blur:alpha", "focus:beta", "blur:beta"]
    );

    // Blurring again when unfocused is a no-op
    let t4 = runtime.blur_focus();
    assert!(!t4.changed());
    assert_eq!(trace.borrow().len(), 4);
}

// -----------------------------------------------------------------------------
// 5. Empty & Single Focusable Edge Cases + Stale NodeId Rejection
// -----------------------------------------------------------------------------

#[test]
fn empty_single_focusable_and_stale_node_id_handling() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    // Tree with zero focusable nodes
    let _empty_root = runtime.mount_root(
        Column::new()
            .child(UiNode::text("Static A"))
            .child(UiNode::text("Static B"))
            .into_descriptor(),
    );
    assert_eq!(runtime.focus_next().current, None);
    assert_eq!(runtime.focus_prev().current, None);
    assert_eq!(runtime.active_focus(), None);

    // Tree with a single focusable node
    let _single_root = runtime.mount_root(
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("solo"), &trace))
            .into_descriptor(),
    );
    let solo = require_node(&runtime, "solo");

    // First Tab focuses solo
    let t1 = runtime.focus_next();
    assert!(t1.changed());
    assert_eq!(t1.current, Some(solo));
    assert_eq!(*trace.borrow(), vec!["focus:solo"]);

    // Subsequent Tab / Shift+Tab stay on solo without spurious blur/focus
    let t2 = runtime.focus_next();
    assert!(!t2.changed());
    assert_eq!(t2.current, Some(solo));
    let t3 = runtime.focus_prev();
    assert!(!t3.changed());
    assert_eq!(t3.current, Some(solo));
    assert_eq!(*trace.borrow(), vec!["focus:solo"]);

    // Unmount solo and verify stale NodeId is rejected by focus_node
    unmount_subtree(&mut runtime.arena, solo, &runtime.dirty_cell);
    assert_eq!(
        runtime.focus_node(solo),
        Err(FocusError::NodeNotMounted(solo))
    );
}

// -----------------------------------------------------------------------------
// 6. FocusContext Stack Layers, Modal Focus Trapping & Restoration
// -----------------------------------------------------------------------------

#[test]
fn focus_context_stack_traps_modal_and_restores_previous_focus() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    // Base application tree
    let _base_root = runtime.mount_root(
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("base_1"), &trace))
            .child(build_spec_node(&FocusChildSpec::leaf("base_2"), &trace))
            .into_descriptor(),
    );

    // Two overlay modal subtrees mounted as independent roots
    let modal1_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("m1_ok"), &trace))
            .child(build_spec_node(&FocusChildSpec::leaf("m1_cancel"), &trace))
            .into_descriptor(),
        &runtime.dirty_cell,
    );
    let modal2_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("m2_confirm"), &trace))
            .into_descriptor(),
        &runtime.dirty_cell,
    );

    let base_1 = require_node(&runtime, "base_1");
    let base_2 = require_node(&runtime, "base_2");
    let m1_ok = require_node(&runtime, "m1_ok");
    let m1_cancel = require_node(&runtime, "m1_cancel");
    let m2_confirm = require_node(&runtime, "m2_confirm");

    // Focus base_2 in layer 0
    runtime.focus_node(base_2).expect("focus base_2");
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(*trace.borrow(), vec!["focus:base_2"]);

    // Push modal 1 -> blurs base_2, traps focus inside modal1_root
    let push1 = runtime.push_focus_context(Some(modal1_root));
    assert_eq!(push1.previous, Some(base_2));
    assert_eq!(push1.current, None);
    assert_eq!(runtime.focus.depth(), 2);
    assert!(!runtime.arena.get(base_2).expect("base_2").is_focused());
    assert_eq!(runtime.focus.stack()[0].active_focus(), Some(base_2));

    // Trying to focus base_1 while modal 1 is active fails with OutsideActiveContext
    assert_eq!(
        runtime.focus_node(base_1),
        Err(FocusError::OutsideActiveContext {
            target: base_1,
            root: modal1_root,
        })
    );

    // Tab cycles strictly within modal 1: m1_ok -> m1_cancel -> m1_ok -> m1_cancel
    assert_eq!(runtime.focus_next().current, Some(m1_ok));
    assert_eq!(runtime.focus_next().current, Some(m1_cancel));
    assert_eq!(runtime.focus_next().current, Some(m1_ok));
    assert_eq!(runtime.focus_next().current, Some(m1_cancel));

    // Push nested modal 2 while m1_cancel is focused
    runtime.push_focus_context(Some(modal2_root));
    assert_eq!(runtime.focus.depth(), 3);
    assert_eq!(runtime.focus_next().current, Some(m2_confirm));

    // Pop modal 2 -> blurs m2_confirm and restores m1_cancel
    let (popped2, trans2) = runtime.pop_focus_context().expect("pop modal 2");
    assert_eq!(popped2.root(), Some(modal2_root));
    assert_eq!(trans2.previous, Some(m2_confirm));
    assert_eq!(trans2.current, Some(m1_cancel));
    assert_eq!(runtime.active_focus(), Some(m1_cancel));
    assert!(
        runtime
            .arena
            .get(m1_cancel)
            .expect("m1_cancel")
            .is_focused()
    );

    // Pop modal 1 -> blurs m1_cancel and restores base_2
    let (popped1, trans1) = runtime.pop_focus_context().expect("pop modal 1");
    assert_eq!(popped1.root(), Some(modal1_root));
    assert_eq!(trans1.previous, Some(m1_cancel));
    assert_eq!(trans1.current, Some(base_2));
    assert_eq!(runtime.active_focus(), Some(base_2));
    assert!(runtime.arena.get(base_2).expect("base_2").is_focused());

    // Base layer cannot be popped
    assert!(runtime.pop_focus_context().is_none());
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_2));

    // Verify exact lifecycle hook sequence across the entire modal stack lifecycle
    assert_eq!(
        *trace.borrow(),
        vec![
            "focus:base_2",
            "blur:base_2",
            "focus:m1_ok",
            "blur:m1_ok",
            "focus:m1_cancel",
            "blur:m1_cancel",
            "focus:m1_ok",
            "blur:m1_ok",
            "focus:m1_cancel",
            "blur:m1_cancel",
            "focus:m2_confirm",
            "blur:m2_confirm",
            "focus:m1_cancel",
            "blur:m1_cancel",
            "focus:base_2",
        ]
    );
}

// -----------------------------------------------------------------------------
// 7. Unmount Recovery: Nearest Focusable Sibling (Next, Previous, Skipping Disabled)
// -----------------------------------------------------------------------------

#[test]
fn unmount_recovery_evacuates_to_nearest_focusable_sibling() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let items = runtime.reactive_graph.create_signal(vec![
        FocusChildSpec::leaf("item_a"),
        FocusChildSpec::leaf("item_b"),
        FocusChildSpec::leaf("item_c"),
        FocusChildSpec::leaf("item_d"),
    ]);

    let _root = runtime.mount_root(ComponentDescriptor::of::<ReactiveTree>(
        ReactiveTreeProps {
            specs: items,
            trace: trace.clone(),
        },
        NodeKey::positional(0, 0),
    ));

    let item_a = require_node(&runtime, "item_a");
    let item_b = require_node(&runtime, "item_b");
    let item_c = require_node(&runtime, "item_c");
    let item_d = require_node(&runtime, "item_d");

    // 1. Focus middle item_b, then unmount item_b -> evacuates to nearest next sibling item_c
    runtime.focus_node(item_b).expect("focus item_b");
    trace.borrow_mut().clear();

    items.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("item_a"),
            FocusChildSpec::leaf("item_c"),
            FocusChildSpec::leaf("item_d"),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(item_c));
    assert!(runtime.arena.get(item_c).expect("item_c").is_focused());
    assert_eq!(
        *trace.borrow(),
        vec!["blur:item_b", "unmount:item_b", "focus:item_c"]
    );

    // 2. Focus last item_d, then unmount item_d -> evacuates to nearest previous sibling item_c
    runtime.focus_node(item_d).expect("focus item_d");
    trace.borrow_mut().clear();

    items.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("item_a"),
            FocusChildSpec::leaf("item_c"),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(item_c));
    assert_eq!(
        *trace.borrow(),
        vec!["blur:item_d", "unmount:item_d", "focus:item_c"]
    );

    // 3. Add a disabled sibling after item_c, then unmount item_c -> skips disabled, evacuates to item_a
    items.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("item_a"),
            FocusChildSpec::leaf("item_c"),
            FocusChildSpec::leaf("item_e_disabled").with_disabled(true),
        ],
    );
    runtime.flush();
    assert_eq!(runtime.active_focus(), Some(item_c));
    trace.borrow_mut().clear();

    items.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("item_a"),
            FocusChildSpec::leaf("item_e_disabled").with_disabled(true),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(item_a));
    assert_eq!(
        *trace.borrow(),
        vec!["blur:item_c", "unmount:item_c", "focus:item_a"]
    );
}

// -----------------------------------------------------------------------------
// 8. Unmount Recovery: Fallback to Parent Focus Group
// -----------------------------------------------------------------------------

#[test]
fn unmount_recovery_evacuates_to_parent_focus_group_when_no_sibling_focusable() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let specs = runtime.reactive_graph.create_signal(vec![
        FocusChildSpec::leaf("group_a")
            .with_focus_group(true)
            .with_children(vec![FocusChildSpec::leaf("child_a1")]),
        FocusChildSpec::leaf("group_b")
            .with_focus_group(true)
            .with_children(vec![FocusChildSpec::leaf("child_b1")]),
    ]);

    let _root = runtime.mount_root(ComponentDescriptor::of::<ReactiveTree>(
        ReactiveTreeProps {
            specs,
            trace: trace.clone(),
        },
        NodeKey::positional(0, 0),
    ));

    let group_a = require_node(&runtime, "group_a");
    let child_a1 = require_node(&runtime, "child_a1");

    runtime.focus_node(child_a1).expect("focus child_a1");
    trace.borrow_mut().clear();

    // Unmount child_a1 (the sole child of group_a) -> focus must fall back to parent group_a
    specs.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("group_a").with_focus_group(true),
            FocusChildSpec::leaf("group_b")
                .with_focus_group(true)
                .with_children(vec![FocusChildSpec::leaf("child_b1")]),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(group_a));
    assert!(runtime.arena.get(group_a).expect("group_a").is_focused());
    assert_eq!(
        *trace.borrow(),
        vec!["blur:child_a1", "unmount:child_a1", "focus:group_a"]
    );
}

// -----------------------------------------------------------------------------
// 9. Unmount Recovery: Entire Subtree Unmounted & Empty Tree Exhaustion
// -----------------------------------------------------------------------------

#[test]
fn unmount_recovery_climbs_past_unmounted_parent_subtree_and_handles_empty_tree() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let specs = runtime.reactive_graph.create_signal(vec![
        FocusChildSpec::non_focusable("panel_1")
            .with_children(vec![FocusChildSpec::leaf("input_1")]),
        FocusChildSpec::non_focusable("panel_2")
            .with_children(vec![FocusChildSpec::leaf("input_2")]),
    ]);

    let _root = runtime.mount_root(ComponentDescriptor::of::<ReactiveTree>(
        ReactiveTreeProps {
            specs,
            trace: trace.clone(),
        },
        NodeKey::positional(0, 0),
    ));

    let input_1 = require_node(&runtime, "input_1");
    let input_2 = require_node(&runtime, "input_2");

    runtime.focus_node(input_1).expect("focus input_1");
    trace.borrow_mut().clear();

    // Unmount all of panel_1 (containing input_1) -> climbs to root and evacuates to panel_2 -> input_2
    specs.set(
        &runtime,
        vec![
            FocusChildSpec::non_focusable("panel_2")
                .with_children(vec![FocusChildSpec::leaf("input_2")]),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(input_2));
    assert!(runtime.arena.get(input_2).expect("input_2").is_focused());
    assert_eq!(
        *trace.borrow(),
        vec![
            "blur:input_1",
            "unmount:input_1",
            "unmount:panel_1",
            "focus:input_2",
        ]
    );

    // Unmount remaining panel_2 -> no focusables left, active_focus cleanly becomes None
    trace.borrow_mut().clear();
    specs.set(&runtime, Vec::new());
    runtime.flush();

    assert_eq!(runtime.active_focus(), None);
    assert_eq!(
        *trace.borrow(),
        vec!["blur:input_2", "unmount:input_2", "unmount:panel_2"]
    );
}

// -----------------------------------------------------------------------------
// 10. Pre-Unmount Evacuation, Dynamic Disabling, and Covered Layer Recovery
// -----------------------------------------------------------------------------

#[test]
fn pre_unmount_evacuation_avoids_double_blur_and_disabled_focused_node_evacuates() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let specs = runtime.reactive_graph.create_signal(vec![
        FocusChildSpec::leaf("first"),
        FocusChildSpec::leaf("second"),
        FocusChildSpec::leaf("third"),
    ]);

    let root = runtime.mount_root(ComponentDescriptor::of::<ReactiveTree>(
        ReactiveTreeProps {
            specs,
            trace: trace.clone(),
        },
        NodeKey::positional(0, 0),
    ));

    let first = require_node(&runtime, "first");
    let second = require_node(&runtime, "second");
    let third = require_node(&runtime, "third");

    // Disabling the currently focused node causes flush() to blur it and evacuate to next sibling
    runtime.focus_node(second).expect("focus second");
    trace.borrow_mut().clear();

    specs.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("first"),
            FocusChildSpec::leaf("second").with_disabled(true),
            FocusChildSpec::leaf("third"),
        ],
    );
    runtime.flush();

    assert_eq!(runtime.active_focus(), Some(third));
    assert!(!runtime.arena.get(second).expect("second").is_focused());
    assert!(runtime.arena.get(third).expect("third").is_focused());
    assert_eq!(*trace.borrow(), vec!["blur:second", "focus:third"]);

    // Standalone FocusManager pre-unmount evacuation followed by unmount_subtree fires blur ONCE
    let mut standalone = FocusManager::with_root(root);
    runtime.blur_focus();
    trace.borrow_mut().clear();

    standalone
        .focus(&mut runtime.arena, third, &runtime.dirty_cell)
        .expect("standalone focus third");
    trace.borrow_mut().clear();

    let ev = standalone.on_node_unmounted(&mut runtime.arena, third, &runtime.dirty_cell);
    assert_eq!(ev.previous, Some(third));
    assert_eq!(ev.current, Some(first));

    // Now actually unmount `third` -> should NOT fire blur:third a second time
    unmount_subtree(&mut runtime.arena, third, &runtime.dirty_cell);
    assert_eq!(
        *trace.borrow(),
        vec!["blur:third", "focus:first", "unmount:third"]
    );
    assert!(runtime.arena.get(first).expect("first").is_focused());
    assert!(!runtime.arena.contains(third));
}

#[test]
fn covered_base_layer_recovers_focus_when_saved_node_unmounted_during_modal() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let base_specs = runtime.reactive_graph.create_signal(vec![
        FocusChildSpec::leaf("base_a"),
        FocusChildSpec::leaf("base_b"),
        FocusChildSpec::leaf("base_c"),
    ]);

    let _base_root = runtime.mount_root(ComponentDescriptor::of::<ReactiveTree>(
        ReactiveTreeProps {
            specs: base_specs,
            trace: trace.clone(),
        },
        NodeKey::positional(0, 0),
    ));

    let modal_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        Column::new()
            .child(build_spec_node(&FocusChildSpec::leaf("modal_btn"), &trace))
            .into_descriptor(),
        &runtime.dirty_cell,
    );

    let base_b = require_node(&runtime, "base_b");
    let base_c = require_node(&runtime, "base_c");
    let modal_btn = require_node(&runtime, "modal_btn");

    // Focus base_b, then open modal and focus modal_btn
    runtime.focus_node(base_b).expect("focus base_b");
    runtime.push_focus_context(Some(modal_root));
    runtime.focus_node(modal_btn).expect("focus modal_btn");
    trace.borrow_mut().clear();

    // While modal is open, base_b is unmounted from the underlying view
    base_specs.set(
        &runtime,
        vec![
            FocusChildSpec::leaf("base_a"),
            FocusChildSpec::leaf("base_c"),
        ],
    );
    runtime.flush();

    // Modal focus stays intact while modal is open
    assert_eq!(runtime.active_focus(), Some(modal_btn));
    assert_eq!(*trace.borrow(), vec!["unmount:base_b"]);

    // Closing the modal blurs modal_btn and restores focus to base_b's nearest sibling base_c
    trace.borrow_mut().clear();
    let (_, pop_transition) = runtime.pop_focus_context().expect("pop modal");
    assert_eq!(pop_transition.previous, Some(modal_btn));
    assert_eq!(pop_transition.current, Some(base_c));
    assert_eq!(runtime.active_focus(), Some(base_c));
    assert_eq!(*trace.borrow(), vec!["blur:modal_btn", "focus:base_c"]);
    assert!(
        runtime
            .arena
            .get(base_c)
            .expect("base_c")
            .flags
            .contains(NodeFlags::FOCUSED)
    );
}

#[test]
fn traverse_focus_direction_enum_works_both_ways() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let _root = runtime.mount_root(
        Row::new()
            .child(build_spec_node(&FocusChildSpec::leaf("x"), &trace))
            .child(build_spec_node(&FocusChildSpec::leaf("y"), &trace))
            .child(build_spec_node(&FocusChildSpec::leaf("z"), &trace))
            .into_descriptor(),
    );

    let x = require_node(&runtime, "x");
    let y = require_node(&runtime, "y");
    let z = require_node(&runtime, "z");

    assert_eq!(
        runtime.traverse_focus(FocusDirection::Forward).current,
        Some(x)
    );
    assert_eq!(
        runtime.traverse_focus(FocusDirection::Forward).current,
        Some(y)
    );
    assert_eq!(
        runtime.traverse_focus(FocusDirection::Backward).current,
        Some(x)
    );
    assert_eq!(
        runtime.traverse_focus(FocusDirection::Backward).current,
        Some(z)
    );
}
