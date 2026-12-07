use nyrui_core::layout::Column;
use nyrui_macros::ui;

fn main() {
    // Typo in property name (`spacng` instead of `spacing`).
    let _ = ui! {
        Column(spacng: 1)
    };
}
