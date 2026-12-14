"""Generate the golden for tests/stats_logsim.rs from scripts/data/logsim.py and scripts/data/claims.py.

Writes tests/golden/stats/logsim/cases.json (every case: name, function, arguments) and one <name>.json per
case holding the Python result as json.dumps(indent=1, ensure_ascii=False): {"ok": value} or
{"raises": "Type: message"}. The Rust test runs the same cases and compares byte for byte. The real chart.toml
claims and assets/log.json are copied into cases.json, so later edits to them do not break the golden.

usage: PYTHONIOENCODING=utf-8 python tests/golden/gen_stats_logsim.py
"""
import contextlib
import io
import json
import os
import shutil
import sys
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "stats", "logsim")
sys.path.insert(0, os.path.join(ROOT, "scripts"))

from data import claims as claims_mod, logsim  # noqa: E402


def lf_text(path: str) -> str:
    with open(path, "rb") as fh:
        return fh.read().replace(b"\r\n", b"\n").decode("utf-8")


REAL_LOG = json.loads(lf_text(os.path.join(ROOT, "assets", "log.json")))
REAL_CLAIMS = {"claims": tomllib.loads(lf_text(os.path.join(ROOT, "chart.toml"))).get("claims", {})}

BASE = {"rate_rps": 2.0, "ramp_s": 10, "urls_total": 12440, "permits": 512, "shards": 8}
ENTRIES = logsim.default_log("0.1.3", "2026-10-07")["entries"]
PROFILES = {
    "base": BASE,
    "no_total": {"rate_rps": 1.5, "ramp_s": 4, "permits": 64},
    "no_ramp": {"rate_rps": 2, "urls_total": 300},
    "p95": {**BASE, "p95_fetch_ms": 850, "wal_fsync_p95_ms": 3.7},
    "p95_tight": {"rate_rps": 4.0, "urls_total": 5000, "permits": 2, "p95_fetch_ms": 1500},
    "ratios_calm": {**BASE, "timeout_ratio": 0, "failed_ratio": 0.0, "r429_ratio": 0},
    "ratios_light": {**BASE, "timeout_ratio": 0.004, "failed_ratio": 0.0025},
    "ratios_fresh": {**BASE, "p95_fetch_ms": 400, "failed_ratio": 0.02},
    "ratios_429": {**BASE, "r429_ratio": 0.05, "timeout_ratio": 0.125},
    "fast": {"rate_rps": 9.0, "ramp_s": 30, "urls_total": 100000, "permits": 1024, "shards": 4},
    "short": {"rate_rps": 2.0, "ramp_s": 600, "urls_total": 50},
    "empty": {},
}
MEASURED_ENTRIES = [
    {"time": "0900", "kind": "crawl", "text": "rustmapper crawl --start-url http://127.0.0.1:9000"},
    {"time": "0905", "kind": "health", "log": 590, "speed": 1.97, "wind": "calm"},
    {"time": "0910", "kind": "out", "text": "at {log} of {urls_total} · {speed} req/s · {elapsed}", "log": 1180},
    {"time": "0915", "kind": "remark", "text": "{custom} and {missing} and {fetched}", "log": 1770, "wind": ""},
    {"time": "complete", "kind": "out", "text": "done · {log} urls", "log": 2400, "speed": 0},
    {"time": "+1s", "kind": "beat", "text": "x"},
    {"time": "late", "kind": "watch", "text": "no clock {hosts}"},
]
CONTEXT = {"custom": "seven", "fetched": 1234567, "log": "overridden"}

CASES = []


def case(name, fn, **args):
    CASES.append({"name": name, "fn": fn, "args": args})


# ---------------------------------------------------------------- logsim
case("real_log_check", "check_log", log=REAL_LOG)
case("real_log_simulate", "simulate", profile=REAL_LOG["profile"], entries=REAL_LOG["entries"],
     hosts=REAL_LOG["hosts"], start=REAL_LOG.get("start"), context=None, measured=REAL_LOG["measured"])
