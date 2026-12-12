#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.dup_alias", cli = "list", aliases = ["ls", "ls"])]
pub async fn duplicate_alias(_ctx: &AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
