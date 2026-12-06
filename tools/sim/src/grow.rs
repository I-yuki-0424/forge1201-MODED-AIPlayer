//! Unit DT2 (TASK-20261203-089): configured features placed on the live level, as SaplingBlock.advanceTree (TreeGrower.growTree) and
//! GrassBlock.performBonemeal (bonemeal.rs) place them. World generation already ports every feature exactly (wg/feature: tree.rs with its
//! trunk and foliage placers and decorators, features.rs for the patches); they write into a `World` of generation chunks. The adapter here
//! copies a box of the live level into such a World (the rest of its chunks void air), runs the feature with Level.random handed over as
//! the LegacyRandomSource it is (the same LCG state, given back afterwards), then replays the feature's writes, in their order, onto the
//! live level with the flags vanilla's ServerLevel.setBlock gets from that feature (19 for TreeFeature's setter, 2 for SimpleBlockFeature
//! and DoublePlantBlock.placeAt). The writes' own side effects (neighbour updates) run after the feature's draws instead of between
//! them; none of the blocks these features touch draws from Level.random on an update.
//!
//! Not modelled: the beehive decorator's bees (BeehiveDecorator adds bee entities to the hive's block entity; the hive is placed without
//! them), the leaves' scheduled tick from StructureTemplate.updateShapeAtEdge's updateShape (it changes nothing on a fresh tree).
use crate::redstone as rs;
use crate::sim::Sim;
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::features;
use crate::wg::feature::place::registry;
use crate::wg::feature::region::{FChunk, World};
use crate::wg::rand::Rng;
use crate::wg::WorldGen;

type P = [i32; 3];

/// The generator a feature's World refers to (its build height and the placement context's bounds; no noise is sampled): the overworld,
/// made once per thread.
fn wg() -> Option<&'static WorldGen> {
    thread_local!(static WG: Option<&'static WorldGen> = WorldGen::new(0, "minecraft:overworld", None).ok().map(|w| &*Box::leak(Box::new(w))));
    WG.with(|w| *w)
}
/// Level.random as the feature's RandomSource (a LegacyRandomSource: the LCG state itself) and back.
pub fn take_rng(s: &Sim) -> Rng { Rng::legacy(s.rt.random.state() ^ 0x5DEECE66D) }
pub fn give_rng(s: &mut Sim, r: &Rng) { if let Rng::L(l) = r { s.rt.random.set_state(l.state()); } }

/// A live state as the generation table's (the same 1.21.1 table: the same ids; otherwise by name and properties).
pub fn to_s(s: &Sim, id: u16) -> S {
    let b = bs();
    if b.d.blocks.len() == s.d.blocks.len() { return id; }
    let name = &s.d.block(id).name;
    let mut st = b.id(name);
    for (k, v) in s.d.props_of_state(id) { st = b.set(st, &k, &v); }
    st
}
/// A generation-table state as the live level's.
pub fn from_s(s: &Sim, st: S) -> u16 {
    let b = bs();
    if b.d.blocks.len() == s.d.blocks.len() { return st; }
    s.d.state_of(b.name(st), &b.d.props_of_state(st)).unwrap_or(s.d.air)
}

/// The live cells lo..=hi in a World centred on `center`'s chunk (its write area the 3 x 3 around it), every other cell void air.
pub fn live_world(s: &Sim, center: P, lo: P, hi: P) -> Option<World<'static>> {
    let g = wg()?;
    let mut w = World::new(g);
    w.center = (center[0] >> 4, center[2] >> 4);
    let b = bs();
    let (y0, y1) = (lo[1].max(g.level_min_y), hi[1].min(g.level_min_y + g.level_height - 1));
    if y1 < y0 { return Some(w); }
    for cx in lo[0] >> 4..=hi[0] >> 4 { for cz in lo[2] >> 4..=hi[2] >> 4 {
        let mut c = FChunk::window(cx, cz, y0, y1 - y0 + 1, b.void_air);
        for y in y0..=y1 { for z in lo[2].max(cz << 4)..=hi[2].min((cz << 4) + 15) { for x in lo[0].max(cx << 4)..=hi[0].min((cx << 4) + 15) {
            if let Some(id) = s.blk(x, y, z) { c.set_raw(x, y, z, to_s(s, id)); }
        } } }
        w.chunks.insert((cx, cz), c);
    } }
    w.log = Some(vec![]);
    w.faces = Some(vec![]);
    Some(w)
}
/// The feature's writes onto the live level, in order, with Level.setBlock's `flags`.
pub fn replay(s: &mut Sim, w: &mut World, flags: u32) {
    for (q, st) in w.log.take().unwrap_or_default() { let id = from_s(s, st); rs::level_set(s, [q.0, q.1, q.2], id, flags); }
}

