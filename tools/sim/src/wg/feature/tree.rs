//! Unit W3b (TASK-20261203-089, docs/proposed/fabric-engine/unit-W3b.md): TreeFeature of 1.21.1 with every TrunkPlacer (straight, forking,
//! giant, mega_jungle, dark_oak, fancy, bending, upwards_branching, cherry), FoliagePlacer (blob, spruce, pine, acacia, bush, fancy,
//! jungle (MegaJungleFoliagePlacer), mega_pine, dark_oak, random_spread, cherry), the mangrove root placer with AboveRootPlacement, every
//! TreeDecorator (beehive, cocoa, trunk_vine, leave_vine, alter_ground, attached_to_leaves), FeatureSize (two_layers, three_layers), and the
//! end of TreeFeature.place: updateLeaves (the leaves' distance by the bucket queue over java.util.HashSets) and
//! StructureTemplate.updateShapeAtEdge (BlockState.updateShape of the blocks around the tree).
use super::bs::{bs, rel, reln, Dir, S, DIRS, F_LEAVES, HORIZ};
use super::features::hash_order;
use super::place::{blocks_of, holds, shuffle, IntP, Prov, P};
use super::region::World;
use crate::json::J;
use crate::wg::rand::Rng;
use std::collections::HashSet;

// ---------------------------------------------------------------- java.util.HashSet<BlockPos>

fn jhash(p: &P) -> u32 {
    // Vec3i.hashCode (y + z * 31) * 31 + x, spread by HashMap.hash
    let k = (p.1.wrapping_add(p.2.wrapping_mul(31))).wrapping_mul(31).wrapping_add(p.0) as u32;
    k ^ (k >> 16)
}
/// A java.util.HashSet<BlockPos> that is only added to: insertion order kept, iterated in the set's order (`hash_order`).
#[derive(Default, Clone, Debug)]
pub struct PSet { v: Vec<P>, s: HashSet<P> }
impl PSet {
    pub fn add(&mut self, p: P) { if self.s.insert(p) { self.v.push(p); } }
    pub fn has(&self, p: P) -> bool { self.s.contains(&p) }
    pub fn is_empty(&self) -> bool { self.v.is_empty() }
    pub fn len(&self) -> usize { self.v.len() }
    /// The HashSet's iteration order.
    pub fn order(&self) -> Vec<P> { hash_order(self.v.clone()) }
    pub fn raw(&self) -> &[P] { &self.v }
}
/// A java.util.HashSet<BlockPos> with iterator().next() + remove(): the table grows by doubling when the size passes 0.75 of it and never
/// shrinks; iteration runs by bucket, inside a bucket in insertion order.
#[derive(Clone, Debug)]
pub struct JSet { cap: usize, items: Vec<(P, u64)>, seq: u64 }
impl Default for JSet { fn default() -> JSet { JSet { cap: 16, items: vec![], seq: 0 } } }
impl JSet {
    pub fn add(&mut self, p: P) {
        if self.items.iter().any(|e| e.0 == p) { return; }
        self.items.push((p, self.seq));
        self.seq += 1;
        if self.items.len() > self.cap * 3 / 4 { self.cap *= 2; }
    }
    pub fn is_empty(&self) -> bool { self.items.is_empty() }
    /// iterator().next() then iterator.remove().
    pub fn pop_first(&mut self) -> Option<P> {
        let m = self.cap - 1;
        let i = (0..self.items.len()).min_by_key(|&i| ((jhash(&self.items[i].0) as usize) & m, self.items[i].1))?;
        Some(self.items.remove(i).0)
    }
}

// ---------------------------------------------------------------- configuration

