//! Document register: read, write, check (DC050 to DC053), and the review-due list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::csvfile;
use crate::dates::{add_months, days_left, parse_date, review_state, Date};
use crate::parse::Doc;
use crate::rules::Finding;

pub const COLUMNS: [&str; 8] = [
    "doc_id",
    "title",
    "revision",
    "status",
    "effective_date",
    "review_cycle_months",
    "owner",
    "path",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub doc_id: String,
    pub title: String,
    pub revision: String,
    pub status: String,
    pub effective_date: String,
    pub review_cycle_months: String,
    pub owner: String,
    pub path: String,
}

impl Row {
    pub fn get(&self, col: &str) -> &str {
        match col {
            "doc_id" => self.doc_id.as_str(),
            "title" => self.title.as_str(),
            "revision" => self.revision.as_str(),
            "status" => self.status.as_str(),
            "effective_date" => self.effective_date.as_str(),
            "review_cycle_months" => self.review_cycle_months.as_str(),
            "owner" => self.owner.as_str(),
            "path" => self.path.as_str(),
            _ => "",
        }
    }

    pub fn set(&mut self, col: &str, value: String) {
        match col {
            "doc_id" => self.doc_id = value,
            "title" => self.title = value,
            "revision" => self.revision = value,
            "status" => self.status = value,
            "effective_date" => self.effective_date = value,
            "review_cycle_months" => self.review_cycle_months = value,
            "owner" => self.owner = value,
            "path" => self.path = value,
            _ => {}
        }
    }
}

/// One line of the review-due report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// "overdue" or "soon"
    pub state: String,
    pub doc_id: String,
    pub revision: String,
    pub due: String,
    pub days_left: i64,
    pub owner: String,
}