/// StructureTemplate.updateShapeAtEdge(level, 3, shape, min) on the live level, over the faces the feature visited: each side's
/// BlockState.updateShape against the other (leaves schedule their distance tick here: LeavesBlock.updateShape), a changed state set with
/// flags 2 (the world copy already holds the change; on the live level it is the same state, so only the updates' side effects remain).
fn edges(s: &mut Sim, w: &mut World) {
    for (q, d) in w.faces.take().unwrap_or_default() {
        let p = [q.0, q.1, q.2];
        let f = crate::sim::FACES[d];
        let p2 = [p[0] + f[0], p[1] + f[1], p[2] + f[2]];
        let (a, b) = (rs::get(s, p), rs::get(s, p2));
        let a2 = rs::shape_update(s, p, a, d, b, p2);
        if a2 != a { rs::level_set(s, p, a2, 2); }
        let b2 = rs::shape_update(s, p2, b, d ^ 1, a2, p);
        if b2 != b { rs::level_set(s, p2, b2, 2); }
    }
}
/// TreeGrower of a sapling block: (secondaryChance, megaTree, secondaryMegaTree, tree, secondaryTree, flowers, secondaryFlowers).
struct Grower { chance: f32, mega: Option<&'static str>, mega2: Option<&'static str>, tree: Option<&'static str>, tree2: Option<&'static str>, flowers: Option<&'static str>, flowers2: Option<&'static str> }
fn grower(sapling: &str) -> Option<Grower> {
    let g = |chance, mega, mega2, tree, tree2, flowers, flowers2| Some(Grower { chance, mega, mega2, tree, tree2, flowers, flowers2 });
    // TreeGrower's constants; the short constructor has secondaryChance 0
    match sapling {
        "oak_sapling" => g(0.1, None, None, Some("oak"), Some("fancy_oak"), Some("oak_bees_005"), Some("fancy_oak_bees_005")),
        "spruce_sapling" => g(0.5, Some("mega_spruce"), Some("mega_pine"), Some("spruce"), None, None, None),
        "mangrove_propagule" => g(0.85, None, None, Some("mangrove"), Some("tall_mangrove"), None, None),
        "azalea" | "flowering_azalea" => g(0.0, None, None, Some("azalea_tree"), None, None, None),
        "birch_sapling" => g(0.0, None, None, Some("birch"), None, Some("birch_bees_005"), None),
        "jungle_sapling" => g(0.0, Some("mega_jungle_tree"), None, Some("jungle_tree_no_vine"), None, None, None),
        "acacia_sapling" => g(0.0, None, None, Some("acacia"), None, None, None),
        "cherry_sapling" => g(0.0, None, None, Some("cherry"), None, Some("cherry_bees_005"), None),
        "dark_oak_sapling" => g(0.0, Some("dark_oak"), None, None, None, None, None),
        _ => None,
    }
}
/// TreeGrower.getConfiguredMegaFeature.
fn mega_feature(g: &Grower, r: &mut Rng) -> Option<&'static str> { if g.mega2.is_some() && r.next_float() < g.chance { g.mega2 } else { g.mega } }
/// TreeGrower.getConfiguredFeature.
fn feature(g: &Grower, r: &mut Rng, flowers: bool) -> Option<&'static str> {
    if r.next_float() < g.chance {
        if flowers && g.flowers2.is_some() { return g.flowers2; }
        if g.tree2.is_some() { return g.tree2; }
    }
    if flowers && g.flowers.is_some() { g.flowers } else { g.tree }
}
/// TreeGrower.hasFlowers: a block of BlockTags.FLOWERS in x -2..2, y -1..1, z -2..2.
fn has_flowers(s: &Sim, p: P) -> bool {
    let b = bs();
    (-1..=1).any(|dy| (-2..=2).any(|dz| (-2..=2).any(|dx| b.tag(to_s(s, rs::get(s, [p[0] + dx, p[1] + dy, p[2] + dz])), "minecraft:flowers"))))
}
/// The box a tree grown at `p` reads and writes (the largest trees of 1.21.1 stay inside it).
fn tree_box(p: P) -> (P, P) { ([p[0] - 14, p[1] - 12, p[2] - 14], [p[0] + 15, p[1] + 48, p[2] + 15]) }

