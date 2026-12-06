//! Minimal JSON reader/writer: the report contract needs stable key order and no
//! float-formatting dependency, so this replaces serde_json (offline builds have
//! no `ryu` in the registry cache).

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Int(i64),
    UInt(usize),
    /// Score-like number rendered with fixed precision.
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(&'static str, J)>),
}

impl J {
    pub fn s(v: impl Into<String>) -> J {
        J::Str(v.into())
    }

    pub fn obj(pairs: Vec<(&'static str, J)>) -> J {
        J::Obj(pairs)
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0, true);
        out
    }

    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0, false);
        out
    }

    fn write(&self, out: &mut String, indent: usize, pretty: bool) {
        match self {
            J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Int(i) => out.push_str(&i.to_string()),
            J::UInt(u) => out.push_str(&u.to_string()),
            J::Num(f) => {
                if f.is_finite() {
                    out.push_str(&format!("{f:.4}"));
                } else {
                    out.push_str("null");
                }
            }
            J::Str(s) => write_str(out, s),
            J::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if pretty {
                        out.push('\n');
                        out.push_str(&"  ".repeat(indent + 1));
                    }
                    item.write(out, indent + 1, pretty);
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&"  ".repeat(indent));
                }
                out.push(']');
            }
            J::Obj(pairs) => {
                if pairs.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (i, (key, value)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if pretty {
                        out.push('\n');
                        out.push_str(&"  ".repeat(indent + 1));
                    }
                    write_str(out, key);
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    value.write(out, indent + 1, pretty);
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&"  ".repeat(indent));
                }
                out.push('}');
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(pairs) => pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&Vec<J>> {
        match self {
            J::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            J::UInt(u) => Some(*u as u64),
            J::Int(i) => u64::try_from(*i).ok(),
            _ => None,
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        match self {
            J::UInt(u) => Some(*u),
            J::Int(i) => usize::try_from(*i).ok(),
            _ => None,
        }
    }
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// --------------------------------------------------------------------------- //
// 解析（golden 快照与 ingest 缓存都要读 JSON）
// --------------------------------------------------------------------------- //
pub fn parse(text: &str) -> Result<J, String> {
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let value = parse_value(&bytes, &mut i)?;
    skip_ws(&bytes, &mut i);
    if i != bytes.len() {
        return Err(format!("trailing data at char {i}"));
    }
    Ok(value)
}

fn skip_ws(b: &[char], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], ' ' | '\t' | '\n' | '\r') {
        *i += 1;
    }
}

fn parse_value(b: &[char], i: &mut usize) -> Result<J, String> {
    skip_ws(b, i);
    if *i >= b.len() {
        return Err("unexpected end of input".to_string());
    }
    match b[*i] {
        '{' => parse_obj(b, i),
        '[' => parse_arr(b, i),
        '"' => Ok(J::Str(parse_string(b, i)?)),
        't' => expect(b, i, "true").map(|_| J::Bool(true)),
        'f' => expect(b, i, "false").map(|_| J::Bool(false)),
        'n' => expect(b, i, "null").map(|_| J::Null),
        _ => parse_number(b, i),
    }
}

fn expect(b: &[char], i: &mut usize, lit: &str) -> Result<(), String> {
    let chars: Vec<char> = lit.chars().collect();
    if b.len() >= *i + chars.len() && b[*i..*i + chars.len()] == chars[..] {
        *i += chars.len();
        Ok(())
    } else {
        Err(format!("expected {lit} at char {i}"))
    }
}

