//! NBT files (structure `.nbt`, `.litematic`, region chunks, Ender Storage data) as prismarine-nbt reads them: a named root (big-endian), gzip or plain,
//! and the JS views of a tag the ports need (`Number(tag.value)`, `String(tag.value)`, `Object.entries` of a compound in JS key order).
//! Writing: the named root with a gzip member of stored deflate blocks (valid gzip for Java and Node; not byte-equal to zlib's compressor).

use crate::proto::codec::Reader;
use crate::proto::nbt::Nbt;

/// A decode error of a file: never a panic.
pub type FileRes<T> = Result<T, String>;

/// `zlib.gunzipSync(buf, {maxOutputLength})`: one gzip member, at most `max` bytes out.
pub fn gunzip_limit(d: &[u8], max: usize) -> FileRes<Vec<u8>> {
    if d.len() < 18 || d[0] != 0x1f || d[1] != 0x8b || d[2] != 8 {
        return Err("incorrect header check".into());
    }
    let flg = d[3];
    let mut p = 10usize;
    if flg & 4 != 0 {
        let n = d.get(p..p + 2).ok_or("unexpected end of file")?;
        p += 2 + u16::from_le_bytes([n[0], n[1]]) as usize;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while *d.get(p).ok_or("unexpected end of file")? != 0 {
                p += 1;
            }
            p += 1;
        }
    }
    if flg & 2 != 0 {
        p += 2;
    }
    let body = d.get(p..).ok_or("unexpected end of file")?;
    crate::zlib::inflate_limit(body, max)
}

/// The root of a named NBT (big-endian): its name and value. Trailing bytes are ignored (prismarine's parseUncompressed).
pub fn read_named(raw: &[u8]) -> FileRes<(String, Nbt)> {
    if raw.len() < 3 {
        return Err("Read error for undefined : Missing characters in string, found size is 0 and expected size was 1".into());
    }
    let tag = raw[0];
    if tag == 0 {
        return Ok((String::new(), Nbt::End));
    }
    let n = u16::from_be_bytes([raw[1], raw[2]]) as usize;
    let name = raw
        .get(3..3 + n)
        .ok_or("nbt: root name past the end")
        .map(|b| String::from_utf8_lossy(b).into_owned())?;
    // nameless form = tag byte + payload
    let mut anon = Vec::with_capacity(raw.len() - 2 - n);
    anon.push(tag);
    anon.extend_from_slice(&raw[3 + n..]);
    let mut r = Reader::new(&anon);
    let v = Nbt::read_anon(&mut r).map_err(|e| e.0)?;
    Ok((name, v))
}

/// A file's root value: gzip when it starts with the gzip magic (inflated to at most `max` bytes), else plain.
pub fn read_file(buf: &[u8], max: usize) -> FileRes<Nbt> {
    let raw;
    let b = if buf.len() >= 2 && buf[0] == 0x1f && buf[1] == 0x8b {
        raw = gunzip_limit(buf, max)?;
        &raw[..]
    } else {
        buf
    };
    read_named(b).map(|(_, v)| v)
}

/// Is `k` an array index as JS orders object keys (a canonical decimal integer below 2^32 - 1)?
fn array_index(k: &str) -> Option<u32> {
    if k.is_empty()
        || k.len() > 10
        || (k.len() > 1 && k.starts_with('0'))
        || !k.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    k.parse::<u64>()
        .ok()
        .filter(|&v| v < 4_294_967_295)
        .map(|v| v as u32)
}

/// `Object.entries` of a list of (key, value) assignments in order: an index-like key first (ascending), then the others in the order they were
/// first assigned; a key assigned twice keeps its first place and its last value.
pub fn js_entries<'a, T>(fields: &'a [(String, T)]) -> Vec<(&'a str, &'a T)> {
    let mut idx: Vec<(u32, &'a str, &'a T)> = Vec::new();
    let mut rest: Vec<(&'a str, &'a T)> = Vec::new();
    for (k, v) in fields {
        if let Some(i) = array_index(k) {
            match idx.iter_mut().find(|e| e.0 == i) {
                Some(e) => e.2 = v,
                None => idx.push((i, k, v)),
            }
        } else {
            match rest.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1 = v,
                None => rest.push((k, v)),
            }
        }
    }
    idx.sort_by_key(|e| e.0);
    idx.into_iter()
        .map(|(_, k, v)| (k, v))
        .chain(rest)
        .collect()
}

/// `Object.entries(tag.value)` of a compound (empty for anything else that JS would iterate as an object without own keys).
pub fn entries(n: &Nbt) -> Vec<(&str, &Nbt)> {
    match n {
        Nbt::Compound(m) => js_entries(m),
        _ => Vec::new(),
    }
}

