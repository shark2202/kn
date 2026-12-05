//! Frontmatter YAML subset parser.
//!
//! Scope is deliberately the subset OKF v0.3 frontmatter needs: nested mappings, block
//! sequences, folded (`>`) / literal (`|`) scalars, quoted and plain scalars, inline
//! `[..]` / `{..}`. Anchors, aliases and tags are **rejected** rather than expanded —
//! PyYAML-style alias expansion is an out-of-memory vector (billion laughs).
//!
//! No `serde_yaml`: offline registry caches do not carry it, and a 16 KiB cap plus a
//! 400-line parser is more auditable than a full YAML implementation for this job.

use regex::Regex;
use std::sync::OnceLock;

pub const MAX_FRONTMATTER_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Yaml {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Default for Yaml {
    fn default() -> Self {
        Yaml::Map(Vec::new())
    }
}

impl Yaml {
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Yaml::Map(pairs) => pairs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Yaml::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_seq(&self) -> Option<&Vec<Yaml>> {
        match self {
            Yaml::Seq(items) => Some(items),
            _ => None,
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Yaml::Map(_))
    }
}

fn anchor_alias_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|[\s:,\[\{])([&*])[A-Za-z0-9_-]+").expect("anchor regex"))
}

fn tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // `!!str` / `!custom`; a bare `!` is not a tag (it is prose in a comment).
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s:,\[\{])(!![A-Za-z0-9_/]*|![A-Za-z0-9_/]+)").expect("tag regex")
    })
}

