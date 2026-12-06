//! Lint behaviour: every defect class in the broken fixture must be caught, and named.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kn::lint::run_lint;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn green_vault_is_healthy() {
    let report = run_lint(&fixture("green-vault"), false).expect("lint");
    assert!(report.is_healthy, "green vault should be healthy");
    assert!(report.strict_passed);
}

#[test]
fn green_vault_counts() {
    let report = run_lint(&fixture("green-vault"), false).expect("lint");
    assert_eq!(report.total_markdown_files, 8);
    assert_eq!(report.total_wiki_notes, 3);
}

#[test]
fn green_vault_trust_tiers() {
    // One note is human-verified after generated.at; two are not verified at all.
    let report = run_lint(&fixture("green-vault"), false).expect("lint");
    let expected: BTreeMap<&str, usize> =
        [("unverified", 2), ("machine-confirmed", 0), ("human-reviewed", 1)]
            .into_iter()
            .collect();
    assert_eq!(report.trust_tier_counts, expected);
}

#[test]
fn green_vault_epistemic_edges() {
    // `superseded_by` creates a graph link but is not one of the five typed edge keys.
    let report = run_lint(&fixture("green-vault"), false).expect("lint");
    let expected: BTreeMap<&str, usize> = [
        ("CORROBORATES", 0),
        ("COMPLEMENTS", 1),
        ("EXTENDS", 0),
        ("CONTRADICTS", 0),
        ("SUPERSEDES", 0),
    ]
    .into_iter()
    .collect();
    assert_eq!(report.epistemic_edge_counts, expected);
}

#[test]
fn broken_vault_is_unhealthy() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert!(!report.is_healthy);
    assert!(!report.strict_passed);
}

#[test]
fn broken_wikilink_and_wanted_page() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(report.broken_links.len(), 1);
    assert_eq!(report.broken_links[0].source, "wiki/concepts/Broken Link Note.md");
    assert_eq!(report.broken_links[0].target, "Nonexistent Note");
    assert_eq!(report.wanted_pages[0].target, "Nonexistent Note");
    assert_eq!(report.wanted_pages[0].inbound_count, 1);
}

#[test]
fn table_pipe_invariant() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(report.table_invariant_violations.len(), 1);
    assert!(report.table_invariant_violations[0].snippet.contains("\\|"));
}

#[test]
fn missing_frontmatter() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(
        report.missing_frontmatter,
        vec!["wiki/concepts/No Frontmatter Note.md".to_string()]
    );
}

#[test]
fn unparseable_stale_after_fails_closed() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(report.stale_notes.len(), 1);
    assert_eq!(report.stale_notes[0].file, "wiki/concepts/Stale Note.md");
    assert_eq!(report.stale_notes[0].stale_after, "next tuesday");
}

#[test]
fn stale_verification_flagged() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(
        report.stale_verification_notes,
        vec!["wiki/concepts/Stale Note.md".to_string()]
    );
}

#[test]
fn dangling_footnote() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(report.dangling_footnotes.len(), 1);
    assert_eq!(report.dangling_footnotes[0].file, "wiki/concepts/Footnote Ghost.md");
    assert_eq!(report.dangling_footnotes[0].label, "ghost");
}

#[test]
fn orphans_and_index_coverage() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert!(report
        .orphan_notes
        .contains(&"wiki/synthesis/Orphan Synthesis.md".to_string()));
    assert!(report
        .missing_from_index
        .contains(&"wiki/synthesis/Orphan Synthesis.md".to_string()));
    assert!(!report
        .orphan_notes
        .contains(&"wiki/entities/Present.md".to_string()));
    assert_eq!(report.orphan_notes.len(), 4);
    assert_eq!(report.missing_from_index.len(), 6);
}

#[test]
fn conformance_errors_cover_three_notes() {
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    let mut files: Vec<String> = report
        .conformance_errors
        .iter()
        .map(|e| e.file.clone())
        .collect();
    files.sort();
    files.dedup();
    assert_eq!(
        files,
        vec![
            "wiki/concepts/Footnote Ghost.md".to_string(),
            "wiki/concepts/No Frontmatter Note.md".to_string(),
            "wiki/concepts/Stale Note.md".to_string(),
        ]
    );
}

#[test]
fn broken_vault_edge_counts() {
    // `Present.md` declares x-kc-complements once; a repeated (type, target) pair counts once.
    let report = run_lint(&fixture("broken-vault"), false).expect("lint");
    assert_eq!(report.epistemic_edge_counts.get("COMPLEMENTS"), Some(&1));
    assert_eq!(report.epistemic_edge_counts.get("CONTRADICTS"), Some(&0));
}

#[test]
fn code_fences_and_spans_are_ignored() {
    let tmp = std::env::temp_dir().join(format!("kn-lint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("wiki/concepts")).unwrap();
    std::fs::write(
        tmp.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n\n# I\n",
    )
    .unwrap();
    std::fs::write(
        tmp.join("log.md"),
        "# Log\n\n## 2026-01-01\n\n- **init** | seeded\n",
    )
    .unwrap();
    std::fs::write(tmp.join("wiki/index.md"), "# Wiki\n").unwrap();
    std::fs::write(
        tmp.join("wiki/concepts/Code Sample.md"),
        "---\ntitle: Code Sample\ntype: concept\n---\n\nInline `[[Not A Link]]` and a fence:\n\n```\n[[Also Not A Link]]\n```\n",
    )
    .unwrap();
    let report = run_lint(&tmp, false).expect("lint");
    assert!(
        report.broken_links.is_empty(),
        "code must not create links: {:?}",
        report.broken_links
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
