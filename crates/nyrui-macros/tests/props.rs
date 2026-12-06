//! Integration tests for `#[derive(Props)]` typestate builder generation (**RFC-0001 §5.2**).

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::NodeKey;
use nyrui_core::node::{ComponentDescriptor, SlotFn, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::runtime::{Runtime, reconcile_children};
use nyrui_macros::Props;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

// -----------------------------------------------------------------------------
// 1. RFC-0001 §5.2 ButtonProps: Defaults, Optional Props, Into<T>, and props_eq
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ButtonVariant {
    Primary,
    Ghost,
    Danger,
}

#[derive(Props, Clone, Debug, PartialEq)]
pub struct ButtonProps {
    /// Primary label text rendered inside the button.
    pub label: SharedStr,
    /// Disables user interaction when `true`.
    #[prop(default = false)]
    pub disabled: bool,
    /// Visual style variant.
    #[prop(default = ButtonVariant::Primary)]
    pub variant: ButtonVariant,
    /// Optional click handler.
    #[prop(optional)]
    pub on_press: Option<Callback<()>>,
}

#[test]
fn rfc_button_props_defaults_optional_and_into_conversions() {
    // 1. Minimal required prop with `&'static str -> SharedStr` Into conversion
    let minimal = ButtonProps::builder().label("Deploy").build();
    assert_eq!(minimal.label.as_str(), "Deploy");
    assert!(!minimal.disabled);
    assert_eq!(minimal.variant, ButtonVariant::Primary);
    assert!(minimal.on_press.is_none());

    // 2. String and Arc<str> -> SharedStr Into conversions
    let from_string = ButtonProps::builder()
        .label(String::from("Save"))
        .disabled(true)
        .variant(ButtonVariant::Danger)
        .build();
    assert_eq!(from_string.label.as_str(), "Save");
    assert!(from_string.disabled);
    assert_eq!(from_string.variant, ButtonVariant::Danger);

    let arc_label: Arc<str> = Arc::from("Cancel");
    let fired = Rc::new(Cell::new(false));
    let f = fired.clone();
    let cb = Callback::new(move |()| f.set(true));

    let with_cb = ButtonProps::builder()
        .label(arc_label)
        .variant(ButtonVariant::Ghost)
        .on_press(cb.clone())
        .build();
    assert_eq!(with_cb.label.as_str(), "Cancel");
    assert_eq!(with_cb.variant, ButtonVariant::Ghost);
    with_cb.on_press.as_ref().expect("callback set").emit(());
    assert!(fired.get());

    // 3. Companion `<field>_opt` setter supports Option<T> directly (Some and None)
    let cleared = ButtonProps::builder()
        .label("Reset")
        .on_press(cb.clone())
        .on_press_opt(None::<Callback<()>>)
        .build();
    assert!(cleared.on_press.is_none());

    let set_via_opt = ButtonProps::builder()
        .label("Reset")
        .on_press_opt(Some(cb))
        .build();
    assert!(set_via_opt.on_press.is_some());

    // 4. Auto-specialized `props_eq` uses PartialEq for PartialEq structs
    let same_minimal = ButtonProps::builder().label("Deploy").build();
    assert!(minimal.props_eq(&same_minimal));
    assert!(!minimal.props_eq(&from_string));
}

// -----------------------------------------------------------------------------
// 2. Multiple Required Fields in Any Order & Overriding
// -----------------------------------------------------------------------------

#[derive(Props, Clone, Debug, PartialEq)]
struct PanelProps {
    pub title: SharedStr,
    pub width: u16,
    pub height: u16,
    #[prop(default)]
    pub bordered: bool,
}

#[test]
fn multiple_required_fields_accept_any_order_and_override() {
    let forward = PanelProps::builder()
        .title("Main")
        .width(80u16)
        .height(24u16)
        .build();

    let reversed = PanelProps::builder()
        .height(24u16)
        .bordered(false)
        .width(80u16)
        .title(String::from("Main"))
        .build();

    assert_eq!(forward, reversed);
    assert!(forward.props_eq(&reversed));

    // Overriding a required field before build
    let overridden = PanelProps::builder()
        .title("Old")
        .width(40u16)
        .height(10u16)
        .title("New")
        .bordered(true)
        .build();

    assert_eq!(overridden.title.as_str(), "New");
    assert_eq!(overridden.width, 40);
    assert_eq!(overridden.height, 10);
    assert!(overridden.bordered);
}

// -----------------------------------------------------------------------------
// 3. Default Trait & Lazy Default Expression Evaluation
// -----------------------------------------------------------------------------

#[derive(Props, Debug, PartialEq)]
struct LazyDefaultProps {
    #[prop(default)]
    pub tags: Vec<SharedStr>,
    #[prop(default)]
    pub count: u32,
    #[prop(default = SharedStr::from("fallback"))]
    pub title: SharedStr,
    #[prop(default = 42)]
    pub limit: usize,
}

#[test]
fn default_trait_and_custom_default_exprs() {
    let defaults = LazyDefaultProps::builder().build();
    assert!(defaults.tags.is_empty());
    assert_eq!(defaults.count, 0);
    assert_eq!(defaults.title.as_str(), "fallback");
    assert_eq!(defaults.limit, 42);

    // Default impl on all-optional builder
    let via_default = LazyDefaultPropsBuilder::default().count(7u32).build();
    assert_eq!(via_default.count, 7);
    assert_eq!(via_default.limit, 42);

    // Verify default expressions are evaluated lazily (only when field is omitted)
    thread_local! {
        static EVAL_COUNT: Cell<usize> = const { Cell::new(0) };
    }

    fn compute_default() -> u32 {
        EVAL_COUNT.with(|c| {
            let next = c.get() + 1;
            c.set(next);
            next as u32
        })
    }

    #[derive(Props, Debug, PartialEq)]
    struct TrackedDefaultProps {
        #[prop(default = compute_default())]
        pub value: u32,
    }

    EVAL_COUNT.with(|c| c.set(0));

    // Providing value must NOT evaluate `compute_default()`
    let provided = TrackedDefaultProps::builder().value(99u32).build();
    assert_eq!(provided.value, 99);
    assert_eq!(EVAL_COUNT.with(Cell::get), 0);

    // Omitting value evaluates `compute_default()` once
    let defaulted = TrackedDefaultProps::builder().build();
    assert_eq!(defaulted.value, 1);
    assert_eq!(EVAL_COUNT.with(Cell::get), 1);
}

// -----------------------------------------------------------------------------
// 4. Optional Props: Qualified Option Paths & Non-Option Fallback
// -----------------------------------------------------------------------------

#[derive(Props, Debug, PartialEq)]
struct OptionalVariantsProps {
    #[prop(optional)]
    pub subtitle: Option<SharedStr>,
    #[prop(optional)]
    pub std_opt: std::option::Option<String>,
    #[prop(optional)]
    pub core_opt: core::option::Option<u32>,
    #[prop(optional)]
    pub fallback_num: u32,
}

#[test]
fn optional_props_handle_qualified_option_and_non_option_types() {
    let empty = OptionalVariantsProps::builder().build();
    assert_eq!(empty.subtitle, None);
    assert_eq!(empty.std_opt, None);
    assert_eq!(empty.core_opt, None);
    assert_eq!(empty.fallback_num, 0);

    let populated = OptionalVariantsProps::builder()
        .subtitle("Sub")
        .std_opt("Std")
        .core_opt(10u32)
        .fallback_num(5u32)
        .build();
    assert_eq!(populated.subtitle, Some(SharedStr::from("Sub")));
    assert_eq!(populated.std_opt, Some(String::from("Std")));
    assert_eq!(populated.core_opt, Some(10));
    assert_eq!(populated.fallback_num, 5);

    let via_opt = OptionalVariantsProps::builder()
        .subtitle_opt(Some("ViaOpt"))
        .std_opt_opt(None::<&str>)
        .core_opt_opt(Some(12u16))
        .build();
    assert_eq!(via_opt.subtitle, Some(SharedStr::from("ViaOpt")));
    assert_eq!(via_opt.std_opt, None);
    assert_eq!(via_opt.core_opt, Some(12));
}

// -----------------------------------------------------------------------------
// 5. Generic Props Structs & Non-PartialEq Props
// -----------------------------------------------------------------------------

#[derive(Props, Clone, Debug, PartialEq)]
pub struct ListProps<T: Clone + PartialEq + 'static> {
    pub items: Vec<T>,
    #[prop(default = 0)]
    pub selected: usize,
    #[prop(optional)]
    pub header: Option<SharedStr>,
}

