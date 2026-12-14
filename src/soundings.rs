//! Port of `scripts/sheets/soundings.py`: Sheet 2, the tide table of the last 52 weeks and the fleet register.
//!
//! The 52 weekly commit counts drawn twice: as the tide curve (monotone cubic, HW labelled with its cause, LW,
//! typical week, slack water) and as a traverse of depth figures under it; beneath, one 52-week line per
//! repository on one shared scale, five to a row, under the gazetteer's name. No motion in any edition.

use crate::alts::chart_name;
use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::chartlib as C;
use crate::date::Date;
use crate::edition::{self as E, Edition};
use crate::pyfmt::{Num, pysum, round_n};
use crate::pyv::{char_slice, get, group_thousands, int_of, int_of_str, list, to_str, truthy};
use crate::typeset::{Opts, SoundingOpts, Typeset};
use serde_json::Value;

pub const NAME: &str = "soundings";
pub const KIND: &str = "strip";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 370)
    } else {
        (1280, 560)
    }
}

/// `RULES`: neat line insets (outer LINE, inner HAIR)
fn rules(scale: &str) -> (i64, i64) {
    if scale == "phone" { (38, 44) } else { (32, 38) }
}

pub static BREAKS: &[(&str, &str, &str)] = &[
    (
        "Minute-bar neat line, 560 px sheet",
        "chartlib.frame at 32/38 (phone 38/44); the dateline and unit line at baseline 20 above it, the folio and source line at 550 below it; the curve spans 60→1220 inside the register's 48→1232 so the first and last week figures stay off the rule",
        "v9.2: one neat line for the set (sheets 1, 3 and 6 had one; 2, 4 and 5 floated); a 19 px margin line clears the outer rule by 6 px or more",
    ),
    (
        "Two projections of one series",
        "curve above, the depth figures along a traverse below",
        "the hydrographer reads the figures, the reader reads the curve (08, 13)",
    ),
    (
        "Register on a shared scale",
        "15 of 21 lines are nearly flat at 18 px",
        "the data is bursty; smoothing or per-line scales would lie (32)",
    ),
    (
        "Traverse staggered, not thinned",
        "every non-zero week on one of two baselines 18 px apart (alternate weeks), 8 px of paper between figures on a row; one 0 at the middle of a run of zero weeks (or at LW); HW and LW always",
        "v9.2 (hydrographer): a tide table lists every reading; v9.1's thinning left 11 of 20 non-zero weeks unprinted",
    ),
    (
        "Register names from the gazetteer",
        "COURSE CRUSADER I., IDEAL-URL-ORGANIZER I., DATA-VISUALIZER I. as the hero prints them",
        "v9.2: one gazetteer for every sheet; a name that will not fit five to a row drops the register to four columns, never a cut",
    ),
    (
        "Register five to a row",
        "5 × 5 cells of 229 px on a 44 px pitch, rules drawn per filled cell (four to a row on a 36 px pitch when a name needs it)",
        "every chart name fits uncut at 19 px (3D-SWIFT-GLOBE-WIDGET is 212 px); the ragged last row has no empty boxes",
    ),
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const TRAVERSE_ROWS: i64 = 2;
const ROW_DY: i64 = 18;

type R<T> = Result<T, String>;

fn py<T>(r: crate::pyv::PyResult<T>) -> R<T> {
    r.map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ small helpers

/// `MONTHS[k]` with Python's negative indexing.
fn month(k: i128) -> R<&'static str> {
    let i = if k < 0 { k + 12 } else { k };
    if (0..12).contains(&i) {
        Ok(MONTHS[i as usize])
    } else {
        Err("IndexError: tuple index out of range".into())
    }
}

fn ymd(iso: &str) -> R<(String, i128, i128)> {
    let head = char_slice(iso, 0, 10);
    let parts: Vec<&str> = head.split('-').collect();
    if parts.len() != 3 {
        return Err(format!(
            "ValueError: expected 3 values to unpack, got {}",
            parts.len()
        ));
    }
    Ok((
        parts[0].to_string(),
        py(int_of_str(parts[1]))?,
        py(int_of_str(parts[2]))?,
    ))
}

/// `_dmy`: "9 Oct 2026"
fn dmy(iso: &str) -> R<String> {
    let (y, m, d) = ymd(iso)?;
    Ok(format!("{d} {} {y}", month(m - 1)?))
}

/// `_dm`: "9 Oct"
fn dm(iso: &str) -> R<String> {
    let (_y, m, d) = ymd(iso)?;
    Ok(format!("{d} {}", month(m - 1)?))
}

/// `_hm`: '2026-10-07T19:47:47Z' → '19:47'.
fn hm(iso: &str) -> String {
    if iso.contains('T') && iso.chars().count() >= 16 {
        char_slice(iso, 11, 16)
    } else {
        String::new()
    }
}

/// `_n`: `f"{int(v):,}"`
fn n_(v: i128) -> String {
    group_thousands(v)
}

fn days_between(a: &str, b: &str) -> i64 {
    match (
        Date::from_iso(&char_slice(b, 0, 10)),
        Date::from_iso(&char_slice(a, 0, 10)),
    ) {
        (Some(b), Some(a)) => b.sub(&a),
        _ => 1_000_000,
    }
}

/// `x.get(key) or {}`
fn or_obj(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        Value::Object(Default::default())
    }
}

