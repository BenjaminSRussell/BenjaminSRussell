//! Port of `scripts/data/derive.py`: everything the sheets read that is computed from the per-repo
//! measurements (weeks, tide, variation, sweeps, hours, weekdays, offsets, active/dormant, calendar
//! check), plus `corrections` and `unsurveyed`.
//!
//! Repo, week and calendar records stay `serde_json::Value` (insertion-ordered), so the derived block
//! serializes with Python's key order. Every count is an integer; the only floats are the `round(x, 3)`
//! shares, computed as Python does (true division, then `round`).

use super::{AUTOMATION, Commit, WEEKS, is_ben, main_language, week_start, week_starts};
use crate::date::Date;
use crate::pyfmt::{float_value, round_n};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// `derive.SWEEP_MIN_REPOS`.
pub const SWEEP_MIN_REPOS: i64 = 5;
/// `derive.ACTIVE_WEEKS`.
pub const ACTIVE_WEEKS: usize = 12;
/// `derive.ACTIVE_MIN`.
pub const ACTIVE_MIN: usize = 3;
/// `derive.DORMANT_DAYS`.
pub const DORMANT_DAYS: i64 = 90;
/// `derive.VARIATION_MIN_DAYS`.
pub const VARIATION_MIN_DAYS: i64 = 60;

/// An integer field (`int(x)` on the JSON numbers the survey writes; `True` counts as 1).
fn int(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        _ => 0,
    }
}

/// `r.get(key, 0)` as an integer.
fn int_at(r: &Value, key: &str) -> i64 {
    r.get(key).map(int).unwrap_or(0)
}

/// `r.get(key) or []`.
fn list<'a>(r: &'a Value, key: &str) -> &'a [Value] {
    r.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// `r.get(key) or {}`.
fn dict<'a>(r: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    r.get(key).and_then(Value::as_object)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn date(s: &str) -> Date {
    Date::from_iso(s).unwrap_or_else(|| panic!("date.fromisoformat({s:?})"))
}

/// `date.isoformat()`.
fn iso(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

/// `round(x, 3)` on a float, as a JSON float.
fn round3(x: f64) -> Value {
    float_value(round_n(x, 3))
}

/// A `Counter` of integer counts, insertion-ordered like a Python dict.
#[derive(Default)]
struct Counter(Vec<(String, i64)>);

impl Counter {
    fn add(&mut self, key: &str, n: i64) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v += n,
            None => self.0.push((key.to_string(), n)),
        }
    }
    /// `Counter.update(mapping)`.
    fn update(&mut self, m: Option<&Map<String, Value>>) {
        for (k, v) in m.into_iter().flatten() {
            self.add(k, int(v));
        }
    }
    fn total(&self) -> i64 {
        self.0.iter().map(|(_, v)| v).sum()
    }
    fn object(v: Vec<&(String, i64)>) -> Value {
        Value::Object(v.into_iter().map(|(k, n)| (k.clone(), json!(n))).collect())
    }
    /// `dict(counter.most_common())`: count descending, ties in insertion order.
    fn most_common(&self) -> Value {
        let mut v: Vec<&(String, i64)> = self.0.iter().collect();
        v.sort_by_key(|kv| std::cmp::Reverse(kv.1));
        Counter::object(v)
    }
    /// `dict(sorted(counter.items(), key=lambda kv: (-kv[1], kv[0])))`.
    fn by_count_then_name(&self) -> Value {
        let mut v: Vec<&(String, i64)> = self.0.iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Counter::object(v)
    }
}

/// `sweep_threshold`: a sweep day touches at least a third of the fleet or `sweep_min` repos,
/// whichever is fewer, never fewer than 2.
pub fn sweep_threshold(n_repos: usize, sweep_min: i64) -> i64 {
    if n_repos == 0 {
        return sweep_min;
    }
    2.max(sweep_min.min(n_repos.div_ceil(3) as i64))
}

/// `sweeps`: `[{date, repos, names}]` for each date that is a commit-day in at least `threshold` repos.
pub fn sweeps(repos: &[Value], threshold: i64) -> Vec<Value> {
    let mut touched: Vec<(String, Vec<String>)> = Vec::new();
    for r in repos {
        let name = text(r, "name");
        for day in list(r, "days") {
            let d = text(day, "d");
            match touched.iter_mut().find(|(k, _)| k == d) {
                Some((_, names)) => names.push(name.to_string()),
                None => touched.push((d.to_string(), vec![name.to_string()])),
            }
        }
    }
    let mut out: Vec<(String, Vec<String>)> = touched
        .into_iter()
        .filter(|(_, names)| names.len() as i64 >= threshold)
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter()
        .map(|(d, mut names)| {
            names.sort();
            json!({"date": d, "repos": names.len(), "names": names})
        })
        .collect()
}

