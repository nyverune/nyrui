//! Domain model, in-memory SSH identity repository, and structured [`CliOutput`] formatters.

use nyrui::prelude::*;
use serde::Serialize;
use std::io;
use std::sync::{Arc, Mutex};

/// A managed SSH identity record exposed across both TUI views and CLI outputs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SshIdentity {
    /// Stable identifier (e.g. `"work-github"`).
    pub id: String,
    /// Human-readable display label.
    pub name: String,
    /// Git / SSH provider (e.g. `"github"`, `"gitlab"`, `"bitbucket"`).
    pub provider: String,
    /// SSH host alias (e.g. `"github.com-work"`).
    pub host: String,
    /// Associated account email address.
    pub email: String,
    /// Whether this identity is currently active in the SSH agent.
    pub active: bool,
}

impl CliOutput for SshIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "ID\tNAME\tPROVIDER\tHOST\tEMAIL\tACTIVE")?;
        writeln!(
            writer,
            "{}\t{}\t{}\t{}\t{}\t{}",
            self.id,
            self.name,
            self.provider,
            self.host,
            self.email,
            if self.active { "*" } else { "-" }
        )
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(
            writer,
            "{}\t{}\t{}\t{}\t{}\t{}",
            self.id, self.name, self.provider, self.host, self.email, self.active
        )
    }
}

/// Collection of [`SshIdentity`] records returned by `list_identities`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct IdentityList {
    /// Matching SSH identities in deterministic order.
    pub identities: Vec<SshIdentity>,
}

impl CliOutput for IdentityList {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "ACTIVE\tID\tPROVIDER\tHOST\tEMAIL")?;
        for item in &self.identities {
            let marker = if item.active { "*" } else { " " };
            writeln!(
                writer,
                "{marker}\t{}\t{}\t{}\t{}",
                item.id, item.provider, item.host, item.email
            )?;
        }
        Ok(())
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        for item in &self.identities {
            writeln!(
                writer,
                "{}\t{}\t{}\t{}\t{}",
                item.id, item.provider, item.host, item.email, item.active
            )?;
        }
        Ok(())
    }
}

/// Output payload returned by `delete_identity`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeletedIdentity {
    /// Deleted identity identifier.
    pub id: String,
}

impl CliOutput for DeletedIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "DELETED\n{}", self.id)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.id)
    }
}

/// Output payload returned by `activate_identity`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ActivatedIdentity {
    /// Activated identity record.
    pub identity: SshIdentity,
}

impl CliOutput for ActivatedIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(
            writer,
            "ACTIVE\tID\tPROVIDER\tHOST\n*\t{}\t{}\t{}",
            self.identity.id, self.identity.provider, self.identity.host
        )
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(
            writer,
            "{}\t{}\t{}",
            self.identity.id, self.identity.provider, self.identity.host
        )
    }
}

/// Thread-safe shared identity service stored inside [`AppContext`].
#[derive(Clone, Debug, Default)]
pub struct IdentityStore {
    inner: Arc<Mutex<Vec<SshIdentity>>>,
}

impl IdentityStore {
    /// Creates an empty [`IdentityStore`].
    #[must_use]
    pub fn empty() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Creates a store pre-populated with realistic sample SSH identities.
    #[must_use]
    pub fn with_defaults() -> Self {
        Self {
            inner: Arc::new(Mutex::new(vec![
                SshIdentity {
                    id: String::from("work-github"),
                    name: String::from("Work GitHub"),
                    provider: String::from("github"),
                    host: String::from("github.com-work"),
                    email: String::from("dev@acme.example"),
                    active: true,
                },
                SshIdentity {
                    id: String::from("personal-gitlab"),
                    name: String::from("Personal GitLab"),
                    provider: String::from("gitlab"),
                    host: String::from("gitlab.com-personal"),
                    email: String::from("me@nyverune.dev"),
                    active: false,
                },
                SshIdentity {
                    id: String::from("oss-github"),
                    name: String::from("OSS GitHub"),
                    provider: String::from("github"),
                    host: String::from("github.com-oss"),
                    email: String::from("oss@nyverune.dev"),
                    active: false,
                },
            ])),
        }
    }

    /// Returns all identities, optionally filtered case-insensitively by `provider`.
    pub fn list(&self, provider: Option<&str>) -> Result<Vec<SshIdentity>, AppError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| AppError::external("identity store lock poisoned"))?;
        let items = guard
            .iter()
            .filter(|id| match provider {
                Some(filter) => id.provider.eq_ignore_ascii_case(filter),
                None => true,
            })
            .cloned()
            .collect();
        Ok(items)
    }

    /// Creates and stores a new SSH identity, rejecting duplicate IDs with [`ErrorKind::Conflict`].
    pub fn create(
        &self,
        name: String,
        provider: String,
        host: String,
        email: String,
    ) -> Result<SshIdentity, AppError> {
        let id = slugify_id(&name);
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| AppError::external("identity store lock poisoned"))?;

        if guard.iter().any(|existing| existing.id == id) {
            return Err(AppError::conflict(format!(
                "identity `{id}` already exists"
            )));
        }

        let created = SshIdentity {
            id,
            name,
            provider: provider.to_ascii_lowercase(),
            host,
            email,
            active: guard.is_empty(),
        };
        guard.push(created.clone());
        Ok(created)
    }

    /// Deletes an identity by `id`, returning [`ErrorKind::NotFound`] if missing.
    pub fn delete(&self, id: &str) -> Result<DeletedIdentity, AppError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| AppError::external("identity store lock poisoned"))?;
        let Some(pos) = guard.iter().position(|item| item.id == id) else {
            return Err(AppError::not_found(format!("identity `{id}` not found")));
        };
        let removed = guard.remove(pos);
        if removed.active
            && let Some(first) = guard.first_mut()
        {
            first.active = true;
        }
        Ok(DeletedIdentity { id: removed.id })
    }

    /// Marks the identity with `id` as active and deactivates all others.
    pub fn activate(&self, id: &str) -> Result<ActivatedIdentity, AppError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| AppError::external("identity store lock poisoned"))?;
        if !guard.iter().any(|item| item.id == id) {
            return Err(AppError::not_found(format!("identity `{id}` not found")));
        }

        let mut activated = None;
        for item in guard.iter_mut() {
            item.active = item.id == id;
            if item.active {
                activated = Some(item.clone());
            }
        }

        let identity =
            activated.ok_or_else(|| AppError::not_found(format!("identity `{id}` not found")))?;
        Ok(ActivatedIdentity { identity })
    }
}

/// Converts a human-readable identity name into a normalized kebab-case ID.
#[must_use]
pub fn slugify_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}
