//! The slice of fontTools the type engine uses, for the repo's own TrueType cuts: glyph names (`post` 2.0),
//! the best Unicode cmap (format 4/12), advances, OS/2 metrics, GPOS `kern` PairPos tables (formats 1 and 2,
//! extension lookups), GSUB `liga` LigatureSubst, and glyph outlines drawn the way `glyf.Glyph.draw` →
//! `TransformPen` → `SVGPathPen` draws them (implied on-curve points, composite decomposition through
//! `Transform.transform`, the pen's H/V/implicit-line shortening and number formatting by an `ntos` callback).

use std::collections::{HashMap, HashSet};

#[derive(Debug)]
pub struct FontError(pub String);

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

type R<T> = Result<T, FontError>;

fn err<T>(m: impl Into<String>) -> R<T> {
    Err(FontError(m.into()))
}

struct Rd<'a> {
    d: &'a [u8],
}

impl<'a> Rd<'a> {
    fn u8(&self, o: usize) -> R<u8> {
        self.d
            .get(o)
            .copied()
            .ok_or_else(|| FontError("font: read past the end".into()))
    }
    fn u16(&self, o: usize) -> R<u16> {
        Ok(u16::from_be_bytes([self.u8(o)?, self.u8(o + 1)?]))
    }
    fn i16(&self, o: usize) -> R<i16> {
        Ok(self.u16(o)? as i16)
    }
    fn u32(&self, o: usize) -> R<u32> {
        Ok(u32::from_be_bytes([
            self.u8(o)?,
            self.u8(o + 1)?,
            self.u8(o + 2)?,
            self.u8(o + 3)?,
        ]))
    }
    fn tag(&self, o: usize) -> R<[u8; 4]> {
        Ok([
            self.u8(o)?,
            self.u8(o + 1)?,
            self.u8(o + 2)?,
            self.u8(o + 3)?,
        ])
    }
}

/// One GPOS kern subtable, resolved the way typeset._resolve_kern reads it.
pub enum KernSub {
    F1 {
        cov: HashSet<u16>,
        pairs: HashMap<(u16, u16), i32>,
    },
    F2 {
        cov: HashSet<u16>,
        c1: HashMap<u16, u16>,
        c2: HashMap<u16, u16>,
        matrix: Vec<Vec<i32>>,
    },
}

/// A component reference inside a composite glyph: base glyph and `(xx, xy, yx, yy, dx, dy)`.
type Component = (u16, [f64; 6]);
/// First glyph -> (the rest of the sequence, the ligature glyph), in LigatureSet order.
type LigaMap = HashMap<u16, Vec<(Vec<u16>, u16)>>;

enum Outline {
    Empty,
    Simple {
        pts: Vec<(i32, i32)>,
        on: Vec<bool>,
        ends: Vec<usize>,
    },
    Composite(Vec<Component>),
}

pub struct Font {
    pub upm: u16,
    pub names: Vec<String>,
    pub by_name: HashMap<String, u16>,
    pub cmap: HashMap<u32, u16>,
    pub adv: Vec<u16>,
    pub cap: f64,
    pub xh: f64,
    pub desc: f64,
    pub kern: Vec<Vec<KernSub>>,
    /// first glyph → [(components after the first, ligature)], longest first
    pub liga: HashMap<u16, Vec<(Vec<u16>, u16)>>,
    outlines: Vec<Outline>,
}

fn tables(d: &[u8]) -> R<HashMap<[u8; 4], &[u8]>> {
    let r = Rd { d };
    let n = r.u16(4)? as usize;
    let mut out = HashMap::new();
    for i in 0..n {
        let rec = 12 + 16 * i;
        let tag = r.tag(rec)?;
        let off = r.u32(rec + 8)? as usize;
        let len = r.u32(rec + 12)? as usize;
        let t = d
            .get(off..off + len)
            .ok_or_else(|| FontError("font: table out of range".into()))?;
        out.insert(tag, t);
    }
    Ok(out)
}

