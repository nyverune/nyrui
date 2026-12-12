use nyrui_macros::ui;

fn main() {
    // Positional argument after named property is rejected by the `ui!` parser.
    let _ = ui! {
        TextNode(key: "title", "Hello")
    };
}
