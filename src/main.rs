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

/// One entry per help topic. The global page is generated from these, so the command list
/// and the per-command details cannot drift apart.
struct CommandSpec {
    topic: &'static str,
    usage: &'static str,
    summary: &'static str,
    detail: &'static str,
}

const EXIT_CODES: &str = "EXIT CODES:
    0  success / healthy
    1  findings (lint unhealthy, --strict warnings, or query with no hits)
    2  usage or I/O error";

const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        topic: "init",
        usage: "kn init <path> [--title <T>] [--json]",
        summary: "scaffold a new OKF v0.3 vault",
        detail: r#"kn init <path> [--title <T>] [--json]

Create the bundle layout: raw/assets/, wiki/{sources,entities,concepts,patterns,synthesis}/,
root index.md (okf_version, title, description), log.md, purpose.md, and frontmatter-free
wiki/**/index.md. Existing files are never overwritten — re-running is safe.

Exit:   0 created (possibly nothing to do) | 2 cannot write

Then:   kn lint --vault <path>   # a fresh vault must be healthy
        compile raw/ into wiki/ by hand or with an agent (spec/04-interfaces.md §2)"#,
    },
    CommandSpec {
        topic: "ingest",
        usage: "kn ingest <target> [--vault <V>] [--force] [--json]",
        summary: "extract a file or directory into raw/, deduplicated by SHA-256",
        detail: r#"kn ingest <target> [--vault <V>] [--force] [--json]

Supported: .md .markdown .txt .html .htm. Office and PDF are NOT supported — export them
first. A URL is not accepted; save the page and ingest the file.

Deduplication is by SHA-256 of the source bytes (.ingest_cache.json). A repeated ingest
reports `cached` and writes nothing; `--force` rewrites.

Exit:   0 ingested or already cached
        2 target missing, or an explicitly named file has an unsupported type
           (a bulk directory scan only records such files under `skipped`)"#,
    },
    CommandSpec {
        topic: "lint",
        usage: "kn lint [--vault <V>] [--strict] [--json]",
        summary: "check links, conformance, trust tiers, staleness",
        detail: r#"kn lint [--vault <V>] [--strict] [--json]

Two health lines:
  is_healthy     no broken links, no table pipe violations, no missing frontmatter,
                 no schema errors            -> this vault is broken
  strict_passed  the above plus no orphans, no unindexed notes, no dangling footnotes,
                 no stale notes, no log order problems -> nobody maintains it

`not_implemented` lists checks this engine does NOT perform. It means "not checked", never
"checked and fine".

Exit:   0 healthy | 1 findings (with --strict: warnings count) | 2 not a vault"#,
    },
    CommandSpec {
        topic: "query",
        usage: "kn query <text> [--vault <V>] [--limit N] [--json]",
        summary: "rank notes with multi-field BM25 (no index files)",
        detail: r#"kn query <text> [--vault <V>] [--limit N] [--json]

Okapi BM25 (k1=1.5, b=0.75), weighted per field: title 3.0 / aliases 2.5 / tags 2.0 /
headings 1.5 / body 1.0. Computed on every call; there is no index to rebuild.

Spaceless text (CJK, kana, hangul) is indexed as unigrams AND bigrams, so `分区` matches
inside `未分区的日批表` and a single character query still works.

Output: path, title, score, excerpt — read `path` and open the note; the excerpt only
tells you whether it is worth opening.

Exit:   0 hits | 1 no hits | 2 not a vault"#,
    },
    CommandSpec {
        topic: "graph",
        usage: "kn graph [--vault <V>] [--out <F>]",
        summary: "export a single self-contained HTML graph",
        detail: r#"kn graph [--vault <V>] [--out <F>]

One file, no server, no network: the HTML embeds nodes, edges and note bodies (truncated at
4000 characters and marked). Open it directly in a browser.

Counting: a node is a note (root files and raw/ included); an edge is a deduplicated
inbound note pair — two notes linking each other twice still make one edge. The graph is for
locating notes, not for reading them.

Exit:   0 written | 2 not a vault or cannot write"#,
    },
    CommandSpec {
        topic: "skill",
        usage: "kn skill list|get|read ...",
        summary: "read the embedded skills (read-only, never installs)",
        detail: r#"kn skill list [--tool <T>] [--tag <X>] [--json]
kn skill get <name>[@version] [--json]
kn skill read <name> <path> [--json]

The skills ship inside the binary (compile-time embedded, no manifest file), so they cannot
drift from the engine that serves them. Nothing is written, installed or executed: `get`
returns SKILL.md plus a file index, `read` returns one reference file.

Diagnostics: KN-SKILL-001 unknown skill | KN-SKILL-002 unknown file |
             KN-SKILL-003 requires not satisfied            (all exit 2)

`kn skill list` then `kn skill get kn-compile-wiki` is the whole manual for an agent.
`kn skill <sub> --help` prints the details of one subcommand."#,
    },
    CommandSpec {
        topic: "skill list",
        usage: "kn skill list [--tool <T>] [--tag <X>] [--json]",
        summary: "list skill metadata",
        detail: r#"kn skill list [--tool <T>] [--tag <X>] [--json]

Returns name, description, version, tool, applies_to, triggers, tags, requires, reference
paths and the sha256 of SKILL.md. Metadata only — no file bodies, no timestamps, no
absolute paths, so two runs are byte-identical.

Exit:   0 always (an empty list is a valid answer)"#,
    },
    CommandSpec {
        topic: "skill get",
        usage: "kn skill get <name>[@version] [--json]",
        summary: "read SKILL.md verbatim plus a file index",
        detail: r#"kn skill get <name>[@version] [--json]

Returns content (SKILL.md verbatim), sha256 over that content, and a file index
(path/bytes/sha256 per reference). The index deliberately omits reference bodies — that is
what `kn skill read` is for.

`@version` pins the tool version the skill must run under.

Exit:   0 found | 2 KN-SKILL-001 unknown skill, or KN-SKILL-003 requires not satisfied"#,
    },
    CommandSpec {
        topic: "skill read",
        usage: "kn skill read <name> <path> [--json]",
        summary: "read one embedded reference file",
        detail: r#"kn skill read <name> <path> [--json]

Returns one reference file verbatim plus its sha256. Progressive disclosure: read this only
when SKILL.md tells you to.

Exit:   0 found | 2 KN-SKILL-002 unknown file (or 001/003 as for `get`)"#,
    },
    CommandSpec {
        topic: "mcp",
        usage: "kn mcp [--root <dir>]",
        summary: "start the MCP server (stdio) via kn-mcp",
        detail: r#"kn mcp [--root <dir>]

Proxy to the kn-mcp binary: $KN_MCP_BIN, then the directory holding kn, then $PATH. If it is
not found this exits 2 with KN-MCP-001 — it never degrades into an empty tool list, because
a host cannot tell a broken install from an engine without tools.

Transport is stdin/stdout (newline-delimited JSON-RPC 2.0). No port is opened, no daemon is
left behind. Tools: kn_lint kn_query kn_graph kn_ingest kn_init skill_list skill_get
skill_read. `--root` confines the write tools; escaping yields KN-SEC-001.

Exit:   0 server closed stdin | 2 kn-mcp missing or failed to start"#,
    },
];

