//! Unit W3b (TASK-20261203-089): the configured feature types W3a left out. TreeFeature is in tree.rs; here: huge_brown_mushroom and
//! huge_red_mushroom (AbstractHugeMushroomFeature), huge_fungus (HugeFungusFeature, planted or not), root_system (RootSystemFeature: the
//! azalea tree through its placed feature, rooted dirt, hanging roots), sculk_patch (SculkPatchFeature over SculkSpreader's world
//! generation mode: ChargeCursor, SculkBlock, SculkVeinBlock and the vein's MultifaceSpreader; the level-side port of the same classes is
//! serve/mob/sculk.rs, bound to the server's level and random), chorus_plant (ChorusFlowerBlock.generatePlant), end_gateway, end_platform,
//! void_start_platform, block_pile, bonus_chest. fossil is left to the structure template port (unit W4).
use super::bs::{bs, rel, Dir, S, DIRS, F_REPL, F_SOLID, F_SOLID_RENDER, HORIZ};
use super::place::{mth_next_int, placed_ref, shuffle, IntP, Placed, Pred, Prov, Registry, P};
use super::region::{Hm, World};
use super::tree::{can_attach_to, TreeCfg};
use crate::json::J;
use crate::wg::rand::Rng;
use std::sync::Arc;

/// The feature types of this file and tree.rs.
pub const KINDS: &[&str] = &["minecraft:tree", "minecraft:huge_brown_mushroom", "minecraft:huge_red_mushroom", "minecraft:huge_fungus", "minecraft:root_system",
    "minecraft:sculk_patch", "minecraft:chorus_plant", "minecraft:end_gateway", "minecraft:end_platform", "minecraft:void_start_platform", "minecraft:block_pile",
    "minecraft:bonus_chest"];

#[derive(Debug)]
pub enum Cfg3 {
    Tree(Box<TreeCfg>),
    Mushroom { cap: Prov, stem: Prov, radius: i32 },
    Fungus { base: S, stem: S, hat: S, decor: S, repl: Pred, planted: bool },
    Roots(Box<RootSys>),
    Sculk { charges: i32, per_charge: i32, attempts: i32, growth: i32, spread: i32, rare: IntP, catalyst: f32 },
    Pile(Prov),
    None,
}
#[derive(Debug)]
pub struct RootSys {
    pub tree: Arc<Placed>, pub height: i32, pub space: i32, pub water: i32, pub allowed: Pred, pub replaceable: String, pub dirt: Prov,
    pub attempts: i32, pub radius: i32, pub hanging: Prov, pub h_attempts: i32, pub h_radius: i32, pub h_span: i32,
}
fn gi(j: &J, k: &str, d: i32) -> i32 { if j.get(k).is_null() { d } else { j.get(k).i() as i32 } }
pub fn parse(r: &mut Registry, kind: &str, j: &J) -> Option<Cfg3> {
    let b = bs();
    Some(match kind {
        "minecraft:tree" => Cfg3::Tree(Box::new(TreeCfg::parse(j))),
        "minecraft:huge_brown_mushroom" | "minecraft:huge_red_mushroom" => Cfg3::Mushroom { cap: Prov::parse(j.get("cap_provider")), stem: Prov::parse(j.get("stem_provider")),
            radius: gi(j, "foliage_radius", 2) },
        "minecraft:huge_fungus" => Cfg3::Fungus { base: b.parse(j.get("valid_base_block")), stem: b.parse(j.get("stem_state")), hat: b.parse(j.get("hat_state")),
            decor: b.parse(j.get("decor_state")), repl: Pred::parse(j.get("replaceable_blocks")), planted: j.get("planted").b() },
        "minecraft:root_system" => Cfg3::Roots(Box::new(RootSys { tree: placed_ref(r, j.get("feature")), height: gi(j, "root_column_max_height", 0),
            space: gi(j, "required_vertical_space_for_tree", 0), water: gi(j, "allowed_vertical_water_for_tree", 0), allowed: Pred::parse(j.get("allowed_tree_position")),
            replaceable: j.get("root_replaceable").s().trim_start_matches('#').to_string(), dirt: Prov::parse(j.get("root_state_provider")),
            attempts: gi(j, "root_placement_attempts", 0), radius: gi(j, "root_radius", 0), hanging: Prov::parse(j.get("hanging_root_state_provider")),
            h_attempts: gi(j, "hanging_root_placement_attempts", 0), h_radius: gi(j, "hanging_root_radius", 0), h_span: gi(j, "hanging_roots_vertical_span", 0) })),
        "minecraft:sculk_patch" => Cfg3::Sculk { charges: gi(j, "charge_count", 0), per_charge: gi(j, "amount_per_charge", 0), attempts: gi(j, "spread_attempts", 0),
            growth: gi(j, "growth_rounds", 0), spread: gi(j, "spread_rounds", 0), rare: IntP::parse(j.get("extra_rare_growths")), catalyst: j.get("catalyst_chance").f() as f32 },
        "minecraft:block_pile" => Cfg3::Pile(Prov::parse(j.get("state_provider"))),
        _ => Cfg3::None,
    })
}

