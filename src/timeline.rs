//! Port of the part of `scripts/timeline.py` the ported sheets use: a `Timeline` that sets one light's character
//! (`flash()`, a discrete opacity loop on the 0.5 s grid), a plain one-shot `<animate>` (`anim()`), and reports
//! what it scheduled (`report()`). Boats, typing, fixes and the other emitters belong to the on-request sheets
//! and stay in Python.

use crate::pyfmt::{fixed, float_value, round_n};
use crate::pyv::repr;
use crate::tokens::{LOOP_PERIODS, PAGE_PERIOD, QUANTUM};
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

const GRID_TOL: f64 = 0.0025;
const FLASH: f64 = 0.5;
const LONG_FLASH: f64 = 2.0;

static CHAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(LFl|Fl|Oc|Iso|Q|VQ|F)(?:\((\d+)\))?(?:\s+(?:[RGWY]|Bu))?(?:\s+(\d+(?:\.\d+)?)\s*s)?\s*$")
        .unwrap()
});

/// `_f(v, nd)` for a float.
pub fn f(v: f64, nd: usize) -> String {
    let s = fixed(v, nd);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

fn s(v: f64) -> String {
    f(v, 3) + "s"
}

/// `parse_character(character)`: (kind, n, period); Err is Python's ValueError message.
pub fn parse_character(character: &str) -> Result<(String, i64, f64), String> {
    let m = CHAR.captures(character).ok_or_else(|| {
        format!(
            "unreadable light character {}",
            repr(&Value::from(character))
        )
    })?;
    let kind = m[1].to_string();
    let n: i64 = m
        .get(2)
        .map(|g| g.as_str().parse().unwrap_or(1))
        .unwrap_or(1);
    let p = m.get(3).ok_or_else(|| {
        format!(
            "light character {} carries no period and none was given",
            repr(&Value::from(character))
        )
    })?;
    Ok((kind, n, p.as_str().parse().unwrap()))
}

/// Attributes whose animation moves geometry (`GEOMETRY_ATTRS`).
const GEOMETRY_ATTRS: [&str; 23] = [
    "x",
    "y",
    "cx",
    "cy",
    "width",
    "height",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "d",
    "points",
    "stroke-dashoffset",
    "stroke-dasharray",
    "stroke-width",
    "font-size",
    "offset",
    "startOffset",
    "pathLength",
    "viewBox",
];
const GEOMETRY_MAX_DUR: f64 = 4.0;

struct Anim {
    attr: String,
    begin: f64,
    dur: f64,
    end: f64,
    loop_: bool,
    discrete: bool,
    geometry: bool,
    changes: i64,
    key_times: Vec<f64>,
    still: i64,
    name: Option<String>,
    values: Vec<String>,
    /// the transform type (`kind`), None for a plain `<animate>`
    kind: Option<String>,
    /// Python's `cls` ("loop", "one-shot", "sail", "fade", ...)
    cls: &'static str,
    /// `still` when it is not an int (a transform value): reported in place of `still`
    still_v: Option<Value>,
}

pub struct Timeline {
    sheet: String,
    motion: bool,
    period: f64,
    quantum: f64,
    ambient: bool,
    anims: Vec<Anim>,
    snapped: Vec<(String, f64, f64)>,
    violations: Vec<String>,
}

impl Timeline {
    pub fn new(sheet: &str, motion: bool, ambient: bool) -> Timeline {
        Timeline {
            sheet: sheet.to_string(),
            motion,
            period: PAGE_PERIOD,
            quantum: QUANTUM,
            ambient,
            anims: Vec::new(),
            snapped: Vec::new(),
            violations: Vec::new(),
        }
    }

    fn snap(&self, t: f64) -> f64 {
        round_n((t / self.quantum).round_ties_even() * self.quantum, 6)
    }

    pub fn on_grid(&self, t: f64) -> bool {
        (t - self.snap(t)).abs() < GRID_TOL
    }

    fn check_period(dur: f64, what: &str) -> Result<(), String> {
        if LOOP_PERIODS.iter().any(|p| (dur - p).abs() < 1e-9) {
            Ok(())
        } else {
            Err(format!(
                "{what}: loop period {} s not in LOOP_PERIODS (1, 4, 10, 15, 30, 96)",
                crate::pyfmt::g(dur)
            ))
        }
    }

    /// `flash(character, begin=begin, still="lit", name=name)`: Err is Python's ValueError message.
    pub fn flash(&mut self, character: &str, begin: f64, name: &str) -> Result<String, String> {
        let (kind, n, p) = parse_character(character)?;
        Self::check_period(p, &format!("light {}", repr(&Value::from(character))))?;
        let fl = match kind.as_str() {
            "Fl" => FLASH,
            "LFl" => LONG_FLASH,
            other => {
                return Err(format!(
                    "light kind {other} is not ported to the Rust timeline"
                ));
            }
        };
        let gap = fl + 1.0;
        let lit: Vec<(f64, f64)> = (0..n)
            .map(|k| (k as f64 * gap, k as f64 * gap + fl))
            .collect();
        if lit.last().unwrap().1 >= p {
            return Err(format!(
                "{}: {n} flashes do not fit in {} s",
                repr(&Value::from(character)),
                crate::pyfmt::g(p)
            ));
        }
        // boundaries → values/keyTimes, the state at t = 0 first (lit = 1, dark = 0)
        let mut vals = vec![if lit[0].0 == 0.0 { "1" } else { "0" }.to_string()];
        let mut kts = vec![0.0];
        let mut bounds: Vec<f64> = lit
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .filter(|&b| 0.0 < b && b < p)
            .collect();
        bounds.sort_by(|a, b| a.partial_cmp(b).unwrap());
        bounds.dedup();
        for b in bounds {
            let in_lit = lit.iter().any(|&(a, c)| a <= b && b < c);
            let v = if in_lit { "1" } else { "0" };
            if v != vals.last().unwrap() {
                vals.push(v.to_string());
                kts.push(b / p);
            }
        }
        if vals.len() < 2 {
            return Ok(String::new());
        }
        self.anim_loop("opacity", vals, p, begin, kts, 1, name)
    }

    /// `anim(attr, values, dur, begin, repeat="indefinite", key_times=kts, discrete=True, still=still, name=name)`
    #[allow(clippy::too_many_arguments)]
    fn anim_loop(
        &mut self,
        attr: &str,
        values: Vec<String>,
        dur: f64,
        begin: f64,
        kts: Vec<f64>,
        still: i64,
        name: &str,
    ) -> Result<String, String> {
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        Self::check_period(dur, &format!("{attr} loop"))?;
        let begin = if self.on_grid(begin) {
            begin
        } else {
            let s = self.snap(begin);
            self.snapped.push((format!("{attr} begin"), begin, s));
            s
        };
        for &k in &kts {
            let inst = begin + k * dur;
            if !self.on_grid(inst) {
                return Err(format!(
                    "discrete instant {} s off the {} s grid ({attr}, begin {}, keyTime {})",
                    fixed(inst, 3),
                    crate::pyfmt::g(self.quantum),
                    crate::pyfmt::g(begin),
                    crate::pyfmt::g(k)
                ));
            }
        }
        let mut changes = values.windows(2).filter(|w| w[0] != w[1]).count() as i64;
        if values.last() != values.first() {
            changes += 1;
        }
        self.anims.push(Anim {
            attr: attr.to_string(),
            begin,
            dur,
            end: f64::INFINITY,
            loop_: true,
            discrete: true,
            geometry: GEOMETRY_ATTRS.contains(&attr),
            changes,
            key_times: kts.clone(),
            still,
            name: Some(name.to_string()),
            values: values.clone(),
            kind: None,
            cls: "loop",
            still_v: None,
        });
        if !self.motion {
            return Ok(String::new());
        }
        let parts = [
            format!("id=\"{}-{name}\"", self.sheet),
            format!("attributeName=\"{attr}\""),
            format!("begin=\"{}\"", s(begin)),
            format!("dur=\"{}\"", s(dur)),
            "repeatCount=\"indefinite\"".to_string(),
            "calcMode=\"discrete\"".to_string(),
            format!("values=\"{}\"", values.join(";")),
            format!(
                "keyTimes=\"{}\"",
                kts.iter().map(|k| f(*k, 6)).collect::<Vec<_>>().join(";")
            ),
        ];
        Ok(format!("<animate {}/>", parts.join(" ")))
    }

    /// `anim(attr, values, dur, begin)` with the defaults: a one-shot, linear, `fill="freeze"` `<animate>`;
    /// "" in a still edition (the animation is still recorded, as in Python). Err is Python's ValueError.
    pub fn anim(
        &mut self,
        attr: &str,
        values: &[&str],
        dur: f64,
        begin: f64,
    ) -> Result<String, String> {
        if values.len() < 2 {
            return Err("anim needs at least two values".into());
        }
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        if dur <= 0.0 {
            return Err("dur must be > 0".into());
        }
        let geometry = GEOMETRY_ATTRS.contains(&attr);
        if geometry && dur > GEOMETRY_MAX_DUR {
            self.violations.push(format!(
                "geometry attribute {} animated for {} s (limit {} s one-shot) at {} s",
                repr(&Value::from(attr)),
                crate::pyfmt::g(dur),
                crate::pyfmt::g(GEOMETRY_MAX_DUR),
                crate::pyfmt::g(begin)
            ));
        }
        let n = values.len();
        let values: Vec<String> = values.iter().map(|v| v.trim().to_string()).collect();
        let changes = values.windows(2).filter(|w| w[0] != w[1]).count() as i64;
        self.anims.push(Anim {
            attr: attr.to_string(),
            begin,
            dur,
            end: begin + dur,
            loop_: false,
            discrete: false,
            geometry,
            changes,
            key_times: (0..n).map(|i| i as f64 / (n - 1) as f64).collect(),
            still: 0,
            name: None,
            values: values.clone(),
            kind: None,
            cls: "one-shot",
            still_v: Some(Value::Null),
        });
        if !self.motion {
            return Ok(String::new());
        }
        Ok(format!(
            "<animate attributeName=\"{attr}\" begin=\"{}\" dur=\"{}\" fill=\"freeze\" calcMode=\"linear\" values=\"{}\"/>",
            s(begin),
            s(dur),
            values.join(";")
        ))
    }

    /// `opening_end()`: the end of the chain of one-shots that starts at t = 0 with gaps <= quantum (no cues here).
    fn opening_end(&self) -> f64 {
        let mut shots: Vec<(f64, f64)> = self
            .anims
            .iter()
            .filter(|a| {
                !a.loop_ && !["sail", "typed-burst", "loop"].contains(&a.cls) && a.end.is_finite()
            })
            .map(|a| (a.begin, a.end))
            .collect();
        shots.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if shots.is_empty() || shots[0].0 > self.quantum {
            return 0.0;
        }
        let mut end: f64 = 0.0;
        for (b, e) in shots {
            if b > end + self.quantum {
                break;
            }
            end = end.max(e);
        }
        round_n(end, 3)
    }

    /// `continuous_windows()`: the merged spans of the continuous one-shots.
    fn continuous_windows(&self) -> Vec<(f64, f64)> {
        let mut iv: Vec<(f64, f64)> = self
            .anims
            .iter()
            .filter(|a| !a.discrete && !a.loop_)
            .map(|a| (a.begin, a.end))
            .collect();
        iv.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut out: Vec<(f64, f64)> = Vec::new();
        for (b, e) in iv {
            match out.last_mut() {
                Some(last) if b <= last.1 + 1e-9 => last.1 = last.1.max(e),
                _ => out.push((b, e)),
            }
        }
        out.into_iter()
            .map(|(b, e)| (round_n(b, 3), round_n(e, 3)))
            .collect()
    }

    fn repaints_per_s(&self) -> f64 {
        let mut instants: Vec<u64> = Vec::new();
        let p = self.period;
        let mut add = |v: f64| {
            let r = round_n(v, 3) + 0.0;
            if !instants.contains(&r.to_bits()) {
                instants.push(r.to_bits());
            }
        };
        for a in self.anims.iter().filter(|a| a.loop_) {
            let (d, b) = (a.dur, a.begin);
            let mut k = 0.0;
            while k * d < p + d {
                for i in 0..a.values.len().saturating_sub(1) {
                    if a.values[i] != a.values[i + 1] {
                        add((b + k * d + a.key_times[i + 1] * d) % p);
                    }
                }
                if a.values.last() != a.values.first() {
                    add((b + (k + 1.0) * d) % p);
                }
                k += 1.0;
            }
        }
        round_n(instants.len() as f64 / p, 3)
    }

    pub fn report(&self) -> Value {
        let loops: Vec<&Anim> = self.anims.iter().filter(|a| a.loop_).collect();
        let cls = if !self.motion {
            "still"
        } else if self.ambient || loops.iter().any(|a| !a.discrete) {
            "ambient"
        } else if !loops.is_empty() {
            "lights"
        } else {
            "frozen"
        };
        let mut m = Map::new();
        m.insert("sheet".into(), Value::from(self.sheet.clone()));
        m.insert("class".into(), Value::from(cls));
        m.insert("motion".into(), Value::from(self.motion));
        m.insert("ambient".into(), Value::from(self.ambient));
        m.insert("indefinite".into(), Value::from(loops.len()));
        if loops.iter().any(|a| !a.discrete) {
            m.insert("repaints_per_s".into(), Value::from("continuous"));
        } else {
            m.insert("repaints_per_s".into(), float_value(self.repaints_per_s()));
        }
        m.insert("opening_end_s".into(), float_value(self.opening_end()));
        m.insert(
            "longest_loop_s".into(),
            float_value(
                loops
                    .iter()
                    .map(|a| a.dur)
                    .fold(None, |acc: Option<f64>, d| {
                        Some(match acc {
                            None => d,
                            Some(x) => {
                                if d > x {
                                    d
                                } else {
                                    x
                                }
                            }
                        })
                    })
                    .unwrap_or(0.0),
            ),
        );
        m.insert(
            "loops".into(),
            Value::Array(
                loops
                    .iter()
                    .map(|a| {
                        let mut l = Map::new();
                        l.insert("attr".into(), Value::from(a.attr.clone()));
                        l.insert(
                            "kind".into(),
                            a.kind.clone().map(Value::from).unwrap_or(Value::Null),
                        );
                        l.insert("period".into(), float_value(a.dur));
                        l.insert("begin".into(), float_value(a.begin));
                        l.insert("changes".into(), Value::from(a.changes));
                        l.insert("discrete".into(), Value::from(a.discrete));
                        l.insert(
                            "still".into(),
                            a.still_v.clone().unwrap_or(Value::from(a.still)),
                        );
                        l.insert(
                            "name".into(),
                            a.name.clone().map(Value::from).unwrap_or(Value::Null),
                        );
                        Value::Object(l)
                    })
                    .collect(),
            ),
        );
        m.insert(
            "continuous_windows".into(),
            Value::Array(
                self.continuous_windows()
                    .into_iter()
                    .map(|(b, e)| Value::Array(vec![float_value(b), float_value(e)]))
                    .collect(),
            ),
        );
        m.insert(
            "geometry_anims".into(),
            Value::from(self.anims.iter().filter(|a| a.geometry).count()),
        );
        m.insert(
            "snapped".into(),
            Value::Array(
                self.snapped
                    .iter()
                    .map(|(w, fr, to)| {
                        let mut s = Map::new();
                        s.insert("what".into(), Value::from(w.clone()));
                        s.insert("from".into(), float_value(*fr));
                        s.insert("to".into(), float_value(*to));
                        Value::Object(s)
                    })
                    .collect(),
            ),
        );
        m.insert("cues".into(), Value::Object(Map::new()));
        m.insert("anims".into(), Value::from(self.anims.len()));
        m.insert("violations".into(), json_strings(&self.violations));
        Value::Object(m)
    }
}

fn json_strings(v: &[String]) -> Value {
    Value::Array(v.iter().cloned().map(Value::from).collect())
}

// ---- ported for sheet: footer ----

/// `EASE` (tokens.EASE)
pub fn ease_spline(key: &str) -> &str {
    match key {
        "settle" => "0.16 0.84 0.44 1",
        "draw" => "0.4 0 0.2 1",
        "sea" => "0.37 0 0.63 1",
        "linear" => "0 0 1 1",
        other => other,
    }
}

const TRANSFORM_KINDS: [&str; 5] = ["translate", "scale", "rotate", "skewX", "skewY"];

/// `_f(v)` (4 decimals): a number value for `values=`.
pub fn fv(v: f64) -> String {
    f(v, 4)
}

fn bez1(p1: f64, p2: f64, t: f64) -> f64 {
    let mt = 1.0 - t;
    3.0 * mt * mt * t * p1 + 3.0 * mt * t * t * p2 + t * t * t
}

/// `ease_curve(ease)`
pub fn ease_curve(ease: &str) -> Result<(f64, f64, f64, f64), String> {
    let s = ease_spline(ease).replace(',', " ");
    let p: Vec<f64> = s
        .split_whitespace()
        .map(|x| x.parse::<f64>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("unknown ease {}", repr(&Value::from(ease))))?;
    if p.len() != 4 {
        return Err(format!("unknown ease {}", repr(&Value::from(ease))));
    }
    Ok((p[0], p[1], p[2], p[3]))
}

/// `ease_inverse(ease, progress)`: the time fraction at which the easing reaches `progress`.
pub fn ease_inverse(ease: &str, progress: f64) -> Result<f64, String> {
    let (x1, y1, x2, y2) = ease_curve(ease)?;
    let progress = progress.clamp(0.0, 1.0);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if bez1(y1, y2, mid) < progress {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(bez1(x1, x2, (lo + hi) / 2.0))
}

/// `math.dist` for two points.
fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

static PATH_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[MmLlHhVvCcQqZzSsTtAa]|-?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?").unwrap()
});

