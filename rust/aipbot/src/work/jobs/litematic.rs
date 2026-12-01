//! Port of src/work/jobs/litematic.js: Litematica's `.litematic` (gzip NBT; what Syncmatica transfers) read into a Blueprint, placements with
//! mirror and rotation, the material list. Everything is validated: the file may come from any player of a server.

use super::blueprint::{self as bpm, Blueprint, BpBlock, CellMap, PState};
use crate::proto::nbt::Nbt;
use crate::work::nbtfile::{self, entries, js_number, js_string, list, FileRes};
use crate::work::pat::{bare, dot_suffix, is_air_ns, no_lt};
use std::collections::HashMap;
use std::sync::Arc;

pub const MAX_VOLUME: f64 = 64.0 * 1024.0 * 1024.0;

/// `meta` of a parsed file (numbers as JS has them: `Number(...)` of the tag, absent = None).
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub name: String,
    pub author: String,
    pub version: f64,
    pub data_version: Option<f64>,
    pub total_blocks: Option<f64>,
    pub total_volume: Option<f64>,
    pub enclosing: Option<[f64; 3]>,
}

/// One region: its name, Position, |Size|, minimum corner, palette, the palette index of every cell (x fastest, then z, then y), tile entities by local cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub name: String,
    pub pos: [i32; 3],
    pub size: [i32; 3],
    pub min: [i32; 3],
    pub palette: Vec<PState>,
    pub idx: Vec<u32>,
    pub tiles: HashMap<(i32, i32, i32), Arc<Nbt>>,
    pub entities: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub meta: Meta,
    pub regions: Vec<Region>,
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn vec3(c: Option<&Nbt>, what: &str) -> FileRes<[f64; 3]> {
    let c = c.ok_or_else(|| format!("{what} missing"))?;
    let g = |k: &str| {
        c.get(k)
            .map(js_number)
            .ok_or_else(|| format!("{what}.{k} missing"))
    };
    Ok([g("x")?, g("y")?, g("z")?])
}
fn int3(v: [f64; 3], what: &str) -> FileRes<[i32; 3]> {
    if v.iter().any(|x| x.fract() != 0.0 || x.abs() > 1.0e9) {
        return Err(format!("{what}: not integers"));
    }
    Ok(v.map(|x| x as i32))
}

/// `unpack(states, paletteLen, volume)`: Litematica's packing, no padding across longs, `bits = max(2, ceil(log2(len)))`.
pub fn unpack(states: &[u64], palette_len: usize, volume: usize) -> FileRes<Vec<u32>> {
    let mut bits = 0u32;
    while (1usize << bits) < palette_len.max(1) {
        bits += 1;
    }
    let bits = bits.max(2);
    let need = (volume as u128 * bits as u128).div_ceil(64) as usize;
    if states.len() < need {
        return Err(format!(
            "block state array too short ({} longs for {volume} cells of {bits} bits)",
            states.len()
        ));
    }
    let mask = (1u64 << bits) - 1;
    let mut out = Vec::with_capacity(volume);
    for i in 0..volume {
        let bit = i as u64 * bits as u64;
        let w = (bit / 64) as usize;
        let off = (bit % 64) as u32;
        let mut v = states[w] >> off;
        if off + bits > 64 {
            v |= states[w + 1] << (64 - off);
        }
        let s = (v & mask) as usize;
        if s >= palette_len {
            return Err(format!(
                "block state index {s} outside the palette of {palette_len}"
            ));
        }
        out.push(s as u32);
    }
    Ok(out)
}

