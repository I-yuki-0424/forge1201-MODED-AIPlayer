//! Minimal NBT reader (big endian), std only.
#[derive(Debug, Clone)]
pub enum N { Byte(i8), Short(i16), Int(i32), Long(i64), Float(f32), Double(f64), Bytes(Vec<i8>), Str(String), List(Vec<N>), Comp(Vec<(String, N)>), Ints(Vec<i32>), Longs(Vec<i64>) }
impl N {
    pub fn get(&self, k: &str) -> Option<&N> { if let N::Comp(v) = self { v.iter().find(|(a, _)| a == k).map(|(_, b)| b) } else { None } }
    pub fn list(&self) -> &[N] { if let N::List(v) = self { v } else { &[] } }
    pub fn str(&self) -> &str { if let N::Str(s) = self { s } else { "" } }
    pub fn int(&self) -> i64 { match self { N::Byte(x) => *x as i64, N::Short(x) => *x as i64, N::Int(x) => *x as i64, N::Long(x) => *x, _ => 0 } }
}
struct R<'a> { d: &'a [u8], p: usize }
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> { let s = self.d.get(self.p..self.p + n).ok_or("nbt: short")?; self.p += n; Ok(s) }
    fn u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    fn i16(&mut self) -> Result<i16, String> { let b = self.take(2)?; Ok(i16::from_be_bytes([b[0], b[1]])) }
    fn i32(&mut self) -> Result<i32, String> { let b = self.take(4)?; Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]])) }
    fn i64(&mut self) -> Result<i64, String> { let b = self.take(8)?; Ok(i64::from_be_bytes(b.try_into().unwrap())) }
    fn s(&mut self) -> Result<String, String> { let n = self.i16()? as u16 as usize; Ok(String::from_utf8_lossy(self.take(n)?).into_owned()) }
    fn payload(&mut self, t: u8, depth: u32) -> Result<N, String> {
        if depth > 64 { return Err("nbt: too deep".into()); }
        Ok(match t {
            1 => N::Byte(self.u8()? as i8), 2 => N::Short(self.i16()?), 3 => N::Int(self.i32()?), 4 => N::Long(self.i64()?),
            5 => N::Float(f32::from_bits(self.i32()? as u32)), 6 => N::Double(f64::from_bits(self.i64()? as u64)),
            7 => { let n = self.i32()?.max(0) as usize; N::Bytes(self.take(n)?.iter().map(|&b| b as i8).collect()) }
            8 => N::Str(self.s()?),
            9 => { let et = self.u8()?; let n = self.i32()?.max(0) as usize; let mut v = Vec::with_capacity(n.min(4096)); for _ in 0..n { v.push(self.payload(et, depth + 1)?); } N::List(v) }
            10 => { let mut v = Vec::new(); loop { let t = self.u8()?; if t == 0 { break; } let k = self.s()?; v.push((k, self.payload(t, depth + 1)?)); } N::Comp(v) }
            11 => { let n = self.i32()?.max(0) as usize; let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(self.i32()?); } N::Ints(v) }
            12 => { let n = self.i32()?.max(0) as usize; let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(self.i64()?); } N::Longs(v) }
            _ => return Err(format!("nbt: bad tag {}", t)),
        })
    }
}
/// A whole NBT file: the root compound's contents.
pub fn parse(d: &[u8]) -> Result<N, String> { let mut r = R { d, p: 0 }; let t = r.u8()?; if t != 10 { return Err("nbt: root is not a compound".into()); } r.s()?; r.payload(10, 0) }

