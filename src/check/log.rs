//! Port of `scripts/checks/log.py`: assets/log.json v2: schema, check_log rules, consistency with stats.json
//! (T7 §7 check 9, data half).

use super::{CheckResult, Ctx, Finding, fail, info, warn};
use crate::pyops::{self as py, crash};
use crate::pyv::{PyResult, to_str, truthy, type_name};
use serde_json::Value;
use std::path::PathBuf;

/// `log_path(ctx)`: chart.toml's `[log] path` under the root, else assets/log.json.
fn log_path(ctx: &Ctx) -> PathBuf {
    match ctx
        .cfg
        .get("log")
        .and_then(|l| l.get("path"))
        .and_then(Value::as_str)
    {
        Some(rel) if !rel.is_empty() => ctx.root.join(rel),
        _ => ctx.root.join("assets").join("log.json"),
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let loaded;
    let log: &Value = match &ctx.log {
        Some(v) if v.is_object() => v,
        _ => match crate::pyload::load(&log_path(ctx)) {
            Ok(v) => {
                loaded = v;
                &loaded
            }
            Err(m) => return Ok(vec![fail("log.load", format!("log.json unreadable: {m}"))]),
        },
    };
    findings(ctx, log).map_err(|e| crash(&e))
}

fn findings(ctx: &Ctx, log: &Value) -> PyResult<Vec<Finding>> {
    let mut out = Vec::new();
    let schema = &*crate::model::LOG_SCHEMA;
    for e in crate::model::schema_errors(log, schema, schema, "$") {
        out.push(fail("log.schema", e));
    }
    for e in crate::logsim::check_log(log)? {
        out.push(fail("log.rule", e));
    }
    if !truthy(py::get(log, "measured")?) {
        out.push(info(
            "log.computed",
            "log is computed-consistent (italic) until Ben records a real session",
        ));
    }
    // ctx.stats, or a re-read of assets/stats.json that yields None when it fails
    let loaded;
    let stats: Option<&Value> = match &ctx.stats {
        Some(v) if v.is_object() => Some(v),
        _ => match crate::pyload::load(&ctx.root.join("assets").join("stats.json")) {
            Ok(v) => {
                loaded = v;
                Some(&loaded)
            }
            Err(_) => None,
        },
    };
    let Some(stats) = stats.filter(|s| truthy(s)) else {
        return Ok(out);
    };
    if !stats.is_object() {
        return Err(crate::pyv::PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            type_name(stats)
        )));
    }
    let empty_obj = Value::Object(Default::default());
    let ev = py::get(py::or(py::get(stats, "edition")?, &empty_obj), "version")?;
    if truthy(ev) && !py::eq(py::get(log, "version")?, ev) {
        out.push(warn(
            "log.version",
            format!(
                "log version {} != edition {}",
                to_str(py::get(log, "version")?),
                to_str(ev)
            ),
        ));
    }
    let cores = py::get(py::or(py::get(log, "machine")?, &empty_obj), "cores")?;
    let claims = py::or(py::get(stats, "claims")?, &empty_obj);
    let shards = py::or(py::get(claims, "shards")?, &empty_obj);
    if truthy(py::get(shards, "measured")?)
        && !cores.is_null()
        && to_str(py::get(shards, "value")?) != to_str(cores)
    {
        out.push(warn(
            "log.shards",
            format!(
                "claims.shards {} != machine.cores {}",
                to_str(py::get(shards, "value")?),
                to_str(cores)
            ),
        ));
    }
    Ok(out)
}
