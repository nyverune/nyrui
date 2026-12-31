//! Layered TOML application configuration loader (global `.config` + project/working directory).
//!
//! [`ConfigLoader`] discovers and deep-merges TOML configuration files across up to three layers
//! (lowest to highest precedence):
//!
//! 1. **Global user config** (`~/.config/<app>/config.toml`, honoring `$XDG_CONFIG_HOME` on Unix
//!    and `%APPDATA%` on Windows).
//! 2. **Project / working-directory config** (enabled by default): walks upward from the current
//!    working directory (or [`ConfigLoader::start_dir`]) looking for `.<app>.toml` or `<app>.toml`.
//! 3. **Explicit override path** (via [`ConfigLoader::explicit_path`] or an environment variable
//!    configured with [`ConfigLoader::env_var`]).
//!
//! Tables are merged recursively via [`merge_toml_values`], so a project-level `.nyscope.toml`
//! can override individual fields inside `[thresholds]` while still inheriting `[appearance]` and
//! other defaults from `~/.config/nyscope/config.toml`.

use serde::de::DeserializeOwned;
use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Origin layer of a discovered configuration file.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum ConfigLayerKind {
    /// Per-user global configuration under `~/.config/<app>/`.
    Global,
    /// Project-local configuration discovered in the working directory or an ancestor directory.
    Project,
    /// Explicit configuration path supplied by CLI flag or environment variable.
    Explicit,
}

impl fmt::Display for ConfigLayerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Global => f.write_str("global"),
            Self::Project => f.write_str("project"),
            Self::Explicit => f.write_str("explicit"),
        }
    }
}

/// Record of a single TOML configuration file loaded and merged into a [`LoadedConfig`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigSource {
    /// Layer precedence category.
    pub kind: ConfigLayerKind,
    /// Filesystem path of the loaded TOML file.
    pub path: PathBuf,
}

/// Deserialized configuration value together with provenance of every merged TOML file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadedConfig<T> {
    /// Deserialized, merged configuration struct.
    pub value: T,
    /// Resolved path of the global config file if it existed and was loaded.
    pub global_path: Option<PathBuf>,
    /// Resolved path of the project config file if one was found and loaded.
    pub project_path: Option<PathBuf>,
    /// Resolved path of the explicit override file if one was configured and loaded.
    pub explicit_path: Option<PathBuf>,
    /// Ordered list of all loaded configuration files (from lowest to highest precedence).
    pub sources: Vec<ConfigSource>,
}

impl<T> LoadedConfig<T> {
    /// Returns `true` if at least one TOML file was discovered and loaded.
    #[inline]
    #[must_use]
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }
}

/// Error returned when discovering, reading, merging, or deserializing layered TOML configs.
#[derive(Debug)]
pub enum ConfigError {
    /// Failed to read a configuration file from disk.
    Io {
        /// Path that failed to read.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// Failed to parse TOML syntax in a specific configuration file.
    Parse {
        /// Path containing invalid TOML.
        path: PathBuf,
        /// Underlying TOML syntax error.
        source: toml::de::Error,
    },
    /// Failed to deserialize the merged TOML table into target type `T`.
    Deserialize {
        /// Underlying TOML type/schema deserialization error.
        source: toml::de::Error,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "failed to read config `{}`: {source}", path.display())
            }
            Self::Parse { path, source } => {
                write!(f, "invalid TOML in `{}`: {source}", path.display())
            }
            Self::Deserialize { source } => {
                write!(f, "failed to deserialize merged config: {source}")
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Deserialize { source } => Some(source),
        }
    }
}

/// Recursively merges `overlay` into `base`.
///
/// - When both `base` and `overlay` are [`toml::Value::Table`], keys in `overlay` are merged
///   recursively into `base`, preserving untouched keys from `base`.
/// - For all other value types (scalars, arrays, or mismatched types), `overlay` replaces `base`.
pub fn merge_toml_values(base: &mut toml::Value, overlay: toml::Value) {
    match (base, overlay) {
        (toml::Value::Table(base_map), toml::Value::Table(overlay_map)) => {
            for (key, value) in overlay_map {
                match base_map.get_mut(&key) {
                    Some(existing) => merge_toml_values(existing, value),
                    None => {
                        base_map.insert(key, value);
                    }
                }
            }
        }
        (base_slot, replacement) => {
            *base_slot = replacement;
        }
    }
}

