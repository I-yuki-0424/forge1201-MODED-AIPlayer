//! Unit W3a: ConfiguredFeature configurations and Feature.place for the general features of 1.21.1: ores and scattered ores, disk, lake,
//! springs, random_patch / flower, simple_block, block_column, the selectors, vegetation_patch (also waterlogged), multiface_growth,
//! seagrass, kelp, the corals, sea_pickle, freeze_top_layer. The cave, ice, nether and End features are in features2.rs; trees, huge
//! mushrooms, huge fungi and the rest (unit W3b) in tree.rs and w3b.rs.
use super::bs::{bs, rel, Dir, S, DIRS, HORIZ, F_LIQUID, F_SOLID, F_SOURCE};
use super::place::{blocks_of, holds, is_arr, placed_ref, shuffle, Conf, IntP, PCtx, Placed, Pred, Prov, Registry, Rule, P};
use super::region::{Hm, World};
use crate::json::J;
use crate::wg::rand::Rng;
use std::sync::Arc;

/// A parsed feature configuration (the features read the rest from `Conf::cfg`).
#[derive(Debug)]
pub enum Cfg {
    None,
    Ore { size: i32, discard: f32, targets: Vec<(Rule, S)> },
    Disk { prov: Prov, target: Pred, radius: IntP, half: i32 },
    Patch { tries: i32, xz: i32, y: i32, feature: Arc<Placed> },
    Simple(Prov),
    Column { layers: Vec<(IntP, Prov)>, dir: Dir, allowed: Pred, tip: bool },
    Selector { features: Vec<(Arc<Placed>, f32)>, default: Arc<Placed> },
    SimpleSelector(Vec<Arc<Placed>>),
    Bool(Arc<Placed>, Arc<Placed>),
    VegPatch { replaceable: String, ground: Prov, surface: Dir, depth: IntP, extra_bottom: f32, vrange: i32, veg_chance: f32, xz: IntP, edge: f32, veg: Arc<Placed> },
    Multiface { block: S, range: i32, chance: f32, on: Vec<S>, dirs: Vec<Dir> },
    Prob(f32),
    Count(IntP),
    Lake { fluid: Prov, barrier: Prov },
    Spring { state: S, below: bool, rock: i32, hole: i32, valid: Vec<S> },
    Other(Box<super::features2::Cfg2>),
    W3b(Box<super::w3b::Cfg3>),
}
impl Cfg {
    pub fn parse(r: &mut Registry, kind: &str, j: &J) -> Cfg {
        let b = bs();
        match kind {
            "minecraft:ore" | "minecraft:scattered_ore" => Cfg::Ore { size: j.get("size").i() as i32, discard: j.get("discard_chance_on_air_exposure").f() as f32,
                targets: j.get("targets").arr().iter().map(|t| (Rule::parse(t.get("target")), b.parse(t.get("state")))).collect() },
            "minecraft:disk" => Cfg::Disk { prov: Prov::parse(j.get("state_provider")), target: Pred::parse(j.get("target")), radius: IntP::parse(j.get("radius")),
                half: j.get("half_height").i() as i32 },
            "minecraft:random_patch" | "minecraft:flower" | "minecraft:no_bonemeal_flower" => Cfg::Patch {
                tries: if j.get("tries").is_null() { 128 } else { j.get("tries").i() as i32 },
                xz: if j.get("xz_spread").is_null() { 7 } else { j.get("xz_spread").i() as i32 },
                y: if j.get("y_spread").is_null() { 3 } else { j.get("y_spread").i() as i32 }, feature: placed_ref(r, j.get("feature")) },
            "minecraft:simple_block" => Cfg::Simple(Prov::parse(j.get("to_place"))),
            "minecraft:block_column" => Cfg::Column { layers: j.get("layers").arr().iter().map(|l| (IntP::parse(l.get("height")), Prov::parse(l.get("provider")))).collect(),
                dir: Dir::from_name(j.get("direction").s()).unwrap_or(Dir::Up), allowed: Pred::parse(j.get("allowed_placement")), tip: j.get("prioritize_tip").b() },
            "minecraft:random_selector" => Cfg::Selector { features: j.get("features").arr().iter().map(|e| (placed_ref(r, e.get("feature")), e.get("chance").f() as f32)).collect(),
                default: placed_ref(r, j.get("default")) },
            "minecraft:simple_random_selector" => {
                let f = j.get("features");
                Cfg::SimpleSelector(if is_arr(f) { f.arr().iter().map(|e| placed_ref(r, e)).collect() } else { vec![placed_ref(r, f)] })
            }
            "minecraft:random_boolean_selector" => Cfg::Bool(placed_ref(r, j.get("feature_true")), placed_ref(r, j.get("feature_false"))),
            "minecraft:vegetation_patch" | "minecraft:waterlogged_vegetation_patch" => Cfg::VegPatch {
                replaceable: j.get("replaceable").s().trim_start_matches('#').to_string(), ground: Prov::parse(j.get("ground_state")),
                surface: if j.get("surface").s() == "ceiling" { Dir::Up } else { Dir::Down }, depth: IntP::parse(j.get("depth")),
                extra_bottom: j.get("extra_bottom_block_chance").f() as f32, vrange: j.get("vertical_range").i() as i32,
                veg_chance: j.get("vegetation_chance").f() as f32, xz: IntP::parse(j.get("xz_radius")), edge: j.get("extra_edge_column_chance").f() as f32,
                veg: placed_ref(r, j.get("vegetation_feature")) },
            "minecraft:multiface_growth" => {
                let g = |k: &str, d: bool| if j.get(k).is_null() { d } else { j.get(k).b() };
                let mut dirs = vec![];
                if g("can_place_on_ceiling", false) { dirs.push(Dir::Up); }
                if g("can_place_on_floor", false) { dirs.push(Dir::Down); }
                if g("can_place_on_wall", false) { dirs.extend(HORIZ); }
                Cfg::Multiface { block: b.id(j.get("block").s()), range: if j.get("search_range").is_null() { 10 } else { j.get("search_range").i() as i32 },
                    chance: if j.get("chance_of_spreading").is_null() { 0.5 } else { j.get("chance_of_spreading").f() as f32 }, on: blocks_of(j.get("can_be_placed_on")), dirs }
            }
            "minecraft:seagrass" => Cfg::Prob(j.get("probability").f() as f32),
            "minecraft:sea_pickle" => Cfg::Count(IntP::parse(j.get("count"))),
            "minecraft:lake" => Cfg::Lake { fluid: Prov::parse(j.get("fluid")), barrier: Prov::parse(j.get("barrier")) },
            "minecraft:spring_feature" => Cfg::Spring { state: b.parse(j.get("state")), below: j.get("requires_block_below").b(), rock: j.get("rock_count").i() as i32,
                hole: j.get("hole_count").i() as i32, valid: blocks_of(j.get("valid_blocks")) },
            k if super::w3b::KINDS.contains(&k) => match super::w3b::parse(r, k, j) { Some(c) => Cfg::W3b(Box::new(c)), None => Cfg::None },
            _ => match super::features2::Cfg2::parse(r, kind, j) { Some(c) => Cfg::Other(Box::new(c)), None => Cfg::None },
        }
    }
}

