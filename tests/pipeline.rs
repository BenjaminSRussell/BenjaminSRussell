//! Port of `tests/test_pipeline.py` (classes BuildAssets, Gate, Publish) to the `bsr` binary and library.
//! Test names are the Python method names without the `test_` prefix.
//!
//! Python ran these on the `_blank` sheet. The Rust build has one sheet, the hero (the page's one chart);
//! `_blank` and the five supporting sheets stay in Python (src/build_assets.rs). So every build here is
//! the hero: eight editions (the six of `EDITION_NAMES` plus the two phone-still ones), 1280 wide on the
//! desk and 720 wide on the phone, their height following the data, where `_blank` had six at 1280x200 and
//! 720x120.
//!
//! The `Readme` class is already ported, 1:1 by name, in `tests/readme_unit.rs`.
//!
//! Not ported:
//! - `BuildAssets.test_report_hooks_fill_the_skeleton`: it appends a Python callable to the module-level
//!   `build_assets.report_hooks` list. bsr has no report-hook mechanism (the hero writes its own report
//!   entry), so there is nothing to register a hook with.
//! - The `load_sheet(name)` loop in `test_default_build_is_the_hero`: bsr does not load Python sheet
//!   modules. The port checks instead that bsr knows each sheet (it names it "not ported", not "no sheet
//!   module").
//! - `test_pencil_note_edition_builds_clean` built the `log` sheet, which bsr does not build. The port runs
//!   the same failure-path flags (`--no-sounding --heartbeat`) on the hero.

use bsr::build_assets::{ALL_SHEETS, SHEETS, last_sentence};
use bsr::edition::{EDITION_NAMES, HERO_EXTRA, STATS_SHA_PLACEHOLDER, file_name};
use regex::bytes::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn bsr(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bsr"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap()
}

