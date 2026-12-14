"""Golden outputs of scripts/data/survey.py for the Rust port (tests/stats_survey.rs).

Writes tests/golden/stats/survey/:
  recipe.json   the git steps that build the fixture repo (pinned authors, dates and time zones); the Rust
                test replays the same steps, so both sides survey the same history
  *.json        what survey.py returns on that repo (and on a few synthetic inputs)

The fixture is cloned from a local file:// path: GitHub's URL is redirected there with url.<base>.insteadOf,
which the Rust side gets by passing the same base directly. The tree scan (tree.tree_facts / tree.scan_head)
is monkeypatched with small fakes that the Rust test reimplements. Identities are fake (example.invalid).

Run from the repo root:  python tests/golden/gen_stats_survey.py
"""
from __future__ import annotations

import datetime as dt
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "tests" / "golden" / "stats" / "survey"
sys.path.insert(0, str(ROOT / "scripts"))

from data import survey as sv  # noqa: E402
from data import tree as tree_mod  # noqa: E402

OWNER = "testowner"
IDENT = {
    "login": OWNER,
    "names": ["Test Owner"],
    "emails": ["owner@example.invalid"],
    "bots": ["github-actions[bot]", "test-agent[bot]", "Claude"],
}
LINES_CFG = {"exclude_dirs": ["vendor"], "exclude": {"fixture": ["docs"]}}
TAKEN_A = dt.date(2026, 12, 13)
TAKEN_B = dt.date(2026, 4, 1)

OWNER_A = ("Test Owner", "owner@example.invalid")
OWNER_NOREPLY = ("T. Owner", "9+testowner@users.noreply.github.com")
OTHER = ("Other Human", "other@example.invalid")
DEPBOT = ("dependabot[bot]", "depbot@example.invalid")
CLAUDE = ("Claude", "claude@example.invalid")
BEN = ("Ben Russell", "ben@example.invalid")


def recipe() -> list[dict]:
    steps: list[dict] = []

    def git(*args: str, who=None, when=None) -> None:
        step: dict = {"git": list(args)}
        if who:
            step["env"] = {"GIT_AUTHOR_NAME": who[0], "GIT_AUTHOR_EMAIL": who[1], "GIT_AUTHOR_DATE": when,
                           "GIT_COMMITTER_NAME": who[0], "GIT_COMMITTER_EMAIL": who[1],
                           "GIT_COMMITTER_DATE": when}
        steps.append(step)

    def write(path: str, text: str) -> None:
        steps.append({"write": path, "text": text})
        git("add", path)

    def commit(who, when, msg) -> None:
        git("commit", "-q", "--allow-empty", "-m", msg, who=who, when=when)

    write("README.md", "# fixture\n")
    write("src/lib.py", "def f():\n    return 1\n")
    write("docs/notes.txt", "notes\n")
    commit(OWNER_A, "2025-11-03T09:15:00-05:00", "Root commit")
    commit(OWNER_A, "2025-12-20T23:30:00-05:00", "Late night, the next day in UTC")
    commit(OTHER, "2026-01-05T10:00:00+00:00", "A contributor")
    commit(OWNER_NOREPLY, "2026-01-05T14:00:00+05:30",
           "Noreply author\n\nCo-authored-by: Claude Sonnet 5 <agent@example.invalid>")
    commit(OWNER_A, "2026-01-05T15:10:00+05:30", "Same day, later hour")
    commit(DEPBOT, "2026-02-02T03:00:00Z", "Bump a dependency")
    commit(CLAUDE, "2026-02-10T12:00:00-08:00",
           "Agent authored\n\nCo-authored-by: Test Owner <owner@example.invalid>")
    commit(OWNER_A, "2026-03-01T22:14:05+01:00",
           "Pairing\n\nCo-authored-by: Other Human <other@example.invalid>\n"
           "Co-authored-by: Test Owner <owner@example.invalid>\n"
           "Co-authored-by: test-agent[bot] <agentbot@example.invalid>")
    commit(OWNER_A, "2026-03-01T22:50:00+01:00", "No address\n\nCo-authored-by: Pair Partner")
    git("checkout", "-q", "-b", "old-feature")
    commit(OTHER, "2026-03-05T16:00:00-03:00", "Abandoned idea")
    git("checkout", "-q", "main")
    git("checkout", "-q", "-b", "bot-branch")
    commit(DEPBOT, "2026-04-10T05:00:00+00:00", "Bump another dependency")
    git("checkout", "-q", "main")
    write("README.md", "# fixture\n\nSecond line.\n")
    commit(OWNER_A, "2026-04-20T08:00:00-04:00", "Edit the readme")
    git("merge", "--no-ff", "-q", "-m", "Merge old-feature", "old-feature", who=OWNER_A,
        when="2026-04-21T09:00:00-04:00")
    commit(OWNER_A, "2026-06-15T13:00:00+09:00",
           "Far east\n\nCo-authored-by: Claude Opus 5 <agent@example.invalid>")
    commit(BEN, "2026-07-04T11:00:00-07:00", "The default identity's name")
    for i, when in enumerate(["2026-11-30T09:00:00+00:00", "2026-11-30T09:30:00+00:00",
                              "2026-11-30T21:00:00+00:00", "2026-12-02T00:05:00+00:00"]):
        commit(OWNER_A, when, f"Week work {i}\n\nCo-authored-by: Claude <agent@example.invalid>" if i == 1
               else f"Week work {i}")
    git("checkout", "-q", "-b", "fresh")
    commit(OTHER, "2026-12-01T12:00:00+00:00", "Recent branch")
    git("checkout", "-q", "main")
    write("src/lib.py", "def f():\n    return 2\n")
    commit(OWNER_A, "2026-12-10T18:00:00-06:00", "Last change")
    return steps


