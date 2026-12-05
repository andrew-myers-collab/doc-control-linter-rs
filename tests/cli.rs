//! Input tests (exit code 2 cases), the register command, and the demo.

use std::path::{Path, PathBuf};

use doc_control_linter_rs::cli::run;

struct Tmp {
    dir: PathBuf,
}

impl Tmp {
    fn new(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("dclint-rs-cli-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tmp { dir }
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_string_lossy().into_owned()
    }

    fn write(&self, name: &str, text: &str) -> String {
        let p = self.dir.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn dclint_in(base: &Path, args: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut out = String::new();
    let mut err = String::new();
    let code = run(&argv, base, &mut out, &mut err);
    (code, out, err)
}

fn dclint(args: &[&str]) -> (i32, String, String) {
    dclint_in(Path::new(""), args)
}

fn in_samples(args: &[&str]) -> (i32, String, String) {
    dclint_in(&root().join("samples"), args)
}

#[test]
fn missing_path_exits_2() {
    let t = Tmp::new("missing");
    let (code, out, err) = dclint(&["lint", &t.path("nope"), "--today", "2026-03-01"]);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("path not found"), "{}", err);
}

#[test]
fn empty_markdown_file_gives_findings_not_a_crash() {
    let t = Tmp::new("emptymd");
    let p = t.write("empty.md", "");
    let (code, out, _) = dclint(&["lint", &p, "--today", "2026-03-01"]);
    assert_eq!(code, 1);
    assert!(out.contains(" DC001 ") && out.contains(" DC010 ") && out.contains(" DC020 "), "{}", out);
}

#[test]
fn empty_or_bad_register_exits_2() {
    let t = Tmp::new("badreg");
    let empty = t.write("empty.csv", "");
    assert_eq!(in_samples(&["lint", "docs", "--register", &empty, "--today", "2026-03-01"]).0, 2);
    let short = t.write("short.csv", "doc_id,title\nX,Y\n");
    let (code, _, err) = in_samples(&["review-due", "--register", &short, "--today", "2026-03-01"]);
    assert_eq!(code, 2);
    assert!(err.contains("header must contain doc_id,title,revision,status,effective_date,review_cycle_months,owner,path"), "{}", err);
    assert_eq!(dclint(&["review-due", "--register", &t.path("none.csv")]).0, 2);
}

#[test]
fn bad_register_row_in_review_due_exits_2() {
    let t = Tmp::new("badrow");
    let reg = t.write(
        "r.csv",
        "doc_id,title,revision,status,effective_date,review_cycle_months,owner,path\nX-1,T,A,effective,2025-01-01,abc,O,x.md\n",
    );
    let (code, _, err) = dclint(&["review-due", "--register", &reg, "--today", "2026-03-01"]);
    assert_eq!(code, 2);
    assert!(err.contains("bad register row for X-1: effective_date or review_cycle_months"), "{}", err);
}

#[test]
fn bad_option_values_exit_2() {
    assert_eq!(in_samples(&["--today", "bad", "lint", "docs"]).0, 2);
    assert_eq!(in_samples(&["lint", "docs", "--today", "2026-02-30"]).0, 2);
    assert_eq!(in_samples(&["lint", "docs", "--window", "x"]).0, 2);
    assert_eq!(in_samples(&["lint", "docs", "--format", "xml"]).0, 2);
    assert_eq!(in_samples(&["lint", "docs", "--meta-table", "last"]).0, 2);
}

#[test]
fn wrong_option_or_command_exits_2() {
    assert_eq!(in_samples(&["lint", "docs", "--bogus"]).0, 2);
    assert_eq!(in_samples(&["check", "docs"]).0, 2);
    assert_eq!(in_samples(&[]).0, 2);
    assert_eq!(in_samples(&["review-due"]).0, 2);
    let (code, out, _) = in_samples(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("usage: dclint"));
}

#[test]
fn unsupported_file_type_exits_2() {
    let (code, _, err) = in_samples(&["lint", "edge/notes.txt", "--today", "2026-03-01"]);
    assert_eq!(code, 2);
    assert!(err.contains("unsupported file type: edge/notes.txt"), "{}", err);
}

#[test]
fn bad_profile_exits_2() {
    let t = Tmp::new("badprofile");
    let not_json = t.write("p1.json", "{not json");
    assert_eq!(in_samples(&["lint", "docs", "--profile", &not_json]).0, 2);
    let bad_list = t.write("p2.json", "{\"required_sections\": \"Purpose\"}");
    let (code, _, err) = in_samples(&["lint", "docs", "--profile", &bad_list]);
    assert_eq!(code, 2);
    assert!(err.contains("bad profile"), "{}", err);
    let bad_regex = t.write("p3.json", "{\"revision_pattern\": \"([A-Z\"}");
    assert_eq!(in_samples(&["lint", "docs", "--profile", &bad_regex]).0, 2);
    let top_list = t.write("p4.json", "[]");
    assert_eq!(in_samples(&["lint", "docs", "--profile", &top_list]).0, 2);
}

#[test]
fn register_command_rebuilds_the_sample_register() {
    let t = Tmp::new("register");
    for entry in std::fs::read_dir(root().join("samples").join("docs")).unwrap().flatten() {
        let target = t.dir.join("docs").join(entry.file_name());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(entry.path(), target).unwrap();
    }
    let out_csv = t.path("register.csv");
    let (code, out, err) = dclint(&["register", &t.path("docs"), "--out", &out_csv]);
    assert_eq!(code, 0, "{}", err);
    assert!(out.starts_with("Wrote 9 rows to "), "{}", out);
    assert!(err.contains("skipped (no metadata block): ") && err.contains("SOP-1005.md"), "{}", err);
    // The sample register is the same, plus one row (SOP-1099) for a file that does not exist.
    let want: String = std::fs::read_to_string(root().join("samples").join("register.csv"))
        .unwrap()
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| !l.starts_with("SOP-1099,"))
        .map(|l| format!("{}\n", l))
        .collect();
    let got = std::fs::read_to_string(&out_csv).unwrap();
    assert_eq!(got, want);
}

#[test]
fn register_command_refuses_to_write_inside_the_folder() {
    let t = Tmp::new("refuse");
    t.write("src/a.md", "---\ndoc_id: A-1\n---\n");
    let (code, _, err) = dclint(&["register", &t.path("src"), "--out", &t.path("src/r.csv")]);
    assert_eq!(code, 2);
    assert!(err.contains("refusing to write the register inside the linted folder"), "{}", err);
    assert!(!t.dir.join("src").join("r.csv").exists());
    assert_eq!(dclint(&["register", &t.path("nofolder"), "--out", &t.path("r.csv")]).0, 2);
}

#[test]
fn demo_exits_0_and_prints_the_summary() {
    let (code, out, _) = dclint(&["demo"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Linted 10 files: 8 ERROR, 5 WARN\n"), "{}", out);
    assert!(out.contains("\n\nReview due (window 30 days)\n  OVERDUE   SOP-1004  rev A  due 2025-01-15  -410 days  QA Manager\n"));
    let (code, ext, _) = dclint(&["demo", "--extended"]);
    assert_eq!(code, 0);
    assert!(ext.contains("Extended files with --skip-code --bold-headings --meta-table any:\nLinted 4 files: 2 ERROR, 1 WARN\n"), "{}", ext);
}

#[test]
fn json_and_text_agree_on_counts() {
    let (_, json, _) = in_samples(&["lint", "docs", "--register", "register.csv", "--today", "2026-03-01", "--format", "json"]);
    let (_, text, _) = in_samples(&["lint", "docs", "--register", "register.csv", "--today", "2026-03-01"]);
    let lines = text.lines().count() - 1;
    assert_eq!(json.matches("\"severity\":").count(), lines);
}