/// Builder for discovering and loading layered global + project TOML configuration files.
///
/// By default, `ConfigLoader::new("mytool")` checks:
/// 1. `~/.config/mytool/config.toml` (global)
/// 2. `.mytool.toml` or `mytool.toml` in the current working directory or any ancestor directory
///    (project-local override)
/// 3. Any explicit path passed via [`ConfigLoader::explicit_path`] or [`ConfigLoader::env_var`].
#[derive(Clone, Debug)]
pub struct ConfigLoader {
    app_name: String,
    global_file_name: String,
    project_file_names: Vec<String>,
    load_global: bool,
    search_project_dir: bool,
    walk_ancestors: bool,
    start_dir: Option<PathBuf>,
    global_dir_override: Option<PathBuf>,
    env_var: Option<String>,
    explicit_path: Option<PathBuf>,
}

impl ConfigLoader {
    /// Creates a new [`ConfigLoader`] for `app_name` with both global `.config` and project-local
    /// directory discovery enabled by default.
    #[must_use]
    pub fn new(app_name: impl Into<String>) -> Self {
        let name = app_name.into();
        let dot_file = format!(".{name}.toml");
        let plain_file = format!("{name}.toml");
        Self {
            app_name: name,
            global_file_name: String::from("config.toml"),
            project_file_names: vec![dot_file, plain_file],
            load_global: true,
            search_project_dir: true,
            walk_ancestors: true,
            start_dir: None,
            global_dir_override: None,
            env_var: None,
            explicit_path: None,
        }
    }

    /// Overrides the global config filename inside `<config_root>/<app_name>/`
    /// (defaults to `"config.toml"`).
    #[must_use]
    pub fn global_file_name(mut self, file_name: impl Into<String>) -> Self {
        self.global_file_name = file_name.into();
        self
    }

