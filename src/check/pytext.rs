//! Small Python-text helpers shared by the text plug-ins (alt, position, readme, strings, expiry...).

use regex::Regex;
use serde_json::Value;

/// `str.isspace()` for one character (what Python's `\s` and `str.split()` treat as whitespace).
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// A regex with Python's `\s` (Rust's `\s` misses U+001C..U+001F): write `\s` in `p`, get `[\s\x1c-\x1f]`.
pub fn re(p: &str) -> Regex {
    Regex::new(&p.replace(r"\s", r"[\s\x1c-\x1f]")).expect("regex")
}

/// `re.sub(r"\s+", " ", s)`
pub fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if is_space(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `str.splitlines()`
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let brk = matches!(
            c,
            '\n' | '\r'
                | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if brk {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().map(|p| p.1) == Some('\n') {
                it.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `text.count("\n", 0, i) + 1` for a byte offset.
pub fn line_at(text: &str, byte: usize) -> usize {
    text[..byte].matches('\n').count() + 1
}

/// The ISO string inside a TOML date/time once `toml::Value` went through serde_json.
pub fn toml_datetime(v: &Value) -> Option<&str> {
    let o = v.as_object()?;
    if o.len() != 1 {
        return None;
    }
    o.get("$__toml_private_datetime")?.as_str()
}

struct Dt {
    date: Option<(i64, i64, i64)>,
    time: Option<(i64, i64, i64, i64)>,
    offset: Option<String>,
}

fn parse_dt(s: &str) -> Option<Dt> {
    let num = |t: &str| t.parse::<i64>().ok();
    let (date_part, rest) = if s.len() >= 10 && s.as_bytes().get(4) == Some(&b'-') {
        (Some(&s[..10]), &s[10..])
    } else {
        (None, s)
    };
    let date = match date_part {
        Some(d) => Some((num(&d[0..4])?, num(&d[5..7])?, num(&d[8..10])?)),
        None => None,
    };
    let rest = rest.trim_start_matches(['T', 't', ' ']);
    if rest.is_empty() {
        return Some(Dt {
            date,
            time: None,
            offset: None,
        });
    }
    let (tpart, off) = match rest.find(['Z', 'z', '+', '-']) {
        Some(i) => (&rest[..i], Some(&rest[i..])),
        None => (rest, None),
    };
    let (hms, frac) = match tpart.split_once('.') {
        Some((a, b)) => (a, b),
        None => (tpart, ""),
    };
    let mut p = hms.split(':');
    let h = num(p.next()?)?;
    let mi = num(p.next()?)?;
    let sec = p.next().map(num).unwrap_or(Some(0))?;
    let us = if frac.is_empty() {
        0
    } else {
        let mut f: String = frac.chars().take(6).collect();
        while f.len() < 6 {
            f.push('0');
        }
        num(&f)?
    };
    let offset = off.map(|o| {
        if o == "Z" || o == "z" {
            "+00:00".to_string()
        } else {
            o.to_string()
        }
    });
    Some(Dt {
        date,
        time: Some((h, mi, sec, us)),
        offset,
    })
}

fn time_str(h: i64, mi: i64, s: i64, us: i64) -> String {
    if us != 0 {
        format!("{h:02}:{mi:02}:{s:02}.{us:06}")
    } else {
        format!("{h:02}:{mi:02}:{s:02}")
    }
}

/// `str(x)` for a chart.toml value (dates as Python's `datetime`).
pub fn toml_str(v: &Value) -> String {
    if let Some(s) = toml_datetime(v)
        && let Some(d) = parse_dt(s)
    {
        let mut out = String::new();
        if let Some((y, m, dd)) = d.date {
            out.push_str(&format!("{y:04}-{m:02}-{dd:02}"));
        }
        if let Some((h, mi, sec, us)) = d.time {
            if d.date.is_some() {
                out.push(' ');
            }
            out.push_str(&time_str(h, mi, sec, us));
            if let Some(o) = &d.offset {
                out.push_str(o);
            }
        }
        return out;
    }
    match v {
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(toml_repr).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(_) => toml_repr(v),
        _ => crate::pyv::to_str(v),
    }
}

/// `repr(x)` for a chart.toml value (dates as Python's `datetime`).
pub fn toml_repr(v: &Value) -> String {
    if let Some(s) = toml_datetime(v)
        && let Some(d) = parse_dt(s)
    {
        let tz = match d.offset.as_deref() {
            None => String::new(),
            Some("+00:00") => ", tzinfo=datetime.timezone.utc".to_string(),
            Some(o) => {
                let sign = if o.starts_with('-') { "-" } else { "" };
                let hm: Vec<i64> = o[1..].split(':').map(|x| x.parse().unwrap_or(0)).collect();
                let secs =
                    hm.first().copied().unwrap_or(0) * 3600 + hm.get(1).copied().unwrap_or(0) * 60;
                if sign == "-" {
                    format!(
                        ", tzinfo=datetime.timezone(datetime.timedelta(days=-1, seconds={}))",
                        86400 - secs
                    )
                } else {
                    format!(", tzinfo=datetime.timezone(datetime.timedelta(seconds={secs}))")
                }
            }
        };
        let tparts = |h: i64, mi: i64, s: i64, us: i64| {
            let mut p = vec![h.to_string(), mi.to_string()];
            if s != 0 || us != 0 {
                p.push(s.to_string());
            }
            if us != 0 {
                p.push(us.to_string());
            }
            p.join(", ")
        };
        return match (d.date, d.time) {
            (Some((y, m, dd)), None) => format!("datetime.date({y}, {m}, {dd})"),
            (Some((y, m, dd)), Some((h, mi, s, us))) => format!(
                "datetime.datetime({y}, {m}, {dd}, {}{tz})",
                tparts(h, mi, s, us)
            ),
            (None, Some((h, mi, s, us))) => format!("datetime.time({})", tparts(h, mi, s, us)),
            (None, None) => String::new(),
        };
    }
    match v {
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(toml_repr).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!(
                    "{}: {}",
                    crate::pyv::repr(&Value::from(k.as_str())),
                    toml_repr(v)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => crate::pyv::repr(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_dates_read_as_python_datetime() {
        let t: toml::Value = toml::from_str(
            "a = 2026-01-15\nb = 2026-01-15T10:30:00\nc = 07:05:00\nd = 1979-05-27T07:32:00Z",
        )
        .unwrap();
        let j = serde_json::to_value(t).unwrap();
        assert_eq!(toml_str(&j["a"]), "2026-01-15");
        assert_eq!(toml_repr(&j["a"]), "datetime.date(2026, 1, 15)");
        assert_eq!(toml_str(&j["b"]), "2026-01-15 10:30:00");
        assert_eq!(toml_repr(&j["b"]), "datetime.datetime(2026, 1, 15, 10, 30)");
        assert_eq!(toml_repr(&j["c"]), "datetime.time(7, 5)");
        assert_eq!(toml_str(&j["d"]), "1979-05-27 07:32:00+00:00");
        assert_eq!(
            toml_repr(&j["d"]),
            "datetime.datetime(1979, 5, 27, 7, 32, tzinfo=datetime.timezone.utc)"
        );
    }

    #[test]
    fn lines() {
        assert_eq!(splitlines("a\r\nb\n\nc"), vec!["a", "b", "", "c"]);
        assert_eq!(splitlines("a\n"), vec!["a"]);
        assert_eq!(collapse_ws(" a \n\t b "), " a b ");
    }
}
