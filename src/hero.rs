//! Port of `scripts/sheets/hero.py`: the coast of the year, by the week (plan, layout, banks, shallows,
//! lettering, the light and the mark, the axis, the title block, the report).

use crate::chartlib::{self as c, Jitter, Pt};
use crate::date::Date;
use crate::edition::{self as E, Edition};
use crate::pyfmt::{Num, float_value, round_n};
use crate::pyv::{self, PyErr, float_of, get, int_of, repr, to_str, truthy};
use crate::timeline::Timeline;
use crate::tokens;
use crate::typeset::{Opts, Typeset};
use serde_json::{Map, Value, json};

pub const NAME: &str = "hero";
pub const KIND: &str = "chart";

pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 1126)
    } else {
        (1280, 624)
    }
}

pub static BREAKS: &[(&str, &str, &str)] = &[
    (
        "Caps lines in role `label`",
        "the role line, the fine print, the row names, tags and figures, the axis and the foot are set through role `label` with explicit tracking (desk 1.6, phone 1.0); no run uses `label-caps`",
        "check_type allows one label-caps run per sheet; the sheet has a dozen caps lines",
    ),
    (
        "Name at 88 on the desk (D1: display size)",
        "the desk name is set at 88 (phone 132); under it only the role line and the fine print",
        "the desk title column is 56–386 px; the name at 141 is 516 px wide",
    ),
    (
        "Weekly bins (F1.1)",
        "a week with commit-days (sweep days out) is land for that week only; half-thickness = k × days, one k for the sheet, the busiest week filling 0.8 of the bank band (desk: the row pitch; phone: the band under the name line); no floor, so one day is an islet",
        "a month-long bar for one commit drew the work bigger than it was (review-data §3.1, review-skeptic §3.4)",
    ),
    (
        "Shallows along every coast (F1.2)",
        "two tints of water (shallow_b to 3.5 px, shallow_a to 7 px) are the exact 2-D buffer of the land; the paper is the open water",
        "land, shallows and water read as a chart at a glance, without a word",
    ),
    (
        "Desk name column",
        "on the desk the row names, tags and figures sit in a column between the title block and the banks, so the busiest week can fill 0.8 of the pitch and no name can meet land",
        "a name line over the banks would cost a third of every row's height",
    ),
    (
        "Phone name line",
        "on the phone each row's name line is the top of the row's band and the banks sit below it",
        "the phone has no width for a name column",
    ),
    (
        "Rows add up (F1.3)",
        "the last row is `N MORE` with N = repo_count − named rows: every repository not named, including the profile repository and those whose only days are sweep days; its land is drawn from those with days",
        "21 repositories on the title line must be 21 on the sheet",
    ),
    (
        "Survey date at the last tick (F1.8)",
        "the axis ends 14 px inside the border at the survey date, lettered `9 OCT` on the year line; the survey month, cut short, carries no initial",
        "a partial month's letter ran into the neat line",
    ),
    (
        "Mark lettering in the water",
        "the light's character and the edition label are set at least 8 px from every coast (right, left, above or below the mark, first clear in that order), with a hairline leader",
        "lettering over a coast is unreadable at 390 px",
    ),
    (
        "Light character upright",
        "`Fl 30s` is set upright in role `label`",
        "every printed figure on the sheet is measured and upright (D5)",
    ),
    (
        "Vignette clipped to its row",
        "the coast vignette is clipped to the row's band",
        "a real vignette stops at the next coast",
    ),
    (
        "No draw-in, no opening",
        "the whole sheet is on the paper at t = 0; motion.opening_end_s is 0 and coverage at 0 s is that of the still",
        "D1: the light is the only thing that moves",
    ),
    (
        "No pencil note, no no-sounding note",
        "a cache-failed run prints nothing extra: the date in the fine print is the survey date the figures carry",
        "the pencil note is cut (D6); a stale date is itself the honest statement",
    ),
];

const INSIDE: i64 = 14;
const FILL: f64 = 0.8;
const NAMED_MIN_DEFAULT: i64 = 5;
const SHALLOWS: [(f64, &str); 2] = [(7.0, "shallow_a"), (3.5, "shallow_b")];
const VIGNETTE_MIN: i64 = 15;
const VIGNETTE_HALF: f64 = 12.0;
const STEP: f64 = 2.0;
const JITTER: f64 = 0.4;
const CLEAR: f64 = 8.0;
const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const MONTHS_MIXED: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A Python exception as `"Type: message"`.
pub type HResult<T> = Result<T, String>;

/// What `alt()` reads from the plan: repo count, the two busiest names, the axis span and the quiet stretch.
type AltFacts = (i64, Vec<String>, Date, Date, Option<(Date, Date)>);

fn py(e: PyErr) -> String {
    match e {
        PyErr::Value(m) => format!("ValueError: {m}"),
        PyErr::Other(m) => m,
    }
}

fn runtime(m: impl Into<String>) -> String {
    format!("RuntimeError: {}", m.into())
}

struct Layout {
    title_x: i64,
    name_y: i64,
    role_y: &'static [i64],
    role_size: Option<i64>,
    fine_y: [i64; 2],
    box_: [i64; 4],
    x_name: i64,
    x_fig: Option<i64>,
    x0: i64,
    top: i64,
    pitch: i64,
    name_dy: Option<i64>,
    bank_dy: i64,
    gap: i64,
    axis_y: i64,
    letters: i64,
    years: i64,
    rules: (i64, i64),
    track: f64,
    name_size: i64,
    name_track: f64,
    light_r: f64,
    light_core: f64,
    light_flare: f64,
    halo: (i64, i64),
}

fn layout(sc: &str) -> Layout {
    if sc == "phone" {
        Layout {
            title_x: 36,
            name_y: 146,
            role_y: &[230, 266],
            role_size: Some(30),
            fine_y: [304, 336],
            box_: [30, 30, 668, 318],
            x_name: 36,
            x_fig: None,
            x0: 36,
            top: 360,
            pitch: 96,
            name_dy: Some(24),
            bank_dy: 32,
            gap: 10,
            axis_y: 1042,
            letters: 1070,
            years: 1098,
            rules: (14, 19),
            track: 1.0,
            name_size: 132,
            name_track: -2.0,
            light_r: 9.0,
            light_core: 3.4,
            light_flare: 1.5,
            halo: (13, 18),
        }
    } else {
        Layout {
            title_x: 56,
            name_y: 132,
            role_y: &[196, 222],
            role_size: None,
            fine_y: [262, 288],
            box_: [52, 44, 338, 256],
            x_name: 400,
            x_fig: Some(630),
            x0: 648,
            top: 50,
            pitch: 68,
            name_dy: None,
            bank_dy: 0,
            gap: 0,
            axis_y: 536,
            letters: 558,
            years: 582,
            rules: (24, 30),
            track: 1.6,
            name_size: 88,
            name_track: -1.5,
            light_r: 7.0,
            light_core: 2.6,
            light_flare: 1.2,
            halo: (10, 14),
        }
    }
}

fn date_str(iso: &str) -> HResult<String> {
    let ch: Vec<char> = iso.chars().collect();
    let sl =
        |a: usize, b: usize| -> String { ch[a.min(ch.len())..b.min(ch.len())].iter().collect() };
    let y = sl(0, 4);
    let m = pyv::int_of_str(&sl(5, 7)).map_err(py)?;
    let d = pyv::int_of_str(&sl(8, 10)).map_err(py)?;
    let mi = m - 1;
    let mi = if mi < 0 { mi + 12 } else { mi };
    let mon = MONTHS_MIXED
        .get(mi as usize)
        .ok_or_else(|| "IndexError: list index out of range".to_string())?;
    Ok(format!("{d} {mon} {y}"))
}

fn month_date(d: &Date) -> String {
    format!("{} {}", MONTHS_MIXED[(d.m - 1) as usize], d.y)
}

fn iso_of(s: &Value) -> Option<Date> {
    let st = to_str(s);
    Date::from_iso(&pyv::char_slice(&st, 0, 10))
}

fn iso_str(s: &str) -> Option<Date> {
    Date::from_iso(&pyv::char_slice(s, 0, 10))
}

fn next_month(d: &Date) -> Date {
    Date {
        y: d.y + (d.m / 12) as i32,
        m: d.m % 12 + 1,
        d: 1,
    }
}

