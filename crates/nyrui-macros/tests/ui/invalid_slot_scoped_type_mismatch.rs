use nyrui_core::node::{SlotFn, TextNode, UiNode};
use nyrui_macros::{component, ui};

#[component]
fn NumberList(slot_row: SlotFn<u32>) -> UiNode {
    slot_row.render(&1u32)
}

fn main() {
    // Scoped slot parameter type mismatch: expects `&u32`, given `&String`.
    let _ = ui! {
        NumberList {
            slot row |item: &String| {
                TextNode(item.clone())
            }
        }
    };
}
