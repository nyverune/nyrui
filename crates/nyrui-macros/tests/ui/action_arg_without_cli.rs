#![allow(unused_imports)]

use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[action(id = "bad.arg")]
pub async fn arg_without_cli(
    _ctx: &AppContext,
    #[arg(long)]
    name: String,
) -> Result<String, AppError> {
    Ok(name)
}

fn main() {}