/// PlacedFeature.place / placeWithBiomeCheck: the modifiers in order, each position through the rest before the next (the streams' order).
pub fn place_placed(pl: &Placed, w: &mut World, r: &mut Rng, p: P, biome_check: bool) -> bool {
    let mut c = PCtx { top: if biome_check { pl.id.clone() } else { None }, ctx: (w.wg.surface.min_gen_y, w.wg.surface.gen_depth) };
    let mut any = false;
    walk(pl, 0, &mut c, w, r, p, &mut any);
    any
}
fn walk(pl: &Placed, k: usize, c: &mut PCtx, w: &mut World, r: &mut Rng, p: P, any: &mut bool) {
    if k == pl.mods.len() {
        if place(&pl.feature, w, r, p) { *any = true; }
        return;
    }
    for q in pl.mods[k].positions(c, w, r, p) { walk(pl, k + 1, c, w, r, q, any); }
}

/// W7_TRACE=x0,z0,x1,z1 (block coordinates): the box whose feature placements are printed (the oracle mod's -Dwgoracle.trace lines).
fn trace_box() -> Option<[i32; 4]> {
    static B: std::sync::OnceLock<Option<[i32; 4]>> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        let v: Vec<i32> = std::env::var("W7_TRACE").ok()?.split(',').filter_map(|x| x.parse().ok()).collect();
        (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
    })
}
/// ConfiguredFeature.place: Feature.place refuses an origin outside the region's writable area (ensureCanWrite).
pub fn place(c: &Conf, w: &mut World, r: &mut Rng, p: P) -> bool {
    let ok = place_inner(c, w, r, p);
    if let Some(b) = trace_box() {
        if p.0 >= b[0] && p.0 <= b[2] && p.2 >= b[1] && p.2 <= b[3] { println!("F {} {} {} {} {} {} {ok}", w.center.0, w.center.1, c.kind, p.0, p.1, p.2); }
    }
    ok
}
fn place_inner(c: &Conf, w: &mut World, r: &mut Rng, p: P) -> bool {
    if !w.can_write(p) { return false; }
    let b = bs();
    match (&c.parsed, c.kind.as_str()) {
        (Cfg::Ore { size, discard, targets }, "minecraft:ore") => ore(w, r, p, *size, *discard, targets),
        (Cfg::Ore { size, discard, targets }, _) => scattered_ore(w, r, p, *size, *discard, targets),
        (Cfg::Disk { prov, target, radius, half }, _) => {
            let mut bl = false;
            let (top, bot) = (p.1 + half, p.1 - half - 1);
            let l = radius.sample(r);
            // BlockPos.betweenClosed: x fastest, then y, then z
            for z in p.2 - l..=p.2 + l { for x in p.0 - l..=p.0 + l {
                let (m, n) = (x - p.0, z - p.2);
                if m * m + n * n > l * l { continue; }
                let mut y = top;
                while y > bot {
                    let q = (x, y, z);
                    if target.test(w, q) {
                        let s = prov.get(w, r, q);
                        w.set(q, s);
                        mark_above(w, q);
                        bl = true;
                    }
                    y -= 1;
                }
            } }
            bl
        }
        (Cfg::Patch { tries, xz, y, feature }, _) => {
            let mut i = 0;
            let (j, k) = (xz + 1, y + 1);
            for _ in 0..*tries {
                let dx = r.next_int_b(j) - r.next_int_b(j);
                let dy = r.next_int_b(k) - r.next_int_b(k);
                let dz = r.next_int_b(j) - r.next_int_b(j);
                if place_placed(feature, w, r, (p.0 + dx, p.1 + dy, p.2 + dz), false) { i += 1; }
            }
            i > 0
        }
        (Cfg::Simple(prov), _) => {
            let s = prov.get(w, r, p);
            if !super::survive::can_survive(w, s, p) { return false; }
            if b.has_prop(s, "half") && is_double_plant(s) {
                if !w.is_empty((p.0, p.1 + 1, p.2)) { return false; }
                double_plant_place(w, s, p);
            } else { w.set(p, s); }
            true
        }
        (Cfg::Column { layers, dir, allowed, tip }, _) => {
            let mut is: Vec<i32> = layers.iter().map(|l| l.0.sample(r)).collect();
            let j: i32 = is.iter().sum();
            if j == 0 { return false; }
            let mut q = rel(p, *dir);
            for l in 0..j {
                if !allowed.test(w, q) { truncate(&mut is, j, l, *tip); break; }
                q = rel(q, *dir);
            }
            let mut q = p;
            for (l, layer) in layers.iter().enumerate() {
                for _ in 0..is[l] { let s = layer.1.get(w, r, q); w.set(q, s); q = rel(q, *dir); }
            }
            true
        }
        (Cfg::Selector { features, default }, _) => {
            for (f, chance) in features { if r.next_float() < *chance { return place_placed(f, w, r, p, false); } }
            place_placed(default, w, r, p, false)
        }
        (Cfg::SimpleSelector(l), _) => { let i = r.next_int_b(l.len() as i32) as usize; place_placed(&l[i], w, r, p, false) }
        (Cfg::Bool(t, f), _) => { let bl = r.next_bool(); place_placed(if bl { t } else { f }, w, r, p, false) }
        (Cfg::VegPatch { .. }, k) => veg_patch(&c.parsed, k == "minecraft:waterlogged_vegetation_patch", w, r, p),
        (Cfg::Multiface { block, range, chance, on, dirs }, _) => multiface(w, r, p, *block, *range, *chance, on, dirs),
        (Cfg::Prob(prob), _) => seagrass(w, r, p, *prob),
        (Cfg::Count(n), _) => {
            let mut i = 0;
            let j = n.sample(r);
            for _ in 0..j {
                let l = r.next_int_b(8) - r.next_int_b(8);
                let m = r.next_int_b(8) - r.next_int_b(8);
                let y = w.height(Hm::OceanFloor, p.0 + l, p.2 + m);
                let q = (p.0 + l, y, p.2 + m);
                let s = b.set_int(b.id("sea_pickle"), "pickles", r.next_int_b(4) + 1);
                if b.is(w.get(q), b.water) && super::survive::can_survive(w, s, q) { w.set(q, s); i += 1; }
            }
            i > 0
        }
        (Cfg::Lake { fluid, barrier }, _) => lake(w, r, p, fluid, barrier),
        (Cfg::Spring { state, below, rock, hole, valid }, _) => {
            let up = (p.0, p.1 + 1, p.2); let dn = (p.0, p.1 - 1, p.2);
            if !holds(valid, w.get(up)) { return false; }
            if *below && !holds(valid, w.get(dn)) { return false; }
            let s0 = w.get(p);
            if !b.air(s0) && !holds(valid, s0) { return false; }
            let order = [Dir::West, Dir::East, Dir::North, Dir::South, Dir::Down];
            let j = order.iter().filter(|&&d| holds(valid, w.get(rel(p, d)))).count() as i32;
            let k = order.iter().filter(|&&d| w.is_empty(rel(p, d))).count() as i32;
            if j == *rock && k == *hole { w.set(p, *state); w.schedule_fluid(p, *state); true } else { false }   // + level.scheduleTick(pos, fluid, 0)
        }
        (Cfg::Other(c2), kind) => super::features2::place2(c2, kind, &c.cfg, w, r, p),
        (Cfg::None, "minecraft:kelp") => kelp(w, r, p),
        (Cfg::None, "minecraft:coral_tree" | "minecraft:coral_claw" | "minecraft:coral_mushroom") => coral(c.kind.as_str(), w, r, p),
        (Cfg::None, "minecraft:freeze_top_layer") => freeze_top_layer(w, p),
        (Cfg::W3b(c3), k) => super::w3b::place3(c3, k, w, r, p),
        _ => false,
    }
}