/// ConfiguredFeature.place of `key` at `at` on the live level, its writes with flags 19 (TreeFeature's setter). Level.random is the feature's
/// random; true when placed.
fn place_tree(s: &mut Sim, r: &mut Rng, key: &str, at: P) -> bool {
    let Some(conf) = registry().configured.get(&format!("minecraft:{key}")).cloned() else { return false };
    let (lo, hi) = tree_box(at);
    let Some(mut w) = live_world(s, at, lo, hi) else { return false };
    if !features::place(&conf, &mut w, r, (at[0], at[1], at[2])) { return false; }
    // the writes' updates after the feature's draws (see the module doc): Level.random goes back first
    give_rng(s, r);
    replay(s, &mut w, rs::FLAG_NEIGHBORS | rs::FLAG_CLIENTS | rs::FLAG_KNOWN_SHAPE);
    edges(s, &mut w);
    *r = take_rng(s);
    true
}
/// TreeGrower.isTwoByTwoSapling.
fn two_by_two(s: &Sim, block: &str, p: P, i: i32, j: i32) -> bool {
    [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].iter().all(|&(a, c)| s.d.block(rs::get(s, [p[0] + a, p[1], p[2] + c])).name == block)
}
/// TreeGrower.growTree(level, generator, pos, state, random) with Level.random as the random.
pub fn grow_tree(s: &mut Sim, p: P, st: u16) -> bool {
    let block = s.d.block(st).name.clone();
    let Some(g) = grower(&block) else { return false };
    let mut r = take_rng(s);
    let ok = grow_with(s, &g, &block, p, st, &mut r);
    give_rng(s, &r);
    ok
}
fn grow_with(s: &mut Sim, g: &Grower, block: &str, p: P, st: u16, r: &mut Rng) -> bool {
    if let Some(key) = mega_feature(g, r) {
        if registry().configured.contains_key(&format!("minecraft:{key}")) {
            for i in [0, -1] { for j in [0, -1] {
                if !two_by_two(s, block, p, i, j) { continue; }
                let cells = [[p[0] + i, p[1], p[2] + j], [p[0] + i + 1, p[1], p[2] + j], [p[0] + i, p[1], p[2] + j + 1], [p[0] + i + 1, p[1], p[2] + j + 1]];
                let air = s.d.air;
                for c in cells { rs::level_set(s, c, air, 4); }
                give_rng(s, r);
                if place_tree(s, r, key, cells[0]) { return true; }
                for c in cells { rs::level_set(s, c, st, 4); }
                return false;
            } }
        }
    }
    let flowers = has_flowers(s, p);
    let Some(key) = feature(g, r, flowers) else { return false };
    if !registry().configured.contains_key(&format!("minecraft:{key}")) { return false; }
    // the cell's fluid as a block (flags 4), then the feature; back to the sapling when it fails
    let f = crate::fluid::legacy_block(s, p);
    rs::level_set(s, p, f, 4);
    if place_tree(s, r, key, p) { return true; }
    rs::level_set(s, p, st, 4);
    false
}