/// `parse(buf)`: { meta, regions } without merging.
pub fn parse(buf: &[u8]) -> FileRes<Parsed> {
    if buf.len() < 32 || buf.len() > 64 * 1024 * 1024 {
        return Err("not a litematic file (size)".into());
    }
    let root = nbtfile::read_file(buf, 512 * 1024 * 1024)
        .map_err(|e| format!("not an NBT file: {}", head(&e, 120)))?;
    let (Some(regions), Some(md), Some(ver)) = (
        root.get("Regions"),
        root.get("Metadata"),
        root.get("Version"),
    ) else {
        return Err("not a litematic file (Regions/Metadata/Version missing)".into());
    };
    let version = js_number(ver);
    if version < 4.0 || version > 7.0 {
        return Err(format!(
            "litematic version {} is not supported (4..7)",
            crate::work::js::num_str(version)
        ));
    }
    let opt = |k: &str| md.get(k).map(js_number);
    let meta = Meta {
        name: md.get("Name").map(js_string).unwrap_or_default(),
        author: md.get("Author").map(js_string).unwrap_or_default(),
        version,
        data_version: root.get("MinecraftDataVersion").map(js_number),
        total_blocks: opt("TotalBlocks"),
        total_volume: opt("TotalVolume"),
        enclosing: match md.get("EnclosingSize") {
            Some(e) => Some(vec3(Some(e), "EnclosingSize")?),
            None => None,
        },
    };
    let mut out = Vec::new();
    for (name, r) in entries(regions) {
        let pos = int3(vec3(r.get("Position"), "Position")?, "Position")?;
        let size = int3(vec3(r.get("Size"), "Size")?, "Size")?;
        let (ax, ay, az) = (
            size[0].unsigned_abs() as f64,
            size[1].unsigned_abs() as f64,
            size[2].unsigned_abs() as f64,
        );
        let volume = ax * ay * az;
        if ax == 0.0
            || ay == 0.0
            || az == 0.0
            || volume > MAX_VOLUME
            || ax.max(ay).max(az) > bpm::MAX_SIDE as f64
        {
            return Err(format!(
                "region {}: bad size {}x{}x{}",
                bpm::json_str(name),
                size[0],
                size[1],
                size[2]
            ));
        }
        let pal_tag = r
            .get("BlockStatePalette")
            .ok_or("BlockStatePalette missing")?;
        let mut palette = Vec::new();
        for p in list(pal_tag) {
            let nm = p.get("Name").ok_or("palette entry without Name")?;
            palette.push(PState {
                name: js_string(nm),
                props: bpm::palette_props(p),
            });
        }
        if palette.is_empty() {
            return Err(format!("region {}: empty palette", bpm::json_str(name)));
        }
        let states: Vec<u64> = match r.get("BlockStates") {
            Some(Nbt::LongArray(a)) => a.iter().map(|v| *v as u64).collect(),
            _ => return Err("BlockStates is not a long array".into()),
        };
        let idx = unpack(&states, palette.len(), volume as usize)?;
        let mut tiles = HashMap::new();
        if let Some(t) = r.get("TileEntities") {
            for t in list(t) {
                let c = int3(vec3(Some(t), "TileEntity")?, "TileEntity")?;
                tiles.insert((c[0], c[1], c[2]), Arc::new(t.clone()));
            }
        }
        let entities = r.get("Entities").map(|e| list(e).len()).unwrap_or(0);
        let (sx, sy, sz) = (ax as i32, ay as i32, az as i32);
        let min = [
            pos[0] + if size[0] < 0 { size[0] + 1 } else { 0 },
            pos[1] + if size[1] < 0 { size[1] + 1 } else { 0 },
            pos[2] + if size[2] < 0 { size[2] + 1 } else { 0 },
        ];
        out.push(Region {
            name: name.to_string(),
            pos,
            size: [sx, sy, sz],
            min,
            palette,
            idx,
            tiles,
            entities,
        });
    }
    if out.is_empty() {
        return Err("litematic without regions".into());
    }
    Ok(Parsed { meta, regions: out })
}