/// Feature.markAboveForPostProcessing.
pub fn mark_above(w: &mut World, p: P) {
    let mut q = p;
    for _ in 0..2 {
        q = (q.0, q.1 + 1, q.2);
        if bs().air(w.get(q)) { return; }
        w.mark_post(q);
    }
}
fn is_double_plant(s: S) -> bool {
    matches!(bs().name(s), "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" | "small_dripleaf" | "tall_seagrass")
}
/// DoublePlantBlock.placeAt: both halves, each waterlogged when there is water (copyWaterloggedFrom).
pub fn double_plant_place(w: &mut World, s: S, p: P) {
    let b = bs();
    let up = (p.0, p.1 + 1, p.2);
    let lo = copy_waterlogged(w, b.set(s, "half", "lower"), p);
    w.set(p, lo);
    let hi = copy_waterlogged(w, b.set(s, "half", "upper"), up);
    w.set(up, hi);
}
fn copy_waterlogged(w: &World, s: S, p: P) -> S {
    let b = bs();
    if b.has_prop(s, "waterlogged") { let f = w.get(p); b.set_bool(s, "waterlogged", b.water(f) && b.source(f)) } else { s }
}
fn truncate(is: &mut [i32], i: i32, j: i32, tip: bool) {
    let mut k = i - j;
    let n = is.len() as i32;
    let (l, m, end) = if tip { (1, 0, n) } else { (-1, n - 1, -1) };
    let mut o = m;
    while o != end && k > 0 {
        let q = is[o as usize].min(k);
        k -= q;
        is[o as usize] -= q;
        o += l;
    }
}

