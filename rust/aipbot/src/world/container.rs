//! The paletted container of 1.18+ exactly as the protocol and prismarine-chunk hold it: a single value, an indirect palette over a
//! packed bit array, or a direct bit array. The bit array is prismarine's `BitArrayNoSpan` (values never straddle a 64-bit long; each
//! long is two u32 words, low word first), and [`Container::set`] is a literal port of `PaletteContainer.set` (single -> indirect at
//! 4 bits, `neededBits` growth up to 8, then direct at the world's global width), so the layout, the palettes and their growth stay
//! identical to what `bot.world` holds in the JS bot.
//!
//! Copied with adaptations from `rust/aipcore/src/mirror.rs` (`Bits`, `Section`; CORE-RUST-v1 section 5), whose fields are private:
//! the constants that are the same for every block section (start width 4, palette limit 8, capacity 4096) are not stored per section,
//! the direct width is the world's and is passed to `set`, and the words are a boxed slice.

/// prismarine's BitArrayNoSpan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bits {
    words: Box<[u32]>,
    bpv: u32,
    vpl: u32,
    mask: u32,
}

/// Values in a block section.
pub const BLOCK_CAP: u32 = 4096;
/// Values in a biome section (4x4x4).
pub const BIOME_CAP: u32 = 64;
/// prismarine MIN_BITS_PER_BLOCK: the width of the first indirect palette a single value grows into.
const MIN_BITS_BLOCK: u32 = 4;
/// prismarine MAX_BITS_PER_BLOCK: the widest indirect block palette; wider goes direct.
pub const MAX_BITS_BLOCK: u32 = 8;
/// prismarine MAX_BITS_PER_BIOME.
pub const MAX_BITS_BIOME: u32 = 3;

impl Bits {
    /// Zeroed words for `cap` values (the JS constructor: `ceil(cap / floor(64 / bpv)) * 2` words). `bpv` in 1..=32.
    pub fn new(bpv: u32, cap: u32) -> Bits {
        let vpl = 64 / bpv;
        Bits::from_words(vec![0; (cap.div_ceil(vpl) * 2) as usize].into(), bpv)
    }

    /// Words as read from the wire (any count: the JS array takes the size the packet gives). `bpv` in 1..=32.
    pub fn from_words(words: Box<[u32]>, bpv: u32) -> Bits {
        Bits {
            words,
            bpv,
            vpl: 64 / bpv,
            mask: 1u32.wrapping_shl(bpv).wrapping_sub(1),
        }
    }

    pub fn bpv(&self) -> u32 {
        self.bpv
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }

    // A word past the end reads 0 and ignores a write, as a typed array does in JS.
    #[inline]
    fn w(&self, i: u32) -> u32 {
        self.words.get(i as usize).copied().unwrap_or(0)
    }

    #[inline]
    pub fn get(&self, i: u32) -> u32 {
        let l = i / self.vpl;
        let o = (i - l * self.vpl) * self.bpv;
        if o >= 32 {
            return (self.w(l * 2 + 1) >> (o - 32)) & self.mask;
        }
        let mut r = self.w(l * 2) >> o;
        if o + self.bpv > 32 {
            r |= self.w(l * 2 + 1) << (32 - o);
        }
        r & self.mask
    }

    /// A literal port of BitArrayNoSpan.set, including its unmasked high part for a value wider than bpv.
    pub fn set(&mut self, i: u32, v: u32) {
        let l = i / self.vpl;
        let o = (i - l * self.vpl) * self.bpv;
        let (lo, hi) = ((l * 2) as usize, (l * 2 + 1) as usize);
        let m = self.mask;
        if o >= 32 {
            if let Some(w) = self.words.get_mut(hi) {
                *w = (*w & !m.wrapping_shl(o - 32)) | (v & m).wrapping_shl(o - 32);
            }
            return;
        }
        if let Some(w) = self.words.get_mut(lo) {
            *w = (*w & !m.wrapping_shl(o)) | (v & m).wrapping_shl(o);
        }
        let end = o + self.bpv;
        if end > 32 {
            if let Some(w) = self.words.get_mut(hi) {
                *w = (*w & !(1u32.wrapping_shl(end - 32).wrapping_sub(1))) | (v >> (32 - o));
            }
        }
    }

    fn resize_to(&self, bpv: u32, cap: u32) -> Bits {
        let mut n = Bits::new(bpv, cap);
        for i in 0..cap {
            n.set(i, self.get(i));
        }
        n
    }

