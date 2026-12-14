//! Port of scripts/checks/bounds.py: text boxes inside the safe area and free of collisions (T10 check 5).
//!
//! Reads the build-report `text[]` manifest and `exclusions[]` per edition. Every box inside the sheet unless the
//! sheet names the run in `breaks`; no semantic box overlaps another text box or an exclusion it is not `within`;
//! texture boxes ≥ 28 px apart centre to centre.

use super::xml::crash;
use super::{CheckResult, Ctx, Finding, fail, warn};
use crate::pyfmt::fixed;
use crate::pyv::{self, PyErr};
use serde_json::Value;

const FRAME: f64 = 0.0;
const MIN_TEXTURE_GAP: f64 = 28.0;
const OVERLAP_TOL: f64 = 1.0;

type Box4 = [f64; 4];

/// Python `min(seq)` / `max(seq)`: the first extreme wins.
fn pmin(v: &[f64]) -> f64 {
    v[1..].iter().fold(v[0], |m, &x| if x < m { x } else { m })
}
fn pmax(v: &[f64]) -> f64 {
    v[1..].iter().fold(v[0], |m, &x| if x > m { x } else { m })
}

fn float(v: &Value) -> Result<f64, String> {
    pyv::float_of(v).map_err(crash)
}

/// `_box(r)`.
fn text_box(r: &Value) -> Result<Option<Box4>, String> {
    let Some(o) = r.as_object() else {
        return Ok(None);
    };
    let req = |k: &str| o.get(k).and_then(|v| pyv::float_of(v).ok());
    let (Some(x0), Some(x1), Some(y)) = (req("x0"), req("x1"), req("y")) else {
        return Ok(None);
    };
    let size = float(o.get("size").unwrap_or(&Value::from(0)))?;
    let default_y0 = y - 0.75 * size;
    let y0 = match o.get("y0") {
        Some(v) => float(v)?,
        None => default_y0,
    };
    let y1 = match o.get("y1") {
        Some(v) => float(v)?,
        None => y,
    };
    let rot = o.get("rot").unwrap_or(&Value::Null);
    if pyv::truthy(rot) && !o.contains_key("y0") {
        let a = float(rot)?.to_radians();
        let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let (cx, cy) = (x0, y);
        let rotd: Vec<(f64, f64)> = pts
            .iter()
            .map(|&(px, py)| {
                (
                    cx + (px - cx) * a.cos() - (py - cy) * a.sin(),
                    cy + (px - cx) * a.sin() + (py - cy) * a.cos(),
                )
            })
            .collect();
        let xs: Vec<f64> = rotd.iter().map(|p| p.0).collect();
        let ys: Vec<f64> = rotd.iter().map(|p| p.1).collect();
        return Ok(Some([pmin(&xs), pmin(&ys), pmax(&xs), pmax(&ys)]));
    }
    Ok(Some([
        pmin(&[x0, x1]),
        pmin(&[y0, y1]),
        pmax(&[x0, x1]),
        pmax(&[y0, y1]),
    ]))
}

fn overlap(a: &Box4, b: &Box4, tol: f64) -> bool {
    !(a[2] <= b[0] + tol || b[2] <= a[0] + tol || a[3] <= b[1] + tol || b[3] <= a[1] + tol)
}

fn inside(inner: &Box4, outer: &Box4, tol: f64) -> bool {
    inner[0] >= outer[0] - tol
        && inner[1] >= outer[1] - tol
        && inner[2] <= outer[2] + tol
        && inner[3] <= outer[3] + tol
}

fn rget<'a>(r: &'a Value, k: &str) -> Result<&'a Value, String> {
    pyv::sget(r, k).map_err(crash)
}

/// `str(r.get(k))` / `repr(r.get(k))`.
fn s_of(r: &Value, k: &str) -> Result<String, String> {
    Ok(pyv::to_str(rget(r, k)?))
}
fn r_of(r: &Value, k: &str) -> Result<String, String> {
    Ok(pyv::repr(rget(r, k)?))
}

/// `bool(r.get("semantic", r.get("tier") != "texture"))`.
fn semantic(r: &Value) -> Result<bool, String> {
    if pyv::has(r, "semantic") {
        return Ok(pyv::truthy(rget(r, "semantic")?));
    }
    Ok(rget(r, "tier")? != &Value::from("texture"))
}

