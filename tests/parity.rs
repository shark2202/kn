//! Parity: this engine's lint verdict against upstream `vault-lint --json`.
//!
//! Two independent checks:
//!   1. Golden — always runs. Compares against `tests/golden/*.json`, frozen from a real
//!      run of GoogleCloudPlatform/knowledge-compiler @ 8d6e9e0.
//!   2. Live — runs only when `KN_UPSTREAM` points at a clone, then executes that linter
//!      and diffs the fresh report. This catches a golden file that drifted from the
//!      engine it claims to describe.

use std::path::{Path, PathBuf};
use std::process::Command;

use kn::json::{self, J};
use kn::lint::run_lint;

const NOT_COMPARABLE: [&str; 4] = ["vault_path", "strict", "engine", "not_implemented"];

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn golden(name: &str) -> J {
    let path = manifest_dir().join("tests/golden").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    json::parse(&text).unwrap_or_else(|e| panic!("parse {path:?}: {e}"))
}

/// Numbers compare by value: the golden snapshot stores `Int`, the report stores `UInt`.
fn json_eq(left: &J, right: &J) -> bool {
    match (left, right) {
        (J::Int(a), J::Int(b)) => a == b,
        (J::UInt(a), J::UInt(b)) => a == b,
        (J::Int(a), J::UInt(b)) | (J::UInt(b), J::Int(a)) => *a as i64 == *b as i64,
        (J::Num(a), J::Num(b)) => a == b,
        (J::Arr(a), J::Arr(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| json_eq(x, y)),
        (J::Obj(a), J::Obj(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.iter()
                        .find(|(other, _)| other == key)
                        .map(|(_, other)| json_eq(value, other))
                        .unwrap_or(false)
                })
        }
        (J::Null, J::Null) => true,
        (J::Bool(a), J::Bool(b)) => a == b,
        (J::Str(a), J::Str(b)) => a == b,
        _ => false,
    }
}

/// Drop the runner-specific fields and every signal this engine declares unimplemented.
fn comparable(report: &J) -> J {
    let declared = kn::lint::NOT_IMPLEMENTED;
    match report {
        J::Obj(pairs) => J::Obj(
            pairs
                .iter()
                .filter(|(key, _)| !NOT_COMPARABLE.contains(key) && !declared.contains(key))
                .map(|(key, value)| (*key, value.clone()))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn assert_parity(fixture: &str, golden_name: &str) {
    let vault = manifest_dir().join("tests/fixtures").join(fixture);
    let report = run_lint(&vault, false).expect("lint");
    let mine = report.to_json();
    let theirs = golden(golden_name);

    let mine = comparable(&mine);
    let theirs = comparable(&theirs);

    let (J::Obj(mine_pairs), J::Obj(theirs_pairs)) = (&mine, &theirs) else {
        panic!("reports are objects");
    };
    let mine_keys: Vec<&str> = {
        let mut keys: Vec<&str> = mine_pairs.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys
    };
    let theirs_keys: Vec<&str> = {
        let mut keys: Vec<&str> = theirs_pairs.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys
    };
    assert_eq!(mine_keys, theirs_keys, "{fixture}: report shape drifted");

    for (key, expected) in theirs_pairs {
        let actual = mine_pairs
            .iter()
            .find(|(other, _)| other == key)
            .map(|(_, value)| value)
            .expect("key present");
        assert!(
            json_eq(actual, expected),
            "{fixture}: field {key:?} differs from upstream\n  mine: {}\n  up:   {}",
            actual.render(),
            expected.render()
        );
    }
}

#[test]
fn parity_green_vault() {
    assert_parity("starter-vault", "upstream-lint.json");
}

#[test]
fn parity_broken_vault() {
    assert_parity("broken-vault", "upstream-lint-broken.json");
}

#[test]
fn not_implemented_is_declared_not_empty() {
    let vault = manifest_dir().join("tests/fixtures/starter-vault");
    let report = run_lint(&vault, false).expect("lint");
    let mine = report.to_json();
    let theirs = golden("upstream-lint.json");

    let declared: Vec<&str> = kn::lint::NOT_IMPLEMENTED.to_vec();

    // Every field upstream reports must be either implemented here or in the declaration.
    let mut missing: Vec<&str> = Vec::new();
    if let J::Obj(pairs) = &theirs {
        for (key, _) in pairs {
            let present = mine.get(key).is_some();
            if !present && !declared.contains(key) {
                missing.push(key);
            }
        }
    }
    assert!(
        missing.is_empty(),
        "upstream reports fields this engine neither emits nor declares: {missing:?}"
    );

    // And the declaration must not claim a field is missing when it is in fact emitted.
    for key in &declared {
        assert!(
            mine.get(key).is_none(),
            "declared as not implemented but emitted anyway: {key}"
        );
    }
}

#[test]
fn live_parity_when_upstream_available() {
    let Ok(upstream) = std::env::var("KN_UPSTREAM") else {
        eprintln!("skipped: KN_UPSTREAM not set (point it at a knowledge-compiler clone)");
        return;
    };
    let script = Path::new(&upstream).join("scripts/vault_lint.py");
    if !script.is_file() {
        eprintln!("skipped: {script:?} not found");
        return;
    }
    for (fixture, _) in [
        ("starter-vault", "upstream-lint.json"),
        ("broken-vault", "upstream-lint-broken.json"),
    ] {
        let vault = manifest_dir().join("tests/fixtures").join(fixture);
        let output = Command::new("python3")
            .arg(&script)
            .arg(&vault)
            .arg("--json")
            .output()
            .expect("run upstream linter");
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        let theirs = json::parse(&text).unwrap_or_else(|e| panic!("upstream JSON: {e}\n{text}"));

        let report = run_lint(&vault, false).expect("lint");
        let mine = comparable(&report.to_json());
        let theirs = comparable(&theirs);
        assert!(
            json_eq(&mine, &theirs),
            "{fixture}: live report differs from upstream"
        );
    }
}
