//! Port of `scripts/data/github.py`: the second instrument (GraphQL metadata, the contribution
//! calendar, followers) and the repo-scoped REST fallbacks.
//!
//! Network I/O sits in two thin functions, [`http_get`] and [`http_post`]; everything else takes
//! the fetcher as an argument (`*_with` / `*_via`), so all parsing runs offline in the tests.
//! Where the Python raises these return `Err(message)`; where it returns `None` these return `None`.

use super::USER_AGENT;
use crate::date::Date;
use crate::pyv::{float_repr, repr};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::time::Duration;

pub const API: &str = "https://api.github.com";
/// `gql`'s urlopen timeout, seconds.
pub const GQL_TIMEOUT: u64 = 30;
/// `_rest`'s default timeout, seconds.
pub const REST_TIMEOUT: u64 = 20;

pub const QUERY_USER: &str = "
query($login: String!) {
  user(login: $login) {
    createdAt
    followers { totalCount }
    repositories(first: 100, ownerAffiliations: OWNER, isFork: false, privacy: PUBLIC) {
      totalCount
      nodes {
        name
        stargazerCount
        isArchived
        pushedAt
        createdAt
        defaultBranchRef { name }
        primaryLanguage { name }
        languages(first: 8, orderBy: {field: SIZE, direction: DESC}) { edges { size node { name } } }
      }
    }
  }
}";
pub const QUERY_WINDOW: &str = "
query($login: String!, $from: DateTime!, $to: DateTime!) {
  user(login: $login) {
    contributionsCollection(from: $from, to: $to) {
      totalCommitContributions
      totalIssueContributions
      totalPullRequestContributions
      totalPullRequestReviewContributions
      restrictedContributionsCount
      contributionCalendar { totalContributions weeks { contributionDays { contributionCount date } } }
      commitContributionsByRepository(maxRepositories: 100) {
        repository { name owner { login } isPrivate }
        contributions { totalCount }
      }
    }
  }
}";
pub const QUERY_YEAR: &str = "
query($login: String!, $from: DateTime!, $to: DateTime!) {
  user(login: $login) {
    contributionsCollection(from: $from, to: $to) { totalCommitContributions }
  }
}";

/// Request headers, in the Python dict's order.
pub type Headers = Vec<(String, String)>;
/// `gql(token, query, variables)`, injectable like the Python `gql=` argument.
pub type Gql<'a> = dyn FnMut(&str, &str, &Value) -> Result<Value, String> + 'a;
/// `_rest(path, token)`, injectable: the parsed JSON, or None on any failure.
pub type Rest<'a> = dyn FnMut(&str, Option<&str>) -> Option<Value> + 'a;
/// A GET: `(url, headers) -> body`.
pub type Get<'a> = dyn FnMut(&str, &Headers) -> Result<Vec<u8>, String> + 'a;
/// A POST: `(url, headers, body) -> body`.
pub type Post<'a> = dyn FnMut(&str, &Headers, &[u8]) -> Result<Vec<u8>, String> + 'a;

// ---------------------------------------------------------------- network (the only I/O)

fn agent(timeout: u64) -> ureq::Agent {
    // urllib's `timeout` is a per-operation socket timeout, as ureq's connect/read/write ones are;
    // urllib also honours the *_PROXY variables.
    let t = Duration::from_secs(timeout);
    ureq::AgentBuilder::new()
        .timeout_connect(t)
        .timeout_read(t)
        .timeout_write(t)
        .try_proxy_from_env(true)
        .user_agent(USER_AGENT)
        .build()
}

fn finish(r: Result<ureq::Response, ureq::Error>) -> Result<Vec<u8>, String> {
    match r {
        Ok(resp) => {
            let mut buf = Vec::new();
            resp.into_reader()
                .read_to_end(&mut buf)
                .map_err(|e| e.to_string())?;
            Ok(buf)
        }
        // urllib.error.HTTPError
        Err(ureq::Error::Status(code, resp)) => {
            Err(format!("HTTP Error {code}: {}", resp.status_text()))
        }
        // urllib.error.URLError, timeouts, OSError
        Err(ureq::Error::Transport(t)) => Err(format!("<urlopen error {t}>")),
    }
}

/// `urllib.request.urlopen(Request(url, headers=…), timeout=…).read()`.
pub fn http_get(url: &str, headers: &Headers, timeout: u64) -> Result<Vec<u8>, String> {
    let mut req = agent(timeout).get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    finish(req.call())
}

