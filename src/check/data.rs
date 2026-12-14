//! Port of `scripts/checks/data.py`: the honesty checks on assets/stats.json (T7 §7: 1, 3, 10 and the data
//! half of 8).

use super::{CheckResult, Ctx, Finding, fail, info, warn};
use crate::date::Date;
use crate::pyops::{self as py, crash, eq};
use crate::pyv::{PyResult, to_str, truthy};
use serde_json::Value;

const CALENDAR_TOLERANCE: f64 = 0.10;

pub fn check(ctx: &Ctx) -> CheckResult {
    let loaded;
    let stats: &Value = match &ctx.stats {
        Some(v) if v.is_object() => v,
        _ => match crate::pyload::load(&ctx.root.join("assets").join("stats.json")) {
            Ok(v) => {
                loaded = v;
                &loaded
            }
            Err(m) => {
                return Ok(vec![fail(
                    "data.load",
                    format!("stats.json unreadable: {m}"),
                )]);
            }
        },
    };
    findings(ctx, stats).map_err(|e| crash(&e))
}

fn findings(ctx: &Ctx, stats: &Value) -> PyResult<Vec<Finding>> {
    let mut out = Vec::new();
    let (y, m, d) = ctx.today;
    let today = Date { y, m, d };
    for e in crate::model::validate(stats, today)? {
        let code = if e.contains("seeded") {
            "data.seeded"
        } else if e.starts_with("provenance") || e.starts_with("taken") {
            "data.provenance"
        } else if e.starts_with('$') {
            "data.schema"
        } else {
            "data.invariant"
        };
        out.push(fail(code, e));
    }
    let empty_obj = Value::Object(Default::default());
    let empty_list = Value::Array(Vec::new());
    let g = |k: &str| py::get(stats, k);
    let cc = g("calendar_check")?;
    let dis = if truthy(cc) {
        Some(py::get(cc, "disagreement")?)
    } else {
        None
    };
    if dis.is_some_and(|x| !x.is_null())
        && py::gt(
            py::index(cc, "disagreement")?,
            &Value::from(CALENDAR_TOLERANCE),
        )?
    {
        let span = if truthy(py::get(cc, "from")?) && truthy(py::get(cc, "to")?) {
            format!(
                " {}..{}",
                to_str(py::index(cc, "from")?),
                to_str(py::index(cc, "to")?)
            )
        } else {
            " the last 52 weeks".to_string()
        };
        let clone = to_str(py::index(cc, "clone")?);
        let cal = to_str(py::index(cc, "calendar")?);
        let pct = py::pct(py::index(cc, "disagreement")?, 0)?;
        out.push(warn(
            "data.calendar",
            format!(
                "commits on the surveyed repositories over{span}: clones count {clone}, GitHub credits \
                 {cal}: {pct} apart (> 10 %): mark SD"
            ),
        ));
    } else if dis.is_some_and(Value::is_null) {
        out.push(warn(
            "data.calendar",
            "GitHub credits no commits on the surveyed repositories in the window: check the author emails \
             on the account",
        ));
    } else if g("calendar")?.is_null() {
        out.push(info(
            "data.calendar",
            "no GraphQL contribution window in this run; the second instrument is absent",
        ));
    }
    for r in py::iter(py::get_or(stats, "repos", &empty_list)?)? {
        if truthy(py::get(&r, "stale")?) {
            out.push(warn(
                "data.stale",
                format!(
                    "{}: not re-surveyed since {} (Rep)",
                    to_str(py::index(&r, "name")?),
                    to_str(py::get(&r, "stale_since")?)
                ),
            ));
        }
    }
    for u in py::iter(py::get_or(stats, "unsurveyed", &empty_list)?)? {
        out.push(warn(
            "data.unsurveyed",
            format!(
                "{}: {} (ED)",
                to_str(py::index(&u, "name")?),
                to_str(py::index(&u, "reason")?)
            ),
        ));
    }
    let ed = g("edition")?;
    if !truthy(ed) {
        out.push(fail(
            "data.edition",
            "no edition: PyPI unreachable and no cache",
        ));
    } else if truthy(py::get(ed, "stale")?) {
        out.push(warn(
            "data.edition",
            "edition from cache (PyPI unreachable this run)",
        ));
    }
    if !truthy(g("notices")?) {
        out.push(warn("data.notices", "no notices: N = 0"));
    }
    let tide = py::or(g("tide")?, &empty_obj);
    if truthy(tide) && !truthy(py::get(py::or(py::get(tide, "hw")?, &empty_obj), "cause")?) {
        out.push(fail("data.tide", "tide.hw has no cause repo"));
    }
    let v = py::or(g("variation")?, &empty_obj);
    if !py::get(v, "annual_change")?.is_null() {
        let zz = Value::Array(vec![Value::from(0), Value::from(0)]);
        let basis = py::iter(py::or(py::get(v, "basis_days")?, &zz))?;
        let lo = py::extreme(&basis, false)?;
        if py::lt(&lo, py::get_or(v, "min_basis_days", &Value::from(60))?)? {
            out.push(fail(
                "data.variation",
                "annual_change stated on a window under 60 commit-days",
            ));
        }
    }
    for (cid, c) in crate::model::dict_items(py::or(g("claims")?, &empty_obj))? {
        if truthy(py::get(&c, "measured")?) && !crate::claims::upright_ok(&c)? {
            out.push(fail(
                "data.claims",
                format!("claims.{cid} measured without source+sha"),
            ));
        }
    }
    let prov = py::or(g("provenance")?, &empty_obj);
    let inst = py::or(py::get(prov, "instruments")?, &empty_obj);
    if !eq(py::get(inst, "clones")?, &"live".into()) {
        out.push(warn(
            "data.clones",
            "no live clone in this run; every feature is Rep",
        ));
    }
    if !g("repo_count")?.is_null() {
        let nr = py::len(py::get_or(stats, "repos", &empty_list)?)?;
        let nu = py::len(py::get_or(stats, "unsurveyed", &empty_list)?)?;
        let rc = py::index(stats, "repo_count")?;
        if !eq(rc, &Value::from(nr + nu)) {
            out.push(warn(
                "data.repo_count",
                format!(
                    "repo_count {} != surveyed {} + unsurveyed {}",
                    to_str(rc),
                    nr,
                    nu
                ),
            ));
        }
    }
    Ok(out)
}
