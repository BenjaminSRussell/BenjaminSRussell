"""Goldens for `bsr survey` (scripts/fetch_repodata.py): the table and the --json dump.

survey_all is replaced with fixture records so the original main() runs without the network.
    python tests/golden/gen_stats_repodata.py   (from the repo root)
"""
import contextlib
import io
import json
import os
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import fetch_repodata  # noqa: E402


def hours(**kw):
    h = [0] * 24
    for k, v in kw.items():
        h[int(k[1:])] = v
    return h


def rec(name, commits, all_hands, days, hrs, first="2025-01-02", last="2026-12-01", others=(), extra=None):
    r = {"name": name, "commits": commits, "all_hands": all_hands, "commit_days": days, "hours": hrs,
         "first": first, "last": last, "others": list(others), "_git_dir": "/tmp/x", "_commits": []}
    r.update(extra or {})
    return r


CASES = [
    ("one_failed", ["gone"], {"gone": None}),
    ("one", ["alpha"], {"alpha": rec("alpha", 12, 14, 5, hours(h9=3, h14=3, h22=1),
                                     others=[{"name": "dependabot[bot]", "commits": 2, "bot": True}])}),
    ("mixed", ["alpha", "beta-long-repository-name-over-28", "gamma", "delta"], {
        "alpha": rec("alpha", 12, 14, 5, hours(h9=3, h14=3)),
        "beta-long-repository-name-over-28": rec("beta-long-repository-name-over-28", 123456, 7, 0, hours(),
                                                 first="2024-05-06", last="2024-05-06"),
        "gamma": None,
        "delta": rec("delta", 3, 5, 2, hours(h0=1, h23=2), others=[
            {"name": "Zoë Ünïcode", "commits": 1, "bot": False},
            {"name": "github-actions[bot]", "commits": 9, "bot": True}],
            extra={"lines": {"rust": 120, "python": 3}, "language": "Rust", "notes": "naïve — dash"}),
    }),
    ("repeat", ["alpha", "alpha"], {"alpha": rec("alpha", 1, 1, 1, hours(h5=1))}),
    ("empty_record", ["blank"], {"blank": {}}),
]


def run(names, results):
    fetch_repodata.survey_all = lambda *a, **k: {n: (dict(results[n]) if results.get(n) else results.get(n))
                                                 for n in names}
    with tempfile.TemporaryDirectory() as d:
        out_json = os.path.join(d, "out.json")
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            rc = fetch_repodata.main(list(names) + ["--json", out_json] if names else ["--json", out_json])
        with open(out_json, encoding="utf-8") as fh:
            dumped = fh.read()
    return rc, buf.getvalue(), dumped


def main():
    out = []
    for name, names, results in CASES:
        if not names:
            continue  # no repos means "read assets/stats.json": covered by the e2e run, not here
        rc, stdout, dumped = run(names, results)
        out.append({"case": name, "names": names, "results": results, "rc": rc, "stdout": stdout,
                    "json": dumped})
    dest = os.path.join(ROOT, "tests", "golden", "stats", "repodata", "cases.json")
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    with open(dest, "w", encoding="utf-8", newline="\n") as fh:
        json.dump(out, fh, indent=1, ensure_ascii=False)
        fh.write("\n")
    print(f"{len(out)} cases -> {dest}")


if __name__ == "__main__":
    main()
