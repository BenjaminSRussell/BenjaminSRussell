//! Python-semantics helpers over `serde_json::Value`: truthiness, `str()`, `int()`, `float()`, `repr()`.
//!
//! The Python generators are dynamically typed and the golden fixtures were made from real Python runs, so the
//! Rust port reproduces the behaviours the scripts rely on (falsy values, `f"{n:,}"`, `str(float)`, ...).

use serde_json::{Map, Value};

/// The two Python exception families the scripts distinguish: `except ValueError` catches `Value`, while
/// everything else (KeyError, TypeError, ...) is `Other`.
#[derive(Debug, Clone, PartialEq)]
pub enum PyErr {
    Value(String),
    Other(String),
}

impl PyErr {
    pub fn other(m: impl Into<String>) -> Self {
        PyErr::Other(m.into())
    }
    pub fn value(m: impl Into<String>) -> Self {
        PyErr::Value(m.into())
    }
    pub fn msg(&self) -> &str {
        match self {
            PyErr::Value(m) | PyErr::Other(m) => m,
        }
    }
}

impl std::fmt::Display for PyErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg())
    }
}

impl std::error::Error for PyErr {}

pub type PyResult<T> = Result<T, PyErr>;

static NULL: Value = Value::Null;

/// `x.get(key)`: missing key or a non-object is `None`.
pub fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.as_object().and_then(|o| o.get(key)).unwrap_or(&NULL)
}

pub fn has(v: &Value, key: &str) -> bool {
    v.as_object().is_some_and(|o| o.contains_key(key))
}

/// `x[key]` (KeyError when missing).
pub fn idx<'a>(v: &'a Value, key: &str) -> PyResult<&'a Value> {
    v.as_object()
        .and_then(|o| o.get(key))
        .ok_or_else(|| PyErr::other(format!("KeyError: {key:?}")))
}

/// Python truthiness.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            n.as_f64().is_some_and(|f| f != 0.0) || n.as_i64().is_some_and(|i| i != 0)
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `a or b` for values.
pub fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    if truthy(a) { a } else { b }
}

pub fn is_int(v: &Value) -> bool {
    matches!(v, Value::Number(n) if n.is_i64() || n.is_u64())
}

pub fn is_num(v: &Value) -> bool {
    matches!(v, Value::Number(_))
}

pub fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// Python `repr(float)`.
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    // shortest round-trip digits via {:e}: d.ddde±x
    let e = format!("{f:e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if neg { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let n = digits.len() as i32;
        let s = if exp >= 0 {
            if n <= exp + 1 {
                format!("{}{}.0", digits, "0".repeat((exp + 1 - n) as usize))
            } else {
                format!(
                    "{}.{}",
                    &digits[..(exp + 1) as usize],
                    &digits[(exp + 1) as usize..]
                )
            }
        } else {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        };
        format!("{sign}{s}")
    } else {
        let mant = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits.clone()
        };
        let sign_e = if exp < 0 { '-' } else { '+' };
        format!("{sign}{mant}e{sign_e}{:02}", exp.abs())
    }
}

fn repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

pub fn repr(v: &Value) -> String {
    match v {
        Value::String(s) => repr_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", repr_str(k), repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => to_str(v),
    }
}

/// Python `str(x)`.
pub fn to_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                float_repr(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        Value::String(s) => s.clone(),
        _ => repr(v),
    }
}

/// `s.strip()` for Python (Unicode whitespace plus the ASCII separators 0x1c-0x1f).
pub fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// `str.split()` with no arguments.
pub fn split_ws(s: &str) -> Vec<&str> {
    s.split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|p| !p.is_empty())
        .collect()
}

/// `int(str)`: optional sign, digits with single underscores between digits, surrounding whitespace.
pub fn int_of_str(s: &str) -> PyResult<i128> {
    let t = strip(s);
    let bad = || {
        PyErr::value(format!(
            "invalid literal for int() with base 10: {}",
            repr_str(s)
        ))
    };
    let (neg, body) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') || body.contains("__") {
        return Err(bad());
    }
    let digits: String = body.chars().filter(|c| *c != '_').collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let n: i128 = digits.parse().map_err(|_| bad())?;
    Ok(if neg { -n } else { n })
}

