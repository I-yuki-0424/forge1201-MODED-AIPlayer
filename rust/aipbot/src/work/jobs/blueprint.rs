//! Port of src/work/jobs/blueprint.js: structure files as data (the game's `.nbt`), pure operations (rotate, mirror, replace, remove, crop,
//! fill, merge, compact), views (stats, layer, cells). A Blueprint is the shape every planner reads; block entities are kept as NBT and
//! passed through every operation unchanged.

use crate::proto::nbt::Nbt;
use crate::work::js::{self, Props};
use crate::work::nbtfile::{self, entries, js_number, js_string, list, FileRes};
use crate::work::pat::is_air_ns;
use std::collections::HashMap;
use std::sync::Arc;

pub const MAX_BLOCKS: usize = 2_000_000;
pub const MAX_SIDE: i32 = 512;
pub const DATA_VERSION: i32 = 3465;

/// A block state of a palette: the name as the file has it (`minecraft:stone`), properties as strings in their order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PState {
    pub name: String,
    pub props: Props,
}

/// A cell of a blueprint: position, palette index, the block entity (the typed tag, shared between copies).
#[derive(Clone, Debug, PartialEq)]
pub struct BpBlock {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub s: u32,
    pub nbt: Option<Arc<Nbt>>,
}

/// `{ size, palette, blocks, entities, dataVersion, offset? }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Blueprint {
    pub size: [i32; 3],
    pub palette: Vec<PState>,
    pub blocks: Vec<BpBlock>,
    pub entities: Vec<Nbt>,
    pub data_version: i32,
    /// litematic.toBlueprint: where the blueprint's 0,0,0 lies relative to the placement origin (dropped by `clone`, as in JS)
    pub offset: Option<[i32; 3]>,
}

/// `ns`: a bare name gets `minecraft:`.
pub fn ns(n: &str) -> String {
    if n.contains(':') {
        n.to_string()
    } else {
        format!("minecraft:{n}")
    }
}

/// `keyOf(name, props)`: the name plus the properties sorted by key (palette identity).
pub fn key_of(name: &str, props: &[(String, String)]) -> String {
    if props.is_empty() {
        return name.to_string();
    }
    let mut ks: Vec<&(String, String)> = props.iter().collect();
    ks.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let inner: Vec<String> = ks.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{name}[{}]", inner.join(","))
}

/// `JSON.stringify(s)` (the error messages quote the input).
pub fn json_str(s: &str) -> String {
    crate::proto::json::Json::Str(s.to_string()).to_string()
}

