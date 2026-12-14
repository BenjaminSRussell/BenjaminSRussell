//! Port of `scripts/sheets/approaches.py`: Sheet 3, "Approaches to Scrapy Harbor" (T3). The harbour chart of
//! the two systems: Scrapy Harbor to the west behind the WAL mole, rustmapper's survey ground to the east, the
//! proposed, unlit channel between them, the zones of confidence and the legend under the map. Built on the
//! depth field and contours of [`crate::chartlib_field`] and the water and furniture of
//! [`crate::chartlib_water`].

use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::chartlib::{self as c, Jitter, Pt};
use crate::chartlib_field::{
    self as cf, CoastFactor, Contour, Feature, Field, dist_to_polyline, halton, hypot, smoothstep,
};
use crate::chartlib_water as cw;
use crate::edition as E;
use crate::pyfmt::{Num, round_i, round_n};
use crate::pyv::{get, to_str, truthy};
use crate::timeline::Timeline;
use crate::tokens::{LOOP_PERIODS, Theme};
use crate::typeset::{Opts, SoundingOpts};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

pub const NAME: &str = "approaches";
pub const KIND: &str = "chart";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 1960)
    } else {
        (1280, 892)
    }
}

type R<T> = Result<T, String>;
pub type Rect = (f64, f64, f64, f64);

const PREFIX: &str = "c";
const SEED: &str = "27";
const DISPLAY: f64 = 0.68;

const W_DESK: f64 = 1280.0;
const H_DESK: f64 = 892.0;
const PAPER_MARGIN: i64 = 14;
const MAP_TOP: f64 = 20.0;
const MAP_BOTTOM: f64 = 584.0;
const BASE: f64 = 26.0;
const H_SND: f64 = 110.0;
const LEVELS: [f64; 5] = [0.0, 5.0, 10.0, 20.0, 50.0];
const INDEX_LEVELS: [f64; 2] = [10.0, 50.0];
pub const LDG_BRG: f64 = 290.0;
const SHOAL_R: f64 = 24.0;
const LIMIT_X: f64 = 1096.0;
const UNSURVEYED_FADE: (f64, f64) = (1080.0, 1150.0);
const SURVEY: Rect = (680.0, 160.0, 400.0, MAP_BOTTOM - 170.0);
const REP: Pt = (770.0, 176.0);
const ED_: Pt = (1004.0, 176.0);
const STRIP_Y: f64 = MAP_BOTTOM + 4.0;
pub const LEGEND: Rect = (36.0, STRIP_Y, 1208.0, 258.0);
const TITLE_C: Pt = (440.0, 46.0);
const ZOC: Rect = (690.0, 44.0, 392.0, 102.0);
pub const PANEL_SIZE: i64 = 19;
const LEGEND_PITCH: f64 = 24.0;
const ZOC_PITCH: f64 = 24.0;
const WORKS_DY: [f64; 4] = [110.0, 138.0, 162.0, 190.0];
const PH_X0: f64 = 55.0;
const PH_Y0: f64 = 180.0;
const PH_CROP: f64 = 1150.0;
pub const PH_LEGEND_Y: f64 = 1436.0;
pub const PH_LEGEND_INSET: f64 = 10.0;
const ZONE_TEXT: [(&str, &str); 3] = [
    ("A", "existence doubtful"),
    ("B", "exists, may not answer"),
    ("C", "as reported"),
];
const PHONE_ROWS: [&str; 21] = [
    "G can",
    "R nun",
    "Light",
    "Ldg line",
    "Anchorage",
    "Wk",
    "ED",
    "SD",
    "Danger line",
    "Waypoint",
    "Fix",
    "Rep",
    "Restricted",
    "Track line",
    "Hatch",
    "Limit of survey",
    "Tints",
    "Zone",
    "Height",
    "Upright",
    "Sloping",
];
const PHONE_FIGURE_ROWS: [&str; 3] = ["Height", "Upright", "Sloping"];

/// `RULES[scale]`: the neat-line insets.
pub fn rules(scale: &str) -> (i64, i64) {
    if scale == "phone" { (50, 55) } else { (26, 31) }
}

fn k_() -> f64 {
    (MAP_BOTTOM - MAP_TOP) / 680.0
}

/// `_y(v)`: a T3 y coordinate (20 … 700) in the compressed map.
fn y_(v: f64) -> f64 {
    E::I(MAP_TOP + (v - MAP_TOP) * k_()) as f64
}

fn ph_s() -> f64 {
    round_n(600.0 / (MAP_BOTTOM - MAP_TOP), 4)
}

fn anch() -> Pt {
    (172.0, y_(446.0))
}

fn dir() -> Pt {
    let a = (LDG_BRG - 180.0).to_radians();
    (a.sin(), -a.cos())
}

fn along(d: f64) -> Pt {
    let (a, u) = (anch(), dir());
    (E::I(a.0 + u.0 * d) as f64, E::I(a.1 + u.1 * d) as f64)
}

/// Every fixed point of the desk geography (Python's module constants).
struct Geo {
    anch: Pt,
    w4: Pt,
    w3: Pt,
    w2: Pt,
    w1: Pt,
    w0: Pt,
    course: Vec<Pt>,
    ldg_front: Pt,
    ldg_rear: Pt,
    grafana: Pt,
    shoal: Pt,
    wreck: Pt,
    wreck2: Pt,
    restricted: Vec<Pt>,
    zone_y: [(&'static str, f64); 3],
    sd: Pt,
    mole_a: Pt,
    mole_b: Pt,
    land: Vec<(f64, f64, f64, f64)>,
    carve: Vec<(f64, f64, f64, f64)>,
    mark_pts: Vec<Pt>,
}

/// `MARKS`: (kind, number, stage, side, character, begin)
const MARKS: [(&str, i64, &str, &str, &str, f64); 4] = [
    ("can", 1, "URLS", "port", "Fl G 4s", 0.0),
    ("nun", 2, "SCOUT", "starboard", "Fl R 4s", 2.0),
    ("can", 3, "ANALYZE", "port", "Fl(2) G 10s", 0.0),
    ("nun", 4, "SUMMARIZE", "starboard", "Fl(2) R 10s", 2.0),
];

fn geo() -> Geo {
    let anch = anch();
    let (w4, w3, w2, w1) = (along(90.0), along(185.0), along(270.0), along(380.0));
    let w0 = (608.0, y_(672.0));
    let legs = [
        ((w1, w2), 0.08, 26.0),
        ((w1, w2), 0.42, 24.0),
        ((w2, w3), 0.78, 24.0),
        ((w3, w4), 0.10, 26.0),
    ];
    let mark_pts = legs
        .iter()
        .zip(MARKS.iter())
        .map(|((leg, frac, off), m)| cw::lateral_offset(*leg, *frac, m.3, *off))
        .collect();
    Geo {
        anch,
        w4,
        w3,
        w2,
        w1,
        w0,
        course: vec![w0, w1, w2, w3, w4, anch],
        ldg_front: along(-52.0),
        ldg_rear: along(-100.0),
        grafana: (178.0, y_(200.0)),
        shoal: (440.0, y_(660.0)),
        wreck: (450.0, y_(330.0)),
        wreck2: (430.0, y_(275.0)),
        restricted: vec![
            (896.0, y_(300.0)),
            (1062.0, y_(300.0)),
            (1062.0, y_(420.0)),
            (896.0, y_(420.0)),
        ],
        zone_y: [("A", y_(215.0)), ("B", y_(405.0)), ("C", y_(595.0))],
        sd: (842.0, (E::I(SURVEY.1 + 4.0 * SURVEY.3 / 9.0) - 7) as f64),
        mole_a: (238.0, anch.1 - 34.0),
        mole_b: (366.0, anch.1 - 10.0),
        land: vec![
            (60.0, y_(130.0), 230.0, 70.0),
            (40.0, y_(330.0), 220.0, 70.0),
            (50.0, y_(560.0), 230.0, 70.0),
            (50.0, y_(720.0), 230.0, 70.0),
            (170.0, y_(200.0), 80.0, 42.0),
            (40.0, y_(60.0), 120.0, 45.0),
            (40.0, y_(760.0), 130.0, 45.0),
            (140.0, anch.1 + 2.0, 170.0, 50.0),
            (236.0, anch.1 - 38.0, 46.0, 58.0),
            (228.0, anch.1 + 60.0, 46.0, 58.0),
        ],
        carve: vec![
            (anch.0, anch.1, 52.0, -100.0),
            (anch.0 + 60.0, anch.1 + 20.0, 34.0, -62.0),
        ],
        mark_pts,
    }
}

/// The desk geography's named points (Python's module constants), for the tests.
pub struct Points {
    pub anch: Pt,
    pub w0: Pt,
    pub w1: Pt,
    pub w2: Pt,
    pub w3: Pt,
    pub w4: Pt,
    pub ldg_front: Pt,
    pub ldg_rear: Pt,
    pub rep: Pt,
    pub ed: Pt,
    pub sd: Pt,
    /// `ZONE_Y` A, B, C
    pub zone_y: [f64; 3],
}

/// The named points of the desk geography.
pub fn points() -> Points {
    let g = geo();
    Points {
        anch: g.anch,
        w0: g.w0,
        w1: g.w1,
        w2: g.w2,
        w3: g.w3,
        w4: g.w4,
        ldg_front: g.ldg_front,
        ldg_rear: g.ldg_rear,
        rep: REP,
        ed: ED_,
        sd: g.sd,
        zone_y: [g.zone_y[0].1, g.zone_y[1].1, g.zone_y[2].1],
    }
}

/// `_label_reserves()`
fn label_reserves(g: &Geo) -> Vec<Rect> {
    let cy = g.anch.1;
    let mid12 = ((g.w1.0 + g.w2.0) / 2.0, (g.w1.1 + g.w2.1) / 2.0);
    let mid01 = ((g.w0.0 + g.w1.0) / 2.0, (g.w0.1 + g.w1.1) / 2.0);
    let mut out = vec![
        (36.0, y_(244.0) - 34.0, 124.0, 84.0),
        (g.grafana.0 + 14.0, g.grafana.1 - 20.0, 150.0, 44.0),
        (36.0, cy - 106.0, 160.0, 76.0),
        (36.0, cy + 50.0, 180.0, 26.0),
        (36.0, cy + 96.0, 200.0, 100.0),
        (g.anch.0 - 52.0, cy + 6.0, 140.0, 32.0),
        (g.wreck.0 - 12.0, g.wreck.1 - 30.0, 240.0, 48.0),
        (g.wreck2.0 - 12.0, g.wreck2.1 - 30.0, 240.0, 48.0),
        (mid12.0 - 118.0, mid12.1 - 72.0, 190.0, 26.0),
        (g.mole_b.0 + 6.0, g.mole_b.1 - 26.0, 40.0, 30.0),
        (mid01.0 + 6.0, mid01.1 - 30.0, 50.0, 26.0),
        (g.shoal.0 - 120.0, g.shoal.1 - 40.0, 160.0, 72.0),
        (g.w0.0 + 44.0, MAP_BOTTOM - 32.0, 130.0, 28.0),
    ];
    for (&(mx, my), m) in g.mark_pts.iter().zip(MARKS.iter()) {
        if m.3 == "starboard" {
            out.push((mx - 10.0, my - 38.0, 160.0, 50.0));
        } else if m.1 == 1 {
            out.push((mx - 56.0, my - 12.0, 112.0, 56.0));
        } else {
            out.push((mx - 10.0, my - 12.0, 160.0, 50.0));
        }
    }
    for (a, b) in [(g.ldg_front, g.w1), (g.w1, g.w0)] {
        let n = 2i64.max((hypot(b.0 - a.0, b.1 - a.1) / 18.0).trunc() as i64);
        for i in 0..=n {
            let (fi, fnn) = (i as f64, n as f64);
            let x = a.0 + (b.0 - a.0) * fi / fnn;
            let y = a.1 + (b.1 - a.1) * fi / fnn;
            out.push((x - 6.0, y - 6.0, 12.0, 12.0));
        }
    }
    out
}

/// `_cut_segment(a, b, rect)`: the segment minus its run through `rect` (Liang–Barsky).
fn cut_segment(a: Pt, b: Pt, rect: Rect) -> Vec<(Pt, Pt)> {
    let ((ax, ay), (bx, by)) = (a, b);
    let (x0, y0, w, h) = rect;
    let (dx, dy) = (bx - ax, by - ay);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, ax - x0),
        (dx, x0 + w - ax),
        (-dy, ay - y0),
        (dy, y0 + h - ay),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return vec![(a, b)];
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            t0 = t0.max(r);
        } else {
            t1 = t1.min(r);
        }
    }
    if t0 >= t1 {
        return vec![(a, b)];
    }
    let mut pieces = Vec::new();
    if t0 > 0.0 {
        pieces.push((a, (round_n(ax + dx * t0, 1), round_n(ay + dy * t0, 1))));
    }
    if t1 < 1.0 {
        pieces.push(((round_n(ax + dx * t1, 1), round_n(ay + dy * t1, 1)), b));
    }
    pieces
}

/// `_Coast`: a falloff with its own inset per side and a fade along one axis.
struct SheetCoast {
    rect: Rect,
    /// l, r, t, b
    insets: [f64; 4],
    /// (axis is x, a, b)
    fade: (bool, f64, f64),
}

impl CoastFactor for SheetCoast {
    fn factor(&self, x: f64, y: f64) -> f64 {
        let (x0, y0, w, h) = self.rect;
        let mut f = 1.0;
        for (d, ins) in [
            (x - x0, self.insets[0]),
            (x0 + w - x, self.insets[1]),
            (y - y0, self.insets[2]),
            (y0 + h - y, self.insets[3]),
        ] {
            if d <= 0.0 {
                return 0.0;
            }
            if d < ins {
                f *= smoothstep(d / ins);
            }
        }
        let (is_x, a, b) = self.fade;
        let v = if is_x { x } else { y };
        let t = (v - a) / (b - a);
        if t >= 1.0 {
            return 0.0;
        }
        if t > 0.0 {
            f *= 1.0 - smoothstep(t);
        }
        f
    }
}

