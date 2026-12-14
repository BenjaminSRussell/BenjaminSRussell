//! Port of the parts of `scripts/chartlib/` the hero draws with: number formatting and path compaction
//! (field.py), the seeded Jitter, the one stroke emitter, the frame and paper (furniture.py), the coastline
//! and coast vignette (water.py) and the symbol library (symbols.py).

use crate::pyfmt::{self, fixed, round_i, round_n};
use crate::pyrand::Random;
use crate::tokens::{self, Theme};
use std::cell::Cell;

pub type Pt = (f64, f64);

// ------------------------------------------------------------------ field.py

/// `field.fmt(v)`: integer within 0.05 of one, else one decimal; never "-0".
pub fn fmt(v: f64) -> String {
    let r = round_i(v);
    if (v - r as f64).abs() < 0.05 {
        return if r != 0 { r.to_string() } else { "0".into() };
    }
    let s = fixed(v, 1);
    if s == "-0.0" || s == "0.0" {
        "0".into()
    } else {
        s
    }
}

pub fn polygon_area(pts: &[Pt]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

pub fn point_in_polygon(x: f64, y: f64, pts: &[Pt]) -> bool {
    let mut inside = false;
    let n = pts.len();
    if n == 0 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if (yi > y) != (yj > y) {
            let xx = (xj - xi) * (y - yi) / (yj - yi) + xi;
            if x < xx {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub fn polyline_length(pts: &[Pt], closed: bool) -> f64 {
    let n = pts.len();
    let mut l = 0.0;
    for i in 0..n.saturating_sub(1) {
        l += (pts[i + 1].0 - pts[i].0).hypot(pts[i + 1].1 - pts[i].1);
    }
    if closed && n > 1 {
        l += (pts[0].0 - pts[n - 1].0).hypot(pts[0].1 - pts[n - 1].1);
    }
    l
}

fn subsample(pts: &[Pt], every: usize, closed: bool) -> Vec<Pt> {
    if every <= 1 || pts.len() <= 6 {
        return pts.to_vec();
    }
    let mut core: Vec<Pt> = pts.iter().step_by(every).copied().collect();
    if !closed && !(pts.len() - 1).is_multiple_of(every) {
        core.push(pts[pts.len() - 1]);
    }
    core
}

/// `compact_path(pts, closed, every)`
pub fn compact_path(pts: &[Pt], closed: bool, every: usize) -> String {
    let sub = subsample(pts, every, closed);
    let ints: Vec<(i64, i64)> = sub.iter().map(|&(x, y)| (round_i(x), round_i(y))).collect();
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<(i64, i64)> = None;
    for &(x, y) in &ints {
        match prev {
            None => out.push(format!("M{x} {y}")),
            Some((px, py)) => {
                let (dx, dy) = (x - px, y - py);
                if dx == 0 && dy == 0 {
                    continue;
                }
                out.push(if dx != 0 && dy != 0 {
                    format!("l{dx} {dy}")
                } else if dx != 0 {
                    format!("h{dx}")
                } else {
                    format!("v{dy}")
                });
            }
        }
        prev = Some((x, y));
    }
    if closed {
        if out.len() > 1 && Some(ints[0]) == prev {
            out.pop();
        }
        out.push("Z".into());
    }
    out.concat()
}

/// `smooth_path(pts, closed, every)`: Catmull-Rom as relative integer cubics.
pub fn smooth_path(pts: &[Pt], closed: bool, every: usize) -> String {
    let sub = subsample(pts, every, closed);
    if sub.len() < 3 {
        return compact_path(&sub, closed, 1);
    }
    let n = sub.len();
    let p: Vec<(i64, i64)> = sub.iter().map(|&(x, y)| (round_i(x), round_i(y))).collect();
    let mut out = format!("M{} {}", p[0].0, p[0].1);
    let (mut cx, mut cy) = p[0];
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let p1 = p[i];
        let p2 = p[(i + 1) % n];
        let p0 = if i > 0 || closed {
            p[(i + n - 1) % n]
        } else {
            p1
        };
        let p3 = if closed || i + 2 < n {
            p[(i + 2) % n]
        } else {
            p2
        };
        let c1 = (
            round_i(p1.0 as f64 + (p2.0 - p0.0) as f64 / 6.0),
            round_i(p1.1 as f64 + (p2.1 - p0.1) as f64 / 6.0),
        );
        let c2 = (
            round_i(p2.0 as f64 - (p3.0 - p1.0) as f64 / 6.0),
            round_i(p2.1 as f64 - (p3.1 - p1.1) as f64 / 6.0),
        );
        out.push_str(&format!(
            "c{} {} {} {} {} {}",
            c1.0 - cx,
            c1.1 - cy,
            c2.0 - cx,
            c2.1 - cy,
            p2.0 - cx,
            p2.1 - cy
        ));
        (cx, cy) = p2;
    }
    if closed {
        out.push('Z');
    }
    out
}

// ------------------------------------------------------------------ furniture.py

/// The one randomness source, keyed by sheet and element: `random.Random(f"{seed}:{name}")`.
pub struct Jitter {
    pub seed: String,
    pub name: String,
    rng: Random,
}

impl Jitter {
    pub fn new(seed: &str, name: &str) -> Jitter {
        Jitter {
            seed: seed.to_string(),
            name: name.to_string(),
            rng: Random::seeded(&format!("{seed}:{name}")),
        }
    }
    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        self.rng.uniform(a, b)
    }
    pub fn gauss(&mut self, mu: f64, sigma: f64) -> f64 {
        self.rng.gauss(mu, sigma)
    }
    pub fn offset(&mut self, limit: f64) -> f64 {
        self.rng.uniform(-limit, limit)
    }
    pub fn phase(&mut self, period: f64) -> f64 {
        self.rng.uniform(0.0, period)
    }
    pub fn sub(&self, name: &str) -> Jitter {
        Jitter::new(&self.seed, &format!("{}/{name}", self.name))
    }
}

thread_local! {
    static WEIGHT_FACTOR: Cell<f64> = const { Cell::new(1.0) };
}

pub fn set_night(night: bool) {
    WEIGHT_FACTOR.with(|w| w.set(if night { tokens::NIGHT_WEIGHT } else { 1.0 }));
}

/// The stroke-width `stroke()` prints for `key` under the current factor.
pub fn width(key: &str) -> String {
    let w = tokens::weight(key).expect("stroke width not in tokens.W");
    pyfmt::g(round_n(w * WEIGHT_FACTOR.with(|f| f.get()), 2))
}

/// `op(v)`: two decimals, no leading zero.
pub fn op(v: f64) -> String {
    let s = fixed(v, 2);
    match s.strip_prefix('0') {
        Some(rest) => rest.to_string(),
        None => s,
    }
}

/// `stroke(width_key, color, opacity, dash_key, jit, caps, gap)`
pub fn stroke_full(
    key: &str,
    color: &str,
    opacity: Option<f64>,
    dash_key: Option<&str>,
    jit: Option<&mut Jitter>,
    caps: &str,
    gap: Option<f64>,
) -> String {
    let mut parts = vec![
        format!("stroke=\"{color}\""),
        format!("stroke-width=\"{}\"", width(key)),
    ];
    if !caps.is_empty() {
        parts.push(format!(
            "stroke-linecap=\"{caps}\" stroke-linejoin=\"round\""
        ));
    }
    if let Some(o) = opacity
        && o < 1.0
    {
        parts.push(format!("stroke-opacity=\"{}\"", op(o)));
    }
    if let Some(dk) = dash_key {
        let mut d = tokens::dash(dk)
            .expect("dash not in tokens.DASH")
            .to_string();
        let mut jit = jit;
        if d.contains("{g}") {
            let g = match (gap, jit.as_deref_mut()) {
                (Some(g), _) => g,
                (None, Some(j)) => j.uniform(4.0, 4.6),
                (None, None) => 4.3,
            };
            d = d.replace("{g}", &fixed(g, 1));
        }
        parts.push(format!("stroke-dasharray=\"{d}\""));
        if let Some(j) = jit {
            let period =
                crate::pyfmt::pysum(d.split_whitespace().map(|t| t.parse::<f64>().unwrap()));
            parts.push(format!(
                "stroke-dashoffset=\"{}\"",
                fixed(j.phase(period), 1)
            ));
        }
    }
    parts.join(" ")
}

pub fn stroke(key: &str, color: &str) -> String {
    stroke_full(key, color, None, None, None, "round", None)
}

pub fn stroke_o(key: &str, color: &str, opacity: f64) -> String {
    stroke_full(key, color, Some(opacity), None, None, "round", None)
}

pub fn stroke_c(key: &str, color: &str, opacity: f64, caps: &str) -> String {
    stroke_full(key, color, Some(opacity), None, None, caps, None)
}

fn path(d: &str, attrs: &str) -> String {
    format!("<path d=\"{d}\" fill=\"none\" {attrs}/>")
}

/// `frame(w, h, theme, "minute-bars", rules=rules)` (no gaps).
pub fn frame(w: i64, h: i64, theme: &Theme, rules: (i64, i64)) -> String {
    let bar = 20;
    let (r0, r1) = rules;
    let mut out = String::new();
    for (inset, key, o) in [(r0, "LINE", 0.9), (r1, "HAIR", 0.6)] {
        let mut d = String::new();
        for side in ["top", "right", "bottom", "left"] {
            let ((ax, ay), (bx, by)) = match side {
                "top" => ((inset, inset), (w - inset, inset)),
                "bottom" => ((inset, h - inset), (w - inset, h - inset)),
                "left" => ((inset, inset), (inset, h - inset)),
                _ => ((w - inset, inset), (w - inset, h - inset)),
            };
            let lo_hi = if side == "top" || side == "bottom" {
                (inset, w - inset)
            } else {
                (inset, h - inset)
            };
            if lo_hi.0 < lo_hi.1 {
                d.push_str(&format!(
                    "M{} {}L{} {}",
                    fmt(ax as f64),
                    fmt(ay as f64),
                    fmt(bx as f64),
                    fmt(by as f64)
                ));
            }
        }
        out.push_str(&path(&d, &stroke_c(key, theme.ink, o, "butt")));
    }
    let band = r1 - r0;
    let mut d = String::new();
    for y in [r0, h - r1] {
        let (mut i, mut x) = (0, r1);
        while x + bar <= w - r1 {
            if i % 2 == 0 {
                d.push_str(&format!(
                    "M{} {}h{bar}v{}h-{bar}z",
                    fmt(x as f64),
                    fmt(y as f64),
                    fmt(band as f64)
                ));
            }
            x += bar;
            i += 1;
        }
    }
    for x in [r0, w - r1] {
        let (mut i, mut y) = (0, r1);
        while y + bar <= h - r1 {
            if i % 2 == 0 {
                d.push_str(&format!(
                    "M{} {}h{}v{bar}h-{}z",
                    fmt(x as f64),
                    fmt(y as f64),
                    fmt(band as f64),
                    fmt(band as f64)
                ));
            }
            y += bar;
            i += 1;
        }
    }
    out.push_str(&format!(
        "<path d=\"{d}\" fill=\"{}\" fill-opacity=\"{}\"/>",
        theme.ink,
        op(0.85)
    ));
    out
}

pub fn plate_mark(w: i64, h: i64, theme: &Theme, margin: i64) -> String {
    let mut out = String::new();
    for (i, o) in [0.16, 0.08, 0.04].into_iter().enumerate() {
        let m = margin + i as i64;
        out.push_str(&format!(
            "<rect x=\"{m}\" y=\"{m}\" width=\"{}\" height=\"{}\" fill=\"none\" {}/>",
            w - 2 * m,
            h - 2 * m,
            stroke_c("PEN", theme.ink, o, "butt")
        ));
    }
    out
}

/// `paper(w, h, theme, edition, jit)` → (defs, body).
pub fn paper(w: i64, h: i64, theme: &Theme, edition: &str, jit: &Jitter) -> (String, String) {
    let margin = 14;
    let night = theme.edition == "night";
    let grain = !night && !edition.starts_with("phone");
    let gid = "paper-wipe";
    let defs = if night {
        format!(
            "<radialGradient id=\"{gid}\" cx=\"50%\" cy=\"45%\" r=\"70%\"><stop offset=\"0\" stop-color=\"#2A3B5A\" stop-opacity=\".18\"/><stop offset=\"1\" stop-color=\"#2A3B5A\" stop-opacity=\"0\"/></radialGradient>"
        )
    } else {
        format!(
            "<radialGradient id=\"{gid}\" cx=\"50%\" cy=\"50%\" r=\"72%\"><stop offset=\"0\" stop-color=\"{h}\" stop-opacity=\"0\"/><stop offset=\".7\" stop-color=\"{h}\" stop-opacity=\".08\"/><stop offset=\"1\" stop-color=\"{h}\" stop-opacity=\".35\"/></radialGradient>",
            h = theme.hair
        )
    };
    let mut body = format!(
        "<rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/><rect width=\"{w}\" height=\"{h}\" fill=\"url(#{gid})\"/>",
        theme.paper
    );
    if grain {
        let n = (w * h) as f64 / 4200.0;
        let n = n.trunc() as i64;
        let mut g = jit.sub("grain");
        let mut d = String::new();
        let (m, wf, hf) = (margin as f64, w as f64, h as f64);
        for _ in 0..n {
            let px = g.uniform(m, wf - m);
            let py = g.uniform(m, hf - m);
            let s = g.uniform(0.6, 1.2);
            d.push_str(&format!(
                "M{} {}h{}v{}h-{}z",
                fmt(px),
                fmt(py),
                fmt(s),
                fmt(s),
                fmt(s)
            ));
        }
        body.push_str(&format!(
            "<path d=\"{d}\" fill=\"{}\" fill-opacity=\".06\"/>",
            theme.ink
        ));
    }
    body.push_str(&plate_mark(w, h, theme, margin));
    (defs, body)
}

// ------------------------------------------------------------------ water.py

/// `coastline(cs, theme, every=1)` for closed 0-level contours given as polygons.
pub fn coastline(polys: &[&[Pt]], theme: &Theme, every: usize) -> String {
    let ds: Vec<String> = polys
        .iter()
        .filter(|p| p.len() >= 2)
        .map(|p| smooth_path(p, true, every))
        .collect();
    if ds.is_empty() {
        return String::new();
    }
    let d = ds.concat();
    format!(
        "{}<path d=\"{d}\" fill=\"none\" transform=\"translate(0.4 0.4)\" {}/>",
        path(&d, &stroke("LINE", theme.ink2)),
        stroke_o("PEN", theme.ink2, 0.35)
    )
}

/// `coast_vignette(poly, theme, jit, step, lengths, opacities, gaps)`
pub fn coast_vignette(
    poly: &[Pt],
    theme: &Theme,
    jit: &Jitter,
    step: f64,
    lengths: &[f64],
    opacities: &[f64],
    gaps: &[f64],
) -> String {
    let n = poly.len();
    if n < 3 {
        return String::new();
    }
    let sign = if polygon_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let mut ranks: Vec<Vec<String>> = vec![Vec::new(); lengths.len()];
    let mut acc = 0.0;
    let mut g = jit.sub("vignette");
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let l = (b.0 - a.0).hypot(b.1 - a.1);
        if l == 0.0 {
            continue;
        }
        let (tx, ty) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
        let (nx, ny) = (ty * sign, -tx * sign);
        let mut s = step - acc;
        while s < l {
            let (px, py) = (a.0 + tx * s, a.1 + ty * s);
            let mut d = 0.0;
            for (k, (ln, gp)) in lengths.iter().zip(gaps).enumerate() {
                d += gp + g.offset(0.4);
                let ll = ln * (1.0 + g.offset(0.1));
                ranks[k].push(format!(
                    "M{} {}l{} {}",
                    fmt(px + nx * d),
                    fmt(py + ny * d),
                    fmt(nx * ll),
                    fmt(ny * ll)
                ));
                d += ll;
            }
            s += step;
        }
        acc = (acc + l) % step;
    }
    let mut out = String::new();
    for (k, d) in ranks.iter().enumerate() {
        if !d.is_empty() {
            out.push_str(&path(
                &d.concat(),
                &stroke_c("HAIR", theme.ink2, opacities[k], "butt"),
            ));
        }
    }
    out
}

// ------------------------------------------------------------------ symbols.py

fn g_sym(prefix: &str, name: &str, inner: &str) -> String {
    format!("<g id=\"{prefix}-sym-{name}\">{inner}</g>")
}

/// `use(name, x, y, prefix, scale, rotate)`
pub fn use_sym(name: &str, x: f64, y: f64, prefix: &str, scale: f64, rotate: f64) -> String {
    let href = format!("href=\"#{prefix}-sym-{name}\"");
    if scale == 1.0 && rotate == 0.0 {
        return format!("<use {href} x=\"{}\" y=\"{}\"/>", fmt(x), fmt(y));
    }
    let mut t = format!("translate({} {})", fmt(x), fmt(y));
    if rotate != 0.0 {
        t.push_str(&format!(" rotate({})", fmt(rotate)));
    }
    if scale != 1.0 {
        t.push_str(&format!(" scale({})", fmt(scale)));
    }
    format!("<use {href} transform=\"{t}\"/>")
}

fn sloop(theme: &Theme, detail: bool) -> String {
    if detail {
        format!(
            "<path d=\"M-17 -2L-14 4L10 4L18 -6Q0 -1 -17 -2Z\" fill=\"{}\"/><path d=\"M3 -39Q-9 -24 -15 -7L3.5 -7Z\" fill=\"{}\"/><path d=\"M2.5 -34L17.5 -6L5 -8Z\" fill=\"{}\" {}/><path d=\"M4 -3L2.5 -40M-17 -2L-21 -4\" fill=\"none\" {}/><circle r=\"1.2\" fill=\"{}\"/>",
            theme.ink,
            theme.accent,
            theme.paper,
            stroke("PEN", theme.ink),
            stroke("PEN", theme.ink),
            theme.ink
        )
    } else {
        format!(
            "<path d=\"M-8 -1L-6 3L5 3L9 -3Z\" fill=\"{}\"/><path d=\"M2 -3L1 -20L-7 -4Z\" fill=\"{}\"/><path d=\"M1 -17L8 -4L2 -4Z\" fill=\"none\" {}/>",
            theme.ink,
            theme.accent,
            stroke("PEN", theme.ink)
        )
    }
}

fn lateral(kind: &str, theme: &Theme, misreg: bool) -> String {
    let (d, col) = if kind == "can" {
        ("M-5.5 0v-13h11v13z", theme.ok)
    } else {
        ("M-6 0L6 0L0 -14Z", theme.accent)
    };
    let (mx, my) = if misreg { (0.6, 0.4) } else { (0.0, 0.0) };
    let fill = format!(
        "<path d=\"{d}\" fill=\"{col}\" fill-opacity=\".85\"{}/>",
        if misreg {
            format!(" transform=\"translate({} {})\"", fmt(mx), fmt(my))
        } else {
            String::new()
        }
    );
    format!(
        "<g transform=\"rotate(8)\">{fill}<path d=\"{d}\" fill=\"none\" {}/></g><circle r=\"1.2\" fill=\"{}\" {}/>",
        stroke("PEN", theme.ink),
        theme.paper,
        stroke("PEN", theme.ink)
    )
}

/// `_star(r_out, r_in)` about the origin; `star_at` adds a centre (hero's `_star_d`).
pub fn star_at(cx: f64, cy: f64, r_out: f64, r_in: f64, fmt_fn: fn(f64) -> String) -> String {
    let points = 5;
    let mut d = String::new();
    for i in 0..points * 2 {
        let a = ((i * 180) as f64 / points as f64 - 90.0).to_radians();
        let rr = if i % 2 == 0 { r_out } else { r_in };
        d.push(if i == 0 { 'M' } else { 'L' });
        d.push_str(&format!(
            "{} {}",
            fmt_fn(cx + rr * a.cos()),
            fmt_fn(cy + rr * a.sin())
        ));
    }
    d.push('Z');
    d
}

fn star(r_out: f64, r_in: f64) -> String {
    let points = 5;
    let mut d = String::new();
    for i in 0..points * 2 {
        let a = ((i * 180) as f64 / points as f64 - 90.0).to_radians();
        let rr = if i % 2 == 0 { r_out } else { r_in };
        d.push(if i == 0 { 'M' } else { 'L' });
        d.push_str(&format!("{} {}", fmt(rr * a.cos()), fmt(rr * a.sin())));
    }
    d.push('Z');
    d
}

const FLARE_D: &str = "M0 0q-3 -9 0 -14q3 5 0 14";

fn flare(theme: &Theme) -> String {
    format!(
        "<path d=\"{FLARE_D}\" transform=\"rotate(45)\" fill=\"{}\" fill-opacity=\"{}\"/>",
        theme.flare,
        op(0.8)
    )
}

fn light(theme: &Theme, prefix: &str) -> String {
    let core_stroke = if theme.edition == "day" {
        stroke("PEN", theme.ink)
    } else {
        String::new()
    };
    format!(
        "{}<path d=\"{}\" fill=\"none\" {}/><circle id=\"{prefix}-light-lit\" r=\"{}\" fill=\"{}\" {core_stroke}/>",
        flare(theme),
        star(4.0, 1.7),
        stroke("PEN", theme.ink),
        fmt(1.5),
        theme.light_core
    )
}

fn halo(theme: &Theme, prefix: &str) -> (String, String) {
    let col = theme.flare;
    let gid = format!("{prefix}-halo-g");
    (
        format!(
            "<radialGradient id=\"{gid}\"><stop offset=\"0\" stop-color=\"{col}\" stop-opacity=\".95\"/><stop offset=\".45\" stop-color=\"{col}\" stop-opacity=\".35\"/><stop offset=\"1\" stop-color=\"{col}\" stop-opacity=\"0\"/></radialGradient>"
        ),
        format!(
            "<circle id=\"{prefix}-halo-lit\" r=\"{}\" fill=\"url(#{gid})\"/>",
            fmt(14.0)
        ),
    )
}

/// `lit_core(x, y, theme, lit_id, r, halo_r, prefix)`
pub fn lit_core(
    x: f64,
    y: f64,
    theme: &Theme,
    lit_id: &str,
    r: f64,
    halo_r: f64,
    prefix: &str,
) -> String {
    let mut out = String::new();
    if halo_r != 0.0 {
        out.push_str(&format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"url(#{prefix}-halo-g)\" id=\"{lit_id}-halo\"/>",
            fmt(x),
            fmt(y),
            fmt(halo_r)
        ));
    }
    let ring = if theme.edition == "day" {
        stroke("PEN", theme.ink)
    } else {
        String::new()
    };
    out.push_str(&format!(
        "<circle id=\"{lit_id}\" cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" {ring}/>",
        fmt(x),
        fmt(y),
        fmt(r),
        theme.light_core
    ));
    out
}

