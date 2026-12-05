//! The template structures: NetherFossilStructure (+ NetherFossilPieces), ShipwreckStructure (+ ShipwreckPieces), OceanRuinStructure
//! (+ OceanRuinPieces with the cluster), RuinedPortalStructure (setups, giant portals, mirror, findSuitableY by placement), and
//! EndCityStructure with EndCityPieces' section generators (house tower, tower, tower bridge, fat tower; recursiveChildren with its
//! random genDepth and collision rule). Boxes come from the template sizes (simple::template_piece).
use super::simple::{template_piece, template_size, transform, with_x};
use super::{intersects, Ctx, Hm, Piece, Stub, Tx, BB, K};
use crate::json::J;
use crate::wg::rand::Rng;

fn is_air(s: &str) -> bool { s == "minecraft:air" || s == "minecraft:cave_air" || s == "minecraft:void_air" || s.is_empty() }
fn is_fluid(s: &str) -> bool { s.starts_with("minecraft:water") || s.starts_with("minecraft:lava") }
/// Mth.nextInt(random, a, b).
fn mth_next_int(r: &mut Rng, a: i32, b: i32) -> i32 { if a >= b { a } else { r.next_int_b(b - a + 1) + a } }
/// HeightProvider.sample for the constant and uniform providers.
fn height(ctx: &mut Ctx, j: &J) -> Option<i32> {
    let (min_y, h) = (ctx.min_y().max(ctx.wg.level_min_y), ctx.wg.rs.settings.height.min(ctx.wg.level_height));
    if j.get("type").s() == "minecraft:uniform" {
        let a = crate::wg::surface::anchor(j.get("min_inclusive"), min_y, h).ok()?;
        let b = crate::wg::surface::anchor(j.get("max_inclusive"), min_y, h).ok()?;
        Some(if a > b { a } else { ctx.rng.next_int_b(b - a + 1) + a })
    } else { crate::wg::surface::anchor(if j.get("value").is_null() { j } else { j.get("value") }, min_y, h).ok() }
}

/// NetherFossilStructure.findGenerationPoint.
pub fn nether_fossil<'b>(ctx: &mut Ctx, s: &J) -> Option<Stub<'b>> {
    let i = (ctx.cx << 4) + ctx.rng.next_int_b(16);
    let j = (ctx.cz << 4) + ctx.rng.next_int_b(16);
    let k = ctx.sea_level();
    let mut l = height(ctx, s.get("height"))?;
    let col = ctx.base_column(i, j);
    let at = |y: i32| -> &str { col.get((y - ctx.min_y()) as usize).map_or("minecraft:air", |s| s.as_str()) };
    while l > k {
        let a = at(l);
        l -= 1;
        let b = at(l);
        if is_air(a) && (b == "minecraft:soul_sand" || (!is_air(b) && !is_fluid(b))) { break; }
    }
    if l <= k { return None; }
    let pos = [i, l, j];
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| {
        let rot = ctx.rng.next_int_b(4) as u8;
        let n = ctx.rng.next_int_b(14) + 1;
        template_piece("minecraft:nefos", 0, &format!("minecraft:nether_fossils/fossil_{n}"), pos, rot, 0, [0, 0, 0]).into_iter().collect()
    }) })
}

const SHIP_BEACHED: [&str; 11] = ["with_mast", "sideways_full", "sideways_fronthalf", "sideways_backhalf", "rightsideup_full", "rightsideup_fronthalf",
    "rightsideup_backhalf", "with_mast_degraded", "rightsideup_full_degraded", "rightsideup_fronthalf_degraded", "rightsideup_backhalf_degraded"];
const SHIP_OCEAN: [&str; 20] = ["with_mast", "upsidedown_full", "upsidedown_fronthalf", "upsidedown_backhalf", "sideways_full", "sideways_fronthalf",
    "sideways_backhalf", "rightsideup_full", "rightsideup_fronthalf", "rightsideup_backhalf", "with_mast_degraded", "upsidedown_full_degraded",
    "upsidedown_fronthalf_degraded", "upsidedown_backhalf_degraded", "sideways_full_degraded", "sideways_fronthalf_degraded", "sideways_backhalf_degraded",
    "rightsideup_full_degraded", "rightsideup_fronthalf_degraded", "rightsideup_backhalf_degraded"];
