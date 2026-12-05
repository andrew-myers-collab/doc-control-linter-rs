//! Read Markdown and .docx files into one simple document model.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::xml::{self, Element};
use crate::zip;

/// The seven required metadata fields.
pub const FIELDS: [&str; 7] = [
    "doc_id",
    "title",
    "revision",
    "effective_date",
    "owner",
    "review_cycle_months",
    "status",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heading,
    Para,
    Table,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: Kind,
    /// Line number (Markdown), or p<N> / t<N> (.docx).
    pub loc: String,
    pub text: String,
    pub level: usize,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct Doc {
    /// Display path.
    pub path: String,
    /// Path on disk.
    pub fs: PathBuf,
    /// None means no metadata block.
    pub meta: Option<BTreeMap<String, String>>,
    pub meta_locs: BTreeMap<String, String>,
    pub blocks: Vec<Block>,
    /// Set for DC090.
    pub error: Option<String>,
    /// Count of w:ins, w:del, w:moveFrom, w:moveTo (.docx).
    pub tracked_changes: usize,
    /// Count of w:comment elements (.docx).
    pub comments: usize,
    /// Line of a code fence that never closes (Markdown with skip_code), else 0.
    pub unclosed_fence: usize,
}

impl Doc {
    pub fn new(path: &str, fs: &Path) -> Doc {
        Doc {
            path: path.to_string(),
            fs: fs.to_path_buf(),
            meta: None,
            meta_locs: BTreeMap::new(),
            blocks: Vec::new(),
            error: None,
            tracked_changes: 0,
            comments: 0,
            unclosed_fence: 0,
        }
    }
}

/// Opt-in parsing switches.
#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    pub skip_code: bool,
    /// Lower-case section names. When set, bold paragraphs that name one are headings.
    pub bold_names: Option<Vec<String>>,
    /// false: the first table holds the metadata; true: the first table with 3 known fields.
    pub meta_table_any: bool,
}

fn block(kind: Kind, loc: String, text: String, level: usize, rows: Vec<Vec<String>>) -> Block {
    Block { kind, loc, text, level, rows }
}