fn name_ok(n: &str) -> bool {
    // /^[a-z0-9_.-]+:[a-z0-9_./-]+$/
    let Some((a, b)) = n.split_once(':') else {
        return false;
    };
    let ca =
        |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'-');
    !a.is_empty() && !b.is_empty() && a.bytes().all(ca) && b.bytes().all(|c| ca(c) || c == b'/')
}
fn prop_ok(k: &str) -> bool {
    (1..=32).contains(&k.len())
        && k.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
fn val_ok(v: &str) -> bool {
    (1..=32).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}
fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `parseState("minecraft:oak_stairs[facing=north,half=bottom]")`.
pub fn parse_state(text: &str) -> Result<PState, String> {
    let t = js::trim(text);
    let bad = || format!("bad block state {}", json_str(&head(text, 80)));
    // /^([a-z0-9_.:/-]+?)(?:\[([^\]]*)\])?$/
    let nc = |c: u8| {
        c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || matches!(c, b'_' | b'.' | b':' | b'/' | b'-')
    };
    let (nm, inner) = match t.find('[') {
        None => (t, None),
        Some(i) => {
            let rest = &t[i..];
            if !rest.ends_with(']') || rest.len() < 2 || rest[1..rest.len() - 1].contains(']') {
                return Err(bad());
            }
            (&t[..i], Some(&rest[1..rest.len() - 1]))
        }
    };
    if nm.is_empty() || !nm.bytes().all(nc) {
        return Err(bad());
    }
    let name = ns(nm);
    if !name_ok(&name) {
        return Err(format!("bad block name {}", json_str(&head(&name, 80))));
    }
    let mut props = Props::new();
    if let Some(inner) = inner.filter(|s| !s.is_empty()) {
        for kv in inner.split(',') {
            let parts: Vec<&str> = kv.split('=').collect();
            let (k, v) = (
                parts.first().copied().unwrap_or(""),
                parts.get(1).copied().unwrap_or(""),
            );
            if parts.len() > 2 || !prop_ok(k) || !val_ok(v) {
                return Err(format!("bad property {}", json_str(&head(kv, 40))));
            }
            js::set(&mut props, k, v);
        }
    }
    Ok(PState { name, props })
}

// ------------------------------------------------------------------------------------------------ read / write

fn int_of(n: &Nbt) -> Option<i32> {
    let v = js_number(n);
    (v.fract() == 0.0 && v.abs() <= i32::MAX as f64).then_some(v as i32)
}

/// The properties of a palette entry (`Object.entries(p.Properties.value)`, values `String(v.value)`).
pub fn palette_props(p: &Nbt) -> Props {
    let mut out = Props::new();
    if let Some(pr) = p.get("Properties") {
        for (k, v) in entries(pr) {
            js::set(&mut out, k, &js_string(v));
        }
    }
    out
}

/// `read(buf)`: a structure file (gzip or plain NBT), validated.
pub fn read(buf: &[u8]) -> FileRes<Blueprint> {
    if buf.len() < 8 || buf.len() > 64 * 1024 * 1024 {
        return Err("not a structure file (size)".into());
    }
    let root = nbtfile::read_file(buf, 256 * 1024 * 1024)
        .map_err(|e| format!("not an NBT file: {}", head(&e, 120)))?;
    let (Some(size), Some(pal), Some(blocks)) =
        (root.get("size"), root.get("palette"), root.get("blocks"))
    else {
        return Err("not a structure file (size/palette/blocks missing)".into());
    };
    let sv: Vec<f64> = list(size).iter().map(js_number).collect();
    if !matches!(size, Nbt::List(..)) {
        return Err("not a structure file (size is no list)".into());
    }
    if sv.len() != 3
        || sv
            .iter()
            .any(|v| v.fract() != 0.0 || !v.is_finite() || *v < 1.0 || *v > MAX_SIDE as f64)
    {
        return Err(format!(
            "bad size {}",
            sv.iter()
                .map(|v| js::num_str(*v))
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    let size = [sv[0] as i32, sv[1] as i32, sv[2] as i32];
    let mut palette = Vec::new();
    for p in list(pal) {
        let name = p.get("Name").ok_or("palette entry without Name")?;
        palette.push(PState {
            name: ns(&js_string(name)),
            props: palette_props(p),
        });
    }
    let bl = list(blocks);
    if bl.len() > MAX_BLOCKS {
        return Err("too many blocks".into());
    }
    let mut out = Vec::with_capacity(bl.len());
    for b in bl {
        let pos = list(b.get("pos").ok_or("block without pos")?);
        let s = js_number(b.get("state").ok_or("block without state")?);
        if !(s >= 0.0 && s < palette.len() as f64) {
            return Err("block state index outside the palette".into());
        }
        let c: Vec<Option<i32>> = pos.iter().take(3).map(int_of).collect();
        let (Some(Some(x)), Some(Some(y)), Some(Some(z))) =
            (c.first().copied(), c.get(1).copied(), c.get(2).copied())
        else {
            return Err("block position is not three integers".into());
        };
        if x < 0 || y < 0 || z < 0 || x >= size[0] || y >= size[1] || z >= size[2] {
            return Err(format!("block at {x},{y},{z} outside the size"));
        }
        if s.fract() != 0.0 {
            return Err("block state index is not an integer".into());
        }
        out.push(BpBlock {
            x,
            y,
            z,
            s: s as u32,
            nbt: b.get("nbt").map(|n| Arc::new(n.clone())),
        });
    }
    let entities = root
        .get("entities")
        .map(|e| list(e).to_vec())
        .unwrap_or_default();
    let data_version = root
        .get("DataVersion")
        .and_then(int_of)
        .unwrap_or(DATA_VERSION);
    Ok(Blueprint {
        size,
        palette,
        blocks: out,
        entities,
        data_version,
        offset: None,
    })
}

/// `write(bp)`: a gzip structure file the game and Create load.
pub fn write(bp: &Blueprint) -> Vec<u8> {
    let palette = Nbt::List(
        10,
        bp.palette
            .iter()
            .map(|p| {
                let mut o = vec![("Name".to_string(), Nbt::String(p.name.clone()))];
                if !p.props.is_empty() {
                    o.push((
                        "Properties".into(),
                        Nbt::Compound(
                            p.props
                                .iter()
                                .map(|(k, v)| (k.clone(), Nbt::String(v.clone())))
                                .collect(),
                        ),
                    ));
                }
                Nbt::Compound(o)
            })
            .collect(),
    );
    let blocks = Nbt::List(
        10,
        bp.blocks
            .iter()
            .map(|b| {
                let mut o = vec![
                    (
                        "pos".to_string(),
                        Nbt::List(3, vec![Nbt::Int(b.x), Nbt::Int(b.y), Nbt::Int(b.z)]),
                    ),
                    ("state".to_string(), Nbt::Int(b.s as i32)),
                ];
                if let Some(n) = &b.nbt {
                    o.push(("nbt".into(), (**n).clone()));
                }
                Nbt::Compound(o)
            })
            .collect(),
    );
    let dv = if bp.data_version != 0 {
        bp.data_version
    } else {
        DATA_VERSION
    };
    let tree = Nbt::Compound(vec![
        (
            "size".into(),
            Nbt::List(3, bp.size.iter().map(|v| Nbt::Int(*v)).collect()),
        ),
        ("palette".into(), palette),
        ("blocks".into(), blocks),
        ("entities".into(), Nbt::List(10, bp.entities.clone())),
        ("DataVersion".into(), Nbt::Int(dv)),
    ]);
    nbtfile::write_file(&tree)
}

// ------------------------------------------------------------------------------------------------ states

const DIRS4: [&str; 4] = ["north", "east", "south", "west"];
fn rot_token(t: &str) -> Option<&'static str> {
    Some(match t {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        "west" => "north",
        _ => return None,
    })
}
fn mir(axis: char, t: &str) -> Option<&'static str> {
    match (axis, t) {
        ('x', "east") => Some("west"),
        ('x', "west") => Some("east"),
        ('z', "north") => Some("south"),
        ('z', "south") => Some("north"),
        _ => None,
    }
}
fn swap_lr(v: &str) -> Option<&'static str> {
    Some(match v {
        "left" => "right",
        "right" => "left",
        "inner_left" => "inner_right",
        "inner_right" => "inner_left",
        "outer_left" => "outer_right",
        "outer_right" => "outer_left",
        _ => return None,
    })
}
fn tokens(v: &str, map: impl Fn(&str) -> Option<&'static str>) -> String {
    v.split('_')
        .map(|t| map(t).unwrap_or(t))
        .collect::<Vec<_>>()
        .join("_")
}
fn rail_shape(v: &str) -> String {
    let t: Vec<&str> = v.split('_').collect();
    if t.len() != 2 || !t.iter().all(|x| DIRS4.contains(x)) {
        return v.to_string();
    }
    let rank = |d: &str| match d {
        "north" => 0,
        "south" => 1,
        "east" => 2,
        _ => 3,
    };
    let mut t = t;
    t.sort_by_key(|d| rank(d));
    t.join("_")
}
fn all_dirs(p: &[(String, String)]) -> bool {
    DIRS4.iter().all(|d| js::get(p, d).is_some())
}

/// `rotateProps(name, props, q)`: `q` quarter turns clockwise seen from above.
pub fn rotate_props(name: &str, props: &[(String, String)], q: u32) -> Props {
    let mut p: Props = props.to_vec();
    for _ in 0..q {
        let mut n = Props::new();
        let all = all_dirs(&p);
        for (k, v) in &p {
            let nv: String;
            let mut key = k.as_str();
            if k == "facing" || k == "horizontal_facing" {
                nv = rot_token(v).unwrap_or(v).to_string();
            } else if k == "axis" || k == "horizontal_axis" {
                nv = match v.as_str() {
                    "x" => "z".into(),
                    "z" => "x".into(),
                    _ => v.clone(),
                };
            } else if k == "rotation" {
                nv = js::num_str((js::number(v) + 4.0) % 16.0);
            } else if k == "shape" && name.contains("rail") {
                nv = rail_shape(&tokens(v, rot_token));
            } else if DIRS4.contains(&k.as_str()) && all {
                key = rot_token(k).unwrap_or(k);
                nv = v.clone();
            } else {
                nv = v.clone();
            }
            js::set(&mut n, key, &nv);
        }
        p = n;
    }
    p
}

/// `mirrorProps(name, props, axis)`: 'x' swaps east and west, 'z' north and south.
pub fn mirror_props(name: &str, props: &[(String, String)], axis: char) -> Props {
    let m = |t: &str| mir(axis, t);
    let all = all_dirs(props);
    let mut p = Props::new();
    for (k, v) in props {
        let mut key = k.as_str();
        let nv: String = if k == "facing" || k == "horizontal_facing" {
            m(v).unwrap_or(v).to_string()
        } else if k == "rotation" {
            let r = js::number(v);
            js::num_str(if axis == 'x' {
                (16.0 - r) % 16.0
            } else {
                (8.0 - r + 16.0) % 16.0
            })
        } else if k == "hinge"
            || (k == "type" && name.contains("chest"))
            || (k == "shape" && name.contains("stairs"))
        {
            swap_lr(v).unwrap_or(v).to_string()
        } else if k == "shape" && name.contains("rail") {
            rail_shape(&tokens(v, m))
        } else if DIRS4.contains(&k.as_str()) && all {
            key = m(k).unwrap_or(k);
            v.clone()
        } else {
            v.clone()
        };
        js::set(&mut p, key, &nv);
    }
    p
}

// ------------------------------------------------------------------------------------------------ operations

/// `clone(bp)`: a copy without `offset` (JS's clone keeps only size, palette, blocks, entities, dataVersion).
pub fn clone(bp: &Blueprint) -> Blueprint {
    Blueprint {
        offset: None,
        ..bp.clone()
    }
}

/// An insertion-ordered map of cells keyed by position: `set` on a known cell replaces it in place (JS Map semantics).
#[derive(Default)]
pub struct CellMap {
    pub at: HashMap<(i32, i32, i32), usize>,
    pub cells: Vec<BpBlock>,
}
impl CellMap {
    pub fn has(&self, k: (i32, i32, i32)) -> bool {
        self.at.contains_key(&k)
    }
    pub fn set(&mut self, b: BpBlock) {
        let k = (b.x, b.y, b.z);
        match self.at.get(&k) {
            Some(&i) => self.cells[i] = b,
            None => {
                self.at.insert(k, self.cells.len());
                self.cells.push(b);
            }
        }
    }
}

/// `compact(bp)`: unused palette entries dropped, duplicates (same name and props, any order) merged.
pub fn compact(bp: &Blueprint) -> Blueprint {
    let mut index: HashMap<String, u32> = HashMap::new();
    let mut palette = Vec::new();
    let mut map = vec![u32::MAX; bp.palette.len()];
    let mut used = vec![false; bp.palette.len()];
    for b in &bp.blocks {
        if let Some(u) = used.get_mut(b.s as usize) {
            *u = true;
        }
    }
    for (i, p) in bp.palette.iter().enumerate() {
        if !used[i] {
            continue;
        }
        let k = key_of(&p.name, &p.props);
        let id = *index.entry(k).or_insert_with(|| {
            palette.push(p.clone());
            (palette.len() - 1) as u32
        });
        map[i] = id;
    }
    let blocks = bp
        .blocks
        .iter()
        .map(|b| BpBlock {
            s: map.get(b.s as usize).copied().unwrap_or(u32::MAX),
            ..b.clone()
        })
        .collect();
    Blueprint {
        palette,
        blocks,
        ..bp.clone()
    }
}

/// `Math.round` of JS (halves round up).
pub fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `rotate(bp, turns)`: quarter turns clockwise seen from above (any number; NaN is none).
pub fn rotate(bp: &Blueprint, turns: f64) -> Blueprint {
    let q = ((js_round(turns) % 4.0) + 4.0) % 4.0;
    if q.is_nan() || q == 0.0 {
        return clone(bp);
    }
    let q = q as u32;
    let [w0, h, d0] = bp.size;
    let mut out = clone(bp);
    out.palette = bp
        .palette
        .iter()
        .map(|p| PState {
            name: p.name.clone(),
            props: rotate_props(&p.name, &p.props, q),
        })
        .collect();
    for b in &mut out.blocks {
        let (mut x, mut z, mut w, mut d) = (b.x, b.z, w0, d0);
        for _ in 0..q {
            (x, z) = (d - 1 - z, x);
            (w, d) = (d, w);
        }
        let _ = w;
        b.x = x;
        b.z = z;
    }
    out.size = if q % 2 == 1 { [d0, h, w0] } else { [w0, h, d0] };
    out
}

/// `mirror(bp, axis)`.
pub fn mirror(bp: &Blueprint, axis: &str) -> Result<Blueprint, String> {
    let ax = match axis {
        "x" => 'x',
        "z" => 'z',
        _ => return Err("mirror axis must be 'x' or 'z'".into()),
    };
    let mut out = clone(bp);
    out.palette = bp
        .palette
        .iter()
        .map(|p| PState {
            name: p.name.clone(),
            props: mirror_props(&p.name, &p.props, ax),
        })
        .collect();
    for b in &mut out.blocks {
        if ax == 'x' {
            b.x = bp.size[0] - 1 - b.x;
        } else {
            b.z = bp.size[2] - 1 - b.z;
        }
    }
    Ok(out)
}

/// `replace(bp, map)`: `map` as [(from, to)] in the object's order.
pub fn replace(bp: &Blueprint, map: &[(String, String)]) -> Result<Blueprint, String> {
    let mut rules = Vec::new();
    for (from, to) in map {
        rules.push((parse_state(from)?, parse_state(to)?, to.contains('[')));
    }
    if rules.is_empty() {
        return Err("nothing to replace".into());
    }
    let mut out = clone(bp);
    for p in &mut out.palette {
        for (from, to, exact) in &rules {
            if from.name != p.name {
                continue;
            }
            if !from
                .props
                .iter()
                .all(|(k, v)| js::get(&p.props, k) == Some(v.as_str()))
            {
                continue;
            }
            let props = if *exact {
                to.props.clone()
            } else {
                let mut o = p.props.clone();
                for (k, v) in &to.props {
                    js::set(&mut o, k, v);
                }
                o
            };
            *p = PState {
                name: to.name.clone(),
                props,
            };
            break;
        }
    }
    Ok(compact(&out))
}

/// `remove(bp, names)`.
pub fn remove(bp: &Blueprint, names: &[String]) -> Blueprint {
    let set: Vec<String> = names.iter().map(|n| ns(n)).collect();
    let drop: Vec<bool> = bp.palette.iter().map(|p| set.contains(&p.name)).collect();
    let blocks = bp
        .blocks
        .iter()
        .filter(|b| !drop.get(b.s as usize).copied().unwrap_or(false))
        .cloned()
        .collect();
    compact(&Blueprint {
        blocks,
        ..bp.clone()
    })
}

/// A box of the console's edit steps, as numbers (checked to be integers here, as in JS).
pub type EditBox = [f64; 6];
fn ints(b: &EditBox, what: &str) -> Result<[i32; 6], String> {
    if b.iter()
        .any(|v| v.fract() != 0.0 || !v.is_finite() || v.abs() > 9.0e15)
    {
        return Err(format!("{what} box needs integers"));
    }
    Ok(b.map(|v| v.clamp(i32::MIN as f64, i32::MAX as f64) as i32))
}

/// `crop(bp, {x0, y0, z0, x1, y1, z1})`.
pub fn crop(bp: &Blueprint, b: &EditBox) -> Result<Blueprint, String> {
    let [x0, y0, z0, x1, y1, z1] = ints(b, "crop")?;
    if x1 < x0 || y1 < y0 || z1 < z0 {
        return Err("crop box is empty".into());
    }
    let blocks = bp
        .blocks
        .iter()
        .filter(|b| b.x >= x0 && b.x <= x1 && b.y >= y0 && b.y <= y1 && b.z >= z0 && b.z <= z1)
        .map(|b| BpBlock {
            x: b.x - x0,
            y: b.y - y0,
            z: b.z - z0,
            ..b.clone()
        })
        .collect();
    Ok(compact(&Blueprint {
        size: [x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1],
        blocks,
        entities: Vec::new(),
        ..bp.clone()
    }))
}

/// `fill(bp, box, state)`.
pub fn fill(bp: &Blueprint, b: &EditBox, state: &str) -> Result<Blueprint, String> {
    let st = parse_state(state)?;
    let [x0, y0, z0, x1, y1, z1] = ints(b, "fill")?;
    if x0 < 0
        || y0 < 0
        || z0 < 0
        || x1 >= bp.size[0]
        || y1 >= bp.size[1]
        || z1 >= bp.size[2]
        || x1 < x0
        || y1 < y0
        || z1 < z0
    {
        return Err("fill box outside the structure".into());
    }
    let mut out = clone(bp);
    let mut at: HashMap<(i32, i32, i32), usize> = HashMap::new();
    for (i, b) in out.blocks.iter().enumerate() {
        at.insert((b.x, b.y, b.z), i); // a later duplicate wins, as `new Map(entries)`
    }
    out.palette.push(st);
    let s = (out.palette.len() - 1) as u32;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let nb = BpBlock {
                    x,
                    y,
                    z,
                    s,
                    nbt: None,
                };
                match at.get(&(x, y, z)) {
                    Some(&i) => out.blocks[i] = nb,
                    None => out.blocks.push(nb),
                }
            }
        }
    }
    Ok(compact(&out))
}

