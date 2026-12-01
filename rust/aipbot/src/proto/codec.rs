//! Wire primitives shared by every generated protocol table: the reader (bounds-checked, never panics on input), the writer, the helpers the
//! generated code calls (bitfields, counts, mapped names). Semantics follow ProtoDef as minecraft-protocol compiles it (docs/proposed/bot-rust/proto-net.md).

use std::fmt;

/// A decode or JSON error: malformed input, never a panic. The connection closes with this as its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);
impl Error {
    pub fn new(s: impl Into<String>) -> Error {
        Error(s.into())
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<String> for Error {
    fn from(s: String) -> Error {
        Error(s)
    }
}

pub type Res<T> = Result<T, Error>;

/// Largest element count ProtoDef accepts for an array (`array size is abnormally large`).
pub const MAX_COUNT: i64 = 0xff_ffff;
/// Nesting limit of recursive named types (item in item, effect in effect): bounds the stack on hostile input.
pub const MAX_DEPTH: u32 = 64;

pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    /// position whose byte is read with its top bit cleared (topBitSetTerminatedArray), usize::MAX for none
    mask_at: usize,
    depth: u32,
}

macro_rules! be {
    ($name:ident, $t:ty, $n:expr) => {
        pub fn $name(&mut self) -> Res<$t> {
            let b = self.take($n)?;
            let mut a = [0u8; $n];
            a.copy_from_slice(b);
            if self.pos - $n == self.mask_at {
                a[0] &= 0x7f;
            }
            Ok(<$t>::from_be_bytes(a))
        }
    };
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader {
            buf,
            pos: 0,
            mask_at: usize::MAX,
            depth: 0,
        }
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
    /// Errors when bytes are left: a known packet must consume its body exactly (minecraft-protocol: "Chunk size is N but only M was read").
    pub fn finish(&self) -> Res<()> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(Error(format!(
                "packet size is {} but only {} was read",
                self.buf.len(),
                self.pos
            )))
        }
    }
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if n > self.remaining() {
            return Err(Error(format!(
                "read past end: need {n} at {} of {}",
                self.pos,
                self.buf.len()
            )));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::new("nesting too deep"));
        }
        Ok(())
    }
    pub fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    pub fn peek(&self) -> Res<u8> {
        self.buf
            .get(self.pos)
            .copied()
            .ok_or_else(|| Error::new("read past end (peek)"))
    }
    pub fn u8(&mut self) -> Res<u8> {
        let masked = self.pos == self.mask_at;
        let b = self.take(1)?[0];
        Ok(if masked { b & 0x7f } else { b })
    }
    pub fn i8(&mut self) -> Res<i8> {
        Ok(self.u8()? as i8)
    }
    pub fn bool(&mut self) -> Res<bool> {
        Ok(self.u8()? != 0)
    }
    be!(u16, u16, 2);
    be!(i16, i16, 2);
    be!(u32, u32, 4);
    be!(i32, i32, 4);
    be!(u64, u64, 8);
    be!(i64, i64, 8);
    be!(f32, f32, 4);
    be!(f64, f64, 8);
    pub fn uuid(&mut self) -> Res<u128> {
        let b = self.take(16)?;
        let mut a = [0u8; 16];
        a.copy_from_slice(b);
        Ok(u128::from_be_bytes(a))
    }
    /// Big-endian unsigned integer of `n` bytes (bitfields), n <= 8.
    pub fn uint(&mut self, n: usize) -> Res<u64> {
        let mut v = 0u64;
        for _ in 0..n {
            v = (v << 8) | self.u8()? as u64;
        }
        Ok(v)
    }
    /// VarInt: at most 5 bytes, 32-bit two's complement (as protodef's 32-bit arithmetic).
    pub fn varint(&mut self) -> Res<i32> {
        let mut v: u32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v as i32);
            }
        }
        Err(Error::new("varint too long"))
    }
    /// VarLong: at most 10 bytes, 64-bit two's complement.
    pub fn varlong(&mut self) -> Res<i64> {
        let mut v: u64 = 0;
        for i in 0..10 {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v as i64);
            }
        }
        Err(Error::new("varlong too long"))
    }
    /// A varint element count (non-negative, at most MAX_COUNT).
    pub fn count(&mut self) -> Res<usize> {
        let n = self.varint()?;
        count_of(n as i64)
    }
    pub fn bytes(&mut self, n: usize) -> Res<&'a [u8]> {
        self.take(n)
    }
    pub fn bytes_varint(&mut self) -> Res<&'a [u8]> {
        let n = self.varint()?;
        if n < 0 {
            return Err(Error(format!("negative length {n}")));
        }
        self.take(n as usize)
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.buf[self.pos..];
        self.pos = self.buf.len();
        s
    }
    /// varint-prefixed UTF-8 (invalid sequences replaced, as Node's Buffer.toString does).
    pub fn string(&mut self) -> Res<String> {
        let b = self.bytes_varint()?;
        Ok(String::from_utf8_lossy(b).into_owned())
    }
    pub fn vec<T>(&mut self, n: usize, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        // every element takes at least one byte except void ones, which the schema does not put in arrays: cap the preallocation by the input
        let mut v = Vec::with_capacity(n.min(self.remaining()).min(4096));
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }
    /// entityMetadataLoop: elements until the byte `end`.
    pub fn until_u8<T>(&mut self, end: u8, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let mut v = Vec::new();
        loop {
            if self.peek()? == end {
                self.pos += 1;
                return Ok(v);
            }
            let p = self.pos;
            v.push(f(self)?);
            if self.pos == p {
                return Err(Error::new("metadata entry of size 0"));
            }
        }
    }
    /// topBitSetTerminatedArray: each element's first byte carries "more follows" in its top bit, which is cleared before the element is read.
    pub fn top_bit_vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let mut v = Vec::new();
        loop {
            let b = self.peek()?;
            let p = self.pos;
            self.mask_at = p;
            let e = f(self);
            self.mask_at = usize::MAX;
            v.push(e?);
            if self.pos == p {
                return Err(Error::new("array element of size 0"));
            }
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
    }
    pub fn nbt(&mut self) -> Res<crate::proto::nbt::Nbt> {
        crate::proto::nbt::Nbt::read_anon(self)
    }
    pub fn opt_nbt(&mut self) -> Res<Option<crate::proto::nbt::Nbt>> {
        if self.peek()? == 0 {
            self.pos += 1;
            return Ok(None);
        }
        Ok(Some(self.nbt()?))
    }
}

