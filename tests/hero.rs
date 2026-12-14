//! Port of `tests/test_hero.py` (class HeroBuild) to `bsr::build_assets::run` and `bsr::hero`. Test names are
//! the Python method names without the `test_` prefix.
//!
//! As in Python, one build of every edition from the pinned stats (tests/fixtures/stats.json) is shared by the
//! tests (`setUpClass`); tests that change the stats or chart.toml build again into their own temp folder.
//!
//! The layout constants Python read off the sheet module (`hero.ROWS`, `hero.RULES`, `hero.INSIDE`,
//! `hero.FILL`, `hero.CLEAR`, `hero.MONTHS`) and `tokens.BUDGETS["targets_kb"]["hero"]` are private in the
//! Rust port, so the `py` module below copies them from scripts/sheets/hero.py and scripts/tokens.py: the
//! tests hold the Rust build to the Python spec.
//!
//! `test_night_redrawn_not_swapped` ended with `chartlib.weight_factor() == 1.0`. The Rust factor is a
//! thread-local with no getter, so the port builds a night edition on the test's own thread and checks that
//! `chartlib::width("HAIR")` prints the day weight afterwards.
//!
//! `test_live_like_stats_build_clean` was `skipUnless` a live-like stats file exists (HERO_LIVE_STATS, or a
//! scratch path on the Linux box it was written on). It is `#[ignore]`d here; run it with
//! `HERO_LIVE_STATS=<file> cargo test --test hero -- --ignored`.
//!
//! Not ported: none.

use bsr::build_assets::{Args, run};
use bsr::date::Date;
use bsr::edition::{EDITION_NAMES, HERO_EXTRA};
use bsr::{hero, tokens};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Constants of scripts/sheets/hero.py and scripts/tokens.py that are private in the Rust port.
mod py {
    /// `ROWS[scale]`: (name_dy, bank_dy, gap)
    pub fn rows(sc: &str) -> (Option<f64>, f64, f64) {
        if sc == "phone" {
            (Some(24.0), 32.0, 10.0)
        } else {
            (None, 0.0, 0.0)
        }
    }
    /// `RULES[scale]`
    pub fn rules(sc: &str) -> (f64, f64) {
        if sc == "phone" {
            (14.0, 19.0)
        } else {
            (24.0, 30.0)
        }
    }
    pub const INSIDE: f64 = 14.0;
    pub const FILL: f64 = 0.8;
    pub const CLEAR: f64 = 8.0;
    pub const MONTHS: [&str; 12] = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    /// `tokens.BUDGETS["targets_kb"]["hero"]`: (raw, gz) KB
    pub const TARGET_KB: (usize, usize) = (170, 60);
}

const NO_SYMBOLS: [&str; 9] = [
    "sloop",
    "sloop-glyph",
    "anchorage",
    "can",
    "nun",
    "waypoint",
    "wreck",
    "station",
    "rock",
];

fn banned() -> Regex {
    Regex::new(
        r"(?i)SOUNDINGS|LIMIT OF SURVEY|UNSURVEYED|CHART NO|\bSHEET\b|SMALL CORRECTIONS|IALA|\bVAR\b|\bHW\b|ROCKS|CHARTED|Harbor|Harbour|\bBank\b|Shoal|\bI\.$|sitemap\.xml lies|ILLUSTRATIVE|PENDING|SEEDED|NOT FOR NAVIGATION|survey vessel|Fair winds|Here be dragons|AUTHOR'S COMMITS|SWEEP|coastline",
    )
    .unwrap()
}

fn anim() -> Regex {
    Regex::new(r"<(animate|animateTransform|set)\b").unwrap()
}

fn all_editions() -> Vec<&'static str> {
    EDITION_NAMES
        .iter()
        .chain(HERO_EXTRA.iter())
        .copied()
        .collect()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn fixture_stats() -> PathBuf {
    root().join("tests").join("fixtures").join("stats.json")
}

fn cfg_path() -> PathBuf {
    root().join("chart.toml")
}

fn load_cfg(p: &Path) -> Value {
    let t: toml::Value = toml::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    serde_json::to_value(t).unwrap()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

/// A temp folder removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("hero-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }

    /// `write_stats(data, tag)`
    fn write_stats(&self, data: &Value, tag: &str) -> PathBuf {
        let p = self.0.join(format!("{tag}.stats.json"));
        std::fs::write(&p, serde_json::to_string(data).unwrap()).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `_build(tmp, tag, stats, cfg_path, editions)`: (problems, report, out dir).
fn build(
    tmp: &Path,
    tag: &str,
    stats: &Path,
    cfg: &Path,
    editions: Option<&[&str]>,
) -> (usize, Value, PathBuf) {
    let out = tmp.join(tag);
    let report = tmp.join(format!("{tag}.json"));
    let a = Args {
        editions: editions.map(|e| e.iter().map(|s| s.to_string()).collect()),
        no_sounding: false,
        sheets: Some(vec!["hero".to_string()]),
        out: out.clone(),
        report: report.clone(),
        cfg: cfg.to_path_buf(),
        stats: stats.to_path_buf(),
        quiet: true,
        heartbeat: true,
    };
    let n = run(root(), &a).unwrap();
    (n, read_json(&report), out)
}

/// `setUpClass`: one build of every edition from the pinned stats.
struct Shared {
    problems: usize,
    report: Value,
    svg: HashMap<String, String>,
    stats: Value,
    cfg: Value,
    named_min: i64,
    aliases: Map<String, Value>,
    taken: Date,
}

fn shared() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| {
        let tmp = Tmp::new("shared");
        let (problems, report, out) = build(&tmp.0, "v9", &fixture_stats(), &cfg_path(), None);
        let svg = all_editions()
            .into_iter()
            .map(|n| {
                let doc = std::fs::read_to_string(out.join(format!("hero-{n}.svg"))).unwrap();
                (n.to_string(), doc)
            })
            .collect();
        let stats = read_json(&fixture_stats());
        let cfg = load_cfg(&cfg_path());
        let named_min = cfg["hero"]["named_min"].as_i64().unwrap();
        let aliases = cfg["hero"]
            .get("aliases")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let taken = Date::from_iso(&stats["taken"].as_str().unwrap()[..10]).unwrap();
        Shared {
            problems,
            report,
            svg,
            stats,
            cfg,
            named_min,
            aliases,
            taken,
        }
    })
}

