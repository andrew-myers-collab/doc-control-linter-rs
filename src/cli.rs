//! Command line interface: lint, register, review-due, demo.
//!
//! `run` writes to two strings and returns the exit code, so tests can call it directly.
//! Exit codes: 0 = no ERROR findings, 1 = ERROR findings (review-due: OVERDUE items),
//! 2 = usage error, unreadable file, or bad register or profile.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::dates::{parse_date, Date};
use crate::json::Json;
use crate::parse::{parse_file, ParseOptions};
use crate::register::{
    check_file, check_register, index_rows, read_register, review_items, write_register, Item, Row, COLUMNS,
};
use crate::rules::{lint_doc, load_profile, parse_options, sort_findings, Finding};

const COMMANDS: [&str; 4] = ["lint", "register", "review-due", "demo"];

const USAGE: &str = "usage: dclint [-h] [--today TODAY] [--format {text,json,md}] {lint,register,review-due,demo} ...";

const HELP: &str = "usage: dclint [-h] [--today TODAY] [--format {text,json,md}] {lint,register,review-due,demo} ...

Lint controlled documents and report review dates.

commands:
  lint PATH [PATH ...] [--register CSV] [--profile JSON] [--window DAYS]
       [--skip-code] [--bold-headings] [--meta-table {first,any}]
                        lint files and folders
  register DIR --out FILE.csv
                        build the register from document metadata
  review-due --register CSV [--window DAYS]
                        list overdue and due-soon documents
  demo [--extended]     run lint and review-due on the sample data

options:
  -h, --help            show this help message and exit
  --today TODAY         YYYY-MM-DD (default: system date, UTC)
  --format {text,json,md}
";

#[derive(Clone, Debug)]
struct Args {
    command: String,
    today: Option<Date>,
    format: String,
    paths: Vec<String>,
    register: Option<String>,
    profile: Option<String>,
    window: i64,
    skip_code: bool,
    bold_headings: bool,
    meta_table: Option<String>,
    out: Option<String>,
    extended: bool,
    help: bool,
}

/// The long options of a command: (name, takes a value).
fn options_for(command: &str) -> Vec<(&'static str, bool)> {
    let mut v = vec![("--today", true), ("--format", true), ("--help", false)];
    match command {
        "lint" => v.extend([
            ("--register", true),
            ("--profile", true),
            ("--window", true),
            ("--skip-code", false),
            ("--bold-headings", false),
            ("--meta-table", true),
        ]),
        "register" => v.push(("--out", true)),
        "review-due" => v.extend([("--register", true), ("--window", true)]),
        "demo" => v.push(("--extended", false)),
        _ => {}
    }
    v
}

