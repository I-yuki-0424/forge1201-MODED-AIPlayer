//! Unit W5: StructurePiece's block helpers (getWorldX/Y/Z, placeBlock with the orientation's mirror and rotation, getBlock, isInterior,
//! generateBox and its variants, generateUpperHalfSphere, fillColumnDown, createChest with reorient) and the postProcess of the swamp hut
//! (ScatteredFeaturePiece.updateAverageGroundHeight), buried treasure and the ruined portal's netherrack, vines and leaves.
use super::post::Ctx;
use super::tmpl::{mirror, rotate};
use super::{Dir, Piece, Tx, BB, K};
use crate::wg::feature::bs::{bs, Dir as D, S, F_LIQUID, F_SOLID_RENDER};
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
fn solid_render(s: S) -> bool { bs().has(s, F_SOLID_RENDER) }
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
        // UNIT W5 (not ported): DesertPyramidPiece and JungleTemplePiece (unit-W5.md)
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
        if *flags & 1 == 0 && inside(&b, q) { *flags |= 1; c.sink.entities.push(("minecraft:witch".into(), [q.0 as f64 + 0.5, q.1 as f64, q.2 as f64 + 0.5])); }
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
                    if b.air(w.get(q2)) && b.sturdy(s, d) { w.set(q2, b.set_bool(b.id("vine"), d.opp().name(), true)); }
                }
            }
            if *overgrown { leaves(w, r, q); }
        } } }
    }
}
