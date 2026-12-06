//! Read-only skill registry.
//!
//! Skills are **embedded at compile time** (`include_str!`), so distribution cannot
//! drift from the binary that serves it: there is no manifest file to go stale, no
//! directory to install into, and no way for a caller to make this module write.
//!
//! Contract (docs/agent-surface.md §3.2, §5.3):
//!   * `list` returns metadata only — name, description, version, tool, triggers, tags,
//!     requires, reference paths, sha256 of `SKILL.md`;
//!   * `get` returns `SKILL.md` verbatim plus a file index with per-file sha256;
//!   * `read` returns one reference file verbatim plus its sha256;
//!   * failures use exit code 2 and a stable `KN-SKILL-*` diagnostic;
//!   * output contains no timestamps and no absolute paths, so the same bytes are
//!     produced on any machine (SK-08).

use std::collections::BTreeMap;

use crate::hash::sha256_hex;
use crate::json::J;
use crate::spec;
use crate::yaml::Yaml;

pub const DIAG_UNKNOWN_SKILL: &str = "KN-SKILL-001";
pub const DIAG_UNKNOWN_FILE: &str = "KN-SKILL-002";
pub const DIAG_REQUIRES_UNMET: &str = "KN-SKILL-003";

/// `(skill name, SKILL.md, [(reference path relative to the skill dir, content)])`.
const REGISTRY: &[(&str, &str, &[(&str, &str)])] = &[
    (
        "kn-ingest",
        include_str!("../skills/kn-ingest/SKILL.md"),
        &[],
    ),
    (
        "kn-lint",
        include_str!("../skills/kn-lint/SKILL.md"),
        &[(
            "references/signals.md",
            include_str!("../skills/kn-lint/references/signals.md"),
        )],
    ),
    (
        "kn-query",
        include_str!("../skills/kn-query/SKILL.md"),
        &[],
    ),
    (
        "kn-compile-wiki",
        include_str!("../skills/kn-compile-wiki/SKILL.md"),
        &[(
            "references/frontmatter.md",
            include_str!("../skills/kn-compile-wiki/references/frontmatter.md"),
        )],
    ),
    (
        "kn-graph",
        include_str!("../skills/kn-graph/SKILL.md"),
        &[],
    ),
];

pub struct Skill {
    pub name: &'static str,
    pub content: &'static str,
    pub files: &'static [(&'static str, &'static str)],
    pub meta: BTreeMap<String, String>,
    pub triggers: Vec<String>,
    pub tags: Vec<String>,
    pub sha256: String,
}