/// Feature.place of the types above (the origin already passed ensureCanWrite).
pub fn place3(c: &Cfg3, kind: &str, w: &mut World, r: &mut Rng, p: P) -> bool {
    match (c, kind) {
        (Cfg3::Tree(t), _) => super::tree::place_tree(t, w, r, p),
        (Cfg3::Mushroom { cap, stem, radius }, k) => huge_mushroom(k == "minecraft:huge_red_mushroom", cap, stem, *radius, w, r, p),
        (Cfg3::Fungus { base, stem, hat, decor, repl, planted }, _) => huge_fungus(*base, *stem, *hat, *decor, repl, *planted, w, r, p),
        (Cfg3::Roots(rs), _) => root_system(rs, w, r, p),
        (Cfg3::Sculk { charges, per_charge, attempts, growth, spread, rare, catalyst }, _) => sculk_patch(*charges, *per_charge, *attempts, *growth, *spread, rare, *catalyst, w, r, p),
        (Cfg3::Pile(prov), _) => block_pile(prov, w, r, p),
        (_, "minecraft:chorus_plant") => {
            let b = bs();
            if w.is_empty(p) && b.name(w.get(add(p, 0, -1, 0))) == "end_stone" { chorus_generate(w, r, p, 8); true } else { false }
        }
        (_, "minecraft:end_gateway") => { end_gateway(w, p); true }
        (_, "minecraft:end_platform") => { end_platform(w, p); true }
        (_, "minecraft:void_start_platform") => { void_start_platform(w, p); true }
        (_, "minecraft:bonus_chest") => bonus_chest(w, r, p),
        _ => false,
    }
}
fn add(p: P, x: i32, y: i32, z: i32) -> P { (p.0 + x, p.1 + y, p.2 + z) }

// ---------------------------------------------------------------- huge mushrooms

#[allow(clippy::too_many_arguments)]
fn huge_mushroom(red: bool, cap: &Prov, stem: &Prov, radius: i32, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    // getTreeHeight
    let mut i = r.next_int_b(3) + 4;
    if r.next_int_b(12) == 0 { i *= 2; }
    // isValidPosition
    let j = p.1;
    if !(j >= w.min_y() + 1 && j + i + 1 < w.max_y()) { return false; }
    let below = w.get(add(p, 0, -1, 0));
    if !b.tag(below, "minecraft:dirt") && !b.tag(below, "minecraft:mushroom_grow_block") { return false; }
    for k in 0..=i {
        let l = radius_for_height(red, -1, -1, radius, k);
        for m in -l..=l { for n in -l..=l {
            let s = w.get(add(p, m, k, n));
            if !b.air(s) && !b.tag(s, "minecraft:leaves") { return false; }
        } }
    }
    // makeCap
    if red {
        for j in i - 3..=i {
            let k = if j < i { radius } else { radius - 1 };
            let l = radius - 2;
            for m in -k..=k { for n in -k..=k {
                let (bl5, bl6) = (m == -k || m == k, n == -k || n == k);
                if j >= i || bl5 != bl6 {
                    let q = add(p, m, j, n);
                    if !b.has(w.get(q), F_SOLID_RENDER) {
                        let mut s = cap.get(w, r, p);
                        if ["west", "east", "north", "south", "up"].iter().all(|f| b.has_prop(s, f)) {
                            s = b.set_bool(s, "up", j >= i - 1);
                            s = b.set_bool(s, "west", m < -l);
                            s = b.set_bool(s, "east", m > l);
                            s = b.set_bool(s, "north", n < -l);
                            s = b.set_bool(s, "south", n > l);
                        }
                        w.set(q, s);
                    }
                }
            } }
        }
    } else {
        let j = radius;
        for k in -j..=j { for l in -j..=j {
            let (bl, bl2, bl3, bl4) = (k == -j, k == j, l == -j, l == j);
            let (bl5, bl6) = (bl || bl2, bl3 || bl4);
            if bl5 && bl6 { continue; }
            let q = add(p, k, i, l);
            if b.has(w.get(q), F_SOLID_RENDER) { continue; }
            let bl7 = bl || (bl6 && k == 1 - j);
            let bl8 = bl2 || (bl6 && k == j - 1);
            let bl9 = bl3 || (bl5 && l == 1 - j);
            let bl10 = bl4 || (bl5 && l == j - 1);
            let mut s = cap.get(w, r, p);
            if ["west", "east", "north", "south"].iter().all(|f| b.has_prop(s, f)) {
                s = b.set_bool(s, "west", bl7);
                s = b.set_bool(s, "east", bl8);
                s = b.set_bool(s, "north", bl9);
                s = b.set_bool(s, "south", bl10);
            }
            w.set(q, s);
        } }
    }
    // placeTrunk
    for j in 0..i {
        let q = add(p, 0, j, 0);
        if !b.has(w.get(q), F_SOLID_RENDER) { let s = stem.get(w, r, p); w.set(q, s); }
    }
    true
}
/// getTreeRadiusForHeight(i, j, k, l) of the two mushrooms (called with i = j = -1: the red one's is always 0).
fn radius_for_height(red: bool, _i: i32, j: i32, k: i32, l: i32) -> i32 {
    if red { if (l < j && l >= j - 3) || l == j { k } else { 0 } } else if l <= 3 { 0 } else { k }
}