fn traffic_signal(theme: &Theme, prefix: &str) -> String {
    let mut lamps = String::new();
    for (i, cy) in [-16.0, -10.5, -5.0].into_iter().enumerate() {
        let lid = if i == 0 {
            format!(" id=\"{prefix}-traffic-lit\"")
        } else {
            String::new()
        };
        lamps.push_str(&format!(
            "<circle cx=\"0\" cy=\"{}\" r=\"2.2\"{lid} fill=\"{}\" {}/>",
            fmt(cy),
            theme.paper,
            stroke("PEN", theme.ink)
        ));
    }
    format!(
        "<path d=\"M0 0V-19M-3 0h6\" fill=\"none\" {}/>{lamps}",
        stroke("PEN", theme.ink)
    )
}

fn horn(theme: &Theme) -> String {
    let mut d = String::new();
    for (r, rs) in [(6.0, "6"), (9.5, "9.5"), (13.0, "13")] {
        let (a0, a1) = ((-35.0f64).to_radians(), 35.0f64.to_radians());
        let r: f64 = r;
        d.push_str(&format!(
            "M{} {}A{rs} {rs} 0 0 1 {} {}",
            fmt(r * a0.cos()),
            fmt(r * a0.sin()),
            fmt(r * a1.cos()),
            fmt(r * a1.sin())
        ));
    }
    path(&d, &stroke_c("HAIR", theme.ink, 0.6, "butt"))
}

