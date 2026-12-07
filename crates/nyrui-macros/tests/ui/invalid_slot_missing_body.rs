use nyrui_macros::ui;

fn main() {
    // Missing `{ ... }` body after slot name.
    let _ = ui! {
        Dialog {
            slot header
        }
    };
}
