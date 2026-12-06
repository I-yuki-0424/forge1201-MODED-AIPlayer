//! The random-tick and growth blocks farms depend on, as vanilla 1.21.1 runs them (ticking.rs dispatches here when `rt.on`). Every draw is
//! Level.random's, in vanilla's order; light comes from ticking.rs (see its limits).
//!
//! Exact (by class): CropBlock (wheat, carrots, potatoes; BeetrootBlock and TorchflowerCropBlock with their nextInt(3) gate; getGrowthSpeed
//! with farmland moisture and the neighbour halving; canSurvive with light >= 8), StemBlock / AttachedStemBlock (pumpkin, melon),
//! NetherWartBlock, SweetBerryBushBlock, CocoaBlock, SugarCaneBlock, CactusBlock (its break rule: a solid block or lava beside it, liquid
//! above, no sand or cactus below, then the 1-tick scheduled destroy with drops), BambooStalkBlock and BambooSaplingBlock, the growing
//! plants (GrowingPlantHeadBlock / BodyBlock: kelp, twisting and weeping vines, cave vines with berries), SaplingBlock's stage, LeavesBlock
//! (distance through the scheduled tick, decay on the random tick with Block.dropResources), IceBlock melting, FarmBlock (moisture from
//! water within 4, drying, turning to dirt, trampling is gravity.rs's), SpreadingSnowyDirtBlock (grass and mycelium: dying under an opaque
//! top, spreading to dirt 4 tries a tick), SnowyDirtBlock's snowy flag, the corals (CoralBlock, CoralPlantBlock, CoralFanBlock,
//! CoralWallFanBlock: the 60-99 tick death check without water).
//!
//! Tree growth and bone meal: grow.rs and bonemeal.rs (unit DT2). Open: mangrove propagules, azaleas,
//! pitcher crops, chorus, vines and glow lichen spreading, mushrooms, nylium, budding amethyst, copper weathering, dripstone, snow and ice
//! from weather. Leaf, crop and cocoa drops are the server's table drop (no loot tables yet). LightEngine.getLightBlockInto's
//! face occlusion for grass reads the game's occlusion shapes (light.rs).
use crate::redstone::{self as rs, Effect, P};
use crate::sim::{Sim, FACES};
use crate::ticking::{local_brightness, raw_brightness, block_light};

