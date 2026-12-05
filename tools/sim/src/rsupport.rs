//! The random sources of vanilla 1.21.1 next to LegacyRandomSource (jrand.rs): RandomSupport (mixStafford13, upgradeSeedTo128bit(Unmixed),
//! seedFromHashOf through Guava's MD5), Xoroshiro128PlusPlus and XoroshiroRandomSource (nextInt with Lemire's bound, nextFloat, nextDouble),
//! RandomSequence (the world seed and the sequence id), BiomeManager.obfuscateSeed (Guava's sha256().hashLong(seed).asLong()) and
//! LinearCongruentialGenerator.next; `Rand` is the slice of RandomSource the loot code draws from, for both kinds of source.
//! Also the gzip wrapper of NbtIo.readCompressed (level.dat, data/*.dat), std only like the rest of the crate.
use crate::jrand::JRandom;

/// The RandomSource calls the loot tables make: nextInt(bound) and nextFloat.
pub trait Rand { fn next_int_b(&mut self, bound: i32) -> i32; fn next_float(&mut self) -> f32; }
impl Rand for JRandom {
    #[track_caller]
    fn next_int_b(&mut self, bound: i32) -> i32 { JRandom::next_int_b(self, bound) }
    #[track_caller]
    fn next_float(&mut self) -> f32 { JRandom::next_float(self) }
}

