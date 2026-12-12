//! The README generator (port of `scripts/render_readme.py`): fills the build-written blocks of README.md from
//! chart.toml and stats.json. Idempotent, byte-for-byte equal to the Python.

use crate::alts;
use crate::date::Date;
use crate::pyv::*;
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

pub const SHEETS: [&str; 6] = [
    "hero",
    "soundings",
    "approaches",
    "log",
    "instruments",
    "footer",
];
pub const ALT_MAX_WORDS: usize = 25;
pub const NOTICES_ON_PAGE: usize = 4;

const SOURCES: [(&str, &str); 5] = [
    (
        "(max-width: {bp}px) and (prefers-color-scheme: dark)",
        "phone-night",
    ),
    ("(max-width: {bp}px)", "phone-day"),
    (
        "(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)",
        "still-night",
    ),
    ("(prefers-reduced-motion: reduce)", "still-day"),
    ("(prefers-color-scheme: dark)", "night"),
];
const HERO_SOURCES: [(&str, &str); 2] = [
    (
        "(max-width: {bp}px) and (prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)",
        "phone-still-night",
    ),
    (
        "(max-width: {bp}px) and (prefers-reduced-motion: reduce)",
        "phone-still-day",
    ),
];

const LICENSE_LINE: &str = "<sub>**License** Code MIT; images and text CC BY 4.0; fonts under their own licenses in \
[`scripts/fonts/`](scripts/fonts/). To make your own, fork the repository, fill in `chart.toml` \
and run the workflow; the images are regenerated from your repositories · how it's built → \
[DESIGN.md](DESIGN.md)</sub>";

const NBSP: &str = "\u{00a0}";

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap()
}

// ------------------------------------------------------------------ formatting

pub fn fmt_n(v: &Value) -> String {
    match int_of(v) {
        Ok(n) => group_thousands(n),
        Err(PyErr::Value(_)) => to_str(v),
        Err(PyErr::Other(_)) => to_str(v), // TypeError (None, lists): `except (TypeError, ValueError)`
    }
}

pub fn fmt_n_i(n: i128) -> String {
    group_thousands(n)
}

static DATE_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^([0-9]{4})-([0-9]{2})(?:-([0-9]{2}))?"));
static TIME_RE: LazyLock<Regex> = LazyLock::new(|| re(r"T([0-9]{2}):([0-9]{2})"));

/// `fmt_date(s, month_only)`: `'2026-10-07T06:34:12Z'` -> `7 Oct 2026`; `'2024-10'` -> `Oct 2024`.
pub fn fmt_date(s: &Value, month_only: bool) -> String {
    if !truthy(s) {
        return String::new();
    }
    let s = to_str(s);
    fmt_date_str(&s, month_only)
}

pub fn fmt_date_str(s: &str, month_only: bool) -> String {
    let Some(m) = DATE_RE.captures(s) else {
        return s.to_string();
    };
    let y: i32 = m[1].parse().unwrap();
    let mo: u32 = m[2].parse().unwrap();
    let d = m.get(3).map(|x| x.as_str());
    let day: u32 = d.map(|x| x.parse().unwrap()).unwrap_or(1);
    let Some(date) = Date::new(y, mo, day) else {
        return s.to_string();
    };
    if month_only || d.is_none() {
        return date.b_y();
    }
    format!("{} {}", date.d, date.b_y())
}

