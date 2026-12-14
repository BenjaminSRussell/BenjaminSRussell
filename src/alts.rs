//! The sheets' `alt(data, cfg)` text (hero, soundings, approaches, log, instruments, footer), which the README
//! prints inside the picture blocks. Ports of the `alt()` functions and the data planning they call.

use crate::date::{Date, MONTHS_MIXED};
use crate::logsim;
use crate::pyv::*;
use serde_json::Value;
use std::path::Path;

/// `None`: no such sheet module (Python's ImportError, which the README treats like any failure).
pub fn alt(sheet: &str, data: &Value, cfg: &Value, repo_root: &Path) -> Option<PyResult<String>> {
    Some(match sheet {
        "hero" => hero_alt(data, cfg),
        "soundings" => soundings_alt(data, cfg),
        "approaches" => Ok("Sheet 3, Approaches: rustmapper's survey ground and the buoyed channel into Scrapy Harbor. \
The soundings fill in behind the vessel."
            .to_string()),
        "log" => log_alt(data, cfg, repo_root),
        "instruments" => instruments_alt(cfg),
        "footer" => footer_alt(data),
        _ => return None,
    })
}

fn repo_count_or_len(data: &Value) -> PyResult<i128> {
    let rc = get(data, "repo_count");
    if truthy(rc) {
        int_of(rc)
    } else {
        Ok(list(get(data, "repos")).len() as i128)
    }
}

fn footer_alt(data: &Value) -> PyResult<String> {
    let n = repo_count_or_len(data)?;
    Ok(format!(
        "Limit of survey: hatched ground beyond a dotted line, a sailboat anchored at it, {n} repositories charted. \
The chart ends here; the web doesn't."
    ))
}

fn instruments_alt(cfg: &Value) -> PyResult<String> {
    let fv = get(cfg, "fittings");
    let f: &Value = if truthy(fv) { fv } else { &Value::Null };
    let groups_v = if f.is_null() {
        &Value::Null
    } else {
        sget(f, "groups")?
    };
    let default = [
        ["LEAD", "Languages"],
        ["LOG", "Stores and queues"],
        ["LOOKOUT", "Deck"],
    ];
    let raw: Vec<Value> = if truthy(groups_v) {
        as_seq(groups_v)?
    } else {
        default.iter().map(|g| Value::from(g.to_vec())).collect()
    };
    // groups = [tuple(g) for g in ...] converts every group first
    let mut groups: Vec<Vec<Value>> = Vec::new();
    for g in &raw {
        groups.push(as_seq(g)?);
    }
    let items_v = if f.is_null() {
        &Value::Null
    } else {
        sget(f, "items")?
    };
    let mut n_items = 0;
    if truthy(items_v) {
        for i in as_seq(items_v)? {
            if !i.is_object() {
                return Err(PyErr::value(
                    "dictionary update sequence element has wrong length",
                ));
            }
            n_items += 1;
        }
    }
    let mut glosses: Vec<String> = Vec::new();
    for g in groups.iter().take(3) {
        let second = g
            .get(1)
            .ok_or_else(|| PyErr::other("IndexError: tuple index out of range"))?;
        glosses.push(to_str(second).to_lowercase());
    }
    if glosses.is_empty() {
        glosses = vec![
            "languages".into(),
            "stores and queues".into(),
            "deck".into(),
        ];
    }
    Ok(format!(
        "Instruments carried, {n_items} fittings: {}; dated by first commit. Bold: underway this quarter; the rest when asked.",
        glosses.join(", ")
    ))
}

// ------------------------------------------------------------------------------------------------ hero

fn iso(v: &Value) -> Option<Date> {
    let s = if v.is_null() { return None } else { to_str(v) };
    Date::from_iso(&char_slice(&s, 0, 10))
}

fn next_month(d: Date) -> Date {
    Date {
        y: d.y + (d.m / 12) as i32,
        m: d.m % 12 + 1,
        d: 1,
    }
}

