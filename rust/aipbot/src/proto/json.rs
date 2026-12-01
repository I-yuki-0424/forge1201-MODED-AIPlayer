//! The crate's one JSON value and parser (std only), in minecraft-protocol's object shape: 64-bit integers as decimal strings, buffers as
//! base64, UUIDs as hyphenated hex, mapped values as their names. Used by the codec's from/to-JSON, the parity fixtures, the corpus reader
//! (`rec`, with the recorder's tags `{"$b"}`, `{"$i"}`, `{"$f"}`: [`Json::tag_bytes`], [`Json::bigint`], [`Json::float`]) and debug
//! output; not on the hot path. The parser never panics on any input; object key order is kept.

use super::codec::{Error, Res};
use std::cell::Cell;
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Json {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

static NULL: Json = Json::Null;
const MAX_JSON_DEPTH: u32 = 512;

thread_local! { static DEPTH: Cell<u32> = const { Cell::new(0) }; }
/// Guard of the recursion depth of from-JSON conversions of recursive types.
pub struct DepthGuard;
impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}
pub fn json_depth() -> Res<DepthGuard> {
    let d = DEPTH.with(|d| {
        d.set(d.get() + 1);
        d.get()
    });
    let g = DepthGuard;
    if d > super::codec::MAX_DEPTH {
        return Err(Error::new("json nesting too deep"));
    }
    Ok(g)
}

fn bad<T>(what: &str, j: &Json) -> Res<T> {
    let mut s = j.to_string();
    if s.len() > 80 {
        s.truncate(80);
    }
    Err(Error(format!("expected {what}, got {s}")))
}

macro_rules! jint {
    ($name:ident, $t:ty) => {
        pub fn $name(&self) -> Res<$t> {
            match self {
                Json::Num(x)
                    if x.fract() == 0.0 && *x >= <$t>::MIN as f64 && *x <= <$t>::MAX as f64 =>
                {
                    Ok(*x as $t)
                }
                Json::Bool(b) => Ok(*b as $t),
                // minecraft-protocol writes a missing integer field as 0 (Node coerces undefined to NaN, stored as 0)
                Json::Null => Ok(0),
                _ => bad(stringify!($t), self),
            }
        }
    };
}