// ---------------------------------------------------------------- huge fungus

#[allow(clippy::too_many_arguments)]
fn huge_fungus(base: S, stem: S, hat: S, decor: S, repl: &Pred, planted: bool, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !b.is(w.get(add(p, 0, -1, 0)), base) { return false; }
    let mut i = mth_next_int(r, 4, 13);
    if r.next_int_b(12) == 0 { i *= 2; }
    if !planted && p.1 + i + 1 >= w.wg.surface.gen_depth { return false; }
    let bl = !planted && r.next_float() < 0.06f32;
    w.set(p, b.air);
    let replaceable = |w: &mut World, q: P, with_pred: bool| -> bool { b.has(w.get(q), F_REPL) || (with_pred && repl.test(w, q)) };
    // placeStem
    let j: i32 = if bl { 1 } else { 0 };
    for k in -j..=j { for l in -j..=j {
        let bl2 = bl && k.abs() == j && l.abs() == j;
        for m in 0..i {
            let q = add(p, k, m, l);
            if replaceable(w, q, true) {
                if planted {
                    if !b.air(w.get(add(q, 0, -1, 0))) { w.set(q, b.air); }
                    w.set(q, stem);
                } else if bl2 {
                    if r.next_float() < 0.1f32 { w.set(q, stem); }
                } else { w.set(q, stem); }
            }
        }
    } }
    // placeHat
    let wart = b.name(hat) == "nether_wart_block";
    let jj = (r.next_int_b(1 + i / 3) + 5).min(i);
    let k = i - jj;
    for l in k..=i {
        let mut m = if l < i - r.next_int_b(3) { 2 } else { 1 };
        if jj > 8 && l < k + 4 { m = 3; }
        if bl { m += 1; }
        for n in -m..=m { for o in -m..=m {
            let (bl3, bl4) = (n == -m || n == m, o == -m || o == m);
            let bl5 = !bl3 && !bl4 && l != i;
            let bl6 = bl3 && bl4;
            let bl7 = l < k + 3;
            let q = add(p, n, l, o);
            if replaceable(w, q, false) {
                if planted && !b.air(w.get(add(q, 0, -1, 0))) { w.set(q, b.air); }
                if bl7 {
                    if !bl5 {
                        // placeHatDropBlock
                        if b.is(w.get(add(q, 0, -1, 0)), hat) { w.set(q, hat); }
                        else if (r.next_float() as f64) < 0.15 {
                            w.set(q, hat);
                            if wart && r.next_int_b(11) == 0 { fungus_vines(w, r, q); }
                        }
                    }
                } else if bl5 { hat_block(w, r, q, decor, hat, 0.1, 0.2, if wart { 0.1 } else { 0.0 }); }
                else if bl6 { hat_block(w, r, q, decor, hat, 0.01, 0.7, if wart { 0.083 } else { 0.0 }); }
                else { hat_block(w, r, q, decor, hat, 5.0E-4, 0.98, if wart { 0.07 } else { 0.0 }); }
            }
        } }
    }
    true
}
#[allow(clippy::too_many_arguments)]
fn hat_block(w: &mut World, r: &mut Rng, q: P, decor: S, hat: S, f: f32, g: f32, h: f32) {
    if r.next_float() < f { w.set(q, decor); }
    else if r.next_float() < g {
        w.set(q, hat);
        if r.next_float() < h { fungus_vines(w, r, q); }
    }
}
/// HugeFungusFeature.tryPlaceWeepingVines: WeepingVinesFeature.placeWeepingVinesColumn(level, random, below, i, 23, 25).
fn fungus_vines(w: &mut World, r: &mut Rng, p: P) {
    let b = bs();
    let mut q = add(p, 0, -1, 0);
    if !w.is_empty(q) { return; }
    let mut i = mth_next_int(r, 1, 5);
    if r.next_int_b(7) == 0 { i *= 2; }
    for l in 0..=i {
        if w.is_empty(q) {
            if l == i || !w.is_empty(add(q, 0, -1, 0)) {
                let age = mth_next_int(r, 23, 25);
                w.set(q, b.set_int(b.id("weeping_vines"), "age", age));
                break;
            }
            w.set(q, b.id("weeping_vines_plant"));
        }
        q = add(q, 0, -1, 0);
    }
}

// ---------------------------------------------------------------- root_system

