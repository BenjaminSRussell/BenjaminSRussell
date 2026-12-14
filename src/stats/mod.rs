//! `bsr stats`: the port of `scripts/build_stats.py` and `scripts/data/` (survey, tree, derive,
//! github, pypi, releases). This file holds what every one of those modules shares: the `Commit`
//! record, the identity rules and the ISO-week helpers, so each submodule can be ported on its own.
//!
//! Every dict the Python passes around stays a `serde_json::Value` (insertion-ordered), so the
//! written stats.json keeps Python's key order byte for byte.

use crate::date::Date;
use serde_json::{Value, json};

pub mod build;
pub mod derive;
pub mod github;
pub mod pypi;
pub mod releases;
pub mod repodata;
pub mod run;
pub mod survey;
pub mod tree;

/// `data.LOGIN`.
pub const LOGIN: &str = "BenjaminSRussell";
/// `data.USER_AGENT`.
pub const USER_AGENT: &str =
    "profile-stats (+https://github.com/BenjaminSRussell/BenjaminSRussell)";
/// `survey.WEEKS`.
pub const WEEKS: usize = 52;
/// `survey.AUTOMATION`: dependency and CI bots, which are not coding agents.
pub const AUTOMATION: [&str; 5] = [
    "dependabot[bot]",
    "renovate[bot]",
    "github-actions[bot]",
    "pre-commit-ci[bot]",
    "snyk-bot",
];

/// The repo's chart.toml as built in, the source of the default identity's addresses.
const CHART_TOML: &str = include_str!("../../chart.toml");

/// `survey.Commit`. `when` is the author date as git prints it with `%aI`
/// (`2026-03-01T22:14:05+01:00`); the date and hour are the author's local ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub when: String,
    pub name: String,
    pub email: String,
    pub subject: String,
    /// More than 1: a merge commit.
    pub parents: usize,
    /// Co-authored-by trailer values, as written.
    pub co_authors: Vec<String>,
}

impl Commit {
    /// `Commit.local_date`.
    pub fn local_date(&self) -> Date {
        Date::from_iso(&self.when[..10]).expect("git %aI date")
    }

    /// `c.when.hour`.
    pub fn hour(&self) -> u32 {
        self.when[11..13].parse().expect("git %aI hour")
    }

    /// `Commit.offset`: `+hhmm` as git prints it (`Z` is `+0000`).
    pub fn offset(&self) -> String {
        let tz = &self.when[19..];
        if tz == "Z" || tz.is_empty() {
            return "+0000".into();
        }
        format!("{}{}{}", &tz[..1], &tz[1..3], &tz[4..6])
    }
}

/// `survey.DEFAULT_IDENTITY`. The names and bots are the Python literals; the addresses are the
/// `[identity] emails` of the chart.toml built in, which carries the same two the Python does.
pub fn default_identity() -> Value {
    let emails = toml::from_str::<toml::Value>(CHART_TOML)
        .ok()
        .and_then(|t| t.get("identity")?.get("emails")?.as_array().cloned())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    json!({
        "login": LOGIN,
        "names": ["Benjamin Russell", "Ben Russell", "BenjaminSRussell"],
        "emails": emails,
        "bots": ["github-actions[bot]", "google-labs-jules[bot]", "Claude"],
    })
}

/// Python truthiness of an optional value.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
    }
}

