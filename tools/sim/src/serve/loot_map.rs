//! Unit W9: ExplorationMapFunction in a generated chest (chests/shipwreck_map: a buried treasure map) as vanilla 1.21.1 runs it:
//!   the function itself (loot_fill.rs func_more) only marks the empty map with its arguments (destination tag, decoration, zoom, search
//!   radius, skip_existing_chunks) in the order the stacks were rolled; after LootTable.fill the server resolves each mark:
//!   ServerLevel.findNearestMapStructure -> ChunkGenerator.findNearestMapStructure: the tag's structures grouped by their placements, the
//!     random-spread ones searched ring by ring (getNearestGeneratedStructure: k = 0..radius, the ring's border cells n, o in -k..=k,
//!     getPotentialStructureChunk(seed, x + spacing * n, z + spacing * o)), getStructureGeneratingAt: a valid start of the structure in
//!     that chunk (StructureCheck / getChunk(STRUCTURE_STARTS): our Structures::starts_in) and, when skipping known structures,
//!     tryAddReference (StructureStart.canBeReferenced: fewer than 1 reference); the nearest by BlockPos.distSqr of the first ring with
//!     a hit; StructurePlacement.getLocatePos (the chunk's min corner + locate_offset).
//!   MapItem.create: a filled_map with map_id = MapIndex.getFreeAuxValueForMap (idcounts "map" + 1, from -1); then
//!     MapItemSavedData.addTargetDecoration: map_decorations {"+": {type, x, z, rotation 180}} and map_color when the type has one.
//!   Not found: the empty map stays (with the item_name a later set_name gave it).
//! Not modelled: the map's saved data (data/map_N.dat: renderBiomePreviewMap's colours, the centre and scale) and idcounts.dat are not
//! written; concentric-ring placements (strongholds: no table names them) are not searched; the chunks the search loads to
//! STRUCTURE_STARTS are not saved as proto chunks and a start's references are kept in memory only.
use super::items::{Item, Slot};
use crate::wg::structure::{potential_chunk, Placement, Structures};
use std::collections::HashMap;

/// The mark func_more leaves on an empty map (not a component: item_tag skips a value that is not SNBT).
pub const EXPLORE: &str = "~explore";
static ORDER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// ExplorationMapFunction.run on `it` (an empty map only): the mark with the function's arguments (its defaults: #on_treasure_maps,
/// mansion, zoom 2, radius 50, skip true).
pub fn mark(f: &crate::json::J, it: &mut Item) {
    if it.id != "map" { return; }
    let s = |k: &str, d: &str| if f.get(k).is_null() { d.to_string() } else { f.get(k).s().trim_start_matches('#').trim_start_matches("minecraft:").to_string() };
    let zoom = if f.get("zoom").is_null() { 2 } else { f.get("zoom").i() };
    let radius = if f.get("search_radius").is_null() { 50 } else { f.get("search_radius").i() };
    let skip = if f.get("skip_existing_chunks").is_null() { true } else { f.get("skip_existing_chunks").b() };
    let n = ORDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    it.c.extra.retain(|e| e.0 != EXPLORE);
    it.c.extra.push((EXPLORE.to_string(), format!("{n}|{}|{}|{zoom}|{radius}|{skip}", s("destination", "on_treasure_maps"), s("decoration", "mansion"))));
}

/// The search state of one level: the references the maps added to starts (StructureStart.references), and the next map id; the
/// generated chest minecarts' packed loot (ContainerEntity's LootTable and LootTableSeed) by vehicle id (wgen_w9.rs).
#[derive(Default)]
pub struct Maps { pub refs: HashMap<(i32, i32, String), i32>, pub last_id: Option<i32>, pub carts: std::sync::Mutex<HashMap<i32, (String, i64)>> }

/// MapDecorationType.mapColor of the types that have one (MapDecorationTypes).
fn map_color(t: &str) -> Option<i32> {
    match t { "mansion" => Some(5393476), "monument" => Some(3830373), "trial_chambers" => Some(12741452),
        "village_desert" | "village_plains" | "village_savanna" | "village_snowy" | "village_taiga" | "jungle_temple" | "swamp_hut" => Some(10066329), _ => None }
}

/// The structures a structure tag names (gen_loot.py's tags "worldgen/structure/<tag>").
fn tag_members(tag: &str) -> Vec<String> {
    super::loot::loot().tags.get(&format!("worldgen/structure/{tag}")).map_or(vec![], |v| v.iter().map(|x| format!("minecraft:{x}")).collect())
}

