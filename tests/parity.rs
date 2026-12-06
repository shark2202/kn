//! Parity against upstream `vault-lint --json`.
//!
//! This check used to compare against committed snapshots of upstream reports. Those
//! snapshots were outputs of the upstream tool and are gone with the upstream-derived
//! fixtures (this repository is MIT; the fixtures were Apache-2.0 and could not be
//! relicensed). What remains is:
//!
//!   * a hermetic guard that the `not_implemented` declaration cannot lie about this
//!     engine's own report, and
//!   * a live comparison that re-runs the upstream linter when `KN_UPSTREAM` points at a
//!     clone, on vaults authored here plus one this engine scaffolds at test time.
//!
//! Consequence, stated plainly: **without an upstream clone there is no parity evidence
//! at all** — the guarantee moved from "anyone can reproduce it offline" to "reproduce it
//! with a clone". `docs/parity.md` records the historical result and how to re-run it.

use std::path::{Path, PathBuf};
use std::process::Command;

use kn::json::{self, J};
use kn::lint::{run_lint, NOT_IMPLEMENTED};
use kn::scaffold::init_vault;

const NOT_COMPARABLE: [&str; 4] = ["vault_path", "strict", "engine", "not_implemented"];

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(name: &str) -> PathBuf {
    manifest_dir().join("tests/fixtures").join(name)
}

/// Numbers compare by value: upstream writes `Int`, this report writes `UInt`.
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

/// Drop runner-specific fields and every signal this engine declares unimplemented.
fn comparable(report: &J) -> J {
    match report {
        J::Obj(pairs) => J::Obj(
            pairs
                .iter()
                .filter(|(key, _)| !NOT_COMPARABLE.contains(key) && !NOT_IMPLEMENTED.contains(key))
                .map(|(key, value)| (*key, value.clone()))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn declared_not_implemented_fields_are_never_emitted() {
    // A declaration that is not enforced can rot into a lie: either the engine starts
    // emitting a field it still calls unimplemented, or the list goes empty and stops
    // meaning "these checks are missing".
    assert!(
        !NOT_IMPLEMENTED.is_empty(),
        "an empty not_implemented list would claim full coverage"
    );
    for vault in ["broken-vault", "green-vault"] {
        let report = run_lint(&fixture(vault), false).expect("lint");
        let emitted = report.to_json();
        for key in NOT_IMPLEMENTED {
            assert!(
                emitted.get(key).is_none(),
                "{vault}: '{key}' is declared unimplemented but the report emits it"
            );
        }
    }
}

/// Three states, deliberately distinguished:
///   KN_UPSTREAM unset        -> the check did not run (skip, and say so);
///   KN_UPSTREAM set, broken  -> **fail**: that is a misconfiguration, not an absence;
///   KN_UPSTREAM set, resolves-> run.
///
/// Treating a broken path as "skip" is how a parity suite goes green while proving nothing.
fn upstream_script() -> Option<PathBuf> {
    let upstream = match std::env::var("KN_UPSTREAM") {
        Ok(value) => value,
        Err(_) => {
            eprintln!(
                "skip: KN_UPSTREAM unset — no parity evidence produced by this run \
                 (see docs/parity.md §3)"
            );
            return None;
        }
    };
    let script = Path::new(&upstream).join("scripts/vault_lint.py");
    assert!(
        script.is_file(),
        "KN_UPSTREAM is set to {upstream:?} but {script:?} does not exist; \
         refusing to report a green parity run that measured nothing"
    );
    Some(script)
}

fn run_upstream(script: &Path, vault: &Path) -> J {
    let output = Command::new("python3")
        .arg(script)
        .arg(vault)
        .arg("--json")
        .output()
        .expect("run upstream linter");
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    json::parse(&text).unwrap_or_else(|e| panic!("upstream JSON: {e}\n{text}"))
}

fn assert_parity(script: &Path, label: &str, vault: &Path) {
    let mine = run_lint(vault, false).expect("lint").to_json();
    let theirs = run_upstream(script, vault);

    // 1. The declaration must equal what upstream reports minus what this engine emits.
    let upstream_only: Vec<&str> = match &theirs {
        J::Obj(pairs) => pairs
            .iter()
            .map(|(key, _)| *key)
            .filter(|key| mine.get(key).is_none())
            .collect(),
        _ => Vec::new(),
    };
    for key in &upstream_only {
        assert!(
            NOT_IMPLEMENTED.contains(key),
            "{label}: upstream reports '{key}', this engine neither emits nor declares it"
        );
    }
    for key in NOT_IMPLEMENTED {
        assert!(
            upstream_only.contains(&key),
            "{label}: '{key}' is declared unimplemented but upstream does not report it"
        );
    }

    // 2. Every implemented field must match, including message text.
    let mine = comparable(&mine);
    let theirs = comparable(&theirs);
    let (J::Obj(mine_pairs), J::Obj(theirs_pairs)) = (&mine, &theirs) else {
        panic!("{label}: reports are objects");
    };
    let mut mine_keys: Vec<&str> = mine_pairs.iter().map(|(k, _)| *k).collect();
    let mut theirs_keys: Vec<&str> = theirs_pairs.iter().map(|(k, _)| *k).collect();
    mine_keys.sort_unstable();
    theirs_keys.sort_unstable();
    assert_eq!(mine_keys, theirs_keys, "{label}: report shape drifted");

    for (key, expected) in theirs_pairs {
        let actual = mine_pairs
            .iter()
            .find(|(other, _)| other == key)
            .map(|(_, value)| value)
            .expect("key present");
        assert!(
            json_eq(actual, expected),
            "{label}: field {key:?} differs from upstream\n  mine: {}\n  up:   {}",
            actual.render(),
            expected.render()
        );
    }
}

#[test]
fn live_parity_when_upstream_available() {
    let Some(script) = upstream_script() else {
        return;
    };

    // A vault this engine scaffolds, at test time: no committed snapshot involved.
    let scaffolded = std::env::temp_dir().join(format!("kn-parity-scaffold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scaffolded);
    init_vault(&scaffolded, Some("Scaffolded Vault")).expect("init");
    assert_parity(&script, "scaffolded-vault", &scaffolded);
    let _ = std::fs::remove_dir_all(&scaffolded);

    assert_parity(&script, "green-vault", &fixture("green-vault"));
    assert_parity(&script, "broken-vault", &fixture("broken-vault"));
}
