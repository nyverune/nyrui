//! Dynamic nested [`clap::Command`] tree registry and global option wiring
//! (**RFC-0002 §4.3 & §5.1**).
//!
//! [`CliRegistry`] collects [`CliAction`] implementations at startup, validates that command
//! paths, aliases, and action IDs do not collide, and assembles a nested [`clap::Command`]
//! tree with global `--format <table|plain|json>` and `--quiet` options automatically
//! attached to the root command.

use crate::action::CliAction;
use crate::output::{CliOutput, OutputFormat, OutputFormatter};
use clap::{Args, FromArgMatches};
use nyrui_core::action::{ActionDispatcher, AppContext, AppError, BoxFuture};
use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;

/// Global CLI options automatically attached to the root [`clap::Command`] by
/// [`CliRegistry`] (**RFC-0002 §4.3 & §5.1**).
///
/// Both flags are registered with `global = true`, so users may pass them before, between,
/// or after any nested subcommand (for example `nysh --format json identity create ...` or
/// `nysh identity create ... --format json --quiet`).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, clap::Args)]
pub struct GlobalOptions {
    /// Output format for command results (`table`, `plain`, or `json`).
    #[arg(long, value_enum, global = true)]
    pub format: Option<OutputFormat>,

    /// Suppress standard output on success.
    #[arg(long, global = true, default_value_t = false)]
    pub quiet: bool,
}

impl GlobalOptions {
    /// Resolves the effective [`OutputFormat`] (**RFC-0002 §5.1**).
    ///
    /// When `--format` was explicitly passed on the command line, that choice is always
    /// honored. Otherwise, interactive terminals (`is_terminal == true`) default to
    /// [`OutputFormat::Table`] while non-TTY streams (pipes / redirections) degrade to
    /// [`OutputFormat::Plain`].
    #[inline]
    #[must_use]
    pub const fn resolve_format(&self, is_terminal: bool) -> OutputFormat {
        OutputFormat::resolve(self.format, is_terminal)
    }

    /// Resolves the effective [`OutputFormat`] using automatic `stdout` TTY detection
    /// ([`std::io::stdout().is_terminal()`](std::io::IsTerminal::is_terminal))
    /// (**RFC-0002 §5.1**).
    #[inline]
    #[must_use]
    pub fn resolve_format_for_stdout(&self) -> OutputFormat {
        OutputFormat::resolve_for_stdout(self.format)
    }
}

/// Errors returned when registering a [`CliAction`] or command group into [`CliRegistry`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistryError {
    /// An action declared an empty [`Action::ID`](nyrui_core::action::Action::ID).
    EmptyActionId,
    /// Another registered action already uses this [`Action::ID`](nyrui_core::action::Action::ID).
    DuplicateActionId {
        /// The colliding action identifier.
        id: &'static str,
    },
    /// A command or group path was empty (`&[]`).
    EmptyCommandPath,
    /// A path segment was empty or contained whitespace.
    InvalidSegment {
        /// The offending command path segment.
        segment: &'static str,
    },
    /// A command alias was empty or contained whitespace.
    InvalidAlias {
        /// The offending alias.
        alias: &'static str,
    },
    /// An alias duplicated another alias in the same declaration or matched the command's
    /// own canonical name.
    DuplicateAlias {
        /// Canonical command path where the duplicate alias appeared.
        path: Vec<&'static str>,
        /// The duplicated alias.
        alias: &'static str,
    },
    /// Another [`CliAction`] is already registered at the exact same command path.
    DuplicateCommandPath {
        /// The colliding command path.
        path: Vec<&'static str>,
    },
    /// A command path attempted to treat an existing leaf action as an intermediate group,
    /// or register a leaf action on top of an existing command group.
    PathConflict {
        /// The conflicting prefix or full path.
        path: Vec<&'static str>,
        /// `true` if the existing node at `path` is a group; `false` if it is a leaf action.
        existing_is_group: bool,
    },
    /// A command name or alias collided with a sibling command name or alias at the same
    /// tree level.
    AliasConflict {
        /// Parent group path where the collision occurred (`[]` for top-level commands).
        parent_path: Vec<&'static str>,
        /// The incoming command name or alias that collided.
        name: &'static str,
        /// The canonical sibling command name already owning `name`.
        conflicts_with: &'static str,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyActionId => write!(f, "CLI action ID must not be empty"),
            Self::DuplicateActionId { id } => {
                write!(f, "duplicate CLI action ID `{id}`")
            }
            Self::EmptyCommandPath => {
                write!(f, "CLI command path must contain at least one segment")
            }
            Self::InvalidSegment { segment } => {
                write!(
                    f,
                    "invalid CLI command path segment `{segment}`: must be non-empty without whitespace"
                )
            }
            Self::InvalidAlias { alias } => {
                write!(
                    f,
                    "invalid CLI command alias `{alias}`: must be non-empty without whitespace"
                )
            }
            Self::DuplicateAlias { path, alias } => {
                write!(
                    f,
                    "duplicate or self-referential alias `{alias}` on command `{}`",
                    path.join(" ")
                )
            }
            Self::DuplicateCommandPath { path } => {
                write!(f, "duplicate CLI command path `{}`", path.join(" "))
            }
            Self::PathConflict {
                path,
                existing_is_group,
            } => {
                let existing_kind = if *existing_is_group {
                    "command group"
                } else {
                    "leaf command"
                };
                write!(
                    f,
                    "CLI command path `{}` conflicts with existing {existing_kind}",
                    path.join(" ")
                )
            }
            Self::AliasConflict {
                parent_path,
                name,
                conflicts_with,
            } => {
                if parent_path.is_empty() {
                    write!(
                        f,
                        "top-level CLI name or alias `{name}` conflicts with sibling `{conflicts_with}`"
                    )
                } else {
                    write!(
                        f,
                        "CLI name or alias `{name}` under `{}` conflicts with sibling `{conflicts_with}`",
                        parent_path.join(" ")
                    )
                }
            }
        }
    }
}