/// `_flatten_path(d)`: a polyline through the path, curves cut into chords <= 1 px.
pub fn flatten_path(d: &str) -> Result<Vec<(f64, f64)>, String> {
    let px = 1.0;
    let toks: Vec<&str> = PATH_TOKEN.find_iter(d).map(|m| m.as_str()).collect();
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut i = 0usize;
    let mut cmd: Option<char> = None;
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut last_ctrl: Option<(f64, f64)> = None;
    fn add(pts: &mut Vec<(f64, f64)>, p: (f64, f64)) {
        if pts
            .last()
            .is_none_or(|l| (l.0 - p.0).abs() > 1e-9 || (l.1 - p.1).abs() > 1e-9)
        {
            pts.push(p);
        }
    }
    let num = |i: &mut usize| -> Result<f64, String> {
        let v = toks
            .get(*i)
            .ok_or("path data ends early")?
            .parse::<f64>()
            .map_err(|e| e.to_string())?;
        *i += 1;
        Ok(v)
    };
    while i < toks.len() {
        let t = toks[i];
        if t.chars().all(|c| c.is_ascii_alphabetic()) {
            let c = t.chars().next().unwrap();
            cmd = Some(c);
            i += 1;
            if c == 'Z' || c == 'z' {
                add(&mut pts, (sx, sy));
                cx = sx;
                cy = sy;
                last_ctrl = None;
                continue;
            }
        }
        let Some(cm) = cmd else {
            return Err("path data must start with M".into());
        };
        let rel = cm.is_ascii_lowercase();
        match cm.to_ascii_uppercase() {
            'M' => {
                let (mut x, mut y) = (num(&mut i)?, num(&mut i)?);
                if rel {
                    x += cx;
                    y += cy;
                }
                cx = x;
                cy = y;
                sx = x;
                sy = y;
                add(&mut pts, (x, y));
                cmd = Some(if rel { 'l' } else { 'L' });
                last_ctrl = None;
            }
            'L' => {
                let (mut x, mut y) = (num(&mut i)?, num(&mut i)?);
                if rel {
                    x += cx;
                    y += cy;
                }
                cx = x;
                cy = y;
                add(&mut pts, (x, y));
                last_ctrl = None;
            }
            'H' => {
                let mut x = num(&mut i)?;
                if rel {
                    x += cx;
                }
                cx = x;
                add(&mut pts, (cx, cy));
                last_ctrl = None;
            }
            'V' => {
                let mut y = num(&mut i)?;
                if rel {
                    y += cy;
                }
                cy = y;
                add(&mut pts, (cx, cy));
                last_ctrl = None;
            }
            c @ ('C' | 'S') => {
                let (x1, y1) = if c == 'C' {
                    let (mut x1, mut y1) = (num(&mut i)?, num(&mut i)?);
                    if rel {
                        x1 += cx;
                        y1 += cy;
                    }
                    (x1, y1)
                } else {
                    match last_ctrl {
                        Some(l) => (2.0 * cx - l.0, 2.0 * cy - l.1),
                        None => (cx, cy),
                    }
                };
                let (mut x2, mut y2) = (num(&mut i)?, num(&mut i)?);
                let (mut x, mut y) = (num(&mut i)?, num(&mut i)?);
                if rel {
                    x2 += cx;
                    y2 += cy;
                    x += cx;
                    y += cy;
                }
                let (p0, p1, p2, p3) = ((cx, cy), (x1, y1), (x2, y2), (x, y));
                let l = dist(p0, p1) + dist(p1, p2) + dist(p2, p3);
                let n = 2.max((l / px).ceil() as i64);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let mt = 1.0 - t;
                    let px_ = mt.powi(3) * p0.0
                        + 3.0 * mt * mt * t * p1.0
                        + 3.0 * mt * t * t * p2.0
                        + t.powi(3) * p3.0;
                    let py_ = mt.powi(3) * p0.1
                        + 3.0 * mt * mt * t * p1.1
                        + 3.0 * mt * t * t * p2.1
                        + t.powi(3) * p3.1;
                    add(&mut pts, (px_, py_));
                }
                last_ctrl = Some((x2, y2));
                cx = x;
                cy = y;
            }
            c @ ('Q' | 'T') => {
                let (x1, y1) = if c == 'Q' {
                    let (mut x1, mut y1) = (num(&mut i)?, num(&mut i)?);
                    if rel {
                        x1 += cx;
                        y1 += cy;
                    }
                    (x1, y1)
                } else {
                    match last_ctrl {
                        Some(l) => (2.0 * cx - l.0, 2.0 * cy - l.1),
                        None => (cx, cy),
                    }
                };
                let (mut x, mut y) = (num(&mut i)?, num(&mut i)?);
                if rel {
                    x += cx;
                    y += cy;
                }
                let (p0, p1, p2) = ((cx, cy), (x1, y1), (x, y));
                let l = dist(p0, p1) + dist(p1, p2);
                let n = 2.max((l / px).ceil() as i64);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let mt = 1.0 - t;
                    add(
                        &mut pts,
                        (
                            mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0,
                            mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1,
                        ),
                    );
                }
                last_ctrl = Some((x1, y1));
                cx = x;
                cy = y;
            }
            _ => {
                return Err(format!(
                    "unsupported path command {} (M/L/H/V/C/S/Q/T/Z only)",
                    repr(&Value::from(cm.to_string()))
                ));
            }
        }
    }
    Ok(pts)
}

