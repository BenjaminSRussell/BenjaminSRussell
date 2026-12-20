//! Port of the part of `scripts/timeline.py` the hero uses: a `Timeline` that sets one light's character
//! (`flash()`, a discrete opacity loop on the 0.5 s grid) and reports what it scheduled (`report()`).
//! Boats, typing, fixes and the other emitters belong to the on-request sheets and stay in Python.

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

struct Anim {
    attr: String,
    begin: f64,
    dur: f64,
    loop_: bool,
    discrete: bool,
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
            loop_: true,
            discrete: true,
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
        m.insert("opening_end_s".into(), float_value(0.0));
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
        m.insert("continuous_windows".into(), Value::Array(vec![]));
        m.insert("geometry_anims".into(), Value::from(0));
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
        m.insert("violations".into(), Value::Array(vec![]));
        Value::Object(m)
    }
}