    /// Overrides the candidate project-local filenames checked in the working directory and
    /// ancestors (defaults to `[".<app>.toml", "<app>.toml"]`).
    #[must_use]
    pub fn project_file_names<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.project_file_names = names.into_iter().map(Into::into).collect();
        self
    }

    /// Enables or disables loading the global `.config/<app>/config.toml` layer (default `true`).
    #[inline]
    #[must_use]
    pub const fn load_global(mut self, enabled: bool) -> Self {
        self.load_global = enabled;
        self
    }

    /// Enables or disables project-local TOML discovery in the working directory (default `true`).
    #[inline]
    #[must_use]
    pub const fn search_project_dir(mut self, enabled: bool) -> Self {
        self.search_project_dir = enabled;
        self
    }

    /// Controls whether project-local discovery walks up parent directories (default `true`).
    #[inline]
    #[must_use]
    pub const fn walk_ancestors(mut self, enabled: bool) -> Self {
        self.walk_ancestors = enabled;
        self
    }

    /// Sets the starting directory for project-local config discovery (defaults to `env::current_dir()`).
    #[must_use]
    pub fn start_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.start_dir = Some(dir.into());
        self
    }

    /// Overrides the global config directory (useful for isolated tests).
    #[must_use]
    pub fn global_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.global_dir_override = Some(dir.into());
        self
    }

    /// Registers an environment variable (e.g. `"NYSCOPE_CONFIG"`) that specifies an explicit
    /// config file path when set and non-empty.
    #[must_use]
    pub fn env_var(mut self, var: impl Into<String>) -> Self {
        self.env_var = Some(var.into());
        self
    }

    /// Sets an explicit configuration file path (highest precedence layer).
    #[must_use]
    pub fn explicit_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.explicit_path = Some(path.into());
        self
    }

    /// Returns the default global config file path (`~/.config/<app>/config.toml` or override).
    #[must_use]
    pub fn default_global_path(&self) -> PathBuf {
        if let Some(dir) = &self.global_dir_override {
            return dir.join(&self.global_file_name);
        }
        default_user_config_root()
            .join(&self.app_name)
            .join(&self.global_file_name)
    }

    /// Searches the starting directory (and ancestors when `walk_ancestors` is enabled) for the
    /// nearest project-local TOML configuration file.
    #[must_use]
    pub fn discover_project_path(&self) -> Option<PathBuf> {
        if !self.search_project_dir || self.project_file_names.is_empty() {
            return None;
        }
        let start = match &self.start_dir {
            Some(dir) => dir.clone(),
            None => env::current_dir().ok()?,
        };
        let mut current: Option<&Path> = Some(if start.is_file() {
            start.parent().unwrap_or(&start)
        } else {
            &start
        });

        while let Some(dir) = current {
            for candidate_name in &self.project_file_names {
                let candidate = dir.join(candidate_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if !self.walk_ancestors {
                break;
            }
            current = dir.parent();
        }
        None
    }

    /// Resolves the explicit configuration path from [`ConfigLoader::explicit_path`] or
    /// [`ConfigLoader::env_var`], if any.
    #[must_use]
    pub fn resolved_explicit_path(&self) -> Option<PathBuf> {
        if let Some(path) = &self.explicit_path {
            return Some(path.clone());
        }
        if let Some(var) = &self.env_var
            && let Ok(val) = env::var(var)
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(expand_tilde(trimmed));
            }
        }
        None
    }

    /// Loads, deep-merges, and deserializes all discovered TOML configuration layers into `T`.
    ///
    /// - Missing global or project files are skipped cleanly (falling back to `T::default()`).
    /// - If an explicit path was requested via [`ConfigLoader::explicit_path`] or
    ///   [`ConfigLoader::env_var`] and does not exist, returns [`ConfigError::Io`].
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Io`], [`ConfigError::Parse`], or [`ConfigError::Deserialize`] if
    /// reading, parsing, or deserializing any active config layer fails.
    pub fn load<T: DeserializeOwned + Default>(&self) -> Result<LoadedConfig<T>, ConfigError> {
        let mut merged = toml::Value::Table(toml::map::Map::new());
        let mut sources = Vec::new();
        let mut global_path = None;
        let mut project_path = None;
        let mut explicit_path = None;

        // 1. Global user config (~/.config/<app>/config.toml)
        if self.load_global {
            let candidate = self.default_global_path();
            if candidate.is_file() {
                let doc = read_toml_value(&candidate)?;
                merge_toml_values(&mut merged, doc);
                global_path = Some(candidate.clone());
                sources.push(ConfigSource {
                    kind: ConfigLayerKind::Global,
                    path: candidate,
                });
            }
        }

        // 2. Project-local config (.<app>.toml or <app>.toml in cwd/ancestors)
        if let Some(candidate) = self.discover_project_path() {
            // Avoid loading the exact same file twice if cwd happens to be the global config dir.
            let is_duplicate = global_path
                .as_deref()
                .is_some_and(|g| same_file_path(g, &candidate));
            if !is_duplicate {
                let doc = read_toml_value(&candidate)?;
                merge_toml_values(&mut merged, doc);
                project_path = Some(candidate.clone());
                sources.push(ConfigSource {
                    kind: ConfigLayerKind::Project,
                    path: candidate,
                });
            }
        }

        // 3. Explicit override path (must exist if explicitly specified)
        if let Some(candidate) = self.resolved_explicit_path() {
            let doc = read_toml_value(&candidate)?;
            merge_toml_values(&mut merged, doc);
            explicit_path = Some(candidate.clone());
            sources.push(ConfigSource {
                kind: ConfigLayerKind::Explicit,
                path: candidate,
            });
        }

        let value = if sources.is_empty() {
            T::default()
        } else {
            merged
                .try_into::<T>()
                .map_err(|source| ConfigError::Deserialize { source })?
        };

        Ok(LoadedConfig {
            value,
            global_path,
            project_path,
            explicit_path,
            sources,
        })
    }
}

fn read_toml_value(path: &Path) -> Result<toml::Value, ConfigError> {
    let content = fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    toml::from_str::<toml::Value>(&content).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn same_file_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

fn default_user_config_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env::var_os("APPDATA")
            && !appdata.is_empty()
        {
            return PathBuf::from(appdata);
        }
        if let Some(home) = env::var_os("USERPROFILE")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".config");
        }
        PathBuf::from(".config")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg);
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".config");
        }
        PathBuf::from(".config")
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
        && let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"))
    {
        return PathBuf::from(home).join(stripped);
    }
    PathBuf::from(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize)]
    struct SampleThresholds {
        #[serde(default = "default_warn")]
        warn_lines: usize,
        #[serde(default = "default_max")]
        max_lines: usize,
    }

    const fn default_warn() -> usize {
        300
    }
    const fn default_max() -> usize {
        600
    }

    #[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
    struct SampleConfig {
        #[serde(default = "default_theme")]
        theme: String,
        #[serde(default)]
        thresholds: SampleThresholds,
        #[serde(default)]
        exclude: Vec<String>,
    }

    fn default_theme() -> String {
        String::from("nyverune")
    }

    impl Default for SampleConfig {
        fn default() -> Self {
            Self {
                theme: default_theme(),
                thresholds: SampleThresholds {
                    warn_lines: default_warn(),
                    max_lines: default_max(),
                },
                exclude: Vec::new(),
            }
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("nyrui_cfg_{tag}_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn loads_defaults_when_no_files_exist() {
        let root = temp_dir("empty");
        let global = root.join("global");
        let project = root.join("project");
        fs::create_dir_all(&global).expect("global dir");
        fs::create_dir_all(&project).expect("project dir");

        let loaded: LoadedConfig<SampleConfig> = ConfigLoader::new("nyscope")
            .global_dir(&global)
            .start_dir(&project)
            .walk_ancestors(false)
            .load()
            .expect("load defaults");

        assert!(!loaded.has_sources());
        assert_eq!(loaded.value, SampleConfig::default());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deep_merges_global_project_ancestor_and_explicit_layers() {
        let root = temp_dir("layers");
        let global = root.join("global");
        let repo = root.join("repo");
        let nested = repo.join("crates").join("app");
        fs::create_dir_all(&global).expect("global dir");
        fs::create_dir_all(&nested).expect("nested dir");

        // Global config sets theme + warn_lines + exclude
        fs::write(
            global.join("config.toml"),
            r#"
theme = "light"
exclude = ["dist/**"]

[thresholds]
warn_lines = 250
max_lines = 500
"#,
        )
        .expect("write global");

        // Project config in repo root overrides only `thresholds.max_lines` and `exclude`
        fs::write(
            repo.join(".nyscope.toml"),
            r#"
exclude = ["target/**", "generated/**"]

[thresholds]
max_lines = 800
"#,
        )
        .expect("write project");

        let loaded: LoadedConfig<SampleConfig> = ConfigLoader::new("nyscope")
            .global_dir(&global)
            .start_dir(&nested)
            .load()
            .expect("load merged");

        assert_eq!(loaded.sources.len(), 2);
        assert_eq!(loaded.sources[0].kind, ConfigLayerKind::Global);
        assert_eq!(loaded.sources[1].kind, ConfigLayerKind::Project);
        assert_eq!(loaded.project_path, Some(repo.join(".nyscope.toml")));
        // Inherited from global!
        assert_eq!(loaded.value.theme, "light");
        assert_eq!(loaded.value.thresholds.warn_lines, 250);
        // Overridden by project!
        assert_eq!(loaded.value.thresholds.max_lines, 800);
        assert_eq!(loaded.value.exclude, vec!["target/**", "generated/**"]);

        // Explicit path overrides both global and project
        let explicit = root.join("ci-override.toml");
        fs::write(&explicit, "[thresholds]\nmax_lines = 1000\n").expect("write explicit");

        let loaded_explicit: LoadedConfig<SampleConfig> = ConfigLoader::new("nyscope")
            .global_dir(&global)
            .start_dir(&nested)
            .explicit_path(&explicit)
            .load()
            .expect("load explicit");

        assert_eq!(loaded_explicit.sources.len(), 3);
        assert_eq!(loaded_explicit.sources[2].kind, ConfigLayerKind::Explicit);
        assert_eq!(loaded_explicit.value.thresholds.warn_lines, 250);
        assert_eq!(loaded_explicit.value.thresholds.max_lines, 1000);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn errors_when_explicit_path_missing_or_toml_invalid() {
        let root = temp_dir("errors");
        let missing = root.join("does-not-exist.toml");
        let err = ConfigLoader::new("nyscope")
            .load_global(false)
            .search_project_dir(false)
            .explicit_path(&missing)
            .load::<SampleConfig>()
            .expect_err("missing explicit must fail");
        assert!(matches!(err, ConfigError::Io { .. }));

        let bad = root.join(".nyscope.toml");
        fs::write(&bad, "not valid = = =").expect("write bad toml");
        let err = ConfigLoader::new("nyscope")
            .load_global(false)
            .start_dir(&root)
            .walk_ancestors(false)
            .load::<SampleConfig>()
            .expect_err("invalid toml must fail");
        assert!(matches!(err, ConfigError::Parse { .. }));

        let _ = fs::remove_dir_all(&root);
    }
}