fn month_date(d: Date) -> String {
    format!("{} {}", MONTHS_MIXED[(d.m - 1) as usize], d.y)
}

struct Row {
    repo: String,
    name: String,
    dates: Vec<String>,
}

struct Plan {
    rows: Vec<Row>,
    more: Option<Row>,
    repo_count: i128,
}

fn sweep_set(data: &Value) -> PyResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let sd = get(data, "sweep_dates");
    if truthy(sd) {
        for d in as_seq(sd)? {
            out.push(char_slice(&to_str(&d), 0, 10));
        }
    }
    let sw = get(data, "sweeps");
    if truthy(sw) {
        for s in as_seq(sw)? {
            if truthy(sget(&s, "date")?) {
                out.push(char_slice(&to_str(get(&s, "date")), 0, 10));
            }
        }
    }
    Ok(out)
}

/// `main_language(repo)`: evaluated for its possible exceptions (the alt does not print it).
fn main_language_check(repo: &Value) -> PyResult<()> {
    if truthy(sget(repo, "main_language")?) {
        return Ok(());
    }
    let lines = get(repo, "lines");
    let lines = if truthy(lines) { lines } else { &Value::Null };
    if let Value::Object(o) = lines {
        // max(sorted(lines), key=lambda k: lines[k]) needs mutually orderable values
        let all_num = o.values().all(is_num);
        let all_str = o.values().all(|v| v.is_string());
        if !(all_num || all_str) {
            return Err(PyErr::other(
                "TypeError: '>' not supported between instances",
            ));
        }
    }
    Ok(())
}

fn plan_rows(data: &Value, cfg: &Value) -> PyResult<Plan> {
    let hero_cfg = get(cfg, "hero");
    let named_min = if has(hero_cfg, "named_min") {
        int_of(get(hero_cfg, "named_min"))?
    } else {
        5
    };
    let aliases = get(hero_cfg, "aliases");
    let profile = {
        let l = get(data, "login");
        if truthy(l) {
            to_str(l)
        } else {
            let cl = get(get(cfg, "chart"), "login");
            if truthy(cl) {
                to_str(cl)
            } else {
                String::new()
            }
        }
    };
    let sweeps = sweep_set(data)?;
    let repos_v = get(data, "repos");
    let repos: Vec<Value> = if truthy(repos_v) {
        as_seq(repos_v)?
    } else {
        vec![]
    };
    if repos.is_empty() {
        return Err(PyErr::other(
            "RuntimeError: hero: stats.json carries no repositories",
        ));
    }
    let mut any_days = false;
    for r in &repos {
        if truthy(sget(r, "days")?) {
            any_days = true;
            break;
        }
    }
    if !any_days {
        return Err(PyErr::other("RuntimeError: hero: no commit-days"));
    }
    let mut named: Vec<Row> = Vec::new();
    let mut rest: Vec<Row> = Vec::new();
    for r in &repos {
        // the sort key calls `.lower()` on the printed name, which only a string has
        let rname = match idx(r, "name")? {
            Value::String(s) => s.clone(),
            _ => {
                return Err(PyErr::other(
                    "AttributeError: object has no attribute 'lower'",
                ));
            }
        };
        let mut days: Vec<String> = Vec::new();
        let dv = get(r, "days");
        let day_items = if truthy(dv) { as_seq(dv)? } else { vec![] };
        for d in &day_items {
            let dd = sget(d, "d")?;
            if truthy(dd) {
                let day = char_slice(&to_str(dd), 0, 10);
                if !sweeps.contains(&day) {
                    days.push(day);
                }
            }
        }
        days.sort();
        days.dedup();
        main_language_check(r)?;
        let display = match get(aliases, &rname) {
            Value::Null => rname.clone(),
            v => to_str(v),
        };
        let n_days = days.len() as i128;
        let rec = Row {
            repo: rname.clone(),
            name: display,
            dates: days,
        };
        if n_days > 0 && n_days >= named_min && rname != profile {
            named.push(rec);
        } else {
            rest.push(rec);
        }
    }
    let sort_key = |a: &Row, b: &Row| {
        b.dates
            .len()
            .cmp(&a.dates.len())
            .then_with(|| a.repo.to_lowercase().cmp(&b.repo.to_lowercase()))
    };
    named.sort_by(sort_key);
    rest.sort_by(sort_key);
    let total = repo_count_or_len(data)?;
    let n_more = std::cmp::max(total - named.len() as i128, rest.len() as i128);
    let more = if n_more != 0 {
        let mut dates: Vec<String> = rest.iter().flat_map(|t| t.dates.iter().cloned()).collect();
        dates.sort();
        Some(Row {
            repo: String::new(),
            name: format!("{n_more} more"),
            dates,
        })
    } else {
        None
    };
    // the light: float(claim["value"]) can raise
    let claims = get(data, "claims");
    let claim_raw = if truthy(claims) {
        sget(claims, "scrape_interval")?
    } else {
        &Value::Null
    };
    let claim = if truthy(claim_raw) {
        claim_raw
    } else {
        &Value::Null
    };
    if truthy(claim) {
        sget(claim, "measured")?;
    }
    if truthy(get(claim, "measured")) && truthy(get(claim, "sha")) && !get(claim, "value").is_null()
    {
        let src = to_str(get(claim, "source"));
        let src_repo = src.split(':').next().unwrap_or("");
        if named.iter().any(|t| t.repo == src_repo) {
            float_of(get(claim, "value"))?;
        }
    }
    Ok(Plan {
        rows: named,
        more,
        repo_count: total,
    })
}