struct Tide {
    ns: Vec<i128>,
    starts: Vec<String>,
    hw_i: usize,
    hw_n: i128,
    lw_i: usize,
    lw_n: i128,
    median: i128,
    slack: (usize, usize),
    slack_month: &'static str,
    cause: String,
    sprint: String,
}

/// `_tide(data)`: the tide figures from stats.json, index positions resolved against weeks[].
fn tide(data: &Value) -> R<Tide> {
    let weeks = list(get(data, "weeks"));
    if weeks.len() < 2 || !weeks.iter().all(|w| w.get("n").is_some()) {
        return Err(
            "no soundings: stats.json carries no weeks[] (the build refuses an even spread)".into(),
        );
    }
    let ns: Vec<i128> = weeks
        .iter()
        .map(|w| py(int_of(get(w, "n"))))
        .collect::<R<_>>()?;
    let starts: Vec<String> = weeks
        .iter()
        .map(|w| match w.get("start") {
            Some(v) => to_str(v),
            None => String::new(),
        })
        .collect();
    let td = or_obj(get(data, "tide"));
    let hw = or_obj(get(&td, "hw"));
    let lw = or_obj(get(&td, "lw"));
    let slack = or_obj(get(&td, "slack"));
    let pos = |v: &Value| -> Option<usize> {
        match v {
            Value::String(s) => starts.iter().position(|x| x == s),
            _ => None,
        }
    };
    let n = ns.len();
    let hw_i = pos(get(&hw, "start")).unwrap_or_else(|| {
        let mut best = 0;
        for i in 0..n {
            if ns[i] > ns[best] {
                best = i;
            }
        }
        best
    });
    let hw_n = match hw.get("n") {
        Some(v) => py(int_of(v))?,
        None => ns[hw_i],
    };
    let body: &[i128] = if n > 1 { &ns[..n - 1] } else { &ns };
    let lw_i = pos(get(&lw, "start")).unwrap_or_else(|| {
        let mut best = 0;
        for i in 0..body.len() {
            if body[i] < body[best] {
                best = i;
            }
        }
        best
    });
    let lw_n = match lw.get("n") {
        Some(v) => py(int_of(v))?,
        None => ns[lw_i],
    };
    let median = match get(&td, "median") {
        Value::Null => {
            let mut s = body.to_vec();
            s.sort();
            s[s.len() / 2]
        }
        v => py(int_of(v))?,
    };
    let (s0, s1) = match pos(get(&slack, "start")) {
        Some(s0) => {
            let s1 = pos(get(&slack, "end")).unwrap_or(std::cmp::min(s0 + 3, n - 1));
            (s0, s1)
        }
        None => {
            let (mut best, mut s0): (Option<i128>, usize) = (None, 0);
            let upto = std::cmp::max(1, body.len() as i64 - 3) as usize;
            for i in 0..upto {
                let tot: i128 = body[i.min(body.len())..std::cmp::min(i + 4, body.len())]
                    .iter()
                    .sum();
                if best.is_none_or(|b| tot < b) {
                    best = Some(tot);
                    s0 = i;
                }
            }
            (s0, std::cmp::min(s0 + 3, n - 1))
        }
    };
    let cause = {
        let c = get(&hw, "cause");
        if truthy(c) {
            to_str(c)
        } else {
            let wr = get(&weeks[hw_i], "repos");
            let mut best: Option<(String, f64)> = None;
            if truthy(wr) {
                for (k, v) in wr.as_object().into_iter().flatten() {
                    let f = v
                        .as_f64()
                        .ok_or("TypeError: '>' not supported between instances")?;
                    if best.as_ref().is_none_or(|b| f > b.1) {
                        best = Some((k.clone(), f));
                    }
                }
            }
            best.map(|b| b.0).unwrap_or_default()
        }
    };
    let mut cr: Option<&Value> = None;
    for r in list(get(data, "repos")) {
        if to_str(get(r, "name")) == cause {
            cr = Some(r); // later duplicates win, as in the dict comprehension
        }
    }
    let mut sprint = String::new();
    if let Some(cr) = cr
        && truthy(get(cr, "first"))
        && truthy(get(cr, "last"))
    {
        let (first, last) = (to_str(get(cr, "first")), to_str(get(cr, "last")));
        if days_between(&first, &last) <= 14 {
            let cd = get(cr, "commit_days");
            let hd = get(&hw, "cause_days");
            let v = if truthy(cd) {
                py(int_of(cd))?
            } else if truthy(hd) {
                py(int_of(hd))?
            } else {
                0
            };
            let days = if v != 0 {
                v
            } else {
                days_between(&first, &last) as i128 + 1
            };
            sprint = format!(", {days} day{}", if days != 1 { "s" } else { "" });
        }
    }
    let slack_month = {
        let m = get(&slack, "month");
        if truthy(m) {
            to_str(m)
        } else {
            char_slice(&starts[s0], 0, 7)
        }
    };
    let slack_month = month(py(int_of_str(&char_slice(&slack_month, 5, 7)))? - 1)?;
    Ok(Tide {
        ns,
        starts,
        hw_i,
        hw_n,
        lw_i,
        lw_n,
        median,
        slack: (s0, s1),
        slack_month,
        cause,
        sprint,
    })
}

