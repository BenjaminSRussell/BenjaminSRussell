//! Port of scripts/checks/type.py: the type lint (T5 §5.1) and the glyph budget (T5 §2.3) over the build
//! report's `text[]` runs.

use super::{CheckResult, Ctx, Finding, fail};
use crate::pyv::{to_str, truthy};
use crate::typeset::lint_records;
use serde_json::Value;

/// `budget_for(sheet)["glyph_defs"]`
fn glyph_budget(sheet: &str) -> i64 {
    if sheet == "approaches" { 260 } else { 160 }
}

/// `check_report(report)`: "name: message" strings.
pub fn check_report(report: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let sheets = report.get("sheets").filter(|s| truthy(s));
    let Some(sheets) = sheets else {
        return Ok(out);
    };
    let sheets = sheets.as_object().ok_or_else(|| {
        format!(
            "AttributeError: '{}' object has no attribute 'items'",
            crate::pyv::type_name(sheets)
        )
    })?;
    for (name, sheet) in sheets {
        let runs: &[Value] = sheet
            .get("text")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let ed = if name.contains("night") {
            "night"
        } else {
            "day"
        };
        let sc = if name.contains("phone") {
            "phone"
        } else {
            "desk"
        };
        let sh = name.split('-').next().unwrap_or("");
        for err in lint_records(runs, ed, Some(sc), Some(sh)) {
            out.push(format!("{name}: {err}"));
        }
        if let Some(n) = sheet.get("glyph_defs").filter(|n| !n.is_null()) {
            let budget = glyph_budget(sh);
            if n.as_f64().is_some_and(|v| v > budget as f64) {
                out.push(format!(
                    "{name}: {} glyph defs (budget {budget})",
                    to_str(n)
                ));
            }
        }
    }
    Ok(out)
}

/// `_wrap(x)`: "where: msg" -> fail("TYPE", msg, where).
fn wrap(x: &str) -> Finding {
    match x.split_once(": ") {
        Some((w, m)) if !m.is_empty() => fail("TYPE", m).at(w),
        _ => fail("TYPE", x),
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    match &ctx.report {
        Some(r) if r.get("sheets").is_some() => {
            Ok(check_report(r)?.iter().map(|x| wrap(x)).collect())
        }
        // no report: the in-process type registry is empty in a gate run
        _ => Ok(Vec::new()),
    }
}
