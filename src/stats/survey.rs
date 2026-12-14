//! Port of `scripts/data/survey.py`: bare, blobless clones of each public repo, one `git log` of HEAD per
//! repo, and the per-repo record (`model.Repo`) summarised from it in the author's own timezone.
//!
//! Differences from the Python, all forced by Rust or by the module split:
//! - The tree scan (`tree.tree_facts`, `tree.scan_head`) is injected as a [`Tree`] of function pointers,
//!   and `lines_cfg` is always passed in (the Python falls back to `tree.lines_config(load_chart_toml())`).
//!   `Opts::tree = None` is the Python `with_tree=False`.
//! - The clone URL is `{base}/{owner}/{repo}.git`; `base` is [`GITHUB`] in production and a local
//!   `file://` directory in tests.
//! - `keep_history` puts the commits in [`Surveyed::commits`] rather than in the record's `_commits` key;
//!   `_git_dir` stays in the record as a string, as in Python.
//! - A git timeout, which the Python raises as `subprocess.TimeoutExpired`, is [`Timeout`] here; `survey`
//!   returns None on it (the Python raises, and `survey_all` turns that into None).

use super::{
    Commit, WEEKS, default_identity, is_agent_trailer, is_ben, is_bot, truthy, week_start,
    week_starts,
};
use crate::date::Date;
use crate::pyfmt::{float_value, round_n};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// `survey.CLONE_TIMEOUT_S`.
pub const CLONE_TIMEOUT_S: u64 = 180;
/// `survey.STALE_BRANCH_DAYS`.
pub const STALE_BRANCH_DAYS: i64 = 90;
/// Where `clone` fetches from: `https://github.com/{owner}/{repo}.git`.
pub const GITHUB: &str = "https://github.com";
/// `survey.LOG_FORMAT`.
pub const LOG_FORMAT: &str = "%H%x1f%aI%x1f%an%x1f%ae%x1f%P%x1f%s%x1f%(trailers:key=Co-authored-by,valueonly,separator=%x1d)%x1e";

/// A git command ran past its timeout (`subprocess.TimeoutExpired`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeout;

enum GitError {
    Failed,
    Timeout,
}

/// One tree function: `(git_dir, repo, lines_cfg) -> {key: value}`, merged into the record.
pub type TreeFn = fn(&Path, &str, &Value) -> Value;

/// `tree.tree_facts` and `tree.scan_head`, injected so this module does not depend on the tree port.
#[derive(Clone, Copy)]
pub struct Tree {
    /// `tree.tree_facts(git_dir, repo, lines_cfg)` on the blobless history clone.
    pub facts: TreeFn,
    /// `tree.scan_head(head_dir, repo, lines_cfg)` on the depth-1 clone.
    pub scan_head: TreeFn,
}

/// The keyword arguments `survey` and `survey_all` share.
pub struct Opts<'a> {
    pub identity: &'a Value,
    /// None: today (UTC).
    pub taken: Option<Date>,
    pub owner: &'a str,
    /// The URL prefix the clones come from ([`GITHUB`]).
    pub base: &'a str,
    pub timeout: Duration,
    pub lines_cfg: &'a Value,
    /// None: `with_tree=False`.
    pub tree: Option<Tree>,
}

impl<'a> Opts<'a> {
    /// The Python defaults: owner `LOGIN`, GitHub, 180 s, today.
    pub fn new(identity: &'a Value, lines_cfg: &'a Value, tree: Option<Tree>) -> Opts<'a> {
        Opts {
            identity,
            taken: None,
            owner: super::LOGIN,
            base: GITHUB,
            timeout: Duration::from_secs(CLONE_TIMEOUT_S),
            lines_cfg,
            tree,
        }
    }
}

/// What `survey` returns: the record, plus the commits when `keep_history` asked for them (`_commits`).
#[derive(Debug, Clone)]
pub struct Surveyed {
    pub rec: Value,
    pub commits: Option<Vec<Commit>>,
}

