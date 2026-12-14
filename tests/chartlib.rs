//! Port of `tests/test_chartlib.py` to `bsr::chartlib`. Test names are the Python method names without the
//! `test_` prefix.
//!
//! `bsr::chartlib` holds only the parts of `scripts/chartlib/` the hero draws with: `fmt`, `compact_path`,
//! `smooth_path`, `Jitter`, the stroke emitter, `frame` (minute bars only), `paper`, `coastline`,
//! `coast_vignette`, `use` (`use_sym`) and `symbol_defs`. The contour field, placement, hatching and the
//! rest stay in Python and are not to be ported now, so the tests on them are not ported either.
//!
//! Not ported (no Rust counterpart):
//! - FieldTests, all seven (`single_bump_contour_closed_and_area`, `island_breaks_surface_with_shelf`,
//!   `from_soundings_reproduces_samples`, `ridge_solve_handles_clustered_points`, `lu_solve`,
//!   `bracket_test`, `coast_closes_everything`): `Field`, `Feature`, `Coast`, `contours`, `closed_check`,
//!   `lu_solve`, `bracket_test` and `band_of` are not in bsr.
//! - PathTests.`clip_polyline` (`clip_polyline`) and `contour_labels_and_draw` (`contours`,
//!   `contour_labels`, `break_anchor`, `draw_contours`).
//! - The `monotone_path` half of PathTests.`smooth_and_monotone_paths_have_sane_numbers`; the
//!   `smooth_path` half is ported.
//! - PlaceTests, all three (`solve_radii_converges`, `place_features_slots_halton_and_clearances`,
//!   `soundings_along_and_spot_heights`): `solve_radii`, `place_features`, `feature_polygons`,
//!   `dist_to_polyline`, `soundings_along`, `soundings_lean` and `spot_heights` are not in bsr.
//! - In SymbolTests.`strokes_only_from_W`: `serpent`, `two_ring_rose`, `course`, `restricted_line` and
//!   `track_lines` are not in bsr; the check runs over `symbol_defs`, `frame` and `paper`, the parts that
//!   are. (The test's `lbl` label callback is only used by those, so it is not ported.)
//! - In SymbolTests.`use_and_doubt`: `doubt` is not in bsr; the `use` lines are ported.
//! - In WaterTests.`tints_coast_danger_hatch`: `tint_bands`, `danger_lines`, `hatch` and `level_polygons`
//!   are not in bsr, and neither is the contour field the test drew its land from. The ported part feeds
//!   `coastline` and `coast_vignette` a hand-built island (a 96-gon of radius 60 at (600, 300), the Python
//!   test's island), and checks the same path counts.
//! - In WaterTests.`jitter_is_deterministic_and_keyed`: the `hatch` half of the byte-identical build; the
//!   `paper` half is ported.
//! - FurnitureTests.`course_samples_and_offsets` (`course_samples`, `compass_bearing`, `lateral_offset`),
//!   `frame_kinds` (Rust's `frame` draws only "minute-bars"; the "none", "broken" and "double" kinds the
//!   test compares are not in bsr) and `lettering_roles_exist` (`LETTERING` is not in bsr).
//!
//! `SYMBOL_NAMES`, `SLOOP_DETAIL` and `SLOOP_GLYPH` are Python constants with no Rust counterpart (the Rust
//! symbol library inlines them), so the symbol test lists the names here and reads the sloop paths out of
//! the emitted defs. `parse_path` is a Python test helper ("for tests/consumers"), copied below.
//! Python's integer Jitter seed 27 is the string "27" here: both key the stream as "27:<name>".

use bsr::chartlib::{
    Jitter, Pt, coast_vignette, coastline, compact_path, frame, paper, smooth_path, stroke,
    symbol_defs, use_sym,
};
use bsr::tokens::{self, DAY, NIGHT};
use regex::Regex;