fn dotted(color: &str, opacity: f64, gap: f64) -> String {
    stroke_full(
        "PEN",
        color,
        Some(opacity),
        Some("DANGER"),
        None,
        "round",
        Some(gap),
    )
}

/// `symbol_defs(theme, prefix, edition)`
pub fn symbol_defs(theme: &Theme, prefix: &str, edition: &str) -> String {
    let misreg = !edition.contains("night") && theme.edition == "day";
    let (grad, halo_circle) = halo(theme, prefix);
    let pen = stroke("PEN", theme.ink);
    let parts = [
        grad,
        g_sym(prefix, "sloop", &sloop(theme, true)),
        g_sym(prefix, "sloop-glyph", &sloop(theme, false)),
        g_sym(prefix, "can", &lateral("can", theme, misreg)),
        g_sym(prefix, "nun", &lateral("nun", theme, misreg)),
        g_sym(prefix, "light", &light(theme, prefix)),
        g_sym(prefix, "flare", &flare(theme)),
        g_sym(prefix, "traffic", &traffic_signal(theme, prefix)),
        g_sym(prefix, "horn", &horn(theme)),
        g_sym(
            prefix,
            "anchorage",
            &format!(
                "<circle cx=\"0\" cy=\"-9\" r=\"2.4\" fill=\"none\" {pen}/><path d=\"M0 -6.5V9M-6 -1H6M-8 4Q-8 10 0 10Q8 10 8 4\" fill=\"none\" {pen}/>"
            ),
        ),
        g_sym(
            prefix,
            "wreck",
            &format!(
                "<path d=\"M-9 2Q0 7 9 2M-9 2L-6 -3L6 -3L9 2M0 -3V-11M-4 -8H4\" fill=\"none\" {pen}/><circle r=\"11\" fill=\"none\" {}/>",
                dotted(theme.ink, 0.7, 3.4)
            ),
        ),
        g_sym(
            prefix,
            "waypoint",
            &format!(
                "<circle r=\"4\" fill=\"none\" {pen}/><circle r=\"1.2\" fill=\"{}\"/>",
                theme.ink
            ),
        ),
        g_sym(
            prefix,
            "station",
            &format!(
                "<path d=\"M0 -6L5.5 3.5L-5.5 3.5Z\" fill=\"none\" {pen}/><circle cy=\"0.5\" r=\"1\" fill=\"{}\"/>",
                theme.ink
            ),
        ),
        g_sym(
            prefix,
            "fix",
            &format!(
                "<circle r=\"2.5\" fill=\"none\" {pen}/><path d=\"M-5 0h10M0 -5v10\" fill=\"none\" {pen}/>"
            ),
        ),
        g_sym(
            prefix,
            "ldg",
            &format!("<path d=\"M0 -7L4 1L-4 1Z\" fill=\"{}\"/>", theme.ink),
        ),
        g_sym(prefix, "halo", &halo_circle),
        g_sym(
            prefix,
            "correction",
            &path("M-5 5L5 -5", &stroke_o("PEN", theme.flare, 0.85)),
        ),
        g_sym(
            prefix,
            "rep",
            &format!(
                "<circle r=\"7\" fill=\"none\" {}/>",
                dotted(theme.ink, 0.9, 3.2)
            ),
        ),
        g_sym(
            prefix,
            "ed",
            &format!(
                "<circle r=\"4\" fill=\"{}\" {}/>",
                theme.land,
                dotted(theme.ink, 0.9, 2.6)
            ),
        ),
    ];
    parts.concat()
}

