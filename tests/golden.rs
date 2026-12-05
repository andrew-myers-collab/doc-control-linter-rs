//! Golden tests: the port output must equal the output of the original Python tool.
//! Each case folder holds args.txt (one argument per line), expected.txt, and exit_code.txt.
//! All cases run with samples/ as the base folder.

use std::path::PathBuf;

use doc_control_linter_rs::cli::run;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Read a text file and normalize CRLF to LF (git on Windows can change line ends).
fn read_text(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {}", p.display(), e)).replace("\r\n", "\n")
}

fn golden(name: &str) {
    let dir = root().join("golden").join(name);
    let args: Vec<String> = read_text(dir.join("args.txt"))
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();
    let expected = read_text(dir.join("expected.txt"));
    let code: i32 = read_text(dir.join("exit_code.txt")).trim().parse().unwrap();
    let mut out = String::new();
    let mut err = String::new();
    let got = run(&args, &root().join("samples"), &mut out, &mut err);
    assert_eq!(out, expected, "stdout differs for case {} (stderr: {})", name, err);
    assert_eq!(got, code, "exit code differs for case {}", name);
}

#[test]
fn golden_clean_json() {
    golden("clean_json");
}

#[test]
fn golden_sample_json() {
    golden("sample_json");
}

#[test]
fn golden_sample_text() {
    golden("sample_text");
}

#[test]
fn golden_sample_md() {
    golden("sample_md");
}

#[test]
fn golden_review_due_text() {
    golden("review_due_text");
}

#[test]
fn golden_review_due_json_window0() {
    golden("review_due_json_window0");
}

#[test]
fn golden_review_due_md_window600() {
    golden("review_due_md_window600");
}

#[test]
fn golden_review_due_none() {
    golden("review_due_none");
}

#[test]
fn golden_extended_default() {
    golden("extended_default");
}

#[test]
fn golden_extended_switches() {
    golden("extended_switches");
}

#[test]
fn golden_edge_default() {
    golden("edge_default");
}

#[test]
fn golden_edge_skip_code() {
    golden("edge_skip_code");
}

#[test]
fn golden_edge_profile() {
    golden("edge_profile");
}

#[test]
fn golden_edge_review_due() {
    golden("edge_review_due");
}

#[test]
fn every_golden_case_has_a_test() {
    let mut names: Vec<String> = std::fs::read_dir(root().join("golden"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 14, "golden cases: {:?}", names);
}
