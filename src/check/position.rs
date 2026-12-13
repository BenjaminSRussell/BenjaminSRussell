//! Port of scripts/checks/position.py: the `[position] text` line, README placeholders and `[contact]`.

use super::pytext::{collapse_ws, line_at, re};
use super::{CheckResult, Ctx, Finding, fail, warn};
use crate::pyv::{repr, strip};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<!--.*?-->"));
static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"<[^>]+>"));
static BLOCK: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?s)<!--\s*position:start\b[^>]*-->(.*?)<!--\s*position:end\s*-->"));

/// `visible(html)`: the text without comments and tags, whitespace collapsed.
pub fn visible(html: &str) -> String {
    let no_comments = COMMENT.replace_all(html, "");
    strip(&collapse_ws(&TAG.replace_all(&no_comments, ""))).to_string()
}

fn has_placeholder(s: &str) -> bool {
    s.contains('⟨') || s.contains('⟩')
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let pos = ctx.cfg.get("position");
    let text: Option<&Value> = pos.and_then(Value::as_object).and_then(|o| o.get("text"));
    let text: Option<&str> = match text {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(v) => {
            return Err(format!(
                "TypeError: argument of type '{}' is not iterable",
                crate::pyv::type_name(v)
            ));
        }
    };
    match text {
        None => out.push(fail(
            "POSITION-UNSET",
            "[position] text is not set in chart.toml (write it, or set it to \"\")",
        )),
        Some(t) if has_placeholder(t) => out.push(fail(
            "POSITION-PLACEHOLDER",
            format!(
                "[position] text still holds a placeholder: {}",
                repr(&Value::from(t))
            ),
        )),
        Some(t) if strip(t).is_empty() => out.push(warn(
            "POSITION-EMPTY",
            "[position] text is \"\": the position slot is omitted everywhere",
        )),
        _ => {}
    }
    if let Some(contact) = ctx.cfg.get("contact").and_then(Value::as_object) {
        for (k, v) in contact {
            if let Value::String(s) = v
                && has_placeholder(s)
            {
                out.push(fail(
                    "CONTACT-PLACEHOLDER",
                    format!("[contact] {k} still holds a placeholder"),
                ));
            }
        }
    }
    let readme = ctx.readme.as_str();
    if readme.is_empty() {
        return Ok(out);
    }
    if readme.contains("<!-- POSITION") {
        out.push(fail(
            "POSITION-COMMENT",
            "README.md carries a `<!-- POSITION` comment instead of a line",
        ));
    }
    let stripped = COMMENT.replace_all(readme, "");
    for ch in ['⟨', '⟩'] {
        if let Some(i) = stripped.find(ch) {
            out.push(fail(
                "README-PLACEHOLDER",
                format!(
                    "{ch} placeholder in README.md near line {}",
                    line_at(&stripped, i)
                ),
            ));
            break;
        }
    }
    let m = BLOCK.captures(readme).map(|c| c.get(1).unwrap().as_str());
    match text {
        Some(t) if !strip(t).is_empty() => match m {
            None => out.push(fail(
                "POSITION-BLOCK",
                "chart.toml has a position but README.md has no position:start/end block",
            )),
            Some(body) => {
                let shown_full = visible(body);
                let shown = shown_full.trim_start_matches(['·', ' ']);
                if shown != strip(&collapse_ws(t)) {
                    out.push(fail(
                        "POSITION-MISMATCH",
                        format!(
                            "README shows {}, chart.toml says {}",
                            repr(&Value::from(shown)),
                            repr(&Value::from(t))
                        ),
                    ));
                }
            }
        },
        _ => {
            if let Some(body) = m {
                let v = visible(body);
                if !v.is_empty() {
                    out.push(warn(
                        "POSITION-STALE",
                        format!(
                            "position is \"\" but README.md still shows {}; run render_readme.py",
                            repr(&Value::from(v))
                        ),
                    ));
                }
            }
        }
    }
    Ok(out)
}
