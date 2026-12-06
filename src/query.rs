//! In-memory multi-field BM25 (no index files, no dependencies).

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

use crate::json::J;
use crate::vault::Vault;

pub const BM25_K1: f64 = 1.5;
pub const BM25_B: f64 = 0.75;
/// (field, weight) — title 3.0 / aliases 2.5 / tags 2.0 / headings 1.5 / body 1.0.
pub const FIELD_WEIGHTS: [(&str, f64); 5] = [
    ("title", 3.0),
    ("aliases", 2.5),
    ("tags", 2.0),
    ("headings", 1.5),
    ("body", 1.0),
];

fn heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]{0,3}#{1,6}[ \t]+(.+?)[ \t]*$").expect("heading"))
}

/// CJK and other scripts written without spaces: a regex run over `\p{L}+` would make
/// a whole sentence one token, so `分区` could never match text containing `按天分区`.
fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF      // CJK Extension A
        | 0x4E00..=0x9FFF    // CJK Unified Ideographs
        | 0xF900..=0xFAFF    // CJK Compatibility Ideographs
        | 0x3040..=0x30FF    // Hiragana + Katakana
        | 0xAC00..=0xD7AF    // Hangul syllables
        | 0x20000..=0x2FA1F  // CJK Extension B and beyond
    )
}

fn push_latin(buffer: &mut String, out: &mut Vec<String>) {
    if !buffer.is_empty() {
        out.push(buffer.to_lowercase());
        buffer.clear();
    }
}

/// A spaceless run yields unigrams **and** bigrams, so a one-character query still
/// matches and a two-character query matches across the whole run. Indexing and
/// querying use this same function, so both sides agree on what a token is.
fn push_spaceless(buffer: &mut Vec<char>, out: &mut Vec<String>) {
    if buffer.is_empty() {
        return;
    }
    if buffer.len() == 1 {
        out.push(buffer[0].to_string());
    } else {
        for ch in buffer.iter() {
            out.push(ch.to_string());
        }
        for window in buffer.windows(2) {
            out.push(window.iter().collect());
        }
    }
    buffer.clear();
}

pub fn tokenize(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut latin = String::new();
    let mut spaceless: Vec<char> = Vec::new();
    for ch in text.chars() {
        if is_cjk(ch) {
            push_latin(&mut latin, &mut out);
            spaceless.push(ch);
        } else if ch.is_alphanumeric() || ch == '_' {
            push_spaceless(&mut spaceless, &mut out);
            latin.push(ch);
        } else {
            push_latin(&mut latin, &mut out);
            push_spaceless(&mut spaceless, &mut out);
        }
    }
    push_latin(&mut latin, &mut out);
    push_spaceless(&mut spaceless, &mut out);
    out
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub path: String,
    pub title: String,
    pub score: f64,
    pub excerpt: String,
}

struct Fields {
    title: String,
    aliases: String,
    tags: String,
    headings: String,
    body: String,
    display_title: String,
}

fn fields(note: &crate::vault::Note) -> Fields {
    let yaml = &note.doc.yaml;
    let title = yaml
        .get("title")
        .and_then(crate::yaml::Yaml::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&note.base_name)
        .to_string();
    let aliases = match yaml.get("aliases") {
        Some(crate::yaml::Yaml::Seq(items)) => items
            .iter()
            .filter_map(|i| i.as_str().map(str::to_string))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    };
    let tags = match yaml.get("tags") {
        Some(crate::yaml::Yaml::Seq(items)) => items
            .iter()
            .filter_map(|i| i.as_str().map(str::to_string))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    };
    let headings = heading_re()
        .captures_iter(&note.masked_body)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    let body = note
        .masked_body
        .lines()
        .filter(|line| !heading_re().is_match(line))
        .collect::<Vec<_>>()
        .join(" ");
    Fields {
        title: format!("{title} {}", note.base_name),
        aliases,
        tags,
        headings,
        body,
        display_title: title,
    }
}

fn excerpt(note: &crate::vault::Note, query_terms: &HashSet<String>) -> String {
    let candidates: Vec<String> = note
        .masked_body
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with('|')
                && !line.starts_with('-')
                && !line.starts_with('*')
                && !line.starts_with('>')
                && !line.starts_with("```")
        })
        .map(str::to_string)
        .collect();
    let mut best = String::new();
    for line in &candidates {
        if !query_terms.is_disjoint(&tokenize(line).into_iter().collect()) {
            best = line.clone();
            break;
        }
    }
    if best.is_empty() {
        best = candidates.first().cloned().unwrap_or_default();
    }
    let link_re = Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("link");
    let whitespace = Regex::new(r"\s+").expect("ws");
    let best = link_re.replace_all(&best, "$1").to_string();
    let best = whitespace.replace_all(&best, " ").trim().to_string();
    if best.chars().count() > 240 {
        let truncated: String = best.chars().take(240).collect();
        format!("{truncated}…")
    } else {
        best
    }
}

