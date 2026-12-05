//! Anvil region files (r.X.Z.mca) → chunk sections of block ids.
use crate::data::Data;
use crate::inflate;
use crate::nbt::{self, N};
use crate::tile::{Chunk, Section, SECS};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

pub struct Region { f: File, pub offs: [u32; 1024] }
impl Region {
    pub fn open(path: &str) -> Result<Region, String> {
        let mut f = File::open(path).map_err(|e| format!("{}: {}", path, e))?;
        let mut h = [0u8; 4096];
        f.read_exact(&mut h).map_err(|e| format!("{}: {}", path, e))?;
        let mut offs = [0u32; 1024];
        for i in 0..1024 { offs[i] = u32::from_be_bytes([h[4 * i], h[4 * i + 1], h[4 * i + 2], h[4 * i + 3]]); }
        Ok(Region { f, offs })
    }
    pub fn has(&self, lx: usize, lz: usize) -> bool { self.offs[lz * 32 + lx] != 0 }
    pub fn chunk_nbt(&mut self, lx: usize, lz: usize) -> Result<Option<N>, String> {
        let o = self.offs[lz * 32 + lx];
        if o == 0 { return Ok(None); }
        let sector = (o >> 8) as u64;
        self.f.seek(SeekFrom::Start(sector * 4096)).map_err(|e| e.to_string())?;
        let mut hd = [0u8; 5];
        self.f.read_exact(&mut hd).map_err(|e| e.to_string())?;
        let len = u32::from_be_bytes([hd[0], hd[1], hd[2], hd[3]]) as usize;
        if len < 1 || len > 1 << 24 { return Err("anvil: bad chunk length".into()); }
        let mut buf = vec![0u8; len - 1];
        self.f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        let raw = match hd[4] { 2 => inflate::zlib(&buf)?, 3 => buf, c => return Err(format!("anvil: compression {} unsupported", c)) };
        nbt::parse(&raw).map(Some)
    }
}
/// Section::from_blocks's result (the palette in first-occurrence order; more than 256 entries: raw; one: uniform) with the index of
/// the previous block kept (runs of equal blocks are the common case), unit E2.
pub fn section_from_blocks(b: &[u16]) -> Section {
    let mut pal: Vec<u16> = Vec::new();
    let mut idx: Vec<u8> = Vec::with_capacity(b.len());
    let (mut last, mut li) = (None, 0u8);
    for &x in b {
        if last != Some(x) {
            li = match pal.iter().position(|&p| p == x) { Some(j) => j as u8, None => { pal.push(x); if pal.len() > 256 { return Section::Raw(b.to_vec()); } (pal.len() - 1) as u8 } };
            last = Some(x);
        }
        idx.push(li);
    }
    if pal.len() == 1 { return Section::Uniform(pal[0]); }
    Section::Pal(pal, idx)
}
/// Sections of a fully generated chunk (Status minecraft:full), or None.
pub fn chunk_sections(root: &N, data: &Data, unknown_names: &mut HashMap<String, u32>) -> Option<Chunk> {
    if root.get("Status")?.str() != "minecraft:full" { return None; }
    let mut secs: Vec<Section> = (0..SECS).map(|_| Section::Uniform(data.air)).collect();
    for s in root.get("sections")?.list() {
        let y = s.get("Y").map(|v| v.int()).unwrap_or(99) as i32;
        let si = y + 4;
        if !(0..SECS as i32).contains(&si) { continue; }
        let bs = match s.get("block_states") { Some(b) => b, None => continue };
        let pal: Vec<u16> = bs.get("palette").map(|p| p.list()).unwrap_or(&[]).iter().map(|e| {
            let n = e.get("Name").map(|n| n.str()).unwrap_or("air");
            let n = n.strip_prefix("minecraft:").unwrap_or(n);
            // tables with block states: the palette entry's own state (name + Properties)
            if data.states {
                let props: Vec<(String, String)> = e.get("Properties").map(|p| if let N::Comp(v) = p { v.iter().map(|(k, x)| (k.clone(), x.str().to_string())).collect() } else { vec![] }).unwrap_or_default();
                if let Some(id) = data.state_of(n, &props) { return id; }
            }
            match data.block_ix.get(n) { Some(&i) => i, None => { *unknown_names.entry(n.to_string()).or_insert(0) += 1; if n.contains(':') { data.bid("stone") } else { data.unknown } } }
        }).collect();
        if pal.is_empty() { continue; }
        if pal.len() == 1 { secs[si as usize] = Section::Uniform(pal[0]); continue; }
        let longs = match bs.get("data") { Some(N::Longs(l)) => l, _ => continue };
        let bits = (usize::BITS - (pal.len() - 1).leading_zeros()).max(4) as usize;
        let per = 64 / bits;
        let mask = (1u64 << bits) - 1;
        // unit E2: Section::from_blocks's result (the ids in first-occurrence order, equal ids merged; more than 256: raw) built from the
        // stored indices, each stored palette entry looked up once
        let mut blocks = vec![0u16; 4096];
        let mut remap = vec![u16::MAX; pal.len()];
        let mut npal: Vec<u16> = vec![];
        let mut ix = vec![0u8; 4096];
        for (i, b) in blocks.iter_mut().enumerate() {
            let w = longs.get(i / per).copied().unwrap_or(0) as u64;
            let k = (((w >> ((i % per) * bits)) & mask) as usize).min(pal.len() - 1);
            *b = pal[k];
            if remap[k] == u16::MAX { remap[k] = match npal.iter().position(|&p| p == pal[k]) { Some(j) => j as u16, None => { npal.push(pal[k]); (npal.len() - 1) as u16 } }; }
            ix[i] = remap[k] as u8;
        }
        secs[si as usize] = if npal.len() > 256 { Section::Raw(blocks) } else if npal.len() == 1 { Section::Uniform(npal[0]) } else { Section::Pal(npal, ix) };
    }
    Some(Chunk { secs })
}
/// The biomes of a fully generated chunk (PalettedContainer of 4 x 4 x 4 per section, index y << 4 | z << 2 | x in quarter cells, Mth.ceillog2
/// bits of the palette, entries not spanning longs): per section 64 indexes into `names`, which grows as new biome names are met.
pub fn chunk_biomes(root: &N, names: &mut Vec<String>) -> Option<Vec<[u16; 64]>> {
    if root.get("Status")?.str() != "minecraft:full" { return None; }
    let mut out = vec![[0u16; 64]; SECS];
    for s in root.get("sections")?.list() {
        let si = s.get("Y").map(|v| v.int()).unwrap_or(99) as i32 + 4;
        if !(0..SECS as i32).contains(&si) { continue; }
        let Some(b) = s.get("biomes") else { continue };
        let pal: Vec<u16> = b.get("palette").map(|p| p.list()).unwrap_or(&[]).iter().map(|e| {
            let n = e.str().trim_start_matches("minecraft:").to_string();
            match names.iter().position(|x| *x == n) { Some(i) => i as u16, None => { names.push(n); (names.len() - 1) as u16 } }
        }).collect();
        if pal.is_empty() { continue; }
        if pal.len() == 1 { out[si as usize] = [pal[0]; 64]; continue; }
        let Some(N::Longs(longs)) = b.get("data") else { continue };
        let bits = (usize::BITS - (pal.len() - 1).leading_zeros()) as usize;
        let per = 64 / bits; let mask = (1u64 << bits) - 1;
        for i in 0..64 { let w = longs.get(i / per).copied().unwrap_or(0) as u64; out[si as usize][i] = pal[(((w >> ((i % per) * bits)) & mask) as usize).min(pal.len() - 1)]; }
    }
    Some(out)
}
