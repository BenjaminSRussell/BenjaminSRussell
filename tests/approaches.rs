//! Port of `tests/test_approaches.py` (Sheet 3, approaches) to the `bsr` library. Test names are the Python
//! method names without the `test_` prefix. One build of the six editions (on the fixture stats.json and the
//! repository's assets/log.json, in a scratch root) is shared, as Python's `setUpClass` shares it; the
//! data → geometry tests build again on patched inputs.
//!
//! Not ported:
//! - `motion_plan_is_discrete_and_within_budget`: the `checks.motion.scan` lint of each motion file. The Rust
//!   motion check's `scan` is private to `bsr::check::motion`; the rest of the test (the report's motion plan,
//!   the loop periods, the survey vessel's `<set>` instants, the packet boat's keyTimes, the light ids and
//!   periods) is ported.
//! - `shards_change_the_track_lines_and_the_tape`: `len(sh.survey_lines()) == 12` reads a private method of
//!   the sheet; the port counts the mole cells and checks that the shard count is never printed.
//! - `legend_defines_every_symbol_and_covers_every_use`: `chartlib.SYMBOL_NAMES` has no Rust list; the port
//!   takes the symbol ids the file defines (`symbol_defs` defines every name once) in its place.

#![allow(clippy::regex_creation_in_loops)] // literal port: each assertion compiles its own pattern

use bsr::approaches as a;
use bsr::build_assets::{self, Args};
use bsr::chartlib_water::{compass_bearing, lateral_offset};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const EDITIONS: [&str; 6] = [
    "day",
    "night",
    "still-day",
    "still-night",
    "phone-day",
    "phone-night",
];
const ALLOWED_MEASURED_KEYS: [&str; 9] = [
    "chart-number",
    "edition",
    "scrapy_commits",
    "scrape_interval",
    "shards",
    "wheel",
    "rows_stage1_discovery",
    "rows_stage2_page_analysis",
    "rows_stage4_summaries",
];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn copy_lf(from: &Path, to: &Path) {
    let t = std::fs::read_to_string(from).unwrap().replace("\r\n", "\n");
    std::fs::write(to, t).unwrap();
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn stats() -> Value {
    read_json(&repo().join("tests").join("fixtures").join("stats.json"))
}

fn cfg() -> Value {
    let t = std::fs::read_to_string(repo().join("chart.toml")).unwrap();
    let v: toml::Value = toml::from_str(&t).unwrap();
    serde_json::to_value(v).unwrap()
}

fn log() -> Value {
    read_json(&repo().join("assets").join("log.json"))
}

struct Built {
    rep: Value,
    svgs: HashMap<String, Vec<u8>>,
}

/// Build approaches on (stats, log) in a scratch root named `tag`.
fn build(tag: &str, stats: &Value, log: &Value, editions: Option<Vec<String>>) -> Built {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("approaches-{tag}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tests").join("fixtures")).unwrap();
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::create_dir_all(root.join("scripts").join("fonts")).unwrap();
    copy_lf(&repo().join("chart.toml"), &root.join("chart.toml"));
    for e in std::fs::read_dir(repo().join("scripts").join("fonts")).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_file() {
            std::fs::copy(
                e.path(),
                root.join("scripts").join("fonts").join(e.file_name()),
            )
            .unwrap();
        }
    }
    let sp = root.join("tests").join("fixtures").join("stats.json");
    std::fs::write(&sp, serde_json::to_string(stats).unwrap()).unwrap();
    std::fs::write(
        root.join("assets").join("log.json"),
        serde_json::to_string(log).unwrap(),
    )
    .unwrap();
    let args = Args {
        editions,
        no_sounding: false,
        sheets: Some(vec!["approaches".into()]),
        out: root.join("assets").join("v9"),
        report: root.join("assets").join("build-report.json"),
        cfg: root.join("chart.toml"),
        stats: sp,
        quiet: true,
        heartbeat: true,
    };
    build_assets::run(&root, &args).expect("build failed");
    let rep = read_json(&root.join("assets").join("build-report.json"));
    let mut svgs = HashMap::new();
    for e in std::fs::read_dir(root.join("assets").join("v9")).unwrap() {
        let e = e.unwrap();
        let n = e.file_name().to_string_lossy().into_owned();
        if let Some(ed) = n
            .strip_suffix(".svg")
            .and_then(|s| s.strip_prefix("approaches-"))
        {
            svgs.insert(ed.to_string(), std::fs::read(e.path()).unwrap());
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    Built { rep, svgs }
}

/// The variables a build reads are cleared once, before any build runs.
fn clear_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: called before any build reads them; nothing in this binary sets them.
        unsafe {
            std::env::remove_var("SOURCE_DATE_EPOCH");
            std::env::remove_var("MOTION");
        }
    });
}