const DOWN: usize = 0; const UP: usize = 1;
const HORIZ: [usize; 4] = [2, 5, 3, 4];                                       // Direction.Plane.HORIZONTAL: north, east, south, west
fn get(s: &Sim, p: P) -> u16 { rs::get(s, p) }
fn add(p: P, d: usize) -> P { let f = FACES[d]; [p[0] + f[0], p[1] + f[1], p[2] + f[2]] }
fn at(p: P, dx: i32, dy: i32, dz: i32) -> P { [p[0] + dx, p[1] + dy, p[2] + dz] }
fn nm(s: &Sim, id: u16) -> &str { &s.d.block(id).name }
fn name_at(s: &Sim, p: P) -> &str { nm(s, get(s, p)) }
fn int(s: &Sim, id: u16, k: &str) -> i32 { rs::pr(&s.d, id, k).parse().unwrap_or(0) }
fn set_int(s: &Sim, id: u16, k: &str, v: i32) -> u16 { rs::with(&s.d, id, k, &v.to_string()) }
fn is_air(s: &Sim, id: u16) -> bool { matches!(nm(s, id), "air" | "cave_air" | "void_air") }
fn dirt_tag(n: &str) -> bool { matches!(n, "dirt" | "grass_block" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt" | "moss_block" | "mud" | "muddy_mangrove_roots") }
fn sand_tag(n: &str) -> bool { matches!(n, "sand" | "red_sand" | "suspicious_sand") }
fn water(s: &mut Sim, p: P) -> bool { crate::fluid::fluid_at(s, p).map_or(false, |f| f.f == crate::fluid::Fl::Water) }
fn lava(s: &mut Sim, p: P) -> bool { crate::fluid::fluid_at(s, p).map_or(false, |f| f.f == crate::fluid::Fl::Lava) }
/// Level.setBlock(pos, state, flags).
fn set(s: &mut Sim, p: P, st: u16, flags: u32) -> bool { rs::set_flags(s, p, st, flags) }
/// BlockStateBase.isSolid (calculateSolid: forceSolidOn for signs, banners, pressure plates; else the collision shape's bounds average at
/// least 0.7291666 or a full height).
fn is_solid(s: &Sim, id: u16) -> bool {
    let n = nm(s, id);
    if n.ends_with("_sign") || n.ends_with("_banner") || n.ends_with("_pressure_plate") { return true; }
    let b = s.d.block(id);
    let bx: Vec<[f64; 6]> = if b.coll != crate::data::NO_SHAPE { s.d.shapes.get(b.coll as usize).cloned().unwrap_or_default() } else if b.kind == crate::data::Kind::Solid { vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] } else { vec![] };
    if bx.is_empty() { return false; }
    let mut bb = [1.0f64, 1.0, 1.0, 0.0, 0.0, 0.0];
    for x in &bx { for k in 0..3 { bb[k] = bb[k].min(x[k]); bb[k + 3] = bb[k + 3].max(x[k + 3]); } }
    let sz = [bb[3] - bb[0], bb[4] - bb[1], bb[5] - bb[2]];
    (sz[0] + sz[1] + sz[2]) / 3.0 >= 0.7291666666666666 || sz[1] >= 1.0
}
fn liquid(s: &Sim, id: u16) -> bool { matches!(nm(s, id), "water" | "lava") }

// ---- crops and stems ----
fn crop(n: &str) -> bool { matches!(n, "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop") }
fn stem(n: &str) -> bool { n == "pumpkin_stem" || n == "melon_stem" }
fn attached(n: &str) -> bool { n == "attached_pumpkin_stem" || n == "attached_melon_stem" }
fn sapling(n: &str) -> bool { matches!(n, "oak_sapling" | "spruce_sapling" | "birch_sapling" | "jungle_sapling" | "acacia_sapling" | "dark_oak_sapling" | "cherry_sapling") }
/// CropBlock.getMaxAge (BeetrootBlock 3, TorchflowerCropBlock 2).
fn max_age(n: &str) -> i32 { match n { "beetroots" => 3, "torchflower_crop" => 2, _ => 7 } }
/// CropBlock.getGrowthSpeed(block, level, pos) (float arithmetic as in Java).
fn growth_speed(s: &Sim, p: P, block: &str) -> f32 {
    let mut f = 1.0f32;
    let b = at(p, 0, -1, 0);
    for i in -1..=1 { for j in -1..=1 {
        let mut g = 0.0f32;
        let st = get(s, at(b, i, 0, j));
        if nm(s, st) == "farmland" { g = 1.0; if int(s, st, "moisture") > 0 { g = 3.0; } }
        if i != 0 || j != 0 { g /= 4.0; }
        f += g;
    } }
    let is = |q: P| name_at(s, q) == block;
    let (n, so, w, e) = (at(p, 0, 0, -1), at(p, 0, 0, 1), at(p, -1, 0, 0), at(p, 1, 0, 0));
    let bl = is(w) || is(e);
    let bl2 = is(n) || is(so);
    if bl && bl2 { f /= 2.0; } else if is(at(w, 0, 0, -1)) || is(at(e, 0, 0, -1)) || is(at(e, 0, 0, 1)) || is(at(w, 0, 0, 1)) { f /= 2.0; }
    f
}
/// CropBlock.randomTick.
fn crop_random_tick(s: &mut Sim, p: P, st: u16, n: &str) {
    if raw_brightness(s, p, 0) < 9 { return; }
    let i = int(s, st, "age");
    if i >= max_age(n) { return; }
    let f = growth_speed(s, p, n);
    if s.rt.random.next_int_b((25.0f32 / f) as i32 + 1) == 0 {
        // getStateForAge: TorchflowerCropBlock gives the torchflower at age 2
        let u = if n == "torchflower_crop" && i + 1 == 2 { s.d.bid("torchflower") } else { set_int(s, s.d.bid(n), "age", i + 1) };
        set(s, p, u, 2);
    }
}
/// StemBlock.randomTick.
fn stem_random_tick(s: &mut Sim, p: P, st: u16, n: &str) {
    if raw_brightness(s, p, 0) < 9 { return; }
    let f = growth_speed(s, p, n);
    if s.rt.random.next_int_b((25.0f32 / f) as i32 + 1) != 0 { return; }
    let i = int(s, st, "age");
    if i < 7 { let u = set_int(s, st, "age", i + 1); set(s, p, u, 2); return; }
    let dir = HORIZ[s.rt.random.next_int_b(4) as usize];                        // Direction.Plane.HORIZONTAL.getRandomDirection
    let q = add(p, dir);
    let b = get(s, add(q, DOWN));
    if is_air(s, get(s, q)) && (nm(s, b) == "farmland" || dirt_tag(nm(s, b))) {
        let (fruit, att) = if n == "pumpkin_stem" { ("pumpkin", "attached_pumpkin_stem") } else { ("melon", "attached_melon_stem") };
        let fs = s.d.bid(fruit); set(s, q, fs, 3);
        let a = rs::state(&s.d, att, &[("facing", ["down", "up", "north", "south", "west", "east"][dir])]);
        set(s, p, a, 3);
    }
}
/// BushBlock.canSurvive -> mayPlaceOn of the plants here (CropBlock and StemBlock: farmland, NetherWartBlock: soul sand, the rest: the dirt
/// tag or farmland); CropBlock also needs raw brightness 8.
fn bush_survives(s: &mut Sim, p: P, n: &str) -> bool {
    let below = name_at(s, add(p, DOWN)).to_string();
    let on = if crop(n) || stem(n) || attached(n) { below == "farmland" } else if n == "nether_wart" { below == "soul_sand" } else { dirt_tag(&below) || below == "farmland" };
    if crop(n) { raw_brightness(s, p, 0) >= 8 && on } else { on }
}
fn bush(n: &str) -> bool { crop(n) || stem(n) || attached(n) || sapling(n) || n == "nether_wart" || n == "sweet_berry_bush" }

// ---- sugar cane, cactus ----
/// SugarCaneBlock.canSurvive.
fn cane_survives(s: &mut Sim, p: P) -> bool {
    let b = add(p, DOWN);
    let bn = name_at(s, b).to_string();
    if bn == "sugar_cane" { return true; }
    if dirt_tag(&bn) || sand_tag(&bn) {
        for d in HORIZ { let q = add(b, d); if water(s, q) || name_at(s, q) == "frosted_ice" { return true; } }
    }
    false
}
/// CactusBlock.canSurvive.
fn cactus_survives(s: &mut Sim, p: P) -> bool {
    for d in HORIZ { let q = add(p, d); let st = get(s, q); if is_solid(s, st) || lava(s, q) { return false; } }
    let bn = name_at(s, add(p, DOWN)).to_string();
    (bn == "cactus" || sand_tag(&bn)) && !liquid(s, get(s, add(p, UP)))
}
/// SugarCaneBlock.randomTick / CactusBlock.randomTick.
fn tall_random_tick(s: &mut Sim, p: P, st: u16, n: &str) {
    let up = add(p, UP);
    if !is_air(s, get(s, up)) { return; }
    let mut i = 1;
    while name_at(s, at(p, 0, -i, 0)) == n { i += 1; }
    if i >= 3 { return; }
    let j = int(s, st, "age");
    if j == 15 {
        let d = s.d.bid(n); set(s, up, d, 3);
        let z = set_int(s, st, "age", 0); set(s, p, z, 4);
        // CactusBlock: level.neighborChanged(state, above, ...): cactus has no neighborChanged, nothing happens
    } else { let u = set_int(s, st, "age", j + 1); set(s, p, u, 4); }
}

// ---- bamboo ----
fn bamboo_ground(n: &str) -> bool { sand_tag(n) || dirt_tag(n) || matches!(n, "bamboo" | "bamboo_sapling" | "gravel" | "suspicious_gravel") }
fn height_below(s: &Sim, p: P) -> i32 { let mut i = 0; while i < 16 && name_at(s, at(p, 0, -(i + 1), 0)) == "bamboo" { i += 1; } i }
/// BambooStalkBlock.growBamboo.
fn grow_bamboo(s: &mut Sim, p: P, st: u16, i: i32) {
    let (b1p, b2p) = (at(p, 0, -1, 0), at(p, 0, -2, 0));
    let (b1, b2) = (get(s, b1p), get(s, b2p));
    let mut leaves = "none";
    if i >= 1 {
        if nm(s, b1) != "bamboo" || rs::pr(&s.d, b1, "leaves") == "none" { leaves = "small"; }
        else {
            leaves = "large";
            if nm(s, b2) == "bamboo" {
                let u = rs::with(&s.d, b1, "leaves", "small"); set(s, b1p, u, 3);
                let v = rs::with(&s.d, b2, "leaves", "none"); set(s, b2p, v, 3);
            }
        }
    }
    let j = if int(s, st, "age") != 1 && nm(s, b2) != "bamboo" { 0 } else { 1 };
    let k = if (i < 11 || !(s.rt.random.next_float() < 0.25)) && i != 15 { 0 } else { 1 };
    let ns = rs::state(&s.d, "bamboo", &[("age", &j.to_string()), ("leaves", leaves), ("stage", &k.to_string())]);
    set(s, add(p, UP), ns, 3);
}

// ---- growing plants (kelp, vines) ----
/// GrowingPlantBlock: (head, body, growth direction, grow chance, canGrowInto water / air).
fn growing(n: &str) -> Option<(&'static str, &'static str, usize, f64, bool)> {
    match n {
        "kelp" | "kelp_plant" => Some(("kelp", "kelp_plant", UP, 0.14, true)),
        "twisting_vines" | "twisting_vines_plant" => Some(("twisting_vines", "twisting_vines_plant", UP, 0.1, false)),
        "weeping_vines" | "weeping_vines_plant" => Some(("weeping_vines", "weeping_vines_plant", DOWN, 0.1, false)),
        "cave_vines" | "cave_vines_plant" => Some(("cave_vines", "cave_vines_plant", DOWN, 0.1, false)),
        _ => None,
    }
}
/// GrowingPlantBlock.canSurvive (KelpBlock.canAttachTo: not magma).
fn growing_survives(s: &Sim, p: P, g: (&str, &str, usize, f64, bool)) -> bool {
    let q = add(p, g.2 ^ 1);
    let st = get(s, q);
    let n = nm(s, st);
    if g.0 == "kelp" && n == "magma_block" { return false; }
    n == g.0 || n == g.1 || s.d.sturdy(st, g.2)
}
/// GrowingPlantHeadBlock.getStateForPlacement(level): a random age 0-24.
fn head_placement(s: &mut Sim, head: &str) -> u16 { let a = s.rt.random.next_int_b(25); set_int(s, s.d.bid(head), "age", a) }

// ---- leaves ----
fn logs(n: &str) -> bool { n.ends_with("_log") || n.ends_with("_wood") || n.ends_with("_hyphae") || matches!(n, "crimson_stem" | "warped_stem" | "stripped_crimson_stem" | "stripped_warped_stem") }
/// LeavesBlock.getDistanceAt.
fn distance_at(s: &Sim, id: u16) -> i32 { let n = nm(s, id); if logs(n) { 0 } else if n.ends_with("_leaves") { int(s, id, "distance") } else { 7 } }
/// LeavesBlock.updateDistance.
fn update_distance(s: &Sim, p: P, st: u16) -> u16 {
    let mut i = 7;
    for d in 0..6 { i = i.min(distance_at(s, get(s, add(p, d))) + 1); if i == 1 { break; } }
    set_int(s, st, "distance", i)
}

// ---- grass ----
/// LightEngine.getLightBlockInto(grass, grass, above, UP, above.getLightBlock): 16 when the faces between them close the face (a slab,
/// stairs, snow layers, farmland or a dirt path whose bottom face is full), else the light the block above takes.
fn light_block_into(s: &Sim, above: u16) -> i32 {
    let grass = s.d.bid("grass_block");
    crate::light::light_block_into(s, grass, above, 1, s.d.fact(above).light_block as i32)
}
/// SpreadingSnowyDirtBlock.canBeGrass.
fn can_be_grass(s: &mut Sim, p: P) -> bool {
    let up = add(p, UP);
    let a = get(s, up);
    if nm(s, a) == "snow" && int(s, a, "layers") == 1 { return true; }
    if crate::fluid::fluid_at(s, up).map_or(false, |f| f.amount == 8) { return false; }
    light_block_into(s, a) < 15
}
fn snow_tag(n: &str) -> bool { matches!(n, "snow" | "snow_block" | "powder_snow") }

// ---- corals ----
const CORALS: [&str; 5] = ["tube", "brain", "bubble", "fire", "horn"];
/// The coral kinds: 0 block, 1 plant, 2 fan, 3 wall fan (live only).
fn coral(n: &str) -> Option<usize> {
    let c = CORALS.iter().find(|c| n.starts_with(*c))?;
    match &n[c.len()..] { "_coral_block" => Some(0), "_coral" => Some(1), "_coral_fan" => Some(2), "_coral_wall_fan" => Some(3), _ => None }
}
/// CoralBlock.scanForWater / BaseCoralPlantTypeBlock.scanForWater (waterlogged counts).
fn coral_water(s: &mut Sim, p: P, st: u16, kind: usize) -> bool {
    if kind > 0 && rs::pr(&s.d, st, "waterlogged") == "true" { return true; }
    (0..6).any(|d| water(s, add(p, d)))
}
/// BaseCoralPlantTypeBlock.tryScheduleDieTick / CoralBlock's: 60 + nextInt(40) when no water is near.
fn coral_die_check(s: &mut Sim, p: P, st: u16, kind: usize) {
    if !coral_water(s, p, st, kind) { let d = 60 + s.rt.random.next_int_b(40); let id = s.d.bid(nm(s, st)); rs::schedule_block(s, p, id, d as i64); }
}
fn coral_survives(s: &Sim, p: P, st: u16, kind: usize) -> bool {
    if kind == 3 { let f = rs::pr(&s.d, st, "facing"); let fd = ["down", "up", "north", "south", "west", "east"].iter().position(|x| *x == f).unwrap_or(2); s.d.sturdy(get(s, add(p, fd ^ 1)), fd) }
    else { s.d.sturdy(get(s, add(p, DOWN)), UP) }
}

// ---- the hooks ----
/// Block.randomTick of the blocks here.
pub fn random_tick(s: &mut Sim, p: P, st: u16, n: &str) {
    match n {
        "beetroots" | "torchflower_crop" => if s.rt.random.next_int_b(3) != 0 { crop_random_tick(s, p, st, n) },
        "pitcher_crop" => pitcher_random_tick(s, p, st),                       // unit DT7
        "budding_amethyst" => amethyst_random_tick(s, p),                      // unit DT7
        "red_mushroom" | "brown_mushroom" => mushroom_random_tick(s, p, st, n),   // unit DT7
        "chorus_flower" => chorus_flower_random_tick(s, p, st),                // unit DT7
        "vine" => vine_random_tick(s, p, st),                                  // unit DT7
        _ if copper_age(n).is_some() => copper_random_tick(s, p, st, n),        // unit DT7
        _ if crop(n) => crop_random_tick(s, p, st, n),
        _ if stem(n) => stem_random_tick(s, p, st, n),
        "nether_wart" => { let i = int(s, st, "age"); if i < 3 && s.rt.random.next_int_b(10) == 0 { let u = set_int(s, st, "age", i + 1); set(s, p, u, 2); } }
        "sweet_berry_bush" => {
            let i = int(s, st, "age");
            if i < 3 && s.rt.random.next_int_b(5) == 0 && raw_brightness(s, add(p, UP), 0) >= 9 { let u = set_int(s, st, "age", i + 1); set(s, p, u, 2); }
        }
        "cocoa" => if s.rt.random.next_int_b(5) == 0 { let i = int(s, st, "age"); if i < 2 { let u = set_int(s, st, "age", i + 1); set(s, p, u, 2); } },
        "sugar_cane" | "cactus" => tall_random_tick(s, p, st, n),
        "bamboo" => if int(s, st, "stage") == 0 && s.rt.random.next_int_b(3) == 0 && is_air(s, get(s, add(p, UP))) && raw_brightness(s, add(p, UP), 0) >= 9 {
            let i = height_below(s, p) + 1;
            if i < 16 { grow_bamboo(s, p, st, i); }
        },
        "bamboo_sapling" => if s.rt.random.next_int_b(3) == 0 && is_air(s, get(s, add(p, UP))) && raw_brightness(s, add(p, UP), 0) >= 9 {
            let b = rs::state(&s.d, "bamboo", &[("leaves", "small")]); set(s, add(p, UP), b, 3);
        },
        _ if sapling(n) => if local_brightness(s, add(p, UP)) >= 9 && s.rt.random.next_int_b(7) == 0 {
            // SaplingBlock.advanceTree: stage 0 -> 1 (flags 4); stage 1: TreeGrower.growTree (grow.rs, unit DT2)
            crate::grow::advance_tree(s, p, st);
        },
        _ if n.ends_with("_leaves") => if rs::pr(&s.d, st, "persistent") != "true" && int(s, st, "distance") == 7 {
            s.rs.out.push(Effect::Drop(p, st)); rs::remove(s, p);                // dropResources, removeBlock
        },
        // SnowLayerBlock.randomTick: block light above 11 melts it (dropResources: no snowball without a shovel, removeBlock)
        "snow" => if block_light(s, p) > 11 { s.rs.out.push(Effect::Drop(p, st)); rs::remove(s, p); },
        "ice" => {
            let lb = s.d.fact(st).light_block as i32;
            if block_light(s, p) > 11 - lb {
                if s.fl.nether { rs::remove(s, p); }                               // ultraWarm
                else { let w = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap_or(s.d.air); set(s, p, w, 3); rs::neighbor_changed_at(s, p); }
            }
        }
        "farmland" => {
            let i = int(s, st, "moisture");
            let near = (-4..=4).any(|dx| (0..=1).any(|dy| (-4..=4).any(|dz| water(s, at(p, dx, dy, dz)))));
            if !near && !crate::weather::raining_at(s, add(p, UP)) {
                if i > 0 { let u = set_int(s, st, "moisture", i - 1); set(s, p, u, 2); }
                else {
                    let up = name_at(s, add(p, UP)).to_string();
                    let keeps = crop(&up) || stem(&up) || attached(&up) || matches!(up.as_str(), "torchflower" | "pitcher_crop");   // MAINTAINS_FARMLAND
                    if !keeps { let d = s.d.bid("dirt"); set(s, p, d, 3); }
                }
            } else if i < 7 { let u = set_int(s, st, "moisture", 7); set(s, p, u, 2); }
        }
        "grass_block" | "mycelium" => {
            if !can_be_grass(s, p) { let d = s.d.bid("dirt"); set(s, p, d, 3); return; }
            if local_brightness(s, add(p, UP)) < 9 { return; }
            let base = s.d.bid(n);
            for _ in 0..4 {
                let dx = s.rt.random.next_int_b(3) - 1; let dy = s.rt.random.next_int_b(5) - 3; let dz = s.rt.random.next_int_b(3) - 1;
                let q = at(p, dx, dy, dz);
                if name_at(s, q) == "dirt" && can_be_grass(s, q) && !water(s, add(q, UP)) {
                    let snowy = name_at(s, add(q, UP)) == "snow";
                    let u = rs::with(&s.d, base, "snowy", if snowy { "true" } else { "false" });
                    set(s, q, u, 3);
                }
            }
        }
        _ => {
            if let Some(g) = growing(n) {
                // GrowingPlantHeadBlock.randomTick (heads only: bodies do not tick randomly)
                if n != g.0 || int(s, st, "age") >= 25 || !(s.rt.random.next_double() < g.3) { return; }
                let q = add(p, g.2);
                let qs = get(s, q);
                let ok = if g.4 { nm(s, qs) == "water" } else { is_air(s, qs) };
                if ok {
                    let mut u = set_int(s, st, "age", int(s, st, "age") + 1);    // getGrowIntoState: cycle(AGE)
                    if n == "cave_vines" { let b = s.rt.random.next_float() < 0.11; u = rs::with(&s.d, u, "berries", if b { "true" } else { "false" }); }
                    set(s, q, u, 3);
                }
            }
        }
    }
}
/// Block.tick (scheduled) of the blocks here; false when none owns it.
pub fn tick(s: &mut Sim, p: P, st: u16, n: &str) -> bool {
    match n {
        "sugar_cane" => { if !cane_survives(s, p) { rs::destroy(s, p, true); } true }
        "cactus" => { if !cactus_survives(s, p) { rs::destroy(s, p, true); } true }
        "bamboo" => { if !bamboo_ground(name_at(s, add(p, DOWN))) { rs::destroy(s, p, true); } true }
        "farmland" => {
            let up = get(s, add(p, UP));
            let ok = !is_solid(s, up) || nm(s, up).ends_with("_fence_gate") || nm(s, up) == "moving_piston";
            if !ok { let d = s.d.bid("dirt"); set(s, p, d, 3); }
            true
        }
        _ if n.ends_with("_leaves") => { let u = update_distance(s, p, st); set(s, p, u, 3); true }
        _ => {
            if let Some(g) = growing(n) { if !growing_survives(s, p, g) { rs::destroy(s, p, true); } return true; }
            if let Some(k) = coral(n) {
                if !coral_water(s, p, st, k) {
                    let dead = s.d.bid(&format!("dead_{}", n));
                    let mut u = dead;
                    if k > 0 { u = rs::with(&s.d, dead, "waterlogged", "false"); if k == 3 { u = rs::with(&s.d, u, "facing", rs::pr(&s.d, st, "facing")); } }
                    set(s, p, u, 2);
                }
                return true;
            }
            false
        }
    }
}
/// BlockBehaviour.updateShape of the blocks here; None when none owns it.
pub fn update_shape(s: &mut Sim, p: P, st: u16, n: &str, dir: usize, nst: u16) -> Option<u16> {
    if attached(n) {
        // AttachedStemBlock.updateShape: the fruit in front gone -> the stem at age 7
        let fruit = if n == "attached_pumpkin_stem" { "pumpkin" } else { "melon" };
        let f = ["down", "up", "north", "south", "west", "east"].iter().position(|x| *x == rs::pr(&s.d, st, "facing")).unwrap_or(2);
        if nm(s, nst) != fruit && dir == f { let stem = if fruit == "pumpkin" { "pumpkin_stem" } else { "melon_stem" }; return Some(set_int(s, s.d.bid(stem), "age", 7)); }
    }
    // DoublePlantBlock.updateShape (tall grass, large fern, tall flowers: bonemeal.rs, unit DT2)
    if let Some(x) = crate::bonemeal::double_plant_shape(s, p, st, n, dir, nst) { return Some(x); }
    if bush(n) { return Some(if bush_survives(s, p, n) { st } else { s.d.air }); }
    match n {
        "sugar_cane" => { if !cane_survives(s, p) { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); } Some(st) }
        "cactus" => { if !cactus_survives(s, p) { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); } Some(st) }
        "bamboo" => {
            if !bamboo_ground(name_at(s, add(p, DOWN))) { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); }
            if dir == UP && nm(s, nst) == "bamboo" && int(s, nst, "age") > int(s, st, "age") { let u = set_int(s, st, "age", (int(s, st, "age") + 1) % 2); set(s, p, u, 2); }
            Some(st)
        }
        "bamboo_sapling" => {
            if !bamboo_ground(name_at(s, add(p, DOWN))) { return Some(s.d.air); }
            if dir == UP && nm(s, nst) == "bamboo" { let b = s.d.bid("bamboo"); set(s, p, b, 2); }
            Some(st)
        }
        "farmland" => {
            if dir == UP { let ok = !is_solid(s, nst) || nm(s, nst).ends_with("_fence_gate") || nm(s, nst) == "moving_piston"; if !ok { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); } }
            Some(st)
        }
        "grass_block" | "mycelium" | "podzol" => Some(if dir == UP { rs::with(&s.d, st, "snowy", if snow_tag(nm(s, nst)) { "true" } else { "false" }) } else { st }),
        _ if n.ends_with("_leaves") => {
            let i = distance_at(s, nst) + 1;
            if i != 1 || int(s, st, "distance") != i { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); }
            Some(st)
        }
        _ => {
            if let Some(g) = growing(n) {
                if dir == g.2 ^ 1 && !growing_survives(s, p, g) { let id = s.d.bid(n); rs::schedule_block(s, p, id, 1); }
                let nn = nm(s, nst).to_string();
                let joined = nn == g.0 || nn == g.1;
                if n == g.0 {
                    // GrowingPlantHeadBlock: a plant grew on top -> this becomes body (cave vines keep their berries)
                    if dir == g.2 && joined { let mut b = s.d.bid(g.1); if n == "cave_vines" { b = rs::with(&s.d, b, "berries", rs::pr(&s.d, st, "berries")); } return Some(b); }
                } else if dir == g.2 && !joined {
                    // GrowingPlantBodyBlock: nothing of the plant ahead -> a head with a random age
                    let mut h = head_placement(s, g.0);
                    if n == "cave_vines_plant" { h = rs::with(&s.d, h, "berries", rs::pr(&s.d, st, "berries")); }
                    return Some(h);
                }
                return Some(st);
            }
            if let Some(k) = coral(n) {
                if k == 0 { coral_die_check(s, p, st, k); return Some(st); }
                let gone = if k == 3 { let f = rs::pr(&s.d, st, "facing"); let fd = ["down", "up", "north", "south", "west", "east"].iter().position(|x| *x == f).unwrap_or(2); dir ^ 1 == fd } else { dir == DOWN };
                if gone && !coral_survives(s, p, st, k) { return Some(s.d.air); }
                coral_die_check(s, p, st, k);
                return Some(st);
            }
            None
        }
    }
}
/// Block.onPlace of the blocks here (the coral plants and fans check for water).
pub fn on_place(s: &mut Sim, p: P, st: u16, n: &str) {
    if let Some(k) = coral(n) { if k > 0 { coral_die_check(s, p, st, k); } }
}