fn isoformat(d: &Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

/// Fritsch–Carlson monotone cubic sampler.
struct Monotone {
    xs: Vec<f64>,
    ys: Vec<f64>,
    h: Vec<f64>,
    m: Vec<f64>,
}

impl Monotone {
    fn new(xs: &[f64], ys: &[f64]) -> Monotone {
        let n = xs.len();
        if n == 1 {
            return Monotone {
                xs: xs.to_vec(),
                ys: ys.to_vec(),
                h: vec![],
                m: vec![],
            };
        }
        let h: Vec<f64> = (0..n - 1).map(|i| xs[i + 1] - xs[i]).collect();
        let d: Vec<f64> = (0..n - 1)
            .map(|i| {
                if h[i] != 0.0 {
                    (ys[i + 1] - ys[i]) / h[i]
                } else {
                    0.0
                }
            })
            .collect();
        let mut m = vec![0.0; n];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for i in 1..n - 1 {
            if d[i - 1] * d[i] <= 0.0 {
                m[i] = 0.0;
            } else {
                let (w1, w2) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
                m[i] = (w1 + w2) / (w1 / d[i - 1] + w2 / d[i]);
            }
        }
        for i in 0..n - 1 {
            if d[i] == 0.0 {
                m[i] = 0.0;
                m[i + 1] = 0.0;
            } else {
                let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
                let s = a * a + b * b;
                if s > 9.0 {
                    let t = 3.0 / s.sqrt();
                    m[i] = t * a * d[i];
                    m[i + 1] = t * b * d[i];
                }
            }
        }
        Monotone {
            xs: xs.to_vec(),
            ys: ys.to_vec(),
            h,
            m,
        }
    }

    fn at(&self, x: f64) -> f64 {
        let (xs, ys) = (&self.xs, &self.ys);
        let n = xs.len();
        if n == 1 {
            return ys[0];
        }
        if x <= xs[0] {
            return ys[0];
        }
        if x >= xs[n - 1] {
            return ys[n - 1];
        }
        let mut i = 0;
        while i < n - 2 && x > xs[i + 1] {
            i += 1;
        }
        let hh = if self.h[i] != 0.0 { self.h[i] } else { 1.0 };
        let t = (x - xs[i]) / hh;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]
            + (t3 - 2.0 * t2 + t) * hh * self.m[i]
            + (-2.0 * t3 + 3.0 * t2) * ys[i + 1]
            + (t3 - t2) * hh * self.m[i + 1]
    }
}

/// `max(seq, key=...)`: the first maximal element.
fn argmax_first<T>(v: &[T], key: impl Fn(&T) -> f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, x) in v.iter().enumerate() {
        let k = key(x);
        if best.is_none_or(|(_, b)| k > b) {
            best = Some((i, k));
        }
    }
    best.map(|b| b.0)
}

fn argmin_first<T>(v: &[T], key: impl Fn(&T) -> f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, x) in v.iter().enumerate() {
        let k = key(x);
        if best.is_none_or(|(_, b)| k < b) {
            best = Some((i, k));
        }
    }
    best.map(|b| b.0)
}

/// Python `min(a, b)` / `max(a, b)` on numbers keep the first argument on ties.
fn pmin(a: Num, b: Num) -> Num {
    if b.f() < a.f() { b } else { a }
}

#[derive(Clone)]
pub struct Row {
    repo: Option<Value>,
    name: String,
    days: i64,
    dates: Vec<String>,
    first_ns: Option<String>,
    last_ns: Option<String>,
    language: Option<String>,
    repos: Option<Vec<Value>>,
    n: Option<i64>,
    weeks: Vec<i64>,
    band: (f64, f64),
    yc: f64,
    name_y: f64,
    blocks: Vec<Block>,
}

#[derive(Clone)]
struct Block {
    x0: f64,
    x1: Num,
    poly: Vec<Pt>,
    half: f64,
    xs: Vec<Num>,
    ys: Vec<f64>,
    weeks: Vec<usize>,
}

struct Light {
    row: Value,
    character: String,
    period: Num,
}

struct Mark {
    row: Value,
    date: String,
    label: String,
}

pub struct Plan {
    named_min: i64,
    rows: Vec<Row>,
    more: Option<Row>,
    zero: Vec<Value>,
    light: Option<Light>,
    mark: Option<Mark>,
    sweeps: Vec<String>,
    profile: String,
    repo_count: i64,
}

fn sweep_dates(data: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    let sd = get(data, "sweep_dates");
    if truthy(sd) {
        for d in pyv::list(sd) {
            add(pyv::char_slice(&to_str(d), 0, 10));
        }
    }
    let sw = get(data, "sweeps");
    if truthy(sw) {
        for s in pyv::list(sw) {
            if truthy(get(s, "date")) {
                add(pyv::char_slice(&to_str(get(s, "date")), 0, 10));
            }
        }
    }
    out
}

fn main_language(repo: &Value) -> Option<String> {
    if truthy(get(repo, "main_language")) {
        return Some(to_str(get(repo, "main_language")));
    }
    let lines = get(repo, "lines");
    if let Some(o) = lines.as_object()
        && !o.is_empty()
    {
        let mut keys: Vec<&String> = o.keys().collect();
        keys.sort();
        let i = argmax_first(&keys, |k| o[k.as_str()].as_f64().unwrap_or(0.0)).unwrap();
        return Some(keys[i].clone());
    }
    None
}

