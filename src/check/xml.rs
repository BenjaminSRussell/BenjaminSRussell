//! Port of scripts/checks/xml.py: every sheet parses, carries no live text or script, and every reference
//! resolves. Also home of the ElementTree stand-in the SVG plug-ins share ([`et_parse`]): an expat-faithful
//! well-formedness pass (so `ParseError` messages and positions match Python's) over a roxmltree tree.

use super::{CheckResult, Ctx, Finding, fail, warn};
use crate::pyv::{self, PyErr};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const FORBIDDEN: [&str; 8] = [
    "text",
    "tspan",
    "textPath",
    "script",
    "style",
    "foreignObject",
    "image",
    "animateMotion",
];
const ANIM: [&str; 4] = ["animate", "animateTransform", "set", "animateColor"];
static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"url\(#([^)]+)\)").unwrap());
/// `([A-Za-z_][\w-]*)\.(?:begin|end|repeat\(\d+\))` anchored; the `(?<![\w.-])` lookbehind is done by hand.
static TIMING_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z_][\w-]*)\.(?:begin|end|repeat\(\d+\))").unwrap());

/// A Python exception as the runner reports it: `Type: msg (Type: msg)` (the traceback's last line).
pub(crate) fn crash(e: PyErr) -> String {
    let m = match e {
        PyErr::Value(m) => format!("ValueError: {m}"),
        PyErr::Other(m) => m,
    };
    format!("{m} ({m})")
}

// ------------------------------------------------------------------ ElementTree stand-in

/// One element: `tag` in ElementTree's `{uri}local` form, `attrib` in document order.
pub(crate) struct El {
    pub tag: String,
    pub attrib: Vec<(String, String)>,
    pub children: Vec<usize>,
    pub parent: Option<usize>,
}

/// Elements in document order (`root.iter()`); index 0 is the root.
pub(crate) struct Tree {
    pub els: Vec<El>,
}

impl Tree {
    pub fn get(&self, i: usize, key: &str) -> Option<&str> {
        self.els[i]
            .attrib
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) enum ParseFail {
    /// `str(ET.ParseError)`: `msg: line L, column C`.
    Expat(String),
    /// Something expat accepted but the tree builder did not (reported as a crash).
    Other(String),
}

fn et_name(ns: Option<&str>, local: &str) -> String {
    match ns {
        Some(u) if !u.is_empty() => format!("{{{u}}}{local}"),
        _ => local.to_string(),
    }
}

/// `ET.fromstring(text)`.
pub(crate) fn et_parse(text: &str) -> Result<Tree, ParseFail> {
    if let Some((msg, pos)) = expat::check(text) {
        // expat counts lines, and columns in characters
        let before = &text[..pos.min(text.len())];
        let line = 1 + before.matches('\n').count();
        let col = before[before.rfind('\n').map_or(0, |p| p + 1)..]
            .chars()
            .count();
        return Err(ParseFail::Expat(format!(
            "{msg}: line {line}, column {col}"
        )));
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, opts)
        .map_err(|e| ParseFail::Other(format!("ParseError: {e}")))?;
    let mut els: Vec<El> = Vec::new();
    fn walk(n: roxmltree::Node, parent: Option<usize>, els: &mut Vec<El>) {
        let i = els.len();
        els.push(El {
            tag: et_name(n.tag_name().namespace(), n.tag_name().name()),
            attrib: n
                .attributes()
                .map(|a| (et_name(a.namespace(), a.name()), a.value().to_string()))
                .collect(),
            children: Vec::new(),
            parent,
        });
        if let Some(p) = parent {
            els[p].children.push(i);
        }
        for c in n.children().filter(|c| c.is_element()) {
            walk(c, Some(i), els);
        }
    }
    walk(doc.root_element(), None, &mut els);
    Ok(Tree { els })
}

/// The parts of expat's tokenizer and `storeAtts` that decide whether, where and why a document is rejected.
mod expat {
    const INVALID: &str = "not well-formed (invalid token)";
    const UNCLOSED: &str = "unclosed token";
    const NO_ELEMENT: &str = "no element found";
    const MISMATCH: &str = "mismatched tag";
    const DUP: &str = "duplicate attribute";
    const JUNK: &str = "junk after document element";
    const UNDEF: &str = "undefined entity";
    const BAD_CHAR_REF: &str = "reference to invalid character number";
    const CDATA: &str = "unclosed CDATA section";
    const XML_DECL: &str = "XML or text declaration not at start of entity";
    const UNBOUND: &str = "unbound prefix";
    const SYNTAX: &str = "syntax error";

    type E = (&'static str, usize);

    enum Ref {
        Char(u32),
        Ent(String),
    }

    /// An attribute as tokenized: name, name position, references in the value (position, ref), value.
    type Att = (String, usize, Vec<(usize, Ref)>, String);

    struct P<'a> {
        s: &'a str,
        dtd: bool,
    }