for name, prof in PROFILES.items():
    for hosts in (1, 2, 4):
        case(f"sim_{name}_h{hosts}", "simulate", profile=prof, entries=ENTRIES, hosts=hosts, start=None,
             context=None, measured=False)
    case(f"wind_{name}", "wind", profile=prof)
    case(f"in_flight_{name}", "in_flight", profile=prof, hosts=1)
    case(f"health_{name}", "health_text", profile=prof, log=12440, inflight=None)
case("sim_measured", "simulate", profile=PROFILES["p95"], entries=MEASURED_ENTRIES, hosts=2, start=None,
     context=CONTEXT, measured=True)
case("sim_measured_start", "simulate", profile=PROFILES["ratios_light"], entries=MEASURED_ENTRIES, hosts=1,
     start="0858", context={"custom": [1, "a"]}, measured=True)
case("sim_unmeasured_ctx", "simulate", profile=PROFILES["fast"], entries=MEASURED_ENTRIES, hosts=4, start="",
     context=CONTEXT, measured=False)
case("sim_no_crawl", "simulate", profile=BASE, entries=[e for e in ENTRIES if e["kind"] != "crawl"], hosts=1,
     start=None, context=None, measured=False)
case("sim_no_times", "simulate", profile=BASE, entries=[{"kind": "out", "text": "{log}"}, {"text": "t"}], hosts=1,
     start=None, context=None, measured=False)
case("sim_too_many", "simulate", profile=BASE, entries=ENTRIES + ENTRIES[:1], hosts=1, start=None, context=None,
     measured=False)
case("sim_text_int", "simulate", profile=BASE, entries=[{"time": "1403", "kind": "crawl", "text": 5}], hosts=1,
     start=None, context=None, measured=False)
case("sim_health_float_log", "simulate", profile=PROFILES["p95"],
     entries=[{"time": "1000", "kind": "crawl", "text": "c"}, {"time": "1001", "kind": "health", "log": 1234.5},
              {"time": "1002", "kind": "health", "log": "x"}], hosts=1, start=None, context=None, measured=True)
case("sim_speed_str", "simulate", profile=PROFILES["p95"],
     entries=[{"time": "1000", "kind": "out", "text": "s", "speed": "fast"}], hosts=1, start="1000", context=None,
     measured=True)
case("sim_bad_start", "simulate", profile=BASE, entries=ENTRIES, hosts=1, start="ab12", context=None, measured=False)
for prof in ("base", "p95", "ratios_429", "fast"):
    for hosts in (1, 2):
        case(f"check_{prof}_h{hosts}", "check_log",
             log={**logsim.default_log("1.0.0", "2026-12-01"), "profile": PROFILES[prof], "hosts": hosts})
case("check_measured", "check_log", log={**REAL_LOG, "measured": True, "source": "session",
                                         "profile": PROFILES["p95"], "entries": MEASURED_ENTRIES})
for i, (version, date, cores, host) in enumerate([
        ("0.1.3", "2026-10-07", 8, None), ("1.2.0", "2026-12-13", 4, "pi"), ("0.0.0", "2026-01-01", None, None),
        ("2.0.0rc1", "2025-06-30", 0, "imac"), ("0.9", "2026-02-28", 16, "build-box")]):
    log = logsim.default_log(version, date, cores=cores, host=host)
    case(f"default_log_{i}", "default_log", version=version, date=date, cores=cores, host=host)
    case(f"default_log_{i}_check", "check_log", log=log)
    case(f"default_log_{i}_sim", "simulate", profile=log["profile"], entries=log["entries"], hosts=log["hosts"],
         start=log["start"], context=None, measured=False)
case("default_log_target", "default_log", version="0.1.3", date="2026-10-07", cores=8, host=None,
     target="http://10.0.0.2:8000")
for i, s in enumerate([0, 59.4, 59.5, 60, 3599.5, 3600, 6225.0, 86399.9, 7.5, 8.5, -30, 1e6]):
    case(f"elapsed_{i}", "elapsed_label", seconds=s)
