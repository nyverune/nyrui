use nyrui_core::node::UiNode;
use nyrui_core::props::SharedStr;
use nyrui_macros::{component, ui};

#[component]
fn CounterBadge(label: SharedStr, count: u32) -> UiNode {
    UiNode::text(format!("{label}: {count}"))
}

fn main() {
    // Type mismatch: `count` expects `impl Into<u32>`, not `&str`.
    let _ = ui! {
        CounterBadge(label: "Jobs", count: "not_a_number")
    };
}
