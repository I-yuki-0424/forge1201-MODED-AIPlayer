//! Teacher samples from a label world (CIRCUIT-CLASSES-v1 section 3): a void superflat world per label, one sample per chunk. Every chunk
//! of the world's region files that holds a non-air block is one sample: its blocks relative to their own bounding box, its block entities
//! (the filter items of a sorter are part of what it is), the label (the world's folder name unless given). Barrier blocks are ignored (the
//! label server's spawn platform).

use super::wild;
use crate::proto::json::Json;
use crate::proto::nbt::Nbt;
use crate::work::jobs::blueprint::{Blueprint, BpBlock, PState};
use crate::work::nbtfile::{js_number, js_string, list};
use crate::work::pat::is_air_ns;
use crate::work::world::mca::{entry_at, read_chunk, Sec};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// One teacher sample.
#[derive(Clone, Debug)]
pub struct Sample {
    pub label: String,
    pub world: String,
    pub chunk: (i32, i32),
    /// world position of the sample's (0, 0, 0)
    pub origin: [i32; 3],
    pub bp: Blueprint,
}

/// The block states of a chunk's NBT: (world x, y, z, state) for every non-air block.
pub fn chunk_blocks(v: &Nbt, cx: i32, cz: i32) -> Vec<(i32, i32, i32, PState)> {
    let mut out = Vec::new();
    let Some(secs) = v.get("sections") else {
        return out;
    };
    for s in list(secs) {
        let Some(bs) = s.get("block_states") else {
            continue;
        };
        let Some(y) = s.get("Y").map(js_number) else {
            continue;
        };
        let mut palette: Vec<PState> = Vec::new();
        for p in list(bs.get("palette").unwrap_or(&Nbt::End)) {
            let name = p.get("Name").map(js_string).unwrap_or_default();
            let props = match p.get("Properties") {
                Some(Nbt::Compound(m)) => {
                    m.iter().map(|(k, v)| (k.clone(), js_string(v))).collect()
                }
                _ => Vec::new(),
            };
            palette.push(PState { name, props });
        }
        if palette.iter().all(|p| is_air_ns(&p.name)) {
            continue;
        }
        let (data, data_bad) = match bs.get("data") {
            Some(Nbt::LongArray(a)) => (Some(a.iter().map(|v| *v as u64).collect()), false),
            Some(_) => (None, true),
            None => (None, false),
        };
        let sec = Sec {
            y,
            palette: palette.iter().map(|p| p.name.clone()).collect(),
            data,
            data_bad,
        };
        let y0 = y as i32 * 16;
        for i in 0..4096usize {
            let Some(e) = entry_at(&sec, i) else { continue };
            let Some(st) = palette.get(e) else { continue };
            // barrier: the label server's spawn platform (scripts/circuits/label.sh), never part of a sample
            if is_air_ns(&st.name) || st.name == "minecraft:barrier" {
                continue;
            }
            let (x, z, yy) = ((i & 15) as i32, ((i >> 4) & 15) as i32, (i >> 8) as i32);
            out.push((cx * 16 + x, y0 + yy, cz * 16 + z, st.clone()));
        }
    }
    out
}

/// The block entities of a chunk's NBT by world position.
pub fn chunk_entities(v: &Nbt) -> HashMap<(i32, i32, i32), Arc<Nbt>> {
    let mut out = HashMap::new();
    for e in list(v.get("block_entities").unwrap_or(&Nbt::End)) {
        let g = |k: &str| e.get(k).map(js_number).unwrap_or(f64::NAN);
        let (x, y, z) = (g("x"), g("y"), g("z"));
        if x.is_finite() && y.is_finite() && z.is_finite() {
            out.insert((x as i32, y as i32, z as i32), Arc::new(e.clone()));
        }
    }
    out
}

