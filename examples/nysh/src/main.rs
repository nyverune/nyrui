//! Binary entrypoint for the **Nysh** reference application (**RFC-0002 §6.1**).

use nysh::build_application;
use nysh::domain::IdentityStore;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    build_application(IdentityStore::with_defaults())
        .run()
        .await
}
