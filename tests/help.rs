//! Built-in manual: every command answers `--help`, and answering must not execute it.
//!
//! Why this is a test and not a docs page: help text lives in the code, so it is the only
//! manual that cannot be missing from an installed binary. That property is worth pinning —
//! `kn lint --help` used to run lint and fail for lack of a vault.

use std::path::PathBuf;
use std::process::{Command, Output};

fn kn_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kn"))
}

/// Top-level commands plus the skill subcommands; these are the help topics.
const TOPICS: [&str; 10] = [
    "init",
    "ingest",
    "lint",
    "query",
    "graph",
    "skill",
    "skill list",
    "skill get",
    "skill read",
    "mcp",
];

fn run_in(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(kn_bin())
        .current_dir(dir)
        .args(args)
        .output()
        .expect("spawn kn")
}

fn empty_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kn-help-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn every_topic_has_help_that_does_not_execute() {
    // An empty directory has no vault, so *executing* any of these would exit 2.
    let dir = empty_dir("topics");
    let mut problems: Vec<String> = Vec::new();
    for topic in TOPICS {
        let mut args: Vec<&str> = topic.split(' ').collect();
        args.push("--help");
        let output = run_in(&dir, &args);
        let text = String::from_utf8_lossy(&output.stdout);
        if output.status.code() != Some(0) {
            problems.push(format!("`kn {topic} --help` exited {:?}", output.status.code()));
        }
        if text.trim().is_empty() {
            problems.push(format!("`kn {topic} --help` printed nothing"));
        }
        if !text.contains(&format!("kn {topic}")) {
            problems.push(format!("`kn {topic} --help` does not show its own usage line"));
        }
        let err = String::from_utf8_lossy(&output.stderr);
        if !err.trim().is_empty() {
            problems.push(format!("`kn {topic} --help` wrote to stderr: {err}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn help_matches_the_hyphen_hyphen_form() {
    let dir = empty_dir("parity");
    for topic in ["lint", "skill get"] {
        let mut direct: Vec<&str> = topic.split(' ').collect();
        direct.push("--help");
        let via_flag = run_in(&dir, &direct).stdout;
        let mut via_help: Vec<&str> = vec!["help"];
        via_help.extend(topic.split(' '));
        let via_word = run_in(&dir, &via_help).stdout;
        assert_eq!(
            String::from_utf8_lossy(&via_flag),
            String::from_utf8_lossy(&via_word),
            "`kn {topic} --help` and `kn help {topic}` must agree"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn global_help_lists_every_command() {
    let dir = empty_dir("global");
    let output = run_in(&dir, &["--help"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0));
    for command in ["init", "ingest", "lint", "query", "graph", "skill", "mcp"] {
        assert!(
            text.contains(&format!("kn {command}")),
            "global help omits `{command}`"
        );
    }
    assert!(text.contains("kn <command> --help"), "no pointer to per-command help");
    // The agent-facing manual lives in the binary too; say so where a reader will look.
    assert!(text.contains("kn skill list"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_topic_and_no_arguments_are_usage_errors() {
    let dir = empty_dir("errors");
    let unknown = run_in(&dir, &["help", "frobnicate"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unknown help topic"));

    let none = run_in(&dir, &[]);
    assert_eq!(none.status.code(), Some(2));
    assert!(!none.stdout.is_empty(), "no arguments should still print the manual");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn short_h_is_the_same_as_help() {
    let dir = empty_dir("short");
    let short = run_in(&dir, &["-h"]);
    let long = run_in(&dir, &["--help"]);
    assert_eq!(
        String::from_utf8_lossy(&short.stdout),
        String::from_utf8_lossy(&long.stdout)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