// ---------------------------------------------------------------- git plumbing

struct Output {
    status: ExitStatus,
    stdout: Vec<u8>,
}

fn reader<R: Read + Send + 'static>(r: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(mut r) = r {
            let _ = r.read_to_end(&mut v);
        }
        v
    })
}

/// `subprocess.run(..., capture_output=True, timeout=...)`: Err(None) when the command cannot start,
/// Err(Some(Timeout)) when it runs past `timeout` (it is killed).
fn run(mut cmd: Command, timeout: Duration) -> Result<Output, Option<Timeout>> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|_| None)?;
    let out = reader(child.stdout.take());
    let err = reader(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {}
            Err(_) => return Err(None),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Some(Timeout));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = out.join().unwrap_or_default();
    let _ = err.join();
    Ok(Output { status, stdout })
}

/// `text=True`: decoded, with universal newlines.
fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// `survey._git`: stdout of `git --git-dir=<dest> args`; Failed on a non-zero exit.
fn git(dest: &Path, args: &[&str], timeout: u64) -> Result<String, GitError> {
    let mut cmd = Command::new("git");
    cmd.arg(format!("--git-dir={}", dest.display())).args(args);
    match run(cmd, Duration::from_secs(timeout)) {
        Ok(o) if o.status.success() => Ok(text(&o.stdout)),
        Ok(_) | Err(None) => Err(GitError::Failed),
        Err(Some(Timeout)) => Err(GitError::Timeout),
    }
}

/// `survey.clone`: bare blobless clone (every commit, no file contents) from GitHub; the git dir, or None.
pub fn clone(repo: &str, workdir: &Path, owner: &str, timeout: Duration) -> Option<PathBuf> {
    clone_from(GITHUB, repo, workdir, owner, timeout)
}

/// `clone` from `{base}/{owner}/{repo}.git`.
pub fn clone_from(
    base: &str,
    repo: &str,
    workdir: &Path,
    owner: &str,
    timeout: Duration,
) -> Option<PathBuf> {
    clone_url(
        base,
        repo,
        workdir,
        owner,
        timeout,
        &["--filter=blob:none"],
        ".git",
    )
}

/// `survey.clone_head`: bare depth-1 clone of the default branch (HEAD's file contents, no history).
pub fn clone_head(repo: &str, workdir: &Path, owner: &str, timeout: Duration) -> Option<PathBuf> {
    clone_head_from(GITHUB, repo, workdir, owner, timeout)
}

/// `clone_head` from `{base}/{owner}/{repo}.git`.
pub fn clone_head_from(
    base: &str,
    repo: &str,
    workdir: &Path,
    owner: &str,
    timeout: Duration,
) -> Option<PathBuf> {
    clone_url(
        base,
        repo,
        workdir,
        owner,
        timeout,
        &["--depth", "1", "--single-branch"],
        "-head.git",
    )
}

/// `survey._clone`.
fn clone_url(
    base: &str,
    repo: &str,
    workdir: &Path,
    owner: &str,
    timeout: Duration,
    opts: &[&str],
    suffix: &str,
) -> Option<PathBuf> {
    let dest = workdir.join(format!("{repo}{suffix}"));
    let url = format!("{base}/{owner}/{repo}.git");
    let mut cmd = Command::new("git");
    cmd.args(["clone", "-q", "--bare"])
        .args(opts)
        .arg(&url)
        .arg(&dest)
        .env("GIT_TERMINAL_PROMPT", "0");
    match run(cmd, timeout) {
        Ok(o) if o.status.success() => Some(dest),
        _ => None,
    }
}