fn ore(w: &mut World, r: &mut Rng, p: P, size: i32, discard: f32, targets: &[(Rule, S)]) -> bool {
    let f = r.next_float() * std::f32::consts::PI;
    let g = size as f32 / 8.0f32;
    let i = ((size as f32 / 16.0f32 * 2.0f32 + 1.0f32) / 2.0f32).ceil() as i32;
    let d = p.0 as f64 + (f as f64).sin() * g as f64;
    let e = p.0 as f64 - (f as f64).sin() * g as f64;
    let h = p.2 as f64 + (f as f64).cos() * g as f64;
    let jj = p.2 as f64 - (f as f64).cos() * g as f64;
    let l = (p.1 + r.next_int_b(3) - 2) as f64;
    let m = (p.1 + r.next_int_b(3) - 2) as f64;
    let gc = g.ceil() as i32;
    let n = p.0 - gc - i;
    let o = p.1 - 2 - i;
    let pp = p.2 - gc - i;
    let q = 2 * (gc + i);
    let rr = 2 * (2 + i);
    for s in n..=n + q { for t in pp..=pp + q {
        if o <= w.height(Hm::OceanFloorWg, s, t) { return ore_do(w, r, size, discard, targets, d, e, h, jj, l, m, n, o, pp, q, rr); }
    } }
    false
}
#[allow(clippy::too_many_arguments)]
fn ore_do(w: &mut World, r: &mut Rng, size: i32, discard: f32, targets: &[(Rule, S)], d: f64, e: f64, f: f64, g: f64, h: f64, i: f64, j: i32, k: i32, l: i32, m: i32, n: i32) -> bool {
    let mut o = 0;
    let mut bits = vec![false; (m * n * m).max(0) as usize];
    let p = size as usize;
    let mut ds = vec![0.0f64; p * 4];
    for q in 0..p {
        let rr = q as f32 / p as f32;
        let s = crate::wg::noise::lerp(rr as f64, d, e);
        let t = crate::wg::noise::lerp(rr as f64, h, i);
        let u = crate::wg::noise::lerp(rr as f64, f, g);
        let v = r.next_double() * p as f64 / 16.0;
        let ww = ((crate::jrand::mth_sin(std::f32::consts::PI * rr) + 1.0f32) as f64 * v + 1.0) / 2.0;
        ds[q * 4] = s; ds[q * 4 + 1] = t; ds[q * 4 + 2] = u; ds[q * 4 + 3] = ww;
    }
    for q in 0..p.saturating_sub(1) {
        if ds[q * 4 + 3] <= 0.0 { continue; }
        for x in q + 1..p {
            if ds[x * 4 + 3] <= 0.0 { continue; }
            let s = ds[q * 4] - ds[x * 4];
            let t = ds[q * 4 + 1] - ds[x * 4 + 1];
            let u = ds[q * 4 + 2] - ds[x * 4 + 2];
            let v = ds[q * 4 + 3] - ds[x * 4 + 3];
            if v * v > s * s + t * t + u * u { if v > 0.0 { ds[x * 4 + 3] = -1.0; } else { ds[q * 4 + 3] = -1.0; } }
        }
    }
    let fl = crate::wg::noise::floor;
    for xx in 0..p {
        let s = ds[xx * 4 + 3];
        if s < 0.0 { continue; }
        let (t, u, v) = (ds[xx * 4], ds[xx * 4 + 1], ds[xx * 4 + 2]);
        let y0 = fl(t - s).max(j); let z0 = fl(u - s).max(k); let aa = fl(v - s).max(l);
        let ab = fl(t + s).max(y0); let ac = fl(u + s).max(z0); let ad = fl(v + s).max(aa);
        for ae in y0..=ab {
            let af = (ae as f64 + 0.5 - t) / s;
            if af * af >= 1.0 { continue; }
            for ag in z0..=ac {
                let ah = (ag as f64 + 0.5 - u) / s;
                if af * af + ah * ah >= 1.0 { continue; }
                for ai in aa..=ad {
                    let aj = (ai as f64 + 0.5 - v) / s;
                    if !(af * af + ah * ah + aj * aj < 1.0) || w.outside(ag) { continue; }
                    let ak = (ae - j + (ag - k) * m + (ai - l) * m * n) as usize;
                    if bits.get(ak).copied().unwrap_or(true) { continue; }
                    bits[ak] = true;
                    let q = (ae, ag, ai);
                    if !w.can_write(q) { continue; }
                    let st = w.get(q);
                    for (rule, to) in targets {
                        if can_place_ore(w, r, st, discard, rule, q) { w.set_raw(q, *to); o += 1; break; }
                    }
                }
            }
        }
    }
    o > 0
}
/// OreFeature.canPlaceOre.
fn can_place_ore(w: &World, r: &mut Rng, s: S, discard: f32, rule: &Rule, q: P) -> bool {
    if !rule.test(s, r) { return false; }
    let skip = if discard <= 0.0 { true } else if discard >= 1.0 { false } else { r.next_float() >= discard };
    skip || !DIRS.iter().any(|&d| bs().air(w.get(rel(q, d))))
}
fn scattered_ore(w: &mut World, r: &mut Rng, p: P, size: i32, discard: f32, targets: &[(Rule, S)]) -> bool {
    let i = r.next_int_b(size + 1);
    for j in 0..i {
        let m = j.min(7);
        let mut one = || java_round((r.next_float() - r.next_float()) * m as f32);
        let (a, bb, c) = (one(), one(), one());
        let q = (p.0 + a, p.1 + bb, p.2 + c);
        let s = w.get(q);
        for (rule, to) in targets { if can_place_ore(w, r, s, discard, rule, q) { w.set(q, *to); break; } }
    }
    true
}
/// Math.round(float).
pub fn java_round(f: f32) -> i32 { if f.is_nan() { 0 } else { (f + 0.5f32).floor() as i32 } }

