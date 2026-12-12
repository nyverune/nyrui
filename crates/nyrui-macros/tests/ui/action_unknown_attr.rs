#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.attr", unknown_key = "foo")]
pub async fn unknown_attr(_ctx: &AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