def git_env(scratch: Path) -> dict:
    empty = scratch / "empty.gitconfig"
    empty.write_text("", encoding="utf-8")
    return {**os.environ, "GIT_CONFIG_GLOBAL": str(empty), "GIT_CONFIG_NOSYSTEM": "1"}


def build(steps: list[dict], work: Path, env: dict) -> None:
    work.mkdir(parents=True)
    subprocess.run(["git", "init", "-q", "-b", "main", str(work)], check=True, env=env)
    for step in steps:
        if "write" in step:
            p = work / step["write"]
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(step["text"].encode("utf-8"))
        else:
            subprocess.run(["git", "-C", str(work), *step["git"]], check=True, env={**env, **step.get("env", {})})


def commit_dict(c: sv.Commit) -> dict:
    return {"sha": c.sha, "when": c.when.isoformat(), "name": c.name, "email": c.email, "subject": c.subject,
            "parents": c.parents, "co_authors": list(c.co_authors)}


def fake_tree_facts(dest: str, repo: str, cfg: dict) -> dict:
    return {"tests": len(sv.ls_tree(dest)), "workflows": len(sv.ls_tree(dest, "src")),
            "manifest": {"repo": repo, "cfg": cfg, "readme": sv.file_at_head(dest, "README.md")}}


def fake_scan_head(head: str, repo: str, cfg: dict) -> dict:
    return {"lines": {"Text": len(sv.history(head))}, "test_functions": None,
            "head_lib": sv.file_at(head, "HEAD", "src/lib.py")}


def clean(rec: dict | None) -> dict | None:
    if rec is None:
        return None
    rec = dict(rec)
    git_dir = rec.pop("_git_dir")
    assert git_dir.endswith("fixture.git"), git_dir
    if "_commits" in rec:
        rec["_commits"] = [commit_dict(c) for c in rec["_commits"]]
    return rec


SYNTHETIC = ("\n"
             "a1\x1f2026-01-02T03:04:05\x1fNaive\x1fn@example.invalid\x1f\x1fRoot, no parents\x1f\x1e\n"
             "b2\x1f2026-01-02T23:59:59Z\x1fZulu\x1fz@example.invalid\x1fa1 c3\x1fA merge\x1f"
             " X <x@example.invalid> \x1d\x1d Y \x1e\n"
             "\x1f2026-01-02T03:04:05+00:00\x1fno sha\x1f\x1f\x1f\x1f\x1e\n"
             "c3\x1fnot a date\x1fBad\x1fb@example.invalid\x1fa1\x1fskipped\x1f\x1e\n"
             "d4\x1f2026-05-06T07:08:09-09:30\x1fShort\x1fs@example.invalid\x1e\n"
             "e5\x1f2026-05-06\x1fDate only\x1fe@example.invalid\x1f\x1f\x1f\x1e\n"
             "f6\x1f2026-05-06\x1ftoo few\x1e")


