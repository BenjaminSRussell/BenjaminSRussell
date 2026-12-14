//! Port of `tests/test_supporting.py` (class SupportingSheets: the supporting sheets soundings, log, instruments
//! and footer, and the gazetteer names they print) to `bsr::build_assets::run`. Test names are the Python method
//! names without the `test_` prefix (`test_512_is_never_upright_on_the_log` is `_512_...`: an identifier cannot
//! start with a digit).
//!
//! As in Python, one build of every edition of the four sheets is shared by the tests (`setUpClass`); the tests
//! that need another build make it in their own temp folder, removed after. Python built from the live
//! assets/stats.json; the port builds from the pinned tests/fixtures/stats.json (as tests/hero.rs does), and the
//! log from the repository's assets/log.json, which is what the build reads.
//!
//! Python read some constants off the sheet modules and tokens.py that are private or absent in the Rust port:
//! `RULES` of soundings/log/instruments (private `rules()` in each Rust sheet) and `tokens.W_NIGHT` (Rust has
//! `weight()` and `NIGHT_WEIGHT`, not the rounded table). The `py` module copies them from scripts/sheets/*.py
//! and scripts/tokens.py. `_banned_patterns()` is scripts/checks/strings.py's PATTERNS, ported as
//! `bsr::check::strings::scan`. `gazetteer.name_of` is `bsr::alts::chart_name`.
//!
//! Not ported: none.

#![allow(clippy::regex_creation_in_loops)] // literal port: each assertion compiles its own pattern

use bsr::alts::chart_name;
use bsr::build_assets::{Args, run, sheet};
use bsr::check::strings;
use bsr::edition::EDITION_NAMES;
use bsr::tokens;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SHEETS: [&str; 4] = ["soundings", "log", "instruments", "footer"];
const FROZEN_SHEETS: [&str; 2] = ["soundings", "instruments"];

/// Constants of scripts/sheets/*.py and scripts/tokens.py that are private in the Rust port.
mod py {
    /// `RULES[form]` of soundings, log and instruments (the footer has none: its frame is its own).
    pub fn rules(sheet: &str, form: &str) -> Option<(f64, f64)> {
        match sheet {
            "soundings" | "log" | "instruments" => Some(if form == "phone" {
                (38.0, 44.0)
            } else {
                (32.0, 38.0)
            }),
            _ => None,
        }
    }
    /// `tokens.W_NIGHT`: round(W × 1.2, 2)
    pub const W_NIGHT: [f64; 4] = [0.96, 1.56, 2.52, 4.08];
}

