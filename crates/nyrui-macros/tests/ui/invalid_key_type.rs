use nyrui_core::layout::Spacer;
use nyrui_macros::ui;

fn main() {
    // Key expression does not implement `Into<Key>`.
    let _ = ui! {
        Spacer(key: vec![1u8, 2u8])
    };
}
