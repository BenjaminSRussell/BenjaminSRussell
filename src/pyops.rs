//! Python operators over `serde_json::Value`, with Python's exceptions: `==`, `<`, `+`, `sum()`, `len()`,
//! `min()`/`max()`, `float()`, `int()`, `x[key]`, `x.get(key)`, `f"{x:.0%}"`. Used by the `data` and `log` gate
//! plug-ins, whose findings (and crashes) must read exactly like the Python's.
//!
//! Errors are [`PyErr`]: `Value(msg)` is a `ValueError`, `Other("Type: msg")` any other exception.

use crate::pyfmt::{Num, fixed};
use crate::pyv::{PyErr, PyResult, float_repr, int_of_str, repr, to_str, type_name};
use serde_json::Value;
use std::cmp::Ordering;

/// The `type: msg` line Python prints for an exception.
pub fn exc_line(e: &PyErr) -> String {
    match e {
        PyErr::Value(m) => format!("ValueError: {m}"),
        PyErr::Other(m) => m.clone(),
    }
}

/// check.py's PLUGIN-CRASH text after "<name> raised ": `f"{type}: {exc} ({last traceback line})"`.
pub fn crash(e: &PyErr) -> String {
    let l = exc_line(e);
    format!("{l} ({l})")
}

fn type_err(m: impl Into<String>) -> PyErr {
    PyErr::other(format!("TypeError: {}", m.into()))
}

/// A JSON number or bool as a Python `int | float` (bool is an int).
pub fn num(v: &Value) -> Option<Num> {
    match v {
        Value::Bool(b) => Some(Num::I(*b as i64)),
        Value::Number(n) => Some(match n.as_i64() {
            Some(i) => Num::I(i),
            None => Num::F(n.as_f64().unwrap_or(f64::NAN)),
        }),
        _ => None,
    }
}

/// A Python number back as a JSON value (`str()` of it is `to_str`).
pub fn val(n: Num) -> Value {
    match n {
        Num::I(i) => Value::from(i),
        Num::F(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
    }
}

/// `str(n)`.
pub fn num_str(n: Num) -> String {
    match n {
        Num::I(i) => i.to_string(),
        Num::F(f) => float_repr(f),
    }
}

fn num_cmp(a: Num, b: Num) -> Option<Ordering> {
    match (a, b) {
        (Num::I(x), Num::I(y)) => Some(x.cmp(&y)),
        _ => a.f().partial_cmp(&b.f()),
    }
}

/// `a == b`.
pub fn eq(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return num_cmp(x, y) == Some(Ordering::Equal);
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| eq(v, w)))
        }
        _ => false,
    }
}

/// `v in seq` for a list of values.
pub fn contains(seq: &[Value], v: &Value) -> bool {
    seq.iter().any(|x| eq(x, v))
}

fn order(op: &str, a: &Value, b: &Value) -> PyResult<Option<Ordering>> {
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return Ok(num_cmp(x, y));
    }
    match (a, b) {
        (Value::String(x), Value::String(y)) => Ok(Some(x.cmp(y))),
        (Value::Array(x), Value::Array(y)) => {
            for (p, q) in x.iter().zip(y) {
                if !eq(p, q) {
                    return order(op, p, q);
                }
            }
            Ok(Some(x.len().cmp(&y.len())))
        }
        _ => Err(type_err(format!(
            "'{op}' not supported between instances of '{}' and '{}'",
            type_name(a),
            type_name(b)
        ))),
    }
}

/// `a < b`.
pub fn lt(a: &Value, b: &Value) -> PyResult<bool> {
    Ok(order("<", a, b)? == Some(Ordering::Less))
}

/// `a > b`.
pub fn gt(a: &Value, b: &Value) -> PyResult<bool> {
    Ok(order(">", a, b)? == Some(Ordering::Greater))
}

/// `a >= b`.
pub fn ge(a: &Value, b: &Value) -> PyResult<bool> {
    Ok(matches!(
        order(">=", a, b)?,
        Some(Ordering::Greater | Ordering::Equal)
    ))
}

