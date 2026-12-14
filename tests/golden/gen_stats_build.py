"""Generate the goldens for tests/stats_build.rs from scripts/build_stats.py (the orchestration layer).

Each case is two files in tests/golden/stats/build/: `<case>.json` ({"kind", "input"}) and `<case>.out.json`,
the Python result as json.dumps(indent=1, ensure_ascii=False) plus a newline. Kinds:

  cache_fields  build_stats.cache_fields(cache)
  charted       build_stats.charted_branches(branches, identity)       (identity null = the default)
  assemble      build_stats.assemble(...) over assets/stats.json's repos and fake fetched blocks
  ensure_log    build_stats.ensure_log(stats, <tmp>/log.json): {"result", "exit", "file"} (file bytes after)
  trial         build_stats.trial_from_clone(<git dir>) over a small repository built with pinned dates
  cli           `python scripts/build_stats.py --mode cache-failed --out <tmp> --cache <tmp> --no-log`:
                {"code", "stdout", "stderr", "file"}, with the out and cache paths replaced by <out> and <cache>
                and the top-level updated_at and taken and provenance.failed_at masked (they follow the clock)

fixture_stats.json is assets/stats.json as the cases saw it (LF); fixture_log.json is assets/log.json. Identities
are fake. Run from the worktree root:  python3 tests/golden/gen_stats_build.py
"""
from __future__ import annotations

import copy
import datetime as dt
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "stats", "build")
sys.path.insert(0, os.path.join(ROOT, "scripts"))

import build_stats as B  # noqa: E402
from data import logsim  # noqa: E402

GIT_ENV = {
    "GIT_AUTHOR_NAME": "Test", "GIT_AUTHOR_EMAIL": "test@example.invalid", "GIT_AUTHOR_DATE": "2026-01-02T03:04:05+00:00",
    "GIT_COMMITTER_NAME": "Test", "GIT_COMMITTER_EMAIL": "test@example.invalid",
    "GIT_COMMITTER_DATE": "2026-01-02T03:04:05+00:00",
}
RUN_ID = "424242"
FAKE_ID = {"login": "fakeuser", "names": ["Pat Example"], "emails": ["pat@example.invalid"],
           "bots": ["helper-bot", "Night Shift"]}
TAKEN = "2026-12-13"
UPDATED_AT = "2026-12-13T17:30:00Z"

CASES: dict = {}


def case(name, kind, inp, out):
    assert name not in CASES, name
    CASES[name] = (kind, inp, out)


def load(path):
    with open(path, encoding="utf-8") as fh:
        return json.load(fh)


# ------------------------------------------------------------------ shared with the Rust test

def apply_patch(obj, patch, today):
    """[[path, value], ...]: set obj[path...] = value; "@today" is today's UTC date."""
    for path, value in patch:
        cur = obj
        for k in path[:-1]:
            cur = cur[k]
        cur[path[-1]] = today if value == "@today" else value
    return obj


def mask(text):
    """The clock's fields, line by line in the indent=1 text."""
    out = []
    for line in text.split("\n"):
        for prefix in (' "updated_at": ', ' "taken": ', '  "failed_at": '):
            if line.startswith(prefix) and line[len(prefix):len(prefix) + 1] == '"':
                line = prefix + '"<masked>"' + ("," if line.endswith(",") else "")
        out.append(line)
    return "\n".join(out)


def write_repo(d, commits):
    """A repository whose history is `commits` ([[path, text | null], ...] each); returns its .git."""
    os.makedirs(d)
    env = dict(os.environ, **GIT_ENV)
    env.pop("GIT_DIR", None)

    def git(*args):
        subprocess.run(["git", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "commit.gpgsign=false",
                        *args], cwd=d, env=env, check=True, capture_output=True)

    git("init", "-q")
    for i, files in enumerate(commits):
        for path, text in files:
            full = os.path.join(d, *path.split("/"))
            if text is None:
                os.remove(full)
                continue
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "wb") as fh:
                fh.write(text.encode("utf-8"))
        git("add", "-A")
        git("commit", "-q", "--no-verify", "--allow-empty", "-m", f"c{i}")
    return os.path.join(d, ".git")


# ------------------------------------------------------------------ cases

