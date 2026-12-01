//! JS semantics the ports keep where the JS original's result depends on them (docs/proposed/bot-rust/work-data.md section 6):
//! `Number(string)`, `String(number)`, the property order of a JS object (insertion order, a reassigned key keeps its place), `localeCompare`
//! on the ASCII names the work layer sorts, `Math.hypot`, and the FNV-1a digest the parity fixtures use.

/// A JS object of string values in insertion order (block properties, item maps): `set` keeps the place of an existing key, as `o[k] = v` does.
pub type Props = Vec<(String, String)>;

/// `o[k]` of a [`Props`].
pub fn get<'a>(p: &'a [(String, String)], k: &str) -> Option<&'a str> {
    p.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

/// `o[k] = v` of a [`Props`].
pub fn set(p: &mut Props, k: &str, v: &str) {
    match p.iter_mut().find(|(a, _)| a == k) {
        Some(e) => e.1 = v.to_string(),
        None => p.push((k.to_string(), v.to_string())),
    }
}

/// JS whitespace as `String.prototype.trim` and `Number()` strip it.
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `Number(s)` of a string: trimmed, "" is 0, decimal literals (sign, digits, fraction, exponent), `Infinity` with a sign, `0x`/`0o`/`0b` integers; anything else NaN.
pub fn number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let (neg, body) = match t.as_bytes()[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, t),
    };
    let sign = if neg { -1.0 } else { 1.0 };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    let b = body.as_bytes();
    if b.len() > 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
        if t.len() != body.len() {
            return f64::NAN; // a sign is not allowed before a radix prefix
        }
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            _ => 2,
        };
        let mut v = 0f64;
        for &c in &b[2..] {
            let Some(d) = (c as char).to_digit(radix) else {
                return f64::NAN;
            };
            v = v * radix as f64 + d as f64;
        }
        return v;
    }
    // decimal: digits [. digits] [e[+-]digits], at least one digit in the mantissa
    let mut i = 0;
    let mut mant = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        mant += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            mant += 1;
        }
    }
    if mant == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e0 {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map(|v| sign * v).unwrap_or(f64::NAN)
}

/// `Number(v || d)` of an optional property string (absent or "" give `d`).
pub fn number_or(v: Option<&str>, d: f64) -> f64 {
    match v {
        Some(s) if !s.is_empty() => number(s),
        _ => d,
    }
}