/// `_shore_distance(x, y)`
fn shore_distance(g: &Geo, x: f64, y: f64) -> f64 {
    let mut best = f64::INFINITY;
    for &(kx, ky, kh, amp) in &g.land {
        if amp <= 0.0 {
            continue;
        }
        best = best.min(hypot(x - kx, y - ky) - 0.55 * kh);
    }
    best.max(0.0)
}

/// `_depth_design(x, y)`
fn depth_design(g: &Geo, x: f64, y: f64) -> f64 {
    let sd = shore_distance(g, x, y);
    let mut d = if sd <= 85.0 {
        2.5 + sd * 0.09
    } else {
        10.15 + (sd - 85.0) * 0.055
    };
    d += 2.6 * ((y - 20.0) / 80.0).sin() + 1.6 * (x / 170.0).cos();
    let fair = dist_to_polyline(x, y, &g.course);
    d += 5.0 * (-(fair / 44.0).powf(2.0)).exp();
    let ay = g.anch.1;
    if x < 520.0 && y < ay - 20.0 {
        d -= 1.5 * smoothstep((ay - 20.0 - y) / 90.0) * smoothstep((520.0 - x) / 150.0);
    }
    3.0f64.max(56.0f64.min(d))
}

/// `_samples(jit)`
fn samples(g: &Geo, jit: &Jitter) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    let mut s = jit.sub("samples");
    let mut gy = 50;
    while gy < MAP_BOTTOM as i64 {
        let mut gx = 250;
        while gx < 1090 {
            let x = gx as f64 + s.offset(16.0);
            let y = gy as f64 + s.offset(14.0);
            gx += 96;
            if x < 232.0 || x > 1076.0 || y < 30.0 || y > MAP_BOTTOM - 8.0 {
                continue;
            }
            if hypot(x - g.shoal.0, y - g.shoal.1) < 66.0 {
                continue;
            }
            if hypot(x - g.anch.0, y - g.anch.1) < 110.0 {
                continue;
            }
            let v = depth_design(g, x, y) + s.offset(1.2);
            out.push((
                round_i(x) as f64,
                round_i(y) as f64,
                round_n(3.0f64.max(v), 1),
            ));
        }
        gy += 72;
    }
    out
}

fn ni(v: f64) -> Num {
    Num::I(v as i64)
}

fn nf(v: f64) -> Num {
    Num::F(v)
}

/// Python's `str(value)` for a JSON number or string.
fn py_str(v: &Value) -> String {
    to_str(v)
}

/// `BREAKS`
pub static BREAKS: &[(&str, &str, &str)] = &[
    (
        "Panel headers are set in role `label` with caps and +0.6 tracking, not `label-caps`",
        "the one `label-caps` run per sheet is the unit line outside the neat line; NOTES / ZONES OF CONFIDENCE / SYMBOLS headers are structural captions inside cartouches",
        "T5's rule guards the sheet caption; a chart's notes panels are headed in small tracked caps (NOAA 1980–2000)",
    ),
    (
        "Legend definitions and the notes bodies are `label` at PANEL_SIZE = 19, the role size, through one knob",
        "47 lines at 13 px rendered at 8.8 px in the README column; 17 rendered at 11.6; the v9.1 scale carries the display factor, so 19 on the sheet is 13 on the page and the key is set at the label size",
        "round-3 crit from the type, accessibility and cartography critics; the floor is for chart labels, not a key",
    ),
    (
        "The channel centreline from W1 inward is the leading line, not a pecked course",
        "COURSE dots run W0→W1 only; from W1 to the anchorage the solid Ldg line carries the waypoints",
        "the four inner legs are collinear on 290° by decision 1, and two line styles on one line would be noise",
    ),
    (
        "No inset: the harbour works are charted at chart scale",
        "quays named for the Delta tables and workers on the basin's shores, the WAL as a block mole with a head light",
        "round-2 crit: an inset over the 10-contour was the loudest thing on the sheet; a chart puts the works where they are",
    ),
    (
        "Phone edition is rotated 90° anticlockwise, 720 × 1960, with neat-line rules at 50/55 and its own legend",
        "point mapper P(x, y) → (55 + (y−20)·s, PH_Y0 + (1150−x)·s) with s = 600 / (MAP_BOTTOM − MAP_TOP), so the 564 px of charted water fill the 600 px between the rules; the unsurveyed band is cropped to 54 px of desk; the head and foot marginalia sit 24 px inside the sheet edge",
        "a phone sheet reads the channel down the screen (T3 §6); the README caption promises a legend on every width",
    ),
    (
        "The charted water runs to y 584, not 520, and the strip under it is the legend alone",
        "MAP_BOTTOM 520 → 584 (the T3 geography compressed ×0.83 instead of ×0.74); the survey ground is 414 tall with its track lines 46 px apart; the legend is 258 tall at a 24 px pitch with its header on one line",
        "at 19 px the 500 px map could not hold its labels without a collision",
    ),
    (
        "The title block stands at x 440 and the ZOC panel at x 690, 120 tall with 24 px rows",
        "the 41 px title is 383 px wide; the three ZOC rows are the letter, the source at +36 and the finding at +176",
        "at 41 px the title ran into the panel and at 19 px the rows overran their 86 px box",
    ),
    (
        "The works on the west shore are keyed glyph first: the symbol at the margin (x 40–66), the name after it at x 70",
        "Redis tanks, the traffic signal, PostgreSQL tanks and the summarization shed at a 24–28 px pitch, glyph boxes 10 px apart",
        "at 19 px 'PostgreSQL · metrics' is 161 px and ran through the tanks it named at x 160; at a 20 px pitch the signal's top lamp touched the Redis tanks",
    ),
    (
        "The three stage-table names are stacked under Prometheus; stage1_discovery is lettered west of its quay",
        "stage4_summaries at cy−66, stage1_discovery at cy−46, both from x 42, above the rear leading mark on that land",
        "at 19 px the two names on one baseline ran together ('stage4_summaries stage1_discovery')",
    ),
    (
        "The limit-of-survey legend sits on the unsurveyed side of its line",
        "x = LIMIT_X + 24, parallel to UNSURVEYED and centred between zones B and C",
        "at 19 px the run is 184 px, longer than the gap between the zone boxes on the line itself",
    ),
    (
        "G \"1\"'s label is centred below the mark and R \"2\"'s stands to its right; the other marks keep the outboard rule",
        "starboard labels above (y−20 / y−2), port labels below (y+16 / y+34), 18 px between the name and the character",
        "the outer leg descends across G \"1\"'s east, and 'Health Ldg Lts 290°' takes the water above R \"2\"",
    ),
    (
        "The wreck lies north of the mole at (450, _y(330)); the shoal at (440, _y(660)), its name to the north-west",
        "the branch name is lettered east of the wreck; a second charted branch takes the slot north-east of it; 'proposed · unlit' sits south-east of its channel at the map's foot",
        "the branch name (210 px) crossed into the survey ground and the mole caption; the shoal ring took the 'Local knowledge' line and G \"1\"'s label",
    ),
    (
        "Fewer soundings: 40 water figures at a 48 px gap, five per track line, none under the pencil note",
        "the halton budget is 40 (was 56), min_gap 48 (was 36), the survey lead five figures 76 px apart (was six at 60)",
        "at 16 px the figures are 17 × 12 px; at the old density they touched one another and the track-line fixes",
    ),
    (
        "No notes panels: the strip under the map is the legend alone and the desk sheet is 1280 × 892",
        "LEGEND at y 588 (the map's foot + 4), 258 tall; the sheet ends 46 px under it; the map keeps its scale",
        "the two NOTES blocks said the twelve facts the README prints as bullets directly under the sheet",
    ),
    (
        "No captions on the water: the legend defines Track line, Hatch and Zone; the ZOC table has no footnote",
        "'write-ahead log · one cell per sounding', 'one shard per core · 8 here', 'Local knowledge advised · see Notices 1–5' and 'A: as declared by the site. B, C: as found.' are gone; the works keep their names",
        "show, don't tell: each explained a mark the key already decodes, and the left column was the densest text on the page",
    ),
    (
        "The frame insets are 26/31 and both margin lines sit clear of the outer rule",
        "unit line and chart number on baseline 19 (cap top 5.5 from the sheet edge, 7 above the rule); the folio 'CHART NO. {N} · SHEET 3' on baseline h−8 (cap top 4.5 under the rule); the paper's plate mark stays at 14",
        "at 14/19 the 19 px caps sat under the dashed neat line, top and bottom; a margin holds a 19 px line with ≥ 6 px to spare, and a chart prints its number once, clear of the border",
    ),
    (
        "The leading line is cut where it would cross the 'Delta Lake' label, and every late label reserves a padded box",
        "a Liang–Barsky cut of the line against the label's box (+6 / +4 px); the contour-figure reserves are padded by the figure's own half-width (14 × 10) because contour_labels tests the anchor point, not the figure's box",
        "lines yield to names; the leading line and a '20' figure printed through 'Delta Lake' at 870 px",
    ),
    (
        "Light characters slope until measured; the leading marks are lights; the survey line slopes while trial is null",
        "Grafana Lt's character is its own run (label-italic, illustrative) unless claims.scrape_interval is measured with a sha; the mole head and the two leading marks carry a lit core, a flare and a sloping 'F'; the title block adds 'IALA Region B · marks numbered from seaward'",
        "a character is a figure (hydrographer finding 1); Ldg Lts carry light stars, Ldg Bns do not (finding 4); the source line is the chart's strongest claim and the ground under it is all sloping (finding 2)",
    ),
    (
        "Doubt marks agree with the ZOC table: Rep and ED in zone A, SD on the zone B line, nothing in C",
        "REP (770, 176), ED_ (1004, 176), SD on track line 4 at x 842",
        "ED stood in the zone the table says exists, SD in the zone the table calls 'as reported' (finding 6)",
    ),
    (
        "Legend: no 'Correction' and no 'Underlined' row; 'Obstn' and 'Inset' rows added",
        "nothing on any sheet is revised or above datum; the footer letters 'Obstn rep. 2026 (PA)' and the hero draws the dashed coverage box; 36 rows in four columns of nine",
        "the legend defines every symbol used and nothing it does not use (finding 8)",
    ),
    (
        "Phone legend: 24 rows in two columns at a 34 px pitch, 10 px inside the rules either side, glyphs at ×1.7",
        "Zone with A/B/C named, Fix, Waypoint, Track line, Hatch, Tints, Height and Upright join the 13 rows; the sheet grows to 1960; the phone prints 7 water soundings at 18 px (was 14) rather than smaller ones",
        "the phone draws zones, fixes, waypoints and a hatch its key did not define; 18 px is 9 CSS px on a phone, so the figures are thinned, not shrunk",
    ),
    (
        "Phone: '429 Shoal' anchored end at the shoal's east edge; R \"4\"'s label above its mark",
        "the run ends 24 px inside the right rule; the label clears the leading line by 12 px and the mole by 20",
        "the name was clipped to '429 Shoa' and the leading line ran through the label",
    ),
];

