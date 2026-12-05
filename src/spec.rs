//! OKF v0.3 concept semantics: frontmatter splitting, trust tiers, staleness, path
//! resolution, conformance validation.
//!
//! Behavioural contract is pinned by `tests/parity.rs` against reports frozen from
//! GoogleCloudPlatform/knowledge-compiler `vault-lint --json` (commit 8d6e9e0).

use regex::Regex;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::yaml::{self, Yaml};

pub const SUPPORTED_OKF_VERSION: &str = "0.3";
pub const VALID_STATUSES: [&str; 3] = ["draft", "stable", "deprecated"];

fn date_only_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})$").expect("date regex"))
}

fn datetime_offset_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\d{4}-\d{2}-\d{2}[Tt]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:[Zz]|[+-]\d{2}:\d{2})$")
            .expect("datetime regex")
    })
}

fn scheme_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]*:").expect("scheme regex"))
}

fn actor_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([^\s/:]+/\S+|[A-Za-z][A-Za-z0-9+.-]*:\S+)$").expect("actor regex")
    })
}

fn computation_heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]{0,3}(#{1,6})[ \t]+Computation\b").expect("comp heading"))
}

fn heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]{0,3}(#{1,6})[ \t]+.+?[ \t]*$").expect("heading"))
}

fn fence_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]*(?:`{3,}|~{3,})[^\r\n]*$").expect("fence"))
}

fn footnote_def_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]*\[\^([^\]\s]+)\][ \t]*:").expect("fn def"))
}

fn footnote_ref_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // `(?!:)` look-ahead is unsupported by the regex crate; callers skip definitions by
    // checking the byte after the match (see `footnote_refs`).
    RE.get_or_init(|| Regex::new(r"\[\^([^\]\s]+)\]").expect("fn ref"))
}

/// Footnote references `[^id]`, excluding definitions `[^id]:`.
fn footnote_refs(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for caps in footnote_ref_re().captures_iter(body) {
        let Some(whole) = caps.get(0) else { continue };
        if body.as_bytes().get(whole.end()) == Some(&b':') {
            continue;
        }
        let label = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        if !label.is_empty() && !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

// --------------------------------------------------------------------------- //
// 时间（不引 chrono：只需要 epoch 秒比较）
// --------------------------------------------------------------------------- //
/// Howard Hinnant 的 days_from_civil：公历日期 → 1970-01-01 起的天数。
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m as i64) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + (d as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Parse a `YYYY-MM-DD` date or an RFC 3339 timestamp into UTC epoch seconds.
pub fn parse_iso_datetime(raw: &str, require_offset: bool) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7F) {
        return None;
    }
    if let Some(caps) = date_only_re().captures(s) {
        let y: i64 = caps.get(1)?.as_str().parse().ok()?;
        let m: u32 = caps.get(2)?.as_str().parse().ok()?;
        let d: u32 = caps.get(3)?.as_str().parse().ok()?;
        if m == 0 || m > 12 || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        return Some(days_from_civil(y, m, d) * 86_400);
    }
    if require_offset && !datetime_offset_re().is_match(s) {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let mo: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let sec: i64 = s.get(17..19)?.parse().ok()?;
    if mo == 0 || mo > 12 || d == 0 || d > days_in_month(y, mo) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut offset = 0i64;
    let rest = &s[19..];
    if let Some(stripped) = rest.strip_prefix('.') {
        let frac_end = stripped
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(stripped.len());
        let tail = &stripped[frac_end..];
        if let Some(tz) = tail.strip_prefix(['Z', 'z']) {
            if !tz.is_empty() {
                return None;
            }
        } else if tail.is_empty() {
            if require_offset {
                return None;
            }
        } else {
            offset = parse_offset(tail)?;
        }
    } else if let Some(tz) = rest.strip_prefix(['Z', 'z']) {
        if !tz.is_empty() {
            return None;
        }
    } else if rest.is_empty() {
        if require_offset {
            return None;
        }
    } else {
        offset = parse_offset(rest)?;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

fn parse_offset(text: &str) -> Option<i64> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'+' => (1i64, &text[1..]),
        b'-' => (-1i64, &text[1..]),
        _ => return None,
    };
    let (hh, mm) = rest.split_once(':')?;
    let hh: i64 = hh.parse().ok()?;
    let mm: i64 = mm.parse().ok()?;
    if mm > 59 {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60))
}

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// --------------------------------------------------------------------------- //
// frontmatter
// --------------------------------------------------------------------------- //
#[derive(Clone, Debug, Default)]
pub struct Document {
    pub text: String,
    pub prefix: String,
    pub yaml_text: Option<String>,
    pub body: String,
    pub yaml: Yaml,
    pub errors: Vec<String>,
    pub has_frontmatter: bool,
}

/// Split into `(fence_prefix, yaml_text, body)`; no closed block means `None`.
pub fn split_frontmatter(content: &str) -> (String, Option<String>, String) {
    let bom = if content.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    let text = &content[bom.len()..];
    if !text.starts_with("---") {
        return (String::new(), None, content.to_string());
    }
    let Some(header_end) = fence_end(text, 0) else {
        return (String::new(), None, content.to_string());
    };
    let yaml_text = text[header_end.0..header_end.1].to_string();
    let body_start = header_end.2;
    let mut prefix = String::from(bom);
    prefix.push_str(&text[..body_start]);
    (prefix, Some(yaml_text), text[body_start..].to_string())
}

/// Locate `---` fence: returns `(yaml_start, yaml_end, body_start)`.
fn fence_end(text: &str, from: usize) -> Option<(usize, usize, usize)> {
    let bytes = text.as_bytes();
    // Opening fence must be `---` followed by end-of-line or whitespace.
    let mut idx = from;
    if !bytes[idx..].starts_with(b"---") {
        return None;
    }
    idx += 3;
    while idx < bytes.len() && (bytes[idx] == b' ' || bytes[idx] == b'\t') {
        idx += 1;
    }
    if idx >= bytes.len() {
        return None;
    }
    if bytes[idx] != b'\n' && !(bytes[idx] == b'\r' && bytes.get(idx + 1) == Some(&b'\n')) {
        return None;
    }
    let yaml_start = if bytes[idx] == b'\r' { idx + 2 } else { idx + 1 };

    // Find a closing `---` at the start of a line.
    let mut line_start = yaml_start;
    while line_start <= bytes.len() {
        if bytes[line_start..].starts_with(b"---") {
            let mut end = line_start + 3;
            while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
                end += 1;
            }
            if end >= bytes.len() {
                return Some((yaml_start, trim_trailing_newline(text, line_start), bytes.len()));
            }
            if bytes[end] == b'\n' {
                return Some((yaml_start, trim_trailing_newline(text, line_start), end + 1));
            }
            if bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
                return Some((yaml_start, trim_trailing_newline(text, line_start), end + 2));
            }
        }
        match text[line_start..].find('\n') {
            Some(offset) => line_start += offset + 1,
            None => return None,
        }
    }
    None
}

fn trim_trailing_newline(text: &str, upto: usize) -> usize {
    let mut end = upto;
    let bytes = text.as_bytes();
    if end > 0 && bytes[end - 1] == b'\n' {
        end -= 1;
        if end > 0 && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    end
}

pub fn has_unclosed_fence(content: &str) -> bool {
    let bom = if content.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    let text = &content[bom.len()..];
    if !text.starts_with("---") {
        return false;
    }
    let mut idx = 3;
    while text.as_bytes().get(idx) == Some(&b' ') || text.as_bytes().get(idx) == Some(&b'\t') {
        idx += 1;
    }
    let opening_only = matches!(text.as_bytes().get(idx), None)
        || text.as_bytes().get(idx) == Some(&b'\n')
        || (text.as_bytes().get(idx) == Some(&b'\r') && text.as_bytes().get(idx + 1) == Some(&b'\n'));
    opening_only && fence_end(text, 0).is_none()
}

pub fn parse_document(text: &str) -> Document {
    let (prefix, yaml_text, body) = split_frontmatter(text);
    let mut doc = Document {
        text: text.to_string(),
        prefix,
        has_frontmatter: yaml_text.is_some(),
        body,
        yaml_text: yaml_text.clone(),
        yaml: Yaml::Map(Vec::new()),
        errors: Vec::new(),
    };
    if let Some(raw) = yaml_text {
        match yaml::parse(&raw) {
            Ok(value) => {
                if value.is_map() {
                    doc.yaml = value;
                } else {
                    doc.errors
                        .push("Frontmatter must be a YAML mapping".to_string());
                }
            }
            Err(message) => doc.errors.push(message),
        }
    }
    doc
}

// --------------------------------------------------------------------------- //
// 认知层
// --------------------------------------------------------------------------- //
pub fn normalize_verified_list(value: Option<&Yaml>) -> Vec<Yaml> {
    match value {
        None | Some(Yaml::Null) => Vec::new(),
        Some(Yaml::Map(_)) => vec![value.cloned().unwrap()],
        Some(Yaml::Seq(items)) => items.iter().filter(|i| i.is_map()).cloned().collect(),
        _ => Vec::new(),
    }
}

pub fn generated_at(fm: &Yaml) -> Option<i64> {
    let gen = fm.get("generated")?;
    if !gen.is_map() {
        return None;
    }
    let raw = gen.get("at")?;
    let text = raw.as_str()?;
    if text.trim().is_empty() {
        return None;
    }
    parse_iso_datetime(text, true)
}

pub fn derive_trust_tier(fm: &Yaml) -> &'static str {
    if !fm.is_map() {
        return "unverified";
    }
    let gen = generated_at(fm);
    let mut has_machine = false;
    for entry in normalize_verified_list(fm.get("verified")) {
        let Some(by) = entry.get("by").and_then(Yaml::as_str) else {
            continue;
        };
        let by = by.trim();
        if by.is_empty() {
            continue;
        }
        if let Some(gen_at) = gen {
            match entry.get("at").and_then(Yaml::as_str).and_then(|at| parse_iso_datetime(at, true)) {
                Some(at) if at >= gen_at => {}
                _ => continue,
            }
        }
        if let Some(rest) = by.strip_prefix("human:") {
            if !rest.trim().is_empty() {
                return "human-reviewed";
            }
        } else {
            has_machine = true;
        }
    }
    if has_machine {
        "machine-confirmed"
    } else {
        "unverified"
    }
}

pub fn has_stale_verifications(fm: &Yaml) -> bool {
    let Some(gen_at) = generated_at(fm) else {
        return false;
    };
    let mut times: Vec<i64> = Vec::new();
    for entry in normalize_verified_list(fm.get("verified")) {
        let Some(by) = entry.get("by").and_then(Yaml::as_str) else {
            continue;
        };
        if by.trim().is_empty() {
            continue;
        }
        if let Some(at) = entry.get("at").and_then(Yaml::as_str).and_then(|at| parse_iso_datetime(at, true)) {
            times.push(at);
        }
    }
    !times.is_empty() && times.iter().all(|t| *t < gen_at)
}

pub fn is_stale(fm: &Yaml, now: i64) -> bool {
    let Some(raw) = fm.get("stale_after") else {
        return false;
    };
    let text = match raw {
        Yaml::Str(s) => s.clone(),
        Yaml::Null => return false,
        other => format!("{other:?}"),
    };
    if text.trim().is_empty() {
        return false;
    }
    match parse_iso_datetime(&text, true) {
        Some(at) => now >= at,
        None => true, // fail-closed
    }
}

pub fn is_current_status(fm: &Yaml) -> bool {
    match fm.get("status") {
        None | Some(Yaml::Null) => true,
        Some(Yaml::Str(s)) => {
            let cleaned = s.trim();
            cleaned.is_empty() || cleaned == "stable" || cleaned == "draft"
        }
        Some(_) => false,
    }
}

pub fn is_valid_actor(value: &str) -> bool {
    let s = value.trim();
    if s.is_empty() || !actor_re().is_match(s) {
        return false;
    }
    if let Some((_, rest)) = s.split_once(':') {
        if rest.trim().is_empty() {
            return false;
        }
    }
    true
}

// --------------------------------------------------------------------------- //
// 路径
// --------------------------------------------------------------------------- //
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    External,
    Found,
    Fallback,
    Missing,
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn resolve_target_path(
    bundle_root: &Path,
    source_file: &Path,
    target: &str,
    field: bool,
    okf_version: Option<&str>,
) -> (PathKind, Option<PathBuf>) {
    let raw = target.trim();
    if raw.is_empty() || scheme_re().is_match(raw) || raw.starts_with("//") {
        return (PathKind::External, None);
    }
    let clean: String = percent_decode(raw.split('#').next().unwrap_or(""))
        .split('?')
        .next()
        .unwrap_or("")
        .to_string();
    let Ok(root) = std::fs::canonicalize(bundle_root) else {
        return (PathKind::Missing, None);
    };
    if clean.is_empty() {
        return (PathKind::Found, Some(source_file.to_path_buf()));
    }
    let base = if clean.starts_with('/') {
        root.clone()
    } else {
        match std::fs::canonicalize(source_file.parent().unwrap_or(&root)) {
            Ok(parent) => parent,
            Err(_) => root.clone(),
        }
    };
    let candidate = normalize(&base.join(clean.trim_start_matches('/')));
    if !candidate.starts_with(&root) {
        return (PathKind::External, None);
    }
    if candidate.exists() {
        return (PathKind::Found, Some(candidate));
    }
    let declared = parse_okf_version_tuple(okf_version);
    let allow_fallback = declared.is_none() || matches!(declared, Some(v) if v <= (0, 2));
    if field && allow_fallback && !clean.starts_with('/') {
        let alt = normalize(&root.join(&clean));
        if !alt.starts_with(&root) {
            return (PathKind::Missing, None);
        }
        if alt.exists() {
            return (PathKind::Fallback, Some(alt));
        }
    }
    (PathKind::Missing, None)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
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

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn parse_okf_version_tuple(version: Option<&str>) -> Option<(u32, u32)> {
    let value = version?.trim();
    let mut parts = value
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let major = parts.next()?;
    let minor = parts.next().unwrap_or(0);
    Some((major, minor))
}

// --------------------------------------------------------------------------- //
// 校验
// --------------------------------------------------------------------------- //
#[derive(Clone, Debug)]
pub struct Validation {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub has_frontmatter: bool,
    pub trust_tier: &'static str,
    pub is_stale: bool,
    pub stale_after: String,
    pub stale_verifications: bool,
    pub source_ids: Vec<String>,
    pub missing_footnotes: Vec<String>,
}

impl Default for Validation {
    fn default() -> Self {
        Validation {
            errors: Vec::new(),
            warnings: Vec::new(),
            has_frontmatter: false,
            // A note without parseable frontmatter is unverified, never "" — an empty tier
            // key would silently create a fourth bucket in `trust_tier_counts`.
            trust_tier: "unverified",
            is_stale: false,
            stale_after: String::new(),
            stale_verifications: false,
            source_ids: Vec::new(),
            missing_footnotes: Vec::new(),
        }
    }
}

pub fn count_computation_fences(body: &str) -> usize {
    let Some(caps) = computation_heading_re().captures(body) else {
        return 0;
    };
    let level = caps.get(1).map(|m| m.as_str().len()).unwrap_or(1);
    let start = caps.get(0).map(|m| m.end()).unwrap_or(0);
    let mut section_end = body.len();
    for heading in heading_re().find_iter(&body[start..]) {
        let text = heading.as_str();
        let hashes = text.chars().take_while(|c| *c == '#').count();
        if hashes <= level {
            section_end = start + heading.start();
            break;
        }
    }
    fence_re().find_iter(&body[start..section_end]).count()
}

pub fn validate_concept(
    doc: &Document,
    bundle_root: &Path,
    file_path: &Path,
    okf_version: Option<&str>,
    masked_body: &str,
) -> Validation {
    let mut out = Validation {
        has_frontmatter: doc.has_frontmatter,
        ..Default::default()
    };
    if !doc.has_frontmatter {
        out.errors.push("Missing YAML frontmatter block".to_string());
        return out;
    }
    if !doc.errors.is_empty() {
        out.errors = doc.errors.clone();
        out.has_frontmatter = false;
        return out;
    }
    let fm = &doc.yaml;
    let body = masked_body;

    let concept_type = fm.get("type").and_then(Yaml::as_str).map(str::trim).unwrap_or("");
    if concept_type.is_empty() {
        out.errors.push(
            "Missing or invalid required frontmatter field 'type' (must be a non-empty string)"
                .to_string(),
        );
    }

    let status = fm.get("status").and_then(Yaml::as_str).unwrap_or("").trim();
    if let Some(raw) = fm.get("status") {
        match raw {
            Yaml::Str(s) if !s.trim().is_empty() && !VALID_STATUSES.contains(&s.trim()) => out
                .warnings
                .push("'status' must be one of draft|stable|deprecated (OKF v0.3 §5.4)".to_string()),
            Yaml::Str(_) | Yaml::Null => {}
            _ => out
                .warnings
                .push("'status' must be one of draft|stable|deprecated (OKF v0.3 §5.4)".to_string()),
        }
    }
    if let Some(Yaml::Str(sup)) = fm.get("superseded_by") {
        if !sup.trim().is_empty() && status != "deprecated" {
            out.warnings
                .push("'superseded_by' requires 'status: deprecated' (OKF v0.3 §5.4)".to_string());
        }
    }
    if matches!(fm.get("tags"), Some(Yaml::Str(_))) {
        out.warnings
            .push("Write 'tags' as a YAML list of strings (OKF v0.3 §4.1)".to_string());
    }

    // §5.1 sources
    let mut source_ids: Vec<String> = Vec::new();
    if let Some(raw_sources) = fm.get("sources") {
        let items: Vec<&Yaml> = match raw_sources {
            Yaml::Null => Vec::new(),
            Yaml::Seq(items) => items.iter().collect(),
            Yaml::Map(_) => vec![raw_sources],
            _ => {
                out.errors.push("Frontmatter 'sources' must be a list".to_string());
                Vec::new()
            }
        };
        for item in items {
            match item {
                Yaml::Str(_) => out.warnings.push(
                    "Legacy string 'sources' entry; use {id, resource} (OKF v0.2 profile)"
                        .to_string(),
                ),
                Yaml::Map(_) => {
                    let resource = item.get("resource").and_then(Yaml::as_str).unwrap_or("");
                    if resource.trim().is_empty() {
                        out.errors.push(
                            "Every 'sources' entry requires a non-empty 'resource' (OKF v0.3 §5.1)"
                                .to_string(),
                        );
                    } else {
                        let (kind, _) =
                            resolve_target_path(bundle_root, file_path, resource, true, okf_version);
                        match kind {
                            PathKind::Missing => out
                                .warnings
                                .push(format!("Unresolved 'sources[].resource': {resource}")),
                            PathKind::Fallback => out.warnings.push(format!(
                                "'sources[].resource' resolved only by v0.2 bundle-root fallback: {resource}"
                            )),
                            _ => {}
                        }
                    }
                    if let Some(id) = item.get("id") {
                        match id.as_str() {
                            Some(text) if !text.trim().is_empty() => {
                                source_ids.push(text.trim().to_string())
                            }
                            _ => out
                                .errors
                                .push("'sources[].id' must be a non-empty string".to_string()),
                        }
                    }
                    if let Some(author) = item.get("author") {
                        if let Some(text) = author.as_str() {
                            if !text.is_empty() && !is_valid_actor(text) {
                                out.warnings.push(
                                    "'sources[].author' must be an OKF §7 actor string".to_string(),
                                );
                            }
                        }
                    }
                }
                _ => out
                    .errors
                    .push("Frontmatter 'sources' entries must be mappings".to_string()),
            }
        }
    }

    // §5.2 generated
    if let Some(gen) = fm.get("generated") {
        if !matches!(gen, Yaml::Null) {
            match gen {
                Yaml::Map(_) => {
                    let by = gen.get("by").and_then(Yaml::as_str).unwrap_or("");
                    if by.trim().is_empty() {
                        out.warnings.push(
                            "'generated' should be a mapping with a non-empty 'by' actor (OKF v0.3 §5.2)"
                                .to_string(),
                        );
                    } else {
                        if !is_valid_actor(by) {
                            out.warnings
                                .push("'generated.by' must be an OKF §7 actor string".to_string());
                        }
                        if let Some(at) = gen.get("at").and_then(Yaml::as_str) {
                            if !at.is_empty() && parse_iso_datetime(at, true).is_none() {
                                out.warnings.push(
                                    "'generated.at' must be an RFC 3339 timestamp with a UTC offset"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
                _ => out.warnings.push(
                    "'generated' should be a mapping with a non-empty 'by' actor (OKF v0.3 §5.2)"
                        .to_string(),
                ),
            }
        }
    }

    // §5.3 verified
    if let Some(raw) = fm.get("verified") {
        if !matches!(raw, Yaml::Null) {
            match raw {
                Yaml::Map(_) | Yaml::Seq(_) => {
                    if let Yaml::Seq(items) = raw {
                        if items.iter().any(|i| !i.is_map()) {
                            out.errors.push(
                                "Every entry in frontmatter 'verified' must be a mapping".to_string(),
                            );
                        }
                    }
                    for entry in normalize_verified_list(Some(raw)) {
                        let by = entry.get("by").and_then(Yaml::as_str).unwrap_or("");
                        if by.trim().is_empty() {
                            out.errors.push(
                                "Every 'verified' entry requires a non-empty 'by' actor (OKF v0.3 §5.3)"
                                    .to_string(),
                            );
                        } else if by.trim() == "human:" {
                            out.errors.push(
                                "'verified.by' must include a human id after 'human:'".to_string(),
                            );
                        } else if !is_valid_actor(by) {
                            out.warnings
                                .push("'verified.by' must be an OKF §7 actor string".to_string());
                        }
                        match entry.get("at").and_then(Yaml::as_str) {
                            None | Some("") => out.warnings.push(
                                "Every 'verified' entry requires 'at' (OKF v0.3 §5.3)".to_string(),
                            ),
                            Some(at) => {
                                if parse_iso_datetime(at, true).is_none() {
                                    out.warnings.push(
                                        "'verified.at' must be an RFC 3339 timestamp with a UTC offset"
                                            .to_string(),
                                    );
                                }
                            }
                        }
                    }
                }
                _ => out.errors.push(
                    "Frontmatter 'verified' must be a mapping or list of mappings".to_string(),
                ),
            }
        }
    }
    if has_stale_verifications(fm) {
        out.warnings.push(
            "All verification events predate 'generated.at' and confer no trust (OKF v0.3 §5.3)"
                .to_string(),
        );
    }

    // §5.5 stale_after
    if let Some(raw) = fm.get("stale_after") {
        let text = match raw {
            Yaml::Str(s) => s.clone(),
            Yaml::Null => String::new(),
            other => format!("{other:?}"),
        };
        if !text.trim().is_empty() {
            out.stale_after = text.clone();
            if parse_iso_datetime(&text, true).is_none() {
                // Python's `!r` renders single quotes; keep the message byte-identical.
                out.errors.push(format!(
                    "Invalid RFC 3339 date/datetime in 'stale_after': '{text}'"
                ));
                out.is_stale = true;
            } else if is_stale(fm, now_epoch()) {
                out.is_stale = true;
                out.warnings
                    .push("Note is past 'stale_after' (OKF v0.3 §5.5)".to_string());
            }
        }
    }

    // §5.1 footnote citations: only enforced when the note opts into citations
    let defined: Vec<String> = footnote_def_re()
        .captures_iter(body)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .collect();
    let mut missing: Vec<String> = Vec::new();
    for label in footnote_refs(body) {
        if source_ids.contains(&label) || defined.contains(&label) {
            continue;
        }
        missing.push(label);
    }
    if !(source_ids.is_empty() && defined.is_empty()) && !missing.is_empty() {
        out.errors.push(format!(
            "Unresolved footnote citation(s) in body matching neither sources[].id nor [^id]: definitions: {}",
            missing.join(", ")
        ));
        out.missing_footnotes = missing;
    }

    // §10.2-§10.3 Attested Computation
    if concept_type == "Attested Computation" {
        let has_heading = computation_heading_re().is_match(body);
        let has_field = fm
            .get("computation")
            .and_then(Yaml::as_str)
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let fences = count_computation_fences(body);
        if !has_field && !has_heading {
            out.errors.push(
                "Attested Computation concept requires either a 'computation' frontmatter field or a '# Computation' heading with a fenced code block (OKF v0.3 §10.3)"
                    .to_string(),
            );
        } else if has_field && fences > 0 {
            out.warnings.push(
                "Attested Computation declares both 'computation' path and an inline block (OKF v0.3 §10.3)"
                    .to_string(),
            );
        } else if has_heading && fences == 0 {
            out.warnings.push(
                "Attested Computation '# Computation' section has no fenced block (OKF v0.3 §10.3)"
                    .to_string(),
            );
        } else if fences > 1 {
            out.warnings.push(
                "Attested Computation has multiple fenced blocks; consumers use the first (OKF v0.3 §10.3)"
                    .to_string(),
            );
        }
        for key in ["executor", "attester"] {
            if let Some(value) = fm.get(key) {
                if matches!(value, Yaml::Null) {
                    continue;
                }
                let ok = value
                    .get("resource")
                    .and_then(Yaml::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !ok {
                    out.warnings.push(format!(
                        "'{key}' must be a mapping with a non-empty 'resource' (OKF v0.3 §10.2)"
                    ));
                }
            }
        }
    }

    out.trust_tier = derive_trust_tier(fm);
    out.stale_verifications = has_stale_verifications(fm);
    out.source_ids = source_ids;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fm(text: &str) -> Yaml {
        yaml::parse(text).expect("yaml")
    }

    #[test]
    fn trust_tiers() {
        assert_eq!(derive_trust_tier(&fm("")), "unverified");
        assert_eq!(
            derive_trust_tier(&fm("verified:\n  - by: process:ci\n    at: \"2026-01-01T00:00:00Z\"")),
            "machine-confirmed"
        );
        assert_eq!(
            derive_trust_tier(&fm(
                "verified:\n  - by: process:ci\n    at: \"2026-01-01T00:00:00Z\"\n  - by: \"human:alice\"\n    at: \"2026-01-02T00:00:00Z\""
            )),
            "human-reviewed"
        );
        assert_eq!(
            derive_trust_tier(&fm("verified:\n  - by: \"human:\"\n    at: \"2026-01-01T00:00:00Z\"")),
            "unverified"
        );
    }

    #[test]
    fn verification_older_than_generated_confers_no_trust() {
        let value = fm("generated:\n  by: kn/0.1.0\n  at: \"2026-02-01T00:00:00Z\"\nverified:\n  - by: \"human:alice\"\n    at: \"2026-01-01T00:00:00Z\"");
        assert_eq!(derive_trust_tier(&value), "unverified");
        assert!(has_stale_verifications(&value));
    }

    #[test]
    fn naive_timestamps() {
        let gated = fm("generated:\n  by: kn/0.1.0\n  at: \"2025-01-01T00:00:00Z\"\nverified:\n  - by: \"human:alice\"\n    at: \"2026-01-01T00:00:00\"");
        assert_eq!(derive_trust_tier(&gated), "unverified");
        let ungated = fm("verified:\n  - by: \"human:alice\"\n    at: \"2026-01-01T00:00:00\"");
        assert_eq!(derive_trust_tier(&ungated), "human-reviewed");
    }

    #[test]
    fn staleness_fails_closed() {
        assert!(is_stale(&fm("stale_after: \"next tuesday\""), now_epoch()));
        assert!(!is_stale(&fm("stale_after: \"2999-01-01\""), now_epoch()));
        assert!(is_stale(&fm("stale_after: \"2000-01-01T00:00:00Z\""), now_epoch()));
        assert!(!is_stale(&fm(""), now_epoch()));
        assert!(!is_stale(&fm("stale_after: \" \""), now_epoch()));
        let fixed = fm("stale_after: \"2026-01-01\"");
        assert!(is_stale(&fixed, 1_767_225_600)); // 2026-01-02T00:00:00Z
        assert!(!is_stale(&fixed, 1_767_139_200)); // 2026-01-01T00:00:00Z
    }

    #[test]
    fn iso_parsing_edges() {
        assert_eq!(parse_iso_datetime("1970-01-02", true), Some(86_400));
        assert_eq!(parse_iso_datetime("2026-01-01T00:00:00Z", true), Some(1_767_225_600));
        assert_eq!(parse_iso_datetime("2026-01-01T01:00:00+01:00", true), Some(1_767_225_600));
        assert_eq!(parse_iso_datetime("2026-01-01T00:00:00", true), None);
        assert_eq!(parse_iso_datetime("2026-02-30", true), None);
        assert_eq!(parse_iso_datetime("", true), None);
    }

    #[test]
    fn status_currentness() {
        assert!(is_current_status(&fm("status: stable")));
        assert!(is_current_status(&fm("status: draft")));
        assert!(is_current_status(&fm("")));
        assert!(!is_current_status(&fm("status: deprecated")));
        assert!(!is_current_status(&fm("status: unknown")));
    }

    #[test]
    fn frontmatter_split_requires_closing_fence() {
        let (prefix, yaml_text, body) = split_frontmatter("---\ntype: concept\n");
        assert!(prefix.is_empty() && yaml_text.is_none());
        assert_eq!(body, "---\ntype: concept\n");
        let (_, yaml_text, body) = split_frontmatter("---\ntype: concept\n---\n\n# H\n");
        assert_eq!(yaml_text.as_deref(), Some("type: concept"));
        assert_eq!(body, "\n# H\n");
    }

    #[test]
    fn validation_messages() {
        let doc = parse_document("# Body only\n");
        let result = validate_concept(&doc, Path::new("."), Path::new("x.md"), None, &doc.body);
        assert_eq!(result.errors, vec!["Missing YAML frontmatter block".to_string()]);
        assert!(!result.has_frontmatter);

        let doc = parse_document("---\ntitle: X\n---\n\nbody\n");
        let result = validate_concept(&doc, Path::new("."), Path::new("x.md"), None, &doc.body);
        assert!(result.errors.iter().any(|e| e.contains("'type'")));
    }

    #[test]
    fn non_mapping_rejected() {
        // A sequence at the top level is valid YAML but not valid frontmatter.
        let doc = parse_document("---\n- a\n- b\n---\n\nbody\n");
        assert!(!doc.errors.is_empty(), "non-mapping frontmatter must be rejected");
        assert!(doc.errors[0].contains("must be a YAML mapping"));
    }

    #[test]
    fn footnotes_only_enforced_when_citations_used() {
        let plain = parse_document("---\ntype: concept\ntitle: X\n---\n\nplain[^1] text\n");
        let result = validate_concept(&plain, Path::new("."), Path::new("x.md"), None, &plain.body);
        assert!(result.missing_footnotes.is_empty());

        let cited =
            parse_document("---\ntype: concept\ntitle: X\nsources:\n  - id: real\n---\n\n[^ghost]\n");
        let result = validate_concept(&cited, Path::new("."), Path::new("x.md"), None, &cited.body);
        assert_eq!(result.missing_footnotes, vec!["ghost".to_string()]);
        assert!(result.errors.iter().any(|e| e.starts_with("Unresolved footnote")));
    }

    #[test]
    fn superseded_pairing() {
        let doc = parse_document("---\ntype: concept\nstatus: stable\nsuperseded_by: /wiki/Other.md\n---\n");
        let result = validate_concept(&doc, Path::new("."), Path::new("x.md"), None, &doc.body);
        assert!(result.warnings.iter().any(|w| w.contains("superseded_by")));
    }

    #[test]
    fn path_resolution_kinds() {
        let tmp = std::env::temp_dir().join(format!("kn-spec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("wiki/concepts")).unwrap();
        std::fs::create_dir_all(tmp.join("raw")).unwrap();
        std::fs::write(tmp.join("raw/brief.md"), "# brief\n").unwrap();
        let note = tmp.join("wiki/concepts/Note.md");
        std::fs::write(&note, "---\ntype: concept\n---\n").unwrap();

        assert_eq!(
            resolve_target_path(&tmp, &note, "../../raw/brief.md", true, None).0,
            PathKind::Found
        );
        assert_eq!(
            resolve_target_path(&tmp, &note, "/raw/brief.md", true, None).0,
            PathKind::Found
        );
        assert_eq!(
            resolve_target_path(&tmp, &note, "/raw/absent.md", true, None).0,
            PathKind::Missing
        );
        for target in ["https://example.com/x.md", "//cdn/x.md", "../../../etc/passwd"] {
            assert_eq!(
                resolve_target_path(&tmp, &note, target, true, None).0,
                PathKind::External
            );
        }
        assert_eq!(
            resolve_target_path(&tmp, &note, "raw/brief.md", true, Some("0.2")).0,
            PathKind::Fallback
        );
        assert_eq!(
            resolve_target_path(&tmp, &note, "raw/brief.md", true, Some("0.3")).0,
            PathKind::Missing
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