/// `a + b` for numbers (and the str/list concatenations Python allows).
pub fn add(a: &Value, b: &Value) -> PyResult<Value> {
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return Ok(val(x.add(y)));
    }
    match (a, b) {
        (Value::String(x), Value::String(y)) => Ok(Value::String(format!("{x}{y}"))),
        (Value::Array(x), Value::Array(y)) => {
            Ok(Value::Array(x.iter().chain(y).cloned().collect()))
        }
        (Value::String(_), _) => Err(type_err(format!(
            "can only concatenate str (not \"{}\") to str",
            type_name(b)
        ))),
        (Value::Array(_), _) => Err(type_err(format!(
            "can only concatenate list (not \"{}\") to list",
            type_name(b)
        ))),
        _ => Err(type_err(format!(
            "unsupported operand type(s) for +: '{}' and '{}'",
            type_name(a),
            type_name(b)
        ))),
    }
}

/// `a - b` for numbers.
pub fn sub(a: &Value, b: &Value) -> PyResult<Value> {
    match (num(a), num(b)) {
        (Some(x), Some(y)) => Ok(val(x.sub(y))),
        _ => Err(type_err(format!(
            "unsupported operand type(s) for -: '{}' and '{}'",
            type_name(a),
            type_name(b)
        ))),
    }
}

/// `sum(items)` (start 0), CPython 3.12: exact ints until the first float, then Neumaier-compensated floats.
pub fn sum<'a, I: IntoIterator<Item = &'a Value>>(items: I) -> PyResult<Value> {
    let mut it = items.into_iter();
    let mut acc: i64 = 0;
    let mut f: f64;
    loop {
        match it.next() {
            None => return Ok(Value::from(acc)),
            Some(v) => match num(v) {
                Some(Num::I(i)) => acc += i,
                Some(Num::F(x)) => {
                    f = acc as f64 + x;
                    break;
                }
                None => return add(&Value::from(acc), v),
            },
        }
    }
    let mut c = 0.0f64;
    for v in it {
        match num(v) {
            Some(Num::F(x)) => {
                let t = f + x;
                if f.abs() >= x.abs() {
                    c += (f - t) + x;
                } else {
                    c += (x - t) + f;
                }
                f = t;
            }
            Some(Num::I(i)) => f += i as f64,
            None => {
                if c != 0.0 && c.is_finite() {
                    f += c;
                }
                return add(&val(Num::F(f)), v);
            }
        }
    }
    if c != 0.0 && c.is_finite() {
        f += c;
    }
    Ok(val(Num::F(f)))
}

/// `len(v)`.
pub fn len(v: &Value) -> PyResult<usize> {
    match v {
        Value::Array(a) => Ok(a.len()),
        Value::Object(o) => Ok(o.len()),
        Value::String(s) => Ok(s.chars().count()),
        _ => Err(type_err(format!(
            "object of type '{}' has no len()",
            type_name(v)
        ))),
    }
}

/// `iter(v)`: list items, string characters or dict keys.
pub fn iter(v: &Value) -> PyResult<Vec<Value>> {
    crate::pyv::as_seq(v)
}

/// `min(seq)` / `max(seq)`: the first extreme item; ValueError when empty.
pub fn extreme(items: &[Value], want_max: bool) -> PyResult<Value> {
    let name = if want_max { "max" } else { "min" };
    let mut it = items.iter();
    let mut best = it
        .next()
        .ok_or_else(|| PyErr::value(format!("{name}() arg is an empty sequence")))?;
    for x in it {
        let better = if want_max { gt(x, best)? } else { lt(x, best)? };
        if better {
            best = x;
        }
    }
    Ok(best.clone())
}

static NULL: Value = Value::Null;

/// `d.get(key)` where `d` must be a dict (AttributeError otherwise).
pub fn get<'a>(d: &'a Value, key: &str) -> PyResult<&'a Value> {
    crate::pyv::sget(d, key)
}

/// `d.get(key, default)`.
pub fn get_or<'a>(d: &'a Value, key: &str, default: &'a Value) -> PyResult<&'a Value> {
    match d {
        Value::Object(o) => Ok(o.get(key).unwrap_or(default)),
        _ => get(d, key),
    }
}

/// `key in d` for a dict (or substring / item membership for str / list).
pub fn has_key(d: &Value, key: &str) -> PyResult<bool> {
    match d {
        Value::Object(o) => Ok(o.contains_key(key)),
        Value::String(s) => Ok(s.contains(key)),
        Value::Array(a) => Ok(contains(a, &Value::from(key))),
        _ => Err(type_err(format!(
            "argument of type '{}' is not iterable",
            type_name(d)
        ))),
    }
}