/// Python `int(x)` on a JSON value (TypeError for None/containers, ValueError for bad strings).
pub fn int_of(v: &Value) -> PyResult<i128> {
    match v {
        Value::Bool(b) => Ok(*b as i128),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.is_nan() {
                    Err(PyErr::value("cannot convert float NaN to integer"))
                } else if f.is_infinite() {
                    Err(PyErr::other(
                        "OverflowError: cannot convert float infinity to integer",
                    ))
                } else {
                    Ok(f.trunc() as i128)
                }
            }
        }
        Value::String(s) => int_of_str(s),
        _ => Err(PyErr::other(format!(
            "TypeError: int() argument must be a string or a number, not {}",
            type_name(v)
        ))),
    }
}

pub fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python `float(x)`.
pub fn float_of(v: &Value) -> PyResult<f64> {
    match v {
        Value::Bool(b) => Ok(*b as i32 as f64),
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => {
            let t = strip(s);
            let lower = t.to_ascii_lowercase();
            let body = lower.trim_start_matches(['+', '-']);
            let ok_special = matches!(body, "inf" | "infinity" | "nan");
            let valid_chars = !t.is_empty()
                && !t.contains(|c: char| c.is_whitespace())
                && (ok_special
                    || t.chars().all(|c| {
                        c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E' | '_')
                    }));
            if !valid_chars || t.contains("__") || t.starts_with('_') || t.ends_with('_') {
                return Err(PyErr::value(format!(
                    "could not convert string to float: {}",
                    repr_str(s)
                )));
            }
            let cleaned: String = t.chars().filter(|c| *c != '_').collect();
            cleaned.parse::<f64>().map_err(|_| {
                PyErr::value(format!(
                    "could not convert string to float: {}",
                    repr_str(s)
                ))
            })
        }
        _ => Err(PyErr::other(format!(
            "TypeError: float() argument must be a string or a number, not {}",
            type_name(v)
        ))),
    }
}

/// `f"{n:,}"` for an integer.
pub fn group_thousands(n: i128) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if neg { format!("-{out}") } else { out }
}

/// Python `round(x)` (half to even) as an integer.
pub fn round_half_even(f: f64) -> i128 {
    f.round_ties_even() as i128
}

/// Python `math.ceil`.
pub fn ceil(f: f64) -> i128 {
    f.ceil() as i128
}

pub fn obj() -> Map<String, Value> {
    Map::new()
}

/// Iterate `dict.items()` order-preserving, or nothing when `v` is not an object.
pub fn items(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flat_map(|o| o.iter())
}

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

/// `str[a:b]` by characters.
pub fn char_slice(s: &str, a: usize, b: usize) -> String {
    s.chars().skip(a).take(b.saturating_sub(a)).collect()
}

/// `x.get(key)` where `x` must be a dict: anything else is Python's AttributeError.
pub fn sget<'a>(v: &'a Value, key: &str) -> PyResult<&'a Value> {
    match v {
        Value::Object(o) => Ok(o.get(key).unwrap_or(&NULL)),
        _ => Err(PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            type_name(v)
        ))),
    }
}

/// `tuple(x)` / iteration over a JSON value: list items, string characters or dict keys.
pub fn as_seq(v: &Value) -> PyResult<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(PyErr::other(format!(
            "TypeError: '{}' object is not iterable",
            type_name(v)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_reprs_match_python() {
        for (f, want) in [
            (1.0, "1.0"),
            (0.5, "0.5"),
            (100.0, "100.0"),
            (1e16, "1e+16"),
            (1.5e-5, "1.5e-05"),
            (0.0001, "0.0001"),
            (123456789.125, "123456789.125"),
            (1e15, "1000000000000000.0"),
            (-2.5, "-2.5"),
        ] {
            assert_eq!(float_repr(f), want, "{f}");
        }
    }

    #[test]
    fn grouping() {
        assert_eq!(group_thousands(1234567), "1,234,567");
        assert_eq!(group_thousands(-1234), "-1,234");
        assert_eq!(group_thousands(12), "12");
    }

    #[test]
    fn ints() {
        assert_eq!(int_of_str(" 1_000 ").unwrap(), 1000);
        assert!(int_of_str("1__0").is_err());
        assert!(int_of_str("").is_err());
        assert_eq!(int_of(&Value::from(3.9)).unwrap(), 3);
    }
}