fn parse_obj(b: &[char], i: &mut usize) -> Result<J, String> {
    *i += 1; // {
    let mut pairs: Vec<(&'static str, J)> = Vec::new();
    skip_ws(b, i);
    if *i < b.len() && b[*i] == '}' {
        *i += 1;
        return Ok(J::Obj(pairs));
    }
    loop {
        skip_ws(b, i);
        let key = parse_string(b, i)?;
        skip_ws(b, i);
        if *i >= b.len() || b[*i] != ':' {
            return Err(format!("expected ':' at char {i}"));
        }
        *i += 1;
        let value = parse_value(b, i)?;
        let leaked: &'static str = Box::leak(key.into_boxed_str());
        pairs.push((leaked, value));
        skip_ws(b, i);
        match b.get(*i) {
            Some(',') => {
                *i += 1;
            }
            Some('}') => {
                *i += 1;
                return Ok(J::Obj(pairs));
            }
            _ => return Err(format!("expected ',' or '}}' at char {i}")),
        }
    }
}

fn parse_arr(b: &[char], i: &mut usize) -> Result<J, String> {
    *i += 1; // [
    let mut items = Vec::new();
    skip_ws(b, i);
    if *i < b.len() && b[*i] == ']' {
        *i += 1;
        return Ok(J::Arr(items));
    }
    loop {
        items.push(parse_value(b, i)?);
        skip_ws(b, i);
        match b.get(*i) {
            Some(',') => {
                *i += 1;
            }
            Some(']') => {
                *i += 1;
                return Ok(J::Arr(items));
            }
            _ => return Err(format!("expected ',' or ']' at char {i}")),
        }
    }
}

fn parse_string(b: &[char], i: &mut usize) -> Result<String, String> {
    if b.get(*i) != Some(&'"') {
        return Err(format!("expected string at char {i}"));
    }
    *i += 1;
    let mut out = String::new();
    while *i < b.len() {
        match b[*i] {
            '"' => {
                *i += 1;
                return Ok(out);
            }
            '\\' => {
                *i += 1;
                let Some(esc) = b.get(*i) else {
                    return Err("unterminated escape".to_string());
                };
                *i += 1;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let hi = hex4(b, i)?;
                        let code = if (0xD800..0xDC00).contains(&hi) {
                            if b.get(*i) == Some(&'\\') && b.get(*i + 1) == Some(&'u') {
                                *i += 2;
                                let lo = hex4(b, i)?;
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                0xFFFD
                            }
                        } else {
                            hi
                        };
                        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    }
                    other => return Err(format!("bad escape \\{other}")),
                }
            }
            c => {
                out.push(c);
                *i += 1;
            }
        }
    }
    Err("unterminated string".to_string())
}

fn hex4(b: &[char], i: &mut usize) -> Result<u32, String> {
    let mut value = 0u32;
    for _ in 0..4 {
        let Some(c) = b.get(*i) else {
            return Err("truncated \\u escape".to_string());
        };
        let digit = c.to_digit(16).ok_or_else(|| format!("bad hex {c}"))?;
        value = value * 16 + digit;
        *i += 1;
    }
    Ok(value)
}

fn parse_number(b: &[char], i: &mut usize) -> Result<J, String> {
    let start = *i;
    if b.get(*i) == Some(&'-') {
        *i += 1;
    }
    while *i < b.len() && b[*i].is_ascii_digit() {
        *i += 1;
    }
    let mut is_float = false;
    if b.get(*i) == Some(&'.') {
        is_float = true;
        *i += 1;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    if matches!(b.get(*i), Some('e') | Some('E')) {
        is_float = true;
        *i += 1;
        if matches!(b.get(*i), Some('+') | Some('-')) {
            *i += 1;
        }
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    let text: String = b[start..*i].iter().collect();
    if text.is_empty() || text == "-" {
        return Err(format!("bad number at char {start}"));
    }
    if is_float {
        text.parse::<f64>()
            .map(J::Num)
            .map_err(|_| format!("bad float {text:?}"))
    } else {
        text.parse::<i64>()
            .map(J::Int)
            .map_err(|_| format!("bad int {text:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_report_shapes() {
        let value = J::obj(vec![
            ("success", J::Bool(true)),
            ("is_healthy", J::Bool(false)),
            ("total", J::UInt(32)),
            ("broken_links", J::Arr(vec![J::obj(vec![
                ("source", J::s("wiki/a.md")),
                ("target", J::s("Missing \"note\"")),
            ])])),
            ("empty", J::Arr(vec![])),
        ]);
        let text = value.render();
        let back = parse(&text).expect("parse");
        assert_eq!(back.get("total").and_then(J::as_usize), Some(32));
        let links = back.get("broken_links").and_then(J::as_arr).unwrap();
        assert_eq!(
            links[0].get("target").and_then(J::as_str),
            Some("Missing \"note\"")
        );
    }

    #[test]
    fn escapes_control_and_unicode() {
        let value = J::s("a\u{1}b\n中");
        let text = value.compact();
        assert_eq!(parse(&text).unwrap(), J::s("a\u{1}b\n中"));
    }
}
