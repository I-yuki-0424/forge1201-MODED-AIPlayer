//! Port of src/work/world/mca.js and column.js: a world's region files (Anvil `.mca`) read without a server: the top-down map of a region
//! (the block at the MOTION_BLOCKING height, or the first block below a slice height) and the ground block of one column. Read-only.

use crate::proto::nbt::Nbt;
use crate::work::nbtfile::{self, js_number, js_string, list};
use crate::work::pat::tail_is;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const SIDE: usize = 512;

/// A section's block states: palette names and the packed data (None: one palette entry or no data).
#[derive(Clone, Debug)]
pub struct Sec {
    pub y: f64,
    pub palette: Vec<String>,
    pub data: Option<Vec<u64>>,
    /// `data` was there but no long array: JS throws when it reads it
    pub data_bad: bool,
}

/// `entryAt(sec, i)`: the palette index of block i (0..4095); None where JS throws (data too short).
pub fn entry_at(sec: &Sec, i: usize) -> Option<usize> {
    if sec.data_bad && sec.palette.len() != 1 {
        return None;
    }
    let Some(data) = &sec.data else {
        return Some(0);
    };
    if sec.palette.len() == 1 {
        return Some(0);
    }
    let mut lb = 0u32;
    while (1usize << lb) < sec.palette.len() {
        lb += 1;
    }
    let bits = lb.max(4) as usize;
    let per = 64 / bits;
    let mask = (1u64 << bits) - 1;
    let w = *data.get(i / per)?;
    let shift = (i % per) * bits;
    Some(((w >> shift) & mask) as usize)
}

fn air(n: &str) -> bool {
    tail_is(n, &["air", "cave_air", "void_air"])
}

/// The decoded map of a region.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionMap {
    /// palette names, index i+1 in `idx` (an index past a section's palette reads as None)
    pub names: Vec<Option<String>>,
    pub idx: Vec<u8>,
    pub h: Vec<u8>,
    pub chunks: usize,
    pub skipped: usize,
}

struct Names<'a> {
    names: &'a mut Vec<Option<String>>,
    index: &'a mut HashMap<Option<String>, u8>,
}
impl Names<'_> {
    fn of(&mut self, name: Option<&String>) -> u8 {
        let k = name.cloned();
        if let Some(&n) = self.index.get(&k) {
            return n;
        }
        let n = if self.names.len() >= 255 {
            255
        } else {
            self.names.push(k.clone());
            self.names.len() as u8
        };
        self.index.insert(k, n);
        n
    }
}

/// The sections of a chunk's NBT that have block states, in file order (Err where JS throws: a palette entry without a name, no Y).
fn sections_raw(v: &Nbt) -> Result<Vec<Sec>, ()> {
    let mut out = Vec::new();
    for s in list(v.get("sections").ok_or(())?) {
        let Some(bs) = s.get("block_states") else {
            continue;
        };
        let y = js_number(s.get("Y").ok_or(())?);
        let mut palette = Vec::new();
        for p in list(bs.get("palette").ok_or(())?) {
            palette.push(js_string(p.get("Name").ok_or(())?));
        }
        let (data, data_bad) = match bs.get("data") {
            Some(Nbt::LongArray(a)) => (Some(a.iter().map(|v| *v as u64).collect()), false),
            Some(_) => (None, true),
            None => (None, false),
        };
        out.push(Sec {
            y,
            palette,
            data,
            data_bad,
        });
    }
    Ok(out)
}
/// mca.js: a Map by Y (a later duplicate replaces the earlier one in place).
fn sections(v: &Nbt) -> Result<Vec<(f64, Sec)>, ()> {
    let mut out: Vec<(f64, Sec)> = Vec::new();
    for sec in sections_raw(v)? {
        let y = sec.y;
        match out.iter_mut().find(|e| e.0 == y) {
            Some(e) => e.1 = sec,
            None => out.push((y, sec)),
        }
    }
    Ok(out)
}

