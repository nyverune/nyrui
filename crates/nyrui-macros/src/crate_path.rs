//! Crate path resolution for procedural macro expansions.
//!
//! Supports both direct crate consumers (depending on `nyrui-core`, `nyrui-cli`, and `clap`
//! directly) and facade consumers depending solely on `nyrui` (**RFC-0002 §7**).

use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;
use std::path::Path;
use syn::Ident;
use toml::Table;

/// Resolves the root path to `nyrui-core` (`::nyrui_core` or `::nyrui::nyrui_core`).
pub(crate) fn nyrui_core() -> TokenStream {
    nyrui_core_spanned(Span::call_site())
}

/// Resolves the root path to `nyrui-core` with all emitted tokens anchored to `span`.
pub(crate) fn nyrui_core_spanned(span: Span) -> TokenStream {
    resolve_crate_path("nyrui-core", "nyrui_core", span)
}

/// Resolves the root path to `nyrui-cli` (`::nyrui_cli` or `::nyrui::nyrui_cli`).
pub(crate) fn nyrui_cli() -> TokenStream {
    resolve_crate_path("nyrui-cli", "nyrui_cli", Span::call_site())
}

/// Resolves the root path to `clap` (`::clap` or `::nyrui::clap`).
pub(crate) fn clap() -> TokenStream {
    resolve_crate_path("clap", "clap", Span::call_site())
}

fn resolve_crate_path(target_pkg: &str, facade_reexport: &str, span: Span) -> TokenStream {
    let resolved = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(|dir| Path::new(&dir).join("Cargo.toml"))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|contents| resolve_from_manifest(&contents, target_pkg, facade_reexport, span));

    match resolved {
        Some(tokens) => tokens,
        None => {
            let ident = Ident::new(&target_pkg.replace('-', "_"), span);
            quote_spanned!(span => ::#ident)
        }
    }
}

fn resolve_from_manifest(
    manifest_src: &str,
    target_pkg: &str,
    facade_reexport: &str,
    span: Span,
) -> Option<TokenStream> {
    let manifest: Table = manifest_src.parse().ok()?;

    // 1. Prefer normal runtime dependencies first so `lib`/`bin` targets never emit a path
    //    that only exists in `[dev-dependencies]`.
    if let Some(alias) = find_dep_in_sections(&manifest, target_pkg, &["dependencies"]) {
        let ident = Ident::new(&alias.replace('-', "_"), span);
        return Some(quote_spanned!(span => ::#ident));
    }
    if let Some(facade_alias) = find_dep_in_sections(&manifest, "nyrui", &["dependencies"]) {
        let facade_ident = Ident::new(&facade_alias.replace('-', "_"), span);
        let sub_ident = Ident::new(facade_reexport, span);
        return Some(quote_spanned!(span => ::#facade_ident::#sub_ident));
    }

    // 2. Fall back to dev/build dependencies (used by tests, doctests, and `trybuild`).
    if let Some(alias) = find_dep_in_sections(
        &manifest,
        target_pkg,
        &["dev-dependencies", "build-dependencies"],
    ) {
        let ident = Ident::new(&alias.replace('-', "_"), span);
        return Some(quote_spanned!(span => ::#ident));
    }
    if let Some(facade_alias) = find_dep_in_sections(
        &manifest,
        "nyrui",
        &["dev-dependencies", "build-dependencies"],
    ) {
        let facade_ident = Ident::new(&facade_alias.replace('-', "_"), span);
        let sub_ident = Ident::new(facade_reexport, span);
        return Some(quote_spanned!(span => ::#facade_ident::#sub_ident));
    }

    None
}

fn find_dep_in_sections(manifest: &Table, target_pkg: &str, sections: &[&str]) -> Option<String> {
    for section in sections {
        if let Some(deps) = manifest.get(*section).and_then(toml::Value::as_table)
            && let Some(alias) = find_dep_in_table(deps, target_pkg)
        {
            return Some(alias);
        }
    }

    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for target_cfg in targets.values().filter_map(toml::Value::as_table) {
            for section in sections {
                if let Some(deps) = target_cfg.get(*section).and_then(toml::Value::as_table)
                    && let Some(alias) = find_dep_in_table(deps, target_pkg)
                {
                    return Some(alias);
                }
            }
        }
    }

    None
}

fn find_dep_in_table(deps: &Table, target_pkg: &str) -> Option<String> {
    for (dep_key, spec) in deps {
        let pkg_name = spec
            .as_table()
            .and_then(|table| table.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(dep_key.as_str());
        if pkg_name == target_pkg {
            return Some(dep_key.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::resolve_from_manifest;
    use proc_macro2::Span;

    fn render(manifest: &str, target_pkg: &str, reexport: &str) -> Option<String> {
        resolve_from_manifest(manifest, target_pkg, reexport, Span::call_site())
            .map(|ts| ts.to_string())
    }

    #[test]
    fn resolves_direct_dependencies() {
        let manifest = r#"
[dependencies]
nyrui-core = "0.1"
nyrui-cli = "0.1"
clap = "4.5"
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: nyrui_core")
        );
        assert_eq!(
            render(manifest, "nyrui-cli", "nyrui_cli").as_deref(),
            Some(":: nyrui_cli")
        );
        assert_eq!(render(manifest, "clap", "clap").as_deref(), Some(":: clap"));
    }

    #[test]
    fn resolves_facade_only_dependencies() {
        let manifest = r#"
[dependencies]
nyrui = "0.1"
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: nyrui :: nyrui_core")
        );
        assert_eq!(
            render(manifest, "nyrui-cli", "nyrui_cli").as_deref(),
            Some(":: nyrui :: nyrui_cli")
        );
        assert_eq!(
            render(manifest, "clap", "clap").as_deref(),
            Some(":: nyrui :: clap")
        );
    }

    #[test]
    fn resolves_renamed_facade_and_direct_dependencies() {
        let manifest = r#"
[dependencies]
my-ui = { package = "nyrui", version = "0.1" }
custom-clap = { package = "clap", version = "4.5" }
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: my_ui :: nyrui_core")
        );
        assert_eq!(
            render(manifest, "clap", "clap").as_deref(),
            Some(":: custom_clap")
        );
    }

    #[test]
    fn prefers_normal_facade_dependency_over_dev_dependency() {
        let manifest = r#"
[dependencies]
nyrui = "0.1"

[dev-dependencies]
nyrui-core = "0.1"
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: nyrui :: nyrui_core")
        );
    }

    #[test]
    fn falls_back_to_dev_dependencies() {
        let manifest = r#"
[dev-dependencies]
nyrui-core = "0.1"
nyrui-cli = "0.1"
clap = "4.5"
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: nyrui_core")
        );
        assert_eq!(
            render(manifest, "nyrui-cli", "nyrui_cli").as_deref(),
            Some(":: nyrui_cli")
        );
    }

    #[test]
    fn resolves_target_specific_dependencies() {
        let manifest = r#"
[target.'cfg(unix)'.dependencies]
nyrui = "0.1"
"#;
        assert_eq!(
            render(manifest, "nyrui-core", "nyrui_core").as_deref(),
            Some(":: nyrui :: nyrui_core")
        );
    }
}