/// A legend row's drawing (Python's per-row lambdas).
#[derive(Clone)]
enum Draw {
    /// `sym(name, dx, dy, sc)`
    Sym(&'static str, f64, f64, f64),
    Ldg,
    Lamps,
    /// an italic or upright abbreviation: (text, role, dx)
    Text(&'static str, &'static str, f64),
    LetterBox(String),
    Course,
    Proposed,
    Danger,
    Inset,
    Tints,
    Contours,
    Approx,
    Restricted,
    Track,
    Check,
    Hatch,
    Limit,
    Height,
    Sounding,
    Sheet1,
    Upright,
    Sloping,
}

struct Sh<'c, 'a> {
    ctx: &'c mut Ctx<'a>,
    own_tl: Option<Timeline>,
    g: Geo,
    t: &'static Theme,
    night: bool,
    phone: bool,
    w: i64,
    h: i64,
    rules: (i64, i64),
    jit: Jitter,
    defs: Vec<String>,
    layers: HashMap<&'static str, Vec<String>>,
    symbols_used: BTreeSet<String>,
    legend_ids: BTreeSet<String>,
    lights: Vec<Value>,
    extra_excl: Vec<Rect>,
    repo_count: i64,
    shards: i64,
    scrape: Option<i64>,
    scrape_measured: bool,
    scrapy: Value,
    trial: Value,
    field: Option<Field>,
    cs: Vec<Contour>,
    breaks: Vec<(usize, usize, usize)>,
    field_report: Value,
    track_segs: Vec<(Pt, Pt)>,
    note_pos: Pt,
    proposed_start: Pt,
    soundings: usize,
}

const LAYERS: [&str; 8] = [
    "paper",
    "water",
    "soundings",
    "lines",
    "marks",
    "panels",
    "frame",
    "margin",
];

/// `stroke(key, color, opacity, dash, caps=caps)`
fn st(key: &str, color: &str, opacity: Option<f64>, dash: Option<&str>, caps: &str) -> String {
    c::stroke_full(key, color, opacity, dash, None, caps, None)
}

fn line(d: &str, attrs: &str) -> String {
    format!("<path d=\"{d}\" fill=\"none\" {attrs}/>")
}

impl<'c, 'a> Sh<'c, 'a> {
    fn new(ctx: &'c mut Ctx<'a>) -> R<Sh<'c, 'a>> {
        let ed = ctx.ed;
        let phone = ed.phone();
        let own_tl = if ed.motion && !phone {
            None
        } else {
            Some(Timeline::null(NAME, false))
        };
        let (w, h) = size(ed.scale);
        let data = ctx.data;
        let repo_count = {
            let rc = get(data, "repo_count");
            if truthy(rc) {
                rc.as_f64().map(|v| v.trunc() as i64).unwrap_or(0)
            } else {
                get(data, "repos").as_array().map(|a| a.len()).unwrap_or(0) as i64
            }
        };
        let empty = Value::Null;
        let log = ctx.log.unwrap_or(&empty);
        let shards_v = get(get(log, "profile"), "shards");
        let shards = if truthy(shards_v) {
            match shards_v {
                Value::Number(n) => n.as_f64().unwrap_or(8.0).trunc() as i64,
                Value::String(s) => s.trim().parse::<i64>().map_err(|e| e.to_string())?,
                _ => 8,
            }
        } else {
            8
        };
        let claims = get(data, "claims");
        let sic = get(claims, "scrape_interval");
        let si_v = get(sic, "value");
        let si: Option<i64> = match si_v {
            Value::Null => None,
            Value::Number(n) => n.as_f64().map(|f| f.trunc() as i64),
            Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.trunc() as i64),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        };
        let scrape = match si {
            Some(v) if LOOP_PERIODS.contains(&(v as f64)) => Some(v),
            _ => {
                if matches!(si_v, Value::Null) {
                    Some(15)
                } else {
                    None
                }
            }
        };
        let scrape_measured = truthy(get(sic, "measured")) && scrape.is_some() && scrape == si;
        let scrapy = get(data, "repos")
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|r| get(r, "name") == &Value::from("Scrapy"))
                    .cloned()
            })
            .unwrap_or_else(|| json!({}));
        let trial = get(data, "trial").clone();
        let mut layers = HashMap::new();
        for n in LAYERS {
            layers.insert(n, Vec::new());
        }
        Ok(Sh {
            t: ed.theme,
            night: ed.dark(),
            phone,
            w,
            h,
            rules: rules(ed.scale),
            ctx,
            own_tl,
            g: geo(),
            jit: Jitter::new(SEED, "approaches"),
            defs: Vec::new(),
            layers,
            symbols_used: BTreeSet::new(),
            legend_ids: BTreeSet::new(),
            lights: Vec::new(),
            extra_excl: Vec::new(),
            repo_count,
            shards,
            scrape,
            scrape_measured,
            scrapy,
            trial,
            field: None,
            cs: Vec::new(),
            breaks: Vec::new(),
            field_report: Value::Null,
            track_segs: Vec::new(),
            note_pos: (0.0, 0.0),
            proposed_start: (0.0, 0.0),
            soundings: 0,
        })
    }

    fn tl(&mut self) -> &mut Timeline {
        match &mut self.own_tl {
            Some(t) => t,
            None => self.ctx.tl,
        }
    }

    fn push(&mut self, layer: &'static str, s: String) {
        self.layers.get_mut(layer).unwrap().push(s);
    }

    fn field(&self) -> &Field {
        self.field.as_ref().unwrap()
    }

    // ---------------------------------------------------------------- helpers
    fn p(&self, x: f64, y: f64) -> Pt {
        if !self.phone {
            return (x, y);
        }
        let s = ph_s();
        (
            round_n(PH_X0 + (y - MAP_TOP) * s, 1),
            round_n(PH_Y0 + (PH_CROP - x) * s, 1),
        )
    }

    /// `P(x, y)` as Python's numbers: the desk keeps the caller's ints, the phone rounds to floats.
    fn pn(&self, x: Num, y: Num) -> (Num, Num) {
        if !self.phone {
            return (x, y);
        }
        let (a, b) = self.p(x.f(), y.f());
        (nf(a), nf(b))
    }

    fn ppts(&self, pts: &[Pt]) -> Vec<Pt> {
        pts.iter().map(|&(x, y)| self.p(x, y)).collect()
    }

    fn prect(&self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        if !self.phone {
            return (x, y, w, h);
        }
        let (x0, y0) = self.p(x, y);
        let (x1, y1) = self.p(x + w, y + h);
        (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }

    fn opts(&self) -> Opts<'static> {
        Opts {
            edition: self.ctx.ed.theme.edition,
            scale: Some(self.ctx.ed.scale),
            ..Default::default()
        }
    }

    fn txt_o(&mut self, s: &str, x: Num, y: Num, role: &str, o: Opts) -> R<String> {
        self.ctx.k.text_use(s, x, y, role, &o)
    }

    fn txt(&mut self, s: &str, x: Num, y: Num, role: &str) -> R<String> {
        let o = self.opts();
        self.txt_o(s, x, y, role, o)
    }

    fn txt_a(&mut self, s: &str, x: Num, y: Num, role: &str, anchor: &'static str) -> R<String> {
        let o = Opts {
            anchor: Some(anchor),
            ..self.opts()
        };
        self.txt_o(s, x, y, role, o)
    }

    /// chartlib's label_cb (`k.label`), anchor start.
    fn lbl(&mut self, s: &str, x: Num, y: Num, role: &str) -> R<String> {
        let o = Opts {
            anchor: Some("start"),
            ..self.opts()
        };
        self.ctx.k.label(s, x, y, role, &o)
    }

    fn width_o(&mut self, s: &str, role: &str, size: Option<i64>) -> R<f64> {
        let o = Opts {
            size: size.map(Num::I),
            ..self.opts()
        };
        self.ctx.k.text_width(s, role, &o)
    }

    fn width(&mut self, s: &str, role: &str) -> R<f64> {
        self.width_o(s, role, None)
    }

    /// `fit(s, role, avail, size=size)`: the build fails loudly, never silently clips.
    fn fit(&mut self, s: &str, role: &str, avail: f64, size: Option<i64>) -> R<String> {
        let w = self.width_o(s, role, size)?;
        if w > avail {
            return Err(format!(
                "approaches: {} ({role}) is {} px, cell allows {} px",
                crate::pyv::repr(&Value::from(s)),
                crate::pyfmt::fixed(w, 0),
                crate::pyfmt::fixed(avail, 0)
            ));
        }
        Ok(s.to_string())
    }

    /// `snd(v, x, y, sub, truth, role=role, key=key)`
    #[allow(clippy::too_many_arguments)]
    fn snd(
        &mut self,
        v: &str,
        x: Num,
        y: Num,
        sub: Option<&str>,
        truth: &str,
        role: Option<&str>,
        key: Option<&str>,
    ) -> R<String> {
        let o = SoundingOpts {
            sub,
            truth: Some(truth),
            role,
            edition: self.ctx.ed.theme.edition,
            scale: Some(self.ctx.ed.scale),
            key: key.map(String::from),
            opacity: if self.night { Some(0.7) } else { None },
            ..Default::default()
        };
        self.ctx.k.sounding(v, x, y, &o)
    }

    fn use_(&mut self, name: &str, x: f64, y: f64, scale: f64, rotate: f64) -> String {
        self.symbols_used.insert(name.to_string());
        c::use_sym(name, x, y, PREFIX, scale, rotate)
    }

    fn use1(&mut self, name: &str, x: f64, y: f64) -> String {
        self.use_(name, x, y, 1.0, 0.0)
    }

    fn use_legend(&mut self, name: &str, x: f64, y: f64, scale: f64) -> String {
        self.legend_ids.insert(name.to_string());
        self.symbols_used.insert(name.to_string());
        c::use_sym(name, x, y, PREFIX, scale, 0.0)
    }

    fn exclude(&mut self, name: &str, x: Num, y: Num, w: Num, h: Num) {
        self.ctx.k.exclude(name, x, y, w, h);
        self.extra_excl.push((x.f(), y.f(), w.f(), h.f()));
    }

    fn cartouche(&mut self, r: Rect, name: &str) -> String {
        let (x, y, w, h) = r;
        let out = format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" {}/>",
            E::I(x),
            E::I(y),
            E::I(w),
            E::I(h),
            self.t.paper,
            st("HAIR", self.t.ink, Some(0.85), None, "butt")
        );
        self.exclude(name, ni(x - 4.0), ni(y - 4.0), ni(w + 8.0), ni(h + 8.0));
        out
    }

    /// A light's character: upright with its key only when measured; otherwise sloping, illustrative.
    fn character(
        &mut self,
        ch: &str,
        x: Num,
        y: Num,
        measured: bool,
        key: Option<&str>,
    ) -> R<String> {
        if measured {
            let o = Opts {
                truth: Some("measured"),
                key: key.map(String::from),
                ..self.opts()
            };
            self.txt_o(ch, x, y, "label", o)
        } else {
            let o = Opts {
                truth: Some("illustrative"),
                ..self.opts()
            };
            self.txt_o(ch, x, y, "label-italic", o)
        }
    }

    fn delta_lake_pos(&self) -> (Num, Num) {
        let a = self.g.anch;
        if self.phone {
            let (x, y) = self.p(a.0 - 50.0, a.1 + 46.0);
            return (nf(x), nf(y));
        }
        (ni(a.0 - 2.0), ni(a.1 + 34.0))
    }

    fn delta_lake_box(&mut self) -> R<Rect> {
        let (x, y) = self.delta_lake_pos();
        let (x, y) = (x.f(), y.f());
        let w = self.width("Delta Lake", "place-water")?;
        let size = if self.phone { 30.0 } else { 25.0 };
        let x0 = x - w / 2.0;
        Ok((
            x0 - 6.0,
            y - 0.74 * size - 4.0,
            w + 12.0,
            0.74 * size + 0.22 * size + 8.0,
        ))
    }

    fn light_group(
        &mut self,
        x: f64,
        y: f64,
        lit_id: &str,
        character: &str,
        begin: f64,
        r: f64,
    ) -> R<String> {
        let anim = if self.tl().motion() && character != "F" {
            let name = format!("{lit_id}-fl");
            self.tl().flash(character, begin, &name)?
        } else {
            String::new()
        };
        let halo = if self.night { 14.0 } else { 0.0 };
        let core = c::lit_core(x, y, self.t, lit_id, r, halo, PREFIX);
        self.lights.push(json!({
            "id": lit_id,
            "character": character,
            "color": self.t.light_core,
            "bbox": [E::I(x - 14.0), E::I(y - 14.0), 28, 28],
        }));
        Ok(format!("<g>{anim}{core}</g>"))
    }
}

impl Sh<'_, '_> {
    // ---------------------------------------------------------------- the field
    fn build_field(&mut self) {
        let samples_d = samples(&self.g, &self.jit);
        let (coast, samples, extra, feats, w, h, h_snd);
        let mut land_carve = self.g.land.clone();
        land_carve.extend(self.g.carve.iter().copied());
        if !self.phone {
            coast = SheetCoast {
                rect: (6.0, MAP_TOP, 1254.0, MAP_BOTTOM - MAP_TOP + 60.0),
                insets: [6.0, 24.0, 24.0, 24.0],
                fade: (true, UNSURVEYED_FADE.0, UNSURVEYED_FADE.1),
            };
            samples = samples_d;
            extra = land_carve;
            feats = vec![Feature::new(
                "429 Shoal",
                0.0,
                "shoal",
                self.g.shoal.0,
                self.g.shoal.1,
                SHOAL_R,
            )];
            (w, h) = (W_DESK, H_DESK);
            h_snd = H_SND;
        } else {
            let s = ph_s();
            let (fa, fb) = (
                self.p(UNSURVEYED_FADE.0, 0.0).1,
                self.p(UNSURVEYED_FADE.1, 0.0).1,
            );
            let x0 = self.p(0.0, MAP_TOP).0;
            let x1 = self.p(0.0, MAP_BOTTOM).0;
            let yb = self.p(0.0, 0.0).1;
            coast = SheetCoast {
                rect: (x0 - 8.0, PH_Y0 - 10.0, x1 - x0 + 16.0, yb - PH_Y0 + 20.0),
                insets: [24.0, 24.0, 24.0, 6.0],
                fade: (false, fa, fb),
            };
            samples = samples_d
                .iter()
                .map(|&(x, y, v)| {
                    let (a, b) = self.p(x, y);
                    (a, b, v)
                })
                .collect();
            extra = land_carve
                .iter()
                .map(|&(x, y, hh, amp)| {
                    let (a, b) = self.p(x, y);
                    (a, b, hh * s, amp)
                })
                .collect();
            let (px, py) = self.p(self.g.shoal.0, self.g.shoal.1);
            feats = vec![Feature::new("429 Shoal", 0.0, "shoal", px, py, SHOAL_R * s)];
            (w, h) = (720.0, 1960.0);
            h_snd = H_SND * s;
        }
        let field = Field::from_soundings(
            w,
            h,
            &samples,
            BASE,
            &feats,
            Some(Box::new(coast)),
            h_snd,
            &extra,
        );
        self.cs = cf::contours(&field, &LEVELS);
        let unclosed: Vec<Value> = cf::closed_check(&self.cs, Some(&[0.0, 5.0, 10.0]), 30.0)
            .into_iter()
            .map(|(lv, len)| json!([lv, len]))
            .collect();
        self.field_report = json!({
            "n_samples": field.report.n_samples,
            "residual_max": round_n(field.report.residual_max, 4),
            "unclosed": unclosed,
        });
        self.field = Some(field);
    }

    // ---------------------------------------------------------------- layers
    fn draw_paper(&mut self) {
        let (d, b) = c::paper(self.w, self.h, self.t, self.ctx.ed.name, &self.jit);
        let _ = PAPER_MARGIN;
        self.defs.push(d);
        self.push("paper", b);
    }

    fn map_rect(&self) -> Rect {
        if self.phone {
            let x0 = self.p(0.0, MAP_TOP).0;
            let x1 = self.p(0.0, MAP_BOTTOM).0;
            return (x0, PH_Y0, x1 - x0, self.p(0.0, 0.0).1 - PH_Y0);
        }
        let r1 = self.rules.1 as f64;
        (r1, r1, self.w as f64 - 2.0 * r1, MAP_BOTTOM - r1)
    }

