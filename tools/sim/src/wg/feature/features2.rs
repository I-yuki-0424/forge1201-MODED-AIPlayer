//! Unit W3a: the cave, ice and End features of 1.21.1 (configurations read from `Conf::cfg` when placed): geode, monster_room,
//! dripstone_cluster, large_dripstone, pointed_dripstone, bamboo, forest_rock (BlockBlobFeature), underwater_magma, vines, end_spike,
//! end_island, the nether features (replace blobs, glowstone, forest vegetation, twisting and weeping vines, basalt pillar, delta, basalt
//! columns), blue_ice, iceberg, ice_spike, desert_well. The remaining types (sculk_patch, fossil, chorus_plant, end_gateway, end_platform,
//! void_start_platform, root_system, block_pile, bonus_chest) place nothing yet: docs/proposed/fabric-engine/unit-W3a.md.
use super::bs::{bs, rel, Dir, S, DIRS, HORIZ, F_SOLID, F_SOLID_RENDER};
use super::features::mark_above;
use super::place::{between, shuffle, FloatP, IntP, Prov, Registry, P};
use super::region::{Hm, World};
use crate::json::J;
use crate::wg::noise::{clamped_map, floor, Normal};
use crate::wg::rand::{Legacy, Rng};

/// The feature types of unit W3b (trees, huge mushrooms, huge fungi): `features::trees_w3b`.
/// root_system places its tree (the configured tree feature) before the roots, so it goes with the trees.
pub const TREES_W3B: &[&str] = &["minecraft:tree", "minecraft:huge_brown_mushroom", "minecraft:huge_red_mushroom", "minecraft:huge_fungus", "minecraft:root_system"];

#[derive(Debug)]
pub enum Cfg2 {
    Geode(Box<Geode>),
    Raw,
}
#[derive(Debug)]
pub struct Geode {
    filling: Prov, inner: Prov, alt_inner: Prov, middle: Prov, outer: Prov, placements: Vec<S>, cannot_replace: String, invalid: String,
    layers: [f64; 4], crack_chance: f64, crack_size: f64, crack_offset: i32, noise_mul: f64, potential: f64, alt_chance: f64, require_alt: bool,
    outer_wall: IntP, points: IntP, point_offset: IntP, min_off: i32, max_off: i32, invalid_threshold: i32,
}
impl Cfg2 {
    pub fn parse(_r: &mut Registry, kind: &str, j: &J) -> Option<Cfg2> {
        match kind {
            "minecraft:kelp" | "minecraft:coral_tree" | "minecraft:coral_claw" | "minecraft:coral_mushroom" | "minecraft:freeze_top_layer" => None,
            k if TREES_W3B.contains(&k) => None,
            "minecraft:geode" => {
                let b = j.get("blocks"); let l = j.get("layers"); let c = j.get("crack");
                Some(Cfg2::Geode(Box::new(Geode {
                    filling: Prov::parse(b.get("filling_provider")), inner: Prov::parse(b.get("inner_layer_provider")), alt_inner: Prov::parse(b.get("alternate_inner_layer_provider")),
                    middle: Prov::parse(b.get("middle_layer_provider")), outer: Prov::parse(b.get("outer_layer_provider")),
                    placements: b.get("inner_placements").arr().iter().map(|e| bs().parse(e)).collect(),
                    cannot_replace: b.get("cannot_replace").s().trim_start_matches('#').to_string(), invalid: b.get("invalid_blocks").s().trim_start_matches('#').to_string(),
                    layers: [l.get("filling").f(), l.get("inner_layer").f(), l.get("middle_layer").f(), l.get("outer_layer").f()],
                    crack_chance: c.get("generate_crack_chance").f(), crack_size: c.get("base_crack_size").f(), crack_offset: c.get("crack_point_offset").i() as i32,
                    noise_mul: j.get("noise_multiplier").f(), potential: j.get("use_potential_placements_chance").f(), alt_chance: j.get("use_alternate_layer0_chance").f(),
                    require_alt: j.get("placements_require_layer0_alternate").b(), outer_wall: IntP::parse(j.get("outer_wall_distance")),
                    points: IntP::parse(j.get("distribution_points")), point_offset: IntP::parse(j.get("point_offset")),
                    min_off: j.get("min_gen_offset").i() as i32, max_off: j.get("max_gen_offset").i() as i32, invalid_threshold: j.get("invalid_blocks_threshold").i() as i32,
                })))
            }
            _ => Some(Cfg2::Raw),
        }
    }
}

pub fn place2(c: &Cfg2, kind: &str, j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    match (c, kind) {
        (Cfg2::Geode(g), _) => geode(g, w, r, p),
        (_, "minecraft:monster_room") => monster_room(w, r, p),
        (_, "minecraft:dripstone_cluster") => dripstone_cluster(j, w, r, p),
        (_, "minecraft:large_dripstone") => large_dripstone(j, w, r, p),
        (_, "minecraft:pointed_dripstone") => pointed_dripstone(j, w, r, p),
        (_, "minecraft:bamboo") => bamboo(j.get("probability").f() as f32, w, r, p),
        (_, "minecraft:forest_rock") => forest_rock(bs().parse(j.get("state")), w, r, p),
        (_, "minecraft:underwater_magma") => underwater_magma(j, w, r, p),
        (_, "minecraft:vines") => vines(w, p),
        (_, "minecraft:end_spike") => end_spike(w, r, p),
        (_, "minecraft:end_island") => end_island(w, r, p),
        (_, "minecraft:netherrack_replace_blobs") => replace_blobs(j, w, r, p),
        (_, "minecraft:glowstone_blob") => glowstone(w, r, p),
        (_, "minecraft:nether_forest_vegetation") => nether_veg(j, w, r, p),
        (_, "minecraft:twisting_vines") => twisting(j, w, r, p),
        (_, "minecraft:weeping_vines") => weeping(w, r, p),
        (_, "minecraft:basalt_pillar") => basalt_pillar(w, r, p),
        (_, "minecraft:delta_feature") => delta(j, w, r, p),
        (_, "minecraft:basalt_columns") => basalt_columns(j, w, r, p),
        (_, "minecraft:blue_ice") => blue_ice(w, r, p),
        (_, "minecraft:iceberg") => iceberg(j, w, r, p),
        (_, "minecraft:ice_spike") => ice_spike(w, r, p),
        (_, "minecraft:desert_well") => desert_well(w, r, p),
        (_, "minecraft:fossil") => super::fossil::fossil(j, w, r, p),
        _ => false,
    }
}

/// Feature.safeSetBlock with isReplaceable(tag).
fn safe_set(w: &mut World, p: P, s: S, cannot: &str) { if !bs().tag(w.get(p), cannot) { w.set(p, s); } }
fn dist_sqr(a: P, b: P) -> f64 { let (x, y, z) = ((a.0 - b.0) as f64, (a.1 - b.1) as f64, (a.2 - b.2) as f64); x * x + y * y + z * z }