/// `_unit_line(cfg)`: chart.toml [copy] unit_hero, then the datum.
fn unit_line(cfg: &Value) -> String {
    let v = get(get(cfg, "copy"), "unit_hero");
    let s = if truthy(v) {
        to_str(v)
    } else {
        "SOUNDINGS IN COMMITS".to_string()
    };
    s + " · DATUM: MAIN"
}

fn stale(data: &Value) -> bool {
    truthy(get(data, "no_sounding"))
        || get(get(data, "provenance"), "mode").as_str() == Some("cache-failed")
}

/// `_month_ticks(starts)`: (index, letter) at each week that starts a new month.
fn month_ticks(starts: &[String]) -> R<Vec<(usize, &'static str)>> {
    let mut out = Vec::new();
    for (i, s) in starts.iter().enumerate() {
        if s.is_empty() {
            continue;
        }
        if i == 0 || char_slice(s, 0, 7) != char_slice(&starts[i - 1], 0, 7) {
            let m = month(py(int_of_str(&char_slice(s, 5, 7)))? - 1)?;
            out.push((i, &m[..1]));
        }
    }
    Ok(out)
}

/// `_traverse(...)`: (week index, row) for every figure printed on the traverse, in week order.
fn traverse(
    ns: &[i128],
    xs: &[f64],
    hw_i: usize,
    lw_i: usize,
    width_of: &mut dyn FnMut(i128) -> R<f64>,
    gap: f64,
    rows: usize,
) -> R<Vec<(usize, usize)>> {
    let n = ns.len();
    let mut wanted: Vec<usize> = (0..n).filter(|&i| ns[i] > 0).collect();
    let mut i = 0;
    while i < n {
        if ns[i] > 0 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && ns[j + 1] == 0 {
            j += 1;
        }
        let pick = if i <= lw_i && lw_i <= j {
            lw_i
        } else {
            (i + j) / 2
        };
        if !wanted.contains(&pick) {
            wanted.push(pick);
        }
        i = j + 1;
    }
    let mut order = vec![hw_i];
    if lw_i != hw_i {
        order.push(lw_i);
    }
    let mut rest: Vec<usize> = wanted.into_iter().filter(|i| !order.contains(i)).collect();
    rest.sort();
    order.extend(rest);
    let mut placed: Vec<Vec<(f64, f64)>> = vec![Vec::new(); rows];
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    for i in order {
        let w = width_of(ns[i])?;
        let (x0, x1) = (xs[i] - w / 2.0, xs[i] + w / 2.0);
        let own = i % rows;
        let mut cands = vec![own];
        cands.extend((0..rows).filter(|&r| r != own));
        for r in cands {
            if placed[r]
                .iter()
                .all(|&(p0, p1)| x1 + gap <= p0 || x0 >= p1 + gap)
            {
                placed[r].push((x0, x1));
                chosen.push((i, r));
                break;
            }
        }
    }
    chosen.sort();
    Ok(chosen)
}

fn opts<'a>(ed: &'a Edition) -> Opts<'a> {
    Opts {
        edition: ed.theme.edition,
        scale: Some(ed.scale),
        ..Default::default()
    }
}

/// `T.text_width(s, role, edition=ed)`
fn width(k: &mut Typeset, ed: &Edition, s: &str, role: &str) -> R<f64> {
    k.text_width(s, role, &opts(ed))
}

/// The sheets' `tx(s, x, y, role, fill=..., anchor=..., truth=..., key=...)`: `T.text_use` in this edition.
#[allow(clippy::too_many_arguments)]
fn tx(
    k: &mut Typeset,
    ed: &Edition,
    s: &str,
    x: Num,
    y: Num,
    role: &str,
    fill: &str,
    anchor: &str,
    truth: Option<&str>,
    key: Option<&str>,
) -> R<String> {
    let o = Opts {
        fill: Some(fill),
        anchor: Some(anchor),
        truth,
        key: key.map(String::from),
        ..opts(ed)
    };
    k.text_use(s, x, y, role, &o)
}