/// RandomSupport.mixStafford13.
pub fn mix_stafford13(l: i64) -> i64 {
    let mut l = l as u64;
    l = (l ^ (l >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    l = (l ^ (l >> 27)).wrapping_mul(0x94D049BB133111EB);
    (l ^ (l >> 31)) as i64
}
pub const GOLDEN_RATIO_64: i64 = -7046029254386353131;
pub const SILVER_RATIO_64: i64 = 7640891576956012809;
/// RandomSupport.Seed128bit (lo, hi).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed128(pub i64, pub i64);
impl Seed128 {
    pub fn xor(self, o: Seed128) -> Seed128 { Seed128(self.0 ^ o.0, self.1 ^ o.1) }
    pub fn mixed(self) -> Seed128 { Seed128(mix_stafford13(self.0), mix_stafford13(self.1)) }
}
/// RandomSupport.upgradeSeedTo128bitUnmixed.
pub fn upgrade_unmixed(l: i64) -> Seed128 { let m = l ^ SILVER_RATIO_64; Seed128(m, m.wrapping_add(GOLDEN_RATIO_64)) }
/// RandomSupport.seedFromHashOf: the MD5 of the UTF-8 string, its two halves big-endian (Longs.fromBytes).
pub fn seed_from_hash_of(s: &str) -> Seed128 {
    let h = md5(s.as_bytes());
    let be = |b: &[u8]| { let mut a = [0u8; 8]; a.copy_from_slice(b); i64::from_be_bytes(a) };
    Seed128(be(&h[0..8]), be(&h[8..16]))
}

/// XoroshiroRandomSource over Xoroshiro128PlusPlus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Xoro { pub lo: i64, pub hi: i64 }
impl Xoro {
    /// new Xoroshiro128PlusPlus(lo, hi): an all-zero seed becomes the two ratios.
    pub fn from_parts(lo: i64, hi: i64) -> Xoro { if (lo | hi) == 0 { Xoro { lo: GOLDEN_RATIO_64, hi: SILVER_RATIO_64 } } else { Xoro { lo, hi } } }
    pub fn from_seed128(s: Seed128) -> Xoro { Xoro::from_parts(s.0, s.1) }
    /// new XoroshiroRandomSource(long): upgradeSeedTo128bit.
    pub fn new(seed: i64) -> Xoro { Xoro::from_seed128(upgrade_unmixed(seed).mixed()) }
    pub fn next_long(&mut self) -> i64 {
        let (l, mut m) = (self.lo, self.hi);
        let n = l.wrapping_add(m).rotate_left(17).wrapping_add(l);
        m ^= l;
        self.lo = l.rotate_left(49) ^ m ^ (m << 21);
        self.hi = m.rotate_left(28);
        n
    }
    pub fn next_int(&mut self) -> i32 { self.next_long() as i32 }
    fn next_bits(&mut self, i: u32) -> i64 { ((self.next_long() as u64) >> (64 - i)) as i64 }
    pub fn next_double(&mut self) -> f64 { self.next_bits(53) as f64 * (1.110223E-16f32 as f64) }
    pub fn next_bool(&mut self) -> bool { self.next_long() & 1 != 0 }
    /// RandomSource.fork.
    pub fn fork(&mut self) -> Xoro { let a = self.next_long(); let b = self.next_long(); Xoro::from_parts(a, b) }
}
impl Rand for Xoro {
    /// XoroshiroRandomSource.nextInt(int): the unsigned 32-bit draw times the bound, redrawn below 2^32 mod bound.
    fn next_int_b(&mut self, i: i32) -> i32 {
        if i <= 0 { return 0; }
        let b = i as u64;
        let mut m = (self.next_int() as u32 as u64) * b;
        let mut n = m & 0xFFFF_FFFF;
        if n < b {
            let j = ((!i).wrapping_add(1) as u32 % i as u32) as u64;
            while n < j { m = (self.next_int() as u32 as u64) * b; n = m & 0xFFFF_FFFF; }
        }
        (m >> 32) as i32
    }
    fn next_float(&mut self) -> f32 { self.next_bits(24) as f32 * 5.9604645E-8f32 }
}

/// RandomSequence(seed, id): upgradeSeedTo128bitUnmixed(seed) xor seedFromHashOf(id), mixed.
pub fn sequence(seed: i64, id: Option<&str>) -> Xoro {
    let mut s = upgrade_unmixed(seed);
    if let Some(id) = id { s = s.xor(seed_from_hash_of(id)); }
    Xoro::from_seed128(s.mixed())
}

/// LinearCongruentialGenerator.next.
pub fn lcg_next(l: i64, m: i64) -> i64 { l.wrapping_mul(l.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)).wrapping_add(m) }
/// BiomeManager.obfuscateSeed: SHA-256 of the seed's 8 little-endian bytes, the digest's first 8 bytes little-endian (HashCode.asLong).
pub fn obfuscate_seed(l: i64) -> i64 { let h = sha256(&l.to_le_bytes()); let mut a = [0u8; 8]; a.copy_from_slice(&h[0..8]); i64::from_le_bytes(a) }

/// MD5 (RFC 1321).
pub fn md5(msg: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let mut st: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut m = msg.to_vec(); m.push(0x80);
    while m.len() % 64 != 56 { m.push(0); }
    m.extend_from_slice(&((msg.len() as u64).wrapping_mul(8)).to_le_bytes());
    for ch in m.chunks(64) {
        let w: Vec<u32> = ch.chunks(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (st[0], st[1], st[2], st[3]);
        for i in 0..64 {
            let (f, g) = match i / 16 { 0 => ((b & c) | (!b & d), i), 1 => ((d & b) | (!d & c), (5 * i + 1) % 16), 2 => (b ^ c ^ d, (3 * i + 5) % 16), _ => (c ^ (b | !d), (7 * i) % 16) };
            let t = d; d = c; c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(w[g]).rotate_left(S[i]));
            a = t;
        }
        st[0] = st[0].wrapping_add(a); st[1] = st[1].wrapping_add(b); st[2] = st[2].wrapping_add(c); st[3] = st[3].wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for i in 0..4 { out[4 * i..4 * i + 4].copy_from_slice(&st[i].to_le_bytes()); }
    out
}
/// SHA-256 (FIPS 180-4).
pub fn sha256(msg: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d,
        0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut m = msg.to_vec(); m.push(0x80);
    while m.len() % 64 != 56 { m.push(0); }
    m.extend_from_slice(&((msg.len() as u64).wrapping_mul(8)).to_be_bytes());
    for ch in m.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([ch[4 * i], ch[4 * i + 1], ch[4 * i + 2], ch[4 * i + 3]]); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 { h[i] = h[i].wrapping_add(v[i]); }
    }
    let mut out = [0u8; 32];
    for i in 0..8 { out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes()); }
    out
}