fn root_system(c: &RootSys, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !b.air(w.get(p)) { return false; }
    let mut q = p;
    // placeDirtAndTree
    let mut placed = false;
    for i in 0..c.height {
        q = add(q, 0, 1, 0);
        if c.allowed.test(w, q) && space_for_tree(c, w, q) {
            let below = add(q, 0, -1, 0);
            let bs_ = w.get(below);
            if b.lava(bs_) || !b.has(bs_, F_SOLID) { break; }
            if super::features::place_placed(&c.tree, w, r, q, false) {
                // placeDirt
                for l in p.1..p.1 + i { rooted_dirt(c, w, r, (p.0, l, p.2)); }
                placed = true;
                break;
            }
        }
    }
    if placed {
        // placeRoots
        let (i, j) = (c.h_radius, c.h_span);
        for _ in 0..c.h_attempts {
            let dx = r.next_int_b(i) - r.next_int_b(i);
            let dy = r.next_int_b(j) - r.next_int_b(j);
            let dz = r.next_int_b(i) - r.next_int_b(i);
            let m = add(p, dx, dy, dz);
            if w.is_empty(m) {
                let s = c.hanging.get(w, r, m);
                let up = w.get(add(m, 0, 1, 0));
                if super::survive::can_survive(w, s, m) && b.sturdy(up, Dir::Down) { w.set(m, s); }
            }
        }
    }
    true
}
fn space_for_tree(c: &RootSys, w: &World, p: P) -> bool {
    let b = bs();
    for i in 1..=c.space {
        let s = w.get(add(p, 0, i, 0));
        if !(b.air(s) || (i + 1 <= c.water && b.water(s))) { return false; }
    }
    true
}
fn rooted_dirt(c: &RootSys, w: &mut World, r: &mut Rng, p: P) {
    let k = c.radius;
    for _ in 0..c.attempts {
        let dx = r.next_int_b(k) - r.next_int_b(k);
        let dz = r.next_int_b(k) - r.next_int_b(k);
        let q = add(p, dx, 0, dz);
        if bs().tag(w.get(q), &c.replaceable) { let s = c.dirt.get(w, r, q); w.set(q, s); }
    }
}

// ---------------------------------------------------------------- the End and the small ones