    fn draw_water(&mut self) -> R<()> {
        let t = self.t;
        let (mx, my, mw, mh) = self.map_rect();
        self.defs.push(format!(
            "<clipPath id=\"neat\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
            E::fmt(mx),
            E::fmt(my),
            E::fmt(mw),
            E::fmt(mh)
        ));
        let mut w: Vec<String> = vec!["<g clip-path=\"url(#neat)\">".into()];
        w.push(cw::tint_bands(&self.cs, t, &[10.0, 5.0]));
        w.push(cw::coastline_cs(&self.cs, t, !(self.night || self.phone)));
        if !self.phone {
            for poly in cw::level_polygons(&self.cs, 0.0) {
                if c::polygon_area(&poly).abs() > 4000.0 {
                    w.push(cw::coast_vignette_default(&poly, t, &self.jit, 11.0));
                }
            }
        }
        let shoal_pt = self.p(self.g.shoal.0, self.g.shoal.1);
        w.push(cw::danger_lines(
            &self.cs,
            5.0,
            t,
            &self.jit,
            Some(&[shoal_pt]),
        ));
        let op = 0.55 * (if self.night { 0.6 } else { 1.0 });
        if self.phone {
            self.breaks = Vec::new();
            w.push(cf::draw_contours(
                &self.cs,
                &INDEX_LEVELS,
                t,
                None,
                &[],
                op,
                60.0,
            ));
        } else {
            let g = &self.g;
            let mut excl: Vec<Rect> = vec![
                ZOC,
                (TITLE_C.0 - 195.0, MAP_TOP, 390.0, 130.0),
                (LIMIT_X - 10.0, MAP_TOP, 180.0, MAP_BOTTOM - MAP_TOP),
                SURVEY,
                (g.mole_a.0 - 10.0, g.mole_a.1 - 30.0, 160.0, 60.0),
            ];
            excl.extend(
                label_reserves(g)
                    .into_iter()
                    .map(|(x, y, w, h)| (x - 14.0, y - 10.0, w + 28.0, h + 20.0)),
            );
            let breaks =
                cf::contour_labels(&self.cs, 200.0, 18.0, &excl, Some(&[5.0, 10.0, 20.0, 50.0]));
            let mut kept = Vec::new();
            let mut anchors: Vec<Pt> = Vec::new();
            for br in breaks {
                let (bx, by, _a) = cf::break_anchor(&self.cs[br.0], br.1, br.2);
                if !((70.0..=1060.0).contains(&bx) && (44.0..=MAP_BOTTOM - 22.0).contains(&by)) {
                    continue;
                }
                if anchors
                    .iter()
                    .any(|&(qx, qy)| hypot(bx - qx, by - qy) < 28.0)
                {
                    continue;
                }
                kept.push(br);
                anchors.push((bx, by));
            }
            self.breaks = kept;
            let approx = (
                UNSURVEYED_FADE.0 - 40.0,
                MAP_TOP,
                LIMIT_X - UNSURVEYED_FADE.0 + 40.0,
                MAP_BOTTOM - MAP_TOP,
            );
            w.push(cf::draw_contours(
                &self.cs,
                &INDEX_LEVELS,
                t,
                Some(approx),
                &self.breaks,
                op,
                60.0,
            ));
        }
        let band = self.prect(
            LIMIT_X,
            MAP_TOP,
            (if self.phone { PH_CROP } else { 1260.0 }) - LIMIT_X,
            MAP_BOTTOM - MAP_TOP,
        );
        let ramp = if self.phone {
            None
        } else {
            Some((band.0, band.0 + 40.0))
        };
        let spacing = if self.phone {
            Some(cw::hatch_spacing("unsurveyed") * DISPLAY / 0.5)
        } else {
            None
        };
        let (hd, hb) = cw::hatch(
            band,
            t,
            &mut self.jit.sub("band"),
            "unsurveyed",
            "hatch-band",
            ramp,
            spacing,
        );
        self.defs.push(hd);
        w.push(if self.night {
            format!("<g opacity=\".35\">{hb}</g>")
        } else {
            hb
        });
        w.push("</g>".into());
        if !self.phone {
            for y0 in [y_(300.0), y_(560.0)] {
                let y0i = y0 as i64;
                let r1 = self.rules.1 as f64;
                let (hd2, hb2) = cw::hatch(
                    (self.w as f64 - r1 - 1.0, y0, r1 + 1.0, 24.0),
                    t,
                    &mut self.jit.sub(&format!("gap{y0i}")),
                    "unsurveyed",
                    &format!("hatch-gap{y0i}"),
                    None,
                    None,
                );
                self.defs.push(hd2);
                w.push(if self.night {
                    format!("<g opacity=\".35\">{hb2}</g>")
                } else {
                    hb2
                });
            }
        }
        self.layers.get_mut("water").unwrap().extend(w);
        Ok(())
    }

    fn draw_contour_figures(&mut self) -> R<()> {
        if self.phone {
            return Ok(());
        }
        let mut out = Vec::new();
        for (ci, i0, i1) in self.breaks.clone() {
            let ctr = &self.cs[ci];
            let level = ctr.level;
            let (x, y, ang) = cf::break_anchor(ctr, i0, i1);
            let o = Opts {
                anchor: Some("middle"),
                rotate: Some(nf(ang)),
                fill: Some(self.t.ink2),
                semantic: Some(false),
                ..self.opts()
            };
            out.push(self.txt_o(
                &(level.trunc() as i64).to_string(),
                nf(x),
                nf(y + 3.5),
                "contour-figure",
                o,
            )?);
            self.extra_excl.push((x - 10.0, y - 8.0, 20.0, 14.0));
        }
        self.layers.get_mut("soundings").unwrap().extend(out);
        Ok(())
    }

    fn draw_limit_and_zones(&mut self) -> R<()> {
        let t = self.t;
        let mut g = self.jit.sub("limit");
        let mut pts = Vec::new();
        let mut y = MAP_TOP;
        while y <= MAP_BOTTOM {
            pts.push((LIMIT_X + g.offset(6.0), y));
            y += 48.0;
        }
        pts.push((LIMIT_X + g.offset(6.0), MAP_BOTTOM));
        let pp = self.ppts(&pts);
        let d = format!(
            "M{}",
            pp.iter()
                .map(|(x, y)| format!("{} {}", E::fmt(*x), E::fmt(*y)))
                .collect::<Vec<_>>()
                .join("L")
        );
        self.push(
            "lines",
            line(&d, &st("PEN", t.ink, Some(0.85), Some("LIMIT"), "butt")),
        );
        for (letter, zy) in self.g.zone_y {
            let (x, y) = self.pn(ni(LIMIT_X), ni(zy));
            let (bw, y) = if self.phone {
                (30i64, y.add(Num::I(16)))
            } else {
                (16i64, y)
            };
            let (xf, yf, bwf) = (x.f(), y.f(), bw as f64);
            self.push(
                "lines",
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{bw}\" height=\"{bw}\" fill=\"{}\" {}/>",
                    E::fmt(xf - bwf / 2.0),
                    E::fmt(yf - bwf / 2.0),
                    t.paper,
                    st("PEN", t.ink, Some(0.9), None, "butt")
                ),
            );
            let dy = if self.phone { Num::I(9) } else { Num::F(4.5) };
            let s = self.txt_a(letter, x, y.add(dy), "label", "middle")?;
            self.push("lines", s);
            self.extra_excl
                .push((xf - bwf, yf - bwf, 2.0 * bwf, 2.0 * bwf));
        }
        let limit_label = to_str(get(get(self.ctx.cfg, "copy"), "limit_label"));
        if self.phone {
            let (lx, ly) = self.p(LIMIT_X, MAP_TOP);
            let s = self.txt(&limit_label, nf(lx + 4.0), nf(ly - 12.0), "label")?;
            self.push("marks", s);
            let rx = self.p(LIMIT_X, MAP_BOTTOM).0;
            let o = Opts {
                anchor: Some("end"),
                tracking: Some(2.0),
                fill: Some(t.unsurveyed),
                ..self.opts()
            };
            let s = self.txt_o("UNSURVEYED", nf(rx - 4.0), nf(ly - 12.0), "label", o)?;
            self.push("marks", s);
        } else {
            let zb = self.g.zone_y[1].1;
            let zc = self.g.zone_y[2].1;
            let o = Opts {
                anchor: Some("middle"),
                rotate: Some(Num::I(-90)),
                ..self.opts()
            };
            let s = self.txt_o(
                &limit_label,
                ni(LIMIT_X + 24.0),
                nf((zb + zc) / 2.0),
                "label",
                o,
            )?;
            self.push("marks", s);
            let o = Opts {
                anchor: Some("middle"),
                rotate: Some(Num::I(-90)),
                tracking: Some(2.0),
                fill: Some(t.unsurveyed),
                ..self.opts()
            };
            let s = self.txt_o(
                "UNSURVEYED",
                Num::I(1182),
                nf((MAP_TOP + MAP_BOTTOM) / 2.0 + 20.0),
                "label",
                o,
            )?;
            self.push("marks", s);
        }
        Ok(())
    }

    fn survey_lines(&self) -> Vec<(Pt, Pt)> {
        let (x0, y0, w, h) = SURVEY;
        let n = self.shards;
        (0..n)
            .map(|i| {
                let y = y0 + ((i + 1) as f64) * h / ((n + 1) as f64);
                ((x0 + 10.0, round_n(y, 1)), (x0 + w - 10.0, round_n(y, 1)))
            })
            .collect()
    }

    fn seg_d(&self, a: Pt, b: Pt) -> String {
        format!(
            "M{} {}L{} {}",
            E::fmt(a.0),
            E::fmt(a.1),
            E::fmt(b.0),
            E::fmt(b.1)
        )
    }

    fn draw_survey_ground(&mut self) -> R<()> {
        let t = self.t;
        let segs = self.survey_lines();
        self.track_segs = segs.clone();
        let (rx0, ry0) = self.g.restricted[0];
        let (rx1, ry1) = self.g.restricted[2];
        let mut d = String::new();
        for &((ax, ay), (bx, by)) in &segs {
            if ry0 - 6.0 < ay && ay < ry1 + 6.0 {
                d += &self.seg_d(self.p(ax, ay), self.p(rx0 - 6.0, ay));
                if bx > rx1 + 12.0 {
                    d += &self.seg_d(self.p(rx1 + 6.0, ay), self.p(bx, by));
                }
            } else {
                d += &self.seg_d(self.p(ax, ay), self.p(bx, by));
            }
        }
        self.push(
            "lines",
            line(&d, &st("HAIR", t.ink, Some(0.55), Some("TRACK"), "butt")),
        );
        if !self.phone {
            let mut d = String::new();
            let (ya, yb) = (segs[0].0.1, segs[segs.len() - 1].0.1);
            for x in [790, 890, 990] {
                let xf = x as f64;
                if rx0 - 6.0 < xf && xf < rx1 + 6.0 {
                    d += &format!(
                        "M{x} {}L{x} {}M{x} {}L{x} {}",
                        E::fmt(ya),
                        E::fmt(ry0 - 6.0),
                        E::fmt(ry1 + 6.0),
                        E::fmt(yb)
                    );
                } else {
                    d += &format!("M{x} {}L{x} {}", E::fmt(ya), E::fmt(yb));
                }
            }
            self.push(
                "lines",
                line(&d, &st("HAIR", t.ink, Some(0.35), Some("TRACK"), "butt")),
            );
        }
        let rp = self.ppts(&self.g.restricted);
        self.push("lines", cw::restricted_line(&rp, t));
        if self.phone {
            let (x, y) = self.p((rx0 + rx1) / 2.0, (ry0 + ry1) / 2.0);
            let s = self.txt_a("robots.txt", nf(x), nf(y + 9.0), "label", "middle")?;
            self.push("marks", s);
        } else {
            let o = Opts {
                within: Some(vec![ni(rx0), ni(ry0), ni(rx1 - rx0), ni(ry1 - ry0)]),
                ..self.opts()
            };
            let s = self.txt_o(
                "robots.txt · Disallow",
                ni(rx0 + 6.0),
                ni(ry0 + 19.0),
                "label",
                o,
            )?;
            self.push("marks", s);
        }
        for (kind, (x, y)) in [("Rep", REP), ("ED", ED_)] {
            let (px, py) = self.pn(ni(x), ni(y));
            let (glyph, dx) = cw::doubt_glyph(kind, px.f(), py.f(), PREFIX);
            let lab = self.lbl(
                kind,
                px.add(Num::I(dx as i64)),
                py.add(Num::I(4)),
                "label-italic",
            )?;
            self.push("marks", glyph + &lab);
            self.symbols_used
                .insert(if kind == "Rep" { "rep" } else { "ed" }.to_string());
            self.extra_excl
                .push((px.f() - 12.0, py.f() - 12.0, 50.0, 24.0));
        }
        let sd = self.g.sd;
        let (sx, sy) = self.pn(ni(sd.0), ni(sd.1));
        if self.phone {
            let lab = self.lbl("SD", sx, sy.add(Num::I(4)), "label-italic")?;
            self.push("marks", lab);
        } else {
            let v = E::I(self.field().value(sd.0, sd.1)).to_string();
            let s = self.snd(&v, sx, sy.add(Num::I(4)), None, "illustrative", None, None)?;
            self.push("marks", s);
            let lab = self.lbl("SD", sx.add(Num::I(14)), sy.add(Num::I(4)), "label-italic")?;
            self.push("marks", lab);
            self.extra_excl
                .push((sx.f() - 14.0, sy.f() - 12.0, 54.0, 20.0));
            let (y1, y2) = (segs[0].0.1, segs[1].0.1);
            let (nx, ny) = (696i64, E::I((y1 + y2) / 2.0 + 10.0));
            self.note_pos = (nx as f64, ny as f64);
            let o = Opts {
                fill: Some(t.muted),
                rotate: Some(Num::F(-2.5)),
                opacity: Some(0.9),
                ..self.opts()
            };
            let s = self.txt_o(
                "sitemap says yes; the lead says no",
                Num::I(nx),
                Num::I(ny),
                "note",
                o,
            )?;
            self.push("marks", s);
            self.push(
                "marks",
                format!(
                    "<path d=\"M{} {}Q{} {} {} {}\" fill=\"none\" {}/>",
                    nx + 70,
                    ny - 22,
                    nx + 76,
                    ny - 38,
                    REP.0 as i64 - 8,
                    REP.1 as i64 + 6,
                    st("HAIR", t.muted, Some(0.8), None, "round")
                ),
            );
        }
        Ok(())
    }
}

impl Sh<'_, '_> {
    fn hollow_mark(&self, kind: &str, x: f64, y: f64, scale: f64) -> String {
        let d = if kind == "can" {
            "M-5.5 0v-13h11v13z"
        } else {
            "M-6 0L6 0L0 -14Z"
        };
        let sc = if scale != 1.0 {
            format!(" scale({})", E::fmt(scale))
        } else {
            String::new()
        };
        format!(
            "<g transform=\"translate({} {}){sc}\"><g transform=\"rotate(8)\"><path d=\"{d}\" fill=\"none\" {}/></g><circle r=\"1.2\" fill=\"{}\" {}/></g>",
            E::fmt(x),
            E::fmt(y),
            st("PEN", self.t.ink, Some(0.8), None, "round"),
            self.t.paper,
            c::stroke("PEN", self.t.ink)
        )
    }