fn axis_span(data: &Value, plan: &Plan) -> PyResult<(Date, Date)> {
    let mut firsts: Vec<&String> = Vec::new();
    for t in plan.rows.iter().chain(plan.more.iter()) {
        if let Some(f) = t.dates.first() {
            firsts.push(f);
        }
    }
    let t0 = match firsts.iter().min() {
        Some(m) => iso(&Value::String((*m).clone())),
        None => iso(get(data, "first_commit")),
    };
    let t1 = iso(get(data, "taken")).or_else(|| iso(get(data, "updated_at")));
    let (Some(t0), Some(t1)) = (t0, t1) else {
        return Err(PyErr::other(
            "RuntimeError: hero: no survey date or first commit-day",
        ));
    };
    let t0 = t0.with_day(1);
    let t0 = t0.add_days(-t0.weekday());
    if t1 <= t0 {
        return Err(PyErr::other(
            "RuntimeError: survey date is not after the first week",
        ));
    }
    Ok((t0, t1))
}

fn quiet_stretch(plan: &Plan, t0: Date, t1: Date) -> Option<(Date, Date)> {
    let mut per: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for t in plan.rows.iter().chain(plan.more.iter()) {
        for d in &t.dates {
            *per.entry(char_slice(d, 0, 7)).or_insert(0) += 1;
        }
    }
    let mut best: Option<Vec<Date>> = None;
    let mut cur: Vec<Date> = Vec::new();
    let mut m = if t0.d == 1 { t0 } else { next_month(t0) };
    while next_month(m) <= t1 {
        let key = format!("{:04}-{:02}", m.y, m.m);
        if per.get(&key).copied().unwrap_or(0) <= 1 {
            cur.push(m);
            if best.as_ref().is_none_or(|b| cur.len() > b.len()) {
                best = Some(cur.clone());
            }
        } else {
            cur.clear();
        }
        m = next_month(m);
    }
    match best {
        Some(b) if b.len() >= 3 => Some((b[0], *b.last().unwrap())),
        _ => None,
    }
}

/// (repo count, the two busiest names, axis start, axis end, quiet stretch)
type HeroFacts = (
    i128,
    Vec<String>,
    Option<Date>,
    Option<Date>,
    Option<(Date, Date)>,
);

