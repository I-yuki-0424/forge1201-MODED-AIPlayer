//! Unit W5: MineshaftPieces' postProcess: MineShaftPiece (canBeReplaced, isInInvalidLocation, isSupportingBox, setPlanksBlock), the
//! corridor (air, cobwebs, supports with torches, chest minecarts as entities with their loot table seed, the cave spider spawner, planks
//! under the floor, double supports with pillars or chains, rails), the crossing (one or two floors, pillars, planks), the room (the floor
//! cleared, the entrances, the upper half sphere) and the stairs.
use super::mineshaft::Ms;
use super::pieces::{inside, replaceable_by_structures, Sp};
use super::post::Ctx;
use super::{Piece, K};
use crate::wg::feature::bs::{bs, Dir as D, S, F_LIQUID};
use crate::wg::feature::region::World;
use crate::wg::rand::Rng;

struct Ty { planks: S, wood: S, fence: S }
fn ty(mesa: bool) -> Ty {
    let b = bs();
    if mesa { Ty { planks: b.id("dark_oak_planks"), wood: b.id("dark_oak_log"), fence: b.id("dark_oak_fence") } }
    else { Ty { planks: b.id("oak_planks"), wood: b.id("oak_log"), fence: b.id("oak_fence") } }
}
const FALLING: &[&str] = &["sand", "red_sand", "gravel", "anvil", "chipped_anvil", "damaged_anvil", "dragon_egg"];

pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let K::Ms { mesa, v } = p.k.clone() else { return };
    let t = ty(mesa);
    let b = c.bb;
    if invalid(w, &p.bb, &b) { return; }
    // MineShaftPiece.canBeReplaced: not the type's planks, wood, fence, nor chain (read through getBlock: air outside the box)
    let (pl, wd, fc) = (t.planks, t.wood, t.fence);
    let can = move |w: &World, q: (i32, i32, i32)| {
        let x = bs();
        let s = if inside(&b, q) { w.get(q) } else { x.air };
        !x.is(s, pl) && !x.is(s, wd) && !x.is(s, fc) && x.name(s) != "chain"
    };
    let x = bs();
    let air = x.cave_air;
    match v {
        Ms::Corridor { rails, spider, num, spawner } => {
            let sp = Sp::new(p.bb, p.o);
            let m = num * 5 - 1;
            sp.gen_box(w, &b, 0, 0, 0, 2, 1, m, air, air, false, &can);
            sp.gen_maybe_box(w, &b, r, 0.8, 0, 2, 0, 2, 2, m, air, air, false, false, &can);
            if spider { sp.gen_maybe_box(w, &b, r, 0.6, 0, 0, 0, 2, 1, m, x.id("cobweb"), air, false, true, &can); }
            let mut placed = spawner;
            for n in 0..num {
                let o = 2 + n * 5;
                support(w, &sp, &b, 0, 0, o, 2, 2, r, &t, &can);
                for (f, i, k) in [(0.1, 0, o - 1), (0.1, 2, o - 1), (0.1, 0, o + 1), (0.1, 2, o + 1), (0.05, 0, o - 2), (0.05, 2, o - 2), (0.05, 0, o + 2), (0.05, 2, o + 2)] {
                    cobweb(w, &sp, &b, r, f, i, 2, k, &can);
                }
                if r.next_int_b(100) == 0 { chest(w, &sp, &b, r, 2, 0, o - 1, c, &can); }
                if r.next_int_b(100) == 0 { chest(w, &sp, &b, r, 0, 0, o + 1, c, &can); }
                if spider && !placed {
                    let q = o - 1 + r.next_int_b(3);
                    let pos = sp.pos(1, 0, q);
                    if inside(&b, pos) && sp.interior(w, 1, 0, q, &b) {
                        placed = true;
                        w.set(pos, x.id("spawner"));
                        // SpawnerBlockEntity.setEntityId(CAVE_SPIDER, random): the spawn data, no draw in 1.21.1's BaseSpawner.setEntityId
                        c.sink.block_entities.push(([pos.0, pos.1, pos.2], crate::nbt::comp(vec![("SpawnData", crate::nbt::comp(vec![("entity",
                            crate::nbt::comp(vec![("id", crate::nbt::N::Str("minecraft:cave_spider".into()))]))]))])));
                    }
                }
            }
            for n in 0..=2 { for o in 0..=m { planks(w, &sp, &b, t.planks, n, -1, o); } }
            double_support(w, &sp, &b, 0, -1, 2, &t);
            if num > 1 { double_support(w, &sp, &b, 0, -1, m - 2, &t); }
            if rails {
                let rail = x.set(x.id("rail"), "shape", "north_south");
                for q in 0..=m {
                    let s = sp.get(w, 1, -1, q, &b);
                    if !x.air(s) && super::tmpl::solid_render(s) {
                        let f = if sp.interior(w, 1, 0, q, &b) { 0.7 } else { 0.9 };
                        sp.maybe_block(w, &b, r, f, 1, 0, q, rail, &can);
                    }
                }
            }
            if let K::Ms { v: Ms::Corridor { spawner, .. }, .. } = &mut p.k { *spawner = placed; }
        }
        Ms::Crossing { two, .. } => {
            let sp = Sp::new(p.bb, None);
            let a = p.bb;
            if two {
                sp.gen_box(w, &b, a[0] + 1, a[1], a[2], a[3] - 1, a[1] + 2, a[5], air, air, false, &can);
                sp.gen_box(w, &b, a[0], a[1], a[2] + 1, a[3], a[1] + 2, a[5] - 1, air, air, false, &can);
                sp.gen_box(w, &b, a[0] + 1, a[4] - 2, a[2], a[3] - 1, a[4], a[5], air, air, false, &can);
                sp.gen_box(w, &b, a[0], a[4] - 2, a[2] + 1, a[3], a[4], a[5] - 1, air, air, false, &can);
                sp.gen_box(w, &b, a[0] + 1, a[1] + 3, a[2] + 1, a[3] - 1, a[1] + 3, a[5] - 1, air, air, false, &can);
            } else {
                sp.gen_box(w, &b, a[0] + 1, a[1], a[2], a[3] - 1, a[4], a[5], air, air, false, &can);
                sp.gen_box(w, &b, a[0], a[1], a[2] + 1, a[3], a[4], a[5] - 1, air, air, false, &can);
            }
            for (i, k) in [(a[0] + 1, a[2] + 1), (a[0] + 1, a[5] - 1), (a[3] - 1, a[2] + 1), (a[3] - 1, a[5] - 1)] {
                if !x.air(sp.get(w, i, a[4] + 1, k, &b)) { sp.gen_box(w, &b, i, a[1], k, i, a[4], k, t.planks, air, false, &can); }
            }
            for j in a[0]..=a[3] { for k in a[2]..=a[5] { planks(w, &sp, &b, t.planks, j, a[1] - 1, k); } }
        }
        Ms::Room { entrances } => {
            let sp = Sp::new(p.bb, None);
            let a = p.bb;
            sp.gen_box(w, &b, a[0], a[1] + 1, a[2], a[3], (a[1] + 3).min(a[4]), a[5], air, air, false, &can);
            for e in &entrances { sp.gen_box(w, &b, e[0], e[4] - 2, e[2], e[3], e[4], e[5], air, air, false, &can); }
            sp.upper_half_sphere(w, &b, a[0], a[1] + 4, a[2], a[3], a[4], a[5], air, &can);
        }
        Ms::Stairs => {
            let sp = Sp::new(p.bb, p.o);
            sp.gen_box(w, &b, 0, 5, 0, 2, 7, 1, air, air, false, &can);
            sp.gen_box(w, &b, 0, 0, 7, 2, 2, 8, air, air, false, &can);
            for i in 0..5 { sp.gen_box(w, &b, 0, 5 - i - if i < 4 { 1 } else { 0 }, 2 + i, 2, 7 - i, 2 + i, air, air, false, &can); }
        }
    }
}