    fn draw_channel(&mut self) -> R<()> {
        let t = self.t;
        let g = geo();
        let outer = self.ppts(&[g.w0, g.w1]);
        let cl = cw::course(&outer, t, &mut self.jit, true, Some(PREFIX), false);
        self.push("lines", cl);
        self.symbols_used.insert("waypoint".into());
        let f = self.p(g.ldg_front.0, g.ldg_front.1);
        let w1 = self.p(g.w1.0, g.w1.1);
        let bx = self.delta_lake_box()?;
        let d: String = cut_segment(f, w1, bx)
            .into_iter()
            .map(|(a, b)| self.seg_d(a, b))
            .collect();
        self.push("lines", line(&d, &c::stroke("LINE", t.ink)));
        for wp in [g.w2, g.w3, g.w4, g.anch] {
            let (x, y) = self.p(wp.0, wp.1);
            let s = self.use1("waypoint", x, y);
            self.push("marks", s);
        }
        for (pt, lid) in [(g.ldg_front, "lt-ldg-front"), (g.ldg_rear, "lt-ldg-rear")] {
            let (x, y) = self.p(pt.0, pt.1);
            let s = self.use1("ldg", x, y);
            self.push("marks", s);
            let s = self.use_("flare", x, y - 3.0, 1.0, 180.0);
            self.push("marks", s);
            let s = self.light_group(x, y - 3.0, lid, "F", 0.0, 1.3)?;
            self.push("marks", s);
        }
        let (ax, ay) = self.p(g.anch.0, g.anch.1);
        let s = self.use_("anchorage", ax, ay, 1.3, 0.0);
        self.push("marks", s);
        let last = self.track_segs[self.track_segs.len() - 1];
        let start = last.0;
        self.proposed_start = start;
        let (a, b) = (self.p(start.0, start.1), self.p(g.w0.0, g.w0.1));
        self.push(
            "lines",
            format!(
                "<path d=\"M{} {}L{} {}\" fill=\"none\" {}/>",
                E::fmt(a.0),
                E::fmt(a.1),
                E::fmt(b.0),
                E::fmt(b.1),
                st("PEN", t.ink, Some(0.7), Some("PECK"), "butt")
            ),
        );
        for (side, kind) in [("starboard", "nun"), ("port", "can")] {
            let (hx, hy) = cw::lateral_offset((g.w0, start), 0.5, side, 15.0);
            let (px, py) = self.p(hx, hy);
            let s = self.hollow_mark(kind, px, py, 1.0);
            self.push("marks", s);
            self.extra_excl.push((px - 12.0, py - 18.0, 24.0, 24.0));
        }
        for (&(mx, my), &(kind, num, stage, side, chr, begin)) in
            g.mark_pts.iter().zip(MARKS.iter())
        {
            let (x, y) = self.pn(ni(mx), ni(my));
            let (xf, yf) = (x.f(), y.f());
            let s = self.use1(kind, xf, yf);
            self.push("marks", s);
            let top = if kind == "can" { yf - 15.0 } else { yf - 16.0 };
            let lid = format!("lt-{}{num}", if kind == "can" { "g" } else { "r" });
            let s = self.light_group(xf, top, &lid, chr, begin, 2.0)?;
            self.push("marks", s);
            let letter = if kind == "can" { "G" } else { "R" };
            let ii = |v: i64| Num::I(v);
            let put = |sh: &mut Self, s: &str, xx: Num, yy: Num, anchor: &'static str| -> R<()> {
                let r = sh.txt_a(s, xx, yy, "label-italic", anchor)?;
                sh.push("marks", r);
                Ok(())
            };
            if self.phone {
                let lab = format!("{letter} \"{num}\"");
                if num == 4 {
                    put(self, &lab, x, y.sub(ii(26)), "middle")?;
                } else if side == "starboard" {
                    put(self, &lab, x.sub(ii(18)), y.add(ii(2)), "end")?;
                } else {
                    put(self, &lab, x.add(ii(18)), y.add(ii(2)), "start")?;
                }
            } else {
                let lab = format!("{letter} \"{num}\" {stage}");
                if num == 2 {
                    put(self, &lab, x.add(ii(12)), y.sub(ii(6)), "start")?;
                    put(self, chr, x.add(ii(12)), y.add(ii(12)), "start")?;
                } else if side == "starboard" {
                    put(self, &lab, x.add(ii(10)), y.sub(ii(20)), "start")?;
                    put(self, chr, x.add(ii(10)), y.sub(ii(2)), "start")?;
                } else if num == 1 {
                    put(self, &lab, x, y.add(ii(22)), "middle")?;
                    put(self, chr, x, y.add(ii(40)), "middle")?;
                } else {
                    put(self, &lab, x.add(ii(10)), y.add(ii(18)), "start")?;
                    put(self, chr, x.add(ii(10)), y.add(ii(36)), "start")?;
                }
            }
        }
        if !self.phone {
            let b0 = cw::compass_bearing(g.w0, g.w1);
            let brg = format!("{:03}°", crate::pyfmt::round_i(b0).rem_euclid(360));
            let s = self.txt(
                &brg,
                nf((g.w0.0 + g.w1.0) / 2.0 + 10.0),
                nf((g.w0.1 + g.w1.1) / 2.0 - 10.0),
                "label-italic",
            )?;
            self.push("marks", s);
            let (lx, ly) = (
                (g.w1.0 + g.w2.0) / 2.0 - 38.0,
                (g.w1.1 + g.w2.1) / 2.0 - 51.0,
            );
            let ldg = format!("Health Ldg Lts {}°", crate::pyfmt::fixed(LDG_BRG, 0));
            let s = self.txt_a(&ldg, nf(lx), nf(ly), "label", "middle")?;
            self.push("marks", s);
            let wl = self.width(&ldg, "label")?;
            let s = self.character("F", nf(lx + wl / 2.0 + 6.0), nf(ly), false, None)?;
            self.push("marks", s);
            let lab = self.lbl(
                "PA",
                ni(g.shoal.0 + 14.0),
                ni(g.shoal.1 - 28.0 + 4.0),
                "label-italic",
            )?;
            self.push("marks", lab);
        } else {
            let (lx, ly) = self.p((g.w3.0 + g.w4.0) / 2.0, (g.w3.1 + g.w4.1) / 2.0);
            let s = self.txt(
                &format!("Ldg {}°", crate::pyfmt::fixed(LDG_BRG, 0)),
                nf(lx + 24.0),
                nf(ly + 9.0),
                "label",
            )?;
            self.push("marks", s);
        }
        let (gx, gy) = self.pn(ni(g.grafana.0), ni(g.grafana.1));
        let (gxf, gyf) = (gx.f(), gy.f());
        let s = self.use1("light", gxf, gyf);
        self.push("marks", s);
        let s = self.use1("horn", gxf, gyf);
        self.push("marks", s);
        let chr = match self.scrape {
            Some(v) => format!("Fl {v}s"),
            None => "F".to_string(),
        };
        let s = self.light_group(gxf, gyf, "lt-grafana", &chr, 0.0, 1.6)?;
        self.push("marks", s);
        if self.night {
            for ang in [96.0f64, 108.0] {
                let a = ang.to_radians();
                self.push(
                    "marks",
                    format!(
                        "<path d=\"M{} {}L{} {}\" fill=\"none\" {}/>",
                        E::fmt(gxf + 18.0 * a.cos()),
                        E::fmt(gyf + 18.0 * a.sin()),
                        E::fmt(gxf + 150.0 * a.cos()),
                        E::fmt(gyf + 150.0 * a.sin()),
                        st("HAIR", t.flare, Some(0.12), None, "round")
                    ),
                );
            }
        }
        if self.phone {
            let s = self.txt("Grafana Lt", gx.add(Num::I(20)), gy.sub(Num::I(6)), "label")?;
            self.push("marks", s);
        } else {
            let head = "Grafana Lt · ";
            let s = self.txt(head, gx.add(Num::I(18)), gy.sub(Num::I(2)), "label")?;
            self.push("marks", s);
            let wh = self.width(head, "label")?;
            let measured = self.scrape_measured;
            let s = self.character(
                &chr,
                nf(gxf + 18.0 + wh),
                gy.sub(Num::I(2)),
                measured,
                Some("scrape_interval"),
            )?;
            self.push("marks", s);
            let s = self.txt("Horn", gx.add(Num::I(18)), gy.add(Num::I(16)), "label")?;
            self.push("marks", s);
        }
        let (dl_x, dl_y) = self.delta_lake_pos();
        if self.phone {
            let (hx, hy) = self.p(110.0, y_(206.0));
            let o = Opts {
                anchor: Some("middle"),
                fill: Some(t.ink),
                ..self.opts()
            };
            let s = self.txt_o("SCRAPY HARBOR", nf(hx), nf(hy), "title", o)?;
            self.push("marks", s);
            let s = self.txt_a("Delta Lake", dl_x, dl_y, "place-water", "middle")?;
            self.push("marks", s);
            let (sx, sy) = self.p(g.shoal.0, g.shoal.1);
            let s = self.txt_a(
                "429 Shoal",
                nf(sx + SHOAL_R * ph_s()),
                nf(sy + 60.0),
                "place-water",
                "end",
            )?;
            self.push("marks", s);
        } else {
            let o = Opts {
                anchor: Some("middle"),
                fill: Some(t.ink),
                ..self.opts()
            };
            let s = self.txt_o("SCRAPY", Num::I(96), ni(y_(244.0)), "title", o.clone())?;
            self.push("marks", s);
            let s = self.txt_o("HARBOR", Num::I(96), ni(y_(244.0) + 44.0), "title", o)?;
            self.push("marks", s);
            let s = self.txt_a("Delta Lake", dl_x, dl_y, "place-water", "middle")?;
            self.push("marks", s);
            let s = self.txt_a(
                "429 Shoal",
                ni(g.shoal.0 - 30.0),
                ni(g.shoal.1 - 6.0),
                "place-water",
                "end",
            )?;
            self.push("marks", s);
            let s = self.txt(
                "proposed · unlit",
                ni(g.w0.0 + 50.0),
                ni(MAP_BOTTOM - 6.0),
                "label-italic",
            )?;
            self.push("marks", s);
        }
        let branches: Vec<Value> = get(&self.scrapy, "stale_branches")
            .as_array()
            .map(|a| a.iter().filter(|b| b.is_object()).cloned().collect())
            .unwrap_or_default();
        for (br, (wx0, wy0)) in branches.iter().take(2).zip([g.wreck, g.wreck2]) {
            let (wx, wy) = self.pn(ni(wx0), ni(wy0));
            let s = self.use1("wreck", wx.f(), wy.f());
            self.push("marks", s);
            let nm = br.get("name").map(to_str).unwrap_or_default();
            let chars: Vec<char> = nm.chars().collect();
            let name = if chars.len() > 26 {
                chars[..24].iter().collect::<String>() + "…"
            } else {
                nm
            };
            let last = br.get("last").map(to_str).unwrap_or_default();
            let yr: String = last.chars().take(4).collect();
            let yr2: String = yr.chars().skip(2).collect();
            let wk = format!("Wk ’{yr2}");
            if self.phone {
                let s = self.txt(&wk, wx.add(Num::I(16)), wy.add(Num::I(9)), "label-italic")?;
                self.push("marks", s);
            } else {
                let s = self.txt(&wk, wx.add(Num::I(14)), wy.sub(Num::I(2)), "label-italic")?;
                self.push("marks", s);
                let s = self.txt(&name, wx.add(Num::I(14)), wy.add(Num::I(16)), "label")?;
                self.push("marks", s);
            }
        }
        Ok(())
    }

    /// `mole_cells()`: [(quad, k)] with k the fix index for the last eight.
    fn mole_cells(&self) -> Vec<(Vec<Pt>, Option<i64>)> {
        let n_cells = (self.shards - 1) * 6 + 8;
        let per_row = (n_cells as f64 / 2.0).ceil();
        let (ax, ay) = self.g.mole_a;
        let (bx, by) = self.g.mole_b;
        let l = hypot(bx - ax, by - ay);
        let (ux, uy) = ((bx - ax) / l, (by - ay) / l);
        let (nx, ny) = (-uy, ux);
        let step = l / per_row;
        let across = 5.2;
        let mut out = Vec::new();
        for i in 0..n_cells {
            let (col, row) = ((i / 2) as f64, (i % 2) as f64);
            let s0 = col * step + 0.4;
            let s1 = (col + 1.0) * step - 0.4;
            let o = (row - 0.5) * across;
            let lo = o - across / 2.0 + 0.3;
            let hi = o + across / 2.0 - 0.3;
            let quad = vec![
                (ax + ux * s0 + nx * lo, ay + uy * s0 + ny * lo),
                (ax + ux * s1 + nx * lo, ay + uy * s1 + ny * lo),
                (ax + ux * s1 + nx * hi, ay + uy * s1 + ny * hi),
                (ax + ux * s0 + nx * hi, ay + uy * s0 + ny * hi),
            ];
            let k = if i >= n_cells - 8 {
                Some(i - (n_cells - 8))
            } else {
                None
            };
            out.push((quad, k));
        }
        out
    }

    fn poly_d(pts: &[Pt]) -> String {
        format!(
            "M{}Z",
            pts.iter()
                .map(|(x, y)| format!("{} {}", E::fmt(*x), E::fmt(*y)))
                .collect::<Vec<_>>()
                .join("L")
        )
    }

    fn draw_harbour(&mut self) -> R<()> {
        let t = self.t;
        self.push(
            "marks",
            format!(
                "<g fill=\"{}\" fill-opacity=\".82\" {}>",
                t.ink,
                st("HAIR", t.ink, Some(0.7), None, "butt")
            ),
        );
        let cells = self.mole_cells();
        if self.phone {
            let n = cells.len();
            let quad = [
                cells[0].0[0],
                cells[n - 2].0[1],
                cells[n - 1].0[2],
                cells[1].0[3],
            ];
            let pts = self.ppts(&quad);
            self.push(
                "marks",
                format!("<path class=\"wal\" d=\"{}\"/>", Self::poly_d(&pts)),
            );
        } else {
            for (quad, kidx) in cells {
                let pts = self.ppts(&quad);
                let cell = format!("<path class=\"wal\" d=\"{}\"/>", Self::poly_d(&pts));
                let s = match kidx {
                    None => cell,
                    Some(k) => self.tl().reveal(&cell, 28.0 + 2.0 * k as f64, None)?,
                };
                self.push("marks", s);
            }
        }
        self.push("marks", "</g>".into());
        let (bx, by) = self.g.mole_b;
        let (ax, ay) = self.g.mole_a;
        let l = hypot(bx - ax, by - ay);
        let (hx, hy) = (bx + (bx - ax) / l * 9.0, by + (by - ay) / l * 9.0);
        let (lx, ly) = self.p(hx, hy);
        let s = self.use_("light", lx, ly, 0.8, 0.0);
        self.push("marks", s);
        let s = self.light_group(lx, ly, "lt-mole", "F", 0.0, 1.3)?;
        self.push("marks", s);
        self.extra_excl.push((
            ax.min(bx) - 8.0,
            ay.min(by) - 10.0,
            (bx - ax).abs() + 30.0,
            (by - ay).abs() + 22.0,
        ));
        if self.phone {
            return Ok(());
        }
        let s = self.character("F", nf(lx + 10.0), nf(ly - 8.0), false, None)?;
        self.push("marks", s);
        let paper = t.paper;
        let pen = c::stroke("PEN", t.ink);
        let q = |x: i64, y: i64, w: i64, h: i64| {
            format!(
                "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{paper}\" {pen}/>"
            )
        };
        let cy = self.g.anch.1 as i64;
        let s = q(146, cy - 46, 18, 5)
            + &self.txt("stage4_summaries", Num::I(42), Num::I(cy - 68), "label")?;
        self.push("marks", s);
        let s = q(196, cy - 42, 5, 18)
            + &self.txt("stage1_discovery", Num::I(42), Num::I(cy - 44), "label")?;
        self.push("marks", s);
        let s = q(146, cy + 46, 18, 5)
            + &self.txt("stage2_page_analysis", Num::I(36), Num::I(cy + 70), "label")?;
        self.push("marks", s);
        let cyf = cy as f64;
        let cands = [
            (196.0, cyf - 18.0),
            (150.0, cyf - 16.0),
            (204.0, cyf),
            (150.0, cyf + 20.0),
        ];
        let spot = cands
            .iter()
            .copied()
            .find(|&(x, y)| self.field().value(x, y) > 2.0)
            .unwrap_or((196.0, cyf - 18.0));
        let tables = if self.trial.is_object() {
            get(&self.trial, "tables").clone()
        } else {
            Value::Null
        };
        if let Some(tb) = tables.as_object()
            && tb.contains_key("stage1_discovery")
        {
            let rows_v = get(&tb["stage1_discovery"], "rows");
            let rows = rows_v.as_f64().unwrap_or(0.0).trunc() as i64;
            let sub = (rows.rem_euclid(1000) / 100).to_string();
            let s = self.snd(
                &rows.div_euclid(1000).to_string(),
                ni(spot.0),
                ni(spot.1),
                Some(&sub),
                "measured",
                Some("label"),
                Some("rows_stage1_discovery"),
            )?;
            self.push("marks", s);
        } else {
            let v = E::I(1.0f64.max(self.field().value(spot.0, spot.1))).to_string();
            let s = self.snd(&v, ni(spot.0), ni(spot.1), None, "illustrative", None, None)?;
            self.push("marks", s);
        }
        self.extra_excl
            .push((spot.0 - 12.0, spot.1 - 12.0, 24.0, 16.0));
        self.push(
            "marks",
            format!(
                "<path d=\"M58 {}V{}M54 {}h8M55 {}h6\" fill=\"none\" {}/>",
                cy - 80,
                cy - 106,
                cy - 100,
                cy - 93,
                c::stroke("PEN", t.ink)
            ),
        );
        let s = self.txt("Prometheus", Num::I(66), Num::I(cy - 92), "label")?;
        self.push("marks", s);
        let [y_r, y_t, y_p, y_s] = WORKS_DY.map(|d| cy + d as i64);
        let s = q(40, y_r - 10, 10, 10)
            + &q(52, y_r - 10, 10, 10)
            + &self.txt("Redis · queues", Num::I(70), Num::I(y_r), "label")?;
        self.push("marks", s);
        let s = self.use1("traffic", 46.0, (y_t + 2) as f64)
            + &self.txt("Traffic Sig", Num::I(70), Num::I(y_t), "label")?;
        self.push("marks", s);
        let s = q(40, y_p - 12, 14, 9)
            + &q(40, y_p - 1, 14, 9)
            + &self.txt("PostgreSQL · metrics", Num::I(70), Num::I(y_p), "label")?;
        self.push("marks", s);
        let s = q(40, y_s - 10, 26, 12)
            + &self.txt("Summarization Wks", Num::I(70), Num::I(y_s), "label")?;
        self.push("marks", s);
        Ok(())
    }

    fn draw_vessels(&mut self) -> R<()> {
        let course = self.ppts(&self.g.course);
        let pts = cw::course_samples(&course, 7);
        let mut fixes: Vec<Pt> = pts.iter().map(|&(x, y, _)| (x, y)).collect();
        let n = fixes.len();
        let (ax, ay) = fixes[n - 1];
        let (px, py) = fixes[n - 2];
        let mut l = hypot(ax - px, ay - py);
        if l == 0.0 {
            l = 1.0;
        }
        fixes[n - 1] = (ax - (ax - px) / l * 14.0, ay - (ay - py) / l * 14.0);
        let glyph = format!(
            "<g transform=\"scale(-0.8 0.8)\">{}</g>",
            self.use1("sloop-glyph", 0.0, 0.0)
        );
        let mark = self.use1("fix", 0.0, 0.0);
        let s = self.tl().fixes(
            &fixes,
            0.0,
            4.0,
            Some(72.0),
            Some(&glyph),
            &mark,
            Some("packet"),
        )?;
        self.push("marks", s);
        for &(x, y) in &fixes {
            self.extra_excl.push((x - 8.0, y - 8.0, 16.0, 16.0));
        }
        let ((ax, ay), (bx, _by)) = self.track_segs[self.track_segs.len() - 1];
        let survey_fixes: Vec<Pt> = (0..8)
            .map(|i| {
                let x = bx - 20.0 - (i as f64) * (bx - ax - 40.0) / 7.0;
                (round_i(x) as f64, ay)
            })
            .collect();
        let vessel = format!(
            "<g transform=\"scale(-1 1)\">{}</g>",
            self.use1("sloop-glyph", 0.0, 0.0)
        );
        let sp = self.ppts(&survey_fixes);
        let s = self
            .tl()
            .fixes(&sp, 28.0, 2.0, None, Some(&vessel), &mark, Some("survey"))?;
        self.push("marks", s);
        if !self.phone {
            for (i, &(x, y)) in survey_fixes.iter().enumerate() {
                let v = E::I(self.field().value(x, y)).to_string();
                let snd = self.snd(&v, ni(x), nf(y - 12.0), None, "illustrative", None, None)?;
                let s = self.tl().reveal(&snd, 28.0 + 2.0 * i as f64, None)?;
                self.push("marks", s);
                self.extra_excl.push((x - 12.0, y - 24.0, 24.0, 18.0));
            }
        }
        Ok(())
    }

    fn draw_soundings(&mut self) -> R<()> {
        let mut excl = self.ctx.k.exclusions();
        excl.extend(self.extra_excl.iter().copied());
        let mut pts: Vec<(f64, f64, bool)> = Vec::new();
        let g = geo();
        if !self.phone {
            let mut gl = self.jit.sub("lead");
            let (nx0, nx1) = (self.note_pos.0 - 12.0, self.note_pos.0 + 306.0);
            let segs = self.track_segs.clone();
            for (li, seg) in segs[..segs.len() - 1].iter().enumerate() {
                let y = seg.0.1;
                for j in 0..5 {
                    let x = 728.0 + (j * 76) as f64 + gl.uniform(-9.0, 9.0);
                    if (li == 0 || li == 1) && nx0 < x && x < nx1 {
                        continue;
                    }
                    if hypot(x - g.sd.0, (y - 7.0) - g.sd.1) < 30.0 {
                        continue;
                    }
                    let xr = round_n(x + gl.uniform(-3.0, 3.0), 1);
                    let yr = y - 7.0 + gl.uniform(-1.0, 1.0);
                    pts.push((xr, yr, false));
                }
            }
            let mut gs = self.jit.sub("snd");
            for i in 1..200 {
                let x = 230.0 + halton(i, 2) * (LIMIT_X - 24.0 - 230.0);
                let y = 36.0 + halton(i, 3) * (MAP_BOTTOM - 12.0 - 36.0);
                let ox = gs.offset(4.0);
                let oy = gs.offset(4.0);
                pts.push((x + ox, y + oy, true));
            }
        } else {
            let mut gs = self.jit.sub("snd-phone");
            for i in 1..160 {
                let x = 232.0 + halton(i, 2) * (LIMIT_X - 30.0 - 232.0);
                let y = 40.0 + halton(i, 3) * (MAP_BOTTOM - 20.0 - 40.0);
                let ox = gs.offset(6.0);
                let oy = gs.offset(6.0);
                pts.push((x + ox, y + oy, true));
            }
        }
        let mut placed: Vec<Pt> = Vec::new();
        let min_gap = if self.phone { 90.0 } else { 48.0 };
        let budget = if self.phone { 7 } else { 40 };
        let mut n = 0;
        let (rx0, ry0) = g.restricted[0];
        let (rx1, ry1) = g.restricted[2];
        let proposed = [self.proposed_start, g.w0];
        let mole = [g.mole_a, g.mole_b];
        for (x, y, water) in pts {
            if water {
                if n >= budget {
                    break;
                }
                if SURVEY.0 - 10.0 <= x
                    && x <= SURVEY.0 + SURVEY.2 + 10.0
                    && SURVEY.1 - 10.0 <= y
                    && y <= SURVEY.1 + SURVEY.3 + 10.0
                {
                    continue;
                }
                if dist_to_polyline(x, y, &g.course) < 40.0
                    || dist_to_polyline(x, y, &proposed) < 30.0
                {
                    continue;
                }
                if hypot(x - g.shoal.0, y - g.shoal.1) < 46.0
                    || hypot(x - g.anch.0, y - g.anch.1) < 60.0
                {
                    continue;
                }
                if g.mark_pts
                    .iter()
                    .any(|&(mx, my)| hypot(x - mx, y - my) < 36.0)
                {
                    continue;
                }
                if hypot(x - g.wreck.0, y - g.wreck.1) < 28.0
                    || hypot(x - g.grafana.0, y - g.grafana.1) < 40.0
                {
                    continue;
                }
                if dist_to_polyline(x, y, &mole) < 22.0 {
                    continue;
                }
            }
            if rx0 - 8.0 <= x && x <= rx1 + 8.0 && ry0 - 8.0 <= y && y <= ry1 + 8.0 {
                continue;
            }
            let (px, py) = self.p(x, y);
            if placed
                .iter()
                .any(|&(qx, qy)| hypot(px - qx, py - qy) < min_gap)
            {
                continue;
            }
            let (bw, bh) = if self.phone {
                (36.0, 20.0)
            } else {
                (24.0, 16.0)
            };
            let bx = (px - bw / 2.0 - 2.0, py - bh + 2.0, bw + 4.0, bh + 6.0);
            if excl.iter().any(|ex| {
                ex.0 < bx.0 + bx.2 && ex.0 + ex.2 > bx.0 && ex.1 < bx.1 + bx.3 && ex.1 + ex.3 > bx.1
            }) {
                continue;
            }
            let v = self.field().value(px, py);
            if v < 1.0 {
                continue;
            }
            placed.push((px, py));
            if water {
                n += 1;
            }
            let dy = if self.phone { 7.0 } else { 4.0 };
            let s = self.snd(
                &E::I(v).to_string(),
                nf(px),
                nf(py + dy),
                None,
                "illustrative",
                None,
                None,
            )?;
            self.push("soundings", s);
        }
        self.soundings = placed.len();
        Ok(())
    }
}

