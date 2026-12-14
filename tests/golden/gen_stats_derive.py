"""Generate the goldens for tests/stats_derive.rs from scripts/data/derive.py.

Each case is two files in tests/golden/stats/derive/: `<case>.json` ({"kind", "input"}) and
`<case>.out.json`, the Python result as json.dumps(indent=1, ensure_ascii=False) plus a newline.
The inputs start from assets/stats.json (repos and calendar) and add seeded synthetic fleets for
the edge cases. Identities are fake.

usage: python tests/golden/gen_stats_derive.py
"""
import datetime as dt
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "stats", "derive")
sys.path.insert(0, os.path.join(ROOT, "scripts"))

from data import derive as D  # noqa: E402
from data.survey import Commit, WEEKS, week_start, week_starts  # noqa: E402

FAKE_ID = {"login": "fakeuser", "names": ["Pat Example", "P. Example"],
           "emails": ["pat@example.invalid"], "bots": ["helper-bot"]}
LANGS = ["Rust", "Python", "JavaScript", "Markdown", "JSON", "Go", "CSS", "HTML"]
AGENTS = ["Claude", "google-labs-jules[bot]", "dependabot[bot]", "github-actions[bot]", "renovate[bot]",
          "copilot-swe-agent[bot]", "snyk-bot"]
CO = ["Claude Opus 5.5", "Claude Haiku 5.5", "Helper Model", "A. Person"]

CASES = {}


def case(name, kind, inp, out):
    CASES[name] = (kind, inp, out)


def weeks_of(days, taken):
    starts = week_starts(taken)
    idx = {s: i for i, s in enumerate(starts)}
    w = [0] * WEEKS
    for d in days:
        i = idx.get(week_start(dt.date.fromisoformat(d["d"])))
        if i is not None:
            w[i] += d["n"]
    return w