/// ShipwreckStructure: on top of the chunk centre; the piece at (minX, 90, minZ) around pivot (4, 0, 15). The height adjustment of the
/// oversized templates moves only the template position (not the box) and is the last draw: it is left to the placement step.
pub fn shipwreck<'b>(ctx: &mut Ctx, beached: bool) -> Option<Stub<'b>> {
    let pos = ctx.top_of_center(if beached { Hm::WorldSurfaceWg } else { Hm::OceanFloorWg });
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| {
        let rot = ctx.rng.next_int_b(4) as u8;
        let list: &[&str] = if beached { &SHIP_BEACHED } else { &SHIP_OCEAN };
        let name = list[ctx.rng.next_int_b(list.len() as i32) as usize];
        // no shipwreck template of 1.21.1 is larger than 32 (isTooBigToFitInWorldGenRegion): the height is always set at placement
        template_piece("minecraft:shipwreck", 0, &format!("minecraft:shipwreck/{name}"), [ctx.cx << 4, 90, ctx.cz << 4], rot, 0, [4, 0, 15])
            .map(|p| with_x(p, Tx::Ship { beached })).into_iter().collect()
    }) })
}

/// OceanRuinStructure / OceanRuinPieces.addPieces.
pub fn ocean_ruin<'b>(ctx: &mut Ctx, s: &J) -> Option<Stub<'b>> {
    let warm = s.get("biome_temp").s() == "warm";
    let (large, cluster) = (s.get("large_probability").f() as f32, s.get("cluster_probability").f() as f32);
    let pos = ctx.top_of_center(Hm::OceanFloorWg);
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| {
        let r = &mut ctx.rng;
        let p = [ctx.cx << 4, 90, ctx.cz << 4];
        let rot = r.next_int_b(4) as u8;
        let mut out = vec![];
        let bl = r.next_float() <= large;
        ruin(&mut out, r, warm, p, rot, bl, if bl { 0.9 } else { 0.8 });
        if bl && r.next_float() <= cluster {
            let p3 = transform([15, 0, 15], 0, rot, [0, 0, 0]);
            let p3 = [p3[0] + p[0], p3[1] + 90, p3[2] + p[2]];
            let bx = super::bb(p[0], 90, p[2], p3[0], p3[1], p3[2]);
            let b4 = [p[0].min(p3[0]), 90, p[2].min(p3[2])];
            let mut list = vec![];
            for (ax, bx_, az, bz) in [(-16, (1, 8), 16, (1, 7)), (-16, (1, 8), 0, (1, 7)), (-16, (1, 8), -16, (4, 8)), (0, (1, 7), 16, (1, 7)),
                (0, (1, 7), -16, (4, 6)), (16, (1, 7), 16, (3, 8)), (16, (1, 7), 0, (1, 7)), (16, (1, 7), -16, (4, 8))] {
                let x = ax + mth_next_int(r, bx_.0, bx_.1);
                let z = az + mth_next_int(r, bz.0, bz.1);
                list.push([b4[0] + x, 90, b4[2] + z]);
            }
            let n = mth_next_int(r, 4, 8);
            for _ in 0..n {
                if list.is_empty() { continue; }
                let k = r.next_int_b(list.len() as i32) as usize;
                let p5 = list.remove(k);
                let rot2 = r.next_int_b(4) as u8;
                let p6 = transform([5, 0, 6], 0, rot2, [0, 0, 0]);
                let b2 = super::bb(p5[0], p5[1], p5[2], p6[0] + p5[0], p6[1] + p5[1], p6[2] + p5[2]);
                if !intersects(&b2, &bx) { ruin(&mut out, r, warm, p5, rot2, false, 0.8); }
            }
        }
        out
    }) })
}
fn ruin(out: &mut Vec<Piece>, r: &mut Rng, warm: bool, p: [i32; 3], rot: u8, big: bool, f: f32) {
    let mk = |name: String, integrity: f32| template_piece("minecraft:orp", 0, &format!("minecraft:underwater_ruin/{name}"), p, rot, 0, [0, 0, 0])
        .map(|q| with_x(q, Tx::Ruin { integrity, large: big, warm }));
    if warm {
        let name = if big { format!("big_warm_{}", [4, 5, 6, 7][r.next_int_b(4) as usize]) } else { format!("warm_{}", r.next_int_b(8) + 1) };
        out.extend(mk(name, f));
    } else {
        let (n, i) = if big { let i = r.next_int_b(4); ([1, 2, 3, 8][i as usize], "big_") } else { (r.next_int_b(8) + 1, "") };
        for (kind, g) in [("brick", f), ("cracked", 0.7), ("mossy", 0.5)] { out.extend(mk(format!("{i}{kind}_{n}"), g)); }
    }
}

