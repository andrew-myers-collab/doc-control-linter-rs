//! A small XML reader for WordprocessingML parts. It builds an element tree with
//! namespace URIs, and keeps the text before the first child (like ElementTree `.text`).

/// The WordprocessingML main namespace.
pub const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

#[derive(Clone, Debug, Default)]
pub struct Element {
    pub ns: String,
    pub name: String,
    /// (namespace URI, local name, value)
    pub attrs: Vec<(String, String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    pub fn is_w(&self, name: &str) -> bool {
        self.ns == W && self.name == name
    }

    /// First direct child with this WordprocessingML name.
    pub fn child_w(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.is_w(name))
    }

    /// Direct children with this WordprocessingML name.
    pub fn children_w(&self, name: &str) -> Vec<&Element> {
        self.children.iter().filter(|c| c.is_w(name)).collect()
    }

    /// Value of a w:-namespaced attribute.
    pub fn attr_w(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.0.as_str() == W && a.1.as_str() == name)
            .map(|a| a.2.as_str())
    }

    /// Count this element and its descendants whose w: name is in `names`.
    pub fn count_w(&self, names: &[&str]) -> usize {
        let own = if self.ns == W && names.contains(&self.name.as_str()) { 1 } else { 0 };
        own + self.children.iter().map(|c| c.count_w(names)).sum::<usize>()
    }

    /// Text of all w:t elements in this subtree, in document order.
    pub fn text_w(&self) -> String {
        let mut s = String::new();
        self.push_text(&mut s);
        s
    }

    fn push_text(&self, out: &mut String) {
        if self.is_w("t") {
            out.push_str(&self.text);
        }
        for c in &self.children {
            c.push_text(out);
        }
    }
}

struct Frame {
    el: Element,
    qname: String,
    scope: Vec<(String, String)>,
}

fn find_from(src: &str, start: usize, pat: &str) -> Option<usize> {
    src[start..].find(pat).map(|p| p + start)
}

fn skip_past(src: &str, start: usize, pat: &str) -> Result<usize, String> {
    find_from(src, start, pat)
        .map(|p| p + pat.len())
        .ok_or_else(|| "unclosed token".to_string())
}

