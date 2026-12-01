//! Decoding of the world packets of protocol 767 (1.21.1) from their bytes: the packet body after the packet id, as plain bytes, so
//! this module does not depend on the codec's types. Every length is checked against the buffer; nothing here panics on packet data.
//!
//! What is kept follows mineflayer + prismarine-chunk 1.18+ (`blocks.js` `addColumn`, `ChunkColumn.load`): block states and biomes
//! per section exactly as read, block entities as their raw network NBT. Heightmaps and light are parsed (to find the end of the
//! packet and reject a malformed one) and dropped: nothing in the bot reads light or heightmaps (BOT-RUST-v1 section 3, world.md).

use super::container::{Bits, Container, BIOME_CAP, BLOCK_CAP, MAX_BITS_BIOME, MAX_BITS_BLOCK};

/// A malformed packet: what was wrong. The store is never changed by a packet that fails to decode.
pub type Error = &'static str;

/// A byte reader over a packet body.
pub struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, p: 0 }
    }
    pub fn left(&self) -> usize {
        self.b.len() - self.p
    }
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.left() {
            return Err("world: short packet");
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.bytes(N)?);
        Ok(a)
    }
    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.arr::<1>()?[0])
    }
    pub fn i16(&mut self) -> Result<i16, Error> {
        Ok(i16::from_be_bytes(self.arr()?))
    }
    pub fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(self.arr()?))
    }
    pub fn i32(&mut self) -> Result<i32, Error> {
        Ok(i32::from_be_bytes(self.arr()?))
    }
    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.arr()?))
    }
    pub fn i64(&mut self) -> Result<i64, Error> {
        Ok(i64::from_be_bytes(self.arr()?))
    }
    pub fn varint(&mut self) -> Result<i32, Error> {
        let mut v = 0u32;
        for k in 0..5 {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u32) << (7 * k);
            if b & 0x80 == 0 {
                return Ok(v as i32);
            }
        }
        Err("world: varint too long")
    }
    pub fn varlong(&mut self) -> Result<i64, Error> {
        let mut v = 0u64;
        for k in 0..10 {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << (7 * k);
            if b & 0x80 == 0 {
                return Ok(v as i64);
            }
        }
        Err("world: varlong too long")
    }
    /// A varint count of items each at least `min` bytes long, checked against what is left (no allocation from a bogus count).
    pub fn count(&mut self, min: usize) -> Result<usize, Error> {
        let n = self.varint()?;
        if n < 0 || (n as usize).saturating_mul(min.max(1)) > self.left() {
            return Err("world: bad count");
        }
        Ok(n as usize)
    }
    /// A packed block position (x 26, z 26, y 12 bits, signed).
    pub fn position(&mut self) -> Result<(i32, i32, i32), Error> {
        let v = self.i64()?;
        Ok((
            (v >> 38) as i32,
            (v << 52 >> 52) as i32,
            (v << 26 >> 38) as i32,
        ))
    }

    /// Skip one network NBT value (a nameless root since 1.20.2): `Ok(false)` for TAG_End (no value).
    pub fn skip_nbt(&mut self) -> Result<bool, Error> {
        let t = self.u8()?;
        if t == 0 {
            return Ok(false);
        }
        self.skip_payload(t, 0)?;
        Ok(true)
    }

    fn skip_payload(&mut self, t: u8, depth: u32) -> Result<(), Error> {
        if depth > 512 {
            return Err("world: nbt too deep");
        }
        let len = |r: &mut Self| -> Result<usize, Error> {
            let n = r.i32()?;
            if n < 0 {
                Err("world: nbt negative length")
            } else {
                Ok(n as usize)
            }
        };
        match t {
            1 => self.bytes(1).map(drop),
            2 => self.bytes(2).map(drop),
            3 | 5 => self.bytes(4).map(drop),
            4 | 6 => self.bytes(8).map(drop),
            7 => {
                let n = len(self)?;
                self.bytes(n).map(drop)
            }
            8 => {
                let n = self.u16()? as usize;
                self.bytes(n).map(drop)
            }
            9 => {
                let et = self.u8()?;
                let n = len(self)?;
                if et == 0 {
                    return Ok(());
                }
                if n > self.left() {
                    return Err("world: nbt list length");
                }
                for _ in 0..n {
                    self.skip_payload(et, depth + 1)?;
                }
                Ok(())
            }
            10 => loop {
                let et = self.u8()?;
                if et == 0 {
                    return Ok(());
                }
                let n = self.u16()? as usize;
                self.bytes(n)?;
                self.skip_payload(et, depth + 1)?;
            },
            11 => {
                let n = len(self)?;
                self.bytes(n.checked_mul(4).ok_or("world: nbt length")?)
                    .map(drop)
            }
            12 => {
                let n = len(self)?;
                self.bytes(n.checked_mul(8).ok_or("world: nbt length")?)
                    .map(drop)
            }
            _ => Err("world: nbt tag"),
        }
    }

    /// One network NBT value as its raw bytes (tag id included); `None` for TAG_End.
    pub fn nbt(&mut self) -> Result<Option<&'a [u8]>, Error> {
        let start = self.p;
        if self.skip_nbt()? {
            Ok(Some(&self.b[start..self.p]))
        } else {
            Ok(None)
        }
    }
}