/// Lower-case, trim, and turn white space runs into "_" ("Effective Date" -> "effective_date").
pub fn norm_key(name: &str) -> String {
    let low = name.trim().to_lowercase();
    let mut out = String::new();
    let mut in_space = false;
    for c in low.chars() {
        if c.is_whitespace() {
            if !in_space {
                out.push('_');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// Strip a leading number such as 1, 1.2 or 1.2. and lower-case the text.
pub fn norm_heading(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 {
        while i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i < chars.len() && chars[i] == '.' {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
    }
    let rest: String = chars[i..].iter().collect();
    rest.trim().to_lowercase()
}

/// Split text into lines at the same breaks as Python `str.splitlines()`.
pub fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                lines.push(std::mem::take(&mut cur));
            }
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                lines.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// A Markdown heading `#` to `###`: return (level, text).
pub fn md_heading(s: &str) -> Option<(usize, String)> {
    let hashes = s.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 3 {
        return None;
    }
    let rest = &s[hashes..];
    match rest.chars().next() {
        Some(c) if c.is_whitespace() => {}
        _ => return None,
    }
    let text = rest.trim();
    if text.is_empty() {
        return None;
    }
    Some((hashes, text.to_string()))
}

/// A thematic break: three or more of - * _.
fn is_rule(s: &str) -> bool {
    s.chars().count() >= 3 && s.chars().all(|c| c == '-' || c == '*' || c == '_')
}

/// A table separator cell such as --- or :---:.
fn is_sep(cell: &str) -> bool {
    let mut t = cell;
    if let Some(x) = t.strip_prefix(':') {
        t = x;
    }
    if let Some(x) = t.strip_suffix(':') {
        t = x;
    }
    !t.is_empty() && t.chars().all(|c| c == '-')
}

/// Blank fenced code and HTML comments; keep line numbers. Return the line of an unclosed fence, or 0.
fn blank_code(lines: &mut [String], start: usize) -> usize {
    let mut fence: Option<(char, usize, usize)> = None;
    let mut in_comment = false;
    for i in start..lines.len() {
        let line = lines[i].clone();
        let s = line.trim().to_string();
        if let Some((ch, count, _)) = fence {
            let marker: String = std::iter::repeat(ch).take(count).collect();
            if s.starts_with(&marker) {
                fence = None;
            }
            lines[i] = String::new();
            continue;
        }
        if !in_comment {
            if let Some(first) = s.chars().next() {
                if first == '`' || first == '~' {
                    let run = s.chars().take_while(|c| *c == first).count();
                    if run >= 3 {
                        fence = Some((first, run, i + 1));
                        lines[i] = String::new();
                        continue;
                    }
                }
            }
        }
        let mut rest = line;
        let mut kept = String::new();
        while !rest.is_empty() {
            if in_comment {
                match rest.find("-->") {
                    None => rest = String::new(),
                    Some(end) => {
                        rest = rest[end + 3..].to_string();
                        in_comment = false;
                    }
                }
            } else {
                match rest.find("<!--") {
                    None => {
                        kept.push_str(&rest);
                        rest = String::new();
                    }
                    Some(b) => {
                        kept.push_str(&rest[..b]);
                        rest = rest[b + 4..].to_string();
                        in_comment = true;
                    }
                }
            }
        }
        lines[i] = kept;
    }
    match fence {
        Some((_, _, line)) => line,
        None => 0,
    }
}

/// Parse Markdown text: front matter, headings, pipe tables, and paragraph lines.
pub fn parse_markdown(text: &str, path: &str, fs: &Path, skip_code: bool) -> Doc {
    let mut lines = split_lines(text.trim_start_matches('\u{feff}'));
    let mut doc = Doc::new(path, fs);
    let mut start = 0;
    if !lines.is_empty() && lines[0].trim() == "---" {
        for end in 1..lines.len() {
            if lines[end].trim() == "---" {
                let mut meta = BTreeMap::new();
                for (k, line) in lines.iter().enumerate().take(end).skip(1) {
                    if let Some(p) = line.find(':') {
                        let key = norm_key(&line[..p]);
                        meta.insert(key.clone(), line[p + 1..].trim().to_string());
                        doc.meta_locs.insert(key, (k + 1).to_string());
                    }
                }
                doc.meta = Some(meta);
                start = end + 1;
                break;
            }
        }
    }
    if skip_code {
        doc.unclosed_fence = blank_code(&mut lines, start);
    }
    let n = lines.len();
    let mut i = start;
    while i < n {
        let s = lines[i].trim().to_string();
        if s.is_empty() || is_rule(&s) {
            i += 1;
        } else if let Some((level, text)) = md_heading(&s) {
            doc.blocks.push(block(Kind::Heading, (i + 1).to_string(), text, level, Vec::new()));
            i += 1;
        } else if s.starts_with('|') {
            let first = i;
            let mut rows: Vec<Vec<String>> = Vec::new();
            while i < n && lines[i].trim().starts_with('|') {
                let row = lines[i].trim();
                let inner = if row.ends_with('|') && row.len() > 1 { &row[1..row.len() - 1] } else { &row[1..] };
                let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
                if !cells.iter().all(|c| is_sep(c)) {
                    rows.push(cells);
                }
                i += 1;
            }
            let all: Vec<String> = rows.iter().flat_map(|r| r.iter().cloned()).collect();
            doc.blocks.push(block(Kind::Table, (first + 1).to_string(), all.join(" "), 0, rows));
        } else {
            doc.blocks.push(block(Kind::Para, (i + 1).to_string(), s, 0, Vec::new()));
            i += 1;
        }
    }
    doc
}

/// Heading level from a paragraph style such as Heading1 or "heading 2".
fn heading_level(style: &str) -> Option<usize> {
    let low = style.to_lowercase();
    let rest = low.strip_prefix("heading")?;
    match rest.trim_start() {
        "1" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        _ => None,
    }
}

fn is_bold(run: &Element) -> bool {
    match run.child_w("rPr").and_then(|r| r.child_w("b")) {
        Some(b) => {
            let val = b.attr_w("val").unwrap_or("").to_lowercase();
            val != "0" && val != "false"
        }
        None => false,
    }
}

/// Collect (text, bold) for every w:r in this subtree.
fn collect_runs(el: &Element, out: &mut Vec<(String, bool)>) {
    if el.is_w("r") {
        out.push((el.text_w(), is_bold(el)));
    }
    for c in &el.children {
        collect_runs(c, out);
    }
}

/// True when a paragraph with no heading style looks like a bold section heading.
fn bold_heading(p: &Element, text: &str, names: &[String]) -> bool {
    let mut runs = Vec::new();
    collect_runs(p, &mut runs);
    let runs: Vec<(String, bool)> = runs.into_iter().filter(|r| !r.0.trim().is_empty()).collect();
    !runs.is_empty()
        && runs.iter().all(|r| r.1)
        && text.split_whitespace().count() <= 8
        && !text.ends_with('.')
        && names.contains(&norm_heading(text))
}

fn xml_from(bytes: &[u8]) -> Result<Element, String> {
    let text = match String::from_utf8(bytes.to_vec()) {
        Ok(t) => t,
        Err(_) => return Err("ParseError: not well-formed (invalid token)".to_string()),
    };
    xml::parse(&text).map_err(|e| format!("ParseError: {}", e))
}

/// Read word/document.xml and count word/comments.xml comments.
fn read_package(data: &[u8]) -> Result<(Element, usize), String> {
    let list = zip::entries(data)?;
    let di = match zip::find(&list, "word/document.xml") {
        Some(i) => i,
        None => {
            return Err("KeyError: \"There is no item named 'word/document.xml' in the archive\"".to_string())
        }
    };
    let root = xml_from(&zip::read(data, &list[di])?)?;
    let mut comments = 0;
    if let Some(ci) = zip::find(&list, "word/comments.xml") {
        comments = xml_from(&zip::read(data, &list[ci])?)?.count_w(&["comment"]);
    }
    Ok((root, comments))
}

fn cell_text(tc: &Element) -> String {
    let parts: Vec<String> = tc.children_w("p").iter().map(|p| p.text_w()).collect();
    parts.join(" ").trim().to_string()
}

/// Read a .docx. A bad package sets doc.error (DC090). An unreadable file is a fatal error.
pub fn parse_docx(fs: &Path, path: &str, opts: &ParseOptions) -> Result<Doc, String> {
    let data = std::fs::read(fs).map_err(|e| format!("cannot read {}: {}", path, e))?;
    let mut doc = Doc::new(path, fs);
    let (root, comments) = match read_package(&data) {
        Ok(v) => v,
        Err(msg) => {
            doc.error = Some(format!("cannot read .docx: {}", msg));
            return Ok(doc);
        }
    };
    doc.comments = comments;
    let body = match root.child_w("body") {
        Some(b) => b,
        None => {
            doc.error = Some("cannot read .docx: ValueError: no w:body element".to_string());
            return Ok(doc);
        }
    };
    doc.tracked_changes = root.count_w(&["ins", "del", "moveFrom", "moveTo"]);
    let mut pn = 0;
    let mut tn = 0;
    for el in &body.children {
        if el.is_w("p") {
            pn += 1;
            let text = el.text_w().trim().to_string();
            if text.is_empty() {
                continue;
            }
            let style = el
                .child_w("pPr")
                .and_then(|p| p.child_w("pStyle"))
                .and_then(|s| s.attr_w("val"))
                .unwrap_or("")
                .to_string();
            let loc = format!("p{}", pn);
            match heading_level(&style) {
                Some(level) => doc.blocks.push(block(Kind::Heading, loc, text, level, Vec::new())),
                None => {
                    let bold = match &opts.bold_names {
                        Some(names) => bold_heading(el, &text, names),
                        None => false,
                    };
                    if bold {
                        doc.blocks.push(block(Kind::Heading, loc, text, 1, Vec::new()));
                    } else {
                        doc.blocks.push(block(Kind::Para, loc, text, 0, Vec::new()));
                    }
                }
            }
        } else if el.is_w("tbl") {
            tn += 1;
            let mut rows: Vec<Vec<String>> = Vec::new();
            for tr in el.children_w("tr") {
                rows.push(tr.children_w("tc").iter().map(|tc| cell_text(tc)).collect());
            }
            let all: Vec<String> = rows.iter().flat_map(|r| r.iter().cloned()).collect();
            doc.blocks.push(block(Kind::Table, format!("t{}", tn), all.join(" "), 0, rows));
        }
    }
    // Find the metadata table, take it out of the body.
    let tables: Vec<usize> = (0..doc.blocks.len()).filter(|&i| doc.blocks[i].kind == Kind::Table).collect();
    let candidates: Vec<usize> = if opts.meta_table_any { tables } else { tables.into_iter().take(1).collect() };
    let need = if opts.meta_table_any { 3 } else { 1 };
    for bi in candidates {
        let mut pairs: BTreeMap<String, String> = BTreeMap::new();
        for r in &doc.blocks[bi].rows {
            if r.len() >= 2 {
                pairs.insert(norm_key(&r[0]), r[1].clone());
            }
        }
        let known = pairs.keys().filter(|k| FIELDS.contains(&k.as_str())).count();
        if known >= need {
            let loc = doc.blocks[bi].loc.clone();
            for k in pairs.keys() {
                doc.meta_locs.insert(k.clone(), loc.clone());
            }
            doc.meta = Some(pairs);
            doc.blocks.remove(bi);
            break;
        }
    }
    Ok(doc)
}

/// Parse one .md or .docx file. Err is a fatal error (exit code 2).
pub fn parse_file(fs: &Path, path: &str, opts: &ParseOptions) -> Result<Doc, String> {
    let low = fs.to_string_lossy().to_lowercase();
    if low.ends_with(".docx") {
        return parse_docx(fs, path, opts);
    }
    if low.ends_with(".md") {
        let bytes = std::fs::read(fs).map_err(|e| format!("cannot read {}: {}", path, e))?;
        let body: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { &bytes[..] };
        let text = String::from_utf8(body.to_vec()).map_err(|e| format!("cannot read {}: {}", path, e))?;
        return Ok(parse_markdown(&text, path, fs, opts.skip_code));
    }
    Err(format!("unsupported file type: {}", path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(text: &str, skip: bool) -> Doc {
        parse_markdown(text, "t.md", Path::new("t.md"), skip)
    }

    #[test]
    fn norm_helpers() {
        assert_eq!(norm_key("  Effective   Date "), "effective_date");
        assert_eq!(norm_heading("1.2. Revision History"), "revision history");
        assert_eq!(norm_heading("10 Scope"), "scope");
        assert_eq!(norm_heading("Scope 2"), "scope 2");
        assert_eq!(norm_heading("1.x Purpose"), "x purpose");
    }

    #[test]
    fn split_lines_like_python() {
        assert_eq!(split_lines("a\r\nb\rc\n"), vec!["a", "b", "c"]);
        assert_eq!(split_lines("\n"), vec![""]);
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn markdown_blocks_and_front_matter() {
        let d = md("---\ndoc_id: X-1\nTitle Text : Demo\n---\n# 1 Purpose\n#### deep\n---\n| a | b |\n|---|:-:|\n| 1 | 2 |\ntext\n", false);
        let meta = d.meta.clone().unwrap();
        assert_eq!(meta.get("doc_id").map(|s| s.as_str()), Some("X-1"));
        assert_eq!(meta.get("title_text").map(|s| s.as_str()), Some("Demo"));
        assert_eq!(d.meta_locs.get("title_text").map(|s| s.as_str()), Some("3"));
        let kinds: Vec<Kind> = d.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, vec![Kind::Heading, Kind::Para, Kind::Table, Kind::Para]);
        assert_eq!(d.blocks[2].rows, vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(d.blocks[2].loc, "8");
    }

    #[test]
    fn skip_code_blanks_fences_and_comments() {
        let text = "# A\n<!-- c\n# B -->x\n```\n# C\n```\n~~~\n# D\n";
        let d = md(text, true);
        let heads: Vec<String> = d.blocks.iter().filter(|b| b.kind == Kind::Heading).map(|b| b.text.clone()).collect();
        assert_eq!(heads, vec!["A"]);
        assert_eq!(d.unclosed_fence, 7);
        assert!(d.blocks.iter().any(|b| b.text == "x"));
        let plain = md(text, false);
        // Without the switch, "# B -->x", "# C" and "# D" are headings too.
        assert_eq!(plain.blocks.iter().filter(|b| b.kind == Kind::Heading).count(), 4);
    }

    #[test]
    fn heading_styles() {
        assert_eq!(heading_level("Heading1"), Some(1));
        assert_eq!(heading_level("heading 3"), Some(3));
        assert_eq!(heading_level("Heading4"), None);
        assert_eq!(heading_level("Title"), None);
    }
}
