//! Vault layout: directory walk, code masking, wikilink resolution, link graph.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::spec::{self, Document};

pub const IGNORED_DIR_NAMES: [&str; 6] = [".obsidian", ".git", "__pycache__", ".venv", ".agents", ".gemini"];
pub const RESERVED_BUNDLE_FILENAMES: [&str; 2] = ["index.md", "log.md"];

pub const EPISTEMIC_EDGE_TYPES: [&str; 5] = [
    "corroborates",
    "complements",
    "extends",
    "contradicts",
    "supersedes",
];

/// Strip a `\|`-escaped alias: `[[Note\|alias]]` -> `Note`.
fn wikilink_target(raw: &str) -> &str {
    match raw.split_once('|') {
        Some((left, _)) => left.trim_end_matches('\\').trim(),
        None => raw.trim(),
    }
}

pub fn epistemic_edge_keys() -> Vec<String> {
    let mut keys: Vec<String> = EPISTEMIC_EDGE_TYPES
        .iter()
        .map(|t| format!("x-kc-{t}"))
        .collect();
    keys.extend(EPISTEMIC_EDGE_TYPES.iter().map(|t| t.to_string()));
    keys
}

pub fn epistemic_edge_type(key: &str) -> Option<&'static str> {
    let mut low = key.trim().to_lowercase();
    if let Some(rest) = low.strip_prefix("x-kc-") {
        low = rest.to_string();
    }
    EPISTEMIC_EDGE_TYPES
        .iter()
        .find(|candidate| **candidate == low)
        .map(|candidate| match *candidate {
            "corroborates" => "CORROBORATES",
            "complements" => "COMPLEMENTS",
            "extends" => "EXTENDS",
            "contradicts" => "CONTRADICTS",
            _ => "SUPERSEDES",
        })
}

fn fence_line_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[ \t]*(?:>[ \t]*)*(``+|~~+)").expect("fence"))
}

fn wikilink_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\[([^\]\n]+)\]\]").expect("wikilink"))
}

fn md_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // The regex crate has no look-around: capture the optional leading `!` and skip it
    // at the call sites, which is how image syntax is excluded.
    RE.get_or_init(|| {
        Regex::new(r#"(!?)\[[^\]\n]*\]\(\s*<?([^)\s>]+)>?(?:\s+"[^"]*")?\s*\)"#)
            .expect("mdlink")
    })
}

fn scheme_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]*:").expect("scheme"))
}

/// Walk up from `start` looking for a vault (`index.md` + `wiki/`).
pub fn find_vault_root(start: &Path) -> PathBuf {
    let current = start
        .canonicalize()
        .unwrap_or_else(|_| start.to_path_buf());
    for candidate in current.ancestors() {
        if candidate.join("wiki").is_dir() && candidate.join("index.md").is_file() {
            return candidate.to_path_buf();
        }
    }
    current
}

pub fn blank_non_newline(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\n' || c == '\r' { c } else { ' ' })
        .collect()
}