impl std::error::Error for RegistryError {}

/// Static metadata describing a [`CliAction`] registered in a [`CliRegistry`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegisteredAction {
    action_id: &'static str,
    command_path: &'static [&'static str],
    about: &'static str,
    aliases: &'static [&'static str],
    type_id: TypeId,
}

impl RegisteredAction {
    /// Returns the registered action's unique static
    /// [`Action::ID`](nyrui_core::action::Action::ID).
    #[inline]
    #[must_use]
    pub const fn action_id(&self) -> &'static str {
        self.action_id
    }

    /// Returns the registered action's [`CliAction::COMMAND_PATH`].
    #[inline]
    #[must_use]
    pub const fn command_path(&self) -> &'static [&'static str] {
        self.command_path
    }

    /// Returns the registered action's [`CliAction::ABOUT`] description.
    #[inline]
    #[must_use]
    pub const fn about(&self) -> &'static str {
        self.about
    }

    /// Returns the registered action's [`CliAction::ALIASES`].
    #[inline]
    #[must_use]
    pub const fn aliases(&self) -> &'static [&'static str] {
        self.aliases
    }

    /// Returns `true` if this entry corresponds to the concrete [`CliAction`] type `A`.
    #[inline]
    #[must_use]
    pub fn is_action<A: CliAction>(&self) -> bool {
        self.type_id == TypeId::of::<A>() && self.action_id == A::ID
    }
}

/// Internal dyn-compatible output wrapper allowing async action execution to complete
/// without holding any `io::Write` handle across `.await` points.
pub(crate) trait ErasedCliOutput: Send {
    fn write_with(&self, formatter: OutputFormatter, writer: &mut dyn io::Write) -> io::Result<()>;
}

impl<T: CliOutput + Send> ErasedCliOutput for T {
    fn write_with(&self, formatter: OutputFormatter, writer: &mut dyn io::Write) -> io::Result<()> {
        formatter.write_output(self, writer)
    }
}

type CliExecuteFn = for<'a> fn(
    &'a AppContext,
    &'a clap::ArgMatches,
) -> BoxFuture<'a, Result<Box<dyn ErasedCliOutput>, AppError>>;

fn execute_erased<'a, A: CliAction>(
    ctx: &'a AppContext,
    matches: &'a clap::ArgMatches,
) -> BoxFuture<'a, Result<Box<dyn ErasedCliOutput>, AppError>> {
    Box::pin(async move {
        let input = <A::Input as FromArgMatches>::from_arg_matches(matches)
            .map_err(|err| AppError::usage(err.to_string()))?;
        let output = ActionDispatcher::dispatch::<A>(ctx, input).await?;
        Ok(Box::new(output) as Box<dyn ErasedCliOutput>)
    })
}