/// `sample_path(d, n)`: `n` points equally spaced by arc length: (x, y, heading°).
pub fn sample_path(d: &str, n: usize) -> Result<Vec<(f64, f64, f64)>, String> {
    if n < 2 {
        return Err("sample_path needs n >= 2".into());
    }
    let pts = flatten_path(d)?;
    if pts.len() < 2 {
        return Err("path has no length".into());
    }
    let seg: Vec<f64> = pts.windows(2).map(|w| dist(w[0], w[1])).collect();
    let total = crate::pyfmt::pysum(seg.iter().copied());
    if total <= 0.0 {
        return Err("path has no length".into());
    }
    let mut cum = vec![0.0];
    for l in &seg {
        cum.push(cum.last().unwrap() + l);
    }
    let mut out = Vec::with_capacity(n);
    let mut j = 0usize;
    for i in 0..n {
        let s = total * i as f64 / (n - 1) as f64;
        while j < seg.len() - 1 && cum[j + 1] < s {
            j += 1;
        }
        let l = if seg[j] != 0.0 { seg[j] } else { 1e-12 };
        let u = ((s - cum[j]) / l).clamp(0.0, 1.0);
        let ((x0, y0), (x1, y1)) = (pts[j], pts[j + 1]);
        let x = x0 + (x1 - x0) * u;
        let y = y0 + (y1 - y0) * u;
        let (k0, k1) = (j.saturating_sub(1), (pts.len() - 1).min(j + 2));
        let (mut hx, mut hy) = (pts[k1].0 - pts[k0].0, pts[k1].1 - pts[k0].1);
        if hx.abs() < 1e-9 && hy.abs() < 1e-9 {
            hx = x1 - x0;
            hy = y1 - y0;
        }
        out.push((x, y, hy.atan2(hx).to_degrees()));
    }
    Ok(out)
}