fn veg_patch(c: &Cfg, waterlogged: bool, w: &mut World, r: &mut Rng, p: P) -> bool {
    let Cfg::VegPatch { replaceable, ground, surface, depth, extra_bottom, vrange, veg_chance, xz, edge, veg } = c else { return false };
    let b = bs();
    let i = xz.sample(r) + 1;
    let j = xz.sample(r) + 1;
    let dir = *surface; let opp = dir.opp();
    let mut set: Vec<P> = vec![];
    for k in -i..=i {
        let bl = k == -i || k == i;
        for l in -j..=j {
            let bl2 = l == -j || l == j;
            let (bl3, bl4) = (bl || bl2, bl && bl2);
            let bl5 = bl3 && !bl4;
            if bl4 || (bl5 && (*edge == 0.0 || r.next_float() > *edge)) { continue; }
            let mut q = (p.0 + k, p.1, p.2 + l);
            let mut m = 0;
            while b.air(w.get(q)) && m < *vrange { q = rel(q, dir); m += 1; }
            let mut m = 0;
            while !b.air(w.get(q)) && m < *vrange { q = rel(q, opp); m += 1; }
            let q2 = rel(q, dir);
            let s = w.get(q2);
            if w.is_empty(q) && b.sturdy(s, opp) {
                let n = depth.sample(r) + if *extra_bottom > 0.0 && r.next_float() < *extra_bottom { 1 } else { 0 };
                if place_ground(w, r, ground, replaceable, dir, q2, n) && !set.contains(&q2) { set.push(q2); }
            }
        }
    }
    // HashSet<BlockPos> iteration order: BlockPos.hashCode buckets (see hash_order)
    let mut set = hash_order(set);
    if waterlogged {
        let mut set2 = vec![];
        for &q in &set {
            let exposed = [Dir::North, Dir::East, Dir::South, Dir::West, Dir::Down].iter().any(|&d| { let n = rel(q, d); !b.sturdy(w.get(n), d.opp()) });
            if !exposed { set2.push(q); }
        }
        set = hash_order(set2);
        for &q in &set { w.set(q, b.water); }
    }
    for &q in &set {
        if *veg_chance > 0.0 && r.next_float() < *veg_chance {
            if waterlogged {
                // WaterloggedVegetationPatchFeature.placeVegetation: super at pos.below(), which places one block toward the open side
                if place_placed(veg, w, r, rel((q.0, q.1 - 1, q.2), opp), false) {
                    let s = w.get(q);
                    if b.has_prop(s, "waterlogged") && b.get_str(s, "waterlogged") == Some("false") { let s2 = b.set_bool(s, "waterlogged", true); w.set(q, s2); }
                }
            } else { place_placed(veg, w, r, rel(q, opp), false); }
        }
    }
    !set.is_empty()
}
/// VegetationPatchFeature.placeGround.
fn place_ground(w: &mut World, r: &mut Rng, ground: &Prov, repl: &str, dir: Dir, mut q: P, n: i32) -> bool {
    let b = bs();
    for j in 0..n {
        let s = ground.get(w, r, q);
        let s2 = w.get(q);
        if !b.is(s, s2) {
            if !b.tag(s2, repl) { return j != 0; }
            w.set(q, s);
            q = rel(q, dir);
        }
    }
    true
}
/// The iteration order of a java.util.HashSet<BlockPos> after adding `v` in order (feature::jhash: buckets, resizes, tree bins).
pub fn hash_order(v: Vec<P>) -> Vec<P> {
    let mut h = super::jhash::JHashSet::new();
    for p in v { h.add(p); }
    h.iter()
}