/// A count from a field value or a prefix: non-negative and at most MAX_COUNT.
pub fn count_of(n: i64) -> Res<usize> {
    if !(0..=MAX_COUNT).contains(&n) {
        return Err(Error(format!("bad count {n}")));
    }
    Ok(n as usize)
}

/// Field of a bitfield of `total` bits: `size` bits starting `off` bits from the most significant end.
pub fn bits(v: u64, total: u32, off: u32, size: u32, signed: bool) -> i32 {
    let shift = total - off - size;
    let mask = if size >= 64 {
        u64::MAX
    } else {
        (1u64 << size) - 1
    };
    let x = (v >> shift) & mask;
    if signed && size < 64 && x & (1u64 << (size - 1)) != 0 {
        (x as i64 - (1i64 << size)) as i32
    } else {
        x as i32
    }
}
pub fn put_bits(total: u32, off: u32, size: u32, v: i32) -> u64 {
    let shift = total - off - size;
    let mask = if size >= 64 {
        u64::MAX
    } else {
        (1u64 << size) - 1
    };
    ((v as i64 as u64) & mask) << shift
}

pub fn map_name(id: i32, names: &'static [(i32, &'static str)]) -> Option<&'static str> {
    names.iter().find(|(i, _)| *i == id).map(|(_, n)| *n)
}

/// Writer methods on a byte vector (big-endian, as the protocol).
pub trait Wr {
    fn w_u8(&mut self, v: u8);
    fn w_i8(&mut self, v: i8);
    fn w_bool(&mut self, v: bool);
    fn w_u16(&mut self, v: u16);
    fn w_i16(&mut self, v: i16);
    fn w_u32(&mut self, v: u32);
    fn w_i32(&mut self, v: i32);
    fn w_u64(&mut self, v: u64);
    fn w_i64(&mut self, v: i64);
    fn w_f32(&mut self, v: f32);
    fn w_f64(&mut self, v: f64);
    fn uuid(&mut self, v: u128);
    fn w_varint(&mut self, v: i32);
    fn w_varlong(&mut self, v: i64);
    fn w_uint(&mut self, n: usize, v: u64);
    fn w_string(&mut self, s: &str);
    fn w_bytes_varint(&mut self, b: &[u8]);
}
impl Wr for Vec<u8> {
    fn w_u8(&mut self, v: u8) {
        self.push(v)
    }
    fn w_i8(&mut self, v: i8) {
        self.push(v as u8)
    }
    fn w_bool(&mut self, v: bool) {
        self.push(v as u8)
    }
    fn w_u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_i16(&mut self, v: i16) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_i32(&mut self, v: i32) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_u64(&mut self, v: u64) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_i64(&mut self, v: i64) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_f32(&mut self, v: f32) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_f64(&mut self, v: f64) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn uuid(&mut self, v: u128) {
        self.extend_from_slice(&v.to_be_bytes())
    }
    fn w_varint(&mut self, v: i32) {
        let mut v = v as u32;
        while v & !0x7f != 0 {
            self.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        self.push(v as u8)
    }
    fn w_varlong(&mut self, v: i64) {
        let mut v = v as u64;
        while v & !0x7f != 0 {
            self.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        self.push(v as u8)
    }
    fn w_uint(&mut self, n: usize, v: u64) {
        for i in (0..n).rev() {
            self.push((v >> (8 * i)) as u8)
        }
    }
    fn w_string(&mut self, s: &str) {
        self.w_bytes_varint(s.as_bytes())
    }
    fn w_bytes_varint(&mut self, b: &[u8]) {
        self.w_varint(b.len() as i32);
        self.extend_from_slice(b)
    }
}

pub fn varint_len(v: i32) -> usize {
    let mut v = v as u32;
    let mut n = 1;
    while v & !0x7f != 0 {
        v >>= 7;
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varints_and_bits() {
        for v in [0, 1, 127, 128, 255, 25565, 2097151, i32::MAX, -1, i32::MIN] {
            let mut w = Vec::new();
            w.w_varint(v);
            assert_eq!(w.len(), varint_len(v));
            assert_eq!(Reader::new(&w).varint(), Ok(v));
        }
        for v in [0i64, 1, -1, i64::MAX, i64::MIN, 1 << 40] {
            let mut w = Vec::new();
            w.w_varlong(v);
            assert_eq!(Reader::new(&w).varlong(), Ok(v));
        }
        assert!(Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x01])
            .varint()
            .is_err());
        assert!(Reader::new(&[0x80]).varint().is_err());
        // position x=-1, z=2, y=-3
        let p = put_bits(64, 0, 26, -1) | put_bits(64, 26, 26, 2) | put_bits(64, 52, 12, -3);
        assert_eq!(
            (
                bits(p, 64, 0, 26, true),
                bits(p, 64, 26, 26, true),
                bits(p, 64, 52, 12, true)
            ),
            (-1, 2, -3)
        );
        assert!(count_of(-1).is_err() && count_of(MAX_COUNT + 1).is_err());
    }
}
