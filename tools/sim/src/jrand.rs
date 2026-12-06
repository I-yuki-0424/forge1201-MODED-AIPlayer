//! Java's random numbers as Minecraft 1.21.1 draws them: LegacyRandomSource (the 48-bit LCG of java.util.Random) with BitRandomSource's
//! defaults (nextInt with its rejection loop, nextLong, nextBoolean, nextFloat, nextDouble with the float multiplier), MarsagliaPolarGaussian
//! for nextGaussian, the RandomSource defaults (nextIntBetweenInclusive, nextInt(origin, bound), triangle), ThreadSafeLegacyRandomSource
//! (the same sequence), Mth's helpers (nextInt, the sine table, frac) and Util.shuffle.
//!
//! A real server's seeds cannot be matched (Level.random is seeded from the clock), so a stream here is not the server's stream; what matches
//! is every draw: the same call, in the same place, in the same order, so distributions and correlations are vanilla's.

const MULT: i64 = 0x5DEECE66D;
const MASK: i64 = (1 << 48) - 1;

/// LegacyRandomSource / ThreadSafeLegacyRandomSource (one sequence; the thread-safe one only differs in its compare-and-set loop).
#[derive(Clone, Debug)]
pub struct JRandom { seed: i64, gauss: Option<f64>, tr: bool, alt: Option<(Box<crate::wg::rand::Rng>, Option<f64>)> }

// ---- the differential test's draw trace (serve/dt.rs, DT_TRACE; off by default): every next(bits) of a traced random with its caller ----
thread_local! { static TRACE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) }; }
static TRACING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Appends a line to the trace (a tick or command marker, a getBlockRandomPos position).
pub fn trace_line(l: String) { if TRACING.load(std::sync::atomic::Ordering::Relaxed) { TRACE.with(|t| t.borrow_mut().push(l)); } }
/// Switches the trace on or off and returns what it holds.
/// Unit DT10 (DT_TRACE_MOB): the next entity random made from the mob counter (Ents::rng) is traced instead of Level.random.
static TRACE_NEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn trace_next(on: bool) { TRACE_NEXT.store(on, std::sync::atomic::Ordering::Relaxed); }
pub fn trace_next_take() -> bool { TRACE_NEXT.swap(false, std::sync::atomic::Ordering::Relaxed) }
pub fn trace_take(on: bool) -> Vec<String> { TRACING.store(on, std::sync::atomic::Ordering::Relaxed); TRACE.with(|t| std::mem::take(&mut *t.borrow_mut())) }