/// What `Timeline::sail()` returns (Python's `Sail`).
pub struct Sail {
    pub anim: String,
    pub end: f64,
    pub tacks: Vec<f64>,
    pub facing: i64,
    pub start: (i64, i64),
    pub stop: (i64, i64),
    pub transform: String,
    pub pitch: String,
    pub begin: f64,
    pub dur: f64,
    pub still: bool,
}

impl Sail {
    /// `wrap(inner, pitch, mirror)` (no id, no facing animation).
    pub fn wrap(&self, inner: &str, pitch: f64, mirror: bool) -> String {
        let fc = if mirror { self.facing } else { 1 };
        let rot = if self.still { 0.0 } else { pitch };
        format!(
            "<g transform=\"{}\">{}<g transform=\"scale({fc} 1)\"><g transform=\"rotate({})\">{}{inner}</g></g></g>",
            self.transform,
            self.anim,
            fv(rot),
            self.pitch
        )
    }
}

/// Python `anim()`'s keyword arguments.
pub struct AnimOpts<'a> {
    /// one ease (applied to every segment) or one per segment
    pub ease: Option<Vec<&'a str>>,
    pub freeze: bool,
    /// `repeat="indefinite"`
    pub indefinite: bool,
    pub key_times: Option<Vec<f64>>,
    pub discrete: bool,
    pub still: Option<Value>,
    pub name: Option<&'a str>,
    pub additive: bool,
    pub kind: Option<&'a str>,
    pub cls: &'static str,
}

impl Default for AnimOpts<'_> {
    fn default() -> Self {
        AnimOpts {
            ease: None,
            freeze: true,
            indefinite: false,
            key_times: None,
            discrete: false,
            still: None,
            name: None,
            additive: false,
            kind: None,
            cls: "one-shot",
        }
    }
}

impl Timeline {
    pub fn motion(&self) -> bool {
        self.motion
    }

    /// `NullTimeline(sheet, ambient=ambient)`: never animates.
    pub fn null(sheet: &str, ambient: bool) -> Timeline {
        Timeline::new(sheet, false, ambient)
    }

    fn snap_begin(&mut self, begin: f64, what: &str) -> f64 {
        if self.on_grid(begin) {
            return begin;
        }
        let s = self.snap(begin);
        self.snapped.push((what.to_string(), begin, s));
        s
    }

