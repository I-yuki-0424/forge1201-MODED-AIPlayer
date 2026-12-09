//! Unit W5: StructurePiece's block helpers (getWorldX/Y/Z, placeBlock with the orientation's mirror and rotation, getBlock, isInterior,
//! generateBox and its variants, generateUpperHalfSphere, fillColumnDown, createChest with reorient) and the postProcess of the swamp hut
//! (ScatteredFeaturePiece.updateAverageGroundHeight), buried treasure and the ruined portal's netherrack, vines and leaves.
use super::post::Ctx;
use super::tmpl::{mirror, rotate};
use super::{Dir, Piece, Tx, BB, K};
use crate::wg::feature::bs::{bs, Dir as D, S, F_LIQUID};
use crate::wg::feature::region::{Hm, World};
use crate::wg::rand::Rng;

pub fn inside(b: &BB, p: (i32, i32, i32)) -> bool { p.0 >= b[0] && p.0 <= b[3] && p.1 >= b[1] && p.1 <= b[4] && p.2 >= b[2] && p.2 <= b[5] }
/// StructurePiece's coordinate system and writes: its box and orientation (setOrientation's mirror and rotation).
pub struct Sp { pub bb: BB, pub o: Option<Dir>, pub mirror: u8, pub rot: u8 }
impl Sp {
    pub fn new(bb: BB, o: Option<Dir>) -> Sp {
        let (mirror, rot) = match o { Some(Dir::South) => (1, 0), Some(Dir::West) => (1, 1), Some(Dir::East) => (0, 1), _ => (0, 0) };
        Sp { bb, o, mirror, rot }
    }
    pub fn x(&self, i: i32, j: i32) -> i32 { match self.o { Some(Dir::North) | Some(Dir::South) => self.bb[0] + i, Some(Dir::West) => self.bb[3] - j, Some(Dir::East) => self.bb[0] + j, None => i } }
    pub fn y(&self, i: i32) -> i32 { if self.o.is_none() { i } else { i + self.bb[1] } }
    pub fn z(&self, i: i32, j: i32) -> i32 { match self.o { Some(Dir::North) => self.bb[5] - j, Some(Dir::South) => self.bb[2] + j, Some(Dir::West) | Some(Dir::East) => self.bb[2] + i, None => j } }
    pub fn pos(&self, i: i32, j: i32, k: i32) -> (i32, i32, i32) { (self.x(i, k), self.y(j), self.z(i, k)) }
    /// placeBlock with canBeReplaced given by `can`.
    pub fn place_if(&self, w: &mut World, s: S, i: i32, j: i32, k: i32, b: &BB, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
        let p = self.pos(i, j, k);
        if !inside(b, p) || !can(w, p) { return; }
        let s = rotate(mirror(s, self.mirror), self.rot);
        w.set(p, s);
        let fs = w.get(p);                                              // getFluidState(pos) after the write: scheduleTick(pos, type, 0)
        w.schedule_fluid(p, fs);
        if SHAPE_CHECK.contains(&bs().name(s)) { w.mark_post(p); }
    }
    pub fn place(&self, w: &mut World, s: S, i: i32, j: i32, k: i32, b: &BB) { self.place_if(w, s, i, j, k, b, &|_, _| true) }
    pub fn get(&self, w: &World, i: i32, j: i32, k: i32, b: &BB) -> S { let p = self.pos(i, j, k); if inside(b, p) { w.get(p) } else { bs().air } }
    pub fn interior(&self, w: &mut World, i: i32, j: i32, k: i32, b: &BB) -> bool {
        let p = self.pos(i, j + 1, k);
        inside(b, p) && p.1 < w.height(Hm::OceanFloorWg, p.0, p.2)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn gen_box(&self, w: &mut World, b: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, edge: S, fill: S, skip_air: bool, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
        for o in j..=m { for p in i..=l { for q in k..=n {
            if skip_air && bs().air(self.get(w, p, o, q, b)) { continue; }
            let s = if o != j && o != m && p != i && p != l && q != k && q != n { fill } else { edge };
            self.place_if(w, s, p, o, q, b, can);
        } } }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn gen_maybe_box(&self, w: &mut World, b: &BB, r: &mut Rng, f: f32, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, edge: S, fill: S,
                         skip_air: bool, interior: bool, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
        for o in j..=m { for p in i..=l { for q in k..=n {
            if r.next_float() > f { continue; }
            if skip_air && bs().air(self.get(w, p, o, q, b)) { continue; }
            if interior && !self.interior(w, p, o, q, b) { continue; }
            let s = if o != j && o != m && p != i && p != l && q != k && q != n { fill } else { edge };
            self.place_if(w, s, p, o, q, b, can);
        } } }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn maybe_block(&self, w: &mut World, b: &BB, r: &mut Rng, f: f32, i: i32, j: i32, k: i32, s: S, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
        if r.next_float() < f { self.place_if(w, s, i, j, k, b, can); }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn upper_half_sphere(&self, w: &mut World, b: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, s: S, can: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
        let (f, g, h) = ((l - i + 1) as f32, (m - j + 1) as f32, (n - k + 1) as f32);
        let (o, p) = (i as f32 + f / 2.0, k as f32 + h / 2.0);
        for q in j..=m {
            let rr = (q - j) as f32 / g;
            for x in i..=l {
                let t = (x as f32 - o) / (f * 0.5);
                for u in k..=n {
                    let v = (u as f32 - p) / (h * 0.5);
                    if t * t + rr * rr + v * v <= 1.05 { self.place_if(w, s, x, q, u, b, can); }
                }
            }
        }
    }
    pub fn fill_column_down(&self, w: &mut World, s: S, i: i32, j: i32, k: i32, b: &BB) {
        let mut p = self.pos(i, j, k);
        if !inside(b, p) { return; }
        while replaceable_by_structures(w.get(p)) && p.1 > w.min_y() + 1 { w.set(p, s); p.1 -= 1; }
    }
    /// createChest(level, box, random, pos, lootTable, null): a chest turned by reorient, its loot table seed drawn.
    pub fn create_chest_at(w: &mut World, b: &BB, r: &mut Rng, p: (i32, i32, i32), c: &mut Ctx, table: &str) -> bool {
        let bsx = bs();
        if !inside(b, p) || bsx.name(w.get(p)) == "chest" { return false; }
        let s = reorient(w, p, bsx.id("chest"));
        w.set(p, s);
        let seed = r.next_long();
        c.sink.block_entities.push(([p.0, p.1, p.2], crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str(table.into())), ("LootTableSeed", crate::nbt::N::Long(seed))])));
        true
    }
}
/// StructurePiece.SHAPE_CHECK_BLOCKS.
const SHAPE_CHECK: &[&str] = &["nether_brick_fence", "torch", "wall_torch", "oak_fence", "spruce_fence", "dark_oak_fence", "acacia_fence", "birch_fence", "jungle_fence", "ladder", "iron_bars"];
/// StructurePiece.isReplaceableByStructures.
pub fn replaceable_by_structures(s: S) -> bool {
    let b = bs();
    b.air(s) || b.has(s, F_LIQUID) || matches!(b.name(s), "glow_lichen" | "seagrass" | "tall_seagrass")
}
use super::tmpl::solid_render;
/// StructurePiece.reorient.
pub fn reorient(w: &World, p: (i32, i32, i32), s: S) -> S {
    let b = bs();
    let at = |d: D| { let o = d.off(); w.get((p.0 + o.0, p.1 + o.1, p.2 + o.2)) };
    let mut dir: Option<D> = None;
    for d in [D::North, D::East, D::South, D::West] {
        let s2 = at(d);
        if b.name(s2) == "chest" { return s; }
        if solid_render(s2) {
            if dir.is_some() { dir = None; break; }
            dir = Some(d);
        }
    }
    if let Some(d) = dir { return b.set(s, "facing", d.opp().name()); }
    let mut d3 = D::from_name(&b.get(s, "facing").unwrap_or_default()).unwrap_or(D::North);
    if solid_render(at(d3)) { d3 = d3.opp(); }
    if solid_render(at(d3)) { d3 = d3.cw(); }
    if solid_render(at(d3)) { d3 = d3.opp(); }
    b.set(s, "facing", d3.name())
}

pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    match p.id {
        "minecraft:tesh" => swamp_hut(w, p, c),
        "minecraft:btp" => buried_treasure(w, p, r, c),
        "minecraft:tedp" => desert_pyramid(w, p, r, c),
        "minecraft:tejp" => super::jungle::post_process(w, p, r, c),
        _ => {}
    }
}