impl Shared {
    fn entry(&self, name: &str) -> &Value {
        &self.report["sheets"][format!("hero-{name}")]
    }

    fn texts(&self, name: &str) -> &Vec<Value> {
        self.entry(name)["text"].as_array().unwrap()
    }

    fn repo_count(&self) -> i64 {
        self.stats["repo_count"].as_i64().unwrap()
    }

    fn login(&self) -> &str {
        self.stats["login"].as_str().unwrap()
    }
}

/// Independent of the module: (named [(name, days, repo)] ordered, rest [repo]) with every sweep day excluded
/// for every repository and the profile repository never named.
fn expected_rows(
    stats: &Value,
    named_min: i64,
    aliases: &Map<String, Value>,
) -> (Vec<(String, i64, String)>, Vec<String>) {
    let mut sweeps: BTreeSet<String> = BTreeSet::new();
    for s in stats["sweeps"].as_array().into_iter().flatten() {
        sweeps.insert(s["date"].as_str().unwrap().to_string());
    }
    for d in stats["sweep_dates"].as_array().into_iter().flatten() {
        sweeps.insert(d.as_str().unwrap().to_string());
    }
    let login = stats["login"].as_str().unwrap();
    let (mut named, mut rest) = (Vec::new(), Vec::new());
    for r in stats["repos"].as_array().unwrap() {
        let name = r["name"].as_str().unwrap().to_string();
        let days: BTreeSet<&str> = r["days"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| d["d"].as_str().unwrap())
            .filter(|d| !sweeps.contains(*d))
            .collect();
        let days = days.len() as i64;
        if days >= named_min && name != login {
            let shown = aliases
                .get(&name)
                .and_then(Value::as_str)
                .unwrap_or(&name)
                .to_string();
            named.push((shown, days, name));
        } else {
            rest.push(name);
        }
    }
    named.sort_by_key(|t| (-t.1, t.0.to_lowercase()));
    (named, rest)
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn key(t: &Value) -> &str {
    t["key"].as_str().unwrap_or("")
}

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

fn weeks(r: &Value) -> Vec<i64> {
    arr(&r["weeks"])
        .iter()
        .map(|w| w.as_i64().unwrap())
        .collect()
}

fn named_rows(h: &Value) -> Vec<&Value> {
    arr(&h["rows"])
        .iter()
        .filter(|r| r["more"] != json!(true))
        .collect()
}

fn scale_of(name: &str) -> &'static str {
    if name.contains("phone") {
        "phone"
    } else {
        "desk"
    }
}

fn int_of(v: &Value) -> i64 {
    match v {
        Value::String(t) => t.trim().parse().unwrap(),
        _ => v.as_i64().unwrap_or_else(|| v.as_f64().unwrap() as i64),
    }
}

// ---- contract and the build itself