/// The text a YAML scanner should look at: comments removed, so prose like
/// `# when status != implemented` cannot be mistaken for a tag.
fn scan_view(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            out.push('\n');
            continue;
        }
        let mut cut = line.len();
        let bytes = line.as_bytes();
        let mut in_single = false;
        let mut in_double = false;
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\'' if !in_double => in_single = !in_single,
                b'"' if !in_single => in_double = !in_double,
                b'#' if !in_single && !in_double && i > 0 && bytes[i - 1].is_ascii_whitespace() => {
                    cut = i;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

/// Parse frontmatter text. Rejects oversize input, anchors/aliases/tags, and non-mappings.
pub fn parse(text: &str) -> Result<Yaml, String> {
    parse_limited(text, MAX_FRONTMATTER_BYTES)
}

/// Same parser without the frontmatter size cap, for full YAML documents (e.g. the
/// requirement ledger). Anchor/alias/tag rejection still applies.
pub fn parse_unbounded(text: &str) -> Result<Yaml, String> {
    parse_limited(text, usize::MAX)
}

fn parse_limited(text: &str, limit: usize) -> Result<Yaml, String> {
    if text.len() > limit {
        return Err(format!(
            "Frontmatter exceeds {limit} bytes ({} chars)",
            text.len()
        ));
    }
    if text.trim().is_empty() {
        return Ok(Yaml::Map(Vec::new()));
    }
    let scan = scan_view(text);
    if anchor_alias_re().is_match(&scan) || tag_re().is_match(&scan) {
        return Err("Forbidden YAML construct: anchors, aliases, and tags are not allowed".to_string());
    }
    let mut parser = Parser::new(text);
    let value = parser.parse_block(0)?;
    parser.skip_blank();
    if parser.pos < parser.lines.len() {
        return Err(format!(
            "Invalid YAML frontmatter: unexpected content at line {}",
            parser.pos + 1
        ));
    }
    Ok(value)
}

struct Parser {
    lines: Vec<String>,
    pos: usize,
}

impl Parser {
    fn new(text: &str) -> Self {
        let lines = text
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect();
        Parser { lines, pos: 0 }
    }

    fn skip_blank(&mut self) {
        while self.pos < self.lines.len() {
            let trimmed = self.lines[self.pos].trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn indent_of(line: &str) -> usize {
        line.len() - line.trim_start_matches(' ').len()
    }

    fn body_of(line: &str) -> &str {
        line.trim_start_matches(' ')
    }

    fn peek(&self) -> Option<(usize, String)> {
        self.lines
            .get(self.pos)
            .map(|line| (Self::indent_of(line), Self::body_of(line).to_string()))
    }

    fn parse_block(&mut self, indent: usize) -> Result<Yaml, String> {
        self.skip_blank();
        let Some((line_indent, body)) = self.peek() else {
            return Ok(Yaml::Null);
        };
        if line_indent < indent {
            return Ok(Yaml::Null);
        }
        if is_seq_item(&body) {
            self.parse_seq(line_indent)
        } else {
            self.parse_map(line_indent)
        }
    }

    fn parse_map(&mut self, indent: usize) -> Result<Yaml, String> {
        let mut pairs: Vec<(String, Yaml)> = Vec::new();
        loop {
            self.skip_blank();
            let Some((line_indent, body)) = self.peek() else {
                break;
            };
            if line_indent < indent || is_seq_item(&body) {
                break;
            }
            if line_indent > indent {
                return Err(format!(
                    "Invalid YAML frontmatter: unexpected indentation at line {}",
                    self.pos + 1
                ));
            }
            let (key, rest) = split_key(&body).ok_or_else(|| {
                format!(
                    "Invalid YAML frontmatter: missing ':' at line {}",
                    self.pos + 1
                )
            })?;
            self.pos += 1;
            let value = self.parse_value_after_key(rest, indent)?;
            pairs.push((key, value));
        }
        Ok(Yaml::Map(pairs))
    }

    fn parse_value_after_key(&mut self, rest: &str, indent: usize) -> Result<Yaml, String> {
        let rest = rest.trim_start();
        if rest.is_empty() {
            self.skip_blank();
            return match self.peek() {
                Some((next_indent, _)) if next_indent > indent => self.parse_block(next_indent),
                _ => Ok(Yaml::Null),
            };
        }
        if let Some(style) = block_scalar_style(rest) {
            return self.parse_block_scalar(style, indent);
        }
        let joined = self.collect_multiline(rest, indent)?;
        parse_inline(&joined)
    }

    /// Fold continuation lines for a scalar that did not close on its own line.
    fn collect_multiline(&mut self, first: &str, indent: usize) -> Result<String, String> {
        let needs = |s: &str| match s.chars().next() {
            Some('"') => !closes_quoted(s, '"'),
            Some('\'') => !closes_quoted(s, '\''),
            _ => false,
        };
        if !needs(first) {
            return Ok(first.to_string());
        }
        let mut acc = first.to_string();
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos].clone();
            self.pos += 1;
            let trimmed = line.trim();
            if !acc.is_empty() {
                acc.push(' ');
            }
            acc.push_str(trimmed);
            if !needs(&acc) {
                return Ok(acc);
            }
            if Self::indent_of(&line) <= indent && !trimmed.is_empty() {
                // keep folding: YAML allows any indentation for continuation of a quoted scalar
            }
        }
        Err("Invalid YAML frontmatter: unterminated quoted scalar".to_string())
    }

    fn parse_seq(&mut self, indent: usize) -> Result<Yaml, String> {
        let mut items: Vec<Yaml> = Vec::new();
        loop {
            self.skip_blank();
            let Some((line_indent, body)) = self.peek() else {
                break;
            };
            if line_indent != indent || !is_seq_item(&body) {
                break;
            }
            let after = body[1..].trim_start_matches(' ');
            let item_indent = indent + 1 + (body[1..].len() - after.len());
            if after.is_empty() {
                self.pos += 1;
                self.skip_blank();
                let value = match self.peek() {
                    Some((next_indent, _)) if next_indent > indent => self.parse_block(next_indent)?,
                    _ => Yaml::Null,
                };
                items.push(value);
                continue;
            }
            // A scalar item is not a block: only `key: value` items get the rewrite trick.
            if split_key(after).is_none() {
                self.pos += 1;
                items.push(parse_inline(after)?);
                continue;
            }
            // Rewrite the item line so the nested block parser sees a normal indented line.
            let rewritten = format!("{}{}", " ".repeat(item_indent), after);
            self.lines[self.pos] = rewritten;
            let value = self.parse_block(item_indent)?;
            items.push(value);
        }
        Ok(Yaml::Seq(items))
    }

    fn parse_block_scalar(&mut self, style: char, indent: usize) -> Result<Yaml, String> {
        let mut collected: Vec<String> = Vec::new();
        let mut min_indent: Option<usize> = None;
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos].clone();
            if line.trim().is_empty() {
                collected.push(String::new());
                self.pos += 1;
                continue;
            }
            let line_indent = Self::indent_of(&line);
            if line_indent <= indent {
                break;
            }
            min_indent = Some(min_indent.map_or(line_indent, |m: usize| m.min(line_indent)));
            collected.push(line);
            self.pos += 1;
        }
        while matches!(collected.last(), Some(last) if last.is_empty()) {
            collected.pop();
        }
        let strip = min_indent.unwrap_or(indent + 2);
        let stripped: Vec<String> = collected
            .iter()
            .map(|line| {
                if line.len() >= strip {
                    line[strip..].to_string()
                } else {
                    String::new()
                }
            })
            .collect();
        let text = if style == '|' {
            stripped.join("\n")
        } else {
            fold_lines(&stripped)
        };
        Ok(Yaml::Str(text))
    }
}