/// PitcherCropBlock.randomTick (lower half, not at age 4): grow by one with chance 1 / ((int) (25 / growthSpeed) + 1); grow: age + 1 when
/// the light is 8 or more and, from age 3 on (isDouble), the cell above is air or pitcher crop; the lower half with flags 2, the upper with 3.
fn pitcher_random_tick(s: &mut Sim, p: P, st: u16) {
    if rs::pr(&s.d, st, "half") != "lower" { return; }
    let f = growth_speed(s, p, "pitcher_crop");
    if s.rt.random.next_int_b((25.0f32 / f) as i32 + 1) != 0 { return; }
    let age = int(s, st, "age");
    let j = (age + 1).min(4);
    let up = add(p, UP);
    let double = j >= 3;
    let ok = age < 4 && raw_brightness(s, p, 0) >= 8 && (!double || { let u = get(s, up); is_air(s, u) || nm(s, u) == "pitcher_crop" });
    if !ok { return; }
    let st2 = set_int(s, st, "age", j);
    set(s, p, st2, 2);
    if double { let u = rs::with(&s.d, st2, "half", "upper"); set(s, up, u, 3); }
}
/// BuddingAmethystBlock.randomTick: 1 in 5, a random Direction: air or a full water source becomes a small bud, a bud facing that way grows
/// one stage (setBlockAndUpdate, waterlogged from the cell's water).
fn amethyst_random_tick(s: &mut Sim, p: P) {
    if s.rt.random.next_int_b(5) != 0 { return; }
    let dir = s.rt.random.next_int_b(6) as usize;
    let q = add(p, dir);
    let qs = get(s, q);
    let n = nm(s, qs).to_string();
    let facing = rs::pr(&s.d, qs, "facing") == ["down", "up", "north", "south", "west", "east"][dir];
    let water = n == "water" && rs::pr(&s.d, qs, "level") == "0";
    let next = if is_air(s, qs) || water { "small_amethyst_bud" } else if !facing { return } else {
        match n.as_str() { "small_amethyst_bud" => "medium_amethyst_bud", "medium_amethyst_bud" => "large_amethyst_bud", "large_amethyst_bud" => "amethyst_cluster", _ => return }
    };
    let wl = crate::fluid::fluid_at(s, q).map_or(false, |x| x.f == crate::fluid::Fl::Water);
    let b = rs::state(&s.d, next, &[("facing", ["down", "up", "north", "south", "west", "east"][dir]), ("waterlogged", if wl { "true" } else { "false" })]);
    set(s, q, b, 3);
}