impl Json {
    pub fn get(&self, k: &str) -> &Json {
        match self {
            Json::Obj(o) => o
                .iter()
                .rev()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v)
                .unwrap_or(&NULL),
            _ => &NULL,
        }
    }
    /// undefined/null in minecraft-protocol's objects
    pub fn absent(&self) -> bool {
        matches!(self, Json::Null)
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
    /// Element `i` of an array (Null when absent or not an array).
    pub fn at(&self, i: usize) -> &Json {
        match self {
            Json::Arr(v) => v.get(i).unwrap_or(&NULL),
            _ => &NULL,
        }
    }
    pub fn has(&self, k: &str) -> bool {
        matches!(self, Json::Obj(v) if v.iter().any(|(a, _)| a == k))
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    /// An integer-valued number.
    pub fn int(&self) -> Option<i64> {
        self.num()
            .filter(|n| n.fract() == 0.0 && n.abs() < 9.3e18)
            .map(|n| n as i64)
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// The elements of an array (empty when not an array).
    pub fn items(&self) -> &[Json] {
        match self {
            Json::Arr(v) => v,
            _ => &[],
        }
    }
    /// The fields of an object in file order (empty when not an object).
    pub fn obj(&self) -> &[(String, Json)] {
        match self {
            Json::Obj(v) => v,
            _ => &[],
        }
    }
    /// The corpus' `{"$b": base64}` as bytes.
    pub fn tag_bytes(&self) -> Option<Vec<u8>> {
        match self.obj() {
            [(k, Json::Str(s))] if k == "$b" => b64_decode(s).ok(),
            _ => None,
        }
    }
    /// The corpus' `{"$i": "decimal"}` (a JS BigInt) as i128.
    pub fn bigint(&self) -> Option<i128> {
        match self.obj() {
            [(k, Json::Str(s))] if k == "$i" => s.parse().ok(),
            _ => None,
        }
    }
    /// A number, or the corpus' `{"$f": "NaN" | "Infinity" | "-Infinity" | "-0"}` (negative zero since FORMAT 2; FORMAT 1 wrote it as 0).
    pub fn float(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => match self.obj() {
                [(k, Json::Str(s))] if k == "$f" => match s.as_str() {
                    "NaN" => Some(f64::NAN),
                    "Infinity" => Some(f64::INFINITY),
                    "-Infinity" => Some(f64::NEG_INFINITY),
                    "-0" => Some(-0.0),
                    _ => None,
                },
                _ => None,
            },
        }
    }
    jint!(j_u8, u8);
    jint!(j_i8, i8);
    jint!(j_u16, u16);
    jint!(j_i16, i16);
    jint!(j_u32, u32);
    jint!(j_i32, i32);
    pub fn j_varint(&self) -> Res<i32> {
        self.j_i32()
    }
    pub fn j_varlong(&self) -> Res<i64> {
        self.j_i64()
    }
    /// protodef's own [high, low] pair (SignedBigInt) as written by minecraft-protocol's callers
    fn hi_lo(&self) -> Option<u64> {
        match self {
            Json::Arr(a) if a.len() == 2 => {
                let hi = a[0]
                    .j_i32()
                    .ok()
                    .map(|x| x as u32 as u64)
                    .or_else(|| a[0].j_u32().ok().map(|x| x as u64))?;
                let lo = a[1]
                    .j_i32()
                    .ok()
                    .map(|x| x as u32 as u64)
                    .or_else(|| a[1].j_u32().ok().map(|x| x as u64))?;
                Some(hi << 32 | lo)
            }
            _ => None,
        }
    }
    pub fn j_i64(&self) -> Res<i64> {
        if let Some(v) = self.hi_lo() {
            return Ok(v as i64);
        }
        match self {
            Json::Str(s) => s.parse().map_err(|_| Error(format!("bad i64 {s}"))),
            Json::Num(x) if x.fract() == 0.0 && x.abs() < 9.3e18 => Ok(*x as i64),
            _ => bad("i64", self),
        }
    }
    pub fn j_u64(&self) -> Res<u64> {
        if let Some(v) = self.hi_lo() {
            return Ok(v);
        }
        match self {
            Json::Str(s) => s.parse().map_err(|_| Error(format!("bad u64 {s}"))),
            Json::Num(x) if x.fract() == 0.0 && *x >= 0.0 && *x < 1.8e19 => Ok(*x as u64),
            _ => bad("u64", self),
        }
    }
    pub fn j_f32(&self) -> Res<f32> {
        Ok(self.j_f64()? as f32)
    }
    pub fn j_f64(&self) -> Res<f64> {
        match self {
            Json::Num(x) => Ok(*x),
            // a missing float field is written as NaN by minecraft-protocol
            Json::Null => Ok(f64::NAN),
            _ => bad("number", self),
        }
    }
    pub fn j_bool(&self) -> Res<bool> {
        match self {
            Json::Bool(b) => Ok(*b),
            Json::Num(x) => Ok(*x != 0.0),
            Json::Null => Ok(false),
            _ => bad("bool", self),
        }
    }
    pub fn string(&self) -> Res<String> {
        match self {
            Json::Str(s) => Ok(s.clone()),
            _ => bad("string", self),
        }
    }
    pub fn uuid(&self) -> Res<u128> {
        match self {
            Json::Str(s) => {
                let h: String = s.chars().filter(|c| *c != '-').collect();
                if h.len() != 32 {
                    return bad("uuid", self);
                }
                u128::from_str_radix(&h, 16).map_err(|_| Error(format!("bad uuid {s}")))
            }
            _ => bad("uuid", self),
        }
    }
    pub fn bytes(&self) -> Res<Vec<u8>> {
        match self {
            Json::Str(s) => b64_decode(s),
            Json::Arr(a) => a.iter().map(|e| e.j_u8()).collect(),
            _ => bad("bytes", self),
        }
    }
    pub fn arr(&self) -> Res<&[Json]> {
        match self {
            Json::Arr(a) => Ok(a),
            _ => bad("array", self),
        }
    }
    /// A mapper value: its name, or the raw number for an id outside the mapping.
    pub fn mapped(&self, names: &[(i32, &str)]) -> Res<i32> {
        match self {
            Json::Str(s) => names
                .iter()
                .find(|(_, n)| n == s)
                .map(|(i, _)| *i)
                .ok_or_else(|| Error(format!("unknown mapped name {s}"))),
            _ => self.j_i32(),
        }
    }
    /// bitflags: `_value` or-ed with the named flags that are set.
    pub fn flags(&self, names: &[&str]) -> Res<i32> {
        let mut v = match self.get("_value") {
            Json::Null => 0,
            x => x.j_i32()?,
        };
        for (i, n) in names.iter().enumerate() {
            if let Json::Bool(true) = self.get(n) {
                v |= 1 << i;
            }
        }
        Ok(v)
    }

    pub fn parse(s: &str) -> Res<Json> {
        let mut p = Parser {
            s: s.as_bytes(),
            i: 0,
            depth: 0,
        };
        let v = p.value()?;
        p.ws();
        if p.i != p.s.len() {
            return Err(Error(format!("json: trailing data at {}", p.i)));
        }
        Ok(v)
    }
    fn write_to(&self, o: &mut String) {
        match self {
            Json::Null => o.push_str("null"),
            Json::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
            Json::Num(x) => {
                if !x.is_finite() {
                    o.push_str("null")
                } else if x.fract() == 0.0 && x.abs() < 1e21 {
                    let _ = write!(o, "{}", *x as i128);
                } else {
                    let _ = write!(o, "{x}");
                }
            }
            Json::Str(s) => write_str(o, s),
            Json::Arr(a) => {
                o.push('[');
                for (i, e) in a.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    e.write_to(o);
                }
                o.push(']');
            }
            Json::Obj(m) => {
                o.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    write_str(o, k);
                    o.push(':');
                    v.write_to(o);
                }
                o.push('}');
            }
        }
    }
    /// Structural equality as minecraft-protocol's objects compare: object keys in any order, absent == null, numbers by value.
    pub fn same(&self, other: &Json) -> bool {
        match (self, other) {
            (Json::Obj(a), Json::Obj(b)) => {
                let live = |m: &Vec<(String, Json)>| m.iter().filter(|(_, v)| !v.absent()).count();
                live(a) == live(b)
                    && a.iter()
                        .filter(|(_, v)| !v.absent())
                        .all(|(k, v)| v.same(other.get(k)))
            }
            (Json::Arr(a), Json::Arr(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
            }
            (Json::Num(a), Json::Num(b)) => a == b || (a.is_nan() && b.is_nan()),
            _ => self == other,
        }
    }
    /// The first difference between two values as a path, for test messages.
    pub fn diff(&self, other: &Json, path: &str) -> Option<String> {
        if self.same(other) {
            return None;
        }
        match (self, other) {
            (Json::Obj(a), Json::Obj(_)) => {
                for (k, v) in a {
                    if let Some(d) = v.diff(other.get(k), &format!("{path}.{k}")) {
                        return Some(d);
                    }
                }
                if let Json::Obj(b) = other {
                    for (k, v) in b {
                        if !v.absent() && self.get(k).absent() {
                            return Some(format!(
                                "{path}.{k}: missing here, other has {}",
                                short(v)
                            ));
                        }
                    }
                }
                Some(format!("{path}: objects differ"))
            }
            (Json::Arr(a), Json::Arr(b)) if a.len() == b.len() => {
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    if let Some(d) = x.diff(y, &format!("{path}[{i}]")) {
                        return Some(d);
                    }
                }
                None
            }
            _ => Some(format!("{path}: {} != {}", short(self), short(other))),
        }
    }
}