/// Python's `datetime.fromisoformat(iso).isoformat()` (a naive time taken as UTC) for the shapes git's `%aI`
/// and `iso-strict` print: `YYYY-MM-DDTHH:MM:SS` with `Z`, `±HH:MM` or no offset. None for anything else.
fn iso_when(iso: &str) -> Option<String> {
    if iso.len() == 10 {
        return Date::from_iso(iso).map(|_| format!("{iso}T00:00:00+00:00"));
    }
    let b = iso.as_bytes();
    if b.len() < 19 || !iso.is_char_boundary(19) || b[10] != b'T' || b[13] != b':' || b[16] != b':'
    {
        return None;
    }
    Date::from_iso(&iso[..10])?;
    for (t, lim) in [
        (&iso[11..13], 23u32),
        (&iso[14..16], 59),
        (&iso[17..19], 59),
    ] {
        if !t.bytes().all(|c| c.is_ascii_digit()) || t.parse::<u32>().ok()? > lim {
            return None;
        }
    }
    let tz = match &iso[19..] {
        "" | "Z" => "+00:00",
        t if t.len() == 6
            && (t.starts_with('+') || t.starts_with('-'))
            && t.as_bytes()[3] == b':'
            && t[1..3]
                .bytes()
                .chain(t[4..6].bytes())
                .all(|c| c.is_ascii_digit()) =>
        {
            t
        }
        _ => return None,
    };
    Some(format!("{}{tz}", &iso[..19]))
}

/// `survey.parse_log`: records of LOG_FORMAT (unit-separated fields, record-separated commits) to Commits.
pub fn parse_log(out: &str) -> Vec<Commit> {
    let mut commits = Vec::new();
    for rec in out.split('\x1e') {
        let mut parts: Vec<&str> = rec.trim_matches('\n').split('\x1f').collect();
        if parts.len() < 4 || parts[0].is_empty() {
            continue;
        }
        while parts.len() < 7 {
            parts.push("");
        }
        let Some(when) = iso_when(parts[1]) else {
            continue;
        };
        let co_authors = parts[6]
            .split('\x1d')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect();
        commits.push(Commit {
            sha: parts[0].to_string(),
            when,
            name: parts[2].to_string(),
            email: parts[3].to_string(),
            subject: parts[5].to_string(),
            parents: parts[4].split_whitespace().count().max(1),
            co_authors,
        });
    }
    commits
}

/// `survey.history`: every commit reachable from `rev` (merges included). Empty when git fails.
pub fn history(dest: &Path, rev: &str) -> Result<Vec<Commit>, Timeout> {
    match git(dest, &["log", &format!("--format={LOG_FORMAT}"), rev], 60) {
        Ok(out) => Ok(parse_log(&out)),
        Err(GitError::Failed) => Ok(Vec::new()),
        Err(GitError::Timeout) => Err(Timeout),
    }
}

/// `survey.stale_branches`: branches (not HEAD's) whose last commit is older than `days` before `taken`,
/// each `{name, last, author}`, oldest first.
pub fn stale_branches(dest: &Path, taken: Date, days: i64) -> Result<Vec<Value>, Timeout> {
    let head = match git(dest, &["symbolic-ref", "--short", "HEAD"], 60) {
        Ok(h) => h.trim().to_string(),
        Err(GitError::Failed) => String::new(),
        Err(GitError::Timeout) => return Err(Timeout),
    };
    let fmt = "--format=%(refname:short)%09%(committerdate:iso-strict)%09%(authorname)";
    let out = match git(dest, &["for-each-ref", fmt, "refs/heads"], 60) {
        Ok(o) => o,
        Err(GitError::Failed) => return Ok(Vec::new()),
        Err(GitError::Timeout) => return Err(Timeout),
    };
    let cutoff = taken.add_days(-days);
    let mut stale: Vec<(Date, Value)> = Vec::new();
    for line in out.lines() {
        let (name, rest) = line.split_once('\t').unwrap_or((line, ""));
        let (iso, author) = rest.split_once('\t').unwrap_or((rest, ""));
        if iso.is_empty() || name == head {
            continue;
        }
        let Some(last) = iso_when(iso).and_then(|w| Date::from_iso(&w[..10])) else {
            continue;
        };
        if last < cutoff {
            let author = author.trim();
            let author = if author.is_empty() {
                Value::Null
            } else {
                json!(author)
            };
            stale.push((
                last,
                json!({"name": name, "last": iso_date(last), "author": author}),
            ));
        }
    }
    stale.sort_by_key(|(d, _)| *d);
    Ok(stale.into_iter().map(|(_, v)| v).collect())
}

