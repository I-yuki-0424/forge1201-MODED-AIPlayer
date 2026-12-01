//! Minimal JSON for the corpus (std only): a parser that never panics on any input, key order kept, and the corpus's
//! tagged values (`{"$b": base64}` bytes, `{"$i": "decimal"}` big integers, `{"$f": "NaN"}` non-finite numbers).

/// A JSON value. Objects keep the key order of the file (minecraft-protocol's field order).
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

static NULL: Json = Json::Null;
const MAX_DEPTH: usize = 512;

impl Json {
    /// The value of key `k` (Null when absent or not an object).
    pub fn get(&self, k: &str) -> &Json {
        match self {
            Json::Obj(v) => v
                .iter()
                .find(|(a, _)| a == k)
                .map(|(_, b)| b)
                .unwrap_or(&NULL),
            _ => &NULL,
        }
    }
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
    pub fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(v) => v,
            _ => &[],
        }
    }
    pub fn obj(&self) -> &[(String, Json)] {
        match self {
            Json::Obj(v) => v,
            _ => &[],
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
    /// `{"$b": base64}` as bytes.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match self.obj() {
            [(k, Json::Str(s))] if k == "$b" => base64(s).ok(),
            _ => None,
        }
    }
    /// `{"$i": "decimal"}` (a JS BigInt) as i128.
    pub fn bigint(&self) -> Option<i128> {
        match self.obj() {
            [(k, Json::Str(s))] if k == "$i" => s.parse().ok(),
            _ => None,
        }
    }
    /// A number, or `{"$f": "NaN" | "Infinity" | "-Infinity" | "-0"}` (negative zero since FORMAT 2; FORMAT 1 wrote it as 0).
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
}

/// Standard base64 (with or without padding) to bytes.
pub fn base64(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3 + 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for (i, c) in s.bytes().enumerate() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                if s.as_bytes()[i..].iter().all(|&x| x == b'=') {
                    break;
                }
                return Err("base64: '=' inside".into());
            }
            _ => return Err(format!("base64: bad byte {c} at {i}")),
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Parse one JSON document (the whole of `s`).
pub fn parse(s: &str) -> Result<Json, String> {
    let mut p = P {
        b: s.as_bytes(),
        i: 0,
    };
    let v = p.val(0)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("json: trailing data at {}", p.i));
    }
    Ok(v)
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.i += 1;
        }
    }
    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("json: {what} at {}", self.i))
    }
    fn val(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return self.err("too deep");
        }
        self.ws();
        match self.b.get(self.i) {
            None => self.err("unexpected end"),
            Some(b'n') => self.lit("null", Json::Null),
            Some(b't') => self.lit("true", Json::Bool(true)),
            Some(b'f') => self.lit("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(v));
                }
                loop {
                    v.push(self.val(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(v));
                        }
                        _ => return self.err("bad array"),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(v));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("expected ':'");
                    }
                    self.i += 1;
                    v.push((k, self.val(depth + 1)?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(v));
                        }
                        _ => return self.err("bad object"),
                    }
                }
            }
            Some(_) => {
                let st = self.i;
                while matches!(
                    self.b.get(self.i),
                    Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                ) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[st..self.i])
                    .ok()
                    .filter(|t| !t.is_empty())
                    .and_then(|t| t.parse::<f64>().ok())
                    .map(Json::Num)
                    .ok_or_else(|| format!("json: bad number at {st}"))
            }
        }
    }
    fn lit(&mut self, w: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            self.err("bad literal")
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.b.get(self.i..self.i + 4).ok_or("json: short \\u")?;
        let h = std::str::from_utf8(h).map_err(|e| e.to_string())?;
        let c = u32::from_str_radix(h, 16).map_err(|e| format!("json: bad \\u: {e}"))?;
        self.i += 4;
        Ok(c)
    }
    fn string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return self.err("expected string");
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or("json: unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or("json: bad escape")?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'u' => {
                            let mut c = self.hex4()?;
                            if (0xD800..0xDC00).contains(&c)
                                && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    c = 0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00);
                                } else {
                                    self.i = save;
                                }
                            }
                            let mut t = [0u8; 4];
                            out.extend_from_slice(
                                char::from_u32(c)
                                    .unwrap_or('\u{fffd}')
                                    .encode_utf8(&mut t)
                                    .as_bytes(),
                            );
                        }
                        _ => return self.err("bad escape"),
                    }
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_order() {
        let j = parse(r#" {"b":1,"a":[1.5,-2e3,true,null],"s":"x\"y\u00e9\ud83d\ude00"} "#)
            .unwrap_or(Json::Null);
        assert_eq!(
            j.obj().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["b", "a", "s"]
        );
        assert_eq!(j.get("a").at(1).num(), Some(-2000.0));
        assert_eq!(j.get("s").str(), Some("x\"y\u{e9}\u{1f600}"));
        assert_eq!(
            parse("0.30000000000000004").ok().and_then(|j| j.num()),
            Some(0.1 + 0.2)
        );
    }

    #[test]
    fn tagged() {
        let j = parse(
            r#"[{"$b":"AQL/"},{"$i":"-9007199254740993"},{"$f":"NaN"},{"$b":"AQ=="},{"$f":"-0"}]"#,
        )
        .unwrap_or(Json::Null);
        assert_eq!(j.at(0).bytes(), Some(vec![1, 2, 255]));
        assert_eq!(j.at(1).bigint(), Some(-9007199254740993));
        assert!(j.at(2).float().is_some_and(f64::is_nan));
        assert_eq!(j.at(3).bytes(), Some(vec![1]));
        assert!(j
            .at(4)
            .float()
            .is_some_and(|x| x == 0.0 && x.is_sign_negative()));
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        for s in [
            "",
            "{",
            "[1,",
            "\"abc",
            "{\"a\" 1}",
            "tru",
            "-",
            "\"\\u12\"",
            "\"\\ud800\\u",
            "[".repeat(2000).as_str(),
            "1 2",
        ] {
            assert!(parse(s).is_err(), "{s:?}");
        }
        assert!(base64("AQ=x").is_err());
    }
}