def cache_field_cases(stats):
    cases = {
        "empty": {},
        "v1": {"schema": 1, "followers": 3, "stars": 9, "account_since": "2019-01-01",
               "provenance": {"graphql_at": "2026-01-01T00:00:00Z"}, "languages": [{"name": "Rust", "share": 0.5}]},
        "v1_no_schema": {"followers": 3, "repos": []},
        "v2_no_graphql_at": {"schema": 2, "provenance": {"mode": "cache", "failed_at": None}, "followers": 3,
                             "stars": 4, "calendar": {"all": 1}},
        "v2_graphql_at_null": {"schema": 2, "provenance": {"graphql_at": None}, "followers": 3},
        "v2_graphql_at_empty": {"schema": 2, "provenance": {"graphql_at": ""}, "followers": 3},
        "v2_provenance_null": {"schema": 2, "provenance": None, "followers": 3},
        "v2_no_provenance": {"schema": 2, "followers": 3},
        "v2_sparse": {"schema": 2, "provenance": {"graphql_at": "2026-12-01T01:02:03Z"}, "followers": 0,
                      "languages": None, "repo_count": 0, "calendar": None},
        "v2_empty_languages": {"schema": 2, "provenance": {"graphql_at": "2026-12-01T01:02:03Z"}, "languages": [],
                               "stars": 12, "account_since": "2018-05-06", "calendar_total": 1234,
                               "calendar_weeks": [1, 2, 3], "extra": "ignored"},
        "real": stats,
    }
    for name, c in cases.items():
        inp = copy.deepcopy(c)
        case(f"cache_fields_{name}", "cache_fields", {"cache": inp}, B.cache_fields(copy.deepcopy(c)))


def charted_cases():
    branches = [
        {"name": "dep-bump", "author": "dependabot[bot]", "age_days": 40},
        {"name": "actions", "author": "github-actions[bot]"},
        {"name": "claude-wip", "author": "Claude"},
        {"name": "jules", "author": "google-labs-jules[bot]"},
        {"name": "helper", "author": "helper-bot"},
        {"name": "helper-padded", "author": "  helper-bot \t"},
        {"name": "night", "author": "Night Shift"},
        {"name": "bot-padded", "author": "x[bot] "},
        {"name": "bot-inside", "author": "[bot] maker"},
        {"name": "human", "author": "Pat Example", "age_days": 120, "sha": "abc"},
        {"name": "human-unicode", "author": "Zoë Example"},
        {"name": "missing"},
        {"name": "null", "author": None},
        {"name": "empty", "author": ""},
        {"name": "zero", "author": 0},
        {"name": "number", "author": 5},
        {"name": "true", "author": True},
        {"name": "false", "author": False},
    ]
    for ident_name, ident in [("default", None), ("fake", FAKE_ID),
                              ("no_bots_key", {"login": "fakeuser", "names": ["Pat Example"]}),
                              ("empty_bots", {"login": "fakeuser", "bots": []})]:
        case(f"charted_{ident_name}", "charted", {"branches": branches, "identity": ident},
             B.charted_branches(copy.deepcopy(branches), copy.deepcopy(ident)))
    case("charted_none", "charted", {"branches": None, "identity": None}, B.charted_branches(None, None))
    case("charted_empty", "charted", {"branches": [], "identity": FAKE_ID}, B.charted_branches([], FAKE_ID))


