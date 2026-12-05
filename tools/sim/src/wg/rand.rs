//! World generation random sources (unit W1): LegacyRandomSource (BitRandomSource), XoroshiroRandomSource (rsupport::Xoro), the
//! PositionalRandomFactory of each (at, fromHashOf, fromSeed), WorldgenRandom's seed setters, and Mth.getSeed.
use crate::rsupport::{seed_from_hash_of, Seed128, Xoro};

/// Mth.getSeed(x, y, z).
pub fn get_seed(i: i32, j: i32, k: i32) -> i64 {
    let mut l = (i.wrapping_mul(3129871) as i64) ^ (k as i64).wrapping_mul(116129781) ^ j as i64;
    l = l.wrapping_mul(l).wrapping_mul(42317861).wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// Java's String.hashCode over UTF-16 units.
pub fn java_hash(s: &str) -> i32 { s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) }

/// LegacyRandomSource: the 48-bit LCG (java.util.Random's).
#[derive(Clone, Debug)]
pub struct Legacy { seed: i64 }
impl Legacy {
    pub fn new(l: i64) -> Legacy { Legacy { seed: (l ^ 25214903917) & 0xFFFF_FFFF_FFFF } }
    pub fn set_seed(&mut self, l: i64) { self.seed = (l ^ 25214903917) & 0xFFFF_FFFF_FFFF; }
    /// The LCG's state (unit DT2: Level.random handed to a feature and back, grow.rs).
    pub fn state(&self) -> i64 { self.seed }
    pub fn next(&mut self, i: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(25214903917).wrapping_add(11) & 0xFFFF_FFFF_FFFF;
        (self.seed >> (48 - i)) as i32
    }
}