fn anim() -> Regex {
    Regex::new(r"<(animate|animateTransform|animateMotion|set)\b").unwrap()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn stats_path() -> PathBuf {
    root().join("tests").join("fixtures").join("stats.json")
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn load_cfg() -> Value {
    let t: toml::Value =
        toml::from_str(&std::fs::read_to_string(root().join("chart.toml")).unwrap()).unwrap();
    serde_json::to_value(t).unwrap()
}

fn load_log() -> Value {
    read_json(&root().join("assets").join("log.json"))
}

fn truthy(v: &Value) -> bool {
    bsr::pyv::truthy(v)
}

/// `f"{n:,}"`
fn commas(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// A temp folder removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("v9-supporting-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `build_assets.main(sheets=sheets, editions=editions, out=out, report_path=report, quiet=True,
/// heartbeat=heartbeat, stats_path=stats)`: (problems, report, out dir).
fn build(
    tmp: &Path,
    tag: &str,
    sheets: &[&str],
    editions: Option<&[&str]>,
    heartbeat: bool,
    stats: &Path,
) -> (usize, Value, PathBuf) {
    let out = tmp.join(tag);
    let report = tmp.join(format!("{tag}.json"));
    let a = Args {
        editions: editions.map(|e| e.iter().map(|s| s.to_string()).collect()),
        no_sounding: false,
        sheets: Some(sheets.iter().map(|s| s.to_string()).collect()),
        out: out.clone(),
        report: report.clone(),
        cfg: root().join("chart.toml"),
        stats: stats.to_path_buf(),
        quiet: true,
        heartbeat,
    };
    let n = run(root(), &a).unwrap();
    (n, read_json(&report), out)
}

/// `Built`: one build of the four sheets, shared by every test.
struct Built {
    problems: usize,
    report: Value,
    files: BTreeMap<String, Vec<u8>>,
}

fn built() -> &'static Built {
    static B: OnceLock<Built> = OnceLock::new();
    B.get_or_init(|| {
        let tmp = Tmp::new("shared");
        let (problems, report, out) = build(&tmp.0, "v9", &SHEETS, None, true, &stats_path());
        let files = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        Built {
            problems,
            report,
            files,
        }
    })
}

impl Built {
    fn sheets(&self) -> &serde_json::Map<String, Value> {
        self.report["sheets"].as_object().unwrap()
    }

    fn entry(&self, name: &str) -> &Value {
        &self.report["sheets"][name]
    }

    fn text_of(&self, name: &str) -> &Vec<Value> {
        self.entry(name)["text"].as_array().unwrap()
    }

    fn file(&self, name: &str) -> String {
        String::from_utf8(self.files[name].clone()).unwrap()
    }
}

fn s(t: &Value) -> &str {
    t["s"].as_str().unwrap()
}

fn key(t: &Value) -> Option<&str> {
    t.get("key").and_then(Value::as_str)
}

fn n(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn texts(runs: &[Value]) -> Vec<&str> {
    runs.iter().map(s).collect()
}

// ---------------------------------------------------------------- the build itself

#[test]
fn build_is_clean_and_complete() {
    let b = built();
    assert_eq!(b.problems, 0, "{}", b.report["problems"]);
    let expected: BTreeSet<String> = SHEETS
        .iter()
        .flat_map(|s| EDITION_NAMES.iter().map(move |e| format!("{s}-{e}.svg")))
        .collect();
    let got: BTreeSet<String> = b.files.keys().cloned().collect();
    assert_eq!(got, expected);
    for (name, e) in b.sheets() {
        let m = sheet(e["sheet"].as_str().unwrap()).unwrap();
        let (w, h) = m.size(if name.contains("phone") {
            "phone"
        } else {
            "desk"
        });
        assert_eq!(
            (e["w"].as_i64().unwrap(), e["h"].as_i64().unwrap()),
            (w, h),
            "{name}"
        );
    }
}

#[test]
fn two_builds_are_byte_identical() {
    let b = built();
    let tmp = Tmp::new("again");
    let (n, _, out2) = build(
        &tmp.0,
        "again",
        &SHEETS,
        Some(&["day", "phone-night"]),
        true,
        &stats_path(),
    );
    assert_eq!(n, 0);
    for e in std::fs::read_dir(&out2).unwrap() {
        let e = e.unwrap();
        let f = e.file_name().to_string_lossy().into_owned();
        assert!(std::fs::read(e.path()).unwrap() == b.files[&f], "{f}");
    }
}

#[test]
fn budgets() {
    let b = built();
    for (name, e) in b.sheets() {
        let bytes = e["bytes"].as_u64().unwrap() as usize;
        assert!(bytes <= tokens::SVG_KB * 1024, "{name}");
        assert!(
            e["gz"].as_u64().unwrap() as usize <= tokens::GZ_KB * 1024,
            "{name}"
        );
        assert!(
            e["elements"].as_u64().unwrap() as usize <= tokens::ELEMENTS,
            "{name}"
        );
        if name.contains("phone") {
            assert!(bytes <= tokens::PHONE_SVG_KB * 1024, "{name}");
        }
    }
    // one desktop edition set of the four stays well inside its share of the page's 250 KB gz
    let day: u64 = b
        .sheets()
        .iter()
        .filter(|(n, _)| n.ends_with("-day") && !n.contains("phone") && !n.contains("still"))
        .map(|(_, e)| e["gz"].as_u64().unwrap())
        .sum();
    assert!(day < 100 * 1024);
}

// ---------------------------------------------------------------- motion

#[test]
fn frozen_sheets_carry_no_animation() {
    let b = built();
    let rx = anim();
    for (f, data) in &b.files {
        let sheet = f.split('-').next().unwrap();
        let frozen = FROZEN_SHEETS.contains(&sheet) || f.contains("-still") || f.contains("-phone");
        if frozen {
            assert!(!rx.is_match(&String::from_utf8_lossy(data)), "{f}");
        }
    }
    for name in ["soundings", "instruments"] {
        for ed in EDITION_NAMES {
            let m = &b.entry(&format!("{name}-{ed}"))["motion"];
            assert_eq!(
                m.get("indefinite").and_then(Value::as_i64).unwrap_or(0),
                0,
                "{name}-{ed}"
            );
            assert_eq!(
                m.get("violations"),
                Some(&Value::Array(vec![])),
                "{name}-{ed}"
            );
        }
    }
}

#[test]
fn footer_is_the_ambient_sheet_within_budget() {
    let b = built();
    let r1 = Regex::new(r#"repeatCount="indefinite"[^>]*?dur="([\d.]+)s""#).unwrap();
    let r2 = Regex::new(r#"dur="([\d.]+)s"[^>]*?repeatCount="indefinite""#).unwrap();
    for ed in ["day", "night"] {
        let m = &b.entry(&format!("footer-{ed}"))["motion"];
        assert_eq!(m["class"], "ambient");
        let indef = m["indefinite"].as_u64().unwrap() as usize;
        assert!(indef <= 12);
        assert_eq!(m["violations"], Value::Array(vec![]));
        assert_eq!(n(&m["longest_loop_s"]), 96.0);
        let data = b.file(&format!("footer-{ed}.svg"));
        assert_eq!(data.matches("repeatCount=\"indefinite\"").count(), indef);
        let periods: BTreeSet<String> = r1
            .captures_iter(&data)
            .chain(r2.captures_iter(&data))
            .map(|c| c[1].to_string())
            .collect();
        for p in periods {
            let v: f64 = p.parse().unwrap();
            assert!(tokens::LOOP_PERIODS.contains(&v), "{p}");
        }
        // the sloop arrives 40–64 s and the serpent first rises at 84 s (MASTERPLAN §2.1)
        assert!(data.contains("begin=\"40s\" dur=\"24s\""));
        assert!(data.contains("begin=\"84s\""));
        assert!(data.contains("footer-sym-anchorage"));
    }
    assert_eq!(b.entry("footer-still-day")["motion"]["class"], "still");
}

#[test]
fn log_motion_is_the_heartbeat_and_the_cursor() {
    let b = built();
    let set_re = Regex::new(r#"<set attributeName="opacity" to="1" begin="([\d.]+)s""#).unwrap();
    let blink_re = Regex::new(
        r#"id="log-cursor-blink"[^>]*begin="([\d.]+)s" dur="1s" repeatCount="indefinite""#,
    )
    .unwrap();
    for ed in ["day", "night"] {
        let m = &b.entry(&format!("log-{ed}"))["motion"];
        assert_eq!(m["indefinite"], 1); // the cursor blink
        assert!(n(&m["repaints_per_s"]) <= 2.0);
        assert_eq!(m["violations"], Value::Array(vec![]));
        let data = b.file(&format!("log-{ed}.svg"));
        assert!(data.contains("class=\"typed\""));
        let sets: Vec<f64> = set_re
            .captures_iter(&data)
            .map(|c| c[1].parse().unwrap())
            .collect();
        assert!(!sets.is_empty());
        let min = sets.iter().cloned().fold(f64::MAX, f64::min);
        let max = sets.iter().cloned().fold(f64::MIN, f64::max);
        assert!(min >= 44.0 && max <= 49.0, "{min} {max}");
        let blink = blink_re.captures(&data).expect("no cursor blink");
        assert!(blink[1].parse::<f64>().unwrap() >= 48.5);
    }
    let still = b.file("log-still-day.svg");
    assert!(!anim().is_match(&still));
    assert!(
        b.text_of("log-still-day")
            .iter()
            .any(|t| key(t) == Some("heartbeat"))
    );
}

#[test]
fn no_heartbeat_means_no_typing() {
    let tmp = Tmp::new("nohb");
    let (n, _, out3) = build(
        &tmp.0,
        "nohb",
        &["log"],
        Some(&["day"]),
        false,
        &stats_path(),
    );
    assert_eq!(n, 0);
    let data = std::fs::read_to_string(out3.join("log-day.svg")).unwrap();
    assert!(!data.contains("<set attributeName=\"opacity\""));
    assert!(!data.contains("<g class=\"typed\">"));
    assert!(data.contains("id=\"log-cursor-blink\""));
}

// ---------------------------------------------------------------- the log's content

#[test]
fn log_frames_keep_header_and_ten_entries() {
    let b = built();
    let typed_g = Regex::new(r#"(?s)<g class="typed">.*?</g>"#).unwrap();
    let typed_rect = Regex::new(r#"(?s)<rect class="typed".*?</rect>"#).unwrap();
    for ed in EDITION_NAMES {
        if ed.contains("phone") {
            continue;
        }
        let runs = b.text_of(&format!("log-{ed}"));
        let times: BTreeSet<&str> = runs
            .iter()
            .filter_map(key)
            .filter(|k| k.starts_with("row.") && k.ends_with(".time"))
            .collect();
        assert_eq!(times.len(), 10, "{ed}");
        let t = texts(runs);
        assert!(t.iter().any(|s| s.starts_with("Log of the")), "{ed}");
        for head in ["TIME", "REMARKS", "WIND"] {
            assert!(t.contains(&head), "{ed} {head}");
        }
        // every entry is static (no base opacity 0 outside the typed heartbeat)
        let data = b.file(&format!("log-{ed}.svg"));
        let body = typed_g.replace_all(&data, "");
        let body = typed_rect.replace_all(&body, "");
        assert!(!body.contains("opacity=\"0\""), "{ed}");
    }
}

#[test]
fn log_numerals_are_italic_except_the_heartbeat() {
    let b = built();
    let log = load_log();
    let measured = truthy(log.get("measured").unwrap_or(&Value::Null));
    let digit = Regex::new(r"\d").unwrap();
    for ed in ["day", "still-night"] {
        for t in b.text_of(&format!("log-{ed}")) {
            if !digit.is_match(s(t)) || matches!(key(t), Some("heartbeat") | Some("folio")) {
                continue;
            }
            if measured {
                assert_eq!(t["slant"], "upright", "{t}");
            } else {
                assert_eq!(t["slant"], "italic", "{ed}: {:?} in {}", s(t), t["font"]);
            }
        }
        let hb: Vec<&Value> = b
            .text_of(&format!("log-{ed}"))
            .iter()
            .filter(|t| key(t) == Some("heartbeat"))
            .collect();
        assert!(!hb.is_empty() && hb.iter().all(|t| t["slant"] == "upright"));
    }
}

#[test]
fn log_signature_is_gated_on_measured() {
    let b = built();
    let log = load_log();
    let measured = truthy(log.get("measured").unwrap_or(&Value::Null));
    let initials = log["signoff"]["initials"].as_str().unwrap();
    for ed in ["day", "phone-day"] {
        let t = texts(b.text_of(&format!("log-{ed}")));
        if measured {
            assert!(t.contains(&initials));
        } else {
            assert!(!t.contains(&initials));
            assert!(t.iter().any(|s| s.contains("unsigned")), "{ed}");
        }
    }
    if !measured {
        assert!(
            b.entry("log-day")["alt"]
                .as_str()
                .unwrap()
                .contains("unsigned")
        );
    }
}

#[test]
fn log_remarks_stay_in_their_column() {
    let b = built();
    for t in b.text_of("log-day") {
        if let Some(w) = t.get("within").filter(|w| truthy(w)) {
            let (w0, w2) = (n(&w[0]), n(&w[2]));
            assert!(n(&t["x0"]) >= w0 - 0.5, "{t}");
            assert!(n(&t["x1"]) <= w0 + w2 + 0.5, "{t}");
        }
    }
}

#[test]
fn heartbeat_matches_the_soundings_dateline() {
    let b = built();
    let stats = read_json(&stats_path());
    let upd = stats["updated_at"].as_str().unwrap();
    let hhmm = format!("{}{}", &upd[11..13], &upd[14..16]);
    let hm = &upd[11..16];
    let hb = b
        .text_of("log-day")
        .iter()
        .find(|t| key(t) == Some("heartbeat"))
        .map(s)
        .unwrap();
    assert!(hb.starts_with(&format!("{hhmm} UTC")), "{hb}");
    assert!(
        hb.contains(&format!(
            "{} commits",
            commas(stats["commits"].as_i64().unwrap())
        )),
        "{hb}"
    );
    assert!(
        hb.contains(&format!("{} repositories", stats["repo_count"])),
        "{hb}"
    );
    let dateline = b
        .text_of("soundings-day")
        .iter()
        .find(|t| key(t) == Some("dateline"))
        .map(s)
        .unwrap();
    assert!(dateline.contains(&format!("{hm} UTC")), "{dateline}");
}

// ---------------------------------------------------------------- honesty

#[test]
fn no_banned_strings() {
    let b = built();
    for (f, data) in &b.files {
        let text = std::str::from_utf8(data).unwrap();
        let hits = strings::scan(text, f, "STRINGS");
        assert!(
            hits.is_empty(),
            "{f}: {}",
            hits.iter()
                .map(|h| h.to_string())
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    for (name, e) in b.sheets() {
        let manifest = texts(e["text"].as_array().unwrap()).join("\n");
        let hits = strings::scan(&manifest, name, "STRINGS");
        assert!(hits.is_empty(), "{name} manifest: {}", hits.len());
        let hits = strings::scan(e["alt"].as_str().unwrap(), name, "STRINGS");
        assert!(hits.is_empty(), "{name} alt: {}", hits.len());
    }
}

#[test]
fn no_raw_text_patterns_or_filters() {
    let b = built();
    let sw = Regex::new(r#"stroke-width="([\d.]+)""#).unwrap();
    let mut allowed: Vec<f64> = ["HAIR", "PEN", "LINE", "BRUSH"]
        .iter()
        .map(|k| tokens::weight(k).unwrap())
        .collect();
    allowed.extend(py::W_NIGHT);
    allowed.extend([0.8, 0.22, 0.18, 0.45]);
    for (f, data) in &b.files {
        let text = std::str::from_utf8(data).unwrap();
        for tag in [
            "<text",
            "<tspan",
            "<textPath",
            "<pattern",
            "<filter",
            "<animateMotion",
            "<script",
            "<style",
        ] {
            assert!(!text.contains(tag), "{tag} in {f}");
        }
        for m in sw.captures_iter(text) {
            let v: f64 = m[1].parse().unwrap();
            assert!(allowed.contains(&v), "{f}: stroke {}", &m[1]);
        }
    }
}

#[test]
fn _512_is_never_upright_on_the_log() {
    // Decision 14: the worker count is disputed, so 512 appears only in the log, italic.
    let b = built();
    for (name, e) in b.sheets() {
        if e["sheet"] != "log" || e["form"] == "phone" {
            continue;
        }
        let hits: Vec<&Value> = e["text"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| s(t).contains("512"))
            .collect();
        assert!(!hits.is_empty(), "{name}");
        for t in hits {
            assert_eq!(t["slant"], "italic", "{name}: {:?}", s(t));
        }
    }
}

#[test]
fn soundings_unit_and_both_instruments() {
    let b = built();
    let runs = b.text_of("soundings-day");
    let caps: Vec<&Value> = runs
        .iter()
        .filter(|t| t["role"] == "label-caps" && key(t) != Some("folio"))
        .collect();
    assert_eq!(caps.len(), 1);
    assert_eq!(s(caps[0]), "SOUNDINGS IN COMMITS · DATUM: MAIN");
    let phone_caps: Vec<&str> = b
        .text_of("soundings-phone-day")
        .iter()
        .filter(|t| t["role"] == "label-caps" && key(t) != Some("folio"))
        .map(s)
        .collect();
    assert_eq!(phone_caps, ["SOUNDINGS IN COMMITS · DATUM: MAIN"]);
    let mut keys: BTreeMap<&str, &Value> = BTreeMap::new();
    for t in runs {
        if let Some(k) = key(t).filter(|k| !k.is_empty()) {
            keys.insert(k, t);
        }
    }
    let stats = read_json(&stats_path());
    let cal = stats.get("calendar_total").is_some_and(truthy);
    // calendar_total is null without a dated GraphQL fetch (docs/data/AUDIT.md); the sheet then omits it
    let mut wanted = vec!["commits", "all_hands"];
    if cal {
        wanted.push("calendar_total");
    }
    wanted.extend(["tide.hw", "tide.lw", "tide.median", "tide.slack"]);
    for k in wanted {
        assert!(keys.contains_key(k), "{k}");
        assert_eq!(keys[k]["slant"], "upright", "{k}");
    }
    if !cal {
        assert!(
            !keys.contains_key("calendar_total"),
            "a null figure is not printed"
        );
    }
    assert_eq!(
        s(keys["commits"]),
        commas(stats["commits"].as_i64().unwrap())
    );
    assert_eq!(
        s(keys["all_hands"]),
        commas(stats["all_hands"].as_i64().unwrap())
    );
    if cal {
        assert_eq!(
            s(keys["calendar_total"]),
            commas(stats["calendar_total"].as_i64().unwrap())
        );
    }
    // upright soundings along the traverse from sounding(): every non-zero week on one of two baselines, one 0
    // per run of zero weeks, each the week's own figure, none overprinting
    let sweeks = stats["weeks"].as_array().unwrap();
    let mut weeks: Vec<&Value> = runs
        .iter()
        .filter(|t| key(t).unwrap_or("").starts_with("week."))
        .collect();
    weeks.sort_by(|a, b| n(&a["x0"]).partial_cmp(&n(&b["x0"])).unwrap());
    assert!(!weeks.is_empty() && weeks.len() <= sweeks.len());
    assert!(
        weeks
            .iter()
            .all(|t| t["origin"] == "sounding" && t["slant"] == "upright")
    );
    let week_i =
        |t: &Value| -> usize { key(t).unwrap().split('.').nth(1).unwrap().parse().unwrap() };
    for t in &weeks {
        assert_eq!(s(t), sweeks[week_i(t)]["n"].to_string());
    }
    let printed: BTreeSet<usize> = weeks.iter().map(|t| week_i(t)).collect();
    let wn = |i: usize| n(&sweeks[i]["n"]);
    let mut hw_i = 0;
    for i in 1..sweeks.len() {
        if wn(i) > wn(hw_i) {
            hw_i = i;
        }
    }
    assert!(printed.contains(&hw_i));
    let lw_i = sweeks
        .iter()
        .position(|w| w["start"] == stats["tide"]["lw"]["start"])
        .unwrap();
    assert!(printed.contains(&lw_i));
    let nonzero: BTreeSet<usize> = (0..sweeks.len()).filter(|&i| wn(i) as i64 > 0).collect();
    assert!(
        nonzero.is_subset(&printed),
        "every non-zero week is printed"
    );
    let mut baselines: Vec<f64> = weeks.iter().map(|t| n(&t["y"])).collect();
    baselines.sort_by(|a, b| a.partial_cmp(b).unwrap());
    baselines.dedup();
    assert_eq!(baselines.len(), 2);
    for y in baselines {
        let row: Vec<&&Value> = weeks.iter().filter(|t| n(&t["y"]) == y).collect();
        for w in row.windows(2) {
            assert!(
                n(&w[1]["x0"]) - n(&w[0]["x1"]) >= 7.5,
                "{} {}",
                s(w[0]),
                s(w[1])
            );
        }
    }
    // one line per repository in the register, every name the gazetteer's (the hero prints the same one)
    let repos = stats["repos"].as_array().unwrap();
    let reg = runs
        .iter()
        .filter(|t| key(t).unwrap_or("").starts_with("repo."))
        .count();
    assert_eq!(reg, repos.len());
    let names: BTreeSet<&str> = runs.iter().map(s).collect();
    let cfg = load_cfg();
    for r in repos {
        let rn = r["name"].as_str().unwrap();
        let nm = chart_name(rn, &stats, &cfg).unwrap().to_uppercase();
        assert!(names.contains(nm.as_str()), "{rn}");
    }
    assert!(!names.contains("SCRAPY HARBOR")); // D3: the project is Scrapy; the v8 coinage is gone
    // the HW cause is named through the gazetteer on both editions
    let cause = chart_name(stats["tide"]["hw"]["cause"].as_str().unwrap(), &stats, &cfg).unwrap();
    for ed in ["day", "phone-day"] {
        let hw = b
            .text_of(&format!("soundings-{ed}"))
            .iter()
            .find(|t| key(t) == Some("tide.hw"))
            .map(s)
            .unwrap();
        assert!(hw.contains(&cause), "{ed}: {hw}");
        assert!(hw.contains("wk of"), "{ed}: {hw}");
    }
}

#[test]
fn changing_a_sounding_moves_the_tide_and_no_weeks_fails() {
    let b = built();
    let mut stats = read_json(&stats_path());
    let weeks = stats["weeks"].as_array().unwrap();
    let mut hw_i = 0;
    for i in 1..weeks.len() {
        if n(&weeks[i]["n"]) > n(&weeks[hw_i]["n"]) {
            hw_i = i;
        }
    }
    let wn = stats["weeks"][hw_i]["n"].as_i64().unwrap();
    stats["weeks"][hw_i]["n"] = Value::from(wn + 1000);
    let hn = stats["tide"]["hw"]["n"].as_i64().unwrap() + 1000;
    stats["tide"]["hw"]["n"] = Value::from(hn);
    let tmp = Tmp::new("plus");
    let p = tmp.0.join("stats-plus.json");
    std::fs::write(&p, serde_json::to_string(&stats).unwrap()).unwrap();
    let (n0, rep, out) = build(&tmp.0, "plus", &["soundings"], Some(&["day"]), true, &p);
    assert_eq!(n0, 0);
    let hw = rep["sheets"]["soundings-day"]["text"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| key(t) == Some("tide.hw"))
        .map(s)
        .unwrap()
        .to_string();
    assert!(hw.contains(&format!("HW {}", commas(hn))), "{hw}");
    assert!(std::fs::read(out.join("soundings-day.svg")).unwrap() != b.files["soundings-day.svg"]);
    stats.as_object_mut().unwrap().remove("weeks");
    std::fs::write(&p, serde_json::to_string(&stats).unwrap()).unwrap();
    let (n1, rep, _) = build(&tmp.0, "plus", &["soundings"], Some(&["day"]), true, &p);
    assert!(n1 >= 1);
    let problems = rep["problems"].as_array().unwrap();
    assert!(
        problems
            .iter()
            .any(|s| s.as_str().unwrap().contains("no soundings")),
        "{problems:?}"
    );
}

// ---------------------------------------------------------------- alts, fittings, folios

#[test]
fn alts() {
    let b = built();
    for (name, e) in b.sheets() {
        let alt = e["alt"].as_str().unwrap();
        let words = alt.split_whitespace().count();
        assert!(words <= 25, "{name}: {words} words");
        assert!(!alt.starts_with("The"), "{name}");
        assert!(!alt.to_lowercase().contains("serpent"), "{name}");
    }
    let cfg = load_cfg();
    let want = &cfg["alt"]["alt_poem"];
    assert_eq!(
        b.report["poem"],
        Value::Array(vec![
            want[1].clone(),
            want[3].clone(),
            want[4].clone(),
            want[5].clone()
        ])
    );
}

#[test]
fn fittings_resolve_and_bold_means_active() {
    let b = built();
    let cfg = load_cfg();
    let stats = read_json(&stats_path());
    let repos: BTreeMap<&str, &Value> = stats["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r))
        .collect();
    let items = cfg["fittings"]["items"].as_array().unwrap();
    let runs = b.text_of("instruments-day");
    let mut by_text: BTreeMap<&str, &Value> = BTreeMap::new();
    for t in runs {
        by_text.insert(s(t), t); // last wins, as a dict comprehension
    }
    let keys: BTreeSet<&str> = runs.iter().filter_map(key).collect();
    for item in items {
        let name = item["name"].as_str().unwrap();
        assert!(repos.contains_key(item["repo"].as_str().unwrap()), "{item}");
        let run = by_text.get(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(
            (run["role"].as_str().unwrap(), n(&run["size"])),
            ("label", 19.0),
            "{name}"
        );
        assert!(keys.contains(format!("fitted.{name}").as_str()), "{name}");
    }
    // bold = active: the one active fitting carries the spread stroke, on the phone too (v9.2)
    let active = items
        .iter()
        .filter(|i| truthy(&repos[i["repo"].as_str().unwrap()]["active"]))
        .count();
    let href = Regex::new(r##"href="#instruments-sym-([\w-]+)""##).unwrap();
    for ed in ["day", "phone-day"] {
        let svg = b.file(&format!("instruments-{ed}.svg"));
        assert_eq!(
            svg.matches("stroke-width=\"0.45\" paint-order=\"stroke\"")
                .count(),
            active,
            "{ed}"
        );
        // v9.2: the gutter tick is the sheet's own symbol; no charted symbol is re-used with another meaning
        let used: BTreeSet<String> = href.captures_iter(&svg).map(|c| c[1].to_string()).collect();
        assert_eq!(used, BTreeSet::from(["tick".to_string()]), "{ed}");
        assert_eq!(
            b.entry(&format!("instruments-{ed}"))["symbols_used"],
            serde_json::json!(["tick"]),
            "{ed}"
        );
    }
    // the datum in the top margin, no rotated group words, the heads on both editions
    for ed in ["day", "phone-day"] {
        let runs_ed = b.text_of(&format!("instruments-{ed}"));
        let unit: Vec<&str> = runs_ed
            .iter()
            .filter(|t| key(t) == Some("unit"))
            .map(s)
            .collect();
        assert_eq!(unit, ["DATUM: FIRST COMMIT"], "{ed}");
        assert!(
            !runs_ed.iter().any(|t| t
                .get("rot")
                .is_some_and(|r| r.as_f64().map_or(truthy(r), |v| v != 0.0))),
            "{ed}"
        );
        let heads = texts(runs_ed);
        for g in cfg["fittings"]["groups"].as_array().unwrap() {
            let h = format!(
                "{} · {}",
                g[0].as_str().unwrap(),
                g[1].as_str().unwrap().to_uppercase()
            );
            assert!(heads.contains(&h.as_str()), "{ed}: {h}");
        }
    }
    // the phone edition carries every fitting with its date (v9.2)
    let phone = b.text_of("instruments-phone-day");
    let all = texts(phone).join(" ");
    let pkeys: BTreeSet<&str> = phone.iter().filter_map(key).collect();
    for item in items {
        let name = item["name"].as_str().unwrap();
        assert!(all.contains(name), "{name}");
        assert!(pkeys.contains(format!("fitted.{name}").as_str()), "{name}");
    }
}

#[test]
fn neat_line_and_margin_lines_on_every_sheet() {
    // v9.2 (A, C): one minute-bar neat line for the set; the folio in the bottom margin and the unit line (where
    // the sheet has figures) in the top margin, each clear of the outer rule by 6 px or more.
    let b = built();
    for (name, e) in b.sheets() {
        let svg = b.file(&format!("{name}.svg"));
        assert!(
            svg.contains("stroke-width=\"2.1\""),
            "{name}: no LINE outer rule"
        );
        assert!(
            svg.contains("fill-opacity=\".85\"/>"),
            "{name}: no minute bars"
        );
        let sh = e["sheet"].as_str().unwrap();
        let Some((r0, _)) = py::rules(sh, e["form"].as_str().unwrap()) else {
            continue; // the footer's frame is its own (broken at the fall)
        };
        let tx = e["text"].as_array().unwrap();
        let folio = tx.iter().find(|t| key(t) == Some("folio")).unwrap();
        let h = n(&e["h"]);
        assert!(
            n(&folio["y0"]) - (h - r0) >= 6.0,
            "{name}: folio under the outer rule"
        );
        let unit: Vec<&Value> = tx.iter().filter(|t| key(t) == Some("unit")).collect();
        if sh != "log" {
            assert_eq!(unit.len(), 1, "{name}");
        }
        for t in unit {
            assert!(
                r0 - n(&t["y1"]) >= 6.0,
                "{name}: unit line above the outer rule"
            );
        }
    }
}

#[test]
fn log_prints_only_settings() {
    // v9.2 (I): no p95, failure rate, fsync latency or elapsed time on a computed log, on any edition.
    let b = built();
    let log = load_log();
    if truthy(log.get("measured").unwrap_or(&Value::Null)) {
        return; // skipTest: a measured session may print what it measured
    }
    for k in [
        "p95_fetch_ms",
        "wal_fsync_p95_ms",
        "failed_ratio",
        "timeout_ratio",
        "r429_ratio",
    ] {
        assert!(log["profile"].get(k).is_none(), "{k}");
    }
    for (name, e) in b.sheets() {
        if e["sheet"] != "log" {
            continue;
        }
        let manifest = texts(e["text"].as_array().unwrap()).join(" ");
        for word in [
            "p95",
            "fsync",
            "failed",
            "timeout",
            "1h 43m",
            " of 512 permits",
        ] {
            assert!(!manifest.contains(word), "{name}: {word}");
        }
        assert!(manifest.contains("computed from settings"), "{name}");
        assert!(manifest.contains("unsigned"), "{name}");
        if e["form"] == "phone" {
            assert!(!manifest.contains("Nothing on fire."));
            assert!(!manifest.contains("nothing to report"), "{name}");
            assert!(manifest.contains("rustmapper crawl"), "{name}");
            assert!(manifest.contains("fetched"), "{name}");
            assert!(manifest.contains("crawl complete"), "{name}");
        }
    }
}

#[test]
fn footer_record_and_shelf() {
    // v9.2 (L): `corrected through Notice N` alone; no figures on the shelf; the cable at PEN, not BRUSH.
    let b = built();
    let stats = read_json(&stats_path());
    let nn = stats
        .get("notices")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    for (name, e) in b.sheets() {
        if e["sheet"] != "footer" {
            continue;
        }
        let tx = e["text"].as_array().unwrap();
        let t = texts(tx);
        assert!(t.contains(&"good holding"), "{name}");
        assert!(!t.contains(&"14 · good holding"), "{name}");
        assert!(!tx.iter().any(|r| r["origin"] == "sounding"), "{name}");
        if nn > 0 && e["form"] != "phone" {
            let want = format!("corrected through Notice {nn}");
            assert!(t.contains(&want.as_str()), "{name}");
            let bad = format!("{nn} notices · corrected through Notice {nn}");
            assert!(!t.contains(&bad.as_str()), "{name}");
        }
    }
    let svg = b.file("footer-still-day.svg");
    let brush = Regex::new(r#"<path class="head"[^>]*stroke-width="3.4""#)
        .unwrap()
        .find_iter(&svg)
        .count();
    assert_eq!(
        svg.matches("stroke-width=\"3.4\"").count(),
        brush,
        "only the serpent's head is a BRUSH stroke"
    );
}

#[test]
fn folio_on_every_sheet() {
    let b = built();
    let rx = Regex::new(r"^CHART NO\. \d+ · SHEET [2-6]$").unwrap();
    for (name, e) in b.sheets() {
        let tx = e["text"].as_array().unwrap();
        let folios: Vec<&Value> = tx.iter().filter(|t| key(t) == Some("folio")).collect();
        assert_eq!(folios.len(), 1, "{name}");
        assert!(rx.is_match(s(folios[0])), "{name}: {}", s(folios[0]));
        let caps = tx
            .iter()
            .filter(|t| t["role"] == "label-caps" && key(t) != Some("folio"))
            .count();
        assert!(caps <= 1, "{name}");
    }
}

#[test]
fn phone_editions_are_redrawn() {
    let b = built();
    let semantic_floor = tokens::floors("phone").0 as f64;
    for sh in SHEETS {
        let desk = b.text_of(&format!("{sh}-day"));
        let phone = b.text_of(&format!("{sh}-phone-day"));
        // v9.2: the phone instruments carry every fitting and date the desk does, redrawn at the phone scale
        assert!(phone.len() <= desk.len(), "{sh}");
        assert_ne!(
            b.entry(&format!("{sh}-phone-day"))["h"],
            b.entry(&format!("{sh}-day"))["h"],
            "{sh}"
        );
        for t in phone {
            let size = n(&t["size"]);
            assert!(
                tokens::SCALE_PHONE.iter().any(|&p| p as f64 == size),
                "{sh}: {t}"
            );
            if truthy(&t["semantic"]) {
                assert!(size >= semantic_floor, "{t}");
            }
        }
    }
}
