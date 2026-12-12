use nyrui_core::node::TextNode;
use nyrui_macros::ui;

fn main() {
    // Non-boolean `if` condition inside `ui!`.
    let _ = ui! {
        if 42 {
            TextNode("Unreachable")
        }
    };
}