pub fn fmt_time(s: &Value) -> String {
    let t = if truthy(s) { to_str(s) } else { String::new() };
    match TIME_RE.captures(&t) {
        Some(m) => format!("{}:{} UTC", &m[1], &m[2]),
        None => String::new(),
    }
}

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// Every inline `n:key` the README may print (insertion order matters only for lookup).
pub fn figures(stats: &Value, cfg: &Value) -> PyResult<Map<String, Value>> {
    let repos = get(stats, "repos");
    let repo_count: Value = {
        let rc = get(stats, "repo_count");
        if truthy(rc) {
            rc.clone()
        } else {
            let alt: Value = if repos.is_array() {
                Value::from(repos.as_array().unwrap().len())
            } else {
                repos.clone()
            };
            if truthy(&alt) { alt } else { Value::from(0) }
        }
    };
    let mut commits = get(stats, "commits").clone();
    if commits.is_object() {
        let a = get(&commits, "authored").clone();
        commits = if truthy(&a) {
            a
        } else {
            let c = get(&commits, "contributions").clone();
            if truthy(&c) { c } else { Value::from(0) }
        };
    }
    let since = {
        let v = get(stats, "account_since");
        if truthy(v) {
            v.clone()
        } else {
            let w = get(stats, "since");
            if truthy(w) { w.clone() } else { s("") }
        }
    };
    let taken: Value = {
        let t = get(stats, "taken");
        if truthy(t) {
            t.clone()
        } else {
            let u = get(stats, "updated");
            if truthy(u) {
                u.clone()
            } else {
                let ua = get(stats, "updated_at");
                let ua = if truthy(ua) {
                    to_str(ua)
                } else {
                    String::new()
                };
                s(&char_slice(&ua, 0, 10))
            }
        }
    };
    let edition_v = get(stats, "edition");
    let edition = if truthy(edition_v) {
        edition_v.clone()
    } else {
        Value::Object(Map::new())
    };
    sget(&edition, "version")?; // `edition.get(...)` on a non-dict is an AttributeError
    let mut notices = if has(cfg, "notices") {
        as_seq(get(cfg, "notices"))?.len()
    } else {
        0
    };
    if has(stats, "notices") {
        for n in as_seq(get(stats, "notices"))? {
            if sget(&n, "source")? != &s("toml") {
                notices += 1;
            }
        }
    }
    let or0 = |v: &Value| if truthy(v) { v.clone() } else { Value::from(0) };
    let first_truthy = |vals: &[&Value]| -> Value {
        for v in vals {
            if truthy(v) {
                return (*v).clone();
            }
        }
        vals.last().map(|v| (*v).clone()).unwrap_or(Value::Null)
    };
    let ver = get(&edition, "version");
    let edition_version = if truthy(ver) {
        to_str(ver)
    } else {
        String::new()
    };
    let account_since = if re(r"^[0-9]{4}-").is_match(&to_str(&since)) {
        fmt_date(&since, true)
    } else {
        to_str(&since)
    };
    let upd = get(stats, "updated_at");
    let mut f = Map::new();
    f.insert("commits".into(), s(&fmt_n(&or0(&commits))));
    let all_hands = first_truthy(&[get(stats, "all_hands"), get(stats, "commits_surveyed")]);
    f.insert("all_hands".into(), s(&fmt_n(&or0(&all_hands))));
    f.insert(
        "calendar_total".into(),
        s(&fmt_n(&or0(get(stats, "calendar_total")))),
    );
    f.insert("repo_count".into(), s(&to_str(&repo_count)));
    f.insert("chart_no".into(), s(&to_str(&repo_count)));
    f.insert("followers".into(), s(&fmt_n(&or0(get(stats, "followers")))));
    f.insert("stars".into(), s(&fmt_n(&or0(get(stats, "stars")))));
    f.insert("account_since".into(), s(&account_since));
    f.insert("taken".into(), s(&fmt_date(&taken, false)));
    f.insert("taken_time".into(), s(&fmt_time(upd)));
    f.insert(
        "updated_at".into(),
        s(&to_str(if truthy(upd) { upd } else { &taken })),
    );
    f.insert("edition_version".into(), s(&edition_version));
    f.insert(
        "edition_date".into(),
        s(&fmt_date(get(&edition, "date"), false)),
    );
    let proj = get(&edition, "project");
    f.insert(
        "edition_project".into(),
        s(&if truthy(proj) {
            to_str(proj)
        } else {
            String::new()
        }),
    );
    f.insert("notices_n".into(), s(&notices.to_string()));
    f.insert("name".into(), s("Ben Russell"));
    f.insert(
        "login".into(),
        s(&to_str(&or_default(get(get(cfg, "chart"), "login"), ""))),
    );
    f.insert(
        "release".into(),
        s(&to_str(&or_default(get(get(cfg, "chart"), "release"), ""))),
    );
    f.insert("edition".into(), s(&edition_version));
    Ok(f)
}

/// `d.get(key, default)` where a present-but-null value is kept: here `get` returns Null for both, which only
/// matters for `cfg.get("chart", {}).get("login", "")` where a null login is not expected.
fn or_default(v: &Value, default: &str) -> Value {
    if v.is_null() { s(default) } else { v.clone() }
}

// ------------------------------------------------------------------ pieces

/// `str.format(bp=...)` for the media strings (only `{bp}` appears).
fn media(m: &str, bp: &str) -> String {
    m.replace("{bp}", bp)
}

pub fn picture(sheet: &str, cfg: &Value, alt: &str) -> PyResult<String> {
    let chart = get(cfg, "chart");
    let base_url = idx(chart, "base_url")?;
    let base = format!("{}/", to_str(base_url).trim_end_matches('/'));
    let bp_v = get(chart, "breakpoint_px");
    let bp = if has(chart, "breakpoint_px") {
        to_str(bp_v)
    } else {
        "767".into()
    };
    let mut srcs: Vec<(&str, &str)> = Vec::new();
    if sheet == "hero" {
        srcs.extend(HERO_SOURCES);
    }
    srcs.extend(SOURCES);
    let mut lines = vec!["<picture>".to_string()];
    for (m, ed) in srcs {
        lines.push(format!(
            "<source media=\"{}\" srcset=\"{base}{sheet}-{ed}.svg\">",
            media(m, &bp)
        ));
    }
    let alt_attr = alt.replace('&', "&amp;").replace('"', "&quot;");
    lines.push(format!(
        "<img src=\"{base}{sheet}-day.svg\" width=\"100%\" alt=\"{alt_attr}\">"
    ));
    lines.push("</picture>".into());
    Ok(lines.join("\n"))
}