fn sec_of(secs: &[(f64, Sec)], y: i32) -> Option<&Sec> {
    let k = (y >> 4) as f64;
    secs.iter().find(|e| e.0 == k).map(|e| &e.1)
}

/// `sliceColumns(secs, minY, top, ...)`: the first block that is not air from y = top downwards.
fn slice_columns(
    secs: &[(f64, Sec)],
    min_y: i32,
    top: i32,
    cx: usize,
    cz: usize,
    names: &mut Names,
    out: &mut RegionMap,
) -> Result<(), ()> {
    let max_sec = secs.iter().map(|e| e.0).fold(f64::NEG_INFINITY, f64::max);
    let start = (top as f64).min(max_sec * 16.0 + 15.0);
    if !start.is_finite() {
        return Ok(());
    }
    let start = start as i32;
    let mut air_sec: HashMap<i64, bool> = HashMap::new();
    for z in 0..16usize {
        for x in 0..16usize {
            let mut y = start;
            while y >= min_y {
                let Some(sec) = sec_of(secs, y) else {
                    y = (y >> 4) * 16 - 1;
                    continue;
                };
                let all_air = *air_sec
                    .entry((y >> 4) as i64)
                    .or_insert_with(|| sec.palette.iter().all(|n| air(n)));
                if all_air {
                    y = (y >> 4) * 16 - 1;
                    continue;
                }
                let e = entry_at(sec, ((y & 15) as usize * 16 + z) * 16 + x).ok_or(())?;
                let name = sec.palette.get(e);
                if name.is_some_and(|n| air(n)) {
                    y -= 1;
                    continue;
                }
                let n = names.of(name);
                let o = (cz * 16 + z) * SIDE + cx * 16 + x;
                out.idx[o] = n;
                out.h[o] = ((y + 64) >> 1).clamp(0, 255) as u8;
                break;
            }
        }
    }
    Ok(())
}

/// `chunkColumns(v, cx, cz, ...)`: Ok(true) when the chunk was drawn, Ok(false) when it is not full or has no heightmap, Err where JS throws.
fn chunk_columns(
    v: &Nbt,
    cx: usize,
    cz: usize,
    names: &mut Names,
    out: &mut RegionMap,
    top: Option<i32>,
) -> Result<bool, ()> {
    let hm = v.get("Heightmaps").and_then(|h| h.get("MOTION_BLOCKING"));
    let (Some(hm), Some(_)) = (hm, v.get("sections")) else {
        return Ok(false);
    };
    if let Some(st) = v.get("Status") {
        let s = js_string(st);
        if !s.is_empty() && s != "minecraft:full" && s != "full" {
            return Ok(false);
        }
    }
    let secs = sections(v)?;
    let ypos = js_number(v.get("yPos").ok_or(())?);
    let min_y = (ypos * 16.0) as i32;
    if let Some(top) = top {
        slice_columns(&secs, min_y, top, cx, cz, names, out)?;
        return Ok(true);
    }
    let max_sec = secs.iter().map(|e| e.0).fold(f64::NEG_INFINITY, f64::max);
    let total = max_sec * 16.0 + 16.0 - min_y as f64;
    if !total.is_finite() || total < 0.0 {
        return Err(());
    }
    let mut hb = 0u32;
    while hb < 40 && ((1u64 << hb) as f64) < total + 1.0 {
        hb += 1;
    }
    if hb >= 32 {
        return Err(()); // (a column over 2^31 blocks high: JS's 32-bit shift would wrap; no world has one)
    }
    let longs: Vec<u64> = match hm {
        Nbt::LongArray(a) => a.iter().map(|v| *v as u64).collect(),
        _ => return Err(()),
    };
    if hb == 0 {
        // every height reads 0 (nothing drawn), but each column's long is still read
        return if longs.is_empty() { Err(()) } else { Ok(true) };
    }
    let hper = 64 / hb as usize;
    let hmask = (1u64 << hb) - 1;
    for z in 0..16usize {
        for x in 0..16usize {
            let i = z * 16 + x;
            let w = *longs.get(i / hper).ok_or(())?;
            let val = ((w >> ((i % hper) * hb as usize)) & hmask) as i32;
            let y = val + min_y - 1;
            let Some(sec) = sec_of(&secs, y) else {
                continue;
            };
            if val == 0 {
                continue;
            }
            let e = entry_at(sec, ((y & 15) as usize * 16 + z) * 16 + x).ok_or(())?;
            let n = names.of(sec.palette.get(e));
            let o = (cz * 16 + z) * SIDE + cx * 16 + x;
            out.idx[o] = n;
            out.h[o] = ((y + 64) >> 1).clamp(0, 255) as u8;
        }
    }
    Ok(true)
}