/// `field.parse_path(d)`: absolute integer points of a compact path (closing Z ignored).
fn parse_path(d: &str) -> Vec<(i64, i64)> {
    let cmd_re = Regex::new(r"([MmLlHhVvZz])([^MmLlHhVvZz]*)").unwrap();
    let num_re = Regex::new(r"-?\d+(?:\.\d+)?").unwrap();
    let mut pts = Vec::new();
    let (mut x, mut y) = (0i64, 0i64);
    for c in cmd_re.captures_iter(d) {
        let nums: Vec<i64> = num_re
            .find_iter(&c[2])
            .map(|m| m.as_str().parse::<f64>().unwrap().trunc() as i64)
            .collect();
        match &c[1] {
            "M" | "L" => {
                for p in nums.chunks(2) {
                    (x, y) = (p[0], p[1]);
                    pts.push((x, y));
                }
            }
            "l" => {
                for p in nums.chunks(2) {
                    (x, y) = (x + p[0], y + p[1]);
                    pts.push((x, y));
                }
            }
            "h" => {
                for n in nums {
                    x += n;
                    pts.push((x, y));
                }
            }
            "v" => {
                for n in nums {
                    y += n;
                    pts.push((x, y));
                }
            }
            _ => {}
        }
    }
    pts
}

fn decimals_at_most_one(re: &str, svg: &str) {
    for c in Regex::new(re).unwrap().captures_iter(svg) {
        let n = &c[1];
        assert!(n.split('.').nth(1).unwrap().len() <= 1, "{n}");
    }
}

// ---------------------------------------------------------------------------------------------------------
// PathTests
// ---------------------------------------------------------------------------------------------------------

#[test]
fn compact_path_round_trips() {
    let pts: Vec<Pt> = vec![
        (100.4, 100.2),
        (120.6, 101.0),
        (140.1, 110.7),
        (160.0, 130.0),
        (150.0, 150.2),
        (120.0, 160.0),
        (100.0, 140.0),
        (90.3, 120.0),
    ];
    let d = compact_path(&pts, true, 1);
    assert!(d.starts_with("M100 100"), "{d}");
    assert!(d.ends_with('Z'), "{d}");
    let rounded: Vec<(i64, i64)> = pts
        .iter()
        .map(|&(x, y)| (x.round() as i64, y.round() as i64))
        .collect();
    assert_eq!(parse_path(&d), rounded);
    let tripled: Vec<Pt> = pts.iter().chain(&pts).chain(&pts).copied().collect();
    let d3 = compact_path(&tripled, false, 3);
    let back = parse_path(&d3);
    assert_eq!(back[0], (100, 100));
    assert_eq!(*back.last().unwrap(), (90, 120));
    // no decimals anywhere
    assert!(!d3.contains('.'), "{d3}");
}

#[test]
fn smooth_and_monotone_paths_have_sane_numbers() {
    let pts: Vec<Pt> = vec![
        (0.0, 0.0),
        (10.0, 5.0),
        (20.0, 3.0),
        (30.0, 9.0),
        (40.0, 9.0),
        (50.0, 2.0),
    ];
    let s = smooth_path(&pts, false, 1);
    assert!(s.starts_with("M0 0c"), "{s}");
    decimals_at_most_one(r"(-?\d+\.\d+)", &s);
}

// ---------------------------------------------------------------------------------------------------------
// SymbolTests
// ---------------------------------------------------------------------------------------------------------

/// `chartlib.SYMBOL_NAMES`
const SYMBOL_NAMES: [&str; 18] = [
    "sloop",
    "sloop-glyph",
    "can",
    "nun",
    "light",
    "flare",
    "traffic",
    "horn",
    "anchorage",
    "wreck",
    "waypoint",
    "station",
    "fix",
    "ldg",
    "halo",
    "correction",
    "rep",
    "ed",
];