    /// The full `anim(attr, values, dur, begin, **kw)`: `<animate>`, or `<animateTransform>` with `o.kind`.
    pub fn anim_with(
        &mut self,
        attr: &str,
        values: Vec<String>,
        dur: f64,
        begin: f64,
        o: AnimOpts,
    ) -> Result<String, String> {
        if values.len() < 2 {
            return Err("anim needs at least two values".into());
        }
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        if dur <= 0.0 {
            return Err("dur must be > 0".into());
        }
        let lp = o.indefinite;
        let is_transform = o.kind.is_some();
        let attr_name = if is_transform { "transform" } else { attr };
        if let Some(k) = o.kind
            && !TRANSFORM_KINDS.contains(&k)
        {
            return Err(format!("unknown transform kind {}", repr(&Value::from(k))));
        }
        let geometry = GEOMETRY_ATTRS.contains(&attr_name);
        if lp {
            if attr_name != "opacity" && attr_name != "transform" {
                return Err(format!(
                    "indefinite animation on {}: only opacity/transform may loop",
                    repr(&Value::from(attr_name))
                ));
            }
            if !o.discrete && !self.ambient {
                return Err(format!(
                    "continuous loop on {} needs ambient=True ({})",
                    repr(&Value::from(attr_name)),
                    self.sheet
                ));
            }
            Self::check_period(dur, &format!("{attr_name} loop"))?;
            if o.still.is_none() {
                return Err("loops must pass still= (the frozen edition's value)".into());
            }
        }
        if geometry {
            if lp {
                return Err(format!(
                    "geometry attribute {} may not repeat",
                    repr(&Value::from(attr_name))
                ));
            }
            if dur > GEOMETRY_MAX_DUR || !o.freeze {
                self.violations.push(format!(
                    "geometry attribute {} animated for {} s (limit {} s one-shot) at {} s",
                    repr(&Value::from(attr_name)),
                    crate::pyfmt::g(dur),
                    crate::pyfmt::g(GEOMETRY_MAX_DUR),
                    crate::pyfmt::g(begin)
                ));
            }
        }
        if o.ease.is_some() && o.discrete {
            return Err("discrete animation takes no ease".into());
        }
        let n = values.len();
        let kts: Vec<f64> = match &o.key_times {
            None => (0..n).map(|i| i as f64 / (n - 1) as f64).collect(),
            Some(k) => {
                if k.len() != n {
                    return Err("keyTimes and values differ in length".into());
                }
                if k.windows(2).any(|w| w[1] < w[0] - 1e-9) || k[0].abs() > 1e-9 {
                    return Err("keyTimes must start at 0 and be non-decreasing".into());
                }
                if !o.discrete && (k[n - 1] - 1.0).abs() > 1e-9 {
                    return Err("keyTimes must end at 1 for linear/spline animations".into());
                }
                k.clone()
            }
        };
        let mut begin = begin;
        if o.discrete || lp {
            begin = self.snap_begin(begin, &format!("{attr_name} begin"));
        }
        if o.discrete {
            for &k in &kts {
                let inst = begin + k * dur;
                if !self.on_grid(inst) {
                    return Err(format!(
                        "discrete instant {} s off the {} s grid ({attr_name}, begin {}, keyTime {})",
                        fixed(inst, 3),
                        crate::pyfmt::g(self.quantum),
                        crate::pyfmt::g(begin),
                        crate::pyfmt::g(k)
                    ));
                }
            }
        }
        let end = if lp { f64::INFINITY } else { begin + dur };
        let mut changes = values.windows(2).filter(|w| w[0] != w[1]).count() as i64;
        if lp && values.last() != values.first() {
            changes += 1;
        }
        let still_v = o.still.clone().unwrap_or(Value::Null);
        self.anims.push(Anim {
            attr: attr_name.to_string(),
            begin,
            dur,
            end,
            loop_: lp,
            discrete: o.discrete,
            geometry,
            changes,
            key_times: kts.clone(),
            still: 0,
            name: o.name.map(String::from),
            values: values.clone(),
            kind: o.kind.map(String::from),
            cls: if lp { "loop" } else { o.cls },
            still_v: Some(still_v),
        });
        if !self.motion {
            return Ok(String::new());
        }
        let mut parts = vec![format!("attributeName=\"{attr_name}\"")];
        if let Some(k) = o.kind {
            parts.push(format!("type=\"{k}\""));
        }
        if let Some(nm) = o.name {
            parts.insert(0, format!("id=\"{}-{nm}\"", self.sheet));
        }
        parts.push(format!("begin=\"{}\"", s(begin)));
        parts.push(format!("dur=\"{}\"", s(dur)));
        if lp {
            parts.push("repeatCount=\"indefinite\"".into());
        } else if o.freeze {
            parts.push("fill=\"freeze\"".into());
        }
        if o.discrete {
            parts.push("calcMode=\"discrete\"".into());
        } else if let Some(e) = &o.ease {
            let eases: Vec<&str> = if e.len() == 1 && n - 1 != 1 {
                vec![e[0]; n - 1]
            } else {
                e.clone()
            };
            if eases.len() != n - 1 {
                return Err("one ease per segment".into());
            }
            if eases.iter().all(|e| *e == "linear") {
                parts.push("calcMode=\"linear\"".into());
            } else {
                parts.push("calcMode=\"spline\"".into());
                parts.push(format!(
                    "keySplines=\"{}\"",
                    eases
                        .iter()
                        .map(|e| ease_spline(e))
                        .collect::<Vec<_>>()
                        .join(";")
                ));
            }
        } else {
            parts.push("calcMode=\"linear\"".into());
        }
        if o.additive {
            parts.push("additive=\"sum\"".into());
        }
        parts.push(format!("values=\"{}\"", values.join(";")));
        if o.key_times.is_some() || o.discrete {
            let nd = if o.discrete || lp { 6 } else { 4 };
            parts.push(format!(
                "keyTimes=\"{}\"",
                kts.iter().map(|k| f(*k, nd)).collect::<Vec<_>>().join(";")
            ));
        }
        let tag = if is_transform {
            "animateTransform"
        } else {
            "animate"
        };
        Ok(format!("<{tag} {}/>", parts.join(" ")))
    }

    /// `xform(kind, values, dur, begin, **kw)`: `<animateTransform type=kind>`.
    pub fn xform(
        &mut self,
        kind: &str,
        values: Vec<String>,
        dur: f64,
        begin: f64,
        o: AnimOpts,
    ) -> Result<String, String> {
        self.anim_with(
            "transform",
            values,
            dur,
            begin,
            AnimOpts {
                kind: Some(kind),
                ..o
            },
        )
    }

    /// `every(kind_or_attr, segments, begin, period, still=still)` (continuous, not additive, unnamed):
    /// `segments` = [(t_rel, value, ease to the next)], values already formatted as `_vals` would.
    pub fn every(
        &mut self,
        kind_or_attr: &str,
        segments: &[(f64, &str, Option<&str>)],
        begin: f64,
        period: f64,
        still: Value,
    ) -> Result<String, String> {
        Self::check_period(period, "every")?;
        let mut segs: Vec<(f64, String, Option<&str>)> = segments
            .iter()
            .map(|(t, v, e)| (*t, v.trim().to_string(), *e))
            .collect();
        if segs.is_empty() || segs[0].0 != 0.0 {
            return Err("every(): segments must start at t=0".into());
        }
        if segs.windows(2).any(|w| w[1].0 < w[0].0) || segs[segs.len() - 1].0 > period {
            return Err(
                "every(): segment times must be non-decreasing and within the period".into(),
            );
        }
        if segs[segs.len() - 1].0 < period {
            let v = segs[segs.len() - 1].1.clone();
            segs.push((period, v, None));
        }
        let values: Vec<String> = segs.iter().map(|s| s.1.clone()).collect();
        let kts: Vec<f64> = segs.iter().map(|s| s.0 / period).collect();
        let (kind, attr) = if TRANSFORM_KINDS.contains(&kind_or_attr) {
            (Some(kind_or_attr), "transform")
        } else {
            (None, kind_or_attr)
        };
        let eases: Vec<&str> = segs
            .windows(2)
            .map(|w| match w[0].2 {
                Some(e) if w[0].1 != w[1].1 => e,
                _ => "linear",
            })
            .collect();
        self.anim_with(
            attr,
            values,
            period,
            begin,
            AnimOpts {
                ease: Some(eases),
                indefinite: true,
                key_times: Some(kts),
                still: Some(still),
                kind,
                cls: "loop",
                ..Default::default()
            },
        )
    }