/// `_register_layout(...)`: (columns, row pitch, sparkline height).
fn register_layout(
    k: &mut Typeset,
    ed: &Edition,
    names: &[String],
    counts: &[String],
    x0: i64,
    x1: i64,
) -> R<(i64, i64, i64)> {
    for (cols, pitch_y, spark_h) in [(5, 44, 18), (4, 36, 14)] {
        let cell_w = (x1 - x0 + 9) as f64 / cols as f64 - 9.0;
        let mut fits = true;
        for (nm, ct) in names.iter().zip(counts) {
            if width(k, ed, nm, "label")? + width(k, ed, ct, "label")? + 4.0 > cell_w {
                fits = false;
                break;
            }
        }
        if fits {
            return Ok((cols, pitch_y, spark_h));
        }
    }
    let mut widest = &names[0];
    let mut ww = width(k, ed, widest, "label")?;
    for nm in &names[1..] {
        let w = width(k, ed, nm, "label")?;
        if w > ww {
            widest = nm;
            ww = w;
        }
    }
    Err(format!(
        "register: {} is {} px; no cell holds it uncut",
        crate::pyv::repr(&Value::from(widest.as_str())),
        crate::pyfmt::fixed(ww, 0)
    ))
}

fn int_or_zero(v: &Value) -> R<i128> {
    if truthy(v) { py(int_of(v)) } else { Ok(0) }
}

fn repo_count(data: &Value) -> R<i128> {
    let rc = get(data, "repo_count");
    if truthy(rc) {
        py(int_of(rc))
    } else {
        Ok(list(get(data, "repos")).len() as i128)
    }
}

/// `str(data.get("updated_at") or data.get("taken") or "")`
fn taken(data: &Value) -> String {
    for key in ["updated_at", "taken"] {
        let v = get(data, key);
        if truthy(v) {
            return to_str(v);
        }
    }
    String::new()
}

