use nyrui_macros::ui;

fn main() {
    // Duplicate named slot declaration on the same component.
    let _ = ui! {
        Panel {
            slot header {
                TextNode("First")
            }
            slot header {
                TextNode("Second")
            }
        }
    };
}