/// ScatteredFeaturePiece.updateAverageGroundHeight.
fn average_ground(w: &mut World, p: &mut Piece, b: &BB, i: i32) -> bool {
    let K::Scattered { hpos, .. } = &mut p.k else { return false };
    if *hpos >= 0 { return true; }
    let (mut j, mut k) = (0, 0);
    for z in p.bb[2]..=p.bb[5] { for x in p.bb[0]..=p.bb[3] {
        if inside(b, (x, 64, z)) { j += w.height(Hm::MotionBlockingNoLeaves, x, z); k += 1; }
    } }
    if k == 0 { return false; }
    *hpos = j / k;
    let dy = *hpos - p.bb[1] + i;
    p.bb = super::moved(&p.bb, 0, dy, 0);
    true
}

/// SwampHutPiece.postProcess (the witch and the cat are entities: the sink gets them).
fn swamp_hut(w: &mut World, p: &mut Piece, c: &mut Ctx) {
    let b = c.bb;
    if !average_ground(w, p, &b, 0) { return; }
    let sp = Sp::new(p.bb, p.o);
    let x = bs();
    let t = |_: &World, _: (i32, i32, i32)| true;
    let (planks, log, fence) = (x.id("spruce_planks"), x.id("oak_log"), x.id("oak_fence"));
    for (a, bb2, cc, d, e, f) in [(1, 1, 1, 5, 1, 7), (1, 4, 2, 5, 4, 7), (2, 1, 0, 4, 1, 0), (2, 2, 2, 3, 3, 2), (1, 2, 3, 1, 3, 6), (5, 2, 3, 5, 3, 6), (2, 2, 7, 4, 3, 7)] {
        sp.gen_box(w, &b, a, bb2, cc, d, e, f, planks, planks, false, &t);
    }
    for (a, bb2, cc, d, e, f) in [(1, 0, 2, 1, 3, 2), (5, 0, 2, 5, 3, 2), (1, 0, 7, 1, 3, 7), (5, 0, 7, 5, 3, 7)] { sp.gen_box(w, &b, a, bb2, cc, d, e, f, log, log, false, &t); }
    sp.place(w, fence, 2, 3, 2, &b);
    sp.place(w, fence, 3, 3, 7, &b);
    sp.place(w, x.air, 1, 3, 4, &b);
    sp.place(w, x.air, 5, 3, 4, &b);
    sp.place(w, x.air, 5, 3, 5, &b);
    sp.place(w, x.id("potted_red_mushroom"), 1, 3, 5, &b);
    sp.place(w, x.id("crafting_table"), 3, 2, 6, &b);
    sp.place(w, x.id("cauldron"), 4, 2, 6, &b);
    sp.place(w, fence, 1, 2, 1, &b);
    sp.place(w, fence, 5, 2, 1, &b);
    let st = |f: &str| x.set(x.id("spruce_stairs"), "facing", f);
    let (s1, s2, s3, s4) = (st("north"), st("east"), st("west"), st("south"));
    sp.gen_box(w, &b, 0, 4, 1, 6, 4, 1, s1, s1, false, &t);
    sp.gen_box(w, &b, 0, 4, 2, 0, 4, 7, s2, s2, false, &t);
    sp.gen_box(w, &b, 6, 4, 2, 6, 4, 7, s3, s3, false, &t);
    sp.gen_box(w, &b, 0, 4, 8, 6, 4, 8, s4, s4, false, &t);
    sp.place(w, x.set(s1, "shape", "outer_right"), 0, 4, 1, &b);
    sp.place(w, x.set(s1, "shape", "outer_left"), 6, 4, 1, &b);
    sp.place(w, x.set(s4, "shape", "outer_left"), 0, 4, 8, &b);
    sp.place(w, x.set(s4, "shape", "outer_right"), 6, 4, 8, &b);
    for i in [2, 7] { for j in [1, 5] { sp.fill_column_down(w, log, j, -1, i, &b); } }
    if let K::Scattered { flags, .. } = &mut p.k {
        let q = sp.pos(2, 2, 5);
        if *flags & 1 == 0 && inside(&b, q) { *flags |= 1; c.sink.entities.push(("minecraft:witch".into(), [q.0 as f64 + 0.5, q.1 as f64, q.2 as f64 + 0.5], super::tmpl::How::Plain { finalize: true, persist: true, hut: false })); }
        // SwampHutPiece.spawnCat (unit W9): the same cell, setPersistenceRequired, finalizeSpawn (all black in the hut)
        if *flags & 2 == 0 && inside(&b, q) { *flags |= 2; c.sink.entities.push(("minecraft:cat".into(), [q.0 as f64 + 0.5, q.1 as f64, q.2 as f64 + 0.5], super::tmpl::How::Plain { finalize: true, persist: true, hut: true })); }
    }
}