/// The single JSON shape for hits; CLI and MCP both use this so they cannot diverge.
pub fn hits_to_json(hits: &[Hit]) -> J {
    J::Arr(
        hits.iter()
            .map(|hit| {
                J::obj(vec![
                    ("path", J::s(hit.path.clone())),
                    ("title", J::s(hit.title.clone())),
                    ("score", J::Num(hit.score)),
                    ("excerpt", J::s(hit.excerpt.clone())),
                ])
            })
            .collect(),
    )
}

/// Rank vault notes against `query` with weighted Okapi BM25.
pub fn search(vault: &Vault, query: &str, limit: usize) -> Vec<Hit> {
    let terms = tokenize(query);
    if terms.is_empty() || vault.notes.is_empty() {
        return Vec::new();
    }

    struct Doc<'a> {
        rel: &'a str,
        note: &'a crate::vault::Note,
        fields: Fields,
        tfs: Vec<(f64, std::collections::HashMap<String, usize>)>,
        len: usize,
    }

    let mut docs: Vec<Doc> = Vec::new();
    for (rel, note) in &vault.notes {
        let parsed = fields(note);
        let mut tfs = Vec::new();
        let mut len = 0usize;
        for (name, weight) in FIELD_WEIGHTS {
            let text = match name {
                "title" => &parsed.title,
                "aliases" => &parsed.aliases,
                "tags" => &parsed.tags,
                "headings" => &parsed.headings,
                _ => &parsed.body,
            };
            let tokens = tokenize(text);
            let mut tf: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for token in &tokens {
                *tf.entry(token.clone()).or_insert(0) += 1;
            }
            tfs.push((weight, tf));
            len += tokens.len();
        }
        docs.push(Doc {
            rel,
            note,
            fields: parsed,
            tfs,
            len,
        });
    }

    let n_docs = docs.len() as f64;
    let avgdl = docs.iter().map(|d| d.len).sum::<usize>() as f64 / n_docs;
    let avgdl = if avgdl == 0.0 { 1.0 } else { avgdl };

    let mut doc_freq: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for doc in &docs {
        let mut seen: HashSet<&str> = HashSet::new();
        for (_, tf) in &doc.tfs {
            for key in tf.keys() {
                seen.insert(key.as_str());
            }
        }
        for key in seen {
            *doc_freq.entry(key.to_string()).or_insert(0) += 1;
        }
    }

    let term_set: HashSet<String> = terms.iter().cloned().collect();
    let mut hits: Vec<Hit> = Vec::new();
    for doc in &docs {
        let mut score = 0.0;
        for term in &terms {
            let df = *doc_freq.get(term).unwrap_or(&0) as f64;
            if df == 0.0 {
                continue;
            }
            let idf = (1.0 + (n_docs - df + 0.5) / (df + 0.5)).ln();
            let norm = BM25_K1 * (1.0 - BM25_B + BM25_B * doc.len as f64 / avgdl);
            let mut field_sum = 0.0;
            for (weight, tf) in &doc.tfs {
                let f = *tf.get(term).unwrap_or(&0) as f64;
                if f > 0.0 {
                    field_sum += weight * (f * (BM25_K1 + 1.0)) / (f + norm);
                }
            }
            score += idf * field_sum;
        }
        if score > 0.0 {
            hits.push(Hit {
                path: doc.rel.to_string(),
                title: doc.fields.display_title.clone(),
                score,
                excerpt: excerpt(doc.note, &term_set),
            });
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_unicode_identifiers() {
        // Latin/digit runs stay whole; a 2-character CJK run yields unigrams + bigram.
        assert_eq!(
            tokenize("BigQuery Partition_Pruning 中文"),
            vec![
                "bigquery".to_string(),
                "partition_pruning".to_string(),
                "中".to_string(),
                "文".to_string(),
                "中文".to_string(),
            ]
        );
    }

    #[test]
    fn cjk_query_matches_inside_a_run() {
        // The whole point: `分区` must be findable inside `未分区的日批表`.
        let tokens = tokenize("我们放弃未分区的日批表");
        assert!(tokens.contains(&"分区".to_string()), "bigram missing: {tokens:?}");
        assert!(tokens.contains(&"分".to_string()), "single-char query would miss");
        // Single-character queries work because unigrams are indexed too.
        assert!(tokenize("分").contains(&"分".to_string()));
    }

    #[test]
    fn mixed_scripts_split_at_boundaries() {
        assert_eq!(
            tokenize("用 BigQuery 做分区"),
            vec![
                "用".to_string(),
                "bigquery".to_string(),
                "做".to_string(),
                "分".to_string(),
                "区".to_string(),
                "做分".to_string(),
                "分区".to_string(),
            ]
        );
    }

    #[test]
    fn empty_query_returns_nothing() {
        let vault = Vault::default();
        assert!(search(&vault, "", 10).is_empty());
        assert!(search(&vault, "   ", 10).is_empty());
    }
}
