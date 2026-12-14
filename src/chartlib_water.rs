//! Port of the parts of `scripts/chartlib/water.py`, `furniture.py` and `symbols.py` the approaches sheet
//! draws with that src/chartlib.rs does not carry: tint bands, the coastline and danger lines on contours,
//! the hand-ruled hatch, the broken frame, the course and its samples, the restricted line and the doubt
//! marks.

use crate::chartlib::{
    Jitter, Pt, compact_path, fmt, op, point_in_polygon, polygon_area, smooth_path, stroke,
    stroke_c, stroke_full, stroke_o, use_sym,
};
use crate::chartlib_field::Contour;
use crate::pyfmt::{pysum, round_i, round_n};
use crate::tokens::Theme;

fn path(d: &str, attrs: &str) -> String {
    format!("<path d=\"{d}\" fill=\"none\" {attrs}/>")
}

/// Python's `a % b` on floats.
fn pymod(a: f64, b: f64) -> f64 {
    let m = a % b;
    if m != 0.0 && (m < 0.0) != (b < 0.0) {
        m + b
    } else {
        m
    }
}

// ------------------------------------------------------------------ field.py helpers

/// `field.polygon_centroid(pts)`
pub fn polygon_centroid(pts: &[Pt]) -> Pt {
    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
    let n = pts.len();
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        let cr = x0 * y1 - x1 * y0;
        a += cr;
        cx += (x0 + x1) * cr;
        cy += (y0 + y1) * cr;
    }
    if f64::abs(a) < 1e-9 {
        return (
            pysum(pts.iter().map(|p| p.0)) / n as f64,
            pysum(pts.iter().map(|p| p.1)) / n as f64,
        );
    }
    (cx / (3.0 * a), cy / (3.0 * a))
}

fn contains(c: &Contour, x: f64, y: f64) -> bool {
    c.closed && point_in_polygon(x, y, &c.pts)
}

// ------------------------------------------------------------------ water.py

/// `HATCH[kind]["spacing"]` (an unknown kind is "unsurveyed").
pub fn hatch_spacing(kind: &str) -> f64 {
    if kind == "foul" { 6.0 } else { 8.0 }
}

/// `HATCH[kind]["angle"]`
pub fn hatch_angle(_kind: &str) -> f64 {
    -45.0
}

/// `level_polygons(cs, level)`: the shallow-interior closed polygons, then the deep holes nested in them.
pub fn level_polygons(cs: &[Contour], level: f64) -> Vec<Vec<Pt>> {
    let closed: Vec<&Contour> = cs
        .iter()
        .filter(|c| c.level == level && c.closed)
        .collect();
    let shallow: Vec<&Contour> = closed
        .iter()
        .copied()
        .filter(|c| c.shallow_inside == Some(true))
        .collect();
    let mut polys: Vec<Vec<Pt>> = shallow.iter().map(|c| c.pts.clone()).collect();
    for c in &closed {
        if c.shallow_inside == Some(true) {
            continue;
        }
        let (cx, cy) = polygon_centroid(&c.pts);
        if shallow.iter().any(|s| point_in_polygon(cx, cy, &s.pts)) {
            polys.push(c.pts.clone());
        }
    }
    polys
}

fn fill_level(cs: &[Contour], level: f64, color: &str, every: usize) -> String {
    let polys = level_polygons(cs, level);
    if polys.is_empty() {
        return String::new();
    }
    let d: String = polys.iter().map(|p| compact_path(p, true, every)).collect();
    format!("<path d=\"{d}\" fill=\"{color}\" fill-rule=\"evenodd\"/>")
}

/// `tint_bands(cs, theme, levels)` (land_level 0, every 3).
pub fn tint_bands(cs: &[Contour], theme: &Theme, levels: &[f64]) -> String {
    let every = 3;
    [
        fill_level(cs, levels[0], theme.shallow_a, every),
        fill_level(cs, levels[1], theme.shallow_b, every),
        fill_level(cs, 0.0, theme.land, every),
    ]
    .concat()
}