/// BuriedTreasurePieces.BuriedTreasurePiece.postProcess.
fn buried_treasure(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let x = bs();
    let i = w.height(Hm::OceanFloorWg, p.bb[0], p.bb[2]);
    let mut q = (p.bb[0], i, p.bb[2]);
    let liquid = |s: S| s == x.water || s == x.lava;
    let stones: Vec<S> = ["sandstone", "stone", "andesite", "granite", "diorite"].iter().map(|n| x.id(n)).collect();
    while q.1 > w.min_y() {
        let s = w.get(q);
        let s2 = w.get((q.0, q.1 - 1, q.2));
        if stones.contains(&s2) {
            let s3 = if !x.air(s) && !liquid(s) { s } else { x.id("sand") };
            for d in crate::wg::feature::bs::DIRS {
                let o = d.off();
                let p2 = (q.0 + o.0, q.1 + o.1, q.2 + o.2);
                let s4 = w.get(p2);
                if x.air(s4) || liquid(s4) {
                    let s5 = w.get((p2.0, p2.1 - 1, p2.2));
                    if (x.air(s5) || liquid(s5)) && d != D::Up { w.set(p2, s2); } else { w.set(p2, s3); }
                }
            }
            p.bb = [q.0, q.1, q.2, q.0, q.1, q.2];
            let b = c.bb;
            Sp::create_chest_at(w, &b, r, q, c, "minecraft:chests/buried_treasure");
            return;
        }
        q.1 -= 1;
    }
}