/// The repo's commit-days that are not sweep days.
fn days_without(repo: &Value, sweep_dates: &HashSet<String>) -> Vec<String> {
    list(repo, "days")
        .iter()
        .map(|d| text(d, "d").to_string())
        .filter(|d| !sweep_dates.contains(d))
        .collect()
}

/// `activity`: `(active, dormant)` on the repo's commit-days with sweep days removed.
pub fn activity(repo: &Value, taken: Date, sweep_dates: &HashSet<String>) -> (bool, bool) {
    let days: Vec<Date> = days_without(repo, sweep_dates)
        .iter()
        .map(|d| date(d))
        .collect();
    let starts = week_starts(taken, ACTIVE_WEEKS);
    let recent: HashSet<Date> = days
        .iter()
        .filter(|d| **d >= starts[0])
        .map(|d| week_start(*d))
        .collect();
    let active = recent.len() >= ACTIVE_MIN;
    let dormant = !days.iter().any(|d| taken.sub(d) <= DORMANT_DAYS);
    (active, dormant)
}

/// `months_without_sweeps`: `({YYYY-MM: commit-days}, first, last)` over the non-sweep commit-days.
pub fn months_without_sweeps(
    repo: &Value,
    sweep_dates: &HashSet<String>,
) -> (Value, Option<String>, Option<String>) {
    let mut days = days_without(repo, sweep_dates);
    days.sort();
    let mut months = Counter::default();
    for d in &days {
        let month: String = d.chars().take(7).collect();
        months.add(&month, 1);
    }
    months.0.sort_by(|a, b| a.0.cmp(&b.0));
    let m = Value::Object(months.0.into_iter().map(|(k, n)| (k, json!(n))).collect());
    (m, days.first().cloned(), days.last().cloned())
}

/// `weekly`: the 52 weeks ending at `taken`: `{start, n, days, sweep, repos}`.
pub fn weekly(repos: &[Value], taken: Date, sweep_dates: &HashSet<String>) -> Vec<Value> {
    let starts = week_starts(taken, WEEKS);
    let k = starts.len();
    let mut n = vec![0i64; k];
    let mut sweep = vec![0i64; k];
    let mut per_repo: Vec<Map<String, Value>> = vec![Map::new(); k];
    let mut dates: Vec<HashSet<String>> = vec![HashSet::new(); k];
    for r in repos {
        let name = text(r, "name");
        for (i, c) in list(r, "weeks").iter().map(int).enumerate() {
            if c != 0 {
                n[i] += c;
                per_repo[i].insert(name.to_string(), json!(c));
            }
        }
        for day in list(r, "days") {
            let d = text(day, "d");
            let ws = week_start(date(d));
            if let Some(i) = starts.iter().position(|s| *s == ws) {
                dates[i].insert(d.to_string());
                if sweep_dates.contains(d) {
                    sweep[i] += int_at(day, "n");
                }
            }
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, s)| {
            json!({
                "start": iso(*s),
                "n": n[i],
                "days": dates[i].len(),
                "sweep": sweep[i],
                "repos": Value::Object(std::mem::take(&mut per_repo[i])),
            })
        })
        .collect()
}

/// `consecutive_run`: the longest run of consecutive commit-days that intersects `[lo, hi]`.
pub fn consecutive_run(dates: &[Date], lo: Date, hi: Date) -> i64 {
    let mut ds = dates.to_vec();
    ds.sort();
    ds.dedup();
    let mut best = 0;
    let mut i = 0;
    while i < ds.len() {
        let mut j = i;
        while j + 1 < ds.len() && ds[j + 1].sub(&ds[j]) == 1 {
            j += 1;
        }
        if ds[i] <= hi && ds[j] >= lo {
            best = best.max((j - i + 1) as i64);
        }
        i = j + 1;
    }
    best
}