#[test]
fn contract() {
    let sh = shared();
    assert_eq!(hero::NAME, "hero");
    assert_eq!(hero::KIND, "chart");
    assert_eq!(hero::size("desk").0, 1280);
    assert_eq!(hero::size("phone").0, 720);
    let h = hero::size("desk").1;
    assert!((590..=660).contains(&h), "desk 1280 × ~620");
    // every break is a (what, how, why) triple: the tuple type holds three fields
    assert!(!hero::BREAKS.is_empty());
    let got: BTreeSet<String> = sh.report["sheets"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let want: BTreeSet<String> = all_editions().iter().map(|n| format!("hero-{n}")).collect();
    assert_eq!(got, want);
}

#[test]
fn builds_clean_and_deterministic() {
    let sh = shared();
    assert_eq!(sh.problems, 0, "{}", sh.report["problems"]);
    let tmp = Tmp::new("again");
    let (n, _rep, again) = build(
        &tmp.0,
        "again",
        &fixture_stats(),
        &cfg_path(),
        Some(&["day", "phone-night"]),
    );
    assert_eq!(n, 0);
    for name in ["day", "phone-night"] {
        let doc = std::fs::read_to_string(again.join(format!("hero-{name}.svg"))).unwrap();
        assert!(
            doc == sh.svg[name],
            "hero-{name} differs between two builds"
        );
    }
}

#[test]
fn refuses_to_invent_days() {
    let sh = shared();
    let mut data = sh.stats.clone();
    for r in data["repos"].as_array_mut().unwrap() {
        r.as_object_mut().unwrap().remove("days");
    }
    let tmp = Tmp::new("nodays");
    let p = tmp.write_stats(&data, "nodays");
    let (n, _rep, _out) = build(&tmp.0, "nodays", &p, &cfg_path(), Some(&["still-day"]));
    assert!(n >= 1);
}

// ---- the rows: from the data, sweeps out, the profile merged, adding up to the repository count

#[test]
fn rows_from_data_and_they_add_up() {
    let sh = shared();
    let (named, rest) = expected_rows(&sh.stats, sh.named_min, &sh.aliases);
    let want: Vec<(String, i64)> = named.iter().map(|(n, d, _)| (n.clone(), *d)).collect();
    for name in ["day", "phone-day", "night"] {
        let h = &sh.entry(name)["hero"];
        let rows = named_rows(h);
        let got: Vec<(String, i64)> = rows
            .iter()
            .map(|r| (s(&r["name"]).to_string(), r["days"].as_i64().unwrap()))
            .collect();
        assert_eq!(got, want, "{name}");
        for r in &rows {
            assert_eq!(
                weeks(r).iter().sum::<i64>(),
                r["days"].as_i64().unwrap(),
                "{name}: {} weeks add up to its days",
                r["name"]
            );
        }
        let more: Vec<&Value> = arr(&h["rows"])
            .iter()
            .filter(|r| r["more"] == json!(true))
            .collect();
        assert_eq!(more.len(), 1);
        let n_more = sh.repo_count() - rows.len() as i64;
        assert_eq!(s(&more[0]["name"]), format!("{n_more} more"));
        assert_eq!(
            rows.len() as i64 + more[0]["n"].as_i64().unwrap(),
            sh.repo_count(),
            "named rows + N = repo_count"
        );
        let mut got_rest: Vec<String> = arr(&more[0]["repos"])
            .iter()
            .map(|r| s(r).to_string())
            .collect();
        got_rest.sort();
        let mut want_rest = rest.clone();
        want_rest.sort();
        assert_eq!(got_rest, want_rest);
        assert!(
            got_rest.iter().any(|r| r == sh.login()),
            "the profile repository joins the last row"
        );
        assert!(
            weeks(more[0]).into_iter().max().unwrap() <= 7,
            "a merged week counts a calendar day once"
        );
    }
    let texts: Vec<&str> = sh.texts("day").iter().map(|t| s(&t["s"])).collect();
    let want_more = format!("{} MORE", sh.repo_count() - named.len() as i64);
    assert!(texts.contains(&want_more.as_str()));
    assert!(!texts.contains(&sh.login().to_uppercase().as_str()));
    // on the committed data: the six named rows
    let names: Vec<&str> = named.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "Scrapy",
            "rustmapper",
            "Data_science_dev",
            "game_engine",
            "Wheel",
            "Data-visualizer"
        ]
    );
    let scrapy = arr(&sh.entry("day")["hero"]["rows"])
        .iter()
        .find(|r| r["repo"] == json!("Scrapy"))
        .unwrap();
    assert_eq!(s(&scrapy["first_ns"]), "2025-09-25");
    let sweep_dates: Vec<&Value> = sh.stats["sweep_dates"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    assert!(!sweep_dates.contains(&&scrapy["last_ns"]));
}

#[test]
fn named_min_is_read_from_chart_toml() {
    let sh = shared();
    let text = std::fs::read_to_string(cfg_path()).unwrap();
    let tmp = Tmp::new("nm7");
    let p = tmp.0.join("cfg7.toml");
    let re = Regex::new(r"(?m)^named_min = \d+").unwrap();
    std::fs::write(&p, re.replace_all(&text, "named_min = 7").as_ref()).unwrap();
    let (n, rep, _out) = build(&tmp.0, "nm7", &fixture_stats(), &p, Some(&["day"]));
    assert_eq!(n, 0);
    let rows = arr(&rep["sheets"]["hero-day"]["hero"]["rows"]);
    let named: Vec<&str> = rows
        .iter()
        .filter(|r| r["more"] != json!(true))
        .map(|r| s(&r["name"]))
        .collect();
    let want: Vec<String> = expected_rows(&sh.stats, 7, &sh.aliases)
        .0
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(named, want);
    assert_eq!(
        named.len() as i64 + rows.last().unwrap()["n"].as_i64().unwrap(),
        sh.repo_count()
    );
}

