//! The world mirror (CORE-RUST-v1 section 5): the bot's loaded chunk columns kept in Rust in prismarine-chunk's own 1.18+ format
//! (per section a single value, an indirect palette over a packed bit array, or a direct bit array: the same Uint32 words, copied, not
//! decoded), so a search reads a cell without a host call. `src/core/mirror.js` pushes a column on every `chunkColumnLoad`, drops it on
//! `chunkColumnUnload` and applies every `blockUpdate` here with the same algorithm as prismarine (`PaletteContainer.set`), so the
//! bits, palettes and their growth stay identical to what `bot.world` holds.
//!
//! World ids: a mirror's id is its handle with [`BIT`] set. `abi::HostWorld` forwards such an id here, so every module that takes a
//! world id reads the mirror unchanged; [`with_world`] is the same without the per-cell handle lookup. A mirror that is gone or busy
//! answers through `host_state`, which JS resolves to the bot's chunk store (the fallback after a trap).

use crate::fx::FxMap;
use crate::world::World;
use std::cell::Cell;

/// The high bit of a world id that names a mirror.
pub const BIT: u32 = 1 << 31;

/// prismarine's BitArrayNoSpan: values never straddle a 64-bit long; each long is two u32 words, low word first.
#[derive(Clone, Debug, PartialEq)]
pub struct Bits {
    words: Vec<u32>,
    bpv: u32,
    vpl: u32,
    mask: u32,
    cap: u32,
}

impl Bits {
    fn new(bpv: u32, cap: u32) -> Bits {
        let vpl = 64 / bpv;
        Bits::from_words(vec![0; (cap.div_ceil(vpl) * 2) as usize], bpv, cap)
    }
    fn from_words(words: Vec<u32>, bpv: u32, cap: u32) -> Bits {
        Bits {
            words,
            bpv,
            vpl: 64 / bpv,
            mask: 1u32.wrapping_shl(bpv).wrapping_sub(1),
            cap,
        }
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
    // A literal port of BitArrayNoSpan.set, including its unmasked high part for a value wider than bpv.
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
    fn resize_to(&self, bpv: u32) -> Bits {
        let mut n = Bits::new(bpv, self.cap);
        for i in 0..self.cap {
            n.set(i, self.get(i));
        }
        n
    }
    fn bytes(&self) -> usize {
        self.words.capacity() * 4
    }
}

/// One section's block states (PaletteContainer.js). `max_bits`: the widest indirect palette (8), `max_direct`: the direct width
/// a growing palette converts to (the column's maxBitsPerBlock).
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    Single {
        v: u32,
        bpv: u32,
        cap: u32,
        max_bits: u32,
        max_direct: u32,
    },
    Indirect {
        pal: Vec<u32>,
        bits: Bits,
        max_bits: u32,
        max_direct: u32,
    },
    Direct(Bits),
}

impl Section {
    /// The state at index `(y << 8) | (z << 4) | x`; `None` where JS reads `undefined` (an index past a corrupt palette).
    #[inline]
    pub fn get(&self, i: u32) -> Option<u32> {
        match self {
            Section::Single { v, .. } => Some(*v),
            Section::Indirect { pal, bits, .. } => pal.get(bits.get(i) as usize).copied(),
            Section::Direct(b) => Some(b.get(i)),
        }
    }

    pub fn set(&mut self, i: u32, v: u32) {
        match self {
            Section::Single {
                v: old,
                bpv,
                cap,
                max_bits,
                max_direct,
            } => {
                if v == *old {
                    return;
                }
                let mut bits = Bits::new(*bpv, *cap);
                bits.set(i, 1);
                *self = Section::Indirect {
                    pal: vec![*old, v],
                    bits,
                    max_bits: *max_bits,
                    max_direct: *max_direct,
                };
            }
            Section::Indirect {
                pal,
                bits,
                max_bits,
                max_direct,
            } => {
                let k = match pal.iter().position(|&p| p == v) {
                    Some(k) => k as u32,
                    None => {
                        let k = pal.len() as u32;
                        pal.push(v);
                        let need = 32 - k.leading_zeros();
                        if need > bits.bpv {
                            if need <= *max_bits {
                                *bits = bits.resize_to(need);
                            } else {
                                let mut d = Bits::new(*max_direct, bits.cap);
                                for j in 0..bits.cap {
                                    d.set(j, pal.get(bits.get(j) as usize).copied().unwrap_or(0));
                                }
                                d.set(i, v);
                                *self = Section::Direct(d);
                                return;
                            }
                        }
                        k
                    }
                };
                bits.set(i, k);
            }
            Section::Direct(b) => b.set(i, v),
        }
    }