/// `String(x)` / `JSON.stringify(x)` of a finite number (and the JS spellings of the others).
pub fn num_str(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let a = x.abs();
    if (1e-7..1e21).contains(&a) {
        if x.fract() == 0.0 && a < 9.007_199_254_740_992e15 {
            return format!("{}", x as i64);
        }
        // shortest round-trip digits; Rust never uses an exponent here, JS neither inside this range
        return format!("{x}");
    }
    // exponent form: JS writes d[.ddd]e(+|-)n with the shortest digits
    let s = format!("{x:e}");
    let (m, e) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let e: i32 = e.parse().unwrap_or(0);
    format!("{m}e{}{}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// `Math.hypot` of two or three values (JS computes it without overflow; for the work layer's coordinates the plain form is exact enough to
/// compare, but the comparison of two hypots must use the same formula on both sides: callers compare hypots with hypots).
pub fn hypot2(a: f64, b: f64) -> f64 {
    a.hypot(b)
}

/// `Math.hypot(a, b, c)`.
pub fn hypot3(a: f64, b: f64, c: f64) -> f64 {
    // V8: scale by the largest magnitude, sum of squares with Kahan compensation, sqrt, rescale
    let max = a.abs().max(b.abs()).max(c.abs());
    if max.is_infinite() {
        return f64::INFINITY;
    }
    if a.is_nan() || b.is_nan() || c.is_nan() {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut comp = 0.0f64;
    for v in [a, b, c] {
        let r = v / max;
        let s = r * r - comp;
        let p = sum + s;
        comp = (p - sum) - s;
        sum = p;
    }
    sum.sqrt() * max
}

/// V8's `Math.hypot` of two values (the same algorithm as [`hypot3`]).
pub fn hypot(a: f64, b: f64) -> f64 {
    let max = a.abs().max(b.abs());
    if max.is_infinite() {
        return f64::INFINITY;
    }
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut comp = 0.0f64;
    for v in [a, b] {
        let r = v / max;
        let s = r * r - comp;
        let p = sum + s;
        comp = (p - sum) - s;
        sum = p;
    }
    sum.sqrt() * max
}

/// `a.localeCompare(b)` for the names the work layer sorts (ICU root collation). Exact for lower-case ASCII letters, digits, `_`, `-`,
/// `:`, `.`, `/`, `=` and `,` (what item, block, site and key names consist of): punctuation sorts before digits, digits before letters,
/// and the comparison is primary-strength first (case and punctuation ties broken after); other characters fall back to code points.
pub fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    // ICU root: "variable" characters (punctuation) are NOT ignored by default (alternate=non-ignorable); their primary weights order
    // _ - , : . / = before digits before letters, letters case-insensitively at the primary level, lower case first at the tertiary level.
    fn rank(c: char) -> (u32, u32) {
        match c {
            '\t'..='\r' | ' ' => (0, 0), // whitespace: the lowest variable weights
            '_' => (1, 0),
            '-' => (2, 0),
            ',' => (3, 0),
            ':' => (4, 0),
            '.' => (5, 0),
            '/' => (6, 0),
            '=' => (7, 0),
            '0'..='9' => (100 + c as u32 - '0' as u32, 0),
            'a'..='z' => (200 + c as u32 - 'a' as u32, 0),
            'A'..='Z' => (200 + c as u32 - 'A' as u32, 1),
            _ => (1000 + c as u32, 0),
        }
    }
    let (ra, rb): (Vec<_>, Vec<_>) = (a.chars().map(rank).collect(), b.chars().map(rank).collect());
    for (x, y) in ra.iter().zip(rb.iter()) {
        if x.0 != y.0 {
            return x.0.cmp(&y.0);
        }
    }
    match ra.len().cmp(&rb.len()) {
        Ordering::Equal => {}
        o => return o,
    }
    for (x, y) in ra.iter().zip(rb.iter()) {
        if x.1 != y.1 {
            return x.1.cmp(&y.1);
        }
    }
    Ordering::Equal
}

/// FNV-1a over bytes (32 bit), the digest the parity fixtures write for long outputs (scripts/bot/work_fixtures.js `fnv`).
pub fn fnv(h: u32, bytes: &[u8]) -> u32 {
    let mut h = h;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}
pub const FNV0: u32 = 0x811c_9dc5;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn number_follows_js() {
        for (s, v) in [
            ("", 0.0),
            ("  ", 0.0),
            ("1", 1.0),
            (" 12 ", 12.0),
            ("-3", -3.0),
            ("+4", 4.0),
            ("1.5", 1.5),
            (".5", 0.5),
            ("5.", 5.0),
            ("1e3", 1000.0),
            ("0x1f", 31.0),
            ("0b101", 5.0),
            ("0o17", 15.0),
            ("Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
        ] {
            assert_eq!(number(s), v, "{s:?}");
        }
        for s in [
            "abc", "1e", ".", "-0x1", "inf", "nan", "1,2", "true", "0x", "1 2",
        ] {
            assert!(number(s).is_nan(), "{s:?}");
        }
    }
    #[test]
    fn num_str_follows_js() {
        for (x, s) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (0.8, "0.8"),
            (0.5 - 0.3, "0.2"),
            (1e21, "1e+21"),
            (1.5e-7, "1.5e-7"),
            (123456.75, "123456.75"),
            (-2.0, "-2"),
        ] {
            assert_eq!(num_str(x), s);
        }
    }
    #[test]
    fn hypot_is_v8s() {
        assert_eq!(hypot(3.0, 4.0), 5.0);
        assert_eq!(hypot3(2.0, 3.0, 6.0), 7.0);
    }
}