fn hero_alt(data: &Value, cfg: &Value) -> PyResult<String> {
    let planned = (|| -> PyResult<HeroFacts> {
        let plan = plan_rows(data, cfg)?;
        let (t0, t1) = axis_span(data, &plan)?;
        let names: Vec<String> = plan.rows.iter().take(2).map(|t| t.name.clone()).collect();
        let quiet = quiet_stretch(&plan, t0, t1);
        Ok((plan.repo_count, names, Some(t0), Some(t1), quiet))
    })();
    let (n, names, t0, t1, quiet) = match planned {
        Ok(p) => p,
        Err(_) => (repo_count_or_len(data)?, vec![], None, None, None),
    };
    let first = t0.map(|t| t.add_days(6));
    let span = match (first, t1) {
        (Some(f), Some(t)) => format!(", {} to {}", month_date(f), month_date(t)),
        _ => String::new(),
    };
    let busy = if names.is_empty() {
        String::new()
    } else {
        format!(": {} busiest", names.join(" and "))
    };
    let q = match quiet {
        Some((a, b)) => format!(
            ", quiet {} to {} {}",
            MONTHS_MIXED[(a.m - 1) as usize],
            MONTHS_MIXED[(b.m - 1) as usize],
            b.y
        ),
        None => String::new(),
    };
    Ok(format!(
        "Ben Russell's {n} repositories by week{span}{busy}{q}. The rest share one row."
    ))
}

// ------------------------------------------------------------------------------------------------ soundings

const MONTHS3: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `MONTHS[k]` with Python's negative indexing.
fn month_idx(k: i128) -> PyResult<&'static str> {
    let i = if k < 0 { k + 12 } else { k };
    if (0..12).contains(&i) {
        Ok(MONTHS3[i as usize])
    } else {
        Err(PyErr::other("IndexError: tuple index out of range"))
    }
}

fn dm(iso: &str) -> PyResult<String> {
    let head = char_slice(iso, 0, 10);
    let parts: Vec<&str> = head.split('-').collect();
    if parts.len() != 3 {
        return Err(PyErr::value("not enough values to unpack"));
    }
    let m = int_of_str(parts[1])?;
    let d = int_of_str(parts[2])?;
    Ok(format!("{d} {}", month_idx(m - 1)?))
}

fn days_between(a: &str, b: &str) -> i64 {
    match (
        Date::from_iso(&char_slice(b, 0, 10)),
        Date::from_iso(&char_slice(a, 0, 10)),
    ) {
        (Some(b), Some(a)) => b.sub(&a),
        _ => 1_000_000,
    }
}

struct Tide {
    starts: Vec<String>,
    hw_i: usize,
    hw_n: i128,
    lw_n: i128,
    median: i128,
    cause: String,
}

fn display_name(repo: &str) -> String {
    if repo.contains('_') {
        repo.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        repo.to_string()
    }
}

fn kind_of(r: f64, active: bool, alias: &str) -> &'static str {
    if alias.to_lowercase() == "scrapy" {
        return "harbour";
    }
    if r < 16.0 {
        return "islet";
    }
    if active { "shoal" } else { "island" }
}

fn gaz_kind(repo: &Value, spec: &Value) -> PyResult<&'static str> {
    let commits = if truthy(get(repo, "commits")) {
        int_of(get(repo, "commits"))?
    } else {
        0
    };
    let r0 = (32.2 * (commits.max(0) as f64) / std::f64::consts::PI).sqrt();
    let k = get(spec, "kind");
    if truthy(get(repo, "archived")) {
        return Ok("wreck");
    }
    if let Value::String(k) = k {
        match k.as_str() {
            "vessel" | "bank" => return Ok("shoal"),
            "harbour" => return Ok("harbour"),
            "shoal" => return Ok("shoal"),
            "island" => return Ok("island"),
            "islet" => return Ok("islet"),
            _ => {}
        }
    }
    let alias = {
        let first = list(get(spec, "aliases"))
            .first()
            .cloned()
            .unwrap_or(Value::Null);
        if truthy(&first) {
            to_str(&first)
        } else {
            to_str(idx(repo, "name")?)
        }
    };
    let k = kind_of(r0, truthy(get(repo, "active")), &alias);
    Ok(if k == "islet" && r0 >= 16.0 {
        "island"
    } else {
        k
    })
}