fn geode_noise(seed: i64) -> Normal {
    // NormalNoise.create(new WorldgenRandom(new LegacyRandomSource(seed)), -4, 1.0)
    Normal::new(&mut Rng::L(Legacy::new(seed)), -4, &[1.0], true)
}
fn geode(g: &Geode, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let (i, j) = (g.min_off, g.max_off);
    let mut list: Vec<(P, i32)> = vec![];
    let k = g.points.sample(r);
    let noise = geode_noise(w.wg.rs.seed);
    let mut list2: Vec<P> = vec![];
    let d = k as f64 / g.outer_wall.max() as f64;
    let e = 1.0 / g.layers[0].sqrt();
    let f = 1.0 / (g.layers[1] + d).sqrt();
    let gg = 1.0 / (g.layers[2] + d).sqrt();
    let h = 1.0 / (g.layers[3] + d).sqrt();
    let l = 1.0 / (g.crack_size + r.next_double() / 2.0 + if k > 3 { d } else { 0.0 }).sqrt();
    let bl = (r.next_float() as f64) < g.crack_chance;
    let mut m = 0;
    for _ in 0..k {
        let o = g.outer_wall.sample(r); let pp = g.outer_wall.sample(r); let q = g.outer_wall.sample(r);
        let p2 = (p.0 + o, p.1 + pp, p.2 + q);
        let s = w.get(p2);
        if b.air(s) || b.tag(s, &g.invalid) { m += 1; if m > g.invalid_threshold { return false; } }
        list.push((p2, g.point_offset.sample(r)));
    }
    if bl {
        let n = r.next_int_b(4);
        let o = k * 2 + 1;
        let (dx, dz) = match n { 0 => (o, 0), 1 => (0, o), 2 => (o, o), _ => (0, 0) };
        for dy in [7, 5, 1] { list2.push((p.0 + dx, p.1 + dy, p.2 + dz)); }
    }
    let mut list3: Vec<P> = vec![];
    let cr = g.cannot_replace.as_str();
    for z in p.2 + i..=p.2 + j { for y in p.1 + i..=p.1 + j { for x in p.0 + i..=p.0 + j {
        let q = (x, y, z);
        let rr = noise.get_value(x as f64, y as f64, z as f64) * g.noise_mul;
        let mut s = 0.0;
        let mut t = 0.0;
        for (pt, off) in &list { s += 1.0 / (dist_sqr(q, *pt) + *off as f64).sqrt() + rr; }
        for pt in &list2 { t += 1.0 / (dist_sqr(q, *pt) + g.crack_offset as f64).sqrt() + rr; }
        if s < h { continue; }
        if bl && t >= l && s < e {
            safe_set(w, q, b.air, cr);
            // the crack's neighbours in Direction order (down, up, north, south, west, east): a fluid there gets scheduleTick(pos, type, 0)
            for d in [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
                let n = (q.0 + d.0, q.1 + d.1, q.2 + d.2);
                let fs = w.get(n);
                w.schedule_fluid(n, fs);
            }
        } else if s >= e {
            let st = g.filling.get(w, r, q); safe_set(w, q, st, cr);
        } else if s >= f {
            let bl2 = (r.next_float() as f64) < g.alt_chance;
            let st = if bl2 { g.alt_inner.get(w, r, q) } else { g.inner.get(w, r, q) };
            safe_set(w, q, st, cr);
            if (!g.require_alt || bl2) && (r.next_float() as f64) < g.potential { list3.push(q); }
        } else if s >= gg {
            let st = g.middle.get(w, r, q); safe_set(w, q, st, cr);
        } else {
            let st = g.outer.get(w, r, q); safe_set(w, q, st, cr);
        }
    } } }
    for q in list3 {
        let mut st = g.placements[r.next_int_b(g.placements.len() as i32) as usize];
        for d in DIRS {
            if b.has_prop(st, "facing") { st = b.set(st, "facing", d.name()); }
            let q6 = rel(q, d);
            let s2 = w.get(q6);
            if b.has_prop(st, "waterlogged") { st = b.set_bool(st, "waterlogged", b.source(s2)); }
            // BuddingAmethystBlock.canClusterGrowAtState
            if b.air(s2) || (b.is(s2, b.water) && b.source(s2)) { safe_set(w, q6, st, cr); break; }
        }
    }
    true
}

fn monster_room(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let solid = |w: &World, q: P| b.has(w.get(q), F_SOLID);
    let cr = "minecraft:features_cannot_replace";
    let j = r.next_int_b(2) + 2;
    let (k, l) = (-j - 1, j + 1);
    let o = r.next_int_b(2) + 2;
    let (pp, q) = (-o - 1, o + 1);
    let mut cnt = 0;
    for s in k..=l { for t in -1..=4 { for u in pp..=q {
        let p2 = (p.0 + s, p.1 + t, p.2 + u);
        let bl = solid(w, p2);
        if t == -1 && !bl { return false; }
        if t == 4 && !bl { return false; }
        if (s == k || s == l || u == pp || u == q) && t == 0 && w.is_empty(p2) && w.is_empty((p2.0, p2.1 + 1, p2.2)) { cnt += 1; }
    } } }
    if !(1..=5).contains(&cnt) { return false; }
    let (chest, spawner) = (b.id("chest"), b.id("spawner"));
    for s in k..=l { let mut t = 3; while t >= -1 { for u in pp..=q {
        let p2 = (p.0 + s, p.1 + t, p.2 + u);
        let st = w.get(p2);
        if s == k || t == -1 || u == pp || s == l || t == 4 || u == q {
            if p2.1 >= w.min_y() && !solid(w, (p2.0, p2.1 - 1, p2.2)) { w.set(p2, b.cave_air); }
            else if b.has(st, F_SOLID) && !b.is(st, chest) {
                if t == -1 && r.next_int_b(4) != 0 { safe_set(w, p2, b.id("mossy_cobblestone"), cr); } else { safe_set(w, p2, b.id("cobblestone"), cr); }
            }
        } else if !b.is(st, chest) && !b.is(st, spawner) { safe_set(w, p2, b.cave_air, cr); }
    } t -= 1; } }
    // two chests, each up to three tries (Java's break leaves only the tries' loop)
    for _ in 0..2 {
        for _ in 0..3 {
            let ux = p.0 + r.next_int_b(j * 2 + 1) - j;
            let ww = p.2 + r.next_int_b(o * 2 + 1) - o;
            let p3 = (ux, p.1, ww);
            if !w.is_empty(p3) { continue; }
            let x = HORIZ.iter().filter(|&&d| solid(w, rel(p3, d))).count();
            if x == 1 {
                let st = reorient(w, p3, chest);
                safe_set(w, p3, st, cr);
                // RandomizableContainer.setBlockEntityLootTable: the loot seed when the chest (its block entity) is there
                if b.is(w.get(p3), chest) { let seed = r.next_long(); w.bes.push(([p3.0, p3.1, p3.2], crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str("minecraft:chests/simple_dungeon".into())), ("LootTableSeed", crate::nbt::N::Long(seed))]))); }
                break;
            }
        }
    }
    safe_set(w, p, spawner, cr);
    // SpawnerBlockEntity.setEntityId(Util.getRandom(MOBS, random))
    if b.is(w.get(p), spawner) {
        let mob = ["skeleton", "zombie", "zombie", "spider"][r.next_int_b(4) as usize & 3];
        w.bes.push(([p.0, p.1, p.2], crate::nbt::comp(vec![("SpawnData", crate::nbt::comp(vec![("entity", crate::nbt::comp(vec![("id", crate::nbt::N::Str(format!("minecraft:{mob}")))]))]))])));
    }
    true
}
/// StructurePiece.reorient for a chest.
fn reorient(w: &World, p: P, st: S) -> S {
    let b = bs();
    let mut dir: Option<Dir> = None;
    for d in HORIZ {
        let n = w.get(rel(p, d));
        if b.name(n) == "chest" { return st; }
        if b.has(n, F_SOLID_RENDER) { if dir.is_some() { dir = None; break; } dir = Some(d); }
    }
    if let Some(d) = dir { return b.set(st, "facing", d.opp().name()); }
    let mut d3 = Dir::from_name(&b.get(st, "facing").unwrap_or_default()).unwrap_or(Dir::North);
    let sr = |d: Dir| b.has(w.get(rel(p, d)), F_SOLID_RENDER);
    if sr(d3) { d3 = d3.opp(); }
    if sr(d3) { d3 = d3.cw(); }
    if sr(d3) { d3 = d3.opp(); }
    b.set(st, "facing", d3.name())
}

// ---------------------------------------------------------------- dripstone