/// Result of resolving a parsed root [`clap::ArgMatches`] against a [`CliRegistry`].
///
/// Bundles the matched [`RegisteredAction`] metadata, parsed [`GlobalOptions`], and the
/// leaf subcommand's [`clap::ArgMatches`] ready for [`FromArgMatches`] extraction.
pub struct ResolvedMatch<'a, 'm> {
    action: &'a RegisteredAction,
    global: GlobalOptions,
    matches: &'m clap::ArgMatches,
    execute: CliExecuteFn,
}

impl fmt::Debug for ResolvedMatch<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedMatch")
            .field("action", &self.action)
            .field("global", &self.global)
            .field("matches", &self.matches)
            .finish_non_exhaustive()
    }
}

impl<'a, 'm> ResolvedMatch<'a, 'm> {
    /// Returns metadata for the matched [`CliAction`].
    #[inline]
    #[must_use]
    pub const fn action(&self) -> &'a RegisteredAction {
        self.action
    }

    /// Returns the matched action's static [`Action::ID`](nyrui_core::action::Action::ID).
    #[inline]
    #[must_use]
    pub const fn action_id(&self) -> &'static str {
        self.action.action_id()
    }

    /// Returns the [`GlobalOptions`] (`--format`, `--quiet`) parsed from the root command.
    #[inline]
    #[must_use]
    pub const fn global(&self) -> GlobalOptions {
        self.global
    }

    /// Returns the leaf subcommand's [`clap::ArgMatches`].
    #[inline]
    #[must_use]
    pub const fn matches(&self) -> &'m clap::ArgMatches {
        self.matches
    }

    /// Returns `true` if this match corresponds to the concrete [`CliAction`] type `A`.
    #[inline]
    #[must_use]
    pub fn is_action<A: CliAction>(&self) -> bool {
        self.action.is_action::<A>()
    }

    /// Parses the leaf subcommand's [`clap::ArgMatches`] into `I` via [`FromArgMatches`].
    pub fn parse_input<I: FromArgMatches>(&self) -> Result<I, clap::Error> {
        I::from_arg_matches(self.matches)
    }

    /// If this match corresponds to action `A`, parses the leaf subcommand's
    /// [`clap::ArgMatches`] into `A::Input` via [`FromArgMatches`]; otherwise returns `None`.
    pub fn try_parse_action<A: CliAction>(&self) -> Option<Result<A::Input, clap::Error>> {
        if self.is_action::<A>() {
            Some(<A::Input as FromArgMatches>::from_arg_matches(self.matches))
        } else {
            None
        }
    }

    /// Parses the leaf arguments, runs [`Validate`](nyrui_core::action::Validate) and
    /// [`Action::execute`](nyrui_core::action::Action::execute) via [`ActionDispatcher`],
    /// and returns the type-erased [`CliOutput`].
    pub(crate) fn execute<'b>(
        &'b self,
        ctx: &'b AppContext,
    ) -> BoxFuture<'b, Result<Box<dyn ErasedCliOutput>, AppError>> {
        (self.execute)(ctx, self.matches)
    }
}

struct LeafNode {
    metadata: RegisteredAction,
    augment_args: fn(clap::Command) -> clap::Command,
    execute: CliExecuteFn,
}

impl fmt::Debug for LeafNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LeafNode")
            .field("metadata", &self.metadata)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct GroupNode {
    about: Option<&'static str>,
    aliases: Vec<&'static str>,
    /// Deterministic alphabetical subcommand map.
    children: BTreeMap<&'static str, CommandNode>,
    /// Maps each sibling alias at this tree level to its owning canonical command name.
    alias_map: BTreeMap<&'static str, &'static str>,
}

#[derive(Debug)]
enum CommandNode {
    Group(GroupNode),
    Leaf(LeafNode),
}