fn repo_days(repo: &Value, sweeps: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let days = get(repo, "days");
    if truthy(days) {
        for d in pyv::list(days) {
            let v = get(d, "d");
            if truthy(v) {
                let s = pyv::char_slice(&to_str(v), 0, 10);
                if !sweeps.contains(&s) && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    out.sort();
    out
}

fn py_lower(s: &str) -> String {
    s.to_lowercase()
}

pub fn plan_rows(data: &Value, cfg: &Value) -> HResult<Plan> {
    let hero_cfg = get(cfg, "hero");
    let named_min = if pyv::has(hero_cfg, "named_min") {
        int_of(get(hero_cfg, "named_min")).map_err(py)? as i64
    } else {
        NAMED_MIN_DEFAULT
    };
    let aliases = get(hero_cfg, "aliases");
    let login = get(data, "login");
    let profile = if truthy(login) {
        to_str(login)
    } else {
        let l = get(get(cfg, "chart"), "login");
        if truthy(l) { to_str(l) } else { String::new() }
    };
    let sweeps = sweep_dates(data);
    let repos = pyv::list(get(data, "repos"));
    if repos.is_empty() {
        return Err(runtime("hero: stats.json carries no repositories"));
    }
    if !repos.iter().any(|r| truthy(get(r, "days"))) {
        return Err(runtime(
            "hero: stats.json carries no commit-days per repository (repos[].days); refusing to invent them",
        ));
    }
    let (mut named, mut rest, mut zero) = (Vec::new(), Vec::new(), Vec::new());
    for r in repos {
        let days = repo_days(r, &sweeps);
        let rname = pyv::idx(r, "name").map_err(py)?.clone();
        let rname_s = to_str(&rname);
        let alias = aliases.as_object().and_then(|o| o.get(&rname_s));
        let rec = Row {
            repo: Some(rname.clone()),
            name: alias.map(to_str).unwrap_or_else(|| rname_s.clone()),
            days: days.len() as i64,
            first_ns: days.first().cloned(),
            last_ns: days.last().cloned(),
            dates: days.clone(),
            language: main_language(r),
            repos: None,
            n: None,
            weeks: vec![],
            band: (0.0, 0.0),
            yc: 0.0,
            name_y: 0.0,
            blocks: vec![],
        };
        if days.is_empty() {
            zero.push(rname.clone());
        }
        if !days.is_empty() && days.len() as i64 >= named_min && rname != profile.clone() {
            named.push(rec);
        } else {
            rest.push(rec);
        }
    }
    let key = |t: &Row| (-t.days, py_lower(&t.name));
    named.sort_by_key(key);
    rest.sort_by_key(key);
    let rc = get(data, "repo_count");
    let total = if truthy(rc) {
        int_of(rc).map_err(py)? as i64
    } else {
        repos.len() as i64
    };
    let n_more = (total - named.len() as i64).max(rest.len() as i64);
    let more = if n_more != 0 {
        let mut dates: Vec<String> = rest.iter().flat_map(|t| t.dates.clone()).collect();
        dates.sort();
        Some(Row {
            repo: None,
            name: format!("{n_more} more"),
            days: dates.len() as i64,
            first_ns: dates.first().cloned(),
            last_ns: dates.last().cloned(),
            dates,
            language: None,
            repos: Some(rest.iter().map(|t| t.repo.clone().unwrap()).collect()),
            n: Some(n_more),
            weeks: vec![],
            band: (0.0, 0.0),
            yc: 0.0,
            name_y: 0.0,
            blocks: vec![],
        })
    } else {
        None
    };
    let claim = get(get(data, "claims"), "scrape_interval");
    let mut light = None;
    if truthy(get(claim, "measured")) && truthy(get(claim, "sha")) && !get(claim, "value").is_null()
    {
        let src = if pyv::has(claim, "source") {
            to_str(get(claim, "source"))
        } else {
            String::new()
        };
        let src_repo = src.split(':').next().unwrap_or("").to_string();
        if let Some(row) = named
            .iter()
            .find(|t| t.repo == Some(Value::from(src_repo.clone())))
        {
            let period = float_of(get(claim, "value")).map_err(py)?;
            let period = if period == period.trunc() {
                Num::I(period as i64)
            } else {
                Num::F(period)
            };
            light = Some(Light {
                row: row.repo.clone().unwrap(),
                character: format!("Fl {}s", period.py_str()),
                period,
            });
        }
    }
    let ed = get(data, "edition");
    let mut mark = None;
    if truthy(get(ed, "version")) && truthy(get(ed, "date")) && !truthy(get(ed, "stale")) {
        let proj = if pyv::has(ed, "project") {
            to_str(get(ed, "project"))
        } else {
            String::new()
        };
        if let Some(row) = named
            .iter()
            .find(|t| t.name == proj || t.repo == Some(Value::from(proj.clone())))
        {
            mark = Some(Mark {
                row: row.repo.clone().unwrap(),
                date: pyv::char_slice(&to_str(get(ed, "date")), 0, 10),
                label: format!("{} · PyPI", to_str(get(ed, "version"))),
            });
        }
    }
    let mut sw = sweeps.clone();
    sw.sort();
    Ok(Plan {
        named_min,
        rows: named,
        more,
        zero,
        light,
        mark,
        sweeps: sw,
        profile,
        repo_count: total,
    })
}

fn drawn_of(plan: &Plan) -> Vec<&Row> {
    plan.rows.iter().chain(plan.more.iter()).collect()
}

pub fn axis_span(data: &Value, plan: &Plan) -> HResult<(Date, Date)> {
    let firsts: Vec<&String> = drawn_of(plan)
        .iter()
        .filter_map(|t| t.first_ns.as_ref())
        .filter(|s| !s.is_empty())
        .collect();
    let t0 = if firsts.is_empty() {
        iso_of(get(data, "first_commit"))
    } else {
        iso_str(firsts.iter().min().unwrap())
    };
    let t1 = iso_of(get(data, "taken")).or_else(|| iso_of(get(data, "updated_at")));
    let (Some(t0), Some(t1)) = (t0, t1) else {
        return Err(runtime(
            "hero: stats.json carries no survey date (taken) or no first commit-day",
        ));
    };
    let t0 = t0.with_day(1);
    let t0 = t0.add_days(-t0.weekday());
    if t1 <= t0 {
        return Err(runtime(format!(
            "hero: survey date {} is not after the first week {}",
            isoformat(&t1),
            isoformat(&t0)
        )));
    }
    Ok((t0, t1))
}

fn weeks_of(dates: &[String], t0: &Date, t1: &Date) -> Vec<i64> {
    let n = t1.sub(t0).div_euclid(7) + 1;
    let mut out = vec![0; n as usize];
    for d in dates {
        if let Some(dd) = iso_str(d)
            && *t0 <= dd
            && dd <= *t1
        {
            out[(dd.sub(t0).div_euclid(7)) as usize] += 1;
        }
    }
    out
}

fn quiet_stretch(plan: &Plan, t0: &Date, t1: &Date) -> Option<(Date, Date)> {
    let mut per: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for t in drawn_of(plan) {
        for d in &t.dates {
            *per.entry(pyv::char_slice(d, 0, 7)).or_insert(0) += 1;
        }
    }
    let mut best: Option<Vec<Date>> = None;
    let mut cur: Vec<Date> = Vec::new();
    let mut m = if t0.d == 1 { *t0 } else { next_month(t0) };
    while next_month(&m) <= *t1 {
        if *per.get(&format!("{:04}-{:02}", m.y, m.m)).unwrap_or(&0) <= 1 {
            cur.push(m);
            if best.as_ref().is_none_or(|b| cur.len() > b.len()) {
                best = Some(cur.clone());
            }
        } else {
            cur.clear();
        }
        m = next_month(&m);
    }
    match best {
        Some(b) if b.len() >= 3 => Some((b[0], b[b.len() - 1])),
        _ => None,
    }
}

fn eastern(data: &Value) -> HResult<bool> {
    let mut offs: Vec<String> = Vec::new();
    for r in pyv::list(get(data, "repos")) {
        for (k, v) in pyv::items(get(r, "tz_offsets")) {
            let n = if truthy(v) { int_of(v).map_err(py)? } else { 0 };
            if n > 0 && !offs.contains(k) {
                offs.push(k.clone());
            }
        }
    }
    if offs.is_empty() {
        let tz = get(data, "tz_offsets");
        if truthy(tz) {
            for k in pyv::as_seq(tz).map_err(py)? {
                let s = to_str(&k);
                if !offs.contains(&s) {
                    offs.push(s);
                }
            }
        }
    }
    Ok(!offs.is_empty() && offs.iter().all(|o| o == "-0400" || o == "-0500"))
}

/// `alt(data, cfg)`
pub fn alt(data: &Value, cfg: &Value) -> String {
    let attempt = || -> HResult<AltFacts> {
        let plan = plan_rows(data, cfg)?;
        let (t0, t1) = axis_span(data, &plan)?;
        let names = plan.rows.iter().take(2).map(|t| t.name.clone()).collect();
        let quiet = quiet_stretch(&plan, &t0, &t1);
        Ok((plan.repo_count, names, t0, t1, quiet))
    };
    let (n, names, t0, t1, quiet) = match attempt() {
        Ok((n, names, t0, t1, q)) => (n, names, Some(t0), Some(t1), q),
        Err(_) => {
            let rc = get(data, "repo_count");
            let n = if truthy(rc) {
                int_of(rc).unwrap_or(0) as i64
            } else {
                pyv::list(get(data, "repos")).len() as i64
            };
            (n, vec![], None, None, None)
        }
    };
    let first = t0.map(|t| t.add_days(6));
    let span = match (first, t1) {
        (Some(f), Some(t)) => format!(", {} to {}", month_date(&f), month_date(&t)),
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
    format!("Ben Russell's {n} repositories by week{span}{busy}{q}. The rest share one row.")
}

/// What the hero adds to its build-report entry (the `_report_hook`).
pub struct HeroReport {
    pub lights: Value,
    pub symbols_used: Value,
    pub features: Value,
    pub hero: Value,
}

struct Env<'a> {
    k: &'a mut Typeset,
    ed: &'a Edition,
    sc: &'static str,
    track: f64,
}

impl Env<'_> {
    #[allow(clippy::too_many_arguments)]
    fn lbl(
        &mut self,
        text: &str,
        x: Num,
        y: Num,
        anchor: &str,
        fill: Option<&str>,
        caps: bool,
        truth: Option<&str>,
        key: Option<String>,
        within: Option<Vec<Num>>,
        size: Option<i64>,
    ) -> HResult<String> {
        let (text, tracking) = if caps {
            (text.to_uppercase(), Some(self.track))
        } else {
            (text.to_string(), None)
        };
        let o = Opts {
            fill,
            anchor: Some(anchor),
            within,
            truth,
            key,
            edition: self.ed.theme.edition,
            scale: Some(self.sc),
            size: size.map(Num::I),
            tracking,
            ..Default::default()
        };
        self.k
            .label(&text, x, y, "label", &o)
            .map_err(|e| format!("ValueError: {e}"))
    }

    fn width(&mut self, text: &str, caps: bool) -> HResult<f64> {
        let o = Opts {
            edition: self.ed.theme.edition,
            scale: Some(self.sc),
            tracking: if caps { Some(self.track) } else { None },
            ..Default::default()
        };
        let t = if caps {
            text.to_uppercase()
        } else {
            text.to_string()
        };
        self.k
            .text_width(&t, "label", &o)
            .map_err(|e| format!("ValueError: {e}"))
    }
}

fn rect_dist(px: f64, py: f64, r: &[f64; 4]) -> f64 {
    let [x0, y0, x1, y1] = *r;
    let a = (x0 - px).max(0.0).max(px - x1);
    let b = (y0 - py).max(0.0).max(py - y1);
    a.hypot(b)
}

fn overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

struct Placement {
    x: f64,
    y: f64,
    side: &'static str,
    box_: [f64; 4],
    clear: f64,
}

fn shape_at(xs: &[f64], ys: &[f64], inner: &Monotone, x: f64) -> f64 {
    let n = xs.len();
    let (xa, xc0, xcn, xb) = (xs[0], xs[1], xs[n - 2], xs[n - 1]);
    if x <= xc0 {
        let u = (xc0 - x) / (xc0 - xa).max(1e-6);
        return ys[1] * (1.0 - u * u).max(0.0).sqrt();
    }
    if x >= xcn {
        let u = (x - xcn) / (xb - xcn).max(1e-6);
        return ys[n - 2] * (1.0 - u * u).max(0.0).sqrt();
    }
    inner.at(x)
}

fn round1(v: f64) -> Value {
    float_value(round_n(v, 1))
}

/// The hero in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Hero;

impl crate::build_assets::Sheet for Hero {
    fn name(&self) -> &'static str {
        NAME
    }
    fn kind(&self) -> &'static str {
        KIND
    }
    fn size(&self, scale: &str) -> (i64, i64) {
        size(scale)
    }
    fn breaks(&self) -> &'static [(&'static str, &'static str, &'static str)] {
        BREAKS
    }
    /// The six editions plus the phone stills (`editions_for`).
    fn editions(&self) -> Vec<&'static str> {
        crate::edition::EDITION_NAMES
            .iter()
            .chain(crate::edition::HERO_EXTRA.iter())
            .copied()
            .collect()
    }
    fn build(&self, ctx: &mut crate::build_assets::Ctx) -> HResult<crate::build_assets::SheetOut> {
        let (doc, hr) = build(ctx.ed, ctx.data, ctx.cfg, ctx.tl, ctx.k, ctx.no_sounding)?;
        // `_report_hook`
        Ok(crate::build_assets::SheetOut {
            doc,
            report: vec![
                ("lights", hr.lights),
                ("symbols_used", hr.symbols_used),
                ("features", hr.features),
                (
                    "area_law",
                    Value::from("half-thickness∝commit-days per week (sweeps out)"),
                ),
                ("hero", hr.hero),
            ],
        })
    }
    fn alt(&self, data: &Value, cfg: &Value) -> String {
        alt(data, cfg)
    }
}