/// `Number(tag.value)` as JS computes it on prismarine-nbt's value of the tag.
pub fn js_number(n: &Nbt) -> f64 {
    match n {
        Nbt::Byte(v) => *v as f64,
        Nbt::Short(v) => *v as f64,
        Nbt::Int(v) => *v as f64,
        Nbt::Float(v) => *v as f64,
        Nbt::Double(v) => *v,
        Nbt::String(s) => super::js::number(s),
        // arrays: Number([]) = 0, Number([x]) = Number(String(x)), longer ones NaN
        Nbt::ByteArray(a) => one(a.len(), || a.first().map(|v| *v as f64)),
        Nbt::IntArray(a) => one(a.len(), || a.first().map(|v| *v as f64)),
        Nbt::LongArray(a) => one(a.len(), || None),
        // a long is [hi, lo], a list and a compound are objects
        _ => f64::NAN,
    }
}
fn one(len: usize, first: impl FnOnce() -> Option<f64>) -> f64 {
    match len {
        0 => 0.0,
        1 => first().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// `String(tag.value)`.
pub fn js_string(n: &Nbt) -> String {
    use super::js::num_str;
    match n {
        Nbt::Byte(v) => v.to_string(),
        Nbt::Short(v) => v.to_string(),
        Nbt::Int(v) => v.to_string(),
        Nbt::Float(v) => num_str(*v as f64),
        Nbt::Double(v) => num_str(*v),
        Nbt::String(s) => s.clone(),
        Nbt::Long(v) => format!("{},{}", (*v >> 32) as i32, *v as i32),
        Nbt::ByteArray(a) => a
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(","),
        Nbt::IntArray(a) => a
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(","),
        Nbt::LongArray(a) => a
            .iter()
            .map(|v| format!("{},{}", (*v >> 32) as i32, *v as i32))
            .collect::<Vec<_>>()
            .join(","),
        Nbt::End => "undefined".into(),
        Nbt::List(..) | Nbt::Compound(_) => "[object Object]".into(),
    }
}

/// `Number(v)` of a value of `nbt.simplify(tag)` (lists and arrays become JS arrays there, a long `[hi, lo]`, a compound an object).
pub fn simple_number(n: &Nbt) -> f64 {
    match n {
        Nbt::List(_, v) => match v.len() {
            0 => 0.0,
            1 => match &v[0] {
                Nbt::List(..) | Nbt::ByteArray(_) | Nbt::IntArray(_) | Nbt::LongArray(_) => {
                    simple_number(&v[0])
                }
                Nbt::Compound(_) | Nbt::Long(_) | Nbt::End => f64::NAN,
                e => js_number(e),
            },
            _ => f64::NAN,
        },
        _ => js_number(n),
    }
}

/// Is `JSON.stringify` of the simplified value "[]" or "{}" (inventory/items.js `canon` gives '' then)?
pub fn simple_is_empty(n: &Nbt) -> bool {
    match n {
        Nbt::Compound(m) => m.is_empty(),
        Nbt::List(_, v) => v.is_empty(),
        Nbt::ByteArray(a) => a.is_empty(),
        Nbt::IntArray(a) => a.is_empty(),
        Nbt::LongArray(a) => a.is_empty(),
        _ => false,
    }
}

/// Truthiness of a simplified value (a non-empty string, a non-zero number, any object or array).
pub fn simple_truthy(v: &Nbt) -> bool {
    match v {
        Nbt::String(s) => !s.is_empty(),
        Nbt::Byte(x) => *x != 0,
        Nbt::Short(x) => *x != 0,
        Nbt::Int(x) => *x != 0,
        Nbt::Float(x) => *x != 0.0 && !x.is_nan(),
        Nbt::Double(x) => *x != 0.0 && !x.is_nan(),
        Nbt::End => false,
        _ => true,
    }
}

/// The elements of a list tag (`tag.value.value`), empty for anything else.
pub fn list(n: &Nbt) -> &[Nbt] {
    match n {
        Nbt::List(_, v) => v,
        _ => &[],
    }
}

/// CRC-32 (IEEE) for the gzip trailer.
pub fn crc32(d: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    let mut c = !0u32;
    for &b in d {
        c = table[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

/// A gzip member of stored deflate blocks.
pub fn gzip_stored(d: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let z = crate::zlib::zlib_stored(d); // 2-byte zlib header + stored blocks + adler32
    out.extend_from_slice(&z[2..z.len() - 4]);
    out.extend_from_slice(&crc32(d).to_le_bytes());
    out.extend_from_slice(&(d.len() as u32).to_le_bytes());
    out
}

/// A named root (empty name) as bytes, gzip.
pub fn write_file(root: &Nbt) -> Vec<u8> {
    let mut anon = Vec::new();
    root.write(&mut anon);
    let mut raw = Vec::with_capacity(anon.len() + 2);
    raw.push(anon[0]);
    raw.extend_from_slice(&[0, 0]);
    raw.extend_from_slice(&anon[1..]);
    gzip_stored(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn js_order_of_keys() {
        let f: Vec<(String, i32)> = [("b", 1), ("2", 2), ("a", 3), ("10", 4), ("b", 5), ("01", 6)]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        let e: Vec<(&str, i32)> = js_entries(&f).into_iter().map(|(k, v)| (k, *v)).collect();
        assert_eq!(e, vec![("2", 2), ("10", 4), ("b", 5), ("a", 3), ("01", 6)]);
    }
    #[test]
    fn gzip_round_trip() {
        let root = Nbt::Compound(vec![
            ("x".into(), Nbt::Int(5)),
            ("s".into(), Nbt::String("hi".into())),
        ]);
        let f = write_file(&root);
        assert_eq!(read_file(&f, 1 << 20).unwrap(), root);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }
}