/// Registry of [`CliAction`]s that dynamically assembles nested [`clap::Command`] trees
/// (**RFC-0002 §4.3**).
///
/// Supports arbitrary command nesting (`&["list"]`, `&["identity", "create"]`,
/// `&["identity", "key", "rotate"]`), command `ABOUT` descriptions, visible `ALIASES`,
/// optional intermediate group descriptions/aliases, and automatic attachment of global
/// `--format <table|plain|json>` and `--quiet` options.
///
/// # Example
///
/// ```rust
/// use clap::Args;
/// use nyrui_cli::{CliAction, CliOutput, CliRegistry, OutputFormat};
/// use nyrui_core::action::{Action, AppContext, AppError, BoxFuture, Validate, ValidationErrors};
/// use serde::Serialize;
/// use std::io;
///
/// #[derive(Clone, Debug, PartialEq, Args)]
/// struct CreateArgs {
///     #[arg(long)]
///     name: String,
/// }
///
/// impl Validate for CreateArgs {
///     fn validate(&self) -> Result<(), ValidationErrors> {
///         Ok(())
///     }
/// }
///
/// #[derive(Serialize)]
/// struct Created(String);
///
/// impl CliOutput for Created {
///     fn write_table(&self, w: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(w, "{}", self.0)
///     }
///     fn write_plain(&self, w: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(w, "{}", self.0)
///     }
/// }
///
/// struct CreateIdentity;
///
/// impl Action for CreateIdentity {
///     const ID: &'static str = "identity.create";
///     type Input = CreateArgs;
///     type Output = Created;
///
///     fn execute<'a>(
///         _ctx: &'a AppContext,
///         input: Self::Input,
///     ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
///         Box::pin(async move { Ok(Created(input.name)) })
///     }
/// }
///
/// impl CliAction for CreateIdentity {
///     const COMMAND_PATH: &'static [&'static str] = &["identity", "create"];
///     const ABOUT: &'static str = "Create a new identity";
///     const ALIASES: &'static [&'static str] = &["new"];
/// }
///
/// let mut registry = CliRegistry::new();
/// registry
///     .register::<CreateIdentity>()
///     .expect("valid CLI action");
///
/// let cmd = registry.build_command("nysh");
/// let matches = cmd
///     .try_get_matches_from(["nysh", "identity", "new", "--name", "work", "--format", "json"])
///     .expect("valid CLI invocation");
///
/// let resolved = registry
///     .resolve_matches(&matches)
///     .expect("global options valid")
///     .expect("matched leaf command");
///
/// assert_eq!(resolved.action_id(), CreateIdentity::ID);
/// assert_eq!(resolved.global().format, Some(OutputFormat::Json));
/// assert!(!resolved.global().quiet);
///
/// let input: CreateArgs = resolved.parse_input().expect("parse input");
/// assert_eq!(input, CreateArgs { name: "work".to_owned() });
/// ```
#[derive(Debug, Default)]
pub struct CliRegistry {
    root: GroupNode,
    action_ids: BTreeSet<&'static str>,
}

