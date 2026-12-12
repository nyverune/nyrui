use nyrui_core::action::AppContext;
use nyrui_macros::action;

#[action(id = "bad.err")]
pub async fn wrong_error(_ctx: &AppContext) -> Result<String, std::io::Error> {
    Ok(String::from("nope"))
}

fn main() {}
