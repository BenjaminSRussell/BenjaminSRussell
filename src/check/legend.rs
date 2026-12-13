//! Port of scripts/checks/legend.py: the approaches legend defines every symbol the page uses.

use super::pytext::{is_space, re};
use super::{CheckResult, Ctx, Finding, fail, info, warn};
use crate::pyv::{repr, to_str, truthy};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

const ALLOW: [&str; 10] = [
    "sloop",
    "sloop-glyph",
    "serpent",
    "hull",
    "sails",
    "sail",
    "boat",
    "packet",
    "halo",
    "flare",
];
static USE: LazyLock<Regex> = LazyLock::new(|| re(r##"<use[^>]*href="#[\w-]*?-sym-([\w-]+)""##));
static LEGEND_G: LazyLock<Regex> = LazyLock::new(|| re(r#"<g[^>]*id="[\w-]*legend[\w-]*"[^>]*>"#));

fn uses(s: &str) -> BTreeSet<String> {
    USE.captures_iter(s).map(|c| c[1].to_string()).collect()
}

/// `re.search(r'<g[^>]*id="[\w-]*legend[\w-]*"[^>]*>(.*?)</g>\s*(?=<g|<path|$)', svg, re.S)`, group 1.
fn legend_body(svg: &str) -> Option<&str> {
    for m in LEGEND_G.find_iter(svg) {
        let body = m.end();
        let mut from = body;
        while let Some(i) = svg[from..].find("</g>") {
            let close = from + i;
            let mut k = close + 4;
            for c in svg[k..].chars() {
                if !is_space(c) {
                    break;
                }
                k += c.len_utf8();
            }
            let rest = &svg[k..];
            if rest.is_empty() || rest.starts_with("<g") || rest.starts_with("<path") {
                return Some(&svg[body..close]);
            }
            from = close + 1;
        }
    }
    None
}

fn legend_names(svg: &str) -> BTreeSet<String> {
    if let Some(b) = legend_body(svg) {
        return uses(b);
    }
    // fall back: 60000 characters from the first mention of "legend"
    let Some(i) = svg.find("legend") else {
        return BTreeSet::new();
    };
    let tail = &svg[i..];
    let end = tail
        .char_indices()
        .nth(60000)
        .map_or(tail.len(), |(j, _)| j);
    uses(&tail[..end])
}

/// `set(x or [])` of a JSON list of names.
fn name_set(v: Option<&Value>) -> BTreeSet<String> {
    match v {
        Some(Value::Array(a)) => a.iter().map(to_str).collect(),
        Some(v) if truthy(v) => crate::pyv::as_seq(v)
            .unwrap_or_default()
            .iter()
            .map(to_str)
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn sorted_repr(s: &BTreeSet<String>) -> String {
    repr(&Value::from(
        s.iter()
            .map(|x| Value::from(x.as_str()))
            .collect::<Vec<_>>(),
    ))
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let null = Value::Null;
    let report = ctx
        .report
        .as_ref()
        .and_then(|r| r.get("sheets"))
        .unwrap_or(&null);
    let entry = report
        .get("approaches-day")
        .filter(|e| truthy(e))
        .unwrap_or(&null);
    let has = |n: &str| ctx.svg_path(n).is_some();
    let mut used: Vec<(&str, BTreeSet<String>)> = Vec::new();
    for sheet in ["hero", "approaches", "footer"] {
        let name = format!("{sheet}-day");
        if !has(&name) {
            continue;
        }
        let u = uses(&ctx.svg_text(&name)?);
        if sheet == "approaches" {
            let rep_used = name_set(entry.get("symbols_used"));
            if !rep_used.is_empty() && rep_used != u {
                out.push(
                    warn(
                        "LEGEND-REPORT",
                        format!(
                            "report symbols_used {} ≠ hrefs {}",
                            sorted_repr(&rep_used),
                            sorted_repr(&u)
                        ),
                    )
                    .at(name.as_str()),
                );
            }
        }
        used.push((sheet, u));
    }
    if !has("approaches-day") {
        return Ok(out);
    }
    let mut legend = name_set(entry.get("legend"));
    if legend.is_empty() {
        legend = legend_names(&ctx.svg_text("approaches-day")?);
    }
    if legend.is_empty() {
        out.push(
            fail(
                "LEGEND-MISSING",
                "no legend block found on the approaches sheet",
            )
            .at("approaches-day"),
        );
        return Ok(out);
    }
    let all_used: BTreeSet<String> = used.iter().flat_map(|(_, u)| u.iter().cloned()).collect();
    for s in &all_used {
        if legend.contains(s) || ALLOW.contains(&s.as_str()) {
            continue;
        }
        let w: Vec<&str> = used
            .iter()
            .filter(|(_, u)| u.contains(s))
            .map(|(sh, _)| *sh)
            .collect();
        out.push(
            fail(
                "LEGEND-UNDEFINED",
                format!(
                    "symbol {} is used on {} but has no legend row",
                    repr(&Value::from(s.as_str())),
                    w.join(", ")
                ),
            )
            .at("approaches-day"),
        );
    }
    for s in legend.difference(&all_used) {
        out.push(
            warn(
                "LEGEND-UNUSED",
                format!(
                    "legend row {} is not used on any sheet",
                    repr(&Value::from(s.as_str()))
                ),
            )
            .at("approaches-day"),
        );
    }
    let svg_l = ctx.svg_text("approaches-day")?.to_lowercase();
    let runs = entry.get("text").filter(|t| truthy(t));
    let txt = runs
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| {
                    r.get("s")
                        .filter(|s| truthy(s))
                        .map(to_str)
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
        .to_lowercase();
    if !["upright", "measured"].iter().any(|k| txt.contains(k)) && !svg_l.contains("measured") {
        out.push(
            fail(
                "LEGEND-CONVENTION",
                "the legend does not state the upright = measured / italic convention",
            )
            .at("approaches-day"),
        );
    }
    if !txt.contains("proposed") && !svg_l.contains("proposed") {
        out.push(
            fail(
                "LEGEND-PROPOSED",
                "the legend has no row for the proposed (unlit) channel",
            )
            .at("approaches-day"),
        );
    }
    out.push(info(
        "LEGEND",
        format!(
            "{} legend rows · {} symbols used",
            legend.len(),
            all_used.len()
        ),
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::legend_body;

    #[test]
    fn body_ends_before_a_group_or_path() {
        let svg = r#"<g id="x-legend"><g>a</g> b</g>
<path/>"#;
        assert_eq!(legend_body(svg), Some("<g>a</g> b"));
        assert_eq!(legend_body(r#"<g id="legend">z</g>  "#), Some("z"));
        assert_eq!(legend_body(r#"<g id="legend">z</g> x"#), None);
    }
}
