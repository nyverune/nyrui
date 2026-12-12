use nyrui_core::action::{AppContext, AppError};
use nyrui_macros::action;

#[derive(Debug)]
pub struct NotCliOutput;

#[action(id = "bad.output", cli = "broken")]
pub async fn missing_cli_output(_ctx: &AppContext) -> Result<NotCliOutput, AppError> {
    Ok(NotCliOutput)
}

fn main() {}
