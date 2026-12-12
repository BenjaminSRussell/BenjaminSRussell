#!/usr/bin/env python3
"""Golden fixtures for the Rust README generator: the ORIGINAL scripts/render_readme.py run over the real
chart.toml / stats.json / README and many deterministic mutations of them. The Rust test (tests/readme_parity.rs)
requires byte-identical output (or an error where Python raises).

    PYTHONUTF8=1 python tests/golden/gen_readme_golden.py        # rewrites tests/golden/readme_cases.json
"""
from __future__ import annotations

import copy
import json
import os
import random
import sys
import tomllib

NL = chr(10)
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
sys.dont_write_bytecode = True

import render_readme as R  # noqa: E402

with open(os.path.join(ROOT, "chart.toml"), "rb") as fh:
    CFG0 = tomllib.load(fh)
with open(os.path.join(ROOT, "assets", "stats.json"), encoding="utf-8") as fh:
    STATS0 = json.load(fh)
with open(os.path.join(ROOT, "README.md"), encoding="utf-8") as fh:
    README0 = fh.read()

# a README with every block kind, bare pictures to migrate, and every inline figure key
ALL_KEYS = ["commits", "all_hands", "calendar_total", "repo_count", "chart_no", "followers", "stars", "account_since",
            "taken", "taken_time", "updated_at", "edition_version", "edition_date", "edition_project", "notices_n",
            "name", "login", "release", "edition", "no_such_key"]
INLINE = " ".join(f"{k}=<!-- n:{k} -->old<!-- /n -->" for k in ALL_KEYS)
BARE = "\n".join(
    f'<picture>\n<source srcset="https://x/assets/v9/{s}-night.svg">\n<img src="https://x/assets/v9/{s}-day.svg" alt="x">\n</picture>\n'
    for s in ("log", "instruments"))
FULL = f"""<!-- head -->
<a name="top"></a>
{BARE}
<!-- picture:hero:start -->
stale
<!-- picture:hero:end -->
<!-- picture:soundings:start -->
<!-- picture:soundings:end -->
<!-- picture:approaches:start -->
<!-- picture:approaches:end -->
<!-- picture:footer:start — note kept -->
<!-- picture:footer:end -->
<!-- picture:mystery:start -->
<!-- picture:mystery:end -->
<p><!-- position:start — a note -->
<!-- position:end -->
<!-- contact:start -->
<!-- contact:end --></p>
<!-- figures:start -->x<!-- figures:end -->
<!-- instruments:start -->x<!-- instruments:end -->
<!-- facts:Scrapy:start -->
<!-- facts:Scrapy:end -->
<!-- facts:Rust-sitemap:start -->
<!-- facts:Rust-sitemap:end -->
<!-- facts:ideal-url-organizer:start -->
<!-- facts:ideal-url-organizer:end -->
<!-- facts:nope:start -->
<!-- facts:nope:end -->
<!-- notices:start -->
<!-- notices:end -->
<!-- survey:start -->
<!-- survey:end -->
<!-- license:start -->
<!-- license:end -->
<!-- log_lede:start -->
<!-- log_lede:end -->
{INLINE}
"""

def _lookback(pad):
    """A bare <picture> exactly `pad + 18` characters after the text `picture:log:start` (the script looks back 80)."""
    block = "\n".join(['<picture>', '<source srcset="https://x/assets/v9/log-night.svg">',
                       '<img src="https://x/assets/v9/log-day.svg" alt="x">', '</picture>', ''])
    return "picture:log:start" + "-" * pad + "\n" + block


READMES = {"lookback80": _lookback(62), "lookback79": _lookback(61), "lookback81": _lookback(63), "real": README0, "full": FULL, "empty": "no markers here\n", "unicode": "é — <!-- n:name -->x<!-- /n --> ñ\n"}


