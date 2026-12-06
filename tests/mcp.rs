//! MCP surface over stdio: protocol shape, CLI/MCP parity, and the write confinement.
//!
//! Acceptance ids from docs/agent-surface.md §7: SK-01, SK-02, SK-10.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kn::json::{self, J};

fn kn_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kn"))
}

fn mcp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kn-mcp"))
}

/// One server session: write every request, close stdin, read every response line.
fn session(requests: &[String], root: Option<&Path>) -> Vec<J> {
    let mut command = Command::new(mcp_bin());
    if let Some(root) = root {
        command.arg("--root").arg(root);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn kn-mcp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for request in requests {
            stdin.write_all(request.as_bytes()).expect("write");
            stdin.write_all(b"\n").expect("write");
        }
    } // dropping the handle closes stdin, which ends the serve loop
    let output = child.wait_with_output().expect("wait");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| json::parse(line).unwrap_or_else(|e| panic!("bad JSON {e}: {line}")))
        .collect()
}

fn request(id: i64, method: &str, params: J) -> String {
    J::obj(vec![
        ("jsonrpc", J::s("2.0")),
        ("id", J::Int(id)),
        ("method", J::s(method)),
        ("params", params),
    ])
    .compact()
}

fn call(id: i64, tool: &str, arguments: J) -> String {
    request(
        id,
        "tools/call",
        J::obj(vec![("name", J::s(tool)), ("arguments", arguments)]),
    )
}

/// The `tools/call` payload is a text block holding JSON; unwrap it.
fn payload(response: &J) -> J {
    let text = response
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(J::as_arr)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(J::as_str)
        .expect("content text");
    json::parse(text).expect("payload JSON")
}

fn is_error(response: &J) -> bool {
    matches!(response.get("result").and_then(|r| r.get("isError")), Some(J::Bool(true)))
}

#[test]
fn initialize_and_tools_list() {
    let responses = session(
        &[
            request(1, "initialize", J::obj(vec![])),
            request(2, "tools/list", J::obj(vec![])),
            // A notification (no id) must produce no response at all.
            J::obj(vec![
                ("jsonrpc", J::s("2.0")),
                ("method", J::s("notifications/initialized")),
            ])
            .compact(),
        ],
        None,
    );
    assert_eq!(responses.len(), 2, "notification must not be answered");

    let info = responses[0].get("result").expect("initialize result");
    assert_eq!(
        info.get("protocolVersion").and_then(J::as_str),
        Some(kn::mcp::PROTOCOL_VERSION)
    );
    assert_eq!(
        info.get("serverInfo").and_then(|s| s.get("name")).and_then(J::as_str),
        Some("kn-mcp")
    );

    let tools = responses[1]
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(J::as_arr)
        .expect("tools");
    assert_eq!(tools.len(), kn::mcp::TOOL_NAMES.len());
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t.get("name").and_then(J::as_str))
        .collect();
    for expected in kn::mcp::TOOL_NAMES {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    // Every tool must carry a schema, or a host cannot call it.
    for tool in tools {
        assert!(tool.get("inputSchema").is_some(), "tool without schema");
    }
}

#[test]
fn unknown_method_and_unknown_tool_are_rpc_errors() {
    let responses = session(
        &[
            request(1, "nope/not-a-method", J::obj(vec![])),
            call(2, "not_a_tool", J::obj(vec![])),
        ],
        None,
    );
    for response in &responses {
        let error = response.get("error").expect("rpc error");
        assert!(error.get("code").is_some());
    }
}

/// SK-01: the CLI and MCP serve the same registry.
#[test]
fn skill_list_matches_cli() {
    let mcp = session(&[call(1, "skill_list", J::obj(vec![]))], None);
    let via_mcp = payload(&mcp[0]);

    let cli = Command::new(kn_bin())
        .args(["skill", "list", "--json"])
        .output()
        .expect("spawn kn");
    let via_cli = json::parse(&String::from_utf8_lossy(&cli.stdout)).expect("cli json");

    assert_eq!(via_mcp.compact(), via_cli.compact(), "CLI and MCP diverged");
}

/// SK-02: `skill get` is byte-identical through both entry points, sha256 included.
#[test]
fn skill_get_matches_cli() {
    let mcp = session(
        &[call(
            1,
            "skill_get",
            J::obj(vec![("name", J::s("kn-compile-wiki"))]),
        )],
        None,
    );
    let via_mcp = payload(&mcp[0]);
    let cli = Command::new(kn_bin())
        .args(["skill", "get", "kn-compile-wiki", "--json"])
        .output()
        .expect("spawn kn");
    let via_cli = json::parse(&String::from_utf8_lossy(&cli.stdout)).expect("cli json");
    assert_eq!(via_mcp.compact(), via_cli.compact());
    assert_eq!(
        via_mcp.get("sha256").and_then(J::as_str),
        via_cli.get("sha256").and_then(J::as_str)
    );
}