// ------------------------------------------------------------------ the desk sheet
fn desk(ctx: &mut Ctx) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let data = ctx.data;
    let k = &mut *ctx.k;
    let td = tide(data)?;
    let (ns, starts) = (&td.ns, &td.starts);
    let n = ns.len();
    let stale = stale(data);
    let repo_count = repo_count(data)?;
    let chart_no = repo_count;
    let (w_, h_) = size("desk");
    let (r0, r1) = rules("desk");
    let (x0r, x1r) = (48i64, 1232i64);
    let (cx0, cx1) = (60i64, 1220i64);
    let (top, base) = (68i64, 186i64);
    let trv = 236i64;
    let (margin_top, margin_bot) = (20i64, h_ - 10);

    let mut out: Vec<String> = vec![C::frame(w_, h_, t, (r0, r1))];
    let taken = taken(data);
    let date_s = if taken.is_empty() {
        String::new()
    } else {
        dmy(&taken)?
    };
    let hm_ = hm(&taken);
    let dateline = format!(
        "Soundings taken {date_s}{}",
        if hm_.is_empty() {
            String::new()
        } else {
            format!(" · {hm_} UTC")
        }
    );
    out.push(tx(
        k,
        ed,
        &dateline,
        Num::I(r0),
        Num::I(margin_top),
        "label",
        t.ink,
        "start",
        Some("measured"),
        Some("dateline"),
    )?);
    out.push(tx(
        k,
        ed,
        &unit_line(ctx.cfg),
        Num::F(w_ as f64 / 2.0),
        Num::I(margin_top),
        "label-caps",
        t.ink,
        "middle",
        None,
        Some("unit"),
    )?);

    // the tide curve
    let scale_n = std::cmp::max(td.hw_n, 1);
    let xs: Vec<f64> = (0..n)
        .map(|i| cx0 as f64 + (i as i128 * (cx1 - cx0) as i128) as f64 / (n - 1) as f64)
        .collect();
    let y_of = |v: i128| base as f64 - ((base - top) as i128 * v) as f64 / scale_n as f64;
    let pts: Vec<(f64, f64)> = xs
        .iter()
        .zip(ns)
        .map(|(&x, &v)| (round_n(x, 1), round_n(y_of(v), 1)))
        .collect();
    let area = C::monotone_path(&pts, Some(base as f64));
    let curve = C::monotone_path(&pts, None);
    out.push(format!(
        "<path d=\"{area}\" fill=\"{}\" fill-opacity=\".55\"/>",
        t.shallow_a
    ));
    let y_med = y_of(td.median);
    if td.median > 0 {
        out.push(format!(
            "<path d=\"M{cx0} {}H{cx1}\" fill=\"none\" {}/>",
            E::fmt(y_med),
            C::stroke_full("HAIR", t.ink2, Some(0.9), Some("TRACK"), None, "butt", None)
        ));
    }
    out.push(format!(
        "<path d=\"M{cx0} {base}H{cx1}\" fill=\"none\" {}/>",
        C::stroke_full(
            "PEN",
            t.ink,
            Some(0.8),
            if stale { Some("PECK") } else { None },
            None,
            "butt",
            None
        )
    ));
    out.push(format!(
        "<path d=\"{curve}\" fill=\"none\" {}/>",
        C::stroke_full(
            "PEN",
            t.ink,
            if ed.dark() { Some(0.85) } else { None },
            None,
            None,
            "round",
            None
        )
    ));

    // marks: HW (filled dot), LW (hollow), slack bracket
    let (hx, hy) = pts[td.hw_i];
    let (lx, ly) = pts[td.lw_i];
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"3.5\" fill=\"{}\"/>",
        E::fmt(hx),
        E::fmt(hy),
        t.ink
    ));
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"3\" fill=\"{}\" {}/>",
        E::fmt(lx),
        E::fmt(ly),
        t.paper,
        C::stroke("PEN", t.ink)
    ));
    let (s0, s1) = td.slack;
    let (bx0, bx1) = (xs[s0], xs[s1]);
    out.push(format!(
        "<path d=\"M{} {}v-4H{}v4\" fill=\"none\" {}/>",
        E::fmt(bx0),
        base + 9,
        E::fmt(bx1),
        C::stroke_c("HAIR", t.ink2, 0.9, "butt")
    ));

    // labels (HW with its cause, LW, typical week, slack water)
    let hw_label = format!(
        "HW {} · wk of {} · {}{}",
        n_(td.hw_n),
        dm(&starts[td.hw_i])?,
        py(chart_name(&td.cause, data, ctx.cfg))?,
        td.sprint
    );
    if hx > (cx0 + cx1) as f64 / 2.0 {
        out.push(tx(
            k,
            ed,
            &hw_label,
            Num::F(hx - 9.0),
            Num::F(hy + 4.0),
            "label",
            t.ink,
            "end",
            Some("measured"),
            Some("tide.hw"),
        )?);
    } else {
        out.push(tx(
            k,
            ed,
            &hw_label,
            Num::F(hx + 9.0),
            Num::F(hy + 4.0),
            "label",
            t.ink,
            "start",
            Some("measured"),
            Some("tide.hw"),
        )?);
    }
    let lw_label = format!("LW {} · wk of {}", n_(td.lw_n), dm(&starts[td.lw_i])?);
    let lw_w = width(k, ed, &lw_label, "label")?;
    let lxx = (lx.max(cx0 as f64 + lw_w / 2.0)).min(cx1 as f64 - lw_w / 2.0);
    out.push(tx(
        k,
        ed,
        &lw_label,
        Num::F(lxx),
        Num::I(base + 26),
        "label",
        t.muted,
        "middle",
        Some("measured"),
        Some("tide.lw"),
    )?);
    // typical week: over the longest flat run of the curve at that level
    let med_label = format!("typical week {}", n_(td.median));
    let med_y = y_med - 5.0;
    let (mut best, mut run): ((usize, usize), usize) = ((0, 0), 0);
    for (i, &v) in ns.iter().chain(std::iter::once(&-1)).enumerate() {
        if v == td.median && i < n {
            run += 1;
            if run > best.1 {
                best = (i + 1 - run, run);
            }
        } else {
            run = 0;
        }
    }
    let mi = if best.1 >= 3 {
        best.0 as f64 + best.1 as f64 / 2.0
    } else {
        0.5
    };
    let med_x = cx0 as f64 + mi * (cx1 - cx0) as f64 / (n - 1) as f64;
    let med_w = width(k, ed, &med_label, "label")?;
    let med_x = med_x
        .max(cx0 as f64 + med_w / 2.0 + 4.0)
        .min(cx1 as f64 - med_w / 2.0 - 4.0);
    out.push(tx(
        k,
        ed,
        &med_label,
        Num::F(med_x),
        Num::F(med_y),
        "label",
        t.muted,
        "middle",
        Some("measured"),
        Some("tide.median"),
    )?);
    out.push(tx(
        k,
        ed,
        &format!("slack water · {}", td.slack_month),
        Num::F((bx0 + bx1) / 2.0),
        Num::I(base - 5),
        "label",
        t.muted,
        "middle",
        Some("measured"),
        Some("tide.slack"),
    )?);

    // the stale note in the quiet upper-left of the plot
    if stale {
        let tk = get(data, "taken");
        let when = if truthy(tk) {
            to_str(tk)
        } else {
            taken.clone()
        };
        out.push(tx(
            k,
            ed,
            &format!("no sounding taken {}", dmy(&when)?),
            Num::I(x0r + 8),
            Num::I(94),
            "note",
            t.ink2,
            "start",
            None,
            None,
        )?);
    }

    // the traverse: every reading on two staggered baselines, the rule under the lower one, month ticks
    let rule_y = trv + ROW_DY * (TRAVERSE_ROWS - 1) + 4;
    out.push(format!(
        "<path d=\"M{cx0} {rule_y}H{cx1}\" fill=\"none\" {}/>",
        C::stroke_c("HAIR", t.ink, 0.5, "butt")
    ));
    let chosen = {
        let mut width_of = |v: i128| width(k, ed, &v.to_string(), "texture");
        traverse(
            ns,
            &xs,
            td.hw_i,
            td.lw_i,
            &mut width_of,
            8.0,
            TRAVERSE_ROWS as usize,
        )?
    };
    for (i, row) in chosen {
        let so = SoundingOpts {
            truth: Some("measured"),
            edition: ed.theme.edition,
            scale: Some(ed.scale),
            key: Some(format!("week.{i}")),
            ..Default::default()
        };
        out.push(k.sounding(
            &ns[i].to_string(),
            Num::F(round_n(xs[i], 1)),
            Num::I(trv + ROW_DY * row as i64),
            &so,
        )?);
    }
    let ticks = month_ticks(starts)?;
    let d: String = ticks
        .iter()
        .map(|&(i, _)| format!("M{} {rule_y}v5", E::fmt(xs[i])))
        .collect();
    out.push(format!(
        "<path d=\"{d}\" fill=\"none\" {}/>",
        C::stroke_c("HAIR", t.ink, 0.7, "butt")
    ));
    for &(i, letter) in &ticks {
        out.push(tx(
            k,
            ed,
            letter,
            Num::F(xs[i]),
            Num::I(rule_y + 20),
            "label",
            t.ink2,
            "middle",
            None,
            None,
        )?);
    }

    // fleet register: ruled rows and columns, one 52-week line per repository on one shared scale
    let mut repos: Vec<(i128, String, &Value)> = Vec::new();
    for r in list(get(data, "repos")) {
        if truthy(get(r, "weeks")) {
            repos.push((int_or_zero(get(r, "commits"))?, to_str(get(r, "name")), r));
        }
    }
    repos.sort_by(|a, b| (-a.0, &a.1).cmp(&(-b.0, &b.1)));
    if !repos.is_empty() {
        let mut names: Vec<String> = Vec::new();
        for (_, name, _) in &repos {
            names.push(py(chart_name(name, data, ctx.cfg))?.to_uppercase());
        }
        let counts: Vec<String> = repos.iter().map(|(c, _, _)| n_(*c)).collect();
        let (cols, pitch_y, spark_h) = register_layout(k, ed, &names, &counts, x0r, x1r)?;
        let rows = (repos.len() as i64 + cols - 1) / cols;
        let pitch_x = (x1r - x0r + 9) as f64 / cols as f64;
        let cell_w = pitch_x - 9.0;
        let y0 = rule_y + 32;
        if y0 + rows * pitch_y > h_ - r1 - 10 {
            return Err(format!(
                "register: {rows} rows of {pitch_y} px from {y0} overrun the inner rule at {}",
                h_ - r1
            ));
        }
        let mut weeks_of: Vec<Vec<i128>> = Vec::new();
        for (_, _, r) in &repos {
            let wk = list(get(r, "weeks"))
                .iter()
                .map(|v| py(int_of(v)))
                .collect::<R<Vec<i128>>>()?;
            weeks_of.push(wk);
        }
        let ymax = weeks_of
            .iter()
            .map(|w| w.iter().copied().max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let ymax = if ymax != 0 { ymax } else { 1 };
        let filled = std::cmp::min(repos.len(), (cols * rows) as usize);
        let mut rules_d = format!(
            "M{x0r} {y0}H{}",
            E::fmt(x0r as f64 + std::cmp::min(cols, filled as i64) as f64 * pitch_x - 9.0)
        );
        for kk in 0..filled {
            let (c, rr) = (kk as i64 % cols, kk as i64 / cols);
            let (cx, cy) = (x0r as f64 + c as f64 * pitch_x, y0 + rr * pitch_y);
            rules_d += &format!(
                "M{} {}H{}",
                E::fmt(cx - if c != 0 { 4.5 } else { 0.0 }),
                E::fmt((cy + pitch_y) as f64),
                E::fmt(cx + cell_w + if c < cols - 1 { 4.5 } else { 0.0 })
            );
            if c != 0 {
                rules_d += &format!("M{} {}v{pitch_y}", E::fmt(cx - 4.5), E::fmt(cy as f64));
            }
        }
        out.push(format!(
            "<path d=\"{rules_d}\" fill=\"none\" {}/>",
            C::stroke_c("HAIR", t.ink, 0.5, "butt")
        ));
        let name_dy = if pitch_y >= 44 { 17 } else { 15 };
        for kk in 0..filled {
            let (_, rname, r) = &repos[kk];
            let (c, rr) = (kk as i64 % cols, kk as i64 / cols);
            let (cx, cy) = (x0r as f64 + c as f64 * pitch_x, y0 + rr * pitch_y);
            let active = truthy(get(r, "active"));
            out.push(tx(
                k,
                ed,
                &names[kk],
                Num::F(cx),
                Num::I(cy + name_dy),
                "label",
                if active { t.ink } else { t.ink2 },
                "start",
                None,
                None,
            )?);
            out.push(tx(
                k,
                ed,
                &counts[kk],
                Num::F(cx + cell_w),
                Num::I(cy + name_dy),
                "label",
                t.ink,
                "end",
                Some("measured"),
                Some(&format!("repo.{rname}.commits")),
            )?);
            let base_y = cy + pitch_y - 4;
            let wk = &weeks_of[kk];
            let m = wk.len();
            if m < 2 {
                return Err("ZeroDivisionError: division by zero".into());
            }
            let spts: Vec<(f64, f64)> = wk
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    (
                        cx + i as f64 * cell_w / (m - 1) as f64,
                        base_y as f64 - (spark_h as i128 * v) as f64 / ymax as f64,
                    )
                })
                .collect();
            out.push(format!(
                "<path d=\"M{} {}H{}\" fill=\"none\" {}/>",
                E::fmt(cx),
                E::fmt(base_y as f64),
                E::fmt(cx + cell_w),
                C::stroke_full("HAIR", t.hair, None, None, None, "butt", None)
            ));
            out.push(format!(
                "<path d=\"{}\" fill=\"none\" {}/>",
                C::compact_path(&spts, false, 1),
                C::stroke_o("PEN", if ed.dark() { t.ink2 } else { t.ink }, 0.8)
            ));
        }
    }

    // bottom margin: folio left, the source line naming both commit instruments right
    out.push(tx(
        k,
        ed,
        &format!("CHART NO. {chart_no} · SHEET 2"),
        Num::I(r0),
        Num::I(margin_bot),
        "label-caps",
        t.muted,
        "start",
        None,
        Some("folio"),
    )?);
    let mut parts: Vec<(String, Option<&str>, Option<&str>)> = vec![(
        format!("Source · {repo_count} public repositories cloned, author's commits only · "),
        None,
        None,
    )];
    let commits = get(data, "commits");
    let all_hands = get(data, "all_hands");
    let cal = get(data, "calendar_total");
    if !commits.is_null() {
        parts.push((n_(py(int_of(commits))?), Some("measured"), Some("commits")));
        parts.push((" commits".into(), None, None));
    }
    if !all_hands.is_null() {
        parts.push((" · ".into(), None, None));
        parts.push((
            n_(py(int_of(all_hands))?),
            Some("measured"),
            Some("all_hands"),
        ));
        parts.push((" all hands".into(), None, None));
    }
    if !cal.is_null() {
        parts.push((" · ".into(), None, None));
        parts.push((
            n_(py(int_of(cal))?),
            Some("measured"),
            Some("calendar_total"),
        ));
        parts.push((" by GitHub's calendar".into(), None, None));
    }
    let mut widths: Vec<f64> = Vec::new();
    for (s, _, _) in &parts {
        widths.push(width(k, ed, s, "label")?);
    }
    let mut pen = (w_ - r0) as f64 - pysum(widths.iter().copied());
    for ((s, tr, key), w) in parts.iter().zip(&widths) {
        out.push(tx(
            k,
            ed,
            s,
            Num::F(pen),
            Num::I(margin_bot),
            "label",
            if tr.is_some() { t.ink } else { t.muted },
            "start",
            *tr,
            *key,
        )?);
        pen += w;
    }
    let body = out.concat();
    Ok(E::svg(ed, w_, h_, &body, &k.glyph_defs(), NAME))
}

