//! Port of `scripts/chartlib/field.py` (the depth field, marching-squares contours, contour figures and
//! their breaks) and the parts of `scripts/chartlib/place.py` the approaches sheet uses (Feature, halton,
//! dist_to_polyline). Only the approaches sheet draws with these.

use crate::chartlib::Pt;

/// `field.Contour`
#[derive(Clone, Debug)]
pub struct Contour {
    pub level: f64,
    /// closed polygons do not repeat point 0
    pub pts: Vec<Pt>,
    pub closed: bool,
    pub length: f64,
    pub shallow_inside: Option<bool>,
}

use crate::chartlib::{compact_path, polygon_area, stroke_full};
use crate::pyfmt::{pysum, round_i, round_n};
use crate::tokens::Theme;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

pub type Rect = (f64, f64, f64, f64);

// ------------------------------------------------------------------ Python numerics

/// Python's float `%`: the result takes the sign of the divisor.
pub fn pymod(a: f64, b: f64) -> f64 {
    let m = a % b;
    if m != 0.0 {
        if (b < 0.0) != (m < 0.0) {
            return m + b;
        }
        m
    } else {
        0.0f64.copysign(b)
    }
}

/// `math.hypot(x, y)` as CPython 3.12 computes it (`vector_norm`: lossless scaling and squaring, one
/// differential correction), so lengths agree with Python's to the last bit.
pub fn hypot(x: f64, y: f64) -> f64 {
    let v = [x.abs(), y.abs()];
    if v[0].is_infinite() || v[1].is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let max = v[0].max(v[1]);
    vector_norm(&v, max)
}

/// frexp's exponent: v = m·2^e with 0.5 <= m < 1 (v finite, > 0).
fn frexp_e(v: f64) -> i32 {
    let bits = v.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        return frexp_e(v * 2f64.powi(54)) - 54;
    }
    exp - 1022
}

fn dl_mul(x: f64, y: f64) -> (f64, f64) {
    let z = x * y;
    (z, x.mul_add(y, -z))
}

fn dl_fast_sum(a: f64, b: f64) -> (f64, f64) {
    let hi = a + b;
    (hi, (a - hi) + b)
}

fn vector_norm(vec: &[f64], max: f64) -> f64 {
    if max == 0.0 || vec.len() <= 1 {
        return max;
    }
    let max_e = frexp_e(max);
    if max_e < -1023 {
        let v: Vec<f64> = vec.iter().map(|x| x / f64::MIN_POSITIVE).collect();
        return f64::MIN_POSITIVE * vector_norm(&v, max / f64::MIN_POSITIVE);
    }
    let scale = 2f64.powi(-max_e);
    let (mut csum, mut frac1, mut frac2) = (1.0f64, 0.0f64, 0.0f64);
    for &x0 in vec {
        let x = x0 * scale;
        let pr = dl_mul(x, x);
        let sm = dl_fast_sum(csum, pr.0);
        csum = sm.0;
        frac1 += pr.1;
        frac2 += sm.1;
    }
    let mut h = (csum - 1.0 + (frac1 + frac2)).sqrt();
    let pr = dl_mul(-h, h);
    let sm = dl_fast_sum(csum, pr.0);
    csum = sm.0;
    frac1 += pr.1;
    frac2 += sm.1;
    let x = csum - 1.0 + (frac1 + frac2);
    h += x / (2.0 * h);
    h / scale
}

/// `x ** 3` (CPython calls the C library's `pow`).
fn cube(x: f64) -> f64 {
    x.powf(3.0)
}

// ------------------------------------------------------------------ numbers

pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The compact bump kernel W(q) = (1 − q²)³, zero at and beyond q = 1.
pub fn bump(q: f64) -> f64 {
    if q < 1.0 { cube(1.0 - q * q) } else { 0.0 }
}

fn kernel_ratio(kind: &str) -> f64 {
    match kind {
        "wreck" => 0.0,
        _ => 1.82,
    }
}

const LAND_KINDS: [&str; 3] = ["island", "harbour", "islet"];

// ------------------------------------------------------------------ coast falloff

/// What a Field asks of its coast: only `factor`.
pub trait CoastFactor {
    fn factor(&self, x: f64, y: f64) -> f64;
}

/// `field.Coast`
#[derive(Clone, Debug)]
pub struct Coast {
    pub rect: Rect,
    pub inset: f64,
    pub unsurveyed_x: Option<(f64, f64)>,
}

impl CoastFactor for Coast {
    fn factor(&self, x: f64, y: f64) -> f64 {
        let (x0, y0, w, h) = self.rect;
        let mut f = 1.0;
        for d in [x - x0, x0 + w - x, y - y0, y0 + h - y] {
            if d <= 0.0 {
                return 0.0;
            }
            if d < self.inset {
                f *= smoothstep(d / self.inset);
            }
        }
        if let Some((a, b)) = self.unsurveyed_x {
            if x >= b {
                return 0.0;
            }
            if x > a {
                f *= 1.0 - smoothstep((x - a) / (b - a));
            }
        }
        f
    }
}