/// `setUpClass`: the six editions on the fixture.
fn class() -> &'static Built {
    static B: OnceLock<Built> = OnceLock::new();
    B.get_or_init(|| {
        clear_env();
        build("class", &stats(), &log(), None)
    })
}

fn entry<'b>(b: &'b Built, name: &str) -> &'b Value {
    &b.rep["sheets"][format!("approaches-{name}")]
}

fn texts<'b>(b: &'b Built, name: &str) -> &'b Vec<Value> {
    entry(b, name)["text"].as_array().unwrap()
}

fn s_of(t: &Value) -> &str {
    t["s"].as_str().unwrap_or("")
}

fn svg(b: &Built, name: &str) -> String {
    String::from_utf8(b.svgs[name].clone()).unwrap()
}

fn gz(data: &[u8]) -> usize {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(9));
    e.write_all(data).unwrap();
    e.finish().unwrap().len()
}

fn scrapy(stats: &Value) -> Value {
    stats["repos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Scrapy")
        .unwrap()
        .clone()
}

fn max_week(stats: &Value) -> i64 {
    stats["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["n"].as_i64())
        .max()
        .unwrap()
}

// ------------------------------------------------------------- contract
#[test]
fn contract_and_alt() {
    use bsr::build_assets::Sheet;
    let sh = &a::Approaches;
    assert_eq!(a::NAME, "approaches");
    assert_eq!(a::KIND, "chart");
    assert_eq!(sh.size("desk"), (1280, 892));
    assert_eq!(sh.size("phone"), (720, 1960));
    assert!(!a::BREAKS.is_empty());
    let cfg = cfg();
    let alt = sh.alt(&stats(), &cfg);
    assert!(alt.split_whitespace().count() <= 25, "{alt}");
    assert!(!alt.starts_with("The"), "{alt}");
    for word in ["east", "west", "legend"] {
        assert!(!alt.contains(word), "{alt}");
    }
    assert!(
        alt.ends_with(cfg["alt"]["alt_poem"][2].as_str().unwrap()),
        "{alt}"
    );
}

#[test]
fn only_the_documented_glyph_budget_problems() {
    let b = class();
    let others: Vec<&Value> = b.rep["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| !p.as_str().unwrap_or("").contains("type budget"))
        .collect();
    assert!(others.is_empty(), "{others:?}");
}

#[test]
fn six_editions_sizes_and_budgets() {
    let b = class();
    let names: BTreeSet<String> = b.rep["sheets"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let want: BTreeSet<String> = EDITIONS.iter().map(|n| format!("approaches-{n}")).collect();
    assert_eq!(names, want);
    for (name, data) in &b.svgs {
        let e = entry(b, name);
        let (w, h) = if name.contains("phone") {
            (720, 1960)
        } else {
            (1280, 892)
        };
        assert_eq!(
            (e["w"].as_i64().unwrap(), e["h"].as_i64().unwrap()),
            (w, h),
            "{name}"
        );
        let text = String::from_utf8(data.clone()).unwrap();
        assert!(text.contains(&format!("viewBox=\"0 0 {w} {h}\"")), "{name}");
        assert!(data.len() <= bsr::tokens::SVG_KB * 1024, "{name}");
        // tokens.BUDGETS["targets_kb"]["approaches"][1]
        assert!(gz(data) <= 75 * 1024, "{name}");
        if name.contains("phone") {
            assert!(data.len() <= bsr::tokens::PHONE_SVG_KB * 1024, "{name}");
        }
        assert!(
            e["elements"].as_u64().unwrap() as usize <= bsr::tokens::ELEMENTS,
            "{name}"
        );
        assert!(
            !text.contains(bsr::edition::STATS_SHA_PLACEHOLDER),
            "{name}"
        );
    }
}

#[test]
fn two_builds_are_byte_identical() {
    let b = class();
    let again = build(
        "again",
        &stats(),
        &log(),
        Some(vec!["day".into(), "phone-night".into()]),
    );
    for name in ["day", "phone-night"] {
        assert_eq!(again.svgs[name], b.svgs[name], "{name}");
    }
}

// ------------------------------------------------------------- the legend
#[test]
fn legend_defines_every_symbol_and_covers_every_use() {
    let b = class();
    let use_re = Regex::new(r##"href="#approaches-c-sym-([a-z-]+)""##).unwrap();
    let def_re = Regex::new(r#"id="approaches-c-sym-([a-z-]+)""#).unwrap();
    let allow: BTreeSet<String> = ["sloop", "sloop-glyph", "halo", "flare"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for (name, data) in &b.svgs {
        let text = String::from_utf8(data.clone()).unwrap();
        let used: BTreeSet<String> = use_re
            .captures_iter(&text)
            .map(|c| c[1].to_string())
            .collect();
        let defined: BTreeSet<String> = def_re
            .captures_iter(&text)
            .map(|c| c[1].to_string())
            .collect();
        let every: BTreeSet<String> = defined
            .iter()
            .filter(|s| !allow.contains(*s) && s.as_str() != "correction")
            .cloned()
            .collect();
        let e = entry(b, name);
        assert!(!used.is_empty(), "{name}");
        let legend: BTreeSet<String> = e["legend"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        if !name.contains("phone") {
            assert_eq!(legend, every, "{name}");
            let lu: BTreeSet<String> = legend.union(&allow).cloned().collect();
            assert!(
                used.is_subset(&lu),
                "{name}: {:?}",
                used.difference(&lu).collect::<Vec<_>>()
            );
            let su: BTreeSet<String> = e["symbols_used"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect();
            assert_eq!(su, used, "{name}");
        } else {
            let eu: BTreeSet<String> = every.union(&allow).cloned().collect();
            assert!(used.is_subset(&eu), "{name}");
            assert!(legend.len() >= 8, "{name}");
            assert!(!used.contains("correction"), "{name}");
        }
        for sym in &used {
            assert_eq!(
                text.matches(&format!("id=\"approaches-c-sym-{sym}\""))
                    .count(),
                1,
                "{name} {sym}"
            );
        }
    }
}

// ------------------------------------------------------------- honesty
#[test]
fn no_banned_strings_no_512_no_coverage() {
    let b = class();
    let pct = Regex::new(r"\d+\s*%").unwrap();
    for name in EDITIONS {
        let text = svg(b, name);
        let f = bsr::check::strings::scan(&text, name, "STRINGS-BANNED");
        assert!(
            f.is_empty(),
            "{name}: {:?}",
            f.iter().map(|x| &x.msg).collect::<Vec<_>>()
        );
        let manifest: String = texts(b, name)
            .iter()
            .map(s_of)
            .collect::<Vec<_>>()
            .join("\n");
        let f = bsr::check::strings::scan(&manifest, name, "STRINGS-BANNED");
        assert!(f.is_empty(), "{name}");
        assert!(!manifest.contains("512"), "{name}");
        assert!(!pct.is_match(&manifest), "{name}");
    }
}

#[test]
fn upright_figures_are_the_measured_ones() {
    let b = class();
    let st = stats();
    let commits = scrapy(&st)["commits"].to_string();
    let hw = max_week(&st).to_string();
    for name in ["day", "night", "still-day"] {
        let mut upright = Vec::new();
        for t in texts(b, name) {
            if t["truth"] == "measured"
                && !ALLOWED_MEASURED_KEYS.contains(&t["key"].as_str().unwrap_or(""))
            {
                assert_eq!(t["origin"], "sounding", "{name} {}", s_of(t));
                assert!(
                    s_of(t).starts_with(&commits) || s_of(t).starts_with(&hw),
                    "{name} {}",
                    s_of(t)
                );
            }
            assert_ne!(t["truth"], "datum", "{name} {}", s_of(t));
            if t["origin"] == "sounding" && t["slant"] == "upright" {
                upright.push(s_of(t).to_string());
            }
        }
        assert!(upright.len() <= 3, "{name} {upright:?}");
        assert!(
            upright
                .iter()
                .all(|s| s.starts_with(&commits) || s.starts_with(&hw)),
            "{name}"
        );
        assert!(
            texts(b, name).iter().all(|t| t["key"] != "shards"),
            "{name}"
        );
        let claim = &st["claims"]["scrape_interval"];
        let grafana: Vec<&Value> = texts(b, name)
            .iter()
            .filter(|t| s_of(t).starts_with("Fl ") && t["x0"].as_f64().unwrap() < 400.0)
            .collect();
        assert_eq!(grafana.len(), 1, "{name}");
        let truthy = |v: &Value| !(v.is_null() || v == &Value::Bool(false) || v == "");
        if truthy(&claim["measured"]) && truthy(&claim["sha"]) {
            assert_eq!(
                (
                    &grafana[0]["slant"],
                    &grafana[0]["key"],
                    &grafana[0]["truth"]
                ),
                (
                    &Value::from("upright"),
                    &Value::from("scrape_interval"),
                    &Value::from("measured")
                ),
                "{name}"
            );
        } else {
            assert_eq!(grafana[0]["slant"], "italic", "{name}");
            assert_eq!(grafana[0]["truth"], "illustrative", "{name}");
        }
        let fs: Vec<&Value> = texts(b, name).iter().filter(|t| s_of(t) == "F").collect();
        assert_eq!(fs.len(), 2, "{name}");
        assert!(
            fs.iter()
                .all(|t| t["slant"] == "italic" && t["truth"] == "illustrative"),
            "{name}"
        );
        let srv: Vec<&Value> = texts(b, name)
            .iter()
            .filter(|t| s_of(t).starts_with("Surveyed by rustmapper"))
            .collect();
        assert_eq!(srv.len(), 1, "{name}");
        let want = if st["trial"].is_object() {
            "upright"
        } else {
            "italic"
        };
        assert_eq!(srv[0]["slant"], want, "{name}");
    }
}

#[test]
fn legend_at_19_and_no_notes_or_captions() {
    let b = class();
    let lg = a::LEGEND;
    let within = serde_json::json!([lg.0 as i64, lg.1 as i64, lg.2 as i64, lg.3 as i64]);
    for name in ["day", "night"] {
        let recs = texts(b, name);
        let legend: Vec<&Value> = recs
            .iter()
            .filter(|r| r["within"] == within && r["role"] == "label")
            .collect();
        assert!(legend.len() >= 30, "{name}");
        let set: BTreeSet<&str> = legend.iter().map(|r| s_of(r)).collect();
        for want in [
            "Upright · measured",
            "Sloping · not measured",
            "Obstn · reported obstruction",
            "Inset · larger scale, Sheet 3",
            "Zone · seed source",
            "Track line · one shard",
        ] {
            assert!(set.contains(want), "{name} {want}");
        }
        for gone in ["Underlined · above datum", "Correction · revised"] {
            assert!(!set.contains(gone), "{name} {gone}");
        }
        assert!(
            !recs
                .iter()
                .any(|r| s_of(r).contains("upright figures are measured")),
            "{name}"
        );
        assert!(legend.iter().all(|r| r["size"] == a::PANEL_SIZE), "{name}");
        let manifest: String = recs.iter().map(s_of).collect::<Vec<_>>().join("\n");
        for gone in [
            "NOTES",
            "write-ahead log",
            "one shard per core",
            "Local knowledge advised",
            "as declared by the site",
            "PyPI",
            "Frontier hashed",
        ] {
            assert!(!manifest.contains(gone), "{name} {gone}");
        }
        assert!(
            manifest.contains("IALA Region B · marks numbered from seaward"),
            "{name}"
        );
    }
}

#[test]
fn unit_line_once_and_one_label_caps() {
    let b = class();
    let cfg = cfg();
    let st = stats();
    for name in ["day", "phone-day"] {
        let caps: Vec<&Value> = texts(b, name)
            .iter()
            .filter(|t| t["role"] == "label-caps")
            .collect();
        assert_eq!(caps.len(), 1, "{name}");
        assert_eq!(
            s_of(caps[0]),
            cfg["copy"]["unit_approaches"]
                .as_str()
                .unwrap()
                .to_uppercase()
        );
        let folio: Vec<&Value> = texts(b, name)
            .iter()
            .filter(|t| t["key"] == "folio")
            .collect();
        assert_eq!(folio.len(), 1, "{name}");
        assert_eq!(
            s_of(folio[0]),
            format!("CHART NO. {} · SHEET 3", st["repo_count"])
        );
    }
}

// ------------------------------------------------------------- motion
#[test]
fn stills_and_phones_carry_no_animation() {
    let b = class();
    let anim = Regex::new(r"<(animate|animateTransform|animateMotion|set)\b").unwrap();
    for name in EDITIONS {
        if name.contains("still") || name.contains("phone") {
            assert!(!anim.is_match(&svg(b, name)), "{name}");
            assert_eq!(entry(b, name)["motion"]["indefinite"], 0, "{name}");
        }
    }
}

#[test]
fn motion_plan_is_discrete_and_within_budget() {
    let b = class();
    let st = stats();
    for name in ["day", "night"] {
        let text = svg(b, name);
        let m = &entry(b, name)["motion"];
        assert_eq!(m["class"], "lights", "{name}");
        assert_eq!(m["violations"], serde_json::json!([]), "{name}");
        assert!(m["repaints_per_s"].as_f64().unwrap() <= 2.0, "{name}");
        assert!(m["indefinite"].as_i64().unwrap() <= 10, "{name}");
        assert_eq!(m["longest_loop_s"].as_f64().unwrap(), 96.0, "{name}");
        assert_eq!(m["continuous_windows"], serde_json::json!([]), "{name}");
        let periods: BTreeSet<i64> = m["loops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["period"].as_f64().unwrap() as i64)
            .collect();
        for p in &periods {
            assert!(
                bsr::tokens::LOOP_PERIODS.contains(&(*p as f64)),
                "{periods:?}"
            );
        }
        for p in [4, 10, 96] {
            assert!(periods.contains(&p), "{periods:?}");
        }
        assert!(!text.contains("animateMotion"));
        assert!(!text.contains("<pattern"));
        assert!(!text.contains("<filter"));
        let set_re = Regex::new(r#"<set[^>]*begin="([\d.]+)s""#).unwrap();
        let begins: BTreeSet<String> = set_re
            .captures_iter(&text)
            .map(|c| c[1].to_string())
            .collect();
        let bf: Vec<f64> = begins.iter().map(|b| b.parse().unwrap()).collect();
        for i in 1..8 {
            let want = 28.0 + 2.0 * i as f64;
            assert!(bf.contains(&want), "{bf:?}");
        }
        assert!(
            bf.iter()
                .all(|b| (b / 0.5 - (b / 0.5).round()).abs() < 1e-6),
            "{bf:?}"
        );
        let boat =
            Regex::new(r#"id="approaches-packet"[^>]*begin="0s" dur="96s"[^>]*keyTimes="([^"]+)""#)
                .unwrap();
        let kts: Vec<f64> = boat.captures(&text).expect("packet boat animateTransform")[1]
            .split(';')
            .map(|x| (x.parse::<f64>().unwrap() * 96.0 * 1000.0).round() / 1000.0)
            .collect();
        assert_eq!(kts, vec![0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0]);
        assert!(text.contains("id=\"approaches-lt-r2-fl\""));
        let r2 = Regex::new(r#"id="approaches-lt-r2-fl"[^>]*begin="([\d.]+)s" dur="4s""#).unwrap();
        assert_eq!(&r2.captures(&text).unwrap()[1], "2");
        let g1 = Regex::new(r#"id="approaches-lt-g1-fl"[^>]*begin="([\d.]+)s" dur="4s""#).unwrap();
        assert_eq!(&g1.captures(&text).unwrap()[1], "0");
        let si = &st["claims"]["scrape_interval"];
        let period = if si["measured"] == true && !si["value"].is_null() {
            si["value"].as_i64().unwrap()
        } else {
            15
        };
        assert!(
            Regex::new(&format!(
                r#"id="approaches-lt-grafana-fl"[^>]*dur="{period}s""#
            ))
            .unwrap()
            .is_match(&text)
        );
        assert!(
            Regex::new(r#"id="approaches-lt-g3-fl"[^>]*dur="10s""#)
                .unwrap()
                .is_match(&text)
        );
        assert!(
            Regex::new(r#"id="approaches-lt-r4-fl"[^>]*dur="10s""#)
                .unwrap()
                .is_match(&text)
        );
    }
}

// ------------------------------------------------------------- chart grammar (T3 §10.3)
#[test]
fn region_b_buoyage_on_a_290_leading_line() {
    let p = a::points();
    assert!((compass_bearing(p.w4, p.anch) - a::LDG_BRG).abs() <= 0.6);
    assert!((compass_bearing(p.w1, p.anch) - a::LDG_BRG).abs() <= 0.6);
    for pt in [p.ldg_front, p.ldg_rear] {
        assert!((compass_bearing(p.w1, pt) - a::LDG_BRG).abs() <= 1.0);
    }
    let legs = [(p.w0, p.w1), (p.w1, p.w2), (p.w2, p.w3), (p.w3, p.w4)];
    let kinds = [
        ("can", "port"),
        ("nun", "starboard"),
        ("can", "port"),
        ("nun", "starboard"),
    ];
    for (leg, (kind, side)) in legs.iter().zip(kinds) {
        let (_mx, my) = lateral_offset(*leg, 0.5, side, 24.0);
        let mid_y = (leg.0.1 + leg.1.1) / 2.0;
        let brg = compass_bearing(leg.0, leg.1);
        assert!((270.0..=330.0).contains(&brg), "{brg}");
        if kind == "can" {
            assert!(my > mid_y, "odd greens south of a channel heading WNW");
        } else {
            assert!(my < mid_y, "even reds north of a channel heading WNW");
        }
    }
    let b = class();
    let s: String = texts(b, "day")
        .iter()
        .map(s_of)
        .collect::<Vec<_>>()
        .join("\n");
    for lab in [
        "G \"1\" URLS",
        "R \"2\" SCOUT",
        "G \"3\" ANALYZE",
        "R \"4\" SUMMARIZE",
        "Health Ldg Lts 290°",
        "Fl G 4s",
        "Fl R 4s",
        "Fl(2) G 10s",
        "Fl(2) R 10s",
    ] {
        assert!(s.contains(lab), "{lab}");
    }
    assert!(s.contains("proposed · unlit"));
}

#[test]
fn chart_number_position_matches_the_series() {
    let b = class();
    let st = stats();
    for name in ["day", "night", "still-day"] {
        let cn: Vec<&Value> = texts(b, name)
            .iter()
            .filter(|t| t["key"] == "chart-number")
            .collect();
        assert_eq!(cn.len(), 1);
        assert_eq!(s_of(cn[0]), st["repo_count"].to_string());
        assert!((cn[0]["x1"].as_f64().unwrap() - 1262.0).abs() <= 0.6);
        assert_eq!(cn[0]["y"], 19);
        let folio = texts(b, name).iter().find(|t| t["key"] == "folio").unwrap();
        assert_eq!(folio["x0"].as_f64().unwrap().round() as i64, 24);
        assert_eq!(folio["y"], 892 - 8);
        let r0 = a::rules("desk").0 as f64;
        let pen: f64 = bsr::tokens::weight("PEN").unwrap();
        assert!(r0 >= 19.0 + 6.0);
        assert!(r0 - cn[0]["y"].as_f64().unwrap() >= pen);
        assert!(folio["y0"].as_f64().unwrap() - (892.0 - r0) >= pen);
    }
}

// ------------------------------------------------------------- data drives geometry (T3 §10.7)
#[test]
fn shards_change_the_track_lines_and_the_tape() {
    clear_env();
    let mut lg = log();
    lg["profile"]["shards"] = Value::from(12);
    let b = build("shards", &stats(), &lg, Some(vec!["still-day".into()]));
    let doc = svg(&b, "still-day");
    assert_eq!(doc.matches("class=\"wal\"").count(), 11 * 6 + 8);
    let recs = texts(&b, "still-day");
    assert!(recs.iter().all(|r| r["key"] != "shards"));
    assert!(
        !recs
            .iter()
            .map(s_of)
            .collect::<Vec<_>>()
            .join("\n")
            .contains("12 here")
    );
}

#[test]
fn scrape_interval_changes_the_light_character() {
    clear_env();
    let mut st = stats();
    st["claims"]["scrape_interval"] = serde_json::json!({"value": 10, "unit": "s", "source": "Scrapy:monitoring/prometheus.yml", "sha": "abc", "measured": true});
    let b = build("scrape10", &st, &log(), Some(vec!["day".into()]));
    let doc = svg(&b, "day");
    let recs = texts(&b, "day");
    assert!(recs.iter().any(|r| s_of(r) == "Grafana Lt · "));
    assert!(
        Regex::new(r#"id="approaches-lt-grafana-fl"[^>]*dur="10s""#)
            .unwrap()
            .is_match(&doc)
    );
    let ch: Vec<(&str, &Value, &Value)> = recs
        .iter()
        .filter(|r| r["key"] == "scrape_interval")
        .map(|r| (s_of(r), &r["slant"], &r["truth"]))
        .collect();
    assert_eq!(
        ch,
        vec![("Fl 10s", &Value::from("upright"), &Value::from("measured"))]
    );
    st["claims"]["scrape_interval"] = serde_json::json!({"value": null, "unit": "s", "source": null, "sha": null, "measured": false});
    let b = build("scrape-none", &st, &log(), Some(vec!["day".into()]));
    let doc = svg(&b, "day");
    assert!(
        Regex::new(r#"id="approaches-lt-grafana-fl"[^>]*dur="15s""#)
            .unwrap()
            .is_match(&doc)
    );
    let recs = texts(&b, "day");
    let ch: Vec<(&Value, &Value, &Value)> = recs
        .iter()
        .filter(|r| s_of(r) == "Fl 15s")
        .map(|r| (&r["slant"], &r["truth"], &r["key"]))
        .collect();
    assert_eq!(
        ch,
        vec![(
            &Value::from("italic"),
            &Value::from("illustrative"),
            &Value::Null
        )]
    );
}

#[test]
fn a_trial_export_makes_the_basin_soundings_upright() {
    clear_env();
    let mut st = stats();
    st["trial"] = serde_json::json!({"date": "2026-10-01", "tables": {"stage1_discovery": {"rows": 12345, "version": 3},
        "stage2_page_analysis": {"rows": 4200, "version": 2}, "stage4_summaries": {"rows": 900, "version": 1}}});
    let b = build("trial", &st, &log(), Some(vec!["still-day".into()]));
    let recs = texts(&b, "still-day");
    let basin: Vec<&Value> = recs
        .iter()
        .filter(|r| r["origin"] == "sounding" && s_of(r).starts_with("12"))
        .collect();
    assert!(
        basin
            .iter()
            .any(|r| r["slant"] == "upright" && s_of(r) == "12₃"),
        "{:?}",
        basin.iter().map(|r| s_of(r)).collect::<Vec<_>>()
    );
    let srv: Vec<&Value> = recs
        .iter()
        .filter(|r| s_of(r).starts_with("Surveyed by rustmapper"))
        .map(|r| &r["slant"])
        .collect();
    assert_eq!(srv, vec![&Value::from("upright")]);
}

#[test]
fn doubt_marks_agree_with_the_zoc_table() {
    let p = a::points();
    let [za, zb, zc] = p.zone_y;
    assert!((p.rep.1 - p.ed.1).abs() < 4.0);
    assert!((p.rep.1 - za).abs() < (zb - za) / 2.0);
    assert!((p.sd.1 - zb).abs() < 12.0);
    for pt in [p.rep, p.ed, p.sd] {
        assert!((pt.1 - zc).abs() > (zc - zb) / 2.0);
    }
}

#[test]
fn leading_marks_are_lights_and_wrecks_follow_the_data() {
    let b = class();
    let st = stats();
    let sc = scrapy(&st);
    let p = a::points();
    let branches = sc["stale_branches"].as_array().cloned().unwrap_or_default();
    for name in ["day", "night"] {
        let text = svg(b, name);
        let lights = entry(b, name)["lights"].as_array().unwrap();
        let ids: BTreeSet<&str> = lights.iter().map(|l| l["id"].as_str().unwrap()).collect();
        for want in ["lt-ldg-front", "lt-ldg-rear", "lt-mole", "lt-grafana"] {
            assert!(ids.contains(want), "{ids:?}");
        }
        assert_eq!(
            lights
                .iter()
                .filter(|l| l["id"].as_str().unwrap().starts_with("lt-ldg"))
                .count(),
            2
        );
        if name == "night" {
            assert!(text.contains("id=\"approaches-lt-ldg-front-halo\""));
        }
        assert_eq!(
            text.matches("href=\"#approaches-c-sym-wreck\"").count(),
            branches.len().min(2) + 1,
            "{name}"
        );
        let wk: String = texts(b, name)
            .iter()
            .map(s_of)
            .filter(|s| s.starts_with("Wk"))
            .collect::<Vec<_>>()
            .join("\n");
        for br in branches.iter().take(2) {
            let last = br["last"].as_str().unwrap_or("");
            let yr: String = last.chars().take(4).skip(2).collect();
            assert!(wk.contains(&yr));
        }
        let re = Regex::new(&format!(
            r##"<path d="(M{} {}L[^"]*)" fill="none" stroke="#[0-9A-Fa-f]{{6}}" stroke-width="2.1""##,
            p.ldg_front.0, p.ldg_front.1
        ))
        .unwrap();
        let m = re.captures(&text).expect("leading line");
        assert_eq!(m[1].matches('M').count(), 2, "{}", &m[1]);
    }
}

// ------------------------------------------------------------- phone (T3 §10.6)
#[test]
fn phone_floors_and_kept_names() {
    let b = class();
    let (semantic, texture, _serif) = bsr::tokens::floors("phone");
    for name in ["phone-day", "phone-night"] {
        let recs = texts(b, name);
        assert!(!recs.is_empty());
        for r in recs {
            let size = r["size"].as_f64().unwrap();
            assert!(size >= texture as f64, "{name} {}", s_of(r));
            if r["semantic"] == true {
                assert!(size >= semantic as f64, "{name} {}", s_of(r));
            }
        }
        let s: String = recs.iter().map(s_of).collect::<Vec<_>>().join("\n");
        for want in [
            "SCRAPY HARBOR",
            "Delta Lake",
            "UNSURVEYED",
            "G \"1\"",
            "R \"2\"",
            "G \"3\"",
            "R \"4\"",
            "Grafana Lt",
            "LIMIT OF SURVEY 2026",
            "robots.txt",
            "Rep",
            "ED",
            "SD",
        ] {
            assert!(s.contains(want), "{name} {want}");
        }
        let y_of = |r: &Value| r["y"].as_f64().unwrap();
        let soundings: Vec<&Value> = recs
            .iter()
            .filter(|r| r["origin"] == "sounding" && y_of(r) < a::PH_LEGEND_Y)
            .collect();
        assert!((5..=8).contains(&soundings.len()), "{}", soundings.len());
        assert!(soundings.iter().all(|r| r["slant"] == "italic"));
        assert!(!s.contains("upright figures measured"));
        let key: Vec<&Value> = recs
            .iter()
            .filter(|r| {
                y_of(r) >= a::PH_LEGEND_Y
                    && r["role"] == "label"
                    && r["origin"] != "sounding"
                    && s_of(r).chars().count() > 1
                    && s_of(r) != "SYMBOLS"
                    && r["key"] != "folio"
            })
            .collect();
        assert_eq!(
            key.len(),
            24,
            "{:?}",
            key.iter().map(|r| s_of(r)).collect::<Vec<_>>()
        );
        let set: BTreeSet<&str> = key.iter().map(|r| s_of(r)).collect();
        for want in [
            "Zone · seed source",
            "sitemaps",
            "CT logs",
            "Common Crawl",
            "Fix · position",
            "Waypoint · stage",
            "Track line · one shard",
            "Hatch · unsurveyed",
            "Tints · under 5, 10",
            "Height · commits, mos.",
            "Upright · measured",
            "Sloping · not measured",
            "Ldg line · health check",
        ] {
            assert!(set.contains(want), "{name} {want}");
        }
        let x_in = a::rules("phone").1 as f64 + a::PH_LEGEND_INSET;
        assert!(
            key.iter()
                .all(|r| r["x0"].as_f64().unwrap() >= x_in
                    && r["x1"].as_f64().unwrap() <= 720.0 - x_in),
            "{name}"
        );
        let left: Vec<&&Value> = key
            .iter()
            .filter(|r| r["x0"].as_f64().unwrap() < 360.0)
            .collect();
        for g in recs.iter().filter(|r| {
            let x0 = r["x0"].as_f64().unwrap();
            y_of(r) >= a::PH_LEGEND_Y && 340.0 < x0 && x0 < 400.0 && r["origin"] == "sounding"
        }) {
            for r in left.iter().filter(|r| (y_of(r) - y_of(g)).abs() < 6.0) {
                assert!(
                    r["x1"].as_f64().unwrap() < g["x0"].as_f64().unwrap() - 4.0,
                    "{name} {}",
                    s_of(g)
                );
            }
        }
        let shoal = recs.iter().find(|r| s_of(r) == "429 Shoal").unwrap();
        assert!(shoal["x1"].as_f64().unwrap() <= 720.0 - a::rules("phone").1 as f64 - 8.0);
    }
}
