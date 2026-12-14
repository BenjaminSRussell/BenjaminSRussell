//! Port of scripts/checks/contrast.py: token-level colour rules (WCAG text and line contrast, tint
//! distinctness, red/green lightness gap and colour-blind separation, night lights brighter than text) and the
//! report's per-sheet `lights[]`.

use super::{CheckResult, Ctx, Finding, fail};
use crate::pyfmt::{fixed, pysum};
use crate::pyv::{float_repr, round_half_even, to_str, truthy};
use crate::tokens::{DAY, NIGHT, Theme};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

static FILL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"fill="(#[0-9A-Fa-f]{6})""#).unwrap());

fn tok(th: &Theme, name: &str) -> &'static str {
    match name {
        "paper" => th.paper,
        "land" => th.land,
        "ink" => th.ink,
        "ink2" => th.ink2,
        "muted" => th.muted,
        "accent" => th.accent,
        "ok" => th.ok,
        "shallow_a" => th.shallow_a,
        "shallow_b" => th.shallow_b,
        "flare" => th.flare,
        "light_core" => th.light_core,
        _ => unreachable!("token {name}"),
    }
}

/// `int(s, 16)` for a two-digit piece.
fn hex2(s: &str) -> Result<f64, String> {
    let t = s.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "ValueError: invalid literal for int() with base 16: '{s}'"
        ));
    }
    Ok(i64::from_str_radix(t, 16).map_err(|e| e.to_string())? as f64)
}

fn srgb(hexs: &str) -> Result<[f64; 3], String> {
    let mut h: String = hexs.trim_start_matches('#').to_string();
    if h.chars().count() == 3 {
        h = h.chars().flat_map(|c| [c, c]).collect();
    }
    let ch: Vec<char> = h.chars().collect();
    let piece = |i: usize| -> String { ch.iter().skip(i).take(2).collect() };
    Ok([
        hex2(&piece(0))? / 255.0,
        hex2(&piece(2))? / 255.0,
        hex2(&piece(4))? / 255.0,
    ])
}