#[test]
fn repo_with_no_non_sweep_day_is_not_land() {
    let sh = shared();
    let mut data = sh.stats.clone();
    let sweeps: Vec<String> = arr(&data["sweeps"])
        .iter()
        .map(|x| s(&x["date"]).to_string())
        .collect();
    let mut ghost = arr(&data["repos"])
        .iter()
        .find(|r| r["name"] == json!("Wheel"))
        .unwrap()
        .clone();
    ghost["name"] = json!("Ghost_repo");
    // busy, but only on sweep days
    ghost["days"] = Value::Array(
        sweeps
            .iter()
            .map(|d| json!({"d": d, "h": 12, "n": 40}))
            .collect(),
    );
    data["repos"].as_array_mut().unwrap().push(ghost);
    data["repo_count"] = json!(sh.repo_count() + 1);
    let tmp = Tmp::new("ghost");
    let p = tmp.write_stats(&data, "ghost");
    let (n, rep, _out) = build(&tmp.0, "ghost", &p, &cfg_path(), Some(&["day"]));
    assert_eq!(n, 0);
    let h = &rep["sheets"]["hero-day"]["hero"];
    assert!(arr(&h["zero"]).contains(&json!("Ghost_repo")));
    let more = arr(&h["rows"]).last().unwrap();
    assert!(
        arr(&more["repos"]).contains(&json!("Ghost_repo")),
        "counted in the last row"
    );
    assert_eq!(
        more["weeks"],
        arr(&sh.entry("day")["hero"]["rows"]).last().unwrap()["weeks"],
        "but drawn as no land"
    );
    assert!(
        !arr(&h["rows"])
            .iter()
            .any(|r| r["repo"] == json!("Ghost_repo"))
    );
}

// ---- the banks: weekly, one scale, islets, never overlapping

#[test]
fn weekly_bins_one_scale() {
    let sh = shared();
    for name in ["day", "phone-day"] {
        let h = &sh.entry(name)["hero"];
        let sc = &h["scale"];
        assert!(f(&sc["max_week"]) <= 7.0);
        assert!(
            (f(&sc["half_max"]) * 2.0 - py::FILL * f(&sc["band"])).abs() <= 0.2,
            "busiest week 0.8 of the band"
        );
        assert!(
            (f(&sc["half_px_per_day"]) * f(&sc["max_week"]) - f(&sc["half_max"])).abs() <= 0.05
        );
        let ax = &h["axis"];
        assert_eq!(s(&ax["start"]), "2025-09-01");
        assert_eq!(
            Date::from_iso(s(&ax["start"])).unwrap().weekday(),
            0,
            "ISO weeks start on Monday"
        );
        let start = Date::new(2025, 9, 1).unwrap();
        let n_weeks = ax["weeks"].as_i64().unwrap();
        assert_eq!(n_weeks, sh.taken.sub(&start).div_euclid(7) + 1);
        let week_px = f(&ax["week_px"]);
        let hppd = f(&sc["half_px_per_day"]);
        for r in arr(&h["rows"]) {
            let wk = weeks(r);
            assert_eq!(wk.len() as i64, n_weeks);
            for b in arr(&r["blocks"]) {
                let (w0, w1) = (
                    b["weeks"][0].as_i64().unwrap() as usize,
                    b["weeks"][1].as_i64().unwrap() as usize,
                );
                assert!((w0..=w1).all(|i| wk[i] > 0), "land only in weeks with days");
                assert!(w0 == 0 || wk[w0 - 1] == 0);
                let width = f(&b["x1"]) - f(&b["x0"]);
                assert!(
                    width <= (w1 - w0 + 1) as f64 * week_px + 0.6,
                    "land for those weeks only"
                );
                let thick = f(&b["bottom"]) - f(&b["top"]);
                let peak = *wk[w0..=w1].iter().max().unwrap();
                assert!(
                    (thick - 2.0 * hppd * peak as f64).abs() <= 2.0,
                    "{name} {}: thickness linear in days",
                    r["name"]
                );
            }
        }
        // a one-day week is an islet: about a week wide, a day thick, no floor
        let mut islets = Vec::new();
        for r in arr(&h["rows"]) {
            let wk = weeks(r);
            for b in arr(&r["blocks"]) {
                let (w0, w1) = (
                    b["weeks"][0].as_i64().unwrap(),
                    b["weeks"][1].as_i64().unwrap(),
                );
                if w0 == w1 && wk[w0 as usize] == 1 {
                    islets.push(b);
                }
            }
        }
        assert!(!islets.is_empty());
        for b in islets {
            assert!(f(&b["bottom"]) - f(&b["top"]) <= 2.0 * hppd + 2.0);
        }
    }
}

#[test]
fn rows_never_overlap() {
    let sh = shared();
    for name in ["day", "phone-day"] {
        let h = &sh.entry(name)["hero"];
        let sc = scale_of(name);
        let (name_dy, bank_dy, gap) = py::rows(sc);
        let lbl = tokens::role(sc, "label").unwrap().size as f64;
        let rows = arr(&h["rows"]);
        for r in rows {
            let (top, bottom) = (f(&r["band"][0]), f(&r["band"][1]));
            for b in arr(&r["blocks"]) {
                assert!(f(&b["top"]) >= top + bank_dy - 0.5, "{name} {}", r["name"]);
                assert!(
                    f(&b["bottom"]) <= bottom - gap + 0.5,
                    "{name} {}",
                    r["name"]
                );
                assert!(f(&b["x0"]) >= f(&h["axis"]["x0"]) - 0.5);
                assert!(f(&b["x1"]) <= f(&h["axis"]["x_end"]) + 0.5);
            }
        }
        for w in rows.windows(2) {
            assert!(f(&w[0]["band"][1]) <= f(&w[1]["band"][0]) + 0.01);
        }
        if let Some(name_dy) = name_dy {
            // phone: a bank is nearer its own name than the next row's
            let own = bank_dy - name_dy;
            let nxt = gap + name_dy - lbl * 0.75;
            assert!(nxt > own);
        }
    }
}