def repo(rng, name, taken, dates, *, lang=None, tests=None, sparse=False):
    """A survey-shaped record over the given commit-day dates."""
    days = [{"d": d.isoformat(), "h": rng.randrange(24), "n": rng.randint(1, 30)} for d in sorted(set(dates))]
    commits = sum(d["n"] for d in days)
    r = {"name": name, "commits": commits, "merges": rng.randint(0, commits // 3 + 1)}
    if not sparse:
        k = rng.randint(0, commits)
        names = {}
        for c in rng.sample(CO, rng.randint(0, len(CO))):
            names[c] = rng.randint(0, 9)
        r["coauthored"] = {"count": k, "share": round(k / commits, 3) if commits else 0.0,
                           "agent": rng.randint(0, k), "names": names}
        r["all_hands"] = commits
        r["others"] = [{"name": a, "commits": rng.randint(0, 40), "bot": rng.random() < 0.8}
                       for a in rng.sample(AGENTS, rng.randint(0, 4))]
        r["others"].append({"name": "Some Human", "commits": 3, "bot": False})
    if days:
        r["first"], r["last"] = days[0]["d"], days[-1]["d"]
    if not sparse:
        hours, weekdays = [0] * 24, [0] * 7
        for d in days:
            hours[d["h"]] += 1
            weekdays[dt.date.fromisoformat(d["d"]).weekday()] += 1
        r["hours"], r["weekdays"] = hours, weekdays
        r["weeks"] = weeks_of(days, taken)
        r["tz_offsets"] = {o: rng.randint(0, 50) for o in rng.sample(["-0500", "-0400", "+0000", "+0100", "+0530"],
                                                                     rng.randint(0, 3))}
    r["days"] = days
    if lang is not False:
        langs = rng.sample(LANGS, rng.randint(1, 4)) if lang is None else [lang]
        r["lines"] = {l: rng.randint(1, 5000) for l in langs}
    if tests is not None:
        r["test_functions"] = tests
    elif not sparse:
        r["test_functions"] = rng.choice([0, 0, 3, 120])
    return r


def span(rng, taken, back, ahead, k):
    return [taken + dt.timedelta(days=rng.randint(-back, ahead)) for _ in range(k)]


def run_derive(name, repos, taken, calendar=None, sweep_min=5, with_calendar_key=True):
    inp = {"repos": repos, "taken": taken.isoformat(), "sweep_min": sweep_min}
    if with_calendar_key:
        inp["calendar"] = calendar
    case(name, "derive", inp, D.derive(repos, taken, calendar, sweep_min))


def main():
    with open(os.path.join(ROOT, "assets", "stats.json"), encoding="utf-8") as fh:
        stats = json.load(fh)
    real, cal = stats["repos"], stats["calendar"]
    taken = dt.date.fromisoformat(stats["taken"])

    # the real fleet
    run_derive("real", real, taken, cal)
    run_derive("real_no_calendar", real, taken, None, with_calendar_key=False)
    run_derive("real_sweep_min_2", real, taken, cal, sweep_min=2)
    run_derive("real_sweep_min_30", real[:8], taken, cal, sweep_min=30)
    run_derive("real_taken_later", real, dt.date(2027, 6, 1), cal)
    run_derive("real_taken_earlier", real[8:16], dt.date(2026, 3, 4), cal)
    run_derive("real_first_five", real[:5], taken, cal)
    bad_cal = dict(cal, commits_by_repo={k: v * 3 + 7 for k, v in cal["commits_by_repo"].items()})
    run_derive("real_calendar_mismatch", real, taken, bad_cal)
    run_derive("real_calendar_not_dict", real[16:], taken, ["not", "a", "dict"])
    run_derive("real_calendar_null_repos", real[:4], taken, {"from": "x", "commits_by_repo": None})

    # empty and tiny fleets
    run_derive("empty", [], taken)
    run_derive("empty_calendar", [], taken, {"from": "2025-12-15", "to": "2026-12-13", "commits_by_repo": {}})
    rng = random.Random(7)
    one = [repo(rng, "solo", taken, span(rng, taken, 500, 0, 40), lang="Rust", tests=0)]
    run_derive("single_repo", one, taken, {"from": "a", "to": "b", "commits_by_repo": {"solo": 3}})
    run_derive("single_repo_no_days", [{"name": "bare"}], taken)

    # dormant fleet: nothing in the last 90 days, test_functions 0 on non-counted languages
    rng = random.Random(11)
    dormant = [repo(rng, f"old{i}", taken, span(rng, taken, 700, -91, 25), lang=l, tests=0)
               for i, l in enumerate(["Go", "Markdown", "Python", "Rust", False])]
    run_derive("dormant", dormant, taken)

    # sweep days exactly at the threshold: 9 repos -> threshold 3
    rng = random.Random(13)
    base = [repo(rng, f"r{i}", taken, span(rng, taken, 300, 0, 12)) for i in range(9)]
    for i, r in enumerate(base):
        extra = []
        if i < 3:
            extra.append({"d": "2026-11-02", "h": 3, "n": 9})          # 3 repos: a sweep
        if 3 <= i < 5:
            extra.append({"d": "2026-11-03", "h": 4, "n": 5})          # 2 repos: not one
        if i < 6:
            extra.append({"d": "2026-12-01", "h": 23, "n": 2})         # 6 repos: a sweep
        have = {d["d"] for d in r["days"]}
        r["days"] = sorted(r["days"] + [e for e in extra if e["d"] not in have], key=lambda d: d["d"])
        r["weeks"] = weeks_of(r["days"], taken)
    run_derive("sweep_at_threshold", base, taken)
    run_derive("sweep_at_threshold_min_6", base, taken, sweep_min=6)

    # too few days for variation, both years
    rng = random.Random(17)
    few = [repo(rng, f"few{i}", taken, span(rng, taken, 700, 0, 8)) for i in range(4)]
    run_derive("variation_few_days", few, taken)

    # ties: identical weeks across repos (hw/lw/slack/cause ties)
    rng = random.Random(19)
    tied = []
    dates = [taken - dt.timedelta(days=7 * k) for k in range(0, 40, 3)]
    for nm in ["beta", "alpha", "gamma"]:
        r = repo(rng, nm, taken, dates, sparse=True)
        for d in r["days"]:
            d["n"], d["h"] = 4, 9
        r["weeks"] = weeks_of(r["days"], taken)
        tied.append(r)
    run_derive("ties", tied, taken)

    # future-dated commit days and a duplicate repo name
    rng = random.Random(23)
    fut = [repo(rng, "ahead", taken, span(rng, taken, 30, 40, 20)),
           repo(rng, "dup", taken, span(rng, taken, 200, 0, 10)),
           repo(rng, "dup", taken, span(rng, taken, 200, 0, 10))]
    run_derive("future_and_duplicates", fut, taken)

    # seeded random fleets
    for seed in range(8):
        rng = random.Random(1000 + seed)
        n = rng.randint(1, 16)
        t = taken + dt.timedelta(days=rng.randint(-400, 30))
        fleet = [repo(rng, f"repo-{seed}-{i}", t, span(rng, t, rng.choice([60, 400, 900]), 2, rng.randint(0, 60)),
                      sparse=rng.random() < 0.2) for i in range(n)]
        by_repo = {r["name"]: rng.randint(0, 400) for r in fleet if rng.random() < 0.8}
        calendar = {"from": "2025-01-01", "to": t.isoformat(), "commits_by_repo": by_repo} if seed % 2 else None
        run_derive(f"random_{seed}", fleet, t, calendar, sweep_min=rng.choice([2, 3, 5, 8]))

    # tide on its own over short week lists (win < 4, even-length medians)
    rng = random.Random(29)
    for k in [1, 2, 3, 4, 5, 6, 9]:
        starts = week_starts(taken, k)
        weeks = []
        for s in starts:
            n = rng.choice([0, 1, 2, 5, 5, 8])
            reps = {}
            if n:
                reps = {"tA": n - n // 2, "tB": n // 2} if n > 1 else {"tA": 1}
            weeks.append({"start": s.isoformat(), "n": n, "days": 1, "sweep": rng.randint(0, n), "repos": reps})
        repos = [{"name": "tA", "days": [{"d": w["start"], "h": 1, "n": 1} for w in weeks]},
                 {"name": "tB", "days": []}]
        case(f"tide_{k}_weeks", "tide", {"weeks": weeks, "repos": repos}, D.tide(weeks, repos))

    # variation with a lower bar
    rng = random.Random(31)
    vr = [repo(rng, f"v{i}", taken, span(rng, taken, 729, 0, 30)) for i in range(3)]
    for md in [1, 45, 60]:
        case(f"variation_min_{md}", "variation", {"repos": vr, "taken": taken.isoformat(), "min_days": md},
             D.variation(vr, taken, md))

    # small functions
    units = {
        "sweep_threshold": [[n, m, D.sweep_threshold(n, m)] for n in [0, 1, 2, 3, 5, 6, 7, 14, 15, 16, 22, 40]
                            for m in [1, 2, 5, 9]],
        "circ_diff": [[a, b, D.circ_diff(a, b)] for a in range(0, 24, 5) for b in range(0, 24, 7)],
        "consecutive_run": [],
    }
    rng = random.Random(37)
    for _ in range(12):
        ds = [taken - dt.timedelta(days=rng.randint(0, 40)) for _ in range(rng.randint(0, 25))]
        lo = taken - dt.timedelta(days=rng.randint(0, 40))
        hi = lo + dt.timedelta(days=rng.randint(0, 6))
        units["consecutive_run"].append([[d.isoformat() for d in ds], lo.isoformat(), hi.isoformat(),
                                         D.consecutive_run(ds, lo, hi)])
    case("units", "units", {}, units)

    # corrections
    def commit(sha, when, name, email, subject, parents=1, co=()):
        return {"sha": sha, "when": when, "name": name, "email": email, "subject": subject,
                "parents": parents, "co_authors": list(co)}

    raw = [
        commit("a1", "2026-01-01T00:30:00+05:00", "Pat Example", "x@example.invalid", "  New year fix  "),
        commit("a2", "2025-12-31T21:00:00-05:00", "Someone", "pat@example.invalid", "Late fix\t"),
        commit("a3", "2025-12-31T23:59:59-08:00", "P. Example", "y@example.invalid", "Merge branch 'x'", parents=2),
        commit("a4", "2026-03-02T10:00:00+00:00", "helper-bot", "bot@example.invalid", "Bot commit"),
        commit("a5", "2026-03-02T10:00:00Z", "dependabot[bot]", "dep@example.invalid", "Bump x"),
        commit("a6", "2026-03-02T12:00:00+02:00", "Pat Example", "x@example.invalid", "Same instant as a7"),
        commit("a7", "2026-03-02T10:00:00+00:00", "pat example", "x@example.invalid", "Same instant as a6",
               co=["Claude Opus 5.5 <noreply@example.invalid>"]),
        commit("a8", "2026-05-05T08:00:00-04:00", "Other", "77+fakeuser@users.noreply.github.com",
               "\x1c Unicode subject: café — 日本 " + "x" * 130),
        commit("a9", "2024-07-01T12:00:00+01:00", "Stranger", "s@example.invalid", "Not mine"),
        commit("a10", "2024-07-01T09:00:00-03:00", "Pat Example", "x@example.invalid", "Old one", parents=3),
        commit("a11", "2026-03-02T09:59:59+00:00", "PAT EXAMPLE", "x@example.invalid", ""),
    ]
    for nm, ident in [("corrections_fake_identity", FAKE_ID), ("corrections_default_identity", None),
                      ("corrections_empty_identity", {})]:
        commits = list(raw)
        if ident is None or ident == {}:
            commits += [commit("b1", "2026-02-02T02:02:02+09:00", "Ben Russell", "b@example.invalid", " Mine "),
                        commit("b2", "2025-02-02T02:02:02-09:00", "Benjamin Russell", "c@example.invalid", "Also")]
        objs = [Commit(c["sha"], dt.datetime.fromisoformat(c["when"]), c["name"], c["email"], c["subject"],
                       c["parents"], tuple(c["co_authors"])) for c in commits]
        case(nm, "corrections", {"commits": commits, "identity": ident}, D.corrections(objs, ident))
    case("corrections_none", "corrections", {"commits": [], "identity": FAKE_ID}, D.corrections([], FAKE_ID))

    # unsurveyed
    for nm, known, surveyed, failed in [
        ("unsurveyed_mixed", ["zeta", "Alpha", "beta", "gamma", "delta"], ["beta", "zeta"], ["gamma", "beta", "omega"]),
        ("unsurveyed_none", ["a", "b"], ["a", "b"], []),
        ("unsurveyed_real", [r["name"] for r in real] + ["ghost-repo", "Another"], [r["name"] for r in real[3:]],
         [real[0]["name"], "failed-only"]),
    ]:
        case(nm, "unsurveyed", {"known": known, "surveyed": surveyed, "failed": failed},
             D.unsurveyed(known, surveyed, failed))

    os.makedirs(OUT, exist_ok=True)
    for f in os.listdir(OUT):
        if f.endswith(".json"):
            os.remove(os.path.join(OUT, f))
    for name, (kind, inp, out) in CASES.items():
        with open(os.path.join(OUT, name + ".json"), "w", encoding="utf-8", newline="\n") as fh:
            json.dump({"kind": kind, "input": inp}, fh, ensure_ascii=False)
            fh.write("\n")
        with open(os.path.join(OUT, name + ".out.json"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(CASES)} cases in {os.path.relpath(OUT, ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
