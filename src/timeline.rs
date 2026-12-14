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
    /// `_snap_begin(begin, what)`
    fn snap_begin(&mut self, begin: f64, what: &str) -> f64 {
        if self.on_grid(begin) {
            return begin;
        }
        let s = self.snap(begin);
        self.snapped.push((what.to_string(), begin, s));
        s
    }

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