/// ChorusFlowerBlock.generatePlant.
pub fn chorus_generate(w: &mut World, r: &mut Rng, p: P, i: i32) {
    let s = chorus_conn(w, p);
    w.set(p, s);
    chorus_grow(w, r, p, p, i, 0);
}
/// ChorusPlantBlock.getStateWithConnections of a chorus plant.
fn chorus_conn(w: &World, p: P) -> S {
    let b = bs();
    let is = |q: P, down: bool| { let n = b.name(w.get(q)); n == "chorus_plant" || n == "chorus_flower" || (down && n == "end_stone") };
    let mut s = b.id("chorus_plant");
    s = b.set_bool(s, "down", is(add(p, 0, -1, 0), true));
    s = b.set_bool(s, "up", is(add(p, 0, 1, 0), false));
    s = b.set_bool(s, "north", is(add(p, 0, 0, -1), false));
    s = b.set_bool(s, "east", is(add(p, 1, 0, 0), false));
    s = b.set_bool(s, "south", is(add(p, 0, 0, 1), false));
    b.set_bool(s, "west", is(add(p, -1, 0, 0), false))
}
fn all_neighbors_empty(w: &World, p: P, skip: Option<Dir>) -> bool { HORIZ.iter().all(|&d| Some(d) == skip || w.is_empty(rel(p, d))) }
fn chorus_grow(w: &mut World, r: &mut Rng, p: P, p2: P, i: i32, j: i32) {
    let b = bs();
    let mut k = r.next_int_b(4) + 1;
    if j == 0 { k += 1; }
    for l in 0..k {
        let q = add(p, 0, l + 1, 0);
        if !all_neighbors_empty(w, q, None) { return; }
        let s = chorus_conn(w, q);
        w.set(q, s);
        let d = add(q, 0, -1, 0);
        let s = chorus_conn(w, d);
        w.set(d, s);
    }
    let mut bl = false;
    if j < 4 {
        let mut m = r.next_int_b(4);
        if j == 0 { m += 1; }
        for _ in 0..m {
            let d = HORIZ[r.next_int_b(4) as usize];
            let q = rel(add(p, 0, k, 0), d);
            if (q.0 - p2.0).abs() < i && (q.2 - p2.2).abs() < i && w.is_empty(q) && w.is_empty(add(q, 0, -1, 0)) && all_neighbors_empty(w, q, Some(d.opp())) {
                bl = true;
                let s = chorus_conn(w, q);
                w.set(q, s);
                let o = rel(q, d.opp());
                let s = chorus_conn(w, o);
                w.set(o, s);
                chorus_grow(w, r, q, p2, i, j + 1);
            }
        }
    }
    if !bl { w.set(add(p, 0, k, 0), b.set_int(b.id("chorus_flower"), "age", 5)); }
}
/// EndGatewayFeature.place (the exit is the block entity's).
fn end_gateway(w: &mut World, p: P) {
    let b = bs();
    // BlockPos.betweenClosed: x fastest, then y, then z
    for z in p.2 - 1..=p.2 + 1 { for y in p.1 - 2..=p.1 + 2 { for x in p.0 - 1..=p.0 + 1 {
        let (bl, bl2, bl3, bl4) = (x == p.0, y == p.1, z == p.2, (y - p.1).abs() == 2);
        let s = if bl && bl2 && bl3 { b.id("end_gateway") } else if bl2 { b.air } else if (bl4 && bl && bl3) || ((bl || bl3) && !bl4) { b.id("bedrock") } else { b.air };
        w.set((x, y, z), s);
    } } }
}
/// EndPlatformFeature.createEndPlatform(level, pos, false).
fn end_platform(w: &mut World, p: P) {
    let b = bs();
    for i in -2..=2 { for j in -2..=2 { for k in -1..3 {
        let q = add(p, j, k, i);
        let s = if k == -1 { b.id("obsidian") } else { b.air };
        if !b.is(w.get(q), s) { w.set(q, s); }
    } } }
}
/// VoidStartPlatformFeature.place (PLATFORM_OFFSET (8, 3, 8), its chunk (0, 0)).
fn void_start_platform(w: &mut World, p: P) {
    let b = bs();
    let (cx, cz) = (p.0 >> 4, p.2 >> 4);
    if cx.abs().max(cz.abs()) > 1 { return; }
    let c = (8, p.1 + 3, 8);
    for i in cz << 4..=(cz << 4) + 15 { for j in cx << 4..=(cx << 4) + 15 {
        if (c.0 - j).abs().max((c.2 - i).abs()) <= 16 {
            let q = (j, c.1, i);
            w.set(q, if q == c { b.id("cobblestone") } else { b.id("stone") });
        }
    } }
}
/// BlockPileFeature.place.
fn block_pile(prov: &Prov, w: &mut World, r: &mut Rng, p: P) -> bool {
    if p.1 < w.min_y() + 5 { return false; }
    let i = 2 + r.next_int_b(2);
    let j = 2 + r.next_int_b(2);
    for z in p.2 - j..=p.2 + j { for y in p.1..=p.1 + 1 { for x in p.0 - i..=p.0 + i {
        let (k, l) = (p.0 - x, p.2 - z);
        let q = (x, y, z);
        if ((k * k + l * l) as f32) <= r.next_float() * 10.0f32 - r.next_float() * 6.0f32 { pile_try(prov, w, r, q); }
        else if (r.next_float() as f64) < 0.031 { pile_try(prov, w, r, q); }
    } } }
    true
}
fn pile_try(prov: &Prov, w: &mut World, r: &mut Rng, q: P) {
    let b = bs();
    if !w.is_empty(q) { return; }
    let below = w.get(add(q, 0, -1, 0));
    let ok = if b.name(below) == "dirt_path" { r.next_bool() } else { b.sturdy(below, Dir::Up) };
    if ok { let s = prov.get(w, r, q); w.set(q, s); }
}
/// BonusChestFeature.place.
fn bonus_chest(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let (bx, bz) = ((p.0 >> 4) << 4, (p.2 >> 4) << 4);
    let mut xs: Vec<i32> = (bx..=bx + 15).collect();
    shuffle(&mut xs, r);
    let mut zs: Vec<i32> = (bz..=bz + 15).collect();
    shuffle(&mut zs, r);
    for &x in &xs { for &z in &zs {
        let q = (x, w.height(Hm::MotionBlockingNoLeaves, x, z), z);
        let s = w.get(q);
        let blk = b.d.block(s);
        let empty_coll = blk.coll == crate::data::NO_SHAPE || b.d.shapes.get(blk.coll as usize).map_or(true, |l| l.is_empty());
        if w.is_empty(q) || empty_coll {
            w.set(q, b.id("chest"));
            // RandomizableContainer.setBlockEntityLootTable: the loot seed
            let seed = r.next_long();
            w.bes.push(([q.0, q.1, q.2], crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str("minecraft:chests/spawn_bonus_chest".into())), ("LootTableSeed", crate::nbt::N::Long(seed))])));
            let torch = b.id("torch");
            for d in HORIZ {
                let t = rel(q, d);
                if b.sturdy_center(w.get(add(t, 0, -1, 0)), Dir::Up) { w.set(t, torch); }
            }
            return true;
        }
    } }
    false
}

// ---------------------------------------------------------------- sculk_patch