#[test]
fn skill_errors_are_tool_errors_not_rpc_errors() {
    let responses = session(
        &[
            call(1, "skill_get", J::obj(vec![("name", J::s("nope"))])),
            call(2, "skill_read", J::obj(vec![
                ("name", J::s("kn-lint")),
                ("path", J::s("references/nope.md")),
            ])),
        ],
        None,
    );
    assert!(responses[0].get("error").is_none(), "should be a tool error");
    assert!(is_error(&responses[0]));
    assert!(payload(&responses[0])
        .get("error")
        .and_then(J::as_str)
        .unwrap()
        .contains("KN-SKILL-001"));
    assert!(is_error(&responses[1]));
}

/// SK-10: same JSON through CLI and MCP for a real operation.
#[test]
fn lint_and_query_match_cli() {
    let vault = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/green-vault");
    let vault_str = vault.to_string_lossy().into_owned();

    let responses = session(
        &[
            call(1, "kn_lint", J::obj(vec![("vault", J::s(vault_str.clone()))])),
            call(2, "kn_query", J::obj(vec![
                ("text", J::s("partition pruning")),
                ("vault", J::s(vault_str.clone())),
            ])),
        ],
        None,
    );

    let cli_lint = Command::new(kn_bin())
        .args(["lint", "--vault", &vault_str, "--json"])
        .output()
        .expect("spawn kn");
    let cli_report = json::parse(&String::from_utf8_lossy(&cli_lint.stdout)).expect("cli json");
    assert_eq!(
        payload(&responses[0]).compact(),
        cli_report.compact(),
        "lint JSON differs between CLI and MCP"
    );

    let cli_query = Command::new(kn_bin())
        .args(["query", "partition pruning", "--vault", &vault_str, "--json"])
        .output()
        .expect("spawn kn");
    let cli_hits = json::parse(&String::from_utf8_lossy(&cli_query.stdout)).expect("cli json");
    assert_eq!(
        payload(&responses[1]).compact(),
        cli_hits.compact(),
        "query JSON differs between CLI and MCP"
    );
}

/// Write tools must not escape `--root`.
#[test]
fn write_tools_are_confined_to_root() {
    let root = std::env::temp_dir().join(format!("kn-mcp-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("root");

    let responses = session(
        &[
            // inside the root: allowed
            call(1, "kn_init", J::obj(vec![("path", J::s("inside"))])),
            // outside the root: refused
            call(2, "kn_init", J::obj(vec![("path", J::s("../escape"))])),
        ],
        Some(&root),
    );
    assert!(!is_error(&responses[0]), "init inside root should succeed");
    assert!(root.join("inside/index.md").is_file());
    assert!(is_error(&responses[1]), "escape must be refused");
    assert!(payload(&responses[1])
        .get("error")
        .and_then(J::as_str)
        .unwrap()
        .contains("KN-SEC-001"));
    assert!(!root.parent().unwrap().join("escape").exists());

    let _ = std::fs::remove_dir_all(&root);
}

/// `kn mcp` proxies to `kn-mcp`, and says so loudly when the sibling is missing.
#[test]
fn kn_mcp_proxy_works_and_fails_loudly() {
    let mut child = Command::new(kn_bin())
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn kn mcp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        stdin
            .write_all(request(1, "initialize", J::obj(vec![])).as_bytes())
            .expect("write");
        stdin.write_all(b"\n").expect("write");
    }
    let output = child.wait_with_output().expect("wait");
    let text = String::from_utf8_lossy(&output.stdout);
    let response = json::parse(text.lines().next().expect("one line")).expect("json");
    assert_eq!(
        response
            .get("result")
            .and_then(|r| r.get("serverInfo"))
            .and_then(|s| s.get("name"))
            .and_then(J::as_str),
        Some("kn-mcp")
    );

    // Point the lookup at a path that does not exist: the proxy must refuse, not degrade.
    let broken = Command::new(kn_bin())
        .args(["mcp"])
        .env("KN_MCP_BIN", "/nonexistent/kn-mcp")
        .stdin(Stdio::null())
        .output()
        .expect("spawn kn mcp");
    assert_eq!(broken.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&broken.stderr).contains("KN-MCP-001"));
}