/// The widths of a world's global palettes: `state_bits` = prismarine's `maxBitsPerBlock` (neededBits of the highest state id:
/// 15 on 1.21.1), `biome_bits` = `maxBitsPerBiome` (neededBits of the biome count: 7 on 1.21.1). Both come from the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Widths {
    pub state_bits: u32,
    pub biome_bits: u32,
}

/// Read one block-state container (ChunkSection.read without the block count).
fn read_states(r: &mut Reader, w: Widths) -> Result<Container, Error> {
    let bits = r.u8()? as u32;
    if bits > 16 {
        return Err("world: bits per block");
    }
    if bits == 0 {
        let v = r.varint()? as u32;
        r.u8()?; // the empty data array's length (0); 1.21.5+ drops it
        return Ok(Container::Single(v));
    }
    if bits > MAX_BITS_BLOCK {
        // prismarine reads a direct section at the world's width whatever the packet says (vanilla sends that width)
        return Ok(Container::Direct(read_words(r, w.state_bits)?));
    }
    let np = r.count(1)?;
    let pal = (0..np)
        .map(|_| r.varint().map(|v| v as u32))
        .collect::<Result<Box<[u32]>, _>>()?;
    Ok(Container::Indirect {
        pal,
        bits: read_words(r, bits)?,
    })
}

/// Read one biome container (BiomeSection.read).
fn read_biomes(r: &mut Reader, w: Widths) -> Result<Container, Error> {
    let bits = r.u8()? as u32;
    if bits > 8 {
        return Err("world: bits per biome");
    }
    if bits == 0 {
        let v = r.varint()? as u32;
        r.u8()?;
        return Ok(Container::Single(v));
    }
    if bits > MAX_BITS_BIOME {
        return Ok(Container::Direct(read_words(r, w.biome_bits)?));
    }
    let np = r.count(1)?;
    let pal = (0..np)
        .map(|_| r.varint().map(|v| v as u32))
        .collect::<Result<Box<[u32]>, _>>()?;
    Ok(Container::Indirect {
        pal,
        bits: read_words(r, bits)?,
    })
}

// A long array: varint count of longs, each big-endian; word 2k is the low half, 2k+1 the high half (BitArrayNoSpan.readBuffer).
fn read_words(r: &mut Reader, bpv: u32) -> Result<Bits, Error> {
    if !(1..=32).contains(&bpv) {
        return Err("world: bits per value");
    }
    let n = r.count(8)?;
    let mut words = vec![0u32; n * 2];
    for k in 0..n {
        let hi = r.u32()?;
        let lo = r.u32()?;
        words[2 * k] = lo;
        words[2 * k + 1] = hi;
    }
    Ok(Bits::from_words(words.into(), bpv))
}

/// A block entity of a chunk: local x, z (0..15), world y, its type id and its raw network NBT (`None`: sent without data).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockEntity {
    pub x: u8,
    pub y: i32,
    pub z: u8,
    pub kind: i32,
    pub nbt: Option<Box<[u8]>>,
}

/// The sections of one column, bottom-up (`n` = dimension height / 16), as `ChunkColumn.load` reads them.
#[derive(Clone, Debug)]
pub struct ColumnData {
    pub states: Vec<Container>,
    pub biomes: Vec<Container>,
}