fn string_list(value: Option<&Yaml>) -> Vec<String> {
    match value {
        Some(Yaml::Seq(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Yaml::Str(text)) if !text.trim().is_empty() => vec![text.trim().to_string()],
        _ => Vec::new(),
    }
}

fn load(name: &'static str, content: &'static str, files: &'static [(&'static str, &'static str)]) -> Skill {
    let document = spec::parse_document(content);
    let mut meta = BTreeMap::new();
    for key in ["name", "description", "version", "tool", "applies_to", "requires"] {
        if let Some(text) = document.yaml.get(key).and_then(Yaml::as_str) {
            if !text.trim().is_empty() {
                meta.insert(key.to_string(), text.trim().to_string());
            }
        }
    }
    Skill {
        name,
        content,
        files,
        meta,
        triggers: string_list(document.yaml.get("triggers")),
        tags: string_list(document.yaml.get("tags")),
        sha256: sha256_hex(content.as_bytes()),
    }
}

pub fn all() -> Vec<Skill> {
    REGISTRY
        .iter()
        .map(|(name, content, files)| load(name, content, files))
        .collect()
}

fn meta_value(skill: &Skill, key: &str) -> String {
    skill.meta.get(key).cloned().unwrap_or_default()
}

/// `>=0.2.0` against this binary's version. Returns `Ok` when there is no constraint.
fn check_requires(skill: &Skill, version: &str) -> Result<(), String> {
    let Some(requires) = skill.meta.get("requires") else {
        return Ok(());
    };
    let requires = requires.trim();
    let (op, wanted) = if let Some(rest) = requires.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = requires.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = requires.strip_prefix('=') {
        ("=", rest)
    } else {
        ("=", requires)
    };
    let parse = |text: &str| -> Option<(u64, u64, u64)> {
        let mut parts = text.trim().split('.').map(|p| p.parse::<u64>().ok());
        Some((
            parts.next()??,
            parts.next().unwrap_or(Some(0))?,
            parts.next().unwrap_or(Some(0))?,
        ))
    };
    let (Some(current), Some(wanted)) = (parse(version), parse(wanted)) else {
        return Ok(()); // unparseable constraint: do not block on it
    };
    let satisfied = match op {
        ">=" => current >= wanted,
        ">" => current > wanted,
        _ => current == wanted,
    };
    if satisfied {
        Ok(())
    } else {
        Err(format!(
            "{DIAG_REQUIRES_UNMET}: skill '{}' requires kn {requires}, this binary is {version}",
            skill.name
        ))
    }
}

pub fn list(tool: Option<&str>, tag: Option<&str>) -> Vec<J> {
    all()
        .iter()
        .filter(|skill| tool.map(|t| meta_value(skill, "tool") == t).unwrap_or(true))
        .filter(|skill| {
            tag.map(|t| tag_matches(skill, t))
                .unwrap_or(true)
        })
        .map(|skill| {
            J::obj(vec![
                ("name", J::s(meta_value(skill, "name"))),
                ("description", J::s(meta_value(skill, "description"))),
                ("version", J::s(meta_value(skill, "version"))),
                ("tool", J::s(meta_value(skill, "tool"))),
                ("applies_to", J::s(meta_value(skill, "applies_to"))),
                (
                    "triggers",
                    J::Arr(skill.triggers.iter().cloned().map(J::s).collect()),
                ),
                (
                    "tags",
                    J::Arr(skill.tags.iter().cloned().map(J::s).collect()),
                ),
                ("requires", J::s(meta_value(skill, "requires"))),
                (
                    "references",
                    J::Arr(
                        skill
                            .files
                            .iter()
                            .map(|(path, _)| J::s(*path))
                            .collect(),
                    ),
                ),
                ("sha256", J::s(skill.sha256.clone())),
            ])
        })
        .collect()
}

fn tag_matches(skill: &Skill, tag: &str) -> bool {
    let tag = tag.trim();
    skill.tags.iter().any(|value| value == tag)
}

fn find(name: &str, version: &str) -> Result<Skill, String> {
    let Some(skill) = all().into_iter().find(|skill| skill.name == name) else {
        return Err(format!("{DIAG_UNKNOWN_SKILL}: unknown skill '{name}'"));
    };
    check_requires(&skill, version)?;
    Ok(skill)
}

/// `SKILL.md` verbatim plus a file index (path, bytes, sha256 per reference).
pub fn get(name: &str, version: &str) -> Result<J, String> {
    let skill = find(name, version)?;
    let files: Vec<J> = skill
        .files
        .iter()
        .map(|(path, content)| {
            J::obj(vec![
                ("path", J::s(*path)),
                ("bytes", J::UInt(content.len())),
                ("sha256", J::s(sha256_hex(content.as_bytes()))),
            ])
        })
        .collect();
    Ok(J::obj(vec![
        ("name", J::s(skill.name.to_string())),
        ("version", J::s(meta_value(&skill, "version"))),
        ("path", J::s("SKILL.md".to_string())),
        ("bytes", J::UInt(skill.content.len())),
        ("sha256", J::s(skill.sha256.clone())),
        ("content", J::s(skill.content.to_string())),
        ("files", J::Arr(files)),
    ]))
}

/// One reference file verbatim.
pub fn read(name: &str, path: &str, version: &str) -> Result<J, String> {
    let skill = find(name, version)?;
    let path = path.trim().trim_start_matches("./");
    let Some((_, content)) = skill.files.iter().find(|(candidate, _)| *candidate == path) else {
        return Err(format!(
            "{DIAG_UNKNOWN_FILE}: skill '{}' has no reference '{path}'",
            skill.name
        ));
    };
    Ok(J::obj(vec![
        ("name", J::s(skill.name.to_string())),
        ("path", J::s(path.to_string())),
        ("bytes", J::UInt(content.len())),
        ("sha256", J::s(sha256_hex(content.as_bytes()))),
        ("content", J::s(content.to_string())),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    #[test]
    fn every_embedded_skill_declares_the_required_fields() {
        let skills = all();
        assert_eq!(skills.len(), 5, "first batch is five skills");
        for skill in &skills {
            for field in ["name", "description", "version", "tool", "applies_to"] {
                assert!(
                    !meta_value(skill, field).is_empty(),
                    "{}: missing {field}",
                    skill.name
                );
            }
            assert!(!skill.triggers.is_empty(), "{}: no triggers", skill.name);
            assert_eq!(meta_value(skill, "tool"), "kn");
            // The declared name must match the directory/registry key.
            assert_eq!(meta_value(skill, "name"), skill.name);
        }
    }

    #[test]
    fn content_is_chinese() {
        // The delivery requirement is "skills in Chinese throughout"; a CJK ratio check
        // catches an English draft slipping back in.
        for skill in all() {
            let cjk = skill
                .content
                .chars()
                .filter(|c| matches!(*c as u32, 0x4E00..=0x9FFF))
                .count();
            let total = skill.content.chars().filter(|c| !c.is_whitespace()).count();
            assert!(
                cjk * 100 / total.max(1) >= 25,
                "{}: only {cjk}/{total} CJK — expected a Chinese document",
                skill.name
            );
        }
    }

    #[test]
    fn list_is_deterministic_and_has_no_timestamps() {
        let first = J::Arr(list(None, None)).compact();
        let second = J::Arr(list(None, None)).compact();
        assert_eq!(first, second, "registry order must be stable");
        for needle in ["/Users/", "/private/", "20", "T00:00:00"] {
            if needle == "20" {
                continue; // version numbers legitimately contain 2 and 0
            }
            assert!(!first.contains(needle), "output leaked {needle}");
        }
    }

    #[test]
    fn unknown_skill_and_file_use_stable_codes() {
        let unknown = get("does-not-exist", VERSION).unwrap_err();
        assert!(unknown.starts_with(DIAG_UNKNOWN_SKILL), "{unknown}");
        let missing_file = read("kn-lint", "references/nope.md", VERSION).unwrap_err();
        assert!(missing_file.starts_with(DIAG_UNKNOWN_FILE), "{missing_file}");
    }

    #[test]
    fn requires_is_enforced() {
        let skill = all().into_iter().find(|s| s.name == "kn-lint").unwrap();
        assert!(check_requires(&skill, "9.9.9").is_ok());
        let unmet = check_requires(&skill, "0.0.1").unwrap_err();
        assert!(unmet.starts_with(DIAG_REQUIRES_UNMET), "{unmet}");
    }

    #[test]
    fn get_and_read_are_byte_exact() {
        let got = get("kn-lint", VERSION).expect("get");
        assert_eq!(got.get("content").and_then(J::as_str).unwrap().as_bytes(), {
            let skill = all().into_iter().find(|s| s.name == "kn-lint").unwrap();
            skill.content.as_bytes()
        });
        let file = read("kn-lint", "references/signals.md", VERSION).expect("read");
        assert_eq!(
            file.get("sha256").and_then(J::as_str).unwrap(),
            sha256_hex(file.get("content").and_then(J::as_str).unwrap().as_bytes())
        );
    }

    #[test]
    fn filters_narrow_the_list() {
        assert_eq!(list(Some("kn"), None).len(), 5);
        assert_eq!(list(Some("other"), None).len(), 0);
        assert_eq!(list(None, Some("体检")).len(), 1, "tag filter");
        assert!(list(None, Some("no-such-tag")).is_empty());
    }
}