#[derive(Debug)]
pub enum TK {
    Straight, Forking, Giant, MegaJungle, DarkOak, Fancy,
    Bending { min_leaves: i32, bend: IntP },
    Upwards { steps: IntP, prob: f32, len: IntP, through: Vec<S> },
    Cherry { count: IntP, hlen: IntP, start: (i32, i32), end: IntP },
}
#[derive(Debug)]
pub struct Trunk { pub kind: TK, pub base: i32, pub ra: i32, pub rb: i32 }
#[derive(Debug)]
pub enum FK {
    Blob(i32), Bush(i32), Fancy(i32), Spruce(IntP), Pine(IntP), Acacia, Jungle(i32), MegaPine(IntP), DarkOak, Spread(IntP, i32),
    Cherry { h: IntP, wide: f32, corner: f32, hang: f32, ext: f32 },
}
#[derive(Debug)]
pub struct Foliage { pub kind: FK, pub radius: IntP, pub offset: IntP }
#[derive(Debug)]
pub struct Roots {
    pub offset_y: IntP, pub prov: Prov, pub above: Option<(f32, Prov)>,
    pub through: Vec<S>, pub muddy_in: Vec<S>, pub muddy: Prov, pub width: i32, pub length: i32, pub skew: f32,
}
#[derive(Debug)]
pub enum Size { Two { limit: i32, lower: i32, upper: i32, clip: Option<i32> }, Three { limit: i32, ulimit: i32, lower: i32, middle: i32, upper: i32, clip: Option<i32> } }
#[derive(Debug)]
pub enum Deco {
    Beehive(f32), Cocoa(f32), TrunkVine, LeaveVine(f32), AlterGround(Prov),
    Attached { prob: f32, xz: i32, y: i32, prov: Prov, empty: i32, dirs: Vec<Dir> },
}
#[derive(Debug)]
pub struct TreeCfg {
    pub trunk: Prov, pub dirt: Prov, pub foliage: Prov, pub tp: Trunk, pub fp: Foliage, pub roots: Option<Roots>, pub size: Size,
    pub decorators: Vec<Deco>, pub ignore_vines: bool, pub force_dirt: bool,
}
fn gi(j: &J, k: &str, d: i32) -> i32 { if j.get(k).is_null() { d } else { j.get(k).i() as i32 } }
fn gf(j: &J, k: &str) -> f32 { j.get(k).f() as f32 }
fn ip(j: &J, k: &str) -> IntP { IntP::parse(j.get(k)) }
impl TreeCfg {
    pub fn parse(j: &J) -> TreeCfg {
        let t = j.get("trunk_placer");
        let kind = match t.get("type").s() {
            "minecraft:forking_trunk_placer" => TK::Forking,
            "minecraft:giant_trunk_placer" => TK::Giant,
            "minecraft:mega_jungle_trunk_placer" => TK::MegaJungle,
            "minecraft:dark_oak_trunk_placer" => TK::DarkOak,
            "minecraft:fancy_trunk_placer" => TK::Fancy,
            "minecraft:bending_trunk_placer" => TK::Bending { min_leaves: gi(t, "min_height_for_leaves", 1), bend: ip(t, "bend_length") },
            "minecraft:upwards_branching_trunk_placer" => TK::Upwards { steps: ip(t, "extra_branch_steps"), prob: gf(t, "place_branch_per_log_probability"),
                len: ip(t, "extra_branch_length"), through: blocks_of(t.get("can_grow_through")) },
            "minecraft:cherry_trunk_placer" => {
                let s = t.get("branch_start_offset_from_top");
                TK::Cherry { count: ip(t, "branch_count"), hlen: ip(t, "branch_horizontal_length"),
                    start: (s.get("min_inclusive").i() as i32, s.get("max_inclusive").i() as i32), end: ip(t, "branch_end_offset_from_top") }
            }
            _ => TK::Straight,
        };
        let tp = Trunk { kind, base: gi(t, "base_height", 0), ra: gi(t, "height_rand_a", 0), rb: gi(t, "height_rand_b", 0) };
        let f = j.get("foliage_placer");
        let fk = match f.get("type").s() {
            "minecraft:bush_foliage_placer" => FK::Bush(gi(f, "height", 0)),
            "minecraft:fancy_foliage_placer" => FK::Fancy(gi(f, "height", 0)),
            "minecraft:spruce_foliage_placer" => FK::Spruce(ip(f, "trunk_height")),
            "minecraft:pine_foliage_placer" => FK::Pine(ip(f, "height")),
            "minecraft:acacia_foliage_placer" => FK::Acacia,
            "minecraft:jungle_foliage_placer" => FK::Jungle(gi(f, "height", 0)),
            "minecraft:mega_pine_foliage_placer" => FK::MegaPine(ip(f, "crown_height")),
            "minecraft:dark_oak_foliage_placer" => FK::DarkOak,
            "minecraft:random_spread_foliage_placer" => FK::Spread(ip(f, "foliage_height"), gi(f, "leaf_placement_attempts", 0)),
            "minecraft:cherry_foliage_placer" => FK::Cherry { h: ip(f, "height"), wide: gf(f, "wide_bottom_layer_hole_chance"), corner: gf(f, "corner_hole_chance"),
                hang: gf(f, "hanging_leaves_chance"), ext: gf(f, "hanging_leaves_extension_chance") },
            _ => FK::Blob(gi(f, "height", 0)),
        };
        let fp = Foliage { kind: fk, radius: ip(f, "radius"), offset: ip(f, "offset") };
        let rp = j.get("root_placer");
        let roots = if rp.is_null() { None } else {
            let a = rp.get("above_root_placement");
            let m = rp.get("mangrove_root_placement");
            Some(Roots { offset_y: ip(rp, "trunk_offset_y"), prov: Prov::parse(rp.get("root_provider")),
                above: if a.is_null() { None } else { Some((gf(a, "above_root_placement_chance"), Prov::parse(a.get("above_root_provider")))) },
                through: blocks_of(m.get("can_grow_through")), muddy_in: blocks_of(m.get("muddy_roots_in")), muddy: Prov::parse(m.get("muddy_roots_provider")),
                width: gi(m, "max_root_width", 0), length: gi(m, "max_root_length", 0), skew: gf(m, "random_skew_chance") })
        };
        let s = j.get("minimum_size");
        let clip = if s.get("min_clipped_height").is_null() { None } else { Some(s.get("min_clipped_height").i() as i32) };
        let size = if s.get("type").s() == "minecraft:three_layers_feature_size" {
            Size::Three { limit: gi(s, "limit", 1), ulimit: gi(s, "upper_limit", 1), lower: gi(s, "lower_size", 0), middle: gi(s, "middle_size", 1), upper: gi(s, "upper_size", 1), clip }
        } else { Size::Two { limit: gi(s, "limit", 1), lower: gi(s, "lower_size", 0), upper: gi(s, "upper_size", 1), clip } };
        let decorators = j.get("decorators").arr().iter().map(|d| match d.get("type").s() {
            "minecraft:beehive" => Deco::Beehive(gf(d, "probability")),
            "minecraft:cocoa" => Deco::Cocoa(gf(d, "probability")),
            "minecraft:leave_vine" => Deco::LeaveVine(gf(d, "probability")),
            "minecraft:alter_ground" => Deco::AlterGround(Prov::parse(d.get("provider"))),
            "minecraft:attached_to_leaves" => Deco::Attached { prob: gf(d, "probability"), xz: gi(d, "exclusion_radius_xz", 0), y: gi(d, "exclusion_radius_y", 0),
                prov: Prov::parse(d.get("block_provider")), empty: gi(d, "required_empty_blocks", 1),
                dirs: d.get("directions").arr().iter().filter_map(|e| Dir::from_name(e.s())).collect() },
            _ => Deco::TrunkVine,
        }).collect();
        TreeCfg { trunk: Prov::parse(j.get("trunk_provider")), dirt: Prov::parse(j.get("dirt_provider")), foliage: Prov::parse(j.get("foliage_provider")),
            tp, fp, roots, size, decorators, ignore_vines: j.get("ignore_vines").b(), force_dirt: j.get("force_dirt").b() }
    }
}
impl Size {
    fn at(&self, i: i32, j: i32) -> i32 {
        match *self {
            Size::Two { limit, lower, upper, .. } => if j < limit { lower } else { upper },
            Size::Three { limit, ulimit, lower, middle, upper, .. } => if j < limit { lower } else if j >= i - ulimit { upper } else { middle },
        }
    }
    fn clip(&self) -> Option<i32> { match *self { Size::Two { clip, .. } | Size::Three { clip, .. } => clip } }
}

// ---------------------------------------------------------------- helpers

/// TreeFeature.validTreePos: air or #replaceable_by_trees.
pub fn valid_tree_pos(w: &World, p: P) -> bool { let s = w.get(p); let b = bs(); b.air(s) || b.tag(s, "minecraft:replaceable_by_trees") }
fn air_or_leaves(w: &World, p: P) -> bool { let s = w.get(p); let b = bs(); b.air(s) || b.tag(s, "minecraft:leaves") }
fn is_vine(w: &World, p: P) -> bool { bs().name(w.get(p)) == "vine" }
fn add(p: P, x: i32, y: i32, z: i32) -> P { (p.0 + x, p.1 + y, p.2 + z) }
fn manhattan(a: P, b: P) -> i32 { (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs() }
/// Direction.Plane.HORIZONTAL.getRandomDirection.
fn random_horizontal(r: &mut Rng) -> Dir { HORIZ[r.next_int_b(4) as usize] }
fn positive(d: Dir) -> bool { matches!(d, Dir::Up | Dir::South | Dir::East) }

/// The four position sets of TreeFeature.place: roots (set), trunk incl. the dirt under it (set2), foliage (set3), decorations (set4).
#[derive(Default)]
pub struct Sets { pub roots: PSet, pub logs: PSet, pub leaves: PSet, pub deco: PSet }

struct T<'a> { c: &'a TreeCfg }
impl<'a> T<'a> {
    /// TrunkPlacer.validTreePos (UpwardsBranchingTrunkPlacer adds can_grow_through).
    fn valid(&self, w: &World, p: P) -> bool {
        if valid_tree_pos(w, p) { return true; }
        match &self.c.tp.kind { TK::Upwards { through, .. } => holds(through, w.get(p)), _ => false }
    }
    fn is_free(&self, w: &World, p: P) -> bool { self.valid(w, p) || bs().tag(w.get(p), "minecraft:logs") }
    fn place_log(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P, axis: Option<&str>) -> bool {
        if !self.valid(w, p) { return false; }
        let mut st = self.c.trunk.get(w, r, p);
        if let Some(a) = axis { st = bs().set(st, "axis", a); }
        s.logs.add(p);
        w.set(p, st);
        true
    }
    fn place_log_if_free(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P) { if self.is_free(w, p) { self.place_log(w, r, s, p, None); } }
    /// TrunkPlacer.setDirtAt (through the trunk's setter).
    fn set_dirt(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P) {
        let b = bs();
        let st = w.get(p);
        let dirt = b.tag(st, "minecraft:dirt") && b.name(st) != "grass_block" && b.name(st) != "mycelium";
        if self.c.force_dirt || !dirt {
            let d = self.c.dirt.get(w, r, p);
            s.logs.add(p);
            w.set(p, d);
        }
    }
    fn height(&self, r: &mut Rng) -> i32 { let t = &self.c.tp; t.base + r.next_int_b(t.ra + 1) + r.next_int_b(t.rb + 1) }

