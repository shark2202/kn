//! Ingest local evidence into `raw/` with SHA-256 caching.
//!
//! Extraction is stdlib-only (Markdown, plain text, HTML). Office and PDF containers are
//! deliberately out of scope — export them to Markdown/text first (`spec/02-requirements.md`
//! FR-02).

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use crate::json::J;

pub const SUPPORTED_SUFFIXES: [&str; 5] = [".md", ".markdown", ".txt", ".html", ".htm"];
pub const CACHE_NAME: &str = ".ingest_cache.json";
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const BLOCK_TAGS: [&str; 14] = [
    "p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "article", "pre",
];

#[derive(Clone, Debug)]
pub struct Written {
    pub source: String,
    pub raw: String,
    pub sha256: String,
    pub bytes: usize,
}

#[derive(Clone, Debug)]
pub struct Cached {
    pub source: String,
    pub raw: String,
    pub sha256: String,
}

#[derive(Clone, Debug)]
pub struct Skipped {
    pub source: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct IngestReport {
    pub vault: String,
    pub written: Vec<Written>,
    pub cached: Vec<Cached>,
    pub skipped: Vec<Skipped>,
    pub raw_total: usize,
}

impl IngestReport {
    pub fn to_json(&self) -> J {
        J::obj(vec![
            ("vault", J::s(self.vault.clone())),
            (
                "written",
                J::Arr(
                    self.written
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("source", J::s(item.source.clone())),
                                ("raw", J::s(item.raw.clone())),
                                ("sha256", J::s(item.sha256.clone())),
                                ("bytes", J::UInt(item.bytes)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "cached",
                J::Arr(
                    self.cached
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("source", J::s(item.source.clone())),
                                ("raw", J::s(item.raw.clone())),
                                ("sha256", J::s(item.sha256.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "skipped",
                J::Arr(
                    self.skipped
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("source", J::s(item.source.clone())),
                                ("reason", J::s(item.reason.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("raw_total", J::UInt(self.raw_total)),
        ])
    }
}

/// Stdlib HTML -> text/title extraction; skips script, style, and svg subtrees.
struct HtmlText {
    chunks: Vec<String>,
    title_parts: Vec<String>,
    skip: usize,
    in_title: bool,
}

impl HtmlText {
    fn new() -> Self {
        HtmlText {
            chunks: Vec::new(),
            title_parts: Vec::new(),
            skip: 0,
            in_title: false,
        }
    }

    fn feed(&mut self, html: &str) {
        let bytes = html.as_bytes();
        let mut idx = 0usize;
        while idx < bytes.len() {
            if bytes[idx] != b'<' {
                let start = idx;
                while idx < bytes.len() && bytes[idx] != b'<' {
                    idx += 1;
                }
                let text = decode_entities(&html[start..idx]);
                if self.in_title {
                    self.title_parts.push(text);
                } else if self.skip == 0 {
                    self.chunks.push(text);
                }
                continue;
            }
            if html[idx..].starts_with("<!--") {
                idx = html[idx..].find("-->").map(|o| idx + o + 3).unwrap_or(bytes.len());
                continue;
            }
            let Some(close) = html[idx..].find('>') else {
                break;
            };
            let tag_text = &html[idx + 1..idx + close];
            idx += close + 1;
            let mut parts = tag_text.split_whitespace();
            let raw_name = parts.next().unwrap_or("");
            let is_end = raw_name.starts_with('/');
            let name = raw_name.trim_start_matches('/').to_lowercase();
            let name = name.split('/').next().unwrap_or("").to_string();
            if is_end {
                match name.as_str() {
                    "script" | "style" | "svg" => self.skip = self.skip.saturating_sub(1),
                    "title" => self.in_title = false,
                    other if BLOCK_TAGS.contains(&other) => self.chunks.push("\n".to_string()),
                    _ => {}
                }
            } else {
                match name.as_str() {
                    "script" | "style" | "svg" => self.skip += 1,
                    "title" => self.in_title = true,
                    other if BLOCK_TAGS.contains(&other) => self.chunks.push("\n".to_string()),
                    _ => {}
                }
            }
        }
    }

    fn text(&self) -> String {
        let raw = self.chunks.join("");
        let mut lines: Vec<String> = Vec::new();
        for line in raw.split('\n') {
            let collapsed = collapse_spaces(line);
            if !collapsed.is_empty() || matches!(lines.last(), Some(last) if !last.is_empty()) {
                lines.push(collapsed);
            }
        }
        let joined = lines.join("\n");
        format!("{}\n", joined.trim())
    }

    fn title(&self) -> String {
        collapse_spaces(&self.title_parts.join(""))
    }
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        if ch == ' ' || ch == '\t' || ch == '\u{a0}' {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            other => other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| other.strip_prefix('#').and_then(|num| num.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Return `(title, text)` for a supported local file.
pub fn extract(path: &Path) -> Result<(String, String), String> {
    let suffix = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if !SUPPORTED_SUFFIXES.contains(&suffix.as_str()) {
        return Err(format!(
            "Unsupported source type '{suffix}'. Supported: {}",
            SUPPORTED_SUFFIXES.join(", ")
        ));
    }
    let raw = crate::vault::read_lossy(path);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if suffix == ".html" || suffix == ".htm" {
        let mut parser = HtmlText::new();
        parser.feed(&raw);
        let title = {
            let parsed = parser.title();
            if parsed.is_empty() {
                stem
            } else {
                parsed
            }
        };
        return Ok((title, parser.text()));
    }
    if suffix == ".md" || suffix == ".markdown" {
        let first = raw
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        let title = match first.strip_prefix("# ") {
            Some(text) if !text.trim().is_empty() => text.trim().to_string(),
            _ => stem,
        };
        return Ok((title, format!("{}\n", raw.trim())));
    }
    Ok((stem, format!("{}\n", raw.trim())))
}

fn safe_name(title: &str, fallback: &str) -> String {
    let mut cleaned = String::with_capacity(title.len());
    for ch in title.chars() {
        if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (ch as u32) < 0x20 {
            cleaned.push(' ');
        } else {
            cleaned.push(ch);
        }
    }
    let collapsed = collapse_spaces(&cleaned);
    let trimmed = collapsed.trim_matches('.').trim();
    let name = if trimmed.is_empty() { fallback } else { trimmed };
    name.chars().take(120).collect()
}

fn load_cache(vault: &Path) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let path = vault.join(CACHE_NAME);
    let Ok(text) = fs::read_to_string(&path) else {
        return out;
    };
    let Ok(parsed) = crate::json::parse(&text) else {
        return out;
    };
    if let Some(J::Obj(pairs)) = parsed.get("entries") {
        for (key, value) in pairs {
            if let Some(rel) = value.as_str() {
                out.insert(key.to_string(), rel.to_string());
            }
        }
    }
    out
}

fn save_cache(vault: &Path, cache: &std::collections::BTreeMap<String, String>) {
    let mut rendered = String::from("{\n  \"version\": 1,\n  \"entries\": {");
    for (index, (key, value)) in cache.iter().enumerate() {
        if index > 0 {
            rendered.push(',');
        }
        rendered.push_str("\n    ");
        rendered.push_str(&J::s(key.clone()).compact());
        rendered.push_str(": ");
        rendered.push_str(&J::s(value.clone()).compact());
    }
    if !cache.is_empty() {
        rendered.push_str("\n  ");
    }
    rendered.push_str("}\n}\n");
    let _ = fs::write(vault.join(CACHE_NAME), rendered);
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn collect_paths(source: &Path) -> Vec<PathBuf> {
    if source.is_file() {
        return vec![source.to_path_buf()];
    }
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack = vec![source.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        children.sort();
        for child in children.into_iter().rev() {
            if child.is_dir() {
                let name = child
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name == "raw" && dir == *source {
                    continue;
                }
                stack.push(child);
            } else {
                let suffix = child
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
                    .unwrap_or_default();
                if SUPPORTED_SUFFIXES.contains(&suffix.as_str()) {
                    out.push(child);
                }
            }
        }
    }
    out.sort();
    out
}

pub fn ingest(target: &Path, vault_root: &Path, force: bool) -> Result<IngestReport, String> {
    let vault = vault_root
        .canonicalize()
        .unwrap_or_else(|_| vault_root.to_path_buf());
    let raw_dir = vault.join("raw");
    fs::create_dir_all(&raw_dir).map_err(|e| format!("cannot create raw/: {e}"))?;

    let source = target.to_path_buf();
    if !source.exists() {
        return Err(format!("Source not found: {}", source.display()));
    }
    // An explicitly named unsupported file must fail loudly; bulk scans skip quietly.
    if source.is_file() {
        let suffix = source
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if !SUPPORTED_SUFFIXES.contains(&suffix.as_str()) {
            return Err(format!(
                "Unsupported source type '{suffix}'. Supported: {}",
                SUPPORTED_SUFFIXES.join(", ")
            ));
        }
    }

    let mut cache = load_cache(&vault);
    let mut report = IngestReport {
        vault: vault.to_string_lossy().into_owned(),
        ..Default::default()
    };

    for path in collect_paths(&source) {
        let Ok(bytes) = fs::read(&path) else {
            report.skipped.push(Skipped {
                source: path.to_string_lossy().into_owned(),
                reason: "unreadable".to_string(),
            });
            continue;
        };
        let digest = sha256_hex(&bytes);
        if !force {
            if let Some(prior) = cache.get(&digest).cloned() {
                if vault.join(&prior).is_file() {
                    report.cached.push(Cached {
                        source: path.to_string_lossy().into_owned(),
                        raw: prior,
                        sha256: digest,
                    });
                    continue;
                }
            }
        }
        let (title, text) = match extract(&path) {
            Ok(value) => value,
            Err(reason) => {
                report.skipped.push(Skipped {
                    source: path.to_string_lossy().into_owned(),
                    reason,
                });
                continue;
            }
        };
        let rel = format!(
            "raw/{}.md",
            safe_name(&title, &path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
        );
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut body = format!(
            "# {title}\n\n> Extracted evidence. Immutable once ingested.\n> source: `{file_name}` | sha256: `{digest}`\n\n{text}"
        )
        .into_bytes();
        if body.len() > MAX_OUTPUT_BYTES {
            body.truncate(MAX_OUTPUT_BYTES);
            body.extend_from_slice(b"\n\n> [truncated at 4 MiB]\n");
        }
        let out_path = vault.join(&rel);
        let Ok(canonical) = out_path
            .parent()
            .map(|p| p.to_path_buf())
            .ok_or_else(|| "output has no parent".to_string())
        else {
            continue;
        };
        fs::create_dir_all(&canonical).map_err(|e| format!("cannot create raw/: {e}"))?;
        if !out_path.starts_with(&raw_dir) {
            report.skipped.push(Skipped {
                source: path.to_string_lossy().into_owned(),
                reason: "output escapes raw/".to_string(),
            });
            continue;
        }
        fs::write(&out_path, &body).map_err(|e| format!("cannot write {rel}: {e}"))?;
        cache.insert(digest.clone(), rel.clone());
        report.written.push(Written {
            source: path.to_string_lossy().into_owned(),
            raw: rel,
            sha256: digest,
            bytes: body.len(),
        });
    }

    save_cache(&vault, &cache);
    report.raw_total = fs::read_dir(&raw_dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().map(|x| x == "md").unwrap_or(false))
                .count()
        })
        .unwrap_or(0);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_extraction_skips_scripts() {
        let html = "<html><head><title>Doc &amp; Title</title><style>x{}</style></head>\
                    <body><h1>Head</h1><script>evil()</script><p>one &lt;two&gt;</p></body></html>";
        let mut parser = HtmlText::new();
        parser.feed(html);
        assert_eq!(parser.title(), "Doc & Title");
        let text = parser.text();
        assert!(text.contains("Head"));
        assert!(text.contains("one <two>"));
        assert!(!text.contains("evil"));
        assert!(!text.contains("x{}"));
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn safe_name_strips_path_separators() {
        assert_eq!(safe_name("a/b:c", "fallback"), "a b c");
        assert_eq!(safe_name("   ", "fallback"), "fallback");
        assert_eq!(safe_name("...", "fallback"), "fallback");
    }
}