#[allow(clippy::too_many_arguments)]
fn multiface(w: &mut World, r: &mut Rng, p: P, block: S, range: i32, chance: f32, on: &[S], dirs: &[Dir]) -> bool {
    let b = bs();
    let air_or_water = |s: S| b.air(s) || b.is(s, b.water);
    if !air_or_water(w.get(p)) { return false; }
    let mut list = dirs.to_vec();
    shuffle(&mut list, r);
    let s0 = w.get(p);
    if growth_here(w, r, p, s0, block, chance, on, &list) { return true; }
    for &d in &list {
        let mut l2: Vec<Dir> = dirs.iter().copied().filter(|&x| x != d.opp()).collect();
        shuffle(&mut l2, r);
        for _ in 0..range {
            // mutableBlockPos.setWithOffset(blockPos, direction): every round tests the cell next to the origin again (vanilla)
            let q = rel(p, d);
            let s = w.get(q);
            if !air_or_water(s) && !b.is(s, block) { break; }
            if growth_here(w, r, q, s, block, chance, on, &l2) { return true; }
        }
    }
    false
}
#[allow(clippy::too_many_arguments)]
fn growth_here(w: &mut World, r: &mut Rng, p: P, s: S, block: S, chance: f32, on: &[S], list: &[Dir]) -> bool {
    for &d in list {
        let n = w.get(rel(p, d));
        if holds(on, n) {
            let Some(s3) = multiface_state(w, block, s, p, d) else { return false };
            w.set(p, s3);
            w.mark_post(p);
            if r.next_float() < chance { spread_random(w, r, block, s3, p, d); }
            return true;
        }
    }
    false
}
/// MultifaceBlock.getStateForPlacement(state, level, pos, direction) (every face supported).
fn multiface_state(w: &World, block: S, s: S, p: P, d: Dir) -> Option<S> {
    let b = bs();
    let face = d.name();
    if b.is(s, block) && b.get_str(s, face) == Some("true") { return None; }
    if !can_attach(w, rel(p, d), d) { return None; }
    let base = if b.is(s, block) { s } else if b.has_prop(block, "waterlogged") && b.water(s) && b.source(s) { b.set_bool(block, "waterlogged", true) } else { block };
    Some(b.set_bool(base, face, true))
}
/// MultifaceBlock.canAttachTo: the neighbour's support (or collision) face toward us is full.
fn can_attach(w: &World, q: P, d: Dir) -> bool { super::tree::can_attach_to(w.get(q), d) }
/// MultifaceSpreader.spreadFromFaceTowardRandomDirection with the default config (markPostProcessing true).
fn spread_random(w: &mut World, r: &mut Rng, block: S, s: S, p: P, face: Dir) {
    let b = bs();
    let mut all = DIRS.to_vec();
    shuffle(&mut all, r);
    for d2 in all {
        if d2.axis() == face.axis() { continue; }
        let has = |st: S, d: Dir| b.is(st, block) && b.get_str(st, d.name()) == Some("true");
        if !(has(s, face) && !has(s, d2)) { continue; }
        // SAME_POSITION, SAME_PLANE, WRAP_AROUND
        let cands = [(p, d2), (rel(p, d2), face), (rel(rel(p, d2), face), d2.opp())];
        let mut found = None;
        for (q, f) in cands {
            let st = w.get(q);
            // SculkVeinBlock.getSpreader: SculkVeinSpreaderConfig; else DefaultSpreaderConfig
            let replaceable = if b.name(block) == "sculk_vein" { super::w3b::vein_state_can_be_replaced(w, p, q, f, st) }
                else { b.air(st) || b.is(st, block) || (b.is(st, b.water) && b.source(st)) };
            let valid = !(b.is(st, block) && b.get_str(st, f.name()) == Some("true")) && can_attach(w, rel(q, f), f);
            if replaceable && valid { found = Some((q, f)); break; }
        }
        let Some((q, f)) = found else { continue };
        let st = w.get(q);
        if let Some(ns) = multiface_state(w, block, st, q, f) {
            w.mark_post(q);
            if w.set(q, ns) { return; }
        }
    }
}

fn seagrass(w: &mut World, r: &mut Rng, p: P, prob: f32) -> bool {
    let b = bs();
    let i = r.next_int_b(8) - r.next_int_b(8);
    let j = r.next_int_b(8) - r.next_int_b(8);
    let k = w.height(Hm::OceanFloor, p.0 + i, p.2 + j);
    let q = (p.0 + i, k, p.2 + j);
    if !b.is(w.get(q), b.water) { return false; }
    let tall = r.next_double() < prob as f64;
    let s = if tall { b.id("tall_seagrass") } else { b.id("seagrass") };
    if !super::survive::can_survive(w, s, q) { return false; }
    if tall {
        let up = (q.0, q.1 + 1, q.2);
        if b.is(w.get(up), b.water) { w.set(q, s); w.set(up, b.set(s, "half", "upper")); }
    } else { w.set(q, s); }
    true
}
fn kelp(w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let mut i = 0;
    let j = w.height(Hm::OceanFloor, p.0, p.2);
    let mut q = (p.0, j, p.2);
    if !b.is(w.get(q), b.water) { return false; }
    let (head, body) = (b.id("kelp"), b.id("kelp_plant"));
    let k = 1 + r.next_int_b(10);
    for l in 0..=k {
        if b.is(w.get(q), b.water) && b.is(w.get((q.0, q.1 + 1, q.2)), b.water) && super::survive::can_survive(w, body, q) {
            if l == k { let s = b.set_int(head, "age", r.next_int_b(4) + 20); w.set(q, s); i += 1; } else { w.set(q, body); }
        } else if l > 0 {
            let q3 = (q.0, q.1 - 1, q.2);
            if super::survive::can_survive(w, head, q3) && !b.is(w.get((q3.0, q3.1 - 1, q3.2)), head) {
                let s = b.set_int(head, "age", r.next_int_b(4) + 20);
                w.set(q3, s);
                i += 1;
            }
            break;
        }
        q = (q.0, q.1 + 1, q.2);
    }
    i > 0
}