fn mask_inline_code(line: &str) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let bytes = line.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'`' {
            let start = idx;
            while idx < bytes.len() && bytes[idx] == b'`' {
                idx += 1;
            }
            runs.push((start, idx));
        } else {
            idx += 1;
        }
    }
    if runs.len() < 2 {
        return line.to_string();
    }
    let mut out: Vec<u8> = line.as_bytes().to_vec();
    let mut pair = 0;
    while pair + 1 < runs.len() {
        for slot in &mut out[runs[pair].0..runs[pair + 1].1] {
            *slot = b' ';
        }
        pair += 2;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Replace fenced blocks and inline code spans with spaces, preserving line structure.
pub fn mask_code(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut fence: Option<(char, usize)> = None;
    for line in body.split_inclusive('\n') {
        let without_newline = line.trim_end_matches(['\n', '\r']);
        let matched = fence_line_re().captures(without_newline);
        match fence {
            None => match matched {
                Some(caps) => {
                    let marker = caps.get(1).map(|m| m.as_str()).unwrap_or("```");
                    let ch = marker.chars().next().unwrap_or('`');
                    fence = Some((ch, marker.len()));
                    out.push_str(&blank_non_newline(line));
                }
                None => out.push_str(&mask_inline_code(line)),
            },
            Some((ch, len)) => {
                if let Some(caps) = matched {
                    let marker = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    if marker.chars().next() == Some(ch) && marker.len() >= len {
                        fence = None;
                    }
                }
                out.push_str(&blank_non_newline(line));
            }
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct Note {
    pub rel_path: String,
    pub path: PathBuf,
    pub text: String,
    pub doc: Document,
    pub masked_body: String,
    pub base_name: String,
}

impl Note {
    fn load(root: &Path, path: &Path) -> Note {
        let text = read_lossy(path);
        let doc = spec::parse_document(&text);
        let body = if doc.has_frontmatter {
            doc.body.clone()
        } else {
            text.clone()
        };
        Note {
            rel_path: path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/"),
            path: path.to_path_buf(),
            text,
            masked_body: mask_code(&body),
            base_name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            doc,
        }
    }

    pub fn is_wiki(&self) -> bool {
        self.rel_path.starts_with("wiki/")
    }

    pub fn is_reserved(&self) -> bool {
        self.is_wiki() && RESERVED_BUNDLE_FILENAMES.contains(&file_name_lower(&self.path).as_str())
    }
}

fn file_name_lower(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn read_lossy(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

#[derive(Debug, Default)]
pub struct Vault {
    pub root: PathBuf,
    pub notes: BTreeMap<String, Note>,
    pub assets: BTreeMap<String, String>,
    pub name_index: HashMap<String, String>,
    pub bundle_okf_version: Option<String>,
}

impl Vault {
    pub fn load(root: &Path) -> std::io::Result<Vault> {
        // Resolve first: on macOS /var is a symlink to /private/var, and an unresolved root
        // makes every containment check fail silently (notes read as zero, report "healthy").
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if !root.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("vault path is not a directory: {}", root.display()),
            ));
        }
        let mut vault = Vault {
            root: root.clone(),
            ..Default::default()
        };
        let mut files: Vec<PathBuf> = Vec::new();
        walk(&root, &root, &mut files)?;
        for path in files {
            let note = Note::load(&root, &path);
            if path.extension().map(|e| e == "md").unwrap_or(false) {
                vault.notes.insert(note.rel_path.clone(), note);
            } else {
                vault.assets.insert(note.rel_path.clone(), note.base_name.clone());
            }
        }
        vault.build_name_index();
        Ok(vault)
    }

    fn build_name_index(&mut self) {
        let mut index: HashMap<String, String> = HashMap::new();
        for (rel, stem) in &self.assets {
            let name = Path::new(rel)
                .file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            index.insert(name, rel.clone());
            index.insert(stem.to_lowercase(), rel.clone());
            index.insert(rel.to_lowercase(), rel.clone());
            if let Some(rest) = rel.strip_prefix("raw/") {
                index.insert(rest.to_lowercase(), rel.clone());
            }
        }

        fn set_alias(index: &mut HashMap<String, String>, key: String, target: String) {
            let replace = match index.get(&key) {
                None => true,
                Some(existing) => {
                    !existing.ends_with(".md")
                        || target.matches('/').count() < existing.matches('/').count()
                }
            };
            if replace {
                index.insert(key, target);
            }
        }

        for (rel, note) in &self.notes {
            set_alias(&mut index, note.base_name.to_lowercase(), rel.clone());
            index.insert(rel.to_lowercase(), rel.clone());
            set_alias(
                &mut index,
                rel.trim_end_matches(".md").to_lowercase(),
                rel.clone(),
            );
            if let Some(rest) = rel.strip_prefix("wiki/") {
                set_alias(&mut index, rest.to_lowercase(), rel.clone());
                set_alias(
                    &mut index,
                    rest.trim_end_matches(".md").to_lowercase(),
                    rel.clone(),
                );
            } else if let Some(rest) = rel.strip_prefix("raw/") {
                set_alias(&mut index, rest.to_lowercase(), rel.clone());
                set_alias(
                    &mut index,
                    rest.trim_end_matches(".md").to_lowercase(),
                    rel.clone(),
                );
            }
        }
        self.name_index = index;

        let index_path = self.root.join("index.md");
        if index_path.is_file() {
            let doc = spec::parse_document(&read_lossy(&index_path));
            if doc.has_frontmatter {
                if let Some(version) = doc.yaml.get("okf_version").and_then(crate::yaml::Yaml::as_str) {
                    if !version.trim().is_empty() {
                        self.bundle_okf_version = Some(version.trim().to_string());
                    }
                }
            }
        }
    }

    pub fn is_v03_bundle(&self) -> bool {
        matches!(
            spec::parse_okf_version_tuple(self.bundle_okf_version.as_deref()),
            Some(version) if version >= (0, 3)
        )
    }

    pub fn wiki_notes(&self) -> Vec<(&String, &Note)> {
        self.notes
            .iter()
            .filter(|(_, note)| {
                note.is_wiki() && !RESERVED_BUNDLE_FILENAMES.contains(&file_name_lower(&note.path).as_str())
            })
            .collect()
    }

    pub fn resolve_wikilink(&self, target: &str) -> Option<String> {
        let mut clean = target.to_lowercase();
        if let Some(stripped) = clean.strip_suffix(".md") {
            clean = stripped.to_string();
        }
        let basename = clean.rsplit('/').next().unwrap_or(&clean).to_string();
        for key in [clean.as_str(), target.to_lowercase().as_str(), basename.as_str()] {
            if let Some(hit) = self.name_index.get(key) {
                return Some(hit.clone());
            }
        }
        for (rel, note) in &self.notes {
            if !note.doc.yaml.is_map() {
                continue;
            }
            let title = note
                .doc
                .yaml
                .get("title")
                .and_then(crate::yaml::Yaml::as_str)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if !title.is_empty() && (title == clean || title == basename) {
                return Some(rel.clone());
            }
            if let Some(crate::yaml::Yaml::Seq(aliases)) = note.doc.yaml.get("aliases") {
                for alias in aliases {
                    let text = alias.as_str().unwrap_or("").trim().to_lowercase();
                    if !text.is_empty() && (text == clean || text == basename) {
                        return Some(rel.clone());
                    }
                }
            }
        }
        None
    }

    /// Return `(wikilink targets, relative .md hrefs)` found outside code.
    pub fn outbound_links(&self, note: &Note) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut wiki_targets: BTreeSet<String> = BTreeSet::new();
        let mut md_hrefs: BTreeSet<String> = BTreeSet::new();

        for caps in wikilink_re().captures_iter(&note.masked_body) {
            let raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let target = wikilink_target(raw);
            if target.starts_with('#') {
                continue;
            }
            let target = target.split('#').next().unwrap_or("").trim();
            if !target.is_empty() {
                wiki_targets.insert(target.to_string());
            }
        }

        if note.doc.yaml.is_map() {
            let lower = lower_keys(&note.doc.yaml);
            for key in epistemic_edge_keys() {
                let Some(value) = lower.get(&key) else {
                    continue;
                };
                let items: Vec<&crate::yaml::Yaml> = match value {
                    crate::yaml::Yaml::Seq(items) => items.iter().collect(),
                    crate::yaml::Yaml::Str(_) => vec![value],
                    _ => Vec::new(),
                };
                for item in items {
                    let Some(text) = item.as_str() else {
                        continue;
                    };
                    if text.trim().is_empty() {
                        continue;
                    }
                    let mut found = false;
                    for caps in wikilink_re().captures_iter(text) {
                        let raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                        let target = wikilink_target(raw);
                        if target.is_empty() || target.starts_with('#') {
                            continue;
                        }
                        let target = target.split('#').next().unwrap_or("").trim();
                        if !target.is_empty() {
                            wiki_targets.insert(target.to_string());
                            found = true;
                        }
                    }
                    if found {
                        continue;
                    }
                    for caps in md_link_re().captures_iter(text) {
                        if caps.get(1).map(|m| m.as_str()) == Some("!") {
                            continue;
                        }
                        let href = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                        if href.is_empty() || href.starts_with('#') || href.starts_with("//") {
                            continue;
                        }
                        let clean = strip_fragment(href);
                        if !clean.is_empty() {
                            wiki_targets.insert(clean.trim_start_matches('/').to_string());
                            found = true;
                        }
                    }
                    if found {
                        continue;
                    }
                    let trimmed = text.trim();
                    if !trimmed.starts_with('#') && !trimmed.starts_with("//") && !scheme_re().is_match(trimmed) {
                        let clean = strip_fragment(trimmed);
                        if !clean.is_empty() {
                            wiki_targets.insert(clean.trim_start_matches('/').to_string());
                        }
                    }
                }
            }
            if let Some(crate::yaml::Yaml::Str(sup)) = lower.get("superseded_by") {
                let mut clean = sup.trim().trim_start_matches("[[").trim_end_matches("]]");
                clean = clean.split('|').next().unwrap_or("").trim();
                clean = clean.split('#').next().unwrap_or("").trim();
                clean = clean.split('?').next().unwrap_or("").trim();
                if !clean.is_empty() && !scheme_re().is_match(clean) && !clean.starts_with("//") {
                    wiki_targets.insert(clean.trim_start_matches('/').to_string());
                }
            }
        }

        for caps in md_link_re().captures_iter(&note.masked_body) {
            if caps.get(1).map(|m| m.as_str()) == Some("!") {
                continue;
            }
            let href = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            if href.is_empty() || href.starts_with('#') || href.starts_with("//") || scheme_re().is_match(href) {
                continue;
            }
            let clean = href.split('#').next().unwrap_or("").split('?').next().unwrap_or("").trim();
            if !clean.is_empty() && clean.to_lowercase().ends_with(".md") {
                md_hrefs.insert(clean.to_string());
            }
        }
        (wiki_targets, md_hrefs)
    }

    /// Return `(inbound map, broken links)` over all notes.
    pub fn build_graph(&self) -> (BTreeMap<String, BTreeSet<String>>, Vec<BrokenLink>) {
        let mut inbound: BTreeMap<String, BTreeSet<String>> = self
            .notes
            .keys()
            .map(|rel| (rel.clone(), BTreeSet::new()))
            .collect();
        let mut broken: Vec<BrokenLink> = Vec::new();
        let exact: HashMap<String, String> = self
            .notes
            .keys()
            .map(|rel| (rel.to_lowercase(), rel.clone()))
            .collect();

        for rel in self.notes.keys() {
            let note = &self.notes[rel];
            let (wiki_targets, md_hrefs) = self.outbound_links(note);
            for target in wiki_targets {
                match self.resolve_wikilink(&target) {
                    Some(dst) if inbound.contains_key(&dst) => {
                        inbound.get_mut(&dst).unwrap().insert(rel.clone());
                    }
                    _ => broken.push(BrokenLink {
                        source: rel.clone(),
                        target,
                    }),
                }
            }
            for href in md_hrefs {
                let decoded = percent_decode(&href).replace('\\', "/");
                let candidate = if let Some(rest) = decoded.strip_prefix('/') {
                    normalize_posix(rest)
                } else {
                    let parent = rel.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
                    if parent.is_empty() {
                        normalize_posix(&decoded)
                    } else {
                        normalize_posix(&format!("{parent}/{decoded}"))
                    }
                };
                let candidate = match candidate {
                    Some(c) => c,
                    None => continue,
                };
                if candidate.is_empty() || candidate == "." || candidate.starts_with("..") {
                    continue;
                }
                if let Some(resolved) = exact.get(&candidate.to_lowercase()) {
                    inbound.get_mut(resolved).unwrap().insert(rel.clone());
                } else if !rel.starts_with("raw/") {
                    broken.push(BrokenLink {
                        source: rel.clone(),
                        target: decoded,
                    });
                }
            }
        }
        (inbound, broken)
    }
}

fn lower_keys(value: &crate::yaml::Yaml) -> HashMap<String, crate::yaml::Yaml> {
    let mut out = HashMap::new();
    if let crate::yaml::Yaml::Map(pairs) = value {
        for (key, val) in pairs {
            out.insert(key.to_lowercase(), val.clone());
        }
    }
    out
}

fn strip_fragment(href: &str) -> String {
    percent_decode(href.split('#').next().unwrap_or("").split('?').next().unwrap_or(""))
}

fn normalize_posix(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    pub source: String,
    pub target: String,
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_symlink = entry.file_type().map(|t| t.is_symlink()).unwrap_or(true);
        if is_symlink {
            continue;
        }
        if path.is_dir() {
            if IGNORED_DIR_NAMES.contains(&name.as_str()) {
                continue;
            }
            dirs.push(path);
        } else {
            files.push(path);
        }
    }
    dirs.sort();
    files.sort();
    for file in files {
        match file.canonicalize() {
            Ok(resolved) if resolved.starts_with(root) => out.push(file),
            _ => continue,
        }
    }
    for subdir in dirs {
        walk(root, &subdir, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_hides_fenced_and_inline_code() {
        let body = "keep [[A]]\n`inline [[B]]`\n```\n[[C]]\n```\ntail [[D]]\n";
        let masked = mask_code(body);
        assert!(masked.contains("[[A]]"));
        assert!(!masked.contains("[[B]]"));
        assert!(!masked.contains("[[C]]"));
        assert!(masked.contains("[[D]]"));
        assert_eq!(masked.lines().count(), body.lines().count());
    }

    #[test]
    fn mask_keeps_line_structure() {
        let body = "```sh\necho hi\n```\n";
        let masked = mask_code(body);
        assert_eq!(masked.lines().count(), body.lines().count());
        assert!(!masked.contains("echo"));
    }

    #[test]
    fn epistemic_keys_and_types() {
        assert_eq!(epistemic_edge_type("x-kc-complements"), Some("COMPLEMENTS"));
        assert_eq!(epistemic_edge_type("contradicts"), Some("CONTRADICTS"));
        assert_eq!(epistemic_edge_type("unknown"), None);
        assert!(epistemic_edge_keys().contains(&"x-kc-supersedes".to_string()));
    }
}
