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

    fn on_grid(&self, t: f64) -> bool {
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
            .filter(|a| !a.loop_ && a.end.is_finite())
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
        m.insert("repaints_per_s".into(), float_value(self.repaints_per_s()));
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
                        l.insert("kind".into(), Value::Null);
                        l.insert("period".into(), float_value(a.dur));
                        l.insert("begin".into(), float_value(a.begin));
                        l.insert("changes".into(), Value::from(a.changes));
                        l.insert("discrete".into(), Value::from(a.discrete));
                        l.insert("still".into(), Value::from(a.still));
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