/// `empty(w, h, d)`.
pub fn empty(w: f64, h: f64, d: f64) -> Result<Blueprint, String> {
    if ![w, h, d]
        .iter()
        .all(|v| v.fract() == 0.0 && *v >= 1.0 && *v <= MAX_SIDE as f64)
    {
        return Err("size must be 1..512 per side".into());
    }
    Ok(Blueprint {
        size: [w as i32, h as i32, d as i32],
        palette: Vec::new(),
        blocks: Vec::new(),
        entities: Vec::new(),
        data_version: DATA_VERSION,
        offset: None,
    })
}

/// `merge(parts)`: [(bp, at)]; later parts win, air never overwrites.
pub fn merge(parts: &[(&Blueprint, [i32; 3])]) -> Result<Blueprint, String> {
    if parts.is_empty() {
        return Err("nothing to merge".into());
    }
    let (mut min, mut max) = ([i64::MAX; 3], [i64::MIN; 3]);
    for (bp, at) in parts {
        for k in 0..3 {
            min[k] = min[k].min(at[k] as i64);
            max[k] = max[k].max(at[k] as i64 + bp.size[k] as i64 - 1);
        }
    }
    let size = [
        max[0] - min[0] + 1,
        max[1] - min[1] + 1,
        max[2] - min[2] + 1,
    ];
    if size.iter().any(|v| *v > MAX_SIDE as i64) {
        return Err(format!(
            "the combined structure would be {} (limit {MAX_SIDE} per side)",
            size.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("x")
        ));
    }
    let mut palette = Vec::new();
    let mut index: HashMap<String, u32> = HashMap::new();
    let mut cells = CellMap::default();
    for (bp, at) in parts {
        for b in &bp.blocks {
            let Some(p) = bp.palette.get(b.s as usize) else {
                continue;
            };
            if is_air_ns(&p.name) {
                continue;
            }
            let k = key_of(&p.name, &p.props);
            let s = *index.entry(k).or_insert_with(|| {
                palette.push(p.clone());
                (palette.len() - 1) as u32
            });
            let x = b.x + at[0] - min[0] as i32;
            let y = b.y + at[1] - min[1] as i32;
            let z = b.z + at[2] - min[2] as i32;
            cells.set(BpBlock {
                x,
                y,
                z,
                s,
                nbt: b.nbt.clone(),
            });
        }
    }
    if cells.cells.len() > MAX_BLOCKS {
        return Err("too many blocks".into());
    }
    Ok(Blueprint {
        size: [size[0] as i32, size[1] as i32, size[2] as i32],
        palette,
        blocks: cells.cells,
        entities: Vec::new(),
        data_version: DATA_VERSION,
        offset: None,
    })
}