/// `urllib.request.urlopen(Request(url, data=…, headers=…), timeout=…).read()`.
pub fn http_post(
    url: &str,
    headers: &Headers,
    body: &[u8],
    timeout: u64,
) -> Result<Vec<u8>, String> {
    let mut req = agent(timeout).post(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    finish(req.send_bytes(body))
}

// ---------------------------------------------------------------- JSON helpers

/// `json.load(r)` on a response body (a UTF-8 BOM is allowed, as Python's detection allows it).
pub fn parse_json(body: &[u8]) -> Result<Value, String> {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    serde_json::from_slice(body).map_err(|e| format!("JSONDecodeError: {e}"))
}

fn write_compact(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => out.push_str(&i.to_string()),
            (_, Some(u), _) => out.push_str(&u.to_string()),
            (_, _, Some(f)) => out.push_str(&float_repr(f)),
            _ => out.push_str("NaN"),
        },
        Value::String(s) => {
            let enc = serde_json::to_string(s).unwrap_or_default();
            for c in enc.chars() {
                if c.is_ascii() {
                    out.push(c);
                } else {
                    let mut buf = [0u16; 2];
                    for u in c.encode_utf16(&mut buf) {
                        out.push_str(&format!("\\u{u:04x}"));
                    }
                }
            }
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_compact(x, out);
            }
            out.push(']');
        }
        Value::Object(o) => {
            out.push('{');
            for (i, (k, x)) in o.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_compact(&Value::String(k.clone()), out);
                out.push_str(": ");
                write_compact(x, out);
            }
            out.push('}');
        }
    }
}

/// `json.dumps(v)` with the defaults: `", "` / `": "` separators, `ensure_ascii=True`.
pub fn dumps_compact(v: &Value) -> String {
    let mut out = String::new();
    write_compact(v, &mut out);
    out
}

/// `d[k]`: a KeyError (or TypeError on a non-dict) as an error message.
pub(crate) fn key<'a>(d: &'a Value, k: &str) -> Result<&'a Value, String> {
    match d {
        Value::Object(o) => o.get(k).ok_or_else(|| format!("KeyError: '{k}'")),
        _ => Err(format!(
            "TypeError: {} is not subscriptable by '{k}'",
            repr(d)
        )),
    }
}

/// Python truthiness.
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    super::truthy(v)
}

/// `a or b` on an optional value.
pub(crate) fn or<'a>(a: Option<&'a Value>, b: &'a Value) -> &'a Value {
    match a {
        Some(v) if truthy(Some(v)) => v,
        _ => b,
    }
}

/// `(v or "")[:10] or None`.
pub(crate) fn first10(v: Option<&Value>) -> Result<Value, String> {
    match v {
        _ if !truthy(v) => Ok(Value::Null),
        Some(Value::String(s)) => Ok(Value::String(s.chars().take(10).collect())),
        Some(other) => Err(format!("TypeError: {} is not subscriptable", repr(other))),
        None => Ok(Value::Null),
    }
}

/// `int(v)` for the counts the API sends.
fn int(v: &Value) -> Result<i64, String> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .ok_or_else(|| format!("ValueError: {n}")),
        Value::Bool(b) => Ok(*b as i64),
        Value::String(s) => s
            .trim()
            .parse()
            .map_err(|_| format!("ValueError: invalid literal for int(): {}", repr(v))),
        _ => Err(format!("TypeError: int() argument {}", repr(v))),
    }
}

fn iso(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

fn list(v: &Value) -> Result<&Vec<Value>, String> {
    v.as_array()
        .ok_or_else(|| format!("TypeError: {} is not a list", repr(v)))
}

fn name_of(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| repr(v))
}

// ---------------------------------------------------------------- GraphQL

/// `_headers(token)`.
pub fn headers(token: Option<&str>) -> Headers {
    let mut h = vec![
        ("User-Agent".to_string(), USER_AGENT.to_string()),
        (
            "Accept".to_string(),
            "application/vnd.github+json".to_string(),
        ),
    ];
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        h.push(("Authorization".into(), format!("bearer {t}")));
    }
    h
}

/// The request `gql` sends: `(url, headers, body)`.
pub fn gql_request(token: &str, query: &str, variables: &Value) -> (String, Headers, Vec<u8>) {
    let mut h = headers(Some(token));
    h.push(("Content-Type".into(), "application/json".into()));
    let body = dumps_compact(&json!({"query": query, "variables": variables}));
    (format!("{API}/graphql"), h, body.into_bytes())
}