fn short(j: &Json) -> String {
    let mut s = j.to_string();
    if s.len() > 120 {
        s.truncate(120);
        s.push('…');
    }
    s
}

impl std::fmt::Display for Json {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::new();
        self.write_to(&mut s);
        f.write_str(&s)
    }
}

fn write_str(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: u32,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    fn err<T>(&self, m: &str) -> Res<T> {
        Err(Error(format!("json: {m} at {}", self.i)))
    }
    fn lit(&mut self, w: &str, v: Json) -> Res<Json> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            self.err("bad literal")
        }
    }
    fn value(&mut self) -> Res<Json> {
        self.ws();
        let Some(&c) = self.s.get(self.i) else {
            return self.err("eof");
        };
        match c {
            b'n' => self.lit("null", Json::Null),
            b't' => self.lit("true", Json::Bool(true)),
            b'f' => self.lit("false", Json::Bool(false)),
            b'"' => Ok(Json::Str(self.string()?)),
            b'[' | b'{' => {
                self.depth += 1;
                if self.depth > MAX_JSON_DEPTH {
                    return self.err("too deep");
                }
                self.i += 1;
                let v = if c == b'[' {
                    self.array()?
                } else {
                    self.object()?
                };
                self.depth -= 1;
                Ok(v)
            }
            _ => self.number(),
        }
    }
    fn array(&mut self) -> Res<Json> {
        let mut a = Vec::new();
        self.ws();
        if self.s.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(Json::Arr(a));
        }
        loop {
            a.push(self.value()?);
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Json::Arr(a));
                }
                _ => return self.err("expected , or ]"),
            }
        }
    }
    fn object(&mut self) -> Res<Json> {
        let mut m = Vec::new();
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(Json::Obj(m));
        }
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("expected key");
            }
            let k = self.string()?;
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return self.err("expected :");
            }
            self.i += 1;
            let v = self.value()?;
            m.push((k, v));
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Json::Obj(m));
                }
                _ => return self.err("expected , or }"),
            }
        }
    }
    fn hex4(&mut self) -> Res<u32> {
        let h = self
            .s
            .get(self.i..self.i + 4)
            .ok_or_else(|| Error::new("json: short \\u"))?;
        let h = std::str::from_utf8(h).map_err(|_| Error::new("json: bad \\u"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| Error::new("json: bad \\u"))?;
        self.i += 4;
        Ok(v)
    }
    fn string(&mut self) -> Res<String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else {
                        return self.err("bad escape");
                    };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut a = self.hex4()?;
                            // a high surrogate pairs with a following low one; a lone surrogate becomes U+FFFD
                            if (0xd800..0xdc00).contains(&a)
                                && self.s.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                let save = self.i;
                                self.i += 2;
                                let b = self.hex4()?;
                                if (0xdc00..0xe000).contains(&b) {
                                    a = 0x10000 + ((a - 0xd800) << 10) + (b - 0xdc00);
                                } else {
                                    self.i = save;
                                }
                            }
                            char::from_u32(a).unwrap_or('\u{fffd}')
                        }
                        _ => return self.err("bad escape"),
                    };
                    let mut b = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| Error::new("json: invalid utf-8"))
    }
    fn number(&mut self) -> Res<Json> {
        let st = self.i;
        while self.i < self.s.len()
            && matches!(
                self.s[self.i],
                b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
            )
        {
            self.i += 1;
        }
        let t =
            std::str::from_utf8(&self.s[st..self.i]).map_err(|_| Error::new("json: bad number"))?;
        t.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| Error(format!("json: bad number {t}")))
    }
}