    fn bytes(&self) -> usize {
        std::mem::size_of::<Section>()
            + match self {
                Section::Single { .. } => 0,
                Section::Indirect { pal, bits, .. } => pal.capacity() * 4 + bits.bytes(),
                Section::Direct(b) => b.bytes(),
            }
    }
}

/// A chunk column: its sections bottom-up from `min_y` (a `None` section reads 0, as prismarine's missing section does).
#[derive(Clone, Debug)]
pub struct Column {
    min_y: i32,
    secs: Vec<Option<Section>>,
}

impl Column {
    /// From the buffer `src/core/mirror.js` encodes: `[n, minY]`, then per section a tag and its fields:
    /// 0 none | 1 single: v bpv cap maxBits maxDirect | 2 indirect: bpv cap maxBits maxDirect npal pal.. nwords words.. | 3 direct: bpv cap nwords words..
    pub fn decode(b: &[u32]) -> Result<Column, &'static str> {
        let mut r = b.iter().copied();
        let mut next = || r.next().ok_or("mirror: short column");
        let n = next()?;
        let min_y = next()? as i32;
        if n > 4096 {
            return Err("mirror: section count");
        }
        let mut secs = Vec::with_capacity(n as usize);
        let width = |v: u32| {
            if (1..=32).contains(&v) {
                Ok(v)
            } else {
                Err("mirror: bits per value")
            }
        };
        for _ in 0..n {
            let s = match next()? {
                0 => None,
                1 => Some(Section::Single {
                    v: next()?,
                    bpv: width(next()?)?,
                    cap: next()?,
                    max_bits: next()?,
                    max_direct: width(next()?)?,
                }),
                2 => {
                    let (bpv, cap, max_bits, max_direct) =
                        (width(next()?)?, next()?, next()?, width(next()?)?);
                    let np = next()? as usize;
                    let pal = (0..np).map(|_| next()).collect::<Result<Vec<_>, _>>()?;
                    let nw = next()? as usize;
                    let words = (0..nw).map(|_| next()).collect::<Result<Vec<_>, _>>()?;
                    Some(Section::Indirect {
                        pal,
                        bits: Bits::from_words(words, bpv, cap),
                        max_bits,
                        max_direct,
                    })
                }
                3 => {
                    let (bpv, cap) = (width(next()?)?, next()?);
                    let nw = next()? as usize;
                    let words = (0..nw).map(|_| next()).collect::<Result<Vec<_>, _>>()?;
                    Some(Section::Direct(Bits::from_words(words, bpv, cap)))
                }
                _ => return Err("mirror: section tag"),
            };
            secs.push(s);
        }
        Ok(Column { min_y, secs })
    }

    #[inline]
    fn locate(&self, x: i32, y: i32, z: i32) -> Option<(usize, u32)> {
        let dy = y.wrapping_sub(self.min_y);
        let s = dy >> 4;
        if s < 0 || s as usize >= self.secs.len() {
            return None;
        }
        Some((
            s as usize,
            (((dy & 15) << 8) | ((z & 15) << 4) | (x & 15)) as u32,
        ))
    }

    /// prismarine ChunkColumn.getBlockStateId: 0 outside the sections.
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        match self.locate(x, y, z) {
            Some((s, i)) => match &self.secs[s] {
                Some(sec) => sec.get(i),
                None => Some(0),
            },
            None => Some(0),
        }
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, v: u32) {
        if let Some((s, i)) = self.locate(x, y, z) {
            if let Some(sec) = &mut self.secs[s] {
                sec.set(i, v);
            }
        }
    }

    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Column>()
            + self.secs.capacity() * std::mem::size_of::<Option<Section>>()
            + self
                .secs
                .iter()
                .flatten()
                .map(|s| s.bytes() - std::mem::size_of::<Section>())
                .sum::<usize>()
    }
}