// ---- ported for sheet: instruments ----

/// `symbols.tick(theme)`: a gutter tick for a chart's own lists (v9.2, sheet 5), one short PEN dash with no
/// charted meaning, so it is in no legend. A sheet puts it in its own `<defs>` as `<g id="{prefix}-sym-tick">`
/// and places it with [`use_sym`].
pub fn tick(theme: &Theme) -> String {
    format!(
        "<path d=\"M-3.5 0H3.5\" fill=\"none\" {}/>",
        stroke_o("PEN", theme.ink, 0.85)
    )
}

// ---- ported for sheet: footer ----

/// `SLOOP_DETAIL[key]`: 31's sloop, part by part (hull, main, jib, mast, tiller).
pub fn sloop_detail(key: &str) -> &'static str {
    match key {
        "hull" => "M-17 -2L-14 4L10 4L18 -6Q0 -1 -17 -2Z",
        "main" => "M3 -39Q-9 -24 -15 -7L3.5 -7Z",
        "jib" => "M2.5 -34L17.5 -6L5 -8Z",
        "mast" => "M4 -3L2.5 -40",
        "tiller" => "M-17 -2L-21 -4",
        _ => "",
    }
}

/// `serpent(theme)`: 31's creature, parts classed hump-1 / hump-2 / head / eye.
pub fn serpent(theme: &Theme) -> String {
    let eye = if theme.edition == "night" {
        theme.accent
    } else {
        theme.ink
    };
    format!(
        "<g class=\"serpent\" fill=\"none\"><path class=\"hump-1\" d=\"M-96 0c8 -10 18 -10 26 0\" {}/><path class=\"hump-2\" d=\"M-58 0c10 -20 28 -20 40 0\" {}/><path class=\"head\" d=\"M-6 0c8 -30 22 -40 34 -34q6 3 8 10\" {}/><circle class=\"eye\" cx=\"24\" cy=\"-32\" r=\"1.3\" fill=\"{eye}\"/></g>",
        stroke("PEN", theme.ink),
        stroke("LINE", theme.ink),
        stroke("BRUSH", theme.ink)
    )
}