/// `statistics.median` of integers, then `int(m) if float(m).is_integer() else float(m)`.
fn median(xs: &[i64]) -> Value {
    if xs.is_empty() {
        return json!(0);
    }
    let mut s = xs.to_vec();
    s.sort();
    let k = s.len();
    if k % 2 == 1 {
        return json!(s[k / 2]);
    }
    // (a + b) / 2 on ints: Python's true division, correctly rounded
    let sum = s[k / 2 - 1] as i128 + s[k / 2] as i128;
    if sum % 2 == 0 {
        json!((sum / 2) as i64)
    } else {
        float_value(sum as f64 / 2.0)
    }
}

/// `max(range(n), key=...)` / `min(...)`: the first index whose key is the extreme.
fn first_extreme<K: Ord>(len: usize, key: impl Fn(usize) -> K, want_max: bool) -> Option<usize> {
    let mut best: Option<(usize, K)> = None;
    for i in 0..len {
        let k = key(i);
        let better = match &best {
            None => true,
            Some((_, b)) => {
                if want_max {
                    k > *b
                } else {
                    k < *b
                }
            }
        };
        if better {
            best = Some((i, k));
        }
    }
    best.map(|(i, _)| i)
}

/// `tide`: high water, low water, median and slack water over the weeks.
pub fn tide(weeks: &[Value], repos: &[Value]) -> Value {
    let n: Vec<i64> = weeks.iter().map(|w| int_at(w, "n")).collect();
    let hi = first_extreme(n.len(), |i| (n[i], i), true).expect("max() arg is an empty sequence");
    let hw = &weeks[hi];
    let hw_n = int_at(hw, "n");
    let mut cause = Value::Null;
    let mut cause_days = 0;
    let mut share = 0.0f64;
    if let Some(rs) = dict(hw, "repos").filter(|m| !m.is_empty()) {
        let items: Vec<(&str, i64)> = rs.iter().map(|(k, v)| (k.as_str(), int(v))).collect();
        let ci = first_extreme(items.len(), |i| (items[i].1, items[i].0), true).unwrap();
        let (name, cnt) = items[ci];
        cause = json!(name);
        share = if hw_n != 0 {
            cnt as f64 / hw_n as f64
        } else {
            0.0
        };
        let repo = repos
            .iter()
            .find(|r| text(r, "name") == name)
            .expect("StopIteration");
        let lo = date(text(hw, "start"));
        let ds: Vec<Date> = list(repo, "days")
            .iter()
            .map(|d| date(text(d, "d")))
            .collect();
        cause_days = consecutive_run(&ds, lo, lo.add_days(6));
    }
    let complete = if weeks.len() > 1 {
        &weeks[..weeks.len() - 1]
    } else {
        weeks
    };
    let cn: Vec<i64> = complete.iter().map(|w| int_at(w, "n")).collect();
    let lo_i = first_extreme(cn.len(), |i| (cn[i], -(i as i64)), false)
        .expect("min() arg is an empty sequence");
    let med = median(&cn);
    // slack water: the lowest rolling four-week sum over complete weeks
    let win = complete.len().min(4);
    let sums: Vec<i64> = (0..complete.len() + 1 - win)
        .map(|i| cn[i..i + win].iter().sum())
        .collect();
    let si = first_extreme(sums.len(), |i| (sums[i], -(i as i64)), false).unwrap_or(0);
    let s_start = date(text(&complete[si], "start"));
    let s_end = date(text(&complete[si + win - 1], "start")).add_days(6);
    // date + timedelta / 2: only the timedelta's whole days move a date
    let mid = s_start.add_days(s_end.sub(&s_start).div_euclid(2));
    let sweep_share = if hw_n != 0 {
        round3(int_at(hw, "sweep") as f64 / hw_n as f64)
    } else {
        float_value(0.0)
    };
    json!({
        "hw": {
            "start": text(hw, "start"),
            "n": hw_n,
            "cause": cause,
            "cause_days": cause_days,
            "cause_share": round3(share),
            "sweep_share": sweep_share,
        },
        "lw": {"start": text(&complete[lo_i], "start"), "n": cn[lo_i]},
        "median": med,
        "slack": {
            "start": iso(s_start),
            "end": iso(s_end),
            "month": format!("{:04}-{:02}", mid.y, mid.m),
            "n": sums.get(si).copied().unwrap_or(0),
        },
    })
}

/// `circ_diff`: a − b on the 24-hour dial, in −12…12.
pub fn circ_diff(a: i64, b: i64) -> i64 {
    let d = (a - b).rem_euclid(24);
    if d > 12 { d - 24 } else { d }
}