/// MushroomBlock.canSurvive: on BlockTags.MUSHROOM_GROW_BLOCK, else raw brightness under 13 on a solid-render block.
fn mushroom_survives(s: &mut Sim, q: P) -> bool {
    let b = get(s, add(q, DOWN));
    if matches!(nm(s, b), "mycelium" | "podzol" | "crimson_nylium" | "warped_nylium") { return true; }
    raw_brightness(s, q, 0) < 13 && s.d.fact(b).can_occlude && crate::fluid::full_cube(&s.d, b)
}
/// MushroomBlock.randomTick: 1 in 25; at most 4 of the same mushroom within (4, 1, 4); a random walk of 4 steps over empty cells it
/// survives in, then a copy at the last offset (flags 2).
fn mushroom_random_tick(s: &mut Sim, mut p: P, st: u16, n: &str) {
    if s.rt.random.next_int_b(25) != 0 { return; }
    let mut i = 5;
    for z in -4..=4 { for y in -1..=1 { for x in -4..=4 {
        if name_at(s, [p[0] + x, p[1] + y, p[2] + z]) == n { i -= 1; if i <= 0 { return; } }
    } } }
    let step = |s: &mut Sim, p: P| { let r = &mut s.rt.random; let x = r.next_int_b(3) - 1; let y = r.next_int_b(2) - r.next_int_b(2); let z = r.next_int_b(3) - 1; [p[0] + x, p[1] + y, p[2] + z] };
    let mut q = step(s, p);
    for _ in 0..4 {
        if is_air(s, get(s, q)) && mushroom_survives(s, q) { p = q; }
        q = step(s, p);
    }
    if is_air(s, get(s, q)) && mushroom_survives(s, q) { set(s, q, st, 2); }
}
/// WeatheringCopper's age (WeatherState ordinal) of an unwaxed copper block, and its stem (the name without the age prefix).
fn copper_age(n: &str) -> Option<(usize, &str)> {
    if n.starts_with("waxed_") || !n.contains("copper") || n.ends_with("_ore") || n.starts_with("raw_") { return None; }
    for (k, pre) in ["exposed_", "weathered_", "oxidized_"].iter().enumerate() { if let Some(r) = n.strip_prefix(pre) { return Some((k + 1, r)); } }
    let ok = matches!(n, "copper_block" | "cut_copper" | "cut_copper_slab" | "cut_copper_stairs" | "chiseled_copper" | "copper_door" | "copper_trapdoor" | "copper_grate" | "copper_bulb");
    if ok { Some((0, if n == "copper_block" { "copper" } else { n })) } else { None }
}
/// ChangeOverTimeBlock.changeOverTime / getNextState of the copper family: chance 0.05688889, then none if a neighbour within Manhattan 4
/// is younger; (older + 1) / (all + 1) squared, times 0.75 when unaffected; the next age with the same properties (setBlockAndUpdate).
fn copper_random_tick(s: &mut Sim, p: P, st: u16, n: &str) {
    let Some((age, stem)) = copper_age(n) else { return };
    if age >= 3 || s.rt.random.next_float() >= 0.05688889f32 { return; }
    let (mut j, mut k) = (0, 0);
    for dz in -4i32..=4 { for dy in -4i32..=4 { for dx in -4i32..=4 {
        if dx.abs() + dy.abs() + dz.abs() > 4 || (dx, dy, dz) == (0, 0, 0) { continue; }
        let Some((m, _)) = copper_age(name_at(s, [p[0] + dx, p[1] + dy, p[2] + dz])) else { continue };
        if m < age { return; }
        if m > age { k += 1; } else { j += 1; }
    } } }
    let f = (k + 1) as f32 / (k + j + 1) as f32;
    let g = f * f * if age == 0 { 0.75f32 } else { 1.0 };
    if s.rt.random.next_float() >= g { return; }
    let next = format!("{}{}", ["", "exposed_", "weathered_", "oxidized_"][age + 1], stem);
    let mut id = s.d.bid(&next);
    for (key, v) in s.d.props_of_state(st) { id = rs::with(&s.d, id, &key, &v); }
    set(s, p, id, 3);
}


