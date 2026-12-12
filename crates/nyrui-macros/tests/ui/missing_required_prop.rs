use nyrui_core::node::UiNode;
use nyrui_core::props::SharedStr;
use nyrui_macros::{component, ui};

#[component]
fn Greeting(name: SharedStr, #[prop(default = false)] excited: bool) -> UiNode {
    let _ = excited;
    UiNode::text(name)
}

fn main() {
    // Missing required `name` property on `Greeting`.
    let _ = ui! {
        Greeting(excited: true)
    };
}
