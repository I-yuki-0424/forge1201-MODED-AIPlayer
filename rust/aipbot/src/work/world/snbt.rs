//! Port of src/work/world/snbt.js: the text form of NBT that `/data get` prints. Numbers lose their suffix, strings unquote, compounds become
//! objects (JS key order), lists arrays. Positions and lengths count UTF-16 units as JS does.

pub const MAX_DEPTH: usize = 40;
pub const MAX_LEN: usize = 2_000_000;

/// A parsed value (a JS value).
#[derive(Clone, Debug, PartialEq)]
pub enum Snbt {
    Obj(Vec<(String, Snbt)>),
    Arr(Vec<Snbt>),
    Str(String),
    Num(f64),
    Bool(bool),
}

impl Snbt {
    pub fn get(&self, k: &str) -> Option<&Snbt> {
        match self {
            Snbt::Obj(o) => o.iter().find(|(a, _)| a == k).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct P {
    t: Vec<u16>,
    i: usize,
}

fn js_space(c: u16) -> bool {
    char::from_u32(c as u32).is_some_and(crate::work::js::is_js_space)
}

impl P {
    fn ws(&mut self) {
        while self.i < self.t.len() && js_space(self.t[self.i]) {
            self.i += 1;
        }
    }
    fn at(&self) -> Option<u16> {
        self.t.get(self.i).copied()
    }
    fn fail<T>(&self, m: &str) -> Result<T, String> {
        Err(format!("snbt: {m} at {}", self.i))
    }
    fn str(&mut self, q: u16) -> Result<String, String> {
        let mut out: Vec<u16> = Vec::new();
        self.i += 1;
        while self.i < self.t.len() && self.t[self.i] != q {
            if self.t[self.i] == b'\\' as u16 {
                self.i += 1;
            }
            match self.t.get(self.i) {
                Some(&c) => out.push(c),
                None => out.extend("undefined".encode_utf16()),
            }
            self.i += 1;
        }
        if self.at() != Some(q) {
            return self.fail("unterminated string");
        }
        self.i += 1;
        Ok(String::from_utf16_lossy(&out))
    }
    fn bare(&mut self) -> Result<String, String> {
        // /^[^\s,\]}:=\[{"']+/ over the next 256 units
        let end = (self.i + 256).min(self.t.len());
        let mut j = self.i;
        while j < end {
            let c = self.t[j];
            if js_space(c)
                || matches!(
                    char::from_u32(c as u32),
                    Some(',' | ']' | '}' | ':' | '=' | '[' | '{' | '"' | '\'')
                )
            {
                break;
            }
            j += 1;
        }
        if j == self.i {
            return self.fail("unexpected character");
        }
        let s = String::from_utf16_lossy(&self.t[self.i..j]);
        self.i = j;
        Ok(s)
    }
    fn value(&mut self, depth: usize) -> Result<Snbt, String> {
        if depth > MAX_DEPTH {
            return self.fail("too deep");
        }
        self.ws();
        let c = self.at();
        let ch = |x: char| Some(x as u16);
        if c == ch('{') {
            self.i += 1;
            let mut o: Vec<(String, Snbt)> = Vec::new();
            self.ws();
            if self.at() == ch('}') {
                self.i += 1;
                return Ok(Snbt::Obj(o));
            }
            loop {
                self.ws();
                let k = match self.at() {
                    Some(q) if q == b'"' as u16 || q == b'\'' as u16 => self.str(q)?,
                    _ => self.bare()?,
                };
                self.ws();
                if self.at() != ch(':') {
                    return self.fail("expected :");
                }
                self.i += 1;
                let v = self.value(depth + 1)?;
                match o.iter_mut().find(|(a, _)| *a == k) {
                    Some(e) => e.1 = v,
                    None => o.push((k, v)),
                }
                self.ws();
                if self.at() == ch(',') {
                    self.i += 1;
                    continue;
                }
                if self.at() == ch('}') {
                    self.i += 1;
                    let ordered = crate::work::nbtfile::js_entries(&o)
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), v.clone()))
                        .collect();
                    return Ok(Snbt::Obj(ordered));
                }
                return self.fail("expected , or }");
            }
        }
        if c == ch('[') {
            self.i += 1;
            self.ws();
            if self.t.len() >= self.i + 2
                && matches!(char::from_u32(self.t[self.i] as u32), Some('B' | 'I' | 'L'))
                && self.t[self.i + 1] == b';' as u16
            {
                self.i += 2;
            }
            let mut a = Vec::new();
            self.ws();
            if self.at() == ch(']') {
                self.i += 1;
                return Ok(Snbt::Arr(a));
            }
            loop {
                a.push(self.value(depth + 1)?);
                self.ws();
                if self.at() == ch(',') {
                    self.i += 1;
                    continue;
                }
                if self.at() == ch(']') {
                    self.i += 1;
                    return Ok(Snbt::Arr(a));
                }
                return self.fail("expected , or ]");
            }
        }
        if let Some(q) = c.filter(|q| *q == b'"' as u16 || *q == b'\'' as u16) {
            return Ok(Snbt::Str(self.str(q)?));
        }
        let w = self.bare()?;
        if w == "true" {
            return Ok(Snbt::Bool(true));
        }
        if w == "false" {
            return Ok(Snbt::Bool(false));
        }
        Ok(match number(&w) {
            Some(n) => Snbt::Num(n),
            None => Snbt::Str(w),
        })
    }
}

/// /^(-?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?)[bBsSlLfFdD]?$/ -> Number(m[1]).
fn number(w: &str) -> Option<f64> {
    let b = w.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i += 1;
    }
    let d0 = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == d0 {
        return None;
    }
    if i < b.len() && b[i] == b'.' {
        let f0 = i + 1;
        let mut j = f0;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > f0 {
            i = j;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
            j += 1;
        }
        let e0 = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > e0 {
            i = j;
        }
    }
    let num = &w[..i];
    let rest = &w[i..];
    if !(rest.is_empty() || (rest.len() == 1 && "bBsSlLfFdD".contains(rest))) {
        return None;
    }
    num.parse::<f64>().ok()
}

/// `parse(text)`.
pub fn parse(text: &str) -> Result<Snbt, String> {
    let t: Vec<u16> = text.encode_utf16().collect();
    if t.len() > MAX_LEN {
        return Err("snbt: input too long".into());
    }
    let mut p = P { t, i: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.i < p.t.len() {
        return p.fail("trailing text");
    }
    Ok(v)
}

/// `fromReply(reply)`: the SNBT part of a `data get` reply; Err with the server's message otherwise.
pub fn from_reply(reply: &str) -> Result<Snbt, String> {
    // strip ANSI colours: /\x1b\[[0-9;]*m/g
    let mut s = String::new();
    let cs: Vec<char> = reply.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\x1b' && cs.get(i + 1) == Some(&'[') {
            let mut j = i + 2;
            while j < cs.len() && (cs[j].is_ascii_digit() || cs[j] == ';') {
                j += 1;
            }
            if cs.get(j) == Some(&'m') {
                i = j + 1;
                continue;
            }
        }
        s.push(cs[i]);
        i += 1;
    }
    let t = crate::work::js::trim(&s);
    for (k, _) in t.char_indices() {
        for alt in ["entity data: ", "block data: ", "storage data: ", "data: "] {
            if t[k..].starts_with(alt) {
                return parse(&t[k + alt.len()..]);
            }
        }
    }
    Err(if t.is_empty() {
        "empty reply".into()
    } else {
        crate::build::ledger::utf16_head(t, 160)
    })
}
