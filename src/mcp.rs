//! MCP server over stdio (JSON-RPC 2.0, newline-delimited).
//!
//! Design (docs/agent-surface.md §4): no socket, no daemon, no port — the transport is
//! stdin/stdout, so the offline guarantee (`NFR-01`) still holds. Tool results are the
//! *same JSON* the CLI emits for the same operation, because both call the same
//! functions; an entry point may not have a check the other lacks.
//!
//! Write tools (`kn_graph`, `kn_ingest`, `kn_init`) are confined to `--root` when the
//! server was started with one, and refuse with `KN-SEC-001` instead of escaping it.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::graph::export_html;
use crate::hash::sha256_hex;
use crate::ingest::ingest;
use crate::json::{self, J};
use crate::lint::run_lint;
use crate::query::{hits_to_json, search};
use crate::scaffold::init_vault;
use crate::skill;
use crate::vault::Vault;

pub const PROTOCOL_VERSION: &str = "2024-11-05";
pub const SEC_ESCAPE: &str = "KN-SEC-001";

/// MCP method names, kept in one place so `kn mcp` and tests cannot drift.
pub const TOOL_NAMES: [&str; 8] = [
    "kn_lint",
    "kn_query",
    "kn_graph",
    "kn_ingest",
    "kn_init",
    "skill_list",
    "skill_get",
    "skill_read",
];