/// `water.coastline(cs, theme, swell)` (level 0, every 2).
pub fn coastline_cs(cs: &[Contour], theme: &Theme, swell: bool) -> String {
    let ds: Vec<String> = cs
        .iter()
        .filter(|c| c.level == 0.0 && c.pts.len() >= 2)
        .map(|c| smooth_path(&c.pts, c.closed, 2))
        .collect();
    if ds.is_empty() {
        return String::new();
    }
    let d = ds.concat();
    let mut out = path(&d, &stroke("LINE", theme.ink2));
    if swell {
        out.push_str(&format!(
            "<path d=\"{d}\" fill=\"none\" transform=\"translate(0.4 0.4)\" {}/>",
            stroke_o("PEN", theme.ink2, 0.35)
        ));
    }
    out
}

/// `danger_lines(cs, level, theme, jit, inside)` (every 3, opacity .9). `inside` None: every shallow polygon.
pub fn danger_lines(
    cs: &[Contour],
    level: f64,
    theme: &Theme,
    jit: &Jitter,
    inside: Option<&[Pt]>,
) -> String {
    let mut out = String::new();
    let mut i = 0;
    for c in cs {
        if c.level != level || !c.closed || c.shallow_inside != Some(true) {
            continue;
        }
        if let Some(pts) = inside
            && !pts.iter().any(|&(x, y)| contains(c, x, y))
        {
            continue;
        }
        i += 1;
        let mut g = jit.sub(&format!("danger{i}"));
        out.push_str(&format!(
            "<path d=\"{}\" fill=\"none\" {}/>",
            compact_path(&c.pts, true, 3),
            stroke_full(
                "LINE",
                theme.ink,
                Some(0.9),
                Some("DANGER"),
                Some(&mut g),
                "round",
                None
            )
        ));
    }
    out
}

fn is_convex(poly: &[Pt]) -> bool {
    let n = poly.len();
    let mut sign = 0;
    for i in 0..n {
        let (a, b, c) = (poly[i], poly[(i + 1) % n], poly[(i + 2) % n]);
        let cr = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if f64::abs(cr) < 1e-9 {
            continue;
        }
        let s = if cr > 0.0 { 1 } else { -1 };
        if sign != 0 && s != sign {
            return false;
        }
        sign = s;
    }
    true
}

/// `hatch(rect, theme, jit, kind, clip_id, ramp, spacing)` → (defs, body), for an (x, y, w, h) rect.
pub fn hatch(
    rect: (f64, f64, f64, f64),
    theme: &Theme,
    jit: &mut Jitter,
    kind: &str,
    clip_id: &str,
    ramp: Option<(f64, f64)>,
    spacing: Option<f64>,
) -> (String, String) {
    let (x, y, w, h) = rect;
    let poly = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    hatch_poly(&poly, theme, jit, kind, clip_id, ramp, spacing)
}

