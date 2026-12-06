//! `kn` command line: init, ingest, lint, query, graph.
//!
//! Exit codes are a contract: `0` success/healthy, `1` lint findings, `2` usage or I/O error.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kn::graph::export_html;
use kn::ingest::ingest;
use kn::json::J;
use kn::lint::run_lint;
use kn::query::{hits_to_json, search};
use kn::skill;
use kn::scaffold::init_vault;
use kn::vault::{find_vault_root, Vault};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = r#"kn — local-first OKF v0.3 knowledge-vault engine

USAGE:
    kn <command> [options]

COMMANDS:
    init <path> [--title <T>] [--json]     scaffold a new vault
    ingest <target> [--vault <V>] [--force] [--json]
                                            extract a file or directory into raw/
    lint [--vault <V>] [--strict] [--json]  check links, conformance, trust, staleness
    query <text> [--vault <V>] [--limit N] [--json]
                                            rank notes with multi-field BM25
    graph [--vault <V>] [--out <F>]        export a standalone interactive graph
    skill list [--tool <T>] [--tag <X>] [--json]
    skill get <name>[@version] [--json]    read the embedded SKILL.md (read-only)
    skill read <name> <path> [--json]      read one embedded reference file
    mcp [--root <dir>]                     start kn-mcp (stdio); requires both binaries

EXIT CODES:
    0  success / healthy
    1  findings (lint unhealthy, --strict warnings, or query with no hits)
    2  usage or I/O error

SPEC: OKF v0.3 (see spec/ and docs/)
"#;

struct Args {
    command: String,
    positional: Vec<String>,
    flags: std::collections::HashMap<String, String>,
    bools: std::collections::HashSet<String>,
}

fn parse_args(raw: Vec<String>) -> Result<Args, String> {
    let mut iter = raw.into_iter();
    let command = match iter.next() {
        Some(value) => value,
        None => return Err("missing command".to_string()),
    };
    let mut positional: Vec<String> = Vec::new();
    let mut flags = std::collections::HashMap::new();
    let mut bools = std::collections::HashSet::new();
    let value_flags = [
        "--vault",
        "--vault-path",
        "--limit",
        "--out",
        "--title",
        "--tool",
        "--tag",
    ];
    while let Some(arg) = iter.next() {
        if let Some(name) = arg.strip_prefix("--") {
            let (key, inline) = match name.split_once('=') {
                Some((key, value)) => (key.to_string(), Some(value.to_string())),
                None => (name.to_string(), None),
            };
            let flag = format!("--{key}");
            if value_flags.contains(&flag.as_str()) {
                let value = match inline {
                    Some(value) => value,
                    None => iter
                        .next()
                        .ok_or_else(|| format!("{flag} requires a value"))?,
                };
                flags.insert(flag, value);
            } else {
                bools.insert(flag);
            }
        } else {
            positional.push(arg);
        }
    }
    Ok(Args {
        command,
        positional,
        flags,
        bools,
    })
}

impl Args {
    fn flag(&self, name: &str) -> Option<&str> {
        self.flags.get(name).map(String::as_str)
    }

    fn bool(&self, name: &str) -> bool {
        self.bools.contains(name)
    }