fn air_at(s: &Sim, q: P) -> bool { is_air(s, get(s, q)) }
/// ChorusPlantBlock.getStateWithConnections of a chorus plant at q.
fn chorus_plant_at(s: &Sim, q: P) -> u16 {
    let link = |d: usize| matches!(name_at(s, add(q, d)), "chorus_plant" | "chorus_flower") || (d == DOWN && name_at(s, add(q, d)) == "end_stone");
    let mut st = s.d.bid("chorus_plant");
    for (d, k) in [(DOWN, "down"), (UP, "up"), (2, "north"), (5, "east"), (3, "south"), (4, "west")] { st = rs::with(&s.d, st, k, if link(d) { "true" } else { "false" }); }
    st
}
/// ChorusFlowerBlock.allNeighborsEmpty.
fn chorus_neighbors_empty(s: &Sim, q: P, except: Option<usize>) -> bool { [2usize, 5, 3, 4].iter().all(|&d| Some(d) == except || air_at(s, add(q, d))) }
/// ChorusFlowerBlock.randomTick: grow up (a plant below of height j: grows if j < 2 or j <= nextInt(4, 5 on end stone)), else branch out
/// nextInt(4) (+1) times in random horizontal directions (age + 1), else die (age 5).
fn chorus_flower_random_tick(s: &mut Sim, p: P, st: u16) {
    let up = add(p, UP);
    if !air_at(s, up) { return; }
    let i = int(s, st, "age");
    if i >= 5 { return; }
    let flower = |s: &Sim, age: i32| set_int(s, s.d.bid("chorus_flower"), "age", age);
    let (mut bl, mut bl2) = (false, false);
    let below = name_at(s, add(p, DOWN)).to_string();
    if below == "end_stone" { bl = true; }
    else if below == "chorus_plant" {
        let mut j = 1;
        for _ in 0..4 {
            let b = name_at(s, [p[0], p[1] - (j + 1), p[2]]).to_string();
            if b != "chorus_plant" { if b == "end_stone" { bl2 = true; } break; }
            j += 1;
        }
        if j < 2 || j <= s.rt.random.next_int_b(if bl2 { 5 } else { 4 }) { bl = true; }
    } else if is_air(s, get(s, add(p, DOWN))) { bl = true; }
    if bl && chorus_neighbors_empty(s, up, None) && air_at(s, add(up, UP)) {
        let pl = chorus_plant_at(s, p); set(s, p, pl, 2);
        let f = flower(s, i); set(s, up, f, 2);
    } else if i < 4 {
        let mut j = s.rt.random.next_int_b(4);
        if bl2 { j += 1; }
        let mut bl3 = false;
        for _ in 0..j {
            let d = [2usize, 5, 3, 4][s.rt.random.next_int_b(4) as usize];
            let q = add(p, d);
            if air_at(s, q) && air_at(s, add(q, DOWN)) && chorus_neighbors_empty(s, q, Some(d ^ 1)) { let f = flower(s, i + 1); set(s, q, f, 2); bl3 = true; }
        }
        if bl3 { let pl = chorus_plant_at(s, p); set(s, p, pl, 2); } else { let f = flower(s, 5); set(s, p, f, 2); }
    } else { let f = flower(s, 5); set(s, p, f, 2); }
}