#[inline]
fn key(cx: i32, cz: i32) -> u64 {
    (cx as u32 as u64) << 32 | cz as u32 as u64
}

/// The loaded columns of one bot's world.
#[derive(Default)]
pub struct Mirror {
    slab: Vec<Option<Column>>,
    free: Vec<u32>,
    index: FxMap<u64, u32>,
    // The column the last read found: (key, slot), None when empty. Every u64 is some column's key (0 is (0, 0), u64::MAX is (-1, -1)), so
    // "empty" cannot be a key value: a (0, 0) default and a (u64::MAX, 0) reset read column (0, 0) / (-1, -1) from slot 0, the first column
    // loaded, until another column was read (the JS fall-through, docs/proposed/bot-rust/act.md).
    last: Cell<Option<(u64, u32)>>,
}

impl Mirror {
    pub fn load(&mut self, cx: i32, cz: i32, c: Column) {
        let k = key(cx, cz);
        if let Some(&i) = self.index.get(&k) {
            self.slab[i as usize] = Some(c);
            return;
        }
        let i = match self.free.pop() {
            Some(i) => {
                self.slab[i as usize] = Some(c);
                i
            }
            None => {
                self.slab.push(Some(c));
                self.slab.len() as u32 - 1
            }
        };
        self.index.insert(k, i);
    }

    pub fn unload(&mut self, cx: i32, cz: i32) {
        if let Some(i) = self.index.remove(&key(cx, cz)) {
            self.slab[i as usize] = None;
            self.free.push(i);
            self.last.set(None);
        }
    }

    #[inline]
    fn column(&self, x: i32, z: i32) -> Option<&Column> {
        let k = key(x >> 4, z >> 4);
        let i = match self.last.get() {
            Some((lk, li)) if lk == k => li,
            _ => {
                let i = *self.index.get(&k)?;
                self.last.set(Some((k, i)));
                i
            }
        };
        self.slab[i as usize].as_ref()
    }

    /// The state at a cell: `None` when its column is not loaded (or JS would read `undefined` there).
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.column(x, z)?.get(x, y, z)
    }

    /// Apply a block update; false when the column is not loaded (prismarine ignores those too).
    pub fn set(&mut self, x: i32, y: i32, z: i32, v: u32) -> bool {
        match self.index.get(&key(x >> 4, z >> 4)) {
            Some(&i) => {
                if let Some(c) = &mut self.slab[i as usize] {
                    c.set(x, y, z, v);
                }
                true
            }
            None => false,
        }
    }

    pub fn columns(&self) -> usize {
        self.index.len()
    }

    pub fn bytes(&self) -> usize {
        self.slab.iter().flatten().map(Column::bytes).sum()
    }
}

impl World for &Mirror {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.get(x, y, z)
    }
}

