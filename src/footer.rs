//! Port of `scripts/sheets/footer.py`: Sheet 6, the limit of survey. The water leaves the sheet through a break
//! in the neat line; a sloop arrives and anchors short of the limit line; beyond it the ground is hatched
//! UNSURVEYED. The only ambient sheet (swell, hull, mist, a 96 s serpent). The phone editions are the static end
//! state redrawn at the phone scale.

use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::chartlib::{self as c, Jitter};
use crate::edition::{self as E, Edition, fmt};
use crate::pyfmt::Num;
use crate::pyv::{self, get, truthy};
use crate::timeline::{AnimOpts, Timeline};
use crate::tokens::Theme;
use crate::typeset::{Opts, Typeset};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const NAME: &str = "footer";
pub const KIND: &str = "edge";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 320)
    } else {
        (1280, 270)
    }
}

static BREAKS: &[(&str, &str, &str)] = &[
    (
        "Broken neat line",
        "chartlib.frame 'broken' (minute bars at 14/20, the foot at 240 so the folio row sits clear below); the right rules stop where the water falls off the sheet",
        "the chart ends here (16, 27); v9.2: the set's one neat line",
    ),
    (
        "Ambient motion",
        "swell, hull, mist and a 96 s serpent loop continuously",
        "the one ambient sheet, ≤ 4 ms/frame (12, decision 10)",
    ),
    (
        "No figures on the shelf",
        "`good holding` at the anchor, no depth, no soundings toward the limit",
        "v9.2 (art 9, J4): a figure wants a unit line and this sheet's one caps run is the limit label; the shelf is drawn, not sounded",
    ),
    (
        "Cable and lip at PEN",
        "the anchor cable a dotted PEN line from the stern to the anchor ring; the lip of the fall at PEN",
        "v9.2 (art 9): the BRUSH lip read as a stray black hook at the anchorage pool",
    ),
    (
        "The sloop is drawn, not <use>d",
        "hull, main, jib from chartlib.SLOOP_DETAIL",
        "the main must luff on its own; the anchor is the sheet's <use> symbol",
    ),
    (
        "Inline lettering on the desk editions",
        "typeset.text(), one <path> per run, no glyph library",
        "the only sheet that repaints every frame: 3.3 ms/frame instead of 4.2 (12's 4 ms budget), +20 KB raw",
    ),
    (
        "The line of prose at the thesis role's 41 px",
        "530 px wide at x 48, baseline 78, clear of the water and the chart note",
        "v9.1: 28 px is off the desk scale; 41 prints at 28 on the page, which is what 28 was meant to be",
    ),
    (
        "Index caption above its box",
        "INDEX OF SHEETS at baseline 158, the box 166→226",
        "at 19 px the caption under the box ran into its bottom rule and the neat line at 240",
    ),
];

const HY: i64 = 150; // the water surface
const WX0: i64 = 264; // the water starts right of the margin notes (prose, index)
const EDGE: i64 = 1040; // where the water leaves the sheet
const LIMIT_X: i64 = 1000; // the limit of survey
const ARRIVE: (f64, f64) = (40.0, 24.0);
const ANCHOR_X: i64 = 950;
const START_X: i64 = 330;
const SERPENT_AT: f64 = 84.0;
const RIPPLE_AT: f64 = 86.5;

/// `footer` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Footer;

type R<T> = Result<T, String>;

fn ve(e: String) -> String {
    format!("ValueError: {e}")
}

/// `_copy(cfg, key, default)`
fn copy(cfg: &Value, key: &str, default: &str) -> String {
    let v = get(get(cfg, "copy"), key);
    if truthy(v) {
        pyv::to_str(v)
    } else {
        default.to_string()
    }
}

fn seed_of(cfg: &Value) -> String {
    let chart = get(cfg, "chart");
    if pyv::has(chart, "seed") {
        pyv::to_str(get(chart, "seed"))
    } else {
        "27".into()
    }
}