/// RuinedPortalPiece.postProcess after the template: spreadNetherrack, addNetherrackDripColumnsBelowPortal, vines and leaves.
pub fn ruined_portal_after(w: &mut World, p: &Piece, r: &mut Rng) {
    let K::Template { x: Tx::Portal { placement, cold, overgrown, vines, .. }, .. } = &p.k else { return };
    let b = bs();
    let bb = p.bb;
    let place = |w: &mut World, r: &mut Rng, q: (i32, i32, i32)| {
        if !*cold && r.next_float() < 0.07 { w.set(q, b.id("magma_block")); } else { w.set(q, b.id("netherrack")); }
    };
    let leaves = |w: &mut World, r: &mut Rng, q: (i32, i32, i32)| {
        if r.next_float() < 0.5 && b.name(w.get(q)) == "netherrack" && b.air(w.get((q.0, q.1 + 1, q.2))) {
            w.set((q.0, q.1 + 1, q.2), b.set_bool(b.id("jungle_leaves"), "persistent", true));
        }
    };
    let drip = |w: &mut World, r: &mut Rng, mut q: (i32, i32, i32)| {
        place(w, r, q);
        let mut i = 8;
        while i > 0 && r.next_float() < 0.5 { q.1 -= 1; i -= 1; place(w, r, q); }
    };
    // spreadNetherrack
    let surface = placement == "on_land_surface" || placement == "on_ocean_floor";
    let c = super::center(&bb);
    let fs = [1.0f32, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2];
    let k = fs.len() as i32;
    let l = ((bb[3] - bb[0] + 1) + (bb[5] - bb[2] + 1)) / 2;
    let m = r.next_int_b(1.max(8 - l / 2));
    let hm = if placement == "on_ocean_floor" { Hm::OceanFloorWg } else { Hm::WorldSurfaceWg };
    for o in c[0] - k..=c[0] + k { for q in c[2] - k..=c[2] + k {
        let rr = 0.max((o - c[0]).abs() + (q - c[2]).abs() + m);
        if rr >= k { continue; }
        if r.next_double() < fs[rr as usize] as f64 {
            let s = w.height(hm, o, q) - 1;
            let t = if surface { s } else { bb[1].min(s) };
            let pos = (o, t, q);
            let st = w.get(pos);
            let ok = !(b.name(st) == "air") && b.name(st) != "obsidian" && !b.tag(st, "minecraft:features_cannot_replace") && (placement == "in_nether" || b.name(st) != "lava");
            if (t - bb[1]).abs() <= 3 && ok {
                place(w, r, pos);
                if *overgrown { leaves(w, r, pos); }
                drip(w, r, (o, t - 1, q));
            }
        }
    } }
    // addNetherrackDripColumnsBelowPortal
    for i in bb[0] + 1..bb[3] { for j in bb[2] + 1..bb[5] {
        if b.name(w.get((i, bb[1], j))) == "netherrack" { drip(w, r, (i, bb[1] - 1, j)); }
    } }
    if *vines || *overgrown {
        for z in bb[2]..=bb[5] { for y in bb[1]..=bb[4] { for x in bb[0]..=bb[3] {
            let q = (x, y, z);
            if *vines {
                let s = w.get(q);
                if !b.air(s) && b.name(s) != "vine" {
                    let d = [D::North, D::East, D::South, D::West][r.next_int_b(4) as usize];
                    let o = d.off();
                    let q2 = (x + o.0, y + o.1, z + o.2);
                    if b.air(w.get(q2)) && crate::wg::feature::tree::coll_face_full(s, d) { w.set(q2, b.set_bool(b.id("vine"), d.opp().name(), true)); }
                }
            }
            if *overgrown { leaves(w, r, q); }
        } } }
    }
}