/// One edit step of the console (`applyOps`).
#[derive(Clone, Debug)]
pub enum Op {
    Rotate(f64),
    Mirror(String),
    Replace(Vec<(String, String)>),
    Remove(Vec<String>),
    Crop(EditBox),
    Fill(EditBox, String),
    /// parts: (stored blueprint name, rotate turns (0 = none), mirror axis, x, y, z)
    Merge(Vec<(String, f64, Option<String>, [i32; 3])>),
}

/// `applyOps(bp, ops, lookup)`: at most 64 steps.
pub fn apply_ops(
    bp: &Blueprint,
    ops: &[Op],
    lookup: &mut dyn FnMut(&str) -> Result<Blueprint, String>,
) -> Result<Blueprint, String> {
    if ops.len() > 64 {
        return Err("ops must be a list of at most 64 steps".into());
    }
    let mut cur = bp.clone();
    for o in ops {
        cur = match o {
            Op::Rotate(t) => rotate(&cur, *t),
            Op::Mirror(a) => mirror(&cur, a)?,
            Op::Replace(m) => replace(&cur, m)?,
            Op::Remove(n) => remove(&cur, n),
            Op::Crop(b) => crop(&cur, b)?,
            Op::Fill(b, s) => fill(&cur, b, s)?,
            Op::Merge(ps) => {
                let mut owned = Vec::new();
                for (name, rot, mir, at) in ps {
                    let other = lookup(name)?;
                    let t = if *rot != 0.0 && !rot.is_nan() {
                        rotate(&other, *rot)
                    } else {
                        other
                    };
                    let t = match mir {
                        Some(a) if !a.is_empty() => mirror(&t, a)?,
                        _ => t,
                    };
                    owned.push((t, *at));
                }
                let mut parts: Vec<(&Blueprint, [i32; 3])> = vec![(&cur, [0, 0, 0])];
                parts.extend(owned.iter().map(|(b, a)| (b, *a)));
                merge(&parts)?
            }
        };
    }
    Ok(cur)
}