    // ------------------------------------------------------------ trunk placers

    fn place_trunk(&self, w: &mut World, r: &mut Rng, s: &mut Sets, i: i32, p: P) -> Vec<Att> {
        match &self.c.tp.kind {
            TK::Straight => {
                self.set_dirt(w, r, s, add(p, 0, -1, 0));
                for j in 0..i { self.place_log(w, r, s, add(p, 0, j, 0), None); }
                vec![Att { pos: add(p, 0, i, 0), ro: 0, dbl: false }]
            }
            TK::Forking => {
                self.set_dirt(w, r, s, add(p, 0, -1, 0));
                let mut list = vec![];
                let d = random_horizontal(r);
                let j = i - r.next_int_b(4) - 1;
                let mut k = 3 - r.next_int_b(3);
                let (mut l, mut m) = (p.0, p.2);
                let mut opt = None;
                for n in 0..i {
                    let o = p.1 + n;
                    if n >= j && k > 0 { l += d.off().0; m += d.off().2; k -= 1; }
                    if self.place_log(w, r, s, (l, o, m), None) { opt = Some(o + 1); }
                }
                if let Some(y) = opt { list.push(Att { pos: (l, y, m), ro: 1, dbl: false }); }
                l = p.0; m = p.2;
                let d2 = random_horizontal(r);
                if d2 != d {
                    let ox = j - r.next_int_b(2) - 1;
                    let mut q = 1 + r.next_int_b(3);
                    opt = None;
                    let mut n = ox;
                    while n < i && q > 0 {
                        if n >= 1 {
                            let y = p.1 + n;
                            l += d2.off().0; m += d2.off().2;
                            if self.place_log(w, r, s, (l, y, m), None) { opt = Some(y + 1); }
                        }
                        n += 1;
                        q -= 1;
                    }
                    if let Some(y) = opt { list.push(Att { pos: (l, y, m), ro: 0, dbl: false }); }
                }
                list
            }
            TK::Giant => self.giant(w, r, s, i, p),
            TK::MegaJungle => {
                let mut list = self.giant(w, r, s, i, p);
                let mut j = i - 2 - r.next_int_b(4);
                while j > i / 2 {
                    let f = r.next_float() * std::f32::consts::PI * 2.0;
                    let (mut k, mut l) = (0, 0);
                    for m in 0..5 {
                        k = (1.5f32 + crate::jrand::mth_cos(f) * m as f32) as i32;
                        l = (1.5f32 + crate::jrand::mth_sin(f) * m as f32) as i32;
                        self.place_log(w, r, s, add(p, k, j - 3 + m / 2, l), None);
                    }
                    list.push(Att { pos: add(p, k, j, l), ro: -2, dbl: false });
                    j -= 2 + r.next_int_b(4);
                }
                list
            }
            TK::DarkOak => {
                let mut list = vec![];
                let b2 = add(p, 0, -1, 0);
                self.set_dirt(w, r, s, b2);
                self.set_dirt(w, r, s, add(b2, 1, 0, 0));
                self.set_dirt(w, r, s, add(b2, 0, 0, 1));
                self.set_dirt(w, r, s, add(b2, 1, 0, 1));
                let d = random_horizontal(r);
                let j = i - r.next_int_b(4);
                let mut k = 2 - r.next_int_b(3);
                let (l, m, n) = p;
                let (mut o, mut pp) = (l, n);
                let q = m + i - 1;
                for rr in 0..i {
                    if rr >= j && k > 0 { o += d.off().0; pp += d.off().2; k -= 1; }
                    let b3 = (o, m + rr, pp);
                    if air_or_leaves(w, b3) {
                        self.place_log(w, r, s, b3, None);
                        self.place_log(w, r, s, add(b3, 1, 0, 0), None);
                        self.place_log(w, r, s, add(b3, 0, 0, 1), None);
                        self.place_log(w, r, s, add(b3, 1, 0, 1), None);
                    }
                }
                list.push(Att { pos: (o, q, pp), ro: 0, dbl: true });
                for rr in -1..=2 { for ss in -1..=2 {
                    if (rr < 0 || rr > 1 || ss < 0 || ss > 1) && r.next_int_b(3) <= 0 {
                        let t = r.next_int_b(3) + 2;
                        for u in 0..t { self.place_log(w, r, s, (l + rr, q - u - 1, n + ss), None); }
                        list.push(Att { pos: (o + rr, q, pp + ss), ro: 0, dbl: false });
                    }
                } }
                list
            }
            TK::Fancy => self.fancy(w, r, s, i, p),
            TK::Bending { min_leaves, bend } => {
                let d = random_horizontal(r);
                let j = i - 1;
                let mut q = p;
                self.set_dirt(w, r, s, add(q, 0, -1, 0));
                let mut list = vec![];
                for k in 0..=j {
                    if k + 1 >= j + r.next_int_b(2) { q = rel(q, d); }
                    if valid_tree_pos(w, q) { self.place_log(w, r, s, q, None); }
                    if k >= *min_leaves { list.push(Att { pos: q, ro: 0, dbl: false }); }
                    q = rel(q, Dir::Up);
                }
                let k = bend.sample(r);
                for _ in 0..=k {
                    if valid_tree_pos(w, q) { self.place_log(w, r, s, q, None); }
                    list.push(Att { pos: q, ro: 0, dbl: false });
                    q = rel(q, d);
                }
                list
            }
            TK::Upwards { steps, prob, len, .. } => {
                let mut list = vec![];
                for j in 0..i {
                    let k = p.1 + j;
                    let q = (p.0, k, p.2);
                    if self.place_log(w, r, s, q, None) && j < i - 1 && r.next_float() < *prob {
                        let d = random_horizontal(r);
                        let l = len.sample(r);
                        let m = 0.max(l - len.sample(r) - 1);
                        let n = steps.sample(r);
                        self.branch(w, r, s, i, &mut list, q, k, d, m, n);
                    }
                    if j == i - 1 { list.push(Att { pos: (p.0, k + 1, p.2), ro: 0, dbl: false }); }
                }
                list
            }
            TK::Cherry { count, hlen, start, end } => {
                self.set_dirt(w, r, s, add(p, 0, -1, 0));
                let j = 0.max(i - 1 + IntP::U(start.0, start.1).sample(r));
                let mut k = 0.max(i - 1 + IntP::U(start.0, start.1 - 1).sample(r));
                if k >= j { k += 1; }
                let l = count.sample(r);
                let (bl, bl2) = (l == 3, l >= 2);
                let m = if bl { i } else if bl2 { j.max(k) + 1 } else { j + 1 };
                for n in 0..m { self.place_log(w, r, s, add(p, 0, n, 0), None); }
                let mut list = vec![];
                if bl { list.push(Att { pos: add(p, 0, m, 0), ro: 0, dbl: false }); }
                let d = random_horizontal(r);
                list.push(self.cherry_branch(w, r, s, i, p, d, j, j < m - 1, hlen, end));
                if bl2 { list.push(self.cherry_branch(w, r, s, i, p, d.opp(), k, k < m - 1, hlen, end)); }
                list
            }
        }
    }
    fn giant(&self, w: &mut World, r: &mut Rng, s: &mut Sets, i: i32, p: P) -> Vec<Att> {
        let b2 = add(p, 0, -1, 0);
        self.set_dirt(w, r, s, b2);
        self.set_dirt(w, r, s, add(b2, 1, 0, 0));
        self.set_dirt(w, r, s, add(b2, 0, 0, 1));
        self.set_dirt(w, r, s, add(b2, 1, 0, 1));
        for j in 0..i {
            self.place_log_if_free(w, r, s, add(p, 0, j, 0));
            if j < i - 1 {
                self.place_log_if_free(w, r, s, add(p, 1, j, 0));
                self.place_log_if_free(w, r, s, add(p, 1, j, 1));
                self.place_log_if_free(w, r, s, add(p, 0, j, 1));
            }
        }
        vec![Att { pos: add(p, 0, i, 0), ro: 0, dbl: true }]
    }
    #[allow(clippy::too_many_arguments)]
    fn branch(&self, w: &mut World, r: &mut Rng, s: &mut Sets, i: i32, list: &mut Vec<Att>, q0: P, j: i32, d: Dir, k: i32, mut l: i32) {
        let mut m = j + k;
        let (mut n, mut o) = (q0.0, q0.2);
        let mut p = k;
        while p < i && l > 0 {
            if p >= 1 {
                let q = j + p;
                n += d.off().0; o += d.off().2;
                m = q;
                if self.place_log(w, r, s, (n, q, o), None) { m = q + 1; }
                list.push(Att { pos: (n, q, o), ro: 0, dbl: false });
            }
            p += 1;
            l -= 1;
        }
        if m - j > 1 {
            list.push(Att { pos: (n, m, o), ro: 0, dbl: false });
            list.push(Att { pos: (n, m - 2, o), ro: 0, dbl: false });
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn cherry_branch(&self, w: &mut World, r: &mut Rng, s: &mut Sets, i: i32, p: P, d: Dir, j: i32, bl: bool, hlen: &IntP, end: &IntP) -> Att {
        let mut q = add(p, 0, j, 0);
        let k = i - 1 + end.sample(r);
        let bl2 = bl || k < j;
        let l = hlen.sample(r) + if bl2 { 1 } else { 0 };
        let b2 = add(reln(p, d, l), 0, k, 0);
        let m = if bl2 { 2 } else { 1 };
        let ax = d.axis();
        for _ in 0..m { q = rel(q, d); self.place_log(w, r, s, q, Some(ax)); }
        let d2 = if b2.1 > q.1 { Dir::Up } else { Dir::Down };
        loop {
            let o = manhattan(q, b2);
            if o == 0 { return Att { pos: add(b2, 0, 1, 0), ro: 0, dbl: false }; }
            let f = (b2.1 - q.1).abs() as f32 / o as f32;
            let bl3 = r.next_float() < f;
            q = rel(q, if bl3 { d2 } else { d });
            self.place_log(w, r, s, q, if bl3 { None } else { Some(ax) });
        }
    }
    fn fancy(&self, w: &mut World, r: &mut Rng, s: &mut Sets, i: i32, p: P) -> Vec<Att> {
        let k = i + 2;
        let l = (k as f64 * 0.618).floor() as i32;
        self.set_dirt(w, r, s, add(p, 0, -1, 0));
        let m = 1.min((1.382 + (1.0 * k as f64 / 13.0).powf(2.0)).floor() as i32);
        let n = p.1 + l;
        let mut o = k - 5;
        // (attachment position, branch base)
        let mut list: Vec<(P, i32)> = vec![(add(p, 0, o, 0), n)];
        while o >= 0 {
            let f = Self::tree_shape(k, o);
            if !(f < 0.0) {
                for _ in 0..m {
                    let g = 1.0 * f as f64 * (r.next_float() as f64 + 0.328);
                    let h = (r.next_float() * 2.0f32) as f64 * std::f64::consts::PI;
                    let q = g * h.sin() + 0.5;
                    let rr = g * h.cos() + 0.5;
                    let b2 = add(p, q.floor() as i32, o - 1, rr.floor() as i32);
                    let b3 = add(b2, 0, 5, 0);
                    if self.limb(w, r, s, b2, b3, false) {
                        let (ss, t) = (p.0 - b2.0, p.2 - b2.2);
                        let u = b2.1 as f64 - ((ss * ss + t * t) as f64).sqrt() * 0.381;
                        let v = if u > n as f64 { n } else { u as i32 };
                        let b4 = (p.0, v, p.2);
                        if self.limb(w, r, s, b4, b2, false) { list.push((b2, b4.1)); }
                    }
                }
            }
            o -= 1;
        }
        self.limb(w, r, s, p, add(p, 0, l, 0), true);
        for &(a, base) in &list {
            let b2 = (p.0, base, p.2);
            if b2 != a && (base - p.1) as f64 >= k as f64 * 0.2 { self.limb(w, r, s, b2, a, true); }
        }
        list.into_iter().filter(|&(_, base)| (base - p.1) as f64 >= k as f64 * 0.2).map(|(a, _)| Att { pos: a, ro: 0, dbl: false }).collect()
    }
    /// FancyTrunkPlacer.treeShape.
fn tree_shape(i: i32, j: i32) -> f32 {
    if (j as f32) < i as f32 * 0.3f32 { return -1.0; }
    let f = i as f32 / 2.0f32;
    let g = f - j as f32;
    let mut h = (f * f - g * g).sqrt();
    if g == 0.0 { h = f; } else if g.abs() >= f { return 0.0; }
    h * 0.5f32
}
/// FancyTrunkPlacer.makeLimb.
    fn limb(&self, w: &mut World, r: &mut Rng, s: &mut Sets, a: P, b: P, place: bool) -> bool {
        if !place && a == b { return true; }
        let d = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let i = d.0.abs().max(d.1.abs().max(d.2.abs()));
        let (f, g, h) = (d.0 as f32 / i as f32, d.1 as f32 / i as f32, d.2 as f32 / i as f32);
        for j in 0..=i {
            let q = add(a, (0.5f32 + j as f32 * f).floor() as i32, (0.5f32 + j as f32 * g).floor() as i32, (0.5f32 + j as f32 * h).floor() as i32);
            if place {
                // getLogAxis
                let (ax, az) = ((q.0 - a.0).abs(), (q.2 - a.2).abs());
                let mx = ax.max(az);
                let axis = if mx > 0 { if ax == mx { "x" } else { "z" } } else { "y" };
                self.place_log(w, r, s, q, Some(axis));
            } else if !self.is_free(w, q) { return false; }
        }
        true
    }

    // ------------------------------------------------------------ foliage placers

    fn foliage_height(&self, r: &mut Rng, i: i32) -> i32 {
        match &self.c.fp.kind {
            FK::Blob(h) | FK::Bush(h) | FK::Fancy(h) | FK::Jungle(h) => *h,
            FK::Spruce(t) => 4.max(i - t.sample(r)),
            FK::Pine(h) | FK::MegaPine(h) | FK::Spread(h, _) | FK::Cherry { h, .. } => h.sample(r),
            FK::Acacia => 0,
            FK::DarkOak => 4,
        }
    }
    fn foliage_radius(&self, r: &mut Rng, i: i32) -> i32 {
        let v = self.c.fp.radius.sample(r);
        if matches!(self.c.fp.kind, FK::Pine(_)) { v + r.next_int_b((i + 1).max(1)) } else { v }
    }
    fn skip(&self, r: &mut Rng, i: i32, j: i32, k: i32, l: i32, bl: bool) -> bool {
        match &self.c.fp.kind {
            FK::Blob(_) => i == l && k == l && (r.next_int_b(2) == 0 || j == 0),
            FK::Bush(_) => i == l && k == l && r.next_int_b(2) == 0,
            FK::Fancy(_) => { let (a, c) = (i as f32 + 0.5f32, k as f32 + 0.5f32); a * a + c * c > (l * l) as f32 }
            FK::Spruce(_) | FK::Pine(_) => i == l && k == l && l > 0,
            FK::Acacia => if j == 0 { (i > 1 || k > 1) && i != 0 && k != 0 } else { i == l && k == l && l > 0 },
            FK::Jungle(_) | FK::MegaPine(_) => if i + k >= 7 { true } else { i * i + k * k > l * l },
            FK::DarkOak => if j == -1 && !bl { i == l && k == l } else if j == 1 { i + k > l * 2 - 2 } else { false },
            FK::Spread(..) => false,
            FK::Cherry { wide, corner, .. } => {
                if j == -1 && (i == l || k == l) && r.next_float() < *wide { return true; }
                let bl2 = i == l && k == l;
                if l > 2 { bl2 || (i + k > l * 2 - 2 && r.next_float() < *corner) } else { bl2 && r.next_float() < *corner }
            }
        }
    }
    fn skip_signed(&self, r: &mut Rng, i: i32, j: i32, k: i32, l: i32, bl: bool) -> bool {
        if matches!(self.c.fp.kind, FK::DarkOak) && !(j != 0 || !bl || (i != -l && i < l) || (k != -l && k < l)) { return true; }
        let (m, n) = if bl { (i.abs().min((i - 1).abs()), k.abs().min((k - 1).abs())) } else { (i.abs(), k.abs()) };
        self.skip(r, m, j, n, l, bl)
    }
    /// FoliagePlacer.tryPlaceLeaf.
    fn leaf(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P) -> bool {
        if !valid_tree_pos(w, p) { return false; }
        let b = bs();
        let mut st = self.c.foliage.get(w, r, p);
        if b.has_prop(st, "waterlogged") { let f = w.get(p); st = b.set_bool(st, "waterlogged", b.water(f) && b.source(f)); }
        s.leaves.add(p);
        w.set(p, st);
        true
    }
    #[allow(clippy::too_many_arguments)]
    fn row(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P, i: i32, j: i32, bl: bool) {
        let k = if bl { 1 } else { 0 };
        for l in -i..=i + k { for m in -i..=i + k {
            if !self.skip_signed(r, l, j, m, i, bl) { self.leaf(w, r, s, add(p, l, j, m)); }
        } }
    }
    #[allow(clippy::too_many_arguments)]
    fn row_hanging(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P, i: i32, j: i32, bl: bool, f: f32, g: f32) {
        self.row(w, r, s, p, i, j, bl);
        let k = if bl { 1 } else { 0 };
        let b2 = add(p, 0, -1, 0);
        for d in HORIZ {
            let d2 = d.cw();
            let l = if positive(d2) { i + k } else { i };
            let mut q = reln(reln(add(p, 0, j - 1, 0), d2, l), d, -i);
            let mut m = -i;
            while m < i + k {
                let bl2 = s.leaves.has(add(q, 0, 1, 0));
                if bl2 && self.extension(w, r, s, f, b2, q) { self.extension(w, r, s, g, b2, add(q, 0, -1, 0)); }
                m += 1;
                q = rel(q, d);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn extension(&self, w: &mut World, r: &mut Rng, s: &mut Sets, f: f32, b: P, q: P) -> bool {
        if manhattan(q, b) >= 7 { return false; }
        if r.next_float() > f { false } else { self.leaf(w, r, s, q) }
    }
    #[allow(clippy::too_many_arguments)]
    fn create_foliage(&self, w: &mut World, r: &mut Rng, s: &mut Sets, _i: i32, a: &Att, j: i32, k: i32) {
        let l = self.c.fp.offset.sample(r);
        let (pos, ro, dbl) = (a.pos, a.ro, a.dbl);
        match &self.c.fp.kind {
            FK::Blob(_) => { let mut m = l; while m >= l - j { let n = (k + ro - 1 - m / 2).max(0); self.row(w, r, s, pos, n, m, dbl); m -= 1; } }
            FK::Bush(_) => { let mut m = l; while m >= l - j { let n = k + ro - 1 - m; self.row(w, r, s, pos, n, m, dbl); m -= 1; } }
            FK::Fancy(_) => { let mut m = l; while m >= l - j { let n = k + if m != l && m != l - j { 1 } else { 0 }; self.row(w, r, s, pos, n, m, dbl); m -= 1; } }
            FK::Spruce(_) => {
                let mut m = r.next_int_b(2);
                let (mut n, mut o) = (1, 0);
                let mut p = l;
                while p >= -j {
                    self.row(w, r, s, pos, m, p, dbl);
                    if m >= n { m = o; o = 1; n = (n + 1).min(k + ro); } else { m += 1; }
                    p -= 1;
                }
            }
            FK::Pine(_) => {
                let mut m = 0;
                let mut n = l;
                while n >= l - j {
                    self.row(w, r, s, pos, m, n, dbl);
                    if m >= 1 && n == l - j + 1 { m -= 1; } else if m < k + ro { m += 1; }
                    n -= 1;
                }
            }
            FK::Acacia => {
                let b = add(pos, 0, l, 0);
                self.row(w, r, s, b, k + ro, -1 - j, dbl);
                self.row(w, r, s, b, k - 1, -j, dbl);
                self.row(w, r, s, b, k + ro - 1, 0, dbl);
            }
            FK::Jungle(_) => {
                let m = if dbl { j } else { 1 + r.next_int_b(2) };
                let mut n = l;
                while n >= l - m { let o = k + ro + 1 - n; self.row(w, r, s, pos, o, n, dbl); n -= 1; }
            }
            FK::MegaPine(_) => {
                let mut m = 0;
                for n in pos.1 - j + l..=pos.1 + l {
                    let o = pos.1 - n;
                    let p = k + ro + (o as f32 / j as f32 * 3.5f32).floor() as i32;
                    let q = if o > 0 && p == m && (n & 1) == 0 { p + 1 } else { p };
                    self.row(w, r, s, (pos.0, n, pos.2), q, 0, dbl);
                    m = p;
                }
            }
            FK::DarkOak => {
                let b = add(pos, 0, l, 0);
                if dbl {
                    self.row(w, r, s, b, k + 2, -1, dbl);
                    self.row(w, r, s, b, k + 3, 0, dbl);
                    self.row(w, r, s, b, k + 2, 1, dbl);
                    if r.next_bool() { self.row(w, r, s, b, k, 2, dbl); }
                } else {
                    self.row(w, r, s, b, k + 2, -1, dbl);
                    self.row(w, r, s, b, k + 1, 0, dbl);
                }
            }
            FK::Spread(_, n) => {
                for _ in 0..*n {
                    let dx = r.next_int_b(k) - r.next_int_b(k);
                    let dy = r.next_int_b(j) - r.next_int_b(j);
                    let dz = r.next_int_b(k) - r.next_int_b(k);
                    self.leaf(w, r, s, add(pos, dx, dy, dz));
                }
            }
            FK::Cherry { hang, ext, .. } => {
                let b = add(pos, 0, l, 0);
                let m = k + ro - 1;
                self.row(w, r, s, b, m - 2, j - 3, dbl);
                self.row(w, r, s, b, m - 1, j - 4, dbl);
                let mut n = j - 5;
                while n >= 0 { self.row(w, r, s, b, m, n, dbl); n -= 1; }
                self.row_hanging(w, r, s, b, m, -1, dbl, *hang, *ext);
                self.row_hanging(w, r, s, b, m - 1, -2, dbl, *hang, *ext);
            }
        }
    }

    // ------------------------------------------------------------ roots

    fn root_ok(&self, rt: &Roots, w: &World, p: P) -> bool { valid_tree_pos(w, p) || holds(&rt.through, w.get(p)) }
    fn wl(&self, w: &World, p: P, st: S) -> S { let b = bs(); if b.has_prop(st, "waterlogged") { b.set_bool(st, "waterlogged", b.water(w.get(p))) } else { st } }
    #[allow(clippy::too_many_arguments)]
    fn simulate(&self, rt: &Roots, w: &World, r: &mut Rng, p: P, d: Dir, p2: P, list: &mut Vec<P>, i: i32) -> bool {
        let j = rt.length;
        if i == j || list.len() as i32 > j { return false; }
        // potentialRootPositions
        let b3 = add(p, 0, -1, 0);
        let b4 = rel(p, d);
        let ii = manhattan(p, p2);
        let jj = rt.width;
        let cands = if ii > jj - 3 && ii <= jj {
            if r.next_float() < rt.skew { vec![b3, add(b4, 0, -1, 0)] } else { vec![b3] }
        } else if ii > jj { vec![b3] } else if r.next_float() < rt.skew { vec![b3] } else if r.next_bool() { vec![b4] } else { vec![b3] };
        for q in cands {
            if self.root_ok(rt, w, q) {
                list.push(q);
                if !self.simulate(rt, w, r, q, d, p2, list, i + 1) { return false; }
            }
        }
        true
    }
    fn place_roots(&self, rt: &Roots, w: &mut World, r: &mut Rng, s: &mut Sets, p: P, p2: P) -> bool {
        let mut list = vec![];
        let mut q = p;
        while q.1 < p2.1 { if !self.root_ok(rt, w, q) { return false; } q.1 += 1; }
        list.push(add(p2, 0, -1, 0));
        for d in HORIZ {
            let b3 = rel(p2, d);
            let mut l2 = vec![];
            if !self.simulate(rt, w, r, b3, d, p2, &mut l2, 0) { return false; }
            list.extend(l2);
            list.push(rel(p2, d));
        }
        for q in list {
            if holds(&rt.muddy_in, w.get(q)) {
                let st = rt.muddy.get(w, r, q);
                let st = self.wl(w, q, st);
                s.roots.add(q);
                w.set(q, st);
            } else if self.root_ok(rt, w, q) {
                let st = rt.prov.get(w, r, q);
                let st = self.wl(w, q, st);
                s.roots.add(q);
                w.set(q, st);
                if let Some((chance, prov)) = &rt.above {
                    let q2 = add(q, 0, 1, 0);
                    if r.next_float() < *chance && bs().air(w.get(q2)) {
                        let st = prov.get(w, r, q2);
                        let st = self.wl(w, q2, st);
                        s.roots.add(q2);
                        w.set(q2, st);
                    }
                }
            }
        }
        true
    }

    // ------------------------------------------------------------ TreeFeature

    fn max_free(&self, w: &World, i: i32, p: P) -> i32 {
        for j in 0..=i + 1 {
            let k = self.c.size.at(i, j);
            for l in -k..=k { for m in -k..=k {
                let q = add(p, l, j, m);
                if !self.is_free(w, q) || (!self.c.ignore_vines && is_vine(w, q)) { return j - 2; }
            } }
        }
        i
    }
    fn do_place(&self, w: &mut World, r: &mut Rng, s: &mut Sets, p: P) -> bool {
        let i = self.height(r);
        let j = self.foliage_height(r, i);
        let k = i - j;
        let l = self.foliage_radius(r, k);
        let p2 = match &self.c.roots { Some(rt) => add(p, 0, rt.offset_y.sample(r), 0), None => p };
        let m = p.1.min(p2.1);
        let n = p.1.max(p2.1) + i + 1;
        if m < w.min_y() + 1 || n > w.max_y() { return false; }
        let o = self.max_free(w, i, p2);
        if !(o >= i || self.c.size.clip().is_some_and(|c| o >= c)) { return false; }
        if let Some(rt) = &self.c.roots { if !self.place_roots(rt, w, r, s, p, p2) { return false; } }
        let list = self.place_trunk(w, r, s, o, p2);
        for a in &list { self.create_foliage(w, r, s, o, a, j, l); }
        true
    }
}
/// FoliagePlacer.FoliageAttachment.
#[derive(Clone, Copy, Debug)]
pub struct Att { pub pos: P, pub ro: i32, pub dbl: bool }

fn sorted_y(v: Vec<P>) -> Vec<P> { let mut v = v; v.sort_by_key(|p| p.1); v }

/// TreeFeature.place.
pub fn place_tree(c: &TreeCfg, w: &mut World, r: &mut Rng, p: P) -> bool {
    let t = T { c };
    let mut s = Sets::default();
    let bl = t.do_place(w, r, &mut s, p);
    if !bl || (s.logs.is_empty() && s.leaves.is_empty()) { return false; }
    if !c.decorators.is_empty() {
        let (logs, leaves, roots) = (sorted_y(s.logs.order()), sorted_y(s.leaves.order()), sorted_y(s.roots.order()));
        for d in &c.decorators { decorate(d, w, r, &mut s.deco, &logs, &leaves, &roots); }
    }
    let all: Vec<P> = s.roots.raw().iter().chain(s.logs.raw()).chain(s.leaves.raw()).chain(s.deco.raw()).copied().collect();
    let Some(bb) = bbox(&all) else { return false };
    let shape = update_leaves(w, bb, &s.logs, &s.deco, &s.roots);
    update_shape_at_edge(w, &shape, bb);
    true
}
pub type BBox = (P, P);
pub fn bbox(v: &[P]) -> Option<BBox> {
    let f = v.first()?;
    let (mut lo, mut hi) = (*f, *f);
    for p in v { lo = (lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2)); hi = (hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2)); }
    Some((lo, hi))
}
fn inside(bb: BBox, p: P) -> bool { p.0 >= bb.0 .0 && p.0 <= bb.1 .0 && p.1 >= bb.0 .1 && p.1 <= bb.1 .1 && p.2 >= bb.0 .2 && p.2 <= bb.1 .2 }

/// BitSetDiscreteVoxelShape over a bounding box.
pub struct Shape { pub bb: BBox, pub n: (i32, i32, i32), pub bits: Vec<bool> }
impl Shape {
    pub fn new(bb: BBox) -> Shape { let n = (bb.1 .0 - bb.0 .0 + 1, bb.1 .1 - bb.0 .1 + 1, bb.1 .2 - bb.0 .2 + 1); Shape { bb, n, bits: vec![false; (n.0 * n.1 * n.2) as usize] } }
    fn ix(&self, x: i32, y: i32, z: i32) -> usize { ((x * self.n.1 + y) * self.n.2 + z) as usize }
    pub fn fill(&mut self, p: P) { let i = self.ix(p.0 - self.bb.0 .0, p.1 - self.bb.0 .1, p.2 - self.bb.0 .2); self.bits[i] = true; }
    pub fn full_rel(&self, x: i32, y: i32, z: i32) -> bool {
        x >= 0 && y >= 0 && z >= 0 && x < self.n.0 && y < self.n.1 && z < self.n.2 && self.bits[self.ix(x, y, z)]
    }
}

/// LeavesBlock.getOptionalDistanceAt.
fn opt_distance(s: S) -> Option<i32> {
    let b = bs();
    if b.tag(s, "minecraft:logs") { return Some(0); }
    if b.has(s, F_LEAVES) { return b.get(s, "distance").and_then(|v| v.parse().ok()); }
    None
}
/// TreeFeature.updateLeaves(level, box, trunk, decorations, roots).
fn update_leaves(w: &mut World, bb: BBox, trunk: &PSet, deco: &PSet, roots: &PSet) -> Shape {
    let b = bs();
    let mut sh = Shape::new(bb);
    for &p in deco.raw().iter().chain(roots.raw()) { if inside(bb, p) { sh.fill(p); } }
    let mut list: Vec<JSet> = (0..7).map(|_| JSet::default()).collect();
    for p in trunk.order() { list[0].add(p); }
    let mut k = 0usize;
    loop {
        while k >= 7 || !list[k].is_empty() {
            if k >= 7 { return sh; }
            let Some(p2) = list[k].pop_first() else { break };
            if inside(bb, p2) {
                if k != 0 { let s = w.get(p2); w.set(p2, b.set_int(s, "distance", k as i32)); }
                sh.fill(p2);
                for d in DIRS {
                    let q = rel(p2, d);
                    if inside(bb, q) && !sh.full_rel(q.0 - bb.0 .0, q.1 - bb.0 .1, q.2 - bb.0 .2) {
                        if let Some(od) = opt_distance(w.get(q)) {
                            let o = (od as usize).min(k + 1);
                            if o < 7 { list[o].add(q); k = k.min(o); }
                        }
                    }
                }
            }
        }
        k += 1;
    }
}

/// StructureTemplate.updateShapeAtEdge(level, 3, shape, box min): every face between a filled voxel and one that is not, in
/// DiscreteVoxelShape.forAllFaces order (the Z faces, then Y, then X).
pub fn update_shape_at_edge(w: &mut World, sh: &Shape, bb: BBox) {
    let n = sh.n;
    let full = |a: usize, l: i32, m: i32, q: i32| -> bool {
        match a { 0 => sh.full_rel(l, m, q), 1 => sh.full_rel(m, q, l), _ => sh.full_rel(q, l, m) }
    };
    // (axis of the run, the sizes of (l, m, run), negative and positive direction); voxel (x, y, z) from (l, m, run)
    let passes: [(usize, (i32, i32, i32), Dir, Dir); 3] = [(0, (n.0, n.1, n.2), Dir::North, Dir::South), (1, (n.2, n.0, n.1), Dir::Down, Dir::Up), (2, (n.1, n.2, n.0), Dir::West, Dir::East)];
    for (a, (si, sj, sk), dn, dp) in passes {
        let pos = |l: i32, m: i32, q: i32| -> P {
            let (x, y, z) = match a { 0 => (l, m, q), 1 => (m, q, l), _ => (q, l, m) };
            (bb.0 .0 + x, bb.0 .1 + y, bb.0 .2 + z)
        };
        for l in 0..si { for m in 0..sj {
            let mut bl = false;
            for q in 0..=sk {
                let bl2 = q != sk && full(a, l, m, q);
                if !bl && bl2 { face(w, pos(l, m, q), dn); }
                if bl && !bl2 { face(w, pos(l, m, q - 1), dp); }
                bl = bl2;
            }
        } }
    }
}
fn face(w: &mut World, p: P, d: Dir) {
    let p2 = rel(p, d);
    let s = w.get(p);
    let s2 = w.get(p2);
    let s3 = update_shape(w, s, d, s2, p, p2);
    if s3 != s { w.set(p, s3); }
    let s4 = update_shape(w, s2, d.opp(), s3, p2, p);
    if s4 != s2 { w.set(p2, s4); }
}

/// MultifaceBlock.canAttachTo: the support shape's or the collision shape's face is full.
pub fn can_attach_to(s: S, d: Dir) -> bool { bs().sturdy(s, d.opp()) || coll_face_full(s, d.opp()) }
/// Block.isFaceFull(collisionShape, face): one box covering the whole face (the shapes met here are single boxes there).
pub fn coll_face_full(s: S, face: Dir) -> bool {
    let b = bs();
    let blk = b.d.block(s);
    if blk.coll == crate::data::NO_SHAPE { return false; }
    b.d.shapes.get(blk.coll as usize).map_or(false, |l| l.iter().any(|c| {
        let cover = |a: usize| c[a] <= 0.0 && c[a + 3] >= 1.0;
        match face {
            Dir::Down => c[1] <= 0.0 && cover(0) && cover(2), Dir::Up => c[4] >= 1.0 && cover(0) && cover(2),
            Dir::North => c[2] <= 0.0 && cover(0) && cover(1), Dir::South => c[5] >= 1.0 && cover(0) && cover(1),
            Dir::West => c[0] <= 0.0 && cover(1) && cover(2), Dir::East => c[3] >= 1.0 && cover(1) && cover(2),
        }
    }))
}

/// BlockState.updateShape for the blocks met around trees and huge plants during generation (others keep their state; leaves, sugar cane,
/// cactus and fluids only schedule ticks there).
pub fn update_shape(w: &World, s: S, d: Dir, ns: S, p: P, _np: P) -> S {
    let b = bs();
    let name = b.name(s);
    match name {
        "grass_block" | "podzol" | "mycelium" => {
            if d == Dir::Up { b.set_bool(s, "snowy", b.tag(ns, "minecraft:snow")) } else { s }
        }
        "vine" => {
            if d == Dir::Down { return s; }
            let s3 = vine_updated(w, s, p);
            if !["up", "north", "east", "south", "west"].iter().any(|f| b.get(s3, f).as_deref() == Some("true")) { b.air } else { s3 }
        }
        "cocoa" => {
            let f = b.get(s, "facing").and_then(|v| Dir::from_name(&v));
            if Some(d) == f && !b.tag(w.get(rel(p, d)), "minecraft:jungle_logs") { b.air } else { s }
        }
        "glow_lichen" | "sculk_vein" => {
            if !DIRS.iter().any(|f| b.get(s, f.name()).as_deref() == Some("true")) { return b.air; }
            if b.get(s, d.name()).as_deref() == Some("true") && !can_attach_to(ns, d) {
                let t = b.set_bool(s, d.name(), false);
                if !DIRS.iter().any(|f| b.get(t, f.name()).as_deref() == Some("true")) { b.air } else { t }
            } else { s }
        }
        "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" | "tall_seagrass" | "small_dripleaf" => {
            let lower = b.get(s, "half").as_deref() == Some("lower");
            let ax_y = !d.horizontal();
            if !ax_y || lower != (d == Dir::Up) || (b.is(ns, s) && b.get(ns, "half") != b.get(s, "half")) {
                if lower && d == Dir::Down && !super::survive::can_survive(w, s, p) { return b.air; }
                if name == "small_dripleaf" { return s; }
                if !super::survive::can_survive(w, s, p) { b.air } else { s }
            } else { b.air }
        }
        "moss_carpet" => if b.air(w.get(rel(p, Dir::Down))) { b.air } else { s },
        _ => {
            if is_bush_like(name) && !super::survive::can_survive(w, s, p) { b.air } else { s }
        }
    }
}
/// The blocks whose updateShape is BushBlock's (!canSurvive -> air).
fn is_bush_like(n: &str) -> bool {
    matches!(n, "short_grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip"
        | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "torchflower" | "sweet_berry_bush" | "pink_petals" | "wither_rose"
        | "dead_bush" | "brown_mushroom" | "red_mushroom" | "crimson_roots" | "warped_roots" | "nether_sprouts" | "crimson_fungus" | "warped_fungus"
        | "azalea" | "flowering_azalea" | "mangrove_propagule" | "seagrass" | "lily_pad")
        || n.ends_with("_sapling")
}
/// VineBlock.getUpdatedState.
fn vine_updated(w: &World, s: S, p: P) -> S {
    let b = bs();
    let mut s = s;
    let up = add(p, 0, 1, 0);
    if b.get(s, "up").as_deref() == Some("true") { s = b.set_bool(s, "up", can_attach_to(w.get(up), Dir::Down)); }
    for d in HORIZ {
        if b.get(s, d.name()).as_deref() != Some("true") { continue; }
        let mut bl = can_attach_to(w.get(rel(p, d)), d);
        if !bl {
            let a = w.get(up);
            bl = b.name(a) == "vine" && b.get(a, d.name()).as_deref() == Some("true");
        }
        s = b.set_bool(s, d.name(), bl);
    }
    s
}

// ---------------------------------------------------------------- decorators

#[allow(clippy::too_many_arguments)]
fn decorate(d: &Deco, w: &mut World, r: &mut Rng, deco: &mut PSet, logs: &[P], leaves: &[P], roots: &[P]) {
    let b = bs();
    let mut put = |w: &mut World, p: P, s: S| -> bool { deco.add(p); w.set(p, s) };
    let vine = |dir: Dir| b.set_bool(b.id("vine"), dir.name(), true);
    match d {
        Deco::Beehive(prob) => {
            if r.next_float() >= *prob { return; }
            let (Some(l0), Some(ll)) = (logs.first(), logs.last()) else { return };
            let i = match leaves.first() { Some(f) => (f.1 - 1).max(l0.1 + 1), None => (l0.1 + 1 + r.next_int_b(3)).min(ll.1) };
            // SPAWN_DIRECTIONS: the horizontal directions without north
            let list3: Vec<P> = logs.iter().filter(|p| p.1 == i).flat_map(|&p| [Dir::East, Dir::South, Dir::West].map(|dd| rel(p, dd))).collect();
            // Collections.shuffle(list3) draws from java.util.Collections' own unseeded Random: which side vanilla takes is not reproducible;
            // the list's own order is taken here
            if let Some(&q) = list3.iter().find(|&&q| b.air(w.get(q)) && b.air(w.get(rel(q, Dir::South)))) {
                let nest = b.set(b.id("bee_nest"), "facing", "south");
                if put(w, q, nest) {
                    // the bee nest's block entity: 2 + nextInt(2) occupants with nextInt(599) ticks in the hive
                    let n = 2 + r.next_int_b(2);
                    for _ in 0..n { r.next_int_b(599); }
                }
            }
        }
        Deco::Cocoa(prob) => {
            if r.next_float() >= *prob { return; }
            let Some(l0) = logs.first() else { return };
            let i = l0.1;
            for &p in logs.iter().filter(|p| p.1 - i <= 2) {
                for dir in HORIZ {
                    if r.next_float() <= 0.25 {
                        let d2 = dir.opp();
                        let q = (p.0 + d2.off().0, p.1, p.2 + d2.off().2);
                        if b.air(w.get(q)) {
                            let age = r.next_int_b(3);
                            put(w, q, b.set(b.set_int(b.id("cocoa"), "age", age), "facing", dir.name()));
                        }
                    }
                }
            }
        }
        Deco::TrunkVine => {
            for &p in logs {
                for (dd, f) in [(Dir::West, Dir::East), (Dir::East, Dir::West), (Dir::North, Dir::South), (Dir::South, Dir::North)] {
                    if r.next_int_b(3) > 0 { let q = rel(p, dd); if b.air(w.get(q)) { put(w, q, vine(f)); } }
                }
            }
        }
        Deco::LeaveVine(prob) => {
            for &p in leaves {
                for (dd, f) in [(Dir::West, Dir::East), (Dir::East, Dir::West), (Dir::North, Dir::South), (Dir::South, Dir::North)] {
                    if r.next_float() < *prob {
                        let q = rel(p, dd);
                        if b.air(w.get(q)) {
                            put(w, q, vine(f));
                            let mut i = 4;
                            let mut v = add(q, 0, -1, 0);
                            while b.air(w.get(v)) && i > 0 { put(w, v, vine(f)); v = add(v, 0, -1, 0); i -= 1; }
                        }
                    }
                }
            }
        }
        Deco::AlterGround(prov) => {
            let list: Vec<P> = if roots.is_empty() { logs.to_vec() }
                else if !logs.is_empty() && roots[0].1 == logs[0].1 { logs.iter().chain(roots).copied().collect() } else { roots.to_vec() };
            let Some(f) = list.first() else { return };
            let i = f.1;
            for &p in list.iter().filter(|p| p.1 == i) {
                for c in [add(p, -1, 0, -1), add(p, 2, 0, -1), add(p, -1, 0, 2), add(p, 2, 0, 2)] { circle(prov, w, r, &mut put, c); }
                for _ in 0..5 {
                    let j = r.next_int_b(64);
                    let (k, l) = (j % 8, j / 8);
                    if k == 0 || k == 7 || l == 0 || l == 7 { circle(prov, w, r, &mut put, add(p, -3 + k, 0, -3 + l)); }
                }
            }
        }
        Deco::Attached { prob, xz, y, prov, empty, dirs } => {
            let mut set: HashSet<P> = HashSet::new();
            let mut l = leaves.to_vec();
            shuffle(&mut l, r);
            for p in l {
                let dir = dirs[r.next_int_b(dirs.len() as i32) as usize];
                let p2 = rel(p, dir);
                if !set.contains(&p2) && r.next_float() < *prob && (1..=*empty).all(|i| b.air(w.get(reln(p, dir, i)))) {
                    for xx in p2.0 - xz..=p2.0 + xz { for yy in p2.1 - y..=p2.1 + y { for zz in p2.2 - xz..=p2.2 + xz { set.insert((xx, yy, zz)); } } }
                    let st = prov.get(w, r, p2);
                    put(w, p2, st);
                }
            }
        }
    }
}
fn circle(prov: &Prov, w: &mut World, r: &mut Rng, put: &mut dyn FnMut(&mut World, P, S) -> bool, p: P) {
    let b = bs();
    for i in -2i32..=2 { for j in -2i32..=2 {
        if i.abs() == 2 && j.abs() == 2 { continue; }
        let c = add(p, i, 0, j);
        let mut k = 2;
        while k >= -3 {
            let q = add(c, 0, k, 0);
            if b.tag(w.get(q), "minecraft:dirt") { let st = prov.get(w, r, c); put(w, q, st); break; }
            if !b.air(w.get(q)) && k < 0 { break; }
            k -= 1;
        }
    } }
}