/// `format(value, spec)` for a string value: `[[fill]align][0][width][.precision][s]`.
fn format_str_spec(val: &str, spec: &str) -> PyResult<String> {
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0;
    let (mut fill, mut align) = (' ', None::<char>);
    if chars.len() >= 2 && "<>=^".contains(chars[1]) {
        fill = chars[0];
        align = Some(chars[1]);
        i = 2;
    } else if !chars.is_empty() && "<>=^".contains(chars[0]) {
        align = Some(chars[0]);
        i = 1;
    }
    if matches!(chars.get(i), Some('+' | '-' | ' ')) {
        return Err(PyErr::value("Sign not allowed in string format specifier"));
    }
    if chars.get(i) == Some(&'#') {
        return Err(PyErr::value(
            "Alternate form (#) not allowed in string format specifier",
        ));
    }
    if chars.get(i) == Some(&'0') {
        if align.is_none() {
            fill = '0';
            align = Some('<');
        }
        i += 1;
    }
    let mut width = String::new();
    while chars.get(i).is_some_and(|c| c.is_ascii_digit()) {
        width.push(chars[i]);
        i += 1;
    }
    if matches!(chars.get(i), Some(',' | '_')) {
        return Err(PyErr::value("Cannot specify ',' with 's'."));
    }
    let mut prec: Option<usize> = None;
    if chars.get(i) == Some(&'.') {
        i += 1;
        let mut p = String::new();
        while chars.get(i).is_some_and(|c| c.is_ascii_digit()) {
            p.push(chars[i]);
            i += 1;
        }
        if p.is_empty() {
            return Err(PyErr::value("Format specifier missing precision"));
        }
        prec = Some(p.parse().unwrap());
    }
    if chars.get(i) == Some(&'s') {
        i += 1;
    }
    if i != chars.len() {
        return Err(PyErr::value("Invalid format specifier"));
    }
    if align == Some('=') {
        return Err(PyErr::value(
            "'=' alignment not allowed in string format specifier",
        ));
    }
    let mut v: Vec<char> = val.chars().collect();
    if let Some(p) = prec {
        v.truncate(p);
    }
    let width: usize = if width.is_empty() {
        0
    } else {
        width.parse().unwrap()
    };
    let pad = width.saturating_sub(v.len());
    let s: String = v.iter().collect();
    Ok(match align.unwrap_or('<') {
        '>' => format!("{}{s}", fill.to_string().repeat(pad)),
        '^' => format!(
            "{}{s}{}",
            fill.to_string().repeat(pad / 2),
            fill.to_string().repeat(pad - pad / 2)
        ),
        _ => format!("{s}{}", fill.to_string().repeat(pad)),
    })
}

/// `str.format_map(_Safe(figs))`: `{key}` is filled, unknown keys stay as written, `{{`/`}}` escape; `!r`/`!s`
/// conversions and string format specs apply to the (possibly `{key}`-shaped) text.
pub fn format_map(tmpl: &str, figs: &Map<String, Value>) -> PyResult<String> {
    let mut out = String::new();
    let chars: Vec<char> = tmpl.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            if chars.get(i + 1) == Some(&'{') {
                out.push('{');
                i += 2;
                continue;
            }
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '}' {
                if chars[j] == '{' {
                    return Err(PyErr::value("unsupported nested replacement field"));
                }
                j += 1;
            }
            if j >= chars.len() {
                return Err(PyErr::value("expected '}' before end of string"));
            }
            let field: String = chars[i + 1..j].iter().collect();
            let (head, spec) = match field.split_once(':') {
                Some((h, s)) => (h.to_string(), Some(s.to_string())),
                None => (field.clone(), None),
            };
            let (name, conv) = match head.split_once('!') {
                Some((n, c)) => (n.to_string(), Some(c.to_string())),
                None => (head.clone(), None),
            };
            if name.contains(['.', '[']) {
                return Err(PyErr::other(format!(
                    "unsupported replacement field {{{field}}}"
                )));
            }
            let mut text = match figs.get(&name) {
                Some(v) => to_str(v),
                None => format!("{{{name}}}"),
            };
            match conv.as_deref() {
                None | Some("s") => {}
                Some("r") => text = repr(&Value::String(text)),
                Some(other) => {
                    return Err(PyErr::value(format!(
                        "Unknown conversion specifier {other}"
                    )));
                }
            }
            if let Some(spec) = spec {
                text = format_str_spec(&text, &spec)?;
            }
            out.push_str(&text);
            i = j + 1;
        } else if c == '}' {
            if chars.get(i + 1) == Some(&'}') {
                out.push('}');
                i += 2;
            } else {
                return Err(PyErr::value("Single '}' encountered in format string"));
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    Ok(out)
}

pub struct Env<'a> {
    /// Directory the README lives in (license and log lede look here).
    pub root: &'a Path,
    /// Repository root (where the sheets look for `assets/log.json`).
    pub repo_root: &'a Path,
}