/// `survey.file_at_head`: contents of `path` at HEAD; None if absent.
pub fn file_at_head(dest: &Path, path: &str) -> Result<Option<String>, Timeout> {
    match git(dest, &["show", &format!("HEAD:{path}")], 120) {
        Ok(s) => Ok(Some(s)),
        Err(GitError::Failed) => Ok(None),
        Err(GitError::Timeout) => Err(Timeout),
    }
}

/// `survey.file_at`: contents of `path` at any commit; None if absent or on a timeout.
pub fn file_at(dest: &Path, rev: &str, path: &str) -> Option<String> {
    git(dest, &["show", &format!("{rev}:{path}")], 120).ok()
}

/// `survey.ls_tree`: every path at HEAD (under `prefix`, when given).
pub fn ls_tree(dest: &Path, prefix: &str) -> Result<Vec<String>, Timeout> {
    let mut args = vec!["ls-tree", "-r", "--name-only", "HEAD"];
    if !prefix.is_empty() {
        args.push(prefix);
    }
    match git(dest, &args, 60) {
        Ok(out) => Ok(out.split_whitespace().map(str::to_string).collect()),
        Err(GitError::Failed) => Ok(Vec::new()),
        Err(GitError::Timeout) => Err(Timeout),
    }
}

// ---------------------------------------------------------------- commit-days

fn iso_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

/// `Counter(items).most_common()`: by count, ties in first-seen order.
fn most_common<I: IntoIterator<Item = String>>(items: I) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for s in items {
        match at.get(&s) {
            Some(&i) => out[i].1 += 1,
            None => {
                at.insert(s.clone(), out.len());
                out.push((s, 1));
            }
        }
    }
    out.sort_by_key(|kv| std::cmp::Reverse(kv.1));
    out
}

fn counts_obj(v: Vec<(String, i64)>) -> Value {
    Value::Object(
        v.into_iter()
            .map(|(k, n)| (k, json!(n)))
            .collect::<Map<_, _>>(),
    )
}

/// (date, modal hour, commits) per author-local date, oldest first.
fn days_of(commits: &[Commit]) -> Vec<(Date, u32, i64)> {
    let mut by_day: BTreeMap<Date, BTreeMap<u32, i64>> = BTreeMap::new();
    for c in commits {
        *by_day
            .entry(c.local_date())
            .or_default()
            .entry(c.hour())
            .or_default() += 1;
    }
    by_day
        .into_iter()
        .map(|(d, hist)| {
            let top = hist.values().copied().max().unwrap_or(0);
            let modal = hist
                .iter()
                .find(|(_, k)| **k == top)
                .map(|(h, _)| *h)
                .unwrap_or(0);
            (d, modal, hist.values().sum())
        })
        .collect()
}

fn day_json(d: Date, h: u32, n: i64) -> Value {
    json!({"d": iso_date(d), "h": h, "n": n})
}

/// `survey.commit_days`: `[{d, h, n}]` per author-local date: modal hour (ties: earliest) and commit count.
pub fn commit_days(commits: &[Commit]) -> Vec<Value> {
    days_of(commits)
        .into_iter()
        .map(|(d, h, n)| day_json(d, h, n))
        .collect()
}

/// `survey.month_label`: `Jan 2026` for an ISO date.
pub fn month_label(d: &str) -> String {
    let y: i32 = d[..4].parse().expect("ISO year");
    let m: u32 = d[5..7].parse().expect("ISO month");
    Date::new(y, m, 1).expect("ISO month").b_y()
}

