//! `kn-mcp` — MCP server over stdio.
//!
//! Deliberately its own binary (docs/agent-surface.md §4.1): a host that spawns it gets
//! nothing but stdin/stdout. It never listens on a socket, so the offline guarantee holds.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = r#"kn-mcp — MCP server for kn, over stdio (JSON-RPC 2.0, one document per line)

USAGE:
    kn-mcp [--root <dir>]

OPTIONS:
    --root <dir>   confine write tools (kn_init / kn_ingest / kn_graph) to this directory;
                   anything outside is refused with KN-SEC-001
    --version      print the version
    --help         print this help

TRANSPORT:
    stdin/stdout only. No port is opened, no daemon is left behind.

TOOLS:
    kn_lint  kn_query  kn_graph  kn_ingest  kn_init  skill_list  skill_get  skill_read
"#;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut root: Option<PathBuf> = std::env::var("KN_ROOT").ok().map(PathBuf::from);

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                match args.get(index) {
                    Some(value) => root = Some(PathBuf::from(value)),
                    None => {
                        eprintln!("error: --root requires a directory");
                        return ExitCode::from(2);
                    }
                }
            }
            "--version" | "-V" => {
                println!("kn-mcp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument '{other}' (try --help)");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    match kn::mcp::serve(stdin.lock(), stdout, root.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("KN-MCP-002: stdin/stdout failed: {error}");
            ExitCode::from(2)
        }
    }
}