/// A RandomSource: Legacy or Xoroshiro, with the calls world generation makes.
#[derive(Clone, Debug)]
pub enum Rng { L(Legacy), X(Xoro), W(Box<Wr>) }
/// Unit W3a: WorldgenRandom over a XoroshiroRandomSource (the decoration random of ChunkGenerator.applyBiomeDecoration): BitRandomSource's
/// methods over next(bits) = (int)(xoroshiro.nextLong() >>> 64 - bits), LegacyRandomSource's Marsaglia gaussian, whose cached second value
/// survives setSeed (WorldgenRandom.setSeed does not call super).
#[derive(Clone, Debug)]
pub struct Wr { x: Xoro, gauss: Option<f64> }
impl Wr {
    fn next(&mut self, i: u32) -> i32 { ((self.x.next_long() as u64) >> (64 - i)) as i32 }
}
impl Rng {
    /// new WorldgenRandom(new XoroshiroRandomSource(seed)).
    pub fn worldgen(seed: i64) -> Rng { Rng::W(Box::new(Wr { x: Xoro::new(seed), gauss: None })) }
    pub fn bits(&mut self, i: u32) -> i32 { match self { Rng::L(r) => r.next(i), Rng::W(w) => w.next(i), Rng::X(x) => ((x.next_long() as u64) >> (64 - i)) as i32 } }
    /// nextGaussian (MarsagliaPolarGaussian; the cached value is kept for WorldgenRandom only).
    pub fn next_gaussian(&mut self) -> f64 {
        if let Rng::W(w) = self { if let Some(g) = w.gauss.take() { return g; } }
        let (d, e, f) = loop {
            let d = 2.0 * self.next_double() - 1.0;
            let e = 2.0 * self.next_double() - 1.0;
            let f = d * d + e * e;
            if f < 1.0 && f != 0.0 { break (d, e, f); }
        };
        let g = (-2.0 * f.ln() / f).sqrt();
        if let Rng::W(w) = self { w.gauss = Some(e * g); }
        d * g
    }
    pub fn legacy(l: i64) -> Rng { Rng::L(Legacy::new(l)) }
    pub fn xoro(l: i64) -> Rng { Rng::X(Xoro::new(l)) }
    pub fn next_int(&mut self) -> i32 { match self { Rng::L(r) => r.next(32), Rng::W(w) => w.next(32), Rng::X(x) => x.next_long() as i32 } }
    pub fn next_long(&mut self) -> i64 {
        match self { Rng::L(_) | Rng::W(_) => { let i = self.bits(32); let j = self.bits(32); ((i as i64) << 32).wrapping_add(j as i64) } Rng::X(x) => x.next_long() }
    }
    /// nextInt(bound): BitRandomSource's rejection loop, Xoroshiro's Lemire bound.
    pub fn next_int_b(&mut self, i: i32) -> i32 {
        match self {
            Rng::L(_) | Rng::W(_) => {
                if i & (i - 1) == 0 { return ((i as i64 * self.bits(31) as i64) >> 31) as i32; }
                loop { let j = self.bits(31); let k = j % i; if j - k + (i - 1) >= 0 { return k; } }
            }
            Rng::X(x) => crate::rsupport::Rand::next_int_b(x, i),
        }
    }
    pub fn next_float(&mut self) -> f32 {
        match self { Rng::L(_) | Rng::W(_) => self.bits(24) as f32 * 5.9604645E-8f32, Rng::X(x) => crate::rsupport::Rand::next_float(x) }
    }
    pub fn next_double(&mut self) -> f64 {
        match self {
            Rng::L(_) | Rng::W(_) => { let i = self.bits(26); let j = self.bits(27); (((i as i64) << 27) + j as i64) as f64 * (1.110223E-16f32 as f64) }
            Rng::X(x) => x.next_double(),
        }
    }
    pub fn next_bool(&mut self) -> bool { match self { Rng::L(_) | Rng::W(_) => self.bits(1) != 0, Rng::X(x) => x.next_bool() } }
    /// consumeCount: Legacy draws nextInt() n times, Xoroshiro nextLong() n times.
    pub fn consume(&mut self, n: i32) { for _ in 0..n { self.next_long_raw(); } }
    fn next_long_raw(&mut self) { match self { Rng::L(r) => { r.next(32); } Rng::W(w) => { w.next(32); } Rng::X(x) => { x.next_long(); } } }
    pub fn set_seed(&mut self, l: i64) { match self { Rng::L(r) => r.set_seed(l), Rng::W(w) => w.x = Xoro::new(l), Rng::X(x) => *x = Xoro::new(l) } }
    /// fork (WorldgenRandom forks its wrapped source).
    pub fn fork(&mut self) -> Rng {
        match self {
            Rng::L(_) => Rng::legacy(self.next_long()),
            Rng::X(x) => { let a = x.next_long(); let b = x.next_long(); Rng::X(Xoro::from_parts(a, b)) }
            Rng::W(w) => { let a = w.x.next_long(); let b = w.x.next_long(); Rng::X(Xoro::from_parts(a, b)) }
        }
    }
    pub fn fork_positional(&mut self) -> Pos {
        match self {
            Rng::L(_) => Pos::L(self.next_long()),
            Rng::X(x) => { let a = x.next_long(); let b = x.next_long(); Pos::X(a, b) }
            Rng::W(w) => { let a = w.x.next_long(); let b = w.x.next_long(); Pos::X(a, b) }
        }
    }
    /// WorldgenRandom.setDecorationSeed.
    pub fn set_decoration_seed(&mut self, l: i64, i: i32, j: i32) -> i64 {
        self.set_seed(l);
        let m = self.next_long() | 1;
        let n = self.next_long() | 1;
        let o = (i as i64).wrapping_mul(m).wrapping_add((j as i64).wrapping_mul(n)) ^ l;
        self.set_seed(o);
        o
    }
    /// WorldgenRandom.setFeatureSeed.
    pub fn set_feature_seed(&mut self, l: i64, i: i32, j: i32) { self.set_seed(l.wrapping_add(i as i64).wrapping_add(10000i64.wrapping_mul(j as i64))); }
    /// WorldgenRandom.setLargeFeatureSeed.
    pub fn set_large_feature_seed(&mut self, l: i64, i: i32, j: i32) {
        self.set_seed(l);
        let m = self.next_long();
        let n = self.next_long();
        self.set_seed((i as i64).wrapping_mul(m) ^ (j as i64).wrapping_mul(n) ^ l);
    }
    /// WorldgenRandom.setLargeFeatureWithSalt.
    pub fn set_large_feature_with_salt(&mut self, l: i64, i: i32, j: i32, k: i32) {
        self.set_seed((i as i64).wrapping_mul(341873128712).wrapping_add((j as i64).wrapping_mul(132897987541)).wrapping_add(l).wrapping_add(k as i64));
    }
}

/// PositionalRandomFactory: LegacyPositionalRandomFactory(seed) or XoroshiroPositionalRandomFactory(seedLo, seedHi).
#[derive(Clone, Copy, Debug)]
pub enum Pos { L(i64), X(i64, i64) }
impl Pos {
    pub fn at(&self, i: i32, j: i32, k: i32) -> Rng {
        let l = get_seed(i, j, k);
        match *self { Pos::L(s) => Rng::legacy(l ^ s), Pos::X(lo, hi) => Rng::X(Xoro::from_parts(l ^ lo, hi)) }
    }
    pub fn from_hash_of(&self, s: &str) -> Rng {
        match *self {
            Pos::L(seed) => Rng::legacy(java_hash(s) as i64 ^ seed),
            Pos::X(lo, hi) => Rng::X(Xoro::from_seed128(seed_from_hash_of(s).xor(Seed128(lo, hi)))),
        }
    }
    pub fn from_seed(&self, l: i64) -> Rng { match *self { Pos::L(_) => Rng::legacy(l), Pos::X(lo, hi) => Rng::X(Xoro::from_parts(l ^ lo, l ^ hi)) } }
}
