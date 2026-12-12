use nyrui_core::layout::Column;
use nyrui_core::node::TextNode;
use nyrui_macros::ui;

fn main() {
    // Unknown named slot (`slot_nonexistent` does not exist on `Column`).
    let _ = ui! {
        Column {
            slot nonexistent {
                TextNode("Nope")
            }
        }
    };
}