/// A gzip member's payload (RFC 1952: the header with its optional FEXTRA / FNAME / FCOMMENT / FHCRC fields, then raw deflate).
pub fn gunzip(d: &[u8]) -> Result<Vec<u8>, String> {
    if d.len() < 18 || d[0] != 0x1f || d[1] != 0x8b || d[2] != 8 { return Err("gzip: bad header".into()); }
    let flg = d[3];
    let mut p = 10usize;
    if flg & 4 != 0 { let n = *d.get(p).ok_or("gzip: short")? as usize | (*d.get(p + 1).ok_or("gzip: short")? as usize) << 8; p += 2 + n; }
    for bit in [8u8, 16] { if flg & bit != 0 { while *d.get(p).ok_or("gzip: short")? != 0 { p += 1; } p += 1; } }
    if flg & 2 != 0 { p += 2; }
    crate::inflate::inflate(d.get(p..).ok_or("gzip: short")?)
}
/// NbtIo.readCompressed of a file (level.dat, data/random_sequences.dat); None when it is missing or unreadable.
pub fn read_gz_nbt(path: &str) -> Option<crate::nbt::N> {
    let raw = std::fs::read(path).ok()?;
    let b = gunzip(&raw).ok()?;
    crate::nbt::parse(&b).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{:02x}", x)).collect() }
    /// MD5 and SHA-256 test vectors (RFC 1321, FIPS 180-2) and the hash of a loot table id (python3 hashlib).
    #[test]
    fn hashes_match_the_reference_vectors_loot9j() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
        assert_eq!(hex(&md5(b"minecraft:blocks/stone")), "77c5c643ddbe0f28ee760458118d8b9d");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&sha256(&[0u8; 64])), "f5a5fd42d16a20302798ef6ed309979b43003d2320d9f0e8ea9831a92759fb4b");
    }
    /// Xoroshiro128++ (the reference algorithm) from a 128-bit seed, mixStafford13 (SplitMix64's finaliser), Lemire's bounded nextInt.
    #[test]
    fn xoroshiro_and_seed_upgrade_loot9j() {
        // mixStafford13 is SplitMix64's mix: of 0 it is 0, of the golden ratio the first SplitMix64 output for seed 0
        assert_eq!(mix_stafford13(0), 0);
        assert_eq!(mix_stafford13(GOLDEN_RATIO_64) as u64, 0xe220a8397b1dcdaf);
        let mut x = Xoro::from_parts(1, 2);
        // reference xoroshiro128++ with s0 = 1, s1 = 2
        assert_eq!(x.next_long() as u64, 0x0006_0001);
        let mut a = Xoro::new(0);
        let mut b = Xoro::new(0);
        for _ in 0..50 { let n = a.next_int_b(10); assert!((0..10).contains(&n)); b.next_int_b(10); }
        assert_eq!(a, b);
        let f = a.next_float(); assert!((0.0..1.0).contains(&f));
        // the all-zero seed is replaced
        assert_eq!(Xoro::from_parts(0, 0), Xoro { lo: GOLDEN_RATIO_64, hi: SILVER_RATIO_64 });
    }
    /// RandomSequence: the seed xor the id's MD5 halves; a different id or seed gives another stream; the same, the same stream.
    #[test]
    fn random_sequence_per_seed_and_id_loot9j() {
        let s = seed_from_hash_of("minecraft:blocks/stone");
        assert_eq!(s.0 as u64, 0x77c5c643ddbe0f28); assert_eq!(s.1 as u64, 0xee760458118d8b9d);
        let a = sequence(42, Some("minecraft:blocks/stone"));
        assert_eq!(a, sequence(42, Some("minecraft:blocks/stone")));
        assert_ne!(a, sequence(43, Some("minecraft:blocks/stone")));
        assert_ne!(a, sequence(42, Some("minecraft:blocks/dirt")));
        let u = upgrade_unmixed(42);
        assert_eq!(a, Xoro::from_seed128(Seed128(u.0 ^ s.0, u.1 ^ s.1).mixed()));
    }
}