/// `gql` over an injected POST.
pub fn gql_via(
    token: &str,
    query: &str,
    variables: &Value,
    post: &mut Post,
) -> Result<Value, String> {
    let (url, h, body) = gql_request(token, query, variables);
    let out = parse_json(&post(&url, &h, &body)?)?;
    if let Some(errors) = out.as_object().and_then(|o| o.get("errors")) {
        return Err(format!("RuntimeError: {}", repr(errors)));
    }
    key(&out, "data").cloned()
}

/// `gql(token, query, variables)`: one GraphQL call, 30 s timeout; any failure is an error.
pub fn gql(token: &str, query: &str, variables: &Value) -> Result<Value, String> {
    gql_via(token, query, variables, &mut |u, h, b| {
        http_post(u, h, b, GQL_TIMEOUT)
    })
}

/// `fetch(token, login, window, gql)` at the clock's now.
pub fn fetch(
    token: &str,
    login: &str,
    window: Option<(Date, Date)>,
    gql: &mut Gql,
) -> Result<Value, String> {
    fetch_at(token, login, window, gql, Utc::now())
}

/// `fetch` with `now` given, so tests are deterministic. Keys: account_since, followers, stars,
/// repo_count, repo_meta, languages, calendar_weeks, calendar_total, calendar, fetched_at.
pub fn fetch_at(
    token: &str,
    login: &str,
    window: Option<(Date, Date)>,
    gql: &mut Gql,
    now: DateTime<Utc>,
) -> Result<Value, String> {
    let resp = gql(token, QUERY_USER, &json!({"login": login}))?;
    let u = key(&resp, "user")?;
    let created_s = key(u, "createdAt")?
        .as_str()
        .ok_or("TypeError: createdAt is not a string")?
        .replace('Z', "+00:00");
    let created = created_s
        .get(..10)
        .and_then(Date::from_iso)
        .ok_or_else(|| format!("ValueError: Invalid isoformat string: '{created_s}'"))?;
    let today = Date::from_iso(&now.format("%Y-%m-%d").to_string()).expect("clock date");
    let mut total: i64 = 0;
    for year in created.y..=today.y {
        let vars = json!({"login": login, "from": format!("{year}-01-01T00:00:00Z"),
                          "to": format!("{year}-12-31T23:59:59Z")});
        let d = gql(token, QUERY_YEAR, &vars)?;
        let cc = key(key(&d, "user")?, "contributionsCollection")?;
        total += int(key(cc, "totalCommitContributions")?)?;
    }
    let mut meta = Map::new();
    let mut stars: i64 = 0;
    let repos = key(u, "repositories")?;
    let main = json!("main");
    for repo in list(key(repos, "nodes")?)? {
        let sc = key(repo, "stargazerCount")?;
        stars += int(sc)?;
        let branch = repo
            .get("defaultBranchRef")
            .filter(|v| truthy(Some(v)))
            .and_then(|v| v.get("name"));
        let mut m = Map::new();
        m.insert("default_branch".into(), or(branch, &main).clone());
        m.insert("stars".into(), sc.clone());
        m.insert("archived".into(), key(repo, "isArchived")?.clone());
        m.insert("pushed".into(), first10(Some(key(repo, "pushedAt")?))?);
        m.insert("created".into(), first10(repo.get("createdAt"))?);
        let lang = key(repo, "primaryLanguage")?;
        let lang = match truthy(Some(lang)) {
            true => lang.get("name").cloned().unwrap_or(Value::Null),
            false => Value::Null,
        };
        m.insert("language".into(), lang);
        let mut langs = Map::new();
        for e in list(key(key(repo, "languages")?, "edges")?)? {
            langs.insert(
                name_of(key(key(e, "node")?, "name")?),
                key(e, "size")?.clone(),
            );
        }
        m.insert("languages".into(), Value::Object(langs));
        meta.insert(name_of(key(repo, "name")?), Value::Object(m));
    }
    let (lo, hi) = window.unwrap_or((today.add_days(-365), today));
    let frm = format!("{}T00:00:00Z", iso(lo));
    let to = format!("{}T23:59:59Z", iso(hi));
    let d = gql(
        token,
        QUERY_WINDOW,
        &json!({"login": login, "from": frm, "to": to}),
    )?;
    let cc = key(key(&d, "user")?, "contributionsCollection")?;
    let cal = key(cc, "contributionCalendar")?;
    let mut calendar_weeks = Vec::new();
    for w in list(key(cal, "weeks")?)? {
        let days = key(w, "contributionDays")?;
        if !truthy(Some(days)) {
            continue;
        }
        let days = list(days)?;
        let mut n = 0i64;
        for day in days {
            n += int(key(day, "contributionCount")?)?;
        }
        calendar_weeks.push(json!({"start": key(&days[0], "date")?, "n": n}));
    }
    let mut by_repo = Map::new();
    let mut elsewhere: i64 = 0;
    let empty = json!([]);
    for e in list(or(cc.get("commitContributionsByRepository"), &empty))? {
        let repo = key(e, "repository")?;
        let owner_login = repo
            .get("owner")
            .filter(|v| truthy(Some(v)))
            .and_then(|o| o.get("login"));
        if owner_login.and_then(Value::as_str) == Some(login) && !truthy(repo.get("isPrivate")) {
            let n = int(key(key(e, "contributions")?, "totalCount")?)?;
            by_repo.insert(name_of(key(repo, "name")?), json!(n));
        } else {
            elsewhere += int(key(key(e, "contributions")?, "totalCount")?)?;
        }
    }
    let calendar = json!({
        "from": iso(lo), "to": iso(hi),
        "commits": key(cc, "totalCommitContributions")?,
        "issues": key(cc, "totalIssueContributions")?,
        "pull_requests": key(cc, "totalPullRequestContributions")?,
        "reviews": key(cc, "totalPullRequestReviewContributions")?,
        "restricted": key(cc, "restrictedContributionsCount")?,
        "all": key(cal, "totalContributions")?,
        "commits_by_repo": by_repo,
        "commits_elsewhere": elsewhere,
    });
    let meta = Value::Object(meta);
    let languages = languages_from_meta(&meta, 5);
    Ok(json!({
        "account_since": iso(created),
        "followers": key(key(u, "followers")?, "totalCount")?,
        "stars": stars,
        "repo_count": key(repos, "totalCount")?,
        "repo_meta": meta,
        "languages": languages,
        "calendar_weeks": calendar_weeks,
        "calendar_total": total,
        "calendar": calendar,
        "fetched_at": now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    }))
}