fn coverage(d: &[u8], off: usize) -> R<Vec<u16>> {
    let r = Rd { d };
    let fmt = r.u16(off)?;
    let n = r.u16(off + 2)? as usize;
    let mut out = Vec::new();
    match fmt {
        1 => {
            for i in 0..n {
                out.push(r.u16(off + 4 + 2 * i)?);
            }
        }
        2 => {
            for i in 0..n {
                let rec = off + 4 + 6 * i;
                let (s, e) = (r.u16(rec)?, r.u16(rec + 2)?);
                for g in s..=e {
                    out.push(g);
                }
            }
        }
        _ => return err(format!("font: coverage format {fmt}")),
    }
    Ok(out)
}

fn class_def(d: &[u8], off: usize) -> R<HashMap<u16, u16>> {
    let r = Rd { d };
    let fmt = r.u16(off)?;
    let mut out = HashMap::new();
    match fmt {
        1 => {
            let start = r.u16(off + 2)?;
            let n = r.u16(off + 4)? as usize;
            for i in 0..n {
                out.insert(start + i as u16, r.u16(off + 6 + 2 * i)?);
            }
        }
        2 => {
            let n = r.u16(off + 2)? as usize;
            for i in 0..n {
                let rec = off + 4 + 6 * i;
                let (s, e, c) = (r.u16(rec)?, r.u16(rec + 2)?, r.u16(rec + 4)?);
                for g in s..=e {
                    out.insert(g, c);
                }
            }
        }
        _ => return err(format!("font: class def format {fmt}")),
    }
    Ok(out)
}

fn value_size(vf: u16) -> usize {
    2 * vf.count_ones() as usize
}

/// XAdvance of a value record (0 when the format has none).
fn x_advance(r: &Rd, off: usize, vf: u16) -> R<i32> {
    if vf & 0x0004 == 0 {
        return Ok(0);
    }
    let before = (vf & 0x0003).count_ones() as usize;
    Ok(r.i16(off + 2 * before)? as i32)
}

/// Lookups of `tag` across every feature record, in order, deduplicated; each as its (type, subtable offsets).
fn feature_lookups(d: &[u8], tag: &[u8; 4], ext_type: u16) -> R<Vec<Vec<(u16, usize)>>> {
    let r = Rd { d };
    let feat_list = r.u16(6)? as usize;
    let lookup_list = r.u16(8)? as usize;
    let nfeat = r.u16(feat_list)? as usize;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for i in 0..nfeat {
        let rec = feat_list + 2 + 6 * i;
        if &r.tag(rec)? != tag {
            continue;
        }
        let f = feat_list + r.u16(rec + 4)? as usize;
        let n = r.u16(f + 2)? as usize;
        for j in 0..n {
            let li = r.u16(f + 4 + 2 * j)?;
            if !seen.insert(li) {
                continue;
            }
            let lk = lookup_list + r.u16(lookup_list + 2 + 2 * li as usize)? as usize;
            let ty = r.u16(lk)?;
            let nsub = r.u16(lk + 4)? as usize;
            let mut subs = Vec::new();
            for s in 0..nsub {
                let st = lk + r.u16(lk + 6 + 2 * s)? as usize;
                if ty == ext_type {
                    let real = r.u16(st + 2)?;
                    let off = st + r.u32(st + 4)? as usize;
                    subs.push((real, off));
                } else {
                    subs.push((ty, st));
                }
            }
            out.push(subs);
        }
    }
    Ok(out)
}

