//! Shared by tests/data_*.rs: a small JSON reader (std only) and the fixture loader. Fixtures are written by scripts/bot/data_fixtures.js.
#![allow(dead_code)]

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn keys(&self) -> Vec<&str> {
        match self {
            J::Obj(v) => v.iter().map(|(k, _)| k.as_str()).collect(),
            _ => Vec::new(),
        }
    }
    pub fn arr(&self) -> &[J] {
        match self {
            J::Arr(v) => v,
            other => panic!("not an array: {other:?}"),
        }
    }
    pub fn obj(&self) -> &[(String, J)] {
        match self {
            J::Obj(v) => v,
            other => panic!("not an object: {other:?}"),
        }
    }
    pub fn str(&self) -> &str {
        match self {
            J::Str(s) => s,
            other => panic!("not a string: {other:?}"),
        }
    }
    /// A number; the strings "inf", "-inf", "nan" stand for the non-finite values.
    pub fn f64(&self) -> f64 {
        match self {
            J::Num(n) => *n,
            J::Str(s) if s == "inf" => f64::INFINITY,
            J::Str(s) if s == "-inf" => f64::NEG_INFINITY,
            J::Str(s) if s == "nan" => f64::NAN,
            other => panic!("not a number: {other:?}"),
        }
    }
    pub fn u32(&self) -> u32 {
        let v = self.f64();
        assert!(v >= 0.0 && v.fract() == 0.0 && v < 4.3e9, "not a u32: {v}");
        v as u32
    }
    pub fn i64(&self) -> i64 {
        let v = self.f64();
        assert!(v.fract() == 0.0, "not an integer: {v}");
        v as i64
    }
    pub fn bool(&self) -> bool {
        match self {
            J::Bool(b) => *b,
            other => panic!("not a bool: {other:?}"),
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, J::Null)
    }
    pub fn strs(&self) -> Vec<&str> {
        self.arr().iter().map(|s| s.str()).collect()
    }
    pub fn u32s(&self) -> Vec<u32> {
        self.arr().iter().map(|s| s.u32()).collect()
    }
}

pub fn parse(src: &[u8]) -> J {
    let mut p = P { b: src, i: 0 };
    let v = p.value();
    p.ws();
    assert_eq!(p.i, src.len(), "trailing JSON");
    v
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) {
        self.ws();
        assert_eq!(
            self.b[self.i], c,
            "JSON: expected {} at {}",
            c as char, self.i
        );
        self.i += 1;
    }
    fn value(&mut self) -> J {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return J::Obj(v);
                }
                loop {
                    self.ws();
                    let k = self.string();
                    self.eat(b':');
                    v.push((k, self.value()));
                    self.ws();
                    match self.b[self.i] {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return J::Obj(v);
                        }
                        c => panic!("JSON: {} at {}", c as char, self.i),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return J::Arr(v);
                }
                loop {
                    v.push(self.value());
                    self.ws();
                    match self.b[self.i] {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return J::Arr(v);
                        }
                        c => panic!("JSON: {} at {}", c as char, self.i),
                    }
                }
            }
            b'"' => J::Str(self.string()),
            b't' => {
                self.i += 4;
                J::Bool(true)
            }
            b'f' => {
                self.i += 5;
                J::Bool(false)
            }
            b'n' => {
                self.i += 4;
                J::Null
            }
            _ => {
                let s = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[s..self.i]).unwrap();
                J::Num(
                    t.parse::<f64>()
                        .unwrap_or_else(|_| panic!("JSON number {t}")),
                )
            }
        }
    }
    fn string(&mut self) -> String {
        assert_eq!(self.b[self.i], b'"');
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = self.b[self.i];
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let h = std::str::from_utf8(&self.b[self.i..self.i + 4]).unwrap();
                            self.i += 4;
                            let mut cp = u32::from_str_radix(h, 16).unwrap();
                            if (0xd800..0xdc00).contains(&cp) && self.b[self.i] == b'\\' {
                                let h2 =
                                    std::str::from_utf8(&self.b[self.i + 2..self.i + 6]).unwrap();
                                let lo = u32::from_str_radix(h2, 16).unwrap();
                                self.i += 6;
                                cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).unwrap()
    }
}

pub fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The gunzipped bytes of a fixture file.
pub fn fixture(name: &str) -> Vec<u8> {
    let raw = std::fs::read(fixture_path(name)).unwrap_or_else(|e| {
        panic!("fixture {name}: {e} (generate with scripts/bot/data_fixtures.js)")
    });
    aipbot::zlib::gunzip(&raw).unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

pub fn fixture_json(name: &str) -> J {
    parse(&fixture(name))
}

/// Compare two floats by bits (NaN equal to NaN).
pub fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}

pub fn index_by<'a>(items: &'a [J], key: &str) -> HashMap<u32, &'a J> {
    items
        .iter()
        .map(|i| (i.get(key).unwrap().u32(), i))
        .collect()
}