fn gaz_name(repo: &Value, spec: &Value) -> PyResult<String> {
    let a = get(spec, "aliases");
    let aliases = if truthy(a) { a } else { get(repo, "aliases") };
    if truthy(aliases) {
        return match list(aliases).first() {
            Some(f) => Ok(to_str(f)),
            None => Err(PyErr::other("IndexError")),
        };
    }
    let k = gaz_kind(repo, spec)?;
    let base = display_name(&to_str(idx(repo, "name")?));
    Ok(match k {
        "shoal" => format!("{base} Shoal"),
        "island" => format!("{base} I."),
        _ => base,
    })
}

/// `gazetteer.name_of(repo_name, data, cfg)`: the one chart name for a repository (the hero and sheet 2 print it).
pub fn chart_name(name: &str, data: &Value, cfg: &Value) -> PyResult<String> {
    let repos = get(data, "repos");
    let repo_items: Vec<Value> = if has(data, "repos") {
        as_seq(repos)?
    } else {
        vec![]
    };
    let mut rec: Option<&Value> = None;
    for r in &repo_items {
        if to_str(idx(r, "name")?) == name {
            rec = Some(r);
            break;
        }
    }
    let Some(rec) = rec else {
        return Ok(display_name(name));
    };
    let feats: Vec<Value> = if has(cfg, "features") {
        as_seq(get(cfg, "features"))?
    } else {
        vec![]
    };
    let mut spec: &Value = &Value::Null;
    let mut all_specs: Vec<(String, &Value)> = Vec::new();
    for f in &feats {
        all_specs.push((to_str(idx(f, "repo")?), f));
    }
    for (k, f) in &all_specs {
        if k == name {
            spec = f; // later duplicates win, as in the dict comprehension
        }
    }
    gaz_name(rec, spec)
}