fn load_kern(d: &[u8]) -> R<Vec<Vec<KernSub>>> {
    let r = Rd { d };
    let mut lookups = Vec::new();
    for lk in feature_lookups(d, b"kern", 9)? {
        let mut subs = Vec::new();
        for (ty, st) in lk {
            if ty != 2 {
                continue;
            }
            let fmt = r.u16(st)?;
            let covl = coverage(d, st + r.u16(st + 2)? as usize)?;
            let cov: HashSet<u16> = covl.iter().copied().collect();
            let vf1 = r.u16(st + 4)?;
            let vf2 = r.u16(st + 6)?;
            if fmt == 1 {
                let nsets = r.u16(st + 8)? as usize;
                let mut pairs = HashMap::new();
                for (i, &first) in covl.iter().enumerate().take(nsets) {
                    let ps = st + r.u16(st + 10 + 2 * i)? as usize;
                    let n = r.u16(ps)? as usize;
                    let recsz = 2 + value_size(vf1) + value_size(vf2);
                    for k in 0..n {
                        let rec = ps + 2 + recsz * k;
                        let second = r.u16(rec)?;
                        pairs.insert((first, second), x_advance(&r, rec + 2, vf1)?);
                    }
                }
                subs.push(KernSub::F1 { cov, pairs });
            } else if fmt == 2 {
                let cd1 = r.u16(st + 8)? as usize;
                let cd2 = r.u16(st + 10)? as usize;
                let n1 = r.u16(st + 12)? as usize;
                let n2 = r.u16(st + 14)? as usize;
                let c1 = if cd1 != 0 {
                    class_def(d, st + cd1)?
                } else {
                    HashMap::new()
                };
                let c2 = if cd2 != 0 {
                    class_def(d, st + cd2)?
                } else {
                    HashMap::new()
                };
                let recsz = value_size(vf1) + value_size(vf2);
                let mut matrix = Vec::new();
                for i in 0..n1 {
                    let mut row = Vec::new();
                    for j in 0..n2 {
                        let rec = st + 16 + recsz * (i * n2 + j);
                        row.push(x_advance(&r, rec, vf1)?);
                    }
                    matrix.push(row);
                }
                subs.push(KernSub::F2 {
                    cov,
                    c1,
                    c2,
                    matrix,
                });
            } else {
                return err(format!("font: PairPos format {fmt}"));
            }
        }
        if !subs.is_empty() {
            lookups.push(subs);
        }
    }
    Ok(lookups)
}

fn load_liga(d: &[u8]) -> R<LigaMap> {
    let r = Rd { d };
    let mut out: HashMap<u16, Vec<(Vec<u16>, u16)>> = HashMap::new();
    for lk in feature_lookups(d, b"liga", 7)? {
        for (ty, st) in lk {
            if ty != 4 {
                continue;
            }
            let covl = coverage(d, st + r.u16(st + 2)? as usize)?;
            let nsets = r.u16(st + 4)? as usize;
            for (i, &first) in covl.iter().enumerate().take(nsets) {
                let ls = st + r.u16(st + 6 + 2 * i)? as usize;
                let n = r.u16(ls)? as usize;
                let lst = out.entry(first).or_default();
                for k in 0..n {
                    let lg = ls + r.u16(ls + 2 + 2 * k)? as usize;
                    let lig = r.u16(lg)?;
                    let nc = r.u16(lg + 2)? as usize;
                    let comps = (1..nc)
                        .map(|c| r.u16(lg + 4 + 2 * (c - 1)))
                        .collect::<R<Vec<u16>>>()?;
                    lst.push((comps, lig));
                }
            }
        }
    }
    for v in out.values_mut() {
        v.sort_by_key(|t| std::cmp::Reverse(t.0.len()));
    }
    Ok(out)
}

