//! zlib / gzip compression (RFC 1950-1952), std only (unit SV): what the saved world's region files (compression type 2, zlib) and the
//! gzip'd .dat files (NbtIo.writeCompressed) need. One fixed-Huffman block with greedy LZ77 over hash chains: not Java's Deflater
//! bytes (compressed data is not unique), but a valid stream any inflater (vanilla's InflaterInputStream, crate::inflate) reads back.
const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const WIN: usize = 32768;
const HBITS: u32 = 15;
const CHAIN: usize = 48;

struct Out { o: Vec<u8>, buf: u64, n: u32 }
impl Out {
    fn bits(&mut self, v: u32, n: u32) { self.buf |= (v as u64) << self.n; self.n += n; while self.n >= 8 { self.o.push(self.buf as u8); self.buf >>= 8; self.n -= 8; } }
    /// A Huffman code: sent most significant bit first.
    fn code(&mut self, c: u32, n: u32) { self.bits(if n == 0 { 0 } else { c.reverse_bits() >> (32 - n) }, n); }
    fn flush(&mut self) { if self.n > 0 { self.o.push(self.buf as u8); } self.buf = 0; self.n = 0; }
    /// The fixed literal/length code (RFC 1951 3.2.6).
    fn lit(&mut self, v: u32) {
        match v { 0..=143 => self.code(0x30 + v, 8), 144..=255 => self.code(0x190 + v - 144, 9), 256..=279 => self.code(v - 256, 7), _ => self.code(0xc0 + v - 280, 8) }
    }
}
/// The length of the common prefix of two equally long slices.
fn common(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut l = 0;
    while l + 8 <= n {
        let (mut x, mut y) = ([0u8; 8], [0u8; 8]);
        x.copy_from_slice(&a[l..l + 8]); y.copy_from_slice(&b[l..l + 8]);
        let z = u64::from_le_bytes(x) ^ u64::from_le_bytes(y);
        if z != 0 { return l + (z.trailing_zeros() / 8) as usize; }
        l += 8;
    }
    while l < n && a[l] == b[l] { l += 1; }
    l
}
/// Raw DEFLATE of `d`: one final fixed-Huffman block.
pub fn deflate(d: &[u8]) -> Vec<u8> {
    let mut o = Out { o: Vec::with_capacity(d.len() / 2 + 16), buf: 0, n: 0 };
    o.bits(1, 1); o.bits(1, 2);
    let mut head = vec![usize::MAX; 1 << HBITS];
    let mut prev = vec![usize::MAX; WIN];
    let hash = |i: usize| -> usize { ((d[i] as u32) << 10 ^ (d[i + 1] as u32) << 5 ^ d[i + 2] as u32).wrapping_mul(2654435761) as usize >> (32 - HBITS) & ((1 << HBITS) - 1) };
    let insert = |i: usize, head: &mut Vec<usize>, prev: &mut Vec<usize>| { if i + 2 < d.len() { let h = hash(i); prev[i % WIN] = head[h]; head[h] = i; } };
    let mut i = 0;
    while i < d.len() {
        let (mut best, mut dist) = (0usize, 0usize);
        if i + 2 < d.len() {
            let mut c = head[hash(i)];
            let mut k = 0;
            while c != usize::MAX && i - c <= WIN - 1 && k < CHAIN {
                let max = (d.len() - i).min(258);
                // unit E2: a candidate that differs at the current best length cannot beat it (zlib's check); the common prefix eight
                // bytes at a time
                if best == 0 || d[c + best] == d[i + best] {
                    let l = common(&d[c..c + max], &d[i..i + max]);
                    if l > best { best = l; dist = i - c; if l == max { break; } }
                }
                let n = prev[c % WIN]; if n == usize::MAX || n >= c { break; } c = n; k += 1;
            }
        }
        if best >= 3 {
            let li = LBASE.iter().rposition(|&b| b as usize <= best).unwrap_or(0);
            o.lit(257 + li as u32); if LEXT[li] > 0 { o.bits((best - LBASE[li] as usize) as u32, LEXT[li] as u32); }
            let di = DBASE.iter().rposition(|&b| b as usize <= dist).unwrap_or(0);
            o.code(di as u32, 5); if DEXT[di] > 0 { o.bits((dist - DBASE[di] as usize) as u32, DEXT[di] as u32); }
            for j in i..i + best { insert(j, &mut head, &mut prev); }
            i += best;
        } else { o.lit(d[i] as u32); insert(i, &mut head, &mut prev); i += 1; }
    }
    o.lit(256); o.flush();
    o.o
}
/// Adler-32 (RFC 1950).
pub fn adler32(d: &[u8]) -> u32 { let (mut a, mut b) = (1u32, 0u32); for c in d.chunks(5552) { for &x in c { a += x as u32; b += a; } a %= 65521; b %= 65521; } b << 16 | a }
/// CRC-32 (ISO 3309, gzip's).
pub fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in d { c ^= x as u32; for _ in 0..8 { c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }; } }
    !c
}
/// A zlib stream (DeflaterOutputStream: header 78 9C, the data, Adler-32 big endian).
pub fn zlib(d: &[u8]) -> Vec<u8> { let mut o = vec![0x78, 0x9c]; o.extend(deflate(d)); o.extend_from_slice(&adler32(d).to_be_bytes()); o }
/// A gzip member as GZIPOutputStream writes it (no name, no time, OS 0), then CRC-32 and the size, little endian.
pub fn gzip(d: &[u8]) -> Vec<u8> { let mut o = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0]; o.extend(deflate(d)); o.extend_from_slice(&crc32(d).to_le_bytes()); o.extend_from_slice(&(d.len() as u32).to_le_bytes()); o }

#[cfg(test)]
mod tests {
    use super::*;
    /// Streams of every shape come back through the crate's inflater; the checksums match their reference values.
    #[test]
    fn deflate_round_trips_through_inflate_svsave() {
        let mut r = 12345u64;
        let mut rnd: Vec<u8> = (0..70000).map(|_| { r ^= r << 13; r ^= r >> 7; r ^= r << 17; r as u8 }).collect();
        let rep: Vec<u8> = (0..100000).map(|i| (i % 7) as u8).collect();
        let mix: Vec<u8> = rnd.iter().zip(rep.iter()).map(|(a, b)| if a & 3 == 0 { *a } else { *b }).collect();
        rnd.truncate(70000);
        for d in [vec![], vec![1u8], b"abcabcabcabcabcabc".to_vec(), vec![0u8; 300000], rnd, rep, mix] {
            assert_eq!(crate::inflate::zlib(&zlib(&d)).expect("zlib"), d);
            assert_eq!(crate::rsupport::gunzip(&gzip(&d)).expect("gzip"), d);
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert!(zlib(&vec![0u8; 100000]).len() < 1000);
    }
}