def assemble_cases(stats):
    repos = stats["repos"]
    gh_full = {
        "account_since": "2019-03-04", "followers": 17, "stars": 42, "repo_count": 30,
        "calendar_total": 2345, "calendar_weeks": [0, 3, 5, 1], "calendar": stats["calendar"],
        "languages": [{"name": "Rust", "bytes": 1000, "share": 0.625}, {"name": "Python", "bytes": 600, "share": 0.375}],
        "fetched_at": "2026-12-13T17:26:42Z", "graphql_at": "2026-11-01T00:00:00Z",
        "repo_meta": {"Scrapy": {"stars": 3}},
    }
    features = {
        "Rust-sitemap": {"repo": "Rust-sitemap", "kind": "vessel", "aliases": ["rustmapper", "sitemap"], "slot": "vessel"},
        "Scrapy": {"repo": "Scrapy", "kind": "harbour", "slot": "harbour"},
        "game_engine": {"repo": "game_engine", "aliases": ["engine"]},
        "not-a-repo": {"repo": "not-a-repo", "aliases": ["ghost"], "slot": "x"},
    }
    instruments = {"clones": "live", "graphql": "live", "rest": "partial", "pypi": "cache", "releases": "none"}
    trial = {"date": "2026-12-01", "host": "fake-host", "rows": {"ok": 120, "5xx": 3},
             "delta_versions": {"a": 1}, "wall_s": 12.5, "fivexx_rate": 0.025}
    notices = [dict(n) for n in stats["notices"]] + [
        {"repo": "Rust-sitemap", "tag": "v0.2.0", "date": "2026-12", "title": "Café — a notice with no n",
         "url": "", "source": "release"},
    ]
    base = {
        "records_from_stats": [0, len(repos)], "taken": TAKEN, "updated_at": UPDATED_AT, "run_id": "1234",
        "mode": "live", "gh": gh_full, "edition": stats["edition"], "notices": notices,
        "corrections": stats["corrections"], "claims": stats["claims"], "trial": trial, "sources": stats["sources"],
        "unsurveyed": [], "instruments": instruments, "features": features, "failed_at": None,
        "soundings": {"taken": 2, "of": 150},
    }

    def variant(name, **kw):
        inp = copy.deepcopy(base)
        if "records" in kw:
            inp.pop("records_from_stats")
        inp.update(copy.deepcopy(kw))
        snapshot = copy.deepcopy(inp)
        a = copy.deepcopy(inp)
        if "records_from_stats" in a:
            lo, hi = a.pop("records_from_stats")
            recs = copy.deepcopy(repos[lo:hi])
        else:
            recs = a.pop("records")
        out = B.assemble(recs, dt.date.fromisoformat(a["taken"]), a["updated_at"], a["run_id"], a["mode"], a["gh"],
                         a["edition"], a["notices"], a["corrections"], a["claims"], a["trial"], a["sources"],
                         a["unsurveyed"], a["instruments"], a["features"], failed_at=a["failed_at"],
                         soundings=a["soundings"])
        case(f"assemble_{name}", "assemble", snapshot, out)

    variant("full")
    gh_nocal = {k: v for k, v in gh_full.items() if k not in ("calendar", "repo_count", "fetched_at")}
    variant("no_calendar_no_repo_count", gh=gh_nocal,
            unsurveyed=[{"name": "ghost-repo", "reason": "failed"}, {"name": "Another", "reason": "unlisted"}])
    variant("empty_gh", gh={}, features=None, notices=[], trial=None, edition=None, mode="cache",
            failed_at="2026-12-13T00:00:00Z", soundings=None, unsurveyed=[], claims={}, corrections=[],
            instruments={"clones": "none", "graphql": "none", "rest": "none", "pypi": "none", "releases": "none"})
    variant("repo_count_zero_fetched_empty",
            gh=dict(gh_full, repo_count=0, fetched_at="", languages=None, calendar=None),
            features={})
    sub = copy.deepcopy(repos[:5])
    for i, r in enumerate(sub):
        r["aliases"] = [f"old-{i}"] if i % 2 == 0 else []
        r["slot"] = "hero" if i < 3 else None
        if i == 4:
            r.pop("aliases", None)
            r.pop("slot", None)
    first = {r["name"]: {"repo": r["name"], "aliases": [] if i % 2 else ["feat-alias"], "slot": "" if i < 2 else "s"}
             for i, r in enumerate(sub)}
    variant("record_aliases_and_slots", records=sub, features=first)
    tie = copy.deepcopy(repos[:3])
    twin = copy.deepcopy(tie[0])
    tie[1] = dict(copy.deepcopy(tie[0]), name="alpha-twin")
    twin["name"] = "Zeta-twin"
    tie.append(twin)
    variant("ties_by_name", records=tie, features=None,
            gh=dict(gh_full, calendar=None, repo_count=None))
    variant("last_ten", records_from_stats=[12, len(repos)], mode="cache",
            notices=[{"n": 99, "title": "kept order", "tag": "N1"}, {"title": "second"}],
            unsurveyed=[{"name": "u1"}], gh=dict(gh_full, repo_count=None))
    variant("one_repo", records_from_stats=[1, 2], features={"Scrapy": {"repo": "Scrapy", "aliases": ["harbour"]}})