// ---- writing (unit SV: the world saved as vanilla 1.21.1 writes it) ----
impl N {
    /// The tag id (Tag.getId).
    pub fn id(&self) -> u8 { match self { N::Byte(_) => 1, N::Short(_) => 2, N::Int(_) => 3, N::Long(_) => 4, N::Float(_) => 5, N::Double(_) => 6, N::Bytes(_) => 7, N::Str(_) => 8, N::List(_) => 9, N::Comp(_) => 10, N::Ints(_) => 11, N::Longs(_) => 12 } }
    /// CompoundTag.put: replaces the key in place, else appends.
    pub fn put(&mut self, k: &str, v: N) { if let N::Comp(c) = self { match c.iter_mut().find(|e| e.0 == k) { Some(e) => e.1 = v, None => c.push((k.to_string(), v)) } } }
    /// CompoundTag.remove.
    pub fn remove(&mut self, k: &str) -> Option<N> { if let N::Comp(c) = self { let i = c.iter().position(|e| e.0 == k)?; Some(c.remove(i).1) } else { None } }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut N> { if let N::Comp(v) = self { v.iter_mut().find(|(a, _)| a == k).map(|(_, b)| b) } else { None } }
}
/// A compound from (key, tag) pairs in order.
pub fn comp(v: Vec<(&str, N)>) -> N { N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect()) }
/// NbtUtils.createUUID: the UUID as four ints, most significant first.
pub fn uuid(u: u128) -> N { N::Ints((0..4).map(|i| (u >> (96 - 32 * i)) as u32 as i32).collect()) }
/// DataOutput.writeUTF: the length in bytes then modified UTF-8 (U+0000 as C0 80, supplementary characters as two 3-byte surrogates).
fn utf(o: &mut Vec<u8>, s: &str) {
    let mut b = Vec::with_capacity(s.len());
    for u in s.encode_utf16() {
        match u { 1..=0x7f => b.push(u as u8), 0 | 0x80..=0x7ff => { b.push(0xc0 | (u >> 6) as u8); b.push(0x80 | (u & 0x3f) as u8); } _ => { b.push(0xe0 | (u >> 12) as u8); b.push(0x80 | ((u >> 6) & 0x3f) as u8); b.push(0x80 | (u & 0x3f) as u8); } }
    }
    b.truncate(65535);
    o.extend_from_slice(&(b.len() as u16).to_be_bytes()); o.extend_from_slice(&b);
}
fn wpay(o: &mut Vec<u8>, n: &N) {
    match n {
        N::Byte(x) => o.push(*x as u8), N::Short(x) => o.extend_from_slice(&x.to_be_bytes()), N::Int(x) => o.extend_from_slice(&x.to_be_bytes()),
        N::Long(x) => o.extend_from_slice(&x.to_be_bytes()), N::Float(x) => o.extend_from_slice(&x.to_bits().to_be_bytes()), N::Double(x) => o.extend_from_slice(&x.to_bits().to_be_bytes()),
        N::Bytes(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); o.extend(v.iter().map(|&b| b as u8)); }
        N::Str(s) => utf(o, s),
        // ListTag.write: the element type (END when empty), the size, the payloads
        N::List(v) => { o.push(v.first().map_or(0, |e| e.id())); o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for e in v { wpay(o, e); } }
        N::Comp(v) => { for (k, e) in v { o.push(e.id()); utf(o, k); wpay(o, e); } o.push(0); }
        N::Ints(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for x in v { o.extend_from_slice(&x.to_be_bytes()); } }
        N::Longs(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for x in v { o.extend_from_slice(&x.to_be_bytes()); } }
    }
}
/// NbtIo.write of a root compound (the empty name): the inverse of `parse`.
pub fn write(root: &N) -> Vec<u8> { let mut o = vec![10, 0, 0]; wpay(&mut o, root); o }
/// Two trees equal as tags: compounds compared as maps (CompoundTag is a HashMap: its key order on disk is not part of the data); floats
/// and doubles bit for bit unless `eps` > 0, then within it.
pub fn same(a: &N, b: &N, eps: f64) -> bool { diff(a, b, eps, "").is_none() }
/// The path of the first difference of `same`, None when equal.
pub fn diff(a: &N, b: &N, eps: f64, at: &str) -> Option<String> {
    let num = |x: f64, y: f64| if eps > 0.0 { (x - y).abs() <= eps || (x.is_nan() && y.is_nan()) } else { x.to_bits() == y.to_bits() };
    match (a, b) {
        (N::Comp(x), N::Comp(y)) => {
            if x.len() != y.len() { let mut ka: Vec<&String> = x.iter().map(|e| &e.0).collect(); let mut kb: Vec<&String> = y.iter().map(|e| &e.0).collect(); ka.sort(); kb.sort(); return Some(format!("{}: keys {:?} vs {:?}", at, ka, kb)); }
            for (k, v) in x { match b.get(k) { Some(w) => if let Some(d) = diff(v, w, eps, &format!("{}.{}", at, k)) { return Some(d) }, None => return Some(format!("{}.{} missing", at, k)) } }
            None
        }
        (N::List(x), N::List(y)) => { if x.len() != y.len() { return Some(format!("{}: list {} vs {}", at, x.len(), y.len())); } x.iter().zip(y).enumerate().find_map(|(i, (v, w))| diff(v, w, eps, &format!("{}[{}]", at, i))) }
        (N::Float(x), N::Float(y)) => if num(*x as f64, *y as f64) { None } else { Some(format!("{}: {} vs {}", at, x, y)) },
        (N::Double(x), N::Double(y)) => if num(*x, *y) { None } else { Some(format!("{}: {} vs {}", at, x, y)) },
        (N::Str(x), N::Str(y)) => if x == y { None } else { Some(format!("{}: {:?} vs {:?}", at, x, y)) },
        (N::Bytes(x), N::Bytes(y)) => if x == y { None } else { Some(format!("{}: bytes differ", at)) },
        (N::Ints(x), N::Ints(y)) => if x == y { None } else { Some(format!("{}: {:?} vs {:?}", at, x, y)) },
        (N::Longs(x), N::Longs(y)) => if x == y { None } else { Some(format!("{}: longs differ", at)) },
        (x, y) if x.id() == y.id() && x.id() <= 4 => if x.int() == y.int() { None } else { Some(format!("{}: {} vs {}", at, x.int(), y.int())) },
        (x, y) => Some(format!("{}: tag {} vs {}", at, x.id(), y.id())),
    }
}