impl Sh<'_, '_> {
    fn header(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        within: Option<Rect>,
        anchor: &'static str,
        size: Option<i64>,
    ) -> R<String> {
        let o = Opts {
            tracking: Some(0.6),
            within: within.map(|(a, b, c2, d)| vec![ni(a), ni(b), ni(c2), ni(d)]),
            anchor: Some(anchor),
            size: size.map(Num::I),
            ..self.opts()
        };
        self.txt_o(s, x, y, "label", o)
    }

    fn draw_title_block(&mut self) -> R<()> {
        if self.phone {
            let x = Num::I(360);
            for (s, y, role) in [
                ("Approaches to Scrapy Harbor", 100, "title"),
                ("Surveyed by rustmapper · Datum: main", 134, "label"),
                ("IALA Region B · marks numbered from seaward", 166, "label"),
            ] {
                let r = self.txt_a(s, x, Num::I(y), role, "middle")?;
                self.push("marks", r);
            }
            self.exclude("title", Num::I(60), Num::I(70), Num::I(600), Num::I(104));
            return Ok(());
        }
        let (cx, cy) = (TITLE_C.0 as i64, TITLE_C.1 as i64);
        let s = self.header("SHEET 3", Num::I(cx), Num::I(cy + 4), None, "middle", None)?;
        self.push("panels", s);
        let s = self.txt_a(
            "Approaches to Scrapy Harbor",
            Num::I(cx),
            Num::I(cy + 40),
            "title",
            "middle",
        )?;
        self.push("panels", s);
        let line_s = "Surveyed by rustmapper 2026 · Datum: main";
        let s = if self.trial.is_object() {
            self.txt_a(line_s, Num::I(cx), Num::I(cy + 68), "label", "middle")?
        } else {
            let o = Opts {
                anchor: Some("middle"),
                truth: Some("illustrative"),
                ..self.opts()
            };
            self.txt_o(line_s, Num::I(cx), Num::I(cy + 68), "label-italic", o)?
        };
        self.push("panels", s);
        let s = self.txt_a(
            "IALA Region B · marks numbered from seaward",
            Num::I(cx),
            Num::I(cy + 90),
            "label",
            "middle",
        )?;
        self.push("panels", s);
        let p = format!(
            "<path d=\"M{} {}h120\" fill=\"none\" {}/>",
            cx - 60,
            cy + 100,
            st("HAIR", self.t.ink, Some(0.6), None, "butt")
        );
        self.push("panels", p);
        self.exclude(
            "title-block",
            Num::I(cx - 195),
            Num::I(cy - 10),
            Num::I(390),
            Num::I(112),
        );
        Ok(())
    }