/// `survey.identity_from_toml(cfg)`: `[identity]` merged over the defaults; `[chart] login` wins.
pub fn identity_from_toml(cfg: &Value) -> Value {
    let mut ident = default_identity();
    let sec = cfg.get("identity").filter(|v| truthy(Some(v)));
    for key in ["names", "emails", "bots"] {
        if let Some(v) = sec.and_then(|s| s.get(key)).filter(|v| truthy(Some(v))) {
            ident[key] = v.clone();
        }
    }
    let login = cfg
        .get("chart")
        .and_then(|c| c.get("login"))
        .filter(|v| truthy(Some(v)))
        .or_else(|| sec.and_then(|s| s.get("login")).filter(|v| truthy(Some(v))));
    if let Some(l) = login {
        ident["login"] = l.clone();
    }
    ident
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `str.casefold()` for the names and addresses these rules compare: lowercase, with ß folded.
pub fn casefold(s: &str) -> String {
    s.to_lowercase().replace('ß', "ss")
}

/// `survey.is_ben`.
pub fn is_ben(name: &str, email: &str, identity: &Value) -> bool {
    let n = casefold(name.trim());
    let e = casefold(email.trim());
    if strs(identity.get("names")).iter().any(|x| casefold(x) == n) {
        return true;
    }
    if strs(identity.get("emails"))
        .iter()
        .any(|x| casefold(x) == e)
    {
        return true;
    }
    let login = casefold(
        identity
            .get("login")
            .and_then(Value::as_str)
            .unwrap_or(LOGIN),
    );
    e.ends_with("@users.noreply.github.com") && e.contains(&login)
}

/// `survey.is_bot`.
pub fn is_bot(name: &str, identity: &Value) -> bool {
    let n = name.trim();
    strs(identity.get("bots")).iter().any(|b| b == n) || n.ends_with("[bot]")
}

/// `survey.is_agent_author`.
pub fn is_agent_author(name: &str, identity: &Value) -> bool {
    let n = name.trim();
    is_bot(n, identity) && !AUTOMATION.contains(&n)
}

/// `survey.is_agent_trailer`.
pub fn is_agent_trailer(trailer: &str, identity: &Value) -> bool {
    let (name, rest) = trailer.split_once('<').unwrap_or((trailer, ""));
    let name = name.trim();
    let email = rest.trim_end_matches('>').trim();
    if is_ben(name, email, identity) {
        return false;
    }
    let first = name.split_whitespace().next().unwrap_or("");
    is_bot(name, identity) || strs(identity.get("bots")).iter().any(|b| b == first)
}

/// `survey.week_start`: Monday of d's ISO week.
pub fn week_start(d: Date) -> Date {
    d.add_days(-d.weekday())
}

/// `survey.week_starts`: `n` ISO weeks ending at the week containing `taken`, oldest first.
pub fn week_starts(taken: Date, n: usize) -> Vec<Date> {
    let last = week_start(taken);
    (0..n)
        .map(|i| last.add_days(-7 * (n - 1 - i) as i64))
        .collect()
}

/// `tree.NOT_PROGRAMS`.
pub const NOT_PROGRAMS: [&str; 6] = ["Markdown", "JSON", "YAML", "TOML", "HTML", "CSS"];

/// `tree.main_language`: the programming language with most lines; markup and data only when
/// nothing else is there. `lines` is a `{language: count}` object, or null.
pub fn main_language(lines: &Value) -> Option<String> {
    let obj = lines.as_object().filter(|o| !o.is_empty())?;
    let mut ranked: Vec<(i64, &str)> = obj
        .iter()
        .filter_map(|(k, v)| v.as_i64().filter(|n| *n > 0).map(|n| (n, k.as_str())))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    ranked
        .iter()
        .find(|(_, l)| !NOT_PROGRAMS.contains(l))
        .or(ranked.first())
        .map(|(_, l)| l.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(when: &str) -> Commit {
        Commit {
            sha: "x".into(),
            when: when.into(),
            name: String::new(),
            email: String::new(),
            subject: String::new(),
            parents: 1,
            co_authors: vec![],
        }
    }

    #[test]
    fn commit_fields() {
        let k = c("2026-03-01T22:14:05-04:30");
        assert_eq!(k.local_date(), Date::new(2026, 3, 1).unwrap());
        assert_eq!(k.hour(), 22);
        assert_eq!(k.offset(), "-0430");
        assert_eq!(c("2026-03-01T01:00:00Z").offset(), "+0000");
    }

    #[test]
    fn identity_rules() {
        let id = default_identity();
        assert_eq!(id["emails"].as_array().map(Vec::len), Some(2));
        assert!(is_ben(" ben russell ", "", &id));
        assert!(is_ben(
            "x",
            "123+benjaminsrussell@users.noreply.github.com",
            &id
        ));
        assert!(!is_ben("x", "a@b.c", &id));
        assert!(is_agent_author("Claude", &id));
        assert!(!is_agent_author("dependabot[bot]", &id));
        assert!(is_agent_trailer(
            "Claude Sonnet 5 <noreply@anthropic.com>",
            &id
        ));
        assert!(!is_agent_trailer("Ben Russell <x@y.z>", &id));
        let cfg = json!({"identity": {"names": ["N"], "login": "L"}, "chart": {"login": ""}});
        let m = identity_from_toml(&cfg);
        assert_eq!(m["names"], json!(["N"]));
        assert_eq!(m["login"], json!("L"));
    }

    #[test]
    fn weeks() {
        let t = Date::new(2026, 12, 13).unwrap(); // a Sunday
        assert_eq!(week_start(t), Date::new(2026, 12, 7).unwrap());
        let w = week_starts(t, 3);
        assert_eq!(w[0], Date::new(2026, 11, 23).unwrap());
        assert_eq!(w[2], Date::new(2026, 12, 7).unwrap());
    }

    #[test]
    fn language() {
        assert_eq!(
            main_language(&json!({"Markdown": 900, "Rust": 10, "Python": 10})).as_deref(),
            Some("Python")
        );
        assert_eq!(
            main_language(&json!({"Markdown": 9, "JSON": 9})).as_deref(),
            Some("JSON")
        );
        assert_eq!(main_language(&json!({})), None);
        assert_eq!(main_language(&Value::Null), None);
    }
}
