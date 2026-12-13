//! Port of scripts/checks/flash.py: indefinite opacity loops are lights, not strobes (T10 check 15).
//!
//! Lit transitions per second ≤ 3, the loop period one of `tokens.LOOP_PERIODS`, the flashing element ≤ 2 % of
//! the sheet, and every light character printed on the sheet parses with `timeline.parse_character`.

use super::xml::crash;
use super::{CheckResult, Ctx, Finding, fail};
use crate::pyfmt::fixed;
use crate::pyv::{self, PyErr};
use crate::tokens;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

static ANIM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<animate\b([^>]*)/?>").unwrap());
static CHAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(L?Fl(?:\(\d\))?|Oc(?:\(\d\))?|Iso|Q|VQ)\s+([RGWY])?\s*(\d+(?:\.\d+)?)\s*s\b")
        .unwrap()
});
static VIEWBOX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"viewBox="\s*[\d.-]+\s+[\d.-]+\s+([\d.]+)\s+([\d.]+)""#).unwrap()
});
static DUR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*([\d.]+)\s*(ms|s|min)?").unwrap());
static PARENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(circle|rect|use|path|g)\b([^>]*)>").unwrap());
/// `timeline._CHAR`.
static TIMELINE_CHAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(LFl|Fl|Oc|Iso|Q|VQ|F)(?:\((\d+)\))?(?:\s+(?:[RGWY]|Bu))?(?:\s+(\d+(?:\.\d+)?)\s*s)?\s*$",
    )
    .unwrap()
});

