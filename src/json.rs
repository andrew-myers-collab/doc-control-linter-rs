//! A small JSON value: a parser for profile files and a writer that matches
//! Python `json.dumps(value, indent=2)` (ASCII output, two-space indent).

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// The number as text, so that it prints back without change.
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    /// Key order is kept. A repeated key: the last one wins in `get`.
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn int(n: i64) -> Json {
        Json::Num(n.to_string())
    }

    pub fn text(s: &str) -> Json {
        Json::Str(s.to_string())
    }

    /// Return a copy of the value for a key of an object.
    pub fn get(&self, key: &str) -> Option<Json> {
        match self {
            Json::Obj(items) => items
                .iter()
                .rev()
                .find(|item| item.0.as_str() == key)
                .map(|item| item.1.clone()),
            _ => None,
        }
    }

    /// Text with a two-space indent, as Python `json.dumps(v, indent=2)` gives.
    pub fn to_pretty(&self) -> String {
        let mut out = String::new();
        write_value(self, 0, &mut out);
        out
    }
}

/// Quote a string. Non-ASCII characters become \uXXXX escapes, as Python does by default.
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf).iter() {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
    out
}

fn write_value(v: &Json, level: usize, out: &mut String) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => out.push_str(n),
        Json::Str(s) => out.push_str(&quote(s)),
        Json::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&"  ".repeat(level + 1));
                write_value(item, level + 1, out);
            }
            out.push('\n');
            out.push_str(&"  ".repeat(level));
            out.push(']');
        }
        Json::Obj(items) => {
            if items.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&"  ".repeat(level + 1));
                out.push_str(&quote(&item.0));
                out.push_str(": ");
                write_value(&item.1, level + 1, out);
            }
            out.push('\n');
            out.push_str(&"  ".repeat(level));
            out.push('}');
        }
    }
}

/// Parse JSON text. The error is a short message with a character position.
pub fn parse(text: &str) -> Result<Json, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let value = parse_value(&chars, &mut pos)?;
    skip_ws(&chars, &mut pos);
    if pos != chars.len() {
        return Err(format!("extra data at char {}", pos));
    }
    Ok(value)
}

fn skip_ws(c: &[char], pos: &mut usize) {
    while *pos < c.len() && matches!(c[*pos], ' ' | '\t' | '\n' | '\r') {
        *pos += 1;
    }
}

fn parse_value(c: &[char], pos: &mut usize) -> Result<Json, String> {
    skip_ws(c, pos);
    if *pos >= c.len() {
        return Err(format!("expecting value at char {}", *pos));
    }
    match c[*pos] {
        '{' => parse_object(c, pos),
        '[' => parse_array(c, pos),
        '"' => Ok(Json::Str(parse_string(c, pos)?)),
        't' => literal(c, pos, "true", Json::Bool(true)),
        'f' => literal(c, pos, "false", Json::Bool(false)),
        'n' => literal(c, pos, "null", Json::Null),
        '-' | '0'..='9' => parse_number(c, pos),
        _ => Err(format!("expecting value at char {}", *pos)),
    }
}

fn literal(c: &[char], pos: &mut usize, word: &str, value: Json) -> Result<Json, String> {
    let w: Vec<char> = word.chars().collect();
    if *pos + w.len() <= c.len() && c[*pos..*pos + w.len()] == w[..] {
        *pos += w.len();
        Ok(value)
    } else {
        Err(format!("expecting value at char {}", *pos))
    }
}

fn parse_number(c: &[char], pos: &mut usize) -> Result<Json, String> {
    let start = *pos;
    while *pos < c.len() && matches!(c[*pos], '-' | '+' | '.' | 'e' | 'E' | '0'..='9') {
        *pos += 1;
    }
    let text: String = c[start..*pos].iter().collect();
    if text.parse::<f64>().is_err() {
        return Err(format!("bad number at char {}", start));
    }
    Ok(Json::Num(text))
}

fn parse_object(c: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1;
    let mut items: Vec<(String, Json)> = Vec::new();
    skip_ws(c, pos);
    if *pos < c.len() && c[*pos] == '}' {
        *pos += 1;
        return Ok(Json::Obj(items));
    }
    loop {
        skip_ws(c, pos);
        if *pos >= c.len() || c[*pos] != '"' {
            return Err(format!("expecting property name at char {}", *pos));
        }
        let key = parse_string(c, pos)?;
        skip_ws(c, pos);
        if *pos >= c.len() || c[*pos] != ':' {
            return Err(format!("expecting ':' at char {}", *pos));
        }
        *pos += 1;
        let value = parse_value(c, pos)?;
        items.push((key, value));
        skip_ws(c, pos);
        if *pos >= c.len() {
            return Err(format!("expecting ',' or '}}' at char {}", *pos));
        }
        if c[*pos] == ',' {
            *pos += 1;
        } else if c[*pos] == '}' {
            *pos += 1;
            return Ok(Json::Obj(items));
        } else {
            return Err(format!("expecting ',' or '}}' at char {}", *pos));
        }
    }
}