/// `toBlueprint(parsed, {keepAir})`: every region at its offset from the common minimum corner; later regions overwrite earlier ones except with air.
pub fn to_blueprint(parsed: &Parsed, keep_air: bool) -> FileRes<Blueprint> {
    let rs = &parsed.regions;
    let mn = |k: usize| rs.iter().map(|r| r.min[k]).min().unwrap_or(0);
    let mx = |k: usize| rs.iter().map(|r| r.min[k] + r.size[k]).max().unwrap_or(0);
    let o = [mn(0), mn(1), mn(2)];
    let size = [mx(0) - o[0], mx(1) - o[1], mx(2) - o[2]];
    if size.iter().any(|s| *s > bpm::MAX_SIDE) {
        return Err(format!(
            "the enclosing box {}x{}x{} is larger than {}",
            size[0],
            size[1],
            size[2],
            bpm::MAX_SIDE
        ));
    }
    let mut palette: Vec<PState> = Vec::new();
    let mut pidx: HashMap<String, u32> = HashMap::new();
    let mut cells = CellMap::default();
    for r in rs {
        let map: Vec<u32> = r
            .palette
            .iter()
            .map(|p| {
                *pidx
                    .entry(bpm::key_of(&p.name, &p.props))
                    .or_insert_with(|| {
                        palette.push(p.clone());
                        (palette.len() - 1) as u32
                    })
            })
            .collect();
        let air: Vec<bool> = r.palette.iter().map(|p| is_air_ns(&p.name)).collect();
        let mut i = 0usize;
        for y in 0..r.size[1] {
            for z in 0..r.size[2] {
                for x in 0..r.size[0] {
                    let s = r.idx[i] as usize;
                    i += 1;
                    let (cx, cy, cz) = (
                        x + r.min[0] - o[0],
                        y + r.min[1] - o[1],
                        z + r.min[2] - o[2],
                    );
                    if air[s] && (!keep_air || cells.has((cx, cy, cz))) {
                        continue;
                    }
                    cells.set(BpBlock {
                        x: cx,
                        y: cy,
                        z: cz,
                        s: map[s],
                        nbt: r.tiles.get(&(x, y, z)).cloned(),
                    });
                }
            }
        }
    }
    let dv = parsed
        .meta
        .data_version
        .filter(|v| *v != 0.0 && !v.is_nan())
        .unwrap_or(0.0);
    let bp = Blueprint {
        size,
        palette,
        blocks: cells.cells,
        entities: Vec::new(),
        data_version: dv as i32,
        offset: Some(o),
    };
    Ok(bpm::compact(&bp))
}

/// A placement as Syncmatica shares it: origin, rotation, mirror (sub-regions are not applied, only counted).
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub pos: [i32; 3],
    pub rotation: String,
    pub mirror: String,
    pub sub_regions: usize,
}

/// `place(parsed, placement, opts)` -> (bp, origin = the world cell of the blueprint's 0,0,0, ignored sub-regions).
pub fn place(
    parsed: &Parsed,
    pl: &Placement,
    keep_air: bool,
) -> FileRes<(Blueprint, [i32; 3], usize)> {
    let rot = match if pl.rotation.is_empty() {
        "NONE"
    } else {
        pl.rotation.as_str()
    } {
        "NONE" => 0,
        "CLOCKWISE_90" => 1,
        "CLOCKWISE_180" => 2,
        "COUNTERCLOCKWISE_90" => 3,
        _ => return Err(format!("unknown rotation {}", pl.rotation)),
    };
    let m = if pl.mirror.is_empty() {
        "NONE"
    } else {
        pl.mirror.as_str()
    };
    if !matches!(m, "NONE" | "LEFT_RIGHT" | "FRONT_BACK") {
        return Err(format!("unknown mirror {}", pl.mirror));
    }
    let mut bp = to_blueprint(parsed, keep_air)?;
    let mut off = bp.offset.unwrap_or([0, 0, 0]);
    if m == "LEFT_RIGHT" {
        bp = bpm::mirror(&bp, "z")?;
        off[2] = -(off[2] + bp.size[2] - 1);
    } else if m == "FRONT_BACK" {
        bp = bpm::mirror(&bp, "x")?;
        off[0] = -(off[0] + bp.size[0] - 1);
    }
    for _ in 0..rot {
        let sz = bp.size[2];
        off = [-(off[2] + sz - 1), off[1], off[0]];
        bp = bpm::rotate(&bp, 1.0);
    }
    let origin = [pl.pos[0] + off[0], pl.pos[1] + off[1], pl.pos[2] + off[2]];
    Ok((bp, origin, pl.sub_regions))
}

/// `read(buf, opts)`.
pub fn read(buf: &[u8], keep_air: bool) -> FileRes<Blueprint> {
    to_blueprint(&parse(buf)?, keep_air)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `isLitematic(buf)`: gzip NBT naming Regions and MinecraftDataVersion (a structure `.nbt` names neither). JS inflates the first MiB of the
/// compressed bytes with a sync flush; here a file of up to 1 MiB is inflated whole (the same bytes), a larger one whole up to 512 MiB of output
/// (the names are near the start of every litematic: work-data.md section 6).
pub fn is_litematic(buf: &[u8]) -> bool {
    let raw;
    let b = if buf.len() >= 2 && buf[0] == 0x1f && buf[1] == 0x8b {
        match nbtfile::gunzip_limit(buf, 512 * 1024 * 1024) {
            Ok(r) => {
                raw = r;
                &raw[..]
            }
            Err(_) => return false,
        }
    } else {
        buf
    };
    contains(b, b"Regions") && contains(b, b"MinecraftDataVersion")
}

/// `NO_ITEM`: blocks no item stands for.
pub fn no_item(name: &str) -> bool {
    matches!(
        bare(name),
        "water"
            | "lava"
            | "bubble_column"
            | "fire"
            | "soul_fire"
            | "piston_head"
            | "moving_piston"
            | "nether_portal"
            | "end_portal"
            | "end_gateway"
            | "frosted_ice"
            | "kelp_plant"
            | "tall_seagrass"
            | "cave_vines_plant"
            | "weeping_vines_plant"
            | "twisting_vines_plant"
    )
}

fn item_rename(nm: &str) -> Option<&'static str> {
    Some(match nm {
        "redstone_wire" => "redstone",
        "wall_torch" => "torch",
        "redstone_wall_torch" => "redstone_torch",
        "soul_wall_torch" => "soul_torch",
        "tripwire" => "string",
        "bamboo_sapling" => "bamboo",
        _ => return None,
    })
}

