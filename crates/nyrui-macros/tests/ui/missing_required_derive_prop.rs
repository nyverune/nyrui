use nyrui_core::props::SharedStr;
use nyrui_macros::Props;

#[derive(Props)]
struct ButtonProps {
    pub label: SharedStr,
    #[prop(default = false)]
    pub disabled: bool,
}

fn main() {
    // Missing required `label` field before calling `.build()`.
    let _ = ButtonProps::builder().disabled(true).build();
}