/// `frame(w, h, theme, kind, gaps, rules, bar)` for every kind ("minute-bars", "double", "none", "broken"),
/// gaps = [(side, a, b)] honoured by "broken" only.
pub fn frame_kind(
    w: i64,
    h: i64,
    theme: &Theme,
    kind: &str,
    gaps: &[(&str, f64, f64)],
    rules: (i64, i64),
    bar: i64,
) -> String {
    if kind == "none" {
        return String::new();
    }
    let (r0, r1) = rules;
    let (wf, hf) = (w as f64, h as f64);
    let gaps: Vec<(&str, f64, f64)> = if kind == "broken" {
        gaps.to_vec()
    } else {
        Vec::new()
    };
    let mut out = String::new();
    for (inset, key, o) in [(r0, "LINE", 0.9), (r1, "HAIR", 0.6)] {
        let ins = inset as f64;
        let mut d = String::new();
        for side in ["top", "right", "bottom", "left"] {
            let horiz = side == "top" || side == "bottom";
            let (lo, hi, fixed_c) = if horiz {
                (ins, wf - ins, if side == "top" { ins } else { hf - ins })
            } else {
                (ins, hf - ins, if side == "left" { ins } else { wf - ins })
            };
            let axis = |t: f64| if horiz { (t, fixed_c) } else { (fixed_c, t) };
            let mut cuts: Vec<(f64, f64)> = gaps
                .iter()
                .filter(|g| g.0 == side)
                .map(|g| (lo.max(g.1), hi.min(g.2)))
                .collect();
            cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut cur = lo;
            let mut runs = Vec::new();
            for (a, b) in cuts {
                if a > cur {
                    runs.push((axis(cur), axis(a)));
                }
                cur = cur.max(b);
            }
            if cur < hi {
                runs.push((axis(cur), axis(hi)));
            }
            for ((ax, ay), (bx, by)) in runs {
                d.push_str(&format!("M{} {}L{} {}", fmt(ax), fmt(ay), fmt(bx), fmt(by)));
            }
        }
        out.push_str(&path(&d, &stroke_c(key, theme.ink, o, "butt")));
    }
    if kind == "minute-bars" || kind == "broken" {
        let band = (r1 - r0) as f64;
        let mut d = String::new();
        for y in [r0, h - r1] {
            let (mut i, mut x) = (0, r1);
            while x + bar <= w - r1 {
                let (xf, yf) = (x as f64, y as f64);
                if i % 2 == 0
                    && !gaps.iter().any(|(s, a, b)| {
                        (*s == "top" || *s == "bottom")
                            && ((yf < hf / 2.0) == (*s == "top"))
                            && *a < (x + bar) as f64
                            && *b > xf
                    })
                {
                    d.push_str(&format!(
                        "M{} {}h{bar}v{}h-{bar}z",
                        fmt(xf),
                        fmt(yf),
                        fmt(band)
                    ));
                }
                x += bar;
                i += 1;
            }
        }
        for x in [r0, w - r1] {
            let (mut i, mut y) = (0, r1);
            while y + bar <= h - r1 {
                let (xf, yf) = (x as f64, y as f64);
                if i % 2 == 0
                    && !gaps.iter().any(|(s, a, b)| {
                        (*s == "left" || *s == "right")
                            && ((xf < wf / 2.0) == (*s == "left"))
                            && *a < (y + bar) as f64
                            && *b > yf
                    })
                {
                    d.push_str(&format!(
                        "M{} {}h{}v{bar}h-{}z",
                        fmt(xf),
                        fmt(yf),
                        fmt(band),
                        fmt(band)
                    ));
                }
                y += bar;
                i += 1;
            }
        }
        out.push_str(&format!(
            "<path d=\"{d}\" fill=\"{}\" fill-opacity=\"{}\"/>",
            theme.ink,
            op(0.85)
        ));
    }
    out
}