#[test]
fn shallows_along_every_coast() {
    let sh = shared();
    for name in ["day", "night", "phone-day", "phone-night"] {
        let t = tokens::theme(if name.contains("night") {
            "night"
        } else {
            "day"
        });
        let body = sh.svg[name].split_once("</defs>").unwrap().1;
        let a = format!("fill=\"{}\"", t.shallow_a);
        let b = format!("fill=\"{}\"", t.shallow_b);
        let land = format!("fill=\"{}\"", t.land);
        assert!(body.contains(&a), "{name}");
        assert!(body.contains(&b), "{name}");
        assert!(
            body.find(&a).unwrap() < body.find(&land).unwrap(),
            "shallows under the land"
        );
    }
    for t in [&tokens::DAY, &tokens::NIGHT] {
        assert!(bsr::check::contrast::de_ok(t.shallow_a, t.land) >= 0.04);
        assert!(bsr::check::contrast::de_ok(t.shallow_b, t.land) >= 0.04);
    }
}

// ---- the row lettering

#[test]
fn figure_and_language_on_every_named_row() {
    let sh = shared();
    for name in ["day", "phone-day"] {
        let h = &sh.entry(name)["hero"];
        let texts = sh.texts(name);
        for (i, r) in named_rows(h).iter().enumerate() {
            let repo = s(&r["repo"]);
            let days = r["days"].as_i64().unwrap();
            let fig: Vec<&Value> = texts
                .iter()
                .filter(|t| key(t) == format!("days:{repo}"))
                .collect();
            assert_eq!(fig.len(), 1);
            let want = if i == 0 {
                format!("{days} DAYS")
            } else {
                days.to_string()
            };
            assert_eq!(s(&fig[0]["s"]), want);
            assert_eq!(
                (s(&fig[0]["truth"]), s(&fig[0]["slant"])),
                ("measured", "upright")
            );
            let rec = arr(&sh.stats["repos"])
                .iter()
                .find(|x| x["name"] == r["repo"])
                .unwrap();
            let want = match rec["main_language"].as_str() {
                Some(l) if !l.is_empty() => l.to_string(),
                _ => {
                    // max(rec["lines"], key=rec["lines"].get): the first key with the most lines
                    let mut best: Option<(&String, f64)> = None;
                    for (k, v) in rec["lines"].as_object().unwrap() {
                        let v = f(v);
                        if best.is_none_or(|(_, b)| v > b) {
                            best = Some((k, v));
                        }
                    }
                    best.unwrap().0.clone()
                }
            };
            let tag: Vec<&str> = texts
                .iter()
                .filter(|t| key(t) == format!("lang:{repo}"))
                .map(|t| s(&t["s"]))
                .collect();
            assert_eq!(tag, [want.to_uppercase()], "{name}: {}", r["name"]);
        }
        let more = texts.iter().filter(|t| key(t) == "days:more").count();
        assert_eq!(more, 1);
        assert_eq!(
            texts
                .iter()
                .filter(|t| s(&t["s"]).ends_with(" DAYS"))
                .count(),
            1,
            "DAYS after the first figure only"
        );
    }
    let names: BTreeSet<&str> = sh
        .texts("day")
        .iter()
        .filter(|t| key(t).starts_with("row:"))
        .map(|t| s(&t["s"]))
        .collect();
    assert!(names.contains("RUSTMAPPER"));
    assert!(!names.contains("RUST-SITEMAP"));
}

#[test]
fn language_falls_back_to_lines_never_rest() {
    let sh = shared();
    let mut data = sh.stats.clone();
    for r in data["repos"].as_array_mut().unwrap() {
        let o = r.as_object_mut().unwrap();
        o.remove("main_language");
        o.insert("language".into(), json!("COBOL"));
    }
    let tmp = Tmp::new("lang");
    let p = tmp.write_stats(&data, "lang");
    let (n, rep, _out) = build(&tmp.0, "lang", &p, &cfg_path(), Some(&["day"]));
    assert_eq!(n, 0);
    let tags: HashMap<&str, &str> = arr(&rep["sheets"]["hero-day"]["text"])
        .iter()
        .filter(|t| key(t).starts_with("lang:"))
        .map(|t| (key(t), s(&t["s"])))
        .collect();
    assert!(!tags.values().any(|v| *v == "COBOL"));
    assert_eq!(tags["lang:game_engine"], "C");
}

// ---- the axis

