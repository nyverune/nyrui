#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.aliases", aliases = ["ls"])]
pub async fn aliases_without_cli(_ctx: &AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