/// `d[key]` with a string key.
pub fn index<'a>(d: &'a Value, key: &str) -> PyResult<&'a Value> {
    match d {
        Value::Object(o) => o
            .get(key)
            .ok_or_else(|| PyErr::other(format!("KeyError: {}", repr(&Value::from(key))))),
        Value::Array(_) => Err(type_err("list indices must be integers or slices, not str")),
        Value::String(_) => Err(type_err("string indices must be integers, not 'str'")),
        _ => Err(type_err(format!(
            "'{}' object is not subscriptable",
            type_name(d)
        ))),
    }
}

/// `seq[i]` for a list.
pub fn at(seq: &Value, i: usize) -> PyResult<Value> {
    match seq {
        Value::Array(a) => a
            .get(i)
            .cloned()
            .ok_or_else(|| PyErr::other("IndexError: list index out of range")),
        Value::String(s) => s
            .chars()
            .nth(i)
            .map(|c| Value::String(c.to_string()))
            .ok_or_else(|| PyErr::other("IndexError: string index out of range")),
        Value::Object(_) => Err(PyErr::other(format!("KeyError: {i}"))),
        _ => Err(type_err(format!(
            "'{}' object is not subscriptable",
            type_name(seq)
        ))),
    }
}

/// `x or y`.
pub fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    crate::pyv::or(a, b)
}

/// `float(v)` with Python 3.12's messages.
pub fn float(v: &Value) -> PyResult<f64> {
    match v {
        Value::String(_) | Value::Number(_) | Value::Bool(_) => crate::pyv::float_of(v),
        _ => Err(type_err(format!(
            "float() argument must be a string or a real number, not '{}'",
            type_name(v)
        ))),
    }
}

/// `int(v)` with Python 3.12's messages.
pub fn int(v: &Value) -> PyResult<i128> {
    match v {
        Value::String(s) => int_of_str(s),
        Value::Number(_) | Value::Bool(_) => crate::pyv::int_of(v),
        _ => Err(type_err(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            type_name(v)
        ))),
    }
}

/// `f"{v:.0%}"` (and `.1%`): multiply by 100 as a double, format fixed, add `%`.
pub fn pct(v: &Value, nd: usize) -> PyResult<String> {
    match num(v) {
        Some(n) => Ok(format!("{}%", fixed(n.f() * 100.0, nd))),
        None => match v {
            Value::String(_) => Err(PyErr::value(
                "Unknown format code '%' for object of type 'str'",
            )),
            _ => Err(type_err(format!(
                "unsupported format string passed to {}.__format__",
                type_name(v)
            ))),
        },
    }
}

/// `str(v)`.
pub fn s(v: &Value) -> String {
    to_str(v)
}

/// `None`, for `.get` defaults.
pub fn none() -> &'static Value {
    &NULL
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sums_like_python() {
        assert_eq!(sum(&[json!(1), json!(2)]).unwrap(), json!(3));
        assert_eq!(to_str(&sum(&[json!(1), json!(0.5)]).unwrap()), "1.5");
        assert_eq!(
            to_str(&sum(&[json!(0.1), json!(0.2), json!(0.3)]).unwrap()),
            "0.6"
        );
        assert_eq!(sum(&[json!(true), json!(2)]).unwrap(), json!(3));
        assert_eq!(
            exc_line(&sum(&[json!(1), json!("a")]).unwrap_err()),
            "TypeError: unsupported operand type(s) for +: 'int' and 'str'"
        );
    }

    #[test]
    fn equality_and_order() {
        assert!(eq(&json!(2), &json!(2.0)));
        assert!(eq(&json!(true), &json!(1)));
        assert!(!eq(&json!("2"), &json!(2)));
        assert!(lt(&json!(1), &json!(1.5)).unwrap());
        assert_eq!(
            exc_line(&gt(&json!("a"), &json!(1)).unwrap_err()),
            "TypeError: '>' not supported between instances of 'str' and 'int'"
        );
        assert_eq!(
            extreme(&[json!(3), json!(5), json!(5.0)], true).unwrap(),
            json!(5)
        );
    }

    #[test]
    fn percent() {
        assert_eq!(pct(&json!(0.2), 0).unwrap(), "20%");
        assert_eq!(pct(&json!(0.125), 0).unwrap(), "12%");
        assert_eq!(pct(&json!(1), 0).unwrap(), "100%");
    }
}
