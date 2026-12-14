//! Port of `scripts/sheets/instruments.py`: Sheet 5, the equipment list. A chart's own list of fittings in three
//! columns (LEAD · LANGUAGES, LOG · STORES AND QUEUES, LOOKOUT · DECK), each a fitting from chart.toml
//! `[fittings]` dated by the first commit of the repository that carries it; bold = the repository is underway
//! this quarter. Desk 1280×376 in three columns; phone 720×820, one fitting to a row with a leader to the date.

use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::chartlib as c;
use crate::edition::{self as E, Edition};
use crate::pyfmt::Num;
use crate::pyv::{get, int_of, repr, to_str, truthy};
use crate::typeset::Opts;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

pub const NAME: &str = "instruments";
pub const KIND: &str = "strip";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 820)
    } else {
        (1280, 376)
    }
}

/// `RULES`: neat line insets (outer LINE, inner HAIR); 6 px minute bars between.
fn rules(scale: &str) -> (i64, i64) {
    if scale == "phone" { (38, 44) } else { (32, 38) }
}

pub static BREAKS: &[(&str, &str, &str)] = &[
    (
        "A chart's list, not a sidebar",
        "three columns span the sheet inside a minute-bar neat line; DATUM: FIRST COMMIT in the top margin",
        "v9.2 (art 4, owner 8, hydrographer 8): the rotated LEAD / LOG / LOOKOUT said what the column heads say, the sheet \
         had no neat line and no datum, and the fix / waypoint / anchorage / station marks meant other things in the legend",
    ),
    (
        "Neutral gutter tick",
        "chartlib.tick, a 7 px PEN dash before each fitting, defined in the sheet's own <defs>",
        "a symbol means one thing on every sheet of a chart; the tick is in no legend because it says nothing",
    ),
    (
        "Mono column heads, condensed names and dates",
        "LEAD · LANGUAGES etc. in machine 19 at tracking 0; names in Condensed",
        "an inventory is typed, not lettered (T9 §2C); LOG · STORES AND QUEUES tracked at 1.0 crossed the next column's rule",
    ),
    (
        "Columns at 48, 443, 838 on a 395 px pitch",
        "names 14 px after the tick, the date right-aligned 12 px before the next rule",
        "v9.2: the left third was the rotated words' panel; the columns now use the whole 1184 px between the inner rules",
    ),
    (
        "Rows on a 40 px pitch, sheet 376 tall",
        "heads at 80, six rows 116→316, the inner rule at 338, the folio at 366",
        "19 px names on a 34 px pitch touched (v9.1); the neat line and the margin lines add 16 px over v9.1's 360",
    ),
    (
        "Phone carries the heads, the dates and the bold",
        "720×820: a head row per group, fittings one to a row at 26 px on a 32 px \
         pitch with a dotted leader to the date, the active fitting in the spread stroke",
        "v9.2 (mobile 11): the phone edition named the fittings and nothing else; the alt promised dates and bold; two to a row \
         would not hold `Prometheus · Grafana` and its date in 292 px",
    ),
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const COL_X: [i64; 3] = [48, 443, 838];
const COL_PITCH: i64 = 395;
// within a column: the tick, the name, the date's right edge
const TICK_X: i64 = 10;
const NAME_X: i64 = 24;
const DATE_X: i64 = COL_PITCH - 12;
// row pitch, the column heads' baseline, the first row's baseline
const PITCH: i64 = 40;
const Y_HEADS: i64 = 80;
const Y_FIRST: i64 = 116;

fn ve(e: impl std::fmt::Display) -> String {
    format!("ValueError: {e}")
}

/// `_my(iso)`: "Mon YYYY" from an ISO date, "" without one.
fn my(iso: &Value) -> Result<String, String> {
    if !truthy(iso) {
        return Ok(String::new());
    }
    let s: Vec<char> = to_str(iso).chars().collect();
    if s.len() < 7 {
        return Ok(String::new());
    }
    let m: String = s[5..7].iter().collect();
    let n = crate::pyv::int_of_str(&m).map_err(ve)? - 1;
    let ix = if n < 0 { n + 12 } else { n };
    if !(0..12).contains(&ix) {
        return Err("IndexError: tuple index out of range".into());
    }
    let y: String = s[..4].iter().collect();
    Ok(format!("{} {y}", MONTHS[ix as usize]))
}

/// `_fittings(cfg)`: the groups (code, gloss) and the items.
fn fittings(cfg: &Value) -> (Vec<(Value, Value)>, Vec<Value>) {
    let f = get(cfg, "fittings");
    let groups_v = get(f, "groups");
    let groups: Vec<(Value, Value)> = if truthy(groups_v) {
        groups_v
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|g| {
                        let g = g.as_array().cloned().unwrap_or_default();
                        (
                            g.first().cloned().unwrap_or(Value::Null),
                            g.get(1).cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        [
            ("LEAD", "Languages"),
            ("LOG", "Stores and queues"),
            ("LOOKOUT", "Deck"),
        ]
        .iter()
        .map(|(a, b)| (Value::from(*a), Value::from(*b)))
        .collect()
    };
    let items_v = get(f, "items");
    let items = if truthy(items_v) {
        items_v.as_array().cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    (groups, items)
}

/// `_repo_index(data)`: by name, lower-cased name and alias.
fn repo_index(data: &Value) -> HashMap<String, &Value> {
    let mut idx = HashMap::new();
    if let Some(repos) = get(data, "repos").as_array() {
        for r in repos {
            let name = to_str(get(r, "name"));
            idx.insert(name.clone(), r);
            idx.insert(name.to_lowercase(), r);
            if let Some(al) = get(r, "aliases").as_array() {
                for a in al {
                    idx.insert(to_str(a), r);
                }
            }
        }
    }
    idx
}

/// `str(item.get(key, ""))`
fn item_str(item: &Value, key: &str) -> String {
    match item.as_object().and_then(|o| o.get(key)) {
        None => String::new(),
        Some(v) => to_str(v),
    }
}

/// `_repo_of(item, repos)`
fn repo_of<'a>(item: &Value, repos: &HashMap<String, &'a Value>) -> Option<&'a Value> {
    let r = item_str(item, "repo");
    repos
        .get(&r)
        .copied()
        .filter(|v| truthy(v))
        .or_else(|| repos.get(&r.to_lowercase()).copied())
        .filter(|v| truthy(v))
}

/// `int(data.get("repo_count") or len(data.get("repos") or []))`
fn chart_no(data: &Value) -> Result<i128, String> {
    let rc = get(data, "repo_count");
    if truthy(rc) {
        if let Some(f) = rc.as_f64()
            && !rc.is_i64()
            && !rc.is_u64()
        {
            return Ok(f.trunc() as i128);
        }
        return int_of(rc).map_err(ve);
    }
    Ok(get(data, "repos").as_array().map(|a| a.len()).unwrap_or(0) as i128)
}

fn tick_defs(theme: &crate::tokens::Theme) -> String {
    format!("<g id=\"{NAME}-sym-tick\">{}</g>", c::tick(theme))
}

/// `_bold(svg, color)`: faux-bold for the one condensed cut, a .45 px spread stroke in the fill colour.
fn bold(svg: &str, color: &str) -> String {
    svg.replacen(
        &format!("<g fill=\"{color}\""),
        &format!(
            "<g fill=\"{color}\" stroke=\"{color}\" stroke-width=\"0.45\" paint-order=\"stroke\" stroke-linejoin=\"round\""
        ),
        1,
    )
}

struct Tx<'c, 'a> {
    ctx: &'c mut Ctx<'a>,
}

impl Tx<'_, '_> {
    fn ed(&self) -> &Edition {
        self.ctx.ed
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        fill: &str,
        anchor: Option<&str>,
        truth: Option<&str>,
        key: Option<String>,
    ) -> Result<String, String> {
        let ed = self.ctx.ed;
        let o = Opts {
            fill: Some(fill),
            anchor,
            truth,
            key,
            edition: ed.theme.edition,
            scale: Some(ed.scale),
            ..Default::default()
        };
        self.ctx.k.text_use(s, x, y, role, &o).map_err(ve)
    }
    fn width(&mut self, s: &str, role: &str) -> Result<f64, String> {
        let ed = self.ctx.ed;
        let o = Opts {
            edition: ed.theme.edition,
            scale: Some(ed.scale),
            ..Default::default()
        };
        self.ctx.k.text_width(s, role, &o).map_err(ve)
    }
}

fn group_count(items: &[Value], code: &Value) -> usize {
    items.iter().filter(|i| get(i, "group") == code).count()
}

fn desk(ctx: &mut Ctx) -> Result<String, String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let (data, cfg) = (ctx.data, ctx.cfg);
    let (w, h) = size("desk");
    let (r0, r1) = rules("desk");
    let (groups, items) = fittings(cfg);
    let repos = repo_index(data);
    let chart_no = chart_no(data)?;
    let mut tx = Tx { ctx };

    let mut out: Vec<String> = vec![c::frame(w, h, t, (r0, r1))];
    out.push(tx.text(
        "DATUM: FIRST COMMIT",
        Num::F(w as f64 / 2.0),
        Num::I(20),
        "label-caps",
        t.ink,
        Some("middle"),
        None,
        Some("unit".into()),
    )?);
    let rows = groups
        .iter()
        .map(|g| group_count(&items, &g.0))
        .chain([6])
        .max()
        .unwrap_or(6) as i64;
    let y_top = Y_HEADS - 20;
    let y_bot = Y_FIRST + (rows - 1) * PITCH + 10;
    if y_bot > h - r1 - 8 {
        return Err(ve(format!(
            "instruments: {rows} rows reach {y_bot}; the inner rule is at {}",
            h - r1
        )));
    }
    for x in [COL_X[1] - 12, COL_X[2] - 12] {
        out.push(format!(
            "<path d=\"M{x} {y_top}V{y_bot}\" fill=\"none\" {}/>",
            c::stroke_c("HAIR", t.ink, 0.6, "butt")
        ));
    }
    for (gi, (code, gloss)) in groups.iter().take(3).enumerate() {
        let cx = COL_X[gi];
        out.push(tx.text(
            &format!("{} · {}", to_str(code), to_str(gloss).to_uppercase()),
            Num::I(cx + NAME_X),
            Num::I(Y_HEADS),
            "machine",
            t.ink2,
            None,
            None,
            None,
        )?);
        let col_items: Vec<&Value> = items.iter().filter(|i| get(i, "group") == code).collect();
        for (ri, item) in col_items.into_iter().enumerate() {
            let y = Y_FIRST + ri as i64 * PITCH;
            let name = item_str(item, "name");
            let repo = repo_of(item, &repos);
            let active = repo.is_some_and(|r| truthy(get(r, "active")));
            let fill = if active { t.ink } else { t.ink2 };
            let run = tx.text(
                &name,
                Num::I(cx + NAME_X),
                Num::I(y),
                "label",
                fill,
                None,
                None,
                None,
            )?;
            out.push(if active { bold(&run, fill) } else { run });
            out.push(c::use_sym(
                "tick",
                (cx + TICK_X) as f64,
                (y - 6) as f64,
                NAME,
                1.0,
                0.0,
            ));
            let pen = (cx + NAME_X) as f64 + tx.width(&name, "label")?;
            let fitted = match repo {
                Some(r) => my(get(r, "first"))?,
                None => String::new(),
            };
            let fw = if fitted.is_empty() {
                0.0
            } else {
                tx.width(&fitted, "label")?
            };
            let lead_end = if fitted.is_empty() {
                (cx + DATE_X) as f64
            } else {
                (cx + DATE_X) as f64 - fw - 8.0
            };
            if lead_end - (pen + 8.0) >= 10.0 {
                out.push(format!(
                    "<path d=\"M{} {}H{}\" fill=\"none\" {}/>",
                    E::fmt(pen + 8.0),
                    E::fmt((y - 1) as f64),
                    E::fmt(lead_end),
                    c::stroke_full(
                        "HAIR",
                        t.ink2,
                        Some(0.9),
                        Some("TRACK"),
                        None,
                        "round",
                        None
                    )
                ));
            }
            if !fitted.is_empty() {
                out.push(tx.text(
                    &fitted,
                    Num::I(cx + DATE_X),
                    Num::I(y),
                    "label",
                    t.ink2,
                    Some("end"),
                    Some("measured"),
                    Some(format!("fitted.{name}")),
                )?);
            }
        }
    }
    out.push(tx.text(
        &format!("CHART NO. {chart_no} · SHEET 5"),
        Num::I(r0),
        Num::I(h - 10),
        "label-caps",
        t.muted,
        None,
        None,
        Some("folio".into()),
    )?);
    let defs = tick_defs(t) + &tx.ctx.k.glyph_defs();
    Ok(E::svg(tx.ed(), w, h, &out.concat(), &defs, NAME))
}

/// One list at 26 px: each group's head across the sheet, then its fittings one to a row, the name left, a
/// dotted leader, the date right; the active fitting in the spread stroke.
fn phone(ctx: &mut Ctx) -> Result<String, String> {
    let ed = ctx.ed;
    let t = ed.theme;
    let (data, cfg) = (ctx.data, ctx.cfg);
    let (w, h) = size("phone");
    let (r0, r1) = rules("phone");
    let (groups, items) = fittings(cfg);
    let repos = repo_index(data);
    let chart_no = chart_no(data)?;
    const X0: i64 = 56;
    const X1: i64 = 664;
    const PITCH_P: i64 = 32;
    const HEAD_GAP: i64 = 32;
    const GROUP_GAP: i64 = 16;
    const TICK_P: i64 = 6;
    const NAME_P: i64 = 22;
    let mut tx = Tx { ctx };

    let ink2 = if ed.dark() { t.ink } else { t.ink2 }; // phone night: semantic text in full ink (10)
    let mut out: Vec<String> = vec![c::frame(w, h, t, (r0, r1))];
    out.push(tx.text(
        "DATUM: FIRST COMMIT",
        Num::F(w as f64 / 2.0),
        Num::I(26),
        "label-caps",
        t.ink,
        Some("middle"),
        None,
        Some("unit".into()),
    )?);
    let mut y = r1 + 40;
    for (gi, (code, gloss)) in groups.iter().take(3).enumerate() {
        if gi > 0 {
            y += GROUP_GAP;
        }
        out.push(tx.text(
            &format!("{} · {}", to_str(code), to_str(gloss).to_uppercase()),
            Num::I(X0),
            Num::I(y),
            "label",
            ink2,
            None,
            None,
            None,
        )?);
        out.push(format!(
            "<path d=\"M{X0} {}H{X1}\" fill=\"none\" {}/>",
            y + 8,
            c::stroke_c("HAIR", t.ink, 0.6, "butt")
        ));
        y += HEAD_GAP;
        for item in items.iter().filter(|i| get(i, "group") == code) {
            let name = item_str(item, "name");
            let repo = repo_of(item, &repos);
            let active = repo.is_some_and(|r| truthy(get(r, "active")));
            let fill = if active { t.ink } else { ink2 };
            let fitted = match repo {
                Some(r) => my(get(r, "first"))?,
                None => String::new(),
            };
            let fw = if fitted.is_empty() {
                0.0
            } else {
                tx.width(&fitted, "label")?
            };
            let nw = tx.width(&name, "label")?;
            if (X0 + NAME_P) as f64 + nw + 8.0 + fw > X1 as f64 {
                return Err(ve(format!(
                    "instruments phone: {} and its date need {:.0} px; the row holds {}",
                    repr(&Value::from(name.as_str())),
                    NAME_P as f64 + nw + 8.0 + fw,
                    X1 - X0
                )));
            }
            let run = tx.text(
                &name,
                Num::I(X0 + NAME_P),
                Num::I(y),
                "label",
                fill,
                None,
                None,
                None,
            )?;
            out.push(if active { bold(&run, fill) } else { run });
            out.push(c::use_sym(
                "tick",
                (X0 + TICK_P) as f64,
                (y - 8) as f64,
                NAME,
                1.3,
                0.0,
            ));
            let pen = (X0 + NAME_P) as f64 + nw;
            let lead_end = if fitted.is_empty() {
                X1 as f64
            } else {
                X1 as f64 - fw - 10.0
            };
            if lead_end - (pen + 10.0) >= 14.0 {
                out.push(format!(
                    "<path d=\"M{} {}H{}\" fill=\"none\" {}/>",
                    E::fmt(pen + 10.0),
                    E::fmt((y - 1) as f64),
                    E::fmt(lead_end),
                    c::stroke_full(
                        "HAIR",
                        t.ink2,
                        Some(0.9),
                        Some("TRACK"),
                        None,
                        "round",
                        None
                    )
                ));
            }
            if !fitted.is_empty() {
                out.push(tx.text(
                    &fitted,
                    Num::I(X1),
                    Num::I(y),
                    "label",
                    ink2,
                    Some("end"),
                    Some("measured"),
                    Some(format!("fitted.{name}")),
                )?);
            }
            y += PITCH_P;
        }
    }
    if y - PITCH_P + 10 > h - r1 {
        return Err(ve(format!(
            "instruments phone: the list reaches {}; the inner rule is at {}",
            y - PITCH_P + 10,
            h - r1
        )));
    }
    out.push(tx.text(
        &format!("CHART NO. {chart_no} · SHEET 5"),
        Num::I(r0),
        Num::I(h - 9),
        "label-caps",
        t.muted,
        None,
        None,
        Some("folio".into()),
    )?);
    let defs = tick_defs(t) + &tx.ctx.k.glyph_defs();
    Ok(E::svg(tx.ed(), w, h, &out.concat(), &defs, NAME))
}

static SYM_HREF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r##"href="#{NAME}-sym-([\w-]+)""##)).unwrap());

/// The build-report hook: the sheet's symbols used, sorted.
fn symbols_used(doc: &str) -> Value {
    let set: BTreeSet<String> = SYM_HREF
        .captures_iter(doc)
        .map(|m| m[1].to_string())
        .collect();
    json!(set.into_iter().collect::<Vec<_>>())
}

/// `instruments` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Instruments;

impl Sheet for Instruments {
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
        let doc = if ctx.ed.phone() {
            phone(ctx)?
        } else {
            desk(ctx)?
        };
        let report = vec![("symbols_used", symbols_used(&doc))];
        Ok(SheetOut { doc, report })
    }
    /// True of every edition (v9.2): the phone carries the dates and the bold too; no column count.
    fn alt(&self, _data: &Value, cfg: &Value) -> String {
        let (groups, items) = fittings(cfg);
        let mut glosses: Vec<String> = groups
            .iter()
            .take(3)
            .map(|g| to_str(&g.1).to_lowercase())
            .collect();
        if glosses.is_empty() {
            glosses = vec![
                "languages".into(),
                "stores and queues".into(),
                "deck".into(),
            ];
        }
        format!(
            "Instruments carried, {} fittings: {}; dated by first commit. Bold: underway this quarter; the rest when asked.",
            items.len(),
            glosses.join(", ")
        )
    }
}