def run(readme, cfg, stats, sheet_alts=True):
    warnings: list[str] = []
    try:
        out = R.main(readme, cfg, stats, root=ROOT, use_sheet_alts=sheet_alts, warnings=warnings)
        return {"out": out, "warnings": warnings}
    except Exception as exc:  # noqa: BLE001 — a Python exception is a recorded outcome
        return {"error": type(exc).__name__}


WEIRD = [None, 0, "", "abc", 12.5, "2024-10", "2024-13", "2026-02-30T01:02:03Z", True, [], {}, 7, -3, "  9 ", 1e21, 0.004, "٣"]
TOP_KEYS = ["repos", "repo_count", "followers", "stars", "commits", "all_hands", "calendar_total", "account_since", "taken",
            "updated_at", "edition", "notices", "provenance", "coauthored_total", "agent_authored", "sweeps", "sweep_dates",
            "weeks", "tide", "claims", "first_commit", "login", "since", "updated", "commits_surveyed"]
REPO_KEYS = ["days", "manifest", "ci", "lines", "main_language", "test_functions", "workflows", "last_ns", "name", "aliases",
             "commits", "active", "archived", "first", "last", "commit_days"]
CI_FORMS = ["success", "failure", "cancelled", "timed_out", "skipped", "neutral", "action_required", "weird_thing",
            {"conclusion": "success", "date": "2026-10-07T01:02:03Z"}, {"conclusion": "failure", "at": "2026-01-02", "stale": True},
            {"conclusion": "SUCCESS", "run_at": "2025-12-31"}, {"conclusion": ""}, {"conclusion": "success", "updated_at": "2026-02-30"}]
MANIFESTS = [["tokio", "serde_derive", "tokio-macros", "a", "b", "c", "d"], {"deps": [{"name": "x"}, "y", None, 0]},
             {"names": ["psycopg2-binary", "Redis"]}, {"top": ["deltalake"]}, [], "str", {}, [{"name": None}]]
LINES = [{"Rust": 16234, "Python": 12, "total": 99999}, {"by_language": {"Go": 950, "C": 950}}, {"Rust": 0}, {"Rust": 1_200_000},
         {"Rust": 1500, "Go": 2500}, {}, [], {"X": 1_050_000}, {"Y": 999_999}, {"Z": 2500}, {"Q": 3500}, {"A": 500, "B": 1000}]
AGENTS = [{"total": 297, "names": {"Claude Sonnet 5": 200, "google-labs-jules[bot]": 97}}, {"total": 1, "names": ["Claude"]},
          {"total": 5, "names": {}}, {"total": 0}, {"total": 3, "names": ["copilot-swe-agent", "devin-ai-integration", "x[bot]", ""]},
          {"total": "9"}, {"total": 2, "names": {"a": 1.5, "b": "x", "c": 3}}, {"total": 4, "names": ["Claude", "claude-3", "Claude Opus"]}]
SHARES = [0, 0.004, 0.5, 3, 0.031, 1, 100, None, "x", 0.0049, 0.005, 1.5, -0.2, 0.994, 0.996]