/// Decode a chunk data buffer (`map_chunk.chunkData`): per section the non-air count (read, not kept), the block states, the biomes.
/// Bytes after the last section are ignored (as prismarine does).
pub fn column(data: &[u8], sections: usize, w: Widths) -> Result<ColumnData, Error> {
    let mut r = Reader::new(data);
    let mut states = Vec::with_capacity(sections);
    let mut biomes = Vec::with_capacity(sections);
    for _ in 0..sections {
        r.i16()?;
        states.push(read_states(&mut r, w)?);
        biomes.push(read_biomes(&mut r, w)?);
    }
    Ok(ColumnData { states, biomes })
}

/// Decode a biome-only buffer (`chunk_biomes` data): one biome container per section.
pub fn biomes(data: &[u8], sections: usize, w: Widths) -> Result<Vec<Container>, Error> {
    let mut r = Reader::new(data);
    (0..sections).map(|_| read_biomes(&mut r, w)).collect()
}

/// A decoded `map_chunk` (level_chunk_with_light): the column, its data buffer and its block entities.
#[derive(Clone, Debug)]
pub struct MapChunk<'a> {
    pub x: i32,
    pub z: i32,
    pub data: &'a [u8],
    pub entities: Vec<BlockEntity>,
}

/// Decode a `map_chunk` body (packet id 0x27 on 767): x, z, heightmaps (skipped), chunk data, block entities, light (parsed, dropped).
pub fn map_chunk(b: &[u8]) -> Result<MapChunk<'_>, Error> {
    let mut r = Reader::new(b);
    let x = r.i32()?;
    let z = r.i32()?;
    r.skip_nbt()?;
    let n = r.count(1)?;
    let data = r.bytes(n)?;
    let ne = r.count(4)?;
    let mut entities = Vec::with_capacity(ne);
    for _ in 0..ne {
        let xz = r.u8()?;
        let y = r.i16()? as i32;
        let kind = r.varint()?;
        let nbt = r.nbt()?.map(Box::from);
        entities.push(BlockEntity {
            x: xz >> 4,
            y,
            z: xz & 15,
            kind,
            nbt,
        });
    }
    for _ in 0..4 {
        let n = r.count(8)?;
        r.bytes(n * 8)?;
    }
    for _ in 0..2 {
        let n = r.count(1)?;
        for _ in 0..n {
            let len = r.count(1)?;
            r.bytes(len)?;
        }
    }
    Ok(MapChunk {
        x,
        z,
        data,
        entities,
    })
}

/// Decode an `unload_chunk` (forget level chunk) body: (chunk x, chunk z) (the packet holds z first).
pub fn unload_chunk(b: &[u8]) -> Result<(i32, i32), Error> {
    let mut r = Reader::new(b);
    let z = r.i32()?;
    let x = r.i32()?;
    Ok((x, z))
}

/// Decode a `block_change` body: (x, y, z, state id).
pub fn block_change(b: &[u8]) -> Result<(i32, i32, i32, u32), Error> {
    let mut r = Reader::new(b);
    let (x, y, z) = r.position()?;
    Ok((x, y, z, r.varint()? as u32))
}

/// Decode a `multi_block_change` body: the section (x, y, z in sections) and every record as (x, y, z, state) in world cells,
/// in packet order (mineflayer applies them in that order).
pub fn multi_block_change(b: &[u8]) -> Result<Vec<(i32, i32, i32, u32)>, Error> {
    let mut r = Reader::new(b);
    let v = r.i64()?;
    let (sx, sy, sz) = (
        (v >> 42) as i32,
        (v << 44 >> 44) as i32,
        (v << 22 >> 42) as i32,
    );
    let n = r.count(1)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let e = r.varlong()?;
        out.push((
            sx * 16 + ((e >> 8) & 15) as i32,
            sy * 16 + (e & 15) as i32,
            sz * 16 + ((e >> 4) & 15) as i32,
            (e >> 12) as u32,
        ));
    }
    Ok(out)
}

/// One column of a `chunk_biomes` packet: chunk x, chunk z, its raw biome buffer.
pub type BiomesOf<'a> = (i32, i32, &'a [u8]);

