use nyrui_macros::ui;

fn main() {
    // Slot declared at top-level outside any parent component `{ ... }` body.
    let _ = ui! {
        slot header {
            TextNode("Orphaned slot")
        }
    };
}
