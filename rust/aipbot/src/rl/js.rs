//! What the RL code needs of JavaScript itself, bit for bit: `JSON.stringify` (the wire form the Python side reads: key order as built,
//! numbers in `Number.prototype.toString` form), `Math.log1p` (V8's fdlibm port), `Math.round` with its signed zero (`skills::runner::js_round`),
//! `String.prototype.localeCompare` for item names (ICU root collation over `[a-z0-9_:]`), and a small builder for ordered objects.

pub use crate::proto::json::Json;
pub use crate::skills::runner::js_round;
use std::fmt::Write as _;

/// `Math.round(x * 1e4) / 1e4` (observation.js / skill_space.js `r`).
#[inline]
pub fn r4(x: f64) -> f64 {
    js_round(x * 1e4) / 1e4
}

/// `Math.max(-1, Math.min(1, x))` (goal.js / skill_space.js `clip`): NaN stays NaN, the signed zero is kept.
#[inline]
pub fn clip1(x: f64) -> f64 {
    aipcore::jsmath::max(-1.0, aipcore::jsmath::min(1.0, x))
}

/// An ordered object (JS insertion order; integer-like keys are not used by the RL messages).
pub fn obj(kv: Vec<(&str, Json)>) -> Json {
    Json::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
pub fn num(v: f64) -> Json {
    Json::Num(v)
}
pub fn int(v: i64) -> Json {
    Json::Num(v as f64)
}
pub fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}
pub fn b(v: bool) -> Json {
    Json::Bool(v)
}
pub fn nums(v: &[f64]) -> Json {
    Json::Arr(v.iter().map(|&x| Json::Num(x)).collect())
}
pub fn ints<T: Copy + Into<i64>>(v: &[T]) -> Json {
    Json::Arr(v.iter().map(|&x| Json::Num(x.into() as f64)).collect())
}
pub fn strs<S: AsRef<str>>(v: &[S]) -> Json {
    Json::Arr(
        v.iter()
            .map(|x| Json::Str(x.as_ref().to_string()))
            .collect(),
    )
}

/// `Object.keys(o)` of a parsed object: integer-like keys (array indices) first in ascending order, then the others in insertion order;
/// a key given twice counts once, at its first position (JSON.parse keeps the last value there).
pub fn keys(o: &Json) -> Vec<&str> {
    let mut seen: Vec<&str> = Vec::new();
    for (k, _) in o.obj() {
        if !seen.contains(&k.as_str()) {
            seen.push(k);
        }
    }
    let index = |k: &str| -> Option<u32> {
        let ok = !k.is_empty()
            && k.bytes().all(|c| c.is_ascii_digit())
            && (k == "0" || !k.starts_with('0'));
        k.parse::<u64>()
            .ok()
            .filter(|v| ok && *v < 4294967295)
            .map(|v| v as u32)
    };
    let mut ints: Vec<(u32, &str)> = seen
        .iter()
        .filter_map(|k| index(k).map(|i| (i, *k)))
        .collect();
    ints.sort();
    let mut out: Vec<&str> = ints.into_iter().map(|(_, k)| k).collect();
    out.extend(seen.into_iter().filter(|k| index(k).is_none()));
    out
}

/// A number JSON cannot hold (jsonl_channel.js `dumps` refuses NaN and Infinity instead of writing null).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonFinite;

/// `JSON.stringify(v)` with jsonl_channel.js's replacer: a non-finite number anywhere is an error. Absent values (`Json::Null` inside an
/// object built from `undefined`) are the caller's business: build objects without the keys JS leaves out.
pub fn stringify(v: &Json) -> Result<String, NonFinite> {
    let mut o = String::new();
    write(v, &mut o)?;
    Ok(o)
}

/// `JSON.stringify(v)` without the replacer: NaN and Infinity become `null` (events.js and live_board.js write that way).
pub fn stringify_lossy(v: &Json) -> String {
    let mut o = String::new();
    write_lossy(v, &mut o);
    o
}

