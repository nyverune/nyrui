#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(cli = "list")]
pub async fn missing_id(_ctx: &AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