pub fn alt_for(
    sheet: &str,
    stats: &Value,
    cfg: &Value,
    figs: &Map<String, Value>,
    use_sheets: bool,
    env: &Env,
) -> PyResult<String> {
    if use_sheets && let Some(Ok(text)) = alts::alt(sheet, stats, cfg, env.repo_root) {
        let t = strip(&text).to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    let tmpl = to_str(get(get(cfg, "alt"), sheet));
    let tmpl = if get(get(cfg, "alt"), sheet).is_null() {
        String::new()
    } else {
        tmpl
    };
    Ok(strip(&format_map(&tmpl, figs)?).to_string())
}

pub fn position_block(cfg: &Value) -> String {
    let t = get(get(cfg, "position"), "text");
    let text = if truthy(t) {
        strip(&to_str(t)).to_string()
    } else {
        String::new()
    };
    if text.is_empty() {
        String::new()
    } else {
        format!("<i>{text}</i><br>")
    }
}

pub fn contact_block(cfg: &Value) -> PyResult<String> {
    let c = get(cfg, "contact");
    let mut links = Vec::new();
    if truthy(get(c, "linkedin")) {
        links.push(format!(
            "<a href=\"{}\">LinkedIn</a>",
            to_str(get(c, "linkedin"))
        ));
    }
    if truthy(get(c, "resume")) {
        links.push(format!(
            "<a href=\"{}\">Résumé</a>",
            to_str(get(c, "resume"))
        ));
    }
    Ok(links.join("\n  &nbsp;·&nbsp;\n  "))
}

pub fn notices_block(cfg: &Value, limit: usize) -> PyResult<String> {
    let mut hand: Vec<&Value> = list(get(cfg, "notices")).iter().collect();
    // sorted(..., key=lambda x: x.get("n", 0))
    let key = |x: &Value| -> PyResult<f64> {
        if has(x, "n") {
            as_f64(get(x, "n")).ok_or_else(|| PyErr::other("TypeError: '<' not supported"))
        } else {
            Ok(0.0)
        }
    };
    let mut keyed: Vec<(f64, &Value)> = Vec::new();
    for x in hand.drain(..) {
        keyed.push((key(x)?, x));
    }
    keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows = Vec::new();
    for (i, (_, nt)) in keyed.into_iter().take(limit).enumerate() {
        let body = if truthy(get(nt, "body")) {
            format!(" {}", to_str(get(nt, "body")))
        } else {
            String::new()
        };
        let cite = if truthy(get(nt, "cite")) {
            format!(" *{}*", to_str(get(nt, "cite")))
        } else {
            String::new()
        };
        let n = if has(nt, "n") {
            to_str(get(nt, "n"))
        } else {
            (i + 1).to_string()
        };
        rows.push(format!(
            "{n}. **{}**{body}{cite}",
            to_str(idx(nt, "title")?)
        ));
    }
    Ok(rows.join("\n"))
}

// ------------------------------------------------------------------ D4: the facts line under a flagship

pub fn repo_of(stats: &Value, name: &str) -> PyResult<Option<Value>> {
    let repos_v = get(stats, "repos");
    let repos = if truthy(repos_v) {
        as_seq(repos_v)?
    } else {
        vec![]
    };
    for r in &repos {
        if r.is_object() {
            let named = get(r, "name") == &s(name);
            let al = get(r, "aliases");
            let aliased = if truthy(al) {
                as_seq(al)?.iter().any(|a| a == &s(name))
            } else {
                false
            };
            if named || aliased {
                return Ok(Some(r.clone()));
            }
        }
    }
    Ok(None)
}

fn count_of(v: &Value) -> Option<i128> {
    match v {
        Value::Bool(_) | Value::Null => None,
        Value::Number(_) if is_int(v) => int_of(v).ok(),
        Value::Array(a) => Some(a.len() as i128),
        Value::Object(_) => {
            for k in ["count", "files", "n", "total"] {
                if is_int(get(v, k)) {
                    return int_of(get(v, k)).ok();
                }
            }
            None
        }
        _ => None,
    }
}

pub fn plural(n: i128, one: &str) -> String {
    format!(
        "{} {}",
        fmt_n_i(n),
        if n == 1 {
            one.to_string()
        } else {
            format!("{one}s")
        }
    )
}

pub fn fmt_k(n: i128) -> String {
    if n >= 1_000_000 {
        let t = format!("{:.1}", n as f64 / 1_000_000.0);
        let t = t.trim_end_matches('0').trim_end_matches('.');
        return format!("{t}M");
    }
    if n >= 1000 {
        return format!("{}k", round_half_even(n as f64 / 1000.0));
    }
    n.to_string()
}

static HELPER_CRATE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)[_-](derive|macros)$"));
static DEP_SEP: LazyLock<Regex> = LazyLock::new(|| re(r"[-_.]+"));

