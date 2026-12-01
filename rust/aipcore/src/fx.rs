//! A fast non-cryptographic hash for integer keys (the planners' cell maps: std's SipHash costs more than the search around it).
//! Keys come from the bot's own world reads, never from a peer, so hash flooding is not a concern.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub struct Fx(u64);

impl Hasher for Fx {
    #[inline]
    fn finish(&self) -> u64 {
<<<<<<< HEAD
        // a multiplicative hash mixes upward only: hashbrown indexes by the LOW bits, and a packed cell has x in its high bits (every x of a
        // row would share a bucket), so the well-mixed high half is rotated down
=======
        // the product's low bits depend only on the key's low bits, and the table indexes by the low bits: a cell key (x in the top
        // bits) put every x of one (y, z) into one probe chain (the crew search ran at 36 k nodes/s, 82 k with this); the high bits depend on all of it
>>>>>>> worktree-agent-a7fc409c621b2c874
        self.0.rotate_left(26)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(b as u64);
        }
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.add(i as u32 as u64);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
}

impl Fx {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
pub type FxSet<K> = HashSet<K, BuildHasherDefault<Fx>>;

/// A cell packed into one u64 (x, z: 26 bits signed each, y: 12 bits signed: the world's +-30 million and -2048..2047).
#[inline]
pub fn cell(x: i32, y: i32, z: i32) -> u64 {
    ((x as u64 & 0x3ff_ffff) << 38) | ((z as u64 & 0x3ff_ffff) << 12) | (y as u64 & 0xfff)
}

/// The inverse of [`cell`].
#[inline]
pub fn uncell(k: u64) -> (i32, i32, i32) {
    let sx = |v: u64, bits: u32| ((v << (64 - bits)) as i64 >> (64 - bits)) as i32;
    (
        sx(k >> 38, 26),
        sx(k & 0xfff, 12),
        sx((k >> 12) & 0x3ff_ffff, 26),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cell_round_trip() {
        for &(x, y, z) in &[
            (0, 0, 0),
            (-1, -64, -1),
            (29_999_999, 319, -29_999_999),
            (-30_000_000, 2047, 30_000_000),
            (5, -2048, -7),
        ] {
            assert_eq!(uncell(cell(x, y, z)), (x, y, z));
        }
    }
}
