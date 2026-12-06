//! End-to-end: scaffold -> lint clean -> ingest (SHA cache) -> query -> graph.

use std::path::PathBuf;
use std::process::Command;

use kn::graph::export_html;
use kn::ingest::ingest;
use kn::lint::run_lint;
use kn::query::search;
use kn::scaffold::init_vault;
use kn::vault::Vault;

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("kn-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("scratch");
    path
}

fn kn_bin() -> PathBuf {
    // Cargo guarantees this path for integration tests. Deriving it from current_exe()
    // only works when `target/debug/kn` already exists from an earlier build — which is
    // exactly the kind of non-hermetic test that passes locally and fails on CI.
    PathBuf::from(env!("CARGO_BIN_EXE_kn"))
}

#[test]
fn scaffold_lints_clean() {
    let tmp = scratch("scaffold");
    let vault = tmp.join("vault");
    let report = init_vault(&vault, Some("Test Vault")).expect("init");
    assert!(report.created.contains(&"index.md".to_string()));

    let lint = run_lint(&vault, false).expect("lint");
    assert!(lint.is_healthy, "conformance: {:?}", lint.conformance_errors);
    assert_eq!(lint.bundle_okf_version.as_deref(), Some("0.3"));
    assert!(lint.orphan_notes.is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn scaffold_is_idempotent() {
    let tmp = scratch("idempotent");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let again = init_vault(&vault, None).expect("reinit");
    assert!(again.created.is_empty());
    assert!(!again.skipped.is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ingest_caches_by_sha256() {
    let tmp = scratch("ingest");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let source = tmp.join("meeting-notes.md");
    std::fs::write(&source, "# Design Review\n\nWe chose partitioned tables.\n").expect("write");

    let first = ingest(&source, &vault, false).expect("ingest");
    assert_eq!(first.written.len(), 1);
    assert_eq!(first.written[0].raw, "raw/Design Review.md");

    let second = ingest(&source, &vault, false).expect("ingest");
    assert!(second.written.is_empty());
    assert_eq!(second.cached.len(), 1);

    let forced = ingest(&source, &vault, true).expect("ingest");
    assert_eq!(forced.written.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ingest_rejects_unsupported_types() {
    let tmp = scratch("unsupported");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let source = tmp.join("deck.pptx");
    std::fs::write(&source, b"PK\x03\x04binary").expect("write");
    let error = ingest(&source, &vault, false).expect_err("must reject");
    assert!(error.contains("Unsupported source type"), "{error}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ingest_does_not_break_lint() {
    let tmp = scratch("ingest-lint");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let source = tmp.join("note.txt");
    std::fs::write(&source, "Plain text evidence.\n").expect("write");
    ingest(&source, &vault, false).expect("ingest");
    let lint = run_lint(&vault, false).expect("lint");
    assert!(lint.is_healthy, "{:?}", lint.conformance_errors);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn query_ranks_and_excludes_absent_terms() {
    let tmp = scratch("query");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    std::fs::write(
        vault.join("wiki/concepts/Partition Pruning.md"),
        "---\ntitle: Partition Pruning\ntype: concept\ndescription: Skip unneeded partitions.\ntags:\n  - bigquery/pruning\n---\n\n# Partition Pruning\n\nPartition pruning skips partitions a query cannot touch.\n",
    )
    .expect("write");

    let loaded = Vault::load(&vault).expect("load");
    let hits = search(&loaded, "partition pruning", 10);
    assert!(!hits.is_empty(), "expected a hit");
    assert_eq!(hits[0].path, "wiki/concepts/Partition Pruning.md");
    assert!(search(&loaded, "zebra", 10).is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn graph_export_is_self_contained() {
    let tmp = scratch("graph");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let out = tmp.join("graph.html");
    let report = export_html(&vault, &out).expect("export");
    let html = std::fs::read_to_string(&out).expect("read");
    assert!(html.starts_with("<!doctype html>"));
    assert!(!html.contains("https://"), "no external requests allowed");
    assert!(!html.contains("http://"), "no external requests allowed");
    assert!(html.contains("const DATA ="));
    assert_eq!(report.nodes, Vault::load(&vault).expect("load").notes.len());
    let _ = std::fs::remove_dir_all(&tmp);
}

// ------------------------------------------------------------------------- //
// CLI contract: 0 healthy, 1 findings, 2 usage/IO error
// ------------------------------------------------------------------------- //
fn run(args: &[&str]) -> i32 {
    let output = Command::new(kn_bin())
        .args(args)
        .output()
        .expect("spawn kn");
    output.status.code().unwrap_or(-1)
}

#[test]
fn cli_lint_exit_codes() {
    let tmp = scratch("cli");
    let vault = tmp.join("vault");
    let vault_str = vault.to_string_lossy().into_owned();

    assert_eq!(run(&["init", &vault_str]), 0);
    assert_eq!(run(&["lint", "--vault", &vault_str, "--json"]), 0);

    let orphan = vault.join("wiki/concepts/Orphan.md");
    std::fs::write(&orphan, "---\ntitle: Orphan\ntype: concept\n---\n\n# Orphan\n").expect("write");
    assert_eq!(run(&["lint", "--vault", &vault_str, "--json"]), 0);
    assert_eq!(run(&["lint", "--vault", &vault_str, "--strict", "--json"]), 1);

    std::fs::write(&orphan, "# no frontmatter\n").expect("write");
    assert_eq!(run(&["lint", "--vault", &vault_str, "--json"]), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_missing_vault_is_exit_2() {
    let tmp = scratch("cli-missing");
    let missing = tmp.join("nope");
    assert_eq!(
        run(&["query", "anything", "--vault", &missing.to_string_lossy()]),
        2
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_lint_missing_vault_is_exit_2() {
    // Regression: this used to print "healthy · 0 md files" and exit 0, because lint was
    // the only command that skipped the vault-existence guard.
    let tmp = scratch("cli-lint-missing");
    let missing = tmp.join("definitely-not-a-vault");
    let missing_str = missing.to_string_lossy().into_owned();
    assert_eq!(run(&["lint", "--vault", &missing_str]), 2);
    assert_eq!(run(&["lint", "--vault", &missing_str, "--json"]), 2);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn vault_load_rejects_non_vault_path() {
    let tmp = scratch("load-missing");
    let missing = tmp.join("nope");
    assert!(Vault::load(&missing).is_err(), "library must not load a non-vault");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_query_exit_code_without_hits() {
    let tmp = scratch("cli-query");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    assert_eq!(
        run(&["query", "nothingmatchesthis", "--vault", &vault.to_string_lossy()]),
        1
    );
    assert_eq!(run(&["--version"]), 0);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_json_report_is_parseable() {
    let tmp = scratch("cli-json");
    let vault = tmp.join("vault");
    init_vault(&vault, None).expect("init");
    let output = Command::new(kn_bin())
        .args(["lint", "--vault", &vault.to_string_lossy(), "--json"])
        .output()
        .expect("spawn");
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let parsed = kn::json::parse(&text).expect("parse report");
    assert_eq!(
        parsed.get("is_healthy").and_then(|v| match v {
            kn::json::J::Bool(b) => Some(*b),
            _ => None,
        }),
        Some(true)
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
