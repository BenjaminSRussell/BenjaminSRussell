//! Port of `tests/test_timeline.py` (the T4 motion engine) to `bsr::timeline`. Test names are the Python method
//! names without the `test_` prefix.
//!
//! `src/timeline.rs` ports only the part of scripts/timeline.py the ported sheets use, and its API differs where
//! Python had keyword defaults: `flash(character, begin, name)` takes the period from the character string only
//! (`flash("Fl(3)", 10)` is written `flash("Fl(3) 10s", ..)`, the same light), `every()` is continuous and not
//! additive, `fade_in()` always eases "settle", and `sail()` / `Sail::wrap()` take every argument. Python's
//! `draw_in(path_attrs, dur, begin)` is not ported; the tests that call it use the local `draw_in` below, which
//! makes the one `anim("stroke-dashoffset", [1, 0], dur, begin, ease="draw", cls="draw")` call Python's draws
//! (nothing at all in a still timeline, as in Python), so the Rust engine records and reports it.
//!
//! Not ported (no Rust counterpart; each ported test keeps every other assertion):
//! - `fl3_three_pulses_ends_dark`: `flash_schedule()` has no Rust function (the light's values/keyTimes are).
//! - `iso_oc_q`: wholly. The Rust timeline draws Fl and LFl only; Iso, Oc and Q are refused as "not ported".
//! - `wrap_and_tack`: `tack()` has no Rust function (the `Sail::wrap()` half is ported).
//! - `motion_false_returns_end_state`: `draw_in` goes through the local helper; `every(..., discrete=True)` and
//!   `prop()` / `still_value()` have no Rust counterpart, so that `every` call and the two `prop` assertions
//!   are left out.
//! - `loops_require_still`: the third case (`every()` with no `still=`) cannot be written: the Rust `every()`
//!   takes `still` as a required argument, and has no `discrete` flag.
//! - `every_and_flash_are_the_only_indefinite_emitters`: the count of the `repeatCount="indefinite"` literal
//!   in scripts/timeline.py is a check of the Python source, not of this port; `additive=True` has no Rust
//!   flag (it does not change the report).
//! - `no_syncbase`: wholly. Rust `begin` is an `f64`, so a syncbase begin ("arrive.end+0.4s") cannot be passed,
//!   and `timeline.SYNCBASE` has no Rust counterpart (the check's own SYNCBASE in `bsr::check::motion` is a
//!   different, private pattern).
//! - `hero_like_report`: `cue()` and `t()` have no Rust function; the two `cue`/`t` assertions are left out.
//! - `tokens_are_the_source`: the Rust timeline uses `bsr::tokens::{LOOP_PERIODS, QUANTUM}` directly (there is
//!   no copy to compare), and Rust has no `tokens.EASE`; the port checks `ease_spline` against the EASE table
//!   of scripts/tokens.py.
//! - `sample_path_commands`: `path_length()` has no Rust function; the port sums `flatten_path()` chords, which
//!   is what Python's `path_length` does.

use bsr::timeline::{AnimOpts, Timeline, ease_spline, flatten_path, sample_path};
use bsr::tokens::PAGE_PERIOD;
use regex::Regex;
use serde_json::Value;

const CUBIC: &str = "M0,0 C 50,100 100,100 150,0";
const COURSE: &str = "M1136,296 C1100,320 1070,340 1046,360 C980,410 930,450 900,470 C860,500 850,540 842,580 C830,600 790,570 776,556";

/// `T.Timeline(sheet)` with the defaults (motion on, not ambient).
fn tl(sheet: &str) -> Timeline {
    Timeline::new(sheet, true, false)
}