const MAC_NAMES: &str = ".notdef .null nonmarkingreturn space exclam quotedbl numbersign dollar percent ampersand quotesingle parenleft parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore grave a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde Adieresis Aring Ccedilla Eacute Ntilde Odieresis Udieresis aacute agrave acircumflex adieresis atilde aring ccedilla eacute egrave ecircumflex edieresis iacute igrave icircumflex idieresis ntilde oacute ograve ocircumflex odieresis otilde uacute ugrave ucircumflex udieresis dagger degree cent sterling section bullet paragraph germandbls registered copyright trademark acute dieresis notequal AE Oslash infinity plusminus lessequal greaterequal yen mu partialdiff summation product pi integral ordfeminine ordmasculine Omega ae oslash questiondown exclamdown logicalnot radical florin approxequal Delta guillemotleft guillemotright ellipsis nonbreakingspace Agrave Atilde Otilde OE oe endash emdash quotedblleft quotedblright quoteleft quoteright divide lozenge ydieresis Ydieresis fraction currency guilsinglleft guilsinglright fi fl daggerdbl periodcentered quotesinglbase quotedblbase perthousand Acircumflex Ecircumflex Aacute Edieresis Egrave Iacute Icircumflex Idieresis Igrave Oacute Ocircumflex apple Ograve Uacute Ucircumflex Ugrave dotlessi circumflex tilde macron breve dotaccent ring cedilla hungarumlaut ogonek caron Lslash lslash Scaron scaron Zcaron zcaron brokenbar Eth eth Yacute yacute Thorn thorn minus multiply onesuperior twosuperior threesuperior onehalf onequarter threequarters franc Gbreve gbreve Idotaccent Scedilla scedilla Cacute cacute Ccaron ccaron dcroat";

fn post_names(d: &[u8], n: usize) -> R<Vec<String>> {
    let r = Rd { d };
    if r.u32(0)? != 0x0002_0000 {
        return err("font: only post format 2.0 is supported (glyph names kept)");
    }
    let cnt = r.u16(32)? as usize;
    let mac: Vec<&str> = MAC_NAMES.split(' ').collect();
    let mut idx = Vec::with_capacity(cnt);
    for i in 0..cnt {
        idx.push(r.u16(34 + 2 * i)? as usize);
    }
    let mut extra = Vec::new();
    let mut o = 34 + 2 * cnt;
    while o < d.len() {
        let l = r.u8(o)? as usize;
        let s = d
            .get(o + 1..o + 1 + l)
            .ok_or_else(|| FontError("font: post name".into()))?;
        extra.push(String::from_utf8_lossy(s).into_owned());
        o += 1 + l;
    }
    let mut names = Vec::with_capacity(n);
    let mut seen: HashMap<String, usize> = HashMap::new();
    for i in 0..n {
        let base = match idx.get(i) {
            Some(&k) if k < 258 => mac[k].to_string(),
            Some(&k) => extra
                .get(k - 258)
                .cloned()
                .unwrap_or_else(|| format!("glyph{i:05}")),
            None => format!("glyph{i:05}"),
        };
        // fontTools makes duplicate names unique with #1, #2, ...
        let name = match seen.get(&base).copied() {
            None => base.clone(),
            Some(k) => format!("{base}#{k}"),
        };
        *seen.entry(base).or_insert(0) += 1;
        names.push(name);
    }
    Ok(names)
}

fn best_cmap(d: &[u8]) -> R<HashMap<u32, u16>> {
    let r = Rd { d };
    let n = r.u16(2)? as usize;
    let mut subs = HashMap::new();
    for i in 0..n {
        let rec = 4 + 8 * i;
        subs.insert((r.u16(rec)?, r.u16(rec + 2)?), r.u32(rec + 4)? as usize);
    }
    for key in [
        (3, 10),
        (0, 6),
        (0, 4),
        (3, 1),
        (0, 3),
        (0, 2),
        (0, 1),
        (0, 0),
    ] {
        let Some(&off) = subs.get(&key) else { continue };
        let fmt = r.u16(off)?;
        let mut map = HashMap::new();
        match fmt {
            4 => {
                let seg = r.u16(off + 6)? as usize / 2;
                let ends = off + 14;
                let starts = ends + 2 * seg + 2;
                let deltas = starts + 2 * seg;
                let ranges = deltas + 2 * seg;
                for i in 0..seg.saturating_sub(1) {
                    let (s, e) = (r.u16(starts + 2 * i)?, r.u16(ends + 2 * i)?);
                    let delta = r.u16(deltas + 2 * i)?;
                    let ro = r.u16(ranges + 2 * i)?;
                    for c in s..=e {
                        let gid = if ro == 0 {
                            c.wrapping_add(delta)
                        } else {
                            let a = ranges + 2 * i + ro as usize + 2 * (c - s) as usize;
                            let g = r.u16(a)?;
                            if g != 0 { g.wrapping_add(delta) } else { 0 }
                        };
                        if gid != 0 {
                            map.insert(c as u32, gid);
                        }
                    }
                }
            }
            12 => {
                let ng = r.u32(off + 12)? as usize;
                for i in 0..ng {
                    let rec = off + 16 + 12 * i;
                    let (s, e, g) = (r.u32(rec)?, r.u32(rec + 4)?, r.u32(rec + 8)?);
                    for c in s..=e {
                        map.insert(c, (g + (c - s)) as u16);
                    }
                }
            }
            _ => continue,
        }
        return Ok(map);
    }
    Ok(HashMap::new())
}