    /// `fade_in(inner, begin, dur, rise, ease="settle")`
    pub fn fade_in(
        &mut self,
        inner: &str,
        begin: f64,
        dur: f64,
        rise: f64,
    ) -> Result<String, String> {
        if !self.motion {
            self.anims.push(Anim {
                attr: "opacity".into(),
                begin,
                dur,
                end: begin + dur,
                loop_: false,
                discrete: false,
                geometry: false,
                changes: 0,
                key_times: Vec::new(),
                still: 1,
                name: None,
                values: vec!["0".into(), "1".into()],
                kind: None,
                cls: "fade",
                still_v: None,
            });
            return Ok(inner.to_string());
        }
        let mut a = self.anim_with(
            "opacity",
            vec!["0".into(), "1".into()],
            dur,
            begin,
            AnimOpts {
                ease: Some(vec!["settle"]),
                cls: "fade",
                ..Default::default()
            },
        )?;
        if rise != 0.0 {
            a += &self.xform(
                "translate",
                vec![format!("0 {}", fv(rise)), "0 0".into()],
                dur,
                begin,
                AnimOpts {
                    ease: Some(vec!["settle"]),
                    cls: "fade",
                    ..Default::default()
                },
            )?;
        }
        Ok(format!("<g opacity=\"0\">{a}{inner}</g>"))
    }

    /// `sail(path_d, begin, dur, n, ease, pitch=pitch, pitch_settle=pitch_settle, name=name)`
    #[allow(clippy::too_many_arguments)]
    pub fn sail(
        &mut self,
        path_d: &str,
        begin: f64,
        dur: f64,
        n: usize,
        ease: &str,
        pitch: f64,
        pitch_settle: f64,
        name: Option<&str>,
    ) -> Result<Sail, String> {
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        if dur <= 0.0 || n < 2 {
            return Err("sail needs dur > 0 and n >= 2".into());
        }
        let samples = sample_path(path_d, n)?;
        let pts: Vec<(i64, i64)> = samples
            .iter()
            .map(|(x, y, _)| (x.round_ties_even() as i64, y.round_ties_even() as i64))
            .collect();
        let mut kts: Vec<f64> = (0..n)
            .map(|i| ease_inverse(ease, i as f64 / (n - 1) as f64))
            .collect::<Result<_, _>>()?;
        kts[0] = 0.0;
        kts[n - 1] = 1.0;
        for i in 1..n {
            kts[i] = if kts[i] > kts[i - 1] {
                kts[i]
            } else {
                kts[i - 1]
            };
        }
        let mut facing = 1i64;
        for w in pts.windows(2) {
            if (w[1].0 - w[0].0).abs() >= 1 {
                facing = if w[1].0 > w[0].0 { 1 } else { -1 };
                break;
            }
        }
        let mut tacks: Vec<f64> = Vec::new();
        let mut sign = facing;
        for i in 1..n {
            let dx = pts[i].0 - pts[i - 1].0;
            if dx.abs() < 1 {
                continue;
            }
            let sg = if dx > 0 { 1 } else { -1 };
            if sg != sign {
                sign = sg;
                tacks.push(self.snap(begin + kts[i - 1] * dur - 0.5));
            }
        }
        let end = begin + dur;
        let (p0, pl) = (pts[0], pts[n - 1]);
        if !self.motion {
            return Ok(Sail {
                anim: String::new(),
                end,
                facing: facing * if tacks.len().is_multiple_of(2) { 1 } else { -1 },
                tacks,
                start: p0,
                stop: pl,
                transform: format!("translate({} {})", pl.0, pl.1),
                pitch: String::new(),
                begin,
                dur,
                still: true,
            });
        }
        let values: Vec<String> = pts.iter().map(|(x, y)| format!("{x} {y}")).collect();
        self.anims.push(Anim {
            attr: "transform".into(),
            begin,
            dur,
            end,
            loop_: false,
            discrete: false,
            geometry: false,
            changes: n as i64 - 1,
            key_times: kts.clone(),
            still: 0,
            name: name.map(String::from),
            values: values.clone(),
            kind: Some("translate".into()),
            cls: "sail",
            still_v: Some(Value::from(values[n - 1].clone())),
        });
        let idattr = name
            .map(|nm| format!(" id=\"{}-{nm}\"", self.sheet))
            .unwrap_or_default();
        let anim = format!(
            "<animateTransform{idattr} attributeName=\"transform\" type=\"translate\" begin=\"{}\" dur=\"{}\" fill=\"freeze\" calcMode=\"linear\" values=\"{}\" keyTimes=\"{}\"/>",
            s(begin),
            s(dur),
            values.join(";"),
            kts.iter().map(|k| f(*k, 4)).collect::<Vec<_>>().join(";")
        );
        let p = if pitch_settle > 0.0 {
            self.xform(
                "rotate",
                vec![fv(pitch), "0".into()],
                pitch_settle,
                end,
                AnimOpts {
                    ease: Some(vec!["settle"]),
                    cls: "sail",
                    ..Default::default()
                },
            )?
        } else if pitch != 0.0 {
            let q = self.quantum;
            self.xform(
                "rotate",
                vec![fv(pitch), "0".into()],
                q,
                end,
                AnimOpts {
                    discrete: true,
                    key_times: Some(vec![0.0, 0.0]),
                    cls: "sail",
                    ..Default::default()
                },
            )?
        } else {
            String::new()
        };
        Ok(Sail {
            anim,
            end,
            tacks,
            facing,
            start: p0,
            stop: pl,
            transform: format!("translate({} {})", p0.0, p0.1),
            pitch: p,
            begin,
            dur,
            still: false,
        })
    }
}

// ---- ported for sheet: log ----
//
// `typed()` and `cursor()` (the log's heartbeat line and its cursor), with the `set(..., exempt=True)`, the
// `_LCG` and the `_inject` they use, and the one `anim()` shape the cursor's blink needs (a discrete 1 s
// opacity loop). Python tags the typing records `cls="typed-burst"`, which `opening_end()` skips; this port's
// records carry no class, so a typed-burst record is stored with `end = inf`, the other thing `opening_end()`
// skips (nothing else reads `end`, and the records are discrete, so `continuous_windows()` skips them too).

/// `_LCG`: the deterministic 31-bit typing cadence, seeded on a row index.
struct Lcg {
    state: u64,
}

impl Lcg {
    fn new(seed: i64) -> Lcg {
        Lcg {
            state: ((seed as i128 * 2654435761 + 12345) & 0x7FFF_FFFF) as u64,
        }
    }
    fn uniform(&mut self) -> f64 {
        self.state = (self.state * 1103515245 + 12345) & 0x7FFF_FFFF;
        self.state as f64 / 2147483648.0
    }
}

static OPEN_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^\s*<([A-Za-z][\w:-]*)((?:\s+[^<>]*?)?)\s*(/?)>").unwrap());
static ANY_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<(/?)([A-Za-z][\w:-]*)[^<>]*?(/?)>").unwrap());

/// `_single_element(markup)`: (tag, attrs, self-closing, content) when `markup` is exactly one element.
fn single_element(markup: &str) -> Option<(String, String, bool, String)> {
    let m = OPEN_TAG.captures(markup)?;
    let tag = m[1].to_string();
    let attrs = m[2].to_string();
    let selfclose = &m[3] == "/";
    let rest = &markup[m.get(0).unwrap().end()..];
    if selfclose {
        return if rest.trim().is_empty() {
            Some((tag, attrs, true, String::new()))
        } else {
            None
        };
    }
    let mut depth = 1;
    for mm in ANY_TAG.captures_iter(rest) {
        if &mm[1] == "/" {
            depth -= 1;
            if depth == 0 {
                let whole = mm.get(0).unwrap();
                let content = rest[..whole.start()].to_string();
                let trailing = &rest[whole.end()..];
                if !trailing.trim().is_empty() || mm[2] != tag {
                    return None;
                }
                return Some((tag, attrs, false, content));
            }
        } else if &mm[3] != "/" {
            depth += 1;
        }
    }
    None
}