/// The sample of one chunk (None for a chunk without blocks).
pub fn sample_of(v: &Nbt, cx: i32, cz: i32, label: &str, world: &str) -> Option<Sample> {
    let blocks = chunk_blocks(v, cx, cz);
    if blocks.is_empty() {
        return None;
    }
    let ents = chunk_entities(v);
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for (x, y, z, _) in &blocks {
        for (k, c) in [*x, *y, *z].into_iter().enumerate() {
            lo[k] = lo[k].min(c);
            hi[k] = hi[k].max(c);
        }
    }
    let mut palette: Vec<PState> = Vec::new();
    let mut index: HashMap<PState, u32> = HashMap::new();
    let mut bps = Vec::with_capacity(blocks.len());
    for (x, y, z, st) in blocks {
        let s = *index.entry(st.clone()).or_insert_with(|| {
            palette.push(st);
            (palette.len() - 1) as u32
        });
        bps.push(BpBlock {
            x: x - lo[0],
            y: y - lo[1],
            z: z - lo[2],
            s,
            nbt: ents.get(&(x, y, z)).cloned(),
        });
    }
    Some(Sample {
        label: label.to_string(),
        world: world.to_string(),
        chunk: (cx, cz),
        origin: lo,
        bp: Blueprint {
            size: [hi[0] - lo[0] + 1, hi[1] - lo[1] + 1, hi[2] - lo[2] + 1],
            palette,
            blocks: bps,
            entities: Vec::new(),
            data_version: v.get("DataVersion").map_or(0, |d| js_number(d) as i32),
            offset: None,
        },
    })
}

/// Every sample of a world: `dir` is the world folder (its `region/` is read) or a region folder itself.
pub fn read_world(dir: &Path, label: Option<&str>) -> Result<Vec<Sample>, String> {
    let region = if dir.join("region").is_dir() {
        dir.join("region")
    } else {
        dir.to_path_buf()
    };
    let world = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let label = label.map_or_else(|| world.clone(), str::to_string);
    let mut files: Vec<(i32, i32)> = Vec::new();
    for e in std::fs::read_dir(&region).map_err(|e| format!("{}: {e}", region.display()))? {
        let n = e
            .map_err(|e| e.to_string())?
            .file_name()
            .to_string_lossy()
            .to_string();
        let parts: Vec<&str> = n.split('.').collect();
        if parts.len() == 4 && parts[0] == "r" && parts[3] == "mca" {
            if let (Ok(a), Ok(b)) = (parts[1].parse(), parts[2].parse()) {
                files.push((a, b));
            }
        }
    }
    files.sort();
    let mut out = Vec::new();
    for (rx, rz) in files {
        for lz in 0..32 {
            for lx in 0..32 {
                let (cx, cz) = (rx * 32 + lx, rz * 32 + lz);
                let Some(v) = read_chunk(&region, cx * 16, cz * 16)? else {
                    continue;
                };
                if let Some(s) = sample_of(&v, cx, cz, &label, &world) {
                    out.push(s);
                }
            }
        }
    }
    Ok(out)
}

fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}
fn n(v: f64) -> Json {
    Json::Num(v)
}

/// A custom name as the save holds it (a JSON text component: `"filter"`, `{"text":"filter"}`) -> the plain text.
pub fn plain_name(raw: &str) -> String {
    match Json::parse(raw) {
        Ok(Json::Str(t)) => t,
        Ok(j) if j.get("text").str().is_some() => j.get("text").str().unwrap_or("").to_string(),
        _ => raw.to_string(),
    }
}

/// What an item in a container is to a class (owner 2026-12-05): `filter` (any item renamed: its name differs from the item's own),
/// `sorted` (the stand-in item mud bricks: the item the unit sorts, any item) or `item` (that exact item).
pub fn item_role(id: &str, name: Option<&str>) -> &'static str {
    if name.is_some_and(|n| !n.is_empty()) {
        "filter"
    } else if crate::build::state::bare(id) == "mud_bricks" {
        "sorted"
    } else {
        "item"
    }
}

/// The items a block entity holds: [slot, role, item id, count, custom name or null] (role: `item_role`).
pub fn items_of(e: &Nbt) -> Vec<Json> {
    let mut out = Vec::new();
    for it in list(e.get("Items").unwrap_or(&Nbt::End)) {
        let slot = it.get("Slot").map_or(f64::NAN, js_number);
        let id = it.get("id").map(js_string).unwrap_or_default();
        let count = it
            .get("count")
            .or_else(|| it.get("Count"))
            .map_or(1.0, js_number);
        let name = it
            .get("components")
            .and_then(|c| c.get("minecraft:custom_name"))
            .map(|v| plain_name(&js_string(v)));
        out.push(Json::Arr(vec![
            n(slot),
            s(item_role(&id, name.as_deref())),
            s(&id),
            n(count),
            name.map_or(Json::Null, |v| s(&v)),
        ]));
    }
    out
}