fn ci_word(c: &str) -> Option<&'static str> {
    Some(match c {
        "success" => "passed",
        "failure" => "failed",
        "cancelled" => "cancelled",
        "timed_out" => "timed out",
        "skipped" => "skipped",
        "neutral" => "passed",
        "action_required" => "needs attention",
        _ => return None,
    })
}

fn dep_key(name: &str) -> String {
    DEP_SEP.replace_all(name, "-").to_lowercase()
}

pub fn in_manifest(name: &str, deps: &[String]) -> bool {
    let keys: BTreeSet<String> = deps.iter().map(|d| dep_key(d)).collect();
    keys.contains(&dep_key(name)) || keys.contains(&format!("{}-binary", dep_key(name)))
}

fn built_on(r: &Value, cfg: Option<&Value>, names: &[&str]) -> Vec<String> {
    let mut man = get(r, "manifest").clone();
    if man.is_object() {
        let d = get(&man, "deps");
        let n = get(&man, "names");
        let t = get(&man, "top");
        man = if truthy(d) {
            d.clone()
        } else if truthy(n) {
            n.clone()
        } else {
            t.clone()
        };
    }
    let deps: Vec<String> = match &man {
        Value::Array(a) => a
            .iter()
            .filter(|d| truthy(d))
            .map(|d| {
                if d.is_object() {
                    to_str(get(d, "name"))
                } else {
                    to_str(d)
                }
            })
            .collect(),
        _ => vec![],
    };
    if deps.is_empty() {
        return vec![];
    }
    let facts = cfg.map(|c| get(c, "facts")).filter(|f| truthy(f));
    let lists = facts.map(|f| get(f, "built_on")).filter(|l| truthy(l));
    let rname = get(r, "name");
    let mut keys: Vec<Value> = vec![rname.clone()];
    keys.extend(names.iter().map(|n| s(n)));
    keys.extend(list(get(r, "aliases")).iter().cloned());
    if let Some(lists) = lists {
        for key in &keys {
            if truthy(key)
                && let Some(l) = get(lists, &to_str(key)).as_array()
            {
                return l
                    .iter()
                    .map(to_str)
                    .filter(|n| in_manifest(n, &deps))
                    .take(5)
                    .collect();
            }
        }
    }
    deps.into_iter()
        .filter(|n| !HELPER_CRATE.is_match(n))
        .take(5)
        .collect()
}

pub fn facts_block(stats: &Value, name: &str, cfg: Option<&Value>) -> PyResult<String> {
    let Some(r) = repo_of(stats, name)? else {
        return Ok(String::new());
    };
    let r = &r;
    let mut parts: Vec<String> = Vec::new();
    let deps = built_on(r, cfg, &[name]);
    if !deps.is_empty() {
        parts.push(format!("Built on {}", deps.join(", ")));
    }
    let tests = get(r, "test_functions");
    if is_int(tests) {
        parts.push(plural(int_of(tests).unwrap(), "test"));
    }
    let mut ci = get(r, "ci").clone();
    if let Value::String(_) = ci {
        let mut m = Map::new();
        m.insert("conclusion".into(), ci.clone());
        ci = Value::Object(m);
    }
    if ci.is_object() && truthy(get(&ci, "conclusion")) {
        let concl = to_str(get(&ci, "conclusion"));
        let lower = concl.to_lowercase();
        let word = ci_word(&lower)
            .map(String::from)
            .unwrap_or_else(|| concl.replace('_', " "));
        let when_v = ["date", "at", "run_at", "updated_at"]
            .iter()
            .map(|k| get(&ci, k))
            .find(|v| truthy(v))
            .cloned()
            .unwrap_or(Value::Null);
        let when = fmt_date(&when_v, false);
        let mut item = format!("CI {word}");
        if !when.is_empty() {
            item.push(' ');
            item.push_str(&when);
        }
        parts.push(
            item + if truthy(get(&ci, "stale")) {
                " (last known run)"
            } else {
                ""
            },
        );
    } else if let Some(wf) = count_of(get(r, "workflows")).filter(|n| *n != 0) {
        parts.push(plural(wf, "CI workflow"));
    }
    let mut lines = get(r, "lines").clone();
    if lines.is_object() && get(&lines, "by_language").is_object() {
        lines = get(&lines, "by_language").clone();
    }
    if lines.is_object() {
        let mut langs: Vec<(&String, i128)> = Vec::new();
        for (k, v) in items(&lines) {
            if is_int(v) && int_of(v).unwrap() > 0 && k != "total" && k != "all" {
                langs.push((k, int_of(v).unwrap()));
            }
        }
        let main = get(r, "main_language");
        let lang: Option<(&String, i128)> = match main {
            Value::String(m) if langs.iter().any(|(k, _)| *k == m) => {
                langs.iter().find(|(k, _)| *k == m).copied()
            }
            _ => {
                let mut best: Option<(&String, i128)> = None;
                for (k, v) in &langs {
                    if best.is_none_or(|(_, bv)| *v > bv) {
                        best = Some((k, *v));
                    }
                }
                best
            }
        };
        if let Some((k, v)) = lang {
            parts.push(format!("{} lines of {}", fmt_k(v), k));
        }
    }
    let last = fmt_date(get(r, "last_ns"), false);
    if !last.is_empty() {
        parts.push(format!("last commit {last}"));
    }
    Ok(if parts.is_empty() {
        String::new()
    } else {
        format!(
            "*{}*",
            parts
                .iter()
                .map(|p| p.replace('*', "\\*"))
                .collect::<Vec<_>>()
                .join(" · ")
        )
    })
}