    fn name_start(c: char) -> bool {
        c.is_ascii_alphabetic() || c == '_' || (!c.is_ascii() && c.is_alphabetic())
    }
    fn name_char(c: char) -> bool {
        name_start(c)
            || c.is_ascii_digit()
            || c == '.'
            || c == '-'
            || c == '\u{b7}'
            || (!c.is_ascii() && c.is_alphanumeric())
    }
    fn ws(c: char) -> bool {
        matches!(c, ' ' | '\t' | '\n' | '\r')
    }
    fn nonxml(c: char) -> bool {
        ((c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r'))
            || c == '\u{fffe}'
            || c == '\u{ffff}'
    }
    fn valid_char(n: u32) -> bool {
        matches!(n, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
    }

    /// `doParseXmlDecl` over the declaration's body `s[a..b]` (between `<?xml` and `?>`).
    fn xml_decl(s: &str, a: usize, b: usize) -> Result<(), E> {
        const BAD: &str = "XML declaration not well-formed";
        let c = |i: usize| -> Option<u8> {
            s.as_bytes()
                .get(i)
                .copied()
                .filter(|c| i < b && c.is_ascii())
        };
        let sp = |c: Option<u8>| matches!(c, Some(b' ' | b'\t' | b'\n' | b'\r'));
        // parsePseudoAttribute: Ok(None) at the end, Ok(Some((name, value, after))), Err(bad position)
        let pseudo = |mut p: usize| -> Result<Option<(usize, usize, usize, usize)>, usize> {
            if p == b {
                return Ok(None);
            }
            if !sp(c(p)) {
                return Err(p);
            }
            while sp(c(p)) {
                p += 1;
            }
            if p == b {
                return Ok(None);
            }
            let name = p;
            let name_end;
            loop {
                match c(p) {
                    None => return Err(p),
                    Some(b'=') => {
                        name_end = p;
                        break;
                    }
                    x if sp(x) => {
                        name_end = p;
                        while sp(c(p)) {
                            p += 1;
                        }
                        if c(p) != Some(b'=') {
                            return Err(p);
                        }
                        break;
                    }
                    _ => p += 1,
                }
            }
            if p == name {
                return Err(p);
            }
            p += 1;
            while sp(c(p)) {
                p += 1;
            }
            let open = match c(p) {
                Some(q @ (b'"' | b'\'')) => q,
                _ => return Err(p),
            };
            p += 1;
            let val = p;
            loop {
                match c(p) {
                    Some(x) if x == open => break,
                    Some(x) if x.is_ascii_alphanumeric() || matches!(x, b'.' | b'-' | b'_') => {
                        p += 1
                    }
                    _ => return Err(p),
                }
            }
            let _ = name_end;
            Ok(Some((name, name_end, val, p + 1)))
        };
        let is = |n: (usize, usize), kw: &str| &s[n.0..n.1] == kw;
        let Some((n, ne, _, mut p)) = pseudo(a).map_err(|p| (BAD, p))? else {
            return Err((BAD, a));
        };
        if !is((n, ne), "version") {
            return Err((BAD, n));
        }
        let Some((mut n, mut ne, mut v, q)) = pseudo(p).map_err(|p| (BAD, p))? else {
            return Ok(());
        };
        p = q;
        if is((n, ne), "encoding") {
            if !c(v).is_some_and(|x| x.is_ascii_alphabetic()) {
                return Err((BAD, v));
            }
            match pseudo(p).map_err(|p| (BAD, p))? {
                None => return Ok(()),
                Some((n2, ne2, v2, q2)) => (n, ne, v, p) = (n2, ne2, v2, q2),
            }
        }
        if !is((n, ne), "standalone") {
            return Err((BAD, n));
        }
        let qv = &s[v..p - 1];
        if qv != "yes" && qv != "no" {
            return Err((BAD, v));
        }
        while sp(c(p)) {
            p += 1;
        }
        if p != b {
            return Err((BAD, p));
        }
        Ok(())
    }

    impl P<'_> {
        fn at(&self, i: usize) -> Option<char> {
            self.s.get(i..).and_then(|r| r.chars().next())
        }
        fn next(&self, i: usize) -> usize {
            i + self.at(i).map_or(1, char::len_utf8)
        }
        fn skip_ws(&self, mut i: usize) -> usize {
            while self.at(i).is_some_and(ws) {
                i += 1;
            }
            i
        }
        /// A qualified name at `i` (one colon at most, each part a name); `tok` is the token start.
        fn qname(&self, i: usize, tok: usize) -> Result<(usize, String), E> {
            match self.at(i) {
                None => return Err((UNCLOSED, tok)),
                Some(c) if !name_start(c) => return Err((INVALID, i)),
                _ => {}
            }
            let mut j = self.next(i);
            let mut colon = false;
            loop {
                match self.at(j) {
                    Some(':') => {
                        if colon {
                            return Err((INVALID, j));
                        }
                        colon = true;
                        match self.at(j + 1) {
                            None => return Err((UNCLOSED, tok)),
                            Some(c) if !name_start(c) => return Err((INVALID, j + 1)),
                            _ => j = self.next(j + 1),
                        }
                    }
                    Some(c) if name_char(c) => j = self.next(j),
                    _ => break,
                }
            }
            Ok((j, self.s[i..j].to_string()))
        }
        /// `&...;` at `i`.
        fn reference(&self, i: usize, tok: usize) -> Result<(usize, Ref), E> {
            let j = i + 1;
            match self.at(j) {
                None => Err((UNCLOSED, tok)),
                Some('#') => {
                    let (radix, mut k) = if self.at(j + 1) == Some('x') {
                        (16, j + 2)
                    } else {
                        (10, j + 1)
                    };
                    let mut n: u64 = 0;
                    let mut digits = 0;
                    loop {
                        match self.at(k) {
                            None => return Err((UNCLOSED, tok)),
                            Some(';') if digits > 0 => break,
                            Some(c) if c.is_ascii() && c.is_digit(radix) => {
                                n = (n * radix as u64 + c.to_digit(radix).unwrap() as u64)
                                    .min(0x1_0000_0000);
                                digits += 1;
                                k += 1;
                            }
                            Some(_) => return Err((INVALID, k)),
                        }
                    }
                    let v = u32::try_from(n).unwrap_or(0);
                    Ok((k + 1, Ref::Char(v)))
                }
                Some(c) if name_start(c) => {
                    let mut k = self.next(j);
                    loop {
                        match self.at(k) {
                            None => return Err((UNCLOSED, tok)),
                            Some(';') => break,
                            Some(c) if name_char(c) => k = self.next(k),
                            Some(_) => return Err((INVALID, k)),
                        }
                    }
                    Ok((k + 1, Ref::Ent(self.s[j..k].to_string())))
                }
                Some(_) => Err((INVALID, j)),
            }
        }
        fn defined(&self, name: &str) -> bool {
            self.dtd || matches!(name, "lt" | "gt" | "amp" | "quot" | "apos")
        }
        /// `<!-` at `i` (the `<`); returns the position after `-->`.
        fn comment(&self, i: usize) -> Result<usize, E> {
            match self.at(i + 3) {
                None => return Err((UNCLOSED, i)),
                Some('-') => {}
                Some(_) => return Err((INVALID, i + 3)),
            }
            let mut k = i + 4;
            loop {
                match self.at(k) {
                    None => return Err((UNCLOSED, i)),
                    Some('-') => match self.at(k + 1) {
                        None => return Err((UNCLOSED, i)),
                        Some('-') => {
                            return match self.at(k + 2) {
                                None => Err((UNCLOSED, i)),
                                Some('>') => Ok(k + 3),
                                Some(_) => Err((INVALID, k + 2)),
                            };
                        }
                        Some(_) => k += 1,
                    },
                    Some(c) if nonxml(c) => return Err((INVALID, k)),
                    Some(_) => k = self.next(k),
                }
            }
        }
        /// `<?` at `i`; `start` is whether this is the very start of the document.
        fn pi(&self, i: usize, start: bool) -> Result<usize, E> {
            let (t, target) = match self.at(i + 2) {
                None => return Err((UNCLOSED, i)),
                Some(c) if !name_start(c) => return Err((INVALID, i + 2)),
                _ => {
                    let mut t = self.next(i + 2);
                    while self.at(t).is_some_and(|c| name_char(c) || c == ':') {
                        t = self.next(t);
                    }
                    (t, &self.s[i + 2..t])
                }
            };
            if target.eq_ignore_ascii_case("xml") && target != "xml" {
                return Err((INVALID, t));
            }
            let end = match self.at(t) {
                None => return Err((UNCLOSED, i)),
                Some('?') => match self.at(t + 1) {
                    None => return Err((UNCLOSED, i)),
                    Some('>') => t + 2,
                    Some(_) => return Err((INVALID, t + 1)),
                },
                Some(c) if ws(c) => {
                    let mut k = t;
                    loop {
                        match self.at(k) {
                            None => return Err((UNCLOSED, i)),
                            Some('?') if self.at(k + 1) == Some('>') => break k + 2,
                            Some(c) if nonxml(c) => return Err((INVALID, k)),
                            Some(_) => k = self.next(k),
                        }
                    }
                }
                Some(_) => return Err((INVALID, t)),
            };
            if target == "xml" {
                if !start {
                    return Err((XML_DECL, i));
                }
                xml_decl(self.s, i + 5, end - 2)?;
            }
            Ok(end)
        }
        /// One attribute at `p` (a name start) inside the tag at `i`; returns the position after its quote.
        fn attribute(&self, p: usize, i: usize, atts: &mut Vec<Att>) -> Result<usize, E> {
            let (q, an) = self.qname(p, i)?;
            let mut q = self.skip_ws(q);
            match self.at(q) {
                None => return Err((UNCLOSED, i)),
                Some('=') => {}
                Some(_) => return Err((INVALID, q)),
            }
            q = self.skip_ws(q + 1);
            let quote = match self.at(q) {
                None => return Err((UNCLOSED, i)),
                Some(c @ ('"' | '\'')) => c,
                Some(_) => return Err((INVALID, q)),
            };
            let vstart = q + 1;
            let mut k = vstart;
            let mut refs = Vec::new();
            loop {
                match self.at(k) {
                    None => return Err((UNCLOSED, i)),
                    Some(c) if c == quote => break,
                    Some('<') => return Err((INVALID, k)),
                    Some('&') => {
                        let (e, r) = self.reference(k, i)?;
                        refs.push((k, r));
                        k = e;
                    }
                    Some(c) if nonxml(c) => return Err((INVALID, k)),
                    Some(_) => k = self.next(k),
                }
            }
            atts.push((an, p, refs, self.s[vstart..k].to_string()));
            let p = k + 1;
            match self.at(p) {
                None => Err((UNCLOSED, i)),
                Some(c) if ws(c) || c == '>' || c == '/' => Ok(p),
                Some(_) => Err((INVALID, p)),
            }
        }
        /// A start tag at `i` (the `<`); returns (end, name, self-closing) and pushes its namespace scope.
        fn start_tag(
            &self,
            i: usize,
            scopes: &mut Vec<Vec<String>>,
        ) -> Result<(usize, String, bool), E> {
            let (mut p, name) = self.qname(i + 1, i)?;
            let mut atts: Vec<Att> = Vec::new();
            let (end, empty) = loop {
                match self.at(p) {
                    None => return Err((UNCLOSED, i)),
                    Some('>') => break (p + 1, false),
                    Some('/') => match self.at(p + 1) {
                        None => return Err((UNCLOSED, i)),
                        Some('>') => break (p + 2, true),
                        Some(_) => return Err((INVALID, p + 1)),
                    },
                    Some(c) if ws(c) => {
                        p = self.skip_ws(p);
                        match self.at(p) {
                            None => return Err((UNCLOSED, i)),
                            Some('>') | Some('/') => {}
                            Some(c) if name_start(c) => p = self.attribute(p, i, &mut atts)?,
                            Some(_) => return Err((INVALID, p)),
                        }
                    }
                    Some(_) => return Err((INVALID, p)),
                }
            };
            // storeAtts: duplicates and values, attribute by attribute; then the prefixes
            let mut seen: Vec<&str> = Vec::new();
            for (an, npos, refs, _) in &atts {
                if seen.contains(&an.as_str()) {
                    return Err((DUP, *npos));
                }
                seen.push(an);
                for (rpos, r) in refs {
                    match r {
                        Ref::Char(n) if !valid_char(*n) => return Err((BAD_CHAR_REF, *rpos)),
                        Ref::Ent(e) if !self.defined(e) => return Err((UNDEF, i)),
                        _ => {}
                    }
                }
            }
            let scope: Vec<String> = atts
                .iter()
                .filter(|(_, _, _, v)| !v.is_empty())
                .filter_map(|(an, ..)| an.strip_prefix("xmlns:").map(String::from))
                .collect();
            let bound = |pre: &str| {
                pre == "xml"
                    || pre == "xmlns"
                    || scope.iter().any(|s| s == pre)
                    || scopes.iter().any(|sc| sc.iter().any(|s| s == pre))
            };
            let prefixed = atts
                .iter()
                .map(|a| a.0.as_str())
                .chain(std::iter::once(name.as_str()));
            for n in prefixed {
                if let Some((pre, _)) = n.split_once(':')
                    && !bound(pre)
                {
                    return Err((UNBOUND, i));
                }
            }
            scopes.push(scope);
            Ok((end, name, empty))
        }
        /// `<!DOCTYPE ...>` in the prolog, skipped loosely (an internal subset may define entities).
        fn doctype(&self, i: usize) -> Result<usize, E> {
            let mut k = i + 2;
            let mut depth = 0;
            let mut quote: Option<char> = None;
            loop {
                match self.at(k) {
                    None => return Err((UNCLOSED, i)),
                    Some(c) if Some(c) == quote => quote = None,
                    Some(_) if quote.is_some() => {}
                    Some(c @ ('"' | '\'')) => quote = Some(c),
                    Some('[') => depth += 1,
                    Some(']') => depth -= 1,
                    Some('>') if depth <= 0 => return Ok(k + 1),
                    _ => {}
                }
                k = self.next(k);
            }
        }
        /// Outside the root: the epilog after it, or the prolog before it (returns where the root starts).
        fn outside(&mut self, mut i: usize, epilog: bool) -> Result<Option<usize>, E> {
            loop {
                let Some(c) = self.at(i) else {
                    return if epilog {
                        Ok(None)
                    } else {
                        Err((NO_ELEMENT, i))
                    };
                };
                if ws(c) {
                    i += 1;
                    continue;
                }
                // a complete token that has no place outside the root
                let code = if epilog { JUNK } else { SYNTAX };
                match c {
                    '<' => match self.at(i + 1) {
                        None => return Err((UNCLOSED, i)),
                        Some('!') => match self.at(i + 2) {
                            None => return Err((UNCLOSED, i)),
                            Some('-') => i = self.comment(i)?,
                            Some('[') => return Err((code, i)),
                            Some(_) if epilog => return Err((JUNK, i)),
                            Some(c) if name_start(c) => {
                                if !self.s[i + 2..].starts_with("DOCTYPE") {
                                    return Err((SYNTAX, i));
                                }
                                self.dtd = true;
                                i = self.doctype(i)?
                            }
                            Some(_) => return Err((INVALID, i + 2)),
                        },
                        Some('?') => i = self.pi(i, i == 0)?,
                        Some(c) if name_start(c) => {
                            return if epilog { Err((JUNK, i)) } else { Ok(Some(i)) };
                        }
                        Some(_) => return Err((INVALID, i + 1)),
                    },
                    '>' | '[' | ']' | '(' | ')' | '|' | ',' => return Err((code, i)),
                    '#' | '%' => {
                        return match self.at(i + 1) {
                            None => Err((UNCLOSED, i)),
                            Some(d) if c == '%' && ws(d) => Err((code, i)),
                            Some(d) if name_start(d) => {
                                let mut k = self.next(i + 1);
                                while self.at(k).is_some_and(name_char) {
                                    k = self.next(k);
                                }
                                match self.at(k) {
                                    None => Err((UNCLOSED, i)),
                                    Some(';') if c == '%' => Err((code, i)),
                                    Some(d)
                                        if c == '#'
                                            && (ws(d)
                                                || matches!(d, '>' | ')' | ',' | '|' | '[')) =>
                                    {
                                        Err((code, i))
                                    }
                                    Some(_) => Err((INVALID, k)),
                                }
                            }
                            Some(_) => Err((INVALID, i + 1)),
                        };
                    }
                    '"' | '\'' => {
                        let mut k = i + 1;
                        loop {
                            match self.at(k) {
                                None => return Err((UNCLOSED, i)),
                                Some(q) if q == c => break,
                                Some(x) if nonxml(x) => return Err((INVALID, k)),
                                Some(_) => k = self.next(k),
                            }
                        }
                        return match self.at(k + 1) {
                            None => Err((code, i)),
                            Some(d) if ws(d) || matches!(d, '>' | '%' | '[') => Err((code, i)),
                            Some(_) => Err((INVALID, k + 1)),
                        };
                    }
                    c if name_char(c) => {
                        let mut k = self.next(i);
                        while self.at(k).is_some_and(|c| name_char(c) || c == ':') {
                            k = self.next(k);
                        }
                        return match self.at(k) {
                            None => Err((code, i)),
                            Some(d)
                                if ws(d)
                                    || matches!(
                                        d,
                                        '>' | ')' | ',' | '|' | '[' | '%' | '?' | '*' | '+'
                                    ) =>
                            {
                                Err((code, i))
                            }
                            Some(_) => Err((INVALID, k)),
                        };
                    }
                    _ if epilog && !nonxml(c) && c != '&' => return Err((JUNK, i)),
                    _ => return Err((INVALID, i)),
                }
            }
        }
    }

    /// The first error expat reports for `s`, with its byte offset.
    pub fn check(s: &str) -> Option<(&'static str, usize)> {
        let mut p = P { s, dtd: false };
        run(&mut p).err()
    }

    fn run(p: &mut P) -> Result<(), E> {
        let s = p.s;
        let Some(root) = p.outside(0, false)? else {
            return Ok(());
        };
        let mut scopes: Vec<Vec<String>> = Vec::new();
        let mut stack: Vec<String> = Vec::new();
        let (mut i, name, empty) = p.start_tag(root, &mut scopes)?;
        if empty {
            p.outside(i, true)?;
            return Ok(());
        }
        stack.push(name);
        loop {
            let Some(c) = p.at(i) else {
                return Err((NO_ELEMENT, s.len()));
            };
            match c {
                '<' => match p.at(i + 1) {
                    None => return Err((UNCLOSED, i)),
                    Some('/') => {
                        // an end tag's name is not checked as a QName: it must only match exactly
                        let (q, name) = match p.at(i + 2) {
                            None => return Err((UNCLOSED, i)),
                            Some(c) if !name_start(c) => return Err((INVALID, i + 2)),
                            Some(_) => {
                                let mut q = p.next(i + 2);
                                while p.at(q).is_some_and(|c| name_char(c) || c == ':') {
                                    q = p.next(q);
                                }
                                (q, s[i + 2..q].to_string())
                            }
                        };
                        let q = p.skip_ws(q);
                        match p.at(q) {
                            None => return Err((UNCLOSED, i)),
                            Some('>') => {}
                            Some(_) => return Err((INVALID, q)),
                        }
                        if stack.last() != Some(&name) {
                            return Err((MISMATCH, i + 2));
                        }
                        stack.pop();
                        scopes.pop();
                        i = q + 1;
                        if stack.is_empty() {
                            p.outside(i, true)?;
                            return Ok(());
                        }
                    }
                    Some('!') => match p.at(i + 2) {
                        None => return Err((UNCLOSED, i)),
                        Some('-') => i = p.comment(i)?,
                        Some('[') => {
                            for (n, want) in "CDATA[".chars().enumerate() {
                                match p.at(i + 3 + n) {
                                    None => return Err((UNCLOSED, i)),
                                    Some(c) if c == want => {}
                                    Some(_) => return Err((INVALID, i + 3 + n)),
                                }
                            }
                            let mut k = i + 9;
                            loop {
                                match p.at(k) {
                                    None => return Err((CDATA, s.len())),
                                    Some(']') if s[k..].starts_with("]]>") => {
                                        i = k + 3;
                                        break;
                                    }
                                    Some(c) if nonxml(c) => return Err((INVALID, k)),
                                    Some(_) => k = p.next(k),
                                }
                            }
                        }
                        Some(_) => return Err((INVALID, i + 2)),
                    },
                    Some('?') => i = p.pi(i, false)?,
                    Some(_) => {
                        let (e, name, empty) = p.start_tag(i, &mut scopes)?;
                        i = e;
                        if empty {
                            scopes.pop();
                        } else {
                            stack.push(name);
                        }
                    }
                },
                '&' => {
                    let (e, r) = p.reference(i, i)?;
                    match r {
                        Ref::Char(n) if !valid_char(n) => return Err((BAD_CHAR_REF, i)),
                        Ref::Ent(name) if !p.defined(&name) => return Err((UNDEF, i)),
                        _ => {}
                    }
                    i = e;
                }
                ']' if s[i..].starts_with("]]>") => return Err((INVALID, i + 2)),
                c if nonxml(c) => return Err((INVALID, i)),
                _ => i = p.next(i),
            }
        }
    }
}

// ------------------------------------------------------------------ the plug-in

fn local(tag: &str) -> &str {
    tag.split_once('}').map_or(tag, |(_, l)| l)
}

/// `_TIMING_RE.finditer(s)`: the ids before `.begin` / `.end` / `.repeat(n)`.
fn timing_ids(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut prev: Option<char> = None;
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        let free = !prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == '.' || p == '-');
        if free && let Some(m) = TIMING_AT.captures(&s[i..]) {
            out.push(m[1].to_string());
            let end = i + m[0].len();
            prev = s[..end].chars().next_back();
            i = end;
            continue;
        }
        prev = Some(c);
        i += c.len_utf8();
    }
    out
}

fn count_parts(s: &str) -> usize {
    s.split(';').filter(|v| !pyv::strip(v).is_empty()).count()
}

/// `int(float(s))`.
fn int_float(s: &str) -> Result<i128, String> {
    let f = pyv::float_of(&Value::from(s)).map_err(crash)?;
    if f.is_nan() {
        return Err(crash(PyErr::value("cannot convert float NaN to integer")));
    }
    if f.is_infinite() {
        return Err(crash(PyErr::other(
            "OverflowError: cannot convert float infinity to integer",
        )));
    }
    Ok(f.trunc() as i128)
}

/// Python `i == v` for an int and a JSON value.
fn int_eq(i: i128, v: &Value) -> bool {
    match v {
        Value::Bool(b) => i == *b as i128,
        Value::Number(n) => {
            if let Some(x) = n.as_i64() {
                i == x as i128
            } else if let Some(x) = n.as_u64() {
                i == x as i128
            } else {
                n.as_f64() == Some(i as f64)
            }
        }
        _ => false,
    }
}

fn check_one(ctx: &Ctx, name: &str) -> CheckResult {
    let text = ctx.svg_text(name)?;
    let t = match et_parse(&text) {
        Ok(t) => t,
        Err(ParseFail::Expat(m)) => return Ok(vec![fail("XML-PARSE", m).at(name)]),
        Err(ParseFail::Other(m)) => return Err(format!("{m} ({m})")),
    };
    let mut out = Vec::new();
    let sheet = Ctx::sheet_of(name);
    let root_tag = local(&t.els[0].tag);
    if root_tag != "svg" {
        return Ok(vec![
            fail("XML-ROOT", format!("root is <{root_tag}>, not <svg>")).at(name),
        ]);
    }
    if t.get(0, "viewBox").is_none() {
        out.push(fail("XML-VIEWBOX", "no viewBox on <svg>").at(name));
    }
    let mut ids: Vec<(String, usize)> = Vec::new();
    let mut id_ix: HashMap<String, usize> = HashMap::new();
    let mut refs: Vec<(String, String)> = Vec::new();
    let xlink = format!("{{{XLINK_NS}}}href");
    for (k, el) in t.els.iter().enumerate() {
        let tag = local(&el.tag);
        if FORBIDDEN.contains(&tag) {
            out.push(
                fail(
                    "XML-FORBIDDEN",
                    format!("<{tag}> is not allowed in a sheet"),
                )
                .at(name),
            );
        }
        if let Some(i) = t.get(k, "id") {
            match id_ix.get(i) {
                Some(&n) => ids[n].1 += 1,
                None => {
                    id_ix.insert(i.to_string(), ids.len());
                    ids.push((i.to_string(), 1));
                }
            }
            if !i.starts_with(&format!("{sheet}-")) {
                out.push(
                    fail(
                        "XML-ID-PREFIX",
                        format!("id=\"{i}\" lacks the {sheet}- prefix"),
                    )
                    .at(name),
                );
            }
        }
        let href = match t.get(k, "href") {
            Some(h) if !h.is_empty() => Some(h),
            _ => t.get(k, &xlink),
        };
        if let Some(h) = href {
            if let Some(r) = h.strip_prefix('#') {
                refs.push((r.to_string(), format!("<{tag} href>")));
            } else {
                let head = pyv::char_slice(h, 0, 60);
                out.push(
                    fail(
                        "XML-EXTERNAL-HREF",
                        format!("<{tag}> references {}", pyv::repr(&Value::from(head))),
                    )
                    .at(name),
                );
            }
        }
        for (attr, val) in &el.attrib {
            for m in URL_RE.captures_iter(val) {
                refs.push((m[1].to_string(), format!("{attr}=url(#)")));
            }
        }
        if ANIM.contains(&tag) {
            for attr in ["begin", "end"] {
                for id in timing_ids(t.get(k, attr).unwrap_or("")) {
                    refs.push((id, format!("<{tag} {attr}>")));
                }
            }
            if let (Some(vals), Some(kt)) = (t.get(k, "values"), t.get(k, "keyTimes")) {
                let (nv, nk) = (count_parts(vals), count_parts(kt));
                if nv != nk {
                    out.push(
                        fail(
                            "XML-KEYTIMES",
                            format!("<{tag}> has {nv} values but {nk} keyTimes"),
                        )
                        .at(name),
                    );
                }
            }
            if t.get(k, "repeatCount") == Some("indefinite") && tag == "set" {
                out.push(
                    warn(
                        "XML-SET-LOOP",
                        "<set repeatCount=indefinite> is meaningless",
                    )
                    .at(name),
                );
            }
        }
    }
    for (i, n) in &ids {
        if *n > 1 {
            out.push(fail("XML-ID-DUP", format!("id=\"{i}\" appears {n} times")).at(name));
        }
    }
    for (i, how) in &refs {
        if !id_ix.contains_key(i) {
            out.push(
                fail(
                    "XML-REF",
                    format!("{how} references #{i}, which does not exist"),
                )
                .at(name),
            );
        }
    }
    // a frozen fade-in must start on paper that is already transparent, or it pops
    for (k, el) in t.els.iter().enumerate() {
        if local(&el.tag) != "animate"
            || t.get(k, "attributeName") != Some("opacity")
            || t.get(k, "fill") != Some("freeze")
        {
            continue;
        }
        let src = match t.get(k, "values") {
            Some(v) if !v.is_empty() => v,
            _ => t.get(k, "from").unwrap_or(""),
        };
        let first = src.split(';').next().unwrap_or("");
        if matches!(pyv::strip(first), "0" | "0.0")
            && let Some(p) = el.parent
            && !matches!(pyv::strip(t.get(p, "opacity").unwrap_or("")), "0" | "0.0")
        {
            out.push(
                fail(
                    "XML-FADE-BASE",
                    format!(
                        "frozen fade-in on <{}> without opacity=\"0\" base",
                        local(&t.els[p].tag)
                    ),
                )
                .at(name),
            );
        }
    }
    // editions agree with the report
    if let Some(rep) = ctx.report.as_ref().filter(|r| pyv::truthy(r)) {
        let sheets = pyv::sget(rep, "sheets").map_err(crash)?;
        if let Some(e) = sheets.as_object().and_then(|o| o.get(name)) {
            let vb = pyv::split_ws(t.get(0, "viewBox").unwrap_or(""));
            if vb.len() == 4 {
                let (w, h) = (int_float(vb[2])?, int_float(vb[3])?);
                let ew = pyv::sget(e, "w").map_err(crash)?;
                let eh = pyv::sget(e, "h").map_err(crash)?;
                if !(int_eq(w, ew) && int_eq(h, eh)) {
                    out.push(
                        fail(
                            "XML-SIZE",
                            format!(
                                "viewBox {}×{} but report says {}×{}",
                                vb[2],
                                vb[3],
                                pyv::to_str(ew),
                                pyv::to_str(eh)
                            ),
                        )
                        .at(name),
                    );
                }
            }
        }
    }
    Ok(out)
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    for name in ctx.svg_names() {
        out.extend(check_one(ctx, &name)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perr(s: &str) -> String {
        match et_parse(s) {
            Ok(_) => "OK".into(),
            Err(ParseFail::Expat(m)) | Err(ParseFail::Other(m)) => m,
        }
    }

    #[test]
    fn expat_messages_match_python() {
        // (document, str(ET.ParseError)) from CPython 3.12's ElementTree
        let inv = "not well-formed (invalid token)";
        for (doc, want) in [
            (
                "<svg><g></svg>",
                "mismatched tag: line 1, column 10".to_string(),
            ),
            ("<svg><g>", "no element found: line 1, column 8".into()),
            ("<svg", "unclosed token: line 1, column 0".into()),
            ("", "no element found: line 1, column 0".into()),
            (
                "<svg a=\"1\" a=\"2\"/>",
                "duplicate attribute: line 1, column 11".into(),
            ),
            (
                "<svg/><x/>",
                "junk after document element: line 1, column 6".into(),
            ),
            (
                "<svg>&nbsp;</svg>",
                "undefined entity: line 1, column 5".into(),
            ),
            ("<svg><g x=1/></svg>", format!("{inv}: line 1, column 10")),
            ("<svg>a & b</svg>", format!("{inv}: line 1, column 8")),
            (
                "<svg>\n<g>\n  </h>\n</svg>",
                "mismatched tag: line 3, column 4".into(),
            ),
            (
                "<svg><g x=\"1\"y=\"2\"/></svg>",
                format!("{inv}: line 1, column 13"),
            ),
            (
                "<svg><!-- a -- b --></svg>",
                format!("{inv}: line 1, column 14"),
            ),
            ("<svg><a:b:c/></svg>", format!("{inv}: line 1, column 9")),
            (
                "<svg><g x=\"&nbsp;\"/></svg>",
                "undefined entity: line 1, column 5".into(),
            ),
            (
                "<svg><g x=\"&#0;\"/></svg>",
                "reference to invalid character number: line 1, column 11".into(),
            ),
            (
                "<svg a:b=\"1\"/>",
                "unbound prefix: line 1, column 0".into(),
            ),
            (
                "<svg/>  junk",
                "junk after document element: line 1, column 8".into(),
            ),
            ("</svg>", format!("{inv}: line 1, column 1")),
            ("x<svg/>", format!("{inv}: line 1, column 1")),
            (
                "<svg><![CDATA[x</svg>",
                "unclosed CDATA section: line 1, column 21".into(),
            ),
            ("<svg><?XML x?></svg>", format!("{inv}: line 1, column 10")),
            ("<svg><g/></svg></svg>", format!("{inv}: line 1, column 16")),
            ("<?xml version=\"1.0\"?>\n<!-- c -->\n<svg/>\n", "OK".into()),
        ] {
            assert_eq!(perr(doc), want, "{doc:?}");
        }
    }

    #[test]
    fn timing_ids_honour_the_lookbehind() {
        assert_eq!(timing_ids("a.begin; 1b.end;x-y.repeat(2)"), ["a", "x-y"]);
        assert!(timing_ids("a.b.begin").is_empty());
    }
}

#[cfg(test)]
mod fuzz {
    #[test]
    #[ignore]
    fn dump() {
        let dir = std::env::var("BSR_EXPAT_FUZZ").unwrap();
        let mut out = String::new();
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "xml"))
            .collect();
        names.sort();
        for p in names {
            let t = std::fs::read_to_string(&p).unwrap();
            let r = match super::et_parse(&t) {
                Ok(_) => "OK".to_string(),
                Err(super::ParseFail::Expat(m)) => m,
                Err(super::ParseFail::Other(m)) => format!("OTHER {m}"),
            };
            out.push_str(&format!(
                "{} {}\n",
                p.file_name().unwrap().to_string_lossy(),
                r
            ));
        }
        std::fs::write(format!("{dir}/rs.txt"), out).unwrap();
    }
}