#[test]
fn axis_ends_at_the_survey_date_inside_the_border() {
    let sh = shared();
    for name in ["day", "phone-day"] {
        let h = &sh.entry(name)["hero"];
        let ax = &h["axis"];
        assert_eq!(s(&ax["end"]), &s(&sh.stats["taken"])[..10]);
        assert_eq!(f(&ax["border"]) - f(&ax["x_end"]), py::INSIDE);
        let survey = format!("{} {}", sh.taken.d, py::MONTHS[sh.taken.m as usize - 1]);
        assert_eq!(s(&ax["survey"]), survey);
        assert_eq!(
            s(&ax["letters"]),
            "SONDJFMAMJJAS",
            "no initial for the cut-short survey month"
        );
        assert_eq!(ax["years"], json!([2025, 2026]));
        let tick: Vec<&Value> = sh
            .texts(name)
            .iter()
            .filter(|t| key(t) == "survey-tick")
            .collect();
        let tick_s: Vec<&str> = tick.iter().map(|t| s(&t["s"])).collect();
        assert_eq!(tick_s, [survey.as_str()]);
        assert!(f(&tick[0]["x1"]) <= f(&ax["x_end"]) + 0.5);
        let sc = scale_of(name);
        let hgt = hero::size(sc).1 as f64;
        let border = f(&ax["border"]);
        for t in sh.texts(name) {
            assert!(
                f(&t["x1"]) <= border,
                "{name}: {:?} crosses the border",
                t["s"]
            );
            assert!(
                f(&t["y1"]) <= hgt - py::rules(sc).1,
                "{name}: {:?} below the border",
                t["s"]
            );
        }
    }
    let top_rule = py::rules("desk").1;
    let tops: Vec<f64> = arr(&sh.entry("day")["hero"]["rows"])
        .iter()
        .flat_map(|r| arr(&r["blocks"]).iter().map(|b| f(&b["top"])))
        .collect();
    assert!(
        tops.iter().copied().fold(f64::INFINITY, f64::min) >= top_rule + 24.0,
        "desk rows start 24 px below the top border"
    );
    for t in sh.texts("day") {
        let k = key(t);
        if k.starts_with("row:")
            || k.starts_with("days:")
            || k.starts_with("lang:")
            || k == "light"
            || k == "edition"
        {
            assert!(f(&t["y0"]) >= top_rule + 24.0 - 6.0, "{:?}", t["s"]);
        }
    }
}

// ---- the light and the mark

#[test]
fn one_light_period_from_claims_on_the_latest_bank() {
    let sh = shared();
    let claim = &sh.stats["claims"]["scrape_interval"];
    let period = int_of(&claim["value"]);
    let src = s(&claim["source"]).split(':').next().unwrap();
    for name in ["day", "night", "phone-day", "phone-night"] {
        let e = sh.entry(name);
        let lights = arr(&e["lights"]);
        assert_eq!(lights.len(), 1, "{name}");
        let lt = &lights[0];
        assert_eq!(s(&lt["character"]), format!("Fl {period}s"));
        assert_eq!(s(&lt["row"]), src);
        let row = arr(&e["hero"]["rows"])
            .iter()
            .find(|r| r["repo"] == json!(src))
            .unwrap();
        // max(blocks, key=x0): the first block furthest right
        let blocks = arr(&row["blocks"]);
        let mut last = &blocks[0];
        for b in blocks {
            if f(&b["x0"]) > f(&last["x0"]) {
                last = b;
            }
        }
        let x = f(&lt["x"]);
        assert!(
            f(&last["x0"]) - 1.0 <= x && x <= f(&last["x1"]) + 1.0,
            "the light stands on the latest bank"
        );
        let svg = &sh.svg[name];
        assert_eq!(
            svg.matches("repeatCount=\"indefinite\"").count(),
            1,
            "{name}"
        );
        assert!(svg.contains(&format!("dur=\"{period}s\"")));
        assert_eq!(
            svg.matches("<animate").count(),
            1,
            "one beat per period, nothing else moves"
        );
        let m = &e["motion"];
        assert_eq!(m["indefinite"], json!(1));
        assert_eq!(f(&m["opening_end_s"]), 0.0);
        assert_eq!(m["violations"], json!([]));
        assert_eq!(m["continuous_windows"], json!([]));
        let light: Vec<&str> = arr(&e["text"])
            .iter()
            .filter(|t| key(t) == "light")
            .map(|t| s(&t["s"]))
            .collect();
        assert_eq!(light, [format!("Fl {period}s")]);
    }
    assert!(tokens::LOOP_PERIODS.contains(&(period as f64)));
    let mut data = sh.stats.clone();
    data["claims"]["scrape_interval"]["value"] = json!(15);
    let tmp = Tmp::new("fl15");
    let p = tmp.write_stats(&data, "fl15");
    let (n, rep, _out) = build(&tmp.0, "fl15", &p, &cfg_path(), Some(&["day"]));
    assert_eq!(n, 0);
    assert_eq!(
        s(&rep["sheets"]["hero-day"]["lights"][0]["character"]),
        "Fl 15s",
        "the period is the claim's"
    );
    data["claims"]["scrape_interval"]["measured"] = json!(false);
    let p = tmp.write_stats(&data, "nolight");
    let (n, rep, _out) = build(&tmp.0, "nolight", &p, &cfg_path(), Some(&["day"]));
    assert_eq!(n, 0);
    assert_eq!(
        rep["sheets"]["hero-day"]["lights"],
        json!([]),
        "an unmeasured claim draws no light"
    );
}