impl CliRegistry {
    /// Creates an empty [`CliRegistry`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`CliAction`] into the nested command tree.
    ///
    /// Intermediate command groups along `A::COMMAND_PATH` are created automatically.
    /// Validation runs before mutating the registry, so a failed registration leaves the
    /// registry unchanged.
    ///
    /// # Errors
    ///
    /// Returns a [`RegistryError`] if `A::ID` is empty or duplicated, `A::COMMAND_PATH` is
    /// empty or contains invalid segments, `A::ALIASES` contains invalid or colliding aliases,
    /// or the path conflicts with an existing command or group.
    pub fn register<A: CliAction>(&mut self) -> Result<&mut Self, RegistryError> {
        if A::ID.is_empty() {
            return Err(RegistryError::EmptyActionId);
        }
        if self.action_ids.contains(A::ID) {
            return Err(RegistryError::DuplicateActionId { id: A::ID });
        }

        let path = A::COMMAND_PATH;
        validate_path(path)?;

        let Some((&leaf_name, parent_segments)) = path.split_last() else {
            return Err(RegistryError::EmptyCommandPath);
        };

        validate_aliases(path, leaf_name, A::ALIASES)?;

        // Phase 1: Read-only conflict validation before any mutation.
        if let Some(parent_group) = validate_parent_chain(&self.root, parent_segments)? {
            if let Some(existing) = parent_group.children.get(leaf_name) {
                return match existing {
                    CommandNode::Leaf(_) => Err(RegistryError::DuplicateCommandPath {
                        path: path.to_vec(),
                    }),
                    CommandNode::Group(_) => Err(RegistryError::PathConflict {
                        path: path.to_vec(),
                        existing_is_group: true,
                    }),
                };
            }
            if let Some(&owner) = parent_group.alias_map.get(leaf_name) {
                return Err(RegistryError::AliasConflict {
                    parent_path: parent_segments.to_vec(),
                    name: leaf_name,
                    conflicts_with: owner,
                });
            }
            for &alias in A::ALIASES {
                if parent_group.children.contains_key(alias) {
                    return Err(RegistryError::AliasConflict {
                        parent_path: parent_segments.to_vec(),
                        name: alias,
                        conflicts_with: alias,
                    });
                }
                if let Some(&owner) = parent_group.alias_map.get(alias) {
                    return Err(RegistryError::AliasConflict {
                        parent_path: parent_segments.to_vec(),
                        name: alias,
                        conflicts_with: owner,
                    });
                }
            }
        }

        // Phase 2: All validations succeeded; mutate atomically.
        let parent_group = ensure_group_mut(&mut self.root, parent_segments);
        parent_group.children.insert(
            leaf_name,
            CommandNode::Leaf(LeafNode {
                metadata: RegisteredAction {
                    action_id: A::ID,
                    command_path: A::COMMAND_PATH,
                    about: A::ABOUT,
                    aliases: A::ALIASES,
                    type_id: TypeId::of::<A>(),
                },
                augment_args: <A::Input as Args>::augment_args,
                execute: execute_erased::<A>,
            }),
        );
        for &alias in A::ALIASES {
            parent_group.alias_map.insert(alias, leaf_name);
        }
        self.action_ids.insert(A::ID);

        Ok(self)
    }