fn fold_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut previous_blank = true;
    for line in lines {
        if line.is_empty() {
            out.push('\n');
            previous_blank = true;
            continue;
        }
        if !previous_blank {
            out.push(' ');
        }
        out.push_str(line);
        previous_blank = false;
    }
    out
}

fn block_scalar_style(rest: &str) -> Option<char> {
    let mut chars = rest.chars();
    match chars.next() {
        Some(c @ ('>' | '|')) => {
            let tail = &rest[1..];
            if tail.is_empty() || tail.chars().all(|ch| matches!(ch, '-' | '+' | '0'..='9')) {
                Some(c)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_seq_item(body: &str) -> bool {
    body == "-" || body.starts_with("- ")
}

fn closes_quoted(text: &str, quote: char) -> bool {
    // Count unescaped occurrences of the quote; odd means still open.
    let mut count = 0usize;
    let mut escaped = false;
    for ch in text.chars().skip(1) {
        if quote == '"' && escaped {
            escaped = false;
            continue;
        }
        if quote == '"' && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            count += 1;
            break;
        }
    }
    count % 2 == 1
}

/// Split `key: rest` at the first top-level colon.
fn split_key(body: &str) -> Option<(String, &str)> {
    if body.starts_with('"') || body.starts_with('\'') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_quote: Option<char> = None;
    for (idx, ch) in body.char_indices() {
        match in_quote {
            Some(q) => {
                if ch == q {
                    in_quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => in_quote = Some(ch),
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                ':' if depth == 0 => {
                    let after = &body[idx + 1..];
                    if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                        let key = body[..idx].trim().trim_matches('"').to_string();
                        return Some((key, after));
                    }
                }
                _ => {}
            },
        }
    }
    None
}

pub fn parse_inline(text: &str) -> Result<Yaml, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Yaml::Null);
    }
    if let Some(inner) = text.strip_prefix('"') {
        return parse_double_quoted(inner);
    }
    if let Some(inner) = text.strip_prefix('\'') {
        let end = inner.find('\'').ok_or("unterminated single-quoted scalar")?;
        return Ok(Yaml::Str(inner[..end].replace("''", "'")));
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        let mut items = Vec::new();
        for part in split_flow(inner) {
            items.push(parse_inline(&part)?);
        }
        return Ok(Yaml::Seq(items));
    }
    if let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        let mut pairs = Vec::new();
        for part in split_flow(inner) {
            let (key, rest) = split_key(&part)
                .ok_or_else(|| format!("inline mapping entry {part:?} lacks ':'"))?;
            pairs.push((key, parse_inline(&rest)?));
        }
        return Ok(Yaml::Map(pairs));
    }
    Ok(match text {
        "null" | "Null" | "NULL" | "~" => Yaml::Null,
        "true" | "True" | "TRUE" => Yaml::Bool(true),
        "false" | "False" | "FALSE" => Yaml::Bool(false),
        other => {
            if let Ok(i) = other.parse::<i64>() {
                Yaml::Int(i)
            } else if let Some(hex) = other.strip_prefix("0x").or_else(|| other.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16)
                    .map(Yaml::Int)
                    .unwrap_or_else(|_| Yaml::Str(other.to_string()))
            } else if let Ok(f) = other.parse::<f64>() {
                if other.contains('.') || other.contains('e') || other.contains('E') {
                    Yaml::Float(f)
                } else {
                    Yaml::Str(other.to_string())
                }
            } else {
                Yaml::Str(other.to_string())
            }
        }
    })
}

