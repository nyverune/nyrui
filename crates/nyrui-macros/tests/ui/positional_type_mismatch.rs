use nyrui_core::node::TextNode;
use nyrui_macros::ui;

fn main() {
    // Type mismatch on positional argument: `TextNode::new` expects `impl Into<SharedStr>`.
    let _ = ui! {
        TextNode(42u32)
    };
}