    /// Sets the `--help` description for an intermediate command group at `path`
    /// (for example `&["identity"]`), creating missing intermediate groups if needed.
    ///
    /// May be called either before or after registering leaf [`CliAction`]s under `path`.
    ///
    /// # Errors
    ///
    /// Returns a [`RegistryError`] if `path` is empty, contains invalid segments, or
    /// conflicts with an existing leaf command or sibling alias.
    pub fn set_group_about(
        &mut self,
        path: &'static [&'static str],
        about: &'static str,
    ) -> Result<&mut Self, RegistryError> {
        validate_path(path)?;
        let _ = validate_parent_chain(&self.root, path)?;
        let group = ensure_group_mut(&mut self.root, path);
        group.about = Some(about);
        Ok(self)
    }

    /// Sets visible aliases for an intermediate command group at `path`
    /// (for example `&["identity"]` with `&["id"]`), creating missing intermediate groups if
    /// needed.
    ///
    /// Replacing aliases on an existing group clears its previously registered aliases first.
    ///
    /// # Errors
    ///
    /// Returns a [`RegistryError`] if `path` or any alias is invalid, or if any name/alias
    /// collides with a leaf command or sibling command/alias.
    pub fn set_group_aliases(
        &mut self,
        path: &'static [&'static str],
        aliases: &'static [&'static str],
    ) -> Result<&mut Self, RegistryError> {
        validate_path(path)?;
        let Some((&group_name, parent_segments)) = path.split_last() else {
            return Err(RegistryError::EmptyCommandPath);
        };
        validate_aliases(path, group_name, aliases)?;

        // Phase 1: Validate parent chain and target group without mutating.
        if let Some(parent_group) = validate_parent_chain(&self.root, parent_segments)? {
            if let Some(CommandNode::Leaf(_)) = parent_group.children.get(group_name) {
                return Err(RegistryError::PathConflict {
                    path: path.to_vec(),
                    existing_is_group: false,
                });
            }
            if let Some(&owner) = parent_group.alias_map.get(group_name) {
                return Err(RegistryError::AliasConflict {
                    parent_path: parent_segments.to_vec(),
                    name: group_name,
                    conflicts_with: owner,
                });
            }
            for &alias in aliases {
                if parent_group.children.contains_key(alias) {
                    return Err(RegistryError::AliasConflict {
                        parent_path: parent_segments.to_vec(),
                        name: alias,
                        conflicts_with: alias,
                    });
                }
                if let Some(&owner) = parent_group.alias_map.get(alias)
                    && owner != group_name
                {
                    return Err(RegistryError::AliasConflict {
                        parent_path: parent_segments.to_vec(),
                        name: alias,
                        conflicts_with: owner,
                    });
                }
            }
        }

        // Phase 2: Mutate parent alias map and target group.
        let parent_group = ensure_group_mut(&mut self.root, parent_segments);
        parent_group
            .alias_map
            .retain(|_, owner| *owner != group_name);
        let group = match parent_group
            .children
            .entry(group_name)
            .or_insert_with(|| CommandNode::Group(GroupNode::default()))
        {
            CommandNode::Group(group) => group,
            CommandNode::Leaf(_) => {
                unreachable!("validated above that `{group_name}` is not a leaf command")
            }
        };
        group.aliases = aliases.to_vec();
        for &alias in aliases {
            parent_group.alias_map.insert(alias, group_name);
        }

        Ok(self)
    }

    /// Returns the number of registered leaf [`CliAction`]s.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.action_ids.len()
    }

    /// Returns `true` if no [`CliAction`]s have been registered.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.action_ids.is_empty()
    }

    /// Returns `true` if an action with the given [`Action::ID`](nyrui_core::action::Action::ID)
    /// is registered.
    #[inline]
    #[must_use]
    pub fn contains_action_id(&self, id: &str) -> bool {
        self.action_ids.contains(id)
    }

    /// Looks up a registered leaf action by its canonical command path
    /// (for example `&["identity", "create"]`).
    #[must_use]
    pub fn get_by_path(&self, path: &[&str]) -> Option<&RegisteredAction> {
        let (&leaf_name, parent_segments) = path.split_last()?;
        let mut group = &self.root;
        for &segment in parent_segments {
            match group.children.get(segment)? {
                CommandNode::Group(child_group) => group = child_group,
                CommandNode::Leaf(_) => return None,
            }
        }
        match group.children.get(leaf_name)? {
            CommandNode::Leaf(leaf) => Some(&leaf.metadata),
            CommandNode::Group(_) => None,
        }
    }

    /// Returns metadata for all registered leaf actions in deterministic lexicographical
    /// command-path order.
    #[must_use]
    pub fn actions(&self) -> Vec<&RegisteredAction> {
        let mut out = Vec::with_capacity(self.action_ids.len());
        collect_actions(&self.root, &mut out);
        out
    }

    /// Builds a new root [`clap::Command`] named `name` with global `--format` / `--quiet`
    /// options and the full nested subcommand tree attached (**RFC-0002 §4.3**).
    ///
    /// The root command does **not** set `subcommand_required(true)` by default so dual-mode
    /// applications (**RFC-0002 §6.2**) can detect bare invocations (no subcommand) and fall
    /// through into interactive TUI mode. Intermediate command groups always require a
    /// subcommand.
    #[must_use]
    pub fn build_command(&self, name: impl Into<clap::builder::Str>) -> clap::Command {
        self.augment_command(clap::Command::new(name))
    }

    /// Attaches global `--format` / `--quiet` options and all registered nested subcommands
    /// onto an existing root [`clap::Command`].
    #[must_use]
    pub fn augment_command(&self, root: clap::Command) -> clap::Command {
        let existing_about = root.get_about().cloned();
        let existing_long_about = root.get_long_about().cloned();
        let mut cmd = GlobalOptions::augment_args(root);
        cmd = match existing_about {
            Some(about) => cmd.about(about),
            None => cmd.about(None),
        };
        cmd = match existing_long_about {
            Some(long_about) => cmd.long_about(long_about),
            None => cmd.long_about(None),
        };
        for (&name, node) in &self.root.children {
            cmd = cmd.subcommand(build_command_node(name, node));
        }
        cmd
    }

    /// Resolves parsed root [`clap::ArgMatches`] down to the matched leaf [`CliAction`]
    /// and its leaf-level [`clap::ArgMatches`].
    ///
    /// Returns:
    /// - `Ok(Some(resolved))` when a registered leaf subcommand was matched.
    /// - `Ok(None)` when no registered subcommand was invoked (for example a bare binary
    ///   invocation destined for interactive TUI mode).
    /// - `Err(err)` if extracting [`GlobalOptions`] from `matches` failed.
    pub fn resolve_matches<'a, 'm>(
        &'a self,
        matches: &'m clap::ArgMatches,
    ) -> Result<Option<ResolvedMatch<'a, 'm>>, clap::Error> {
        let mut current_group = &self.root;
        let mut current_matches = matches;

        while let Some((sub_name, sub_matches)) = current_matches.subcommand() {
            match current_group.children.get(sub_name) {
                Some(CommandNode::Leaf(leaf)) => {
                    let global = GlobalOptions::from_arg_matches(matches)?;
                    return Ok(Some(ResolvedMatch {
                        action: &leaf.metadata,
                        global,
                        matches: sub_matches,
                        execute: leaf.execute,
                    }));
                }
                Some(CommandNode::Group(group)) => {
                    current_group = group;
                    current_matches = sub_matches;
                }
                None => return Ok(None),
            }
        }

        Ok(None)
    }
}