/// Exact name, else a unique prefix (argparse accepts abbreviations).
fn match_option(name: &str, spec: &[(&'static str, bool)]) -> Result<(&'static str, bool), String> {
    for s in spec {
        if s.0 == name {
            return Ok(*s);
        }
    }
    if name.starts_with("--") {
        let hits: Vec<(&'static str, bool)> = spec.iter().filter(|s| s.0.starts_with(name)).cloned().collect();
        if hits.len() == 1 {
            return Ok(hits[0]);
        }
        if hits.len() > 1 {
            let names: Vec<&str> = hits.iter().map(|s| s.0).collect();
            return Err(format!("ambiguous option: {} could match {}", name, names.join(", ")));
        }
    }
    Err(format!("unrecognized arguments: {}", name))
}

fn looks_negative(tok: &str) -> bool {
    let mut chars = tok.chars();
    chars.next() == Some('-') && chars.next().map(|c| c.is_ascii_digit()).unwrap_or(false)
}

fn is_positional(tok: &str) -> bool {
    !tok.starts_with('-') || tok.len() == 1 || looks_negative(tok)
}

fn apply(a: &mut Args, name: &str, value: Option<String>) -> Result<(), String> {
    let v = value.unwrap_or_default();
    match name {
        "--today" => match parse_date(&v) {
            Some(d) => a.today = Some(d),
            None => return Err(format!("argument --today: not a YYYY-MM-DD date: {}", v)),
        },
        "--format" => {
            if !["text", "json", "md"].contains(&v.as_str()) {
                return Err(format!("argument --format: invalid choice: '{}' (choose from 'text', 'json', 'md')", v));
            }
            a.format = v;
        }
        "--help" => a.help = true,
        "--register" => a.register = Some(v),
        "--profile" => a.profile = Some(v),
        "--window" => {
            let ok = !v.is_empty() && v.chars().all(|c| c.is_ascii_digit());
            match v.parse::<i64>() {
                Ok(n) if ok => a.window = n,
                _ => return Err(format!("argument --window: not a non-negative integer: {}", v)),
            }
        }
        "--skip-code" => a.skip_code = true,
        "--bold-headings" => a.bold_headings = true,
        "--meta-table" => {
            if v != "first" && v != "any" {
                return Err(format!("argument --meta-table: invalid choice: '{}' (choose from 'first', 'any')", v));
            }
            a.meta_table = Some(v);
        }
        "--out" => a.out = Some(v),
        "--extended" => a.extended = true,
        _ => return Err(format!("unrecognized arguments: {}", name)),
    }
    Ok(())
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args {
        command: String::new(),
        today: None,
        format: "text".to_string(),
        paths: Vec::new(),
        register: None,
        profile: None,
        window: 30,
        skip_code: false,
        bold_headings: false,
        meta_table: None,
        out: None,
        extended: false,
        help: false,
    };
    let mut positionals: Vec<String> = Vec::new();
    let mut only_positional = false;
    let mut i = 0;
    while i < argv.len() {
        let tok = argv[i].clone();
        i += 1;
        if !only_positional && tok == "--" {
            only_positional = true;
            continue;
        }
        if only_positional || is_positional(&tok) {
            if a.command.is_empty() {
                if tok == "sample-data" {
                    return Err("the sample-data command is not ported; the sample files are in samples/".to_string());
                }
                if !COMMANDS.contains(&tok.as_str()) {
                    return Err(format!("argument command: invalid choice: '{}'", tok));
                }
                a.command = tok;
            } else {
                positionals.push(tok);
            }
            continue;
        }
        if tok == "-h" {
            a.help = true;
            continue;
        }
        let (name, inline) = match tok.find('=') {
            Some(p) if tok.starts_with("--") => (tok[..p].to_string(), Some(tok[p + 1..].to_string())),
            _ => (tok.clone(), None),
        };
        let spec = options_for(&a.command);
        let (full, takes) = match_option(&name, &spec)?;
        let value = if takes {
            match inline {
                Some(v) => Some(v),
                None => {
                    if i < argv.len() && is_positional(&argv[i]) {
                        i += 1;
                        Some(argv[i - 1].clone())
                    } else {
                        return Err(format!("argument {}: expected one argument", full));
                    }
                }
            }
        } else {
            if inline.is_some() {
                return Err(format!("argument {}: ignored explicit argument", full));
            }
            None
        };
        apply(&mut a, full, value)?;
    }
    if a.help {
        return Ok(a);
    }
    match a.command.as_str() {
        "" => return Err("the following arguments are required: command".to_string()),
        "lint" => {
            if positionals.is_empty() {
                return Err("the following arguments are required: PATH".to_string());
            }
            a.paths = positionals;
        }
        "register" => {
            if positionals.is_empty() || a.out.is_none() {
                return Err("the following arguments are required: DIR, --out".to_string());
            }
            if positionals.len() > 1 {
                return Err(format!("unrecognized arguments: {}", positionals[1..].join(" ")));
            }
            a.paths = positionals;
        }
        "review-due" => {
            if a.register.is_none() {
                return Err("the following arguments are required: --register".to_string());
            }
            if !positionals.is_empty() {
                return Err(format!("unrecognized arguments: {}", positionals.join(" ")));
            }
        }
        _ => {
            if !positionals.is_empty() {
                return Err(format!("unrecognized arguments: {}", positionals.join(" ")));
            }
        }
    }
    Ok(a)
}

/// Run one command. Text goes to `out` and `err`; the return value is the exit code.
/// `base` is the folder that relative paths start from ("" = the current folder).
pub fn run(argv: &[String], base: &Path, out: &mut String, err: &mut String) -> i32 {
    let a = match parse_args(argv) {
        Ok(a) => a,
        Err(msg) => {
            err.push_str(USAGE);
            err.push('\n');
            err.push_str(&format!("dclint: error: {}\n", msg));
            return 2;
        }
    };
    if a.help {
        out.push_str(HELP);
        return 0;
    }
    let today = a.today.unwrap_or_else(Date::today_utc);
    let result = match a.command.as_str() {
        "lint" => cmd_lint(&a, base, today, out),
        "register" => cmd_register(&a, base, out, err),
        "review-due" => cmd_review_due(&a, base, today, out),
        _ => Ok(cmd_demo(&a, out, err)),
    };
    match result {
        Ok(code) => code,
        Err(msg) => {
            err.push_str(&format!("dclint: error: {}\n", msg));
            2
        }
    }
}

fn at(base: &Path, p: &str) -> PathBuf {
    base.join(p)
}

/// The path as Python pathlib `as_posix()` shows it: "/" separators, no "." parts.
pub fn display_path(p: &str) -> String {
    let s = if cfg!(windows) { p.replace('\\', "/") } else { p.to_string() };
    let absolute = s.starts_with('/');
    let parts: Vec<&str> = s.split('/').filter(|x| !x.is_empty() && *x != ".").collect();
    let body = parts.join("/");
    if absolute {
        format!("/{}", body)
    } else if body.is_empty() {
        ".".to_string()
    } else {
        body
    }
}

fn join_display(root: &str, rel: &str) -> String {
    if root == "." {
        rel.to_string()
    } else if root.ends_with('/') {
        format!("{}{}", root, rel)
    } else {
        format!("{}/{}", root, rel)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn has_doc_ext(name: &str) -> bool {
    let low = name.to_lowercase();
    low.ends_with(".md") || low.ends_with(".docx")
}

/// Collect relative paths (as parts) of all files under a folder.
fn walk(dir: &Path, prefix: &[String], out: &mut Vec<Vec<String>>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let mut rel = prefix.to_vec();
        rel.push(entry.file_name().to_string_lossy().into_owned());
        if path.is_dir() {
            walk(&path, &rel, out);
        } else if path.is_file() {
            out.push(rel);
        }
    }
}

/// Return (path on disk, display path) pairs for .md and .docx files, sorted by display path.
fn collect_files(base: &Path, paths: &[String]) -> Result<Vec<(PathBuf, String)>, String> {
    // (canonical key, path on disk, display path)
    let mut found: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    for p in paths {
        let fsp = at(base, p);
        let shown = display_path(p);
        let mut cands: Vec<(PathBuf, String)> = Vec::new();
        if fsp.is_dir() {
            let mut rels: Vec<Vec<String>> = Vec::new();
            walk(&fsp, &[], &mut rels);
            for rel in rels {
                let mut f = fsp.clone();
                for part in &rel {
                    f.push(part);
                }
                cands.push((f, join_display(&shown, &rel.join("/"))));
            }
        } else if fsp.is_file() {
            if !has_doc_ext(&file_name(&fsp)) {
                return Err(format!("unsupported file type: {}", p));
            }
            cands.push((fsp.clone(), shown.clone()));
        } else {
            return Err(format!("path not found: {}", p));
        }
        for (f, s) in cands {
            let name = file_name(&f);
            if !has_doc_ext(&name) || name.starts_with("~$") {
                continue;
            }
            let key = std::fs::canonicalize(&f).unwrap_or_else(|_| f.clone());
            if !found.iter().any(|x| x.0 == key) {
                found.push((key, f, s));
            }
        }
    }
    found.sort_by(|x, y| x.2.cmp(&y.2));
    Ok(found.into_iter().map(|x| (x.1, x.2)).collect())
}

fn obj(items: Vec<(&str, Json)>) -> Json {
    Json::Obj(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

fn print_lint(findings: &[Finding], nfiles: usize, format: &str, out: &mut String) {
    let errors = findings.iter().filter(|f| f.severity == "ERROR").count();
    let warns = findings.iter().filter(|f| f.severity == "WARN").count();
    if format == "json" {
        let list: Vec<Json> = findings
            .iter()
            .map(|f| {
                obj(vec![
                    ("path", Json::text(&f.path)),
                    ("loc", Json::text(&f.loc)),
                    ("id", Json::text(&f.id)),
                    ("severity", Json::text(&f.severity)),
                    ("message", Json::text(&f.message)),
                ])
            })
            .collect();
        let doc = obj(vec![
            ("files", Json::int(nfiles as i64)),
            ("findings", Json::Arr(list)),
            ("summary", obj(vec![("ERROR", Json::int(errors as i64)), ("WARN", Json::int(warns as i64))])),
        ]);
        out.push_str(&doc.to_pretty());
        out.push('\n');
        return;
    }
    let head = format!("Linted {} files: {} ERROR, {} WARN", nfiles, errors, warns);
    if format == "md" {
        out.push_str(&format!("# dclint report\n\n{}\n\n", head));
        out.push_str("| Path | Loc | ID | Severity | Message |\n|---|---|---|---|---|\n");
        for f in findings {
            out.push_str(&format!("| {} | {} | {} | {} | {} |\n", cell(&f.path), f.loc, f.id, f.severity, cell(&f.message)));
        }
        return;
    }
    out.push_str(&head);
    out.push('\n');
    for f in findings {
        out.push_str(&format!("{}:{}: {} {} {}\n", f.path, f.loc, f.id, f.severity, f.message));
    }
}

fn cmd_lint(a: &Args, base: &Path, today: Date, out: &mut String) -> Result<i32, String> {
    let prof_fs = a.profile.as_ref().map(|p| at(base, p));
    let prof = load_profile(prof_fs.as_deref(), a.profile.as_deref().unwrap_or(""))?;
    let reg_fs = a.register.as_ref().map(|r| at(base, r));
    let rows: Option<Vec<Row>> = match (&a.register, &reg_fs) {
        (Some(r), Some(fs)) => Some(read_register(fs, r)?),
        _ => None,
    };
    let by_id = rows.as_ref().map(|r| index_rows(r));
    let files = collect_files(base, &a.paths)?;
    let opts = parse_options(&prof, a.skip_code, a.bold_headings, a.meta_table.as_deref());
    let mut findings: Vec<Finding> = Vec::new();
    for (fs, shown) in &files {
        let doc = parse_file(fs, shown, &opts)?;
        findings.extend(lint_doc(&doc, &prof, today, a.window, by_id.as_ref()));
        if let (Some(rs), Some(idx), Some(rfs)) = (&rows, &by_id, &reg_fs) {
            if doc.error.is_none() {
                findings.extend(check_file(&doc, idx, rs, rfs));
            }
        }
    }
    if let (Some(rs), Some(rfs), Some(r)) = (&rows, &reg_fs, &a.register) {
        findings.extend(check_register(rs, rfs, &display_path(r)));
    }
    sort_findings(&mut findings);
    print_lint(&findings, files.len(), &a.format, out);
    let errors = findings.iter().filter(|f| f.severity == "ERROR").count();
    Ok(if errors > 0 { 1 } else { 0 })
}

fn item_json(i: &Item) -> Json {
    obj(vec![
        ("state", Json::text(&i.state)),
        ("doc_id", Json::text(&i.doc_id)),
        ("revision", Json::text(&i.revision)),
        ("due", Json::text(&i.due)),
        ("days_left", Json::int(i.days_left)),
        ("owner", Json::text(&i.owner)),
    ])
}

fn cmd_review_due(a: &Args, base: &Path, today: Date, out: &mut String) -> Result<i32, String> {
    let reg = a.register.clone().unwrap_or_default();
    let rows = read_register(&at(base, &reg), &reg)?;
    let (overdue, soon) = review_items(&rows, today, a.window)?;
    if a.format == "json" {
        let doc = obj(vec![
            ("window", Json::int(a.window)),
            ("overdue", Json::Arr(overdue.iter().map(item_json).collect())),
            ("due_soon", Json::Arr(soon.iter().map(item_json).collect())),
        ]);
        out.push_str(&doc.to_pretty());
        out.push('\n');
    } else if a.format == "md" {
        out.push_str(&format!("# Review due (window {} days)\n\n", a.window));
        out.push_str("| State | Doc | Rev | Due | Days | Owner |\n|---|---|---|---|---|---|\n");
        for i in overdue.iter().chain(soon.iter()) {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                i.state.to_uppercase(),
                i.doc_id,
                i.revision,
                i.due,
                i.days_left,
                cell(&i.owner)
            ));
        }
    } else {
        out.push_str(&format!("Review due (window {} days)\n", a.window));
        let width = overdue.iter().chain(soon.iter()).map(|i| i.doc_id.chars().count()).max().unwrap_or(0);
        for (label, items) in [("OVERDUE", &overdue), ("DUE SOON", &soon)] {
            for i in items.iter() {
                out.push_str(&format!(
                    "  {:<10}{:<w$}  rev {}  due {}  {:>4} days  {}\n",
                    label,
                    i.doc_id,
                    i.revision,
                    i.due,
                    i.days_left,
                    i.owner,
                    w = width
                ));
            }
        }
        if overdue.is_empty() && soon.is_empty() {
            out.push_str("  none\n");
        }
    }
    Ok(if overdue.is_empty() { 0 } else { 1 })
}

/// Make a path absolute, remove "." and "..", and resolve the part that exists.
fn resolve_loose(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
    let mut norm = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }
    let mut head = norm.clone();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&head) {
            let mut r = real;
            for t in tail.iter().rev() {
                r.push(t);
            }
            return r;
        }
        match head.file_name() {
            Some(n) => tail.push(n.to_os_string()),
            None => return norm,
        }
        if !head.pop() {
            return norm;
        }
    }
}

/// Relative path from a folder to a file, with "/" separators.
fn rel_path(target: &Path, from: &Path) -> String {
    let t: Vec<Component> = target.components().collect();
    let f: Vec<Component> = from.components().collect();
    let mut common = 0;
    while common < t.len() && common < f.len() && t[common] == f[common] {
        common += 1;
    }
    if common == 0 {
        return target.to_string_lossy().replace('\\', "/");
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..f.len() {
        parts.push("..".to_string());
    }
    for c in &t[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn cmd_register(a: &Args, base: &Path, out: &mut String, err: &mut String) -> Result<i32, String> {
    let dir = a.paths[0].clone();
    let src = at(base, &dir);
    if !src.is_dir() {
        return Err(format!("not a folder: {}", dir));
    }
    let out_arg = a.out.clone().unwrap_or_default();
    let out_fs = resolve_loose(&at(base, &out_arg));
    let src_real = std::fs::canonicalize(&src).map_err(|e| format!("not a folder: {}: {}", dir, e))?;
    if out_fs.starts_with(&src_real) && out_fs != src_real {
        return Err("refusing to write the register inside the linted folder".to_string());
    }
    let reg_dir = out_fs.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let files = collect_files(base, &[dir.clone()])?;
    let opts = ParseOptions::default();
    let mut rows: Vec<Row> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for (fs, shown) in &files {
        let doc = parse_file(fs, shown, &opts)?;
        let meta = match (&doc.error, &doc.meta) {
            (None, Some(m)) => m,
            _ => {
                skipped.push(shown.clone());
                continue;
            }
        };
        let mut row = Row::default();
        for c in COLUMNS.iter() {
            if *c != "path" {
                row.set(c, meta.get(*c).map(|v| v.trim().to_string()).unwrap_or_default());
            }
        }
        let real = std::fs::canonicalize(fs).unwrap_or_else(|_| fs.clone());
        row.path = rel_path(&real, &reg_dir);
        rows.push(row);
    }
    rows.sort_by(|x, y| x.doc_id.cmp(&y.doc_id));
    std::fs::create_dir_all(&reg_dir).map_err(|e| format!("cannot write {}: {}", out_arg, e))?;
    write_register(&rows, &out_fs).map_err(|e| format!("cannot write {}: {}", out_arg, e))?;
    for s in &skipped {
        err.push_str(&format!("skipped (no metadata block): {}\n", s));
    }
    out.push_str(&format!("Wrote {} rows to {}\n", rows.len(), display_path(&out_arg)));
    Ok(0)
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// Run lint and review-due on the committed sample data, like the original demo.
/// The demo always exits 0; the findings in the sample set are planted on purpose.
fn cmd_demo(a: &Args, out: &mut String, err: &mut String) -> i32 {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let today = ["--today", "2026-03-01"];
    let mut lint = strings(&["lint", "docs", "--register", "register.csv"]);
    lint.extend(strings(&today));
    run(&lint, &samples, out, err);
    out.push('\n');
    let mut due = strings(&["review-due", "--register", "register.csv"]);
    due.extend(strings(&today));
    run(&due, &samples, out, err);
    if a.extended {
        let mut ext = strings(&["lint", "extended"]);
        ext.extend(strings(&today));
        out.push_str("\nExtended files, default switches:\n");
        run(&ext, &samples, out, err);
        out.push_str("\nExtended files with --skip-code --bold-headings --meta-table any:\n");
        ext.extend(strings(&["--skip-code", "--bold-headings", "--meta-table", "any"]));
        run(&ext, &samples, out, err);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        strings(items)
    }

    #[test]
    fn display_path_like_pathlib() {
        assert_eq!(display_path("./docs/"), "docs");
        assert_eq!(display_path("."), ".");
        assert_eq!(display_path("a//b/./c.md"), "a/b/c.md");
        assert_eq!(display_path("/tmp/x"), "/tmp/x");
        assert_eq!(join_display(".", "a.md"), "a.md");
        assert_eq!(join_display("docs", "sub/a.md"), "docs/sub/a.md");
    }

    #[test]
    fn options_parse_with_prefix_and_equals() {
        let a = parse_args(&args(&["--format=json", "review-due", "--reg", "r.csv", "--today=2026-03-01", "--win", "0"])).unwrap();
        assert_eq!(a.format, "json");
        assert_eq!(a.register.as_deref(), Some("r.csv"));
        assert_eq!(a.window, 0);
        assert_eq!(a.today.map(|d| d.to_string()), Some("2026-03-01".to_string()));
    }

    #[test]
    fn options_reject_bad_input() {
        assert!(parse_args(&args(&[])).is_err());
        assert!(parse_args(&args(&["lint"])).is_err());
        assert!(parse_args(&args(&["lint", "x", "--window", "-1"])).is_err());
        assert!(parse_args(&args(&["lint", "x", "--meta-table", "last"])).is_err());
        assert!(parse_args(&args(&["lint", "x", "--bogus"])).is_err());
        assert!(parse_args(&args(&["review-due"])).is_err());
        assert!(parse_args(&args(&["register", "d"])).is_err());
        assert!(parse_args(&args(&["sample-data", "--out", "x"])).is_err());
    }

    #[test]
    fn rel_path_walks_up() {
        let t = Path::new("/a/b/docs/x.md");
        assert_eq!(rel_path(t, Path::new("/a/b")), "docs/x.md");
        assert_eq!(rel_path(t, Path::new("/a/c/d")), "../../b/docs/x.md");
    }
}