#[test]
fn generic_props_typestate_builder_and_props_eq() {
    let p1 = ListProps::<i32>::builder()
        .items([1, 2, 3])
        .header("Numbers")
        .build();
    assert_eq!(p1.items, vec![1, 2, 3]);
    assert_eq!(p1.selected, 0);
    assert_eq!(p1.header, Some(SharedStr::from("Numbers")));

    let p2 = ListProps::<i32>::builder()
        .items(vec![1, 2, 3])
        .header(String::from("Numbers"))
        .build();
    assert!(p1.props_eq(&p2));

    let p3 = ListProps::<i32>::builder()
        .items(vec![1, 2, 3])
        .selected(1usize)
        .header("Numbers")
        .build();
    assert!(!p1.props_eq(&p3));
}

#[derive(Props)]
struct NonPartialEqProps {
    pub title: SharedStr,
    #[prop(optional)]
    pub render_row: Option<SlotFn<u32>>,
}

#[test]
fn non_partial_eq_props_compiles_and_falls_back_to_false() {
    let slot = SlotFn::new(|item: &u32| UiNode::text(format!("Row {item}")));
    let a = NonPartialEqProps::builder()
        .title("Table")
        .render_row(slot.clone())
        .build();
    let b = NonPartialEqProps::builder()
        .title("Table")
        .render_row(slot)
        .build();

    assert_eq!(a.title.as_str(), "Table");
    assert!(a.render_row.is_some());
    // Without PartialEq, props_eq safely falls back to `false`
    assert!(!a.props_eq(&b));
}