// ------------------------------------------------------------------------------------------------ views

/// `stats(bp, known)`: per name counts (most first), the non-air total, mods, block entities, names `known` refuses.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub size: [i32; 3],
    pub blocks: usize,
    pub names: Vec<(String, usize)>,
    pub mods: Vec<String>,
    pub block_entities: usize,
    pub unknown: Vec<String>,
}
pub fn stats(bp: &Blueprint, known: Option<&dyn Fn(&str) -> bool>) -> Stats {
    let mut count = vec![0usize; bp.palette.len()];
    for b in &bp.blocks {
        if let Some(c) = count.get_mut(b.s as usize) {
            *c += 1;
        }
    }
    let mut by: Vec<(String, usize)> = Vec::new();
    let mut mods: Vec<String> = Vec::new();
    let mut total = 0;
    for (i, p) in bp.palette.iter().enumerate() {
        if is_air_ns(&p.name) {
            continue;
        }
        match by.iter_mut().find(|e| e.0 == p.name) {
            Some(e) => e.1 += count[i],
            None => by.push((p.name.clone(), count[i])),
        }
        total += count[i];
        if !p.name.starts_with("minecraft:") {
            let m = p.name.split(':').next().unwrap_or("").to_string();
            if !mods.contains(&m) {
                mods.push(m);
            }
        }
    }
    let entities = bp
        .blocks
        .iter()
        .filter(|b| {
            b.nbt.is_some()
                && bp
                    .palette
                    .get(b.s as usize)
                    .is_some_and(|p| !is_air_ns(&p.name))
        })
        .count();
    by.sort_by_key(|e| std::cmp::Reverse(e.1));
    mods.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let unknown = match known {
        Some(k) => by
            .iter()
            .filter(|e| !k(&e.0))
            .map(|e| e.0.clone())
            .collect(),
        None => Vec::new(),
    };
    Stats {
        size: bp.size,
        blocks: total,
        names: by,
        mods,
        block_entities: entities,
        unknown,
    }
}