/// RuinedPortalStructure.findGenerationPoint with findSuitableY.
pub fn ruined_portal<'b>(ctx: &mut Ctx, s: &J) -> Option<Stub<'b>> {
    let setups = s.get("setups").arr();
    let r = &mut ctx.rng;
    let setup = if setups.len() > 1 {
        let f: f32 = setups.iter().map(|x| x.get("weight").f() as f32).sum();
        let mut g = r.next_float();
        setups.iter().find(|x| { g -= x.get("weight").f() as f32 / f; g < 0.0 })?
    } else { setups.first()? };
    let p = setup.get("air_pocket_probability").f() as f32;
    let air = if p == 0.0 { false } else if p == 1.0 { true } else { r.next_float() < p };
    let name = if r.next_float() < 0.05 { format!("giant_portal_{}", r.next_int_b(3) + 1) } else { format!("portal_{}", r.next_int_b(10) + 1) };
    let name = format!("minecraft:ruined_portal/{name}");
    let size = template_size(&name)?;
    let rot = r.next_int_b(4) as u8;
    let mirror = if r.next_float() < 0.5 { 0 } else { 2 };
    let pivot = [size[0] / 2, 0, size[2] / 2];
    let origin = [ctx.cx << 4, 0, ctx.cz << 4];
    let bx = super::simple::template_box(origin, rot, pivot, mirror, size);
    let c = super::center(&bx);
    let placement = setup.get("placement").s();
    let hm = if placement == "on_ocean_floor" { Hm::OceanFloorWg } else { Hm::WorldSurfaceWg };
    let i = ctx.base_height(c[0], c[2], hm) - 1;
    let j = bx[4] - bx[1] + 1;
    let r = &mut ctx.rng;
    let k = ctx.wg.level_min_y + 15;
    let within = |r: &mut Rng, a: i32, b: i32| if a < b { r.next_int_b(b - a + 1) + a } else { b };
    let l = match placement {
        "in_nether" => if air { r.next_int_b(69) + 32 } else if r.next_float() < 0.5 { r.next_int_b(3) + 27 } else { r.next_int_b(72) + 29 },
        "in_mountain" => within(r, 70, i - j),
        "underground" => within(r, k, i - j),
        "partly_buried" => i - j + r.next_int_b(7) + 2,
        _ => i,
    };
    let cols: Vec<Vec<String>> = [(bx[0], bx[2]), (bx[3], bx[2]), (bx[0], bx[5]), (bx[3], bx[5])].iter().map(|&(x, z)| ctx.base_column(x, z)).collect();
    let my = ctx.min_y();
    let opaque = |st: &str| !is_air(st) && (hm == Hm::WorldSurfaceWg || !is_fluid(st));
    let mut n = l;
    'y: while n > k {
        let mut o = 0;
        for col in &cols {
            let st = col.get((n - my) as usize).map_or("minecraft:air", |s| s.as_str());
            if n >= my && opaque(st) { o += 1; if o == 3 { break 'y; } }
        }
        n -= 1;
    }
    let pos = [origin[0], n, origin[2]];
    let x = Tx::Portal { placement: placement.to_string(), cold: false, mossiness: setup.get("mossiness").f() as f32, air_pocket: air,
        overgrown: setup.get("overgrown").b(), vines: setup.get("vines").b(), blackstone: setup.get("replace_with_blackstone").b() };
    let can_be_cold = setup.get("can_be_cold").b();
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| {
        let mut x = x;
        // RuinedPortalStructure: properties.cold = Biome.coldEnoughToSnow at the stub, the biome from the biome source at its quart
        if can_be_cold {
            let bi = crate::wg::surface::biome_id(&ctx.wg.biome_at(pos[0] >> 2, pos[1] >> 2, pos[2] >> 2));
            if let (Tx::Portal { cold, .. }, Some(info)) = (&mut x, crate::wg::surface::biome_table().0.get(bi as usize)) {
                *cold = crate::wg::surface::cold_enough_to_snow(info, pos[0], pos[1], pos[2]);
            }
        }
        template_piece("minecraft:rupo", 0, &name, pos, rot, mirror, pivot).map(|p| with_x(p, x)).into_iter().collect()
    }) })
}