fn f2dot14(v: i16) -> f64 {
    v as f64 / 16384.0
}

fn parse_glyph(d: &[u8]) -> R<Outline> {
    if d.is_empty() {
        return Ok(Outline::Empty);
    }
    let r = Rd { d };
    let nc = r.i16(0)?;
    if nc >= 0 {
        let nc = nc as usize;
        let mut ends = Vec::with_capacity(nc);
        for i in 0..nc {
            ends.push(r.u16(10 + 2 * i)? as usize);
        }
        let npts = ends.last().map(|e| e + 1).unwrap_or(0);
        let ilen = r.u16(10 + 2 * nc)? as usize;
        let mut o = 12 + 2 * nc + ilen;
        let mut flags = Vec::with_capacity(npts);
        while flags.len() < npts {
            let f = r.u8(o)?;
            o += 1;
            flags.push(f);
            if f & 8 != 0 {
                let rep = r.u8(o)?;
                o += 1;
                for _ in 0..rep {
                    flags.push(f);
                }
            }
        }
        flags.truncate(npts);
        let mut xs = Vec::with_capacity(npts);
        let mut v = 0i32;
        for &f in &flags {
            if f & 2 != 0 {
                let dx = r.u8(o)? as i32;
                o += 1;
                v += if f & 16 != 0 { dx } else { -dx };
            } else if f & 16 == 0 {
                v += r.i16(o)? as i32;
                o += 2;
            }
            xs.push(v);
        }
        let mut pts = Vec::with_capacity(npts);
        v = 0;
        for (i, &f) in flags.iter().enumerate() {
            if f & 4 != 0 {
                let dy = r.u8(o)? as i32;
                o += 1;
                v += if f & 32 != 0 { dy } else { -dy };
            } else if f & 32 == 0 {
                v += r.i16(o)? as i32;
                o += 2;
            }
            pts.push((xs[i], v));
        }
        let on = flags.iter().map(|f| f & 1 != 0).collect();
        Ok(Outline::Simple { pts, on, ends })
    } else {
        let mut comps = Vec::new();
        let mut o = 10;
        loop {
            let flags = r.u16(o)?;
            let gid = r.u16(o + 2)?;
            o += 4;
            if flags & 2 == 0 {
                return err("font: point-matched components are not supported");
            }
            let (x, y) = if flags & 1 != 0 {
                let v = (r.i16(o)? as f64, r.i16(o + 2)? as f64);
                o += 4;
                v
            } else {
                let v = (r.u8(o)? as i8 as f64, r.u8(o + 1)? as i8 as f64);
                o += 2;
                v
            };
            let t = if flags & 0x8 != 0 {
                let s = f2dot14(r.i16(o)?);
                o += 2;
                [s, 0.0, 0.0, s, x, y]
            } else if flags & 0x40 != 0 {
                let (sx, sy) = (f2dot14(r.i16(o)?), f2dot14(r.i16(o + 2)?));
                o += 4;
                [sx, 0.0, 0.0, sy, x, y]
            } else if flags & 0x80 != 0 {
                let v = [
                    f2dot14(r.i16(o)?),
                    f2dot14(r.i16(o + 2)?),
                    f2dot14(r.i16(o + 4)?),
                    f2dot14(r.i16(o + 6)?),
                ];
                o += 8;
                [v[0], v[1], v[2], v[3], x, y]
            } else {
                [1.0, 0.0, 0.0, 1.0, x, y]
            };
            comps.push((gid, t));
            if flags & 0x20 == 0 {
                break;
            }
        }
        Ok(Outline::Composite(comps))
    }
}