impl World for Mirror {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.get(x, y, z)
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm::{read, with_world};

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, with_out, HostWorld, Slots};
    use std::cell::RefCell;

    thread_local! {
        static MIRRORS: RefCell<Slots<Mirror>> = RefCell::new(Slots::default());
    }

    /// A cell of mirror `wid` (BIT set): `None` when there is no such mirror or it is being updated (the caller asks the host).
    #[inline]
    pub fn read(wid: u32, x: i32, y: i32, z: i32) -> Option<Option<u32>> {
        MIRRORS.with(|m| {
            let m = m.try_borrow().ok()?;
            Some(m.get(wid & !BIT)?.get(x, y, z))
        })
    }

    /// Run `f` on world `wid`: the mirror itself (no per-cell lookup of the handle) or `HostWorld`.
    pub fn with_world<R>(wid: u32, f: impl FnOnce(&mut dyn World) -> R) -> R {
        let mut f = Some(f);
        if wid & BIT != 0 {
            let r = MIRRORS.with(|m| {
                let g = m.try_borrow().ok()?;
                let mut w: &Mirror = g.get(wid & !BIT)?;
                f.take().map(|f| f(&mut w))
            });
            if let Some(r) = r {
                return r;
            }
        }
        match f.take() {
            Some(f) => f(&mut HostWorld(wid)),
            None => unreachable!(),
        }
    }

    fn update<R>(h: u32, f: impl FnOnce(&mut Mirror) -> R) -> Result<R, i32> {
        MIRRORS.with(|m| match m.try_borrow_mut() {
            Ok(mut m) => match m.get_mut(h) {
                Some(x) => Ok(f(x)),
                None => Err(fail(-1, "mirror: no such handle")),
            },
            Err(_) => Err(fail(-2, "mirror: busy")),
        })
    }

    /// A new, empty mirror: its handle (the world id is `handle | BIT`).
    #[no_mangle]
    pub extern "C" fn mirror_new() -> i32 {
        MIRRORS.with(|m| match m.try_borrow_mut() {
            Ok(mut m) => m.put(Mirror::default()) as i32,
            Err(_) => fail(-2, "mirror: busy"),
        })
    }

    #[no_mangle]
    pub extern "C" fn mirror_drop(h: u32) -> i32 {
        MIRRORS.with(|m| match m.try_borrow_mut() {
            Ok(mut m) => m.take(h).map(|_| 0).unwrap_or(-1),
            Err(_) => fail(-2, "mirror: busy"),
        })
    }

    /// Load (or replace) column (cx, cz) from an encoded buffer (Column::decode).
    ///
    /// # Safety
    /// `p` from `alloc`, holding `n` u32s.
    #[no_mangle]
    pub unsafe extern "C" fn mirror_load(h: u32, cx: i32, cz: i32, p: *const u32, n: usize) -> i32 {
        match Column::decode(slice(p, n)) {
            Ok(c) => update(h, |m| m.load(cx, cz, c))
                .map(|_| 0)
                .unwrap_or_else(|e| e),
            Err(e) => fail(-3, e),
        }
    }

    #[no_mangle]
    pub extern "C" fn mirror_unload(h: u32, cx: i32, cz: i32) -> i32 {
        update(h, |m| m.unload(cx, cz))
            .map(|_| 0)
            .unwrap_or_else(|e| e)
    }

    /// A block update: 1 applied, 0 its column is not loaded.
    #[no_mangle]
    pub extern "C" fn mirror_set(h: u32, x: i32, y: i32, z: i32, v: u32) -> i32 {
        update(h, |m| m.set(x, y, z, v) as i32).unwrap_or_else(|e| e)
    }

    /// [columns, bytes held]
    #[no_mangle]
    pub extern "C" fn mirror_info(h: u32) -> i32 {
        update(h, |m| {
            with_out(|o| o.extend([m.columns() as f64, m.bytes() as f64]))
        })
        .map(|_| 0)
        .unwrap_or_else(|e| e)
    }

    /// Every cell of the box [x0..x1] x [y0..y1] x [z0..z1] of world `wid` (x fastest, then z, then y) into the out buffer, -1 for
    /// not loaded: the parity test's view of a world.
    #[no_mangle]
    pub extern "C" fn mirror_dump(
        wid: u32,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
    ) -> i32 {
        with_world(wid, |w| {
            with_out(|o| {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            o.push(w.state(x, y, z).map(|s| s as f64).unwrap_or(-1.0));
                        }
                    }
                }
            })
        });
        0
    }

    /// Read the box `reps` times through world `wid` (the benchmark): [cells read, sum of state ids].
    /// `direct` 1 reads through [`with_world`], 0 through `HostWorld` per cell (what a module that wraps the id in HostWorld pays).
    #[no_mangle]
    pub extern "C" fn mirror_scan(
        wid: u32,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        reps: u32,
        direct: u32,
    ) -> i32 {
        let scan = |w: &mut dyn World| {
            let (mut n, mut sum) = (0f64, 0f64);
            for _ in 0..reps {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            n += 1.0;
                            sum += w.state(x, y, z).map(|s| s as f64).unwrap_or(-1.0);
                        }
                    }
                }
            }
            crate::abi::put_out(&[n, sum]);
        };
        if direct == 1 {
            with_world(wid, scan);
        } else {
            scan(&mut HostWorld(wid));
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A small model of the JS side: dense arrays of states per column, the reference the mirror must equal.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as u32
        }
        fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }
    }

    fn single(v: u32) -> Section {
        Section::Single {
            v,
            bpv: 4,
            cap: 4096,
            max_bits: 8,
            max_direct: 15,
        }
    }

    #[test]
    fn bits_match_the_js_layout() {
        // bpv 5: 12 values per long, value 6 straddles the two u32 words of the first long
        let mut b = Bits::new(5, 4096);
        assert_eq!(b.words.len(), 4096usize.div_ceil(12) * 2);
        for i in 0..4096 {
            b.set(i, i % 31);
        }
        for i in 0..4096 {
            assert_eq!(b.get(i), i % 31);
        }
        b.set(6, 0b10101);
        assert_eq!(b.words[0] >> 30, 0b01);
        assert_eq!(b.words[1] & 0b111, 0b101);
        // a word past the end reads 0 and a write there is dropped
        let mut short = Bits::from_words(vec![0xffff_ffff, 0xffff_ffff], 4, 4096);
        assert_eq!(short.get(0), 15);
        assert_eq!(short.get(16), 0);
        short.set(100, 3);
    }

    #[test]
    fn palette_grows_like_prismarine() {
        let mut s = single(7);
        s.set(5, 7);
        assert!(matches!(s, Section::Single { .. }));
        s.set(5, 9);
        match &s {
            Section::Indirect { pal, bits, .. } => {
                assert_eq!(pal, &vec![7, 9]);
                assert_eq!(bits.bpv, 4);
            }
            _ => panic!(),
        }
        let mut model = vec![7u32; 4096];
        model[5] = 9;
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        // 16 entries keep 4 bits, the 17th resizes to 5, the 257th converts to direct (15 bits)
        let mut saw = (false, false);
        for v in 0..400u32 {
            let i = rng.below(4096);
            s.set(i, 100 + v);
            model[i as usize] = 100 + v;
            if let Section::Indirect { bits, .. } = &s {
                saw.0 |= bits.bpv == 5;
            }
            saw.1 |= matches!(s, Section::Direct(ref b) if b.bpv == 15);
            if v % 37 == 0 {
                for j in 0..4096 {
                    assert_eq!(s.get(j), Some(model[j as usize]));
                }
            }
        }
        assert!(saw.0 && saw.1);
        for j in 0..4096 {
            assert_eq!(s.get(j), Some(model[j as usize]));
        }
    }

    fn encode(min_y: i32, secs: &[Option<Section>]) -> Vec<u32> {
        let mut b = vec![secs.len() as u32, min_y as u32];
        for s in secs {
            match s {
                None => b.push(0),
                Some(Section::Single {
                    v,
                    bpv,
                    cap,
                    max_bits,
                    max_direct,
                }) => b.extend([1, *v, *bpv, *cap, *max_bits, *max_direct]),
                Some(Section::Indirect {
                    pal,
                    bits,
                    max_bits,
                    max_direct,
                }) => {
                    b.extend([
                        2,
                        bits.bpv,
                        bits.cap,
                        *max_bits,
                        *max_direct,
                        pal.len() as u32,
                    ]);
                    b.extend(pal);
                    b.push(bits.words.len() as u32);
                    b.extend(&bits.words);
                }
                Some(Section::Direct(d)) => {
                    b.extend([3, d.bpv, d.cap, d.words.len() as u32]);
                    b.extend(&d.words);
                }
            }
        }
        b
    }

    /// A column of one value everywhere (the read cache test).
    fn flat(v: u32) -> Column {
        Column::decode(&encode(-64, &[Some(single(v))])).unwrap()
    }

    #[test]
    fn first_read_of_column_0_0_and_minus_1_after_unload_is_its_own() {
        // (0, 0) loaded second: its first read must not come from slot 0 (the cache's old default (key 0, slot 0))
        let mut m = Mirror::default();
        m.load(-1, 1, flat(7));
        m.load(0, 0, flat(9));
        assert_eq!(m.get(4, -60, 3), Some(9));
        // (-1, -1) after an unload (the old reset (u64::MAX, slot 0) named it)
        let mut m = Mirror::default();
        m.load(3, 3, flat(7));
        m.load(-1, -1, flat(9));
        m.load(5, 5, flat(8));
        assert_eq!(m.get(50, -60, 50), Some(7));
        m.unload(5, 5);
        assert_eq!(m.get(-5, -60, -5), Some(9));
        // a freed slot taken by another column after the cache named the old one
        let mut m = Mirror::default();
        m.load(2, 2, flat(7));
        m.load(0, 0, flat(9));
        assert_eq!(m.get(4, -60, 3), Some(9));
        m.unload(0, 0);
        m.unload(2, 2);
        m.load(0, 0, flat(5));
        assert_eq!(m.get(4, -60, 3), Some(5));
        assert_eq!(m.get(36, -60, 36), None);
    }

    #[test]
    fn mirror_follows_loads_updates_and_unloads() {
        let mut rng = Rng(42);
        let mut m = Mirror::default();
        let mut model: FxMap<(i32, i32), Vec<u32>> = FxMap::default();
        let (min_y, n) = (-64, 24usize);
        let at = |x: i32, y: i32, z: i32| {
            (((y - min_y) as usize) << 8) | (((z & 15) as usize) << 4) | (x & 15) as usize
        };
        for round in 0..30 {
            let (cx, cz) = (rng.below(5) as i32 - 2, rng.below(5) as i32 - 2);
            let mut secs: Vec<Option<Section>> = (0..n).map(|_| Some(single(0))).collect();
            let mut dense = vec![0u32; n * 4096];
            for (si, s) in secs.iter_mut().enumerate() {
                let kinds = rng.below(4);
                let distinct = [1, 3, 40, 300][kinds as usize];
                *s = Some(single(rng.below(30000)));
                let fill = if kinds == 0 { 0 } else { 600 };
                for _ in 0..fill {
                    let i = rng.below(4096);
                    let v = rng.below(distinct) * 89;
                    s.as_mut().unwrap().set(i, v);
                }
                for i in 0..4096 {
                    dense[si * 4096 + i] = s.as_ref().unwrap().get(i as u32).unwrap();
                }
            }
            if round % 7 == 3 {
                secs[2] = None;
                dense[2 * 4096..3 * 4096].fill(0);
            }
            let c = Column::decode(&encode(min_y, &secs)).unwrap();
            m.load(cx, cz, c);
            model.insert((cx, cz), dense);
            for _ in 0..500 {
                let (x, y, z) = (
                    cx * 16 + rng.below(16) as i32,
                    min_y + rng.below(n as u32 * 16) as i32,
                    cz * 16 + rng.below(16) as i32,
                );
                let v = rng.below(1000);
                assert!(m.set(x, y, z, v));
                if (y - min_y) >> 4 != 2 || round % 7 != 3 {
                    model.get_mut(&(cx, cz)).unwrap()[at(x, y, z)] = v;
                }
            }
            if rng.below(4) == 0 {
                let (ux, uz) = (rng.below(5) as i32 - 2, rng.below(5) as i32 - 2);
                m.unload(ux, uz);
                model.remove(&(ux, uz));
            }
            assert_eq!(m.columns(), model.len());
            for x in -48..48 {
                for z in -48..48 {
                    for y in [-65, -64, -1, 0, 70, 255, 319, 320] {
                        let want = model.get(&(x >> 4, z >> 4)).map(|d| {
                            if (min_y..min_y + n as i32 * 16).contains(&y) {
                                d[at(x, y, z)]
                            } else {
                                0
                            }
                        });
                        assert_eq!(m.get(x, y, z), want, "{x} {y} {z}");
                    }
                }
            }
        }
        assert!(m.bytes() > 0);
    }

    #[test]
    fn decode_rejects_bad_buffers() {
        assert!(Column::decode(&[]).is_err());
        assert!(Column::decode(&[1, 0, 9]).is_err());
        assert!(Column::decode(&[1, 0, 3, 0, 4096, 0]).is_err());
        assert!(Column::decode(&[1, 0, 2, 4, 4096, 8, 15, 3, 1]).is_err());
        assert!(Column::decode(&[1, 0, 0]).is_ok());
    }
}