fn text(o: &[u8]) -> String {
    String::from_utf8_lossy(o).into_owned()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// A temp folder removed on drop (`tearDown`).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("bsr-pipeline-{}-{name}", std::process::id()));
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

fn sha256_hex(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn write_json(p: &Path, v: &Value) {
    std::fs::write(p, serde_json::to_string(v).unwrap()).unwrap();
}

fn hero_editions() -> Vec<&'static str> {
    EDITION_NAMES
        .iter()
        .chain(HERO_EXTRA.iter())
        .copied()
        .collect()
}

// ---------------------------------------------------------------------------------------------------------
// BuildAssets
// ---------------------------------------------------------------------------------------------------------

/// `BuildAssets.build`: `bsr charts <sheets> --out <tmp>/v9 --report <tmp>/build-report.json -q [extra]`.
fn build(tmp: &Path, sheets: &[&str], extra: &[&str]) -> Output {
    let out = tmp.join("v9");
    let report = tmp.join("build-report.json");
    let mut args = vec!["charts"];
    args.extend_from_slice(sheets);
    args.extend_from_slice(&["--out", s(&out), "--report", s(&report), "-q"]);
    args.extend_from_slice(extra);
    bsr(&args)
}

#[test]
fn pencil_note_edition_builds_clean() {
    // The failure path of the chart workflow (survey failed: --no-sounding --heartbeat) builds with zero problems.
    let t = Tmp::new("pencil");
    let o = build(&t.0, &["hero"], &["--no-sounding", "--heartbeat"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let rep = read_json(&t.0.join("build-report.json"));
    assert_eq!(rep["problems"], json!([]));
    assert_eq!(rep["no_sounding"], json!(true));
}

#[test]
fn missing_module_is_a_failure() {
    let t = Tmp::new("missing");
    let o = build(&t.0, &["no_such_sheet"], &[]);
    assert_eq!(o.status.code(), Some(1), "the CLI exits 1");
    let rep = read_json(&t.0.join("build-report.json"));
    let problems = rep["problems"].as_array().unwrap();
    assert!(!problems.is_empty());
    assert!(
        problems
            .iter()
            .any(|p| p.as_str().unwrap().contains("no sheet module")),
        "{problems:?}"
    );
}

#[test]
fn blank_sheet_renders_six_editions() {
    // The hero: every edition, a report entry per file, each hashed, sized and stamped with the stats sha.
    let t = Tmp::new("editions");
    let o = build(&t.0, &["hero"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let eds = hero_editions();
    let mut files: Vec<String> = std::fs::read_dir(t.0.join("v9"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut want: Vec<String> = eds.iter().map(|e| file_name("hero", e)).collect();
    want.sort();
    assert_eq!(files, want);
    let rep = read_json(&t.0.join("build-report.json"));
    let sheets = rep["sheets"].as_object().unwrap();
    let names: BTreeSet<String> = sheets.keys().cloned().collect();
    let want: BTreeSet<String> = eds.iter().map(|e| format!("hero-{e}")).collect();
    assert_eq!(names, want);
    let stats_sha = sha256_hex(&std::fs::read(root().join("assets").join("stats.json")).unwrap());
    assert_eq!(rep["stats_sha"].as_str().unwrap(), stats_sha);
    let anim = Regex::new(r"<(animate|set)\b").unwrap();
    let mut heights: std::collections::HashMap<bool, i64> = std::collections::HashMap::new();
    for (name, e) in sheets {
        let svg = Path::new(e["svg"].as_str().unwrap());
        let svg = if svg.is_absolute() {
            svg.to_path_buf()
        } else {
            root().join(svg)
        };
        let data = std::fs::read(&svg).unwrap();
        assert_eq!(e["sha256"].as_str().unwrap(), sha256_hex(&data), "{name}");
        assert_eq!(e["bytes"].as_u64().unwrap() as usize, data.len(), "{name}");
        // The hero's height follows the data (one row per repository), so the width is pinned and the
        // height must agree across the desk (or phone) editions and with the file's own viewBox.
        let (w, h) = (e["w"].as_i64().unwrap(), e["h"].as_i64().unwrap());
        let phone = name.contains("phone");
        assert_eq!(w, if phone { 720 } else { 1280 }, "{name}");
        assert!(h > 0, "{name}");
        heights.entry(phone).or_insert(h);
        assert_eq!(heights[&phone], h, "{name}: editions disagree on height");
        let doc = String::from_utf8(data.clone()).unwrap();
        assert!(doc.contains(&format!("viewBox=\"0 0 {w} {h}\"")), "{name}");
        assert!(doc.contains(&stats_sha[..12]), "{name}");
        assert!(!doc.contains(STATS_SHA_PLACEHOLDER), "{name}");
        for key in [
            "text",
            "exclusions",
            "symbols_used",
            "legend",
            "lights",
            "features",
            "breaks",
        ] {
            assert!(e[key].is_array(), "{name}: {key}");
        }
        if name.contains("still") {
            assert!(!anim.is_match(&data), "{name}");
        }
    }
    // the poem is the hero's one line: the last sentence of its alt
    let poem = rep["poem"].as_array().unwrap();
    assert_eq!(poem.len(), 1, "{poem:?}");
    assert_eq!(
        poem[0].as_str().unwrap(),
        last_sentence(sheets["hero-day"]["alt"].as_str().unwrap())
    );
    assert!(!poem[0].as_str().unwrap().is_empty());
}

#[test]
fn two_builds_are_byte_identical() {
    let t = Tmp::new("twice");
    let read_all = || -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(t.0.join("v9"))
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        v.sort();
        v
    };
    let o = build(&t.0, &["hero"], &["--editions", "day,phone-night"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let first = read_all();
    let names: Vec<&str> = first.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["hero-day.svg", "hero-phone-night.svg"]);
    let o = build(&t.0, &["hero"], &["--editions", "day,phone-night"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let second = read_all();
    for ((n, a), (_, b)) in first.iter().zip(second.iter()) {
        assert!(a == b, "{n} differs between builds");
    }
}

#[test]
fn unknown_edition_rejected() {
    let t = Tmp::new("dusk");
    let o = build(&t.0, &["hero"], &["--editions", "dusk"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        text(&o.stderr).contains("unknown editions ['dusk']"),
        "{}",
        text(&o.stderr)
    );
}

#[test]
fn default_build_is_the_hero() {
    // D1: the default build is the page's one chart; the other sheets stay buildable by name (in Python).
    assert_eq!(SHEETS, ["hero"]);
    assert_eq!(ALL_SHEETS[0], "hero");
    for n in ["soundings", "approaches", "log", "instruments", "footer"] {
        assert!(ALL_SHEETS.contains(&n), "{n}");
    }
    let o = bsr(&["charts", "--list"]);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        text(&o.stdout).lines().next().unwrap(),
        "sheets: hero · on request: soundings approaches log instruments footer"
    );
    // each supporting sheet is known (its module exists), not "no sheet module"
    let t = Tmp::new("known");
    for name in &ALL_SHEETS[1..] {
        let o = build(&t.0, &[name], &[]);
        let err = text(&o.stderr);
        assert!(
            err.contains(&format!("sheet {name} is not ported to the Rust build")),
            "{name}: {err}"
        );
        assert!(!err.contains("no sheet module"), "{name}: {err}");
    }
}

// ---------------------------------------------------------------------------------------------------------
// Gate: a throw-away repo root (chart.toml and stats.json copied, a clean README, the hero build)
// ---------------------------------------------------------------------------------------------------------

/// `Gate.setUp`: chart.toml and stats.json copied into `d`, a clean README, the hero built into `d/assets`.
fn gate_setup(d: &Path) {
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::fs::copy(root().join("chart.toml"), d.join("chart.toml")).unwrap();
    std::fs::copy(
        root().join("assets").join("stats.json"),
        d.join("assets").join("stats.json"),
    )
    .unwrap();
    std::fs::write(
        d.join("README.md"),
        "# chart\n<!-- position:start -->\n<!-- position:end -->\n\
         <sub>since <!-- n:account_since -->Oct 2024<!-- /n --></sub>\n",
    )
    .unwrap();
    let o = bsr(&[
        "charts",
        "hero",
        "--out",
        s(&d.join("assets").join("v9")),
        "--report",
        s(&d.join("assets").join("build-report.json")),
        "--stats",
        s(&d.join("assets").join("stats.json")),
        "-q",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
}

struct Gate {
    tmp: Tmp,
}

impl Gate {
    fn new(name: &str) -> Gate {
        let tmp = Tmp::new(&format!("gate-{name}"));
        gate_setup(&tmp.0);
        Gate { tmp }
    }

    fn dir(&self) -> &Path {
        &self.tmp.0
    }

    fn out(&self) -> PathBuf {
        self.dir().join("assets").join("v9")
    }

    fn report(&self) -> PathBuf {
        self.dir().join("assets").join("build-report.json")
    }

    fn readme(&self) -> PathBuf {
        self.dir().join("README.md")
    }

    /// `check.main(only=only, tiers=("fast",), root=tmp, quiet=True)`
    fn run_gate(&self, only: &[&str]) -> i32 {
        self.run_gate_with(only, &[])
    }

    fn run_gate_with(&self, only: &[&str], extra: &[&str]) -> i32 {
        let only = only.join(",");
        let mut args = vec![
            "--root",
            s(self.dir()),
            "check",
            "--only",
            &only,
            "--tier",
            "fast",
            "-q",
        ];
        args.extend_from_slice(extra);
        bsr(&args).status.code().unwrap()
    }
}

#[test]
fn discovers_my_plugins() {
    let names: BTreeSet<&str> = bsr::check::plugins().iter().map(|p| p.name).collect();
    for n in ["xml", "size", "strings", "position", "expiry"] {
        assert!(names.contains(n), "{n} not in {names:?}");
    }
}

#[test]
fn clean_build_passes_xml_size_strings() {
    let g = Gate::new("clean");
    assert_eq!(g.run_gate(&["xml", "size", "strings", "expiry"]), 0);
}

#[test]
fn readme_placeholder_and_banned_figure_fail() {
    let g = Gate::new("placeholder");
    let mut readme = std::fs::read_to_string(g.readme()).unwrap();
    readme.push_str("<p>⟨role⟩</p>\n");
    std::fs::write(g.readme(), readme).unwrap();
    assert_eq!(g.run_gate(&["position"]), 1);
    // a hand-typed figure outside n: markers
    std::fs::write(g.readme(), "# chart\n<sub>since Oct 2024</sub>\n").unwrap();
    assert_eq!(g.run_gate(&["strings"]), 1);
}

#[test]
fn position_empty_is_a_warning() {
    let g = Gate::new("position");
    assert_eq!(g.run_gate(&["position"]), 2);
}

#[test]
fn unmeasured_figure_on_the_hero_fails() {
    // D5: a text run on the hero whose report truth is not measured fails the strings check.
    let g = Gate::new("unmeasured");
    let mut rep = read_json(&g.report());
    rep["sheets"]["hero-day"]["text"] = json!([
        {"s": "UNSURVEYED", "truth": null},
        {"s": "12,440", "truth": "measured"}
    ]);
    write_json(&g.report(), &rep);
    assert_eq!(
        g.run_gate(&["strings"]),
        0,
        "labels and measured figures pass"
    );
    rep["sheets"]["hero-day"]["text"]
        .as_array_mut()
        .unwrap()
        .push(json!({"s": "4,096", "truth": "illustrative"}));
    write_json(&g.report(), &rep);
    assert_eq!(g.run_gate(&["strings"]), 1);
    // off the page: its figures are its own
    let sheets = rep["sheets"].as_object_mut().unwrap();
    let entry = sheets.remove("hero-day").unwrap();
    sheets.insert("log-day".into(), entry);
    write_json(&g.report(), &rep);
    assert_eq!(g.run_gate(&["strings"]), 0);
}

#[test]
fn broken_svg_fails() {
    let g = Gate::new("broken");
    let path = g.out().join("hero-day.svg");
    let mut svg = std::fs::read(&path).unwrap();
    svg.extend_from_slice(b"<unclosed>");
    std::fs::write(&path, svg).unwrap();
    assert_eq!(g.run_gate(&["xml"]), 1);
    assert_eq!(
        g.run_gate(&["size"]),
        1,
        "sha256 no longer matches the report"
    );
}

#[test]
fn unprefixed_id_and_banned_word_fail() {
    let g = Gate::new("unprefixed");
    let path = g.out().join("hero-night.svg");
    let svg = std::fs::read_to_string(&path).unwrap().replace(
        "</svg>",
        "<rect id=\"loose\" width=\"1\" height=\"1\"/><!-- Here be dragons --></svg>",
    );
    std::fs::write(&path, svg).unwrap();
    assert_eq!(g.run_gate(&["xml"]), 1);
    assert_eq!(g.run_gate(&["strings"]), 1);
}

#[test]
fn nothing_to_check_is_exit_3() {
    let g = Gate::new("empty");
    let empty = g.dir().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(g.run_gate_with(&["xml"], &["--out-dir", s(&empty)]), 3);
}

// ---------------------------------------------------------------------------------------------------------
// Publish
// ---------------------------------------------------------------------------------------------------------

/// `Publish.setUp`: the hero built into `<tmp>/assets/v9`, its report at `<tmp>/assets/build-report.json`.
fn publish_setup(name: &str) -> Tmp {
    let t = Tmp::new(&format!("pub-{name}"));
    let o = bsr(&[
        "charts",
        "hero",
        "--out",
        s(&t.0.join("assets").join("v9")),
        "--report",
        s(&t.0.join("assets").join("build-report.json")),
        "-q",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    t
}

#[test]
fn collect_lists_exactly_the_report() {
    let t = publish_setup("collect");
    let report = t.0.join("assets").join("build-report.json");
    let social = t.0.join("social");
    let files = bsr::publish::collect(&t.0, &report, &social).unwrap();
    let dsts: Vec<&str> = files.iter().map(|(_, d)| d.as_str()).collect();
    assert_eq!(*dsts.last().unwrap(), "build-report.json");
    assert_eq!(dsts.len(), hero_editions().len() + 1);
    assert!(
        dsts[..dsts.len() - 1]
            .iter()
            .all(|d| d.starts_with("assets/v9/hero-") && d.ends_with(".svg")),
        "{dsts:?}"
    );
    // Python's stage(): bsr stages inside `publish`; a dry run builds the tree and lists it, pushing nothing.
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .args(args)
            .current_dir(&t.0)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", text(&o.stderr));
    };
    git(&["init", "-q"]);
    let o = bsr(&[
        "--root",
        s(&t.0),
        "publish",
        "--dry-run",
        "--report",
        s(&report),
        "--social",
        s(&social),
    ]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}{}", text(&o.stderr));
    assert!(
        out.starts_with(&format!("publishing {} files, ", dsts.len())),
        "{out}"
    );
    let listed: Vec<&str> = out
        .lines()
        .filter_map(|l| l.split_once(" KB  ").map(|(_, p)| p))
        .collect();
    assert!(listed.contains(&"assets/v9/hero-day.svg"), "{out}");
    assert!(listed.contains(&"build-report.json"), "{out}");
    assert_eq!(listed.len(), dsts.len(), "{out}");
    assert!(
        out.contains("dry run: no ref updated, nothing pushed"),
        "{out}"
    );
}

#[test]
fn refuses_half_built_sets() {
    let t = publish_setup("half");
    let report = t.0.join("assets").join("build-report.json");
    let social = t.0.join("social");
    std::fs::remove_file(t.0.join("assets").join("v9").join("hero-day.svg")).unwrap();
    let e = bsr::publish::collect(&t.0, &report, &social).unwrap_err();
    assert!(
        e.render().contains("which is not on disk"),
        "{}",
        e.render()
    );
    let mut rep = read_json(&report);
    rep["problems"] = json!(["x"]);
    write_json(&report, &rep);
    let e = bsr::publish::collect(&t.0, &report, &social).unwrap_err();
    assert_eq!(
        e.render(),
        "ERROR: build report lists 1 problem(s); not publishing"
    );
}