/// `build(ctx)`: the whole document and what the report hook adds.
pub fn build(
    ed: &Edition,
    data: &Value,
    cfg: &Value,
    tl: &mut Timeline,
    k: &mut Typeset,
    no_sounding: bool,
) -> HResult<(String, HeroReport)> {
    c::set_night(ed.dark());
    let r = build_inner(ed, data, cfg, tl, k, no_sounding);
    c::set_night(false);
    r
}

fn build_inner(
    ed: &Edition,
    data: &Value,
    cfg: &Value,
    tl: &mut Timeline,
    k: &mut Typeset,
    no_sounding: bool,
) -> HResult<(String, HeroReport)> {
    let theme = ed.theme;
    let phone = ed.phone();
    let night = ed.dark();
    let sc = ed.scale;
    let (w, h) = size(sc);
    let chart = get(cfg, "chart");
    let seed = if pyv::has(chart, "seed") {
        int_of(get(chart, "seed")).map_err(py)?.to_string()
    } else {
        "27".to_string()
    };
    let jit = Jitter::new(&seed, &format!("hero/{sc}"));
    let prefix = "h";
    let lay = layout(sc);
    let lbl_h = tokens::role(sc, "label").unwrap().size as f64;
    let (_r0, r1) = lay.rules;
    let x0 = lay.x0;
    let x_end = w - r1 - INSIDE;
    let mut env = Env {
        k,
        ed,
        sc,
        track: lay.track,
    };

    // ---- data
    let plan = plan_rows(data, cfg)?;
    if plan.rows.is_empty() {
        return Err(runtime(format!(
            "hero: no repository reaches {} non-sweep commit-days; nothing to draw",
            plan.named_min
        )));
    }
    let mut drawn: Vec<Row> = plan
        .rows
        .iter()
        .cloned()
        .chain(plan.more.iter().cloned())
        .collect();
    let n_repos = plan.repo_count;
    let taken_v = {
        let t = get(data, "taken");
        if truthy(t) {
            t.clone()
        } else {
            let u = get(data, "updated_at");
            if truthy(u) {
                u.clone()
            } else {
                Value::from("")
            }
        }
    };
    let taken = pyv::char_slice(&to_str(&taken_v), 0, 10);
    let t1d = iso_str(&taken);
    let login_v = get(data, "login");
    let login = if truthy(login_v) {
        to_str(login_v)
    } else if pyv::has(chart, "login") {
        to_str(get(chart, "login"))
    } else {
        String::new()
    };
    let copy = get(cfg, "copy");
    let role_line = if pyv::has(copy, "role_line") {
        to_str(get(copy, "role_line"))
    } else {
        "Crawl and data infrastructure · Python and Rust".to_string()
    };
    let (t0, t1) = axis_span(data, &plan)?;
    let span_days = t1.sub(&t0) + 1;
    let x_of =
        |d: &Date| -> f64 { x0 as f64 + ((x_end - x0) * d.sub(&t0)) as f64 / span_days as f64 };
    let wk_px = ((x_end - x0) * 7) as f64 / span_days as f64;
    for t in drawn.iter_mut() {
        t.weeks = if t.repo.is_none() {
            let mut s = t.dates.clone();
            s.sort();
            s.dedup();
            weeks_of(&s, &t0, &t1)
        } else {
            weeks_of(&t.dates, &t0, &t1)
        };
    }

    // ---- the bands and the one scale
    let top = lay.top;
    let cand = (lay.axis_y - 10 - top) as f64 / drawn.len() as f64;
    let pitch = if cand < lay.pitch as f64 {
        cand
    } else {
        lay.pitch as f64
    };
    let band_h = pitch - lay.bank_dy as f64 - lay.gap as f64;
    let max_week = drawn
        .iter()
        .flat_map(|t| t.weeks.iter().copied())
        .max()
        .unwrap_or(1);
    let max_week = if max_week == 0 { 1 } else { max_week };
    let half_max = FILL * band_h / 2.0;
    let k_half = half_max / max_week as f64;
    for (i, t) in drawn.iter_mut().enumerate() {
        let bt = top as f64 + pitch * i as f64;
        t.band = (round_n(bt, 1), round_n(bt + pitch, 1));
        t.yc = bt + lay.bank_dy as f64 + band_h / 2.0;
        t.name_y = match lay.name_dy {
            Some(nd) => bt + nd as f64,
            None => t.yc - 3.0,
        };
    }

    let runs_of = |weeks: &[i64]| -> Vec<Vec<usize>> {
        let mut out = Vec::new();
        let mut cur = Vec::new();
        for (i, &n) in weeks.iter().enumerate() {
            if n > 0 {
                cur.push(i);
            } else if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    };
    let x_end_n = Num::I(x_end);
    let profile = |weeks: &[i64], run: &[usize]| -> (Vec<Num>, Vec<f64>) {
        let xa = x_of(&t0.add_days(7 * run[0] as i64));
        let xb = pmin(
            Num::F(x_of(&t0.add_days(7 * run[run.len() - 1] as i64 + 7))),
            x_end_n,
        );
        let mut xs = vec![Num::F(xa)];
        let mut ys = vec![0.0];
        for &i in run {
            let wa = x_of(&t0.add_days(7 * i as i64));
            let wb = pmin(Num::F(x_of(&t0.add_days(7 * i as i64 + 7))), x_end_n);
            xs.push(Num::F((wa + wb.f()) / 2.0));
            ys.push(k_half * weeks[i] as f64);
        }
        xs.push(xb);
        ys.push(0.0);
        (xs, ys)
    };
    let samples = |xs: &[f64], ys: &[f64], jname: &str| -> Vec<(f64, f64, f64)> {
        let inner = Monotone::new(&xs[1..xs.len() - 1], &ys[1..ys.len() - 1]);
        let (xa, xb) = (xs[0], xs[xs.len() - 1]);
        let n = 4i64.max(((xb - xa) / STEP).trunc() as i64);
        let mut j = Jitter::new(&seed, &format!("hero/coast/{jname}"));
        let mut out = Vec::new();
        for i in 0..=n {
            let x = xa + (xb - xa) * i as f64 / n as f64;
            let v = shape_at(xs, ys, &inner, x);
            let mut hu = if v > 0.0 { v } else { 0.0 };
            let mut hd = hu;
            if 0 < i && i < n && hu > 1.5 {
                let clamp = |g: f64| -> f64 {
                    let m = if g < 0.8 { g } else { 0.8 };
                    if m > -0.8 { m } else { -0.8 }
                };
                let a = hu + clamp(j.gauss(0.0, JITTER));
                hu = if a > 0.6 { a } else { 0.6 };
                let b = hd + clamp(j.gauss(0.0, JITTER));
                hd = if b > 0.6 { b } else { 0.6 };
            }
            out.push((x, hu, hd));
        }
        out
    };
    let polygon = |smp: &[(f64, f64, f64)], yc: f64| -> Vec<Pt> {
        let mut pts: Vec<Pt> = smp.iter().map(|&(x, hu, _)| (x, yc - hu)).collect();
        let bots: Vec<Pt> = smp.iter().map(|&(x, _, hd)| (x, yc + hd)).collect();
        let rev: Vec<Pt> = bots.into_iter().rev().collect();
        if rev.len() > 2 {
            pts.extend_from_slice(&rev[1..rev.len() - 1]);
        }
        pts
    };
    let buffer = |smp: &[(f64, f64, f64)], yc: f64, off: f64| -> Vec<Pt> {
        let (xa, xb) = (smp[0].0 - off, smp[smp.len() - 1].0 + off);
        let n = 6i64.max(((xb - xa) / STEP).trunc() as i64);
        let mut tops = Vec::new();
        let mut bots = Vec::new();
        for i in 0..=n {
            let x = xa + (xb - xa) * i as f64 / n as f64;
            let (mut up, mut dn) = (0.0f64, 0.0f64);
            for &(sx, hu, hd) in smp {
                let dx = (sx - x).abs();
                if dx <= off {
                    let r = (off * off - dx * dx).sqrt();
                    if hu + r > up {
                        up = hu + r;
                    }
                    if hd + r > dn {
                        dn = hd + r;
                    }
                }
            }
            tops.push((x, yc - up));
            bots.push((x, yc + dn));
        }
        let rev: Vec<Pt> = bots.into_iter().rev().collect();
        if rev.len() > 2 {
            tops.extend_from_slice(&rev[1..rev.len() - 1]);
        }
        tops
    };

    // ================================================================ drawing
    let mut defs: Vec<String> = Vec::new();
    let mut body: Vec<String> = Vec::new();
    let (pd, pb) = c::paper(w, h, theme, ed.name, &jit);
    defs.push(pd);
    body.push(pb);
    defs.push(c::symbol_defs(theme, prefix, ed.name));
    let mut symbols_used: Vec<String> = Vec::new();
    body.push(c::frame(w, h, theme, lay.rules));

    let (mut shallows_svg, mut land_svg, mut text_svg, mut mark_svg) =
        (String::new(), String::new(), String::new(), String::new());
    let mut shallow_d: [Vec<String>; 2] = [vec![], vec![]];
    let mut more_shallow_d: [Vec<String>; 2] = [vec![], vec![]];
    let mut row_report: Vec<Value> = Vec::new();
    let mut all_polys: Vec<(usize, usize, Vec<Pt>)> = Vec::new();
    for (i, row) in drawn.iter_mut().enumerate() {
        let more = row.repo.is_none();
        let yc = row.yc;
        let mut blocks = Vec::new();
        let runs = runs_of(&row.weeks);
        for run in runs {
            let (xs, ys) = profile(&row.weeks, &run);
            let xsf: Vec<f64> = xs.iter().map(|v| v.f()).collect();
            let smp = samples(&xsf, &ys, &format!("{}/{}", row.name, run[0]));
            let poly = polygon(&smp, yc);
            let half = ys
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, |a, b| if b > a { b } else { a });
            for (si, (off, _key)) in SHALLOWS.iter().enumerate() {
                let d = c::compact_path(&buffer(&smp, yc, *off), true, 1);
                if more {
                    more_shallow_d[si].push(d);
                } else {
                    shallow_d[si].push(d);
                }
            }
            blocks.push(Block {
                x0: xs[0].f(),
                x1: xs[xs.len() - 1],
                poly,
                half,
                xs,
                ys,
                weeks: run,
            });
        }
        for (bi, b) in blocks.iter().enumerate() {
            all_polys.push((i, bi, b.poly.clone()));
        }
        if !blocks.is_empty() {
            let d_all: String = blocks
                .iter()
                .map(|b| c::smooth_path(&b.poly, true, 1))
                .collect();
            let opa = if more {
                format!(" fill-opacity=\"{}\"", c::op(0.45))
            } else {
                String::new()
            };
            land_svg.push_str(&format!(
                "<path d=\"{d_all}\" fill=\"{}\"{opa}/>",
                theme.land
            ));
            if more {
                land_svg.push_str(&format!(
                    "<path d=\"{d_all}\" fill=\"none\" {}/>",
                    c::stroke_o("HAIR", theme.ink2, 0.6)
                ));
            } else {
                let polys: Vec<&[Pt]> = blocks.iter().map(|b| b.poly.as_slice()).collect();
                land_svg.push_str(&c::coastline(&polys, theme, 1));
            }
            if !more && row.days >= VIGNETTE_MIN {
                let clip = format!("row{i}");
                defs.push(format!(
                    "<clipPath id=\"{clip}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
                    E::fmt((x0 - 10) as f64),
                    E::fmt(row.band.0 + lay.bank_dy as f64),
                    E::fmt((x_end - x0 + 20) as f64),
                    E::fmt(band_h)
                ));
                let mut vig = String::new();
                for b in blocks.iter().filter(|b| b.half >= VIGNETTE_HALF) {
                    vig.push_str(&c::coast_vignette(
                        &b.poly,
                        theme,
                        &jit.sub(&row.name),
                        5.0,
                        &[3.0, 1.8],
                        &[0.45, 0.28],
                        &[1.2, 1.4],
                    ));
                }
                if !vig.is_empty() {
                    land_svg.push_str(&format!("<g clip-path=\"url(#{clip})\">{vig}</g>"));
                }
            }
        }
        let t = &row;
        let mut rr = Map::new();
        rr.insert("repo".into(), t.repo.clone().unwrap_or(Value::Null));
        rr.insert("name".into(), Value::from(t.name.clone()));
        rr.insert("days".into(), Value::from(t.days));
        rr.insert("weeks".into(), json!(t.weeks));
        rr.insert("first_ns".into(), json!(t.first_ns));
        rr.insert("last_ns".into(), json!(t.last_ns));
        rr.insert("language".into(), json!(t.language));
        rr.insert("y".into(), round1(yc));
        rr.insert(
            "band".into(),
            Value::Array(vec![float_value(t.band.0), float_value(t.band.1)]),
        );
        rr.insert("more".into(), Value::from(more));
        rr.insert(
            "repos".into(),
            t.repos.clone().map(Value::Array).unwrap_or(Value::Null),
        );
        rr.insert("n".into(), json!(t.n));
        rr.insert(
            "blocks".into(),
            Value::Array(
                blocks
                    .iter()
                    .map(|b| {
                        let tops = b
                            .poly
                            .iter()
                            .map(|p| p.1)
                            .fold(f64::INFINITY, |a, v| if v < a { v } else { a });
                        let bots = b
                            .poly
                            .iter()
                            .map(|p| p.1)
                            .fold(f64::NEG_INFINITY, |a, v| if v > a { v } else { a });
                        json!({
                            "x0": round1(b.x0),
                            "x1": b.x1.round(1).json(),
                            "top": round1(tops),
                            "bottom": round1(bots),
                            "weeks": [b.weeks[0], b.weeks[b.weeks.len() - 1]],
                        })
                    })
                    .collect(),
            ),
        );
        row_report.push(Value::Object(rr));
        row.blocks = blocks;
    }
    for (si, (_off, key)) in SHALLOWS.iter().enumerate() {
        let col = if *key == "shallow_a" {
            theme.shallow_a
        } else {
            theme.shallow_b
        };
        if !shallow_d[si].is_empty() {
            shallows_svg.push_str(&format!(
                "<path d=\"{}\" fill=\"{col}\"/>",
                shallow_d[si].concat()
            ));
        }
        if !more_shallow_d[si].is_empty() {
            shallows_svg.push_str(&format!(
                "<path d=\"{}\" fill=\"{col}\" fill-opacity=\"{}\"/>",
                more_shallow_d[si].concat(),
                c::op(0.5)
            ));
        }
    }

    // ---- the row lettering
    let mut text_boxes: Vec<[f64; 4]> = Vec::new();
    let gap_tag = if phone { 14.0 } else { 12.0 };
    for (i, t) in drawn.iter().cloned().enumerate() {
        let more = t.repo.is_none();
        let (nx, ny) = (lay.x_name, t.name_y);
        let name_w = env.width(&t.name, true)?;
        let fill = if more { theme.muted } else { theme.ink };
        let key = if more {
            "more".to_string()
        } else {
            format!("row:{}", to_str(t.repo.as_ref().unwrap()))
        };
        let s = env.lbl(
            &t.name,
            Num::I(nx),
            Num::F(ny),
            "start",
            Some(fill),
            true,
            Some("measured"),
            Some(key),
            None,
            None,
        )?;
        text_svg.push_str(&s);
        let nxf = nx as f64;
        text_boxes.push([
            nxf - 1.0,
            ny - lbl_h * 0.75,
            nxf + name_w + 1.0,
            ny + lbl_h * 0.2,
        ]);
        let fig = if i == 0 {
            format!("{} DAYS", t.days)
        } else {
            t.days.to_string()
        };
        let fx = lay.x_fig.unwrap_or(x_end);
        let fw = env.width(&fig, true)?;
        let fkey = format!(
            "days:{}",
            match &t.repo {
                Some(r) if truthy(r) => to_str(r),
                _ => "more".to_string(),
            }
        );
        let s = env.lbl(
            &fig,
            Num::I(fx),
            Num::F(ny),
            "end",
            Some(fill),
            true,
            Some("measured"),
            Some(fkey),
            None,
            None,
        )?;
        text_svg.push_str(&s);
        let fxf = fx as f64;
        text_boxes.push([
            fxf - fw - 1.0,
            ny - lbl_h * 0.75,
            fxf + 1.0,
            ny + lbl_h * 0.2,
        ]);
        if let Some(lang) = t.language.as_ref().filter(|l| !l.is_empty()) {
            let tag_w = env.width(lang, true)?;
            let (tx, ty, fits) = if phone {
                let tx = Num::F(nxf + name_w + gap_tag);
                (tx, ny, tx.f() + tag_w <= fxf - fw - gap_tag)
            } else {
                (Num::I(nx), ny + 22.0, nxf + tag_w <= fxf)
            };
            if fits {
                let lkey = format!(
                    "lang:{}",
                    t.repo.as_ref().map(to_str).unwrap_or_else(|| "None".into())
                );
                let s = env.lbl(
                    lang,
                    tx,
                    Num::F(ty),
                    "start",
                    Some(theme.muted),
                    true,
                    None,
                    Some(lkey),
                    None,
                    None,
                )?;
                text_svg.push_str(&s);
                text_boxes.push([
                    tx.f() - 1.0,
                    ty - lbl_h * 0.75,
                    tx.f() + tag_w + 1.0,
                    ty + lbl_h * 0.2,
                ]);
            }
        }
        if let Some(nd) = lay.name_dy {
            let b0 = t.band.0 + nd as f64;
            text_boxes.push([
                (x0 - 2) as f64,
                b0 - lbl_h * 0.75,
                (x_end + 2) as f64,
                b0 + 6.0,
            ]);
            for b in &t.blocks {
                let mn = b
                    .poly
                    .iter()
                    .map(|p| p.1)
                    .fold(f64::INFINITY, |a, v| if v < a { v } else { a });
                if mn <= ny + 3.0 {
                    return Err(format!(
                        "AssertionError: hero: {}'s bank meets its name line",
                        t.name
                    ));
                }
            }
        }
    }

    // ---- mark lettering
    let mut placements: Vec<Value> = Vec::new();
    let y_lo: f64 = if phone {
        drawn[0].band.0 - 4.0
    } else {
        (r1 + 24) as f64
    };
    let y_hi = (lay.axis_y - 6) as f64;
    let clearance = |b: &[f64; 4], polys: &[(usize, usize, Vec<Pt>)]| -> f64 {
        let mut best: Option<f64> = None;
        for (_, _, poly) in polys {
            for &(px, py) in poly {
                let d = rect_dist(px, py, b);
                if best.is_none_or(|x| d < x) {
                    best = Some(d);
                }
            }
        }
        best.unwrap_or(99.0)
    };

    let place = |env: &mut Env,
                 row_i: usize,
                 t: &Row,
                 mx: f64,
                 my: f64,
                 text: &str,
                 text_boxes: &[[f64; 4]]|
     -> HResult<Placement> {
        let tw = env.width(text, false)?;
        let mut order: Vec<usize> = (0..t.blocks.len()).collect();
        order.sort_by(|&a, &b| t.blocks[a].x0.partial_cmp(&t.blocks[b].x0).unwrap());
        let blocks: Vec<&Block> = order.iter().map(|&i| &t.blocks[i]).collect();
        let fallback = argmin_first(&blocks, |b| {
            let a = (b.x0 - mx).abs();
            let c2 = (b.x1.f() - mx).abs();
            if c2 < a { c2 } else { a }
        })
        .ok_or_else(|| "ValueError: min() iterable argument is empty".to_string())?;
        let home = blocks
            .iter()
            .find(|b| b.x0 - 1.0 <= mx && mx <= b.x1.f() + 1.0)
            .copied()
            .unwrap_or(blocks[fallback]);
        let top_ = home
            .poly
            .iter()
            .map(|p| p.1)
            .fold(f64::INFINITY, |a, v| if v < a { v } else { a });
        let bot_ = home
            .poly
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, |a, v| if v > a { v } else { a });
        let yb = my + lbl_h * 0.36;
        let box_at = |xa: f64, ty: f64| -> [f64; 4] {
            [xa - 1.0, ty - lbl_h * 0.75, xa + tw + 1.0, ty + lbl_h * 0.2]
        };
        let others: Vec<&Vec<Pt>> = all_polys
            .iter()
            .filter(|(ri, _, _)| *ri != row_i)
            .map(|(_, _, p)| p)
            .collect();
        let r_lo = {
            let b = t.band.0 + lay.name_dy.map(|nd| (nd + 6) as f64).unwrap_or(0.0);
            if b > y_lo { b } else { y_lo }
        };
        let r_hi = if t.band.1 < y_hi { t.band.1 } else { y_hi };
        let leader_clear = |b: &[f64; 4]| -> bool {
            let tx = if b[0] > mx { b[0] } else { mx };
            let tx = if b[2] < tx { b[2] } else { tx };
            let ty = if b[1] > my { b[1] } else { my };
            let ty = if b[3] < ty { b[3] } else { ty };
            let l = (tx - mx).hypot(ty - my);
            let lm = if 1.0 > l { 1.0 } else { l };
            for q in 0..=((l / 2.0).trunc() as i64) {
                let px = mx + (tx - mx) * q as f64 * 2.0 / lm;
                let py = my + (ty - my) * q as f64 * 2.0 / lm;
                for poly in &others {
                    if c::point_in_polygon(px, py, poly) {
                        return false;
                    }
                    let mut md = f64::INFINITY;
                    for &(a, bb) in poly.iter() {
                        let d = (px - a).hypot(py - bb);
                        if d < md {
                            md = d;
                        }
                    }
                    if md < 3.0 {
                        return false;
                    }
                }
            }
            true
        };
        let ok = |b: &[f64; 4]| -> Option<f64> {
            if b[0] < x0 as f64 - 0.5 || b[2] > x_end as f64 + 0.5 || b[1] < r_lo || b[3] > r_hi {
                return None;
            }
            if text_boxes.iter().any(|ob| overlap(b, ob)) {
                return None;
            }
            let cl = clearance(b, &all_polys);
            if cl >= CLEAR && leader_clear(b) {
                Some(cl)
            } else {
                None
            }
        };
        let mut tries: Vec<(&'static str, Vec<(f64, f64)>)> = vec![
            (
                "right",
                (0..400)
                    .step_by(4)
                    .map(|d| (home.x1.f() + CLEAR + 3.0 + d as f64, yb))
                    .collect(),
            ),
            (
                "left",
                (0..400)
                    .step_by(4)
                    .map(|d| (home.x0 - CLEAR - 3.0 - tw - d as f64, yb))
                    .collect(),
            ),
        ];
        let mut slides: Vec<i64> = vec![0];
        for d in (4..260).step_by(4) {
            slides.push(d);
            slides.push(-d);
        }
        let mut above = Vec::new();
        let mut below = Vec::new();
        for dy in (0..40).step_by(4) {
            for &dx in &slides {
                above.push((
                    mx - tw / 2.0 + dx as f64,
                    top_ - CLEAR - lbl_h * 0.2 - dy as f64,
                ));
            }
        }
        for dy in (0..40).step_by(4) {
            for &dx in &slides {
                below.push((
                    mx - tw / 2.0 + dx as f64,
                    bot_ + CLEAR + lbl_h * 0.75 + dy as f64,
                ));
            }
        }
        tries.push(("above", above));
        tries.push(("below", below));
        for (side, spots) in &tries {
            for &(xa, ty) in spots {
                let b = box_at(xa, ty);
                if let Some(cl) = ok(&b) {
                    return Ok(Placement {
                        x: xa,
                        y: ty,
                        side,
                        box_: b,
                        clear: round_n(cl, 1),
                    });
                }
            }
        }
        Err(runtime(format!(
            "hero: no clear water for {} on {}'s row",
            repr(&Value::from(text)),
            t.name
        )))
    };

    let leader = |mx: f64, my: f64, p: &Placement, r_mark: f64| -> String {
        let [bx0, by0, bx1, by1] = p.box_;
        let tx = if bx0 > mx { bx0 } else { mx };
        let tx = if bx1 < tx { bx1 } else { tx };
        let ty = if by0 > my { by0 } else { my };
        let ty = if by1 < ty { by1 } else { ty };
        let (dx, dy) = (tx - mx, ty - my);
        let dist = dx.hypot(dy);
        if dist < r_mark + 6.0 {
            return String::new();
        }
        let (ux, uy) = (dx / dist, dy / dist);
        let a = (mx + ux * (r_mark + 2.0), my + uy * (r_mark + 2.0));
        let b = (tx - ux * 3.0, ty - uy * 3.0);
        format!(
            "<path d=\"M{} {}L{} {}\" fill=\"none\" {}/>",
            E::fmt(a.0),
            E::fmt(a.1),
            E::fmt(b.0),
            E::fmt(b.1),
            c::stroke_c("HAIR", theme.ink, 0.8, "butt")
        )
    };

    let mut lights: Vec<Value> = Vec::new();
    if let Some(light) = &plan.light {
        let ri = drawn
            .iter()
            .position(|t| t.repo.as_ref() == Some(&light.row))
            .ok_or_else(|| "StopIteration: ".to_string())?;
        let t = drawn[ri].clone();
        let li = argmax_first(&t.blocks, |b| b.x0)
            .ok_or_else(|| "ValueError: max() iterable argument is empty".to_string())?;
        let last = &t.blocks[li];
        let j_ = argmax_first(&last.ys, |v| *v).unwrap();
        let (lx, ly) = (E::I(last.xs[j_].f()), E::I(t.yc));
        let lit_id = "light-lit";
        let halo = if night { lay.halo.1 } else { lay.halo.0 };
        let core = c::lit_core(
            lx as f64,
            ly as f64,
            theme,
            lit_id,
            lay.light_core,
            halo as f64,
            prefix,
        );
        let (flash, beat) = match tl.flash(&light.character, 0.0, "light-flash") {
            Ok(s) => (s, true),
            Err(_) => (String::new(), false),
        };
        let p = place(
            &mut env,
            ri,
            &t,
            lx as f64,
            ly as f64,
            &light.character,
            &text_boxes,
        )?;
        mark_svg.push_str(&leader(lx as f64, ly as f64, &p, lay.light_r));
        symbols_used.push("flare".into());
        mark_svg.push_str(&format!(
            "{}<path d=\"{}\" fill=\"{}\" {}/><g>{flash}{core}</g>",
            c::use_sym("flare", lx as f64, ly as f64, prefix, lay.light_flare, 0.0),
            c::star_at(
                lx as f64,
                ly as f64,
                lay.light_r,
                lay.light_r * 0.42,
                E::fmt
            ),
            theme.land,
            c::stroke("PEN", theme.ink)
        ));
        let s = env.lbl(
            &light.character,
            Num::F(p.x),
            Num::F(p.y),
            "start",
            Some(theme.ink),
            false,
            Some("measured"),
            Some("light".into()),
            None,
            None,
        )?;
        text_svg.push_str(&s);
        text_boxes.push(p.box_);
        placements.push(json!({
            "what": "light", "text": light.character, "side": p.side, "clear": float_value(p.clear),
            "box": p.box_.iter().map(|v| round1(*v)).collect::<Vec<_>>(),
        }));
        lights.push(json!({
            "id": format!("{NAME}-{lit_id}"), "character": light.character, "color": theme.light_core,
            "period": light.period.json(), "row": light.row, "x": lx, "y": ly, "beat": beat,
            "week": last.weeks[0] as i64 + (j_ as i64 - 1).max(0),
        }));
    }
    let mut mark_report = Value::Null;
    if let Some(mark) = &plan.mark {
        let ri = drawn
            .iter()
            .position(|t| t.repo.as_ref() == Some(&mark.row))
            .ok_or_else(|| "StopIteration: ".to_string())?;
        let t = drawn[ri].clone();
        let md = iso_str(&mark.date);
        if let Some(md) = md.filter(|md| t0 <= *md && *md <= t1 && !t.blocks.is_empty()) {
            let (mx, my) = (E::I(x_of(&md) + wk_px / 14.0), E::I(t.yc));
            let ms = if phone { 1.35 } else { 1.0 };
            let p = place(
                &mut env,
                ri,
                &t,
                mx as f64,
                my as f64,
                &mark.label,
                &text_boxes,
            )?;
            mark_svg.push_str(&leader(mx as f64, my as f64, &p, 3.5 * ms));
            mark_svg.push_str(&format!(
                "<circle cx=\"{mxs}\" cy=\"{mys}\" r=\"{}\" fill=\"{}\" {}/><circle cx=\"{mxs}\" cy=\"{mys}\" r=\"{}\" fill=\"{}\"/>",
                E::fmt(3.2 * ms),
                theme.land,
                c::stroke("PEN", theme.ink),
                E::fmt(1.2 * ms),
                theme.ink,
                mxs = E::fmt(mx as f64),
                mys = E::fmt(my as f64)
            ));
            let s = env.lbl(
                &mark.label,
                Num::F(p.x),
                Num::F(p.y),
                "start",
                Some(theme.ink),
                false,
                Some("measured"),
                Some("edition".into()),
                None,
                None,
            )?;
            text_svg.push_str(&s);
            text_boxes.push(p.box_);
            placements.push(json!({
                "what": "edition", "text": mark.label, "side": p.side, "clear": float_value(p.clear),
                "box": p.box_.iter().map(|v| round1(*v)).collect::<Vec<_>>(),
            }));
            mark_report =
                json!({"row": mark.row, "date": mark.date, "label": mark.label, "x": mx, "y": my});
        }
    }

    // ---- the axis
    let ay = lay.axis_y;
    let tick: i64 = if phone { 8 } else { 6 };
    let mut wticks = String::new();
    let mut mticks = format!(
        "M{} {}H{}",
        E::fmt(x0 as f64),
        E::fmt(ay as f64),
        E::fmt(x_end as f64)
    );
    let nweeks = t1.sub(&t0).div_euclid(7) + 1;
    for i in 0..nweeks {
        let xw = x_of(&t0.add_days(7 * i));
        wticks.push_str(&format!(
            "M{} {}v{}",
            E::fmt(xw),
            E::fmt(ay as f64),
            E::fmt(tick as f64 / 2.0)
        ));
    }
    let mut m = if t0.d == 1 { t0 } else { next_month(&t0) };
    let mut year_x: Vec<(i32, f64)> = Vec::new();
    let mut letters: Vec<(char, f64)> = Vec::new();
    let mut first_month = true;
    while m <= t1 {
        let xm = x_of(&m);
        mticks.push_str(&format!("M{} {}v{tick}", E::fmt(xm), E::fmt(ay as f64)));
        let nm = next_month(&m);
        if nm <= t1.add_days(1) {
            letters.push((
                MONTHS[(m.m - 1) as usize].chars().next().unwrap(),
                (xm + x_of(&nm)) / 2.0,
            ));
        }
        if (m.m == 1 || first_month) && !year_x.iter().any(|(y, _)| *y == m.y) {
            year_x.push((m.y, xm));
        }
        first_month = false;
        m = nm;
    }
    mticks.push_str(&format!(
        "M{} {}v{}",
        E::fmt(x_end as f64),
        E::fmt(ay as f64),
        tick * 2
    ));
    body.push(format!(
        "<path d=\"{wticks}\" fill=\"none\" {}/><path d=\"{mticks}\" fill=\"none\" {}/>",
        c::stroke_c("HAIR", theme.ink2, 0.7, "butt"),
        c::stroke_c("PEN", theme.ink2, 0.9, "butt")
    ));
    for (initial, xm) in &letters {
        let s = env.lbl(
            &initial.to_string(),
            Num::F(*xm),
            Num::I(lay.letters),
            "middle",
            Some(theme.ink2),
            false,
            None,
            None,
            None,
            None,
        )?;
        text_svg.push_str(&s);
    }
    year_x.sort_by_key(|y| y.0);
    for (yr, xm) in &year_x {
        let s = env.lbl(
            &yr.to_string(),
            Num::F(*xm),
            Num::I(lay.years),
            "start",
            Some(theme.ink2),
            false,
            Some("measured"),
            Some(format!("year:{yr}")),
            None,
            None,
        )?;
        text_svg.push_str(&s);
    }
    let survey = match t1d {
        Some(d) => format!("{} {}", d.d, MONTHS[(d.m - 1) as usize]),
        None => String::new(),
    };
    if !survey.is_empty() {
        let s = env.lbl(
            &survey,
            Num::I(x_end),
            Num::I(lay.years),
            "end",
            Some(theme.ink),
            false,
            Some("measured"),
            Some("survey-tick".into()),
            None,
            None,
        )?;
        text_svg.push_str(&s);
    }

    body.push(shallows_svg);
    body.push(land_svg);
    body.push(mark_svg);

    // ---- the title block
    let mut block = String::new();
    let bx = lay.title_x;
    let boxv: Vec<Num> = lay.box_.iter().map(|v| Num::I(*v)).collect();
    let nsz = lay.name_size;
    let dopts = Opts {
        edition: ed.theme.edition,
        scale: Some(sc),
        size: Some(Num::I(nsz)),
        tracking: Some(lay.name_track),
        within: Some(boxv.clone()),
        ..Default::default()
    };
    let ve = |e: String| format!("ValueError: {e}");
    let ben = env
        .k
        .text("Ben", Num::I(bx), Num::I(lay.name_y), "display", &dopts)
        .map_err(ve)?;
    let wopts = Opts {
        within: None,
        ..dopts.clone()
    };
    let wb = env.k.text_width("Ben ", "display", &wopts).map_err(ve)?;
    let russ = env
        .k
        .text(
            "Russell",
            Num::F(bx as f64 + wb),
            Num::I(lay.name_y),
            "display",
            &dopts,
        )
        .map_err(ve)?;
    block.push_str(&ben);
    block.push_str(&russ);
    let mut role_parts: Vec<String> = role_line
        .split('·')
        .map(|p| pyv::strip(p).to_string())
        .collect();
    if lay.role_y.len() == 1 {
        role_parts = vec![role_line.clone()];
    }
    for (y, line) in lay.role_y.iter().zip(role_parts.iter()) {
        let s = env.lbl(
            line,
            Num::I(bx),
            Num::I(*y),
            "start",
            Some(theme.ink),
            true,
            None,
            None,
            Some(boxv.clone()),
            lay.role_size,
        )?;
        block.push_str(&s);
    }
    let east = if eastern(data)? {
        " · EASTERN TIME"
    } else {
        ""
    };
    let fine = [
        format!("{n_repos} REPOSITORIES · DATUM: MAIN"),
        format!("{}{east}", date_str(&taken)?),
    ];
    for ((y, line), key) in lay
        .fine_y
        .iter()
        .zip(fine.iter())
        .zip(["repositories", "survey-date"])
    {
        let s = env.lbl(
            line,
            Num::I(bx),
            Num::I(*y),
            "start",
            Some(theme.ink2),
            true,
            Some("measured"),
            Some(key.into()),
            Some(boxv.clone()),
            None,
        )?;
        block.push_str(&s);
    }
    if !phone {
        let s = env.lbl(
            &format!("github.com/{login} · {}", date_str(&taken)?),
            Num::I(bx),
            Num::I(lay.years),
            "start",
            Some(theme.ink2),
            true,
            Some("measured"),
            Some("imprint".into()),
            None,
            None,
        )?;
        block.push_str(&s);
    }
    body.push(block);
    body.push(text_svg);

    // ---- the report
    let more_n = plan.more.as_ref().and_then(|m| m.n).unwrap_or(0);
    let more_days = plan.more.as_ref().map(|m| m.days).unwrap_or(0);
    symbols_used.sort();
    symbols_used.dedup();
    let features: Vec<Value> = row_report
        .iter()
        .filter(|r| r["more"] != Value::Bool(true))
        .map(|r| json!({"repo": r["repo"], "name": r["name"], "commit_days": r["days"], "y": r["y"]}))
        .collect();
    let mut hero = Map::new();
    hero.insert("rows".into(), Value::Array(row_report));
    hero.insert(
        "counts".into(),
        json!({"repositories": n_repos, "rows": plan.rows.len(), "more": more_n, "zero": plan.zero.len(), "more_days": more_days}),
    );
    hero.insert("zero".into(), Value::Array(plan.zero.clone()));
    hero.insert("named_min".into(), Value::from(plan.named_min));
    hero.insert("profile".into(), Value::from(plan.profile.clone()));
    hero.insert(
        "axis".into(),
        json!({
            "start": isoformat(&t0), "end": isoformat(&t1), "x0": x0, "x_end": x_end, "border": w - r1,
            "week_px": float_value(round_n(wk_px, 2)), "weeks": nweeks,
            "letters": letters.iter().map(|l| l.0).collect::<String>(),
            "years": year_x.iter().map(|y| y.0).collect::<Vec<_>>(), "survey": survey,
        }),
    );
    hero.insert(
        "scale".into(),
        json!({
            "half_px_per_day": float_value(round_n(k_half, 3)), "half_max": float_value(round_n(half_max, 1)),
            "max_week": max_week, "band": float_value(round_n(band_h, 1)), "pitch": float_value(round_n(pitch, 1)),
            "fill": float_value(FILL),
        }),
    );
    hero.insert("sweeps".into(), json!(plan.sweeps));
    hero.insert("mark".into(), mark_report);
    hero.insert("placements".into(), Value::Array(placements));
    hero.insert(
        "no_sounding".into(),
        Value::from(no_sounding || truthy(get(data, "no_sounding"))),
    );
    let mut all_defs = defs.concat();
    all_defs.push_str(&env.k.glyph_defs());
    let doc = E::svg(ed, w, h, &body.concat(), &all_defs, NAME);
    Ok((
        doc,
        HeroReport {
            lights: Value::Array(lights),
            symbols_used: json!(symbols_used),
            features: Value::Array(features),
            hero: Value::Object(hero),
        },
    ))
}
