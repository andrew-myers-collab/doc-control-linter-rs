"""Run the original Python tool on samples/ and write the golden files.

Usage: python tools/make_golden.py ../doc-control-linter
Each case gets golden/<name>/args.txt (one argument per line), expected.txt (stdout) and exit_code.txt.
All commands run with samples/ as the working folder.
"""
import os
import subprocess
import sys
from pathlib import Path

T = ["--today", "2026-03-01"]
CASES = {
    "clean_json": ["lint", "docs/SOP-1001.md", "docs/WI-2002.docx", *T, "--format", "json"],
    "sample_json": ["lint", "docs", "--register", "register.csv", *T, "--format", "json"],
    "sample_text": ["lint", "docs", "--register", "register.csv", *T],
    "sample_md": ["--format", "md", "lint", "docs", "--register", "register.csv", "--profile", "profile.json", *T],
    "review_due_text": ["review-due", "--register", "register.csv", *T],
    "review_due_json_window0": ["review-due", "--register", "register.csv", *T, "--format", "json", "--window", "0"],
    "review_due_md_window600": ["review-due", "--register", "register.csv", *T, "--format", "md", "--window", "600"],
    "review_due_none": ["review-due", "--register", "register.csv", "--today", "2020-01-01"],
    "extended_default": ["lint", "extended", *T, "--format", "json"],
    "extended_switches": ["lint", "extended", *T, "--skip-code", "--bold-headings", "--meta-table", "any",
                          "--format", "json"],
    "edge_default": ["lint", "edge", "--register", "edge/register.csv", *T, "--format", "json"],
    "edge_skip_code": ["lint", "edge", "--register", "edge/register.csv", *T, "--skip-code"],
    "edge_profile": ["lint", "edge/EDG-1001.md", "edge/EDG-1002.md", "--profile", "edge/profile.json", *T,
                     "--format", "md"],
    "edge_review_due": ["review-due", "--register", "edge/register.csv", *T, "--format", "json"],
}


def main(original):
    root = Path(__file__).resolve().parent.parent
    env = dict(os.environ, PYTHONPATH=str(Path(original).resolve()), PYTHONIOENCODING="utf-8")
    for name, args in CASES.items():
        res = subprocess.run([sys.executable, "-m", "dclint", *args], cwd=root / "samples", env=env,
                             capture_output=True, text=True, encoding="utf-8")
        out = root / "golden" / name
        out.mkdir(parents=True, exist_ok=True)
        (out / "args.txt").write_text("\n".join(args) + "\n", encoding="utf-8", newline="\n")
        (out / "expected.txt").write_text(res.stdout, encoding="utf-8", newline="\n")
        (out / "exit_code.txt").write_text(f"{res.returncode}\n", encoding="utf-8", newline="\n")
        print(f"{name}: exit {res.returncode}, {len(res.stdout.splitlines())} lines")


if __name__ == "__main__":
    main(sys.argv[1])
