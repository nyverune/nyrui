use nyrui_core::node::TextNode;
use nyrui_macros::ui;

enum Mode {
    Edit,
    View,
}

fn main() {
    let mode = Mode::Edit;
    // Non-exhaustive `match` inside `ui!`.
    let _ = ui! {
        match mode {
            Mode::Edit => {
                TextNode("Edit")
            }
        }
    };
}