fn empty_or_water(s: S) -> bool { let b = bs(); b.air(s) || b.is(s, b.water) }
fn empty_water_lava(s: S) -> bool { let b = bs(); b.air(s) || b.is(s, b.water) || b.is(s, b.lava) }
fn drip_base(s: S) -> bool { let b = bs(); b.name(s) == "dripstone_block" || b.tag(s, "minecraft:dripstone_replaceable_blocks") }
/// Column.scan: (floor, ceiling).
fn column_scan(w: &World, p: P, range: i32, inside: &dyn Fn(S) -> bool, edge: &dyn Fn(S) -> bool) -> Option<(Option<i32>, Option<i32>)> {
    if !inside(w.get(p)) { return None; }
    let scan = |d: i32| {
        let mut y = p.1;
        let mut k = 1;
        while k < range && inside(w.get((p.0, y, p.2))) { y += d; k += 1; }
        if edge(w.get((p.0, y, p.2))) { Some(y) } else { None }
    };
    let c = scan(1);
    let f = scan(-1);
    Some((f, c))
}
fn place_dripstone_block(w: &mut World, p: P) -> bool {
    if bs().tag(w.get(p), "minecraft:dripstone_replaceable_blocks") { w.set(p, bs().id("dripstone_block")); true } else { false }
}
fn pointed(d: Dir, thick: &str) -> S { let b = bs(); b.set(b.set(b.id("pointed_dripstone"), "vertical_direction", d.name()), "thickness", thick) }
/// DripstoneUtils.growPointedDripstone.
fn grow_pointed(w: &mut World, p: P, d: Dir, i: i32, merge: bool) {
    let b = bs();
    if !drip_base(w.get(rel(p, d.opp()))) { return; }
    let mut col = vec![];
    if i >= 3 { col.push(pointed(d, "base")); for _ in 0..i - 3 { col.push(pointed(d, "middle")); } }
    if i >= 2 { col.push(pointed(d, "frustum")); }
    if i >= 1 { col.push(pointed(d, if merge { "tip_merge" } else { "tip" })); }
    let mut q = p;
    for mut s in col {
        let f = w.get(q);
        s = b.set_bool(s, "waterlogged", b.water(f) && b.source(f));
        w.set(q, s);
        q = rel(q, d);
    }
}
fn dripstone_cluster(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    if !empty_or_water(w.get(p)) { return false; }
    let range = j.get("floor_to_ceiling_search_range").i() as i32;
    let height = IntP::parse(j.get("height"));
    let wet = FloatP::parse(j.get("wetness"));
    let dens = FloatP::parse(j.get("density"));
    let radius = IntP::parse(j.get("radius"));
    let layer = IntP::parse(j.get("dripstone_block_layer_thickness"));
    let max_diff = j.get("max_stalagmite_stalactite_height_diff").i() as i32;
    let hdev = j.get("height_deviation").i() as i32;
    let max_center = j.get("max_distance_from_center_affecting_height_bias").i() as i32;
    let max_edge = j.get("max_distance_from_edge_affecting_chance_of_dripstone_column").i() as i32;
    let chance_center = j.get("chance_of_dripstone_column_at_max_distance_from_center").f() as f32;
    let i = height.sample(r);
    let f = wet.sample(r);
    let g = dens.sample(r);
    let jj = radius.sample(r);
    let k = radius.sample(r);
    let b = bs();
    let drip_h = |r: &mut Rng, i: i32, j: i32, f: f32, k: i32| -> i32 {
        if r.next_float() > f { return 0; }
        let l = i.abs() + j.abs();
        let g = clamped_map(l as f64, 0.0, max_center as f64, k as f64 / 2.0, 0.0) as f32;
        crate::wg::noise::clamp_f(g + r.next_gaussian() as f32 * hdev as f32, 0.0, k as f32) as i32
    };
    for l in -jj..=jj { for m in -k..=k {
        let (mm, nn) = (jj - l.abs(), k - m.abs());
        let o = mm.min(nn);
        let d = clamped_map_f(o as f32, 0.0, max_edge as f32, chance_center, 1.0) as f64;
        let q = (p.0 + l, p.1, p.2 + m);
        let Some((floor0, ceil)) = column_scan(w, q, range, &empty_or_water, &|s| !empty_or_water(s)) else { continue };
        if ceil.is_none() && floor0.is_none() { continue; }
        let bl = r.next_float() < f;
        let mut floor_ = floor0;
        if bl && floor0.is_some() && can_place_pool(w, (q.0, floor0.unwrap_or(0), q.2)) {
            let ly = floor0.unwrap_or(0);
            floor_ = Some(ly - 1);
            w.set((q.0, ly, q.2), b.water);
        }
        let bl2 = r.next_double() < d;
        let o2 = if let (Some(c), true) = (ceil, bl2) { if b.is(w.get((q.0, c, q.2)), b.lava) { 0 } else {
            let t = layer.sample(r);
            let mut z = (q.0, c, q.2);
            for _ in 0..t { if !place_dripstone_block(w, z) { break; } z = rel(z, Dir::Up); }
            let n = match floor_ { Some(fy) => i.min(c - fy), None => i };
            drip_h(r, l, m, g, n)
        } } else { 0 };
        let bl3 = r.next_double() < d;
        let m2 = if let (Some(fy), true) = (floor_, bl3) { if b.is(w.get((q.0, fy, q.2)), b.lava) { 0 } else {
            let t = layer.sample(r);
            let mut z = (q.0, fy, q.2);
            for _ in 0..t { if !place_dripstone_block(w, z) { break; } z = rel(z, Dir::Down); }
            if ceil.is_some() { (o2 + between(r, -max_diff, max_diff)).max(0) } else { drip_h(r, l, m, g, i) }
        } } else { 0 };
        let (pdown, wup);
        if let (Some(c), Some(fy)) = (ceil, floor_) {
            if c - o2 <= fy + m2 {
                let s = (c - o2).max(fy + 1);
                let t = (fy + m2).min(c - 1);
                let u = between(r, s, t + 1);
                pdown = c - u; wup = u - 1 - fy;
            } else { pdown = o2; wup = m2; }
        } else { pdown = o2; wup = m2; }
        let height_col = match (ceil, floor_) { (Some(c), Some(fy)) => Some(c - fy - 1), _ => None };
        let bl4 = r.next_bool() && pdown > 0 && wup > 0 && height_col.is_some() && Some(pdown + wup) == height_col;
        if let Some(c) = ceil { grow_pointed(w, (q.0, c - 1, q.2), Dir::Down, pdown, bl4); }
        if let Some(fy) = floor_ { grow_pointed(w, (q.0, fy + 1, q.2), Dir::Up, wup, bl4); }
    } }
    true
}
fn clamped_map_f(d: f32, e: f32, f: f32, g: f32, h: f32) -> f32 {
    let t = (d - e) / (f - e);
    if t < 0.0 { g } else if t > 1.0 { h } else { g + t * (h - g) }
}
fn can_place_pool(w: &World, p: P) -> bool {
    let b = bs();
    let s = w.get(p);
    if b.is(s, b.water) || matches!(b.name(s), "dripstone_block" | "pointed_dripstone") { return false; }
    if b.water(w.get((p.0, p.1 + 1, p.2))) { return false; }
    let adj = |q: P| { let s = w.get(q); b.tag(s, "minecraft:base_stone_overworld") || b.water(s) };
    HORIZ.iter().all(|&d| adj(rel(p, d))) && adj((p.0, p.1 - 1, p.2))
}
fn drip_height(d: f64, e: f64, f: f64, g: f64) -> f64 {
    let d = if d < g { g } else { d };
    let i = d / e * 0.384;
    let j = 0.75 * i.powf(1.3333333333333333);
    let k = i.powf(0.6666666666666666);
    let l = 0.3333333333333333 * i.ln();
    let m = (f * (j - k - l)).max(0.0);
    m / 0.384 * e
}
struct Large { root: P, up: bool, radius: i32, blunt: f64, scale: f64 }
impl Large {
    fn h_at(&self, f: f32) -> i32 { drip_height(f as f64, self.radius as f64, self.scale, self.blunt) as i32 }
}
fn wind_off(wind: Option<(i32, f64, f64)>, p: P) -> P {
    match wind { None => p, Some((oy, x, z)) => { let i = (oy - p.1) as f64; (p.0 + floor(x * i), p.1, p.2 + floor(z * i)) } }
}
fn embedded(w: &World, p: P, i: i32) -> bool {
    if empty_water_lava(w.get(p)) { return false; }
    let g = 6.0f32 / i as f32;
    let mut h = 0.0f32;
    while h < std::f32::consts::PI * 2.0 {
        let j = (crate::jrand::mth_cos(h) * i as f32) as i32;
        let k = (crate::jrand::mth_sin(h) * i as f32) as i32;
        if empty_water_lava(w.get((p.0 + j, p.1, p.2 + k))) { return false; }
        h += g;
    }
    true
}
fn large_dripstone(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !empty_or_water(w.get(p)) { return false; }
    let range = j.get("floor_to_ceiling_search_range").i() as i32;
    let Some((Some(fl), Some(ce))) = column_scan(w, p, range, &empty_or_water, &|s| drip_base(s) || bs().is(s, bs().lava)) else { return false };
    let height = ce - fl - 1;
    if height < 4 { return false; }
    let cr = IntP::parse(j.get("column_radius"));
    let i = (height as f32 * j.get("max_column_radius_to_cave_height_ratio").f() as f32) as i32;
    let jj = i.clamp(cr.min(), cr.max());
    let k = between(r, cr.min(), jj);
    let hs = FloatP::parse(j.get("height_scale"));
    let sb = FloatP::parse(j.get("stalactite_bluntness"));
    let gb = FloatP::parse(j.get("stalagmite_bluntness"));
    let mut a = Large { root: (p.0, ce - 1, p.2), up: false, radius: k, blunt: sb.sample(r) as f64, scale: hs.sample(r) as f64 };
    let mut c = Large { root: (p.0, fl + 1, p.2), up: true, radius: k, blunt: gb.sample(r) as f64, scale: hs.sample(r) as f64 };
    let min_r = j.get("min_radius_for_wind").i() as i32;
    let min_b = j.get("min_bluntness_for_wind").f() as f32 as f64;
    let wind = if a.radius >= min_r && a.blunt >= min_b && c.radius >= min_r && c.blunt >= min_b {
        let f = FloatP::parse(j.get("wind_speed")).sample(r);
        let g = r.next_float() * std::f32::consts::PI;
        Some((p.1, (crate::jrand::mth_cos(g) * f) as f64, (crate::jrand::mth_sin(g) * f) as f64))
    } else { None };
    let mv = |l: &mut Large, w: &World| -> bool {
        while l.radius > 1 {
            let mut q = l.root;
            let i = 10.min(l.h_at(0.0));
            for _ in 0..i {
                if b.is(w.get(q), b.lava) { return false; }
                if embedded(w, wind_off(wind, q), l.radius) { l.root = q; return true; }
                q = (q.0, q.1 + if l.up { -1 } else { 1 }, q.2);
            }
            l.radius /= 2;
        }
        false
    };
    let bl = mv(&mut a, w);
    let bl2 = mv(&mut c, w);
    let place = |l: &Large, w: &mut World, r: &mut Rng| {
        for i in -l.radius..=l.radius { for jx in -l.radius..=l.radius {
            let f = ((i * i + jx * jx) as f32).sqrt();
            if f > l.radius as f32 { continue; }
            let mut k = l.h_at(f);
            if k <= 0 { continue; }
            if (r.next_float() as f64) < 0.2 { k = (k as f32 * (r.next_float() * (1.0f32 - 0.8f32) + 0.8f32)) as i32; }
            let mut q = (l.root.0 + i, l.root.1, l.root.2 + jx);
            let mut placed = false;
            let lim = if l.up { w.height(Hm::WorldSurfaceWg, q.0, q.2) } else { i32::MAX };
            let mut m = 0;
            while m < k && q.1 < lim {
                let z = wind_off(wind, q);
                if empty_water_lava(w.get(z)) { placed = true; w.set(z, bs().id("dripstone_block")); }
                else if placed && bs().tag(w.get(z), "minecraft:base_stone_overworld") { break; }
                q = (q.0, q.1 + if l.up { 1 } else { -1 }, q.2);
                m += 1;
            }
        } }
    };
    if bl { place(&a, w, r); }
    if bl2 { place(&c, w, r); }
    true
}
fn pointed_dripstone(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let up = drip_base(w.get((p.0, p.1 + 1, p.2)));
    let dn = drip_base(w.get((p.0, p.1 - 1, p.2)));
    let d = if up && dn { if r.next_bool() { Dir::Down } else { Dir::Up } } else if up { Dir::Down } else if dn { Dir::Up } else { return false };
    let p2 = rel(p, d.opp());
    let c1 = j.get("chance_of_directional_spread").f() as f32;
    let c2 = j.get("chance_of_spread_radius2").f() as f32;
    let c3 = j.get("chance_of_spread_radius3").f() as f32;
    let taller = j.get("chance_of_taller_dripstone").f() as f32;
    place_dripstone_block(w, p2);
    for dd in HORIZ {
        if r.next_float() > c1 { continue; }
        let q2 = rel(p2, dd);
        place_dripstone_block(w, q2);
        if r.next_float() > c2 { continue; }
        let q3 = rel(q2, DIRS[r.next_int_b(6) as usize]);
        place_dripstone_block(w, q3);
        if r.next_float() > c3 { continue; }
        let q4 = rel(q3, DIRS[r.next_int_b(6) as usize]);
        place_dripstone_block(w, q4);
    }
    let i = if r.next_float() < taller && empty_or_water(w.get(rel(p, d))) { 2 } else { 1 };
    grow_pointed(w, p, d, i, false);
    true
}

