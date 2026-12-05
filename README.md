# doc-control-linter-rs

[![ci](https://github.com/andrew-myers-collab/doc-control-linter-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/andrew-myers-collab/doc-control-linter-rs/actions/workflows/ci.yml)

Controlled documents (procedures, work instructions, forms) often miss required sections, carry a wrong revision block, pass their review date, or refer to documents that are obsolete or do not exist. `dclint` lints Markdown and .docx documents against a profile and a document register, and prints a review-due report.

This repository is a Rust port of the Python project `doc-control-linter`. It keeps the same rule IDs, messages, report fields, sort order, date math, and exit codes, so that a reader can compare the two implementations. The tests compare the port output with golden files that the original tool produced.

## Quick start

Needs a stable Rust toolchain (edition 2021).

```
cargo run --quiet -- demo
cargo test
cd samples
cargo run --quiet -- lint docs --register register.csv --today 2026-03-01
cargo run --quiet -- lint docs --register register.csv --today 2026-03-01 --format json
cargo run --quiet -- review-due --register register.csv --today 2026-03-01
cargo run --quiet -- register docs --out ../out/register.csv
cargo run --quiet -- demo --extended
```

Global options: `--today YYYY-MM-DD` (default: the system date in UTC) and `--format text|json|md` (default text). `lint` also takes `--register`, `--profile`, `--window DAYS`, `--skip-code`, `--bold-headings`, and `--meta-table first|any`.

Exit codes: 0 = no ERROR findings, 1 = one or more ERROR findings (`review-due`: one or more OVERDUE), 2 = usage error, unreadable file, or bad register or profile. The `demo` command always exits 0, like the demo of the original.

## Sample output

Output of `cargo run --quiet -- demo` on the committed sample set. This text is the same as `golden/sample_text/expected.txt` and `golden/review_due_text/expected.txt`, which the original tool wrote and the golden tests check:

```
Linted 10 files: 8 ERROR, 5 WARN
docs/FRM-3001.docx:t2: DC022 WARN last revision history date "2024-04-15" differs from effective_date "2024-05-01"
docs/FRM-3002.docx:p7: DC011 WARN section "Scope" appears out of profile order
docs/SOP-1002.md:4: DC003 ERROR revision "c1" does not match the revision pattern
docs/SOP-1002.md:32: DC042 WARN reference SOP-1001 names revision B; the register has C
docs/SOP-1003.md:-: DC010 ERROR missing required section "Records"
docs/SOP-1003.md:28: DC040 ERROR referenced document WI-9999 is not in the register
docs/SOP-1004.md:5: DC030 ERROR review overdue: due 2025-01-15, 410 days ago
docs/SOP-1005.md:-: DC001 ERROR no metadata block found
docs/SOP-1005.md:-: DC052 WARN file is not in the register
docs/SOP-1006.md:32: DC041 ERROR referenced document FRM-3001 is obsolete
docs/SOP-1006.md:36: DC021 ERROR last revision history row "A" differs from metadata revision "B"
docs/WI-2001.docx:t1: DC031 WARN review due soon: due 2026-03-20 in 19 days
register.csv:-: DC051 ERROR register path does not exist for SOP-1099: "docs/SOP-1099.md"

Review due (window 30 days)
  OVERDUE   SOP-1004  rev A  due 2025-01-15  -410 days  QA Manager
  DUE SOON  WI-2001   rev B  due 2026-03-20    19 days  Production Lead
```

JSON report (`--format json`), from `golden/clean_json/expected.txt`:

```
{
  "files": 2,
  "findings": [],
  "summary": {
    "ERROR": 0,
    "WARN": 0
  }
}
```

Text line format: `<path>:<line or ->: <ID> <SEVERITY> <message>`. In Markdown the location is the line number. In .docx it is the paragraph number (`p12`) or the table number (`t1`). Findings sort by path, then location, then ID, then message.

## Checks

| ID | Severity | Check |
|---|---|---|
| DC001 | ERROR | No metadata block |
| DC002 | ERROR | A required metadata field is missing or empty |
| DC003 | ERROR | `revision` does not match `revision_pattern` |
| DC004 | ERROR | Bad `effective_date`, `review_cycle_months`, or `status` |
| DC005 | WARN | Status is `effective` and `effective_date` is after today |
| DC010 | ERROR | A required section is missing |
| DC011 | WARN | Required sections are out of profile order |
| DC012 | WARN | A section heading appears twice |
| DC013 | WARN | A required section has no body text |
| DC014 | WARN | A Markdown code fence never closes (only with `--skip-code`) |
| DC020 | ERROR | No revision history table (columns `Revision`, `Date`, `Description`) |
| DC021 | ERROR | Last history revision differs from metadata `revision` |
| DC022 | WARN | Last history date differs from `effective_date` |
| DC023 | WARN | History dates are not in ascending order |
| DC030 | ERROR | Review overdue (`status = effective` only) |
| DC031 | WARN | Review due within the window (`status = effective` only) |
| DC040 | ERROR | Referenced document is not in the register |
| DC041 | ERROR | Referenced document is obsolete |
| DC042 | WARN | Reference names a revision that differs from the register |
| DC043 | WARN | Referenced document is a draft and this document is effective |
| DC050 | ERROR | Duplicate `doc_id` in the register |
| DC051 | ERROR | Register `path` does not exist |
| DC052 | WARN | A linted file is not in the register |
| DC053 | ERROR | Register revision, status, or effective_date differs from the file |
| DC090 | ERROR | A .docx file cannot be read (bad zip or no `word/document.xml`) |
| DC091 | ERROR / WARN | A .docx has open tracked changes (ERROR when `status` is `effective`, else WARN) |
| DC092 | WARN | A .docx still holds comments |

All rules of the original are ported. The metadata block, profile keys, register columns, and review-due math (`add_months` clamps the day to the end of the month; `days_left = review_due - today`) are the same as in the original README.

## Design notes

- `src/parse.rs` turns a Markdown or .docx file into one block model (heading, paragraph, table) with a location per block. `src/rules.rs` runs every per-document check on that model. `src/register.rs` reads the register, runs DC050 to DC053, and builds the review-due list. `src/cli.rs` parses options and prints the text, JSON, and Markdown reports.
- `cli::run` writes to two strings and returns the exit code. The tests call it directly, with a base folder for relative paths, so the golden cases run exactly as the original ran them in `samples/`.
- The .docx reader is small and written for this tool: `src/zip.rs` reads the zip central directory, `miniz_oxide` inflates DEFLATE entries, and `src/xml.rs` builds an element tree with namespace URIs. DC090 messages use the same Python exception names (`BadZipFile`, `KeyError`) for the common cases.
- The JSON writer in `src/json.rs` matches Python `json.dumps(..., indent=2)`, including `\uXXXX` escapes for non-ASCII text. The same module parses `profile.json`.
- Two crates, exact versions: `miniz_oxide` (DEFLATE) and `regex` (the profile patterns are regular expressions). Everything else uses the standard library.
- Dates use a plain day-number conversion (days since 1970-01-01), so the date math has no dependency.

## Differences from the original

- The `sample-data` command is not ported. The synthetic sample files are committed in `samples/` (copied byte for byte from the original). The demo reads them from `samples/` instead of writing them to a temporary folder first.
- `python demo.py --extended` is `cargo run --quiet -- demo --extended`.
- The default for `--today` is the system date in UTC. The original uses the local date. Give `--today` for repeatable results.
- `revision_pattern` and `reference_pattern` use the syntax of the Rust `regex` crate. The default patterns work the same in both. Look-around and back-references are not supported.
- DC090 for a broken XML part says `ParseError: <short reason>`. The original gives the expat message with a line and column. The zip reader does not check CRC-32 values, does not read ZIP64 archives, and reads XML parts as UTF-8 only.
- Help text and usage error text differ from Python argparse. The exit codes are the same (2 for each usage error). Option abbreviations (`--reg`) and `--opt=value` work as in argparse.
- A register row with more cells than the header: the port ignores the extra cells. The original stops with a Python error.
- Digits in dates, heading numbers, and `review_cycle_months` must be ASCII digits. Python also accepts other Unicode digits.
- The original has no HTML or SVG output, so nothing of that kind is left out.

## Golden files

`golden/` holds 14 cases. Each case has `args.txt`, `expected.txt` (stdout of the original), and `exit_code.txt`. The inputs are in `samples/`: `docs/` and `extended/` from the original, and `edge/` (planted defects and edge cases written for this port). `tools/make_golden.py` runs the original tool to write the cases. See `golden/README.md`.

## Limits

- No .doc (old binary), no PDF, no editing or fixing. Tracked changes count only for DC091; the text is linted as if all insertions were accepted and all deletions were done.
- Headings need heading styles (`Heading1` to `Heading3`) in .docx, unless you use `--bold-headings`.
- Markdown parsing is line-based. `--skip-code` skips fenced code and HTML comments, not indented code or inline code.
- The register is a CSV that you control. It is not a controlled master list.
- The code was written without a local Rust compiler. GitHub Actions builds and tests it.

## Sources for the check topics

ISO 13485:2016 clause 4.2.4 (control of documents) and 4.2.5 (control of records). 21 CFR Part 820 (QMSR, 89 FR 7496), which incorporates ISO 13485:2016 by reference. The .docx elements follow ISO/IEC 29500-1 (Office Open XML).

This tool checks document structure. It does not make a document control process compliant.

All data is synthetic. "Acme Demo Devices" and every document ID, name, and date in `samples/` are made up.

## License

MIT. See `LICENSE`.