fn tide(data: &Value) -> PyResult<Tide> {
    let weeks_v = get(data, "weeks");
    let weeks: Vec<Value> = if truthy(weeks_v) {
        match weeks_v {
            Value::Array(a) => a.clone(),
            Value::String(_) | Value::Object(_) => as_seq(weeks_v)?,
            _ => return Err(PyErr::other("TypeError: object of type has no len()")),
        }
    } else {
        vec![]
    };
    let weeks = weeks.as_slice();
    if weeks.len() < 2 {
        return Err(PyErr::value("no soundings: stats.json carries no weeks[]"));
    }
    for w in weeks {
        let has_n = match w {
            Value::Object(o) => o.contains_key("n"),
            Value::String(s) => s.contains('n'),
            Value::Array(a) => a.iter().any(|x| x == &Value::String("n".into())),
            _ => return Err(PyErr::other("TypeError: argument of type is not iterable")),
        };
        if !has_n {
            return Err(PyErr::value(
                "no soundings: stats.json carries no weeks[] (the build refuses an even spread)",
            ));
        }
    }
    let ns: Vec<i128> = weeks
        .iter()
        .map(|w| int_of(idx(w, "n")?))
        .collect::<PyResult<_>>()?;
    let mut starts: Vec<String> = Vec::new();
    for w in weeks {
        let sv = sget(w, "start")?;
        starts.push(if has(w, "start") {
            to_str(sv)
        } else {
            String::new()
        });
    }
    let t = get(data, "tide");
    let or_obj = |v: &Value| {
        if truthy(v) {
            v.clone()
        } else {
            Value::Object(Default::default())
        }
    };
    let tide = or_obj(t);
    let hw = or_obj(sget(&tide, "hw")?);
    let lw = or_obj(sget(&tide, "lw")?);
    let slack = or_obj(sget(&tide, "slack")?);
    sget(&hw, "start")?;
    sget(&lw, "start")?;
    sget(&slack, "start")?;
    let pos = |v: &Value| -> Option<usize> {
        match v {
            Value::String(s) => starts.iter().position(|x| x == s),
            _ => None,
        }
    };
    let hw_i = match pos(get(&hw, "start")) {
        Some(i) => i,
        None => {
            let mut best = 0;
            for i in 0..ns.len() {
                if ns[i] > ns[best] {
                    best = i;
                }
            }
            best
        }
    };
    let hw_n = if has(&hw, "n") {
        int_of(get(&hw, "n"))?
    } else {
        ns[hw_i]
    };
    let body = &ns[..ns.len() - 1];
    let lw_i = match pos(get(&lw, "start")) {
        Some(i) => i,
        None => {
            let mut best = 0;
            for i in 0..body.len() {
                if body[i] < body[best] {
                    best = i;
                }
            }
            best
        }
    };
    let lw_n = if has(&lw, "n") {
        int_of(get(&lw, "n"))?
    } else {
        ns[lw_i]
    };
    let median = {
        let m = get(&tide, "median");
        if m.is_null() {
            let mut s = body.to_vec();
            s.sort();
            s[s.len() / 2]
        } else {
            int_of(m)?
        }
    };
    let s0 = match pos(get(&slack, "start")) {
        Some(i) => i,
        None => {
            let (mut best, mut s0): (Option<i128>, usize) = (None, 0);
            let upto = std::cmp::max(1, body.len() as i64 - 3) as usize;
            for i in 0..upto {
                let tot: i128 = body[i..std::cmp::min(i + 4, body.len())].iter().sum();
                if best.is_none_or(|b| tot < b) {
                    best = Some(tot);
                    s0 = i;
                }
            }
            s0
        }
    };
    let cause: String = {
        let c = get(&hw, "cause");
        if truthy(c) {
            to_str(c)
        } else {
            let wr = sget(&weeks[hw_i], "repos")?;
            if truthy(wr) && !wr.is_object() {
                return Err(PyErr::other("AttributeError: no attribute 'items'"));
            }
            let mut entries: Vec<(String, f64)> = Vec::new();
            if truthy(wr) {
                for (k, v) in items(wr) {
                    entries.push((
                        k.clone(),
                        as_f64(v).ok_or_else(|| PyErr::other("TypeError: '>' not supported"))?,
                    ));
                }
            } else {
                entries.push((String::new(), 0.0));
            }
            let mut best = 0;
            for i in 0..entries.len() {
                if entries[i].1 > entries[best].1 {
                    best = i;
                }
            }
            entries[best].0.clone()
        }
    };
    // sprint (only for its possible ValueError)
    let mut repos_by_name: std::collections::HashMap<String, &Value> =
        std::collections::HashMap::new();
    let repos_all = if truthy(get(data, "repos")) {
        as_seq(get(data, "repos"))?
    } else {
        vec![]
    };
    for r in &repos_all {
        repos_by_name.insert(to_str(idx(r, "name")?), r);
    }
    if let Some(cr) = repos_by_name.get(&cause)
        && truthy(get(cr, "first"))
        && truthy(get(cr, "last"))
        && {
            // b[:10] on a non-string raises TypeError, which `except ValueError` does not catch
            if !get(cr, "first").is_string() || !get(cr, "last").is_string() {
                return Err(PyErr::other("TypeError: object is not subscriptable"));
            }
            days_between(&to_str(get(cr, "first")), &to_str(get(cr, "last"))) <= 14
        }
    {
        let cd = get(cr, "commit_days");
        let cause_days = get(&hw, "cause_days");
        let v = if truthy(cd) {
            cd
        } else if truthy(cause_days) {
            cause_days
        } else {
            &Value::from(0)
        };
        if int_of(v)? == 0 {
            // days_between + 1: no further failure possible
        }
    }
    let slack_month = {
        let m = get(&slack, "month");
        if truthy(m) {
            match m {
                Value::String(s) => s.clone(),
                _ => return Err(PyErr::other("TypeError: object is not subscriptable")),
            }
        } else {
            char_slice(&starts[s0], 0, 7)
        }
    };
    // MONTHS[int(slack_month[5:7]) - 1] must resolve (it can raise)
    month_idx(int_of_str(&char_slice(&slack_month, 5, 7))? - 1)?;
    Ok(Tide {
        starts,
        hw_i,
        hw_n,
        lw_n,
        median,
        cause,
    })
}

