#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.ctx")]
pub async fn mut_ctx(_ctx: &mut AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