#[allow(clippy::too_many_arguments)]
fn sculk_patch(charges: i32, per_charge: i32, attempts: i32, growth: i32, spread: i32, rare: &IntP, catalyst: f32, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !can_spread_from(w, p) { return false; }
    let mut sp = Spreader { cursors: vec![] };
    for j in 0..spread + growth {
        for _ in 0..charges { sp.add_cursors(p, per_charge); }
        let bl = j < spread;
        for _ in 0..attempts { sp.update_cursors(w, r, p, bl); }
        sp.cursors.clear();
    }
    let below = add(p, 0, -1, 0);
    if r.next_float() <= catalyst && coll_full_block(w.get(below)) { w.set(p, b.id("sculk_catalyst")); }
    let k = rare.sample(r);
    for _ in 0..k {
        let q = add(p, r.next_int_b(5) - 2, 0, r.next_int_b(5) - 2);
        if b.air(w.get(q)) && b.sturdy(w.get(add(q, 0, -1, 0)), Dir::Up) { w.set(q, b.set_bool(b.id("sculk_shrieker"), "can_summon", true)); }
    }
    true
}
/// BlockState.isCollisionShapeFullBlock.
fn coll_full_block(s: S) -> bool {
    let b = bs();
    let blk = b.d.block(s);
    if blk.coll == crate::data::NO_SHAPE { return false; }
    b.d.shapes.get(blk.coll as usize).map_or(false, |l| l.iter().any(|c| c[0] <= 0.0 && c[1] <= 0.0 && c[2] <= 0.0 && c[3] >= 1.0 && c[4] >= 1.0 && c[5] >= 1.0))
}
fn can_spread_from(w: &World, p: P) -> bool {
    let b = bs();
    let s = w.get(p);
    if matches!(b.name(s), "sculk" | "sculk_vein") { return true; }
    if !b.air(s) && !(b.name(s) == "water" && b.source(s)) { return false; }
    DIRS.iter().any(|&d| coll_full_block(w.get(rel(p, d))))
}

