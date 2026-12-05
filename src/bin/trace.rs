//! Requirement -> design -> test gate.
//!
//! ```text
//! cargo run --bin trace -- --check   # validate (also runs as tests/traceability.rs)
//! cargo run --bin trace -- --write   # regenerate spec/05-traceability.md
//! cargo run --bin trace -- --json    # machine readable
//! ```
//!
//! Documentation rots; a chain does not — provided the chain itself is machine-checked.
//! This enforces three directions:
//!
//! * forward  — every requirement resolves to a real design symbol and, when implemented,
//!              to real tests;
//! * reverse  — every test traces to some requirement (or is explicitly allowlisted);
//! * sideways — every requirement id appears in the narrative doc, so prose cannot
//!              silently drop a requirement.
//!
//! "Not implemented" is not a failure, but it must carry a `why_not`: silence is a false green.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kn::json::J;
use kn::yaml::{self, Yaml};

const STATUSES: [&str; 3] = ["implemented", "designed", "deferred"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn requirements_path() -> PathBuf {
    root().join("spec/requirements.yaml")
}

fn matrix_path() -> PathBuf {
    root().join("spec/05-traceability.md")
}

fn narrative_path() -> PathBuf {
    root().join("spec/02-requirements.md")
}

fn status_label(status: &str) -> &'static str {
    match status {
        "implemented" => "已实现",
        "designed" => "已设计未实现",
        _ => "显式推迟",
    }
}

fn load_requirements() -> Result<Yaml, String> {
    let path = requirements_path();
    let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    yaml::parse_unbounded(&text).map_err(|e| format!("parse {}: {e}", path.display()))
}

fn requirements_of(doc: &Yaml) -> Vec<&Yaml> {
    match doc.get("requirements") {
        Some(Yaml::Seq(items)) => items.iter().collect(),
        _ => Vec::new(),
    }
}

fn text_of(value: Option<&Yaml>) -> String {
    match value {
        Some(Yaml::Str(s)) => s.clone(),
        Some(Yaml::Int(i)) => i.to_string(),
        Some(Yaml::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// `src/x.rs::name` / `tests/x.rs::name` for every `#[test]` function.
fn collect_tests() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    collect_rs(&root().join("src"), &mut files);
    collect_rs(&root().join("tests"), &mut files);
    files.sort();
    for path in files {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root())
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let mut pending_test = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed == "#[test]" {
                pending_test = true;
                continue;
            }
            if pending_test {
                if let Some(name) = function_name(trimmed) {
                    found.push(format!("{rel}::{name}"));
                    pending_test = false;
                } else if !trimmed.is_empty() && !trimmed.starts_with("//") {
                    pending_test = false;
                }
            }
        }
    }
    found.sort();
    found
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
}