    fn vault_start(&self) -> PathBuf {
        self.flag("--vault")
            .or_else(|| self.flag("--vault-path"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

fn fail_usage(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}

fn resolve_vault(args: &Args) -> Result<PathBuf, ExitCode> {
    let start = args.vault_start();
    let root = find_vault_root(&start);
    if !root.join("wiki").is_dir() {
        eprintln!(
            "error: no vault found at or above {} (missing wiki/). Run 'kn init <path>' first.",
            start.display()
        );
        return Err(ExitCode::from(2));
    }
    Ok(root)
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() {
        print!("{HELP}");
        return ExitCode::from(2);
    }
    if raw[0] == "--version" || raw[0] == "-V" {
        println!("kn {VERSION}");
        return ExitCode::SUCCESS;
    }
    if raw[0] == "--help" || raw[0] == "-h" || raw[0] == "help" {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if raw[0] == "mcp" {
        // Pass everything through verbatim: the proxy must not interpret the server's flags.
        return cmd_mcp(&raw[1..]);
    }
    let args = match parse_args(raw) {
        Ok(args) => args,
        Err(message) => return fail_usage(&message),
    };
    match args.command.as_str() {
        "init" => cmd_init(&args),
        "skill" => cmd_skill(&args),
        "ingest" => cmd_ingest(&args),
        "lint" => cmd_lint(&args),
        "query" => cmd_query(&args),
        "graph" => cmd_graph(&args),
        other => fail_usage(&format!("unknown command '{other}' (try --help)")),
    }
}

fn cmd_init(args: &Args) -> ExitCode {
    let Some(target) = args.positional.first() else {
        return fail_usage("init requires a target path");
    };
    let report = match init_vault(Path::new(target), args.flag("--title")) {
        Ok(report) => report,
        Err(error) => return fail_usage(&format!("cannot scaffold {target}: {error}")),
    };
    if args.bool("--json") {
        println!("{}", report.to_json().render());
    } else {
        println!("vault:   {}", report.vault);
        println!("created: {} file(s)", report.created.len());
        for rel in &report.created {
            println!("  + {rel}");
        }
        if !report.skipped.is_empty() {
            println!("kept existing {} file(s) unchanged", report.skipped.len());
        }
    }
    ExitCode::SUCCESS
}

fn cmd_ingest(args: &Args) -> ExitCode {
    let Some(target) = args.positional.first() else {
        return fail_usage("ingest requires a target file or directory");
    };
    let root = match resolve_vault(args) {
        Ok(root) => root,
        Err(code) => return code,
    };
    let report = match ingest(Path::new(target), &root, args.bool("--force")) {
        Ok(report) => report,
        Err(message) => return fail_usage(&message),
    };
    if args.bool("--json") {
        println!("{}", report.to_json().render());
    } else {
        for item in &report.written {
            println!(
                "wrote   {}  ({} bytes, sha256 {})",
                item.raw,
                item.bytes,
                &item.sha256.chars().take(12).collect::<String>()
            );
        }
        for item in &report.cached {
            println!(
                "cached  {}  (sha256 {} unchanged)",
                item.raw,
                &item.sha256.chars().take(12).collect::<String>()
            );
        }
        for item in &report.skipped {
            eprintln!("skipped {}: {}", item.source, item.reason);
        }
        println!(
            "raw/: {} note(s) — next: compile them into wiki/ (see spec/04-interfaces.md)",
            report.raw_total
        );
    }
    ExitCode::SUCCESS
}

fn cmd_lint(args: &Args) -> ExitCode {
    // Same guard as query/ingest/graph. Without it, `lint --vault /nope` walked an
    // empty tree and reported "healthy · 0 md files" with exit 0 — a false green on a
    // path that does not exist.
    let root = match resolve_vault(args) {
        Ok(root) => root,
        Err(code) => return code,
    };
    let report = match run_lint(&root, args.bool("--strict")) {
        Ok(report) => report,
        Err(error) => return fail_usage(&format!("lint failed: {error}")),
    };
    if args.bool("--json") {
        println!("{}", report.to_json().render());
    } else {
        let mark = if report.is_healthy { "healthy" } else { "FINDINGS" };
        println!("{}", report.vault_path);
        println!(
            "{} · {} md files · {} wiki notes · okf {}",
            mark,
            report.total_markdown_files,
            report.total_wiki_notes,
            report.bundle_okf_version.as_deref().unwrap_or("?")
        );
        print_section("broken links", report.broken_links.iter().map(|l| {
            format!("{}: {}", l.source, l.target)
        }));
        print_section(
            "table pipe violations",
            report
                .table_invariant_violations
                .iter()
                .map(|v| format!("{}: {}", v.file, v.snippet)),
        );
        print_section("missing frontmatter", report.missing_frontmatter.iter().cloned());
        print_section(
            "conformance errors",
            report
                .conformance_errors
                .iter()
                .map(|e| format!("{}: {}", e.file, e.message)),
        );
        print_section(
            "dangling footnotes",
            report
                .dangling_footnotes
                .iter()
                .map(|f| format!("{}: {}", f.file, f.label)),
        );
        print_section(
            "stale notes",
            report
                .stale_notes
                .iter()
                .map(|n| format!("{}: {}", n.file, n.stale_after)),
        );
        print_section("stale verifications", report.stale_verification_notes.iter().cloned());
        print_section("orphan notes", report.orphan_notes.iter().cloned());
        print_section("missing from index", report.missing_from_index.iter().cloned());
        print_section(
            "log warnings",
            report
                .workspace_profile_warnings
                .iter()
                .map(|w| format!("{}: {}", w.file, w.message)),
        );
        let tiers: Vec<String> = report
            .trust_tier_counts
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        let edges: Vec<String> = report
            .epistemic_edge_counts
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        println!("\ntrust tiers: {}", tiers.join(", "));
        println!("epistemic edges: {}", edges.join(", "));
        println!(
            "not checked by this engine: {}",
            kn::lint::NOT_IMPLEMENTED.join(", ")
        );
    }
    if !report.is_healthy {
        return ExitCode::from(1);
    }
    if args.bool("--strict") && !report.strict_passed {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn print_section(label: &str, items: impl Iterator<Item = String>) {
    let collected: Vec<String> = items.collect();
    if collected.is_empty() {
        return;
    }
    println!("\n{label} ({}):", collected.len());
    for item in collected {
        println!("  - {item}");
    }
}

fn cmd_query(args: &Args) -> ExitCode {
    let Some(text) = args.positional.first() else {
        return fail_usage("query requires a search string");
    };
    let root = match resolve_vault(args) {
        Ok(root) => root,
        Err(code) => return code,
    };
    let vault = match Vault::load(&root) {
        Ok(vault) => vault,
        Err(error) => return fail_usage(&format!("cannot read vault: {error}")),
    };
    let limit: usize = args.flag("--limit").and_then(|v| v.parse().ok()).unwrap_or(10);
    let hits = search(&vault, text, limit);
    if args.bool("--json") {
        println!("{}", hits_to_json(&hits).render());
        return if hits.is_empty() {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }
    if hits.is_empty() {
        println!("no matches");
        return ExitCode::from(1);
    }
    for hit in &hits {
        println!("{:7.3}  {}", hit.score, hit.title);
        println!("         {}", hit.path);
        if !hit.excerpt.is_empty() {
            println!("         {}", hit.excerpt);
        }
    }
    ExitCode::SUCCESS
}

fn cmd_graph(args: &Args) -> ExitCode {
    let root = match resolve_vault(args) {
        Ok(root) => root,
        Err(code) => return code,
    };
    let out = PathBuf::from(args.flag("--out").unwrap_or("graph.html"));
    match export_html(&root, &out) {
        Ok(report) => {
            println!(
                "wrote {} ({} nodes, {} links, {} bytes)",
                report.out, report.nodes, report.edges, report.bytes
            );
            println!("open it in a browser; no server and no network needed");
            ExitCode::SUCCESS
        }
        Err(error) => fail_usage(&format!("cannot export graph: {error}")),
    }
}

fn split_version(name: &str) -> (String, Option<String>) {
    match name.split_once('@') {
        Some((base, version)) if !version.is_empty() => {
            (base.to_string(), Some(version.to_string()))
        }
        _ => (name.to_string(), None),
    }
}

fn cmd_skill(args: &Args) -> ExitCode {
    let Some(sub) = args.positional.first().map(String::as_str) else {
        return fail_usage("skill requires a subcommand: list | get | read");
    };
    let as_json = args.bool("--json");
    let binary_version = env!("CARGO_PKG_VERSION");
    match sub {
        "list" => {
            let entries = skill::list(args.flag("--tool"), args.flag("--tag"));
            if as_json {
                println!("{}", J::Arr(entries).render());
            } else if entries.is_empty() {
                println!("no skills match");
            } else {
                for entry in &entries {
                    let name = entry.get("name").and_then(J::as_str).unwrap_or("");
                    let version = entry.get("version").and_then(J::as_str).unwrap_or("");
                    let description = entry.get("description").and_then(J::as_str).unwrap_or("");
                    println!("{name} {version}");
                    println!("  {description}");
                    if let Some(J::Arr(references)) = entry.get("references") {
                        if !references.is_empty() {
                            let paths: Vec<&str> =
                                references.iter().filter_map(J::as_str).collect();
                            println!("  references: {}", paths.join(", "));
                        }
                    }
                }
            }
            ExitCode::SUCCESS
        }
        "get" => {
            let Some(raw_name) = args.positional.get(1) else {
                return fail_usage("skill get requires a skill name");
            };
            let (name, requested) = split_version(raw_name);
            match skill::get(&name, requested.as_deref().unwrap_or(binary_version)) {
                Ok(payload) => {
                    if as_json {
                        println!("{}", payload.render());
                    } else {
                        print!("{}", payload.get("content").and_then(J::as_str).unwrap_or(""));
                    }
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("error: {message}");
                    ExitCode::from(2)
                }
            }
        }
        "read" => {
            let (Some(raw_name), Some(path)) = (args.positional.get(1), args.positional.get(2))
            else {
                return fail_usage("skill read requires <name> <path>");
            };
            let (name, requested) = split_version(raw_name);
            match skill::read(&name, path, requested.as_deref().unwrap_or(binary_version)) {
                Ok(payload) => {
                    if as_json {
                        println!("{}", payload.render());
                    } else {
                        print!("{}", payload.get("content").and_then(J::as_str).unwrap_or(""));
                    }
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("error: {message}");
                    ExitCode::from(2)
                }
            }
        }
        other => fail_usage(&format!("unknown skill subcommand '{other}'")),
    }
}

/// Locate `kn-mcp`: explicit env, then next to this binary, then PATH.
///
/// A missing server is an error, not a silent "no tools": a host that silently gets an
/// empty tool list cannot tell a broken install from an engine without tools.
fn find_mcp_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("KN_MCP_BIN") {
        let path = PathBuf::from(explicit);
        return if path.is_file() { Some(path) } else { None };
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            let sibling = dir.join("kn-mcp");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    for dir in std::env::var("PATH").unwrap_or_default().split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(dir).join("kn-mcp");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn cmd_mcp(passthrough: &[String]) -> ExitCode {
    let Some(binary) = find_mcp_binary() else {
        eprintln!(
            "error: KN-MCP-001: kn-mcp not found. Looked at $KN_MCP_BIN, next to {}, and PATH. \
             Install both binaries: cargo install --path . --bins",
            std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "kn".to_string())
        );
        return ExitCode::from(2);
    };
    match std::process::Command::new(&binary).args(passthrough).status() {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(error) => {
            eprintln!("error: KN-MCP-002: cannot run {}: {error}", binary.display());
            ExitCode::from(2)
        }
    }
}