fn is_valid_token(token: &str) -> bool {
    !token.is_empty() && !token.chars().any(char::is_whitespace)
}

fn validate_path(path: &'static [&'static str]) -> Result<(), RegistryError> {
    if path.is_empty() {
        return Err(RegistryError::EmptyCommandPath);
    }
    for &segment in path {
        if !is_valid_token(segment) {
            return Err(RegistryError::InvalidSegment { segment });
        }
    }
    Ok(())
}

fn validate_aliases(
    path: &'static [&'static str],
    canonical_name: &'static str,
    aliases: &'static [&'static str],
) -> Result<(), RegistryError> {
    let mut seen = BTreeSet::new();
    for &alias in aliases {
        if !is_valid_token(alias) {
            return Err(RegistryError::InvalidAlias { alias });
        }
        if alias == canonical_name || !seen.insert(alias) {
            return Err(RegistryError::DuplicateAlias {
                path: path.to_vec(),
                alias,
            });
        }
    }
    Ok(())
}

/// Walks `segments` read-only from `root`, verifying that no segment collides with an
/// existing leaf command or sibling alias.
///
/// Returns `Ok(Some(group))` if all `segments` already exist as groups, or `Ok(None)` as
/// soon as a non-existent segment is encountered (meaning the remaining suffix is new).
fn validate_parent_chain<'a>(
    root: &'a GroupNode,
    segments: &[&'static str],
) -> Result<Option<&'a GroupNode>, RegistryError> {
    let mut current = root;
    for (idx, &segment) in segments.iter().enumerate() {
        if let Some(&owner) = current.alias_map.get(segment) {
            return Err(RegistryError::AliasConflict {
                parent_path: segments[..idx].to_vec(),
                name: segment,
                conflicts_with: owner,
            });
        }
        match current.children.get(segment) {
            Some(CommandNode::Group(child_group)) => current = child_group,
            Some(CommandNode::Leaf(_)) => {
                return Err(RegistryError::PathConflict {
                    path: segments[..=idx].to_vec(),
                    existing_is_group: false,
                });
            }
            None => return Ok(None),
        }
    }
    Ok(Some(current))
}

/// Ensures every group along `segments` exists and returns a mutable reference to the final
/// [`GroupNode`]. Caller must have already validated the chain with [`validate_parent_chain`].
fn ensure_group_mut<'a>(root: &'a mut GroupNode, segments: &[&'static str]) -> &'a mut GroupNode {
    let mut current = root;
    for &segment in segments {
        current = match current
            .children
            .entry(segment)
            .or_insert_with(|| CommandNode::Group(GroupNode::default()))
        {
            CommandNode::Group(group) => group,
            CommandNode::Leaf(_) => {
                unreachable!("caller validated that `{segment}` is not a leaf command")
            }
        };
    }
    current
}

fn collect_actions<'a>(group: &'a GroupNode, out: &mut Vec<&'a RegisteredAction>) {
    for node in group.children.values() {
        match node {
            CommandNode::Leaf(leaf) => out.push(&leaf.metadata),
            CommandNode::Group(child_group) => collect_actions(child_group, out),
        }
    }
}