def dump(name: str, obj) -> None:
    (OUT / name).write_bytes((json.dumps(obj, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    steps = recipe()
    dump("recipe.json", steps)
    scratch = Path(tempfile.mkdtemp(prefix="bsr-survey-"))
    try:
        env = git_env(scratch)
        remotes = scratch / "remotes"
        build(steps, remotes / OWNER / "fixture.git", env)
        base = remotes.as_uri()
        os.environ.update({"GIT_CONFIG_GLOBAL": env["GIT_CONFIG_GLOBAL"], "GIT_CONFIG_NOSYSTEM": "1",
                           "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": f"url.{base}/.insteadOf",
                           "GIT_CONFIG_VALUE_0": "https://github.com/"})
        tree_mod.tree_facts = fake_tree_facts
        tree_mod.scan_head = fake_scan_head

        dest = sv.clone("fixture", str(scratch / "wd0"), OWNER)
        assert dest, "clone failed"
        commits = sv.history(dest)
        dump("parse_log.json", {"input": SYNTHETIC, "commits": [commit_dict(c) for c in sv.parse_log(SYNTHETIC)]})
        dump("history.json", [commit_dict(c) for c in commits])
        dump("commit_days.json", sv.commit_days(commits))
        dump("stale_branches.json", {
            "a": sv.stale_branches(dest, TAKEN_A),
            "b": sv.stale_branches(dest, TAKEN_B),
            "a_30": sv.stale_branches(dest, TAKEN_A, 30),
        })
        dump("files.json", {
            "ls_tree": sv.ls_tree(dest),
            "ls_tree_src": sv.ls_tree(dest, "src"),
            "readme": sv.file_at_head(dest, "README.md"),
            "absent": sv.file_at_head(dest, "nope.txt"),
            "readme_root": sv.file_at(dest, commits[-1].sha, "README.md"),
            "bad_rev": sv.file_at(dest, "no-such-rev", "README.md"),
        })
        labels = {"months": [sv.month_label(d) for d in ["2026-01-31", "2025-09-01", "2026-12-13"]], "spans": []}
        for first, last, taken in [("2026-01-02", "2026-01-30", TAKEN_A), ("2025-09-01", "2026-10-01", TAKEN_A),
                                   ("2025-09-01", "2026-09-14", TAKEN_A), ("2025-09-01", "2026-09-13", TAKEN_A),
                                   ("2025-09-01", "2026-03-01", TAKEN_A)]:
            labels["spans"].append([first, last, taken.isoformat(), sv.span_label(first, last, taken)])
        dump("labels.json", labels)
        dump("summarize.json", {
            "custom_a": sv.summarize("fixture", commits, IDENT, TAKEN_A, sv.stale_branches(dest, TAKEN_A)),
            "custom_b": sv.summarize("fixture", commits, IDENT, TAKEN_B),
            "default_a": sv.summarize("fixture", commits, {}, TAKEN_A),
            "empty": sv.summarize("none", [], IDENT, TAKEN_A),
            "coauthored_none": sv.coauthored([], IDENT),
        })
        dump("survey.json", {
            "tree_keep": clean(sv.survey("fixture", str(scratch / "wd1"), IDENT, TAKEN_A, OWNER, keep_history=True,
                                         lines_cfg=LINES_CFG)),
            "no_tree": clean(sv.survey("fixture", str(scratch / "wd2"), IDENT, TAKEN_B, OWNER, lines_cfg=LINES_CFG,
                                       with_tree=False)),
            "missing": clean(sv.survey("missing", str(scratch / "wd3"), IDENT, TAKEN_A, OWNER, lines_cfg=LINES_CFG)),
        })
        res = sv.survey_all(["missing", "fixture"], str(scratch / "wd4"), IDENT, TAKEN_B, OWNER,
                            keep_history_for={"fixture"}, workers=2, lines_cfg=LINES_CFG)
        dump("survey_all.json", [[k, clean(v)] for k, v in res.items()])
    finally:
        shutil.rmtree(scratch, onerror=lambda f, p, _e: (os.chmod(p, 0o700), f(p)))
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
