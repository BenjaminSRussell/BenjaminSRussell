//! Port of `scripts/data/releases.py`: Notices, dated corrections with provenance.
//!
//! Order of instruments: GitHub Releases on the flagship, then PyPI uploads, then profile-repo
//! commits whose subject starts `Notice:`. Hand-entered `[[notices]]` from chart.toml are kept.
//! Sorted by date, then source, then tag. The releases call goes through an injectable `_rest`
//! (`*_with`), so everything here is tested offline.

use super::github::{Rest, rest, rest_releases_with, truthy};
use super::{Commit, default_identity, is_ben};
use crate::pyv::{strip, to_str};
use chrono::DateTime;
use serde_json::{Map, Value, json};

pub const NOTICE_PREFIX: &str = "Notice:";

fn or_str(a: Option<&Value>, b: &str) -> Value {
    match a {
        Some(v) if truthy(Some(v)) => v.clone(),
        _ => Value::String(b.into()),
    }
}

/// `from_releases` over an injected `_rest`.
pub fn from_releases_with(
    rest: &mut Rest,
    owner: &str,
    repo: &str,
    token: Option<&str>,
) -> Option<Vec<Value>> {
    let rel = rest_releases_with(rest, owner, repo, token)?;
    let mut out = Vec::new();
    for r in rel.as_array().into_iter().flatten() {
        if truthy(r.get("draft")) {
            continue;
        }
        let date = [r.get("published_at"), r.get("created_at")]
            .into_iter()
            .flatten()
            .find(|v| truthy(Some(v)))
            .map(to_str)
            .unwrap_or_default();
        let date: String = date.chars().take(10).collect();
        let title = [r.get("name"), r.get("tag_name")]
            .into_iter()
            .flatten()
            .find(|v| truthy(Some(v)))
            .map(to_str)
            .unwrap_or_default();
        out.push(json!({
            "repo": repo,
            "tag": or_str(r.get("tag_name"), ""),
            "date": if date.is_empty() { Value::Null } else { Value::String(date) },
            "title": strip(&title),
            "url": or_str(r.get("html_url"), ""),
            "source": "release",
        }));
    }
    Some(out)
}

/// `from_releases(owner, repo, token)`: None when the API is unreachable (keep the cache);
/// empty when the repo has no releases.
pub fn from_releases(owner: &str, repo: &str, token: Option<&str>) -> Option<Vec<Value>> {
    from_releases_with(&mut rest, owner, repo, token)
}

/// `from_pypi(repo, ed)`: one notice per PyPI release upload.
pub fn from_pypi(repo: &str, ed: Option<&Value>) -> Vec<Value> {
    let Some(ed) = ed.filter(|e| truthy(Some(e))) else {
        return vec![];
    };
    let Some(ups) = ed.get("uploads").filter(|u| truthy(Some(u))) else {
        return vec![];
    };
    let project = to_str(ed.get("project").unwrap_or(&Value::Null));
    ups.as_array()
        .into_iter()
        .flatten()
        .map(|u| {
            let v = to_str(u.get("version").unwrap_or(&Value::Null));
            json!({
                "repo": repo,
                "tag": format!("v{v}"),
                "date": u.get("date").cloned().unwrap_or(Value::Null),
                "title": format!("{project} {v} on PyPI"),
                "url": format!("https://pypi.org/project/{project}/{v}/"),
                "source": "pypi",
            })
        })
        .collect()
}

/// The instant of a `%aI` author date, for sorting as Python sorts aware datetimes.
fn instant(c: &Commit) -> (i64, u32) {
    DateTime::parse_from_rfc3339(&c.when)
        .map(|t| (t.timestamp(), t.timestamp_subsec_nanos()))
        .unwrap_or((i64::MIN, 0))
}