// ---------------------------------------------------------------- surface odds and ends

fn bamboo(prob: f32, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !w.is_empty(p) { return true; }
    if !b.tag(w.get((p.0, p.1 - 1, p.2)), "minecraft:bamboo_plantable_on") { return true; }
    let j = r.next_int_b(12) + 5;
    let trunk = b.set(b.set(b.set(b.id("bamboo"), "age", "1"), "leaves", "none"), "stage", "0");
    if r.next_float() < prob {
        let k = r.next_int_b(4) + 1;
        for l in p.0 - k..=p.0 + k { for m in p.2 - k..=p.2 + k {
            let (n, o) = (l - p.0, m - p.2);
            if n * n + o * o <= k * k {
                let q = (l, w.height(Hm::WorldSurface, l, m) - 1, m);
                if b.tag(w.get(q), "minecraft:dirt") { w.set(q, b.id("podzol")); }
            }
        } }
    }
    let mut q = p;
    let mut k = 0;
    while k < j && w.is_empty(q) { w.set(q, trunk); q = (q.0, q.1 + 1, q.2); k += 1; }
    if q.1 - p.1 >= 3 {
        w.set(q, b.set(b.set(trunk, "leaves", "large"), "stage", "1"));
        w.set((q.0, q.1 - 1, q.2), b.set(trunk, "leaves", "large"));
        w.set((q.0, q.1 - 2, q.2), b.set(trunk, "leaves", "small"));
    }
    true
}
fn forest_rock(st: S, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let mut p = p;
    while p.1 > w.min_y() + 3 {
        let dn = (p.0, p.1 - 1, p.2);
        if !w.is_empty(dn) { let s = w.get(dn); if b.tag(s, "minecraft:dirt") || b.tag(s, "minecraft:base_stone_overworld") { break; } }
        p = dn;
    }
    if p.1 <= w.min_y() + 3 { return false; }
    for _ in 0..3 {
        let j = r.next_int_b(2); let k = r.next_int_b(2); let l = r.next_int_b(2);
        let f = (j + k + l) as f32 * 0.333f32 + 0.5f32;
        for z in p.2 - l..=p.2 + l { for y in p.1 - k..=p.1 + k { for x in p.0 - j..=p.0 + j {
            if dist_sqr((x, y, z), p) <= (f * f) as f64 { w.set((x, y, z), st); }
        } } }
        p = (p.0 - 1 + r.next_int_b(2), p.1 - r.next_int_b(2), p.2 - 1 + r.next_int_b(2));
    }
    true
}
fn underwater_magma(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let range = j.get("floor_search_range").i() as i32;
    let prob = j.get("placement_probability_per_valid_position").f() as f32;
    let rad = j.get("placement_radius_around_floor").i() as i32;
    let water = |s: S| bs().is(s, bs().water);
    let Some((Some(fy), _)) = column_scan(w, p, range, &water, &|s| !water(s)) else { return false };
    let c = (p.0, fy, p.2);
    let wa = |w: &World, q: P| { let s = w.get(q); b.is(s, b.water) || b.air(s) };
    let mut n = 0;
    let magma = b.id("magma_block");
    for z in c.2 - rad..=c.2 + rad { for y in c.1 - rad..=c.1 + rad { for x in c.0 - rad..=c.0 + rad {
        let q = (x, y, z);
        if !(r.next_float() < prob) { continue; }
        if wa(w, q) || wa(w, (q.0, q.1 - 1, q.2)) || HORIZ.iter().any(|&d| wa(w, rel(q, d))) { continue; }
        w.set(q, magma);
        n += 1;
    } } }
    n > 0
}
fn vines(w: &mut World, p: P) -> bool {
    let b = bs();
    if !w.is_empty(p) { return false; }
    for d in DIRS {
        // VineBlock.isAcceptableNeighbour = MultifaceBlock.canAttachTo (the collision shape counts: vines hang on leaves)
        if d != Dir::Down && super::tree::can_attach_to(w.get(rel(p, d)), d) {
            let s = b.set_bool(b.id("vine"), d.name(), true);
            w.set(p, s);
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------- the End

/// SpikeFeature.getSpikesForLevel: (center x, center z, radius, height, guarded).
pub fn end_spikes(seed: i64) -> Vec<(i32, i32, i32, i32, bool)> {
    let mut r = Rng::legacy(seed);
    let l = r.next_long() & 65535;
    let mut idx: Vec<i32> = (0..10).collect();
    shuffle(&mut idx, &mut Rng::legacy(l));
    (0..10).map(|i| {
        let a = 2.0 * (-std::f64::consts::PI + (std::f64::consts::PI / 10.0) * i as f64);
        let j = floor(42.0 * a.cos());
        let k = floor(42.0 * a.sin());
        let l = idx[i as usize];
        (j, k, 2 + l / 3, 76 + l * 3, l == 1 || l == 2)
    }).collect()
}
fn end_spike(w: &mut World, _r: &mut Rng, p: P) -> bool {
    let b = bs();
    let (obs, bars) = (b.id("obsidian"), b.id("iron_bars"));
    for (cx, cz, rad, h, guarded) in end_spikes(w.wg.rs.seed) {
        if cx >> 4 != p.0 >> 4 || cz >> 4 != p.2 >> 4 { continue; }
        for z in cz - rad..=cz + rad { for y in w.min_y()..=h + 10 { for x in cx - rad..=cx + rad {
            let dx = (x - cx) as f64; let dz = (z - cz) as f64;
            if dx * dx + dz * dz <= (rad * rad + 1) as f64 && y < h { w.set((x, y, z), obs); }
            else if y > 65 { w.set((x, y, z), b.air); }
        } } }
        if guarded {
            for m in -2..=2 { for n in -2..=2 { for o in 0..=3 {
                let (bl, bl2, bl3) = ((m as i32).abs() == 2, (n as i32).abs() == 2, o == 3);
                if bl || bl2 || bl3 {
                    let bl4 = m == -2 || m == 2 || bl3;
                    let bl5 = n == -2 || n == 2 || bl3;
                    let s = b.set_bool(b.set_bool(b.set_bool(b.set_bool(bars, "north", bl4 && n != -2), "south", bl4 && n != 2), "west", bl5 && m != -2), "east", bl5 && m != 2);
                    w.set((cx + m, h + o, cz + n), s);
                }
            } } }
        }
        // the end crystal at (cx + 0.5, h + 1, cz + 0.5): bedrock below it, fire (FireBlock.getState on bedrock: the default state) in it
        w.set((cx, h, cz), b.id("bedrock"));
        w.set((cx, h + 1, cz), b.id("fire"));
    }
    true
}
fn end_island(w: &mut World, r: &mut Rng, p: P) -> bool {
    let es = bs().id("end_stone");
    let mut f = r.next_int_b(3) as f32 + 4.0f32;
    let mut i = 0;
    while f > 0.5f32 {
        for j in floor(-f as f64)..=(f.ceil() as i32) { for k in floor(-f as f64)..=(f.ceil() as i32) {
            if ((j * j + k * k) as f32) <= (f + 1.0f32) * (f + 1.0f32) { w.set((p.0 + j, p.1 + i, p.2 + k), es); }
        } }
        f -= r.next_int_b(2) as f32 + 0.5f32;
        i -= 1;
    }
    true
}
#[allow(dead_code)]
fn unused() { let _ = mark_above; }

// ---------------------------------------------------------------- the nether and frozen oceans

/// NoiseGeneratorSettings.seaLevel of the dimension's settings.
pub fn sea_level(w: &World) -> i32 {
    let id = match w.wg.dim.as_str() { "minecraft:the_nether" => "minecraft:nether", "minecraft:the_end" => "minecraft:end", _ => "minecraft:overworld" };
    crate::wg::data().get("settings").get(id).get("sea_level").i() as i32
}
/// BlockPos.withinManhattan(pos, i, j, k): shells of growing Manhattan depth, x then y ascending, z and its mirror.
pub fn within_manhattan(p: P, i: i32, j: i32, k: i32) -> Vec<P> {
    let l = i + j + k;
    let mut out = vec![];
    for depth in 0..=l {
        let mx = i.min(depth);
        for x in -mx..=mx {
            let my = j.min(depth - x.abs());
            if my < 0 { continue; }
            for y in -my..=my {
                let kz = depth - x.abs() - y.abs();
                if kz <= k && kz >= 0 {
                    out.push((p.0 + x, p.1 + y, p.2 + kz));
                    if kz != 0 { out.push((p.0 + x, p.1 + y, p.2 - kz)); }
                }
            }
        }
    }
    out
}
fn manhattan(a: P, b: P) -> i32 { (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs() }
fn replace_blobs(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let target = b.parse(j.get("target"));
    let st = b.parse(j.get("state"));
    let radius = IntP::parse(j.get("radius"));
    let mut q = (p.0, p.1.clamp(w.min_y() + 1, w.max_y() - 1), p.2);
    let found = loop {
        if q.1 <= w.min_y() + 1 { break None; }
        if b.is(w.get(q), target) { break Some(q); }
        q = (q.0, q.1 - 1, q.2);
    };
    let Some(c) = found else { return false };
    let i = radius.sample(r); let jj = radius.sample(r); let k = radius.sample(r);
    let l = i.max(jj.max(k));
    let mut bl = false;
    for q in within_manhattan(c, i, jj, k) {
        if manhattan(q, c) > l { break; }
        if b.is(w.get(q), target) { w.set(q, st); bl = true; }
    }
    bl
}
fn glowstone(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !w.is_empty(p) { return false; }
    let up = b.name(w.get((p.0, p.1 + 1, p.2))).to_string();
    if !matches!(up.as_str(), "netherrack" | "basalt" | "blackstone") { return false; }
    let gs = b.id("glowstone");
    w.set(p, gs);
    for _ in 0..1500 {
        let dx = r.next_int_b(8) - r.next_int_b(8);
        let dy = -r.next_int_b(12);
        let dz = r.next_int_b(8) - r.next_int_b(8);
        let q = (p.0 + dx, p.1 + dy, p.2 + dz);
        if !b.air(w.get(q)) { continue; }
        let mut n = 0;
        for d in DIRS { if b.is(w.get(rel(q, d)), gs) { n += 1; } if n > 1 { break; } }
        if n == 1 { w.set(q, gs); }
    }
    true
}
fn nether_veg(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !b.tag(w.get((p.0, p.1 - 1, p.2)), "minecraft:nylium") { return false; }
    if !(p.1 >= w.min_y() + 1 && p.1 + 1 < w.max_y()) { return false; }
    let prov = Prov::parse(j.get("state_provider"));
    let (sw, sh) = (j.get("spread_width").i() as i32, j.get("spread_height").i() as i32);
    let mut n = 0;
    for _ in 0..sw * sw {
        let dx = r.next_int_b(sw) - r.next_int_b(sw);
        let dy = r.next_int_b(sh) - r.next_int_b(sh);
        let dz = r.next_int_b(sw) - r.next_int_b(sw);
        let q = (p.0 + dx, p.1 + dy, p.2 + dz);
        let s = prov.get(w, r, q);
        if w.is_empty(q) && q.1 > w.min_y() && super::survive::can_survive(w, s, q) { w.set(q, s); n += 1; }
    }
    n > 0
}
fn twisting(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let invalid = |w: &World, q: P| -> bool {
        if !w.is_empty(q) { return true; }
        !matches!(b.name(w.get((q.0, q.1 - 1, q.2))), "netherrack" | "warped_nylium" | "warped_wart_block")
    };
    if invalid(w, p) { return false; }
    let (i, jj, k) = (j.get("spread_width").i() as i32, j.get("spread_height").i() as i32, j.get("max_height").i() as i32);
    for _ in 0..i * i {
        let dx = super::place::mth_next_int(r, -i, i);
        let dy = super::place::mth_next_int(r, -jj, jj);
        let dz = super::place::mth_next_int(r, -i, i);
        let mut q = (p.0 + dx, p.1 + dy, p.2 + dz);
        // findFirstAirBlockAboveGround
        let ok = loop {
            q = (q.0, q.1 - 1, q.2);
            if w.outside(q.1) { break false; }
            if !b.air(w.get(q)) { q = (q.0, q.1 + 1, q.2); break true; }
        };
        if ok && !invalid(w, q) {
            let mut m = super::place::mth_next_int(r, 1, k);
            if r.next_int_b(6) == 0 { m *= 2; }
            if r.next_int_b(5) == 0 { m = 1; }
            vines_column(w, r, q, m, Dir::Up, "twisting_vines");
        }
    }
    true
}
/// TwistingVinesFeature / WeepingVinesFeature.placeWeepingVinesColumn (twisting counts from 1, weeping from 0).
fn vines_column(w: &mut World, r: &mut Rng, mut q: P, i: i32, d: Dir, head: &str) {
    let b = bs();
    let head_s = b.id(head);
    let body = b.id(&format!("{head}_plant"));
    let start = if d == Dir::Up { 1 } else { 0 };
    for l in start..=i {
        if w.is_empty(q) {
            if l == i || !w.is_empty(rel(q, d)) {
                let age = super::place::mth_next_int(r, 17, 25);
                w.set(q, b.set_int(head_s, "age", age));
                break;
            }
            w.set(q, body);
        }
        q = rel(q, d);
    }
}
fn weeping(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if !w.is_empty(p) { return false; }
    let roof = |s: S| matches!(bs().name(s), "netherrack" | "nether_wart_block");
    if !roof(w.get((p.0, p.1 + 1, p.2))) { return false; }
    let wart = b.id("nether_wart_block");
    w.set(p, wart);
    for _ in 0..200 {
        let dx = r.next_int_b(6) - r.next_int_b(6);
        let dy = r.next_int_b(2) - r.next_int_b(5);
        let dz = r.next_int_b(6) - r.next_int_b(6);
        let q = (p.0 + dx, p.1 + dy, p.2 + dz);
        if !w.is_empty(q) { continue; }
        let mut n = 0;
        for d in DIRS { if roof(w.get(rel(q, d))) { n += 1; } if n > 1 { break; } }
        if n == 1 { w.set(q, wart); }
    }
    for _ in 0..100 {
        let dx = r.next_int_b(8) - r.next_int_b(8);
        let dy = r.next_int_b(2) - r.next_int_b(7);
        let dz = r.next_int_b(8) - r.next_int_b(8);
        let q = (p.0 + dx, p.1 + dy, p.2 + dz);
        if !w.is_empty(q) { continue; }
        if !roof(w.get((q.0, q.1 + 1, q.2))) { continue; }
        let mut jj = super::place::mth_next_int(r, 1, 8);
        if r.next_int_b(6) == 0 { jj *= 2; }
        if r.next_int_b(5) == 0 { jj = 1; }
        vines_column(w, r, q, jj, Dir::Down, "weeping_vines");
    }
    true
}
fn basalt_pillar(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let basalt = b.id("basalt");
    if !(w.is_empty(p) && !w.is_empty((p.0, p.1 + 1, p.2))) { return false; }
    let mut q = p;
    let (mut b1, mut b2, mut b3, mut b4) = (true, true, true, true);
    let hang = |w: &mut World, r: &mut Rng, q: P| -> bool { if r.next_int_b(10) != 0 { w.set(q, basalt); true } else { false } };
    while w.is_empty(q) {
        if w.outside(q.1) { return true; }
        w.set(q, basalt);
        b1 = b1 && hang(w, r, rel(q, Dir::North));
        b2 = b2 && hang(w, r, rel(q, Dir::South));
        b3 = b3 && hang(w, r, rel(q, Dir::West));
        b4 = b4 && hang(w, r, rel(q, Dir::East));
        q = (q.0, q.1 - 1, q.2);
    }
    q = (q.0, q.1 + 1, q.2);
    for d in [Dir::North, Dir::South, Dir::West, Dir::East] { if r.next_bool() { w.set(rel(q, d), basalt); } }
    q = (q.0, q.1 - 1, q.2);
    for i in -3i32..4 { for jj in -3i32..4 {
        let k = i.abs() * jj.abs();
        if r.next_int_b(10) < 10 - k {
            let mut m3 = (q.0 + i, q.1, q.2 + jj);
            let mut l = 3;
            while w.is_empty((m3.0, m3.1 - 1, m3.2)) { m3 = (m3.0, m3.1 - 1, m3.2); l -= 1; if l <= 0 { break; } }
            if !w.is_empty((m3.0, m3.1 - 1, m3.2)) { w.set(m3, basalt); }
        }
    } }
    true
}
fn delta(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let contents = b.parse(j.get("contents"));
    let rim = b.parse(j.get("rim"));
    let size = IntP::parse(j.get("size"));
    let rim_size = IntP::parse(j.get("rim_size"));
    let clear = |w: &World, q: P| -> bool {
        let s = w.get(q);
        if b.is(s, contents) { return false; }
        if matches!(b.name(s), "bedrock" | "nether_bricks" | "nether_brick_fence" | "nether_brick_stairs" | "nether_wart" | "chest" | "spawner") { return false; }
        for d in DIRS {
            let a = b.air(w.get(rel(q, d)));
            if (a && d != Dir::Up) || (!a && d == Dir::Up) { return false; }
        }
        true
    };
    let mut bl = false;
    let bl2 = r.next_double() < 0.9;
    let i = if bl2 { rim_size.sample(r) } else { 0 };
    let jj = if bl2 { rim_size.sample(r) } else { 0 };
    let bl3 = bl2 && i != 0 && jj != 0;
    let k = size.sample(r);
    let l = size.sample(r);
    let m = k.max(l);
    for q in within_manhattan(p, k, 0, l) {
        if manhattan(q, p) > m { break; }
        if clear(w, q) {
            if bl3 { bl = true; w.set(q, rim); }
            let q3 = (q.0 + i, q.1, q.2 + jj);
            if clear(w, q3) { bl = true; w.set(q3, contents); }
        }
    }
    bl
}
fn basalt_columns(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let sea = sea_level(w);
    let reach = IntP::parse(j.get("reach"));
    let height = IntP::parse(j.get("height"));
    let basalt = b.id("basalt");
    let cannot_on = |s: S| matches!(bs().name(s), "lava" | "bedrock" | "magma_block" | "soul_sand" | "nether_bricks" | "nether_brick_fence" | "nether_brick_stairs" | "nether_wart" | "chest" | "spawner");
    let air_lava = |w: &World, q: P| { let s = w.get(q); b.air(s) || (b.is(s, b.lava) && q.1 <= sea) };
    let can_place = |w: &World, q: P| { if !air_lava(w, q) { return false; } let s = w.get((q.0, q.1 - 1, q.2)); !b.air(s) && !cannot_on(s) };
    if !can_place(w, p) { return false; }
    let jj = height.sample(r);
    let bl = r.next_float() < 0.9f32;
    let k = jj.min(if bl { 5 } else { 8 });
    let l = if bl { 50 } else { 15 };
    let mut bl2 = false;
    for _ in 0..l {
        let x = super::place::mth_next_int(r, p.0 - k, p.0 + k);
        let y = super::place::mth_next_int(r, p.1, p.1);
        let z = super::place::mth_next_int(r, p.2 - k, p.2 + k);
        let q = (x, y, z);
        let m = jj - manhattan(q, p);
        if m < 0 { continue; }
        let kk = reach.sample(r);
        // placeColumn
        for zz in q.2 - kk..=q.2 + kk { for xx in q.0 - kk..=q.0 + kk {
            let q2 = (xx, q.1, zz);
            let ll = manhattan(q2, q);
            let q3 = if air_lava(w, q2) {
                let (mut c, mut n) = (q2, ll);
                let mut res = None;
                while c.1 > w.min_y() + 1 && n > 0 { n -= 1; if can_place(w, c) { res = Some(c); break; } c = (c.0, c.1 - 1, c.2); }
                res
            } else {
                let (mut c, mut n) = (q2, ll);
                let mut res = None;
                while c.1 < w.max_y() && n > 0 { n -= 1; let s = w.get(c); if cannot_on(s) { break; } if b.air(s) { res = Some(c); break; } c = (c.0, c.1 + 1, c.2); }
                res
            };
            let Some(mut c) = q3 else { continue };
            let mut mm = m - ll / 2;
            while mm >= 0 {
                if air_lava(w, c) { w.set(c, basalt); c = (c.0, c.1 + 1, c.2); bl2 = true; }
                else { if !b.is(w.get(c), basalt) { break; } c = (c.0, c.1 + 1, c.2); }
                mm -= 1;
            }
        } }
    }
    bl2
}
fn blue_ice(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    if p.1 > sea_level(w) - 1 { return false; }
    if !b.is(w.get(p), b.water) && !b.is(w.get((p.0, p.1 - 1, p.2)), b.water) { return false; }
    let (packed, blue, ice) = (b.id("packed_ice"), b.id("blue_ice"), b.id("ice"));
    if !DIRS.iter().any(|&d| d != Dir::Down && b.is(w.get(rel(p, d)), packed)) { return false; }
    w.set(p, blue);
    for _ in 0..200 {
        let jj = r.next_int_b(5) - r.next_int_b(6);
        let mut k = 3;
        if jj < 2 { k += jj / 2; }
        if k >= 1 {
            let dx = r.next_int_b(k) - r.next_int_b(k);
            let dz = r.next_int_b(k) - r.next_int_b(k);
            let q = (p.0 + dx, p.1 + jj, p.2 + dz);
            let s = w.get(q);
            if b.air(s) || b.is(s, b.water) || b.is(s, packed) || b.is(s, ice) {
                if DIRS.iter().any(|&d| b.is(w.get(rel(q, d)), blue)) { w.set(q, blue); }
            }
        }
    }
    true
}

// ---------------------------------------------------------------- IcebergFeature

struct Ice { st: S, packed: S, snow_block: S, blue: S, ice: S, snow: S }
impl Ice {
    fn new(st: S) -> Ice { let b = bs(); Ice { st, packed: b.id("packed_ice"), snow_block: b.id("snow_block"), blue: b.id("blue_ice"), ice: b.id("ice"), snow: b.id("snow") } }
    fn berg(&self, s: S) -> bool { let b = bs(); b.is(s, self.packed) || b.is(s, self.snow_block) || b.is(s, self.blue) }
}
fn ellipse(i: i32, j: i32, k: i32, l: i32, d: f64) -> f64 {
    let (x, z) = (i as f64, j as f64);
    let a = (x * d.cos() - z * d.sin()) / k as f64;
    let c = (x * d.sin() + z * d.cos()) / l as f64;
    a * a + c * c - 1.0
}
fn radius_round(r: &mut Rng, i: i32, j: i32, k: i32) -> i32 {
    let f = 3.5f32 - r.next_float();
    let mut g = (1.0f32 - (i * i) as f32 / (j as f32 * f)) * k as f32;
    if j > 15 + r.next_int_b(5) {
        let l = if i < 3 + r.next_int_b(6) { i / 2 } else { i };
        g = (1.0f32 - l as f32 / (j as f32 * f * 0.4f32)) * k as f32;
    }
    (g / 2.0f32).ceil() as i32
}
fn radius_ellipse(i: i32, j: i32, k: i32) -> i32 { let g = (1.0f32 - (i * i) as f32 / (j as f32 * 1.0f32)) * k as f32; (g / 2.0f32).ceil() as i32 }
fn radius_steep(r: &mut Rng, i: i32, j: i32, k: i32) -> i32 {
    let f = 1.0f32 + r.next_float() / 2.0f32;
    let g = (1.0f32 - i as f32 / (j as f32 * f)) * k as f32;
    (g / 2.0f32).ceil() as i32
}
#[allow(clippy::too_many_arguments)]
fn berg_block(ic: &Ice, w: &mut World, r: &mut Rng, p: P, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, bl: bool, o: i32, d: f64, bl2: bool) {
    let e = if bl {
        let c = if k > 0 && i - k <= 3 { o - (4 - (i - k)) } else { o };
        ellipse(j, l, n, c, d)
    } else {
        let f = 10.0f32 * crate::wg::noise::clamp_f(r.next_float(), 0.2f32, 0.8f32) / m as f32;
        f as f64 + (j as f64) * (j as f64) + (l as f64) * (l as f64) - (m as f64) * (m as f64)
    };
    if e >= 0.0 { return; }
    let q = (p.0 + j, p.1 + k, p.2 + l);
    let f = if bl { -0.5 } else { (-6 - r.next_int_b(3)) as f64 };
    if e > f && r.next_double() > 0.9 { return; }
    // setIcebergBlock
    let b = bs();
    let s2 = w.get(q);
    let (ii, jj) = (i - k, i);
    if b.air(s2) || b.is(s2, ic.snow_block) || b.is(s2, ic.ice) || b.is(s2, b.water) {
        let bl3 = !bl || r.next_double() > 0.05;
        let kk = if bl { 3 } else { 2 };
        if bl2 && !b.is(s2, b.water) && (ii as f64) <= r.next_int_b(1.max(jj / kk)) as f64 + jj as f64 * 0.6 && bl3 { w.set(q, ic.snow_block); } else { w.set(q, ic.st); }
    }
}
fn iceberg(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let ic = Ice::new(b.parse(j.get("state")));
    let p = (p.0, sea_level(w), p.2);
    let bl = r.next_double() > 0.7;
    let d = r.next_double() * 2.0 * std::f64::consts::PI;
    let i = 11 - r.next_int_b(5);
    let jj = 3 + r.next_int_b(3);
    let bl2 = r.next_double() > 0.7;
    let mut l = if bl2 { r.next_int_b(6) + 6 } else { r.next_int_b(15) + 3 };
    if !bl2 && r.next_double() > 0.9 { l += r.next_int_b(19) + 7; }
    let m = (l + r.next_int_b(11)).min(18);
    let n = (l + r.next_int_b(7) - r.next_int_b(5)).min(11);
    let o = if bl2 { i } else { 11 };
    for pp in -o..o { for q in -o..o { for rr in 0..l {
        let s = if bl2 { radius_ellipse(rr, l, n) } else { radius_round(r, rr, l, n) };
        if bl2 || pp < s { berg_block(&ic, w, r, p, l, pp, rr, q, s, o, bl2, jj, d, bl); }
    } } }
    // smooth
    let ll = if bl2 { i } else { n / 2 };
    for mm in -ll..=ll { for nn in -ll..=ll { for oo in 0..=l {
        let q2 = (p.0 + mm, p.1 + oo, p.2 + nn);
        let s = w.get(q2);
        if ic.berg(s) || b.is(s, ic.snow) {
            if b.air(w.get((q2.0, q2.1 - 1, q2.2))) { w.set(q2, b.air); w.set((q2.0, q2.1 + 1, q2.2), b.air); }
            else if ic.berg(s) {
                let cnt = [Dir::West, Dir::East, Dir::North, Dir::South].iter().filter(|&&d| !ic.berg(w.get(rel(q2, d)))).count();
                if cnt >= 3 { w.set(q2, b.air); }
            }
        }
    } } }
    for pp in -o..o { for q in -o..o { let mut rx = -1; while rx > -m {
        let s = if bl2 { ((o as f32) * (1.0f32 - (rx * rx) as f32 / (m as f32 * 8.0f32))).ceil() as i32 } else { o };
        let t = radius_steep(r, -rx, m, n);
        if pp < t { berg_block(&ic, w, r, p, m, pp, rx, q, t, s, bl2, jj, d, bl); }
        rx -= 1;
    } } }
    let bl3 = if bl2 { r.next_double() > 0.1 } else { r.next_double() > 0.7 };
    if bl3 {
        // generateCutOut(random, level, n, l, pos, bl2, i, d, jj)
        let (ci, cj, k) = (n, l, i);
        let mm = if r.next_bool() { -1 } else { 1 };
        let nn = if r.next_bool() { -1 } else { 1 };
        let mut oo = r.next_int_b(1.max(ci / 2 - 2));
        if r.next_bool() { oo = ci / 2 + 1 - r.next_int_b(1.max(ci - ci / 2 - 1)); }
        let mut pq = r.next_int_b(1.max(ci / 2 - 2));
        if r.next_bool() { pq = ci / 2 + 1 - r.next_int_b(1.max(ci - ci / 2 - 1)); }
        if bl2 { oo = r.next_int_b(1.max(k - 5)); pq = oo; }
        let c2 = (mm * oo, 0, nn * pq);
        let e = if bl2 { d + std::f64::consts::PI / 2.0 } else { r.next_double() * 2.0 * std::f64::consts::PI };
        let carve = |w: &mut World, i: i32, jy: i32, under: bool| {
            let m = i + 1 + k / 3;
            let n = (i - 3).min(3) + jj / 2 - 1;
            for o in -m..m { for pz in -m..m {
                if ellipse(o - c2.0, pz - c2.2, m, n, e) < 0.0 {
                    let q3 = (p.0 + o, p.1 + jy, p.2 + pz);
                    let s = w.get(q3);
                    if ic.berg(s) || b.is(s, ic.snow_block) {
                        if under { w.set(q3, b.water); } else {
                            w.set(q3, b.air);
                            let up = (q3.0, q3.1 + 1, q3.2);
                            if b.is(w.get(up), ic.snow) { w.set(up, b.air); }
                        }
                    }
                }
            } }
        };
        for q in 0..cj - 3 { let rr = radius_round(r, q, cj, ci); carve(w, rr, q, false); }
        let mut q = -1;
        loop {
            let lim = -cj + r.next_int_b(5);
            if !(q > lim) { break; }
            let rr = radius_steep(r, -q, cj, ci);
            carve(w, rr, q, true);
            q -= 1;
        }
    }
    true
}

fn ice_spike(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let (snow_block, ice, packed) = (b.id("snow_block"), b.id("ice"), b.id("packed_ice"));
    let mut p = p;
    while w.is_empty(p) && p.1 > w.min_y() + 2 { p = (p.0, p.1 - 1, p.2); }
    if !b.is(w.get(p), snow_block) { return false; }
    p = (p.0, p.1 + r.next_int_b(4), p.2);
    let i = r.next_int_b(4) + 7;
    let j = i / 4 + r.next_int_b(2);
    if j > 1 && r.next_int_b(60) == 0 { p = (p.0, p.1 + 10 + r.next_int_b(30), p.2); }
    let ok = |s: S| b.air(s) || b.tag(s, "minecraft:dirt") || b.is(s, snow_block) || b.is(s, ice);
    for k in 0..i {
        let f = (1.0f32 - k as f32 / i as f32) * j as f32;
        let l = f.ceil() as i32;
        for m in -l..=l {
            let g = m.abs() as f32 - 0.25f32;
            for n in -l..=l {
                let h = n.abs() as f32 - 0.25f32;
                if (m == 0 && n == 0 || !(g * g + h * h > f * f)) && (m != -l && m != l && n != -l && n != l || !(r.next_float() > 0.75f32)) {
                    let q = (p.0 + m, p.1 + k, p.2 + n);
                    if ok(w.get(q)) { w.set(q, packed); }
                    if k != 0 && l > 1 {
                        let q = (p.0 + m, p.1 - k, p.2 + n);
                        if ok(w.get(q)) { w.set(q, packed); }
                    }
                }
            }
        }
    }
    let k = (j - 1).clamp(0, 1);
    for o in -k..=k { for l in -k..=k {
        let mut q = (p.0 + o, p.1 - 1, p.2 + l);
        let mut pp = 50;
        if o.abs() == 1 && l.abs() == 1 { pp = r.next_int_b(5); }
        while q.1 > 50 {
            let s = w.get(q);
            if !b.air(s) && !b.tag(s, "minecraft:dirt") && !b.is(s, snow_block) && !b.is(s, ice) && !b.is(s, packed) { break; }
            w.set(q, packed);
            q = (q.0, q.1 - 1, q.2);
            pp -= 1;
            if pp <= 0 { q = (q.0, q.1 - (r.next_int_b(5) + 1), q.2); pp = r.next_int_b(5); }
        }
    } }
    true
}
fn desert_well(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let (sand, slab, sandstone, water) = (b.id("sand"), b.id("sandstone_slab"), b.id("sandstone"), b.water);
    let mut p = (p.0, p.1 + 1, p.2);
    while w.is_empty(p) && p.1 > w.min_y() + 2 { p = (p.0, p.1 - 1, p.2); }
    if !b.is(w.get(p), sand) { return false; }
    for i in -2..=2 { for j in -2..=2 { if w.is_empty((p.0 + i, p.1 - 1, p.2 + j)) && w.is_empty((p.0 + i, p.1 - 2, p.2 + j)) { return false; } } }
    let o = |dx: i32, dy: i32, dz: i32| (p.0 + dx, p.1 + dy, p.2 + dz);
    for i in -2..=0 { for j in -2..=2 { for k in -2..=2 { w.set(o(j, i, k), sandstone); } } }
    w.set(p, water);
    for d in HORIZ { w.set(rel(p, d), water); }
    let p2 = o(0, -1, 0);
    w.set(p2, sand);
    for d in HORIZ { w.set(rel(p2, d), sand); }
    for j in -2..=2 { for k in -2..=2 { if j == -2 || j == 2 || k == -2 || k == 2 { w.set(o(j, 1, k), sandstone); } } }
    for (dx, dz) in [(2, 0), (-2, 0), (0, 2), (0, -2)] { w.set(o(dx, 1, dz), slab); }
    for j in -1..=1 { for k in -1..=1 { w.set(o(j, 4, k), if j == 0 && k == 0 { sandstone } else { slab }); } }
    for j in 1..=3 { for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] { w.set(o(dx, j, dz), sandstone); } }
    let list = [p, rel(p, Dir::East), rel(p, Dir::South), rel(p, Dir::West), rel(p, Dir::North)];
    let sus = b.id("suspicious_sand");
    let a = list[r.next_int_b(5) as usize]; w.set((a.0, a.1 - 1, a.2), sus);
    let c = list[r.next_int_b(5) as usize]; w.set((c.0, c.1 - 2, c.2), sus);
    true
}