/// `hatch(poly, …)` for a polygon.
pub fn hatch_poly(
    poly: &[Pt],
    theme: &Theme,
    jit: &mut Jitter,
    kind: &str,
    clip_id: &str,
    ramp: Option<(f64, f64)>,
    spacing: Option<f64>,
) -> (String, String) {
    let s = match spacing {
        Some(v) if v != 0.0 => v,
        _ => hatch_spacing(kind),
    };
    let a = hatch_angle(kind);
    let ink = if kind == "unsurveyed" {
        theme.unsurveyed
    } else {
        theme.ink2
    };
    let mut defs = String::new();
    let convex = is_convex(poly);
    let lines = if convex {
        hatch_lines(poly, s, a, Some(jit), 2.0)
    } else {
        let x0 = poly.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let x1 = poly.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let y0 = poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let y1 = poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        let bx = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let lines = hatch_lines(&bx, s, a, Some(jit), 0.0);
        defs.push_str(&format!(
            "<clipPath id=\"{clip_id}\"><path d=\"{}\"/></clipPath>",
            compact_path(poly, true, 1)
        ));
        lines
    };
    let mut paint = ink.to_string();
    if let Some((r0, r1)) = ramp {
        let gid = format!("{clip_id}-ramp");
        defs.push_str(&format!(
            "<linearGradient id=\"{gid}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"0\" x2=\"{}\" y2=\"0\"><stop offset=\"0\" stop-color=\"{ink}\" stop-opacity=\"0\"/><stop offset=\"1\" stop-color=\"{ink}\" stop-opacity=\"1\"/></linearGradient>",
            fmt(r0),
            fmt(r1)
        ));
        paint = format!("url(#{gid})");
    }
    let paths = hatch_paths(&lines, |b| stroke_c("PEN", &paint, b, "butt"));
    let body = if convex {
        paths
    } else {
        format!("<g clip-path=\"url(#{clip_id})\">{paths}</g>")
    };
    (defs, body)
}

/// `coast_vignette(poly, theme, jit, step)` with water.py's default lengths, opacities and gaps.
pub fn coast_vignette_default(poly: &[Pt], theme: &Theme, jit: &Jitter, step: f64) -> String {
    crate::chartlib::coast_vignette(
        poly,
        theme,
        jit,
        step,
        &[5.0, 3.5, 2.0],
        &[0.5, 0.35, 0.25],
        &[1.5, 2.0, 2.0],
    )
}

// ------------------------------------------------------------------ furniture.py

type Gap<'a> = (&'a str, f64, f64);

fn side_runs(side: &str, w: f64, h: f64, inset: f64, gaps: &[Gap]) -> Vec<(Pt, Pt)> {
    let horiz = side == "top" || side == "bottom";
    let fixed = match side {
        "top" | "left" => inset,
        "bottom" => h - inset,
        _ => w - inset,
    };
    let (lo, hi) = if horiz {
        (inset, w - inset)
    } else {
        (inset, h - inset)
    };
    let axis = |t: f64| if horiz { (t, fixed) } else { (fixed, t) };
    let mut cuts: Vec<(f64, f64)> = gaps
        .iter()
        .filter(|g| g.0 == side)
        .map(|&(_, a, b)| (lo.max(a), hi.min(b)))
        .collect();
    cuts.sort_by(|p, q| p.partial_cmp(q).unwrap());
    let mut runs = Vec::new();
    let mut cur = lo;
    for (a, b) in cuts {
        if a > cur {
            runs.push((axis(cur), axis(a)));
        }
        cur = cur.max(b);
    }
    if cur < hi {
        runs.push((axis(cur), axis(hi)));
    }
    runs
}