/// `int(data.get("repo_count") or len(data.get("repos") or []))`
fn chart_no(data: &Value) -> R<i128> {
    let rc = get(data, "repo_count");
    if truthy(rc) {
        pyv::int_of(rc).map_err(|e| e.msg().to_string())
    } else {
        Ok(pyv::list(get(data, "repos")).len() as i128)
    }
}

/// `_loop(tl, kind_or_attr, segs, begin, period, still, base)`: (animation, the element's static value).
fn lp(
    tl: &mut Timeline,
    kind_or_attr: &str,
    segs: &[(f64, &str, Option<&str>)],
    begin: f64,
    period: f64,
    still: Value,
    base: &str,
) -> R<(String, String)> {
    let still_s = pyv::to_str(&still);
    let a = tl
        .every(kind_or_attr, segs, begin, period, still)
        .map_err(ve)?;
    Ok((
        a,
        if tl.motion() {
            base.to_string()
        } else {
            still_s
        },
    ))
}

static G_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(/?)g\b[^>]*?(/?)>").unwrap());
static SERPENT_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(<(?:path|circle) class="([\w-]+)"[^>]*/>)"#).unwrap());
static SYM_HREF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"href="#footer-sym-([\w-]+)""##).unwrap());
static URL_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https?://(www\.)?").unwrap());

/// `_symbols(theme, edition, names)`: only the sheet's own symbols out of `symbol_defs`.
fn symbols(theme: &Theme, edition: &str, names: &[&str]) -> String {
    let full = c::symbol_defs(theme, NAME, edition);
    let mut out = String::new();
    for n in names {
        let Some(start) = full.find(&format!("<g id=\"{NAME}-sym-{n}\">")) else {
            continue;
        };
        let (mut depth, mut i) = (0i64, start);
        while let Some(m) = G_TAG.captures_at(&full, i) {
            if &m[1] == "/" {
                depth -= 1;
            } else if &m[2] != "/" {
                depth += 1;
            }
            i = m.get(0).unwrap().end();
            if depth == 0 {
                out.push_str(&full[start..i]);
                break;
            }
        }
    }
    out
}

/// `_wave_y(x, x0, hy)`: y of the swell wave at x, at phase 0 (integral x).
fn wave_y(x: i64, x0: i64, hy: i64) -> f64 {
    let k = (x - x0).div_euclid(48);
    let u = (x - (x0 + 48 * k)) as f64 / 48.0;
    (hy + 9) as f64 - 10.0 * u * (1.0 - u)
}

/// `_shelf(x0, hy, xa, xb, edge, bottom, theme)`: tint A from xa to xb, tint B from xb over the lip.
fn shelf(x0: i64, hy: i64, xa: i64, xb: i64, edge: i64, bottom: i64, t: &Theme) -> String {
    let top = |a: i64, b: i64| -> (String, (f64, f64)) {
        let mut pts: Vec<(f64, f64)> = (a..b)
            .step_by(4)
            .map(|x| (x as f64, wave_y(x, x0, hy)))
            .collect();
        pts.push((b as f64, wave_y(b, x0, hy)));
        let d: String = pts[1..]
            .iter()
            .map(|(x, y)| format!("L{} {}", fmt(*x), fmt(*y)))
            .collect();
        (d, pts[0])
    };
    let (ta, pa) = top(xa, xb);
    let (tb, pb) = top(xb, edge);
    format!(
        "<path d=\"M{} {}{ta}V{}H{}Z\" fill=\"{}\"/><path d=\"M{} {}{tb}c10 0 16 4 19 12c3 8 4 24 4 42V{}H{}Z\" fill=\"{}\"/>",
        fmt(pa.0),
        fmt(pa.1),
        fmt(bottom as f64),
        fmt(xa as f64),
        t.shallow_a,
        fmt(pb.0),
        fmt(pb.1),
        fmt(bottom as f64),
        fmt(xb as f64),
        t.shallow_b
    )
}

fn stroke(key: &str, color: &str, opacity: Option<f64>, dash: Option<&str>, caps: &str) -> String {
    c::stroke_full(key, color, opacity, dash, None, caps, None)
}