/// `_clip_seg_convex(a, b, poly)`: Cyrus–Beck clip of a→b to a convex polygon.
fn clip_seg_convex(a: Pt, b: Pt, poly: &[Pt]) -> Option<(Pt, Pt)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let n = poly.len();
    let sign = if polygon_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let (ex, ey) = (q.0 - p.0, q.1 - p.1);
        let (nx, ny) = (-ey * sign, ex * sign);
        let num = nx * (a.0 - p.0) + ny * (a.1 - p.1);
        let den = nx * dx + ny * dy;
        if den.abs() < 1e-12 {
            if num < 0.0 {
                return None;
            }
            continue;
        }
        let t = -num / den;
        if den > 0.0 {
            t0 = if t > t0 { t } else { t0 };
        } else {
            t1 = if t < t1 { t } else { t1 };
        }
        if t0 > t1 {
            return None;
        }
    }
    Some((
        (a.0 + dx * t0, a.1 + dy * t0),
        (a.0 + dx * t1, a.1 + dy * t1),
    ))
}

/// `hatch_lines(poly, spacing, angle, jit, overshoot)` (angle jitter 1.5°, spacing jitter 12 %).
pub fn hatch_lines(
    poly: &[Pt],
    spacing: f64,
    angle: f64,
    jit: &mut Jitter,
    overshoot: f64,
) -> Vec<(Pt, Pt, f64)> {
    let (angle_jitter, spacing_jitter) = (1.5, 0.12);
    let xmin = poly.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let xmax = poly.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let ymin = poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let ymax = poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let (cx, cy) = ((xmin + xmax) / 2.0, (ymin + ymax) / 2.0);
    let (ex, ey) = (xmax - xmin, ymax - ymin);
    // math.hypot, correctly rounded: sqrt of the exact sum for integral extents
    let r = (ex * ex + ey * ey).sqrt() / 2.0 + spacing;
    let mut out = Vec::new();
    let mut t = -r;
    while t <= r {
        let a = (angle + jit.offset(angle_jitter)).to_radians();
        let (dxl, dyl) = (a.cos(), a.sin());
        let (nx, ny) = (-dyl, dxl);
        let p = (cx + nx * t, cy + ny * t);
        let aa = (p.0 - dxl * r * 1.5, p.1 - dyl * r * 1.5);
        let bb = (p.0 + dxl * r * 1.5, p.1 + dyl * r * 1.5);
        if let Some(((mut ax, mut ay), (mut bx, mut by))) = clip_seg_convex(aa, bb, poly) {
            let (e0, e1) = (jit.offset(overshoot), jit.offset(overshoot));
            ax -= dxl * e0;
            ay -= dyl * e0;
            bx += dxl * e1;
            by += dyl * e1;
            let o = jit.uniform(0.40, 0.50);
            out.push(((ax, ay), (bx, by), o));
        }
        t += spacing * (1.0 + jit.offset(spacing_jitter));
    }
    out
}