fn coral(kind: &str, w: &mut World, r: &mut Rng, p: P) -> bool {
    let b = bs();
    let l = b.tag_list("minecraft:coral_blocks");
    if l.is_empty() { return false; }
    let s = l[r.next_int_b(l.len() as i32) as usize];
    match kind {
        "minecraft:coral_tree" => {
            let mut q = p;
            let i = r.next_int_b(3) + 1;
            for _ in 0..i { if !coral_block(w, r, q, s) { return true; } q = (q.0, q.1 + 1, q.2); }
            let base = q;
            let k = r.next_int_b(3) + 2;
            let mut dirs = HORIZ.to_vec();
            shuffle(&mut dirs, r);
            for &d in dirs.iter().take(k as usize) {
                let mut q = rel(base, d);
                let l = r.next_int_b(5) + 2;
                let mut m = 0;
                let mut n = 0;
                while n < l && coral_block(w, r, q, s) {
                    m += 1;
                    q = (q.0, q.1 + 1, q.2);
                    if n == 0 || (m >= 2 && r.next_float() < 0.25f32) { q = rel(q, d); m = 0; }
                    n += 1;
                }
            }
            true
        }
        "minecraft:coral_claw" => {
            if !coral_block(w, r, p, s) { return false; }
            let d = HORIZ[r.next_int_b(4) as usize];
            let i = r.next_int_b(2) + 2;
            let mut l = vec![d, d.cw(), d.ccw()];
            shuffle(&mut l, r);
            for &d2 in l.iter().take(i as usize) {
                let mut q = p;
                let j = r.next_int_b(2) + 1;
                q = rel(q, d2);
                let (d3, k);
                if d2 == d { d3 = d; k = r.next_int_b(3) + 2; } else {
                    q = (q.0, q.1 + 1, q.2);
                    let ds = [d2, Dir::Up];
                    d3 = ds[r.next_int_b(2) as usize];
                    k = r.next_int_b(3) + 3;
                }
                let mut ll = 0;
                while ll < j && coral_block(w, r, q, s) { q = rel(q, d3); ll += 1; }
                q = rel(q, d3.opp());
                q = (q.0, q.1 + 1, q.2);
                for _ in 0..k {
                    q = rel(q, d);
                    if !coral_block(w, r, q, s) { break; }
                    if r.next_float() < 0.25f32 { q = (q.0, q.1 + 1, q.2); }
                }
            }
            true
        }
        _ => {
            let i = r.next_int_b(3) + 3; let j = r.next_int_b(3) + 3; let k = r.next_int_b(3) + 3; let l = r.next_int_b(3) + 1;
            for m in 0..=j { for n in 0..=i { for o in 0..=k {
                let q = (m + p.0, n + p.1 - l, o + p.2);
                if (m != 0 && m != j || n != 0 && n != i) && (o != 0 && o != k || n != 0 && n != i) && (m != 0 && m != j || o != 0 && o != k)
                    && (m == 0 || m == j || n == 0 || n == i || o == 0 || o == k) && !(r.next_float() < 0.1f32) && !coral_block(w, r, q, s) {}
            } } }
            true
        }
    }
}
/// CoralFeature.placeCoralBlock.
fn coral_block(w: &mut World, r: &mut Rng, p: P, s: S) -> bool {
    let b = bs();
    let up = (p.0, p.1 + 1, p.2);
    let s2 = w.get(p);
    if !((b.is(s2, b.water) || b.tag(s2, "minecraft:corals")) && b.is(w.get(up), b.water)) { return false; }
    w.set(p, s);
    if r.next_float() < 0.25f32 {
        let l = b.tag_list("minecraft:corals");
        if !l.is_empty() { let c = l[r.next_int_b(l.len() as i32) as usize]; w.set(up, c); }
    } else if r.next_float() < 0.05f32 {
        let c = b.set_int(b.id("sea_pickle"), "pickles", r.next_int_b(4) + 1);
        w.set(up, c);
    }
    for d in HORIZ {
        if r.next_float() < 0.2f32 {
            let q = rel(p, d);
            if b.is(w.get(q), b.water) {
                let l = b.tag_list("minecraft:wall_corals");
                if !l.is_empty() {
                    let mut c = l[r.next_int_b(l.len() as i32) as usize];
                    if b.has_prop(c, "facing") { c = b.set(c, "facing", d.name()); }
                    w.set(q, c);
                }
            }
        }
    }
    true
}