// ------------------------------------------------------------------ the phone sheet (redrawn, not scaled)
fn phone(ctx: &mut Ctx) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let data = ctx.data;
    let k = &mut *ctx.k;
    let td = tide(data)?;
    let (ns, starts) = (&td.ns, &td.starts);
    let n = ns.len();
    let stale = stale(data);
    let repo_count = repo_count(data)?;
    let (w_, h_) = size("phone");
    let (r0, r1) = rules("phone");
    let (x0, x1) = (56i64, 664i64);
    let (top, base) = (108i64, 250i64);
    let (margin_top, margin_bot) = (26i64, h_ - 9);

    let mut out: Vec<String> = vec![C::frame(w_, h_, t, (r0, r1))];
    out.push(tx(
        k,
        ed,
        &unit_line(ctx.cfg),
        Num::F(w_ as f64 / 2.0),
        Num::I(margin_top),
        "label-caps",
        t.ink,
        "middle",
        None,
        Some("unit"),
    )?);
    let taken = taken(data);
    let when = if taken.is_empty() {
        "—".to_string()
    } else {
        dmy(&taken)?
    };
    out.push(tx(
        k,
        ed,
        &format!("52 weeks to {when} · {repo_count} repositories"),
        Num::I(x0),
        Num::I(78),
        "label",
        t.ink,
        "start",
        Some("measured"),
        Some("dateline"),
    )?);
    let scale_n = std::cmp::max(td.hw_n, 1);
    let xs: Vec<f64> = (0..n)
        .map(|i| x0 as f64 + (i as i128 * (x1 - x0) as i128) as f64 / (n - 1) as f64)
        .collect();
    let y_of = |v: i128| base as f64 - ((base - top) as i128 * v) as f64 / scale_n as f64;
    let pts: Vec<(f64, f64)> = xs
        .iter()
        .zip(ns)
        .map(|(&x, &v)| (round_n(x, 1), round_n(y_of(v), 1)))
        .collect();
    out.push(format!(
        "<path d=\"{}\" fill=\"{}\" fill-opacity=\".55\"/>",
        C::monotone_path(&pts, Some(base as f64)),
        t.shallow_a
    ));
    if td.median > 0 {
        out.push(format!(
            "<path d=\"M{x0} {}H{x1}\" fill=\"none\" {}/>",
            E::fmt(y_of(td.median)),
            C::stroke_full("PEN", t.ink2, Some(0.9), Some("TRACK"), None, "butt", None)
        ));
    }
    out.push(format!(
        "<path d=\"M{x0} {base}H{x1}\" fill=\"none\" {}/>",
        C::stroke_full(
            "LINE",
            t.ink,
            Some(0.8),
            if stale { Some("PECK") } else { None },
            None,
            "butt",
            None
        )
    ));
    out.push(format!(
        "<path d=\"{}\" fill=\"none\" {}/>",
        C::monotone_path(&pts, None),
        C::stroke("LINE", t.ink)
    ));
    let (hx, hy) = pts[td.hw_i];
    let (lx, ly) = pts[td.lw_i];
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"5\" fill=\"{}\"/>",
        E::fmt(hx),
        E::fmt(hy),
        t.ink
    ));
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"4.5\" fill=\"{}\" {}/>",
        E::fmt(lx),
        E::fmt(ly),
        t.paper,
        C::stroke("LINE", t.ink)
    ));
    let mut hw_label = format!(
        "HW {} · wk of {} · {}{}",
        n_(td.hw_n),
        dm(&starts[td.hw_i])?,
        py(chart_name(&td.cause, data, ctx.cfg))?,
        td.sprint
    );
    if width(k, ed, &hw_label, "label")? > ((x1 - x0) - 40) as f64 {
        hw_label = format!("HW {} · wk of {}", n_(td.hw_n), dm(&starts[td.hw_i])?);
    }
    let (hlx, anchor) = if hx > (x0 + x1) as f64 / 2.0 {
        (hx - 14.0, "end")
    } else {
        (hx + 14.0, "start")
    };
    out.push(tx(
        k,
        ed,
        &hw_label,
        Num::F(hlx),
        Num::F(hy + 9.0),
        "label",
        t.ink,
        anchor,
        Some("measured"),
        Some("tide.hw"),
    )?);
    let ticks = month_ticks(starts)?;
    let d: String = ticks
        .iter()
        .map(|&(i, _)| format!("M{} {base}v6", E::fmt(xs[i])))
        .collect();
    out.push(format!(
        "<path d=\"{d}\" fill=\"none\" {}/>",
        C::stroke_c("HAIR", t.ink, 0.7, "butt")
    ));
    for &(i, letter) in &ticks {
        out.push(tx(
            k,
            ed,
            letter,
            Num::F(xs[i]),
            Num::I(base + 30),
            "label",
            t.ink2,
            "middle",
            None,
            None,
        )?);
    }
    let lw_label = format!("LW {} · wk of {}", n_(td.lw_n), dm(&starts[td.lw_i])?);
    let lw_w = width(k, ed, &lw_label, "label")?;
    let lxx = (lx.max(x0 as f64 + lw_w / 2.0)).min(x1 as f64 - lw_w / 2.0);
    out.push(tx(
        k,
        ed,
        &lw_label,
        Num::F(lxx),
        Num::I(base + 58),
        "label",
        t.muted,
        "middle",
        Some("measured"),
        Some("tide.lw"),
    )?);
    if stale {
        let tk = get(data, "taken");
        let when = if truthy(tk) {
            to_str(tk)
        } else {
            taken.clone()
        };
        out.push(tx(
            k,
            ed,
            &format!("no sounding taken {}", dmy(&when)?),
            Num::I(x0),
            Num::I(140),
            "label-italic",
            t.ink2,
            "start",
            None,
            None,
        )?);
    }
    out.push(tx(
        k,
        ed,
        &format!("CHART NO. {repo_count} · SHEET 2"),
        Num::I(r0),
        Num::I(margin_bot),
        "label-caps",
        t.muted,
        "start",
        None,
        Some("folio"),
    )?);
    Ok(E::svg(ed, w_, h_, &out.concat(), &k.glyph_defs(), NAME))
}

/// `soundings` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Soundings;

impl Sheet for Soundings {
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
        Ok(SheetOut {
            doc,
            report: Vec::new(),
        })
    }
    /// True of every edition: the desk register is not on the phone, so the alt does not promise it.
    fn alt(&self, data: &Value, cfg: &Value) -> String {
        match crate::alts::alt(NAME, data, cfg, std::path::Path::new(".")) {
            Some(Ok(s)) => s,
            _ => String::new(),
        }
    }
}