/// `_sloop_parts(theme, tl, luff_at, scale)`: the sloop from chartlib's paths, the main able to luff.
fn sloop_parts(t: &Theme, tl: &mut Timeline, luff_at: Option<f64>, scale: f64) -> R<String> {
    let p = c::sloop_detail;
    let pen = c::stroke("PEN", t.ink);
    let hull = format!("<path d=\"{}\" fill=\"{}\"/>", p("hull"), t.ink);
    let jib = format!("<path d=\"{}\" fill=\"{}\" {pen}/>", p("jib"), t.paper);
    let rig = format!(
        "<path d=\"{}{}\" fill=\"none\" {pen}/>",
        p("mast"),
        p("tiller")
    );
    let dot = format!("<circle r=\"1.2\" fill=\"{}\"/>", t.ink);
    let mut main = format!("<path d=\"{}\" fill=\"{}\"/>", p("main"), t.accent);
    if let Some(at) = luff_at {
        let luff = tl
            .xform(
                "scale",
                vec!["1 1".into(), "0.6 1".into(), "1 1".into()],
                0.8,
                at,
                AnimOpts {
                    ease: Some(vec!["draw", "settle"]),
                    key_times: Some(vec![0.0, 0.5, 1.0]),
                    ..Default::default()
                },
            )
            .map_err(ve)?;
        main = format!(
            "<g transform=\"translate(3 0)\"><g>{luff}<g transform=\"translate(-3 0)\">{main}</g></g></g>"
        );
    }
    let inner = hull + &main + &jib + &rig + &dot;
    Ok(if scale != 1.0 {
        format!("<g transform=\"scale({})\">{inner}</g>", fmt(scale))
    } else {
        inner
    })
}

/// `_serpent(theme, tl)`: chartlib.serpent with each part rising head-first, 96 s period.
fn serpent(t: &Theme, tl: &mut Timeline) -> R<String> {
    let sp = c::serpent(t);
    let mut by: Vec<(String, String)> = Vec::new();
    for m in SERPENT_TAG.captures_iter(&sp) {
        let (tag, cls) = (m[1].to_string(), m[2].to_string());
        match by.iter_mut().find(|(k, _)| *k == cls) {
            Some(e) => e.1 = tag,
            None => by.push((cls, tag)),
        }
    }
    let part = |k: &str| {
        by.iter()
            .find(|(c, _)| c == k)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    };
    let groups = [
        (part("head") + &part("eye"), 0.0),
        (part("hump-2"), 0.25),
        (part("hump-1"), 0.5),
    ];
    let mut out = String::from("<g class=\"serpent\" fill=\"none\">");
    for (inner, delay) in groups {
        let inner = inner
            .replace("stroke-linejoin=", "stroke-opacity=\".7\" stroke-linejoin=")
            .replace(
                "<circle class=\"eye\"",
                "<circle fill-opacity=\".7\" class=\"eye\"",
            );
        let mut segs: Vec<(f64, &str, Option<&str>)> = Vec::new();
        if delay != 0.0 {
            segs.push((0.0, "0 40", None));
        }
        segs.extend([
            (delay, "0 40", Some("settle")),
            (delay + 0.9, "0 0", None),
            (delay + 1.5, "0 0", Some("draw")),
            (delay + 2.4, "0 40", None),
        ]);
        let (a, base) = lp(
            tl,
            "translate",
            &segs,
            SERPENT_AT,
            96.0,
            json!("0 40"),
            "0 40",
        )?;
        out.push_str(&format!(
            "<g transform=\"translate({base})\">{a}{inner}</g>"
        ));
    }
    out.push_str("</g>");
    Ok(out)
}

struct Tx<'a> {
    ed: &'a Edition,
}

impl Tx<'_> {
    fn opts<'b>(&self, fill: &'b str) -> Opts<'b> {
        Opts {
            fill: Some(fill),
            edition: self.ed.theme.edition,
            scale: Some(self.ed.scale),
            ..Default::default()
        }
    }
}

fn i(v: i64) -> Num {
    Num::I(v)
}