def mutate_stats(rng: random.Random, stats: dict) -> None:
    kind = rng.choice(["quiet", "ties", "top_del", "top_set", "repo", "weeks", "tide", "agents", "share", "sweeps", "prov", "edition", "ci",
                       "manifest", "lines", "notices", "log_claims", "repo_count"])
    repos = stats.get("repos") if isinstance(stats.get("repos"), list) else []
    if kind == "quiet":
        months = ["2025-10", "2025-11", "2025-12", "2026-01", "2026-02", "2026-03", "2026-04", "2026-05", "2026-06", "2026-07"]
        i = rng.randint(0, 5)
        quiet = set(months[i:i + rng.randint(2, 5)])
        keep_one = rng.choice(sorted(quiet))
        kept = set()
        for r in repos:
            if isinstance(r, dict) and isinstance(r.get("days"), list):
                out = []
                for d in r["days"]:
                    mo = str(d.get("d", ""))[:7] if isinstance(d, dict) else ""
                    if mo in quiet:
                        if mo == keep_one and mo not in kept and rng.random() < 0.7:
                            kept.add(mo)
                            out.append(d)
                        elif rng.random() < 0.05:
                            out.append(d)
                    else:
                        out.append(d)
                r["days"] = out
    elif kind == "ties":
        wk = stats.get("weeks")
        if isinstance(wk, list) and len(wk) > 4:
            v = rng.choice([0, 1, 5])
            for w in wk:
                if isinstance(w, dict):
                    w["n"] = v
            stats["tide"] = {"hw": {}, "lw": {}, "slack": {}, "median": None}
            if rng.random() < 0.7:
                wk[rng.randint(0, len(wk) - 1)]["start"] = rng.choice(["x", "2026-xx-01", "2026-00-01"])
    elif kind == "top_del":
        stats.pop(rng.choice(TOP_KEYS), None)
    elif kind == "top_set":
        stats[rng.choice(TOP_KEYS)] = copy.deepcopy(rng.choice(WEIRD))
    elif kind == "repo" and repos:
        r = rng.choice(repos)
        if isinstance(r, dict):
            if rng.random() < 0.5:
                r.pop(rng.choice(REPO_KEYS), None)
            else:
                r[rng.choice(REPO_KEYS)] = copy.deepcopy(rng.choice(WEIRD))
    elif kind == "weeks":
        wk = stats.get("weeks")
        if isinstance(wk, list) and wk:
            op = rng.choice(["short", "drop_n", "str_n", "drop_start", "bad_start", "one"])
            if op == "short":
                stats["weeks"] = wk[: rng.randint(0, 3)]
            elif op == "drop_n":
                rng.choice(wk).pop("n", None)
            elif op == "str_n":
                rng.choice(wk)["n"] = rng.choice(["12", "x", None, 3.7, ""])
            elif op == "drop_start":
                rng.choice(wk).pop("start", None)
            elif op == "bad_start":
                rng.choice(wk)["start"] = rng.choice(["2026-02", "x", "2026-00-10", "2026-13-01", "20261010"])
            else:
                stats["weeks"] = wk[:2]
    elif kind == "tide":
        t = stats.setdefault("tide", {})
        if not isinstance(t, dict):
            return
        starts = [w.get("start") for w in stats.get("weeks", []) if isinstance(w, dict)]
        pick = lambda: rng.choice(starts + ["nope", None]) if starts else "nope"  # noqa: E731
        t["hw"] = rng.choice([{}, {"start": pick()}, {"start": pick(), "n": rng.choice([5, "7", 9.9, None])},
                              {"cause": rng.choice(["Scrapy", "Rust-sitemap", "game_engine", "mlx_Qwen_data_entry", "nope", "Data_science_dev"])},
                              {"cause": "go_go_go", "cause_days": 4}])
        t["lw"] = rng.choice([{}, {"start": pick()}, {"start": pick(), "n": rng.choice([0, "3"])}])
        t["slack"] = rng.choice([{}, {"start": pick(), "end": pick()}, {"start": pick(), "month": rng.choice(["2026-02", "2026-00", "x", "2026-13", "2026-1", None])},
                                 {"month": "2025-09"}])
        t["median"] = rng.choice([None, 3, 4.6, "5", "x"])
    elif kind == "agents":
        stats["agent_authored"] = copy.deepcopy(rng.choice(AGENTS))
    elif kind == "share":
        stats.setdefault("coauthored_total", {})
        if isinstance(stats["coauthored_total"], dict):
            stats["coauthored_total"]["agent_share"] = rng.choice(SHARES)
    elif kind == "sweeps":
        forms = [["2026-10-01", "2026-10-02", "2026-10-03", "2026-10-07"], [{"date": "2025-11-09"}, {"date": "2025-11-10"}, {"d": "2025-12-31"}, {"d": "2026-01-01"}],
                 [], ["2026-02-28", "2026-03-01", "2026-03-02"], [None, "", "junk", "2026-05-05T01:02:03Z"], ["2026-02-30"], [{"date": "2026-01-01"}, "2026-01-02", "2026-01-04", "2026-01-05", "2026-01-06"]]
        if rng.random() < 0.5:
            stats["sweep_dates"] = rng.choice(forms)
        else:
            stats.pop("sweep_dates", None)
            stats["sweeps"] = rng.choice(forms)
    elif kind == "prov":
        stats["provenance"] = rng.choice([{"mode": "cache-failed", "failed_at": "2026-10-09T01:02:03Z"}, {"mode": "cache-failed"},
                                          {"mode": "live"}, "x", None, {"mode": "cache-failed", "failed_at": "bad"}])
    elif kind == "edition":
        stats["edition"] = rng.choice([{"version": "1.2", "date": "2025-11-08T01:00:00Z", "project": "rustmapper"}, {"version": "", "date": ""},
                                       {"version": 3, "date": "2025-11"}, {}, None, {"version": "9", "stale": True, "date": "2025-01-01", "project": "Rust-sitemap"}])
    elif kind == "ci" and repos:
        r = rng.choice(repos)
        if isinstance(r, dict):
            r["ci"] = copy.deepcopy(rng.choice(CI_FORMS))
    elif kind == "manifest" and repos:
        r = rng.choice(repos)
        if isinstance(r, dict):
            r["manifest"] = copy.deepcopy(rng.choice(MANIFESTS))
    elif kind == "lines" and repos:
        r = rng.choice(repos)
        if isinstance(r, dict):
            r["lines"] = copy.deepcopy(rng.choice(LINES))
            if rng.random() < 0.4:
                r["main_language"] = rng.choice(["Rust", "Go", "Nope", None, "C"])
    elif kind == "notices":
        stats["notices"] = rng.choice([[{"title": "x", "source": "toml"}, {"title": "y"}], [], None, [{"n": 1, "source": "stats"}]])
    elif kind == "log_claims":
        stats["claims"] = rng.choice([{"scrape_interval": {"measured": True, "sha": "x", "value": rng.choice([30, "30", "256–1024", None, 2.5, "x"]),
                                                          "source": rng.choice(["Scrapy:p.yml", "Rust-sitemap:x", "Nope:y"])}}, {}, None])
    elif kind == "repo_count":
        stats["repo_count"] = rng.choice([22, 0, None, "22", 21.0, "x", 3.5, True])


