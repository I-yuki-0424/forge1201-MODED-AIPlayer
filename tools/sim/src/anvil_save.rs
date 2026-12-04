//! Writing anvil files (unit SV): RegionFile's layout (a 4 KiB table of locations, sector offset << 8 | sector count; a 4 KiB table of
//! timestamps; each chunk at its sectors as the length + 1, the compression type and the data, padded to whole sectors; a chunk of 256
//! sectors or more goes to an external c.X.Z.mcc file behind a 5-byte stub with the type's bit 128), compression type 2 (zlib), and the
//! PalettedContainer packing of the chunk sections (block_states and biomes: the palette in first-occurrence order of the index order,
//! as PalettedContainer.pack rebuilds it on every save; the bits by Strategy.calculateBitsForSerialization; entries never span longs,
//! SimpleBitStorage). The chunk, entity and POI trees themselves are built by serve/save.rs.
use crate::data::Data;
use crate::nbt::{self, N};
use std::io::Write;

/// One chunk as stored: the compression type and its data, and the timestamp.
pub type Raw = (Vec<u8>, u32);

/// The chunks of a region file (index lz * 32 + lx) as they are stored, external .mcc chunks read in; None when the file is missing.
pub fn read_raw(path: &str) -> Option<Vec<Option<Raw>>> {
    let f = std::fs::read(path).ok()?;
    if f.len() < 8192 { return None; }
    let be = |i: usize| u32::from_be_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]]);
    let dir = std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let (rx, rz) = region_xz(path).unwrap_or((0, 0));
    Some((0..1024).map(|i| {
        let o = be(4 * i);
        if o == 0 { return None; }
        let at = (o >> 8) as usize * 4096;
        if at + 5 > f.len() { return None; }
        let len = be(at) as usize;
        if len < 1 || at + 4 + len > f.len() { return None; }
        let ty = f[at + 4];
        let ts = be(4096 + 4 * i);
        if ty & 128 != 0 {
            let (cx, cz) = (rx * 32 + (i % 32) as i32, rz * 32 + (i / 32) as i32);
            let ext = std::fs::read(dir.join(format!("c.{}.{}.mcc", cx, cz))).ok()?;
            let mut v = vec![ty & 127]; v.extend(ext); return Some((v, ts));
        }
        Some((f[at + 4..at + 4 + len].to_vec(), ts))
    }).collect())
}
/// The region coordinates of a file named r.X.Z.mca.
pub fn region_xz(path: &str) -> Option<(i32, i32)> {
    let n = std::path::Path::new(path).file_name()?.to_str()?;
    let mut p = n.strip_prefix("r.")?.strip_suffix(".mca")?.split('.');
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?))
}
/// RegionFile.write of every chunk, first fit from sector 2 in index order; a chunk of 256 sectors or more as an external file. A file
/// with no chunk is removed (RegionFileStorage keeps none for an empty region only when it never existed; here: not written).
pub fn write_region(path: &str, chunks: &[Option<Raw>]) -> Result<(), String> {
    if chunks.iter().all(|c| c.is_none()) { let _ = std::fs::remove_file(path); return Ok(()); }
    let dir = std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    let (rx, rz) = region_xz(path).unwrap_or((0, 0));
    let mut f = vec![0u8; 8192];
    for (i, c) in chunks.iter().enumerate().take(1024) {
        let Some((data, ts)) = c else { continue };
        if data.is_empty() { continue; }
        let mut body = ((data.len()) as u32).to_be_bytes().to_vec(); body.extend_from_slice(data);
        let mut sectors = (body.len() + 4095) / 4096;
        if sectors >= 256 {
            // RegionFile.createExternalStub: the data in c.X.Z.mcc, a stub of length 1 and the type | 128
            let (cx, cz) = (rx * 32 + (i % 32) as i32, rz * 32 + (i / 32) as i32);
            std::fs::write(dir.join(format!("c.{}.{}.mcc", cx, cz)), &data[1..]).map_err(|e| e.to_string())?;
            body = vec![0, 0, 0, 1, data[0] | 128]; sectors = 1;
        }
        let at = f.len() / 4096;
        f[4 * i..4 * i + 4].copy_from_slice(&((at as u32) << 8 | sectors as u32).to_be_bytes());
        f[4096 + 4 * i..4096 + 4 * i + 4].copy_from_slice(&ts.to_be_bytes());
        body.resize(sectors * 4096, 0);
        f.extend_from_slice(&body);
    }
    let tmp = format!("{}.tmp", path);
    std::fs::File::create(&tmp).and_then(|mut o| o.write_all(&f)).map_err(|e| format!("{}: {}", tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {}", path, e))
}
/// A tree as region files store it (compression type 2, zlib).
pub fn compress(n: &N) -> Vec<u8> { let mut v = vec![2]; v.extend(crate::deflate::zlib(&nbt::write(n))); v }
/// A stored chunk back into its tree (types 1 gzip, 2 zlib, 3 none).
pub fn decompress(raw: &[u8]) -> Option<N> {
    let (t, d) = raw.split_first()?;
    let b = match t & 127 { 1 => crate::rsupport::gunzip(d).ok()?, 2 => crate::inflate::zlib(d).ok()?, 3 => d.to_vec(), _ => return None };
    nbt::parse(&b).ok()
}
/// SimpleBitStorage(bits, size, values).getRaw: `64 / bits` values per long, low bits first, none spanning two longs.
pub fn pack(vals: &[u32], bits: usize) -> Vec<i64> {
    let per = 64 / bits;
    let mut out = vec![0i64; vals.len().div_ceil(per)];
    for (i, &v) in vals.iter().enumerate() { out[i / per] |= ((v as u64 & ((1u64 << bits) - 1)) << ((i % per) * bits)) as i64; }
    out
}
/// Mth.ceillog2.
pub fn ceillog2(n: usize) -> usize { if n <= 1 { 0 } else { (usize::BITS - (n - 1).leading_zeros()) as usize } }
/// First-occurrence palette of `vals` (PalettedContainer.pack's swapPalette into a new HashMapPalette) and the indexes.
fn palette<T: Copy + PartialEq>(vals: &[T]) -> (Vec<T>, Vec<u32>) {
    let mut pal: Vec<T> = vec![];
    let ix = vals.iter().map(|v| match pal.iter().position(|p| p == v) { Some(i) => i as u32, None => { pal.push(*v); (pal.len() - 1) as u32 } }).collect();
    (pal, ix)
}
/// The namespaced name of a block or biome.
pub fn ns(n: &str) -> String { if n.contains(':') { n.to_string() } else { format!("minecraft:{}", n) } }
/// NbtUtils.writeBlockState: Name and, when the block has any, Properties in the state definition's order.
pub fn state_tag(d: &Data, id: u16) -> N {
    let mut v = vec![("Name".to_string(), N::Str(ns(&d.block(id).name)))];
    let props = d.props_of_state(id);
    if !props.is_empty() { v.push(("Properties".into(), N::Comp(props.into_iter().map(|(k, x)| (k, N::Str(x))).collect()))); }
    N::Comp(v)
}
/// ChunkSerializer.BLOCK_STATE_CODEC of a section's 4096 states (index y << 8 | z << 4 | x): SECTION_STATES' bits (0 for one entry, then at
/// least 4).
pub fn states_tag(d: &Data, blocks: &[u16]) -> N {
    let (pal, ix) = palette(blocks);
    let j = ceillog2(pal.len());
    let bits = match j { 0 => 0, 1..=4 => 4, _ => j };
    let mut v = vec![("palette".to_string(), N::List(pal.iter().map(|&b| state_tag(d, b)).collect()))];
    if bits > 0 { v.push(("data".into(), N::Longs(pack(&ix, bits)))); }
    N::Comp(v)
}
/// The biome codec of a section's 64 quarter cells (index y << 4 | z << 2 | x): SECTION_BIOMES' bits (ceillog2 of the palette size).
pub fn biomes_tag(names: &[String], cells: &[u16]) -> N {
    let (pal, ix) = palette(cells);
    let bits = ceillog2(pal.len());
    let name = |i: u16| N::Str(ns(names.get(i as usize).map_or("plains", |s| s.as_str())));
    let mut v = vec![("palette".to_string(), N::List(pal.iter().map(|&b| name(b)).collect()))];
    if bits > 0 { v.push(("data".into(), N::Longs(pack(&ix, bits)))); }
    N::Comp(v)
}
/// Heightmap.setRawData's layout: 256 columns (index z * 16 + x) of `y + 1 - minY`, ceillog2(height + 1) bits each.
pub fn heightmap(cols: &[i32; 256], min_y: i32, height: i32) -> N {
    let bits = ceillog2(height as usize + 1);
    N::Longs(pack(&cols.iter().map(|&y| (y - min_y).max(0) as u32).collect::<Vec<_>>(), bits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::comp;
    /// A section with a palette of two packs at 4 bits and reads back through anvil.rs; five states take 4 bits (linear), nine take
    /// ceillog2 = 4, seventeen take 5 (hash map); biomes take ceillog2 bits; a region file round-trips with timestamps and an external chunk.
    #[test]
    fn sections_and_region_files_svsave() {
        let d = crate::serve::tests::d();
        let (stone, dirt) = (d.bid("stone"), d.bid("dirt"));
        let blocks: Vec<u16> = (0..4096).map(|i| if i % 3 == 0 { dirt } else { stone }).collect();
        let t = states_tag(&d, &blocks);
        assert_eq!(t.get("palette").map(|p| p.list().len()), Some(2));
        assert_eq!(t.get("palette").and_then(|p| p.list()[0].get("Name")).map(|n| n.str()), Some("minecraft:dirt"));
        assert!(matches!(t.get("data"), Some(N::Longs(l)) if l.len() == 256));
        let one = states_tag(&d, &[stone; 4096]);
        assert!(one.get("data").is_none());
        let sec = comp(vec![("Y", N::Byte(0)), ("block_states", t)]);
        let root = comp(vec![("Status", N::Str("minecraft:full".into())), ("sections", N::List(vec![sec]))]);
        let mut unk = std::collections::HashMap::new();
        let ch = crate::anvil::chunk_sections(&root, &d, &mut unk).expect("chunk");
        for i in [0usize, 1, 2, 3, 4095] { assert_eq!(ch.secs[4].get(i), blocks[i]); }
        assert_eq!(ceillog2(1), 0); assert_eq!(ceillog2(2), 1); assert_eq!(ceillog2(5), 3); assert_eq!(ceillog2(17), 5);
        let names: Vec<String> = ["plains", "desert", "forest"].iter().map(|s| s.to_string()).collect();
        let cells: Vec<u16> = (0..64).map(|i| (i % 3) as u16).collect();
        let b = biomes_tag(&names, &cells);
        assert!(matches!(b.get("data"), Some(N::Longs(l)) if l.len() == 2));
        let root = comp(vec![("Status", N::Str("minecraft:full".into())), ("sections", N::List(vec![comp(vec![("Y", N::Byte(-4)), ("biomes", b)])]))]);
        let mut nm = vec![];
        let bio = crate::anvil::chunk_biomes(&root, &mut nm).expect("biomes");
        assert_eq!(nm, ["plains", "desert", "forest"]);
        assert_eq!(bio[0][..6], [0, 1, 2, 0, 1, 2]);
        // a region file: a small chunk, a large one (external), back through Region and read_raw
        let dir = std::env::temp_dir().join(format!("svsave-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("r.-1.2.mca").display().to_string();
        let small = comp(vec![("xPos", N::Int(-31)), ("v", N::Str("a".into()))]);
        let mut r = 7u64;
        let big = comp(vec![("noise", N::Longs((0..200_000).map(|_| { r ^= r << 13; r ^= r >> 7; r ^= r << 17; r as i64 }).collect()))]);
        let mut chunks: Vec<Option<Raw>> = vec![None; 1024];
        chunks[1] = Some((compress(&small), 1234)); chunks[33] = Some((compress(&big), 99));
        write_region(&path, &chunks).expect("write");
        let mut reg = crate::anvil::Region::open(&path).expect("open");
        assert!(nbt::same(&reg.chunk_nbt(1, 0).expect("read").expect("chunk"), &small, 0.0));
        let raw = read_raw(&path).expect("raw");
        assert_eq!(raw[1].as_ref().map(|x| x.1), Some(1234));
        assert!(nbt::same(&decompress(&raw[33].as_ref().expect("big").0).expect("big"), &big, 0.0));
        assert!(dir.join("c.-31.65.mcc").exists());
        assert_eq!(std::fs::metadata(&path).map(|m| m.len() % 4096).ok(), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