def ensure_log_cases(real_log_text):
    st = {"taken": TAKEN, "edition": {"version": "0.1.3"}}
    computed = logsim.default_log("0.1.3", "2026-11-20")
    cases = [
        ("no_log", st, None),
        ("no_log_no_edition", {"taken": "2026-11-30", "edition": None}, None),
        ("no_log_edition_no_version", {"taken": "2026-11-30", "edition": {"project": "x"}}, None),
        ("measured", st, json.dumps({"schema": 2, "measured": True, "date": "2026-01-01", "note": "café"},
                                    ensure_ascii=False) + "\n"),
        ("measured_schema_1", st, '{"schema": 1, "measured": true, "date": "2026-02-03"}\n'),
        ("unmeasured_machine", st, json.dumps({"schema": 2, "measured": False, "date": "2026-10-01",
                                               "machine": {"cores": 4, "host": "fake-host"}}, indent=2)),
        ("unmeasured_cores_null", st, '{"schema": 2, "machine": {"cores": null}}'),
        ("unmeasured_machine_null", st, '{"schema": 2, "machine": null, "date": ""}'),
        ("equal_to_default", st, json.dumps(computed, separators=(",", ":"))),
        ("real_log", st, real_log_text),
        ("real_log_new_version", {"taken": TAKEN, "edition": {"version": "0.2.0"}}, real_log_text),
        ("bad_json", st, "{not json"),
        ("json_null", st, "null"),
        ("json_list", st, "[]"),
        ("empty_file", st, ""),
    ]
    with tempfile.TemporaryDirectory() as tmp:
        for i, (name, stats, existing) in enumerate(cases):
            path = os.path.join(tmp, f"log{i}.json")
            if existing is not None:
                with open(path, "w", encoding="utf-8", newline="\n") as fh:
                    fh.write(existing)
            res = {"result": None, "exit": None, "file": None}
            try:
                res["result"] = B.ensure_log(copy.deepcopy(stats), path)
            except SystemExit as exc:
                res["exit"] = str(exc)
            if os.path.exists(path):
                with open(path, encoding="utf-8", newline="") as fh:
                    res["file"] = fh.read()
            case(f"ensure_log_{name}", "ensure_log", {"stats": stats, "existing": existing}, res)


def trial_cases():
    full = {"date": "2026-12-01", "host": "fake-host", "rows": {"ok": 120, "5xx": 3, "nested": {"a": [1, 2]}},
            "delta_versions": {"a": 1, "b": "x"}, "wall_s": 12.5, "fivexx_rate": 0.025, "extra": True}
    runs = [
        ("no_exports", [[["README.md", "hello\n"]]]),
        ("only_other_files", [[["exports/run-latest.json", json.dumps(full)], ["exports/notes.txt", "x"],
                               ["exports/sub/run-2027-01-01.json", json.dumps(full)],
                               ["exports/run-2026-12-31.json.bak", json.dumps(full)],
                               ["other/exports/run-2026-12-30.json", json.dumps(full)]]]),
        ("several_runs", [
            [["exports/run-2026-11-01.json", json.dumps(dict(full, date="2026-11-01", wall_s=1.0))]],
            [["exports/run-2026-12-01.json", json.dumps(full)],
             ["exports/run-2026-02-30.json", json.dumps(dict(full, date="bogus"))],
             ["exports/run-latest.json", "{}"],
             ["exports/sub/run-2027-01-01.json", json.dumps(dict(full, host="sub"))]],
        ]),
        ("newest_removed", [
            [["exports/run-2026-11-01.json", json.dumps(dict(full, host="older"))],
             ["exports/run-2026-12-05.json", json.dumps(dict(full, host="newer"))]],
            [["exports/run-2026-12-05.json", None]],
        ]),
        ("bad_json", [[["exports/run-2026-11-01.json", json.dumps(full)], ["exports/run-2026-12-01.json", "{oops"]]]),
        ("empty_file", [[["exports/run-2026-12-01.json", ""]]]),
        ("json_list", [[["exports/run-2026-12-01.json", "[1, 2]"]]]),
        ("json_string", [[["exports/run-2026-12-01.json", '"rows"']]]),
        ("no_rows", [[["exports/run-2026-12-01.json", json.dumps({"date": "2026-12-01", "host": "h", "wall_s": 3})]]]),
        ("rows_null", [[["exports/run-2026-12-02.json", json.dumps({"rows": None, "host": None})]]]),
        ("missing_date", [[["exports/run-2026-12-03.json", json.dumps({"rows": {"a": 1}})]]]),
        ("empty_date", [[["exports/run-2026-12-04.json", json.dumps({"date": "", "rows": {"a": 1}, "wall_s": 0})]]]),
        ("string_floats", [[["exports/run-2026-12-05.json",
                             json.dumps({"date": "2026-12-05", "host": "pi", "rows": {"ok": 1}, "wall_s": "12.5",
                                         "fivexx_rate": " 0.25\n", "delta_versions": None})]]]),
        ("int_and_exp_floats", [[["exports/run-2026-12-06.json",
                                  json.dumps({"rows": {}, "wall_s": 3, "fivexx_rate": "1e-3"})]]]),
        ("bool_floats", [[["exports/run-2026-12-07.json",
                           json.dumps({"rows": [1], "wall_s": True, "fivexx_rate": False, "host": "café ☃"},
                                      ensure_ascii=False)]]]),
        ("zero_strings", [[["exports/run-2026-12-08.json",
                            json.dumps({"rows": {"a": 0}, "wall_s": "0", "fivexx_rate": "0.0", "date": None})]]]),
    ]
    case("trial_no_git_dir", "trial", {"commits": None}, B.trial_from_clone(None))
    with tempfile.TemporaryDirectory() as tmp:
        for name, commits in runs:
            git_dir = write_repo(os.path.join(tmp, name), commits)
            case(f"trial_{name}", "trial", {"commits": commits}, B.trial_from_clone(git_dir))