fn desk(ctx: &mut Ctx) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let (data, cfg) = (ctx.data, ctx.cfg);
    let (w, h) = size("desk");
    let mut own = Timeline::null(NAME, true);
    let tl: &mut Timeline = if ed.motion { &mut *ctx.tl } else { &mut own };
    let k: &mut Typeset = &mut *ctx.k;
    let jit = Jitter::new(&seed_of(cfg), "footer");
    let chart_no = chart_no(data)?;
    let n_notices = pyv::list(get(data, "notices")).len();
    let dark = ed.dark();
    let txo = Tx { ed };
    let tx = |k: &mut Typeset, s: &str, x: Num, y: Num, role: &str, o: Opts| -> R<String> {
        k.text(s, x, y, role, &o).map_err(ve)
    };

    let mut defs = vec![
        symbols(t, ed.name, &["anchorage"]),
        format!(
            "<clipPath id=\"sea\"><rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{HY}\"/></clipPath>"
        ),
        format!(
            "<clipPath id=\"swell\"><rect x=\"{WX0}\" y=\"{}\" width=\"{}\" height=\"30\"/></clipPath>",
            HY - 12,
            EDGE - WX0
        ),
    ];
    let mut out: Vec<String> = Vec::new();

    // ---- index of sheets (27): the page's six sheets, this one filled
    let (ix, iy, iw, ih) = (48i64, 166i64, 200i64, 60i64);
    out.push(format!(
        "<rect x=\"{ix}\" y=\"{iy}\" width=\"{iw}\" height=\"{ih}\" fill=\"{}\" {}/>",
        t.paper,
        stroke("PEN", t.ink, Some(0.8), None, "butt")
    ));
    let (cw, ch) = (iw as f64 / 3.0, ih as f64 / 2.0);
    out.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
        fmt(ix as f64 + 2.0 * cw),
        fmt(iy as f64 + ch),
        fmt(cw),
        fmt(ch),
        t.land
    ));
    let mut grid: String = [1.0, 2.0]
        .iter()
        .map(|kk| format!("M{} {iy}v{ih}", fmt(ix as f64 + kk * cw)))
        .collect();
    grid.push_str(&format!("M{ix} {}h{iw}", fmt(iy as f64 + ch)));
    out.push(format!(
        "<path d=\"{grid}\" fill=\"none\" {}/>",
        stroke("HAIR", t.ink, Some(0.5), None, "butt")
    ));
    for kk in 0..6i64 {
        let (cc, rr) = (kk % 3, kk / 3);
        let fill = if kk == 5 { t.ink } else { t.muted };
        out.push(tx(
            k,
            &(kk + 1).to_string(),
            Num::F(ix as f64 + (cc as f64 + 0.5) * cw),
            Num::F(iy as f64 + (rr as f64 + 0.5) * ch + 4.5),
            "label",
            Opts {
                anchor: Some("middle"),
                ..txo.opts(fill)
            },
        )?);
    }
    k.exclude("index", i(ix), i(iy), i(iw), i(ih));

    // ---- unsurveyed ground beyond the limit: land under hand-ruled hatch
    for (n, rect) in [(LIMIT_X, 30, 260, 120), (1120, HY, 146, 76)]
        .into_iter()
        .enumerate()
    {
        let (x, y, rw, rh) = rect;
        out.push(format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{rw}\" height=\"{rh}\" fill=\"{}\"/>",
            t.land
        ));
        let (hd, hb) = c::hatch_rect(
            (x as f64, y as f64, rw as f64, rh as f64),
            t,
            &mut jit.sub(&format!("hatch{n}")),
            "unsurveyed",
            &format!("unsurv{n}"),
        );
        defs.push(hd);
        out.push(hb);
    }
    out.push(tx(
        k,
        "UNSURVEYED",
        i(1130),
        i(72),
        "label",
        txo.opts(t.ink2),
    )?);

    // ---- the water: shelf tints, surface line, swell, lip, fall lines
    out.push(shelf(WX0, HY, LIMIT_X - 24, LIMIT_X, EDGE, 226, t));
    out.push(format!(
        "<path d=\"M{WX0} {HY}H{EDGE}\" fill=\"none\" {}/>",
        stroke(
            "PEN",
            t.ink,
            if dark { Some(0.9) } else { None },
            None,
            "butt"
        )
    ));
    let waves = "q24 -5 48 0".repeat(((EDGE - WX0) / 48 + 2) as usize);
    let (a, base) = lp(
        tl,
        "translate",
        &[(0.0, "0 0", Some("sea")), (10.0, "-48 0", None)],
        0.0,
        10.0,
        json!("0 0"),
        "0 0",
    )?;
    out.push(format!(
        "<g clip-path=\"url(#swell)\"><path d=\"M{WX0} {}{waves}\" fill=\"none\" transform=\"translate({base})\" {}>{a}</path></g>",
        HY + 9,
        c::stroke_o("HAIR", t.ink, 0.45)
    ));
    out.push(format!(
        "<path d=\"M{EDGE} {HY}c10 0 16 4 19 12c3 8 4 24 4 42\" fill=\"none\" {}/>",
        stroke(
            "PEN",
            t.ink,
            if dark { Some(0.9) } else { None },
            None,
            "round"
        )
    ));
    let falls = format!(
        "M1046 {}L1044 226M1053 {}L1055 226M1060 {}L1066 226",
        HY + 14,
        HY + 16,
        HY + 20
    );
    out.push(format!(
        "<path d=\"{falls}\" fill=\"none\" {}/>",
        stroke("HAIR", t.ink, Some(0.6), Some("TRACK"), "round")
    ));
    // mist at the fall: three arcs fading on the 10 s grid, drifting up together
    let (a, base) = lp(
        tl,
        "translate",
        &[(0.0, "0 0", Some("linear")), (10.0, "0 -8", None)],
        0.0,
        10.0,
        json!("0 0"),
        "0 0",
    )?;
    let mut mist = format!("<g transform=\"translate({base})\">{a}");
    for ((mx, my), begin) in [(1056, 226), (1066, 228), (1076, 224)]
        .into_iter()
        .zip([0.0, 3.5, 7.0])
    {
        let (fa, fbase) = lp(
            tl,
            "opacity",
            &[
                (0.0, "0.5", Some("linear")),
                (1.6, "0", None),
                (10.0, "0", None),
            ],
            begin,
            10.0,
            json!(0),
            "0",
        )?;
        mist.push_str(&format!(
            "<path d=\"M0 0q6 -10 14 -6\" transform=\"translate({mx} {my})\" opacity=\"{fbase}\" fill=\"none\" {}>{fa}</path>",
            c::stroke_o("HAIR", t.ink, 0.9)
        ));
    }
    mist.push_str("</g>");
    out.push(mist);

    // the chart note sits above the serpent's rise and clear of the anchored sloop's rig
    out.push(tx(
        k,
        "Obstn rep. 2026 (PA)",
        i(ANCHOR_X - 24),
        i(106),
        "label-italic",
        Opts {
            anchor: Some("end"),
            opacity: Some(0.7),
            ..txo.opts(t.muted)
        },
    )?);

    // ---- ripples where the serpent sinks (three rings growing and fading over 20 s)
    let (ra, rbase) = lp(
        tl,
        "scale",
        &[(0.0, "0.1 0.25", Some("settle")), (20.0, "1 1", None)],
        RIPPLE_AT,
        96.0,
        json!("1 1"),
        "0.1 0.25",
    )?;
    let (oa, obase) = lp(
        tl,
        "opacity",
        &[(0.0, "0.5", Some("settle")), (20.0, "0", None)],
        RIPPLE_AT,
        96.0,
        json!(0),
        "0",
    )?;
    let rings: String = [("60", "6"), ("44", "4.5"), ("28", "3")]
        .iter()
        .map(|(rx, ry)| {
            format!(
                "<ellipse rx=\"{rx}\" ry=\"{ry}\" fill=\"none\" {}/>",
                c::stroke("HAIR", t.ink)
            )
        })
        .collect();
    out.push(format!(
        "<g transform=\"translate(900 {HY})\" opacity=\"{obase}\">{oa}<g transform=\"scale({rbase})\">{ra}{rings}</g></g>"
    ));

    // ---- the serpent, clipped by the surface, between swell and hull in z
    out.push(format!(
        "<g clip-path=\"url(#sea)\"><g transform=\"translate(880 {HY})\">{}</g></g>",
        serpent(t, tl)?
    ));

    // ---- the sloop: under way, arrives 40–64 s, levels, luffs, anchors
    let sail = tl
        .sail(
            &format!("M{START_X} {}L{ANCHOR_X} {}", HY - 1, HY - 1),
            ARRIVE.0,
            ARRIVE.1,
            64,
            "settle",
            -4.0,
            0.65,
            Some("arrive"),
        )
        .map_err(ve)?;
    let (ba, bbase) = lp(
        tl,
        "translate",
        &[
            (0.0, "0 0", Some("sea")),
            (5.0, "0 -2", Some("sea")),
            (10.0, "0 0", None),
        ],
        0.0,
        10.0,
        json!("0 0"),
        "0 0",
    )?;
    let luff_at = if tl.motion() { Some(sail.end) } else { None };
    let parts = sloop_parts(t, tl, luff_at, 1.0)?;
    out.push(sail.wrap(
        &format!("<g transform=\"translate({bbase})\">{ba}{parts}</g>"),
        -4.0,
        false,
    ));
    k.exclude("boat", i(ANCHOR_X - 18), i(HY - 41), i(37), i(46));
    // the cable from the stern to the anchor ring
    let rode = format!(
        "<path d=\"M{} {}L{} 211\" fill=\"none\" {}/>",
        ANCHOR_X + 14,
        HY - 2,
        ANCHOR_X + 18,
        stroke("PEN", t.ink, Some(0.8), Some("TRACK"), "round")
    ) + &c::use_sym("anchorage", (ANCHOR_X + 18) as f64, 220.0, NAME, 0.8, 0.0)
        + &tx(
            k,
            "good holding",
            i(ANCHOR_X - 6),
            i(228),
            "label-italic",
            Opts {
                anchor: Some("end"),
                ..txo.opts(t.ink2)
            },
        )?;
    out.push(
        tl.fade_in(&format!("<g>{rode}</g>"), sail.end, 0.65, 0.0)
            .map_err(ve)?,
    );

    // ---- the limit of survey
    out.push(format!(
        "<path d=\"M{LIMIT_X} 30V226\" fill=\"none\" {}/>",
        stroke(
            "PEN",
            t.ink,
            if dark { Some(0.85) } else { None },
            Some("LIMIT"),
            "round"
        )
    ));
    out.push(tx(
        k,
        &copy(cfg, "limit_label", "LIMIT OF SURVEY 2026"),
        i(LIMIT_X - 8),
        i(226),
        "label-caps",
        Opts {
            rotate: Some(i(-90)),
            ..txo.opts(t.ink)
        },
    )?);

    // ---- neat line, broken where the water leaves; the one line of prose
    out.push(c::frame_kind(
        w,
        254,
        t,
        "broken",
        &[("right", 112.0, 226.0)],
        (14, 20),
        20,
    ));
    out.push(tx(
        k,
        &copy(cfg, "footer_line", "The chart ends here. The web doesn't."),
        i(48),
        i(78),
        "thesis",
        txo.opts(t.ink),
    )?);

    // ---- outside the neat line: folio, the chart's own record
    out.push(tx(
        k,
        &format!("CHART NO. {chart_no} · SHEET 6"),
        i(24),
        i(h - 5),
        "label-caps",
        Opts {
            key: Some("folio".into()),
            ..txo.opts(t.muted)
        },
    )?);
    let mut record: Vec<String> = Vec::new();
    if n_notices > 0 {
        record.push(format!("corrected through Notice {n_notices}"));
    }
    let contact = get(cfg, "contact");
    for key in ["linkedin", "resume"] {
        let v = get(contact, key);
        let v = if truthy(v) {
            pyv::strip(&pyv::to_str(v)).to_string()
        } else {
            String::new()
        };
        if !v.is_empty() {
            record.push(URL_HEAD.replace(&v, "").trim_end_matches('/').to_string());
        }
    }
    if !record.is_empty() {
        out.push(tx(
            k,
            &record.join(" · "),
            i(1264),
            i(h - 5),
            "label",
            Opts {
                anchor: Some("end"),
                truth: Some("measured"),
                key: Some("record".into()),
                ..txo.opts(t.muted)
            },
        )?);
    }
    let defs = defs.concat() + &k.glyph_defs();
    Ok(E::svg(ed, w, h, &out.concat(), &defs, NAME))
}