// ---------- to-JSON helpers called by the generated code ----------
pub fn j_u8(v: u8) -> Json {
    Json::Num(v as f64)
}
pub fn j_i8(v: i8) -> Json {
    Json::Num(v as f64)
}
pub fn j_u16(v: u16) -> Json {
    Json::Num(v as f64)
}
pub fn j_i16(v: i16) -> Json {
    Json::Num(v as f64)
}
pub fn j_u32(v: u32) -> Json {
    Json::Num(v as f64)
}
pub fn j_i32(v: i32) -> Json {
    Json::Num(v as f64)
}
pub fn j_varint(v: i32) -> Json {
    Json::Num(v as f64)
}
/// minecraft-protocol reads a varlong as a JS number
pub fn j_varlong(v: i64) -> Json {
    Json::Num(v as f64)
}
pub fn j_i64(v: i64) -> Json {
    Json::Str(v.to_string())
}
pub fn j_u64(v: u64) -> Json {
    Json::Str(v.to_string())
}
pub fn j_f32(v: f32) -> Json {
    Json::Num(v as f64)
}
pub fn j_f64(v: f64) -> Json {
    Json::Num(v)
}
pub fn j_bool(v: bool) -> Json {
    Json::Bool(v)
}
pub fn j_u128(v: u128) -> Json {
    Json::Str(uuid_str(v))
}
pub fn j_buf(v: &[u8]) -> Json {
    Json::Str(b64_encode(v))
}
pub fn j_mapped(id: i32, names: &[(i32, &str)]) -> Json {
    match names.iter().find(|(i, _)| *i == id) {
        Some((_, n)) => Json::Str((*n).to_string()),
        None => Json::Num(id as f64),
    }
}
pub fn j_flags(v: i32, names: &[&str]) -> Json {
    let mut o = vec![("_value".to_string(), Json::Num(v as f64))];
    for (i, n) in names.iter().enumerate() {
        o.push((n.to_string(), Json::Bool(v & (1 << i) == 1 << i)));
    }
    Json::Obj(o)
}