/// A number as Python arithmetic sees it (`x["x"] + x["w"]`).
fn num(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => Ok(*b as i32 as f64),
        _ => Err(crash(PyErr::other(format!(
            "TypeError: unsupported operand type(s) for +: '{}' and 'int'",
            pyv::type_name(v)
        )))),
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let empty = Value::Object(Default::default());
    let report = ctx
        .report
        .as_ref()
        .filter(|r| pyv::truthy(r))
        .unwrap_or(&empty);
    let sheets = match report.as_object().and_then(|o| o.get("sheets")) {
        Some(s) => s,
        None => &empty,
    };
    let Some(sheets) = sheets.as_object() else {
        return Err(crash(PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'items'",
            pyv::type_name(sheets)
        ))));
    };
    let svgs = ctx.svg_names();
    for (name, e) in sheets {
        if !svgs.contains(name) {
            continue;
        }
        let w = float(pyv::or(rget(e, "w")?, &Value::from(0)))?;
        let h = float(pyv::or(rget(e, "h")?, &Value::from(0)))?;
        let runs = pyv::as_seq(pyv::or(rget(e, "text")?, &Value::Array(vec![]))).map_err(crash)?;
        if runs.is_empty() {
            out.push(
                warn(
                    "BOUNDS-NO-MANIFEST",
                    "no text manifest in the report; bounds not checked",
                )
                .at(name),
            );
            continue;
        }
        let breaks = pyv::as_seq(pyv::or(rget(e, "breaks")?, &Value::Array(vec![])))
            .map_err(crash)?
            .iter()
            .map(pyv::to_str)
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let mut excl: Vec<(Box4, Value)> = Vec::new();
        for x in
            pyv::as_seq(pyv::or(rget(e, "exclusions")?, &Value::Array(vec![]))).map_err(crash)?
        {
            let Some(o) = x.as_object() else { continue };
            if !["x", "y", "w", "h"].iter().all(|k| o.contains_key(*k)) {
                continue;
            }
            let (xx, xy) = (num(&o["x"])?, num(&o["y"])?);
            let b = [xx, xy, xx + num(&o["w"])?, xy + num(&o["h"])?];
            excl.push((b, o.get("name").cloned().unwrap_or(Value::from(""))));
        }
        let safe = (w != 0.0 && h != 0.0).then_some([FRAME, FRAME, w - FRAME, h - FRAME]);
        let mut boxes: Vec<(Box4, &Value)> = Vec::new();
        for r in &runs {
            let Some(b) = text_box(r)? else { continue };
            boxes.push((b, r));
            let s = if pyv::has(r, "s") {
                pyv::to_str(rget(r, "s")?)
            } else {
                String::new()
            };
            if let Some(safe) = &safe
                && !inside(&b, safe, 2.0)
                && !breaks.contains(&s.to_lowercase())
            {
                out.push(
                    fail(
                        "BOUNDS-EDGE",
                        format!(
                            "{} {} leaves the safe area ({},{})–({},{})",
                            s_of(r, "role")?,
                            pyv::repr(&Value::from(s.as_str())),
                            fixed(b[0], 0),
                            fixed(b[1], 0),
                            fixed(b[2], 0),
                            fixed(b[3], 0)
                        ),
                    )
                    .at(name),
                );
            }
        }
        // collisions
        let mut n_coll = 0usize;
        for (i, (a, ra)) in boxes.iter().enumerate() {
            let sem_a = semantic(ra)?;
            for (b, rb) in &boxes[i + 1..] {
                let sem_b = semantic(rb)?;
                if !(sem_a || sem_b) {
                    // texture vs texture: distance rule
                    let ca = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
                    let cb = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                    let dist = (ca.0 - cb.0).hypot(ca.1 - cb.1);
                    if dist < MIN_TEXTURE_GAP && overlap(a, b, -4.0) {
                        n_coll += 1;
                        if n_coll <= 6 {
                            out.push(
                                warn(
                                    "BOUNDS-TEXTURE",
                                    format!(
                                        "texture runs {} and {} {} px apart",
                                        r_of(ra, "s")?,
                                        r_of(rb, "s")?,
                                        fixed(dist, 0)
                                    ),
                                )
                                .at(name),
                            );
                        }
                    }
                    continue;
                }
                if overlap(a, b, OVERLAP_TOL) {
                    n_coll += 1;
                    if n_coll <= 12 {
                        out.push(
                            fail(
                                "BOUNDS-COLLIDE",
                                format!(
                                    "{} {} overlaps {} {}",
                                    s_of(ra, "role")?,
                                    r_of(ra, "s")?,
                                    s_of(rb, "role")?,
                                    r_of(rb, "s")?
                                ),
                            )
                            .at(name),
                        );
                    }
                }
            }
            if sem_a {
                let within = rget(ra, "within")?;
                for (xb, xn) in &excl {
                    if pyv::truthy(within) {
                        let n = match within {
                            Value::Array(v) => v.len(),
                            Value::String(s) => s.chars().count(),
                            Value::Object(o) => o.len(),
                            _ => {
                                return Err(crash(PyErr::other(format!(
                                    "TypeError: object of type '{}' has no len()",
                                    pyv::type_name(within)
                                ))));
                            }
                        };
                        let outer = if n == 4 {
                            let v = pyv::as_seq(within).map_err(crash)?;
                            [float(&v[0])?, float(&v[1])?, float(&v[2])?, float(&v[3])?]
                        } else {
                            *a
                        };
                        if inside(a, &outer, OVERLAP_TOL) {
                            continue;
                        }
                    }
                    if pyv::truthy(xn) {
                        let origin = if pyv::has(ra, "origin") {
                            pyv::to_str(rget(ra, "origin")?)
                        } else {
                            String::new()
                        };
                        if origin
                            .to_lowercase()
                            .contains(&pyv::to_str(xn).to_lowercase())
                        {
                            continue;
                        }
                    }
                    if overlap(a, xb, OVERLAP_TOL) && !inside(a, xb, OVERLAP_TOL) {
                        n_coll += 1;
                        if n_coll <= 12 {
                            let xname = if pyv::truthy(xn) {
                                pyv::to_str(xn)
                            } else {
                                "unnamed".to_string()
                            };
                            out.push(
                                fail(
                                    "BOUNDS-EXCLUSION",
                                    format!(
                                        "{} {} crosses the exclusion {xname}",
                                        s_of(ra, "role")?,
                                        r_of(ra, "s")?
                                    ),
                                )
                                .at(name),
                            );
                        }
                    }
                }
            }
        }
        if n_coll > 12 {
            out.push(
                fail(
                    "BOUNDS-MORE",
                    format!("{} further collisions not listed", n_coll - 12),
                )
                .at(name),
            );
        }
    }
    Ok(out)
}