/// One sample as a JSON line: label, world, chunk, origin, size, blocks [[x, y, z, "name[props]"]], stand-ins counted, block entities.
pub fn to_json(sm: &Sample) -> Json {
    let mut blocks = Vec::new();
    let mut ents = Vec::new();
    let mut wilds: HashMap<&'static str, f64> = HashMap::new();
    for b in &sm.bp.blocks {
        let p = &sm.bp.palette[b.s as usize];
        if let Some(w) = wild::wild_of(&p.name) {
            *wilds.entry(w.name()).or_default() += 1.0;
        }
        blocks.push(Json::Arr(vec![
            n(b.x as f64),
            n(b.y as f64),
            n(b.z as f64),
            s(&crate::build::state::str_of(&p.name, &p.props)),
        ]));
        if let Some(e) = &b.nbt {
            let id = e.get("id").map(js_string).unwrap_or_default();
            ents.push(Json::Obj(vec![
                (
                    "at".into(),
                    Json::Arr(vec![n(b.x as f64), n(b.y as f64), n(b.z as f64)]),
                ),
                ("id".into(), s(&id)),
                ("items".into(), Json::Arr(items_of(e))),
            ]));
        }
    }
    let mut w: Vec<(String, Json)> = wilds
        .into_iter()
        .map(|(k, v)| (k.to_string(), n(v)))
        .collect();
    w.sort_by(|a, b| a.0.cmp(&b.0));
    Json::Obj(vec![
        ("label".into(), s(&sm.label)),
        ("world".into(), s(&sm.world)),
        (
            "chunk".into(),
            Json::Arr(vec![n(sm.chunk.0 as f64), n(sm.chunk.1 as f64)]),
        ),
        (
            "origin".into(),
            Json::Arr(sm.origin.iter().map(|v| n(*v as f64)).collect()),
        ),
        (
            "size".into(),
            Json::Arr(sm.bp.size.iter().map(|v| n(*v as f64)).collect()),
        ),
        ("wild".into(), Json::Obj(w)),
        ("blocks".into(), Json::Arr(blocks)),
        ("entities".into(), Json::Arr(ents)),
    ])
}

/// A sample back from its JSON line (block entities are kept as their item lists only).
pub fn from_json(j: &Json) -> Result<Sample, String> {
    let label = j.get("label").str().unwrap_or("").to_string();
    let world = j.get("world").str().unwrap_or("").to_string();
    let int = |v: &Json| v.num().map(|f| f as i32).ok_or("not a number");
    let ch = j.get("chunk");
    let o = j.get("origin");
    let sz = j.get("size");
    let mut palette: Vec<PState> = Vec::new();
    let mut index: HashMap<String, u32> = HashMap::new();
    let mut blocks = Vec::new();
    for b in j.get("blocks").items() {
        let st = b.at(3).str().ok_or("block state")?;
        let s = match index.get(st) {
            Some(&s) => s,
            None => {
                let (name, props) = parse_state(st);
                palette.push(PState { name, props });
                index.insert(st.to_string(), (palette.len() - 1) as u32);
                (palette.len() - 1) as u32
            }
        };
        blocks.push(BpBlock {
            x: int(b.at(0))?,
            y: int(b.at(1))?,
            z: int(b.at(2))?,
            s,
            nbt: None,
        });
    }
    Ok(Sample {
        label,
        world,
        chunk: (int(ch.at(0))?, int(ch.at(1))?),
        origin: [int(o.at(0))?, int(o.at(1))?, int(o.at(2))?],
        bp: Blueprint {
            size: [int(sz.at(0))?, int(sz.at(1))?, int(sz.at(2))?],
            palette,
            blocks,
            entities: Vec::new(),
            data_version: 0,
            offset: None,
        },
    })
}