/// `languages_from_meta(meta, top)`: `[{name, share, bytes}]` by bytes across repos; top `top` + Other.
pub fn languages_from_meta(meta: &Value, top: usize) -> Value {
    let mut langs: Map<String, Value> = Map::new();
    for m in meta.as_object().into_iter().flat_map(|o| o.values()) {
        let Some(l) = m.get("languages").and_then(Value::as_object) else {
            continue;
        };
        for (name, size) in l {
            let prev = langs.get(name).and_then(Value::as_i64).unwrap_or(0);
            langs.insert(name.clone(), json!(prev + int(size).unwrap_or(0)));
        }
    }
    let mut ranked: Vec<(String, i64)> = langs
        .into_iter()
        .map(|(k, v)| (k, v.as_i64().unwrap_or(0)))
        .collect();
    let total: i64 = ranked.iter().map(|(_, v)| v).sum();
    if total == 0 {
        return json!([]);
    }
    ranked.sort_by_key(|(_, v)| -v);
    let share =
        |v: i64| crate::pyfmt::float_value(crate::pyfmt::round_n(v as f64 / total as f64, 4));
    let head = &ranked[..top.min(ranked.len())];
    let mut out: Vec<Value> = head
        .iter()
        .map(|(n, v)| json!({"name": n, "share": share(*v), "bytes": v}))
        .collect();
    let other = total - head.iter().map(|(_, v)| v).sum::<i64>();
    if other > 0 {
        out.push(json!({"name": "Other", "share": share(other), "bytes": other}));
    }
    Value::Array(out)
}

// ---------------------------------------------------------------- REST (repo-scoped)

/// The URL `_rest(path)` asks.
pub fn rest_url(path: &str) -> String {
    format!("{API}/{}", path.trim_start_matches('/'))
}

/// `_rest` over an injected GET: None on any failure (HTTP error, network, bad JSON).
pub fn rest_via(path: &str, token: Option<&str>, get: &mut Get) -> Option<Value> {
    get(&rest_url(path), &headers(token))
        .ok()
        .and_then(|b| parse_json(&b).ok())
}

/// `_rest(path, token)`, 20 s timeout.
pub fn rest(path: &str, token: Option<&str>) -> Option<Value> {
    rest_via(path, token, &mut |u, h| http_get(u, h, REST_TIMEOUT))
}