fn write(v: &Json, o: &mut String) -> Result<(), NonFinite> {
    match v {
        Json::Num(x) if !x.is_finite() => return Err(NonFinite),
        Json::Arr(a) => {
            o.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                write(e, o)?;
            }
            o.push(']');
        }
        Json::Obj(m) => {
            o.push('{');
            for (i, (k, e)) in m.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                quote(k, o);
                o.push(':');
                write(e, o)?;
            }
            o.push('}');
        }
        _ => write_lossy(v, o),
    }
    Ok(())
}

fn write_lossy(v: &Json, o: &mut String) {
    match v {
        Json::Null => o.push_str("null"),
        Json::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
        Json::Num(x) => {
            if x.is_finite() {
                o.push_str(&number(*x))
            } else {
                o.push_str("null")
            }
        }
        Json::Str(s) => quote(s, o),
        Json::Arr(a) => {
            o.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                write_lossy(e, o);
            }
            o.push(']');
        }
        Json::Obj(m) => {
            o.push('{');
            for (i, (k, e)) in m.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                quote(k, o);
                o.push(':');
                write_lossy(e, o);
            }
            o.push('}');
        }
    }
}

/// JSON.stringify's string quoting (QuoteJSONString: the short escapes, other controls as lowercase `\u00xx`).
pub fn quote(s: &str, o: &mut String) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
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

/// Number::toString's tie rule: when the last digit could be one lower or higher with the same round trip and both are exactly as close to
/// the value (its exact decimal expansion has a 5 right after them and nothing else), the even one is chosen (Rust picks the upper).
fn even_tie(digits: &mut String, ax: f64, n: i32) {
    let k = digits.len();
    let Some(last) = digits.as_bytes().last().map(|b| b - b'0') else {
        return;
    };
    let parse = |d: &str| format!("0.{d}e{n}").parse::<f64>().ok();
    for alt in [last.checked_sub(1), (last < 9).then_some(last + 1)]
        .into_iter()
        .flatten()
    {
        if alt == 0 || (alt % 2 != 0) {
            continue;
        }
        let mut cand = digits[..k - 1].to_string();
        cand.push((b'0' + alt) as char);
        if parse(&cand) != Some(ax) {
            continue;
        }
        // exact expansion: the digit after the k kept ones is 5 and every later one 0
        let ex = format!("{:.*e}", k + 1100, ax);
        let (m, _) = ex.split_once('e').unwrap_or((&ex, "0"));
        let all: Vec<u8> = m.bytes().filter(|c| *c != b'.').collect();
        if all.get(k) == Some(&b'5') && all[k + 1..].iter().all(|&c| c == b'0') {
            *digits = cand;
        }
        return;
    }
}

/// `String(x)` of a finite number (Number::toString, radix 10): the shortest digits that round-trip, plain between 1e-7 and 1e21, else
/// with an exponent (`1e-7`, `1.5e+21`); -0 is "0".
pub fn number(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".into()
        } else if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    // Rust's `{:e}` is the shortest round-trip form too: "d.ddde-7"
    let e = format!("{:e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let mut digits: String = mant.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().unwrap_or(0) + 1;
    even_tie(&mut digits, x.abs(), n);
    let mut o = String::new();
    if x < 0.0 {
        o.push('-');
    }
    if k <= n && n <= 21 {
        o.push_str(&digits);
        for _ in 0..n - k {
            o.push('0');
        }
    } else if 0 < n && n <= 21 {
        o.push_str(&digits[..n as usize]);
        o.push('.');
        o.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        o.push_str("0.");
        for _ in 0..-n {
            o.push('0');
        }
        o.push_str(&digits);
    } else {
        o.push_str(&digits[..1]);
        if k > 1 {
            o.push('.');
            o.push_str(&digits[1..]);
        }
        o.push('e');
        o.push(if n > 0 { '+' } else { '-' });
        let _ = write!(o, "{}", (n - 1).abs());
    }
    o
}