/// `survey.span_label`: `Jan 2026` | `Sep 2025–` | `Sep 2025–Mar 2026`.
pub fn span_label(first: &str, last: &str, taken: Date, dormant_days: i64) -> String {
    if first[..7] == last[..7] {
        return month_label(first);
    }
    let last_d = Date::from_iso(last).expect("ISO date");
    if taken.sub(&last_d) <= dormant_days {
        return month_label(first) + "–";
    }
    format!("{}–{}", month_label(first), month_label(last))
}

/// A trailer's `(name, email)`: `t.partition("<")`, stripped.
fn trailer_parts(t: &str) -> (&str, &str) {
    let (name, rest) = t.split_once('<').unwrap_or((t, ""));
    (name.trim(), rest.trim_end_matches('>').trim())
}

/// `survey.coauthored`: `{count, share, agent, names}` over the author's commits.
pub fn coauthored(mine: &[Commit], identity: &Value) -> Value {
    let mut seen: Vec<String> = Vec::new();
    let mut agent = 0i64;
    for c in mine {
        for t in &c.co_authors {
            let (name, email) = trailer_parts(t);
            if !is_ben(name, email, identity) {
                seen.push(if name.is_empty() {
                    t.clone()
                } else {
                    name.to_string()
                });
            }
        }
        if c.co_authors.iter().any(|t| is_agent_trailer(t, identity)) {
            agent += 1;
        }
    }
    let count = mine.iter().filter(|c| !c.co_authors.is_empty()).count();
    let share = if mine.is_empty() {
        0.0
    } else {
        round_n(count as f64 / mine.len() as f64, 3)
    };
    json!({
        "count": count,
        "share": float_value(share),
        "agent": agent,
        "names": counts_obj(most_common(seen)),
    })
}

/// `survey.summarize`: one repos[] record from a repo's history. A falsy `identity` is the default one.
pub fn summarize(
    repo: &str,
    commits: &[Commit],
    identity: &Value,
    taken: Date,
    stale_refs: Option<Vec<Value>>,
) -> Value {
    let default;
    let identity = if truthy(Some(identity)) {
        identity
    } else {
        default = default_identity();
        &default
    };
    let mine: Vec<Commit> = commits
        .iter()
        .filter(|c| is_ben(&c.name, &c.email, identity))
        .cloned()
        .collect();
    let others: Vec<Value> = most_common(
        commits
            .iter()
            .filter(|c| !is_ben(&c.name, &c.email, identity))
            .map(|c| c.name.clone()),
    )
    .into_iter()
    .map(|(n, k)| {
        let bot = is_bot(&n, identity);
        json!({"name": n, "commits": k, "bot": bot})
    })
    .collect();
    let days = days_of(&mine);
    let starts = week_starts(taken, WEEKS);
    let idx: HashMap<Date, usize> = starts.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let mut weeks = [0i64; WEEKS];
    let mut wdays = [0i64; WEEKS];
    for (d, _, n) in &days {
        if let Some(&i) = idx.get(&week_start(*d)) {
            weeks[i] += n;
            wdays[i] += 1;
        }
    }
    let mut hours = [0i64; 24];
    let mut weekdays = [0i64; 7];
    for (d, h, _) in &days {
        hours[*h as usize] += 1;
        weekdays[d.weekday() as usize] += 1;
    }
    let mut dates: Vec<Date> = mine.iter().map(Commit::local_date).collect();
    dates.sort();
    let first = dates.first().map(|d| iso_date(*d));
    let last = dates.last().map(|d| iso_date(*d));
    let offsets = most_common(mine.iter().map(Commit::offset));
    let mut months: Vec<String> = days
        .iter()
        .map(|(d, _, _)| iso_date(*d)[..7].to_string())
        .collect();
    months.dedup(); // days are in date order
    let span = match (&first, &last) {
        (Some(f), Some(l)) => json!(span_label(f, l, taken, 90)),
        _ => Value::Null,
    };
    let days_json: Vec<Value> = days.iter().map(|(d, h, n)| day_json(*d, *h, *n)).collect();
    json!({
        "name": repo,
        "aliases": [],
        "slot": null,
        "commits": mine.len(),
        "merges": mine.iter().filter(|c| c.parents > 1).count(),
        "coauthored": coauthored(&mine, identity),
        "all_hands": commits.len(),
        "others": others,
        "first": first,
        "last": last,
        "commit_days": days.len(),
        "months_active": months.len(),
        "hours": hours.to_vec(),
        "weekdays": weekdays.to_vec(),
        "weeks": weeks.to_vec(),
        "week_days": wdays.to_vec(),
        "days": days_json,
        "tz_offsets": counts_obj(offsets),
        "active": false,
        "dormant": false,
        "archived": false,
        "stale": false,
        "stale_since": null,
        "language": null,
        "stars": null,
        "span": span,
        "stale_branches": stale_refs.unwrap_or_default(),
        "tests": null,
        "test_functions": null,
        "workflows": null,
        "manifest": null,
        "lines": null,
    })
}