impl JRandom {
    /// LegacyRandomSource(seed).
    pub fn new(seed: i64) -> JRandom { let mut r = JRandom { seed: 0, gauss: None, tr: false, alt: None }; r.set_seed(seed); r }
    /// LegacyRandomSource.setSeed: scrambled with the multiplier; MarsagliaPolarGaussian.reset.
    pub fn set_seed(&mut self, seed: i64) { self.seed = (seed ^ MULT) & MASK; self.gauss = None; }
    /// LegacyRandomSource.next(bits): seed * 0x5DEECE66D + 11 mod 2^48, the top `bits` bits.
    #[track_caller]
    pub fn next(&mut self, bits: u32) -> i32 {
        if let Some((r, _)) = self.alt.as_mut() { return r.bits(bits); }
        self.seed = self.seed.wrapping_mul(MULT).wrapping_add(11) & MASK;
        let v = (self.seed >> (48 - bits)) as i32;
        if self.tr { let l = std::panic::Location::caller(); trace_line(format!("D {} {} {}:{}", bits, v, l.file().rsplit('/').next().unwrap_or(""), l.line())); }
        v
    }
    /// Marks this random as the traced one (the level's random in a traced scenario; the mark goes with moves and clones).
    pub fn set_trace(&mut self, on: bool) { self.tr = on; }
    pub fn traced(&self) -> bool { self.tr }
    /// BitRandomSource.nextInt().
    #[track_caller]
    pub fn next_int(&mut self) -> i32 { if let Some((r, _)) = self.alt.as_mut() { return r.next_int(); } self.next(32) }
    /// BitRandomSource.nextInt(bound): a power of two from the high bits, else next(31) % bound, drawn again while the draw falls into the
    /// incomplete last bucket (j - k + (bound - 1) overflows).
    #[track_caller]
    pub fn next_int_b(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "Bound must be positive");
        if let Some((r, _)) = self.alt.as_mut() { return r.next_int_b(bound); }
        if bound & (bound - 1) == 0 { return ((bound as i64 * self.next(31) as i64) >> 31) as i32; }
        loop {
            let j = self.next(31);
            let k = j % bound;
            if j.wrapping_sub(k).wrapping_add(bound - 1) >= 0 { return k; }
        }
    }
    /// RandomSource.nextInt(origin, bound): origin + nextInt(bound - origin).
    #[track_caller]
    pub fn next_int_in(&mut self, origin: i32, bound: i32) -> i32 { assert!(origin < bound); origin + self.next_int_b(bound - origin) }
    /// RandomSource.nextIntBetweenInclusive(a, b): nextInt(b - a + 1) + a.
    #[track_caller]
    pub fn next_int_between_inclusive(&mut self, a: i32, b: i32) -> i32 { self.next_int_b(b - a + 1) + a }
    /// BitRandomSource.nextLong: (next(32) << 32) + next(32).
    #[track_caller]
    pub fn next_long(&mut self) -> i64 { if let Some((r, _)) = self.alt.as_mut() { return r.next_long(); } let i = self.next(32) as i64; let j = self.next(32) as i64; (i << 32).wrapping_add(j) }
    /// BitRandomSource.nextBoolean: next(1) != 0.
    #[track_caller]
    pub fn next_bool(&mut self) -> bool { if let Some((r, _)) = self.alt.as_mut() { return r.next_bool(); } self.next(1) != 0 }
    /// BitRandomSource.nextFloat: next(24) * 5.9604645E-8F.
    #[track_caller]
    pub fn next_float(&mut self) -> f32 { if let Some((r, _)) = self.alt.as_mut() { return r.next_float(); } self.next(24) as f32 * 5.9604645E-8f32 }
    /// BitRandomSource.nextDouble: ((next(26) << 27) + next(27)) * 1.110223E-16F (a float literal; widened to double it is 2^-53, so the
    /// values are java.util.Random's).
    #[track_caller]
    pub fn next_double(&mut self) -> f64 {
        if let Some((r, _)) = self.alt.as_mut() { return r.next_double(); }
        let i = self.next(26) as i64; let j = self.next(27) as i64;
        ((i << 27) + j) as f64 * (1.110223E-16f32 as f64)
    }
    /// MarsagliaPolarGaussian.nextGaussian: pairs of nextDouble in the unit disc; the second value is kept for the next call.
    #[track_caller]
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(g) = self.gauss.take() { return g; }
        loop {
            let d = 2.0 * self.next_double() - 1.0;
            let e = 2.0 * self.next_double() - 1.0;
            let f = d * d + e * e;
            if f >= 1.0 || f == 0.0 { continue; }
            let g = (-2.0 * f.ln() / f).sqrt();
            self.gauss = Some(e * g);
            return d * g;
        }
    }
    /// RandomSource.triangle(mode, deviation): mode + deviation * (nextDouble - nextDouble).
    #[track_caller]
    pub fn triangle(&mut self, mode: f64, dev: f64) -> f64 { mode + dev * (self.next_double() - self.next_double()) }
    /// RandomSource.consumeCount.
    #[track_caller]
    pub fn consume(&mut self, n: usize) { for _ in 0..n { self.next_int(); } }
    /// Unit W8: another RandomSource drawn instead of this one until it is swapped out again (the WorldGenRegion's random while a
    /// generated chunk's mobs spawn: serve/wgen.rs); returns the one it replaces. None: this LCG, untouched meanwhile.
    /// Its nextGaussian keeps its own MarsagliaPolarGaussian value (this one's is set aside meanwhile).
    pub fn swap_alt(&mut self, r: Option<crate::wg::rand::Rng>) -> Option<crate::wg::rand::Rng> {
        match (self.alt.take(), r) {
            (None, None) => None,
            (None, Some(r)) => { let g = self.gauss.take(); self.alt = Some((Box::new(r), g)); None }
            (Some((b, g)), None) => { self.gauss = g; Some(*b) }
            (Some((b, g)), Some(r)) => { self.gauss = None; self.alt = Some((Box::new(r), g)); Some(*b) }
        }
    }
    /// The raw 48-bit state (tests).
    pub fn state(&self) -> i64 { self.seed }
    /// The LCG's state set as it is (the cached gaussian kept): Level.random back from a feature's RandomSource (grow.rs).
    pub fn set_state(&mut self, st: i64) { self.seed = st & MASK; }
}

