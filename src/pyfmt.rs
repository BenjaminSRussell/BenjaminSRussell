//! Python number formatting and rounding, bit for bit: `f"{v:.nf}"`, `round(v, n)`, `round(v)`, `f"{v:g}"`,
//! and the `int | float` distinction Python keeps through arithmetic (the build report prints `400` for an int
//! coordinate and `400.0` for a float one).

use crate::pyv::float_repr;
use serde_json::Value;

/// Python's `sum()` over floats (CPython 3.12+): Neumaier compensated summation, the compensation added once at
/// the end. Python 3.11 and older summed naively, so results can differ from them in the last bits.
pub fn pysum<I: IntoIterator<Item = f64>>(xs: I) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for x in xs {
        let t = s + x;
        if s.abs() >= x.abs() {
            c += (s - t) + x;
        } else {
            c += (x - t) + s;
        }
        s = t;
    }
    if c != 0.0 && c.is_finite() {
        s += c;
    }
    s
}

/// `f"{v:.{nd}f}"`: correctly rounded, ties to even on the exact binary value (Rust's exact formatting does the
/// same), `-0.0` keeps its sign.
pub fn fixed(v: f64, nd: usize) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    format!("{v:.nd$}")
}

/// Python `round(v, nd)` on a float: the correctly rounded decimal, read back.
pub fn round_n(v: f64, nd: usize) -> f64 {
    if !v.is_finite() {
        return v;
    }
    fixed(v, nd).parse().unwrap()
}

/// Python `round(v)` on a float (ties to even), as an integer.
pub fn round_i(v: f64) -> i64 {
    v.round_ties_even() as i64
}

/// `f"{v:g}"` (precision 6).
pub fn g(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    if !v.is_finite() {
        return fixed(v, 0);
    }
    let e = format!("{v:.5e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if !(-4..6).contains(&exp) {
        let m = strip_zeros(mant);
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{m}e{sign}{:02}", exp.abs());
    }
    strip_zeros(&fixed(v, (5 - exp) as usize))
}

/// `.rstrip("0").rstrip(".")` when there is a decimal point.
fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

/// `f"{v:.{nd}f}".rstrip("0").rstrip(".")` (no special case for `-0`).
pub fn fixed_stripped(v: f64, nd: usize) -> String {
    fixed(v, nd)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

/// `str(int(r))` for an integral float.
pub fn int_str(v: f64) -> String {
    format!("{}", v.trunc() as i64)
}

/// A Python number: `int` or `float`. Arithmetic keeps Python's promotion rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    I(i64),
    F(f64),
}

// add/sub/mul are by-value helpers with Python int|float promotion, called as methods throughout the port.
#[allow(clippy::should_implement_trait)]
impl Num {
    pub fn f(self) -> f64 {
        match self {
            Num::I(i) => i as f64,
            Num::F(f) => f,
        }
    }
    pub fn add(self, o: Num) -> Num {
        match (self, o) {
            (Num::I(a), Num::I(b)) => Num::I(a + b),
            _ => Num::F(self.f() + o.f()),
        }
    }
    pub fn sub(self, o: Num) -> Num {
        match (self, o) {
            (Num::I(a), Num::I(b)) => Num::I(a - b),
            _ => Num::F(self.f() - o.f()),
        }
    }
    pub fn mul(self, o: Num) -> Num {
        match (self, o) {
            (Num::I(a), Num::I(b)) => Num::I(a * b),
            _ => Num::F(self.f() * o.f()),
        }
    }
    /// `round(x, nd)`: an int stays the same int.
    pub fn round(self, nd: usize) -> Num {
        match self {
            Num::I(_) => self,
            Num::F(f) => Num::F(round_n(f, nd)),
        }
    }
    pub fn json(self) -> Value {
        match self {
            Num::I(i) => Value::from(i),
            Num::F(f) => float_value(f),
        }
    }
    /// `str(x)`.
    pub fn py_str(self) -> String {
        match self {
            Num::I(i) => i.to_string(),
            Num::F(f) => float_repr(f),
        }
    }
    pub fn is_zero(self) -> bool {
        self.f() == 0.0
    }
}

impl From<i64> for Num {
    fn from(i: i64) -> Num {
        Num::I(i)
    }
}

impl From<f64> for Num {
    fn from(f: f64) -> Num {
        Num::F(f)
    }
}

/// A float JSON value (kept a float even when integral, so it prints `30.0`).
pub fn float_value(f: f64) -> Value {
    serde_json::Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_fixed_and_round() {
        assert_eq!(fixed(0.25, 1), "0.2");
        assert_eq!(fixed(0.35, 1), "0.3");
        assert_eq!(fixed(2.675, 2), "2.67");
        assert_eq!(fixed(0.5, 0), "0");
        assert_eq!(fixed(2.5, 0), "2");
        assert_eq!(fixed(1.125, 2), "1.12");
        assert_eq!(fixed(-0.04, 1), "-0.0");
        assert_eq!(round_n(0.15, 1), 0.1);
        assert_eq!(g(0.96), "0.96");
        assert_eq!(g(2.52), "2.52");
        assert_eq!(g(30.0), "30");
        assert_eq!(g(1e-5), "1e-05");
        assert_eq!(g(1234567.0), "1.23457e+06");
    }
}
