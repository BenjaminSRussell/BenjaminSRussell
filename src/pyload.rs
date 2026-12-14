//! `json.load(open(path, encoding="utf-8"))` with Python's exception text, for the gate's "unreadable" findings:
//! the OSError (`[Errno 2] No such file or directory: '<path>'`), the UnicodeDecodeError, and CPython 3.12's
//! JSONDecodeError (`Expecting value: line 1 column 1 (char 0)`), positions counted in characters after
//! universal-newline translation, as Python's text-mode read sees them.

use crate::pyv::repr;
use serde_json::Value;
use std::path::Path;

/// The text of the exception Python raises opening, decoding or parsing `path`; `Ok` with the value otherwise.
pub fn load(path: &Path) -> Result<Value, String> {
    let shown = repr(&Value::from(path.to_string_lossy().into_owned()));
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            return Err(match e.kind() {
                std::io::ErrorKind::NotFound => {
                    format!("[Errno 2] No such file or directory: {shown}")
                }
                // Windows Python opens a directory as EACCES; POSIX says EISDIR.
                std::io::ErrorKind::IsADirectory if !cfg!(windows) => {
                    format!("[Errno 21] Is a directory: {shown}")
                }
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::IsADirectory => {
                    format!("[Errno 13] Permission denied: {shown}")
                }
                _ => format!("{e}: {shown}"),
            });
        }
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(e) => return Err(utf8_error(&bytes, &e)),
    };
    let text = crate::check::universal_newlines(text);
    if let Some(m) = decode_error(&text) {
        return Err(m);
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn utf8_error(bytes: &[u8], e: &std::str::Utf8Error) -> String {
    let pos = e.valid_up_to();
    match e.error_len() {
        None => {
            let end = bytes.len() - 1;
            if end == pos {
                format!(
                    "'utf-8' codec can't decode byte 0x{:02x} in position {pos}: unexpected end of data",
                    bytes[pos]
                )
            } else {
                format!(
                    "'utf-8' codec can't decode bytes in position {pos}-{end}: unexpected end of data"
                )
            }
        }
        Some(_) => {
            let b = bytes[pos];
            let start_ok = matches!(b, 0xc2..=0xf4);
            let why = if start_ok {
                "invalid continuation byte"
            } else {
                "invalid start byte"
            };
            format!("'utf-8' codec can't decode byte 0x{b:02x} in position {pos}: {why}")
        }
    }
}

struct Err0(&'static str, usize);

/// What `json.loads(s)` raises (`None` when it parses).
pub fn decode_error(s: &str) -> Option<String> {
    let c: Vec<char> = s.chars().collect();
    let fmt = |msg: &str, pos: usize| {
        let before = &c[..pos.min(c.len())];
        let line = before.iter().filter(|&&x| x == '\n').count() + 1;
        let col = match before.iter().rposition(|&x| x == '\n') {
            Some(nl) => pos - nl,
            None => pos + 1,
        };
        format!("{msg}: line {line} column {col} (char {pos})")
    };
    if c.first() == Some(&'\u{feff}') {
        return Some(fmt("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let p = Parser { c: &c };
    let start = p.ws(0);
    match p.value(start) {
        Err(Err0(m, pos)) => Some(fmt(m, pos)),
        Ok(end) => {
            let end = p.ws(end);
            if end != c.len() {
                Some(fmt("Extra data", end))
            } else {
                None
            }
        }
    }
}

struct Parser<'a> {
    c: &'a [char],
}

impl Parser<'_> {
    fn ws(&self, mut i: usize) -> usize {
        while i < self.c.len() && matches!(self.c[i], ' ' | '\t' | '\n' | '\r') {
            i += 1;
        }
        i
    }

    fn lit(&self, i: usize, w: &str) -> bool {
        let n = w.chars().count();
        i + n <= self.c.len() && self.c[i..i + n].iter().copied().eq(w.chars())
    }

    /// scan_once: the end index, or the error (StopIteration is "Expecting value").
    fn value(&self, i: usize) -> Result<usize, Err0> {
        let Some(&ch) = self.c.get(i) else {
            return Err(Err0("Expecting value", i));
        };
        match ch {
            '"' => return self.string(i + 1),
            '{' => return self.object(i + 1),
            '[' => return self.array(i + 1),
            'n' if self.lit(i, "null") => return Ok(i + 4),
            't' if self.lit(i, "true") => return Ok(i + 4),
            'f' if self.lit(i, "false") => return Ok(i + 5),
            'N' if self.lit(i, "NaN") => return Ok(i + 3),
            'I' if self.lit(i, "Infinity") => return Ok(i + 8),
            '-' if self.lit(i, "-Infinity") => return Ok(i + 9),
            _ => {}
        }
        self.number(i)
    }

    fn number(&self, start: usize) -> Result<usize, Err0> {
        let c = self.c;
        let n = c.len();
        let dig = |k: usize| k < n && c[k].is_ascii_digit();
        let mut i = start;
        if c[i] == '-' {
            i += 1;
            if i >= n {
                return Err(Err0("Expecting value", start));
            }
        }
        if ('1'..='9').contains(&c[i]) {
            i += 1;
            while dig(i) {
                i += 1;
            }
        } else if c[i] == '0' {
            i += 1;
        } else {
            return Err(Err0("Expecting value", start));
        }
        if i + 1 < n && c[i] == '.' && c[i + 1].is_ascii_digit() {
            i += 2;
            while dig(i) {
                i += 1;
            }
        }
        if i + 1 < n && (c[i] == 'e' || c[i] == 'E') {
            let e_start = i;
            i += 1;
            if i + 1 < n && (c[i] == '-' || c[i] == '+') {
                i += 1;
            }
            while dig(i) {
                i += 1;
            }
            if !c[i - 1].is_ascii_digit() {
                i = e_start;
            }
        }
        Ok(i)
    }

    fn string(&self, mut end: usize) -> Result<usize, Err0> {
        let c = self.c;
        let len = c.len();
        let begin = end - 1;
        loop {
            let mut next = end;
            let mut d = '\0';
            while next < len {
                d = c[next];
                if d == '"' || d == '\\' {
                    break;
                }
                if (d as u32) <= 0x1f {
                    return Err(Err0("Invalid control character at", next));
                }
                next += 1;
            }
            if next >= len || !(d == '"' || d == '\\') {
                return Err(Err0("Unterminated string starting at", begin));
            }
            next += 1;
            if d == '"' {
                return Ok(next);
            }
            if next == len {
                return Err(Err0("Unterminated string starting at", begin));
            }
            let e = c[next];
            if e != 'u' {
                end = next + 1;
                if !matches!(e, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') {
                    return Err(Err0("Invalid \\escape", end - 2));
                }
            } else {
                next += 1;
                end = next + 4;
                if end >= len {
                    return Err(Err0("Invalid \\uXXXX escape", next - 1));
                }
                let mut u: u32 = 0;
                while next < end {
                    match c[next].to_digit(16) {
                        Some(h) if c[next].is_ascii() => u = (u << 4) | h,
                        _ => return Err(Err0("Invalid \\uXXXX escape", end - 5)),
                    }
                    next += 1;
                }
                if (0xd800..0xdc00).contains(&u)
                    && end + 6 < len
                    && c[next] == '\\'
                    && c[next + 1] == 'u'
                {
                    next += 2;
                    let mut end2 = end + 6;
                    while next < end2 {
                        if !(c[next].is_ascii() && c[next].is_ascii_hexdigit()) {
                            return Err(Err0("Invalid \\uXXXX escape", end2 - 5));
                        }
                        next += 1;
                    }
                    let lo = c[end + 2..end2]
                        .iter()
                        .fold(0u32, |a, h| (a << 4) | h.to_digit(16).unwrap());
                    if !(0xdc00..0xe000).contains(&lo) {
                        end2 -= 6;
                    }
                    end = end2;
                }
            }
        }
    }

    fn object(&self, start: usize) -> Result<usize, Err0> {
        let c = self.c;
        let mut i = self.ws(start);
        if i >= c.len() || c[i] != '}' {
            loop {
                if i >= c.len() || c[i] != '"' {
                    return Err(Err0("Expecting property name enclosed in double quotes", i));
                }
                i = self.string(i + 1)?;
                i = self.ws(i);
                if i >= c.len() || c[i] != ':' {
                    return Err(Err0("Expecting ':' delimiter", i));
                }
                i = self.ws(i + 1);
                i = self.value(i)?;
                i = self.ws(i);
                if i < c.len() && c[i] == '}' {
                    break;
                }
                if i >= c.len() || c[i] != ',' {
                    return Err(Err0("Expecting ',' delimiter", i));
                }
                let comma = i;
                i = self.ws(i + 1);
                if i < c.len() && c[i] == '}' {
                    // CPython 3.13+ names the trailing comma (the version CI and the workflows run).
                    return Err(Err0("Illegal trailing comma before end of object", comma));
                }
            }
        }
        Ok(i + 1)
    }

    fn array(&self, start: usize) -> Result<usize, Err0> {
        let c = self.c;
        let mut i = self.ws(start);
        if i >= c.len() || c[i] != ']' {
            loop {
                i = self.value(i)?;
                i = self.ws(i);
                if i < c.len() && c[i] == ']' {
                    break;
                }
                if i >= c.len() || c[i] != ',' {
                    return Err(Err0("Expecting ',' delimiter", i));
                }
                let comma = i;
                i = self.ws(i + 1);
                if i < c.len() && c[i] == ']' {
                    return Err(Err0("Illegal trailing comma before end of array", comma));
                }
            }
        }
        Ok(i + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::decode_error;

    #[test]
    fn python_messages() {
        let cases = [
            ("", Some("Expecting value: line 1 column 1 (char 0)")),
            (
                "{",
                Some("Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"),
            ),
            (
                "{\"a\" 1}",
                Some("Expecting ':' delimiter: line 1 column 6 (char 5)"),
            ),
            (
                "{\"a\": 1 \"b\"}",
                Some("Expecting ',' delimiter: line 1 column 9 (char 8)"),
            ),
            (
                "[1,]",
                Some("Illegal trailing comma before end of array: line 1 column 3 (char 2)"),
            ),
            (
                "{\"a\": 1,}",
                Some("Illegal trailing comma before end of object: line 1 column 8 (char 7)"),
            ),
            ("{}\n{}", Some("Extra data: line 2 column 1 (char 3)")),
            (
                "\"abc",
                Some("Unterminated string starting at: line 1 column 1 (char 0)"),
            ),
            (
                "\"a\\q\"",
                Some("Invalid \\escape: line 1 column 3 (char 2)"),
            ),
            (
                "\"a\tb\"",
                Some("Invalid control character at: line 1 column 3 (char 2)"),
            ),
            ("[-]", Some("Expecting value: line 1 column 2 (char 1)")),
            (
                "[01]",
                Some("Expecting ',' delimiter: line 1 column 3 (char 2)"),
            ),
            ("{\"a\": [1, 2.5e3, -0.1, true, null, \"\\u00e9\"]}", None),
            (" [NaN, Infinity, -Infinity] ", None),
        ];
        for (s, want) in cases {
            assert_eq!(decode_error(s).as_deref(), want, "{s:?}");
        }
    }
}