fn values(a: &str) -> Vec<String> {
    let re = Regex::new(r#"values="([^"]*)""#).unwrap();
    re.captures(a).unwrap()[1]
        .split(';')
        .map(String::from)
        .collect()
}

fn key_times(a: &str) -> Vec<f64> {
    let re = Regex::new(r#"keyTimes="([^"]*)""#).unwrap();
    re.captures(a).unwrap()[1]
        .split(';')
        .map(|x| x.parse().unwrap())
        .collect()
}

fn sv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// `tl.sail(d, begin, dur, n=n, ease=ease)` with Python's defaults (pitch -4, no settle, no name).
fn sail(
    t: &mut Timeline,
    d: &str,
    begin: f64,
    dur: f64,
    n: usize,
    ease: &str,
) -> bsr::timeline::Sail {
    t.sail(d, begin, dur, n, ease, -4.0, 0.0, None).unwrap()
}

/// Python's `draw_in(path_attrs, dur, begin)`: see the module comment.
fn draw_in(t: &mut Timeline, path_attrs: &str, dur: f64, begin: f64) -> String {
    if !t.motion() {
        return format!("<path {path_attrs}/>");
    }
    let a = t
        .anim_with(
            "stroke-dashoffset",
            sv(&["1", "0"]),
            dur,
            begin,
            AnimOpts {
                ease: Some(vec!["draw"]),
                cls: "draw",
                ..Default::default()
            },
        )
        .unwrap();
    format!(
        "<path {path_attrs} pathLength=\"1\" stroke-dasharray=\"1\" stroke-dashoffset=\"1\">{a}</path>"
    )
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

// ---------------------------------------------------------------- FlashTests

#[test]
fn fl3_three_pulses_ends_dark() {
    let mut t = tl("t");
    let a = t.flash("Fl(3) 10s", 0.0, "l").unwrap();
    let vals = values(&a);
    assert_eq!(vals, ["1", "0", "1", "0", "1", "0"]);
    assert_eq!(vals.last().unwrap(), "0");
    assert_eq!(vals.iter().filter(|v| *v == "1").count(), 3);
    assert_eq!(key_times(&a), [0.0, 0.05, 0.15, 0.2, 0.3, 0.35]);
    assert!(a.contains("repeatCount=\"indefinite\""));
    assert!(a.contains("calcMode=\"discrete\""));
}

#[test]
fn character_string_carries_period() {
    let mut t = tl("t");
    let a = t.flash("Fl R 4s", 2.0, "l").unwrap();
    assert!(a.contains("dur=\"4s\""));
    assert!(a.contains("begin=\"2s\""));
    assert_eq!(values(&a), ["1", "0"]);
}

#[test]
fn period_validated() {
    let mut t = tl("t");
    assert!(t.flash("Fl 7s", 0.0, "l").is_err());
    assert!(t.flash("Fl(4) 4s", 0.0, "l").is_err()); // four flashes do not fit in 4 s
}

#[test]
fn lights_share_instants() {
    let mut t = tl("t");
    t.flash("Fl G 4s", 0.0, "a").unwrap();
    t.flash("Fl R 4s", 2.0, "b").unwrap();
    t.flash("Fl G 4s", 0.0, "c").unwrap();
    t.flash("Fl R 4s", 2.0, "d").unwrap();
    let r = t.report();
    assert_eq!(r["indefinite"], 4);
    assert!((num(&r["repaints_per_s"]) - 1.0).abs() < 1e-7); // 0,0.5,2,2.5 per 4 s, shared
}

// ---------------------------------------------------------------- SailTests

#[test]
fn sail_is_animate_transform_with_n_values() {
    let mut t = tl("hero");
    let s = sail(&mut t, COURSE, 4.0, 24.0, 64, "settle");
    assert!(s.anim.contains("<animateTransform"));
    assert!(s.anim.contains("type=\"translate\""));
    assert!(!s.anim.contains("animateMotion"));
    assert!(!s.anim.contains("rotate=\"auto\""));
    let vals = values(&s.anim);
    assert_eq!(vals.len(), 64);
    let kts = key_times(&s.anim);
    assert_eq!(kts.len(), 64);
    assert_eq!(kts[0], 0.0);
    assert_eq!(*kts.last().unwrap(), 1.0);
    assert!(kts.windows(2).all(|w| w[1] >= w[0]));
    let int = Regex::new(r"^-?\d+ -?\d+$").unwrap();
    for v in &vals {
        assert!(int.is_match(v), "{v}"); // integer coordinates
    }
    assert_eq!(s.end, 28.0);
    assert_eq!(s.facing, -1); // the course runs west
    assert!(s.tacks.is_empty()); // no reversal on a westward course
    assert!(s.anim.contains("fill=\"freeze\""));
    assert_eq!(s.transform, "translate(1136 296)");
    assert_eq!(s.stop, (776, 556));
}

#[test]
fn sail_detects_reversal() {
    let mut t = tl("t");
    let s = sail(
        &mut t,
        "M100,100 L400,120 L150,300",
        4.0,
        20.0,
        32,
        "settle",
    );
    assert_eq!(s.tacks.len(), 1);
    assert!(t.on_grid(s.tacks[0]));
    assert_eq!(s.facing, 1);
}

#[test]
fn ease_warps_key_times() {
    let mut t = tl("t");
    let s = sail(&mut t, "M0,0 L100,0", 0.0, 10.0, 11, "settle");
    let kts = key_times(&s.anim);
    // settle is an ease-out: half the distance is covered well before half the time
    assert!(kts[5] < 0.35, "{kts:?}");
    let lin = sail(&mut t, "M0,0 L100,0", 0.0, 10.0, 11, "linear");
    assert!((key_times(&lin.anim)[5] - 0.5).abs() < 0.0005);
}

#[test]
fn wrap_and_tack() {
    let mut t = tl("t");
    let s = sail(
        &mut t,
        "M100,100 L400,120 L150,300",
        4.0,
        20.0,
        16,
        "settle",
    );
    let g = s.wrap("<path d='M0 0'/>", -4.0, true);
    assert!(g.contains("transform=\"translate(100 100)\""));
    assert!(g.contains("rotate(-4)"));
}

// ---------------------------------------------------------------- StillModeTests

#[test]
fn motion_false_returns_end_state() {
    let mut t = Timeline::new("hero", false, false);
    let mut parts = vec![
        t.fade_in("<path d=\"M0 0\"/>", 2.2, 0.25, 3.0).unwrap(),
        draw_in(&mut t, "d=\"M0 0 L1 1\" stroke=\"#000\"", 1.6, 0.2),
        t.reveal("<path d=\"M1 1\"/>", 2.6, None).unwrap(),
        t.flash("Fl(3) 10s", 0.0, "a").unwrap(),
        t.flash("Fl R 4s", 2.0, "b").unwrap(),
        t.anim("opacity", &["0", "1"], 0.4, 1.0).unwrap(),
        t.xform(
            "rotate",
            sv(&["12", "-4", "0"]),
            1.6,
            2.0,
            AnimOpts {
                ease: Some(vec!["sea"]),
                ..Default::default()
            },
        )
        .unwrap(),
        t.fixes(
            &[(0.0, 0.0), (10.0, 10.0), (20.0, 20.0)],
            0.0,
            4.0,
            Some(88.0),
            Some("<circle r=\"2\"/>"),
            "<circle r=\"3\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1\"/><circle r=\"0.9\" fill=\"currentColor\" stroke=\"none\"/>",
            None,
        )
        .unwrap(),
    ];
    let s = sail(&mut t, COURSE, 4.0, 24.0, 64, "settle");
    parts.push(s.wrap("<path d='M0 0'/>", -4.0, true));
    let doc = parts.concat();
    assert!(!doc.contains("<animate"));
    assert!(!doc.contains("<set"));
    assert_eq!(s.anim, "");
    assert_eq!(s.transform, "translate(776 556)"); // anchored
    assert!(doc.contains("transform=\"translate(20 20)\"")); // boat at the last fix
    assert!(!doc.contains("opacity=\"0\"")); // nothing hidden in the still
    assert_eq!(t.report()["class"], "still");
}

#[test]
fn loops_require_still() {
    let mut t = Timeline::new("t", false, false);
    // rules hold in still mode too
    assert!(
        t.every(
            "opacity",
            &[(0.0, "0", None), (1.0, "1", Some("settle"))],
            44.0,
            PAGE_PERIOD,
            Value::from(0)
        )
        .is_err()
    );
    assert!(
        t.anim_with(
            "opacity",
            sv(&["1", "0"]),
            4.0,
            0.0,
            AnimOpts {
                indefinite: true,
                key_times: Some(vec![0.0, 0.5]),
                discrete: true,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn null_timeline() {
    let mut t = Timeline::null("x", false);
    assert!(!t.motion());
    assert_eq!(t.flash("Fl 4s", 0.0, "l").unwrap(), "");
}

// ---------------------------------------------------------------- GridTests

#[test]
fn off_grid_begin_snaps() {
    let mut t = tl("t");
    let a = t.flash("Fl 4s", 2.3, "l").unwrap();
    assert!(a.contains("begin=\"2.5s\""), "{a}");
    assert_eq!(num(&t.report()["snapped"][0]["to"]), 2.5);
    let r = t.reveal("<g/>", 2.85, None).unwrap();
    assert!(r.contains("begin=\"3s\""), "{r}");
}

#[test]
fn off_grid_key_instant_raises() {
    let mut t = tl("t");
    assert!(
        t.anim_with(
            "opacity",
            sv(&["1", "0"]),
            4.0,
            0.0,
            AnimOpts {
                indefinite: true,
                key_times: Some(vec![0.0, 0.1]),
                discrete: true,
                still: Some(Value::from(1)),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        t.fixes(&[(0.0, 0.0), (1.0, 1.0)], 0.0, 4.2, None, None, "", None)
            .is_err()
    );
}

#[test]
fn continuous_one_shots_need_no_grid() {
    let mut t = tl("t");
    let a = t
        .anim_with(
            "opacity",
            sv(&["0", "1"]),
            0.4,
            2.3,
            AnimOpts {
                ease: Some(vec!["settle"]),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(a.contains("begin=\"2.3s\""), "{a}");
    assert_eq!(t.report()["snapped"], Value::Array(vec![]));
}

// ---------------------------------------------------------------- RuleTests

#[test]
fn every_and_flash_are_the_only_indefinite_emitters() {
    let mut t = Timeline::new("footer", true, true);
    t.every(
        "translate",
        &[
            (0.0, "0 30", None),
            (0.9, "0 0", Some("settle")),
            (1.5, "0 0", None),
            (2.4, "0 30", Some("draw")),
        ],
        44.0,
        PAGE_PERIOD,
        Value::from("0 30"),
    )
    .unwrap();
    t.flash("Fl 4s", 0.0, "l").unwrap();
    t.fade_in("<g/>", 1.0, 0.25, 3.0).unwrap();
    draw_in(&mut t, "d=\"M0 0\"", 1.6, 0.0);
    sail(&mut t, "M0,0 L10,10", 0.0, 24.0, 64, "settle");
    t.reveal("<g/>", 1.0, None).unwrap();
    let r = t.report();
    assert_eq!(r["indefinite"], 2);
    assert_eq!(r["class"], "ambient");
    assert_eq!(r["repaints_per_s"], "continuous");
}

#[test]
fn indefinite_only_on_opacity_transform() {
    let mut t = Timeline::new("t", true, true);
    assert!(
        t.anim_with(
            "fill",
            sv(&["#000", "#fff"]),
            4.0,
            0.0,
            AnimOpts {
                indefinite: true,
                still: Some(Value::from("#000")),
                discrete: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        t.every(
            "stroke-dashoffset",
            &[(0.0, "1", None), (2.0, "0", Some("draw"))],
            0.0,
            PAGE_PERIOD,
            Value::from(0)
        )
        .is_err()
    );
}

#[test]
fn continuous_loop_needs_ambient() {
    let segs = [
        (0.0, "0 0", None),
        (5.0, "0 -2", Some("sea")),
        (10.0, "0 0", Some("sea")),
    ];
    let mut t = tl("hero");
    assert!(
        t.every("translate", &segs, 0.0, 10.0, Value::from("0 0"))
            .is_err()
    );
    let mut amb = Timeline::new("footer", true, true);
    let a = amb
        .every("translate", &segs, 0.0, 10.0, Value::from("0 0"))
        .unwrap();
    assert!(a.contains("calcMode=\"spline\""), "{a}");
    assert!(a.contains("dur=\"10s\""), "{a}");
}

#[test]
fn geometry_rules() {
    let mut t = tl("t");
    assert!(
        t.anim_with(
            "cx",
            sv(&["0", "10"]),
            4.0,
            0.0,
            AnimOpts {
                indefinite: true,
                still: Some(Value::from(0)),
                discrete: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    t.anim("stroke-dashoffset", &["1", "0"], 6.0, 0.0).unwrap(); // too long: recorded, not raised
    let r = t.report();
    assert!(
        r["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap().contains("stroke-dashoffset"))
    );
    let mut ok = tl("t");
    draw_in(&mut ok, "d=\"M0 0\"", 1.6, 0.2);
    assert_eq!(ok.report()["violations"], Value::Array(vec![]));
}

#[test]
fn freeze_ins_have_base_opacity_zero() {
    let mut t = tl("t");
    assert!(
        t.fade_in("<g/>", 1.0, 0.25, 3.0)
            .unwrap()
            .starts_with("<g opacity=\"0\">")
    );
    assert!(
        t.reveal("<path d=\"M0 0\"/>", 1.0, None)
            .unwrap()
            .contains("opacity=\"0\"")
    );
    let glyphs: Vec<(String, f64)> = vec![
        ("<use href='#a'/>".into(), 8.0),
        ("<use href='#b'/>".into(), 8.0),
        ("".into(), 8.0),
        ("<use href='#c'/>".into(), 8.0),
    ];
    let (svg, end, times) = t.typed("ab c", 44.0, 7, &glyphs).unwrap();
    assert_eq!(svg.matches("opacity=\"0\"").count(), 3);
    assert_eq!(svg.matches("<set").count(), 3);
    assert_eq!(times.len(), 4);
    assert!(times[3] - times[2] > 0.16); // +space after a space
    assert!(end > *times.last().unwrap());
}

#[test]
fn typed_is_deterministic() {
    let glyphs: Vec<(String, f64)> = "ls -la"
        .chars()
        .map(|c| {
            (
                if c != ' ' {
                    format!("<use href='#{c}'/>")
                } else {
                    String::new()
                },
                8.0,
            )
        })
        .collect();
    let a = tl("t").typed("ls -la", 44.0, 3, &glyphs).unwrap();
    let b = tl("t").typed("ls -la", 44.0, 3, &glyphs).unwrap();
    let c = tl("t").typed("ls -la", 44.0, 4, &glyphs).unwrap();
    assert_eq!(a, b);
    assert_ne!(a.2, c.2);
}

// ---------------------------------------------------------------- SamplerTests

#[test]
fn sample_path_cubic() {
    let pts = sample_path(CUBIC, 9).unwrap();
    assert_eq!(pts.len(), 9);
    let (x0, _y0, h0) = pts[0];
    let (xn, yn, hn) = pts[8];
    assert!(x0.abs() < 5e-7);
    assert!((xn - 150.0).abs() < 5e-7);
    assert!(yn.abs() < 5e-7);
    assert!(h0 > 0.0); // heading down the sheet at the start
    assert!(hn < 0.0); // back up at the end
    assert!((pts[4].0 - 75.0).abs() < 5e-4); // symmetric curve: midpoint at x=75
    // equal arc spacing
    let d: Vec<f64> = (0..8)
        .map(|i| (pts[i].0 - pts[i + 1].0).hypot(pts[i].1 - pts[i + 1].1))
        .collect();
    let max = d.iter().cloned().fold(f64::MIN, f64::max);
    let min = d.iter().cloned().fold(f64::MAX, f64::min);
    assert!(max - min < 0.6);
}

#[test]
fn sample_path_commands() {
    for d in [
        "M0 0 L10 0 l0 10 H0 V0 Z",
        "M0,0 Q50,50 100,0",
        "m0 0 c10 10 20 10 30 0 s20 -10 30 0",
        "M0 0 Q10 10 20 0 T40 0",
    ] {
        assert_eq!(sample_path(d, 5).unwrap().len(), 5, "{d}");
    }
    assert!(sample_path("M0 0 A5 5 0 0 1 10 10", 3).is_err());
    let pts = flatten_path("M0 0 L3 4").unwrap();
    let len: f64 = pts
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum();
    assert!((len - 5.0).abs() < 5e-8);
}

// ---------------------------------------------------------------- ReportTests

#[test]
fn hero_like_report() {
    let mut t = tl("hero");
    for i in 0..4 {
        draw_in(&mut t, "d=\"M0 0\"", 1.6, 0.2 + 0.12 * i as f64);
    }
    t.fade_in("<g/>", 1.6, 0.65, 3.0).unwrap();
    t.xform(
        "rotate",
        sv(&["12", "-4", "0"]),
        1.6,
        2.0,
        AnimOpts {
            ease: Some(vec!["sea"]),
            key_times: Some(vec![0.0, 0.45, 1.0]),
            ..Default::default()
        },
    )
    .unwrap();
    t.reveal("<g/>", 2.6, None).unwrap();
    t.fade_in("<g/>", 3.6, 0.4, 3.0).unwrap();
    t.flash("Fl G 4s", 0.0, "g").unwrap();
    t.flash("Fl R 4s", 2.0, "r").unwrap();
    sail(&mut t, COURSE, 4.0, 24.0, 64, "settle");
    let r = t.report();
    assert_eq!(num(&r["opening_end_s"]), 4.0);
    assert_eq!(r["indefinite"], 2);
    assert_eq!(num(&r["repaints_per_s"]), 1.0);
    let last = r["continuous_windows"].as_array().unwrap().last().unwrap();
    assert_eq!((num(&last[0]), num(&last[1])), (0.2, 28.0)); // T4 §2.7: hero window 0–28 s
    assert_eq!(num(&r["longest_loop_s"]), 4.0);
    assert_eq!(r["violations"], Value::Array(vec![]));
    assert_eq!(r["class"], "lights");
}

#[test]
fn tokens_are_the_source() {
    // scripts/tokens.py EASE
    for (k, v) in [
        ("settle", "0.16 0.84 0.44 1"),
        ("draw", "0.4 0 0.2 1"),
        ("sea", "0.37 0 0.63 1"),
        ("linear", "0 0 1 1"),
    ] {
        assert_eq!(ease_spline(k), v, "{k}");
    }
}