for i, (text, ctx) in enumerate([
        ("{log} urls · {permits} permits", {"log": 1234567, "permits": 512}),
        ("{log} {urls_total} {fetched} {shards}", {"log": True, "urls_total": 2.5, "fetched": -12345, "shards": 4096}),
        ("{missing} {none} {a_b} {9}", {"none": None, "a_b": [1, 2], "9": {"k": "v"}}),
        ("{{log}} {log", {"log": 3}),
        ("{speed} {elapsed} {hosts}", {"speed": 2.0, "elapsed": "1h 44m", "hosts": 1}),
        ("plain", {}),
        ("{é} {ünï}", {"é": "accent", "ünï": 7}),
        ("{log}", {"log": 12345678901234567890}),
]):
    case(f"fill_{i}", "fill", text=text, ctx=ctx)
case("fill_not_str", "fill", text=12, ctx={})
for i, (prof, log, inflight) in enumerate([
        (PROFILES["p95"], 0, 2), (PROFILES["ratios_429"], 1234567, 9), (PROFILES["empty"], 5, None),
        ({"permits": "64"}, 5, None), ({"p95_fetch_ms": "12.5"}, 5, None), ({"timeout_ratio": "x"}, 5, None),
        ({"permits": 2}, "many", None), ({"wal_fsync_p95_ms": 0.0, "failed_ratio": 0.0125}, 99.5, None),
        ({}, 1234567.25, None), ({}, 1e16, None), ({}, -98765.0, None), ({}, False, None)]):
    case(f"health_x{i}", "health_text", profile=prof, log=log, inflight=inflight)
case("in_flight_h4", "in_flight", profile=PROFILES["p95_tight"], hosts=4)
case("in_flight_str", "in_flight", profile={"p95_fetch_ms": "250"}, hosts=1)
case("wind_bad", "wind", profile={"r429_ratio": None})

# ---------------------------------------------------------------- claims
case("claims_real", "claims", cfg=REAL_CLAIMS)
case("claims_empty", "claims", cfg={})
case("claims_odd", "claims", cfg={"claims": {
    "workers": {"value": "", "unit": "", "source": "x", "sha": "", "measured": True},
    "extra": {"value": 0, "measured": 1, "source": "a:b", "sha": "c"},
    "skipped": "not a table",
    "scrape_interval": {"value": 15},
}})
case("claims_not_dict", "claims", cfg={"claims": [1, 2]})
for i, raw in enumerate([{}, {"value": False, "measured": "yes", "source": "s", "sha": "h"},
                         {"value": [], "unit": "ms", "source": None, "sha": "h", "measured": True}]):
    case(f"normalize_{i}", "normalize", cid="x", raw=raw)
for i, s in enumerate(["30s", "1m", "1m30s", "1h", "250ms", "1500ms", "2500ms", "1h2m3s4ms", " 15s ", "", "30",
                       "30sec", "s", "1.5s", "5m junk", "0s", "07s", "1d", "٣٠s", "500ms500ms", "1s 2s"]):
    case(f"duration_{i}", "duration_s", text=s)
YML = """global:
  scrape_interval: 15s
scrape_configs:
  - job_name: prometheus
    static_configs:
      - targets: ['localhost:9090']
  - job_name: "scrapy_app"  # the crawler
    # comment line
    metrics_path: /metrics

    scrape_interval: 30s   # its own
    static_configs:
      - targets: ['scrapy:8000']
  - job_name: 'quick'
    scrape_interval: "1m30s"
  - job_name: nested
    relabel:
      scrape_interval: 5s
  - job_name: deep
      scrape_interval: 7s
  - job_name: odd
    scrape_interval: 10x
"""
for job in ("scrapy_app", "prometheus", "quick", "nested", "deep", "odd", "absent"):
    case(f"job_{job}", "job_interval", text=YML, job=job)
case("job_crlf", "job_interval", text=YML.replace("\n", "\r\n"), job="scrapy_app")
case("job_tabs", "job_interval", text="scrape_configs:\n\t- job_name: t\n\t  scrape_interval: 9s\n", job="t")
for i, src in enumerate(["Scrapy:Scraping_project/monitoring/prometheus.yml (job scrapy_app, lines 27-28)",
                         "Scrapy:prom.yml", "no colon here", None, "a: b", "R:p(q) job x.y-z_1", "R:p jobs x"]):
    case(f"cited_{i}", "cited", claim={"source": src})

