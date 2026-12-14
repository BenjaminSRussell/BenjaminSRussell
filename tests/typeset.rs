//! Port of `tests/test_typeset.py` (classes ShapeTests, TextTests, SoundingTests, PathTests, BudgetTests) to
//! `bsr::typeset`. Test names are the Python method names without the `test_` prefix.
//!
//! Python's typeset module holds one global state (`begin_asset` resets it); here each test owns a
//! `Typeset` over the repository's fonts. Python's `text_width(s, font=, size=, tracking=)` (font form) is
//! `_advance(shape(s, font, size, tracking))`, which is `advance(&shape(..))` here.
//!
//! Not ported (src/typeset.rs ports only what the hero build uses; `runs()`, `sounding()`, `text_on_path()`,
//! the `FIGURES` registry and `exclude()` stay in Python for the on-request sheets):
//! - `TextTests.test_runs_sets_figures_in_condensed`: `runs()` is not in the Rust port.
//! - `TextTests.test_figures_registry`: `FIGURES` and `sounding()` are not in the Rust port.
//! - `SoundingTests.test_sounding_renders_subscript_glyph`, `test_sounding_truths`,
//!   `test_sounding_night_light_cut`, `test_sounding_fallback_without_encoded_subscripts`: `sounding()` is
//!   not in the Rust port.
//! - `PathTests.test_text_on_path_places_n_glyphs`, `test_text_on_path_spread_and_direction`,
//!   `test_text_on_path_radius_guard`: `text_on_path()` is not in the Rust port.
//! - `BudgetTests.test_glyph_count_and_budget`: it fills the glyph library with 30 `sounding()` calls.
//!
//! Ported in part (the rest needs the Python-only calls above):
//! - `check_type_flags_off_scale_and_semantic_11`: the clean second asset drops its `sounding(58, ...)`.
//! - `exclusions_and_exclude`: checks the text run's exclusion; `exclude("rose", ...)` has no Rust API.
//!
//! `kern_fix_balances_the_middot` swapped `T.KERN_FIX` for `{}` to get the unfixed gaps. KERN_FIX is a
//! private table in Rust, so the unfixed positions are recomputed from the shaped glyphs with the face's
//! own GPOS kern only (no hand kern or tracking applies at `size=None` without a role).

use bsr::pyfmt::Num;
use bsr::typeset::{Glyph, Opts, Typeset, advance};
use regex::Regex;
use serde_json::Value;
use std::path::Path;

fn ts(sheet: &str) -> Typeset {
    let mut t = Typeset::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    t.begin_asset(sheet, "");
    t
}

fn shape(t: &mut Typeset, s: &str, font: &str) -> Vec<Glyph> {
    t.shape(s, font, None, 0.0, None).unwrap()
}

/// `text_width(s, font=font, size=size, tracking=tracking)`
fn width(t: &mut Typeset, s: &str, font: &str, size: f64, tracking: f64) -> f64 {
    advance(&t.shape(s, font, Some(size), tracking, None).unwrap()).f()
}

fn ed(edition: &str) -> Opts<'_> {
    Opts {
        edition,
        ..Default::default()
    }
}

fn i(v: i64) -> Num {
    Num::I(v)
}

/// `_gaps(font, s, fix)`: visual gaps (font units) left and right of the middle dot in `s`.
fn gaps(t: &mut Typeset, font: &str, s: &str, fix: bool) -> (f64, f64) {
    let glyphs = shape(t, s, font);
    let f = &t.face(font).unwrap().font;
    let mut pen = 0.0;
    let mut pos: Vec<(String, f64, f64)> = Vec::new();
    for (k, g) in glyphs.iter().enumerate() {
        let dx = if fix {
            g.dx
        } else if k > 0 && g.inked() && glyphs[k - 1].inked() {
            f.kern(glyphs[k - 1].gid, g.gid)
        } else {
            0.0
        };
        pen += dx;
        if g.inked() {
            let b = f.bounds(g.gid);
            pos.push((g.name.clone(), pen + b.0, pen + b.2));
        }
        pen += g.adv;
    }
    let i = pos.iter().position(|p| p.0 == "periodcentered").unwrap();
    (pos[i].1 - pos[i - 1].2, pos[i + 1].1 - pos[i].2)
}