/// `frame(w, h, theme, kind, gaps, rules, bar)`: kind "minute-bars" | "double" | "none" | "broken"; gaps
/// `[(side, a, b)]` apply to "broken" only.
pub fn frame_full(
    w: i64,
    h: i64,
    theme: &Theme,
    kind: &str,
    gaps: &[Gap],
    rules: (i64, i64),
    bar: i64,
) -> String {
    if kind == "none" {
        return String::new();
    }
    let (r0, r1) = rules;
    let gaps: &[Gap] = if kind == "broken" { gaps } else { &[] };
    let (wf, hf) = (w as f64, h as f64);
    let mut out = String::new();
    for (inset, key, o) in [(r0, "LINE", 0.9), (r1, "HAIR", 0.6)] {
        let mut d = String::new();
        for s in ["top", "right", "bottom", "left"] {
            for ((ax, ay), (bx, by)) in side_runs(s, wf, hf, inset as f64, gaps) {
                d.push_str(&format!(
                    "M{} {}L{} {}",
                    fmt(ax),
                    fmt(ay),
                    fmt(bx),
                    fmt(by)
                ));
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
                let yf = y as f64;
                let (xf, xb) = (x as f64, (x + bar) as f64);
                if i % 2 == 0
                    && !gaps.iter().any(|&(s, a, b)| {
                        (s == "top" || s == "bottom")
                            && ((yf < hf / 2.0) == (s == "top"))
                            && a < xb
                            && b > xf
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
                let xf = x as f64;
                let (yf, yb) = (y as f64, (y + bar) as f64);
                if i % 2 == 0
                    && !gaps.iter().any(|&(s, a, b)| {
                        (s == "left" || s == "right")
                            && ((xf < wf / 2.0) == (s == "left"))
                            && a < yb
                            && b > yf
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
        if f64::abs(den) < 1e-12 {
            if num < 0.0 {
                return None;
            }
            continue;
        }
        let t = -num / den;
        if den > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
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

/// `hatch_lines(poly, spacing, angle, jit, overshoot)` (angle jitter 1.5°, spacing jitter 12 %):
/// [((x0, y0), (x1, y1), opacity)].
pub fn hatch_lines(
    poly: &[Pt],
    spacing: f64,
    angle: f64,
    mut jit: Option<&mut Jitter>,
    overshoot: f64,
) -> Vec<(Pt, Pt, f64)> {
    let (angle_jitter, spacing_jitter) = (1.5, 0.12);
    let minx = poly.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let maxx = poly.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let miny = poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let maxy = poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let (cx, cy) = ((minx + maxx) / 2.0, (miny + maxy) / 2.0);
    let r = crate::chartlib_field::hypot(maxx - minx, maxy - miny) / 2.0 + spacing;
    let mut out = Vec::new();
    let mut t = -r;
    while t <= r {
        let off = match jit.as_deref_mut() {
            Some(j) => j.offset(angle_jitter),
            None => 0.0,
        };
        let a = (angle + off).to_radians();
        let (dxl, dyl) = (a.cos(), a.sin());
        let (nx, ny) = (-dyl, dxl);
        let p = (cx + nx * t, cy + ny * t);
        let aa = (p.0 - dxl * r * 1.5, p.1 - dyl * r * 1.5);
        let bb = (p.0 + dxl * r * 1.5, p.1 + dyl * r * 1.5);
        if let Some(((mut ax, mut ay), (mut bx, mut by))) = clip_seg_convex(aa, bb, poly) {
            if let Some(j) = jit.as_deref_mut() {
                let e0 = j.offset(overshoot);
                let e1 = j.offset(overshoot);
                (ax, ay, bx, by) = (
                    ax - dxl * e0,
                    ay - dyl * e0,
                    bx + dxl * e1,
                    by + dyl * e1,
                );
            }
            let o = match jit.as_deref_mut() {
                Some(j) => j.uniform(0.40, 0.50),
                None => 0.45,
            };
            out.push(((ax, ay), (bx, by), o));
        }
        let sj = match jit.as_deref_mut() {
            Some(j) => j.offset(spacing_jitter),
            None => 0.0,
        };
        t += spacing * (1.0 + sj);
    }
    out
}

/// `hatch_paths(lines, attrs_for)`: one `<path>` per opacity bucket (.40 .43 .47 .50), in bucket order.
pub fn hatch_paths(lines: &[(Pt, Pt, f64)], attrs_for: impl Fn(f64) -> String) -> String {
    let buckets = [0.40, 0.43, 0.47, 0.50];
    let mut groups: Vec<(f64, Vec<String>)> = Vec::new();
    for &((ax, ay), (bx, by), o) in lines {
        let mut best = buckets[0];
        for &q in &buckets[1..] {
            if f64::abs(q - o) < f64::abs(best - o) {
                best = q;
            }
        }
        let seg = format!("M{} {}L{} {}", fmt(ax), fmt(ay), fmt(bx), fmt(by));
        match groups.iter_mut().find(|g| g.0 == best) {
            Some(g) => g.1.push(seg),
            None => groups.push((best, vec![seg])),
        }
    }
    groups.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    groups
        .iter()
        .map(|(b, ds)| path(&ds.concat(), &attrs_for(*b)))
        .collect()
}

/// `compass_bearing(p, q)`: true bearing in screen coordinates, degrees in [0, 360).
pub fn compass_bearing(p: Pt, q: Pt) -> f64 {
    pymod((q.0 - p.0).atan2(-(q.1 - p.1)).to_degrees(), 360.0)
}

/// `catmull_rom(points, per_seg, closed)`
pub fn catmull_rom(points: &[Pt], per_seg: usize, closed: bool) -> Vec<Pt> {
    let p = points;
    let n = p.len();
    if n < 2 {
        return p.to_vec();
    }
    let mut out = Vec::new();
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let (p1, p2) = (p[i], p[(i + 1) % n]);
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
        for k in 0..per_seg {
            let t = k as f64 / per_seg as f64;
            let (t2, t3) = (t * t, t * t * t);
            let x = 0.5
                * ((2.0 * p1.0)
                    + (-p0.0 + p2.0) * t
                    + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                    + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
            let y = 0.5
                * ((2.0 * p1.1)
                    + (-p0.1 + p2.1) * t
                    + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                    + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
            out.push((x, y));
        }
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}

/// `polyline_at(pts, s)` → ((x, y), (tx, ty))
pub fn polyline_at(pts: &[Pt], s: f64) -> (Pt, Pt) {
    let mut acc = 0.0;
    let n = pts.len();
    let last = (pts[n - 2], pts[n - 1]);
    for i in 0..n - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        let l = crate::chartlib_field::hypot(b.0 - a.0, b.1 - a.1);
        if l == 0.0 {
            continue;
        }
        if acc + l >= s || (a, b) == last {
            let t = ((s - acc) / l).clamp(0.0, 1.0);
            return (
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
                ((b.0 - a.0) / l, (b.1 - a.1) / l),
            );
        }
        acc += l;
    }
    let (a, b) = last;
    let mut l = crate::chartlib_field::hypot(b.0 - a.0, b.1 - a.1);
    if l == 0.0 {
        l = 1.0;
    }
    (b, ((b.0 - a.0) / l, (b.1 - a.1) / l))
}

/// `course(points, theme, jit, pecked, prefix=prefix, bearings=…)` with no label_cb (so no bearings are
/// lettered whatever `bearings` says).
pub fn course(
    points: &[Pt],
    theme: &Theme,
    jit: &mut Jitter,
    pecked: bool,
    prefix: Option<&str>,
    _bearings: bool,
) -> String {
    let attrs = if pecked {
        stroke_full(
            "PEN",
            theme.ink,
            Some(0.85),
            Some("COURSE"),
            Some(jit),
            "round",
            None,
        )
    } else {
        stroke_full("PEN", theme.ink, Some(0.85), None, None, "round", None)
    };
    let mut out = path(&compact_path(points, false, 1), &attrs);
    for &(x, y) in points {
        match prefix {
            Some(p) => out.push_str(&format!(
                "<use href=\"#{p}-sym-waypoint\" x=\"{}\" y=\"{}\"/>",
                fmt(x),
                fmt(y)
            )),
            None => out.push_str(&format!(
                "<circle cx=\"{x}\" cy=\"{y}\" r=\"4\" fill=\"none\" {}/><circle cx=\"{x}\" cy=\"{y}\" r=\"1.2\" fill=\"{}\"/>",
                stroke("PEN", theme.ink),
                theme.ink,
                x = fmt(x),
                y = fmt(y)
            )),
        }
    }
    out
}

/// `course_samples(points, n)` (per_seg 24): (x, y, heading°) at equal arc length, one decimal.
pub fn course_samples(points: &[Pt], n: usize) -> Vec<(f64, f64, f64)> {
    let dense = catmull_rom(points, 24, false);
    let total = pysum(
        dense
            .windows(2)
            .map(|w| crate::chartlib_field::hypot(w[1].0 - w[0].0, w[1].1 - w[0].1)),
    );
    let mut out = Vec::new();
    for i in 0..n {
        let s = if n > 1 {
            total * i as f64 / (n - 1) as f64
        } else {
            0.0
        };
        let ((x, y), (tx, ty)) = polyline_at(&dense, s);
        let heading = pymod(tx.atan2(-ty).to_degrees(), 360.0);
        out.push((round_n(x, 1), round_n(y, 1), round_n(heading, 1)));
    }
    out
}

/// `lateral_offset(leg, s, side, d)`: rounded to whole px (returned as floats).
pub fn lateral_offset(leg: (Pt, Pt), s: f64, side: &str, d: f64) -> Pt {
    let ((x1, y1), (x2, y2)) = leg;
    let (mut vx, mut vy) = (x2 - x1, y2 - y1);
    let mut l = crate::chartlib_field::hypot(vx, vy);
    if l == 0.0 {
        l = 1.0;
    }
    vx /= l;
    vy /= l;
    let (mut sx, mut sy) = (-vy, vx);
    if side == "port" || side == "left" {
        sx = -sx;
        sy = -sy;
    }
    (
        round_i(x1 + (x2 - x1) * s + sx * d) as f64,
        round_i(y1 + (y2 - y1) * s + sy * d) as f64,
    )
}

/// `restricted_line(pts, theme)` (closed, inside, tick 3, every 12).
pub fn restricted_line(pts: &[Pt], theme: &Theme) -> String {
    let (tick, every) = (3.0, 12.0);
    let mut seq = pts.to_vec();
    seq.push(pts[0]);
    let sign = if polygon_area(pts) > 0.0 { 1.0 } else { -1.0 };
    let mut teeth = String::new();
    for w in seq.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = crate::chartlib_field::hypot(b.0 - a.0, b.1 - a.1);
        if l == 0.0 {
            continue;
        }
        let (tx, ty) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
        let (nx, ny) = (-ty * sign, tx * sign);
        let mut s = every / 2.0;
        while s < l {
            let (px, py) = (a.0 + tx * s, a.1 + ty * s);
            teeth.push_str(&format!(
                "M{} {}l{} {}",
                fmt(px),
                fmt(py),
                fmt(nx * tick),
                fmt(ny * tick)
            ));
            s += every;
        }
    }
    let pen =
        |dash: Option<&str>| stroke_full("PEN", theme.ink, Some(0.9), dash, None, "butt", None);
    path(&compact_path(pts, true, 1), &pen(Some("RESTRICT"))) + &path(&teeth, &pen(None))
}

// ------------------------------------------------------------------ symbols.py

/// `doubt(kind, x, y, label_cb, prefix)` without the lettering: the `<use>` (empty for SD and PA) and the dx
/// at which the caller letters `kind` (`label_cb(kind, x + dx, y + 4, "label-italic", anchor="start")`).
pub fn doubt_glyph(kind: &str, x: f64, y: f64, prefix: &str) -> (String, f64) {
    match kind {
        "ED" => (use_sym("ed", x, y, prefix, 1.0, 0.0), 12.0),
        "Rep" => (use_sym("rep", x, y, prefix, 1.0, 0.0), 15.0),
        "SD" | "PA" => (String::new(), 0.0),
        _ => panic!("doubt: unknown kind {kind}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearings_and_offsets() {
        assert_eq!(compass_bearing((0.0, 0.0), (0.0, -1.0)), 0.0);
        assert_eq!(compass_bearing((0.0, 0.0), (-1.0, 0.0)), 270.0);
        assert_eq!(
            lateral_offset(((0.0, 0.0), (10.0, 0.0)), 0.5, "starboard", 4.0),
            (5.0, 4.0)
        );
    }
}