/// Serve requests until stdin closes. One JSON document per line.
pub fn serve<R: BufRead, W: Write>(reader: R, mut out: W, root: Option<&Path>) -> io::Result<()> {
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle(&line, root) {
            out.write_all(response.as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Handle one request line. Returns `None` for notifications (no `id`), which must not
/// be answered.
pub fn handle(line: &str, root: Option<&Path>) -> Option<String> {
    let request = match json::parse(line) {
        Ok(value) => value,
        Err(error) => {
            return Some(error_response(J::Null, -32700, &format!("parse error: {error}")))
        }
    };
    let id = request.get("id").cloned()?;
    let method = request.get("method").and_then(J::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or(J::Null);
    Some(match dispatch(method, &params, root) {
        Ok(result) => J::obj(vec![
            ("jsonrpc", J::s("2.0")),
            ("id", id),
            ("result", result),
        ])
        .compact(),
        Err((code, message)) => error_response(id, code, &message),
    })
}

fn error_response(id: J, code: i64, message: &str) -> String {
    J::obj(vec![
        ("jsonrpc", J::s("2.0")),
        ("id", id),
        (
            "error",
            J::obj(vec![("code", J::Int(code)), ("message", J::s(message))]),
        ),
    ])
    .compact()
}

pub fn dispatch(method: &str, params: &J, root: Option<&Path>) -> Result<J, (i64, String)> {
    match method {
        "initialize" => Ok(J::obj(vec![
            ("protocolVersion", J::s(PROTOCOL_VERSION)),
            ("capabilities", J::obj(vec![("tools", J::obj(vec![]))])),
            (
                "serverInfo",
                J::obj(vec![
                    ("name", J::s("kn-mcp")),
                    ("version", J::s(env!("CARGO_PKG_VERSION"))),
                ]),
            ),
        ])),
        "ping" => Ok(J::obj(vec![])),
        "tools/list" => Ok(J::obj(vec![("tools", tools())])),
        "tools/call" => {
            let name = params.get("name").and_then(J::as_str).unwrap_or("");
            if name.is_empty() {
                return Err((-32602, "tools/call requires 'name'".to_string()));
            }
            let arguments = params.get("arguments").cloned().unwrap_or(J::Null);
            let (payload, is_error) = call_tool(name, &arguments, root)?;
            Ok(J::obj(vec![
                (
                    "content",
                    J::Arr(vec![J::obj(vec![
                        ("type", J::s("text")),
                        ("text", J::s(payload.compact())),
                    ])]),
                ),
                ("isError", J::Bool(is_error)),
            ]))
        }
        other => Err((-32601, format!("method not found: {other}"))),
    }
}

fn string_arg(args: &J, key: &str) -> Option<String> {
    args.get(key)
        .and_then(J::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn bool_arg(args: &J, key: &str) -> bool {
    matches!(args.get(key), Some(J::Bool(true)))
}

fn vault_arg(args: &J, root: Option<&Path>) -> PathBuf {
    string_arg(args, "vault")
        .map(PathBuf::from)
        .or_else(|| root.map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolve `target` and refuse anything that escapes `root`.
fn confine(root: Option<&Path>, target: &Path) -> Result<PathBuf, String> {
    let Some(root) = root else {
        return Ok(target.to_path_buf());
    };
    let root = root
        .canonicalize()
        .map_err(|e| format!("{SEC_ESCAPE}: cannot resolve root {}: {e}", root.display()))?;
    let candidate = if target.is_absolute() {
        target.to_path_buf()
    } else {
        root.join(target)
    };
    // Walk up to the deepest existing ancestor, canonicalise that, then re-attach the
    // missing tail — a new file inside the root must not be rejected for not existing.
    let mut probe = candidate.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !probe.exists() {
        match (probe.file_name(), probe.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                probe = parent.to_path_buf();
            }
            _ => break,
        }
    }
    let resolved = probe
        .canonicalize()
        .map_err(|e| format!("{SEC_ESCAPE}: cannot resolve {}: {e}", probe.display()))?;
    let full = tail.iter().rev().fold(resolved, |acc, part| acc.join(part));
    if !full.starts_with(&root) {
        return Err(format!(
            "{SEC_ESCAPE}: {target:?} escapes the server root {}",
            root.display()
        ));
    }
    Ok(full)
}

fn call_tool(name: &str, args: &J, root: Option<&Path>) -> Result<(J, bool), (i64, String)> {
    match name {
        "kn_lint" => {
            let strict = bool_arg(args, "strict");
            let vault = vault_arg(args, root);
            match run_lint(&vault, strict) {
                Ok(report) => Ok((report.to_json(), !report.is_healthy)),
                Err(error) => Ok((
                    J::obj(vec![
                        ("error", J::s(format!("{SEC_ESCAPE}0: {error}"))),
                        ("vault", J::s(vault.to_string_lossy().into_owned())),
                    ]),
                    true,
                )),
            }
        }
        "kn_query" => {
            let Some(text) = string_arg(args, "text") else {
                return Err((-32602, "kn_query requires 'text'".to_string()));
            };
            let limit = args
                .get("limit")
                .and_then(J::as_u64)
                .map(|v| v as usize)
                .unwrap_or(10);
            let vault_path = vault_arg(args, root);
            let vault = match Vault::load(&vault_path) {
                Ok(vault) => vault,
                Err(error) => {
                    return Ok((
                        J::obj(vec![("error", J::s(format!("KN-SEC-002: {error}")))]),
                        true,
                    ))
                }
            };
            let hits = search(&vault, &text, limit);
            let empty = hits.is_empty();
            Ok((hits_to_json(&hits), empty))
        }
        "kn_graph" => {
            let Some(out) = string_arg(args, "out") else {
                return Err((-32602, "kn_graph requires 'out'".to_string()));
            };
            let out = match confine(root, Path::new(&out)) {
                Ok(path) => path,
                Err(message) => return Ok((J::obj(vec![("error", J::s(message))]), true)),
            };
            let vault = vault_arg(args, root);
            match export_html(&vault, &out) {
                Ok(report) => {
                    let digest = std::fs::read(&out).map(|b| sha256_hex(&b)).unwrap_or_default();
                    Ok((
                        J::obj(vec![
                            ("out", J::s(report.out.clone())),
                            ("nodes", J::UInt(report.nodes)),
                            ("edges", J::UInt(report.edges)),
                            ("bytes", J::UInt(report.bytes)),
                            ("sha256", J::s(digest)),
                        ]),
                        false,
                    ))
                }
                Err(error) => Ok((
                    J::obj(vec![("error", J::s(format!("KN-IO-001: {error}")))]),
                    true,
                )),
            }
        }
        "kn_ingest" => {
            let Some(target) = string_arg(args, "target") else {
                return Err((-32602, "kn_ingest requires 'target'".to_string()));
            };
            let vault = match confine(root, &vault_arg(args, root)) {
                Ok(path) => path,
                Err(message) => return Ok((J::obj(vec![("error", J::s(message))]), true)),
            };
            let target = PathBuf::from(&target);
            let force = bool_arg(args, "force");
            match ingest(&target, &vault, force) {
                Ok(report) => {
                    let failed = !report.skipped.is_empty();
                    Ok((report.to_json(), failed))
                }
                Err(message) => Ok((
                    J::obj(vec![("error", J::s(format!("KN-IO-002: {message}")))]),
                    true,
                )),
            }
        }
        "kn_init" => {
            let Some(path) = string_arg(args, "path") else {
                return Err((-32602, "kn_init requires 'path'".to_string()));
            };
            let path = match confine(root, Path::new(&path)) {
                Ok(path) => path,
                Err(message) => return Ok((J::obj(vec![("error", J::s(message))]), true)),
            };
            let title = string_arg(args, "title");
            match init_vault(&path, title.as_deref()) {
                Ok(report) => Ok((report.to_json(), false)),
                Err(error) => Ok((
                    J::obj(vec![("error", J::s(format!("KN-IO-003: {error}")))]),
                    true,
                )),
            }
        }
        "skill_list" => {
            let tool = string_arg(args, "tool");
            let tag = string_arg(args, "tag");
            Ok((
                J::Arr(skill::list(tool.as_deref(), tag.as_deref())),
                false,
            ))
        }
        "skill_get" => {
            let Some(name) = string_arg(args, "name") else {
                return Err((-32602, "skill_get requires 'name'".to_string()));
            };
            let version = string_arg(args, "version")
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
            match skill::get(&name, &version) {
                Ok(payload) => Ok((payload, false)),
                Err(message) => Ok((J::obj(vec![("error", J::s(message))]), true)),
            }
        }
        "skill_read" => {
            let Some(name) = string_arg(args, "name") else {
                return Err((-32602, "skill_read requires 'name'".to_string()));
            };
            let Some(path) = string_arg(args, "path") else {
                return Err((-32602, "skill_read requires 'path'".to_string()));
            };
            let version = string_arg(args, "version")
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
            match skill::read(&name, &path, &version) {
                Ok(payload) => Ok((payload, false)),
                Err(message) => Ok((J::obj(vec![("error", J::s(message))]), true)),
            }
        }
        other => Err((-32602, format!("unknown tool: {other}"))),
    }
}

fn schema(properties: Vec<(&'static str, &'static str, bool)>, required: Vec<&'static str>) -> J {
    let props: Vec<(&'static str, J)> = properties
        .into_iter()
        .map(|(name, kind, _)| {
            (
                name,
                J::obj(vec![("type", J::s(kind))]),
            )
        })
        .collect();
    J::obj(vec![
        ("type", J::s("object")),
        ("properties", J::Obj(props)),
        (
            "required",
            J::Arr(required.into_iter().map(J::s).collect()),
        ),
    ])
}

pub fn tools() -> J {
    J::Arr(vec![
        J::obj(vec![
            ("name", J::s("kn_lint")),
            ("description", J::s("体检知识库：返回与 `kn lint --json` 完全相同的报告")),
            (
                "inputSchema",
                schema(
                    vec![("vault", "string", false), ("strict", "boolean", false)],
                    vec![],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("kn_query")),
            ("description", J::s("BM25 检索：返回与 `kn query --json` 相同的命中数组")),
            (
                "inputSchema",
                schema(
                    vec![
                        ("text", "string", true),
                        ("vault", "string", false),
                        ("limit", "number", false),
                    ],
                    vec!["text"],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("kn_graph")),
            ("description", J::s("导出单文件 HTML 图；返回产物路径与 sha256")),
            (
                "inputSchema",
                schema(
                    vec![
                        ("vault", "string", false),
                        ("out", "string", true),
                    ],
                    vec!["out"],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("kn_ingest")),
            ("description", J::s("把材料抽进 raw/（SHA-256 去重，默认不 force）")),
            (
                "inputSchema",
                schema(
                    vec![
                        ("target", "string", true),
                        ("vault", "string", false),
                        ("force", "boolean", false),
                    ],
                    vec!["target"],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("kn_init")),
            ("description", J::s("脚手架一个 OKF v0.3 库")),
            (
                "inputSchema",
                schema(
                    vec![("path", "string", true), ("title", "string", false)],
                    vec!["path"],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("skill_list")),
            ("description", J::s("列出内嵌 skill 的元数据（只读）")),
            (
                "inputSchema",
                schema(
                    vec![("tool", "string", false), ("tag", "string", false)],
                    vec![],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("skill_get")),
            ("description", J::s("返回 SKILL.md 正文 + 文件索引 + sha256（只读）")),
            (
                "inputSchema",
                schema(
                    vec![("name", "string", true), ("version", "string", false)],
                    vec!["name"],
                ),
            ),
        ]),
        J::obj(vec![
            ("name", J::s("skill_read")),
            ("description", J::s("返回单个参考文件正文 + sha256（只读）")),
            (
                "inputSchema",
                schema(
                    vec![
                        ("name", "string", true),
                        ("path", "string", true),
                        ("version", "string", false),
                    ],
                    vec!["name", "path"],
                ),
            ),
        ]),
    ])
}