/// Index of the '>' that ends a tag, outside quoted attribute values.
fn tag_end(b: &[u8], start: usize) -> Option<usize> {
    let mut quote: u8 = 0;
    let mut j = start + 1;
    while j < b.len() {
        let c = b[j];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// Replace the five XML entities and character references.
pub fn decode_entities(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        let after = &rest[p + 1..];
        let semi = match after.find(';') {
            Some(i) => i,
            None => return Err("undefined entity".to_string()),
        };
        let name = &after[..semi];
        let ch = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(h) = name.strip_prefix("#x") {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = name.strip_prefix('#') {
                    d.parse::<u32>().ok()
                } else {
                    None
                };
                match code.and_then(char::from_u32) {
                    Some(c) => c,
                    None => return Err(format!("undefined entity &{};", name)),
                }
            }
        };
        out.push(ch);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn parse_attrs(s: &str) -> Result<Vec<(String, String)>, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let start = i;
        while i < chars.len() && chars[i] != '=' && !chars[i].is_whitespace() {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if name.is_empty() || i >= chars.len() || chars[i] != '=' {
            return Err("not well-formed (invalid token)".to_string());
        }
        i += 1;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || (chars[i] != '"' && chars[i] != '\'') {
            return Err("not well-formed (invalid token)".to_string());
        }
        let q = chars[i];
        i += 1;
        let vstart = i;
        while i < chars.len() && chars[i] != q {
            i += 1;
        }
        if i >= chars.len() {
            return Err("not well-formed (invalid token)".to_string());
        }
        let raw: String = chars[vstart..i].iter().collect();
        i += 1;
        out.push((name, decode_entities(&raw)?));
    }
    Ok(out)
}

/// Map a qualified name to (namespace URI, local name).
fn resolve(qname: &str, scope: &[(String, String)], use_default: bool) -> Result<(String, String), String> {
    match qname.find(':') {
        Some(p) => {
            let prefix = &qname[..p];
            let local = &qname[p + 1..];
            if prefix == "xml" {
                return Ok(("http://www.w3.org/XML/1998/namespace".to_string(), local.to_string()));
            }
            match scope.iter().rev().find(|e| e.0.as_str() == prefix) {
                Some(e) => Ok((e.1.clone(), local.to_string())),
                None => Err(format!("unbound prefix: {}", prefix)),
            }
        }
        None => {
            if use_default {
                if let Some(e) = scope.iter().rev().find(|e| e.0.is_empty()) {
                    return Ok((e.1.clone(), qname.to_string()));
                }
            }
            Ok((String::new(), qname.to_string()))
        }
    }
}

fn start_element(inner: &str, parent_scope: Vec<(String, String)>) -> Result<Frame, String> {
    let mut scope = parent_scope;
    let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
    let qname = inner[..name_end].to_string();
    if qname.is_empty() {
        return Err("not well-formed (invalid token)".to_string());
    }
    let raw_attrs = parse_attrs(&inner[name_end..])?;
    for a in &raw_attrs {
        if a.0 == "xmlns" {
            scope.push((String::new(), a.1.clone()));
        } else if let Some(p) = a.0.strip_prefix("xmlns:") {
            scope.push((p.to_string(), a.1.clone()));
        }
    }
    let (ns, name) = resolve(&qname, &scope, true)?;
    let mut attrs = Vec::new();
    for a in raw_attrs {
        if a.0 == "xmlns" || a.0.starts_with("xmlns:") {
            continue;
        }
        let (ans, alocal) = resolve(&a.0, &scope, false)?;
        attrs.push((ans, alocal, a.1));
    }
    let el = Element { ns, name, attrs, text: String::new(), children: Vec::new() };
    Ok(Frame { el, qname, scope })
}

fn add_text(stack: &mut [Frame], text: &str) {
    if let Some(top) = stack.last_mut() {
        if top.el.children.is_empty() {
            top.el.text.push_str(text);
        }
    }
}

fn finish(stack: &mut [Frame], root: &mut Option<Element>, el: Element) -> Result<(), String> {
    match stack.last_mut() {
        Some(parent) => {
            parent.el.children.push(el);
            Ok(())
        }
        None => {
            if root.is_some() {
                return Err("junk after document element".to_string());
            }
            *root = Some(el);
            Ok(())
        }
    }
}

/// Parse an XML document into its root element.
pub fn parse(src: &str) -> Result<Element, String> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let b = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Element> = None;
    while i < b.len() {
        if b[i] != b'<' {
            let end = find_from(src, i, "<").unwrap_or(b.len());
            let raw = &src[i..end];
            if stack.is_empty() {
                if !raw.trim().is_empty() {
                    return Err("syntax error".to_string());
                }
            } else {
                let text = decode_entities(raw)?;
                add_text(&mut stack, &text);
            }
            i = end;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<?") {
            i = skip_past(src, i, "?>")?;
            continue;
        }
        if rest.starts_with("<!--") {
            i = skip_past(src, i, "-->")?;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let end = match find_from(src, i + 9, "]]>") {
                Some(e) => e,
                None => return Err("unclosed CDATA section".to_string()),
            };
            if stack.is_empty() {
                return Err("syntax error".to_string());
            }
            let text = src[i + 9..end].to_string();
            add_text(&mut stack, &text);
            i = end + 3;
            continue;
        }
        if rest.starts_with("<!") {
            i = skip_past(src, i, ">")?;
            continue;
        }
        if rest.starts_with("</") {
            let end = match find_from(src, i, ">") {
                Some(e) => e,
                None => return Err("unclosed token".to_string()),
            };
            let qname = src[i + 2..end].trim().to_string();
            let frame = match stack.pop() {
                Some(f) => f,
                None => return Err("syntax error".to_string()),
            };
            if frame.qname != qname {
                return Err("mismatched tag".to_string());
            }
            finish(&mut stack, &mut root, frame.el)?;
            i = end + 1;
            continue;
        }
        if root.is_some() && stack.is_empty() {
            return Err("junk after document element".to_string());
        }
        let end = match tag_end(b, i) {
            Some(e) => e,
            None => return Err("unclosed token".to_string()),
        };
        let mut inner = &src[i + 1..end];
        let self_closing = inner.ends_with('/');
        if self_closing {
            inner = &inner[..inner.len() - 1];
        }
        let parent_scope = match stack.last() {
            Some(f) => f.scope.clone(),
            None => Vec::new(),
        };
        let frame = start_element(inner, parent_scope)?;
        if self_closing {
            finish(&mut stack, &mut root, frame.el)?;
        } else {
            stack.push(frame);
        }
        i = end + 1;
    }
    if !stack.is_empty() {
        return Err("no element found".to_string());
    }
    match root {
        Some(r) => Ok(r),
        None => Err("no element found".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_resolves_namespaces_and_entities() {
        let src = "<?xml version=\"1.0\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                   <w:body><w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t xml:space=\"preserve\">A &amp; B &#233;</w:t></w:r></w:p>\
                   <!-- note --><x:other xmlns:x=\"urn:demo\"/></w:body></w:document>";
        let root = parse(src).unwrap();
        assert!(root.is_w("document"));
        let body = root.child_w("body").unwrap();
        assert_eq!(body.children.len(), 2);
        let p = body.child_w("p").unwrap();
        assert_eq!(p.text_w(), "A & B \u{e9}");
        let style = p.child_w("pPr").and_then(|x| x.child_w("pStyle")).and_then(|s| s.attr_w("val"));
        assert_eq!(style, Some("Heading1"));
        assert_eq!(body.children[1].ns, "urn:demo");
        assert_eq!(root.count_w(&["p", "r"]), 2);
    }

    #[test]
    fn parse_rejects_bad_xml() {
        assert!(parse("<a><b></a>").is_err());
        assert!(parse("<a>").is_err());
        assert!(parse("<a/><b/>").is_err());
        assert!(parse("<p:a/>").is_err());
        assert!(parse("<a>&bogus;</a>").is_err());
        assert!(parse("").is_err());
    }
}