const FACE: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
fn cw6(d: usize) -> usize { match d { 2 => 5, 5 => 3, 3 => 4, 4 => 2, x => x } }
fn ccw6(d: usize) -> usize { match d { 2 => 4, 4 => 3, 3 => 5, 5 => 2, x => x } }
/// VineBlock.isAcceptableNeighbour (MultifaceBlock.canAttachTo: the face toward the vine full).
fn vine_neighbour(s: &Sim, q: P, d: usize) -> bool { s.d.sturdy(get(s, q), d ^ 1) }
fn vine_on(s: &Sim, st: u16, d: usize) -> bool { rs::pr(&s.d, st, FACE[d]) == "true" }
fn vine_with(s: &Sim, st: u16, d: usize, v: bool) -> u16 { rs::with(&s.d, st, FACE[d], if v { "true" } else { "false" }) }
fn vine_horizontal(s: &Sim, st: u16) -> bool { [2usize, 5, 3, 4].iter().any(|&d| vine_on(s, st, d)) }
/// VineBlock.canSpread: fewer than 5 vines in the box (-4, -1, -4)..(4, 1, 4).
fn vine_can_spread(s: &Sim, p: P) -> bool {
    let mut j = 5;
    for z in -4..=4 { for y in -1..=1 { for x in -4..=4 { if name_at(s, [p[0] + x, p[1] + y, p[2] + z]) == "vine" { j -= 1; if j <= 0 { return false; } } } } }
    true
}
/// VineBlock.randomTick (doVinesSpread on): 1 in 4, a random Direction: sideways onto a wall, around a corner or up a ceiling; up (the face
/// above, or a copy of random faces into the air above); down (random faces copied into the air or vine below). Flags 2.
fn vine_random_tick(s: &mut Sim, p: P, st: u16) {
    if s.rt.random.next_int_b(4) != 0 { return; }
    let dir = s.rt.random.next_int_b(6) as usize;
    let up = add(p, UP);
    let vine = s.d.bid("vine");
    if dir >= 2 && !vine_on(s, st, dir) {
        if !vine_can_spread(s, p) { return; }
        let q = add(p, dir);
        if air_at(s, q) {
            let (d2, d3) = (cw6(dir), ccw6(dir));
            let (bl, bl2) = (vine_on(s, st, d2), vine_on(s, st, d3));
            let (q4, q5) = (add(q, d2), add(q, d3));
            if bl && vine_neighbour(s, q4, d2) { let v = vine_with(s, vine, d2, true); set(s, q, v, 2); }
            else if bl2 && vine_neighbour(s, q5, d3) { let v = vine_with(s, vine, d3, true); set(s, q, v, 2); }
            else {
                let d4 = dir ^ 1;
                if bl && air_at(s, q4) && vine_neighbour(s, add(p, d2), d4) { let v = vine_with(s, vine, d4, true); set(s, q4, v, 2); }
                else if bl2 && air_at(s, q5) && vine_neighbour(s, add(p, d3), d4) { let v = vine_with(s, vine, d4, true); set(s, q5, v, 2); }
                else if (s.rt.random.next_float() as f64) < 0.05 && vine_neighbour(s, add(q, UP), UP) { let v = vine_with(s, vine, UP, true); set(s, q, v, 2); }
            }
        } else if vine_neighbour(s, q, dir) { let v = vine_with(s, st, dir, true); set(s, p, v, 2); }
        return;
    }
    if dir == UP && p[1] < crate::tile::MINY + crate::tile::HEIGHT - 1 {
        if vine_neighbour(s, up, UP) { let v = vine_with(s, st, UP, true); set(s, p, v, 2); return; }
        if air_at(s, up) {
            if !vine_can_spread(s, p) { return; }
            let mut b = st;
            for d in [2usize, 5, 3, 4] { if s.rt.random.next_bool() || !vine_neighbour(s, add(up, d), d) { b = vine_with(s, b, d, false); } }
            if vine_horizontal(s, b) { set(s, up, b, 2); }
            return;
        }
    }
    if p[1] > crate::tile::MINY {
        let q = add(p, DOWN);
        let b2 = get(s, q);
        if is_air(s, b2) || nm(s, b2) == "vine" {
            let b4 = if is_air(s, b2) { vine } else { b2 };
            let mut b5 = b4;
            for d in [2usize, 5, 3, 4] { if s.rt.random.next_bool() && vine_on(s, st, d) { b5 = vine_with(s, b5, d, true); } }
            if b4 != b5 && vine_horizontal(s, b5) { set(s, q, b5, 2); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticking::tests::{adv, world};
    fn name(s: &Sim, p: P) -> String { s.name(p[0], p[1], p[2]).to_string() }

    /// Wheat on dry farmland alone: growth speed 1 + 1 (its own farmland) = 2, so a random tick grows it with 1 / (25 / 2 + 1) = 1/13;
    /// moist farmland all around gives 1 + 3 + 8 * 3/4 = 10 (1/3); rows on two axes halve it.
    #[test]
    fn crop_growth_speed() {
        let (mut s, c) = world();
        let (farm, wheat) = (s.d.bid("farmland"), s.d.bid("wheat"));
        let wet = set_int(&s, farm, "moisture", 7);
        s.set(c, 63, c, farm);
        s.set(c, 64, c, wheat);
        assert_eq!(growth_speed(&s, [c, 64, c], "wheat"), 2.0);
        for x in -1..=1 { for z in -1..=1 { s.set(c + x, 63, c + z, wet); } }
        assert_eq!(growth_speed(&s, [c, 64, c], "wheat"), 10.0);
        s.set(c + 1, 64, c, wheat); s.set(c, 64, c + 1, wheat);
        assert_eq!(growth_speed(&s, [c, 64, c], "wheat"), 5.0);
        // in the dark the crop does not survive a shape update (CropBlock.canSurvive: raw brightness >= 8)
        assert!(bush_survives(&mut s, [c, 64, c], "wheat"));
    }
    /// A wheat field next to water grows to age 7 under random ticks (with a player near); the farmland is moist.
    #[test]
    fn wheat_grows_by_random_ticks() {
        let (mut s, c) = world();
        let (farm, wheat) = (s.d.bid("farmland"), s.d.bid("wheat"));
        let water = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap();
        for x in 0..3 { for z in 0..3 { s.set(c + x, 63, c + z, farm); s.set(c + x, 64, c + z, wheat); } }
        s.set(c - 1, 63, c, water);
        s.rt.speed = 4096;                                                         // many random ticks a tick, so the test runs short
        adv(&mut s, 200);
        let grown = (0..3).flat_map(|x| (0..3).map(move |z| (x, z))).filter(|&(x, z)| { let st = s.blk(c + x, 64, c + z).unwrap(); s.d.block(st).name == "wheat" && int(&s, st, "age") == 7 }).count();
        assert!(grown >= 5, "{} grown", grown);
        assert_eq!(int(&s, s.blk(c, 63, c).unwrap(), "moisture"), 7);
    }
    /// Cactus breaks (with its drop) once a solid block is put beside it: the shape update schedules a tick 1 later, the tick destroys it.
    #[test]
    fn cactus_breaks_beside_a_solid_block() {
        let (mut s, c) = world();
        let (sand, cactus, stone) = (s.d.bid("sand"), s.d.bid("cactus"), s.d.bid("stone"));
        s.set(c, 63, c, sand);
        s.set(c, 64, c, cactus);
        adv(&mut s, 3);
        assert_eq!(name(&s, [c, 64, c]), "cactus");
        s.set(c + 1, 64, c, stone);
        assert_eq!(name(&s, [c, 64, c]), "cactus", "not at once");
        adv(&mut s, 1);
        assert_eq!(name(&s, [c, 64, c]), "air");
        assert!(s.rs.out.iter().any(|e| matches!(e, Effect::Drop(p, _) if *p == [c, 64, c])), "dropped");
    }
    /// Sugar cane grows to three high and stops; leaves away from logs decay; ice under a torch melts.
    #[test]
    fn cane_leaves_and_ice() {
        let (mut s, c) = world();
        let water = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap();
        let (dirt, cane) = (s.d.bid("dirt"), s.d.bid("sugar_cane"));
        s.set(c, 63, c, dirt); s.set(c + 1, 63, c, water); s.set(c, 64, c, cane);
        let leaves = rs::state(&s.d, "oak_leaves", &[("distance", "7"), ("persistent", "false")]);
        s.set(c + 5, 70, c + 5, leaves);
        let (ice, torch) = (s.d.bid("ice"), s.d.bid("torch"));
        s.set(c - 4, 64, c - 4, ice); s.set(c - 4, 64, c - 3, torch);
        s.rt.speed = 2000;
        adv(&mut s, 300);
        assert_eq!((name(&s, [c, 65, c]), name(&s, [c, 66, c]), name(&s, [c, 67, c])), ("sugar_cane".into(), "sugar_cane".into(), "air".into()));
        assert_eq!(name(&s, [c + 5, 70, c + 5]), "air");
        assert_eq!(name(&s, [c - 4, 64, c - 4]), "water");
    }
    /// Kelp grows up through water from its head; grass spreads to lit dirt and dies under stone.
    #[test]
    fn kelp_and_grass() {
        let (mut s, c) = world();
        let water = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap();
        let glass = s.d.bid("glass");
        for y in 64..70 { for x in -1..=1 { for z in -1..=1 { s.set(c + x, y, c + z, if x == 0 && z == 0 { water } else { glass }); } } }
        let kelp = set_int(&s, s.d.bid("kelp"), "age", 0);
        s.set(c, 64, c, kelp);
        let (grass, dirt, stone) = (s.d.bid("grass_block"), s.d.bid("dirt"), s.d.bid("stone"));
        s.set(c + 6, 63, c, grass); s.set(c + 7, 63, c, dirt);
        s.set(c - 6, 63, c, grass); s.set(c - 6, 64, c, stone);
        s.rt.speed = 2000;
        adv(&mut s, 200);
        assert_eq!(name(&s, [c, 64, c]), "kelp_plant");
        assert!(name(&s, [c, 65, c]).starts_with("kelp"));
        assert_eq!(name(&s, [c + 7, 63, c]), "grass_block");
        assert_eq!(name(&s, [c - 6, 63, c]), "dirt");
    }
}