TEMPLATES = ["{name:*^15}|{login:^20}|{release:-^7}", "{name:^12}", "{repo_count} repos", "{{x}} {unknown} {name}", "plain", "", "  The padded  ", "{commits:>8}|{name:.3}|{login!r}|{x:<4}",
             "Ben's {taken} {updated_at}", "one { two", "}", "{a.b}", "{release}{edition_version}", "{ repo_count }",
             "a b c d e f g h i j k l m n o p q r s t u v w x y z a b c d e f", "the lowercase start"]
TITLES = ["Boring.", "Q: \"x\" & y", "", "é", "<b>"]


def mutate_cfg(rng: random.Random, cfg: dict) -> None:
    kind = rng.choice(["alt", "notices", "position", "contact", "hero", "chart", "fittings", "features", "facts"])
    if kind == "alt":
        cfg.setdefault("alt", {})[rng.choice(R.SHEETS + ["mystery"])] = rng.choice(TEMPLATES)
    elif kind == "notices":
        ns = cfg.get("notices", [])
        op = rng.choice(["shuffle", "drop_title", "float_n", "drop_n", "empty", "extra", "strs", "none_body"])
        if op == "shuffle":
            rng.shuffle(ns)
        elif op == "drop_title" and ns:
            rng.choice(ns).pop("title", None)
        elif op == "float_n" and ns:
            rng.choice(ns)["n"] = rng.choice([1.5, 2.0, 0, -1, 10])
        elif op == "drop_n" and ns:
            rng.choice(ns).pop("n", None)
        elif op == "empty":
            cfg["notices"] = []
        elif op == "extra":
            ns.append({"n": 0, "title": rng.choice(TITLES), "body": rng.choice(["", "b *x*", "é"]), "cite": rng.choice(["", "c"])})
        elif op == "strs" and ns:
            rng.choice(ns)["body"] = rng.choice([None, 5, "", "  sp  "])
        elif op == "none_body" and ns:
            rng.choice(ns)["cite"] = None
    elif kind == "position":
        cfg["position"] = {"text": rng.choice(["", "  Staff <b>x</b> & y ", "é", None, "\n\t", "a b"])}
    elif kind == "contact":
        cfg["contact"] = rng.choice([{"linkedin": "https://l.in/x", "resume": ""}, {"linkedin": "", "resume": "https://r/x.pdf"},
                                     {"linkedin": "https://l", "resume": "https://r"}, {}, {"linkedin": None}])
    elif kind == "hero":
        cfg["hero"] = rng.choice([{"named_min": rng.choice([1, 2, 3, 4, 5, 8, 20, "4", 0])}, {"aliases": {"Scrapy": "S", "Rust-sitemap": "rm"}, "named_min": 3},
                                  {"named_min": 5, "aliases": {"Data_science_dev": "Tycoon"}}, {}])
    elif kind == "chart":
        c = cfg.setdefault("chart", {})
        op = rng.choice(["slash", "bp", "nobase", "login"])
        if op == "slash":
            c["base_url"] = rng.choice(["https://a/b", "https://a/b//", "https://a/b/", "x"])
        elif op == "bp":
            c["breakpoint_px"] = rng.choice([600, 767, 800.5, "x", 0])
        elif op == "nobase":
            c.pop("base_url", None)
        else:
            c["login"] = rng.choice(["x", "", "Scrapy"])
    elif kind == "fittings":
        f = cfg.setdefault("fittings", {})
        f["groups"] = rng.choice([[["A", "Alpha"], ["B", "Beta"]], [["A"]], [], [["LEAD", "Languages"]] * 5, [["A", "É Éta"]], [["X", "Y"], "bad"]])
        if rng.random() < 0.4:
            f["items"] = f.get("items", [])[: rng.randint(0, 5)]
    elif kind == "features":
        cfg["features"] = rng.choice([[{"repo": "Scrapy", "aliases": ["Scrapy Harbor"]}], [{"repo": "game_engine", "kind": "bank"}],
                                      [{"repo": "Data_science_dev", "kind": "island"}, {"repo": "mlx_Qwen_data_entry", "kind": "vessel"}],
                                      [{"repo": "Rust-sitemap", "kind": "harbour"}], [{"repo": "x"}], [{"norepo": 1}]])
    elif kind == "facts":
        cfg["facts"] = rng.choice([{"built_on": {"Scrapy": ["tokio", "Redis", "nope"], "Rust-sitemap": []}}, {"built_on": {}}, {}, {"built_on": {"ideal-url-organizer": ["x"]}}])


