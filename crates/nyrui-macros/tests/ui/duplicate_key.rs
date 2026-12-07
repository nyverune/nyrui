use nyrui_macros::ui;

fn main() {
    // Duplicate `key` property on a single component.
    let _ = ui! {
        Spacer(key: "first", key: "second")
    };
}
