//! kn is a single artifact: it must not need anything outside its own tree, and its docs
//! must not push the reader into another repository. Both are easy to erode by accident,
//! so both are checked.
//!
//! Why this exists: a cross-repository pointer is a claim nobody validates. When the other
//! repository moves, nothing here turns red — the reader just gets a stale instruction.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn kn_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kn"))
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Shipped documentation: what a reader can actually read from this repository alone.
fn shipped_docs() -> Vec<PathBuf> {
    let mut docs: Vec<PathBuf> = vec![manifest_dir().join("README.md")];
    for sub in ["docs", "spec"] {
        let Ok(entries) = std::fs::read_dir(manifest_dir().join(sub)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "md").unwrap_or(false) {
                docs.push(path);
            }
        }
    }
    docs.sort();
    docs
}

/// Split on anything that cannot continue an identifier, then compare whole words — so
/// "ontology" is not mistaken for the name we are looking for.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != '/')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

#[test]
fn docs_do_not_defer_to_another_repository() {
    // Names of sibling products this repository must not depend on, plus the shape of a
    // cross-repository pointer ("see <repo> 仓库的 <file>").
    let foreign_names = ["onto", "erke"];
    let pointer = "仓库的 `";

    let mut offenders: Vec<String> = Vec::new();
    for path in shipped_docs() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let lower_words = words(&text);
        for name in foreign_names {
            if lower_words.iter().any(|word| word == name) {
                offenders.push(format!("{}: names '{name}'", path.display()));
            }
        }
        if text.contains(pointer) {
            offenders.push(format!("{}: points at another repository's file", path.display()));
        }
    }
    assert!(
        offenders.is_empty(),
        "shipped docs must stand alone (NFR-09):\n  {}",
        offenders.join("\n  ")
    );
}

/// Running the engine needs nothing outside this repository and the vault the caller names:
/// no `$HOME` lookups, no sibling project, no network.
#[test]
fn does_not_read_outside_its_own_tree() {
    let sandbox = std::env::temp_dir().join(format!("kn-selfcontained-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sandbox);
    let home = sandbox.join("home");
    let vault = sandbox.join("vault");
    std::fs::create_dir_all(&home).expect("home");

    let isolated = |args: &[&str]| {
        let mut command = Command::new(kn_bin());
        command
            .args(args)
            .env("HOME", &home)
            .env_remove("KN_ROOT")
            .env_remove("KN_MCP_BIN")
            .env_remove("XDG_STATE_HOME")
            .env_remove("XDG_CACHE_HOME")
            .stdin(Stdio::null());
        command.output().expect("spawn kn")
    };

    let vault_str = vault.to_string_lossy().into_owned();
    assert!(isolated(&["init", &vault_str]).status.success(), "init");
    assert!(
        isolated(&["lint", "--vault", &vault_str, "--json"]).status.success(),
        "lint"
    );
    assert!(isolated(&["skill", "list", "--json"]).status.success(), "skill list");
    assert!(
        isolated(&["skill", "get", "kn-lint", "--json"]).status.success(),
        "skill get"
    );

    // Nothing may be left in the sandbox home: the engine reads only what it was told to.
    let home_entries: Vec<String> = std::fs::read_dir(&home)
        .expect("home")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        home_entries.is_empty(),
        "engine wrote into $HOME: {home_entries:?}"
    );

    let _ = std::fs::remove_dir_all(&sandbox);
}

#[test]
fn no_sibling_project_is_required_to_build_or_test() {
    // The manifest must not point at a path dependency; a single artifact cannot need a
    // checkout of something else to compile.
    let manifest: PathBuf = manifest_dir().join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("Cargo.toml");
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("path =") && line.contains("..") {
            panic!("Cargo.toml depends on a path outside this repository: {line}");
        }
    }
    // And the lockfile must only name registry crates (no git/ path sources).
    let lock = std::fs::read_to_string(manifest_dir().join("Cargo.lock")).expect("Cargo.lock");
    assert!(
        !lock.contains("source = \"git+"),
        "Cargo.lock pulls a git dependency; a single artifact should use the registry"
    );
    let _ = Path::new(&manifest);
}
