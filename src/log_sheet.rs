//! Port of `scripts/sheets/log.py`: Sheet 4, the ship's log of one rustmapper run on ruled paper. The rows come
//! from assets/log.json through [`crate::logsim::simulate`]; every numeral is italic until a measured session
//! is recorded. The only motion is the heartbeat line typed in at 44 s and the cursor that then blinks.
//! Not in `build_assets::SHEETS`: built on request (`bsr charts log`).

use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::chartlib as C;
use crate::edition::{self as E, Edition};
use crate::logsim::{self, LogRow};
use crate::pyfmt::{Num, fixed, pysum, round_n};
use crate::pyv::{
    PyErr, char_slice, float_repr, get, group_thousands, has, int_of, list, to_str, truthy,
};
use crate::timeline::Timeline;
use crate::typeset::{Opts, Typeset};
use regex::Regex;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;

pub const NAME: &str = "log";
pub const KIND: &str = "paper";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 454)
    } else {
        (1280, 590)
    }
}

/// `RULES`: neat line insets (outer LINE, inner HAIR).
fn rules(scale: &str) -> (i64, i64) {
    if scale == "phone" { (38, 44) } else { (32, 38) }
}

pub static BREAKS: &[(&str, &str, &str)] = &[
    (
        "Ruled stock inside the neat line",
        "chartlib.frame at 32/38 (phone 38/44); the rules and the red margin run between the inner rules; the head line in the top margin at baseline 20, the folio in the bottom margin at 580",
        "v9.2: one neat line for the set; the stationery stays stationery, framed like every other sheet",
    ),
    (
        "Italic numerals throughout",
        "digit tokens in Plex Mono Italic, the heartbeat row upright",
        "the session is computed until Ben records one; the convention is defined on Sheet 3 (decision 14)",
    ),
    (
        "Typing off the grid",
        "per-glyph <set>s at 36–60 ms inside class=\"typed\"",
        "cadence is the point; T4 exempts the 44–48 s burst",
    ),
    (
        "Rules on a 32 px pitch, sheet 590 tall",
        "entries from 150, sign-off and heartbeat on the two rules after the last entry, the heartbeat's rule at 538 inside the inner rule at 552",
        "v9.1: 19 px Plex Mono on the old 30 px rule touched; v9.2: ten entries plus one continuation need thirteen rules",
    ),
    (
        "Columns re-spaced for 19 px mono",
        "TIME 44 · LOG right at 226 · SPEED right at 398 · WIND 414 · REMARKS 476→1234",
        "the heads LOG · URLS and SPEED · REQ/S are 119 and 156 px wide at 19 px and overran the old column edges; v9.2 the column ends 8 px inside the inner rule and still holds the 64-character export command in one line",
    ),
    (
        "Long remarks continue on the next rule",
        "wrapped at a ' · ' or a space, the continuation at the column's left edge",
        "the seed entry is 86 characters (980 px): no column on a 1280 sheet holds it in one line at 19 px",
    ),
    (
        "Settings only on the computed log",
        "the health entry is `fetched N · 512 permits`, the completion `… urls`, WIND a dash",
        "v9.2 (owner): a p95, a failure rate, a fsync time and an elapsed time cannot be computed from settings, so the computed log does not print them; the sheet keeps `computed from settings · unsigned`",
    ),
    (
        "Phone keeps the run's own rows",
        "the crawl command, the fetched count, the completion and the sign-off (wrapped), then the heartbeat",
        "v9.2: the two remark rows said nothing of the run; `computed from settings` must reach the phone (mobile 3, art 5)",
    ),
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d[\d.,:%]*").unwrap());
/// `_REWORD`: log.json's "seeded" trips T10's banned-string list; printed as "seed list".
static REWORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(seeded)\b").unwrap());
const REMARKS_X: i64 = 476;
const REMARKS_W: i64 = 758;
const LOG_X: i64 = 226;
const SPEED_X: i64 = 398;
const WIND_X: i64 = 414;
const RIGHT: i64 = 1234;
const PITCH: i64 = 32;
const Y_FIRST: i64 = 150;

type R<T> = Result<T, String>;

fn py(e: PyErr) -> String {
    match e {
        PyErr::Value(m) => format!("ValueError: {m}"),
        PyErr::Other(m) => m,
    }
}

thread_local! {
    /// The root of the last build, for `alt()` (Python's alt reads assets/log.json next to its own file).
    static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// `_dmy(iso)`: "7 Oct 2026".
fn dmy(iso: &str) -> R<String> {
    let head = char_slice(iso, 0, 10);
    let parts: Vec<&str> = head.split('-').collect();
    if parts.len() != 3 {
        return Err(if parts.len() > 3 {
            "ValueError: too many values to unpack (expected 3)".to_string()
        } else {
            format!(
                "ValueError: not enough values to unpack (expected 3, got {})",
                parts.len()
            )
        });
    }
    let d = crate::pyv::int_of_str(parts[2]).map_err(py)?;
    let m = crate::pyv::int_of_str(parts[1]).map_err(py)?;
    let ix = m - 1;
    let ix = if ix < 0 { ix + 12 } else { ix };
    let month = usize::try_from(ix)
        .ok()
        .and_then(|i| MONTHS.get(i))
        .ok_or("IndexError: tuple index out of range")?;
    Ok(format!("{d} {month} {}", parts[0]))
}

/// `_hhmm_utc(iso)`
fn hhmm_utc(iso: &str) -> String {
    if iso.contains('T') && iso.chars().count() >= 16 {
        char_slice(iso, 11, 13) + &char_slice(iso, 14, 16)
    } else {
        String::new()
    }
}

/// `_tokens(s)`: (text, is digits) runs.
fn tokens(s: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut i = 0;
    for m in NUM.find_iter(s) {
        if m.start() > i {
            out.push((s[i..m.start()].to_string(), false));
        }
        out.push((m.as_str().to_string(), true));
        i = m.end();
    }
    if i < s.len() {
        out.push((s[i..].to_string(), false));
    }
    out
}

/// `_reworded(text)`
fn reworded(text: &str) -> String {
    REWORD.replace_all(text, "seed list").into_owned()
}

/// `f"{v:,}"` for a stored number.
fn grouped(v: &Value) -> R<String> {
    if let Some(i) = v.as_i64() {
        return Ok(group_thousands(i as i128));
    }
    if let Some(u) = v.as_u64() {
        return Ok(group_thousands(u as i128));
    }
    if let Some(f) = v.as_f64() {
        let r = float_repr(f);
        return Ok(match r.split_once('.') {
            Some((a, b)) if !a.contains('e') => {
                let n: i128 = a.parse().map_err(|_| r.clone())?;
                let neg = a.starts_with('-');
                let g = group_thousands(n);
                let g = if neg && !g.starts_with('-') {
                    format!("-{g}")
                } else {
                    g
                };
                format!("{g}.{b}")
            }
            _ => r,
        });
    }
    Err(format!(
        "ValueError: Cannot specify ',' with 's'. ({})",
        to_str(v)
    ))
}

/// The edition's typesetting: `T.text_use(..., edition=ed)` and `T.text_width(..., edition=ed)`.
struct Pen<'a, 'k> {
    ed: &'a Edition,
    k: &'k mut Typeset,
}

#[derive(Default)]
struct Tx<'a> {
    fill: Option<&'a str>,
    anchor: Option<&'a str>,
    within: Option<Vec<Num>>,
    truth: Option<&'a str>,
    key: Option<String>,
    font: Option<&'a str>,
    tracking: Option<f64>,
}

fn within(x: i64, y: i64, w: i64, h: i64) -> Option<Vec<Num>> {
    Some(vec![Num::I(x), Num::I(y), Num::I(w), Num::I(h)])
}

impl Pen<'_, '_> {
    fn opts<'o>(&self, t: &'o Tx<'o>) -> Opts<'o> {
        Opts {
            fill: t.fill,
            anchor: t.anchor,
            within: t.within.clone(),
            truth: t.truth,
            key: t.key.clone(),
            edition: self.ed.theme.edition,
            scale: Some(self.ed.scale),
            font: t.font,
            tracking: t.tracking,
            ..Default::default()
        }
    }

    /// `T.text_use(s, x, y, role, edition=ed, **kw)`
    fn tx(&mut self, s: &str, x: Num, y: Num, role: &str, t: &Tx) -> R<String> {
        let o = self.opts(t);
        self.k
            .text_use(s, x, y, role, &o)
            .map_err(|e| format!("ValueError: {e}"))
    }

    /// `T.text_width(s, role, font=font, edition=ed)`
    fn width(&mut self, s: &str, role: &str, font: Option<&str>) -> R<f64> {
        let t = Tx {
            font,
            ..Default::default()
        };
        let o = self.opts(&t);
        self.k
            .text_width(s, role, &o)
            .map_err(|e| format!("ValueError: {e}"))
    }

    /// `_mixed_width(ed, s, italic)` (role "machine", the italic cut "plex-italic").
    fn mixed_width(&mut self, s: &str, italic: bool) -> R<f64> {
        let toks = if italic {
            tokens(s)
        } else {
            vec![(s.to_string(), false)]
        };
        let mut ws = Vec::new();
        for (tok, num) in &toks {
            ws.push(self.width(
                tok,
                "machine",
                if *num { Some("plex-italic") } else { None },
            )?);
        }
        Ok(pysum(ws))
    }

    /// `_mixed(ed, s, x, y, role, fill, anchor, italic, within=, truth=, key=)`: digit tokens in the italic
    /// cut. Returns (svg, width).
    #[allow(clippy::too_many_arguments)]
    fn mixed(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        fill: &str,
        anchor: &str,
        italic: bool,
        within: Option<Vec<Num>>,
        truth: Option<&str>,
        key: Option<String>,
    ) -> R<(String, Num)> {
        let toks = if italic {
            tokens(s)
        } else {
            vec![(s.to_string(), false)]
        };
        let mut widths = Vec::new();
        for (tok, num) in &toks {
            widths.push(self.width(tok, role, if *num { Some("plex-italic") } else { None })?);
        }
        let total = if widths.is_empty() {
            Num::I(0)
        } else {
            Num::F(pysum(widths.iter().copied()))
        };
        let mut pen = match anchor {
            "end" => x.sub(total),
            "middle" => Num::F(x.f() - total.f() / 2.0),
            _ => x,
        };
        let mut out = String::new();
        for ((tok, num), w) in toks.iter().zip(&widths) {
            let t = Tx {
                fill: Some(fill),
                within: within.clone(),
                truth: if *num { truth } else { None },
                key: if *num { key.clone() } else { None },
                font: if *num { Some("plex-italic") } else { None },
                ..Default::default()
            };
            out.push_str(&self.tx(tok, pen, y, role, &t)?);
            pen = pen.add(Num::F(*w));
        }
        Ok((out, total))
    }
}

type Measure<'m> = dyn FnMut(&str) -> R<f64> + 'm;

/// `_wrap_words(text, width, measure)`
fn wrap_words(text: &str, width: f64, measure: &mut Measure) -> R<Vec<String>> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && measure(&cand)? > width {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    Ok(lines)
}

/// `_wrap(text, width, measure)`: at the ' · ' separators first (the separator stays on the line it ends),
/// then at a space inside a segment that is itself too wide.
fn wrap(text: &str, width: f64, measure: &mut Measure) -> R<Vec<String>> {
    if measure(text)? <= width {
        return Ok(vec![text.to_string()]);
    }
    let segs: Vec<&str> = text.split(" · ").collect();
    if segs.len() == 1 {
        return wrap_words(text, width, measure);
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for (k, seg) in segs.iter().enumerate() {
        let last = k == segs.len() - 1;
        let cand = if cur.is_empty() {
            seg.to_string()
        } else {
            format!("{cur} · {seg}")
        };
        let tail = if last { "" } else { " ·" };
        if !cur.is_empty() && measure(&format!("{cand}{tail}"))? > width {
            lines.push(format!("{cur} ·"));
            cur = seg.to_string();
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    let mut out = Vec::new();
    for ln in lines {
        if measure(&ln)? > width {
            out.extend(wrap_words(&ln, width, measure)?);
        } else {
            out.push(ln);
        }
    }
    Ok(out)
}

/// `_rows(log)`: (rows, sign-off time HHMM, start) through logsim.
fn rows(log: &Value) -> R<(Vec<LogRow>, String, String)> {
    let empty = Value::Object(Map::new());
    let profile = if truthy(get(log, "profile")) {
        get(log, "profile")
    } else {
        &empty
    };
    let entries = list(get(log, "entries"));
    let hosts = if truthy(get(log, "hosts")) {
        int_of(get(log, "hosts")).map_err(py)?
    } else {
        1
    };
    let mut context = Map::new();
    context.insert("version".into(), get(log, "version").clone());
    context.insert("target".into(), get(log, "target").clone());
    let measured = truthy(get(log, "measured"));
    let full = logsim::simulate(
        profile,
        entries,
        hosts,
        get(log, "start"),
        Some(&context),
        measured,
    )
    .map_err(py)?;
    let (_core, close, start) = logsim::rows(log).map_err(py)?;
    Ok((full, close, start))
}

/// `.get(key, default)` as `str()`.
fn sget(v: &Value, key: &str, default: &str) -> String {
    if has(v, key) {
        to_str(get(v, key))
    } else {
        default.to_string()
    }
}

/// `str(x or "")`
fn str_or_empty(v: &Value) -> String {
    if truthy(v) { to_str(v) } else { String::new() }
}

fn kind_is(r: &LogRow, kinds: &[&str]) -> bool {
    r.kind.as_str().is_some_and(|k| kinds.contains(&k))
}

/// `int(data.get("repo_count") or len(data.get("repos") or []))`
fn chart_no(data: &Value) -> R<i128> {
    let rc = get(data, "repo_count");
    if truthy(rc) {
        int_of(rc).map_err(py)
    } else {
        Ok(repos_len(data))
    }
}

fn repos_len(data: &Value) -> i128 {
    let r = get(data, "repos");
    match r {
        Value::Array(a) => a.len() as i128,
        Value::Object(o) => o.len() as i128,
        Value::String(s) => s.chars().count() as i128,
        _ => 0,
    }
}

/// The head line: target · vessel version · date.
fn head_parts(log: &Value, data: &Value, with_target: bool) -> R<String> {
    let vessel = vessel(log);
    let target = str_or_empty(get(log, "target"))
        .replace("http://", "")
        .replace("https://", "");
    let target = target.trim_end_matches('/').to_string();
    let version = {
        let v = get(log, "version");
        if truthy(v) {
            to_str(v)
        } else {
            str_or_empty(get(get(data, "edition"), "version"))
        }
    };
    let date = {
        let v = get(log, "date");
        if truthy(v) {
            to_str(v)
        } else {
            str_or_empty(get(data, "taken"))
        }
    };
    let vv = format!("{vessel} {version}").trim().to_string();
    let dd = if date.is_empty() {
        String::new()
    } else {
        dmy(&date)?
    };
    let mut parts: Vec<String> = Vec::new();
    if with_target {
        parts.push(target);
    }
    parts.push(vv);
    parts.push(dd);
    Ok(parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · "))
}

fn vessel(log: &Value) -> String {
    let v = get(log, "vessel");
    if truthy(v) {
        to_str(v)
    } else {
        "rustmapper".into()
    }
}

/// `_heartbeat_line(ctx)`
fn heartbeat_line(data: &Value, log: &Value) -> R<String> {
    let t = get(get(log, "heartbeat"), "template");
    let tmpl = if truthy(t) {
        to_str(t)
    } else {
        "{HHMM} UTC · watch kept by cron · {commits} commits · {repos} repositories".into()
    };
    let upd = str_or_empty(get(data, "updated_at"));
    if upd.is_empty() {
        return Ok(String::new());
    }
    let commits = get(data, "commits");
    let repos = {
        let rc = get(data, "repo_count");
        if truthy(rc) {
            to_str(rc)
        } else {
            repos_len(data).to_string()
        }
    };
    let commits_s = if commits.is_null() {
        "—".to_string()
    } else {
        group_thousands(int_of(commits).map_err(py)?)
    };
    Ok(tmpl
        .replace("{HHMM}", &hhmm_utc(&upd))
        .replace("{commits}", &commits_s)
        .replace("{repos}", &repos))
}

fn truth(italic: bool) -> Option<&'static str> {
    Some(if italic { "illustrative" } else { "measured" })
}

static HB_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^(<g [^>]*>)(.*)(</g>)$").unwrap());
static USE_EL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<use [^>]*/>").unwrap());

fn desk(ctx: &mut Ctx, log: &Value) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let data = ctx.data;
    let (w_, h_) = size("desk");
    let mut still_tl = Timeline::new(NAME, false, false);
    let tl: &mut Timeline = if ed.motion {
        &mut *ctx.tl
    } else {
        &mut still_tl
    };
    let mut p = Pen { ed, k: &mut *ctx.k };
    let (rows, close, _start) = rows(log)?;
    let measured = truthy(get(log, "measured"));
    let italic = !measured;
    let chart_no = chart_no(data)?;

    let (r0, r1) = rules("desk");
    let mut out: Vec<String> = vec![C::frame(w_, h_, t, (r0, r1))];
    out.push(format!(
        "<path d=\"M104 {r1}V{}\" fill=\"none\" {}/>",
        h_ - r1,
        C::stroke_c("PEN", t.accent, 0.55, "butt")
    ));
    out.push(format!(
        "<path d=\"M{r1} 126H{}\" fill=\"none\" {}/>",
        w_ - r1,
        C::stroke_c("PEN", t.ink, 0.6, "butt")
    ));
    let mut n_lines = 0;
    for r in rows.iter().take(10) {
        let room = if kind_is(r, &["cmd", "crawl"]) {
            REMARKS_W as f64 - p.width("$ ", "machine-strong", None)?
        } else {
            REMARKS_W as f64
        };
        let text = reworded(&r.text);
        n_lines += wrap(&text, room, &mut |s: &str| p.mixed_width(s, italic))?.len() as i64;
    }
    let n_rules = n_lines + 2;
    let d: String = (0..n_rules)
        .map(|k| format!("M{r1} {}H{}", Y_FIRST + 8 + PITCH * k, w_ - r1))
        .collect();
    out.push(format!(
        "<path d=\"{d}\" fill=\"none\" {}/>",
        C::stroke_full("HAIR", t.hair, None, None, None, "butt", None)
    ));
    let vessel = vessel(log);
    out.push(p.tx(
        &format!("Log of the {vessel}"),
        Num::I(120),
        Num::I(86),
        "sea-name",
        &Tx {
            fill: Some(t.ink),
            tracking: Some(0.0),
            ..Default::default()
        },
    )?);
    let head = head_parts(log, data, true)?;
    out.push(
        p.mixed(
            &head,
            Num::I(w_ - r0),
            Num::I(20),
            "machine",
            t.muted,
            "end",
            italic,
            None,
            None,
            None,
        )?
        .0,
    );
    let stale = truthy(get(data, "no_sounding"))
        || get(get(data, "provenance"), "mode").as_str() == Some("cache-failed");
    if stale {
        let taken = str_or_empty(get(data, "taken"));
        out.push(p.tx(
            &format!("no sounding taken {}", dmy(&taken)?),
            Num::I(RIGHT),
            Num::I(90),
            "note",
            &Tx {
                fill: Some(t.ink2),
                anchor: Some("end"),
                ..Default::default()
            },
        )?);
    }
    let heads = [
        ("TIME", 44, "start"),
        ("LOG · URLS", LOG_X, "end"),
        ("SPEED · REQ/S", SPEED_X, "end"),
        ("WIND", WIND_X, "start"),
        ("REMARKS", REMARKS_X, "start"),
    ];
    for (s, x, a) in heads {
        out.push(p.tx(
            s,
            Num::I(x),
            Num::I(116),
            "machine",
            &Tx {
                fill: Some(t.ink2),
                anchor: Some(a),
                tracking: Some(1.0),
                ..Default::default()
            },
        )?);
    }
    let mut y = Y_FIRST;
    for (i, r) in rows.iter().take(10).enumerate() {
        out.push(
            p.mixed(
                &r.time,
                Num::I(44),
                Num::I(y),
                "machine",
                t.muted,
                "start",
                italic,
                None,
                truth(italic),
                Some(format!("row.{i}.time")),
            )?
            .0,
        );
        let dash_tx = Tx {
            fill: Some(t.muted),
            anchor: Some("end"),
            ..Default::default()
        };
        if !r.log.is_null() {
            out.push(
                p.mixed(
                    &grouped(&r.log)?,
                    Num::I(LOG_X),
                    Num::I(y),
                    "machine",
                    t.ink,
                    "end",
                    italic,
                    None,
                    truth(italic),
                    Some(format!("row.{i}.log")),
                )?
                .0,
            );
        } else {
            out.push(p.tx("—", Num::I(LOG_X), Num::I(y), "machine", &dash_tx)?);
        }
        if !r.speed.is_null() {
            let sp = crate::pyv::float_of(&r.speed).map_err(py)?;
            out.push(
                p.mixed(
                    &fixed(sp, 1),
                    Num::I(SPEED_X),
                    Num::I(y),
                    "machine",
                    t.ink,
                    "end",
                    italic,
                    None,
                    truth(italic),
                    Some(format!("row.{i}.speed")),
                )?
                .0,
            );
        } else {
            out.push(p.tx("—", Num::I(SPEED_X), Num::I(y), "machine", &dash_tx)?);
        }
        let wind_tx = Tx {
            fill: Some(t.muted),
            ..Default::default()
        };
        if truthy(&r.wind) {
            out.push(p.tx(
                &to_str(&r.wind),
                Num::I(WIND_X),
                Num::I(y),
                "machine",
                &wind_tx,
            )?);
        } else if !r.speed.is_null() {
            out.push(p.tx("—", Num::I(WIND_X), Num::I(y), "machine", &wind_tx)?);
        }
        let mut wi = within(REMARKS_X, y - 16, REMARKS_W, 23);
        let mut pen = Num::I(REMARKS_X);
        if kind_is(r, &["cmd", "crawl"]) {
            out.push(p.tx(
                "$",
                pen,
                Num::I(y),
                "machine-strong",
                &Tx {
                    fill: Some(t.ink),
                    within: wi.clone(),
                    ..Default::default()
                },
            )?);
            pen = pen.add(Num::F(p.width("$ ", "machine-strong", None)?));
        }
        let text = reworded(&r.text);
        let room = (REMARKS_X + REMARKS_W) as f64 - pen.f();
        let lines = wrap(&text, room, &mut |s: &str| p.mixed_width(s, italic))?;
        for (li, line) in lines.iter().enumerate() {
            if li > 0 {
                y += PITCH;
                pen = Num::I(REMARKS_X);
                wi = within(REMARKS_X, y - 16, REMARKS_W, 23);
            }
            let (svg, w) = p.mixed(
                line,
                pen,
                Num::I(y),
                "machine",
                t.ink,
                "start",
                italic,
                wi.clone(),
                truth(italic),
                Some(format!("row.{i}.remark")),
            )?;
            if pen.f() + w.f() > (REMARKS_X + REMARKS_W) as f64 + 0.5 {
                return Err(format!(
                    "ValueError: log remark {i} is {} px wide; the column holds {REMARKS_W}",
                    fixed(pen.f() + w.f() - REMARKS_X as f64, 0)
                ));
            }
            out.push(svg);
        }
        y += PITCH;
    }
    let (so_y, hb_y) = (y, y + PITCH);
    let so = get(log, "signoff");
    let initials = str_or_empty(get(so, "initials"));
    let so_text = sget(so, "text", "Log closed");
    if measured && !initials.is_empty() {
        let sig_w = p.width(&initials, "note", None)?;
        out.push(p.tx(
            &initials,
            Num::I(RIGHT),
            Num::I(so_y),
            "note",
            &Tx {
                fill: Some(t.ink2),
                anchor: Some("end"),
                ..Default::default()
            },
        )?);
        out.push(
            p.mixed(
                &format!("{so_text} {close} · "),
                Num::F(RIGHT as f64 - sig_w),
                Num::I(so_y),
                "machine",
                t.muted,
                "end",
                false,
                None,
                None,
                None,
            )?
            .0,
        );
    } else {
        out.push(
            p.mixed(
                &format!("{so_text} {close} · computed from settings · unsigned"),
                Num::I(RIGHT),
                Num::I(so_y),
                "machine",
                t.muted,
                "end",
                true,
                None,
                Some("illustrative"),
                Some("signoff".into()),
            )?
            .0,
        );
    }
    let line = if ctx.heartbeat {
        heartbeat_line(data, log)?
    } else {
        String::new()
    };
    let hb_x: i64 = 120;
    if hb_y + 8 + 10 > h_ - r1 {
        return Err(format!(
            "ValueError: log: the heartbeat rule is at {}; the inner rule is at {}",
            hb_y + 8,
            h_ - r1
        ));
    }
    let adv = p.width("0", "machine", None)?;
    let cw = round_n(adv - 1.0, 1);
    if !line.is_empty() {
        let whole = p.tx(
            &line,
            Num::I(hb_x),
            Num::I(hb_y),
            "machine",
            &Tx {
                fill: Some(t.ink),
                truth: Some("measured"),
                key: Some("heartbeat".into()),
                ..Default::default()
            },
        )?;
        let m = HB_GROUP
            .captures(&whole)
            .ok_or("AttributeError: 'NoneType' object has no attribute 'groups'")?;
        let (head_g, inner, tail_g) = (&m[1], &m[2], &m[3]);
        let uses: Vec<&str> = USE_EL.find_iter(inner).map(|u| u.as_str()).collect();
        let mut items: Vec<(String, f64)> = Vec::new();
        let mut xs: Vec<f64> = Vec::new();
        let mut ui = 0;
        for (i, ch) in line.chars().enumerate() {
            if ch == ' ' {
                items.push((String::new(), adv));
            } else {
                let u = uses.get(ui).ok_or("IndexError: list index out of range")?;
                items.push((u.to_string(), adv));
                ui += 1;
            }
            xs.push(round_n(hb_x as f64 + (i + 1) as f64 * adv, 1));
        }
        if ui != uses.len() {
            return Err(
                "ValueError: heartbeat glyphs do not map one-to-one onto characters".into(),
            );
        }
        let (typed, end, times) = tl.typed(&line, 44.0, 11, &items)?;
        out.push(format!("{head_g}{typed}{tail_g}"));
        let half = (end * 2.0).ceil() / 2.0;
        let blink = if half > 48.5 { half } else { 48.5 };
        let mut ctimes = vec![round_n(times[0] - 0.001, 3)];
        ctimes.extend(&times);
        let mut cxs = vec![hb_x as f64];
        cxs.extend(&xs);
        out.push(tl.cursor(
            &ctimes,
            &cxs,
            (hb_y - 15) as f64,
            cw,
            20.0,
            Some(blink),
            t.ink,
            Some("cursor"),
        )?);
    } else {
        out.push(p.tx(
            "$",
            Num::I(hb_x),
            Num::I(hb_y),
            "machine-strong",
            &Tx {
                fill: Some(t.ink),
                ..Default::default()
            },
        )?);
        let px = hb_x as f64 + p.width("$ ", "machine-strong", None)?;
        out.push(tl.cursor(
            &[48.5],
            &[px],
            (hb_y - 15) as f64,
            cw,
            20.0,
            Some(48.5),
            t.ink,
            Some("cursor"),
        )?);
    }
    out.push(p.tx(
        &format!("CHART NO. {chart_no} · SHEET 4"),
        Num::I(r0),
        Num::I(h_ - 10),
        "label-caps",
        &Tx {
            fill: Some(t.muted),
            key: Some("folio".into()),
            ..Default::default()
        },
    )?);
    Ok(E::svg_paper(
        ed,
        w_,
        h_,
        &out.concat(),
        &p.k.glyph_defs(),
        NAME,
        t.paper_log,
    ))
}

/// `_phone_rows(rows)`: the crawl command, the health entry and the completion (the first out row at speed 0).
fn phone_rows(rows: &[LogRow]) -> Vec<LogRow> {
    let mut picked: Vec<LogRow> = rows
        .iter()
        .filter(|r| kind_is(r, &["crawl", "health"]))
        .cloned()
        .collect();
    let done = rows
        .iter()
        .find(|r| kind_is(r, &["out"]) && r.speed.as_f64() == Some(0.0));
    if let Some(d) = done {
        picked.push(d.clone());
    }
    let index = |r: &LogRow| rows.iter().position(|x| x == r).unwrap_or(0);
    picked.sort_by_key(index);
    if picked.is_empty() {
        let rest: Vec<LogRow> = rows
            .iter()
            .filter(|r| !kind_is(r, &["remark", "beat"]))
            .cloned()
            .collect();
        let n = rest.len();
        return rest[n.saturating_sub(2)..].to_vec();
    }
    picked
}

fn phone(ctx: &mut Ctx, log: &Value) -> R<String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let data = ctx.data;
    let (w_, h_) = size("phone");
    let (r0, r1) = rules("phone");
    let (rows, close, _start) = rows(log)?;
    let measured = truthy(get(log, "measured"));
    let italic = !measured;
    let chart_no = chart_no(data)?;
    let (time_x, margin, text_x, right_p, pitch_p, y0) = (48, 116, 124, 671, 38, 126);
    let col_w = right_p - text_x;
    let mut p = Pen { ed, k: &mut *ctx.k };

    let mut out: Vec<String> = vec![C::frame(w_, h_, t, (r0, r1))];
    let vessel = vessel(log);
    let mut head = head_parts(log, data, true)?;
    if p.mixed_width(&head, italic)? > (w_ - 2 * r0) as f64 {
        head = head_parts(log, data, false)?;
    }
    out.push(
        p.mixed(
            &head,
            Num::F(w_ as f64 / 2.0),
            Num::I(26),
            "machine",
            t.muted,
            "middle",
            italic,
            None,
            None,
            None,
        )?
        .0,
    );
    out.push(format!(
        "<path d=\"M{margin} {r1}V{}\" fill=\"none\" {}/>",
        h_ - r1,
        C::stroke_c("PEN", t.accent, 0.55, "butt")
    ));
    out.push(p.tx(
        &format!("Log of the {vessel}"),
        Num::I(text_x),
        Num::I(80),
        "place-water",
        &Tx {
            fill: Some(t.ink),
            ..Default::default()
        },
    )?);
    out.push(format!(
        "<path d=\"M{r1} 94H{}\" fill=\"none\" {}/>",
        w_ - r1,
        C::stroke_c("PEN", t.ink, 0.6, "butt")
    ));
    // (time, text, prefix $, muted)
    let mut lines: Vec<(Option<String>, String, bool, bool)> = Vec::new();
    for r in phone_rows(&rows) {
        let prefix = kind_is(&r, &["cmd", "crawl"]);
        let room = col_w as f64
            - if prefix {
                p.width("$ ", "machine-strong", None)?
            } else {
                0.0
            };
        let mut wrapped = wrap(&reworded(&r.text), room, &mut |s: &str| {
            p.mixed_width(s, italic)
        })?;
        if wrapped.len() > 1 && room < col_w as f64 {
            let rest = wrapped[1..].join(" ");
            let mut again = wrap(&rest, col_w as f64, &mut |s: &str| p.mixed_width(s, italic))?;
            wrapped.truncate(1);
            wrapped.append(&mut again);
        }
        for (li, line) in wrapped.into_iter().enumerate() {
            lines.push((
                if li == 0 { Some(r.time.clone()) } else { None },
                line,
                prefix && li == 0,
                false,
            ));
        }
    }
    let so = get(log, "signoff");
    let so_text = sget(so, "text", "Log closed");
    let signoff = if truthy(get(log, "measured")) && truthy(get(so, "initials")) {
        format!("{so_text} {close} · {}", to_str(get(so, "initials")))
    } else {
        format!("{so_text} {close} · computed from settings · unsigned")
    };
    for line in wrap(&signoff, col_w as f64, &mut |s: &str| {
        p.mixed_width(s, italic)
    })? {
        lines.push((None, line, false, true));
    }
    let upd = str_or_empty(get(data, "updated_at"));
    let commits = get(data, "commits");
    let hb = if !upd.is_empty() && !commits.is_null() {
        format!(
            "{} · {} commits · {chart_no} repos",
            hhmm_utc(&upd),
            group_thousands(int_of(commits).map_err(py)?)
        )
    } else {
        "$".to_string()
    };
    let n_rules = lines.len() as i64 + 1;
    let d: String = (0..n_rules)
        .map(|k| format!("M{r1} {}H{}", y0 + 8 + pitch_p * k, w_ - r1))
        .collect();
    out.push(format!(
        "<path d=\"{d}\" fill=\"none\" {}/>",
        C::stroke_full("HAIR", t.hair, None, None, None, "butt", None)
    ));
    let mut y = y0;
    for (time, line, prefix, muted) in &lines {
        if let Some(time) = time {
            out.push(
                p.mixed(
                    time,
                    Num::I(time_x),
                    Num::I(y),
                    "machine",
                    t.muted,
                    "start",
                    italic,
                    None,
                    None,
                    None,
                )?
                .0,
            );
        }
        let mut pen = Num::I(text_x);
        let wi = within(text_x, y - 22, col_w, 30);
        if *prefix {
            out.push(p.tx(
                "$",
                pen,
                Num::I(y),
                "machine-strong",
                &Tx {
                    fill: Some(t.ink),
                    within: wi.clone(),
                    ..Default::default()
                },
            )?);
            pen = pen.add(Num::F(p.width("$ ", "machine-strong", None)?));
        }
        let (svg, w) = p.mixed(
            line,
            pen,
            Num::I(y),
            "machine",
            if *muted { t.muted } else { t.ink },
            "start",
            italic || *muted,
            wi,
            truth(italic),
            None,
        )?;
        if pen.f() + w.f() > right_p as f64 + 0.5 {
            return Err(format!(
                "ValueError: log phone: {} is {} px wide; the column holds {col_w}",
                crate::pyv::repr(&Value::from(line.clone())),
                fixed(pen.f() + w.f() - text_x as f64, 0)
            ));
        }
        out.push(svg);
        y += pitch_p;
    }
    if y + 8 > h_ - r1 {
        return Err(format!(
            "ValueError: log phone: the heartbeat rule is at {}; the inner rule is at {}",
            y + 8,
            h_ - r1
        ));
    }
    out.push(p.tx(
        &hb,
        Num::I(text_x),
        Num::I(y),
        "machine",
        &Tx {
            fill: Some(t.ink),
            truth: Some("measured"),
            key: Some("heartbeat".into()),
            ..Default::default()
        },
    )?);
    let cx = text_x as f64 + p.width(&format!("{hb} "), "machine", None)?;
    out.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"13\" height=\"27\" fill=\"{}\"/>",
        E::fmt(cx),
        y - 22,
        t.ink
    ));
    out.push(p.tx(
        &format!("CHART NO. {chart_no} · SHEET 4"),
        Num::I(r0),
        Num::I(h_ - 9),
        "label-caps",
        &Tx {
            fill: Some(t.muted),
            key: Some("folio".into()),
            ..Default::default()
        },
    )?);
    Ok(E::svg_paper(
        ed,
        w_,
        h_,
        &out.concat(),
        &p.k.glyph_defs(),
        NAME,
        t.paper_log,
    ))
}

/// `log` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Log;

impl Sheet for Log {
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
    fn build(&self, ctx: &mut Ctx) -> Result<SheetOut, String> {
        ROOT.with(|r| *r.borrow_mut() = Some(ctx.root.to_path_buf()));
        let log = match ctx.log {
            Some(l) if truthy(l) => l,
            _ => return Err("ValueError: no log: assets/log.json is missing or unreadable".into()),
        };
        let doc = if ctx.ed.phone() {
            phone(ctx, log)?
        } else {
            desk(ctx, log)?
        };
        Ok(SheetOut {
            doc,
            report: Vec::new(),
        })
    }
    fn alt(&self, data: &Value, cfg: &Value) -> String {
        let fallback = "Ship's log on ruled paper: one rustmapper crawl, computed from settings, unsigned. Types once; only the cursor keeps time.";
        let Some(root) = ROOT.with(|r| r.borrow().clone()) else {
            return fallback.into();
        };
        match crate::alts::alt(NAME, data, cfg, &root) {
            Some(Ok(s)) => s,
            _ => fallback.into(),
        }
    }
}