/// `variation`: the modal commit-day hour this year and the year before, and the change between.
pub fn variation(repos: &[Value], taken: Date, min_days: i64) -> Value {
    let mut cur: Vec<(i64, i64)> = Vec::new();
    let mut prior: Vec<(i64, i64)> = Vec::new();
    fn bump(c: &mut Vec<(i64, i64)>, h: i64) {
        match c.iter_mut().find(|(k, _)| *k == h) {
            Some((_, n)) => *n += 1,
            None => c.push((h, 1)),
        }
    }
    let lo_cur = taken.add_days(-365);
    let lo_prior = taken.add_days(-730);
    for r in repos {
        for day in list(r, "days") {
            let d = date(text(day, "d"));
            let h = int_at(day, "h");
            if lo_cur < d && d <= taken {
                bump(&mut cur, h);
            } else if lo_prior < d && d <= lo_cur {
                bump(&mut prior, h);
            }
        }
    }
    let modal = |c: &[(i64, i64)]| -> Option<i64> {
        let top = c.iter().map(|(_, n)| *n).max()?;
        c.iter().filter(|(_, n)| *n == top).map(|(h, _)| *h).min()
    };
    let hour = modal(&cur);
    let prior_hour = modal(&prior);
    let basis = [
        cur.iter().map(|(_, n)| n).sum::<i64>(),
        prior.iter().map(|(_, n)| n).sum::<i64>(),
    ];
    let change = match (hour, prior_hour) {
        (Some(a), Some(b)) if basis[0] >= min_days && basis[1] >= min_days => Some(circ_diff(a, b)),
        _ => None,
    };
    json!({
        "hour": hour,
        "year": taken.y,
        "prior_hour": prior_hour,
        "annual_change": change,
        "basis_days": basis,
        "min_basis_days": min_days,
    })
}

/// Python `x == 0` for a JSON value (`0`, `0.0` and `False` all equal 0).
fn eq_zero(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Bool(b)) => !*b,
        _ => false,
    }
}

/// `Σ (r.get(key) or [0] * len)[i]` over the repos, for each slot.
fn slots(repos: &[Value], key: &str, len: usize) -> Vec<i64> {
    (0..len)
        .map(|i| {
            repos
                .iter()
                .map(|r| list(r, key).get(i).map(int).unwrap_or(0))
                .sum()
        })
        .collect()
}

