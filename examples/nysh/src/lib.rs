//! **Nysh** — Reference Dual-Interface (TUI + CLI) SSH Identity Manager built on [`nyrui`]
//! (**RFC-0001 §14** & **RFC-0002 §8**).
//!
//! Demonstrates a single-dependency Nyrui application (`nyrui` only) exposing shared
//! `#[action]` definitions (`list_identities`, `create_identity`, `delete_identity`,
//! `activate_identity`) through both:
//! - Headless CLI subcommands (`nysh list`, `nysh create`, `nysh delete`, `nysh activate`)
//! - Interactive TUI (`Router`, `DataTable`, `FormState`, focus-trapping `OverlayManager`
//!   modals, `CommandPalette`, and runtime reactive `Theme` switching)

pub mod actions;
pub mod domain;
pub mod tui;

use crate::actions::{ActivateIdentity, CreateIdentity, DeleteIdentity, ListIdentities};
use crate::domain::IdentityStore;
use nyrui::prelude::*;

/// Assembles the dual-interface Nysh [`Application`] backed by `store`.
#[must_use]
pub fn build_application(store: IdentityStore) -> Application {
    let ctx = AppContext::new().with_service(store);
    Application::new("nysh", ctx)
        .version(env!("CARGO_PKG_VERSION"))
        .about("Nysh — Dual-interface (TUI + CLI) SSH identity manager built with Nyrui")
        .register_cli_action::<ListIdentities>()
        .register_cli_action::<CreateIdentity>()
        .register_cli_action::<DeleteIdentity>()
        .register_cli_action::<ActivateIdentity>()
        .tui_runner(tui::run_interactive_tui)
}
