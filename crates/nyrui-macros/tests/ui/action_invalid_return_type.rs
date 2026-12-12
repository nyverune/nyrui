#![allow(unused_imports)]

use nyrui_core::action::AppContext;
use nyrui_macros::action;

#[action(id = "bad.ret")]
pub async fn bad_return(_ctx: &AppContext) -> String {
    String::from("nope")
}

fn main() {}