/// ScatteredFeaturePiece.updateHeightPositionToLowestGroundHeight.
fn lowest_ground(w: &mut World, p: &mut Piece, i: i32) -> bool {
    let K::Scattered { hpos, .. } = &mut p.k else { return false };
    if *hpos >= 0 { return true; }
    let mut j = w.max_y();
    for z in p.bb[2]..=p.bb[5] { for x in p.bb[0]..=p.bb[3] { j = j.min(w.height(Hm::MotionBlockingNoLeaves, x, z)); } }
    *hpos = j;
    let dy = j - p.bb[1] + i;
    p.bb = super::moved(&p.bb, 0, dy, 0);
    true
}

/// DesertPyramidPiece.postProcess (the region random of WorldGenRegion for the cellar and the collapsed roof).
pub fn desert_pyramid(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let b = c.bb;
    let off = -r.next_int_b(3);
    if !lowest_ground(w, p, off) { return; }
    let K::Scattered { w: width, d: depth, flags, .. } = p.k.clone() else { return };
    let sp = Sp::new(p.bb, p.o);
    let x = bs();
    let t = |_: &World, _: (i32, i32, i32)| true;
    let (ss, air, cut, chis, ot, bt) = (x.id("sandstone"), x.air, x.id("cut_sandstone"), x.id("chiseled_sandstone"), x.id("orange_terracotta"), x.id("blue_terracotta"));
    macro_rules! bx { ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $f:expr, $s1:expr, $s2:expr) => { sp.gen_box(w, &b, $a, $b2, $c2, $d, $e, $f, $s1, $s2, false, &t) };
        ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $f:expr, $s1:expr, $s2:expr, skip) => { sp.gen_box(w, &b, $a, $b2, $c2, $d, $e, $f, $s1, $s2, true, &t) }; }
    macro_rules! pb { ($s:expr, $i:expr, $j:expr, $k:expr) => { sp.place(w, $s, $i, $j, $k, &b) }; }
    bx!(0, -4, 0, width - 1, 0, depth - 1, ss, ss);
    for i in 1..=9 { bx!(i, i, i, width - 1 - i, i, depth - 1 - i, ss, ss); bx!(i + 1, i, i + 1, width - 2 - i, i, depth - 2 - i, air, air); }
    for i in 0..width { for j in 0..depth { sp.fill_column_down(w, ss, i, -5, j, &b); } }
    let st = |f: &str| x.set(x.id("sandstone_stairs"), "facing", f);
    let (s1, s2, s3, s4) = (st("north"), st("south"), st("east"), st("west"));
    bx!(0, 0, 0, 4, 9, 4, ss, air); bx!(1, 10, 1, 3, 10, 3, ss, ss);
    pb!(s1, 2, 10, 0); pb!(s2, 2, 10, 4); pb!(s3, 0, 10, 2); pb!(s4, 4, 10, 2);
    bx!(width - 5, 0, 0, width - 1, 9, 4, ss, air); bx!(width - 4, 10, 1, width - 2, 10, 3, ss, ss);
    pb!(s1, width - 3, 10, 0); pb!(s2, width - 3, 10, 4); pb!(s3, width - 5, 10, 2); pb!(s4, width - 1, 10, 2);
    bx!(8, 0, 0, 12, 4, 4, ss, air); bx!(9, 1, 0, 11, 3, 4, air, air);
    for (i, j) in [(9, 1), (9, 2), (9, 3), (10, 3), (11, 3), (11, 2), (11, 1)] { pb!(cut, i, j, 1); }
    bx!(4, 1, 1, 8, 3, 3, ss, air); bx!(4, 1, 2, 8, 2, 2, air, air); bx!(12, 1, 1, 16, 3, 3, ss, air); bx!(12, 1, 2, 16, 2, 2, air, air);
    bx!(5, 4, 5, width - 6, 4, depth - 6, ss, ss); bx!(9, 4, 9, 11, 4, 11, air, air);
    bx!(8, 1, 8, 8, 3, 8, cut, cut); bx!(12, 1, 8, 12, 3, 8, cut, cut); bx!(8, 1, 12, 8, 3, 12, cut, cut); bx!(12, 1, 12, 12, 3, 12, cut, cut);
    bx!(1, 1, 5, 4, 4, 11, ss, ss); bx!(width - 5, 1, 5, width - 2, 4, 11, ss, ss);
    bx!(6, 7, 9, 6, 7, 11, ss, ss); bx!(width - 7, 7, 9, width - 7, 7, 11, ss, ss);
    bx!(5, 5, 9, 5, 7, 11, cut, cut); bx!(width - 6, 5, 9, width - 6, 7, 11, cut, cut);
    pb!(air, 5, 5, 10); pb!(air, 5, 6, 10); pb!(air, 6, 6, 10); pb!(air, width - 6, 5, 10); pb!(air, width - 6, 6, 10); pb!(air, width - 7, 6, 10);
    bx!(2, 4, 4, 2, 6, 4, air, air); bx!(width - 3, 4, 4, width - 3, 6, 4, air, air);
    pb!(s1, 2, 4, 5); pb!(s1, 2, 3, 4); pb!(s1, width - 3, 4, 5); pb!(s1, width - 3, 3, 4);
    bx!(1, 1, 3, 2, 2, 3, ss, ss); bx!(width - 3, 1, 3, width - 2, 2, 3, ss, ss);
    pb!(ss, 1, 1, 2); pb!(ss, width - 2, 1, 2);
    let slab = x.id("sandstone_slab");
    pb!(slab, 1, 2, 2); pb!(slab, width - 2, 2, 2); pb!(s4, 2, 1, 2); pb!(s3, width - 3, 1, 2);
    bx!(4, 3, 5, 4, 3, 17, ss, ss); bx!(width - 5, 3, 5, width - 5, 3, 17, ss, ss);
    bx!(3, 1, 5, 4, 2, 16, air, air); bx!(width - 6, 1, 5, width - 5, 2, 16, air, air);
    for l in (5..=17).step_by(2) { pb!(cut, 4, 1, l); pb!(chis, 4, 2, l); pb!(cut, width - 5, 1, l); pb!(chis, width - 5, 2, l); }
    for (i, k) in [(10, 7), (10, 8), (9, 9), (11, 9), (8, 10), (12, 10), (7, 10), (13, 10), (9, 11), (11, 11), (10, 12), (10, 13)] { pb!(ot, i, 0, k); }
    pb!(bt, 10, 0, 10);
    let mut l = 0;
    while l <= width - 1 {
        for (j, a, bb2, cc) in [(2, cut, ot, cut), (3, cut, ot, cut), (4, ot, chis, ot), (5, cut, ot, cut), (6, ot, chis, ot), (7, ot, ot, ot), (8, cut, cut, cut)] {
            pb!(a, l, j, 1); pb!(bb2, l, j, 2); pb!(cc, l, j, 3);
        }
        l += width - 1;
    }
    let mut l = 2;
    while l <= width - 3 {
        for (j, a, bb2, cc) in [(2, cut, ot, cut), (3, cut, ot, cut), (4, ot, chis, ot), (5, cut, ot, cut), (6, ot, chis, ot), (7, ot, ot, ot), (8, cut, cut, cut)] {
            pb!(a, l - 1, j, 0); pb!(bb2, l, j, 0); pb!(cc, l + 1, j, 0);
        }
        l += width - 3 - 2;
    }
    bx!(8, 4, 0, 12, 6, 0, cut, cut);
    pb!(air, 8, 6, 0); pb!(air, 12, 6, 0); pb!(ot, 9, 5, 0); pb!(chis, 10, 5, 0); pb!(ot, 11, 5, 0);
    bx!(8, -14, 8, 12, -11, 12, cut, cut); bx!(8, -10, 8, 12, -10, 12, chis, chis); bx!(8, -9, 8, 12, -9, 12, cut, cut);
    bx!(8, -8, 8, 12, -1, 12, ss, ss); bx!(9, -11, 9, 11, -1, 11, air, air);
    pb!(x.id("stone_pressure_plate"), 10, -11, 10);
    bx!(9, -13, 9, 11, -13, 11, x.id("tnt"), air);
    pb!(air, 8, -11, 10); pb!(air, 8, -10, 10); pb!(chis, 7, -10, 10); pb!(cut, 7, -11, 10);
    pb!(air, 12, -11, 10); pb!(air, 12, -10, 10); pb!(chis, 13, -10, 10); pb!(cut, 13, -11, 10);
    pb!(air, 10, -11, 8); pb!(air, 10, -10, 8); pb!(chis, 10, -10, 7); pb!(cut, 10, -11, 7);
    pb!(air, 10, -11, 12); pb!(air, 10, -10, 12); pb!(chis, 10, -10, 13); pb!(cut, 10, -11, 13);
    let mut fl = flags;
    // Direction.Plane.HORIZONTAL (north, east, south, west) with get2DDataValue (south 0, west 1, north 2, east 3)
    for (dx, dz, bit) in [(0, -1, 2), (1, 0, 3), (0, 1, 0), (-1, 0, 1)] {
        if fl & (1 << bit) == 0 {
            let q = sp.pos(10 + dx * 2, -11, 10 + dz * 2);
            if Sp::create_chest_at(w, &b, r, q, c, "minecraft:chests/desert_pyramid") { fl |= 1 << bit; }
        }
    }
    if let K::Scattered { flags, .. } = &mut p.k { *flags = fl; }
    // addCellar: the stairs (WorldGenRegion's random), the room, the sand box, the collapsed roof
    let mut rr = w.wg.rs.random.from_hash_of("minecraft:worldgen_region_random").fork_positional().at(b[0], 0, b[2]);
    let (i, j, k) = (16, -4, 13);
    let ccw = rotate(x.id("sandstone_stairs"), 3);
    pb!(ccw, 13, -1, 17); pb!(ccw, 14, -2, 17); pb!(ccw, 15, -3, 17);
    let sand = x.id("sand");
    let bl = rr.next_bool();
    for q in [i - 4, i - 3, i - 2, i - 1, i] { pb!(sand, q, j + 4, k + 4); }
    pb!(sand, i - 2, j + 3, k + 4); pb!(if bl { sand } else { ss }, i - 1, j + 3, k + 4); pb!(if !bl { sand } else { ss }, i, j + 3, k + 4);
    pb!(sand, i - 1, j + 2, k + 4); pb!(ss, i, j + 2, k + 4); pb!(sand, i, j + 1, k + 4);
    for (y, s) in [(j + 1, cut), (j + 2, chis)] {
        bx!(i - 3, y, k - 3, i - 3, y, k + 2, s, s, skip); bx!(i + 3, y, k - 3, i + 3, y, k + 2, s, s, skip);
        bx!(i - 3, y, k - 3, i + 3, y, k - 2, s, s, skip); bx!(i - 3, y, k + 3, i + 3, y, k + 3, s, s, skip);
    }
    bx!(i - 3, -1, k - 3, i - 3, -1, k + 2, cut, cut, skip); bx!(i + 3, -1, k - 3, i + 3, -1, k + 2, cut, cut, skip);
    bx!(i - 3, -1, k - 3, i + 3, -1, k - 2, cut, cut, skip); bx!(i - 3, -1, k + 3, i + 3, -1, k + 3, cut, cut, skip);
    // placeSandBox: positions only (afterPlace places them)
    for n in i - 2..=i + 2 { for o in k - 2..=k + 2 { if rr.next_float() < 0.33 { pb!(ss, n, j + 4, o); } else { pb!(sand, n, j + 4, o); } } }
    pb!(bt, i, j, k);
    for (a, cc) in [(i + 1, k - 1), (i + 1, k + 1), (i - 1, k - 1), (i - 1, k + 1), (i + 2, k), (i - 2, k), (i, k + 2), (i, k - 2), (i + 3, k)] { pb!(ot, a, j, cc); }
    pb!(cut, i + 4, j + 1, k); pb!(chis, i + 4, j + 2, k);
    pb!(ot, i - 3, j, k); pb!(cut, i - 4, j + 1, k); pb!(chis, i - 4, j + 2, k);
    pb!(ot, i, j, k + 3); pb!(ot, i, j, k - 3);
    pb!(cut, i, j + 1, k - 4); pb!(chis, i, -2, k - 4);
}
/// DesertPyramidPiece's suspicious sand candidates (placeSand calls, in order) and its collapsed roof position.
fn pyramid_sand(p: &Piece, seed: i64) -> (Vec<(i32, i32, i32)>, (i32, i32, i32)) {
    let sp = Sp::new(p.bb, p.o);
    let (i, j, k) = (16, -4, 13);
    let mut v = vec![];
    for o in j + 1..=j + 3 { for x in i - 2..=i + 2 { for z in k - 2..=k + 2 { v.push(sp.pos(x, o, z)); } } }
    for (a, y, c) in [(i + 3, j + 1, k), (i + 3, j + 2, k), (i - 3, j + 1, k), (i - 3, j + 2, k), (i, j + 1, k + 3), (i, j + 2, k + 3), (i, j + 1, k - 3), (i, j + 2, k - 3)] { v.push(sp.pos(a, y, c)); }
    let q = sp.pos(i - 2, j + 4, k - 2);
    let mut r = Rng::legacy(seed).fork_positional().at(q.0, q.1, q.2);
    let o = r.next_int_b((i + 2) - (i - 2) + 1) + (i - 2);
    let pp = r.next_int_b((k + 2) - (k - 2) + 1) + (k - 2);
    (v, (sp.x(o, pp), sp.y(j + 4), sp.z(o, pp)))
}
/// DesertPyramidStructure.afterPlace.
pub fn desert_after(w: &mut World, pieces: &[Piece], b: &BB) {
    let x = bs();
    let seed = w.wg.rs.seed;
    let mut set: Vec<(i32, i32, i32)> = vec![];
    for p in pieces.iter().filter(|p| p.id == "minecraft:tedp") {
        let (v, roof) = pyramid_sand(p, seed);
        set.extend(v);
        if inside(b, roof) { w.set(roof, x.id("suspicious_sand")); }
    }
    // SortedArraySet by Vec3i.compareTo: y, then z, then x
    set.sort_by_key(|q| (q.1, q.2, q.0));
    set.dedup();
    let all = super::encapsulate(pieces.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
    let c = super::center(&all);
    let mut r = Rng::legacy(seed).fork_positional().at(c[0], c[1], c[2]);
    crate::wg::feature::place::shuffle(&mut set, &mut r);
    let mut i = (set.len() as i32).min(5 + r.next_int_b(3));
    for q in set {
        if i > 0 { i -= 1; if inside(b, q) { w.set(q, x.id("suspicious_sand")); } } else if inside(b, q) { w.set(q, x.id("sand")); }
    }
}