fn d_attr(svg: &str) -> String {
    Regex::new(r#" d="([^"]+)""#)
        .unwrap()
        .captures(svg)
        .unwrap()[1]
        .to_string()
}

fn last(t: &Typeset) -> Value {
    t.run_records().last().unwrap().clone()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

// ---------------------------------------------------------------------------------------------------------
// ShapeTests
// ---------------------------------------------------------------------------------------------------------

#[test]
fn liga_fire_is_one_glyph_fewer() {
    let mut t = ts("");
    for font in ["serif", "serif-italic"] {
        let g = shape(&mut t, "fire", font);
        assert_eq!(g.len(), 3, "{font}");
        assert_eq!(g[0].kind, "lig");
        assert!(g[0].name.contains('f'));
        assert!(g[0].name.contains('i'));
    }
    // office -> o ffi c e in the serif; Condensed has only fi
    let names: Vec<String> = shape(&mut t, "office", "serif")
        .into_iter()
        .map(|g| g.name)
        .collect();
    assert_eq!(names, ["o", "f_f_i", "c", "e"]);
    assert_eq!(shape(&mut t, "fire", "cond")[0].name, "fi");
}

#[test]
fn kern_pairs_nonzero_for_av_in_serif() {
    let mut t = ts("");
    assert!(shape(&mut t, "AV", "serif")[1].dx < -30.0);
    assert!(shape(&mut t, "AV", "cond")[1].dx < 0.0);
    assert_eq!(shape(&mut t, "AV", "plex")[1].dx, 0.0); // mono: no pairs, correctly
}

#[test]
fn kern_fix_balances_the_middot() {
    let mut t = ts("");
    for (font, s) in [
        ("serif-italic", "developer \u{b7} scraping"),
        ("serif-italic", "developer\u{2009}\u{b7}\u{2009}scraping"),
        ("serif", "developer \u{b7} scraping"),
        ("serif-italic", "of \u{b7} x"),
    ] {
        let (raw_l, raw_r) = gaps(&mut t, font, s, false);
        let (left, right) = gaps(&mut t, font, s, true);
        assert!(
            (left - right).abs() / left.max(right) <= 0.10,
            "{font} {s:?} {left} {right}"
        );
        assert!((raw_l - raw_r).abs() > (left - right).abs(), "{font} {s:?}");
    }
    assert!((shape(&mut t, "r\u{b7}", "serif-italic")[1].dx - 40.0).abs() <= 1e-6);
}

#[test]
fn tracking_not_added_after_space() {
    let mut t = ts("");
    let a = width(&mut t, "A", "cond", 13.0, 2.0);
    let b = width(&mut t, "B", "cond", 13.0, 2.0);
    let sp = width(&mut t, " ", "cond", 13.0, 0.0);
    let ab = width(&mut t, "A B", "cond", 13.0, 2.0);
    assert!((ab - (a + sp + b)).abs() < 5e-7);
    // between two inked glyphs the tracking IS added
    let tracked = width(&mut t, "AB", "cond", 13.0, 2.0);
    let plain = width(&mut t, "AB", "cond", 13.0, 0.0);
    assert!((tracked - (plain + 2.0)).abs() < 5e-7);
    // synthetic spaces: thin .20 em, hair .10 em, nbsp = space
    assert!((width(&mut t, "\u{2009}", "serif", 100.0, 0.0) - 20.0).abs() < 5e-7);
    assert!((width(&mut t, "\u{200a}", "serif", 100.0, 0.0) - 10.0).abs() < 5e-7);
    let nbsp = width(&mut t, "\u{a0}", "serif", 100.0, 0.0);
    let space = width(&mut t, " ", "serif", 100.0, 0.0);
    assert!((nbsp - space).abs() < 5e-8);
}

#[test]
fn hand_kern_display() {
    let mut t = ts("");
    let plain = t.shape("Ru", "serif", Some(176.0), 0.0, None).unwrap()[1].dx;
    let hand = t
        .shape("Ru", "serif", Some(176.0), 0.0, Some("display"))
        .unwrap()[1]
        .dx;
    assert!((hand - plain - (-20.0 * 176.0 / 1000.0)).abs() < 5e-7);
    let lifts: Vec<f64> = t
        .shape("Russell", "serif", Some(176.0), 0.0, Some("display"))
        .unwrap()
        .iter()
        .map(|g| g.dy)
        .collect();
    assert_eq!(lifts[lifts.len() - 1], -1.5);
    assert_eq!(lifts[lifts.len() - 2], 0.0);
}

// ---------------------------------------------------------------------------------------------------------
// TextTests (setUp: begin_asset("hero"))
// ---------------------------------------------------------------------------------------------------------

#[test]
fn text_grade_and_precision() {
    let mut t = ts("hero");
    let day = t
        .text("Scrapy Harbor", i(100), i(200), "title", &ed("day"))
        .unwrap();
    assert!(day.contains("paint-order=\"stroke\""));
    assert!(day.contains("stroke-width=\"0.22\""));
    let night = t
        .text("Scrapy Harbor", i(100), i(200), "title", &ed("night"))
        .unwrap();
    assert!(night.contains(&format!("stroke=\"{}\"", bsr::tokens::theme("night").paper)));
    assert!(night.contains("stroke-width=\"0.18\""));
    assert!(!night.contains("paint-order"));
    let big = t
        .text("Ben Russell", i(100), i(300), "display", &ed("day"))
        .unwrap();
    assert!(
        !d_attr(&big).contains('.'),
        "display paths are integer coordinates"
    );
    let small = t
        .text("Profile Shoal", i(100), i(300), "place-land", &ed("day"))
        .unwrap();
    assert!(
        !t.text("Ben", i(0), i(0), "display", &ed("day"))
            .unwrap()
            .contains("paint-order")
    );
    assert!(Regex::new(r"\d\.\d").unwrap().is_match(&d_attr(&small)));
}

#[test]
fn night_uses_light_cuts() {
    let mut t = ts("hero");
    t.begin_asset("log", "");
    t.text_use("12:04 crawl", i(10), i(20), "machine", &ed("night"))
        .unwrap();
    t.text_use("Fl R 4s", i(10), i(40), "label", &ed("night"))
        .unwrap();
    let defs = t.glyph_defs();
    assert!(defs.contains("g-plex-light-19-"));
    assert!(defs.contains("g-cond-light-19-"));
    assert!(!defs.contains("\"g-plex-19-"));
    t.begin_asset("log", "");
    t.text_use("12:04 crawl", i(10), i(20), "machine", &ed("day"))
        .unwrap();
    assert!(t.glyph_defs().contains("g-plex-19-"));
}

#[test]
fn text_use_one_use_per_glyph_with_xy() {
    let mut t = ts("hero");
    let out = t
        .text_use("Fl(3) 10s", i(50), i(60), "label", &ed("day"))
        .unwrap();
    let re = Regex::new(r##"<use href="#([^"]+)" x="([-\d.]+)" y="([-\d.]+)"/>"##).unwrap();
    let uses: Vec<String> = re.captures_iter(&out).map(|c| c[1].to_string()).collect();
    assert_eq!(uses.len(), "Fl(3)10s".len());
    assert!(uses.iter().all(|g| g.starts_with("g-cond-19-")));
}

#[test]
fn check_type_flags_off_scale_and_semantic_11() {
    let mut t = ts("hero");
    let size = |n| Opts {
        edition: "day",
        size: Some(Num::I(n)),
        ..Default::default()
    };
    t.text("fourteen", i(10), i(20), "label", &size(14))
        .unwrap();
    t.text_use("sixteen", i(10), i(40), "label", &size(16))
        .unwrap();
    let errs = t.check_type("day", "desk", "");
    assert!(
        errs.iter()
            .any(|e| e.contains("off scale") && e.contains("14")),
        "{errs:?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("below floor") && e.contains("16")),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.contains("not made by sounding()")),
        "{errs:?}"
    );
    t.begin_asset("hero", "");
    t.text("fine", i(10), i(20), "label", &ed("day")).unwrap();
    // (Python also set T.sounding(58, 100, 100, sub=3) here; sounding() is not in the Rust port.)
    assert_eq!(t.check_type("day", "desk", ""), Vec::<String>::new());
}

#[test]
fn check_type_serif_floor_within_and_caps_budget() {
    let mut t = ts("hero");
    let o13 = Opts {
        edition: "day",
        size: Some(Num::I(13)),
        ..Default::default()
    };
    t.text("Little Shoal", i(10), i(20), "place-water", &o13)
        .unwrap();
    let within = Opts {
        edition: "day",
        within: Some(vec![i(0), i(40), i(60), i(30)]),
        ..Default::default()
    };
    t.text("Soundings in commits", i(10), i(60), "label-caps", &within)
        .unwrap();
    t.text("Second stamp", i(10), i(90), "label-caps", &ed("day"))
        .unwrap();
    let chart_no = Opts {
        edition: "day",
        key: Some("chart-number".into()),
        ..Default::default()
    };
    t.text("Chart No. 7", i(10), i(120), "label-caps", &chart_no)
        .unwrap();
    // check_type("day"): the scale follows the edition (desk)
    let errs = t.check_type("day", "desk", "");
    assert!(
        errs.iter().any(|e| e.contains("serif below floor 25")),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.contains("leaves its box")),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.contains("label-caps runs")),
        "{errs:?}"
    );
}

#[test]
fn phone_scale() {
    let mut t = ts("hero");
    t.begin_asset("hero", "");
    t.text("Ben Russell", i(10), i(100), "display", &ed("phone-day"))
        .unwrap();
    let phone_night = Opts {
        edition: "phone-night",
        scale: Some("phone"),
        ..Default::default()
    };
    t.text_use("Scrapy Harbor", i(10), i(100), "label", &phone_night)
        .unwrap();
    // check_type("phone-night"): the scale follows the edition (phone)
    assert_eq!(
        t.check_type("phone-night", "phone", ""),
        Vec::<String>::new()
    );
    assert!(t.glyph_defs().contains("g-cond-light-26-"));
    let small = Opts {
        edition: "phone-day",
        scale: Some("phone"),
        size: Some(Num::I(13)),
        ..Default::default()
    };
    t.text_use("x", i(10), i(100), "label", &small).unwrap();
    assert!(!t.check_type("phone-day", "phone", "").is_empty());
}

#[test]
fn exclusions_and_exclude() {
    let mut t = ts("hero");
    t.text("Grafana Lt", i(100), i(100), "label", &ed("day"))
        .unwrap();
    // (Python also called T.exclude("rose", 500, 500, 120, 120); exclude() is not in the Rust port.)
    let ex = t.exclusions_named();
    assert_eq!(ex.len(), 1);
    let (x, y, w) = (f(&ex[0]["x"]), f(&ex[0]["y"]), f(&ex[0]["w"]));
    assert_eq!(x, 100.0);
    assert!(y < 100.0);
    assert!(w > 20.0);
    assert_eq!(ex[0]["name"], "text:Grafana Lt");
}

#[test]
fn label_caps_upper_and_tracking() {
    let mut t = ts("hero");
    let out = t
        .text_use(
            "Soundings in commits",
            i(10),
            i(10),
            "label-caps",
            &ed("day"),
        )
        .unwrap();
    let r = last(&t);
    assert_eq!(r["s"], "SOUNDINGS IN COMMITS");
    assert_eq!(r["tracked_spaces"], 0);
    assert!(out.contains("g-cond-19-83")); // S
}

#[test]
fn rotated_run_bbox() {
    let mut t = ts("hero");
    let o = Opts {
        edition: "day",
        rotate: Some(Num::I(-6)),
        ..Default::default()
    };
    t.text("pencil note", i(100), i(100), "note", &o).unwrap();
    let r = last(&t);
    assert_eq!(f(&r["rot"]), -6.0);
    assert!(f(&r["y0"]) < 100.0 - 17.0 * 0.6);
    assert!(f(&r["x1"]) - f(&r["x0"]) > 50.0);
}
