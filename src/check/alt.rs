//! Port of scripts/checks/alt.py: alt texts in README.md (≤ 25 words, not "The", last sentence ≤ 10
//! words) and the alt poem against chart.toml `[alt] alt_poem`.

use super::pytext::{is_space, re};
use super::{CheckResult, Ctx, Finding, fail, info, warn};
use crate::pyv::{as_seq, char_slice, repr, split_ws, strip};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const POEM_ORDER: [&str; 6] = [
    "hero",
    "soundings",
    "approaches",
    "log",
    "instruments",
    "footer",
];
static SRC: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"<img[^>]*\bsrc="[^"]*/([\w-]+?)-(?:phone-)?(?:still-)?(?:day|night)\.svg""#)
});
static ALT: LazyLock<Regex> = LazyLock::new(|| re(r#"<img[^>]*\balt="([^"]*)""#));

/// `re.split(r"(?<=[.!?])\s+", s)`
fn sentences(s: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < chars.len() {
        if i > 0 && matches!(chars[i - 1].1, '.' | '!' | '?') && is_space(chars[i].1) {
            let mut j = i;
            while j < chars.len() && is_space(chars[j].1) {
                j += 1;
            }
            out.push(&s[start..chars[i].0]);
            start = if j < chars.len() { chars[j].0 } else { s.len() };
            i = j;
        } else {
            i += 1;
        }
    }
    out.push(&s[start..]);
    out
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let text = ctx.readme.as_str();
    if text.is_empty() {
        return Ok(vec![warn("ALT-NO-README", "README.md not found")]);
    }
    let alts: Vec<&str> = ALT
        .captures_iter(text)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let mut poem: Vec<String> = Vec::new();
    for alt in &alts {
        let words = split_ws(alt);
        let head = repr(&Value::from(char_slice(alt, 0, 50)));
        if words.len() > 25 {
            out.push(
                fail("ALT-LONG", format!("alt is {} words: {head}…", words.len())).at("README.md"),
            );
        }
        if words.first().is_some_and(|w| w.to_lowercase() == "the") {
            out.push(fail("ALT-THE", format!("alt starts with 'The': {head}")).at("README.md"));
        }
        let sents: Vec<&str> = sentences(strip(alt))
            .into_iter()
            .map(strip)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(last) = sents.last() {
            let n = split_ws(last).len();
            if n > 10 {
                out.push(
                    fail(
                        "ALT-LAST",
                        format!("last sentence is {n} words: {}", repr(&Value::from(*last))),
                    )
                    .at("README.md"),
                );
            }
            poem.push(last.to_string());
        }
    }
    let mut want: Vec<Value> = match ctx.cfg_table("alt").get("alt_poem") {
        Some(v) => as_seq(v).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let on_page: Vec<&str> = SRC
        .captures_iter(text)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    if want.len() == POEM_ORDER.len() && on_page.len() == alts.len() {
        let lines = want.clone();
        want = on_page
            .iter()
            .filter_map(|s| POEM_ORDER.iter().position(|p| p == s))
            .map(|i| lines[i].clone())
            .collect();
    }
    let poem_v: Vec<Value> = poem.iter().map(|s| Value::from(s.as_str())).collect();
    if !want.is_empty() && poem_v != want {
        out.push(warn(
            "ALT-POEM",
            format!(
                "alt poem differs from chart.toml alt_poem:\n    {}",
                poem.join("\n    ")
            ),
        ));
    } else {
        out.push(info("ALT-POEM", poem.join(" / ")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::sentences;

    #[test]
    fn splits_after_stops() {
        assert_eq!(sentences("a.  b! c d? e"), vec!["a.", "b!", "c d?", "e"]);
        assert_eq!(sentences("end. "), vec!["end.", ""]);
    }
}
