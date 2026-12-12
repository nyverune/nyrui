#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.sync")]
pub fn not_async(_ctx: &AppContext) -> Result<(), AppError> {
    Ok(())
}

fn main() {}