/// `hatch_paths(lines, attrs_for)`: one `<path>` per opacity bucket (.40 .43 .47 .50).
pub fn hatch_paths(lines: &[(Pt, Pt, f64)], attrs_for: &dyn Fn(f64) -> String) -> String {
    let buckets = [0.40, 0.43, 0.47, 0.50];
    let mut groups: Vec<(f64, String)> = Vec::new();
    for &((ax, ay), (bx, by), o) in lines {
        let mut b = buckets[0];
        for q in buckets {
            if (q - o).abs() < (b - o).abs() {
                b = q;
            }
        }
        let seg = format!("M{} {}L{} {}", fmt(ax), fmt(ay), fmt(bx), fmt(by));
        match groups.iter_mut().find(|g| g.0 == b) {
            Some(g) => g.1.push_str(&seg),
            None => groups.push((b, seg)),
        }
    }
    groups.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    groups
        .iter()
        .map(|(b, d)| path(d, &attrs_for(*b)))
        .collect()
}

/// `hatch(rect, theme, jit, kind, clip_id)` → (defs, body): hand-ruled hatch over (x, y, w, h).
pub fn hatch_rect(
    rect: (f64, f64, f64, f64),
    theme: &Theme,
    jit: &mut Jitter,
    kind: &str,
    clip_id: &str,
) -> (String, String) {
    let (spacing, angle) = if kind == "foul" {
        (6.0, -45.0)
    } else {
        (8.0, -45.0)
    };
    let ink = if kind == "unsurveyed" {
        theme.unsurveyed
    } else {
        theme.ink2
    };
    let (x, y, w, h) = rect;
    // a rectangle is convex: clipped geometrically, no clipPath (`clip_id` names the concave fallback only)
    let _ = clip_id;
    let poly = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    let lines = hatch_lines(&poly, spacing, angle, jit, 2.0);
    (
        String::new(),
        hatch_paths(&lines, &|b| stroke_c("PEN", ink, b, "butt")),
    )
}

