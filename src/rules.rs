//! Profile loading and the per-document checks (DC001 to DC043, DC090 to DC092).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;

use crate::dates::{add_months, days_left, parse_date, review_state, Date};
use crate::json::{self, Json};
use crate::parse::{norm_heading, Doc, Kind, ParseOptions, FIELDS};
use crate::register::Row;

pub const STATUSES: [&str; 3] = ["draft", "effective", "obsolete"];
pub const DEFAULT_SECTIONS: [&str; 7] = [
    "Purpose",
    "Scope",
    "Definitions?",
    "Procedure",
    "Records",
    "References",
    "Revision History",
];
pub const DEFAULT_REVISION_PATTERN: &str = r"^([A-Z]{1,2}|\d{1,3})$";
pub const DEFAULT_REFERENCE_PATTERN: &str = r"\b([A-Z]{2,5}-\d{3,5})(?:\s+Rev\.?\s*([A-Z]{1,2}|\d{1,3}))?\b";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub loc: String,
    pub id: String,
    pub severity: String,
    pub message: String,
}

impl Finding {
    pub fn new(path: &str, loc: &str, id: &str, severity: &str, message: String) -> Finding {
        Finding {
            path: path.to_string(),
            loc: loc.to_string(),
            id: id.to_string(),
            severity: severity.to_string(),
            message,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Profile {
    /// (name, optional) in profile order.
    pub sections: Vec<(String, bool)>,
    pub rev_re: Regex,
    pub ref_re: Regex,
    pub skip_code: bool,
    pub bold_headings: bool,
    pub meta_table_any: bool,
}

/// The built-in profile as a JSON object.
pub fn default_profile_json() -> Json {
    Json::Obj(vec![
        (
            "required_sections".to_string(),
            Json::Arr(DEFAULT_SECTIONS.iter().map(|s| Json::text(s)).collect()),
        ),
        ("revision_pattern".to_string(), Json::text(DEFAULT_REVISION_PATTERN)),
        ("reference_pattern".to_string(), Json::text(DEFAULT_REFERENCE_PATTERN)),
    ])
}

fn bad(msg: &str) -> String {
    format!("bad profile: {}", msg)
}

fn pattern(v: Option<Json>, key: &str) -> Result<Regex, String> {
    match v {
        Some(Json::Str(p)) => Regex::new(&p).map_err(|e| bad(&format!("{}: {}", key, e))),
        _ => Err(bad(&format!("{} must be a string", key))),
    }
}

fn flag(v: Option<Json>) -> Result<bool, String> {
    match v {
        None => Ok(false),
        Some(Json::Bool(b)) => Ok(b),
        Some(_) => Err(bad("skip_code and bold_headings must be true or false")),
    }
}

/// Build a profile from a merged JSON object (defaults first, user keys after).
pub fn build_profile(data: &Json) -> Result<Profile, String> {
    let mut sections = Vec::new();
    match data.get("required_sections") {
        Some(Json::Arr(items)) => {
            for item in &items {
                match item {
                    Json::Str(s) if !s.trim().is_empty() => {
                        let t = s.trim();
                        sections.push((t.trim_end_matches('?').trim().to_string(), t.ends_with('?')));
                    }
                    _ => return Err(bad("required_sections must be a list of names")),
                }
            }
        }
        _ => return Err(bad("required_sections must be a list of names")),
    }
    let rev_re = pattern(data.get("revision_pattern"), "revision_pattern")?;
    let ref_re = pattern(data.get("reference_pattern"), "reference_pattern")?;
    let skip_code = flag(data.get("skip_code"))?;
    let bold_headings = flag(data.get("bold_headings"))?;
    let meta_table_any = match data.get("metadata_table") {
        None => false,
        Some(Json::Str(s)) if s == "first" => false,
        Some(Json::Str(s)) if s == "any" => true,
        Some(_) => return Err(bad("metadata_table must be first or any")),
    };
    Ok(Profile { sections, rev_re, ref_re, skip_code, bold_headings, meta_table_any })
}

/// Load the profile file, or the built-in default when no path is given.
pub fn load_profile(path: Option<&Path>, shown: &str) -> Result<Profile, String> {
    let p = match path {
        None => return build_profile(&default_profile_json()),
        Some(p) => p,
    };
    let bytes = std::fs::read(p).map_err(|e| format!("cannot read profile {}: {}", shown, e))?;
    let body: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { &bytes[..] };
    let text = String::from_utf8(body.to_vec()).map_err(|e| format!("cannot read profile {}: {}", shown, e))?;
    let data = json::parse(&text).map_err(|e| format!("cannot read profile {}: {}", shown, e))?;
    let user = match data {
        Json::Obj(items) => items,
        _ => return Err(bad("top level must be an object")),
    };
    let mut merged = match default_profile_json() {
        Json::Obj(items) => items,
        _ => Vec::new(),
    };
    merged.extend(user);
    build_profile(&Json::Obj(merged))
}

/// The parse switches. A command line switch turns a feature on over the profile.
pub fn parse_options(prof: &Profile, skip_code: bool, bold_headings: bool, meta_table: Option<&str>) -> ParseOptions {
    let names: Vec<String> = prof.sections.iter().map(|s| norm_heading(&s.0)).collect();
    ParseOptions {
        skip_code: skip_code || prof.skip_code,
        bold_names: if bold_headings || prof.bold_headings { Some(names) } else { None },
        meta_table_any: match meta_table {
            Some(m) => m == "any",
            None => prof.meta_table_any,
        },
    }
}

/// Sort key of a location: "-" first, then by the first number, then by text.
pub fn loc_key(loc: &str) -> (u8, u128, String) {
    if loc == "-" {
        return (0, 0, String::new());
    }
    let digits: String = loc
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let n = if digits.is_empty() { 0 } else { digits.parse::<u128>().unwrap_or(u128::MAX) };
    (1, n, loc.to_string())
}

/// Sort by path, then location, then rule ID, then message.
pub fn sort_findings(findings: &mut [Finding]) {
    findings.sort_by_key(|f| (f.path.clone(), loc_key(&f.loc), f.id.clone(), f.message.clone()));
}

fn cycle(text: &str) -> Option<i64> {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match text.parse::<i64>() {
        Ok(n) if (1..=60).contains(&n) => Some(n),
        _ => None,
    }
}

fn meta_get(doc: &Doc, key: &str) -> String {
    doc.meta
        .as_ref()
        .and_then(|m| m.get(key))
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

fn loc_of(doc: &Doc, key: &str) -> String {
    doc.meta_locs.get(key).cloned().unwrap_or_else(|| "-".to_string())
}

type History = Vec<(String, String, String)>;

/// Return (loc, rows) of the revision history table; rows is None when there is no table.
fn history(doc: &Doc, heads: &[usize], first: &BTreeMap<String, usize>) -> (String, Option<History>) {
    let hi = match first.get("revision history") {
        Some(&h) => h,
        None => return ("-".to_string(), None),
    };
    let bi = heads[hi];
    let level = doc.blocks[bi].level;
    for b in &doc.blocks[bi + 1..] {
        if b.kind == Kind::Heading && b.level <= level {
            break;
        }
        if b.kind != Kind::Table || b.rows.len() < 2 {
            continue;
        }
        let hdr: Vec<String> = b.rows[0].iter().map(|c| c.trim().to_lowercase()).collect();
        let mut cols = Vec::new();
        for want in ["revision", "date", "description"] {
            if let Some(i) = hdr.iter().position(|h| h.as_str() == want) {
                cols.push(i);
            }
        }
        if cols.len() < 3 {
            continue;
        }
        let cell = |r: &Vec<String>, c: usize| r.get(c).map(|s| s.trim().to_string()).unwrap_or_default();
        let rows: History = b.rows[1..]
            .iter()
            .map(|r| (cell(r, cols[0]), cell(r, cols[1]), cell(r, cols[2])))
            .collect();
        return (b.loc.clone(), Some(rows));
    }
    (doc.blocks[bi].loc.clone(), None)
}

/// Return the findings for one parsed document. `reg` maps doc_id to a register row.
pub fn lint_doc(doc: &Doc, prof: &Profile, today: Date, window: i64, reg: Option<&BTreeMap<String, Row>>) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let p = doc.path.as_str();
    if let Some(e) = &doc.error {
        out.push(Finding::new(p, "-", "DC090", "ERROR", e.clone()));
        return out;
    }
    if doc.unclosed_fence > 0 {
        let line = doc.unclosed_fence.to_string();
        out.push(Finding::new(p, &line, "DC014", "WARN", format!("unclosed code fence opened at line {}", line)));
    }
    if doc.tracked_changes > 0 {
        let effective = match &doc.meta {
            Some(m) => !m.is_empty() && m.get("status").map(|s| s.trim() == "effective").unwrap_or(false),
            None => false,
        };
        let sev = if effective { "ERROR" } else { "WARN" };
        out.push(Finding::new(p, "-", "DC091", sev, format!("{} tracked changes are still open", doc.tracked_changes)));
    }
    if doc.comments > 0 {
        out.push(Finding::new(p, "-", "DC092", "WARN", format!("{} comments are still in the file", doc.comments)));
    }

    // Metadata checks.
    let revision = meta_get(doc, "revision");
    let eff_text = meta_get(doc, "effective_date");
    let cycle_text = meta_get(doc, "review_cycle_months");
    let status = meta_get(doc, "status");
    let eff = parse_date(&eff_text);
    let cyc = cycle(&cycle_text);
    if doc.meta.is_none() {
        out.push(Finding::new(p, "-", "DC001", "ERROR", "no metadata block found".to_string()));
    } else {
        for f in FIELDS {
            if meta_get(doc, f).is_empty() {
                out.push(Finding::new(p, &loc_of(doc, f), "DC002", "ERROR", format!("metadata field \"{}\" is missing or empty", f)));
            }
        }
        if !revision.is_empty() && !prof.rev_re.is_match(&revision) {
            out.push(Finding::new(p, &loc_of(doc, "revision"), "DC003", "ERROR", format!("revision \"{}\" does not match the revision pattern", revision)));
        }
        if !eff_text.is_empty() && eff.is_none() {
            out.push(Finding::new(p, &loc_of(doc, "effective_date"), "DC004", "ERROR", format!("effective_date \"{}\" is not a valid YYYY-MM-DD date", eff_text)));
        }
        if !cycle_text.is_empty() && cyc.is_none() {
            out.push(Finding::new(p, &loc_of(doc, "review_cycle_months"), "DC004", "ERROR", format!("review_cycle_months \"{}\" is not an integer from 1 to 60", cycle_text)));
        }
        if !status.is_empty() && !STATUSES.contains(&status.as_str()) {
            out.push(Finding::new(p, &loc_of(doc, "status"), "DC004", "ERROR", format!("status \"{}\" is not one of {}", status, STATUSES.join(", "))));
        }
        if let Some(d) = eff {
            if status == "effective" && d > today {
                out.push(Finding::new(p, &loc_of(doc, "effective_date"), "DC005", "WARN", format!("status is effective but effective_date {} is after {}", d, today)));
            }
        }
    }

    // Section checks.
    let heads: Vec<usize> = (0..doc.blocks.len()).filter(|&i| doc.blocks[i].kind == Kind::Heading).collect();
    let names: Vec<String> = heads.iter().map(|&bi| norm_heading(&doc.blocks[bi].text)).collect();
    let mut first: BTreeMap<String, usize> = BTreeMap::new();
    for (i, nm) in names.iter().enumerate() {
        first.entry(nm.clone()).or_insert(i);
    }
    // (normalized name, shown name, optional)
    let prof_names: Vec<(String, String, bool)> =
        prof.sections.iter().map(|s| (norm_heading(&s.0), s.0.clone(), s.1)).collect();
    for s in &prof_names {
        if !s.2 && !first.contains_key(&s.0) {
            out.push(Finding::new(p, "-", "DC010", "ERROR", format!("missing required section \"{}\"", s.1)));
        }
    }
    let mut present: Vec<(usize, usize, String)> = Vec::new();
    for (pi, s) in prof_names.iter().enumerate() {
        if let Some(&di) = first.get(&s.0) {
            present.push((di, pi, s.1.clone()));
        }
    }
    present.sort();
    let mut top: Option<usize> = None;
    for (di, pi, shown) in &present {
        if let Some(t) = top {
            if *pi < t {
                let loc = doc.blocks[heads[*di]].loc.clone();
                out.push(Finding::new(p, &loc, "DC011", "WARN", format!("section \"{}\" appears out of profile order", shown)));
                break;
            }
        }
        top = Some(match top {
            Some(t) => t.max(*pi),
            None => *pi,
        });
    }
    for i in 0..names.len() {
        let before = names[..i].iter().filter(|n| **n == names[i]).count();
        if before == 1 {
            let b = &doc.blocks[heads[i]];
            out.push(Finding::new(p, &b.loc, "DC012", "WARN", format!("section heading \"{}\" appears more than once", b.text)));
        }
    }
    for s in &prof_names {
        if s.2 {
            continue;
        }
        let hi = match first.get(&s.0) {
            Some(&h) => h,
            None => continue,
        };
        let bi = heads[hi];
        let level = doc.blocks[bi].level;
        let mut has_body = false;
        for b in &doc.blocks[bi + 1..] {
            if b.kind == Kind::Heading && b.level <= level {
                break;
            }
            if b.kind == Kind::Para || b.kind == Kind::Table {
                has_body = true;
                break;
            }
        }
        if !has_body {
            out.push(Finding::new(p, &doc.blocks[bi].loc, "DC013", "WARN", format!("section \"{}\" has no body text", s.1)));
        }
    }

    // Revision history checks.
    let (hloc, rows) = history(doc, &heads, &first);
    match rows {
        None => out.push(Finding::new(p, &hloc, "DC020", "ERROR", "no revision history table found".to_string())),
        Some(rows) => {
            if let Some(last) = rows.last() {
                if doc.meta.is_some() && !revision.is_empty() && last.0 != revision {
                    out.push(Finding::new(p, &hloc, "DC021", "ERROR", format!("last revision history row \"{}\" differs from metadata revision \"{}\"", last.0, revision)));
                }
                if doc.meta.is_some() && !eff_text.is_empty() && last.1 != eff_text {
                    out.push(Finding::new(p, &hloc, "DC022", "WARN", format!("last revision history date \"{}\" differs from effective_date \"{}\"", last.1, eff_text)));
                }
            }
            let dates: Vec<Date> = rows.iter().filter_map(|r| parse_date(&r.1)).collect();
            if dates.windows(2).any(|w| w[1] < w[0]) {
                out.push(Finding::new(p, &hloc, "DC023", "WARN", "revision history dates are not in ascending order".to_string()));
            }
        }
    }

    // Review checks.
    if let (true, Some(e), Some(c)) = (status == "effective", eff, cyc) {
        let due = add_months(e, c);
        let left = days_left(due, today);
        match review_state(left, window) {
            Some("overdue") => out.push(Finding::new(p, &loc_of(doc, "effective_date"), "DC030", "ERROR", format!("review overdue: due {}, {} days ago", due, -left))),
            Some(_) => out.push(Finding::new(p, &loc_of(doc, "effective_date"), "DC031", "WARN", format!("review due soon: due {} in {} days", due, left))),
            None => {}
        }
    }

    // Reference checks.
    if let Some(reg) = reg {
        let own = meta_get(doc, "doc_id");
        let has_rev_group = prof.ref_re.captures_len() >= 3;
        let mut done: BTreeSet<(String, String, Option<String>)> = BTreeSet::new();
        for b in &doc.blocks {
            if b.kind == Kind::Heading {
                continue;
            }
            let texts: Vec<String> = if b.kind == Kind::Table {
                b.rows.iter().flat_map(|r| r.iter().cloned()).collect()
            } else {
                vec![b.text.clone()]
            };
            for text in &texts {
                for caps in prof.ref_re.captures_iter(text) {
                    let r = caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
                    let rev = if has_rev_group { caps.get(2).map(|m| m.as_str().to_string()) } else { None };
                    let key = (b.loc.clone(), r.clone(), rev.clone());
                    if r == own || done.contains(&key) {
                        continue;
                    }
                    done.insert(key);
                    let row = match reg.get(&r) {
                        Some(row) => row,
                        None => {
                            out.push(Finding::new(p, &b.loc, "DC040", "ERROR", format!("referenced document {} is not in the register", r)));
                            continue;
                        }
                    };
                    if row.status == "obsolete" {
                        out.push(Finding::new(p, &b.loc, "DC041", "ERROR", format!("referenced document {} is obsolete", r)));
                    }
                    if let Some(v) = &rev {
                        if !v.is_empty() && *v != row.revision {
                            out.push(Finding::new(p, &b.loc, "DC042", "WARN", format!("reference {} names revision {}; the register has {}", r, v, row.revision)));
                        }
                    }
                    if row.status == "draft" && status == "effective" {
                        out.push(Finding::new(p, &b.loc, "DC043", "WARN", format!("referenced document {} is a draft", r)));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loc_key_orders_dash_then_numbers() {
        let mut locs = vec!["t2", "-", "10", "p7", "9", "t1"];
        locs.sort_by_key(|l| loc_key(l));
        assert_eq!(locs, vec!["-", "t1", "t2", "p7", "9", "10"]);
    }

    #[test]
    fn default_profile_matches_original() {
        let prof = build_profile(&default_profile_json()).unwrap();
        assert_eq!(prof.sections.len(), 7);
        assert_eq!(prof.sections[2], ("Definitions".to_string(), true));
        assert!(prof.rev_re.is_match("AB"));
        assert!(prof.rev_re.is_match("12"));
        assert!(!prof.rev_re.is_match("c1"));
        let caps = prof.ref_re.captures("See SOP-1001 Rev B here").unwrap();
        assert_eq!(caps.get(1).map(|m| m.as_str()), Some("SOP-1001"));
        assert_eq!(caps.get(2).map(|m| m.as_str()), Some("B"));
    }

    #[test]
    fn bad_profile_values_are_rejected() {
        let bad_secs = Json::Obj(vec![("required_sections".to_string(), Json::text("Purpose"))]);
        assert!(build_profile(&bad_secs).is_err());
        let mut items = match default_profile_json() {
            Json::Obj(i) => i,
            _ => Vec::new(),
        };
        items.push(("metadata_table".to_string(), Json::text("last")));
        assert!(build_profile(&Json::Obj(items)).is_err());
    }
}