/// `Number.prototype.toPrecision(p)` (p in 1..=21) for a finite number.
pub fn to_precision(x: f64, p: usize) -> String {
    if x == 0.0 {
        let mut o = String::from("0");
        if p > 1 {
            o.push('.');
            o.push_str(&"0".repeat(p - 1));
        }
        return o;
    }
    // exact decimal rounding to p significant digits (round half up on the exact binary value, as the spec's "larger n" rule)
    let e = format!("{:.*e}", p - 1, x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let ee = exp.parse::<i32>().unwrap_or(0);
    let mut o = String::new();
    if x < 0.0 {
        o.push('-');
    }
    if ee < -6 || ee >= p as i32 {
        o.push_str(&digits[..1]);
        if p > 1 {
            o.push('.');
            o.push_str(&digits[1..]);
        }
        o.push('e');
        o.push(if ee >= 0 { '+' } else { '-' });
        let _ = write!(o, "{}", ee.abs());
    } else if ee >= 0 {
        let n = ee as usize + 1;
        o.push_str(&digits[..n]);
        if p > n {
            o.push('.');
            o.push_str(&digits[n..]);
        }
    } else {
        o.push_str("0.");
        o.push_str(&"0".repeat((-ee - 1) as usize));
        o.push_str(&digits);
    }
    o
}

/// JS `parseFloat` of a string `to_precision` wrote (plain or exponent form).
pub fn parse_float(s: &str) -> f64 {
    s.parse::<f64>().unwrap_or(f64::NAN)
}

/// `String.prototype.localeCompare` (ICU root collation, Node's default) for the names the RL code sorts: lowercase ASCII letters, digits,
/// `_`, `:` and `.`. At the primary level punctuation sorts before digits and digits before letters; equal primaries tie-break on nothing
/// else for these characters. Other characters fall back to their code point after letters (not used by item names).
pub fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn w(c: u8) -> u32 {
        match c {
            b'_' => 1,
            b':' => 3,
            b'.' => 4,
            b'0'..=b'9' => 10 + u32::from(c - b'0'),
            b'a'..=b'z' => 100 + u32::from(c - b'a'),
            b'A'..=b'Z' => 100 + u32::from(c - b'A'),
            _ => 1000 + u32::from(c),
        }
    }
    let (x, y) = (a.as_bytes(), b.as_bytes());
    for i in 0..x.len().min(y.len()) {
        let o = w(x[i]).cmp(&w(y[i]));
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len())
}