/// Decode a `chunk_biomes` body: per column (x, z, the raw biome buffer for [`biomes`]).
pub fn chunk_biomes(b: &[u8]) -> Result<Vec<BiomesOf<'_>>, Error> {
    let mut r = Reader::new(b);
    let n = r.count(9)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let z = r.i32()?;
        let x = r.i32()?;
        let len = r.count(1)?;
        out.push((x, z, r.bytes(len)?));
    }
    Ok(out)
}

/// A `tile_entity_data` packet: x, y, z, block entity type, raw NBT (`None`: TAG_End).
pub type EntityData<'a> = (i32, i32, i32, i32, Option<&'a [u8]>);

/// Decode a `tile_entity_data` (block entity data) body: (x, y, z, type, raw NBT or `None` for TAG_End = remove).
pub fn block_entity_data(b: &[u8]) -> Result<EntityData<'_>, Error> {
    let mut r = Reader::new(b);
    let (x, y, z) = r.position()?;
    let kind = r.varint()?;
    Ok((x, y, z, kind, r.nbt()?))
}

/// The block-section sizes the decoders above assume (for tests and callers that size buffers).
pub const SECTION_CELLS: u32 = BLOCK_CAP;
pub const SECTION_BIOMES: u32 = BIOME_CAP;

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(o: &mut Vec<u8>, v: i64) {
        let mut v = v as u64;
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                o.push(b);
                return;
            }
            o.push(b | 0x80);
        }
    }

    #[test]
    fn positions_and_records() {
        let pack = |x: i64, y: i64, z: i64| {
            ((x & 0x3ff_ffff) << 38) | ((z & 0x3ff_ffff) << 12) | (y & 0xfff)
        };
        let mut b = pack(-33, -64, 70_000).to_be_bytes().to_vec();
        varint(&mut b, 27_000);
        assert_eq!(block_change(&b), Ok((-33, -64, 70_000, 27_000)));
        let sec = ((-3i64 & 0x3f_ffff) << 42) | ((5i64 & 0x3f_ffff) << 20) | (-4i64 & 0xf_ffff);
        let mut m = sec.to_be_bytes().to_vec();
        varint(&mut m, 2);
        varint(&mut m, (9i64 << 12) | (1 << 8) | (2 << 4) | 3);
        varint(&mut m, (26_000i64 << 12) | (15 << 8) | (15 << 4) | 15);
        assert_eq!(
            multi_block_change(&m),
            Ok(vec![(-47, -61, 82, 9), (-33, -49, 95, 26_000)])
        );
        assert!(multi_block_change(&m[..m.len() - 1]).is_err());
    }

    #[test]
    fn nbt_skip_and_reject() {
        // compound { "a": list<int>[1,2], "b": string "hi" } end
        let mut b = vec![10, 9, 0, 1, b'a', 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2];
        b.extend([8, 0, 1, b'b', 0, 2, b'h', b'i', 0, 0xaa]);
        let mut r = Reader::new(&b);
        assert_eq!(r.nbt().map(|o| o.map(<[u8]>::len)), Ok(Some(b.len() - 1)));
        assert_eq!(r.left(), 1);
        assert!(Reader::new(&[10, 7, 0, 0, 0x7f, 0, 0, 0])
            .skip_nbt()
            .is_err());
        assert!(Reader::new(&[13]).skip_nbt().is_err());
        assert_eq!(Reader::new(&[0]).nbt(), Ok(None));
        // a deep chain of lists is refused, not a stack overflow
        let mut deep = vec![9u8];
        for _ in 0..2000 {
            deep.extend([9, 0, 0, 0, 1]);
        }
        assert!(Reader::new(&deep).skip_nbt().is_err());
    }

    #[test]
    fn bogus_counts_do_not_allocate() {
        let mut b = vec![0u8; 8];
        b.push(0); // heightmaps: TAG_End
        varint(&mut b, i32::MAX as i64);
        assert!(map_chunk(&b).is_err());
        assert!(column(
            &[0, 0, 9, 0xff, 0xff, 0xff, 0xff, 0x07],
            1,
            Widths {
                state_bits: 15,
                biome_bits: 7
            }
        )
        .is_err());
    }
}