pub fn uuid_str(v: u128) -> String {
    let h = format!("{v:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64_encode(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                o.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                o.push('=');
            }
        }
    }
    o
}
/// Standard base64, with or without padding (padding only at the end).
pub fn b64_decode(s: &str) -> Res<Vec<u8>> {
    let mut o = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut n) = (0u32, 0);
    for (i, c) in s.bytes().enumerate() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' if s.as_bytes()[i..].iter().all(|&x| x == b'=') => break,
            _ => return Err(Error::new("bad base64")),
        };
        acc = (acc << 6 | v as u32) & 0xffff;
        n += 6;
        if n >= 8 {
            n -= 8;
            o.push((acc >> n) as u8);
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let s = r#"{"a":[1,-2.5,"x\né😀",true,null],"b":{"c":"12345678901234567890"}}"#;
        let j = Json::parse(s).unwrap();
        assert_eq!(Json::parse(&j.to_string()).unwrap(), j);
        assert_eq!(j.get("a").arr().unwrap()[2].string().unwrap(), "x\né😀");
        for d in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 7, 128, 3]] {
            assert_eq!(b64_decode(&b64_encode(d)).unwrap(), d);
        }
        assert_eq!(b64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(
            uuid_str(0x0123456789abcdef0123456789abcdef),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }

    #[test]
    fn values_order_and_accessors() {
        let j = Json::parse(
            r#" {"b":1,"a":[1.5,-2e3,true,null],"s":"x\"y\u00e9\ud83d\ude00","l":"\ud800\u0041"} "#,
        )
        .unwrap_or(Json::Null);
        assert_eq!(
            j.obj().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["b", "a", "s", "l"]
        );
        assert_eq!(j.get("a").at(1).num(), Some(-2000.0));
        assert_eq!(j.get("a").items().len(), 4);
        assert_eq!(j.get("b").int(), Some(1));
        assert_eq!(j.get("a").at(2).bool(), Some(true));
        assert!(j.get("a").at(3).is_null() && j.get("zz").is_null() && j.has("s"));
        assert_eq!(j.get("s").str(), Some("x\"y\u{e9}\u{1f600}"));
        // a lone high surrogate is U+FFFD and the escape after it stays itself
        assert_eq!(j.get("l").str(), Some("\u{fffd}A"));
        assert_eq!(
            Json::parse("0.30000000000000004")
                .ok()
                .and_then(|j| j.num()),
            Some(0.1 + 0.2)
        );
    }

    #[test]
    fn corpus_tags() {
        let j = Json::parse(
            r#"[{"$b":"AQL/"},{"$i":"-9007199254740993"},{"$f":"NaN"},{"$b":"AQ=="},{"$f":"-0"},{"$f":"Infinity"}]"#,
        )
        .unwrap_or(Json::Null);
        assert_eq!(j.at(0).tag_bytes(), Some(vec![1, 2, 255]));
        assert_eq!(j.at(1).bigint(), Some(-9007199254740993));
        assert!(j.at(2).float().is_some_and(f64::is_nan));
        assert_eq!(j.at(3).tag_bytes(), Some(vec![1]));
        assert!(j
            .at(4)
            .float()
            .is_some_and(|x| x == 0.0 && x.is_sign_negative()));
        assert_eq!(j.at(5).float(), Some(f64::INFINITY));
        assert_eq!(j.at(0).float(), None);
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        for s in [
            "",
            "{",
            "[1,",
            "\"abc",
            "{\"a\" 1}",
            "{1:2}",
            "tru",
            "-",
            "\"\\u12\"",
            "\"\\ud800\\u",
            "[".repeat(2000).as_str(),
            "1 2",
        ] {
            assert!(Json::parse(s).is_err(), "{s:?}");
        }
        assert!(b64_decode("AQ=x").is_err());
        assert!(b64_decode("A!").is_err());
        assert_eq!(b64_decode("AQ==").ok(), Some(vec![1]));
    }
}