/// SaplingBlock.advanceTree: stage 0 -> 1 (flags 4), else TreeGrower.growTree.
pub fn advance_tree(s: &mut Sim, p: P, st: u16) {
    if rs::pr(&s.d, st, "stage") == "0" { let u = rs::with(&s.d, st, "stage", "1"); rs::level_set(s, p, u, 4); } else { grow_tree(s, p, st); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jrand::JRandom;
    /// Level.random handed to a feature as a LegacyRandomSource and back keeps the LCG: the draws continue the same stream.
    #[test]
    fn dtg_level_random_round_trips_through_the_feature_random() {
        let mut a = JRandom::new(42);
        let mut b = JRandom::new(42);
        a.next_int(); b.next_int();
        let mut r = Rng::legacy(a.state() ^ 0x5DEECE66D);
        let x = (r.next_int_b(7), r.next_float(), r.next_int_b(100));
        assert_eq!(x, (b.next_int_b(7), b.next_float(), b.next_int_b(100)));
        if let Rng::L(l) = &r { a.set_state(l.state()); }
        assert_eq!(a.next_int(), b.next_int());
    }
    /// TreeGrower's choice: oak draws one float (fancy oak below 0.1), birch (secondaryChance 0) still draws it; flowers pick the bee trees.
    #[test]
    fn dtg_tree_grower_picks_the_vanilla_feature() {
        let oak = grower("oak_sapling").map(|g| g.chance);
        assert_eq!(oak, Some(0.1));
        let g = grower("birch_sapling").unwrap_or_else(|| unreachable!());
        let mut r = Rng::legacy(1);
        let mut r2 = Rng::legacy(1);
        assert_eq!(feature(&g, &mut r, false), Some("birch"));
        r2.next_float();
        assert_eq!(r.next_int(), r2.next_int(), "one float drawn");
        assert_eq!(feature(&g, &mut r, true), Some("birch_bees_005"));
        let sp = grower("spruce_sapling").unwrap_or_else(|| unreachable!());
        let mut r = Rng::legacy(5);
        let m = mega_feature(&sp, &mut r);
        assert!(m == Some("mega_pine") || m == Some("mega_spruce"));
        assert_eq!(mega_feature(&grower("oak_sapling").unwrap_or_else(|| unreachable!()), &mut r), None);
    }
    /// A birch sapling at stage 1 on dirt grows a birch (TreeGrower.growTree with Level.random): logs from the sapling's cell up, leaves
    /// with their distances, the dirt kept; a sapling under a ceiling fails and stays.
    #[test]
    fn dtg_birch_sapling_grows_a_tree_on_the_live_level() {
        let dist = |s: &crate::serve::Server, c: [i32; 3]| s.s.blk(c[0], c[1], c[2]).and_then(|b| s.d.prop_any(b, "distance")).unwrap_or_default();
        let mut s = crate::serve::tests::world();
        s.command("setblock 1 63 1 minecraft:dirt");
        s.command("setblock 1 64 1 minecraft:birch_sapling[stage=1]");
        let st = s.s.blk(1, 64, 1).unwrap_or(0);
        assert!(grow_tree(&mut s.s, [1, 64, 1], st));
        assert_eq!(s.name_at([1, 64, 1]), "birch_log");
        assert_eq!(s.name_at([1, 63, 1]), "dirt");
        let leaves = (-3..=3).flat_map(|x| (64..75).flat_map(move |y| (-3..=3).map(move |z| [1 + x, y, 1 + z]))).filter(|c| s.name_at(*c) == "birch_leaves").count();
        assert!(leaves > 20, "{leaves}");
        let _ = &dist;
        // the edge faces schedule the leaves' ticks (LeavesBlock.updateShape); their updateDistance brings every leaf beside the trunk to 1
        assert!((60..80).any(|y| (-4..=6).any(|x| (-4..=6).any(|z| s.s.rs.ticks.has_scheduled([x, y, z], s.d.bid("birch_leaves"))))));
        for _ in 0..12 { crate::serve::tests::q(&mut s, r#"{"op":"tick"}"#); }
        for y in 64..72 { for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if s.name_at([1, y, 1]) == "birch_log" && s.name_at([1 + dx, y, 1 + dz]) == "birch_leaves" { assert_eq!(dist(&s, [1 + dx, y, 1 + dz]), "1", "y {y}"); }
        } }
        s.command("setblock 5 63 5 minecraft:dirt");
        s.command("setblock 5 64 5 minecraft:oak_sapling[stage=1]");
        s.command("setblock 5 66 5 minecraft:stone");
        let st = s.s.blk(5, 64, 5).unwrap_or(0);
        assert!(!grow_tree(&mut s.s, [5, 64, 5], st));
        assert_eq!(s.name_at([5, 64, 5]), "oak_sapling");
    }
}