// ------------------------------------------------------------------ kernels, features

#[derive(Clone, Debug)]
pub struct Kernel {
    pub x: f64,
    pub y: f64,
    pub h: f64,
    pub amp: f64,
    /// "water" | "land" | "shoal"
    pub kind: &'static str,
}

/// `place.Feature` (the fields the field uses).
#[derive(Clone, Debug)]
pub struct Feature {
    pub name: String,
    pub value: f64,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub amp: f64,
    pub h: f64,
    pub ratio: Option<f64>,
}

impl Feature {
    pub fn new(name: &str, value: f64, kind: &str, x: f64, y: f64, r: f64) -> Feature {
        Feature {
            name: name.to_string(),
            value,
            kind: kind.to_string(),
            x,
            y,
            r,
            amp: 0.0,
            h: 0.0,
            ratio: None,
        }
    }
}

/// `feature_kernel(ft, base, level)`: sets ft.h and ft.amp; None for a wreck (r == 0).
pub fn feature_kernel(ft: &mut Feature, base: f64, level: f64) -> Option<Kernel> {
    let ratio = match ft.ratio {
        Some(r) if r != 0.0 => r,
        _ => kernel_ratio(&ft.kind),
    };
    if ft.r <= 0.0 || ratio <= 0.0 {
        return None;
    }
    let h = ratio * ft.r;
    let wb = bump(1.0 / ratio);
    let amp = if wb > 0.0 { (base - level) / wb } else { 0.0 };
    ft.h = h;
    ft.amp = amp;
    Some(Kernel {
        x: ft.x,
        y: ft.y,
        h,
        amp,
        kind: if LAND_KINDS.contains(&ft.kind.as_str()) {
            "land"
        } else {
            "shoal"
        },
    })
}

// ------------------------------------------------------------------ the field

#[derive(Clone, Debug, Default)]
pub struct FieldReport {
    pub n_samples: usize,
    /// max |field(p_k) − value_k| over unfaded samples
    pub residual_max: f64,
    pub faded: Vec<usize>,
    pub on_feature: Vec<usize>,
    pub clamped: Vec<usize>,
    pub ridge_used: f64,
    pub refine_steps: usize,
    pub grid: Cell<(usize, usize)>,
}

type Grid = Rc<Vec<Vec<f64>>>;
type Axes = Rc<(Vec<f64>, Vec<f64>)>;

pub struct Field {
    pub w: i64,
    pub h: i64,
    pub base: f64,
    pub cell: f64,
    pub coast: Option<Box<dyn CoastFactor>>,
    pub kernels: Vec<Kernel>,
    pub floor: f64,
    pub shoal_floor: f64,
    pub report: FieldReport,
    grid: RefCell<Option<Grid>>,
    axes: RefCell<Option<Axes>>,
}

fn bisect_left(xs: &[f64], v: f64) -> usize {
    xs.partition_point(|&x| x < v)
}

fn bisect_right(xs: &[f64], v: f64) -> usize {
    xs.partition_point(|&x| x <= v)
}

impl Field {
    /// `Field.from_soundings(w, h, samples, base, features, coast, h_snd=h_snd, extra=extra)` with the
    /// other parameters at Python's defaults (ridge 1e-3, level 5, cell 8, refine 4).
    #[allow(clippy::too_many_arguments)]
    pub fn from_soundings(
        w: f64,
        h: f64,
        samples: &[(f64, f64, f64)],
        base: f64,
        features: &[Feature],
        coast: Option<Box<dyn CoastFactor>>,
        h_snd: f64,
        extra: &[(f64, f64, f64, f64)],
    ) -> Field {
        let (ridge, level, cell, refine) = (1e-3, 5.0, 8.0, 4);
        let mut f = Field {
            w: w.trunc() as i64,
            h: h.trunc() as i64,
            base,
            cell,
            coast,
            kernels: Vec::new(),
            floor: 0.5,
            shoal_floor: 2.0,
            report: FieldReport::default(),
            grid: RefCell::new(None),
            axes: RefCell::new(None),
        };
        f.report.ridge_used = ridge;
        for ft in features {
            let mut ft = ft.clone();
            if let Some(k) = feature_kernel(&mut ft, base, level) {
                f.kernels.push(k);
            }
        }
        for &(x, y, hh, amp) in extra {
            f.kernels.push(Kernel {
                x,
                y,
                h: hh,
                amp,
                kind: "land",
            });
        }
        f.solve_soundings(samples, h_snd, ridge, refine);
        f
    }

    fn coast_factor(&self, x: f64, y: f64) -> f64 {
        match &self.coast {
            Some(c) => c.factor(x, y),
            None => 1.0,
        }
    }