#[test]
fn one_edition_mark_and_lettering_in_the_water() {
    let sh = shared();
    let ed = &sh.stats["edition"];
    for name in ["day", "phone-day"] {
        let e = sh.entry(name);
        let marks: Vec<&str> = arr(&e["text"])
            .iter()
            .filter(|t| key(t) == "edition")
            .map(|t| s(&t["s"]))
            .collect();
        assert_eq!(marks, [format!("{} · PyPI", s(&ed["version"]))]);
        let mk = &e["hero"]["mark"];
        assert_eq!(
            (s(&mk["row"]), s(&mk["date"])),
            ("Rust-sitemap", s(&ed["date"]))
        );
        for p in arr(&e["hero"]["placements"]) {
            assert!(
                f(&p["clear"]) >= py::CLEAR,
                "{name}: {} sits on a coast",
                p["text"]
            );
            let want = if p["what"] == json!("edition") {
                s(&mk["row"])
            } else {
                "Scrapy"
            };
            let row = arr(&e["hero"]["rows"])
                .iter()
                .find(|r| r["repo"] == json!(want))
                .unwrap();
            assert!(
                f(&p["box"][1]) >= f(&row["band"][0]) - 0.5,
                "{name}: {} leaves its row",
                p["text"]
            );
            assert!(
                f(&p["box"][3]) <= f(&row["band"][1]) + 0.5,
                "{name}: {} leaves its row",
                p["text"]
            );
        }
    }
}

#[test]
fn no_theme_symbols() {
    let sh = shared();
    for (name, svg) in &sh.svg {
        let body = svg.split_once("</defs>").unwrap().1;
        for sym in NO_SYMBOLS {
            assert!(
                !body.contains(&format!("href=\"#hero-h-sym-{sym}\"")),
                "{name}: {sym}"
            );
        }
    }
}

// ---- honesty: strings, slant, still editions

#[test]
fn no_banned_strings() {
    let sh = shared();
    let re = banned();
    for (name, svg) in &sh.svg {
        for bad in [
            "<text",
            "<tspan",
            "<textPath",
            "<pattern",
            "<filter",
            "animateMotion",
            "<script",
            "<image",
        ] {
            assert!(!svg.contains(bad), "{name}: {bad}");
        }
        let texts: Vec<&str> = sh.texts(name).iter().map(|t| s(&t["s"])).collect();
        for t in &texts {
            assert!(!re.is_match(t), "{name}: {t:?}");
        }
        let datum: Vec<&str> = texts
            .iter()
            .copied()
            .filter(|t| t.to_uppercase().contains("DATUM"))
            .collect();
        assert_eq!(
            datum,
            [format!("{} REPOSITORIES · DATUM: MAIN", sh.repo_count())],
            "{name}"
        );
        assert!(!re.is_match(s(&sh.entry(name)["alt"])));
    }
}

#[test]
fn nothing_sloping_nothing_unmeasured() {
    let sh = shared();
    for name in all_editions() {
        for t in sh.texts(name) {
            if s(&t["s"]).chars().any(|c| c.is_numeric()) {
                assert_eq!(
                    s(&t["slant"]),
                    "upright",
                    "{name}: sloping figure {:?}",
                    t["s"]
                );
                assert_eq!(
                    t["truth"],
                    json!("measured"),
                    "{name}: unmeasured figure {:?}",
                    t["s"]
                );
            }
            if !t["truth"].is_null() {
                assert_eq!(t["truth"], json!("measured"));
            }
        }
    }
    let tk = &sh.taken;
    let when = format!("{} {} {}", tk.d, py::MONTHS[tk.m as usize - 1], tk.y);
    let texts: Vec<&str> = sh.texts("day").iter().map(|t| s(&t["s"])).collect();
    assert!(texts.contains(&format!("{when} · EASTERN TIME").as_str()));
    assert!(texts.contains(&"CRAWL AND DATA INFRASTRUCTURE"));
    assert!(texts.contains(&format!("GITHUB.COM/BENJAMINSRUSSELL · {when}").as_str()));
    assert_eq!(
        texts
            .iter()
            .filter(|t| **t == "Ben" || **t == "Russell")
            .count(),
        2
    );
    let phone: Vec<&str> = sh.texts("phone-day").iter().map(|t| s(&t["s"])).collect();
    assert!(
        !phone.iter().any(|t| t.starts_with("GITHUB.COM")),
        "no imprint line on the phone"
    );
}

#[test]
fn type_floors_and_phone_hierarchy() {
    let sh = shared();
    for name in all_editions() {
        let floor = tokens::floors(scale_of(name)).0 as f64;
        for t in sh.texts(name) {
            assert!(f(&t["size"]) >= floor, "{name}: {:?} {}", t["s"], t["size"]);
        }
    }
    let ph = sh.texts("phone-day");
    for t in ph {
        assert!(
            f(&t["size"]) >= 26.0,
            "nothing under 26 px sheet type on the phone (13 px on screen)"
        );
    }
    let role: Vec<&Value> = ph
        .iter()
        .filter(|t| {
            let v = s(&t["s"]);
            v == "CRAWL AND DATA INFRASTRUCTURE" || v == "PYTHON AND RUST"
        })
        .collect();
    let fine: Vec<&Value> = ph
        .iter()
        .filter(|t| key(t) == "repositories" || key(t) == "survey-date")
        .collect();
    let sizes =
        |v: &[&Value]| -> BTreeSet<i64> { v.iter().map(|t| f(&t["size"]) as i64).collect() };
    assert_eq!(sizes(&role[..]), BTreeSet::from([30]));
    assert_eq!(sizes(&fine[..]), BTreeSet::from([26]));
    let fine_top = fine
        .iter()
        .map(|t| f(&t["y0"]))
        .fold(f64::INFINITY, f64::min);
    let role_bottom = role
        .iter()
        .map(|t| f(&t["y1"]))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        fine_top - role_bottom >= 12.0 - 6.0,
        "a 12 px gap between the role line and the fine print"
    );
    assert!(sh.svg["phone-day"].contains(&format!("fill=\"{}\"", tokens::DAY.ink2)));
}

