# Golden cases

Each folder is one case:

- `args.txt`: the command line arguments, one per line.
- `expected.txt`: the standard output of the original Python tool `doc-control-linter`.
- `exit_code.txt`: the exit code of the original tool.

The original ran each command with `samples/` as the working folder. `tests/golden.rs` runs the port with
the same arguments and the same base folder, and checks that the output text and the exit code are equal.

To make the cases again, run the original tool through `tools/make_golden.py` (it needs Python 3.12 or later
and a copy of the original repository):

```
python tools/make_golden.py ../doc-control-linter
```

| Case | Command | Kind |
|---|---|---|
| clean_json | lint two clean files, JSON | clean |
| sample_json, sample_text, sample_md | lint the sample set with the register | planted defects |
| review_due_text, review_due_json_window0, review_due_md_window600, review_due_none | review-due report | report |
| extended_default, extended_switches | lint the opt-in feature files without and with the switches | switches |
| edge_default, edge_skip_code, edge_profile, edge_review_due | bad zip, bad metadata, duplicate headings, unclosed fence, BOM, non-ASCII text, quoted CSV, duplicate register rows, path match without doc_id, custom profile | edge |

The files in `samples/docs/` and `samples/extended/` are copies of the original sample data. The files in
`samples/edge/` were written for this port. All data is synthetic.