impl Font {
    pub fn parse(data: &[u8]) -> R<Font> {
        let t = tables(data)?;
        let get = |tag: &[u8; 4]| -> R<&[u8]> {
            t.get(tag).copied().ok_or_else(|| {
                FontError(format!("font: no {} table", String::from_utf8_lossy(tag)))
            })
        };
        let head = Rd { d: get(b"head")? };
        let upm = head.u16(18)?;
        let loca_long = head.i16(50)? != 0;
        let n = Rd { d: get(b"maxp")? }.u16(4)? as usize;
        let nhm = Rd { d: get(b"hhea")? }.u16(34)? as usize;
        let hmtx = Rd { d: get(b"hmtx")? };
        let mut adv = Vec::with_capacity(n);
        let mut last = 0;
        for i in 0..n {
            if i < nhm {
                last = hmtx.u16(4 * i)?;
            }
            adv.push(last);
        }
        let names = post_names(get(b"post")?, n)?;
        let by_name = names
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i as u16))
            .collect();
        let cmap = best_cmap(get(b"cmap")?)?;
        let (mut cap, mut xh, mut desc) = (0.0, 0.0, 0.0);
        if let Some(os2) = t.get(b"OS/2") {
            let r = Rd { d: os2 };
            desc = r.i16(70)? as f64;
            if r.u16(0)? >= 2 {
                xh = r.i16(86)? as f64;
                cap = r.i16(88)? as f64;
            }
        }
        let upmf = upm as f64;
        let cap = if cap != 0.0 { cap } else { 0.72 * upmf };
        let xh = if xh != 0.0 { xh } else { 0.5 * upmf };
        let desc = if desc.abs() != 0.0 {
            desc.abs()
        } else {
            0.22 * upmf
        };
        let loca = Rd { d: get(b"loca")? };
        let glyf = get(b"glyf")?;
        let mut outlines = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = if loca_long {
                (loca.u32(4 * i)? as usize, loca.u32(4 * i + 4)? as usize)
            } else {
                (
                    loca.u16(2 * i)? as usize * 2,
                    loca.u16(2 * i + 2)? as usize * 2,
                )
            };
            let g = glyf
                .get(a..b)
                .ok_or_else(|| FontError("font: glyph out of range".into()))?;
            outlines.push(parse_glyph(g)?);
        }
        let kern = match t.get(b"GPOS") {
            Some(d) => load_kern(d)?,
            None => Vec::new(),
        };
        let liga = match t.get(b"GSUB") {
            Some(d) => load_liga(d)?,
            None => HashMap::new(),
        };
        Ok(Font {
            upm,
            names,
            by_name,
            cmap,
            adv,
            cap,
            xh,
            desc,
            kern,
            liga,
            outlines,
        })
    }

    /// `_resolve_kern`: lookups accumulate; within a lookup the first subtable covering the pair wins.
    pub fn kern(&self, a: u16, b: u16) -> f64 {
        let mut total = 0.0;
        for subs in &self.kern {
            for st in subs {
                match st {
                    KernSub::F1 { cov, pairs } => {
                        if !cov.contains(&a) {
                            continue;
                        }
                        match pairs.get(&(a, b)) {
                            None => continue,
                            Some(v) => {
                                total += *v as f64;
                                break;
                            }
                        }
                    }
                    KernSub::F2 {
                        cov,
                        c1,
                        c2,
                        matrix,
                    } => {
                        if !cov.contains(&a) {
                            continue;
                        }
                        let i = *c1.get(&a).unwrap_or(&0) as usize;
                        let j = *c2.get(&b).unwrap_or(&0) as usize;
                        if i < matrix.len() && j < matrix[i].len() {
                            total += matrix[i][j] as f64;
                        }
                        break;
                    }
                }
            }
        }
        total
    }

    /// `glyphSet[g].draw(TransformPen(SVGPathPen(glyphSet, ntos), t))` → `getCommands()`.
    pub fn svg_path(&self, gid: u16, t: [f64; 6], ntos: fn(f64) -> String) -> String {
        let mut pen = SvgPen::new(ntos);
        self.draw(gid, t, &mut pen);
        pen.commands.concat()
    }

    fn draw(&self, gid: u16, t: [f64; 6], pen: &mut SvgPen) {
        match &self.outlines[gid as usize] {
            Outline::Empty => {}
            Outline::Composite(comps) => {
                for (base, ct) in comps {
                    // TransformPen.addComponent: self._transformation.transform(component transformation)
                    self.draw(*base, transform(t, *ct), pen);
                }
            }
            Outline::Simple { pts, on, ends } => {
                let tp = |p: (i32, i32)| -> (f64, f64) {
                    let (x, y) = (p.0 as f64, p.1 as f64);
                    let [xx, xy, yx, yy, dx, dy] = t;
                    (xx * x + yx * y + dx, xy * x + yy * y + dy)
                };
                let mut start = 0;
                for &end in ends {
                    let end = end + 1;
                    let contour: Vec<(i32, i32)> = pts[start..end].to_vec();
                    let flags: Vec<bool> = on[start..end].to_vec();
                    start = end;
                    if !flags.iter().any(|&f| f) {
                        // no on-curve point: qCurveTo(*offcurves, None)
                        let p: Vec<(f64, f64)> = contour.iter().map(|&q| tp(q)).collect();
                        pen.q_curve_closed(&p);
                    } else {
                        let first = flags.iter().position(|&f| f).unwrap() + 1;
                        let mut c: Vec<(i32, i32)> =
                            [&contour[first..], &contour[..first]].concat();
                        let mut f: Vec<bool> = [&flags[first..], &flags[..first]].concat();
                        pen.move_to(tp(*c.last().unwrap()));
                        while !c.is_empty() {
                            let next = f.iter().position(|&x| x).unwrap() + 1;
                            if next == 1 {
                                if c.len() > 1 {
                                    pen.line_to(tp(c[0]));
                                }
                            } else {
                                let p: Vec<(f64, f64)> = c[..next].iter().map(|&q| tp(q)).collect();
                                pen.q_curve_to(&p);
                            }
                            c.drain(..next);
                            f.drain(..next);
                        }
                    }
                    pen.close_path();
                }
            }
        }
    }

    /// `BoundsPen` over the glyph (control points included), untransformed; (0, 0, 0, 0) when empty.
    pub fn bounds(&self, gid: u16) -> (f64, f64, f64, f64) {
        let mut b: Option<(f64, f64, f64, f64)> = None;
        self.bounds_into(gid, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &mut b);
        b.unwrap_or((0.0, 0.0, 0.0, 0.0))
    }

    fn bounds_into(&self, gid: u16, t: [f64; 6], b: &mut Option<(f64, f64, f64, f64)>) {
        match &self.outlines[gid as usize] {
            Outline::Empty => {}
            Outline::Composite(comps) => {
                for (base, ct) in comps {
                    self.bounds_into(*base, transform(t, *ct), b);
                }
            }
            Outline::Simple { pts, .. } => {
                for &(x, y) in pts {
                    let [xx, xy, yx, yy, dx, dy] = t;
                    let (x, y) = (x as f64, y as f64);
                    let (px, py) = (xx * x + yx * y + dx, xy * x + yy * y + dy);
                    *b = Some(match *b {
                        None => (px, py, px, py),
                        Some((a, c, d, e)) => (a.min(px), c.min(py), d.max(px), e.max(py)),
                    });
                }
            }
        }
    }
}

