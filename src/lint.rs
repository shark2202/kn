//! Vault lint: the deterministic acceptance gate.
//!
//! The report shape mirrors upstream `vault-lint --json` for every signal both engines
//! implement; `not_implemented` names the rest so a missing check cannot be mistaken for
//! a passing one (`tests/parity.rs` asserts the two sets agree exactly).

use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use crate::json::J;
use crate::spec;
use crate::vault::{epistemic_edge_keys, epistemic_edge_type, find_vault_root, BrokenLink, Vault};

fn table_escaped_pipe_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\[([^\]\n]+?\\\|[^\]\n]+)\]\]").expect("table pipe"))
}

fn log_h2_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[ \t]{0,3}##[ \t]+(.*)$").expect("h2"))
}

fn log_date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // No look-ahead in the regex crate: match the date, then check the following byte.
    RE.get_or_init(|| {
        Regex::new(r"^(?:\[(\d{4}-\d{2}-\d{2})\]|(\d{4}-\d{2}-\d{2}))").expect("log date")
    })
}

pub const NOT_IMPLEMENTED: [&str; 9] = [
    "legacy_sources_notes",
    "stale_syntheses",
    "unlinked_mentions",
    "strict_drift",
    "strict_drift_passed",
    "fixed_files",
    "migrated_sources_files",
    "migrated_v03_files",
    "portable_links_files",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableViolation {
    pub file: String,
    pub snippet: String,
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConformanceError {
    pub file: String,
    pub rule: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footnote {
    pub file: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaleNote {
    pub file: String,
    pub stale_after: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Warning {
    pub file: String,
    pub rule: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub vault_path: String,
    pub bundle_root: String,
    pub concepts_dir: String,
    pub supported_okf_version: String,
    pub bundle_okf_version: Option<String>,
    pub total_markdown_files: usize,
    pub total_wiki_notes: usize,
    pub broken_links: Vec<BrokenLink>,
    pub wanted_pages: Vec<WantedPage>,
    pub table_invariant_violations: Vec<TableViolation>,
    pub orphan_notes: Vec<String>,
    pub missing_from_index: Vec<String>,
    pub missing_frontmatter: Vec<String>,
    pub conformance_errors: Vec<ConformanceError>,
    pub dangling_footnotes: Vec<Footnote>,
    pub stale_notes: Vec<StaleNote>,
    pub stale_verification_notes: Vec<String>,
    pub workspace_profile_warnings: Vec<Warning>,
    pub trust_tier_counts: BTreeMap<&'static str, usize>,
    pub epistemic_edge_counts: BTreeMap<&'static str, usize>,
    pub is_healthy: bool,
    pub strict: bool,
    pub strict_passed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WantedPage {
    pub target: String,
    pub inbound_count: usize,
    pub sources: Vec<String>,
}

impl Report {
    pub fn to_json(&self) -> J {
        J::obj(vec![
            ("success", J::Bool(true)),
            ("vault_path", J::s(self.vault_path.clone())),
            ("bundle_root", J::s(self.bundle_root.clone())),
            ("concepts_dir", J::s(self.concepts_dir.clone())),
            ("supported_okf_version", J::s(self.supported_okf_version.clone())),
            (
                "bundle_okf_version",
                match &self.bundle_okf_version {
                    Some(v) => J::s(v.clone()),
                    None => J::Null,
                },
            ),
            ("total_markdown_files", J::UInt(self.total_markdown_files)),
            ("total_wiki_notes", J::UInt(self.total_wiki_notes)),
            (
                "broken_links",
                J::Arr(
                    self.broken_links
                        .iter()
                        .map(|link| {
                            J::obj(vec![
                                ("source", J::s(link.source.clone())),
                                ("target", J::s(link.target.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "wanted_pages",
                J::Arr(
                    self.wanted_pages
                        .iter()
                        .map(|page| {
                            J::obj(vec![
                                ("target", J::s(page.target.clone())),
                                ("inbound_count", J::UInt(page.inbound_count)),
                                (
                                    "sources",
                                    J::Arr(page.sources.iter().cloned().map(J::s).collect()),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "table_invariant_violations",
                J::Arr(
                    self.table_invariant_violations
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("file", J::s(item.file.clone())),
                                ("snippet", J::s(item.snippet.clone())),
                                ("fix", J::s(item.fix.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "orphan_notes",
                J::Arr(self.orphan_notes.iter().cloned().map(J::s).collect()),
            ),
            (
                "missing_from_index",
                J::Arr(self.missing_from_index.iter().cloned().map(J::s).collect()),
            ),
            (
                "missing_frontmatter",
                J::Arr(self.missing_frontmatter.iter().cloned().map(J::s).collect()),
            ),
            (
                "conformance_errors",
                J::Arr(
                    self.conformance_errors
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("file", J::s(item.file.clone())),
                                ("rule", J::s(item.rule.clone())),
                                ("message", J::s(item.message.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "dangling_footnotes",
                J::Arr(
                    self.dangling_footnotes
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("file", J::s(item.file.clone())),
                                ("label", J::s(item.label.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "stale_notes",
                J::Arr(
                    self.stale_notes
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("file", J::s(item.file.clone())),
                                ("stale_after", J::s(item.stale_after.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "stale_verification_notes",
                J::Arr(
                    self.stale_verification_notes
                        .iter()
                        .cloned()
                        .map(J::s)
                        .collect(),
                ),
            ),
            (
                "workspace_profile_warnings",
                J::Arr(
                    self.workspace_profile_warnings
                        .iter()
                        .map(|item| {
                            J::obj(vec![
                                ("file", J::s(item.file.clone())),
                                ("rule", J::s(item.rule.clone())),
                                ("message", J::s(item.message.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "trust_tier_counts",
                J::Obj(
                    self.trust_tier_counts
                        .iter()
                        .map(|(key, value)| (*key, J::UInt(*value)))
                        .collect(),
                ),
            ),
            (
                "epistemic_edge_counts",
                J::Obj(
                    self.epistemic_edge_counts
                        .iter()
                        .map(|(key, value)| (*key, J::UInt(*value)))
                        .collect(),
                ),
            ),
            ("is_healthy", J::Bool(self.is_healthy)),
            ("strict", J::Bool(self.strict)),
            ("strict_passed", J::Bool(self.strict_passed)),
            (
                "not_implemented",
                J::Arr(NOT_IMPLEMENTED.iter().map(|item| J::s(*item)).collect()),
            ),
        ])
    }
}

fn build_wanted_pages(broken: &[BrokenLink]) -> Vec<WantedPage> {
    let mut grouped: BTreeMap<String, (Vec<String>, BTreeMap<String, usize>)> = BTreeMap::new();
    for item in broken {
        let raw = item.target.trim();
        let key = raw
            .trim_end_matches(".md")
            .to_lowercase()
            .trim_end_matches(".md")
            .to_string();
        let key = if raw.to_lowercase().ends_with(".md") {
            raw[..raw.len() - 3].to_lowercase()
        } else {
            key
        };
        if key.is_empty() {
            continue;
        }
        let entry = grouped.entry(key).or_default();
        if !entry.0.contains(&item.source) {
            entry.0.push(item.source.clone());
            entry.0.sort();
        }
        *entry.1.entry(raw.to_string()).or_insert(0) += 1;
    }
    let mut wanted: Vec<WantedPage> = grouped
        .into_iter()
        .map(|(_, (sources, spellings))| {
            let mut counts: Vec<(String, usize)> = spellings.into_iter().collect();
            counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            WantedPage {
                target: counts.first().map(|c| c.0.clone()).unwrap_or_default(),
                inbound_count: sources.len(),
                sources,
            }
        })
        .collect();
    wanted.sort_by(|a, b| {
        b.inbound_count
            .cmp(&a.inbound_count)
            .then_with(|| a.target.to_lowercase().cmp(&b.target.to_lowercase()))
    });
    wanted
}

fn check_log_headings(
    rel_path: &str,
    text: &str,
    has_frontmatter: bool,
) -> (Vec<ConformanceError>, Vec<Warning>) {
    let mut errors: Vec<ConformanceError> = Vec::new();
    let mut warnings: Vec<Warning> = Vec::new();
    if has_frontmatter {
        errors.push(ConformanceError {
            file: rel_path.to_string(),
            rule: "okf_log_frontmatter".to_string(),
            message: "log.md must not have YAML frontmatter (OKF v0.3 §9)".to_string(),
        });
    }
    let mut dates: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(caps) = log_h2_re().captures(line) else {
            continue;
        };
        let heading = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        let Some(date_caps) = log_date_re().captures(&heading) else {
            errors.push(ConformanceError {
                file: rel_path.to_string(),
                rule: "okf_log_heading".to_string(),
                message: format!(
                    "log.md date headings must be '## YYYY-MM-DD', got '## {heading}'"
                ),
            });
            continue;
        };
        let iso = date_caps
            .get(1)
            .or_else(|| date_caps.get(2))
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let after = heading[date_caps.get(0).map(|m| m.end()).unwrap_or(0)..].chars().next();
        let delimited = matches!(after, None | Some(' ' | '\t' | '|' | '—' | '-' | ':'));
        if !delimited {
            errors.push(ConformanceError {
                file: rel_path.to_string(),
                rule: "okf_log_heading".to_string(),
                message: format!(
                    "log.md date headings must be '## YYYY-MM-DD', got '## {heading}'"
                ),
            });
            continue;
        }
        if spec::parse_iso_datetime(&iso, true).is_none() {
            errors.push(ConformanceError {
                file: rel_path.to_string(),
                rule: "okf_log_heading".to_string(),
                message: format!("log.md heading has an invalid date: '{iso}'"),
            });
            continue;
        }
        dates.push(iso);
    }
    let mut descending = dates.clone();
    descending.sort_by(|a, b| b.cmp(a));
    if dates != descending {
        warnings.push(Warning {
            file: rel_path.to_string(),
            rule: "okf_log_date_order".to_string(),
            message: "log.md dates should be newest-first (OKF v0.3 §9)".to_string(),
        });
    }
    (errors, warnings)
}

pub fn run_lint(vault_path: &Path, strict: bool) -> std::io::Result<Report> {
    let root = find_vault_root(vault_path);
    let vault = Vault::load(&root)?;
    let (inbound, broken_links) = vault.build_graph();
    let okf_version = vault.bundle_okf_version.clone();
    let is_v03 = vault.is_v03_bundle();

    let mut table_violations: Vec<TableViolation> = Vec::new();
    let mut conformance_errors: Vec<ConformanceError> = Vec::new();
    let mut missing_frontmatter: Vec<String> = Vec::new();
    let mut dangling_footnotes: Vec<Footnote> = Vec::new();
    let mut stale_notes: Vec<StaleNote> = Vec::new();
    let mut stale_verification_notes: Vec<String> = Vec::new();
    let mut log_warnings: Vec<Warning> = Vec::new();
    let mut trust_tier_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for tier in ["unverified", "machine-confirmed", "human-reviewed"] {
        trust_tier_counts.insert(tier, 0);
    }

    for (rel, note) in &vault.notes {
        let file_name = note
            .path
            .file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_reserved_wiki = note.is_wiki() && crate::vault::RESERVED_BUNDLE_FILENAMES.contains(&file_name.as_str());

        // 1. Table wikilink pipe invariant
        for caps in table_escaped_pipe_re().captures_iter(&note.masked_body) {
            let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            table_violations.push(TableViolation {
                file: rel.clone(),
                snippet: format!("[[{inner}]]"),
                fix: format!("[[{}]]", inner.replace("\\|", "|")),
            });
        }

        // 2. Reserved bundle files carry extra shape rules
        if is_reserved_wiki {
            if file_name == "log.md" {
                let (errors, warnings) =
                    check_log_headings(rel, &note.text, note.doc.has_frontmatter);
                if is_v03 {
                    conformance_errors.extend(errors);
                }
                log_warnings.extend(warnings);
            } else if file_name == "index.md" && note.doc.has_frontmatter && is_v03 {
                conformance_errors.push(ConformanceError {
                    file: rel.clone(),
                    rule: "okf_subindex_frontmatter".to_string(),
                    message: "Subdirectory index.md must not have YAML frontmatter (OKF v0.3 §8.2)"
                        .to_string(),
                });
            }
            continue;
        }

        if !note.is_wiki() {
            continue;
        }

        // 3. Concept conformance
        let result = spec::validate_concept(
            &note.doc,
            &vault.root,
            &note.path,
            okf_version.as_deref(),
            &note.masked_body,
        );
        if !result.has_frontmatter {
            missing_frontmatter.push(rel.clone());
        }
        for message in &result.errors {
            conformance_errors.push(ConformanceError {
                file: rel.clone(),
                rule: "okf_v03".to_string(),
                message: message.clone(),
            });
        }
        for label in &result.missing_footnotes {
            dangling_footnotes.push(Footnote {
                file: rel.clone(),
                label: label.clone(),
            });
        }
        *trust_tier_counts.entry(result.trust_tier).or_insert(0) += 1;
        if result.stale_verifications {
            stale_verification_notes.push(rel.clone());
        }
        if result.is_stale {
            stale_notes.push(StaleNote {
                file: rel.clone(),
                stale_after: result.stale_after.clone(),
            });
        }
    }

    // 4. Orphans and index coverage
    let wiki_notes = vault.wiki_notes();
    let mut orphan_notes: Vec<String> = wiki_notes
        .iter()
        .filter(|(rel, _)| inbound.get(*rel).map(|set| set.is_empty()).unwrap_or(true))
        .map(|(rel, _)| rel.to_string())
        .collect();
    orphan_notes.sort();

    let mut missing_from_index: Vec<String> = Vec::new();
    let index_path = root.join("index.md");
    if index_path.is_file() {
        let index_text = crate::vault::read_lossy(&index_path);
        let index_lower = index_text.to_lowercase();
        for (rel, note) in &wiki_notes {
            let base = &note.base_name;
            let rel_no_wiki = rel.strip_prefix("wiki/").unwrap_or(rel);
            if !index_lower.contains(&base.to_lowercase())
                && !index_text.contains(&format!("[[{base}"))
                && !index_lower.contains(&rel.to_lowercase())
                && !index_lower.contains(&rel_no_wiki.to_lowercase())
            {
                missing_from_index.push(rel.to_string());
            }
        }
    }
    missing_from_index.sort();

    // 5. Typed epistemic edges
    let mut edge_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for edge in ["CORROBORATES", "COMPLEMENTS", "EXTENDS", "CONTRADICTS", "SUPERSEDES"] {
        edge_counts.insert(edge, 0);
    }
    for (_, note) in &wiki_notes {
        if !note.doc.yaml.is_map() {
            continue;
        }
        let mut lower: BTreeMap<String, &crate::yaml::Yaml> = BTreeMap::new();
        if let crate::yaml::Yaml::Map(pairs) = &note.doc.yaml {
            for (key, value) in pairs {
                lower.insert(key.to_lowercase(), value);
            }
        }
        let mut seen: Vec<(&'static str, String)> = Vec::new();
        for key in epistemic_edge_keys() {
            let Some(edge) = epistemic_edge_type(&key) else {
                continue;
            };
            let Some(value) = lower.get(&key) else {
                continue;
            };
            let items: Vec<&crate::yaml::Yaml> = match value {
                crate::yaml::Yaml::Seq(items) => items.iter().collect(),
                crate::yaml::Yaml::Str(text) if !text.trim().is_empty() => vec![value],
                _ => Vec::new(),
            };
            for item in items {
                let token = match item {
                    crate::yaml::Yaml::Str(text) => text.trim().to_lowercase(),
                    other => format!("{other:?}").trim().to_lowercase(),
                };
                if token.is_empty() {
                    continue;
                }
                if !seen.iter().any(|(kind, existing)| *kind == edge && *existing == token) {
                    seen.push((edge, token));
                    *edge_counts.entry(edge).or_insert(0) += 1;
                }
            }
        }
    }

    let is_healthy = broken_links.is_empty()
        && table_violations.is_empty()
        && missing_frontmatter.is_empty()
        && conformance_errors.is_empty();
    let has_strict_warnings = !stale_notes.is_empty()
        || !orphan_notes.is_empty()
        || !missing_from_index.is_empty()
        || !dangling_footnotes.is_empty()
        || !log_warnings.is_empty();

    Ok(Report {
        vault_path: root.to_string_lossy().into_owned(),
        bundle_root: ".".to_string(),
        concepts_dir: "wiki".to_string(),
        supported_okf_version: spec::SUPPORTED_OKF_VERSION.to_string(),
        bundle_okf_version: okf_version,
        total_markdown_files: vault.notes.len(),
        total_wiki_notes: wiki_notes.len(),
        wanted_pages: build_wanted_pages(&broken_links),
        broken_links,
        table_invariant_violations: table_violations,
        orphan_notes,
        missing_from_index,
        missing_frontmatter,
        conformance_errors,
        dangling_footnotes,
        stale_notes,
        stale_verification_notes,
        workspace_profile_warnings: log_warnings,
        trust_tier_counts,
        epistemic_edge_counts: edge_counts,
        is_healthy,
        strict,
        strict_passed: is_healthy && !has_strict_warnings,
    })
}
