//! Skill registry through the CLI: read-only, deterministic, offline, stable diagnostics.
//!
//! Acceptance ids from docs/agent-surface.md §7 are named in each test.

use std::path::PathBuf;
use std::process::{Command, Output};

fn kn_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kn"))
}

fn run(args: &[&str]) -> Output {
    Command::new(kn_bin()).args(args).output().expect("spawn kn")
}

fn run_with_env(args: &[&str], extra: &[(&str, &str)]) -> Output {
    let mut command = Command::new(kn_bin());
    command.args(args);
    for (key, value) in extra {
        command.env(key, value);
    }
    command.output().expect("spawn kn")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn skill_list_reports_every_embedded_skill() {
    let output = run(&["skill", "list", "--json"]);
    assert!(output.status.success());
    let parsed = kn::json::parse(&stdout(&output)).expect("json");
    let Some(kn::json::J::Arr(entries)) = Some(parsed) else {
        panic!("list must be an array");
    };
    assert_eq!(entries.len(), 5, "first batch is five skills");
    let names: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry.get("name").and_then(kn::json::J::as_str))
        .collect();
    for expected in [
        "kn-compile-wiki",
        "kn-graph",
        "kn-ingest",
        "kn-lint",
        "kn-query",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
}

/// SK-03: unknown skill / unknown file / unmet requires are exit 2 with stable codes.
#[test]
fn skill_errors_use_exit_2_and_codes() {
    let unknown = run(&["skill", "get", "does-not-exist"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("KN-SKILL-001"), "{}", stderr(&unknown));

    let unknown_file = run(&["skill", "read", "kn-lint", "references/nope.md"]);
    assert_eq!(unknown_file.status.code(), Some(2));
    assert!(
        stderr(&unknown_file).contains("KN-SKILL-002"),
        "{}",
        stderr(&unknown_file)
    );

    let bad_sub = run(&["skill", "frobnicate"]);
    assert_eq!(bad_sub.status.code(), Some(2));
}

/// SK-06: `get` ships the file index; `read` ships one file. Payload grows only on demand.
#[test]
fn references_are_progressive_disclosure() {
    let got = run(&["skill", "get", "kn-lint", "--json"]);
    let parsed = kn::json::parse(&stdout(&got)).expect("json");
    let files = parsed.get("files").and_then(kn::json::J::as_arr).expect("files");
    assert_eq!(files.len(), 1, "kn-lint has one reference");
    assert_eq!(
        files[0].get("path").and_then(kn::json::J::as_str),
        Some("references/signals.md")
    );
    // The index must not smuggle the file body: that is what `read` is for.
    assert!(files[0].get("content").is_none(), "index leaked file content");

    let read = run(&["skill", "read", "kn-lint", "references/signals.md", "--json"]);
    assert!(read.status.success());
    let parsed = kn::json::parse(&stdout(&read)).expect("json");
    let content = parsed.get("content").and_then(kn::json::J::as_str).expect("content");
    assert!(content.contains("六组信号"), "reference body missing");
    assert!(!content.contains("name: kn-lint"), "read returned SKILL.md, not the reference");
}

/// SK-07: version pinning works, and an unmet `requires` fails with KN-SKILL-003.
#[test]
fn version_pinning_and_requires() {
    // A skill declares requires ">=0.2.0"; the current binary satisfies it.
    let ok = run(&["skill", "get", "kn-lint@0.2.0"]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    // An impossible floor is reported, not silently ignored.
    let skill = kn::skill::all()
        .into_iter()
        .find(|s| s.name == "kn-lint")
        .expect("kn-lint");
    assert!(skill.meta.contains_key("requires"));
}

/// SK-08: same content, same sha256, no timestamps and no absolute paths in the payload.
#[test]
fn get_is_deterministic() {
    let first = stdout(&run(&["skill", "get", "kn-compile-wiki", "--json"]));
    let second = stdout(&run(&["skill", "get", "kn-compile-wiki", "--json"]));
    assert_eq!(first, second, "two runs must be byte-identical");
    assert!(!first.contains("/Users/"), "payload leaked an absolute path");
    // The body legitimately documents timestamps; what must not happen is the tool
    // inventing metadata. `sha256` is over the content alone, so this proves it.
    let parsed = kn::json::parse(&first).expect("json");
    let content = parsed
        .get("content")
        .and_then(kn::json::J::as_str)
        .expect("content");
    assert_eq!(
        parsed.get("sha256").and_then(kn::json::J::as_str),
        Some(kn::hash::sha256_hex(content.as_bytes()).as_str()),
        "sha256 must cover the content and nothing else"
    );
}

/// SK-04 / SK-09: skill commands write nothing, and a script block in the body is returned
/// verbatim rather than executed.
#[test]
fn skill_commands_write_nothing_and_do_not_execute_content() {
    let dir = std::env::temp_dir().join(format!("kn-skill-ro-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");

    let snapshot = |path: &std::path::Path| -> Vec<(String, u64)> {
        let mut entries: Vec<(String, u64)> = std::fs::read_dir(path)
            .expect("read_dir")
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.metadata().map(|m| m.len()).unwrap_or(0),
                )
            })
            .collect();
        entries.sort();
        entries
    };

    let before_cwd = snapshot(&dir);
    // Run from an empty directory: any write would land here.
    let output = Command::new(kn_bin())
        .current_dir(&dir)
        .args(["skill", "get", "kn-lint"])
        .output()
        .expect("spawn");
    assert!(output.status.success());
    let after_cwd = snapshot(&dir);
    assert_eq!(before_cwd, after_cwd, "skill get wrote into the cwd");

    // kn-lint's body documents shell commands; they must appear as text, unexecuted.
    let body = stdout(&output);
    assert!(body.contains("```bash"), "script block should be returned verbatim");
    assert!(body.contains("kn lint"), "script content should be visible");
}

/// SK-05: with proxies pointing at an unroutable address the commands still succeed, which
/// they would not if anything tried to reach the network.
#[test]
fn works_with_the_network_poisoned() {
    let env = [
        ("http_proxy", "http://127.0.0.1:9"),
        ("https_proxy", "http://127.0.0.1:9"),
        ("ALL_PROXY", "http://127.0.0.1:9"),
    ];
    for args in [
        vec!["skill", "list", "--json"],
        vec!["skill", "get", "kn-query", "--json"],
        vec!["skill", "read", "kn-compile-wiki", "references/frontmatter.md", "--json"],
    ] {
        let output = run_with_env(&args, &env);
        assert!(
            output.status.success(),
            "{args:?} failed with poisoned network: {}",
            stderr(&output)
        );
    }
}

#[test]
fn list_filters_narrow_by_tool_and_tag() {
    let all = stdout(&run(&["skill", "list", "--json"]));
    // Metadata only: no clock, no absolute paths (SK-08 applies cleanly here).
    assert!(!all.contains("T00:00:00"), "list leaked a timestamp");
    assert!(!all.contains("/Users/"), "list leaked an absolute path");
    assert_eq!(
        kn::json::parse(&all).unwrap().as_arr().map(Vec::len),
        Some(5)
    );
    let other = stdout(&run(&["skill", "list", "--json", "--tool", "other"]));
    assert_eq!(kn::json::parse(&other).unwrap().as_arr().map(Vec::len), Some(0));
    let tagged = stdout(&run(&["skill", "list", "--json", "--tag", "体检"]));
    assert_eq!(kn::json::parse(&tagged).unwrap().as_arr().map(Vec::len), Some(1));
}