/// `_inject(inner, attr, child)`: `attr` on `inner`'s own tag and `child` inside it when `inner` is one element,
/// else both on a wrapping `<g>`.
fn inject(inner: &str, attr: &str, child: &str) -> String {
    let Some((tag, attrs, selfclose, content)) = single_element(inner) else {
        return format!("<g {attr}>{child}{inner}</g>");
    };
    let attrs = attrs.trim_end();
    let attr_name = attr.split('=').next().unwrap_or("");
    let has_re = Regex::new(&format!(r#"\s{}="[^"]*""#, regex::escape(attr_name))).unwrap();
    let spaced = format!(" {attrs}");
    let head = if has_re.is_match(&spaced) {
        let replaced = has_re.replace_all(&spaced, regex::NoExpand(&format!(" {attr}")));
        format!("<{tag} {}", replaced.trim())
    } else if !attrs.is_empty() {
        format!("<{tag}{attrs} {attr}")
    } else {
        format!("<{tag} {attr}")
    };
    if selfclose {
        format!("{head}>{child}</{tag}>")
    } else {
        format!("{head}>{child}{content}</{tag}>")
    }
}

impl Timeline {
    /// `set(attr, to, begin, exempt=True)`: a typing instant, off the grid by nature.
    fn set_exempt(&mut self, attr: &str, to: i64, begin: f64) -> Result<String, String> {
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        let geometry = GEOMETRY_ATTRS.contains(&attr);
        self.anims.push(Anim {
            attr: attr.to_string(),
            begin,
            dur: 0.0,
            end: begin,
            loop_: false,
            discrete: true,
            geometry,
            changes: 1,
            key_times: Vec::new(),
            still: to,
            name: None,
            values: vec![to.to_string()],
            kind: None,
            cls: "typed",
            still_v: None,
        });
        if geometry {
            return Err(format!(
                "set on geometry attribute {}",
                repr(&Value::from(attr))
            ));
        }
        if !self.motion {
            return Ok(String::new());
        }
        Ok(format!(
            "<set attributeName=\"{attr}\" to=\"{to}\" begin=\"{}\"/>",
            s(begin)
        ))
    }

    /// `typed(s, x, y, role, begin, seed, glyphs=items)` with the default pace (36–60 ms), space (0.16 s) and
    /// dash (0.22 s): `glyphs` is the prebuilt per-character `(fragment, advance)` list, "" for a space.
    /// Returns (`<g class="typed">…</g>`, end, per-glyph times).
    pub fn typed(
        &mut self,
        s: &str,
        begin: f64,
        seed: i64,
        glyphs: &[(String, f64)],
    ) -> Result<(String, f64, Vec<f64>), String> {
        let (pace0, pace1, space, dash) = (0.036, 0.06, 0.16, 0.22);
        let chars: Vec<char> = s.chars().collect();
        if glyphs.len() != chars.len() {
            return Err(format!(
                "typed(): {} glyph entries for {} characters",
                glyphs.len(),
                chars.len()
            ));
        }
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        let mut rng = Lcg::new(seed);
        let mut t = begin;
        let mut out = String::new();
        let mut times = Vec::with_capacity(chars.len());
        for (i, ch) in chars.iter().enumerate() {
            if i > 0 && chars[i - 1] == ' ' {
                t += space;
            }
            if *ch == '-' && chars.get(i + 1) == Some(&'-') && (i == 0 || chars[i - 1] != '-') {
                t += dash;
            }
            let frag = &glyphs[i].0;
            let tt = round_n(t, 3);
            times.push(tt);
            if !frag.is_empty() {
                if self.motion {
                    let set = self.set_exempt("opacity", 1, tt)?;
                    out.push_str(&inject(frag, "opacity=\"0\"", &set));
                } else {
                    out.push_str(frag);
                }
            }
            t += pace0 + rng.uniform() * (pace1 - pace0);
        }
        let end = round_n(t, 3);
        self.anims.push(Anim {
            attr: "opacity".into(),
            begin,
            dur: end - begin,
            end: f64::INFINITY, // a typed-burst: see the block comment
            loop_: false,
            discrete: true,
            geometry: false,
            changes: times.len() as i64,
            key_times: Vec::new(),
            still: 1,
            name: None,
            values: Vec::new(),
            kind: None,
            cls: "typed-burst",
            still_v: None,
        });
        Ok((format!("<g class=\"typed\">{out}</g>"), end, times))
    }

    /// `anim("opacity", [1, 0], 1.0, begin, repeat="indefinite", key_times=[0, 0.5], discrete=True, still=1,
    /// cls="loop", name=name)`: the cursor's blink.
    fn blink(&mut self, begin: f64, name: Option<&str>) -> Result<String, String> {
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        let dur = 1.0;
        Self::check_period(dur, "opacity loop")?;
        let kts = [0.0, 0.5];
        let begin = self.snap_begin(begin, "opacity begin");
        for k in kts {
            let inst = begin + k * dur;
            if !self.on_grid(inst) {
                return Err(format!(
                    "discrete instant {} s off the {} s grid (opacity, begin {}, keyTime {})",
                    fixed(inst, 3),
                    crate::pyfmt::g(self.quantum),
                    crate::pyfmt::g(begin),
                    crate::pyfmt::g(k)
                ));
            }
        }
        let values = vec!["1".to_string(), "0".to_string()];
        self.anims.push(Anim {
            attr: "opacity".into(),
            begin,
            dur,
            end: f64::INFINITY,
            loop_: true,
            discrete: true,
            geometry: false,
            changes: 2,
            key_times: kts.to_vec(),
            still: 1,
            name: name.map(String::from),
            values: values.clone(),
            kind: None,
            cls: "loop",
            still_v: None,
        });
        if !self.motion {
            return Ok(String::new());
        }
        let id = name
            .map(|n| format!("id=\"{}-{n}\" ", self.sheet))
            .unwrap_or_default();
        Ok(format!(
            "<animate {id}attributeName=\"opacity\" begin=\"{}\" dur=\"{}\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"{}\" keyTimes=\"{}\"/>",
            s(begin),
            s(dur),
            values.join(";"),
            kts.iter().map(|k| f(*k, 6)).collect::<Vec<_>>().join(";")
        ))
    }

    /// `cursor(times, xs, y, w, h, blink_begin, fill, name=name)` (no `end_x`): a rect riding a discrete
    /// translate through `xs` at `times`, then a 1 s blink from `blink_begin`. Still: parked at the last x.
    #[allow(clippy::too_many_arguments)]
    pub fn cursor(
        &mut self,
        times: &[f64],
        xs: &[f64],
        y: f64,
        w: f64,
        h: f64,
        blink_begin: Option<f64>,
        fill: &str,
        name: Option<&str>,
    ) -> Result<String, String> {
        if xs.len() != times.len() {
            return Err("cursor(): xs and times differ in length".into());
        }
        let last_x = *xs.last().ok_or("cursor(): no positions")?;
        if !self.motion {
            return Ok(format!(
                "<rect x=\"0\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{fill}\" transform=\"translate({} 0)\"/>",
                f(y, 4),
                f(w, 4),
                f(h, 4),
                f(last_x, 4)
            ));
        }
        let (t0, t1) = (times[0], times[times.len() - 1]);
        let dur = if t1 - t0 >= 0.001 { t1 - t0 } else { 0.001 };
        let vals: Vec<String> = xs.iter().map(|px| format!("{} 0", f(*px, 4))).collect();
        let kts: Vec<f64> = times.iter().map(|tt| (tt - t0) / dur).collect();
        self.anims.push(Anim {
            attr: "transform".into(),
            begin: t0,
            dur,
            end: f64::INFINITY, // a typed-burst: see the block comment
            loop_: false,
            discrete: true,
            geometry: false,
            changes: times.len() as i64 - 1,
            key_times: kts.clone(),
            still: 0,
            name: name.map(String::from),
            values: vals.clone(),
            kind: None,
            cls: "typed-burst",
            still_v: None,
        });
        let ride = format!(
            "<animateTransform attributeName=\"transform\" type=\"translate\" begin=\"{}\" dur=\"{}\" fill=\"freeze\" calcMode=\"discrete\" values=\"{}\" keyTimes=\"{}\"/>",
            s(t0),
            s(dur),
            vals.join(";"),
            kts.iter().map(|k| f(*k, 4)).collect::<Vec<_>>().join(";")
        );
        let blink = match blink_begin {
            Some(b) => self.blink(b, name.map(|n| format!("{n}-blink")).as_deref())?,
            None => String::new(),
        };
        Ok(format!(
            "<rect class=\"typed\" x=\"0\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{fill}\" transform=\"translate({} 0)\">{ride}{blink}</rect>",
            f(y, 4),
            f(w, 4),
            f(h, 4),
            f(xs[0], 4)
        ))
    }
}

// ---- ported for sheet: approaches ----

impl Timeline {
    /// `set(attr, to, begin, name=name)`: a discrete freeze-in on the grid.
    pub fn set(
        &mut self,
        attr: &str,
        to: i64,
        begin: f64,
        name: Option<&str>,
    ) -> Result<String, String> {
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        let begin = self.snap_begin(begin, &format!("set {attr}"));
        let geometry = GEOMETRY_ATTRS.contains(&attr);
        self.anims.push(Anim {
            attr: attr.to_string(),
            begin,
            dur: 0.0,
            end: begin,
            loop_: false,
            discrete: true,
            geometry,
            changes: 1,
            key_times: Vec::new(),
            still: to,
            name: name.map(String::from),
            values: vec![to.to_string()],
            kind: None,
            cls: "set",
            still_v: None,
        });
        if geometry {
            return Err(format!(
                "set on geometry attribute {}",
                repr(&Value::from(attr))
            ));
        }
        if !self.motion {
            return Ok(String::new());
        }
        let idattr = match name {
            Some(n) => format!(" id=\"{}-{n}\"", self.sheet),
            None => String::new(),
        };
        Ok(format!(
            "<set{idattr} attributeName=\"{attr}\" to=\"{to}\" begin=\"{}\"/>",
            s(begin)
        ))
    }

    /// `reveal(inner, begin, name=name)`: base opacity 0 and one `<set>` to 1 at `begin`; still: `inner`.
    pub fn reveal(
        &mut self,
        inner: &str,
        begin: f64,
        name: Option<&str>,
    ) -> Result<String, String> {
        let st = self.set("opacity", 1, begin, name)?;
        if !self.motion {
            return Ok(inner.to_string());
        }
        Ok(inject(inner, "opacity=\"0\"", &st))
    }

    /// `fixes(points, begin, every, hold=hold, boat=boat, mark=mark, name=name)` (no labels, default fade).
    #[allow(clippy::too_many_arguments)]
    pub fn fixes(
        &mut self,
        points: &[(f64, f64)],
        begin: f64,
        every: f64,
        hold: Option<f64>,
        boat: Option<&str>,
        mark: &str,
        name: Option<&str>,
    ) -> Result<String, String> {
        let pts: Vec<(i64, i64)> = points
            .iter()
            .map(|&(x, y)| (crate::pyfmt::round_i(x), crate::pyfmt::round_i(y)))
            .collect();
        if pts.len() < 2 {
            return Err("fixes needs at least two points".into());
        }
        if begin < 0.0 {
            return Err("begin < 0".into());
        }
        let begin = self.snap_begin(begin, "fixes begin");
        if !self.on_grid(every) {
            return Err(format!("fixes: every={} is off the grid", every));
        }
        let n = pts.len();
        let run = (n - 1) as f64 * every;
        let fade = self.quantum;
        let mut out: Vec<String> = Vec::new();
        let vals: Vec<String> = pts.iter().map(|(x, y)| format!("{x} {y}")).collect();
        if let Some(hold) = hold {
            let p = run + hold;
            Self::check_period(p, "fixes loop")?;
            let kts: Vec<f64> = (0..n).map(|i| i as f64 * every / p).collect();
            let mut boat_anim = self.xform(
                "translate",
                vals.clone(),
                p,
                begin,
                AnimOpts {
                    indefinite: true,
                    key_times: Some(kts),
                    discrete: true,
                    still: Some(Value::from(vals[n - 1].clone())),
                    cls: "loop",
                    name,
                    ..Default::default()
                },
            )?;
            boat_anim += &self.anim_with(
                "opacity",
                vec!["1".into(), "0".into()],
                p,
                begin,
                AnimOpts {
                    indefinite: true,
                    key_times: Some(vec![0.0, (p - fade) / p]),
                    discrete: true,
                    still: Some(Value::from(1)),
                    cls: "loop",
                    ..Default::default()
                },
            )?;
            if self.motion
                && let Some(b) = boat
            {
                out.push(format!(
                    "<g transform=\"translate({} {})\" opacity=\"1\">{boat_anim}{b}</g>",
                    pts[0].0, pts[0].1
                ));
            }
            for (i, (x, y)) in pts.iter().enumerate() {
                let inner = format!("<g transform=\"translate({x} {y})\">{mark}</g>");
                if i == 0 {
                    out.push(inner);
                } else {
                    out.push(self.reveal(&inner, begin + i as f64 * every, None)?);
                }
            }
        } else {
            let kts: Vec<f64> = (0..n).map(|i| i as f64 / (n - 1) as f64).collect();
            let boat_anim = self.xform(
                "translate",
                vals.clone(),
                run,
                begin,
                AnimOpts {
                    key_times: Some(kts),
                    discrete: true,
                    cls: "fixes",
                    name,
                    ..Default::default()
                },
            )?;
            if self.motion
                && let Some(b) = boat
            {
                out.push(format!(
                    "<g transform=\"translate({} {})\">{boat_anim}{b}</g>",
                    pts[0].0, pts[0].1
                ));
            }
            for (i, (x, y)) in pts.iter().enumerate() {
                let inner = format!("<g transform=\"translate({x} {y})\">{mark}</g>");
                if i == 0 {
                    out.push(inner);
                } else {
                    out.push(self.reveal(&inner, begin + i as f64 * every, None)?);
                }
            }
        }
        if !self.motion
            && let Some(b) = boat
        {
            let (x, y) = pts[n - 1];
            out.insert(0, format!("<g transform=\"translate({x} {y})\">{b}</g>"));
        }
        Ok(out.concat())
    }
}