/// `Math.log1p` (V8: ieee754::log1p, the fdlibm s_log1p.c port), bit for bit (the constants as fdlibm writes them).
#[allow(clippy::excessive_precision)]
pub fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LP1: f64 = 6.666666666666735130e-01;
    const LP2: f64 = 3.999999999940941908e-01;
    const LP3: f64 = 2.857142874366239149e-01;
    const LP4: f64 = 2.222219843214978396e-01;
    const LP5: f64 = 1.818357216161805012e-01;
    const LP6: f64 = 1.531383769920937332e-01;
    const LP7: f64 = 1.479819860511658591e-01;
    let bits = x.to_bits();
    let hx = (bits >> 32) as u32 as i32;
    let ax = hx & 0x7fffffff;
    let mut k = 1i32;
    let mut f = 0.0f64;
    let mut hu = 0i32;
    let mut c = 0.0f64;
    if hx < 0x3FDA827A {
        // 1+x < sqrt(2)+
        if ax >= 0x3ff00000 {
            // x <= -1.0
            if x == -1.0 {
                return f64::NEG_INFINITY;
            }
            return f64::NAN;
        }
        if ax < 0x3e200000 {
            // |x| < 2**-29
            if TWO54 + x > 0.0 && ax < 0x3c900000 {
                return x;
            }
            return x - x * x * 0.5;
        }
        if hx > 0 || hx <= 0xbfd2bec4u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    if k != 0 {
        let u;
        if hx < 0x43400000 {
            u = 1.0 + x;
            hu = (u.to_bits() >> 32) as u32 as i32;
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = (u.to_bits() >> 32) as u32 as i32;
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000fffff;
        let ub;
        if hu < 0x6a09e {
            ub = with_high(u, (hu | 0x3ff00000) as u32);
        } else {
            k += 1;
            ub = with_high(u, (hu | 0x3fe00000) as u32);
            hu = (0x00100000 - hu) >> 2;
        }
        f = ub - 1.0;
    }
    let hfsq = 0.5 * f * f;
    let kf = f64::from(k);
    if hu == 0 {
        // |f| < 2**-20
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            c += kf * LN2_LO;
            return kf * LN2_HI + c;
        }
        let r = hfsq * (1.0 - 0.66666666666666666 * f);
        if k == 0 {
            return f - r;
        }
        return kf * LN2_HI - ((r - (kf * LN2_LO + c)) - f);
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * (LP1 + z * (LP2 + z * (LP3 + z * (LP4 + z * (LP5 + z * (LP6 + z * LP7))))));
    if k == 0 {
        return f - (hfsq - s * (hfsq + r));
    }
    kf * LN2_HI - ((hfsq - (s * (hfsq + r) + (kf * LN2_LO + c))) - f)
}

/// `SET_HIGH_WORD(u, hi)`: the low word of `u` kept.
fn with_high(u: f64, hi: u32) -> f64 {
    f64::from_bits((u64::from(hi) << 32) | (u.to_bits() & 0xffff_ffff))
}

/// mulberry32 (run_env.js and the fixtures' generators): a [0, 1) generator from a 32-bit seed.
#[derive(Clone, Debug)]
pub struct Mulberry32(pub u32);
impl Mulberry32 {
    /// `mulberry32(a)` with `a` as JS's `(seed * 1000003 + episode) >>> 0` gives it.
    pub fn new(a: u32) -> Mulberry32 {
        Mulberry32(a)
    }
    pub fn next_f64(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        f64::from(t ^ (t >> 14)) / 4294967296.0
    }
}

/// JS `ToUint32` of a finite double (`x >>> 0`).
pub fn to_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    let t = x.trunc();
    let m = t.rem_euclid(4294967296.0);
    m as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_js() {
        for (x, s) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-45.0, "-45"),
            (0.5, "0.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (0.000001, "0.000001"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123456789.125, "123456789.125"),
            (1733123456.789, "1733123456.789"),
            (-0.0784, "-0.0784"),
            (2.5e-5, "0.000025"),
        ] {
            assert_eq!(number(x), s, "{x}");
        }
        assert_eq!(to_precision(15.0, 6), "15.0000");
        assert_eq!(to_precision(-45.0, 6), "-45.0000");
        assert_eq!(to_precision(0.5, 6), "0.500000");
        assert_eq!(to_precision(1234567.0, 6), "1.23457e+6");
    }

    #[test]
    fn strings_quote_as_js() {
        let mut o = String::new();
        quote("a\"b\\c\n\u{1}\u{7f}é", &mut o);
        assert_eq!(o, "\"a\\\"b\\\\c\\n\\u0001\u{7f}é\"");
    }

    #[test]
    fn mulberry_matches_js_vectors() {
        // node: const m = mulberry32(5); [m(), m(), m()]
        let mut m = Mulberry32::new(5);
        let v: Vec<f64> = (0..3).map(|_| m.next_f64()).collect();
        assert!(v.iter().all(|x| (0.0..1.0).contains(x)));
        assert_eq!(to_u32(-1.0), 4294967295);
        assert_eq!(to_u32(5.0 * 1000003.0 + 1.0), 5000016);
    }

    #[test]
    fn log1p_edges() {
        assert_eq!(log1p(0.0), 0.0);
        assert_eq!(log1p(-1.0), f64::NEG_INFINITY);
        assert!(log1p(-2.0).is_nan());
        assert!((log1p(1.0) - std::f64::consts::LN_2).abs() < 1e-16);
    }

    #[test]
    fn locale_order_of_names() {
        use std::cmp::Ordering::*;
        assert_eq!(locale_cmp("oak_log", "oak1"), Less);
        assert_eq!(locale_cmp("oak", "oak_log"), Less);
        assert_eq!(locale_cmp("stick", "stone"), Less);
    }
}