/// `layer(bp, y)`: a w x d grid of palette indexes (-1 empty) and the palette keys.
pub fn layer(bp: &Blueprint, y: i32) -> Result<(i32, i32, Vec<i64>, Vec<String>), String> {
    if y < 0 || y >= bp.size[1] {
        return Err("layer outside the structure".into());
    }
    let mut grid = vec![-1i64; (bp.size[0] * bp.size[2]).max(0) as usize];
    for b in &bp.blocks {
        if b.y == y
            && bp
                .palette
                .get(b.s as usize)
                .is_some_and(|p| !is_air_ns(&p.name))
        {
            if let Some(g) = grid.get_mut((b.z * bp.size[0] + b.x) as usize) {
                *g = b.s as i64;
            }
        }
    }
    Ok((
        bp.size[0],
        bp.size[2],
        grid,
        bp.palette
            .iter()
            .map(|p| key_of(&p.name, &p.props))
            .collect(),
    ))
}

/// A cell the build job needs: `{x, y, z, block (bare name), props}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: String,
    pub props: Props,
}

/// `cells(bp)` (air skipped).
pub fn cells(bp: &Blueprint) -> Vec<Cell> {
    bp.blocks
        .iter()
        .filter_map(|b| {
            let p = bp.palette.get(b.s as usize)?;
            (!is_air_ns(&p.name)).then(|| Cell {
                x: b.x,
                y: b.y,
                z: b.z,
                block: crate::work::pat::bare(&p.name).to_string(),
                props: p.props.clone(),
            })
        })
        .collect()
}