/// fontTools `Transform.transform(other)` with self = `s`.
fn transform(s: [f64; 6], o: [f64; 6]) -> [f64; 6] {
    let [xx1, xy1, yx1, yy1, dx1, dy1] = o;
    let [xx2, xy2, yx2, yy2, dx2, dy2] = s;
    [
        xx1 * xx2 + xy1 * yx2,
        xx1 * xy2 + xy1 * yy2,
        yx1 * xx2 + yy1 * yx2,
        yx1 * xy2 + yy1 * yy2,
        xx2 * dx1 + yx2 * dy1 + dx2,
        xy2 * dx1 + yy2 * dy1 + dy2,
    ]
}

/// fontTools `SVGPathPen` (with `BasePen`'s quadratic decomposition).
struct SvgPen {
    commands: Vec<String>,
    last_cmd: Option<char>,
    last: Option<(f64, f64)>,
    ntos: fn(f64) -> String,
}

impl SvgPen {
    fn new(ntos: fn(f64) -> String) -> SvgPen {
        SvgPen {
            commands: Vec::new(),
            last_cmd: None,
            last: None,
            ntos,
        }
    }
    fn pt(&self, p: (f64, f64)) -> String {
        format!("{} {}", (self.ntos)(p.0), (self.ntos)(p.1))
    }
    fn move_to(&mut self, p: (f64, f64)) {
        if self.last_cmd == Some('M') {
            self.commands.pop();
        }
        self.commands.push(format!("M{}", self.pt(p)));
        self.last_cmd = Some('M');
        self.last = Some(p);
    }
    fn line_to(&mut self, p: (f64, f64)) {
        let (x, y) = p;
        let (lx, ly) = match self.last {
            Some((a, b)) => (Some(a), Some(b)),
            None => (None, None),
        };
        if Some(x) == lx && Some(y) == ly {
            return;
        }
        let (cmd, pts) = if Some(x) == lx {
            (Some('V'), (self.ntos)(y))
        } else if Some(y) == ly {
            (Some('H'), (self.ntos)(x))
        } else if self.last_cmd == Some('M') {
            (None, format!(" {}", self.pt(p)))
        } else {
            (Some('L'), self.pt(p))
        };
        let mut t = String::new();
        if let Some(c) = cmd {
            t.push(c);
            self.last_cmd = Some(c);
        }
        t.push_str(&pts);
        self.commands.push(t);
        self.last = Some(p);
    }
    fn q_one(&mut self, p1: (f64, f64), p2: (f64, f64)) {
        self.commands
            .push(format!("Q{} {}", self.pt(p1), self.pt(p2)));
        self.last_cmd = Some('Q');
        self.last = Some(p2);
    }
    /// `qCurveTo(*points)` with an on-curve end point.
    fn q_curve_to(&mut self, points: &[(f64, f64)]) {
        let n = points.len() - 1;
        if n == 0 {
            self.line_to(points[0]);
            return;
        }
        for i in 0..n - 1 {
            let (x, y) = points[i];
            let (nx, ny) = points[i + 1];
            self.q_one(points[i], (0.5 * (x + nx), 0.5 * (y + ny)));
        }
        self.q_one(points[n - 1], points[n]);
    }
    /// `qCurveTo(*offcurves, None)`: a contour with no on-curve point.
    fn q_curve_closed(&mut self, off: &[(f64, f64)]) {
        let (x, y) = off[off.len() - 1];
        let (nx, ny) = off[0];
        let implied = (0.5 * (x + nx), 0.5 * (y + ny));
        self.move_to(implied);
        let mut points = off.to_vec();
        points.push(implied);
        self.q_curve_to(&points);
    }
    fn close_path(&mut self) {
        self.commands.push("Z".into());
        self.last_cmd = Some('Z');
        self.last = None;
    }
}