    fn solve_soundings(
        &mut self,
        samples: &[(f64, f64, f64)],
        h_snd: f64,
        ridge: f64,
        refine: usize,
    ) {
        let n = samples.len();
        self.report.n_samples = n;
        if n == 0 {
            return;
        }
        let base = self.base;
        let mut targets = Vec::with_capacity(n);
        for (i, &(x, y, v)) in samples.iter().enumerate() {
            let fct = self.coast_factor(x, y);
            let (land, shoal) = self.lift(x, y);
            if fct < 0.35 {
                self.report.faded.push(i);
            }
            if land + shoal > 0.5 * base {
                self.report.on_feature.push(i);
            }
            let t = v.max(self.floor);
            let fe = fct.max(0.35);
            let water_k = base + (t - base) / fe + land + shoal;
            targets.push(water_k - base);
        }
        let m: Vec<Vec<f64>> = (0..n)
            .map(|k| {
                (0..n)
                    .map(|j| {
                        bump(
                            hypot(samples[k].0 - samples[j].0, samples[k].1 - samples[j].1) / h_snd,
                        )
                    })
                    .collect()
            })
            .collect();
        let (amps, steps) = solve_ridge(&m, &targets, ridge, refine);
        self.report.refine_steps = steps;
        for (&(x, y, _), &a) in samples.iter().zip(&amps) {
            self.kernels.push(Kernel {
                x,
                y,
                h: h_snd,
                amp: a,
                kind: "water",
            });
        }
        self.invalidate();
        let mut worst = 0.0f64;
        for (i, &(x, y, v)) in samples.iter().enumerate() {
            if self.report.faded.contains(&i) {
                continue;
            }
            let res = (self.value(x, y) - v.max(self.floor)).abs();
            if res > 1e-6 && v < self.shoal_floor && self.lift(x, y).1 > 0.0 {
                self.report.clamped.push(i);
                continue;
            }
            worst = worst.max(res);
        }
        self.report.residual_max = worst;
    }

    fn lift(&self, x: f64, y: f64) -> (f64, f64) {
        let (mut land, mut shoal) = (0.0, 0.0);
        for k in &self.kernels {
            if k.kind == "water" {
                continue;
            }
            let (dx, dy) = (x - k.x, y - k.y);
            if dx.abs() >= k.h || dy.abs() >= k.h {
                continue;
            }
            let q = hypot(dx, dy) / k.h;
            if q < 1.0 {
                if k.kind == "land" {
                    land += k.amp * bump(q);
                } else {
                    shoal += k.amp * bump(q);
                }
            }
        }
        (land, shoal)
    }

    fn combine(&self, water: f64, land: f64, shoal: f64, fct: f64) -> f64 {
        let water = water.max(self.floor);
        let mut shoal = shoal;
        if shoal > 0.0 {
            shoal = shoal.min(0.0f64.max(water - self.shoal_floor));
        }
        let d = water - land - shoal;
        self.base + fct * (d - self.base)
    }

    /// Depth in sheet units at (x, y); land < 0.
    pub fn value(&self, x: f64, y: f64) -> f64 {
        let mut water = self.base;
        let (mut land, mut shoal) = (0.0, 0.0);
        for k in &self.kernels {
            let (dx, dy) = (x - k.x, y - k.y);
            if dx.abs() >= k.h || dy.abs() >= k.h {
                continue;
            }
            let q = hypot(dx, dy) / k.h;
            if q >= 1.0 {
                continue;
            }
            let wv = k.amp * bump(q);
            match k.kind {
                "water" => water += wv,
                "land" => land += wv,
                _ => shoal += wv,
            }
        }
        let fct = self.coast_factor(x, y);
        self.combine(water, land, shoal, fct)
    }

    pub fn axes(&self) -> Axes {
        if let Some(a) = self.axes.borrow().as_ref() {
            return a.clone();
        }
        let gx = round_i(self.w as f64 / self.cell) + 1;
        let gy = round_i(self.h as f64 / self.cell) + 1;
        let xs = (0..gx)
            .map(|i| (i * self.w) as f64 / (gx - 1) as f64)
            .collect();
        let ys = (0..gy)
            .map(|j| (j * self.h) as f64 / (gy - 1) as f64)
            .collect();
        let a = Rc::new((xs, ys));
        *self.axes.borrow_mut() = Some(a.clone());
        a
    }

    /// Cached depth grid (rows of gy × gx).
    pub fn grid(&self) -> Grid {
        if let Some(g) = self.grid.borrow().as_ref() {
            return g.clone();
        }
        let a = self.axes();
        let g = Rc::new(self.evaluate(&a.0, &a.1));
        self.report.grid.set((a.0.len(), a.1.len()));
        *self.grid.borrow_mut() = Some(g.clone());
        g
    }

    pub fn invalidate(&self) {
        *self.grid.borrow_mut() = None;
    }