SHA = REAL_CLAIMS["claims"]["scrape_interval"]["sha"]
REAL_PATH = "Scrapy|%s|Scraping_project/monitoring/prometheus.yml" % SHA
real = claims_mod.claims(REAL_CLAIMS)
case("verify_real_agrees", "verify_scrape_interval", claims=real, files={REAL_PATH: YML})
case("verify_real_unread", "verify_scrape_interval", claims=real, files={})
case("verify_real_disagrees", "verify_scrape_interval", claims=real,
     files={REAL_PATH: YML.replace("30s   # its own", "45s")})
case("verify_real_inherits", "verify_scrape_interval", claims=real,
     files={REAL_PATH: YML.replace("    scrape_interval: 30s   # its own\n", "")})
case("verify_no_job", "verify_scrape_interval",
     claims={**real, "scrape_interval": {**real["scrape_interval"], "source": "Scrapy:prom.yml"}}, files={})
case("verify_not_measured", "verify_scrape_interval", claims=claims_mod.claims({}), files={})
case("verify_value_none", "verify_scrape_interval",
     claims={**real, "scrape_interval": {**real["scrape_interval"], "value": None}}, files={REAL_PATH: YML})
case("verify_value_str", "verify_scrape_interval",
     claims={**real, "scrape_interval": {**real["scrape_interval"], "value": "30"}}, files={REAL_PATH: YML})
case("verify_value_bad", "verify_scrape_interval",
     claims={**real, "scrape_interval": {**real["scrape_interval"], "value": "thirty"}}, files={REAL_PATH: YML})
case("verify_no_sha", "verify_scrape_interval",
     claims={"scrape_interval": {"measured": True, "source": "R:p job j", "value": 1}}, files={})


def run(fn, a):
    if fn == "check_log":
        return logsim.check_log(a["log"])
    if fn == "simulate":
        return logsim.rows_to_dict(logsim.simulate(a["profile"], a["entries"], a["hosts"], a["start"], a["context"],
                                                   measured=a["measured"]))
    if fn == "default_log":
        kw = {"target": a["target"]} if "target" in a else {}
        return logsim.default_log(a["version"], a["date"], cores=a["cores"], host=a["host"], **kw)
    if fn == "wind":
        return logsim.wind(a["profile"])
    if fn == "in_flight":
        return logsim.in_flight(a["profile"], a["hosts"])
    if fn == "health_text":
        return logsim.health_text(a["profile"], a["log"], a["inflight"])
    if fn == "elapsed_label":
        return logsim.elapsed_label(a["seconds"])
    if fn == "fill":
        return logsim.fill(a["text"], a["ctx"])
    if fn == "claims":
        return claims_mod.claims(a["cfg"])
    if fn == "normalize":
        return claims_mod.normalize(a["cid"], a["raw"])
    if fn == "duration_s":
        return claims_mod.duration_s(a["text"])
    if fn == "job_interval":
        return claims_mod.job_interval(a["text"], a["job"])
    if fn == "cited":
        c = claims_mod.cited(a["claim"])
        return list(c) if c is not None else None
    if fn == "verify_scrape_interval":
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            out = claims_mod.verify_scrape_interval(
                a["claims"], lambda repo, sha, path: a["files"].get(f"{repo}|{sha}|{path}"))
        return {"claims": out, "stdout": buf.getvalue()}
    raise SystemExit(f"unknown fn {fn}")


def main() -> int:
    shutil.rmtree(OUT, ignore_errors=True)
    os.makedirs(OUT)
    names = set()
    for c in CASES:
        assert c["name"] not in names, c["name"]
        names.add(c["name"])
        try:
            res = {"ok": run(c["fn"], c["args"])}
        except Exception as exc:  # noqa: BLE001 - the golden records the exception
            res = {"raises": f"{type(exc).__name__}: {exc}"}
        with open(os.path.join(OUT, c["name"] + ".json"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(json.dumps(res, indent=1, ensure_ascii=False) + "\n")
    with open(os.path.join(OUT, "cases.json"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(json.dumps(CASES, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(CASES)} cases -> {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