// -----------------------------------------------------------------------------
// 6. Unit Structs, Empty Structs, Debug Impl, and Runtime Reconciliation
// -----------------------------------------------------------------------------

#[derive(Props, Debug, PartialEq)]
pub struct UnitProps;

#[derive(Props, Debug, PartialEq)]
pub struct EmptyNamedProps {}

#[test]
fn unit_and_empty_structs_and_builder_debug() {
    let unit_builder = UnitProps::builder();
    assert!(format!("{unit_builder:?}").contains("UnitPropsBuilder"));
    assert_eq!(unit_builder.build(), UnitProps);
    assert_eq!(UnitPropsBuilder::default().build(), UnitProps);
    assert!(UnitProps.props_eq(&UnitProps));

    let empty_builder = EmptyNamedProps::builder();
    assert!(format!("{empty_builder:?}").contains("EmptyNamedPropsBuilder"));
    assert_eq!(empty_builder.build(), EmptyNamedProps {});
    assert_eq!(
        EmptyNamedPropsBuilder::default().build(),
        EmptyNamedProps {}
    );
    assert!((EmptyNamedProps {}).props_eq(&EmptyNamedProps {}));
}

#[derive(Props, Clone, Debug, PartialEq)]
struct BadgeProps {
    pub label: SharedStr,
    #[prop(default = false)]
    pub active: bool,
}

struct BadgeComponent {
    renders: Rc<Cell<usize>>,
}

impl Component for BadgeComponent {
    type Props = BadgeProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            renders: Rc::new(Cell::new(0)),
        }
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        self.renders.set(self.renders.get() + 1);
        UiNode::text(props.label.clone())
    }
}

#[test]
fn derived_props_integrate_with_runtime_reconciliation_bailout() {
    let mut runtime = Runtime::new();
    let initial = BadgeProps::builder().label("OK").build();
    let root = runtime.mount_root(ComponentDescriptor::of::<BadgeComponent>(
        initial,
        NodeKey::explicit("badge"),
    ));
    runtime.flush();

    // Clear initial dirty flag after mount
    if let Some(node) = runtime.arena.get_mut(root) {
        node.flags.remove(nyrui_core::runtime::NodeFlags::DIRTY);
    }

    // Reconciling with equal derived props bails out via `props_eq == true`
    let same = BadgeProps::builder().label("OK").active(false).build();
    let _ = reconcile_children(
        &mut runtime.arena,
        None,
        0,
        &[root],
        vec![UiNode::component_of::<BadgeComponent>(same).with_key("badge")],
        &runtime.dirty_cell,
    );
    assert!(
        !runtime
            .arena
            .get(root)
            .expect("badge")
            .flags
            .contains(nyrui_core::runtime::NodeFlags::DIRTY)
    );

    // Reconciling with changed derived props marks node DIRTY
    let changed = BadgeProps::builder().label("OK").active(true).build();
    let _ = reconcile_children(
        &mut runtime.arena,
        None,
        0,
        &[root],
        vec![UiNode::component_of::<BadgeComponent>(changed).with_key("badge")],
        &runtime.dirty_cell,
    );
    assert!(
        runtime
            .arena
            .get(root)
            .expect("badge")
            .flags
            .contains(nyrui_core::runtime::NodeFlags::DIRTY)
    );
}