fn iso(c: &Commit) -> String {
    let d = c.local_date();
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

/// `from_commits(repo, commits, identity, owner)`: Ben's `Notice:` commits, oldest first.
pub fn from_commits(
    repo: &str,
    commits: &[Commit],
    identity: Option<&Value>,
    owner: &str,
) -> Vec<Value> {
    let default = default_identity();
    let ident = identity.filter(|i| truthy(Some(i))).unwrap_or(&default);
    let mut sorted: Vec<&Commit> = commits.iter().collect();
    sorted.sort_by_key(|c| instant(c));
    sorted
        .into_iter()
        .filter(|c| c.subject.starts_with(NOTICE_PREFIX) && is_ben(&c.name, &c.email, ident))
        .map(|c| {
            json!({
                "repo": repo,
                "tag": c.sha.chars().take(7).collect::<String>(),
                "date": iso(c),
                "title": strip(&c.subject[NOTICE_PREFIX.len()..]),
                "url": format!("https://github.com/{owner}/{repo}/commit/{}", c.sha),
                "source": "commit",
            })
        })
        .collect()
}

/// `hand_notice(n)`: a chart.toml `[[notices]]` entry; `body`/`cite` are kept when set.
pub fn hand_notice(n: &Value) -> Value {
    let tag = match n.get("tag") {
        Some(t) if truthy(Some(t)) => to_str(t),
        _ => match n.get("n") {
            Some(x) if !x.is_null() => format!("N{}", to_str(x)),
            _ => String::new(),
        },
    };
    let mut out = Map::new();
    out.insert("repo".into(), or_str(n.get("repo"), ""));
    out.insert("tag".into(), Value::String(tag));
    out.insert(
        "date".into(),
        n.get("date")
            .filter(|v| truthy(Some(v)))
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert("title".into(), or_str(n.get("title"), ""));
    out.insert("url".into(), or_str(n.get("url"), ""));
    out.insert("source".into(), json!("hand"));
    for k in ["body", "cite"] {
        if let Some(v) = n.get(k).filter(|v| truthy(Some(v))) {
            out.insert(k.into(), v.clone());
        }
    }
    Value::Object(out)
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(v) => to_str(v),
        None => String::new(),
    }
}

/// `notices(...)` over an injected `_rest`.
#[allow(clippy::too_many_arguments)]
pub fn notices_with(
    rest: &mut Rest,
    flagship: &str,
    pypi_edition: Option<&Value>,
    profile_commits: &[Commit],
    hand: &[Value],
    token: Option<&str>,
    owner: &str,
    profile_repo: &str,
    identity: Option<&Value>,
    cached: Option<&[Value]>,
) -> Vec<Value> {
    let primary = match from_releases_with(rest, owner, flagship, token) {
        None => {
            // API down: keep yesterday's release/pypi notices
            let kept: Vec<Value> = cached
                .unwrap_or(&[])
                .iter()
                .filter(|n| {
                    matches!(
                        n.get("source").and_then(Value::as_str),
                        Some("release" | "pypi")
                    )
                })
                .cloned()
                .collect();
            if kept.is_empty() {
                from_pypi(flagship, pypi_edition)
            } else {
                kept
            }
        }
        Some(rel) if !rel.is_empty() => rel,
        Some(_) => from_pypi(flagship, pypi_edition),
    };
    let mut out: Vec<Value> = hand
        .iter()
        .filter(|n| n.is_object())
        .map(hand_notice)
        .collect();
    out.extend(primary);
    out.extend(from_commits(profile_repo, profile_commits, identity, owner));
    let mut seen = std::collections::HashSet::new();
    let mut uniq: Vec<Value> = Vec::new();
    for n in out {
        let k =
            |f: &str| serde_json::to_string(n.get(f).unwrap_or(&Value::Null)).unwrap_or_default();
        if seen.insert((k("repo"), k("tag"), k("source"))) {
            uniq.push(n);
        }
    }
    uniq.sort_by_cached_key(|n| {
        let date = n.get("date").filter(|v| truthy(Some(v)));
        (text(date), text(n.get("source")), text(n.get("tag")))
    });
    uniq
}

/// `notices(flagship, pypi_edition, profile_commits, hand, token, owner, profile_repo, identity, cached)`.
#[allow(clippy::too_many_arguments)]
pub fn notices(
    flagship: &str,
    pypi_edition: Option<&Value>,
    profile_commits: &[Commit],
    hand: &[Value],
    token: Option<&str>,
    owner: &str,
    profile_repo: &str,
    identity: Option<&Value>,
    cached: Option<&[Value]>,
) -> Vec<Value> {
    notices_with(
        &mut rest,
        flagship,
        pypi_edition,
        profile_commits,
        hand,
        token,
        owner,
        profile_repo,
        identity,
        cached,
    )
}