/// `derive`: the derived block. Repos are copied; active/dormant, months, first_ns/last_ns and
/// main_language are written on the copies (`repos`). With a `calendar` carrying `commits_by_repo`,
/// `calendar_check` compares like with like.
pub fn derive(repos: &[Value], taken: Date, calendar: Option<&Value>, sweep_min: i64) -> Value {
    let mut repos: Vec<Value> = repos.to_vec();
    let thr = sweep_threshold(repos.len(), sweep_min);
    let sw = sweeps(&repos, thr);
    let sweep_dates: HashSet<String> = sw.iter().map(|s| text(s, "date").to_string()).collect();
    for r in repos.iter_mut() {
        let (active, dormant) = activity(r, taken, &sweep_dates);
        let (months, first_ns, last_ns) = months_without_sweeps(r, &sweep_dates);
        let lang = main_language(r.get("lines").unwrap_or(&Value::Null));
        let o = r.as_object_mut().expect("repo record is a dict");
        o.insert("active".into(), json!(active));
        o.insert("dormant".into(), json!(dormant));
        o.insert("months".into(), months);
        o.insert("first_ns".into(), json!(first_ns));
        o.insert("last_ns".into(), json!(last_ns));
        // only Rust and Python test functions are counted; no false "0 tests"
        let counted = matches!(lang.as_deref(), Some("Rust") | Some("Python"));
        o.insert("main_language".into(), json!(lang));
        if eq_zero(o.get("test_functions")) && !counted {
            o.insert("test_functions".into(), Value::Null);
        }
    }
    let weeks = weekly(&repos, taken, &sweep_dates);
    let first_commit: Option<String> = repos
        .iter()
        .filter_map(|r| r.get("first").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
        .min()
        .map(str::to_string);
    let mut offsets = Counter::default();
    for r in &repos {
        offsets.update(dict(r, "tz_offsets"));
    }
    let mut sweep_list: Vec<&String> = sweep_dates.iter().collect();
    sweep_list.sort();
    let total = |key: &str| json!(repos.iter().map(|r| int_at(r, key)).sum::<i64>());

    let mut out = Map::new();
    out.insert("commits".into(), total("commits"));
    out.insert("merges".into(), total("merges"));
    out.insert("coauthored_total".into(), coauthored_total(&repos));
    out.insert("agent_authored".into(), agent_authored(&repos));
    out.insert("all_hands".into(), total("all_hands"));
    out.insert(
        "days_surveyed".into(),
        json!(first_commit.as_deref().map(|f| taken.sub(&date(f)))),
    );
    out.insert("first_commit".into(), json!(first_commit));
    out.insert("hours".into(), json!(slots(&repos, "hours", 24)));
    out.insert("weekdays".into(), json!(slots(&repos, "weekdays", 7)));
    out.insert("tz_offsets".into(), offsets.most_common());
    out.insert(
        "variation".into(),
        variation(&repos, taken, VARIATION_MIN_DAYS),
    );
    out.insert(
        "tide".into(),
        if repos.is_empty() {
            Value::Null
        } else {
            tide(&weeks, &repos)
        },
    );
    let check = calendar
        .filter(|c| c.is_object())
        .filter(|c| c.get("commits_by_repo").is_some_and(|v| !v.is_null()))
        .map(|c| {
            let names: Vec<String> = repos.iter().map(|r| text(r, "name").to_string()).collect();
            calendar_check(&weeks, c, &names)
        });

    // Python's key order
    let mut o = Map::new();
    let mut take = |o: &mut Map<String, Value>, key: &str| {
        o.insert(key.into(), out.remove(key).unwrap());
    };
    o.insert("repos".into(), Value::Array(repos));
    for key in [
        "commits",
        "merges",
        "coauthored_total",
        "agent_authored",
        "all_hands",
        "first_commit",
        "days_surveyed",
        "hours",
        "weekdays",
    ] {
        take(&mut o, key);
    }
    o.insert("hours_basis".into(), json!("author-local commit-days"));
    take(&mut o, "tz_offsets");
    take(&mut o, "variation");
    o.insert("weeks".into(), Value::Array(weeks));
    take(&mut o, "tide");
    o.insert("sweeps".into(), Value::Array(sw));
    o.insert("sweep_dates".into(), json!(sweep_list));
    o.insert("sweep_threshold".into(), json!(thr));
    if let Some(c) = check {
        o.insert("calendar_check".into(), c);
    }
    Value::Object(o)
}

/// `coauthored_total`: Σ repos[].coauthored: `{count, share, agent, agent_share, names}`.
pub fn coauthored_total(repos: &[Value]) -> Value {
    let (mut count, mut agent, mut commits) = (0i64, 0i64, 0i64);
    let mut names = Counter::default();
    for r in repos {
        let c = r.get("coauthored").filter(|v| v.is_object());
        count += c.map(|c| int_at(c, "count")).unwrap_or(0);
        agent += c.map(|c| int_at(c, "agent")).unwrap_or(0);
        commits += int_at(r, "commits");
        names.update(c.and_then(|c| dict(c, "names")));
    }
    let share = |k: i64| {
        if commits != 0 {
            round3(k as f64 / commits as f64)
        } else {
            float_value(0.0)
        }
    };
    json!({
        "count": count,
        "share": share(count),
        "agent": agent,
        "agent_share": share(agent),
        "names": names.most_common(),
    })
}

/// `agent_authored`: commits on HEAD whose author is a coding agent (bot `others[]`, less dependency
/// and CI automation): `{total, names, automation}`.
pub fn agent_authored(repos: &[Value]) -> Value {
    let mut agents = Counter::default();
    let mut automation = Counter::default();
    for r in repos {
        for o in list(r, "others") {
            if !super::truthy(o.get("bot")) {
                continue;
            }
            let name = text(o, "name");
            let n = int_at(o, "commits");
            if AUTOMATION.contains(&name) {
                automation.add(name, n);
            } else {
                agents.add(name, n);
            }
        }
    }
    json!({
        "total": agents.total(),
        "names": agents.by_count_then_name(),
        "automation": automation.by_count_then_name(),
    })
}

/// `calendar_check`: Σ weeks[].n against the commits GitHub credits to the account in the same
/// repositories over the same window.
pub fn calendar_check(weeks: &[Value], calendar: &Value, surveyed: &[String]) -> Value {
    let by_repo = dict(calendar, "commits_by_repo");
    let cal: i64 = surveyed
        .iter()
        .map(|n| by_repo.and_then(|m| m.get(n)).map(int).unwrap_or(0))
        .sum();
    let clone: i64 = weeks.iter().map(|w| int_at(w, "n")).sum();
    let disagreement = if cal != 0 {
        round3((clone - cal).abs() as f64 / cal as f64)
    } else {
        Value::Null
    };
    json!({
        "clone": clone,
        "calendar": cal,
        "disagreement": disagreement,
        "from": calendar.get("from").cloned().unwrap_or(Value::Null),
        "to": calendar.get("to").cloned().unwrap_or(Value::Null),
        "basis": "commits by the account on the default branch of the surveyed public repositories, \
                  52 weeks: clones vs GitHub contributionsCollection",
    })
}

/// The UTC instant of a git `%aI` time, in microseconds: how Python orders aware datetimes.
fn instant(when: &str) -> i64 {
    let d = Date::from_iso(&when[..10]).expect("git %aI date");
    let num = |a: usize, z: usize| -> i64 { when[a..z].parse().expect("git %aI time") };
    let mut us = d.ordinal() * 86_400_000_000
        + (num(11, 13) * 3600 + num(14, 16) * 60 + num(17, 19)) * 1_000_000;
    let mut rest = &when[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let k = frac
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(frac.len());
        us += format!("{:0<6}", &frac[..k.min(6)])
            .parse::<i64>()
            .unwrap_or(0);
        rest = &frac[k..];
    }
    if rest.is_empty() || rest == "Z" {
        return us;
    }
    let sign = if rest.starts_with('-') { -1 } else { 1 };
    let parts: Vec<i64> = rest[1..]
        .split(':')
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let off = match parts.as_slice() {
        [hhmm] if rest.len() == 5 => (hhmm / 100) * 3600 + (hhmm % 100) * 60,
        [h] => h * 3600,
        [h, m] => h * 3600 + m * 60,
        [h, m, s, ..] => h * 3600 + m * 60 + s,
        [] => 0,
    };
    us - sign * off * 1_000_000
}

/// `str.strip()`: Python's whitespace is Unicode White_Space plus the four ASCII separators.
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// `corrections`: the profile repo's own human commits, numbered in time order, per author-local year.
pub fn corrections(commits: &[Commit], identity: Option<&Value>) -> Value {
    let default = super::default_identity();
    let ident = identity
        .filter(|v| super::truthy(Some(v)))
        .unwrap_or(&default);
    let mut mine: Vec<&Commit> = commits
        .iter()
        .filter(|c| is_ben(&c.name, &c.email, ident))
        .collect();
    mine.sort_by_key(|c| instant(&c.when));
    let mut out = Map::new();
    for (i, c) in mine.iter().enumerate() {
        let d = c.local_date();
        let title: String = py_strip(&c.subject).chars().take(120).collect();
        let entry = json!({"n": i + 1, "date": iso(d), "title": title});
        if let Value::Array(a) = out
            .entry(d.y.to_string())
            .or_insert_with(|| Value::Array(Vec::new()))
        {
            a.push(entry);
        }
    }
    Value::Object(out)
}

/// `unsurveyed`: GraphQL repos that returned no history, plus clone failures with no cached record.
pub fn unsurveyed(known: &[String], surveyed: &[String], failed: &[String]) -> Value {
    let have: HashSet<&String> = surveyed.iter().collect();
    let mut out: Vec<(&String, &str)> = failed
        .iter()
        .filter(|n| !have.contains(n))
        .map(|n| (n, "clone failed"))
        .collect();
    out.extend(
        known
            .iter()
            .filter(|n| !have.contains(n) && !failed.contains(n))
            .map(|n| (n, "no history")),
    );
    out.sort_by(|a, b| a.0.cmp(b.0));
    Value::Array(
        out.into_iter()
            .map(|(n, r)| json!({"name": n, "reason": r}))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_and_dial() {
        assert_eq!(sweep_threshold(0, 5), 5);
        assert_eq!(sweep_threshold(1, 5), 2);
        assert_eq!(sweep_threshold(9, 5), 3);
        assert_eq!(sweep_threshold(22, 5), 5);
        assert_eq!(circ_diff(1, 23), 2);
        assert_eq!(circ_diff(23, 1), -2);
        assert_eq!(circ_diff(12, 0), 12);
        assert_eq!(circ_diff(13, 0), -11);
    }

    #[test]
    fn instants_order_by_utc() {
        assert!(instant("2026-03-01T22:00:00+02:00") < instant("2026-03-01T21:00:00+00:00"));
        assert_eq!(
            instant("2026-03-01T22:00:00+02:00"),
            instant("2026-03-01T20:00:00Z")
        );
    }
}