// ---------------------------------------------------------------- the survey

fn today() -> Date {
    use chrono::Datelike;
    let t = chrono::Utc::now().date_naive();
    Date::new(t.year(), t.month(), t.day()).expect("today")
}

/// `dict.update`: a key already there keeps its place.
fn update(rec: &mut Value, more: Value) {
    if let (Some(r), Value::Object(m)) = (rec.as_object_mut(), more) {
        for (k, v) in m {
            r.insert(k, v);
        }
    }
}

/// `survey.survey`: clone, log and summarize, then what HEAD holds (the injected tree scan). None when the
/// history clone fails, HEAD has no history, or git times out; a failed depth-1 clone leaves `lines` None.
pub fn survey(repo: &str, workdir: &Path, opts: &Opts, keep_history: bool) -> Option<Surveyed> {
    let default;
    let identity = if truthy(Some(opts.identity)) {
        opts.identity
    } else {
        default = default_identity();
        &default
    };
    let taken = opts.taken.unwrap_or_else(today);
    let dest = clone_from(opts.base, repo, workdir, opts.owner, opts.timeout)?;
    let commits = history(&dest, "HEAD").ok()?;
    if commits.is_empty() {
        return None;
    }
    let stale = stale_branches(&dest, taken, STALE_BRANCH_DAYS).ok()?;
    let mut rec = summarize(repo, &commits, identity, taken, Some(stale));
    rec["_git_dir"] = json!(dest.to_string_lossy());
    if let Some(tree) = opts.tree {
        update(&mut rec, (tree.facts)(&dest, repo, opts.lines_cfg));
        if let Some(head) = clone_head_from(opts.base, repo, workdir, opts.owner, opts.timeout) {
            update(&mut rec, (tree.scan_head)(&head, repo, opts.lines_cfg));
        }
    }
    Some(Surveyed {
        rec,
        commits: keep_history.then_some(commits),
    })
}

/// `survey.survey_all`: `survey` on `workers` threads; a failed (or panicking) repo maps to None. The result
/// is in `repos` order, a repeated name keeping its first place and its last result, as Python's `dict` does.
pub fn survey_all(
    repos: &[String],
    workdir: &Path,
    opts: &Opts,
    keep_history_for: &[String],
    workers: usize,
) -> Vec<(String, Option<Surveyed>)> {
    let slots: Vec<Mutex<Option<Surveyed>>> = repos.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let n = workers.max(1).min(repos.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(name) = repos.get(i) else { break };
                    let keep = keep_history_for.contains(name);
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        survey(name, workdir, opts, keep)
                    }))
                    .unwrap_or(None);
                    *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = r;
                }
            });
        }
    });
    let mut out: Vec<(String, Option<Surveyed>)> = Vec::new();
    for (name, slot) in repos.iter().zip(slots) {
        let r = slot.into_inner().unwrap_or_else(|e| e.into_inner());
        match out.iter_mut().find(|(k, _)| k == name) {
            Some(e) => e.1 = r,
            None => out.push((name.clone(), r)),
        }
    }
    out
}