    fn bytes(&self) -> usize {
        self.words.len() * 4
    }
}

/// One paletted container (PaletteContainer.js).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Single(u32),
    Indirect { pal: Box<[u32]>, bits: Bits },
    Direct(Bits),
}

impl Container {
    /// The value at an index: `None` where JS reads `undefined` (an index past a corrupt palette).
    #[inline]
    pub fn get(&self, i: u32) -> Option<u32> {
        match self {
            Container::Single(v) => Some(*v),
            Container::Indirect { pal, bits } => pal.get(bits.get(i) as usize).copied(),
            Container::Direct(b) => Some(b.get(i)),
        }
    }

    /// prismarine `PaletteContainer.set` for a block section (capacity 4096, start width 4, indirect up to 8 bits, then direct at
    /// `direct` bits: the world's `maxBitsPerBlock`).
    pub fn set(&mut self, i: u32, v: u32, direct: u32) {
        match self {
            Container::Single(old) => {
                if v == *old {
                    return;
                }
                let mut bits = Bits::new(MIN_BITS_BLOCK, BLOCK_CAP);
                bits.set(i, 1);
                *self = Container::Indirect {
                    pal: vec![*old, v].into(),
                    bits,
                };
            }
            Container::Indirect { pal, bits } => {
                let k = match pal.iter().position(|&p| p == v) {
                    Some(k) => k as u32,
                    None => {
                        let k = pal.len() as u32;
                        let mut grown = Vec::with_capacity(pal.len() + 1);
                        grown.extend_from_slice(pal);
                        grown.push(v);
                        *pal = grown.into();
                        let need = 32 - k.leading_zeros();
                        if need > bits.bpv {
                            if need <= MAX_BITS_BLOCK {
                                *bits = bits.resize_to(need, BLOCK_CAP);
                            } else {
                                let mut d = Bits::new(direct, BLOCK_CAP);
                                for j in 0..BLOCK_CAP {
                                    d.set(j, pal.get(bits.get(j) as usize).copied().unwrap_or(0));
                                }
                                d.set(i, v);
                                *self = Container::Direct(d);
                                return;
                            }
                        }
                        k
                    }
                };
                bits.set(i, k);
            }
            Container::Direct(b) => b.set(i, v),
        }
    }

    /// Heap and inline bytes held.
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Container>()
            + match self {
                Container::Single(_) => 0,
                Container::Indirect { pal, bits } => pal.len() * 4 + bits.bytes(),
                Container::Direct(b) => b.bytes(),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) struct Rng(pub u64);
    impl Rng {
        pub fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as u32
        }
        pub fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }
    }

    #[test]
    fn bits_match_the_js_layout() {
        let mut b = Bits::new(5, 4096);
        assert_eq!(b.words.len(), 4096usize.div_ceil(12) * 2);
        for i in 0..4096 {
            b.set(i, i % 31);
        }
        for i in 0..4096 {
            assert_eq!(b.get(i), i % 31);
        }
        // bpv 5: 12 values per long; value 6 sits at bit 30 of the low word and runs into the high word
        b.set(6, 0b10101);
        assert_eq!(b.words[0] >> 30, 0b01);
        assert_eq!(b.words[1] & 0b111, 0b101);
        let mut short = Bits::from_words(vec![0xffff_ffff, 0xffff_ffff].into(), 4);
        assert_eq!(short.get(0), 15);
        assert_eq!(short.get(16), 0);
        short.set(100, 3);
    }

    #[test]
    fn palette_grows_like_prismarine() {
        let mut s = Container::Single(7);
        s.set(5, 7, 15);
        assert!(matches!(s, Container::Single(7)));
        s.set(5, 9, 15);
        match &s {
            Container::Indirect { pal, bits } => {
                assert_eq!(&pal[..], &[7, 9]);
                assert_eq!(bits.bpv, 4);
            }
            _ => panic!("not indirect"),
        }
        let mut model = vec![7u32; 4096];
        model[5] = 9;
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut saw = (false, false);
        for v in 0..400u32 {
            let i = rng.below(4096);
            s.set(i, 100 + v, 15);
            model[i as usize] = 100 + v;
            if let Container::Indirect { bits, .. } = &s {
                saw.0 |= bits.bpv == 5;
            }
            saw.1 |= matches!(s, Container::Direct(ref b) if b.bpv == 15);
        }
        assert!(saw.0 && saw.1);
        for j in 0..4096 {
            assert_eq!(s.get(j), Some(model[j as usize]));
        }
    }
}
