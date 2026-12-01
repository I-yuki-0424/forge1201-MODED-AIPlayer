//! zlib/DEFLATE for the protocol and the corpus (std only). Decoder copied from tools/sim/src/inflate.rs (after zlib's puff.c);
//! encoder writes stored blocks only (valid zlib that any inflater reads; the bot sends little).
struct Bits<'a> {
    d: &'a [u8],
    p: usize,
    buf: u32,
    cnt: u32,
}
struct Huff {
    count: [u16; 16],
    sym: Vec<u16>,
}
const MAXBITS: usize = 15;
impl<'a> Bits<'a> {
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        while self.cnt < n {
            let b = *self.d.get(self.p).ok_or("inflate: out of input")?;
            self.p += 1;
            self.buf |= (b as u32) << self.cnt;
            self.cnt += 8;
        }
        let v = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.cnt -= n;
        Ok(v)
    }
    fn decode(&mut self, h: &Huff) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAXBITS {
            code |= self.bits(1)? as i32;
            let count = h.count[len] as i32;
            if code - count < first {
                return Ok(h.sym[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("inflate: bad code".into())
    }
}
fn build(lengths: &[u8]) -> Huff {
    let mut count = [0u16; 16];
    for &l in lengths {
        count[l as usize] += 1;
    }
    let mut offs = [0u16; 16];
    for l in 1..MAXBITS {
        offs[l + 1] = offs[l] + count[l];
    }
    let mut sym = vec![0u16; lengths.len()];
    for (s, &l) in lengths.iter().enumerate() {
        if l != 0 {
            sym[offs[l as usize] as usize] = s as u16;
            offs[l as usize] += 1;
        }
    }
    Huff { count, sym }
}
const LBASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEXT: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn codes(s: &mut Bits, out: &mut Vec<u8>, lc: &Huff, dc: &Huff, max: usize) -> Result<(), String> {
    loop {
        let sym = s.decode(lc)? as usize;
        if sym < 256 {
            if out.len() >= max {
                return Err("inflate: output over limit".into());
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let sym = sym - 257;
            if sym >= 29 {
                return Err("inflate: bad length".into());
            }
            let len = LBASE[sym] as usize + s.bits(LEXT[sym] as u32)? as usize;
            let ds = s.decode(dc)? as usize;
            if ds >= 30 {
                return Err("inflate: bad distance".into());
            }
            let dist = DBASE[ds] as usize + s.bits(DEXT[ds] as u32)? as usize;
            if dist > out.len() {
                return Err("inflate: distance too far".into());
            }
            if out.len() + len > max {
                return Err("inflate: output over limit".into());
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}
/// Raw DEFLATE (RFC 1951).
pub fn inflate(d: &[u8]) -> Result<Vec<u8>, String> {
    inflate_limit(d, usize::MAX)
}

/// Raw DEFLATE with at most `max` output bytes: a stream that would produce more is an error before the memory is taken (network input).
pub fn inflate_limit(d: &[u8], max: usize) -> Result<Vec<u8>, String> {
    let mut s = Bits {
        d,
        p: 0,
        buf: 0,
        cnt: 0,
    };
    let mut out = Vec::with_capacity(d.len().saturating_mul(4).min(max));
    loop {
        let last = s.bits(1)?;
        match s.bits(2)? {
            0 => {
                s.buf = 0;
                s.cnt = 0;
                let a = s.d.get(s.p..s.p + 4).ok_or("inflate: stored header")?;
                let len = u16::from_le_bytes([a[0], a[1]]) as usize;
                if out.len() + len > max {
                    return Err("inflate: output over limit".into());
                }
                s.p += 4;
                out.extend_from_slice(s.d.get(s.p..s.p + len).ok_or("inflate: stored data")?);
                s.p += len;
            }
            1 => {
                let mut l = [0u8; 288];
                for (i, x) in l.iter_mut().enumerate() {
                    *x = if i < 144 {
                        8
                    } else if i < 256 {
                        9
                    } else if i < 280 {
                        7
                    } else {
                        8
                    };
                }
                codes(&mut s, &mut out, &build(&l), &build(&[5u8; 30]), max)?;
            }
            2 => {
                let nlen = s.bits(5)? as usize + 257;
                let ndist = s.bits(5)? as usize + 1;
                let ncode = s.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut lengths = [0u8; 320];
                for &o in ORDER.iter().take(ncode) {
                    lengths[o] = s.bits(3)? as u8;
                }
                let lencode = build(&lengths[..19]);
                let mut idx = 0;
                let mut ll = [0u8; 320];
                while idx < nlen + ndist {
                    let sym = s.decode(&lencode)?;
                    if sym < 16 {
                        ll[idx] = sym as u8;
                        idx += 1;
                    } else {
                        let (v, rep) = match sym {
                            16 => {
                                if idx == 0 {
                                    return Err("inflate: repeat".into());
                                }
                                (ll[idx - 1], 3 + s.bits(2)?)
                            }
                            17 => (0, 3 + s.bits(3)?),
                            _ => (0, 11 + s.bits(7)?),
                        };
                        if idx + rep as usize > nlen + ndist {
                            return Err("inflate: too many lengths".into());
                        }
                        for _ in 0..rep {
                            ll[idx] = v;
                            idx += 1;
                        }
                    }
                }
                codes(
                    &mut s,
                    &mut out,
                    &build(&ll[..nlen]),
                    &build(&ll[nlen..nlen + ndist]),
                    max,
                )?;
            }
            _ => return Err("inflate: bad block type".into()),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}
pub fn zlib(d: &[u8]) -> Result<Vec<u8>, String> {
    if d.len() < 2 {
        return Err("zlib: short".into());
    }
    inflate(&d[2..])
}

/// A zlib stream with at most `max` output bytes (the protocol's decompressed packets: the frame states the length).
pub fn zlib_limit(d: &[u8], max: usize) -> Result<Vec<u8>, String> {
    if d.len() < 2 {
        return Err("zlib: short".into());
    }
    inflate_limit(&d[2..], max)
}

/// zlib stream (RFC 1950) of `d` in stored (uncompressed) blocks.
pub fn zlib_stored(d: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(d.len() + 6 + 5 * (d.len() / 65535 + 1));
    o.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = d.chunks(65535).peekable();
    if chunks.peek().is_none() {
        o.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(c) = chunks.next() {
        let n = c.len() as u16;
        o.push(if chunks.peek().is_none() { 1 } else { 0 });
        o.extend_from_slice(&n.to_le_bytes());
        o.extend_from_slice(&(!n).to_le_bytes());
        o.extend_from_slice(c);
    }
    o.extend_from_slice(&adler32(d).to_be_bytes());
    o
}

/// Adler-32 (RFC 1950).
pub fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for c in d.chunks(5552) {
        for &x in c {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// A gzip file (RFC 1952, one member) decoded: header fields skipped, the deflate body inflated.
pub fn gunzip(d: &[u8]) -> Result<Vec<u8>, String> {
    if d.len() < 18 || d[0] != 0x1f || d[1] != 0x8b || d[2] != 8 {
        return Err("gzip: bad header".into());
    }
    let flg = d[3];
    let mut p = 10;
    let need = |p: usize| {
        if p <= d.len() {
            Ok(())
        } else {
            Err("gzip: short".to_string())
        }
    };
    if flg & 4 != 0 {
        need(p + 2)?;
        p += 2 + u16::from_le_bytes([d[p], d[p + 1]]) as usize;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while *d.get(p).ok_or("gzip: short")? != 0 {
                p += 1;
            }
            p += 1;
        }
    }
    if flg & 2 != 0 {
        p += 2;
    }
    need(p)?;
    inflate(&d[p..])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_round_trip() {
        for n in [0usize, 1, 65535, 65536, 200_000] {
            let d: Vec<u8> = (0..n).map(|i| (i * 7 % 251) as u8).collect();
            assert_eq!(zlib(&zlib_stored(&d)).unwrap(), d);
        }
    }
    #[test]
    fn limit_stops_before_allocating() {
        let d: Vec<u8> = vec![7; 100_000];
        let z = zlib_stored(&d);
        assert_eq!(zlib_limit(&z, 100_000).unwrap(), d);
        assert!(zlib_limit(&z, 99_999).is_err());
    }
}