/// `re.split(r"(?<=[.!?])\s+", line)`, parts stripped, empty ones dropped.
fn sentences(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut n = 0;
    while n < chars.len() {
        let ch = chars[n];
        if ch.is_whitespace() && n > 0 && matches!(chars[n - 1], '.' | '!' | '?') {
            while n < chars.len() && chars[n].is_whitespace() {
                n += 1;
            }
            parts.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(ch);
        n += 1;
    }
    parts.push(cur);
    parts
        .iter()
        .map(|p| pyv::strip(p).to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn phone(ctx: &mut Ctx) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let (data, cfg) = (ctx.data, ctx.cfg);
    let (w, h) = size("phone");
    let mut tl = Timeline::null(NAME, true);
    let k: &mut Typeset = &mut *ctx.k;
    let jit = Jitter::new(&seed_of(cfg), "footer-phone");
    let chart_no = chart_no(data)?;
    let n_notices = pyv::list(get(data, "notices")).len();
    let (hyp, lim, edg, bx) = (200i64, 560i64, 600i64, 548i64);
    let txo = Tx { ed };
    let tx = |k: &mut Typeset, s: &str, x: Num, y: Num, role: &str, o: Opts| -> R<String> {
        k.text_use(s, x, y, role, &o).map_err(ve)
    };
    let ink2 = if ed.dark() { t.ink } else { t.ink2 };
    let mut defs = vec![symbols(t, ed.name, &["anchorage"])];
    let mut out: Vec<String> = Vec::new();
    for (n, rect) in [(lim, 60, 144, 128), (640, hyp, 64, 78)]
        .into_iter()
        .enumerate()
    {
        let (x, y, rw, rh) = rect;
        out.push(format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{rw}\" height=\"{rh}\" fill=\"{}\"/>",
            t.land
        ));
        let (hd, hb) = c::hatch_rect(
            (x as f64, y as f64, rw as f64, rh as f64),
            t,
            &mut jit.sub(&format!("hatch{n}")),
            "unsurveyed",
            &format!("unsurv{n}"),
        );
        defs.push(hd);
        out.push(hb);
    }
    let uw = k
        .text_width("UNSURVEYED", "label", &txo.opts(t.ink))
        .map_err(ve)?;
    out.push(tx(
        k,
        "UNSURVEYED",
        i(686),
        Num::F(150.0 + uw / 2.0),
        "label",
        Opts {
            rotate: Some(i(-90)),
            ..txo.opts(ink2)
        },
    )?);
    out.push(shelf(16, hyp, lim - 24, lim, edg, 278, t));
    out.push(format!(
        "<path d=\"M16 {hyp}H{edg}\" fill=\"none\" {}/>",
        stroke("LINE", t.ink, None, None, "butt")
    ));
    let waves = "q24 -5 48 0".repeat(((edg - 16) / 48) as usize);
    out.push(format!(
        "<path d=\"M16 {}{waves}\" fill=\"none\" {}/>",
        hyp + 9,
        c::stroke_o("HAIR", t.ink, 0.45)
    ));
    out.push(format!(
        "<path d=\"M{edg} {hyp}c10 0 16 4 19 12c3 8 4 24 4 42\" fill=\"none\" {}/>",
        stroke(
            "LINE",
            t.ink,
            if ed.dark() { Some(0.9) } else { None },
            None,
            "round"
        )
    ));
    out.push(format!(
        "<path d=\"M606 {}L604 278M613 {}L615 278M620 {}L626 278\" fill=\"none\" {}/>",
        hyp + 14,
        hyp + 16,
        hyp + 20,
        stroke("HAIR", t.ink, Some(0.6), Some("TRACK"), "round")
    ));
    out.push(format!(
        "<g transform=\"translate({bx} {})\">{}</g>",
        hyp - 1,
        sloop_parts(t, &mut tl, None, 1.4)?
    ));
    out.push(format!(
        "<path d=\"M{} {}L{} 253\" fill=\"none\" {}/>",
        bx + 25,
        hyp - 4,
        bx + 32,
        stroke("PEN", t.ink, Some(0.8), Some("TRACK"), "round")
    ));
    out.push(c::use_sym(
        "anchorage",
        (bx + 32) as f64,
        266.0,
        NAME,
        1.1,
        0.0,
    ));
    out.push(tx(
        k,
        "good holding",
        i(540),
        i(272),
        "label-italic",
        Opts {
            anchor: Some("end"),
            ..txo.opts(ink2)
        },
    )?);
    out.push(format!(
        "<path d=\"M{lim} 60V278\" fill=\"none\" {}/>",
        stroke(
            "PEN",
            t.ink,
            if ed.dark() { Some(0.85) } else { None },
            Some("LIMIT"),
            "round"
        )
    ));
    out.push(tx(
        k,
        &copy(cfg, "limit_label", "LIMIT OF SURVEY 2026"),
        i(704),
        i(50),
        "label-caps",
        Opts {
            anchor: Some("end"),
            ..txo.opts(t.ink)
        },
    )?);
    out.push(c::frame_kind(
        w,
        298,
        t,
        "broken",
        &[("right", 150.0, 278.0)],
        (10, 16),
        20,
    ));
    let line = copy(cfg, "footer_line", "The chart ends here. The web doesn't.");
    let mut parts = sentences(&line);
    if parts.len() == 1 {
        parts = vec![line.clone()];
    }
    for (n, p) in parts.iter().take(2).enumerate() {
        out.push(tx(
            k,
            p,
            i(24),
            i(72 + 46 * n as i64),
            "thesis",
            txo.opts(t.ink),
        )?);
    }
    out.push(tx(
        k,
        &format!("CHART NO. {chart_no} · SHEET 6"),
        i(16),
        i(h - 6),
        "label-caps",
        Opts {
            key: Some("folio".into()),
            ..txo.opts(t.muted)
        },
    )?);
    if n_notices > 0 {
        out.push(tx(
            k,
            &format!("corrected through Notice {n_notices}"),
            i(24),
            i(162),
            "label",
            Opts {
                truth: Some("measured"),
                key: Some("record".into()),
                ..txo.opts(t.muted)
            },
        )?);
    }
    let defs = defs.concat() + &k.glyph_defs();
    Ok(E::svg(ed, w, h, &out.concat(), &defs, NAME))
}

impl Sheet for Footer {
    fn name(&self) -> &'static str {
        NAME
    }
    fn kind(&self) -> &'static str {
        KIND
    }
    fn size(&self, scale: &str) -> (i64, i64) {
        size(scale)
    }
    fn breaks(&self) -> &'static [(&'static str, &'static str, &'static str)] {
        BREAKS
    }
    fn build(&self, ctx: &mut Ctx) -> Result<SheetOut, String> {
        let doc = if ctx.ed.phone() {
            phone(ctx)?
        } else {
            desk(ctx)?
        };
        // the report hook: the symbols the sheet places
        let mut used: Vec<String> = SYM_HREF
            .captures_iter(&doc)
            .map(|m| m[1].to_string())
            .collect();
        used.sort();
        used.dedup();
        Ok(SheetOut {
            doc,
            report: vec![("symbols_used", json!(used))],
        })
    }
    fn alt(&self, data: &Value, _cfg: &Value) -> String {
        let n = chart_no(data).unwrap_or(0);
        format!(
            "Limit of survey: hatched ground beyond a dotted line, a sailboat anchored at it, {n} repositories charted. The chart ends here; the web doesn't."
        )
    }
}