/// `_attr(s, k)`: `\bk="([^"]*)"`.
fn attr<'a>(s: &'a str, k: &str) -> Option<&'a str> {
    static CACHE: LazyLock<std::sync::Mutex<HashMap<String, Regex>>> =
        LazyLock::new(Default::default);
    let re = CACHE
        .lock()
        .unwrap()
        .entry(k.to_string())
        .or_insert_with(|| Regex::new(&format!(r#"\b{}="([^"]*)""#, regex::escape(k))).unwrap())
        .clone();
    re.captures(s).map(|c| c.get(1).unwrap().as_str())
}

fn float(s: &str) -> Result<f64, String> {
    pyv::float_of(&Value::from(s)).map_err(crash)
}

/// `_dur(s)`.
fn dur(s: Option<&str>) -> Result<Option<f64>, String> {
    let Some(s) = s.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let Some(m) = DUR_RE.captures(s) else {
        return Ok(None);
    };
    let v = float(&m[1])?;
    Ok(Some(match m.get(2).map(|g| g.as_str()) {
        Some("ms") => v / 1000.0,
        Some("min") => v * 60.0,
        _ => v,
    }))
}

/// `timeline.parse_character(character)`: Err is the ValueError's message.
fn parse_character(character: &str) -> Result<(), String> {
    let quoted = pyv::repr(&Value::from(character));
    let Some(m) = TIMELINE_CHAR.captures(character) else {
        return Err(format!("unreadable light character {quoted}"));
    };
    if m.get(3).is_none() {
        return Err(format!(
            "light character {quoted} carries no period and none was given"
        ));
    }
    Ok(())
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let periods: Vec<f64> = tokens::LOOP_PERIODS.to_vec();
    let mut sorted = periods.clone();
    sorted.sort_by(f64::total_cmp);
    let periods_repr = format!(
        "[{}]",
        sorted
            .iter()
            .map(|p| pyv::float_repr(*p))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for name in ctx.svg_names() {
        let svg = ctx.svg_text(&name)?;
        let area = match VIEWBOX_RE.captures(&svg) {
            Some(vb) => Some(float(&vb[1])? * float(&vb[2])?),
            None => None,
        };
        for m in ANIM_RE.captures_iter(&svg) {
            let a = m.get(1).unwrap().as_str();
            if attr(a, "repeatCount") != Some("indefinite")
                || attr(a, "attributeName") != Some("opacity")
            {
                continue;
            }
            let vals: Vec<&str> = attr(a, "values")
                .unwrap_or("")
                .split(';')
                .map(pyv::strip)
                .filter(|v| !v.is_empty())
                .collect();
            let d = dur(attr(a, "dur"))?;
            let d = match d {
                Some(d) if !vals.is_empty() && d != 0.0 => d,
                _ => continue,
            };
            let trans = (1..vals.len()).filter(|&i| vals[i] != vals[i - 1]).count();
            let rate = trans as f64 / d;
            if rate > 3.0 {
                out.push(
                    fail(
                        "FLASH-RATE",
                        format!(
                            "{} lit transitions/s > 3 (dur {}s, {trans} changes)",
                            fixed(rate, 1),
                            pyv::float_repr(d)
                        ),
                    )
                    .at(&name),
                );
            }
            if !periods.contains(&d) {
                out.push(
                    fail(
                        "FLASH-PERIOD",
                        format!("loop period {}s not in {periods_repr}", pyv::float_repr(d)),
                    )
                    .at(&name),
                );
            }
            // size of the parent element, when readable from the 300 chars before the animate
            let start = m.get(0).unwrap().start();
            let n_before = svg[..start].chars().count();
            let head_start = svg
                .char_indices()
                .nth(n_before.saturating_sub(300))
                .map_or(start, |(b, _)| b);
            let head = &svg[head_start..start];
            let parent = PARENT_RE.captures_iter(head).last();
            if let (Some(p), Some(area)) = (parent, area) {
                if area == 0.0 {
                    continue;
                }
                let (tag, attrs) = (p.get(1).unwrap().as_str(), p.get(2).unwrap().as_str());
                let mut size = None;
                if tag == "circle" && attr(attrs, "r").is_some_and(|r| !r.is_empty()) {
                    let r = float(attr(attrs, "r").unwrap())?;
                    #[allow(clippy::approx_constant)] // the Python's own constant
                    let pi = 3.1416;
                    size = Some(pi * r * r);
                } else if tag == "rect"
                    && attr(attrs, "width").is_some_and(|r| !r.is_empty())
                    && attr(attrs, "height").is_some_and(|r| !r.is_empty())
                {
                    size = Some(
                        float(attr(attrs, "width").unwrap())?
                            * float(attr(attrs, "height").unwrap())?,
                    );
                }
                if let Some(size) = size
                    && size > 0.02 * area
                {
                    out.push(
                        fail(
                            "FLASH-SIZE",
                            format!(
                                "flashing {tag} covers {} % of the sheet > 2 %",
                                fixed(100.0 * size / area, 1)
                            ),
                        )
                        .at(&name),
                    );
                }
            }
        }
        // light characters printed on the sheet must be parseable
        let empty = Value::Object(Default::default());
        let rep = ctx
            .report
            .as_ref()
            .filter(|r| pyv::truthy(r))
            .unwrap_or(&empty);
        let sheets = match rep.as_object().and_then(|o| o.get("sheets")) {
            Some(s) => s,
            None => &empty,
        };
        let entry = match pyv::sget(sheets, &name).map_err(crash)? {
            Value::Null if !pyv::has(sheets, &name) => &empty,
            v => v,
        };
        let runs = pyv::sget(entry, "text").map_err(crash)?;
        let mut texts: Vec<Value> = Vec::new();
        for r in pyv::as_seq(pyv::or(runs, &Value::Array(vec![]))).map_err(crash)? {
            let o = pyv::sget(&r, "s").map_err(crash)?;
            let s = if pyv::has(&r, "s") {
                o.clone()
            } else {
                Value::from("")
            };
            if !texts.contains(&s) {
                texts.push(s);
            }
        }
        for s in &texts {
            let Value::String(s) = s else {
                return Err(crash(PyErr::other(format!(
                    "TypeError: expected string or bytes-like object, got '{}'",
                    pyv::type_name(s)
                ))));
            };
            for cm in CHAR_RE.find_iter(s) {
                if let Err(exc) = parse_character(cm.as_str()) {
                    out.push(
                        fail(
                            "FLASH-CHAR",
                            format!(
                                "light character {} does not parse: {exc}",
                                pyv::repr(&Value::from(cm.as_str()))
                            ),
                        )
                        .at(&name),
                    );
                }
            }
        }
    }
    Ok(out)
}