/// The `d` attributes of the paths in `<g id="{id}">…</g>` (a group with no nested `<g>`).
fn group_paths(defs: &str, id: &str) -> Vec<String> {
    let g = Regex::new(&format!(r#"<g id="{}">(.*?)</g>"#, regex::escape(id)))
        .unwrap()
        .captures(defs)
        .unwrap_or_else(|| panic!("no group {id}"))[1]
        .to_string();
    Regex::new(r#"<path d="([^"]*)""#)
        .unwrap()
        .captures_iter(&g)
        .map(|c| c[1].to_string())
        .collect()
}

#[test]
fn symbol_defs_ids_prefixed_and_sloop_commands() {
    let defs = symbol_defs(&DAY, "hero", "day");
    let ids: Vec<String> = Regex::new(r#"id="([^"]+)""#)
        .unwrap()
        .captures_iter(&defs)
        .map(|c| c[1].to_string())
        .collect();
    for n in SYMBOL_NAMES {
        assert!(ids.contains(&format!("hero-sym-{n}")), "hero-sym-{n}");
    }
    assert!(ids.iter().all(|i| i.starts_with("hero-")), "{ids:?}");
    for want in ["hero-light-lit", "hero-traffic-lit", "hero-halo-lit"] {
        assert!(ids.iter().any(|i| i == want), "{want}");
    }
    assert!(!defs.contains("<pattern"));
    assert!(!defs.contains("filter"));
    let commands = Regex::new(r"[MLQCA]").unwrap();
    // SLOOP_DETAIL hull, main, jib: the first three paths of the detailed sloop
    let silhouette = group_paths(&defs, "hero-sym-sloop")[..3].concat();
    assert!(
        commands.find_iter(&silhouette).count() <= 12,
        "{silhouette}"
    );
    let glyph = group_paths(&defs, "hero-sym-sloop-glyph").concat(); // 31's exact paths
    assert!(commands.find_iter(&glyph).count() <= 12, "{glyph}");
    assert!(glyph.len() < silhouette.len());
    // day misregisters colour fills; night does not
    assert!(defs.contains("translate(0.6 0.4)"));
    assert!(!symbol_defs(&NIGHT, "hero", "night").contains("translate(0.6 0.4)"));
}

#[test]
#[allow(non_snake_case)]
fn strokes_only_from_W() {
    let theme = &DAY;
    let jit = Jitter::new("27", "t");
    let svg = symbol_defs(theme, "p", "day")
        + &frame(400, 300, theme, (18, 24))
        + &paper(400, 300, theme, "day", &jit).1;
    let w: Vec<f64> = ["HAIR", "PEN", "LINE", "BRUSH"]
        .iter()
        .map(|k| tokens::weight(k).unwrap())
        .collect();
    let widths: Vec<f64> = Regex::new(r#"stroke-width="([\d.]+)""#)
        .unwrap()
        .captures_iter(&svg)
        .map(|c| c[1].parse().unwrap())
        .collect();
    assert!(!widths.is_empty());
    assert!(widths.iter().all(|x| w.contains(x)), "{widths:?}");
    decimals_at_most_one(r#"[ "](-?\d+\.\d+)"#, &svg);
    let thin = std::panic::catch_unwind(|| stroke("THIN", "#000"));
    assert!(thin.is_err(), "an unknown stroke width is an error");
}

#[test]
fn use_and_doubt() {
    assert_eq!(
        use_sym("can", 10.0, 20.0, "ap", 1.0, 0.0),
        r##"<use href="#ap-sym-can" x="10" y="20"/>"##
    );
    assert!(use_sym("sloop", 0.0, 0.0, "ap", 1.4, -4.0).contains("rotate(-4)"));
}

// ---------------------------------------------------------------------------------------------------------
// WaterTests
// ---------------------------------------------------------------------------------------------------------

#[test]
fn tints_coast_danger_hatch() {
    let theme = &DAY;
    let jit = Jitter::new("27", "hero");
    // The Python test's island (r 60 at (600, 300)) as a hand-built polygon, standing in for its 0-contour.
    let land: Vec<Pt> = (0..96)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 96.0;
            (600.0 + 60.0 * a.cos(), 300.0 + 60.0 * a.sin())
        })
        .collect();
    assert_eq!(
        coastline(&[land.as_slice()], theme, 2)
            .matches("<path")
            .count(),
        2
    );
    let v = coast_vignette(
        &land,
        theme,
        &jit,
        6.0,
        &[5.0, 3.5, 2.0],
        &[0.5, 0.35, 0.25],
        &[1.5, 2.0, 2.0],
    );
    assert_eq!(v.matches("<path").count(), 3);
}

#[test]
fn jitter_is_deterministic_and_keyed() {
    let (mut a, mut b) = (
        Jitter::new("27", "hero/danger"),
        Jitter::new("27", "hero/danger"),
    );
    let sa: Vec<f64> = (0..5).map(|_| a.uniform(0.0, 1.0)).collect();
    let sb: Vec<f64> = (0..5).map(|_| b.uniform(0.0, 1.0)).collect();
    assert_eq!(sa, sb);
    assert_ne!(
        Jitter::new("27", "hero/x").uniform(0.0, 1.0),
        Jitter::new("27", "hero/y").uniform(0.0, 1.0)
    );
    assert_ne!(
        Jitter::new("27", "a").uniform(0.0, 1.0),
        Jitter::new("28", "a").uniform(0.0, 1.0)
    );
    // two identical builds are byte-identical
    let t = &NIGHT;
    let s1 = paper(1280, 740, t, "night", &Jitter::new("27", "p")).1;
    let s2 = paper(1280, 740, t, "night", &Jitter::new("27", "p")).1;
    assert_eq!(s1, s2);
}