def cli_cases():
    today = dt.datetime.now(dt.timezone.utc).date().isoformat()
    cases = [
        ("restamp_real", {"from_stats": True, "patch": [[["taken"], "@today"]]}),
        ("restamp_real_failed_before", {"from_stats": True, "patch": [
            [["taken"], "@today"], [["provenance", "mode"], "cache"],
            [["provenance", "failed_at"], "2026-12-01T00:00:00Z"], [["run_id"], "old"]]}),
        ("v1_cache", {"json": {"schema": 1, "followers": 3, "repos": [{"name": "a"}]}}),
        ("empty_cache", {"json": {}}),
        ("missing_cache", {"missing": True}),
        ("invalid_v2", {"from_stats": True, "patch": [
            [["taken"], "not-a-date"], [["commits"], 0], [["repos", 0, "hours"], [1, 2]],
            [["provenance", "instruments", "graphql"], "bogus"]]}),
        ("invalid_v2_small", {"json": {"schema": 2, "taken": "nope", "provenance": {"mode": "live"}, "repos": []}}),
        ("bad_json", {"text": '{"schema": 2,,}'}),
    ]
    stats = load(os.path.join(OUT, "fixture_stats.json"))
    env = {k: v for k, v in os.environ.items() if k not in ("GITHUB_TOKEN", "GH_TOKEN")}
    env.update(GITHUB_RUN_ID=RUN_ID, PYTHONIOENCODING="utf-8")
    with tempfile.TemporaryDirectory() as tmp:
        for i, (name, spec) in enumerate(cases):
            cache = os.path.join(tmp, f"cache{i}.json")
            out = os.path.join(tmp, f"out{i}", "stats.json")
            if "from_stats" in spec:
                text = json.dumps(apply_patch(copy.deepcopy(stats), spec["patch"], today), indent=1,
                                  ensure_ascii=False) + "\n"
            elif "json" in spec:
                text = json.dumps(spec["json"]) + "\n"
            else:
                text = spec.get("text")
            if text is not None:
                with open(cache, "w", encoding="utf-8", newline="\n") as fh:
                    fh.write(text)
            r = subprocess.run([sys.executable, os.path.join("scripts", "build_stats.py"), "--mode", "cache-failed",
                                "--out", out, "--cache", cache, "--no-log"],
                               cwd=ROOT, env=env, capture_output=True)
            stdout = r.stdout.decode("utf-8").replace(out, "<out>")
            stderr = r.stderr.decode("utf-8").replace(cache, "<cache>")
            assert "Traceback" not in stderr, (name, stderr)
            file = None
            if os.path.exists(out):
                with open(out, encoding="utf-8", newline="") as fh:
                    file = mask(fh.read())
            case(f"cli_{name}", "cli", spec, {"code": r.returncode, "stdout": stdout, "stderr": stderr, "file": file})


def main():
    os.makedirs(OUT, exist_ok=True)
    for f in os.listdir(OUT):
        if f.endswith(".json"):
            os.remove(os.path.join(OUT, f))
    with open(os.path.join(ROOT, "assets", "stats.json"), encoding="utf-8") as fh:
        stats_text = fh.read().replace("\r\n", "\n")
    with open(os.path.join(ROOT, "assets", "log.json"), encoding="utf-8") as fh:
        log_text = fh.read().replace("\r\n", "\n")
    for name, text in (("fixture_stats.json", stats_text), ("fixture_log.json", log_text)):
        with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
    stats = json.loads(stats_text)

    cache_field_cases(stats)
    charted_cases()
    assemble_cases(stats)
    ensure_log_cases(log_text)
    trial_cases()
    cli_cases()

    for name, (kind, inp, out) in CASES.items():
        if kind == "cache_fields" and name == "cache_fields_real":
            inp = {"cache_fixture": "fixture_stats.json"}
        if kind == "ensure_log" and inp["existing"] == log_text:
            inp = dict(inp, existing=None, existing_fixture="fixture_log.json")
        with open(os.path.join(OUT, name + ".json"), "w", encoding="utf-8", newline="\n") as fh:
            json.dump({"kind": kind, "input": inp}, fh, ensure_ascii=False)
            fh.write("\n")
        with open(os.path.join(OUT, name + ".out.json"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(CASES)} cases in {os.path.relpath(OUT, ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