/// An EndCityPiece: template, position, rotation, overwrite flag; genDepth set by recursiveChildren.
#[derive(Clone)]
struct Ec { name: &'static str, pos: [i32; 3], rot: u8, depth: i32, bb: BB }
fn ec(name: &'static str, pos: [i32; 3], rot: u8) -> Ec {
    let size = template_size(&format!("minecraft:end_city/{name}")).unwrap_or([1, 1, 1]);
    Ec { name, pos, rot, depth: 0, bb: super::simple::template_box(pos, rot, [0, 0, 0], 0, size) }
}
/// EndCityPieces.addPiece: the new piece at the parent's template position moved by calculateConnectedPosition.
fn add_piece(parent: &Ec, off: [i32; 3], name: &'static str, rot: u8) -> Ec {
    let mut p = ec(name, parent.pos, rot);
    // calculateConnectedPosition: the offset in the parent's settings minus BlockPos.ZERO in the child's (ZERO for any rotation, pivot ZERO)
    let d = transform(off, 0, parent.rot, [0, 0, 0]);
    p.pos = [p.pos[0] + d[0], p.pos[1] + d[1], p.pos[2] + d[2]];
    p.bb = super::moved(&p.bb, d[0], d[1], d[2]);
    p
}
#[derive(Clone, Copy, PartialEq)]
enum Gen { House, Tower, Bridge, Fat }
/// recursiveChildren.
fn recurse(g: Gen, i: i32, parent: &Ec, list: &mut Vec<Ec>, r: &mut Rng, ship: &mut bool) -> bool { recurse_at(g, i, parent, [0, 0, 0], list, r, ship) }
/// recursiveChildren with the position the house generator places its base floor at (the others ignore it).
fn recurse_at(g: Gen, i: i32, parent: &Ec, off: [i32; 3], list: &mut Vec<Ec>, r: &mut Rng, ship: &mut bool) -> bool {
    if i > 8 { return false; }
    let mut l2 = vec![];
    if generate(g, i, parent, off, &mut l2, r, ship) {
        let j = r.next_int();
        let mut bad = false;
        for p in l2.iter_mut() {
            p.depth = j;
            if let Some(c) = list.iter().find(|q| intersects(&q.bb, &p.bb)) { if c.depth != parent.depth { bad = true; break; } }
        }
        if !bad { list.extend(l2); return true; }
    }
    false
}
fn push(list: &mut Vec<Ec>, p: Ec) -> Ec { list.push(p.clone()); p }
fn generate(g: Gen, i: i32, parent: &Ec, off: [i32; 3], list: &mut Vec<Ec>, r: &mut Rng, ship: &mut bool) -> bool {
    let rot = parent.rot;
    match g {
        Gen::House => {
            if i > 8 { return false; }
            let mut p = push(list, add_piece(parent, off, "base_floor", rot));
            match r.next_int_b(3) {
                0 => { push(list, add_piece(&p, [-1, 4, -1], "base_roof", rot)); }
                1 => {
                    p = push(list, add_piece(&p, [-1, 0, -1], "second_floor_2", rot));
                    p = push(list, add_piece(&p, [-1, 8, -1], "second_roof", rot));
                    recurse(Gen::Tower, i + 1, &p, list, r, ship);
                }
                _ => {
                    p = push(list, add_piece(&p, [-1, 0, -1], "second_floor_2", rot));
                    p = push(list, add_piece(&p, [-1, 4, -1], "third_floor_2", rot));
                    p = push(list, add_piece(&p, [-1, 8, -1], "third_roof", rot));
                    recurse(Gen::Tower, i + 1, &p, list, r, ship);
                }
            }
            true
        }
        Gen::Tower => {
            let a = r.next_int_b(2);
            let b = r.next_int_b(2);
            let mut p = push(list, add_piece(parent, [3 + a, -3, 3 + b], "tower_base", rot));
            p = push(list, add_piece(&p, [0, 7, 0], "tower_piece", rot));
            let mut p3 = if r.next_int_b(3) == 0 { Some(p.clone()) } else { None };
            let j = 1 + r.next_int_b(3);
            for k in 0..j {
                p = push(list, add_piece(&p, [0, 4, 0], "tower_piece", rot));
                if k < j - 1 && r.next_bool() { p3 = Some(p.clone()); }
            }
            if let Some(p3) = p3 {
                for (tr, off) in [(0u8, [1, -1, 0]), (1, [6, -1, 1]), (3, [0, -1, 5]), (2, [5, -1, 6])] {
                    if r.next_bool() {
                        let p4 = push(list, add_piece(&p3, off, "bridge_end", (rot + tr) % 4));
                        recurse(Gen::Bridge, i + 1, &p4, list, r, ship);
                    }
                }
                push(list, add_piece(&p, [-1, 4, -1], "tower_top", rot));
            } else {
                if i != 7 { return recurse(Gen::Fat, i + 1, &p, list, r, ship); }
                push(list, add_piece(&p, [-1, 4, -1], "tower_top", rot));
            }
            true
        }
        Gen::Bridge => {
            let j = r.next_int_b(4) + 1;
            let mut first = add_piece(parent, [0, 0, -4], "bridge_piece", rot);
            first.depth = -1;
            let mut p = push(list, first);
            let mut k = 0;
            for _ in 0..j {
                if r.next_bool() { p = push(list, add_piece(&p, [0, k, -4], "bridge_piece", rot)); k = 0; }
                else {
                    p = if r.next_bool() { push(list, add_piece(&p, [0, k, -4], "bridge_steep_stairs", rot)) } else { push(list, add_piece(&p, [0, k, -8], "bridge_gentle_stairs", rot)) };
                    k = 4;
                }
            }
            if !*ship && r.next_int_b(10 - i) == 0 {
                let a = r.next_int_b(8);
                let b = r.next_int_b(10);
                push(list, add_piece(&p, [-8 + a, k, -70 + b], "ship", rot));
                *ship = true;
            } else if !recurse_at(Gen::House, i + 1, &p, [-3, k + 1, -11], list, r, ship) { return false; }
            let mut end = add_piece(&p, [4, k, 0], "bridge_end", (rot + 2) % 4);
            end.depth = -1;
            push(list, end);
            true
        }
        Gen::Fat => {
            let mut p = push(list, add_piece(parent, [-3, 4, -3], "fat_tower_base", rot));
            p = push(list, add_piece(&p, [0, 4, 0], "fat_tower_middle", rot));
            let mut jj = 0;
            while jj < 2 && r.next_int_b(3) != 0 {
                p = push(list, add_piece(&p, [0, 8, 0], "fat_tower_middle", rot));
                for (tr, off) in [(0u8, [4, -1, 0]), (1, [12, -1, 4]), (3, [0, -1, 8]), (2, [8, -1, 12])] {
                    if r.next_bool() {
                        let p3 = push(list, add_piece(&p, off, "bridge_end", (rot + tr) % 4));
                        recurse(Gen::Bridge, i + 1, &p3, list, r, ship);
                    }
                }
                jj += 1;
            }
            push(list, add_piece(&p, [-2, 8, -2], "fat_tower_top", rot));
            true
        }
    }
}
/// EndCityStructure.findGenerationPoint (getLowestYIn5by5BoxOffset7Blocks, y >= 60) and startHouseTower.
pub fn end_city<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let rot = ctx.rng.next_int_b(4) as u8;
    let (i, j) = match rot { 1 => (-5, 5), 2 => (-5, -5), 3 => (5, -5), _ => (5, 5) };
    let (k, l) = ((ctx.cx << 4) + 7, (ctx.cz << 4) + 7);
    let y = ctx.lowest_y(k, l, i, j);
    if y < 60 { return None; }
    let pos = [k, y, l];
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| {
        let r = &mut ctx.rng;
        let mut ship = false;
        let mut list = vec![];
        let mut p = push(&mut list, ec("base_floor", pos, rot));
        p = push(&mut list, add_piece(&p, [-1, 0, -1], "second_floor_1", rot));
        p = push(&mut list, add_piece(&p, [-1, 4, -1], "third_floor_1", rot));
        p = push(&mut list, add_piece(&p, [-1, 8, -1], "third_roof", rot));
        recurse(Gen::Tower, 1, &p, &mut list, r, &mut ship);
        list.into_iter().map(|e| Piece { id: "minecraft:ecp", bb: e.bb, o: Some(super::Dir::North), depth: e.depth,
            k: K::Template { name: format!("minecraft:end_city/{}", e.name), pos: e.pos, rot: e.rot, mirror: 0, pivot: [0, 0, 0],
                // EndCityPieces.addPiece's overwrite flag: false for these floors only
                x: Tx::EndCity { ow: !matches!(e.name, "second_floor_1" | "third_floor_1" | "second_floor_2" | "second_roof" | "third_floor_2") } } }).collect()
    }) })
}