fn build_command_node(name: &'static str, node: &CommandNode) -> clap::Command {
    match node {
        CommandNode::Leaf(leaf) => {
            let mut cmd = (leaf.augment_args)(clap::Command::new(name));
            if !leaf.metadata.about.is_empty() {
                cmd = cmd.about(leaf.metadata.about);
            }
            if !leaf.metadata.aliases.is_empty() {
                cmd = cmd.visible_aliases(leaf.metadata.aliases.iter().copied());
            }
            cmd
        }
        CommandNode::Group(group) => {
            let mut cmd = clap::Command::new(name)
                .subcommand_required(true)
                .arg_required_else_help(true);
            if let Some(about) = group.about
                && !about.is_empty()
            {
                cmd = cmd.about(about);
            }
            if !group.aliases.is_empty() {
                cmd = cmd.visible_aliases(group.aliases.iter().copied());
            }
            for (&child_name, child_node) in &group.children {
                cmd = cmd.subcommand(build_command_node(child_name, child_node));
            }
            cmd
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::CliOutput;
    use nyrui_core::action::{Action, AppContext, AppError, BoxFuture, Validate, ValidationErrors};
    use serde::Serialize;
    use std::io;

    #[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
    struct PingArgs {
        #[arg(long, default_value_t = 1)]
        count: u32,
    }

    impl Validate for PingArgs {
        fn validate(&self) -> Result<(), ValidationErrors> {
            Ok(())
        }
    }

    #[derive(Serialize)]
    struct Pong(u32);

    impl CliOutput for Pong {
        fn write_table(&self, w: &mut dyn io::Write) -> io::Result<()> {
            writeln!(w, "{}", self.0)
        }

        fn write_plain(&self, w: &mut dyn io::Write) -> io::Result<()> {
            writeln!(w, "{}", self.0)
        }
    }

    struct Ping;

    impl Action for Ping {
        const ID: &'static str = "net.ping";
        type Input = PingArgs;
        type Output = Pong;

        fn execute<'a>(
            _ctx: &'a AppContext,
            input: Self::Input,
        ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
            Box::pin(async move { Ok(Pong(input.count)) })
        }
    }

    impl CliAction for Ping {
        const COMMAND_PATH: &'static [&'static str] = &["net", "ping"];
        const ABOUT: &'static str = "Ping remote host";
        const ALIASES: &'static [&'static str] = &["p"];
    }

    #[test]
    fn augment_command_preserves_caller_metadata() {
        let mut registry = CliRegistry::new();
        registry.register::<Ping>().expect("register ping");

        let base = clap::Command::new("custom-cli")
            .version("2.3.4")
            .about("Custom CLI description");
        let cmd = registry.augment_command(base);
        cmd.clone().debug_assert();

        assert_eq!(cmd.get_name(), "custom-cli");
        assert_eq!(cmd.get_version(), Some("2.3.4"));

        let matches = cmd
            .try_get_matches_from(["custom-cli", "net", "p", "--count", "3", "--quiet"])
            .expect("valid args");
        let resolved = registry
            .resolve_matches(&matches)
            .expect("global opts")
            .expect("matched ping");

        assert_eq!(resolved.action_id(), "net.ping");
        assert!(resolved.global().quiet);
        assert_eq!(
            resolved.parse_input::<PingArgs>().expect("FromArgMatches"),
            PingArgs { count: 3 }
        );
    }

    #[test]
    fn registry_error_display_messages_are_non_empty() {
        let errors = [
            RegistryError::EmptyActionId,
            RegistryError::DuplicateActionId { id: "a.b" },
            RegistryError::EmptyCommandPath,
            RegistryError::InvalidSegment { segment: "bad seg" },
            RegistryError::InvalidAlias { alias: "" },
            RegistryError::DuplicateAlias {
                path: vec!["identity", "create"],
                alias: "new",
            },
            RegistryError::DuplicateCommandPath {
                path: vec!["identity", "create"],
            },
            RegistryError::PathConflict {
                path: vec!["identity"],
                existing_is_group: true,
            },
            RegistryError::PathConflict {
                path: vec!["list"],
                existing_is_group: false,
            },
            RegistryError::AliasConflict {
                parent_path: vec![],
                name: "ls",
                conflicts_with: "list",
            },
            RegistryError::AliasConflict {
                parent_path: vec!["identity"],
                name: "rm",
                conflicts_with: "delete",
            },
        ];

        for err in errors {
            let text = err.to_string();
            assert!(!text.is_empty(), "empty display for {err:?}");
        }
    }
}