/// MineShaftPiece.isInInvalidLocation: a mineshaft_blocking biome at the centre or a liquid on the faces of the piece box (+1) within the chunk box.
fn invalid(w: &mut World, own: &super::BB, b: &super::BB) -> bool {
    let x = bs();
    let (i, j, k) = ((own[0] - 1).max(b[0]), (own[1] - 1).max(b[1]), (own[2] - 1).max(b[2]));
    let (l, m, n) = ((own[3] + 1).min(b[3]), (own[4] + 1).min(b[4]), (own[5] + 1).min(b[5]));
    if w.biome((i + l) / 2, (j + m) / 2, (k + n) / 2) == crate::wg::feature::biome("minecraft:deep_dark") { return true; }
    let liq = |w: &World, q: (i32, i32, i32)| x.has(w.get(q), F_LIQUID);
    for o in i..=l { for p in k..=n { if liq(w, (o, j, p)) || liq(w, (o, m, p)) { return true; } } }
    for o in i..=l { for p in j..=m { if liq(w, (o, p, k)) || liq(w, (o, p, n)) { return true; } } }
    for o in k..=n { for p in j..=m { if liq(w, (i, p, o)) || liq(w, (l, p, o)) { return true; } } }
    false
}
/// MineShaftPiece.setPlanksBlock.
fn planks(w: &mut World, sp: &Sp, b: &super::BB, s: S, i: i32, j: i32, k: i32) {
    if !sp.interior(w, i, j, k, b) { return; }
    let p = sp.pos(i, j, k);
    if !bs().sturdy(w.get(p), D::Up) { w.set(p, s); }
}
/// MineShaftCorridor.placeSupport.
#[allow(clippy::too_many_arguments)]
fn support(w: &mut World, sp: &Sp, b: &super::BB, i: i32, j: i32, k: i32, l: i32, m: i32, r: &mut Rng, t: &Ty, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
    // isSupportingBox(i, m, l, k): every block above the beam is solid (not air)
    for q in i..=m { if bs().air(sp.get(w, q, l + 1, k, b)) { return; } }
    let x = bs();
    let air = x.cave_air;
    sp.gen_box(w, b, i, j, k, i, l - 1, k, x.set_bool(t.fence, "west", true), air, false, can);
    sp.gen_box(w, b, m, j, k, m, l - 1, k, x.set_bool(t.fence, "east", true), air, false, can);
    if r.next_int_b(4) == 0 {
        sp.gen_box(w, b, i, l, k, i, l, k, t.planks, air, false, can);
        sp.gen_box(w, b, m, l, k, m, l, k, t.planks, air, false, can);
    } else {
        sp.gen_box(w, b, i, l, k, m, l, k, t.planks, air, false, can);
        sp.maybe_block(w, b, r, 0.05, i + 1, l, k - 1, x.set(x.id("wall_torch"), "facing", "south"), can);
        sp.maybe_block(w, b, r, 0.05, i + 1, l, k + 1, x.set(x.id("wall_torch"), "facing", "north"), can);
    }
}
/// MineShaftCorridor.maybePlaceCobWeb.
#[allow(clippy::too_many_arguments)]
fn cobweb(w: &mut World, sp: &Sp, b: &super::BB, r: &mut Rng, f: f32, i: i32, j: i32, k: i32, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
    if sp.interior(w, i, j, k, b) && r.next_float() < f && sturdy_neighbours(w, sp, b, i, j, k, 2) { sp.place_if(w, bs().id("cobweb"), i, j, k, b, can); }
}
/// MineShaftCorridor.hasSturdyNeighbours (Direction.values() order).
fn sturdy_neighbours(w: &World, sp: &Sp, b: &super::BB, i: i32, j: i32, k: i32, l: i32) -> bool {
    let p = sp.pos(i, j, k);
    let mut m = 0;
    for d in crate::wg::feature::bs::DIRS {
        let o = d.off();
        let q = (p.0 + o.0, p.1 + o.1, p.2 + o.2);
        if inside(b, q) && bs().sturdy(w.get(q), d.opp()) { m += 1; if m >= l { return true; } }
    }
    false
}
/// MineShaftCorridor.createChest: a rail and a chest minecart (an entity with the loot table and its seed).
#[allow(clippy::too_many_arguments)]
fn chest(w: &mut World, sp: &Sp, b: &super::BB, r: &mut Rng, i: i32, j: i32, k: i32, c: &mut Ctx, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
    let x = bs();
    let p = sp.pos(i, j, k);
    if inside(b, p) && x.air(w.get(p)) && !x.air(w.get((p.0, p.1 - 1, p.2))) {
        let s = x.set(x.id("rail"), "shape", if r.next_bool() { "north_south" } else { "east_west" });
        sp.place_if(w, s, i, j, k, b, can);
        let seed = r.next_long();
        // new MinecartChest(level, x + 0.5, y + 0.5, z + 0.5), setLootTable(ABANDONED_MINESHAFT, seed) (unit W9: the tag the server reads)
        let tag = crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str("minecraft:chests/abandoned_mineshaft".into())), ("LootTableSeed", crate::nbt::N::Long(seed))]);
        c.sink.entities.push(("minecraft:chest_minecart".into(), [p.0 as f64 + 0.5, p.1 as f64 + 0.5, p.2 as f64 + 0.5], super::tmpl::How::Template { nbt: tag, finalize: false }));
    }
}
/// MineShaftCorridor.placeDoubleLowerOrUpperSupport.
fn double_support(w: &mut World, sp: &Sp, b: &super::BB, i: i32, j: i32, k: i32, t: &Ty) {
    for ii in [i, i + 2] { if bs().is(sp.get(w, ii, j, k, b), t.planks) { pillar_or_chain(w, sp, b, t.wood, ii, j, k, t); } }
}
/// MineShaftCorridor.fillPillarDownOrChainUp.
#[allow(clippy::too_many_arguments)]
fn pillar_or_chain(w: &mut World, sp: &Sp, b: &super::BB, s: S, i: i32, j: i32, k: i32, t: &Ty) {
    let p = sp.pos(i, j, k);
    if !inside(b, p) { return; }
    let x = bs();
    let l = p.1;
    let (mut down, mut up) = (true, true);
    let mut m = 1;
    while down || up {
        if down {
            let q = (p.0, l - m, p.2);
            let s2 = w.get(q);
            let rep = replaceable_by_structures(s2) && x.name(s2) != "lava";
            if !rep && x.sturdy(s2, D::Up) { for y in l - m + 1..l { w.set((p.0, y, p.2), s); } return; }
            down = m <= 20 && rep && q.1 > w.min_y() + 1;
        }
        if up {
            let q = (p.0, l + m, p.2);
            let s2 = w.get(q);
            let rep = replaceable_by_structures(s2);
            if !rep && x.sturdy_center(s2, D::Down) && !FALLING.contains(&x.name(s2)) && !x.name(s2).ends_with("_concrete_powder") {
                w.set((p.0, l + 1, p.2), t.fence);
                for y in l + 2..l + m { w.set((p.0, y, p.2), x.id("chain")); }
                return;
            }
            up = m <= 50 && rep && q.1 < w.max_y() - 1;
        }
        m += 1;
    }
}