/// A chunk's body as stored: (compression, the bytes), decompressed.
fn decompress(comp: u8, body: &[u8]) -> Result<Vec<u8>, String> {
    match comp {
        2 => crate::zlib::zlib(body),
        1 => nbtfile::gunzip_limit(body, 512 * 1024 * 1024),
        _ => Ok(body.to_vec()),
    }
}

/// `readRegion(file, top)`: Err when the file cannot be opened.
pub fn read_region(file: &Path, top: Option<i32>) -> Result<RegionMap, String> {
    let mut out = RegionMap {
        names: Vec::new(),
        idx: vec![0; SIDE * SIDE],
        h: vec![0; SIDE * SIDE],
        chunks: 0,
        skipped: 0,
    };
    let mut index: HashMap<Option<String>, u8> = HashMap::new();
    let mut fd = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let size = fd.metadata().map_err(|e| e.to_string())?.len() as usize;
    if size < 8192 {
        return Ok(out);
    }
    let mut hdr = vec![0u8; 8192];
    fd.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    for i in 0..1024usize {
        let off = ((hdr[i * 4] as usize) << 16)
            | ((hdr[i * 4 + 1] as usize) << 8)
            | hdr[i * 4 + 2] as usize;
        let n = hdr[i * 4 + 3] as usize;
        if off == 0 || n == 0 || (off + n) * 4096 > size {
            continue;
        }
        let mut b = vec![0u8; n * 4096];
        if fd.seek(SeekFrom::Start((off * 4096) as u64)).is_err() || fd.read_exact(&mut b).is_err()
        {
            out.skipped += 1;
            continue;
        }
        let len = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let comp = b[4];
        if len < 2 || len as usize > n * 4096 - 4 || comp > 3 {
            out.skipped += 1;
            continue;
        }
        let body = &b[5..4 + len as usize];
        let parsed =
            decompress(comp, body).and_then(|raw| nbtfile::read_named(&raw).map(|(_, v)| v));
        let Ok(v) = parsed else {
            out.skipped += 1;
            continue;
        };
        let mut names = Names {
            names: &mut out.names,
            index: &mut index,
        };
        let mut map = RegionMap {
            names: Vec::new(),
            idx: std::mem::take(&mut out.idx),
            h: std::mem::take(&mut out.h),
            chunks: 0,
            skipped: 0,
        };
        let r = chunk_columns(&v, i & 31, i >> 5, &mut names, &mut map, top);
        out.idx = map.idx;
        out.h = map.h;
        match r {
            Ok(true) => out.chunks += 1,
            Ok(false) => {}
            Err(()) => out.skipped += 1,
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ column.js

/// column.js `NOT_GROUND`: air, fluids, trees, plants and thin things lying on the ground.
pub fn not_ground(n: &str) -> bool {
    tail_is(
        n,
        &[
            "air",
            "cave_air",
            "void_air",
            "water",
            "lava",
            "bubble_column",
            "seagrass",
            "tall_seagrass",
            "kelp",
            "kelp_plant",
            "short_grass",
            "grass",
            "tall_grass",
            "fern",
            "large_fern",
            "dead_bush",
            "snow",
            "vine",
            "glow_lichen",
            "sugar_cane",
            "bamboo",
            "lily_pad",
            "torch",
            "wall_torch",
        ],
    ) || [
        "leaves",
        "hyphae",
        "sapling",
        "flower",
        "tulip",
        "orchid",
        "allium",
        "bluet",
        "daisy",
        "poppy",
        "dandelion",
        "cornflower",
        "lily_of",
        "rose_bush",
        "peony",
        "lilac",
        "sunflower",
    ]
    .iter()
    .any(|s| n.contains(s))
        || [
            "_log",
            "_wood",
            "_stem",
            "_carpet",
            "mushroom",
            "_roots",
            "sprouts",
            "_button",
            "_pressure_plate",
            "rail",
            "_sign",
            "_banner",
        ]
        .iter()
        .any(|s| n.ends_with(s))
}
/// `ground(name)`.
pub fn ground(n: &str) -> bool {
    !not_ground(n)
}

/// `readChunk(dir, x, z)`: the chunk NBT holding x, z from a region folder; Ok(None) when there is none, Err where JS throws.
pub fn read_chunk(dir: &Path, x: i32, z: i32) -> Result<Option<Nbt>, String> {
    let (cx, cz) = (x.div_euclid(16), z.div_euclid(16));
    let file = dir.join(format!("r.{}.{}.mca", cx.div_euclid(32), cz.div_euclid(32)));
    let Ok(mut fd) = std::fs::File::open(&file) else {
        return Ok(None);
    };
    let i = (cx & 31) as u64 + (cz & 31) as u64 * 32;
    let mut hdr = [0u8; 4];
    if fd.seek(SeekFrom::Start(i * 4)).is_err() || read_up_to(&mut fd, &mut hdr) < 4 {
        return Ok(None);
    }
    let off = ((hdr[0] as u64) << 16) | ((hdr[1] as u64) << 8) | hdr[2] as u64;
    let n = hdr[3] as usize;
    if off == 0 || n == 0 {
        return Ok(None);
    }
    let mut b = vec![0u8; n * 4096];
    if fd.seek(SeekFrom::Start(off * 4096)).is_ok() {
        read_up_to(&mut fd, &mut b);
    }
    let len = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let comp = b[4];
    if len < 2 || len as usize > n * 4096 - 4 || comp > 3 {
        return Ok(None);
    }
    let raw = decompress(comp, &b[5..4 + len as usize])?;
    Ok(Some(nbtfile::read_named(&raw)?.1))
}
fn read_up_to(fd: &mut std::fs::File, b: &mut [u8]) -> usize {
    let mut got = 0;
    while got < b.len() {
        match fd.read(&mut b[got..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => got += k,
        }
    }
    got
}

/// `topOfChunk(v, x, z, accept)`: the highest accepted block of a chunk's column: (y, name); Err where JS throws (corrupt data).
pub fn top_of_chunk(
    v: Option<&Nbt>,
    x: i32,
    z: i32,
    accept: &dyn Fn(&str) -> bool,
) -> Result<Option<(i32, String)>, String> {
    let Some(v) = v else { return Ok(None) };
    if v.get("sections").is_none() {
        return Ok(None);
    }
    let mut secs: Vec<Sec> = sections_raw(v).map_err(|_| "corrupt chunk".to_string())?;
    secs.sort_by(|a, b| b.y.total_cmp(&a.y));
    let (lx, lz) = (x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
    for sec in &secs {
        if sec.palette.iter().all(|n| !accept(n)) {
            continue;
        }
        for ly in (0..16usize).rev() {
            let e = entry_at(sec, (ly * 16 + lz) * 16 + lx)
                .ok_or("Cannot read properties of undefined")?;
            let name = sec
                .palette
                .get(e)
                .cloned()
                .unwrap_or_else(|| "undefined".into());
            if accept(&name) {
                return Ok(Some(((sec.y * 16.0) as i32 + ly as i32, name)));
            }
        }
    }
    Ok(None)
}

/// `topAt(dir, x, z, accept)`.
pub fn top_at(
    dir: &Path,
    x: i32,
    z: i32,
    accept: &dyn Fn(&str) -> bool,
) -> Result<Option<(i32, String)>, String> {
    let c = read_chunk(dir, x, z)?;
    top_of_chunk(c.as_ref(), x, z, accept)
}