    /// `zone_names()`: letter → the seed source's name as the ZOC table letters it.
    fn zone_names(&self) -> Vec<(String, String)> {
        let ds = get(self.ctx.data, "sources");
        let sources = if truthy(ds) {
            ds
        } else {
            get(self.ctx.cfg, "sources")
        };
        let mut out: Vec<(String, String)> = Vec::new();
        for s in sources.as_array().cloned().unwrap_or_default() {
            let letter = to_str(get(&s, "letter"));
            let nm = s.get("name").map(to_str).unwrap_or_default();
            let v = match nm.to_uppercase().as_str() {
                "CT LOGS" => "CT logs".to_string(),
                "SITEMAPS" => "sitemaps".to_string(),
                "COMMON CRAWL" => "Common Crawl".to_string(),
                _ => nm.to_lowercase(),
            };
            if let Some(e) = out.iter_mut().find(|e| e.0 == letter) {
                e.1 = v;
            } else {
                out.push((letter, v));
            }
        }
        out
    }

    fn zone_name(names: &[(String, String)], letter: &str) -> String {
        names
            .iter()
            .find(|e| e.0 == letter)
            .map(|e| e.1.clone())
            .unwrap_or_default()
    }

    fn draw_zoc(&mut self) -> R<()> {
        let (x, y, w, _h) = ZOC;
        let t = self.t;
        let s = self.cartouche(ZOC, "zoc");
        self.push("panels", s);
        let s = self.header(
            "ZONES OF CONFIDENCE",
            ni(x + 12.0),
            ni(y + 16.0),
            Some(ZOC),
            "start",
            None,
        )?;
        self.push("panels", s);
        let names = self.zone_names();
        let rule = |yy: f64| {
            format!(
                "<path d=\"M{} {}h{}\" fill=\"none\" {}/>",
                (x + 12.0) as i64,
                yy as i64,
                (w - 24.0) as i64,
                st("HAIR", t.ink, Some(0.6), None, "butt")
            )
        };
        self.push("panels", rule(y + 22.0));
        let within = Some(vec![ni(ZOC.0), ni(ZOC.1), ni(ZOC.2), ni(ZOC.3)]);
        for (i, (letter, text)) in ZONE_TEXT.iter().enumerate() {
            let yy = y + 42.0 + i as f64 * ZOC_PITCH;
            let o = Opts {
                anchor: Some("middle"),
                within: within.clone(),
                ..self.opts()
            };
            let s = self.txt_o(letter, ni(x + 20.0), ni(yy), "label", o)?;
            self.push("panels", s);
            let o = Opts {
                within: within.clone(),
                ..self.opts()
            };
            let nm = Self::zone_name(&names, letter);
            let s = self.txt_o(&nm, ni(x + 36.0), ni(yy), "label", o.clone())?;
            self.push("panels", s);
            let s = self.txt_o(text, ni(x + 176.0), ni(yy), "label", o)?;
            self.push("panels", s);
            self.push("panels", rule(yy + 6.0));
        }
        Ok(())
    }

    fn commits_months(&self) -> (Value, Value) {
        (
            get(&self.scrapy, "commits").clone(),
            get(&self.scrapy, "months_active").clone(),
        )
    }