/// ChunkGenerator.findNearestMapStructure for the random-spread placements of `members` around block `pos`.
pub fn nearest(st: &Structures, members: &[String], pos: [i32; 3], radius: i32, skip: bool, refs: &mut HashMap<(i32, i32, String), i32>) -> Option<[i32; 3]> {
    // the placements in the order the tag's structures meet them, each with its structures from the tag
    let mut list: Vec<(usize, Vec<String>)> = vec![];
    for m in members {
        for (i, s) in st.sets.iter().enumerate() {
            if !s.structures.iter().any(|e| e.0 == *m) || !matches!(s.p, Placement::Spread { .. }) { continue; }
            match list.iter_mut().find(|e| e.0 == i) { Some(e) => { if !e.1.contains(m) { e.1.push(m.clone()); } } None => list.push((i, vec![m.clone()])) }
        }
    }
    if list.is_empty() { return None; }
    let (j, k) = (pos[0] >> 4, pos[2] >> 4);
    let mut best: Option<[i32; 3]> = None;
    let mut d = f64::MAX;
    for l in 0..=radius {
        let mut hit = false;
        for (i, structs) in &list {
            let set = &st.sets[*i];
            if let Some(p) = ring(st, set, structs, j, k, l, skip, refs) {
                hit = true;
                let (dx, dy, dz) = ((p[0] - pos[0]) as f64, (p[1] - pos[1]) as f64, (p[2] - pos[2]) as f64);
                let e = dx * dx + dy * dy + dz * dz;
                if e < d { d = e; best = Some(p); }
            }
        }
        if hit { return best; }
    }
    best
}

/// getNearestGeneratedStructure: ring `k` of placement cells around chunk (i, j), the first cell with a structure of `structs`.
#[allow(clippy::too_many_arguments)]
fn ring(st: &Structures, set: &crate::wg::structure::Set, structs: &[String], i: i32, j: i32, k: i32, skip: bool, refs: &mut HashMap<(i32, i32, String), i32>) -> Option<[i32; 3]> {
    let Placement::Spread { spacing, separation, triangular } = set.p else { return None };
    let off = crate::wg::structure::data().get("structure_sets").get(&set.id).get("placement").get("locate_offset");
    let o3 = [off.at(0).i() as i32, off.at(1).i() as i32, off.at(2).i() as i32];
    for n in -k..=k {
        let b2 = n == -k || n == k;
        for o in -k..=k {
            let b3 = o == -k || o == k;
            if !(b2 || b3) { continue; }
            let c = potential_chunk(st.seed, spacing, separation, triangular, set.salt, i + spacing * n, j + spacing * o);
            // getStructureGeneratingAt
            for id in structs {
                let starts = st.starts_in(c.0, c.1);
                let Some(s) = starts.iter().find(|s| s.id == *id) else { continue };
                if skip {
                    // tryAddReference: StructureStart.canBeReferenced (references < getMaxReferences() = 1), addReference
                    let r = refs.entry((s.cx, s.cz, s.id.clone())).or_insert(0);
                    if *r >= 1 { continue; }
                    *r += 1;
                }
                return Some([(s.cx << 4) + o3[0], o3[1], (s.cz << 4) + o3[2]]);
            }
        }
    }
    None
}

/// The marked maps of `slots` resolved in the order they were rolled: a found structure makes a filled map (MapItem.create,
/// addTargetDecoration), else the mark is dropped. `origin` is the loot context's ORIGIN.
pub fn resolve(st: Option<&Structures>, slots: &mut [Slot], origin: [f64; 3], maps: &mut Maps, root: &str) {
    let mut marked: Vec<(u64, usize)> = slots.iter().enumerate().filter_map(|(i, s)| s.as_ref()?.c.extra.iter().find(|e| e.0 == EXPLORE).and_then(|e| e.1.split('|').next()?.parse().ok()).map(|n| (n, i))).collect();
    marked.sort();
    for (_, i) in marked {
        let Some(it) = slots[i].as_mut() else { continue };
        let Some(m) = it.c.extra.iter().position(|e| e.0 == EXPLORE) else { continue };
        let v: Vec<String> = it.c.extra.remove(m).1.split('|').map(String::from).collect();
        let [_, dest, deco, _zoom, radius, skip] = v.as_slice() else { continue };
        let Some(st) = st else { continue };
        let pos = [origin[0].floor() as i32, origin[1].floor() as i32, origin[2].floor() as i32];
        let Some(p) = nearest(st, &tag_members(dest), pos, radius.parse().unwrap_or(50), skip == "true", &mut maps.refs) else { continue };
        // MapIndex.getFreeAuxValueForMap: the overworld's idcounts "map" (-1 when none) + 1
        let last = *maps.last_id.get_or_insert_with(|| {
            crate::rsupport::read_gz_nbt(&format!("{root}/data/idcounts.dat")).and_then(|t| t.get("data").and_then(|d| d.get("map")).map(|v| v.int() as i32)).unwrap_or(-1)
        });
        let id = last + 1;
        maps.last_id = Some(id);
        it.id = "filled_map".into();
        it.c.extra.retain(|e| e.0 != "map_id" && e.0 != "map_decorations" && e.0 != "map_color");
        it.c.extra.push(("map_id".into(), id.to_string()));
        it.c.extra.push(("map_decorations".into(), format!("{{\"+\":{{type:\"minecraft:{deco}\",x:{}.0d,z:{}.0d,rotation:180.0f}}}}", p[0], p[2])));
        if let Some(c) = map_color(deco) { it.c.extra.push(("map_color".into(), c.to_string())); }
        it.c.extra.sort();
    }
}

/// The marks left off (a comparator's peek: the stacks counted, nothing searched).
pub fn strip(slots: &mut [Slot]) { for it in slots.iter_mut().flatten() { it.c.extra.retain(|e| e.0 != EXPLORE); } }
