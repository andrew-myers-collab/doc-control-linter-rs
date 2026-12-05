//! Rule tests: each rule ID fires on a planted defect and stays quiet on a clean document.

use std::path::{Path, PathBuf};

use doc_control_linter_rs::cli::run;

/// A temporary folder that is removed at the end of the test.
struct Tmp {
    dir: PathBuf,
}

impl Tmp {
    fn new(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("dclint-rs-rules-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tmp { dir }
    }

    fn write(&self, name: &str, text: &str) -> String {
        let p = self.dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const BASE: &str = "---
doc_id: TST-1001
title: Demo Test Doc
revision: B
effective_date: 2025-06-01
owner: QA Manager
review_cycle_months: 24
status: effective
---
# 1 Purpose
Demo purpose.
# 2 Scope
Demo scope.
# 3 Procedure
Demo steps.
# 4 Records
Demo records.
# 5 References
REFS
# 6 Revision History
| Revision | Date | Description |
|---|---|---|
| A | 2024-06-01 | Initial |
| B | 2025-06-01 | Update |
";

/// The clean base document with text replacements.
fn doc(changes: &[(&str, &str)]) -> String {
    let mut s = BASE.replace("REFS", "None.");
    for &(from, to) in changes {
        assert!(s.contains(from), "test setup: {:?} not in the base document", from);
        s = s.replace(from, to);
    }
    s
}

fn dclint(args: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut out = String::new();
    let mut err = String::new();
    let code = run(&argv, Path::new(""), &mut out, &mut err);
    (code, out, err)
}

/// Lint one Markdown text and return (exit code, text output).
fn lint_text(name: &str, text: &str, extra: &[&str]) -> (i32, String) {
    let t = Tmp::new(name);
    let p = t.write("a.md", text);
    let mut args = vec!["lint", p.as_str(), "--today", "2026-03-01"];
    args.extend_from_slice(extra);
    let (code, out, _) = dclint(&args);
    (code, out)
}

fn has(out: &str, id: &str) -> bool {
    out.contains(&format!(" {} ", id))
}

#[test]
fn clean_document_has_no_findings() {
    let (code, out) = lint_text("clean", &doc(&[]), &[]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Linted 1 files: 0 ERROR, 0 WARN"), "{}", out);
}

#[test]
fn dc001_no_metadata_block() {
    let text = doc(&[]);
    let body = text.splitn(3, "---\n").nth(2).unwrap().to_string();
    let (code, out) = lint_text("dc001", &body, &[]);
    assert_eq!(code, 1);
    assert!(has(&out, "DC001"));
    assert!(!has(&lint_text("dc001b", &doc(&[]), &[]).1, "DC001"));
}

#[test]
fn dc002_missing_field() {
    let (_, out) = lint_text("dc002", &doc(&[("owner: QA Manager", "owner:")]), &[]);
    assert!(out.contains("DC002 ERROR metadata field \"owner\" is missing or empty"), "{}", out);
}

#[test]
fn dc003_revision_pattern() {
    let (_, out) = lint_text("dc003", &doc(&[("revision: B", "revision: c1")]), &[]);
    assert!(out.contains(":4: DC003 ERROR revision \"c1\" does not match the revision pattern"), "{}", out);
}

#[test]
fn dc004_bad_values() {
    let text = doc(&[
        ("effective_date: 2025-06-01", "effective_date: 2025-02-30"),
        ("review_cycle_months: 24", "review_cycle_months: 61"),
        ("status: effective", "status: active"),
    ]);
    let (_, out) = lint_text("dc004", &text, &[]);
    assert_eq!(out.matches(" DC004 ").count(), 3, "{}", out);
    assert!(out.contains("status \"active\" is not one of draft, effective, obsolete"));
}

#[test]
fn dc005_effective_date_in_future() {
    let text = doc(&[("effective_date: 2025-06-01", "effective_date: 2026-06-01"), ("| B | 2025-06-01 |", "| B | 2026-06-01 |")]);
    let (code, out) = lint_text("dc005", &text, &[]);
    assert_eq!(code, 0);
    assert!(out.contains("DC005 WARN status is effective but effective_date 2026-06-01 is after 2026-03-01"), "{}", out);
}

#[test]
fn dc010_missing_section_but_optional_is_fine() {
    let (_, out) = lint_text("dc010", &doc(&[("# 4 Records\nDemo records.\n", "")]), &[]);
    assert!(out.contains("DC010 ERROR missing required section \"Records\""), "{}", out);
    assert!(!out.contains("Definitions"));
}

#[test]
fn dc011_out_of_order() {
    let text = doc(&[("# 2 Scope\nDemo scope.\n# 3 Procedure\nDemo steps.\n", "# 3 Procedure\nDemo steps.\n# 2 Scope\nDemo scope.\n")]);
    let (_, out) = lint_text("dc011", &text, &[]);
    assert!(out.contains(":14: DC011 WARN section \"Scope\" appears out of profile order"), "{}", out);
}

#[test]
fn dc012_duplicate_heading() {
    let (_, out) = lint_text("dc012", &doc(&[("Demo purpose.\n", "Demo purpose.\n## Purpose\nAgain.\n")]), &[]);
    assert!(out.contains("DC012 WARN section heading \"Purpose\" appears more than once"), "{}", out);
}

#[test]
fn dc013_empty_section() {
    let (_, out) = lint_text("dc013", &doc(&[("Demo scope.\n", "")]), &[]);
    assert!(out.contains(":12: DC013 WARN section \"Scope\" has no body text"), "{}", out);
}

#[test]
fn dc014_only_with_skip_code() {
    let text = format!("{}```\nopen fence\n", doc(&[]));
    let (_, plain) = lint_text("dc014a", &text, &[]);
    assert!(!has(&plain, "DC014"));
    let (_, skip) = lint_text("dc014b", &text, &["--skip-code"]);
    assert!(skip.contains(":25: DC014 WARN unclosed code fence opened at line 25"), "{}", skip);
}

#[test]
fn dc020_no_history_table() {
    let table = "| Revision | Date | Description |\n|---|---|---|\n| A | 2024-06-01 | Initial |\n| B | 2025-06-01 | Update |\n";
    let (_, out) = lint_text("dc020", &doc(&[(table, "None.\n")]), &[]);
    assert!(out.contains(":20: DC020 ERROR no revision history table found"), "{}", out);
}

#[test]
fn dc021_dc022_dc023_history_rows() {
    let (_, out) = lint_text("dc021", &doc(&[("| B | 2025-06-01 | Update |", "| C | 2025-06-01 | Update |")]), &[]);
    assert!(out.contains("DC021 ERROR last revision history row \"C\" differs from metadata revision \"B\""), "{}", out);
    let (_, out) = lint_text("dc022", &doc(&[("| B | 2025-06-01 |", "| B | 2025-05-01 |")]), &[]);
    assert!(out.contains("DC022 WARN last revision history date \"2025-05-01\" differs from effective_date \"2025-06-01\""), "{}", out);
    let (_, out) = lint_text("dc023", &doc(&[("| A | 2024-06-01 |", "| A | 2025-07-01 |")]), &[]);
    assert!(out.contains("DC023 WARN revision history dates are not in ascending order"), "{}", out);
}

#[test]
fn dc030_dc031_review_dates() {
    let (code, out) = lint_text("dc030", &doc(&[("2025-06-01", "2024-01-15")]), &[]);
    assert_eq!(code, 1);
    assert!(out.contains(":5: DC030 ERROR review overdue: due 2026-01-15, 45 days ago"), "{}", out);
    let soon = doc(&[("2025-06-01", "2024-03-20")]);
    let (_, out) = lint_text("dc031", &soon, &[]);
    assert!(out.contains("DC031 WARN review due soon: due 2026-03-20 in 19 days"), "{}", out);
    let (_, out) = lint_text("dc031b", &soon, &["--window", "10"]);
    assert!(!has(&out, "DC031"));
    let draft = doc(&[("2025-06-01", "2024-01-15"), ("status: effective", "status: draft")]);
    assert!(!has(&lint_text("dc030b", &draft, &[]).1, "DC030"));
}

const REGISTER: &str = "doc_id,title,revision,status,effective_date,review_cycle_months,owner,path
TST-1001,Demo Test Doc,B,effective,2025-06-01,24,QA Manager,a.md
REF-2001,Demo Old Form,A,obsolete,2024-01-01,24,QA Manager,a.md
REF-2002,Demo Current Form,C,effective,2025-01-01,24,QA Manager,a.md
REF-2003,Demo Draft Form,A,draft,2025-01-01,24,QA Manager,a.md
";

#[test]
fn dc040_to_dc043_references() {
    let t = Tmp::new("refs");
    let refs = "See REF-2001 and REF-2002 Rev B and REF-2003 and REF-9999, also TST-1001.";
    let p = t.write("a.md", &BASE.replace("REFS", refs));
    let reg = t.write("register.csv", REGISTER);
    let (code, out, _) = dclint(&["lint", &p, "--register", &reg, "--today", "2026-03-01"]);
    assert_eq!(code, 1);
    assert!(out.contains(":19: DC040 ERROR referenced document REF-9999 is not in the register"), "{}", out);
    assert!(out.contains(":19: DC041 ERROR referenced document REF-2001 is obsolete"));
    assert!(out.contains(":19: DC042 WARN reference REF-2002 names revision B; the register has C"));
    assert!(out.contains(":19: DC043 WARN referenced document REF-2003 is a draft"));
    assert!(!out.contains("TST-1001"), "a document must not check a reference to itself");
    assert!(!has(&out, "DC052") && !has(&out, "DC053") && !has(&out, "DC050") && !has(&out, "DC051"));
}

#[test]
fn dc050_to_dc053_register_checks() {
    let t = Tmp::new("register");
    let p = t.write("a.md", &doc(&[]));
    t.write("b.md", &doc(&[("TST-1001", "TST-2002")]));
    let reg = format!(
        "{}TST-1001,Duplicate,B,effective,2025-06-01,24,QA Manager,a.md\nTST-3003,Gone,A,draft,2025-01-01,24,QA Manager,gone.md\n",
        REGISTER.replace("TST-1001,Demo Test Doc,B,", "TST-1001,Demo Test Doc,A,")
    );
    let reg = t.write("register.csv", &reg);
    let folder = t.dir.to_string_lossy().into_owned();
    let (_, out, _) = dclint(&["lint", &folder, "--register", &reg, "--today", "2026-03-01"]);
    assert!(out.contains("DC050 ERROR duplicate doc_id in the register: \"TST-1001\""), "{}", out);
    assert_eq!(out.matches(" DC050 ").count(), 1);
    assert!(out.contains("DC051 ERROR register path does not exist for TST-3003: \"gone.md\""));
    assert!(out.contains("b.md:-: DC052 WARN file is not in the register"));
    assert!(out.contains("a.md:4: DC053 ERROR register revision \"A\" differs from file revision \"B\""), "{}", out);
    assert!(!p.is_empty());
}

#[test]
fn dc090_bad_docx_is_a_finding_not_a_crash() {
    let t = Tmp::new("dc090");
    let p = t.write("x.docx", "plain text, not a zip file\n");
    let (code, out, _) = dclint(&["lint", &p, "--today", "2026-03-01"]);
    assert_eq!(code, 1);
    assert!(out.contains(":-: DC090 ERROR cannot read .docx: BadZipFile: File is not a zip file"), "{}", out);
}

fn sample(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples").join(rel).to_string_lossy().into_owned()
}

#[test]
fn dc091_dc092_tracked_changes_and_comments() {
    let p = sample("extended/TRK-1001.docx");
    let (_, out, _) = dclint(&["lint", &p, "--today", "2026-03-01"]);
    assert!(out.contains("DC091 ERROR 2 tracked changes are still open"), "{}", out);
    assert!(out.contains("DC092 WARN 1 comments are still in the file"));
    let (_, clean, _) = dclint(&["lint", &sample("docs/WI-2002.docx"), "--today", "2026-03-01"]);
    assert!(clean.starts_with("Linted 1 files: 0 ERROR, 0 WARN"), "{}", clean);
}

#[test]
fn bold_headings_and_meta_table_switches() {
    let bld = sample("extended/BLD-1001.docx");
    let (_, plain, _) = dclint(&["lint", &bld, "--today", "2026-03-01"]);
    assert!(has(&plain, "DC010"));
    let (code, bold, _) = dclint(&["lint", &bld, "--today", "2026-03-01", "--bold-headings"]);
    assert_eq!(code, 0, "{}", bold);
    let tbl = sample("extended/TBL-1001.docx");
    assert!(has(&dclint(&["lint", &tbl, "--today", "2026-03-01"]).1, "DC001"));
    let (code, any, _) = dclint(&["lint", &tbl, "--today", "2026-03-01", "--meta-table", "any"]);
    assert_eq!(code, 0, "{}", any);
}