fn global_help() -> String {
    let mut out = String::from(
        "kn — local-first OKF v0.3 knowledge-vault engine\n\nUSAGE:\n    kn <command> [options]\n    kn <command> --help        details for one command\n",
    );
    out.push_str("\nCOMMANDS:\n");
    for spec in COMMANDS {
        // Only top-level topics are listed here; `skill list|get|read` have their own pages.
        if spec.topic.contains(' ') {
            continue;
        }
        out.push_str(&format!("    {:<52}{}\n", spec.usage, spec.summary));
    }
    out.push_str(&format!("\n{EXIT_CODES}\n"));
    out.push_str("\nThe agent-facing manual is embedded: `kn skill list`, then `kn skill get <name>`.\n");
    out
}

/// Detail page for one topic (`lint`, `skill get`, ...).
fn command_help(topic: &str) -> Option<String> {
    let topic = topic.trim();
    COMMANDS
        .iter()
        .find(|spec| spec.topic == topic)
        .map(|spec| format!("{}\n\n{EXIT_CODES}\n", spec.detail))
}

/// Resolve which help page a parsed command line is asking for.
fn help_topic(args: &Args) -> String {
    match args.command.as_str() {
        "skill" => match args.positional.first().map(String::as_str) {
            Some(sub @ ("list" | "get" | "read")) => format!("skill {sub}"),
            _ => "skill".to_string(),
        },
        other => other.to_string(),
    }
}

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
        } else if arg == "-h" {
            bools.insert("--help".to_string());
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
        // No arguments is not an error worth an error code, but it is a usage request.
        print!("{}", global_help());
        return ExitCode::from(2);
    }
    if raw[0] == "--version" || raw[0] == "-V" {
        println!("kn {VERSION}");
        return ExitCode::SUCCESS;
    }
    if raw[0] == "--help" || raw[0] == "-h" {
        print!("{}", global_help());
        return ExitCode::SUCCESS;
    }
    if raw[0] == "help" {
        // `kn help <topic>` mirrors `kn <topic> --help`; both come from the same table.
        match raw.get(1) {
            // `kn help skill get` must reach the same page as `kn skill get --help`, so the
            // whole tail is tried as a topic before falling back to its first word.
            Some(_) => match command_help(&raw[1..].join(" ")).or_else(|| command_help(&raw[1])) {
                Some(page) => {
                    print!("{page}");
                    return ExitCode::SUCCESS;
                }
                None => {
                    eprintln!("error: unknown help topic '{}' (try `kn --help`)", raw[1..].join(" "));
                    return ExitCode::from(2);
                }
            },
            None => {
                print!("{}", global_help());
                return ExitCode::SUCCESS;
            }
        }
    }
    if raw[0] == "mcp" {
        if raw.iter().any(|arg| arg == "--help" || arg == "-h") {
            print!("{}", command_help("mcp").unwrap_or_else(global_help));
            return ExitCode::SUCCESS;
        }
        // Everything else passes through verbatim: the proxy must not interpret kn-mcp's flags.
        return cmd_mcp(&raw[1..]);
    }
    let args = match parse_args(raw) {
        Ok(args) => args,
        Err(message) => return fail_usage(&message),
    };
    if args.bool("--help") {
        // Must not execute: `kn lint --help` used to run lint and fail for lack of a vault.
        let topic = help_topic(&args);
        match command_help(&topic) {
            Some(page) => {
                print!("{page}");
                return ExitCode::SUCCESS;
            }
            None => {
                print!("{}", global_help());
                return ExitCode::SUCCESS;
            }
        }
    }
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