/// `name[k=v,k=v]` -> (name, props).
pub fn parse_state(s: &str) -> (String, Vec<(String, String)>) {
    let Some(i) = s.find('[') else {
        return (s.to_string(), Vec::new());
    };
    let props = s[i + 1..s.len().saturating_sub(1)]
        .split(',')
        .filter_map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect();
    (s[..i].to_string(), props)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, props: &[(&str, &str)]) -> Nbt {
        let mut m = vec![("Name".to_string(), Nbt::String(name.into()))];
        if !props.is_empty() {
            m.push((
                "Properties".into(),
                Nbt::Compound(
                    props
                        .iter()
                        .map(|(k, v)| (k.to_string(), Nbt::String(v.to_string())))
                        .collect(),
                ),
            ));
        }
        Nbt::Compound(m)
    }

    /// A chunk with one section at Y 4: air, a hopper facing north at local (1, 2, 3), mud bricks at (2, 2, 3) (4 bits a block).
    fn chunk() -> Nbt {
        let mut data = vec![0i64; 256];
        let put = |data: &mut Vec<i64>, x: usize, y: usize, z: usize, v: i64| {
            let i = (y * 16 + z) * 16 + x;
            data[i / 16] |= v << ((i % 16) * 4);
        };
        put(&mut data, 1, 2, 3, 1);
        put(&mut data, 2, 2, 3, 2);
        let sec = Nbt::Compound(vec![
            ("Y".into(), Nbt::Byte(4)),
            (
                "block_states".into(),
                Nbt::Compound(vec![
                    (
                        "palette".into(),
                        Nbt::List(
                            10,
                            vec![
                                st("minecraft:air", &[]),
                                st(
                                    "minecraft:hopper",
                                    &[("facing", "north"), ("enabled", "true")],
                                ),
                                st("minecraft:mud_bricks", &[]),
                            ],
                        ),
                    ),
                    ("data".into(), Nbt::LongArray(data)),
                ]),
            ),
        ]);
        let hopper = Nbt::Compound(vec![
            ("id".into(), Nbt::String("minecraft:hopper".into())),
            ("x".into(), Nbt::Int(2 * 16 + 1)),
            ("y".into(), Nbt::Int(64 + 2)),
            ("z".into(), Nbt::Int(5 * 16 + 3)),
            (
                "Items".into(),
                Nbt::List(
                    10,
                    vec![Nbt::Compound(vec![
                        ("Slot".into(), Nbt::Byte(0)),
                        ("id".into(), Nbt::String("minecraft:sea_pickle".into())),
                        ("count".into(), Nbt::Int(17)),
                    ])],
                ),
            ),
        ]);
        Nbt::Compound(vec![
            ("DataVersion".into(), Nbt::Int(3955)),
            ("sections".into(), Nbt::List(10, vec![sec])),
            ("block_entities".into(), Nbt::List(10, vec![hopper])),
        ])
    }

    #[test]
    fn a_chunk_is_one_sample_with_its_block_entities() {
        let v = chunk();
        let sm = sample_of(&v, 2, 5, "sorter.select", "w").expect("sample");
        assert_eq!(sm.origin, [33, 66, 83]);
        assert_eq!(sm.bp.size, [2, 1, 1]);
        assert_eq!(sm.bp.blocks.len(), 2);
        let j = to_json(&sm);
        let line = j.to_string();
        assert!(
            line.contains("minecraft:hopper[facing=north,enabled=true]"),
            "{line}"
        );
        assert!(
            line.contains("[0,\"item\",\"minecraft:sea_pickle\",17,null]"),
            "{line}"
        );
        assert_eq!(plain_name("\"filter\""), "filter");
        assert_eq!(plain_name("{\"text\":\"Filter\"}"), "Filter");
        assert_eq!(item_role("minecraft:stick", Some("filter")), "filter");
        assert_eq!(item_role("minecraft:mud_bricks", None), "sorted");
        assert!(line.contains("\"any_opaque\":1"), "{line}");
        let back = from_json(&Json::parse(&line).unwrap()).unwrap();
        assert_eq!(back.bp.blocks.len(), 2);
        assert_eq!(back.bp.size, sm.bp.size);
        assert_eq!(back.label, "sorter.select");
    }
}