fn parse_array(c: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1;
    let mut items: Vec<Json> = Vec::new();
    skip_ws(c, pos);
    if *pos < c.len() && c[*pos] == ']' {
        *pos += 1;
        return Ok(Json::Arr(items));
    }
    loop {
        let value = parse_value(c, pos)?;
        items.push(value);
        skip_ws(c, pos);
        if *pos >= c.len() {
            return Err(format!("expecting ',' or ']' at char {}", *pos));
        }
        if c[*pos] == ',' {
            *pos += 1;
        } else if c[*pos] == ']' {
            *pos += 1;
            return Ok(Json::Arr(items));
        } else {
            return Err(format!("expecting ',' or ']' at char {}", *pos));
        }
    }
}

fn hex4(c: &[char], pos: &mut usize) -> Result<u32, String> {
    if *pos + 4 > c.len() {
        return Err(format!("invalid \\u escape at char {}", *pos));
    }
    let h: String = c[*pos..*pos + 4].iter().collect();
    *pos += 4;
    u32::from_str_radix(&h, 16).map_err(|_| format!("invalid \\u escape {}", h))
}

fn parse_string(c: &[char], pos: &mut usize) -> Result<String, String> {
    *pos += 1;
    let mut s = String::new();
    while *pos < c.len() {
        let ch = c[*pos];
        *pos += 1;
        if ch == '"' {
            return Ok(s);
        }
        if (ch as u32) < 0x20 {
            return Err(format!("invalid control character at char {}", *pos - 1));
        }
        if ch != '\\' {
            s.push(ch);
            continue;
        }
        if *pos >= c.len() {
            break;
        }
        let e = c[*pos];
        *pos += 1;
        match e {
            '"' => s.push('"'),
            '\\' => s.push('\\'),
            '/' => s.push('/'),
            'b' => s.push('\u{8}'),
            'f' => s.push('\u{c}'),
            'n' => s.push('\n'),
            'r' => s.push('\r'),
            't' => s.push('\t'),
            'u' => {
                let hi = hex4(c, pos)?;
                let mut code = hi;
                let pair = *pos + 1 < c.len() && c[*pos] == '\\' && c[*pos + 1] == 'u';
                if (0xD800..0xDC00).contains(&hi) && pair {
                    let save = *pos;
                    *pos += 2;
                    let lo = hex4(c, pos)?;
                    if (0xDC00..0xE000).contains(&lo) {
                        code = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                    } else {
                        *pos = save;
                    }
                }
                s.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            _ => return Err(format!("invalid escape at char {}", *pos - 1)),
        }
    }
    Err("unterminated string".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_escapes_like_python() {
        assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(quote("Proc\u{e9}dure"), "\"Proc\\u00e9dure\"");
        assert_eq!(quote("\u{1F600}"), "\"\\ud83d\\ude00\"");
        assert_eq!(quote("tab\there\u{7f}"), "\"tab\\there\\u007f\"");
    }

    #[test]
    fn pretty_matches_indent_two() {
        let v = Json::Obj(vec![
            ("files".to_string(), Json::int(2)),
            ("findings".to_string(), Json::Arr(Vec::new())),
            ("summary".to_string(), Json::Obj(vec![("ERROR".to_string(), Json::int(0))])),
        ]);
        let want = "{\n  \"files\": 2,\n  \"findings\": [],\n  \"summary\": {\n    \"ERROR\": 0\n  }\n}";
        assert_eq!(v.to_pretty(), want);
    }

    #[test]
    fn parse_reads_profile_shapes() {
        let v = parse("{\"a\": [\"x\", \"y\\u00e9\"], \"b\": true, \"c\": null, \"d\": -1.5e2, \"a\": [] }").unwrap();
        assert_eq!(v.get("a"), Some(Json::Arr(Vec::new())));
        assert_eq!(v.get("b"), Some(Json::Bool(true)));
        assert_eq!(v.get("c"), Some(Json::Null));
        assert_eq!(v.get("d"), Some(Json::Num("-1.5e2".to_string())));
        assert!(parse("{\"a\": }").is_err());
        assert!(parse("[1, 2").is_err());
        assert!(parse("{} x").is_err());
    }
}
