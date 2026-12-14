//! Port of scripts/checks/strings.py: banned phrases (case-insensitive) over the SVGs, the report's text
//! manifest and alts, README.md and chart.toml; and no unmeasured text run on the hero.

use super::pytext::re;
use super::{CheckResult, Ctx, Finding, fail};
use crate::pyv::{repr, to_str};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const BANNED: [&str; 20] = [
    "ILLUSTRATIVE",
    "PENDING",
    "SEEDED",
    "NOT FOR NAVIGATION",
    "Here be dragons",
    "Fair winds",
    "example.com",
    "Oct 2024",
    "thanks for reading",
    "that's a mood",
    "Hi I'm Ben",
    "Hi, I'm Ben",
    "drawn not templated",
    "drawn, not templated",
    "REFRESHED DAILY",
    "works at night",
    "lorem",
    "TODO",
    "FIXME",
    "<!-- POSITION",
];
const WORDISH: [&str; 5] = ["PENDING", "SEEDED", "TODO", "FIXME", "lorem"];
const PAGE_SHEETS: [&str; 1] = ["hero"];

/// Which neighbours stop a match: `[A-Za-z]` (under re.I, also K/ſ/ı/İ) or `[\w.]`.
#[derive(Clone, Copy)]
enum Guard {
    None,
    Letters,
    WordDot,
}

struct Pat {
    label: &'static str,
    rx: Regex,
    guard: Guard,
}

static PATTERNS: LazyLock<Vec<Pat>> = LazyLock::new(|| {
    let mut v: Vec<Pat> = BANNED
        .iter()
        .map(|s| Pat {
            label: s,
            rx: Regex::new(&format!("(?i){}", regex::escape(s))).unwrap(),
            guard: if WORDISH.contains(s) {
                Guard::Letters
            } else {
                Guard::None
            },
        })
        .collect();
    v.push(Pat {
        label: "v7",
        rx: Regex::new("(?i)v7").unwrap(),
        guard: Guard::WordDot,
    });
    v
});
static N_SPAN: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?s)<!--\s*n:[\w.-]+\s*-->.*?<!--\s*/n\s*-->"));
static MARKER: LazyLock<Regex> = LazyLock::new(|| re(r"<!--\s*[\w:-]+:(?:start|end)\b[^>]*-->"));

fn blocks(g: Guard, c: Option<char>) -> bool {
    let Some(c) = c else { return false };
    match g {
        Guard::None => false,
        Guard::Letters => {
            c.is_ascii_alphabetic() || matches!(c, '\u{212A}' | '\u{17F}' | '\u{131}' | '\u{130}')
        }
        Guard::WordDot => c == '.' || c == '_' || c.is_alphanumeric(),
    }
}

/// `pat.search(text)`: the byte offset of the first match whose neighbours pass the guard.
fn search(p: &Pat, text: &str) -> Option<usize> {
    let mut pos = 0;
    while pos <= text.len() {
        let m = p.rx.find_at(text, pos)?;
        let before = text[..m.start()].chars().next_back();
        let after = text[m.end()..].chars().next();
        if !blocks(p.guard, before) && !blocks(p.guard, after) {
            return Some(m.start());
        }
        pos = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// `scan(text, where, code)`
pub fn scan(text: &str, where_: &str, code: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    for p in PATTERNS.iter() {
        if let Some(i) = search(p, text) {
            let line = super::pytext::line_at(text, i);
            out.push(
                fail(
                    code,
                    format!("{} at line {line}", repr(&Value::from(p.label))),
                )
                .at(where_),
            );
        }
    }
    out
}

fn text_runs(e: &Value) -> &[Value] {
    e.get("text")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// `str(t.get("s", ""))`
fn run_s(t: &Value) -> String {
    t.get("s").map(to_str).unwrap_or_default()
}

/// `unmeasured(report)`: text runs on a page sheet whose `truth` is set and is not "measured".
pub fn unmeasured(report: Option<&Value>) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(sheets) = report
        .and_then(|r| r.get("sheets"))
        .and_then(Value::as_object)
    else {
        return out;
    };
    for (name, e) in sheets {
        if !PAGE_SHEETS.contains(&name.split('-').next().unwrap_or("")) {
            continue;
        }
        for t in text_runs(e) {
            if !t.is_object() {
                continue;
            }
            let truth = t.get("truth").unwrap_or(&Value::Null);
            if !truth.is_null() && to_str(truth) != "measured" {
                out.push(
                    fail(
                        "STRINGS-UNMEASURED",
                        format!(
                            "{} is {}, not measured (D5)",
                            repr(&Value::from(run_s(t))),
                            to_str(truth)
                        ),
                    )
                    .at(name.as_str()),
                );
            }
        }
    }
    out
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    for (name, _) in &ctx.svgs {
        out.extend(scan(&ctx.svg_text(name)?, name, "STRINGS-BANNED"));
    }
    if let Some(sheets) = ctx
        .report
        .as_ref()
        .and_then(|r| r.get("sheets"))
        .and_then(Value::as_object)
    {
        for (name, e) in sheets {
            let manifest: Vec<String> = text_runs(e)
                .iter()
                .filter(|t| t.is_object())
                .map(run_s)
                .collect();
            out.extend(scan(
                &manifest.join("\n"),
                &format!("{name} text manifest"),
                "STRINGS-MANIFEST",
            ));
            let alt = e.get("alt").map(to_str).unwrap_or_default();
            out.extend(scan(&alt, &format!("{name} alt"), "STRINGS-ALT"));
        }
    }
    out.extend(unmeasured(ctx.report.as_ref()));
    if !ctx.readme.is_empty() {
        let readme = N_SPAN.replace_all(&ctx.readme, "");
        let readme = MARKER.replace_all(&readme, "");
        let base = ctx
            .readme_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.extend(scan(&readme, &base, "STRINGS-README"));
    }
    if let Ok(t) = super::read_text_universal(&ctx.cfg_path) {
        out.extend(scan(&t, "chart.toml", "STRINGS-TOML"));
    }
    Ok(out)
}
