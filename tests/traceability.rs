//! The requirement -> design -> test gate, as a test.
//!
//! It shells out to the `trace` binary so there is exactly one implementation of the
//! rules (`src/bin/trace.rs`); this wrapper only asserts the exit code.

use std::path::PathBuf;
use std::process::Command;

fn trace_bin() -> PathBuf {
    let mut path = std::env::current_exe().expect("current exe");
    path.pop();
    if path.ends_with("deps") {
        path.pop();
    }
    path.join("trace")
}

#[test]
fn traceability_gate() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(trace_bin())
        .current_dir(&manifest)
        .arg("--check")
        .output()
        .expect("spawn trace");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "traceability gate failed:\n{stdout}\n{stderr}"
    );
    assert!(stdout.contains("requirements"), "unexpected output: {stdout}");
}