/// Mth.nextInt(random, a, b): a when a >= b, else nextInt(b - a + 1) + a.
#[track_caller]
pub fn mth_next_int(r: &mut JRandom, a: i32, b: i32) -> i32 { if a >= b { a } else { r.next_int_b(b - a + 1) + a } }
/// Util.shuffle(list, random): Fisher-Yates from the end, nextInt(j) for j = n .. 2.
#[track_caller]
pub fn shuffle<T>(v: &mut [T], r: &mut JRandom) { let n = v.len(); for j in (2..=n).rev() { let k = r.next_int_b(j as i32) as usize; v.swap(j - 1, k); } }
/// Mth.frac(double): d - lfloor(d).
pub fn frac(d: f64) -> f64 { d - d.floor() }

fn sin_table() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| (0..65536).map(|i| (i as f64 * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32).collect())
}
/// Mth.sin(float): the 65,536-entry table.
pub fn mth_sin(f: f32) -> f32 { sin_table()[((f * 10430.378f32) as i32 & 65535) as usize] }
/// Mth.cos(float): the table shifted by a quarter turn.
pub fn mth_cos(f: f32) -> f32 { sin_table()[((f * 10430.378f32 + 16384.0f32) as i32 & 65535) as usize] }

#[cfg(test)]
mod tests {
    use super::*;
    /// java.util.Random(42): nextInt() = -1170105035, 234785527, -1360544799, 205897768; nextInt(10) = 0, 3, 8; nextDouble 0.7275636800328681
    /// (Minecraft's float multiplier 1.110223E-16F is 2^-53); nextGaussian 1.1419053154730547.
    #[test]
    fn the_lcg_matches_java_util_random_for_seed_42() {
        let mut r = JRandom::new(42);
        assert_eq!([r.next_int(), r.next_int(), r.next_int(), r.next_int()], [-1170105035, 234785527, -1360544799, 205897768]);
        let mut r = JRandom::new(42);
        assert_eq!([r.next_int_b(10), r.next_int_b(10), r.next_int_b(10)], [0, 3, 8]);
        let mut r = JRandom::new(42);
        let d = r.next_double();
        assert_eq!(d, 0.7275636800328681);
        let mut r = JRandom::new(42);
        assert!((r.next_gaussian() - 1.1419053154730547).abs() < 1e-12);
        let mut r = JRandom::new(42);
        assert_eq!(r.next_long(), (-1170105035i64 << 32) + 234785527);
        let mut r = JRandom::new(42);
        assert!((r.next_float() - 0.7275637).abs() < 1e-6);
        // power-of-two bounds take the high bits: (16 * next(31)) >> 31
        let mut r = JRandom::new(42);
        assert_eq!(r.next_int_b(16), ((16i64 * 1562431130) >> 31) as i32);
    }
    /// nextInt(bound) draws again while next(31) falls into the incomplete top bucket: for bound 1.5e9 every draw at or above 1.5e9 is
    /// thrown away (j - k + bound - 1 overflows), so the stream advances twice.
    #[test]
    fn next_int_rejects_the_incomplete_bucket() {
        let bound = 1_500_000_000;
        let seed = (0..10_000i64).find(|&s| { let mut r = JRandom::new(s); r.next(31) >= bound }).unwrap();
        let mut a = JRandom::new(seed);
        let v = a.next_int_b(bound);
        let mut b = JRandom::new(seed);
        let first = b.next(31);
        let second = b.next(31);
        assert!(first >= bound);
        if second < bound { assert_eq!(v, second); assert_eq!(a.state(), b.state()); }
        // a value below the bucket is kept as j % bound
        let mut c = JRandom::new(1);
        let mut d = JRandom::new(1);
        let j = d.next(31);
        if j < bound { assert_eq!(c.next_int_b(bound), j % bound); }
    }
    /// Util.shuffle draws nextInt(n) .. nextInt(2) and keeps every element.
    #[test]
    fn shuffle_draws_n_minus_one_times() {
        let mut v: Vec<i32> = (0..10).collect();
        let mut r = JRandom::new(5);
        shuffle(&mut v, &mut r);
        let mut q = JRandom::new(5);
        for j in (2..=10).rev() { q.next_int_b(j); }
        assert_eq!(r.state(), q.state());
        let mut s = v.clone(); s.sort(); assert_eq!(s, (0..10).collect::<Vec<_>>());
        assert!((mth_cos(0.0) - 1.0).abs() < 1e-6 && mth_sin(0.0).abs() < 1e-6);
    }
}