/// `nm.replace(/^(.*)_wall_(sign|banner|head|hanging_sign)$/, '$1_$2')`.
pub fn unwall(nm: &str) -> String {
    for (i, _) in nm
        .match_indices("_wall_")
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let suf = &nm[i + 6..];
        if matches!(suf, "sign" | "banner" | "head" | "hanging_sign") && no_lt(&nm[..i]) {
            return format!("{}_{suf}", &nm[..i]);
        }
    }
    nm.to_string()
}

fn item_name(name: &str, nm: &str) -> String {
    let ns = if name.contains(':') {
        name.split(':').next().unwrap_or("")
    } else {
        "minecraft"
    };
    let base = match item_rename(nm) {
        Some(r) => r.to_string(),
        None => unwall(nm),
    };
    if ns == "minecraft" {
        base
    } else {
        format!("{ns}:{base}")
    }
}

/// `itemCount(name, props)`: the item a block counts as and how many (Litematica's material list).
pub fn item_count(name: &str, props: &[(String, String)]) -> (Option<String>, f64) {
    use crate::work::js::{get, number_or};
    let nm = bare(name);
    if no_item(name) {
        return (None, 0.0);
    }
    let double_plant = matches!(
        nm,
        "tall_grass"
            | "large_fern"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "tall_seagrass"
    );
    if nm.ends_with("_bed") || nm.ends_with("_door") || double_plant {
        let second = get(props, "part") == Some("head") || get(props, "half") == Some("upper");
        return if second {
            (None, 0.0)
        } else {
            (Some(item_name(name, nm)), 1.0)
        };
    }
    if nm.ends_with("_slab") {
        return (
            Some(item_name(name, nm)),
            if get(props, "type") == Some("double") {
                2.0
            } else {
                1.0
            },
        );
    }
    if nm == "sea_pickle" {
        return (
            Some(item_name(name, nm)),
            number_or(get(props, "pickles"), 1.0),
        );
    }
    if nm == "snow" {
        return (
            Some(item_name(name, nm)),
            number_or(get(props, "layers"), 1.0),
        );
    }
    if nm == "candle" || dot_suffix(nm, "_candle") {
        return (
            Some(item_name(name, nm)),
            number_or(get(props, "candles"), 1.0),
        );
    }
    (Some(item_name(name, nm)), 1.0)
}

/// `materials(bp)`: [(item, n)] most first, then by name.
pub fn materials(bp: &Blueprint) -> Vec<(String, f64)> {
    let mut per: Vec<(String, f64)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for b in &bp.blocks {
        let Some(p) = bp.palette.get(b.s as usize) else {
            continue;
        };
        if is_air_ns(&p.name) {
            continue;
        }
        let (item, n) = item_count(&p.name, &p.props);
        let Some(item) = item else { continue };
        match at.get(&item) {
            Some(&i) => per[i].1 += n,
            None => {
                at.insert(item.clone(), per.len());
                per.push((item, n));
            }
        }
    }
    // b.n - a.n || (a.item < b.item ? -1 : 1); a count that is NaN (a non-numeric `candles` / `pickles` / `layers` of a hand-made file) sorts as 0
    // here: JS's comparator is not an order then, and a total order is required (work-data.md section 6)
    let n = |v: f64| if v.is_nan() { 0.0 } else { v };
    per.sort_by(|a, b| {
        n(b.1)
            .total_cmp(&n(a.1))
            .then_with(|| a.0.encode_utf16().cmp(b.0.encode_utf16()))
    });
    per
}