// ---- ported for sheet: soundings ----

/// `field.monotone_path(pts, baseline)`: Fritsch–Carlson monotone cubic through points of increasing x, one-decimal
/// coordinates; with a baseline the path closes down to it (a filled tide curve).
pub fn monotone_path(pts: &[Pt], baseline: Option<f64>) -> String {
    let n = pts.len();
    if n == 0 {
        return String::new();
    }
    if n == 1 {
        return format!("M{} {}", fmt(pts[0].0), fmt(pts[0].1));
    }
    let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    let dx: Vec<f64> = (0..n - 1).map(|i| xs[i + 1] - xs[i]).collect();
    let dy: Vec<f64> = (0..n - 1).map(|i| ys[i + 1] - ys[i]).collect();
    let delta: Vec<f64> = (0..n - 1)
        .map(|i| if dx[i] != 0.0 { dy[i] / dx[i] } else { 0.0 })
        .collect();
    let mut m = vec![0.0f64; n];
    m[0] = delta[0];
    m[n - 1] = delta[n - 2];
    for i in 1..n - 1 {
        if delta[i - 1] * delta[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            let (w1, w2) = (2.0 * dx[i] + dx[i - 1], dx[i] + 2.0 * dx[i - 1]);
            m[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
        }
    }
    for i in 0..n - 1 {
        if delta[i] == 0.0 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let (a, b) = (m[i] / delta[i], m[i + 1] / delta[i]);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * delta[i];
                m[i + 1] = t * b * delta[i];
            }
        }
    }
    let mut out = format!("M{} {}", fmt(xs[0]), fmt(ys[0]));
    for i in 0..n - 1 {
        let h = dx[i];
        let c1 = (xs[i] + h / 3.0, ys[i] + m[i] * h / 3.0);
        let c2 = (xs[i + 1] - h / 3.0, ys[i + 1] - m[i + 1] * h / 3.0);
        out.push_str(&format!(
            "C{} {} {} {} {} {}",
            fmt(c1.0),
            fmt(c1.1),
            fmt(c2.0),
            fmt(c2.1),
            fmt(xs[i + 1]),
            fmt(ys[i + 1])
        ));
    }
    if let Some(b) = baseline {
        out.push_str(&format!("V{}H{}Z", fmt(b), fmt(xs[0])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_fmt() {
        assert_eq!(fmt(2.5), "2.5");
        assert_eq!(fmt(3.04), "3");
        assert_eq!(fmt(-0.04), "0");
        assert_eq!(fmt(-0.06), "-0.1");
        assert_eq!(fmt(12.25), "12.2");
        assert_eq!(op(0.45), ".45");
        assert_eq!(op(1.0), "1.00");
    }
}