    #[allow(clippy::needless_range_loop)]
    fn evaluate(&self, xs: &[f64], ys: &[f64]) -> Vec<Vec<f64>> {
        let (nx, ny) = (xs.len(), ys.len());
        let mut water = vec![vec![self.base; nx]; ny];
        let mut land = vec![vec![0.0; nx]; ny];
        let mut shoal = vec![vec![0.0; nx]; ny];
        for k in &self.kernels {
            let tgt = match k.kind {
                "water" => &mut water,
                "land" => &mut land,
                _ => &mut shoal,
            };
            let (i0, i1) = (bisect_left(xs, k.x - k.h), bisect_right(xs, k.x + k.h));
            let (j0, j1) = (bisect_left(ys, k.y - k.h), bisect_right(ys, k.y + k.h));
            if i0 >= i1 || j0 >= j1 {
                continue;
            }
            let (h2, amp) = (k.h * k.h, k.amp);
            for j in j0..j1 {
                let dy2 = (ys[j] - k.y).powf(2.0);
                let row = &mut tgt[j];
                for i in i0..i1 {
                    let d2 = (xs[i] - k.x).powf(2.0) + dy2;
                    if d2 < h2 {
                        let q2 = d2 / h2;
                        row[i] += amp * cube(1.0 - q2);
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(ny);
        for j in 0..ny {
            let y = ys[j];
            out.push(
                (0..nx)
                    .map(|i| {
                        self.combine(
                            water[j][i],
                            land[j][i],
                            shoal[j][i],
                            self.coast_factor(xs[i], y),
                        )
                    })
                    .collect(),
            );
        }
        out
    }
}

// ------------------------------------------------------------------ linear algebra

/// Gaussian elimination with partial pivoting on a copy of A (n×n) and b.
#[allow(clippy::needless_range_loop)]
pub fn lu_solve(a: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = a.len();
    let mut m: Vec<Vec<f64>> = a
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut r = row.clone();
            r.push(b[i]);
            r
        })
        .collect();
    for c in 0..n {
        // max(range(c, n), key=abs): the first maximum
        let mut p = c;
        for r in c + 1..n {
            if m[r][c].abs() > m[p][c].abs() {
                p = r;
            }
        }
        if m[p][c].abs() < 1e-14 {
            continue;
        }
        if p != c {
            m.swap(c, p);
        }
        let piv = m[c][c];
        let rowc = m[c].clone();
        for r in c + 1..n {
            let f = m[r][c] / piv;
            if f != 0.0 {
                let rowr = &mut m[r];
                for k in c..=n {
                    rowr[k] -= f * rowc[k];
                }
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s = m[r][n] - pysum((r + 1..n).map(|k| m[r][k] * x[k]));
        x[r] = if m[r][r].abs() > 1e-14 {
            s / m[r][r]
        } else {
            0.0
        };
    }
    x
}

/// Solve M a = d: factor (M + ridge·I), refine against M. Returns (a, refinement steps).
pub fn solve_ridge(m: &[Vec<f64>], d: &[f64], ridge: f64, refine: usize) -> (Vec<f64>, usize) {
    let n = d.len();
    let r: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| m[i][j] + if i == j { ridge } else { 0.0 })
                .collect()
        })
        .collect();
    let mut a = lu_solve(&r, d);
    let mut steps = 0;
    let mut prev = f64::INFINITY;
    for _ in 0..refine {
        let res: Vec<f64> = (0..n)
            .map(|i| d[i] - pysum((0..n).map(|j| m[i][j] * a[j])))
            .collect();
        // max(..., default=0.0): the first maximum
        let mut norm: Option<f64> = None;
        for v in &res {
            let v = v.abs();
            if norm.is_none_or(|b| v > b) {
                norm = Some(v);
            }
        }
        let norm = norm.unwrap_or(0.0);
        if norm < 1e-12 || norm > 0.5 * prev {
            break;
        }
        prev = norm;
        let corr = lu_solve(&r, &res);
        a = a.iter().zip(&corr).map(|(ai, ci)| ai + ci).collect();
        steps += 1;
    }
    (a, steps)
}

// ------------------------------------------------------------------ geometry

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

/// `polyline_length` with Python's `math.hypot`.
pub fn polyline_length(pts: &[Pt], closed: bool) -> f64 {
    let n = pts.len();
    let mut l = 0.0;
    for i in 0..n.saturating_sub(1) {
        l += hypot(pts[i + 1].0 - pts[i].0, pts[i + 1].1 - pts[i].1);
    }
    if closed && n > 1 {
        l += hypot(pts[0].0 - pts[n - 1].0, pts[0].1 - pts[n - 1].1);
    }
    l
}

// ------------------------------------------------------------------ contours

type Seg = (Pt, Pt);

fn cell_segments(xs: &[f64], ys: &[f64], rows: &[Vec<f64>], level: f64) -> Vec<Seg> {
    let mut out = Vec::new();
    let (ny, nx) = (ys.len(), xs.len());
    let lerp = |px: f64, py: f64, qx: f64, qy: f64, va: f64, vb: f64| -> Pt {
        let t = if vb != va {
            (level - va) / (vb - va)
        } else {
            0.5
        };
        (px + (qx - px) * t, py + (qy - py) * t)
    };
    for j in 0..ny.saturating_sub(1) {
        let (r0, r1) = (&rows[j], &rows[j + 1]);
        let (y0, y1) = (ys[j], ys[j + 1]);
        for i in 0..nx.saturating_sub(1) {
            let (a, b, c, d) = (r0[i], r0[i + 1], r1[i + 1], r1[i]);
            let (sa, sb, sc, sd) = (a < level, b < level, c < level, d < level);
            if sa == sb && sb == sc && sc == sd {
                continue;
            }
            let (x0, x1) = (xs[i], xs[i + 1]);
            // the dict's insertion order: t, r, b, l
            let mut keys: Vec<(char, Pt)> = Vec::with_capacity(4);
            if sa != sb {
                keys.push(('t', lerp(x0, y0, x1, y0, a, b)));
            }
            if sb != sc {
                keys.push(('r', lerp(x1, y0, x1, y1, b, c)));
            }
            if sd != sc {
                keys.push(('b', lerp(x0, y1, x1, y1, d, c)));
            }
            if sa != sd {
                keys.push(('l', lerp(x0, y0, x0, y1, a, d)));
            }
            let corners = [(x0, y0, sa), (x1, y0, sb), (x1, y1, sc), (x0, y1, sd)];
            let get = |ch: char| keys.iter().find(|k| k.0 == ch).unwrap().1;
            let pairs: Vec<Seg> = if keys.len() == 2 {
                vec![(keys[0].1, keys[1].1)]
            } else if keys.len() == 4 {
                let centre_shallow = (a + b + c + d) / 4.0 < level;
                if centre_shallow == sa {
                    vec![(get('t'), get('r')), (get('b'), get('l'))]
                } else {
                    vec![(get('t'), get('l')), (get('r'), get('b'))]
                }
            } else {
                continue;
            };
            for (pa, pb) in pairs {
                if (pa.0 - pb.0).abs() < 1e-9 && (pa.1 - pb.1).abs() < 1e-9 {
                    continue;
                }
                let mut side = 0.0;
                for &(cx, cy, sh) in &corners {
                    if sh {
                        side += (pb.0 - pa.0) * (cy - pa.1) - (pb.1 - pa.1) * (cx - pa.0);
                    }
                }
                out.push(if side >= 0.0 { (pa, pb) } else { (pb, pa) });
            }
        }
    }
    out
}

/// `(round(x, 6), round(y, 6))` as a hash key (-0.0 folded into 0.0, as Python's dict does).
fn key6(p: Pt) -> (u64, u64) {
    (
        (round_n(p.0, 6) + 0.0).to_bits(),
        (round_n(p.1, 6) + 0.0).to_bits(),
    )
}

fn chain(segs: &[Seg]) -> Vec<Vec<Pt>> {
    let mut by_start: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    let mut by_end: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    for (idx, &(a, b)) in segs.iter().enumerate() {
        by_start.entry(key6(a)).or_default().push(idx);
        by_end.entry(key6(b)).or_default().push(idx);
    }
    let mut used = vec![false; segs.len()];
    let mut lines = Vec::new();
    for idx in 0..segs.len() {
        if used[idx] {
            continue;
        }
        used[idx] = true;
        let (a, b) = segs[idx];
        let mut line: VecDeque<Pt> = VecDeque::from(vec![a, b]);
        loop {
            let k = key6(*line.back().unwrap());
            let t = by_start
                .get(&k)
                .and_then(|v| v.iter().copied().find(|&t| !used[t]));
            let Some(t) = t else { break };
            used[t] = true;
            line.push_back(segs[t].1);
        }
        loop {
            let k = key6(*line.front().unwrap());
            let t = by_end
                .get(&k)
                .and_then(|v| v.iter().copied().find(|&t| !used[t]));
            let Some(t) = t else { break };
            used[t] = true;
            line.push_front(segs[t].0);
        }
        lines.push(line.into_iter().collect());
    }
    lines
}

/// `contours(field, levels)`: marching squares + chaining on the field grid.
pub fn contours(field: &Field, levels: &[f64]) -> Vec<Contour> {
    let a = field.axes();
    let rows = field.grid();
    let (xs, ys) = (&a.0, &a.1);
    let mut out = Vec::new();
    for &lv in levels {
        for mut line in chain(&cell_segments(xs, ys, &rows, lv)) {
            let (f, l) = (line[0], line[line.len() - 1]);
            let closed = (f.0 - l.0).abs() < 1e-6 && (f.1 - l.1).abs() < 1e-6 && line.len() > 3;
            if closed {
                line.pop();
            }
            if line.len() < 2 {
                continue;
            }
            let length = polyline_length(&line, closed);
            let shallow_inside = if closed {
                Some(polygon_area(&line) > 0.0)
            } else {
                None
            };
            out.push(Contour {
                level: lv,
                pts: line,
                closed,
                length,
                shallow_inside,
            });
        }
    }
    out
}

/// Open contours longer than min_len at the given levels: [(level, round(length))].
pub fn closed_check(cs: &[Contour], levels: Option<&[f64]>, min_len: f64) -> Vec<(f64, i64)> {
    cs.iter()
        .filter(|c| !c.closed && c.length >= min_len && levels.is_none_or(|l| l.contains(&c.level)))
        .map(|c| (c.level, round_i(c.length)))
        .collect()
}

/// Split a polyline at the edges of rect=(x, y, w, h): (inside_parts, outside_parts).
pub fn clip_polyline(pts: &[Pt], rect: Rect, closed: bool) -> (Vec<Vec<Pt>>, Vec<Vec<Pt>>) {
    let (x0, y0, w, h) = rect;
    let (x1, y1) = (x0 + w, y0 + h);
    let inside_fn = |p: Pt| x0 <= p.0 && p.0 <= x1 && y0 <= p.1 && p.1 <= y1;
    let mut seq: Vec<Pt> = pts.to_vec();
    if closed && !pts.is_empty() {
        seq.push(pts[0]);
    }
    let (mut ins, mut outs): (Vec<Vec<Pt>>, Vec<Vec<Pt>>) = (Vec::new(), Vec::new());
    let mut cur: Vec<Pt> = Vec::new();
    let mut cur_in: Option<bool> = None;
    for i in 0..seq.len().saturating_sub(1) {
        let (a, b) = (seq[i], seq[i + 1]);
        let mut ts = vec![0.0, 1.0];
        for (p, q, lo, hi) in [(a.0, b.0, x0, x1), (a.1, b.1, y0, y1)] {
            if q != p {
                for bound in [lo, hi] {
                    let t = (bound - p) / (q - p);
                    if 0.0 < t && t < 1.0 {
                        ts.push(t);
                    }
                }
            }
        }
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for k in 0..ts.len() - 1 {
            let (t0, t1) = (ts[k], ts[k + 1]);
            if t1 - t0 < 1e-9 {
                continue;
            }
            let p0 = (a.0 + (b.0 - a.0) * t0, a.1 + (b.1 - a.1) * t0);
            let p1 = (a.0 + (b.0 - a.0) * t1, a.1 + (b.1 - a.1) * t1);
            let mid = ((p0.0 + p1.0) / 2.0, (p0.1 + p1.1) / 2.0);
            let is_in = inside_fn(mid);
            if cur_in != Some(is_in) {
                if !cur.is_empty() {
                    if cur_in == Some(true) {
                        ins.push(std::mem::take(&mut cur));
                    } else {
                        outs.push(std::mem::take(&mut cur));
                    }
                }
                cur = vec![p0, p1];
                cur_in = Some(is_in);
            } else {
                cur.push(p1);
            }
        }
    }
    if !cur.is_empty() {
        if cur_in == Some(true) {
            ins.push(cur);
        } else {
            outs.push(cur);
        }
    }
    (ins, outs)
}

// ------------------------------------------------------------------ labels in breaks

fn tangent_angle(pts: &[Pt], i: usize, closed: bool) -> f64 {
    let n = pts.len();
    let (p, q) = if closed {
        (pts[(i + n - 1) % n], pts[(i + 1) % n])
    } else {
        (pts[i.saturating_sub(1)], pts[(n - 1).min(i + 1)])
    };
    (q.1 - p.1).atan2(q.0 - p.0).to_degrees()
}

/// `contour_labels(cs, min_len=…, gap=…, exclusions=…, levels=…)` (max_tilt 30, skip_levels (0.0,)):
/// [(index into cs, i0, i1)].
pub fn contour_labels(
    cs: &[Contour],
    min_len: f64,
    gap: f64,
    exclusions: &[Rect],
    levels: Option<&[f64]>,
) -> Vec<(usize, usize, usize)> {
    let max_tilt = 30.0;
    let mut out = Vec::new();
    for (ci, c) in cs.iter().enumerate() {
        if c.length < min_len || c.pts.len() < 8 {
            continue;
        }
        if levels.is_some_and(|l| !l.contains(&c.level)) || c.level == 0.0 {
            continue;
        }
        let n = c.pts.len();
        let ni = n as i64;
        let idx = |m: i64| -> usize {
            if c.closed {
                m.rem_euclid(ni) as usize
            } else {
                m.clamp(0, ni - 1) as usize
            }
        };
        let mut best: Option<f64> = None;
        let mut best_i: Option<usize> = None;
        for i in 0..n {
            if !c.closed && (i < 3 || i + 4 > n) {
                continue;
            }
            let ang = tangent_angle(&c.pts, i, c.closed);
            let tilt = (pymod(ang + 90.0, 180.0) - 90.0).abs();
            if tilt > max_tilt {
                continue;
            }
            let (x, y) = c.pts[i];
            if exclusions
                .iter()
                .any(|ex| ex.0 <= x && x <= ex.0 + ex.2 && ex.1 <= y && y <= ex.1 + ex.3)
            {
                continue;
            }
            let mut turn = 0.0;
            for k in -3i64..3 {
                let a0 = tangent_angle(&c.pts, idx(i as i64 + k), c.closed);
                let a1 = tangent_angle(&c.pts, idx(i as i64 + k + 1), c.closed);
                turn += (pymod(a1 - a0 + 180.0, 360.0) - 180.0).abs();
            }
            let score = turn + tilt * 0.2;
            if best.is_none_or(|b| score < b) {
                best = Some(score);
                best_i = Some(i);
            }
        }
        let Some(bi) = best_i else { continue };
        let walk = |i: usize, step: i64| -> usize {
            let mut acc = 0.0;
            let mut j = i as i64;
            while acc < gap / 2.0 {
                let nj = if c.closed {
                    (j + step).rem_euclid(ni)
                } else {
                    j + step
                };
                if !c.closed && (nj < 0 || nj >= ni) {
                    break;
                }
                let (pn, pj) = (c.pts[nj as usize], c.pts[j as usize]);
                acc += hypot(pn.0 - pj.0, pn.1 - pj.1);
                j = nj;
            }
            j as usize
        };
        let (i0, i1) = (walk(bi, -1), walk(bi, 1));
        if i0 == i1 {
            continue;
        }
        out.push((ci, i0, i1));
    }
    out
}

/// (x, y, angle°) at the middle of the break, angle within ±90.
pub fn break_anchor(c: &Contour, i0: usize, i1: usize) -> (f64, f64, f64) {
    let n = c.pts.len();
    let mid = if c.closed {
        let span = (i1 + n - i0) % n;
        (i0 + span / 2) % n
    } else {
        (i0 + i1) / 2
    };
    let (x, y) = c.pts[mid];
    let mut ang = tangent_angle(&c.pts, mid, c.closed);
    if ang > 90.0 {
        ang -= 180.0;
    } else if ang < -90.0 {
        ang += 180.0;
    }
    (round_n(x, 1), round_n(y, 1), round_n(ang, 1))
}

/// The contour minus several gaps, as open polylines.
pub fn broken_polylines_multi(c: &Contour, gaps: &[(usize, usize)]) -> Vec<Vec<Pt>> {
    let n = c.pts.len();
    let mut cut = vec![false; n];
    for &(i0, i1) in gaps {
        if c.closed {
            let span = (i1 + n - i0) % n;
            for k in 1..span {
                cut[(i0 + k) % n] = true;
            }
        } else {
            for v in cut.iter_mut().take(i1).skip(i0 + 1) {
                *v = true;
            }
        }
    }
    let keep: Vec<bool> = cut.iter().map(|v| !v).collect();
    if keep.iter().all(|&k| k) {
        return vec![c.pts.clone()];
    }
    if !keep.iter().any(|&k| k) {
        return Vec::new();
    }
    let mut start = 0;
    if c.closed && keep[0] && keep[n - 1] {
        start = keep.iter().position(|&k| !k).unwrap();
    }
    let (mut runs, mut cur): (Vec<Vec<Pt>>, Vec<Pt>) = (Vec::new(), Vec::new());
    for i in 0..n {
        let j = (start + i) % n;
        if keep[j] {
            cur.push(c.pts[j]);
        } else if !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    runs.into_iter().filter(|r| r.len() >= 2).collect()
}

/// The contour minus the vertices strictly between i0 and i1.
pub fn broken_polylines(c: &Contour, i0: usize, i1: usize) -> Vec<Vec<Pt>> {
    let n = c.pts.len();
    if c.closed {
        let mut run = Vec::new();
        let mut j = i1;
        loop {
            run.push(c.pts[j]);
            if j == i0 {
                break;
            }
            j = (j + 1) % n;
        }
        return vec![run];
    }
    [c.pts[..i0 + 1].to_vec(), c.pts[i1..].to_vec()]
        .into_iter()
        .filter(|p| p.len() >= 2)
        .collect()
}

/// `draw_contours(cs, index_levels, theme, approx_clip, breaks, opacity, every=3, min_len)` (level 0 skipped).
pub fn draw_contours(
    cs: &[Contour],
    index_levels: &[f64],
    theme: &Theme,
    approx_clip: Option<Rect>,
    breaks: &[(usize, usize, usize)],
    opacity: f64,
    min_len: f64,
) -> String {
    let every = 3;
    let mut bmap: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &(ci, i0, i1) in breaks {
        bmap.entry(ci).or_default().push((i0, i1));
    }
    let mut groups: BTreeMap<(bool, bool), Vec<String>> = BTreeMap::new();
    for (ci, c) in cs.iter().enumerate() {
        if c.level == 0.0 || (c.closed && c.length < min_len) {
            continue;
        }
        let is_index = index_levels.contains(&c.level);
        let runs = match bmap.get(&ci) {
            None => vec![c.pts.clone()],
            Some(g) if g.len() == 1 => broken_polylines(c, g[0].0, g[0].1),
            Some(g) => broken_polylines_multi(c, g),
        };
        let run_closed = c.closed && !bmap.contains_key(&ci);
        for run in runs {
            if let Some(clip) = approx_clip {
                let (ins, outs) = clip_polyline(&run, clip, run_closed);
                for part in outs {
                    groups
                        .entry((is_index, false))
                        .or_default()
                        .push(compact_path(&part, false, every));
                }
                for part in ins {
                    groups
                        .entry((is_index, true))
                        .or_default()
                        .push(compact_path(&part, false, every));
                }
            } else {
                groups
                    .entry((is_index, false))
                    .or_default()
                    .push(compact_path(&run, run_closed, every));
            }
        }
    }
    let mut out = String::new();
    for ((is_index, approx), ds) in groups {
        let attrs = stroke_full(
            if is_index { "LINE" } else { "PEN" },
            theme.ink2,
            Some(opacity),
            if approx { Some("APPROX") } else { None },
            None,
            "round",
            None,
        );
        out.push_str(&format!(
            "<path d=\"{}\" fill=\"none\" {attrs}/>",
            ds.concat()
        ));
    }
    out
}

// ------------------------------------------------------------------ place.py

pub fn halton(i: i64, base: i64) -> f64 {
    let (mut f, mut r) = (1.0f64, 0.0f64);
    let mut i = i;
    while i > 0 {
        f /= base as f64;
        r += f * (i % base) as f64;
        i /= base;
    }
    r
}

pub fn dist_to_polyline(x: f64, y: f64, pts: &[Pt]) -> f64 {
    let mut best = f64::INFINITY;
    for w in pts.windows(2) {
        let ((x1, y1), (x2, y2)) = (w[0], w[1]);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let mut l2 = dx * dx + dy * dy;
        if l2 == 0.0 {
            l2 = 1.0;
        }
        let t = 0.0f64.max(1.0f64.min(((x - x1) * dx + (y - y1) * dy) / l2));
        best = best.min(hypot(x - (x1 + t * dx), y - (y1 + t * dy)));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numerics() {
        assert_eq!(hypot(3.0, 4.0), 5.0);
        assert_eq!(hypot(0.0, -2.5), 2.5);
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        assert_eq!(smoothstep(0.5), 0.5);
        assert_eq!(pymod(-90.0, 180.0), 90.0);
        assert_eq!(pymod(270.0, 180.0), 90.0);
        assert_eq!(bump(1.0), 0.0);
    }

    /// `math.hypot` bits from CPython 3.12 (random.Random(5), uniform(-300, 300) pairs).
    #[test]
    fn hypot_matches_cpython_312() {
        let cases: [(u64, u64, u64); 12] = [
            (0x40526f6cd24a22d0, 0x4062224f68dc7c36, 0x4064579e41b8031b),
            (0x406623b769d9128a, 0x40709785d141d02a, 0x4073f21835bd0a15),
            (0x4061fe0d797ce046, 0x406faca3d2d8187c, 0x407236c593050bed),
            (0xc071a98cc03f9510, 0xc034a05c3bcd9880, 0x4071b593e9b83bb0),
            (0x4070a03977badcf8, 0x4056589f7278e544, 0x40718a13bbad11d7),
            (0x406e114a18d87174, 0xc06d02720ae3b22c, 0x4074e3e7b6b7ec28),
            (0xc0328efe87ddd8e0, 0xc06301cd368e2e57, 0x406325e8b5507931),
            (0x403a41ab00a5e890, 0x40462eaee8599328, 0x4049c6af732bd722),
            (0xc072421a9152945d, 0xc0653ec9af4c6fff, 0x40751f9e9c235f61),
            (0x403788b98db57bc0, 0x405aacb0b93b8140, 0x405b50d30d5021a9),
            (0x4071d0f4afb6d06c, 0xc071e47d977cef79, 0x40793ffe55db1c1a),
            (0x402da46639a253e0, 0x4064ab93f016d6e4, 0x4064c0ca2283f7ab),
        ];
        for (x, y, h) in cases {
            let got = hypot(f64::from_bits(x), f64::from_bits(y));
            assert_eq!(got.to_bits(), h, "hypot({x:#x}, {y:#x})");
        }
    }
}