fn lin(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rel_lum(hexs: &str) -> f64 {
    let [r, g, b] = srgb(hexs).expect("token colour").map(lin);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn wcag(a: &str, b: &str) -> f64 {
    let (la, lb) = (rel_lum(a), rel_lum(b));
    let (hi, lo) = (la.max(lb), la.min(lb));
    (hi + 0.05) / (lo + 0.05)
}

fn oklab(hexs: &str) -> Result<[f64; 3], String> {
    let [r, g, b] = srgb(hexs)?.map(lin);
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;
    let (l_, m_, s_) = (l.powf(1.0 / 3.0), m.powf(1.0 / 3.0), s.powf(1.0 / 3.0));
    Ok([
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    ])
}

fn ok_l(hexs: &str) -> f64 {
    oklab(hexs).expect("token colour")[0]
}

pub fn de_ok(a: &str, b: &str) -> f64 {
    let (la, lb) = (oklab(a).expect("colour"), oklab(b).expect("colour"));
    pysum((0..3).map(|i| (la[i] - lb[i]).powf(2.0))).powf(0.5)
}

type M3 = [[f64; 3]; 3];
const DEUTAN: M3 = [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.011820, 0.042940, 0.968881],
];
const PROTAN: M3 = [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
];

fn simulate(hexs: &str, m: &M3) -> String {
    let lin3 = srgb(hexs).expect("token colour").map(lin);
    let mut out = Vec::new();
    for row in m {
        let v = pysum((0..3).map(|i| row[i] * lin3[i]));
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        out.push(round_half_even(v * 255.0));
    }
    format!("#{:02X}{:02X}{:02X}", out[0], out[1], out[2])
}

fn tokens_check(out: &mut Vec<Finding>) {
    for th in [&DAY, &NIGHT] {
        let ed = th.edition;
        let night = ed == "night";
        for ground_name in ["paper", "land"] {
            let ground = tok(th, ground_name);
            for (ink_name, floor) in [("ink", 4.5), ("ink2", 4.5), ("muted", 3.0)] {
                let c = wcag(tok(th, ink_name), ground);
                if c < floor {
                    out.push(fail(
                        "CONTRAST-TEXT",
                        format!(
                            "{ed}: {ink_name} on {ground_name} is {}:1 < {}:1",
                            fixed(c, 2),
                            float_repr(floor)
                        ),
                    ));
                }
            }
            for line_name in ["ink2", "accent"] {
                let c = wcag(tok(th, line_name), ground);
                if c < 3.0 {
                    out.push(fail(
                        "CONTRAST-LINE",
                        format!(
                            "{ed}: {line_name} line on {ground_name} is {}:1 < 3:1",
                            fixed(c, 2)
                        ),
                    ));
                }
            }
        }
        for tint in ["shallow_a", "shallow_b"] {
            if de_ok(tok(th, tint), th.land) < 0.04 {
                out.push(fail(
                    "CONTRAST-TINT",
                    format!("{ed}: {tint} is indistinguishable from land (ΔE_ok < .04)"),
                ));
            }
        }
        let gap = (ok_l(th.accent) - ok_l(th.ok)).abs();
        let need = if night { 0.10 } else { 0.06 };
        if gap < need {
            out.push(fail(
                "CONTRAST-RG",
                format!(
                    "{ed}: red/green lightness gap {} < {}",
                    fixed(gap, 3),
                    float_repr(need)
                ),
            ));
        }
        for (label, m) in [("deutan", &DEUTAN), ("protan", &PROTAN)] {
            let d = de_ok(&simulate(th.accent, m), &simulate(th.ok, m));
            if d < 0.06 {
                out.push(fail(
                    "CONTRAST-CVD",
                    format!(
                        "{ed}: red/green marks merge under {label} (ΔE_ok {} < .06)",
                        fixed(d, 3)
                    ),
                ));
            }
        }
        if night {
            let mx = |ks: &[&str]| {
                ks.iter()
                    .map(|k| ok_l(tok(th, k)))
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            let text_l = mx(&["ink", "ink2", "muted"]);
            let light_l = mx(&["flare", "light_core", "ok", "accent"]);
            if light_l <= text_l {
                out.push(fail(
                    "CONTRAST-LIGHTS",
                    format!(
                        "night: brightest light L {} ≤ brightest text L {}",
                        fixed(light_l, 3),
                        fixed(text_l, 3)
                    ),
                ));
            }
        }
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    tokens_check(&mut out);
    let Some(sheets) = ctx
        .report
        .as_ref()
        .and_then(|r| r.get("sheets"))
        .and_then(Value::as_object)
    else {
        return Ok(out);
    };
    let text_tokens: Vec<String> = [NIGHT.ink, NIGHT.ink2, NIGHT.muted]
        .iter()
        .map(|s| s.to_uppercase())
        .collect();
    for (name, e) in sheets {
        if !name.contains("night") || ctx.svg_path(name).is_none() {
            continue;
        }
        let lights = match e.get("lights") {
            Some(Value::Array(a)) if !a.is_empty() => a.clone(),
            _ => continue,
        };
        let svg = ctx.svg_text(name)?;
        let fills: BTreeSet<&str> = FILL
            .captures_iter(&svg)
            .map(|c| c.get(1).unwrap().as_str())
            .collect();
        let mut text_l: f64 = 0.0;
        let mut any = false;
        for f in fills {
            if text_tokens.contains(&f.to_uppercase()) {
                let l = oklab(f)?[0];
                text_l = if any { text_l.max(l) } else { l };
                any = true;
            }
        }
        for lt in &lights {
            let col = lt.get("color").unwrap_or(&Value::Null);
            if !truthy(col) {
                continue;
            }
            let Some(cs) = col.as_str() else {
                return Err(format!(
                    "AttributeError: '{}' object has no attribute 'lstrip'",
                    crate::pyv::type_name(col)
                ));
            };
            if oklab(cs)?[0] <= text_l {
                out.push(
                    fail(
                        "CONTRAST-LIGHT",
                        format!(
                            "light {} {} is not lighter than the text",
                            to_str(lt.get("id").unwrap_or(&Value::Null)),
                            cs
                        ),
                    )
                    .at(name.as_str()),
                );
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_pass() {
        let mut out = Vec::new();
        tokens_check(&mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(simulate("#FFFFFF", &DEUTAN), "#FFFFFF");
    }
}