fn lake(w: &mut World, r: &mut Rng, p: P, fluid: &Prov, barrier: &Prov) -> bool {
    let b = bs();
    if p.1 <= w.min_y() + 4 { return false; }
    let p = (p.0, p.1 - 4, p.2);
    let mut bls = vec![false; 2048];
    let i = r.next_int_b(4) + 4;
    for _ in 0..i {
        let d = r.next_double() * 6.0 + 3.0;
        let e = r.next_double() * 4.0 + 2.0;
        let f = r.next_double() * 6.0 + 3.0;
        let g = r.next_double() * (16.0 - d - 2.0) + 1.0 + d / 2.0;
        let h = r.next_double() * (8.0 - e - 4.0) + 2.0 + e / 2.0;
        let k = r.next_double() * (16.0 - f - 2.0) + 1.0 + f / 2.0;
        for l in 1..15 { for m in 1..15 { for n in 1..7 {
            let o = (l as f64 - g) / (d / 2.0);
            let pp = (n as f64 - h) / (e / 2.0);
            let q = (m as f64 - k) / (f / 2.0);
            if o * o + pp * pp + q * q < 1.0 { bls[((l * 16 + m) * 8 + n) as usize] = true; }
        } } }
    }
    let at = |s: i32, t: i32, u: i32| bls[((s * 16 + t) * 8 + u) as usize];
    let edge = |s: i32, t: i32, u: i32| !at(s, t, u) && (s < 15 && at(s + 1, t, u) || s > 0 && at(s - 1, t, u) || t < 15 && at(s, t + 1, u)
        || t > 0 && at(s, t - 1, u) || u < 7 && at(s, t, u + 1) || u > 0 && at(s, t, u - 1));
    let st = fluid.get(w, r, p);
    for s in 0..16 { for t in 0..16 { for u in 0..8 {
        if edge(s, t, u) {
            let s2 = w.get((p.0 + s, p.1 + u, p.2 + t));
            if u >= 4 && b.has(s2, F_LIQUID) { return false; }
            if u < 4 && !b.has(s2, F_SOLID) && s2 != st { return false; }
        }
    } } }
    let cave_air = b.cave_air;
    for s in 0..16 { for t in 0..16 { for u in 0..8 {
        if at(s, t, u) {
            let q = (p.0 + s, p.1 + u, p.2 + t);
            if !b.tag(w.get(q), "minecraft:features_cannot_replace") {
                let up = u >= 4;
                w.set(q, if up { cave_air } else { st });
                if up { mark_above(w, q); }
            }
        }
    } } }
    let st3 = barrier.get(w, r, p);
    if !b.air(st3) {
        for t in 0..16 { for ux in 0..16 { for v in 0..8 {
            if edge(t, ux, v) && (v < 4 || r.next_int_b(2) != 0) {
                let q = (p.0 + t, p.1 + v, p.2 + ux);
                let s4 = w.get(q);
                if b.has(s4, F_SOLID) && !b.tag(s4, "minecraft:lava_pool_stone_cannot_replace") { w.set(q, st3); mark_above(w, q); }
            }
        } } }
    }
    if b.water(st) {
        for t in 0..16 { for ux in 0..16 {
            let q = (p.0 + t, p.1 + 4, p.2 + ux);
            if should_freeze(w, q) && !b.tag(w.get(q), "minecraft:features_cannot_replace") { w.set(q, b.id("ice")); }
        } }
    }
    true
}
/// Biome.shouldFreeze(level, pos, false) with the biome at pos (no block light in the features stage).
pub fn should_freeze(w: &mut World, q: P) -> bool { let bi = w.biome(q.0, q.1, q.2); should_freeze_in(w, bi, q) }
fn should_freeze_in(w: &World, bi: u16, q: P) -> bool {
    let b = bs();
    if warm(bi, q) || w.outside(q.1) { return false; }
    let s = w.get(q);
    b.name(s) == "water" && b.has(s, F_SOURCE)
}
/// Biome.warmEnoughToRain.
pub fn warm(bi: u16, q: P) -> bool {
    match crate::wg::surface::biome_table().0.get(bi as usize) { Some(info) => !crate::wg::surface::cold_enough_to_snow(info, q.0, q.1, q.2), None => true }
}
/// SnowAndFreezeFeature.
fn freeze_top_layer(w: &mut World, p: P) -> bool {
    let b = bs();
    let (ice, snow) = (b.id("ice"), b.id("snow"));
    for i in 0..16 { for j in 0..16 {
        let (k, l) = (p.0 + i, p.2 + j);
        let m = w.height(Hm::MotionBlocking, k, l);
        let q = (k, m, l);
        let q2 = (k, m - 1, l);
        let bi = w.biome(q.0, q.1, q.2);
        if should_freeze_in(w, bi, q2) { w.set(q2, ice); }
        if should_snow(w, bi, q) {
            w.set(q, snow);
            let s = w.get(q2);
            if b.has_prop(s, "snowy") { let s2 = b.set_bool(s, "snowy", true); w.set(q2, s2); }
        }
    } }
    true
}
fn should_snow(w: &World, bi: u16, q: P) -> bool {
    let b = bs();
    if warm(bi, q) || w.outside(q.1) { return false; }
    let s = w.get(q);
    (b.air(s) || b.name(s) == "snow") && snow_survives(w, q)
}
/// SnowLayerBlock.canSurvive.
pub fn snow_survives(w: &World, q: P) -> bool {
    let b = bs();
    let dn = w.get((q.0, q.1 - 1, q.2));
    if b.tag(dn, "minecraft:snow_layer_cannot_survive_on") { return false; }
    if b.tag(dn, "minecraft:snow_layer_can_survive_on") { return true; }
    coll_face_full_up(dn) || (b.name(dn) == "snow" && b.get_str(dn, "layers") == Some("8"))
}
/// Block.isFaceFull(collisionShape, UP): one box covering the whole top face (the shapes the features meet are single boxes there).
pub fn coll_face_full_up(s: S) -> bool {
    let b = bs();
    let blk = b.d.block(s);
    if blk.coll == crate::data::NO_SHAPE { return false; }
    b.d.shapes.get(blk.coll as usize).map_or(false, |l| l.iter().any(|c| c[0] <= 0.0 && c[2] <= 0.0 && c[3] >= 1.0 && c[4] >= 1.0 && c[5] >= 1.0))
}