def R_(stats, name):
    return next(r for r in stats["repos"] if r["name"] == name)


def delta(base, new):
    """A minimal edit script turning `base` into `new` (dicts recursed, everything else replaced)."""
    if json.dumps(base, sort_keys=False) == json.dumps(new, sort_keys=False):
        return None
    if isinstance(base, dict) and isinstance(new, dict):
        d = {k: delta(base[k], new[k]) for k in new if k in base}
        d = {k: v for k, v in d.items() if v is not None}
        add = {k: new[k] for k in new if k not in base}
        gone = [k for k in base if k not in new]
        out = {}
        if d:
            out["d"] = d
        if add:
            out["a"] = add
        if gone:
            out["x"] = gone
        return out or None
    if isinstance(base, list) and isinstance(new, list) and len(base) == len(new):
        d = {str(i): delta(base[i], new[i]) for i in range(len(base))}
        d = {k: v for k, v in d.items() if v is not None}
        return {"i": d} if d else None
    return {"v": new}


def main() -> None:
    import hashlib
    rng = random.Random(27)
    cases = []

    def add(name, readme_key, cfg, stats, sheet_alts=True):
        res = run(READMES[readme_key], cfg, stats, sheet_alts)
        case = {"name": name, "readme": readme_key, "cfg": delta(CFG0, cfg), "stats": delta(STATS0, stats), "sheet_alts": sheet_alts}
        if "out" in res and os.environ.get("GEN_FULL_DIR"):
            with open(os.path.join(os.environ["GEN_FULL_DIR"], name + ".txt"), "w", encoding="utf-8", newline=NL) as fh:
                fh.write(res["out"])
        if "out" in res:
            case["sha256"] = hashlib.sha256(res["out"].encode("utf-8")).hexdigest()
            case["len"] = len(res["out"])
            case["warnings"] = res["warnings"]
            if name.startswith("base-"):
                case["out"] = res["out"]
        else:
            case["error"] = res["error"]
        cases.append(case)

    for rk in READMES:
        for alts in (True, False):
            add(f"base-{rk}-{alts}", rk, copy.deepcopy(CFG0), copy.deepcopy(STATS0), alts)
    # every value of every pool, deterministically (the random cases below are the wider net)
    for j, v in enumerate(LINES):
        s = copy.deepcopy(STATS0)
        R_(s, "Scrapy")["lines"] = copy.deepcopy(v)
        R_(s, "Rust-sitemap")["lines"] = copy.deepcopy(v)
        add(f"pool-lines-{j}", "full", copy.deepcopy(CFG0), s)
    for j, v in enumerate(SHARES):
        s = copy.deepcopy(STATS0)
        s.setdefault("coauthored_total", {})["agent_share"] = v
        add(f"pool-share-{j}", "full", copy.deepcopy(CFG0), s)
    for j, v in enumerate(AGENTS):
        s = copy.deepcopy(STATS0)
        s["agent_authored"] = copy.deepcopy(v)
        add(f"pool-agents-{j}", "full", copy.deepcopy(CFG0), s)
    for j, v in enumerate(CI_FORMS):
        s = copy.deepcopy(STATS0)
        R_(s, "Scrapy")["ci"] = copy.deepcopy(v)
        R_(s, "Rust-sitemap")["ci"] = copy.deepcopy(v)
        add(f"pool-ci-{j}", "full", copy.deepcopy(CFG0), s)
    for j, v in enumerate(MANIFESTS):
        s = copy.deepcopy(STATS0)
        R_(s, "Scrapy")["manifest"] = copy.deepcopy(v)
        R_(s, "Rust-sitemap")["manifest"] = copy.deepcopy(v)
        add(f"pool-manifest-{j}", "full", copy.deepcopy(CFG0), s)
    for i in range(700):
        cfg, stats = copy.deepcopy(CFG0), copy.deepcopy(STATS0)
        for _ in range(rng.randint(1, 3)):
            (mutate_stats(rng, stats) if rng.random() < 0.65 else mutate_cfg(rng, cfg))
        add(f"mut-{i}", rng.choice(["full", "full", "full", "real", "unicode", "lookback80", "lookback79", "lookback81"]), cfg, stats, rng.random() < 0.8)
    with open(os.path.join(HERE, "readme_base.json"), "w", encoding="utf-8", newline=NL) as fh:
        json.dump({"cfg": CFG0, "stats": STATS0, "readmes": READMES}, fh, ensure_ascii=False, indent=0)
    out = os.path.join(HERE, "readme_cases.json")
    with open(out, "w", encoding="utf-8", newline=NL) as fh:
        json.dump(cases, fh, ensure_ascii=False, indent=0, allow_nan=True)
    ok = sum(1 for c in cases if "sha256" in c)
    print(f"wrote {out}: {len(cases)} cases, {ok} rendered, {len(cases) - ok} raise")


if __name__ == "__main__":
    main()