/// Read register.csv. The header must hold all eight columns. Blank rows are skipped.
pub fn read_register(fs: &Path, shown: &str) -> Result<Vec<Row>, String> {
    let bytes = std::fs::read(fs).map_err(|e| format!("cannot read register {}: {}", shown, e))?;
    let body: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { &bytes[..] };
    let text = String::from_utf8(body.to_vec()).map_err(|e| format!("cannot read register {}: {}", shown, e))?;
    let mut records = csvfile::parse(&text).into_iter();
    let header = records.next().unwrap_or_default();
    let missing = COLUMNS.iter().any(|c| !header.iter().any(|h| h.as_str() == *c));
    if header.is_empty() || missing {
        return Err(format!("bad register {}: header must contain {}", shown, COLUMNS.join(",")));
    }
    // A repeated header name: the last column wins, as in a Python dict.
    let idx: Vec<usize> = COLUMNS
        .iter()
        .map(|c| header.iter().rposition(|h| h.as_str() == *c).unwrap_or(0))
        .collect();
    let mut rows = Vec::new();
    for rec in records {
        if !rec.iter().any(|v| !v.trim().is_empty()) {
            continue;
        }
        let mut row = Row::default();
        for (ci, col) in COLUMNS.iter().enumerate() {
            let value = rec.get(idx[ci]).map(|s| s.trim().to_string()).unwrap_or_default();
            row.set(col, value);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Write the register with a LF line end and minimal quoting.
pub fn write_register(rows: &[Row], fs: &Path) -> std::io::Result<()> {
    let header: Vec<String> = COLUMNS.iter().map(|c| c.to_string()).collect();
    let mut text = csvfile::write_row(&header);
    for r in rows {
        let fields: Vec<String> = COLUMNS.iter().map(|c| r.get(c).to_string()).collect();
        text.push_str(&csvfile::write_row(&fields));
    }
    std::fs::write(fs, text)
}

/// Map doc_id to the first register row with that id.
pub fn index_rows(rows: &[Row]) -> BTreeMap<String, Row> {
    let mut idx = BTreeMap::new();
    for r in rows {
        idx.entry(r.doc_id.clone()).or_insert_with(|| r.clone());
    }
    idx
}

fn folder_of(reg_fs: &Path) -> &Path {
    reg_fs.parent().unwrap_or_else(|| Path::new(""))
}

/// DC050 duplicate ids and DC051 missing paths. A path is relative to the register folder.
pub fn check_register(rows: &[Row], reg_fs: &Path, shown: &str) -> Vec<Finding> {
    let base = folder_of(reg_fs);
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for r in rows {
        if seen.contains(&r.doc_id) && !reported.contains(&r.doc_id) {
            out.push(Finding::new(shown, "-", "DC050", "ERROR", format!("duplicate doc_id in the register: \"{}\"", r.doc_id)));
            reported.insert(r.doc_id.clone());
        }
        seen.insert(r.doc_id.clone());
        if r.path.is_empty() || !base.join(&r.path).exists() {
            out.push(Finding::new(shown, "-", "DC051", "ERROR", format!("register path does not exist for {}: \"{}\"", r.doc_id, r.path)));
        }
    }
    out
}

/// DC052 file not in the register and DC053 field differences.
pub fn check_file(doc: &Doc, by_id: &BTreeMap<String, Row>, rows: &[Row], reg_fs: &Path) -> Vec<Finding> {
    let meta_get = |k: &str| -> String {
        doc.meta
            .as_ref()
            .and_then(|m| m.get(k))
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    let doc_id = meta_get("doc_id");
    let mut row: Option<Row> = by_id.get(&doc_id).cloned();
    if row.is_none() && doc_id.is_empty() {
        // No doc_id: match the register row by its path.
        if let Ok(here) = std::fs::canonicalize(&doc.fs) {
            let base = folder_of(reg_fs);
            row = rows
                .iter()
                .find(|r| {
                    !r.path.is_empty()
                        && std::fs::canonicalize(base.join(&r.path)).map(|p| p == here).unwrap_or(false)
                })
                .cloned();
        }
    }
    let row = match row {
        Some(r) => r,
        None => {
            return vec![Finding::new(&doc.path, "-", "DC052", "WARN", "file is not in the register".to_string())];
        }
    };
    let mut out = Vec::new();
    for f in ["revision", "status", "effective_date"] {
        let mine = meta_get(f);
        if !mine.is_empty() && mine != row.get(f) {
            let loc = doc.meta_locs.get(f).cloned().unwrap_or_else(|| "-".to_string());
            out.push(Finding::new(&doc.path, &loc, "DC053", "ERROR", format!("register {} \"{}\" differs from file {} \"{}\"", f, row.get(f), f, mine)));
        }
    }
    out
}

/// Return (overdue, due soon) for effective register rows, sorted by days left, then doc_id.
pub fn review_items(rows: &[Row], today: Date, window: i64) -> Result<(Vec<Item>, Vec<Item>), String> {
    let mut items: Vec<Item> = Vec::new();
    for r in rows {
        if r.status != "effective" {
            continue;
        }
        let bad = format!("bad register row for {}: effective_date or review_cycle_months", r.doc_id);
        let eff = match parse_date(&r.effective_date) {
            Some(d) => d,
            None => return Err(bad),
        };
        let cyc_text = r.review_cycle_months.as_str();
        if cyc_text.is_empty() || !cyc_text.chars().all(|c| c.is_ascii_digit()) {
            return Err(bad);
        }
        let cyc = match cyc_text.parse::<i64>() {
            Ok(n) if (1..=60).contains(&n) => n,
            _ => return Err(bad),
        };
        let due = add_months(eff, cyc);
        let left = days_left(due, today);
        if let Some(state) = review_state(left, window) {
            items.push(Item {
                state: state.to_string(),
                doc_id: r.doc_id.clone(),
                revision: r.revision.clone(),
                due: due.to_string(),
                days_left: left,
                owner: r.owner.clone(),
            });
        }
    }
    items.sort_by(|a, b| (a.days_left, &a.doc_id).cmp(&(b.days_left, &b.doc_id)));
    let overdue: Vec<Item> = items.iter().filter(|i| i.state == "overdue").cloned().collect();
    let soon: Vec<Item> = items.iter().filter(|i| i.state == "soon").cloned().collect();
    Ok((overdue, soon))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, status: &str, eff: &str, cyc: &str) -> Row {
        Row {
            doc_id: id.to_string(),
            status: status.to_string(),
            effective_date: eff.to_string(),
            review_cycle_months: cyc.to_string(),
            ..Row::default()
        }
    }

    #[test]
    fn review_items_sort_and_split() {
        let today = parse_date("2026-03-01").unwrap();
        let rows = vec![
            row("B-2", "effective", "2025-03-20", "12"),
            row("A-1", "effective", "2026-01-31", "1"),
            row("C-3", "draft", "2020-01-01", "1"),
            row("D-4", "effective", "2026-01-31", "1"),
        ];
        let (overdue, soon) = review_items(&rows, today, 30).unwrap();
        let ids: Vec<&str> = overdue.iter().map(|i| i.doc_id.as_str()).collect();
        assert_eq!(ids, vec!["A-1", "D-4"]);
        assert_eq!(overdue[0].due, "2026-02-28");
        assert_eq!(soon.len(), 1);
        assert_eq!(soon[0].days_left, 19);
    }

    #[test]
    fn review_items_reject_bad_rows() {
        let today = parse_date("2026-03-01").unwrap();
        assert!(review_items(&[row("X", "effective", "2026-02-30", "12")], today, 30).is_err());
        assert!(review_items(&[row("X", "effective", "2026-01-01", "0")], today, 30).is_err());
        assert!(review_items(&[row("X", "obsolete", "bad", "bad")], today, 30).is_ok());
    }
}