/// `fromCells(list)`: `block` may be a full state "name[k=v]".
pub fn from_cells(list: &[Cell]) -> Result<Blueprint, String> {
    if list.is_empty() {
        return Err("no cells".into());
    }
    let mut palette: Vec<PState> = Vec::new();
    let mut index: HashMap<String, u32> = HashMap::new();
    let mut blocks = Vec::with_capacity(list.len());
    for c in list {
        let st = if c.block.contains('[') {
            parse_state(&c.block)?
        } else {
            PState {
                name: ns(&c.block),
                props: c.props.clone(),
            }
        };
        let k = key_of(&st.name, &st.props);
        let s = *index.entry(k).or_insert_with(|| {
            palette.push(st.clone());
            (palette.len() - 1) as u32
        });
        blocks.push(BpBlock {
            x: c.x,
            y: c.y,
            z: c.z,
            s,
            nbt: None,
        });
    }
    let mx = |f: fn(&BpBlock) -> i32| blocks.iter().map(f).max().unwrap_or(0) + 1;
    let size = [mx(|b| b.x), mx(|b| b.y), mx(|b| b.z)];
    Ok(Blueprint {
        size,
        palette,
        blocks,
        entities: Vec::new(),
        data_version: DATA_VERSION,
        offset: None,
    })
}