#[test]
fn still_editions_are_frozen_finished_sheets() {
    let sh = shared();
    let re = anim();
    for name in all_editions() {
        if name.contains("still") {
            assert!(!re.is_match(&sh.svg[name]), "{name}");
            assert_eq!(s(&sh.entry(name)["motion"]["class"]), "still");
        }
    }
    let sorted = |name: &str| -> Vec<String> {
        let mut v: Vec<String> = sh
            .texts(name)
            .iter()
            .map(|t| s(&t["s"]).to_string())
            .collect();
        v.sort();
        v
    };
    assert_eq!(sorted("day"), sorted("still-day"));
    assert!(
        sh.svg["still-day"].contains("id=\"hero-light-lit\""),
        "the still edition's light is lit"
    );
}

// ---- budgets and night

#[test]
fn budgets() {
    let sh = shared();
    let (target_raw, target_gz) = py::TARGET_KB;
    for name in all_editions() {
        let e = sh.entry(name);
        let bytes = e["bytes"].as_u64().unwrap() as usize;
        let gz = e["gz"].as_u64().unwrap() as usize;
        assert!(
            e["elements"].as_u64().unwrap() as usize <= tokens::ELEMENTS,
            "{name}"
        );
        assert!(bytes <= target_raw * 1024, "{name}: {bytes} B raw");
        assert!(gz <= target_gz * 1024, "{name}: {gz} B gz");
        if name.starts_with("phone") {
            assert!(bytes <= tokens::PHONE_SVG_KB * 1024, "{name}");
        }
    }
}

#[test]
fn night_redrawn_not_swapped() {
    let sh = shared();
    let re = Regex::new(r#"stroke-width="([\d.]+)""#).unwrap();
    let keys = ["HAIR", "PEN", "LINE", "BRUSH"];
    for name in all_editions() {
        // W_NIGHT = {k: round(v * NIGHT_WEIGHT, 2)}
        let mut allowed: Vec<f64> = keys
            .iter()
            .map(|k| {
                let w = tokens::weight(k).unwrap();
                if name.contains("night") {
                    bsr::pyfmt::round_n(w * tokens::NIGHT_WEIGHT, 2)
                } else {
                    w
                }
            })
            .collect();
        allowed.extend([0.22, 0.18]);
        let mut extra: Vec<f64> = Vec::new();
        for c in re.captures_iter(&sh.svg[name]) {
            let w: f64 = c[1].parse().unwrap();
            if !allowed.iter().any(|a| (a - w).abs() < 1e-9) && !extra.contains(&w) {
                extra.push(w);
            }
        }
        assert!(extra.is_empty(), "{name}: {extra:?}");
    }
    // the night factor is reset after the build (checked on the thread that built a night edition)
    let tmp = Tmp::new("nightfactor");
    let (n, _rep, _out) = build(
        &tmp.0,
        "night",
        &fixture_stats(),
        &cfg_path(),
        Some(&["night"]),
    );
    assert_eq!(n, 0);
    assert_eq!(
        bsr::chartlib::width("HAIR"),
        "0.8",
        "the night factor is reset after the build"
    );
}

// ---- alt

#[test]
fn alt_is_short_plain_and_agrees_with_chart_toml() {
    let sh = shared();
    let alt = hero::alt(&sh.stats, &load_cfg(&cfg_path()));
    assert!(alt.split_whitespace().count() <= 25);
    assert!(!alt.to_lowercase().starts_with("the"));
    assert!(!alt.to_lowercase().contains("coastline"));
    assert!(alt.contains(&format!("{} repositories by week", sh.repo_count())));
    assert!(alt.contains("Scrapy and rustmapper busiest"));
    assert!(alt.contains("quiet Feb to Jul 2026"));
    let last = alt.rsplit_once(". ").map(|p| p.1).unwrap_or(&alt);
    assert!(last.split_whitespace().count() <= 10);
    assert_eq!(last, s(&sh.cfg["alt"]["alt_poem"][0]));
    assert!(s(&sh.cfg["alt"]["hero"]).ends_with(last));
}

// ---- the live-like stats file (the second gate)

#[test]
#[ignore = "needs a live-like stats file: set HERO_LIVE_STATS (Python skipped it when absent)"]
fn live_like_stats_build_clean() {
    let live_path = PathBuf::from(
        std::env::var("HERO_LIVE_STATS").expect("HERO_LIVE_STATS names the live-like stats file"),
    );
    assert!(live_path.exists(), "{}", live_path.display());
    let tmp = Tmp::new("live");
    let (n, rep, _out) = build(&tmp.0, "live", &live_path, &cfg_path(), None);
    assert_eq!(n, 0, "{}", rep["problems"]);
    let live = read_json(&live_path);
    for e in rep["sheets"].as_object().unwrap().values() {
        let h = &e["hero"];
        let rows = named_rows(h);
        assert_eq!(
            rows.len() as i64 + arr(&h["rows"]).last().unwrap()["n"].as_i64().unwrap(),
            live["repo_count"].as_i64().unwrap()
        );
        for p in arr(&h["placements"]) {
            assert!(f(&p["clear"]) >= py::CLEAR);
        }
    }
}