fn manhattan(a: P, c: P) -> i32 { (a.0 - c.0).abs() + (a.1 - c.1).abs() + (a.2 - c.2).abs() }
fn dist_sqr(a: P, c: P) -> f64 { let d = ((a.0 - c.0) as f64, (a.1 - c.1) as f64, (a.2 - c.2) as f64); d.0 * d.0 + d.1 * d.1 + d.2 * d.2 }
fn name(w: &World, p: P) -> &'static str { bs().name(w.get(p)) }
fn has_face(s: S, d: Dir) -> bool { bs().get(s, d.name()).as_deref() == Some("true") }
fn is_vein(s: S) -> bool { bs().name(s) == "sculk_vein" }
fn faces_of(s: S) -> u8 { if !matches!(bs().name(s), "sculk_vein" | "glow_lichen") { return 0; } DIRS.iter().filter(|&&d| has_face(s, d)).fold(0, |m, &d| m | 1 << d.idx()) }
fn axis_of(d: Dir) -> usize { d.idx() / 2 }
fn fluid_empty(s: S) -> bool { !bs().fluid(s) }
fn vein_default() -> S { bs().id("sculk_vein") }
fn replaceable_wg(s: S) -> bool { bs().tag(s, "minecraft:sculk_replaceable_world_gen") }
fn place_post(w: &mut World, q: P, s: S) -> bool { let ok = w.set(q, s); if ok { w.mark_post(q); } ok }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Spread { SamePosition, SamePlane, WrapAround }
const DEFAULT_ORDER: [Spread; 3] = [Spread::SamePosition, Spread::SamePlane, Spread::WrapAround];
const SAME_SPACE: [Spread; 1] = [Spread::SamePosition];
/// SpreadType.getSpreadPos(pos, toward, face).
fn spread_pos(t: Spread, p: P, toward: Dir, face: Dir) -> (P, Dir) {
    match t { Spread::SamePosition => (p, toward), Spread::SamePlane => (rel(p, toward), face), Spread::WrapAround => (rel(rel(p, toward), face), toward.opp()) }
}
/// SculkVeinBlock.SculkVeinSpreaderConfig.stateCanBeReplaced.
pub fn vein_state_can_be_replaced(w: &World, from: P, to: P, d: Dir, s: S) -> bool {
    let b = bs();
    if matches!(name(w, rel(to, d)), "sculk" | "sculk_catalyst" | "moving_piston") { return false; }
    if manhattan(from, to) == 2 && b.sturdy(w.get(rel(from, d.opp())), d) { return false; }
    if !fluid_empty(s) && !b.water(s) { return false; }
    if matches!(b.name(s), "fire" | "soul_fire") { return false; }
    b.has(s, F_REPL) || b.air(s) || is_vein(s) || (b.name(s) == "water" && b.source(s))
}
/// MultifaceBlock.isValidStateForPlacement of the vein.
fn valid_for_placement(w: &World, s: S, p: P, d: Dir) -> bool {
    if is_vein(s) && has_face(s, d) { return false; }
    can_attach_to(w.get(rel(p, d)), d)
}
/// MultifaceBlock.getStateForPlacement of the vein.
fn state_for_placement(w: &World, s: S, p: P, d: Dir) -> Option<S> {
    let b = bs();
    if !valid_for_placement(w, s, p, d) { return None; }
    let base = if is_vein(s) { s } else if b.water(s) && b.source(s) { b.set_bool(vein_default(), "waterlogged", true) } else { vein_default() };
    Some(b.set_bool(base, d.name(), true))
}
fn spread_from_face_toward(w: &World, types: &[Spread], s: S, p: P, face: Dir, toward: Dir) -> Option<(P, Dir)> {
    if axis_of(toward) == axis_of(face) { return None; }
    if !(!is_vein(s) || (has_face(s, face) && !has_face(s, toward))) { return None; }
    for &t in types {
        let (q, f) = spread_pos(t, p, toward, face);
        let s2 = w.get(q);
        if vein_state_can_be_replaced(w, p, q, f, s2) && valid_for_placement(w, s2, q, f) { return Some((q, f)); }
    }
    None
}
/// MultifaceSpreader.spreadAll with the vein's config (markPostProcessing in world generation).
fn spread_all(w: &mut World, types: &[Spread], s: S, p: P) -> i64 {
    let other = !is_vein(s);
    let mut n = 0;
    for face in DIRS {
        if !(other || has_face(s, face)) { continue; }
        for toward in DIRS {
            let Some((q, f)) = spread_from_face_toward(w, types, s, p, face, toward) else { continue };
            let cur = w.get(q);
            if let Some(ns) = state_for_placement(w, cur, q, f) { if place_post(w, q, ns) { n += 1; } }
        }
    }
    n
}
fn regrow(w: &mut World, p: P, s: S, faces: u8) -> bool {
    let b = bs();
    let mut ns = vein_default();
    let mut any = false;
    for d in DIRS {
        if faces >> d.idx() & 1 == 0 { continue; }
        if can_attach_to(w.get(rel(p, d)), d) { ns = b.set_bool(ns, d.name(), true); any = true; }
    }
    if !any { return false; }
    if !fluid_empty(s) { ns = b.set_bool(ns, "waterlogged", true); }
    w.set(p, ns);
    true
}
fn vein_discharged(w: &mut World, s: S, p: P) {
    let b = bs();
    if !is_vein(s) { return; }
    let mut s = s;
    for d in DIRS { if has_face(s, d) && name(w, rel(p, d)) == "sculk" { s = b.set_bool(s, d.name(), false); } }
    if faces_of(s) == 0 { s = if fluid_empty(w.get(p)) { b.air } else { b.water }; }
    w.set(p, s);
}
/// SculkVeinBlock.hasSubstrateAccess (the level's #sculk_replaceable).
fn has_substrate_access(w: &World, s: S, p: P) -> bool { is_vein(s) && DIRS.iter().any(|&d| has_face(s, d) && bs().tag(w.get(rel(p, d)), "minecraft:sculk_replaceable")) }
fn attempt_place_sculk(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let s = w.get(p);
    let mut order = DIRS;
    shuffle(&mut order, r);
    for d in order {
        if !has_face(s, d) { continue; }
        let q = rel(p, d);
        if !replaceable_wg(w.get(q)) { continue; }
        let sculk = b.id("sculk");
        w.set(q, sculk);
        spread_all(w, &DEFAULT_ORDER, sculk, q);
        for d3 in DIRS {
            if d3 == d.opp() { continue; }
            let q3 = rel(q, d3);
            let s4 = w.get(q3);
            if is_vein(s4) { vein_discharged(w, s4, q3); }
        }
        return true;
    }
    false
}
fn can_place_growth(w: &World, p: P) -> bool {
    let up = w.get(add(p, 0, 1, 0));
    if !(bs().air(up) || bs().name(up) == "water") { return false; }
    let mut i = 0;
    for z in -4..=4 { for y in 0..=2 { for x in -4..=4 {
        if matches!(name(w, add(p, x, y, z)), "sculk_sensor" | "sculk_shrieker") { i += 1; }
        if i > 2 { return false; }
    } } }
    true
}
// the world generation spreader: growth cost 50, no-growth radius 1, charge decay 5, additional decay 10
const GROWTH: i32 = 50;
const NO_GROWTH: i32 = 1;
const DECAY: i32 = 5;
const ADD_DECAY: i32 = 10;
fn decay_penalty(p: P, c: P, i: i32) -> i32 {
    let f = ((dist_sqr(p, c).sqrt() as f32) - NO_GROWTH as f32).powi(2);
    let k = (24 - NO_GROWTH) * (24 - NO_GROWTH);
    let g = (f / k as f32).min(1.0);
    1.max((i as f32 * g * 0.5) as i32)
}
fn sculk_use_charge(w: &mut World, r: &mut Rng, cur: &Cursor, c: P) -> i32 {
    let b = bs();
    let i = cur.charge;
    if i == 0 || r.next_int_b(DECAY) != 0 { return i; }
    let p = cur.pos;
    let near = dist_sqr(p, c) < (NO_GROWTH * NO_GROWTH) as f64;
    if !near && can_place_growth(w, p) {
        if r.next_int_b(GROWTH) < i {
            let q = add(p, 0, 1, 0);
            let mut g = if r.next_int_b(11) == 0 { b.set_bool(b.id("sculk_shrieker"), "can_summon", true) } else { b.id("sculk_sensor") };
            if !fluid_empty(w.get(q)) { g = b.set_bool(g, "waterlogged", true); }
            w.set(q, g);
        }
        return 0.max(i - GROWTH);
    }
    if r.next_int_b(ADD_DECAY) != 0 { i } else { i - if near { 1 } else { decay_penalty(p, c, i) } }
}
#[derive(Clone, Debug)]
struct Cursor { pos: P, charge: i32, update_delay: i32, decay_delay: i32, facings: Option<u8> }
struct Spreader { cursors: Vec<Cursor> }
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beh { Sculk, Vein, Default }
fn beh(s: S) -> Beh { match bs().name(s) { "sculk" => Beh::Sculk, "sculk_vein" => Beh::Vein, _ => Beh::Default } }
fn non_corner() -> Vec<P> {
    let mut v = vec![];
    for z in -1..=1 { for y in -1..=1 { for x in -1..=1 { if (x == 0 || y == 0 || z == 0) && !(x == 0 && y == 0 && z == 0) { v.push((x, y, z)); } } } }
    v
}
fn unobstructed(w: &World, p: P, d: Dir) -> bool { !bs().sturdy(w.get(rel(p, d)), d.opp()) }
fn movement_unobstructed(w: &World, a: P, c: P) -> bool {
    if manhattan(a, c) == 1 { return true; }
    let v = (c.0 - a.0, c.1 - a.1, c.2 - a.2);
    let dx = if v.0 < 0 { Dir::West } else { Dir::East };
    let dy = if v.1 < 0 { Dir::Down } else { Dir::Up };
    let dz = if v.2 < 0 { Dir::North } else { Dir::South };
    if v.0 == 0 { unobstructed(w, a, dy) || unobstructed(w, a, dz) } else if v.1 == 0 { unobstructed(w, a, dx) || unobstructed(w, a, dz) } else { unobstructed(w, a, dx) || unobstructed(w, a, dy) }
}
fn valid_movement_pos(w: &World, r: &mut Rng, p: P) -> Option<P> {
    let mut v = non_corner();
    shuffle(&mut v, r);
    let mut m = p;
    for o in v {
        let q = add(p, o.0, o.1, o.2);
        let s = w.get(q);
        if matches!(bs().name(s), "sculk" | "sculk_vein") && movement_unobstructed(w, p, q) {
            m = q;
            if has_substrate_access(w, s, q) { break; }
        }
    }
    if m == p { None } else { Some(m) }
}
impl Spreader {
    fn add_cursors(&mut self, p: P, mut i: i32) {
        while i > 0 { let j = i.min(1000); if self.cursors.len() < 32 { self.cursors.push(Cursor { pos: p, charge: j, update_delay: 0, decay_delay: 1, facings: None }); } i -= j; }
    }
    fn attempt_spread_vein(w: &mut World, b: Beh, p: P, s: S, facings: Option<u8>) -> bool {
        match (b, facings) {
            (Beh::Default, None) => { let cur = w.get(p); spread_all(w, &SAME_SPACE, cur, p) > 0 }
            (Beh::Default, Some(f)) if f != 0 => if !bs().air(s) && !bs().water(s) { false } else { regrow(w, p, s, f) },
            _ => spread_all(w, &DEFAULT_ORDER, s, p) > 0,
        }
    }
    fn update_cursor(w: &mut World, r: &mut Rng, cur: &mut Cursor, c: P, spread: bool) {
        if cur.charge <= 0 { return; }
        if cur.update_delay > 0 { cur.update_delay -= 1; return; }
        let mut s = w.get(cur.pos);
        let mut b = beh(s);
        if spread && Self::attempt_spread_vein(w, b, cur.pos, s, cur.facings) && b != Beh::Sculk { s = w.get(cur.pos); b = beh(s); }
        cur.charge = match b {
            Beh::Sculk => sculk_use_charge(w, r, cur, c),
            Beh::Vein => if spread && attempt_place_sculk(w, r, cur.pos) { cur.charge - 1 } else if r.next_int_b(DECAY) == 0 { (cur.charge as f32 * 0.5).floor() as i32 } else { cur.charge },
            Beh::Default => if cur.decay_delay > 0 { cur.charge } else { 0 },
        };
        if cur.charge <= 0 { if b == Beh::Vein { vein_discharged(w, s, cur.pos); } return; }
        if let Some(q) = valid_movement_pos(w, r, cur.pos) {
            if b == Beh::Vein { vein_discharged(w, s, cur.pos); }
            cur.pos = q;
            if dist_sqr(q, (c.0, q.1, c.2)) >= 15.0 * 15.0 { cur.charge = 0; return; }
            s = w.get(q);
        }
        if matches!(bs().name(s), "sculk" | "sculk_vein") { cur.facings = Some(faces_of(s)); }
        cur.decay_delay = if b == Beh::Default { (cur.decay_delay - 1).max(0) } else { 1 };
        cur.update_delay = 1;
    }
    /// SculkSpreader.updateCursors in world generation (no merging; the level events are not sent).
    fn update_cursors(&mut self, w: &mut World, r: &mut Rng, c: P, spread: bool) {
        let mut cs = std::mem::take(&mut self.cursors);
        for cur in cs.iter_mut() { Self::update_cursor(w, r, cur, c, spread); }
        cs.retain(|e| e.charge > 0);
        self.cursors = cs;
    }
}