/// `rest_repo` over an injected `_rest`.
pub fn rest_repo_with(
    rest: &mut Rest,
    owner: &str,
    repo: &str,
    token: Option<&str>,
) -> Option<Value> {
    let d = rest(&format!("repos/{owner}/{repo}"), token)?;
    let o = d.as_object()?;
    if !o.contains_key("name") {
        return None;
    }
    let zero = json!(0);
    let main = json!("main");
    Some(json!({
        "stars": o.get("stargazers_count").unwrap_or(&zero),
        "archived": truthy(o.get("archived")),
        "pushed": first10(o.get("pushed_at")).unwrap_or(Value::Null),
        "created": first10(o.get("created_at")).unwrap_or(Value::Null),
        "language": o.get("language").cloned().unwrap_or(Value::Null),
        "fork": truthy(o.get("fork")),
        "default_branch": or(o.get("default_branch"), &main),
    }))
}

/// `rest_repo(owner, repo, token)`: `{stars, archived, pushed, created, language, fork, default_branch}`.
pub fn rest_repo(owner: &str, repo: &str, token: Option<&str>) -> Option<Value> {
    rest_repo_with(&mut rest, owner, repo, token)
}

/// `rest_languages` over an injected `_rest`.
pub fn rest_languages_with(
    rest: &mut Rest,
    owner: &str,
    repo: &str,
    token: Option<&str>,
) -> Option<Value> {
    let d = rest(&format!("repos/{owner}/{repo}/languages"), token)?;
    (d.is_object() && d.get("message").is_none()).then_some(d)
}

/// `rest_languages(owner, repo, token)`: `{language: bytes}`.
pub fn rest_languages(owner: &str, repo: &str, token: Option<&str>) -> Option<Value> {
    rest_languages_with(&mut rest, owner, repo, token)
}

/// `rest_releases` over an injected `_rest`.
pub fn rest_releases_with(
    rest: &mut Rest,
    owner: &str,
    repo: &str,
    token: Option<&str>,
) -> Option<Value> {
    let d = rest(
        &format!("repos/{owner}/{repo}/releases?per_page=100"),
        token,
    )?;
    d.is_array().then_some(d)
}

/// `rest_releases(owner, repo, token)`.
pub fn rest_releases(owner: &str, repo: &str, token: Option<&str>) -> Option<Value> {
    rest_releases_with(&mut rest, owner, repo, token)
}

/// `rest_runs` over an injected `_rest`.
pub fn rest_runs_with(
    rest: &mut Rest,
    owner: &str,
    repo: &str,
    token: Option<&str>,
    branch: &str,
    n: usize,
) -> Option<Value> {
    let path = format!(
        "repos/{owner}/{repo}/actions/runs?branch={branch}&event=push&status=completed&per_page={n}"
    );
    let d = rest(&path, token)?;
    let runs = d.as_object()?.get("workflow_runs")?;
    if !truthy(Some(runs)) {
        return None;
    }
    let runs = runs.as_array()?;
    let last = &runs[0];
    let g = |r: &Value, k: &str| r.get(k).cloned().unwrap_or(Value::Null);
    let empty = json!("");
    let date = or(last.get("updated_at"), or(last.get("created_at"), &empty));
    Some(json!({
        "workflow": g(last, "name"),
        "conclusion": g(last, "conclusion"),
        "date": first10(Some(date)).unwrap_or(Value::Null),
        "url": g(last, "html_url"),
        "recent": runs.iter().map(|r| g(r, "conclusion")).collect::<Vec<_>>(),
    }))
}

/// `rest_runs(owner, repo, token, branch, n)`: the latest completed push run on `branch` and the
/// conclusions of the last `n`; None when the API does not answer or there is no such run.
pub fn rest_runs(
    owner: &str,
    repo: &str,
    token: Option<&str>,
    branch: &str,
    n: usize,
) -> Option<Value> {
    rest_runs_with(&mut rest, owner, repo, token, branch, n)
}

/// `rest_meta` over an injected `_rest`.
pub fn rest_meta_with(
    rest: &mut Rest,
    owner: &str,
    repos: &[String],
    token: Option<&str>,
) -> Value {
    let mut meta = Map::new();
    for name in repos {
        let Some(mut r) = rest_repo_with(rest, owner, name, token) else {
            continue;
        };
        r["languages"] = rest_languages_with(rest, owner, name, token)
            .filter(|v| truthy(Some(v)))
            .unwrap_or_else(|| json!({}));
        meta.insert(name.clone(), r);
    }
    Value::Object(meta)
}

/// `rest_meta(owner, repos, token)`: repo_meta for the named repos via REST.
pub fn rest_meta(owner: &str, repos: &[String], token: Option<&str>) -> Value {
    rest_meta_with(&mut rest, owner, repos, token)
}

/// `token_from_env()`: GITHUB_TOKEN, else GH_TOKEN; empty counts as unset.
pub fn token_from_env() -> Option<String> {
    ["GITHUB_TOKEN", "GH_TOKEN"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
}
