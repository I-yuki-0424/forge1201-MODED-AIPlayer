//! Unit E2 (TASK-20261206-093): a fast std-only hasher (rustc's FxHasher: rotate, xor, multiply per word) for the world generation's
//! lookup maps keyed by positions, chunk coordinates and names, where SipHash's per-lookup cost showed in the profiles. Only for maps
//! that are looked up, never iterated where the order could reach a result (std's RandomState order is random per map anyway).
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
const K: u64 = 0x517c_c1b7_2722_0a95;
impl Fx {
    #[inline]
    fn add(&mut self, w: u64) { self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(K); }
}
impl Hasher for Fx {
    #[inline]
    fn write(&mut self, b: &[u8]) {
        let mut c = b.chunks_exact(8);
        for w in &mut c { let mut a = [0u8; 8]; a.copy_from_slice(w); self.add(u64::from_le_bytes(a)); }
        let r = c.remainder();
        if !r.is_empty() { let mut a = [0u8; 8]; a[..r.len()].copy_from_slice(r); self.add(u64::from_le_bytes(a)); }
    }
    #[inline] fn write_u8(&mut self, i: u8) { self.add(i as u64); }
    #[inline] fn write_u16(&mut self, i: u16) { self.add(i as u64); }
    #[inline] fn write_u32(&mut self, i: u32) { self.add(i as u64); }
    #[inline] fn write_u64(&mut self, i: u64) { self.add(i); }
    #[inline] fn write_usize(&mut self, i: usize) { self.add(i as u64); }
    #[inline] fn write_i32(&mut self, i: i32) { self.add(i as u32 as u64); }
    #[inline] fn finish(&self) -> u64 { self.0 }
}
pub type FxBuild = BuildHasherDefault<Fx>;
pub type FxMap<K, V> = std::collections::HashMap<K, V, FxBuild>;
pub type FxSet<K> = std::collections::HashSet<K, FxBuild>;