fn function_name(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("pub fn ")
        .or_else(|| line.strip_prefix("fn "))
        .or_else(|| line.strip_prefix("pub async fn "))
        .or_else(|| line.strip_prefix("async fn "))?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// True when `file` declares `symbol` as fn/struct/enum/const/mod/type.
fn declares(file: &Path, symbol: &str) -> bool {
    let Ok(text) = fs::read_to_string(file) else {
        return false;
    };
    let needles = [
        format!("fn {symbol}("),
        format!("fn {symbol}<"),
        format!("struct {symbol}"),
        format!("enum {symbol}"),
        format!("const {symbol}"),
        format!("mod {symbol}"),
        format!("type {symbol}"),
    ];
    needles.iter().any(|needle| text.contains(needle.as_str()))
}

struct Stats {
    requirements: usize,
    implemented: usize,
    designed: usize,
    deferred: usize,
    tests_total: usize,
    tests_traced: usize,
    design_refs: usize,
    test_refs: usize,
}

fn check_design_ref(rid: &str, reference: &str, problems: &mut Vec<String>) {
    let (path_part, symbol) = match reference.split_once("::") {
        Some((path, symbol)) => (path, symbol),
        None => (reference, ""),
    };
    let path = root().join(path_part);
    if !path.is_file() {
        problems.push(format!("{rid}: design ref '{path_part}' does not exist"));
        return;
    }
    if path_part.ends_with(".rs") {
        if symbol.is_empty() {
            problems.push(format!("{rid}: rust design ref '{reference}' needs ::<symbol>"));
            return;
        }
        if !declares(&path, symbol) {
            problems.push(format!(
                "{rid}: symbol '{symbol}' not found in {path_part}"
            ));
        }
        return;
    }
    // Markdown refs are file-level links pinned by requirement id, so the doc and the
    // ledger cannot drift apart without this failing.
    match fs::read_to_string(&path) {
        Ok(text) if text.contains(rid) => {}
        Ok(_) => problems.push(format!(
            "{rid}: {path_part} does not mention {rid} (doc and ledger drifted apart)"
        )),
        Err(e) => problems.push(format!("{rid}: cannot read {path_part}: {e}")),
    }
}

fn validate(doc: &Yaml, tests: &[String]) -> (Vec<String>, Stats) {
    let mut problems: Vec<String> = Vec::new();
    let allowlist: Vec<String> = match doc.get("meta").and_then(|m| m.get("untraced_allowlist")) {
        Some(Yaml::Seq(items)) => items.iter().map(|i| text_of(Some(i))).collect(),
        _ => Vec::new(),
    };

    let mut seen: Vec<String> = Vec::new();
    let mut traced: Vec<String> = Vec::new();
    let mut stats = Stats {
        requirements: 0,
        implemented: 0,
        designed: 0,
        deferred: 0,
        tests_total: tests.len(),
        tests_traced: 0,
        design_refs: 0,
        test_refs: 0,
    };

    for (index, req) in requirements_of(doc).into_iter().enumerate() {
        let rid = text_of(req.get("id")).trim().to_string();
        if !valid_id(&rid) {
            problems.push(format!(
                "requirements[{index}]: id '{rid}' must match FR-NN or NFR-NN"
            ));
            continue;
        }
        if seen.contains(&rid) {
            problems.push(format!("{rid}: duplicate id"));
        }
        seen.push(rid.clone());

        for field in ["title", "source", "statement", "acceptance", "design", "tests", "status"] {
            if req.get(field).is_none() {
                problems.push(format!("{rid}: missing field '{field}'"));
            }
        }

        let status = text_of(req.get("status")).trim().to_string();
        if !STATUSES.contains(&status.as_str()) {
            problems.push(format!("{rid}: status '{status}' not in {STATUSES:?}"));
            continue;
        }
        stats.requirements += 1;
        match status.as_str() {
            "implemented" => stats.implemented += 1,
            "designed" => stats.designed += 1,
            _ => stats.deferred += 1,
        }

        if text_of(req.get("statement")).trim().is_empty() {
            problems.push(format!("{rid}: statement is empty"));
        }
        match req.get("acceptance") {
            Some(Yaml::Seq(items)) if !items.is_empty() => {}
            _ => problems.push(format!("{rid}: acceptance must be a non-empty list")),
        }
        if status != "implemented" && text_of(req.get("why_not")).trim().is_empty() {
            problems.push(format!(
                "{rid}: status={status} requires why_not (silence is a false green)"
            ));
        }

        let design: Vec<String> = match req.get("design") {
            Some(Yaml::Seq(items)) => items.iter().map(|i| text_of(Some(i))).collect(),
            _ => {
                problems.push(format!("{rid}: design must be a non-empty list"));
                Vec::new()
            }
        };
        if design.is_empty() && req.get("design").is_some() {
            problems.push(format!("{rid}: design must be a non-empty list"));
        }
        stats.design_refs += design.len();
        for reference in &design {
            check_design_ref(&rid, reference, &mut problems);
        }

        let refs: Vec<String> = match req.get("tests") {
            Some(Yaml::Seq(items)) => items.iter().map(|i| text_of(Some(i))).collect(),
            _ => Vec::new(),
        };
        stats.test_refs += refs.len();
        for reference in &refs {
            if !tests.iter().any(|t| t == reference) {
                problems.push(format!("{rid}: test ref '{reference}' does not exist"));
            }
            if !traced.contains(reference) {
                traced.push(reference.clone());
            }
        }
        if status == "implemented" && refs.is_empty() {
            problems.push(format!("{rid}: status=implemented requires at least one test ref"));
        }
    }
    stats.tests_traced = traced.iter().filter(|t| tests.contains(t)).count();

    // Sideways: the narrative must mention every requirement.
    match fs::read_to_string(narrative_path()) {
        Ok(narrative) => {
            for rid in &seen {
                if !narrative.contains(rid.as_str()) {
                    problems.push(format!(
                        "{rid}: not mentioned in spec/02-requirements.md"
                    ));
                }
            }
        }
        Err(e) => problems.push(format!("cannot read spec/02-requirements.md: {e}")),
    }

    // Reverse: every test must trace to a requirement.
    for test in tests {
        if !traced.contains(test) && !allowlist.contains(test) {
            problems.push(format!(
                "untraced test: {test} (add it to a requirement's tests, or allowlist it)"
            ));
        }
    }
    (problems, stats)
}

fn valid_id(rid: &str) -> bool {
    let Some((prefix, rest)) = rid.split_once('-') else {
        return false;
    };
    matches!(prefix, "FR" | "NFR")
        && rest.len() == 2
        && rest.chars().all(|c| c.is_ascii_digit())
}

fn render_matrix(doc: &Yaml, stats: &Stats) -> String {
    let meta = doc.get("meta");
    let repo = text_of(meta.and_then(|m| m.get("baseline")).and_then(|b| b.get("repo")));
    let version = text_of(meta.and_then(|m| m.get("baseline")).and_then(|b| b.get("version")));
    let commit = text_of(meta.and_then(|m| m.get("baseline")).and_then(|b| b.get("commit")));
    let spec = text_of(meta.and_then(|m| m.get("spec")));

    let mut out = String::new();
    out.push_str("# 追溯矩阵（由 `cargo run --bin trace -- --write` 生成，勿手改）\n\n");
    out.push_str(&format!(
        "对等基线：`{}` v{} @ `{}` · 规范：{}\n\n",
        repo, version, commit, spec
    ));
    out.push_str(&format!(
        "需求 {} 条（已实现 {} · 已设计未实现 {} · 显式推迟 {}）· 测试 {} 个（已追溯 {}）· 设计引用 {} 条 · 测试引用 {} 条\n\n",
        stats.requirements,
        stats.implemented,
        stats.designed,
        stats.deferred,
        stats.tests_total,
        stats.tests_traced,
        stats.design_refs,
        stats.test_refs
    ));

    for status in STATUSES {
        let rows: Vec<&Yaml> = requirements_of(doc)
            .into_iter()
            .filter(|r| text_of(r.get("status")).trim() == status)
            .collect();
        if rows.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "## {}（{}）\n\n| 需求 | 标题 | 来源 | 设计 | 测试 |\n| :--- | :--- | :--- | :--- | :--- |\n",
            status_label(status),
            rows.len()
        ));
        for req in rows {
            let design: Vec<String> = match req.get("design") {
                Some(Yaml::Seq(items)) => items
                    .iter()
                    .map(|i| format!("`{}`", text_of(Some(i))))
                    .collect(),
                _ => Vec::new(),
            };
            let test_count = match req.get("tests") {
                Some(Yaml::Seq(items)) => items.len(),
                _ => 0,
            };
            let test_cell = if test_count == 0 {
                "—".to_string()
            } else {
                format!("{test_count} 个")
            };
            out.push_str(&format!(
                "| **{}** | {} | {} | {} | {} |\n",
                text_of(req.get("id")),
                text_of(req.get("title")),
                text_of(req.get("source")),
                design.join("<br>"),
                test_cell
            ));
        }
        out.push('\n');
    }

    out.push_str("## 未实现项的理由（沉默的缺席＝假绿）\n\n");
    let unimplemented: Vec<&Yaml> = requirements_of(doc)
        .into_iter()
        .filter(|r| text_of(r.get("status")).trim() != "implemented")
        .collect();
    if unimplemented.is_empty() {
        out.push_str("无。\n");
    } else {
        for req in unimplemented {
            let why = text_of(req.get("why_not"))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!(
                "- **{}**（{}）：{}\n",
                text_of(req.get("id")),
                status_label(text_of(req.get("status")).trim()),
                why
            ));
        }
    }
    out.push('\n');
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let write = args.iter().any(|a| a == "--write");
    let as_json = args.iter().any(|a| a == "--json");

    let doc = match load_requirements() {
        Ok(doc) => doc,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    let tests = collect_tests();
    let (mut problems, stats) = validate(&doc, &tests);
    let rendered = render_matrix(&doc, &stats);

    if write {
        match fs::write(matrix_path(), format!("{rendered}\n")) {
            Ok(_) => println!("wrote spec/05-traceability.md"),
            Err(e) => {
                eprintln!("error: cannot write matrix: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        match fs::read_to_string(matrix_path()) {
            Ok(existing) if existing.trim() == rendered.trim() => {}
            Ok(_) => problems.push(
                "spec/05-traceability.md is stale; run `cargo run --bin trace -- --write`"
                    .to_string(),
            ),
            Err(_) => problems.push("spec/05-traceability.md is missing; run --write".to_string()),
        }
    }

    if as_json {
        let payload = J::obj(vec![
            ("ok", J::Bool(problems.is_empty())),
            (
                "problems",
                J::Arr(problems.iter().cloned().map(J::s).collect()),
            ),
            ("requirements", J::UInt(stats.requirements)),
            ("implemented", J::UInt(stats.implemented)),
            ("designed", J::UInt(stats.designed)),
            ("deferred", J::UInt(stats.deferred)),
            ("tests_total", J::UInt(stats.tests_total)),
            ("tests_traced", J::UInt(stats.tests_traced)),
        ]);
        println!("{}", payload.render());
    } else {
        for problem in &problems {
            eprintln!("FAIL  {problem}");
        }
        println!(
            "{} · {} requirements ({} implemented / {} designed / {} deferred) · {}/{} tests traced",
            if problems.is_empty() { "ok" } else { "FAILED" },
            stats.requirements,
            stats.implemented,
            stats.designed,
            stats.deferred,
            stats.tests_traced,
            stats.tests_total
        );
    }
    if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