fn soundings_alt(data: &Value, cfg: &Value) -> PyResult<String> {
    let td = match tide(data) {
        Ok(t) => t,
        Err(PyErr::Value(_)) => {
            return Ok("Tide table of weekly commits, fifty-two weeks, high and low water dated. Every week sounded.".into());
        }
        Err(e) => return Err(e),
    };
    let n = |v: i128| group_thousands(v);
    let alt_for = |cause: &str| -> PyResult<String> {
        Ok(format!(
            "Tide table of commits: high water {}, week of {}, {cause}; low water {}; typical week {}. Every week sounded.",
            n(td.hw_n),
            dm(&td.starts[td.hw_i])?,
            n(td.lw_n),
            n(td.median)
        ))
    };
    let text = alt_for(&chart_name(&td.cause, data, cfg)?)?;
    if split_ws(&text).len() > 25 {
        return alt_for(&td.cause);
    }
    Ok(text)
}

// ------------------------------------------------------------------------------------------------ log

fn log_alt(_data: &Value, cfg: &Value, repo_root: &Path) -> PyResult<String> {
    let fallback = "Ship's log on ruled paper: one rustmapper crawl, computed from settings, unsigned. Types once; only the cursor keeps time.";
    let p = {
        let v = get(get(cfg, "log"), "path");
        if has(get(cfg, "log"), "path") {
            to_str(v)
        } else {
            "assets/log.json".to_string()
        }
    };
    let text = match std::fs::read_to_string(repo_root.join(p)) {
        Ok(t) => t,
        Err(_) => return Ok(fallback.into()),
    };
    let log: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Ok(fallback.into()),
    };
    let (rows, close, _start) = match logsim::rows(&log) {
        Ok(r) => r,
        Err(PyErr::Value(_)) => return Ok(fallback.into()),
        Err(e) => match &e {
            PyErr::Other(m) if m.starts_with("KeyError") => return Ok(fallback.into()),
            _ => return Err(e),
        },
    };
    let total = rows
        .iter()
        .filter_map(|r| r.log)
        .fold(0i128, |a, b| a.max(b));
    let so = get(&log, "signoff");
    let hosts = {
        let h = get(&log, "hosts");
        if truthy(h) { int_of(h)? } else { 1 }
    };
    let closed = if truthy(get(&log, "measured")) {
        let ini = if has(so, "initials") {
            to_str(get(so, "initials"))
        } else {
            "B.S.R.".to_string()
        };
        format!("closed {close} by {ini}")
    } else {
        format!("closed {close}, computed from settings, unsigned")
    };
    let vessel = if has(&log, "vessel") {
        to_str(get(&log, "vessel"))
    } else {
        "rustmapper".into()
    };
    let version = if has(&log, "version") {
        to_str(get(&log, "version"))
    } else {
        String::new()
    };
    Ok(format!(
        "Ship's log, {vessel} {version}: one crawl, {} URLs on {hosts} host{}, {closed}. Types once; only the cursor keeps time.",
        group_thousands(total),
        if hosts != 1 { "s" } else { "" }
    ))
}
