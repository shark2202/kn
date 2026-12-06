//! Vault scaffolding: a fresh OKF v0.3 bundle that passes `kn lint` with zero findings.

use std::fs;
use std::path::{Path, PathBuf};

pub const SUBDIRS: [&str; 5] = ["sources", "entities", "concepts", "patterns", "synthesis"];

const ROOT_INDEX: &str = r#"---
okf_version: "0.3"
title: "__TITLE__"
description: "Compiled knowledge vault: an OKF v0.3 bundle. Start here and follow one hop."
---

# __TITLE__

Start at this file and follow links: everything reachable below is compiled knowledge,
everything in `raw/` is immutable evidence.

- **Purpose and scope**: [Purpose](purpose.md)
- **Wiki index**: [Wiki Index](wiki/index.md)
- **Audit log**: [Audit Log](log.md)

## Sources (`wiki/sources/`)

| Source summary | Summary |
| :--- | :--- |

## Entities (`wiki/entities/`)

| Entity | Summary |
| :--- | :--- |

## Concepts (`wiki/concepts/`)

| Concept | Summary |
| :--- | :--- |

## Patterns (`wiki/patterns/`)

| Pattern | Summary |
| :--- | :--- |

## Synthesis (`wiki/synthesis/`)

| Synthesis | Summary |
| :--- | :--- |
"#;

const WIKI_INDEX: &str = r#"# Wiki Index

Compiled knowledge for this OKF v0.3 bundle (see [Master Index](../index.md)).

## Sections

- `wiki/sources/`: distilled summaries of ingested `raw/` evidence.
- `wiki/entities/`: living dossiers for platforms, tools, and organizations.
- `wiki/concepts/`: topic and design deep-dives.
- `wiki/patterns/`: reusable engineering patterns and invariants.
- `wiki/synthesis/`: cross-cutting comparisons and decision matrices.
"#;

const PURPOSE: &str = r#"---
title: "Vault Purpose"
type: teleology
description: "Layer 0 anchor: why this vault exists, what it must answer, and how it is maintained."
status: stable
tags:
  - vault/teleology
generated:
  by: "__BY__"
  at: "__NOW__"
---

# Vault Purpose

## Scope

State here what this vault covers and what it deliberately excludes.

## Questions It Must Answer

1. <the first question a reader should be able to answer from this vault>
2. <the second question>

## Maintenance Contract

- `raw/` is immutable evidence. Never edit it after ingest.
- `wiki/` is compiled knowledge. Every note carries OKF v0.3 frontmatter with a `type`.
- `index.md` is the entry point: a note absent from it is invisible to `kn lint`.
"#;

const LOG: &str = r#"# Audit Log

## __TODAY__

- **init** | Scaffolded OKF v0.3 vault (`raw/`, `wiki/`, `index.md`, `log.md`, `purpose.md`).
"#;

#[derive(Clone, Debug, Default)]
pub struct ScaffoldReport {
    pub vault: String,
    pub created: Vec<String>,
    pub skipped: Vec<String>,
}

impl ScaffoldReport {
    pub fn to_json(&self) -> crate::json::J {
        use crate::json::J;
        J::obj(vec![
            ("vault", J::s(self.vault.clone())),
            (
                "created",
                J::Arr(self.created.iter().cloned().map(J::s).collect()),
            ),
            (
                "skipped",
                J::Arr(self.skipped.iter().cloned().map(J::s).collect()),
            ),
        ])
    }
}

/// Scaffold a vault. Idempotent: existing files are left untouched.
pub fn init_vault(target: &Path, title: Option<&str>) -> std::io::Result<ScaffoldReport> {
    let root = target.to_path_buf();
    let mut report = ScaffoldReport {
        vault: root.to_string_lossy().into_owned(),
        ..Default::default()
    };

    fs::create_dir_all(root.join("raw/assets"))?;
    for sub in SUBDIRS {
        fs::create_dir_all(root.join("wiki").join(sub))?;
    }

    let now = epoch_to_iso(crate::spec::now_epoch());
    let today = now.get(0..10).unwrap_or("1970-01-01").to_string();
    let vault_title = title
        .map(str::to_string)
        .unwrap_or_else(|| {
            let name = root
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty() {
                "Knowledge Vault".to_string()
            } else {
                format!("{name} Vault")
            }
        });

    let files: Vec<(String, String)> = {
        let mut entries: Vec<(String, String)> = vec![
            (
                "index.md".to_string(),
                ROOT_INDEX.replace("__TITLE__", &vault_title),
            ),
            ("log.md".to_string(), LOG.replace("__TODAY__", &today)),
            ("purpose.md".to_string(), PURPOSE.replace("__NOW__", &now).replace("__BY__", &format!("kn/{}", env!("CARGO_PKG_VERSION")))),
            ("wiki/index.md".to_string(), WIKI_INDEX.to_string()),
        ];
        for sub in SUBDIRS {
            entries.push((
                format!("wiki/{sub}/index.md"),
                format!(
                    "# {} Index\n\nCompiled notes in `wiki/{sub}/` (see [Wiki Index](../index.md)).\n",
                    capitalize(sub)
                ),
            ));
        }
        entries.push((
            ".gitignore".to_string(),
            ".ingest_cache.json\n.DS_Store\n".to_string(),
        ));
        entries
    };

    for (rel, content) in files {
        let path: PathBuf = root.join(&rel);
        if path.exists() {
            report.skipped.push(rel);
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
        report.created.push(rel);
    }
    Ok(report)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Epoch seconds -> `YYYY-MM-DDTHH:MM:SSZ` (UTC), no chrono.
pub fn epoch_to_iso(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_iso_roundtrip() {
        assert_eq!(epoch_to_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(epoch_to_iso(1_767_225_600), "2026-01-01T00:00:00Z");
        assert_eq!(
            crate::spec::parse_iso_datetime("2024-02-29T12:34:56Z", true),
            Some(1_709_210_096)
        );
        assert_eq!(epoch_to_iso(1_709_210_096), "2024-02-29T12:34:56Z");
    }

    #[test]
    fn scaffold_creates_expected_layout() {
        let tmp = std::env::temp_dir().join(format!("kn-scaffold-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let report = init_vault(&tmp, Some("Test Vault")).expect("init");
        assert!(report.created.contains(&"index.md".to_string()));
        for sub in SUBDIRS {
            assert!(tmp.join("wiki").join(sub).is_dir());
        }
        assert!(tmp.join("wiki/index.md").is_file());
        let again = init_vault(&tmp, Some("Test Vault")).expect("reinit");
        assert!(again.created.is_empty());
        assert!(!again.skipped.is_empty());
        let _ = fs::remove_dir_all(&tmp);
    }
}