    fn hw(&self) -> Option<Value> {
        let weeks: Vec<&Value> = get(self.ctx.data, "weeks")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|w| w.is_object() && truthy(get(w, "n")))
                    .collect()
            })
            .unwrap_or_default();
        let mut best: Option<&Value> = None;
        for w in weeks {
            let n = get(w, "n").as_f64().unwrap_or(0.0);
            if best.is_none_or(|b| n > get(b, "n").as_f64().unwrap_or(0.0)) {
                best = Some(w);
            }
        }
        best.cloned()
    }

    /// `legend_rows()`: (draw, text), four columns of nine.
    fn legend_rows(&self) -> Vec<(Draw, String)> {
        let (commits, months) = self.commits_months();
        let cm = truthy(&commits) && truthy(&months);
        let rows: Vec<(Draw, &str)> = vec![
            (Draw::Sym("can", 0.0, 6.0, 1.0), "G can · port, returning"),
            (Draw::Sym("nun", 0.0, 6.0, 1.0), "R nun · starboard"),
            (Draw::Sym("light", 0.0, 0.0, 1.0), "Light · its character"),
            (Draw::Ldg, "Ldg line · health check"),
            (Draw::Sym("traffic", 0.0, 9.0, 1.0), "Traffic Sig · breaker"),
            (Draw::Lamps, "go · stop · one at a time"),
            (Draw::Sym("horn", -6.0, 0.0, 1.0), "Horn · Alertmanager"),
            (
                Draw::Sym("anchorage", 0.0, 0.0, 1.0),
                "Anchorage · Delta Lake",
            ),
            (Draw::Sym("wreck", 0.0, 0.0, 0.8), "Wk · dead branch, year"),
            (Draw::Sym("waypoint", 0.0, 0.0, 1.0), "Waypoint · stage"),
            (Draw::Sym("fix", 0.0, 0.0, 1.0), "Fix · position"),
            (
                Draw::Sym("station", 0.0, 0.0, 1.0),
                "Station · profile repo",
            ),
            (
                Draw::Text("Obstn", "label-italic", -2.0),
                "Obstn · reported obstruction",
            ),
            (Draw::Sym("rep", 0.0, 0.0, 1.0), "Rep · reported, not found"),
            (Draw::Sym("ed", 0.0, 0.0, 1.0), "ED · existence doubtful"),
            (
                Draw::Text("SD", "label-italic", 0.0),
                "SD · sounding doubtful",
            ),
            (
                Draw::Text("PA", "label-italic", 0.0),
                "PA · position approximate",
            ),
            (Draw::LetterBox("A".into()), "Zone · seed source"),
            (Draw::Text("290°", "label", 0.0), "Bearing · true"),
            (Draw::Course, "Course · lit channel"),
            (Draw::Proposed, "Proposed channel · unlit"),
            (Draw::Danger, "Danger line · shoal"),
            (Draw::Inset, "Inset · larger scale, Sheet 3"),
            (Draw::Tints, "Tints · under 5, 10"),
            (Draw::Contours, "Contours · 5 10 20 50"),
            (Draw::Approx, "Approximate contour"),
            (Draw::Restricted, "Restricted · robots.txt"),
            (Draw::Track, "Track line · one shard"),
            (Draw::Check, "Check line · dedup"),
            (Draw::Hatch, "Hatch · unsurveyed"),
            (Draw::Limit, "Limit of survey"),
            (
                Draw::Height,
                if cm {
                    "Height · commits, months"
                } else {
                    "Sounding · 1000s, 100s"
                },
            ),
            (Draw::Sounding, "Sounding · 1000s, 100s"),
            (Draw::Sheet1, "Sheet 1 · week's commits, days"),
            (
                Draw::Upright,
                if truthy(&commits) {
                    "Upright · measured"
                } else {
                    "Sloping · not measured"
                },
            ),
            (Draw::Sloping, "Sloping · not measured"),
        ];
        rows.into_iter().map(|(d, s)| (d, s.to_string())).collect()
    }

    fn panel_size(&self, kk: f64) -> Option<Num> {
        if kk > 1.0 && !self.phone {
            Some(Num::I(PANEL_SIZE))
        } else {
            None
        }
    }

    fn letter_box(&mut self, letter: &str, cx: f64, cy: f64, kk: f64) -> R<String> {
        let o = Opts {
            anchor: Some("middle"),
            size: self.panel_size(kk),
            ..self.opts()
        };
        let s = self.txt_o(letter, nf(cx), nf(cy + 4.0 * kk), "label", o)?;
        Ok(s + &format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" {}/>",
            E::fmt(cx - 8.0 * kk),
            E::fmt(cy - 8.0 * kk),
            E::fmt(16.0 * kk),
            E::fmt(16.0 * kk),
            st("PEN", self.t.ink, Some(0.9), None, "butt")
        ))
    }

    fn lit(&self, cx: f64, cy: f64, kk: f64) -> String {
        format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" {}/>",
            E::fmt(cx),
            E::fmt(cy),
            E::fmt(1.3 * kk),
            self.t.light_core,
            if self.night {
                String::new()
            } else {
                c::stroke("PEN", self.t.ink)
            }
        )
    }

    fn draw_row(&mut self, d: &Draw, cx: f64, cy: f64, kk: f64) -> R<String> {
        let t = self.t;
        let ink = t.ink;
        let f = E::fmt;
        Ok(match d {
            Draw::Sym(name, dx, dy, sc) => {
                self.use_legend(name, cx + dx * kk, cy + dy * kk, sc * kk)
            }
            Draw::Ldg => {
                let mut s = line(
                    &format!(
                        "M{} {}L{} {}",
                        f(cx - 12.0 * kk),
                        f(cy + 8.0 * kk),
                        f(cx + 12.0 * kk),
                        f(cy - 4.0 * kk)
                    ),
                    &st("HAIR", ink, Some(0.8), None, "round"),
                );
                s += &self.use_legend("ldg", cx - 6.0 * kk, cy + 4.0 * kk, kk);
                s += &self.use_legend("ldg", cx + 6.0 * kk, cy, kk);
                if !self.phone {
                    s += &self.use_("flare", cx - 6.0 * kk, cy + kk, kk, 0.0);
                    s += &self.use_("flare", cx + 6.0 * kk, cy - 3.0 * kk, kk, 0.0);
                }
                s += &self.lit(cx - 6.0 * kk, cy + kk, kk);
                s += &self.lit(cx + 6.0 * kk, cy - 3.0 * kk, kk);
                s
            }
            Draw::Lamps => self.lamps(cx, cy, kk),
            Draw::Text(s, role, dx) => {
                let o = Opts {
                    anchor: Some("middle"),
                    size: self.panel_size(kk),
                    ..self.opts()
                };
                let x = if *dx == 0.0 { cx } else { cx + dx * kk };
                self.txt_o(s, nf(x), nf(cy + 4.0 * kk), role, o)?
            }
            Draw::LetterBox(l) => self.letter_box(&l.clone(), cx, cy, kk)?,
            Draw::Course => line(
                &format!("M{} {}h{}", f(cx - 12.0 * kk), f(cy), f(24.0 * kk)),
                &st("PEN", ink, Some(0.85), Some("COURSE"), "round"),
            ),
            Draw::Proposed => {
                line(
                    &format!(
                        "M{} {}h{}",
                        f(cx - 12.0 * kk),
                        f(cy + 4.0 * kk),
                        f(24.0 * kk)
                    ),
                    &st("PEN", ink, Some(0.7), Some("PECK"), "butt"),
                ) + &self.hollow_mark("can", cx + 6.0 * kk, cy - 2.0 * kk, kk)
            }
            Draw::Danger => format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" {}/>",
                f(cx),
                f(cy),
                f(6.0 * kk),
                c::stroke_full(
                    "LINE",
                    ink,
                    Some(0.9),
                    Some("DANGER"),
                    None,
                    "round",
                    Some(4.3)
                )
            ),
            Draw::Inset => format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" {}/>",
                f(cx - 10.0 * kk),
                f(cy - 6.0 * kk),
                f(20.0 * kk),
                f(12.0 * kk),
                st("HAIR", ink, Some(0.7), Some("RESTRICT"), "butt")
            ),
            Draw::Tints => format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                f(cx - 12.0 * kk),
                f(cy - 5.0 * kk),
                f(12.0 * kk),
                f(10.0 * kk),
                t.shallow_b,
                f(cx),
                f(cy - 5.0 * kk),
                f(12.0 * kk),
                f(10.0 * kk),
                t.shallow_a
            ),
            Draw::Contours => {
                let l = line(
                    &format!(
                        "M{} {}h{}M{} {}h{}",
                        f(cx - 12.0 * kk),
                        f(cy),
                        f(8.0 * kk),
                        f(cx + 4.0 * kk),
                        f(cy),
                        f(8.0 * kk)
                    ),
                    &st("LINE", t.ink2, Some(0.7), None, "round"),
                );
                let o = Opts {
                    anchor: Some("middle"),
                    fill: Some(t.ink2),
                    semantic: Some(false),
                    ..self.opts()
                };
                l + &self.txt_o("10", nf(cx), nf(cy + 3.5), "contour-figure", o)?
            }
            Draw::Approx => line(
                &format!("M{} {}h{}", f(cx - 12.0 * kk), f(cy), f(24.0 * kk)),
                &st("PEN", t.ink2, Some(0.7), Some("APPROX"), "round"),
            ),
            Draw::Restricted => {
                line(
                    &format!("M{} {}h{}", f(cx - 12.0 * kk), f(cy), f(24.0 * kk)),
                    &st("PEN", ink, Some(0.9), Some("RESTRICT"), "butt"),
                ) + &line(
                    &format!(
                        "M{} {}v{}M{} {}v{}M{} {}v{}",
                        f(cx - 8.0 * kk),
                        f(cy),
                        f(3.0 * kk),
                        f(cx),
                        f(cy),
                        f(3.0 * kk),
                        f(cx + 8.0 * kk),
                        f(cy),
                        f(3.0 * kk)
                    ),
                    &st("PEN", ink, Some(0.9), None, "butt"),
                )
            }
            Draw::Track => line(
                &format!("M{} {}h{}", f(cx - 12.0 * kk), f(cy), f(24.0 * kk)),
                &st("HAIR", ink, Some(0.55), Some("TRACK"), "butt"),
            ),
            Draw::Check => line(
                &format!("M{} {}v{}", f(cx), f(cy - 7.0 * kk), f(14.0 * kk)),
                &st("HAIR", ink, Some(0.35), Some("TRACK"), "butt"),
            ),
            Draw::Hatch => self.hatch_swatch(cx, cy, kk),
            Draw::Limit => line(
                &format!(
                    "M{} {}L{} {}L{} {}L{} {}",
                    f(cx - 12.0 * kk),
                    f(cy + 2.0 * kk),
                    f(cx - 4.0 * kk),
                    f(cy - 2.0 * kk),
                    f(cx + 4.0 * kk),
                    f(cy + 2.0 * kk),
                    f(cx + 12.0 * kk),
                    f(cy - 2.0 * kk)
                ),
                &st("PEN", ink, Some(0.85), Some("LIMIT"), "butt"),
            ),
            Draw::Height => {
                let (commits, months) = self.commits_months();
                let y = nf(cy + 4.0 * kk);
                if truthy(&commits) && truthy(&months) {
                    let sub = py_str(&months);
                    self.snd(
                        &py_str(&commits),
                        nf(cx),
                        y,
                        Some(&sub),
                        "measured",
                        Some("label"),
                        None,
                    )?
                } else {
                    self.snd(
                        "4",
                        nf(cx),
                        y,
                        Some("2"),
                        "illustrative",
                        Some("label"),
                        None,
                    )?
                }
            }
            Draw::Sounding => self.snd(
                "4",
                nf(cx),
                nf(cy + 4.0 * kk),
                Some("2"),
                "illustrative",
                Some("label"),
                None,
            )?,
            Draw::Sheet1 => {
                let y = nf(cy + 4.0 * kk);
                match self.hw() {
                    Some(hw) => {
                        let days = hw.get("days").cloned().unwrap_or(Value::from(0));
                        let sub = py_str(&days);
                        self.snd(
                            &py_str(get(&hw, "n")),
                            nf(cx),
                            y,
                            Some(&sub),
                            "measured",
                            Some("label"),
                            None,
                        )?
                    }
                    None => self.snd(
                        "108",
                        nf(cx),
                        y,
                        Some("4"),
                        "illustrative",
                        Some("label"),
                        None,
                    )?,
                }
            }
            Draw::Upright => {
                let (commits, _) = self.commits_months();
                let y = nf(cy + 4.0 * kk);
                if truthy(&commits) {
                    self.snd(
                        &py_str(&commits),
                        nf(cx),
                        y,
                        None,
                        "measured",
                        Some("label"),
                        None,
                    )?
                } else {
                    self.snd("12", nf(cx), y, None, "illustrative", Some("label"), None)?
                }
            }
            Draw::Sloping => self.snd(
                "12",
                nf(cx),
                nf(cy + 4.0 * kk),
                None,
                "illustrative",
                Some("label"),
                None,
            )?,
        })
    }

    fn draw_legend(&mut self) -> R<()> {
        let (x, y, w, _h) = LEGEND;
        let s = self.cartouche(LEGEND, "legend");
        self.push("panels", s);
        let head = self.fit(
            &format!("SYMBOLS · CHART NO. {} · EVERY SHEET", self.repo_count),
            "label",
            600.0,
            Some(PANEL_SIZE),
        )?;
        let s = self.header(
            &head,
            ni(x + 12.0),
            ni(y + 24.0),
            Some(LEGEND),
            "start",
            Some(PANEL_SIZE),
        )?;
        self.push("panels", s);
        let rows = self.legend_rows();
        let ncol = 4;
        let per = rows.len().div_ceil(ncol);
        let col_w = (w - 24.0) / ncol as f64;
        let avail = col_w - 48.0;
        let (y0, pitch) = (y + 50.0, LEGEND_PITCH);
        let kk = 1.3;
        let within = Some(vec![ni(LEGEND.0), ni(LEGEND.1), ni(LEGEND.2), ni(LEGEND.3)]);
        for (i, (draw, text)) in rows.iter().enumerate() {
            let (ci, ri) = (i / per, i % per);
            let cx0 = x + 12.0 + ci as f64 * col_w;
            let cy = y0 + ri as f64 * pitch;
            let s = self.draw_row(draw, cx0 + 18.0, cy - 6.0, kk)?;
            self.push("panels", s);
            let body = self.fit(text, "label", avail, Some(PANEL_SIZE))?;
            let o = Opts {
                size: Some(Num::I(PANEL_SIZE)),
                within: within.clone(),
                ..self.opts()
            };
            let s = self.txt_o(&body, nf(cx0 + 44.0), ni(cy), "label", o)?;
            self.push("panels", s);
        }
        Ok(())
    }

    fn draw_phone_legend(&mut self) -> R<()> {
        let x = self.rules.1 as f64 + PH_LEGEND_INSET;
        let (y, w) = (PH_LEGEND_Y, self.w as f64 - 2.0 * x);
        let short = |s: &str| -> String {
            match s {
                "Rep · reported, not found" => "Rep · not found".into(),
                "Anchorage · Delta Lake" => "Anchorage · Delta L.".into(),
                "Height · commits, months" => "Height · commits, mos.".into(),
                _ => s.to_string(),
            }
        };
        let o = Opts {
            tracking: Some(1.0),
            ..self.opts()
        };
        let s = self.txt_o("SYMBOLS", ni(x), ni(y + 26.0), "label", o)?;
        self.push("panels", s);
        let key_of = |s: &str| -> String { s.split(" ·").next().unwrap_or("").to_string() };
        let mut by_key: Vec<(String, (Draw, String))> = Vec::new();
        for r in self.legend_rows() {
            let k = key_of(&r.1);
            if let Some(e) = by_key.iter_mut().find(|e| e.0 == k) {
                e.1 = r;
            } else {
                by_key.push((k, r));
            }
        }
        let mut rows: Vec<(Draw, String)> = PHONE_ROWS
            .iter()
            .filter_map(|k| by_key.iter().find(|e| e.0 == *k).map(|e| e.1.clone()))
            .collect();
        let names = self.zone_names();
        let zi = rows
            .iter()
            .position(|r| r.1.starts_with("Zone"))
            .ok_or("approaches: no Zone row")?
            + 1;
        let ins: Vec<(Draw, String)> = ["A", "B", "C"]
            .iter()
            .filter_map(|l| {
                let n = Self::zone_name(&names, l);
                if n.is_empty() {
                    None
                } else {
                    Some((Draw::LetterBox(l.to_string()), n))
                }
            })
            .collect();
        rows.splice(zi..zi, ins);
        let per = rows.len().div_ceil(2);
        let col_w = w / 2.0;
        let (y0, pitch, kk) = (y + 70.0, 34.0, 1.7);
        for (i, (draw, text)) in rows.iter().enumerate() {
            let (ci, ri) = (i / per, i % per);
            let cx0 = x + ci as f64 * col_w;
            let cy = y0 + ri as f64 * pitch;
            let gx = cx0
                + if PHONE_FIGURE_ROWS.contains(&key_of(text).as_str()) {
                    14.0
                } else {
                    21.0
                };
            let s = self.draw_row(draw, gx, cy - 8.0, kk)?;
            self.push("panels", s);
            let body = self.fit(&short(text), "label", col_w - 48.0, None)?;
            let s = self.txt(&body, nf(cx0 + 48.0), ni(cy), "label")?;
            self.push("panels", s);
        }
        self.exclude(
            "phone-legend",
            ni(x - 4.0),
            ni(y),
            ni(w + 8.0),
            ni(70.0 + per as f64 * pitch),
        );
        Ok(())
    }

    fn lamps(&self, cx: f64, cy: f64, kk: f64) -> String {
        let t = self.t;
        let mut out = String::new();
        for (i, stt) in [
            [t.ok, t.ok, t.ok],
            [t.accent, t.accent, t.accent],
            [t.ok, t.paper, t.ok],
        ]
        .iter()
        .enumerate()
        {
            let x = cx - 10.0 * kk + (i as f64 * 10.0) * kk;
            for (j, col) in stt.iter().enumerate() {
                out += &format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{col}\" {}/>",
                    E::fmt(x),
                    E::fmt(cy - 5.0 * kk + (j as f64 * 5.0) * kk),
                    E::fmt(2.0 * kk),
                    st("HAIR", t.ink, Some(0.9), None, "round")
                );
            }
        }
        out
    }

    fn hatch_swatch(&mut self, cx: f64, cy: f64, kk: f64) -> String {
        let (w, h) = (24.0 * kk, 12.0 * kk);
        let (d, b) = cw::hatch(
            (cx - w / 2.0, cy - h / 2.0, w, h),
            self.t,
            &mut self.jit.sub("legend-hatch"),
            "unsurveyed",
            "hatch-legend",
            None,
            Some(5.0 * kk),
        );
        self.defs.push(d);
        let b = if self.night {
            format!("<g opacity=\".35\">{b}</g>")
        } else {
            b
        };
        b + &format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" {}/>",
            E::fmt(cx - w / 2.0),
            E::fmt(cy - h / 2.0),
            E::fmt(w),
            E::fmt(h),
            st("HAIR", self.t.ink, Some(0.6), None, "butt")
        )
    }

    // ---------------------------------------------------------------- frame and margin
    fn draw_frame(&mut self) -> R<()> {
        let t = self.t;
        let unit = to_str(get(get(self.ctx.cfg, "copy"), "unit_approaches"));
        let n = self.repo_count;
        let mo = |sh: &Self,
                  anchor: &'static str,
                  key: Option<&str>,
                  truth: Option<&'static str>,
                  fill: Option<&'static str>| Opts {
            anchor: Some(anchor),
            key: key.map(String::from),
            truth,
            fill,
            ..sh.opts()
        };
        if self.phone {
            let fr = c::frame_kind(self.w, self.h, t, "minute-bars", &[], self.rules, 28);
            self.push("frame", fr);
            let o = mo(self, "middle", None, None, Some(t.ink));
            let s = self.txt_o(&unit, Num::I(340), Num::I(42), "label-caps", o)?;
            self.push("margin", s);
            let o = mo(self, "end", Some("chart-number"), Some("measured"), None);
            let s = self.txt_o(&n.to_string(), Num::I(670), Num::I(42), "label", o)?;
            self.push("margin", s);
            let o = mo(self, "start", Some("folio"), None, None);
            let s = self.txt_o(
                &format!("CHART NO. {n} · SHEET 3"),
                Num::I(50),
                Num::I(self.h - 14),
                "label",
                o,
            )?;
            self.push("margin", s);
            let ax = 70i64;
            let ay = self.p(0.0, 0.0).1 - 30.0;
            self.push(
                "margin",
                format!(
                    "<path d=\"M{} {}H{ax}M{} {}L{ax} {}L{} {}\" fill=\"none\" {}/>",
                    ax + 44,
                    E::fmt(ay),
                    ax + 12,
                    E::fmt(ay - 7.0),
                    E::fmt(ay),
                    ax + 12,
                    E::fmt(ay + 7.0),
                    st("PEN", t.ink, Some(0.9), None, "round")
                ),
            );
            let s = self.txt("N", Num::I(ax + 56), nf(ay + 9.0), "label")?;
            self.push("margin", s);
            self.exclude(
                "north",
                Num::I(ax - 6),
                nf(ay - 14.0),
                Num::I(110),
                Num::I(28),
            );
        } else {
            let gaps = [
                ("right", y_(300.0), y_(300.0) + 24.0),
                ("right", y_(560.0), y_(560.0) + 24.0),
            ];
            let fr = c::frame_kind(self.w, self.h, t, "broken", &gaps, self.rules, 20);
            self.push("frame", fr);
            let o = mo(self, "middle", None, None, Some(t.ink));
            let s = self.txt_o(&unit, Num::I(640), Num::I(19), "label-caps", o)?;
            self.push("margin", s);
            let o = mo(self, "end", Some("chart-number"), Some("measured"), None);
            let s = self.txt_o(&n.to_string(), Num::I(1262), Num::I(19), "label", o)?;
            self.push("margin", s);
            let o = mo(self, "start", Some("folio"), None, None);
            let s = self.txt_o(
                &format!("CHART NO. {n} · SHEET 3"),
                Num::I(24),
                Num::I(self.h - 8),
                "label",
                o,
            )?;
            self.push("margin", s);
        }
        Ok(())
    }

    // ---------------------------------------------------------------- assemble
    fn render(&mut self) -> R<String> {
        self.defs
            .push(c::symbol_defs(self.t, PREFIX, self.ctx.ed.name));
        self.build_field();
        self.draw_paper();
        self.draw_water()?;
        self.draw_limit_and_zones()?;
        self.draw_survey_ground()?;
        self.draw_channel()?;
        self.draw_harbour()?;
        self.draw_title_block()?;
        if !self.phone {
            self.draw_zoc()?;
            self.draw_legend()?;
        } else {
            self.draw_phone_legend()?;
        }
        self.draw_frame()?;
        self.draw_vessels()?;
        self.draw_contour_figures()?;
        self.draw_soundings()?;
        let body: String = LAYERS.iter().map(|n| self.layers[n].concat()).collect();
        let defs = self.defs.concat() + &self.ctx.k.glyph_defs();
        Ok(E::svg(self.ctx.ed, self.w, self.h, &body, &defs, NAME))
    }

    fn report(&self) -> Vec<(&'static str, Value)> {
        let mut ap = Map::new();
        ap.insert("shards".into(), Value::from(self.shards));
        ap.insert("soundings".into(), Value::from(self.soundings));
        ap.insert("field".into(), self.field_report.clone());
        vec![
            (
                "symbols_used",
                json!(self.symbols_used.iter().collect::<Vec<_>>()),
            ),
            ("legend", json!(self.legend_ids.iter().collect::<Vec<_>>())),
            ("lights", Value::Array(self.lights.clone())),
            ("approaches", Value::Object(ap)),
        ]
    }
}

/// `approaches` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Approaches;

impl Sheet for Approaches {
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
        let mut sh = Sh::new(ctx)?;
        let doc = sh.render()?;
        let report = sh.report();
        Ok(SheetOut { doc, report })
    }
    fn alt(&self, _data: &Value, _cfg: &Value) -> String {
        "Sheet 3, Approaches: rustmapper's survey ground and the buoyed channel into Scrapy Harbor. The soundings fill in behind the vessel.".into()
    }
}