static FACTS_RE: LazyLock<Regex> = LazyLock::new(|| re(r"<!--\s*facts:([\w.-]+):start\b"));

pub fn facts_repos(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in FACTS_RE.captures_iter(text) {
        let n = c[1].to_string();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

// ------------------------------------------------------------------ D5: the provenance line

pub fn fmt_days(dates: &[Value]) -> PyResult<String> {
    let rx = re(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})");
    let mut days: Vec<Date> = Vec::new();
    for d in dates {
        let dv: Value = if d.is_object() {
            let a = get(d, "date");
            if truthy(a) {
                a.clone()
            } else {
                get(d, "d").clone()
            }
        } else {
            d.clone()
        };
        let t = if truthy(&dv) {
            to_str(&dv)
        } else {
            String::new()
        };
        if let Some(m) = rx.captures(&t) {
            let dt = Date::new(
                m[1].parse().unwrap(),
                m[2].parse().unwrap(),
                m[3].parse().unwrap(),
            )
            .ok_or_else(|| PyErr::value("day is out of range for month"))?;
            days.push(dt);
        }
    }
    days.sort();
    days.dedup();
    let mut months: Vec<((i32, u32), Vec<String>)> = Vec::new();
    let mut i = 0;
    while i < days.len() {
        let mut j = i;
        while j + 1 < days.len()
            && days[j + 1].ordinal() == days[j].ordinal() + 1
            && days[j + 1].m == days[j].m
        {
            j += 1;
        }
        let run = if j > i {
            format!("{}–{}", days[i].d, days[j].d)
        } else {
            days[i].d.to_string()
        };
        let key = (days[i].y, days[i].m);
        match months.iter_mut().find(|(k, _)| *k == key) {
            Some((_, runs)) => runs.push(run),
            None => months.push((key, vec![run])),
        }
        i = j + 1;
    }
    let mut out = Vec::new();
    for ((y, mo), runs) in months {
        let label = Date { y, m: mo, d: 1 }.b_y();
        let joined = if runs.len() == 1 {
            runs[0].clone()
        } else {
            format!(
                "{} and {}",
                runs[..runs.len() - 1].join(", "),
                runs[runs.len() - 1]
            )
        };
        out.push(format!("{joined} {label}"));
    }
    Ok(out.join(", "))
}

pub fn sweep_dates(stats: &Value) -> Vec<Value> {
    if let Some(a) = get(stats, "sweep_dates").as_array() {
        return a.clone();
    }
    if let Some(sw) = get(stats, "sweeps").as_array() {
        return sw
            .iter()
            .map(|x| {
                if x.is_object() {
                    get(x, "date").clone()
                } else {
                    x.clone()
                }
            })
            .collect();
    }
    vec![]
}

pub fn agent_short(name: &Value) -> String {
    static BOT: LazyLock<Regex> = LazyLock::new(|| re(r"\[bot\](\n?)\z"));
    let raw = to_str(name);
    let n = strip(&BOT.replace(&raw, "$1")).to_string();
    match n.as_str() {
        "google-labs-jules" => return "jules".into(),
        "copilot-swe-agent" => return "Copilot".into(),
        "devin-ai-integration" => return "Devin".into(),
        _ => {}
    }
    if n.to_lowercase().starts_with("claude") {
        split_ws(&n)
            .first()
            .map(|s| s.to_string())
            .unwrap_or_default()
    } else {
        n
    }
}

fn share_pct(v: &Value) -> Option<String> {
    if !is_num(v) {
        return None;
    }
    let f = as_f64(v)?;
    let pct = if f <= 1.0 { f * 100.0 } else { f };
    if 0.0 < pct && pct < 0.5 {
        return Some("under 1".into());
    }
    Some(((pct + 0.5).trunc() as i128).to_string())
}

pub fn agent_clause(stats: &Value) -> String {
    let cot = get(stats, "coauthored_total");
    let pct = share_pct(get(cot, "agent_share"));
    let mut first = String::new();
    match pct.as_deref() {
        Some("0") => first = "none of my commits carry an AI co-author trailer".into(),
        Some(p) => first = format!("{p}{NBSP}% of my commits carry an AI co-author trailer"),
        None => {}
    }
    let aa = get(stats, "agent_authored");
    let total = get(aa, "total");
    let mut second = String::new();
    if is_int(total) && int_of(total).unwrap() > 0 {
        let raw = get(aa, "names");
        let ranked: Vec<Value> = match raw {
            Value::Object(o) => {
                let mut ks: Vec<(&String, f64)> = o
                    .iter()
                    .map(|(k, v)| (k, if is_num(v) { -as_f64(v).unwrap() } else { 0.0 }))
                    .collect();
                ks.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                ks.into_iter()
                    .map(|(k, _)| Value::String(k.clone()))
                    .collect()
            }
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        let mut names: Vec<String> = Vec::new();
        for n in ranked.iter().filter(|n| truthy(n)) {
            let sname = agent_short(n);
            if !names.contains(&sname) {
                names.push(sname);
            }
        }
        let who = if names.is_empty() {
            String::new()
        } else {
            format!(" ({})", names.join(", "))
        };
        let total_i = int_of(total).unwrap();
        let n = fmt_n_i(total_i);
        second = if total_i == 1 {
            format!(
                "{} written by a coding agent{who} and is not counted as mine",
                if first.is_empty() {
                    "1 commit was"
                } else {
                    "1 more was"
                }
            )
        } else {
            format!(
                "{n} {} were written by coding agents{who} and are not counted as mine",
                if first.is_empty() { "commits" } else { "more" }
            )
        };
    }
    [first, second]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn survey_block(stats: &Value, figs: &Map<String, Value>) -> PyResult<String> {
    let prov = get(stats, "provenance");
    let prov = if prov.is_object() { prov } else { &Value::Null };
    let mut parts: Vec<String> = Vec::new();
    let when = figs.get("taken").map(to_str).unwrap_or_default();
    let rc = get(stats, "repo_count");
    let repo_count: Value = if truthy(rc) {
        rc.clone()
    } else if let Some(a) = get(stats, "repos").as_array() {
        Value::from(a.len())
    } else {
        Value::from(0)
    };
    let mut lead = format!(
        "Measured{}",
        if when.is_empty() {
            String::new()
        } else {
            format!(" {when}")
        }
    );
    if truthy(&repo_count) {
        lead.push_str(&format!(
            " from clones of {} public repositories, my commits on their default branches",
            to_str(&repo_count)
        ));
        let dates = fmt_days(&sweep_dates(stats))?;
        if !dates.is_empty() {
            lead.push_str(&format!("; bulk-edit days ({dates}, when one change touched most repositories) are left out of the chart"));
        }
    }
    if lead != "Measured" {
        parts.push(lead);
    }
    if get(prov, "mode") == &s("cache-failed") {
        let failed = fmt_date(get(prov, "failed_at"), false);
        parts.push(format!(
            "the last run failed{}; these figures are from the run before",
            if failed.is_empty() {
                String::new()
            } else {
                format!(" on {failed}")
            }
        ));
    }
    let agents = agent_clause(stats);
    if !agents.is_empty() {
        parts.push(agents);
    }
    if parts.is_empty() {
        return Ok(String::new());
    }
    parts.push("regenerated weekly".into());
    Ok(format!("<sub>{}.</sub>", parts.join(" · ")))
}

pub fn license_block(root: &Path) -> String {
    let have = ["LICENSE", "LICENSE-ASSETS.md", "chart.toml"]
        .iter()
        .all(|f| root.join(f).exists());
    if have {
        LICENSE_LINE.to_string()
    } else {
        String::new()
    }
}

// ------------------------------------------------------------------ markers

fn block_re(name: &str) -> Regex {
    let esc = regex::escape(name);
    re(&format!(
        r"(?s)(<!--\s*{esc}:start\b[^>]*-->)(.*?)(<!--\s*{esc}:end\s*-->)"
    ))
}

pub fn fill_block(text: &str, name: &str, content: &str) -> (String, bool) {
    let pat = block_re(name);
    if !pat.is_match(text) {
        return (text.to_string(), false);
    }
    let body = if content.is_empty() {
        "\n".to_string()
    } else {
        format!("\n{content}\n")
    };
    let out = pat.replacen(text, 1, |m: &Captures| {
        format!("{}{}{}", &m[1], body, &m[3])
    });
    (out.into_owned(), true)
}

pub fn fill_inline(text: &str, key: &str, value: &str) -> (String, usize) {
    let pat = re(&format!(
        r"(?s)(<!--\s*n:{}\s*-->)(.*?)(<!--\s*/n\s*-->)",
        regex::escape(key)
    ));
    let mut count = 0;
    let out = pat.replace_all(text, |m: &Captures| {
        count += 1;
        format!("{}{}{}", &m[1], value, &m[3])
    });
    (out.into_owned(), count)
}

pub fn inline_keys(text: &str) -> Vec<String> {
    let rx = re(r"<!--\s*n:([\w.-]+)\s*-->");
    rx.captures_iter(text)
        .map(|c| c[1].to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub fn migrate_pictures(text: &str) -> String {
    static PIC: LazyLock<Regex> = LazyLock::new(|| re(r"(?ms)^<picture>.*?</picture>"));
    let mut out = String::new();
    let mut last = 0;
    for m in PIC.find_iter(text) {
        out.push_str(&text[last..m.start()]);
        last = m.end();
        let block = m.as_str();
        let mut replaced = None;
        for sheet in SHEETS {
            let rx = re(&format!(
                r"/{}-(?:day|night|light|dark)[\w-]*\.svg",
                regex::escape(sheet)
            ));
            if rx.is_match(block) {
                let before: String = {
                    let pre = &text[..m.start()];
                    let n = pre.chars().count();
                    pre.chars().skip(n.saturating_sub(80)).collect()
                };
                replaced = Some(if before.contains(&format!("picture:{sheet}:start")) {
                    block.to_string()
                } else {
                    format!("<!-- picture:{sheet}:start -->\n{block}\n<!-- picture:{sheet}:end -->")
                });
                break;
            }
        }
        out.push_str(&replaced.unwrap_or_else(|| block.to_string()));
    }
    out.push_str(&text[last..]);
    out
}

pub fn page_sheets(text: &str) -> Vec<String> {
    let rx = re(r"<!--\s*picture:([\w-]+):start\b");
    let found: Vec<String> = rx.captures_iter(text).map(|c| c[1].to_string()).collect();
    let mut out: Vec<String> = SHEETS
        .iter()
        .filter(|sh| found.iter().any(|f| f == *sh))
        .map(|s| s.to_string())
        .collect();
    let mut seen: Vec<String> = Vec::new();
    for f in &found {
        if !seen.contains(f) {
            seen.push(f.clone());
        }
    }
    out.extend(seen.into_iter().filter(|f| !SHEETS.contains(&f.as_str())));
    out
}

// ------------------------------------------------------------------ main

pub fn render(
    readme: &str,
    cfg: &Value,
    stats: &Value,
    env: &Env,
    use_sheet_alts: bool,
    warnings: &mut Vec<String>,
) -> PyResult<String> {
    let figs = figures(stats, cfg)?;
    let mut text = migrate_pictures(readme);
    for sheet in page_sheets(&text) {
        let alt = alt_for(&sheet, stats, cfg, &figs, use_sheet_alts, env)?;
        let words = split_ws(&alt).len();
        if words > ALT_MAX_WORDS {
            warnings.push(format!(
                "alt for {sheet} is {words} words (> {ALT_MAX_WORDS})"
            ));
        }
        if split_ws(&alt)
            .first()
            .is_some_and(|w| w.to_lowercase() == "the")
        {
            warnings.push(format!("alt for {sheet} starts with 'The'"));
        }
        text = fill_block(
            &text,
            &format!("picture:{sheet}"),
            &picture(&sheet, cfg, &alt)?,
        )
        .0;
    }
    text = fill_block(&text, "position", &position_block(cfg)).0;
    text = fill_block(&text, "contact", &contact_block(cfg)?).0;
    text = fill_block(&text, "figures", "").0;
    text = fill_block(&text, "notices", &notices_block(cfg, NOTICES_ON_PAGE)?).0;
    text = fill_block(&text, "instruments", "").0;
    text = fill_block(&text, "survey", &survey_block(stats, &figs)?).0;
    for name in facts_repos(&text) {
        text = fill_block(
            &text,
            &format!("facts:{name}"),
            &facts_block(stats, &name, Some(cfg))?,
        )
        .0;
    }
    text = fill_block(&text, "license", &license_block(env.root)).0;
    text = fill_block(&text, "log_lede", "").0;
    for key in inline_keys(&text) {
        match figs.get(&key) {
            Some(v) => text = fill_inline(&text, &key, &to_str(v)).0,
            None => warnings.push(format!(
                "inline marker n:{key} has no figure; left as written"
            )),
        }
    }
    Ok(text)
}

pub fn load(cfg_path: &Path, stats_path: &Path) -> Result<(Value, Value), String> {
    let cfg_text =
        std::fs::read_to_string(cfg_path).map_err(|e| format!("{}: {e}", cfg_path.display()))?;
    let cfg: toml::Value =
        toml::from_str(&cfg_text).map_err(|e| format!("{}: {e}", cfg_path.display()))?;
    let cfg: Value = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    let stats_text = std::fs::read_to_string(stats_path)
        .map_err(|e| format!("{}: {e}", stats_path.display()))?;
    let stats: Value =
        serde_json::from_str(&stats_text).map_err(|e| format!("{}: {e}", stats_path.display()))?;
    Ok((cfg, stats))
}