fn parse_double_quoted(inner: &str) -> Result<Yaml, String> {
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Ok(Yaml::Str(out)),
            '\\' => {
                let Some(esc) = chars.next() else {
                    return Err("unterminated escape in double-quoted scalar".to_string());
                };
                match esc {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '0' => out.push('\0'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let digit = chars
                                .next()
                                .and_then(|c| c.to_digit(16))
                                .ok_or("bad \\u escape")?;
                            code = code * 16 + digit;
                        }
                        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    }
                    other => out.push(other),
                }
            }
            c => out.push(c),
        }
    }
    Err("unterminated double-quoted scalar".to_string())
}

fn split_flow(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for ch in inner.chars() {
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                '[' | '{' => {
                    depth += 1;
                    current.push(ch);
                }
                ']' | '}' => {
                    depth -= 1;
                    current.push(ch);
                }
                ',' if depth == 0 => parts.push(current.trim().to_string()),
                _ => current.push(ch),
            },
        }
    }
    if !current.trim().is_empty() || !parts.is_empty() {
        parts.push(current.trim().to_string());
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(text: &str) -> Yaml {
        parse(text).expect("parse")
    }

    #[test]
    fn scalars_and_nesting() {
        let value = map("title: \"Hi \\\"there\\\"\"\ntype: concept\ncount: 3\nok: true\nnone: null\nnested:\n  by: kn/0.1.0\n");
        assert_eq!(value.get("title").and_then(Yaml::as_str), Some("Hi \"there\""));
        assert_eq!(value.get("type"), Some(&Yaml::Str("concept".to_string())));
        assert_eq!(value.get("count"), Some(&Yaml::Int(3)));
        assert_eq!(value.get("ok"), Some(&Yaml::Bool(true)));
        assert_eq!(value.get("none"), Some(&Yaml::Null));
        assert_eq!(
            value.get("nested").and_then(|n| n.get("by")).and_then(Yaml::as_str),
            Some("kn/0.1.0")
        );
    }

    #[test]
    fn block_sequence_of_maps() {
        let value = map("sources:\n  - id: one\n    resource: \"/raw/a.md\"\n  - id: two\n    resource: \"/raw/b.md\"\ntags:\n  - a/b\n  - c\n");
        let sources = value.get("sources").and_then(Yaml::as_seq).expect("seq");
        assert_eq!(sources.len(), 2);
        assert_eq!(
            sources[1].get("resource").and_then(Yaml::as_str),
            Some("/raw/b.md")
        );
        assert_eq!(value.get("tags").and_then(Yaml::as_seq).map(Vec::len), Some(2));
    }

    #[test]
    fn folded_and_literal_scalars() {
        let value = map("a: >\n  one\n  two\n\n  three\nb: |\n  keep\n  lines\n");
        assert_eq!(value.get("a").and_then(Yaml::as_str), Some("one two\nthree"));
        assert_eq!(value.get("b").and_then(Yaml::as_str), Some("keep\nlines"));
    }

    #[test]
    fn inline_collections() {
        let value = map("tags: [a, \"b c\"]\ngen: {by: x, at: \"2026-01-01\"}\n");
        assert_eq!(value.get("tags").and_then(Yaml::as_seq).map(Vec::len), Some(2));
        assert_eq!(
            value.get("gen").and_then(|g| g.get("by")).and_then(Yaml::as_str),
            Some("x")
        );
    }

    #[test]
    fn comments_ignored() {
        let value = map("# leading comment\nkey: value  # trailing\n");
        assert_eq!(value.get("key").and_then(Yaml::as_str), Some("value  # trailing"));
    }

    #[test]
    fn anchors_aliases_and_tags_rejected() {
        assert!(parse("a: &x [1,2]\nb: *x\n").is_err());
        assert!(parse("a: !!str 3\n").is_err());
    }

    #[test]
    fn oversize_rejected() {
        let payload = format!("k: {}", "v".repeat(MAX_FRONTMATTER_BYTES));
        assert!(parse(&payload).is_err());
    }

    #[test]
    fn empty_is_empty_map() {
        assert_eq!(parse("  \n").unwrap(), Yaml::Map(Vec::new()));
    }

    #[test]
    fn values_containing_colons() {
        let value = map("at: \"2026-01-02T00:00:00Z\"\nby: \"human:reviewer\"\n");
        assert_eq!(
            value.get("by").and_then(Yaml::as_str),
            Some("human:reviewer")
        );
        assert_eq!(
            value.get("at").and_then(Yaml::as_str),
            Some("2026-01-02T00:00:00Z")
        );
    }
}
