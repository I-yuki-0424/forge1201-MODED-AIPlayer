//! JigsawStructure.findGenerationPoint and JigsawPlacement (addPieces, the Placer with its SequencedPriorityIterator, the free-space shapes,
//! the expansion hack, terrain-matching heights, junctions), StructureTemplatePool (weights, fallback, getRandomTemplate, shuffled
//! templates, max size), the pool element types (single, legacy single, list, feature, empty: jigsaw blocks shuffled then sorted by selection
//! priority, boxes, projection, ground level delta), JigsawBlock.canAttach, and the pool aliases (direct, random, random_group) of
//! PoolAliasLookup. Templates and pools come from data/wgs-1.21.1.json (jigsaw blocks per template in StructureTemplate's order).
use super::simple::{template_box, template_size, transform};
use super::{data, Ctx, Hm, Piece, Stub, BB, K};
use crate::json::J;
use crate::wg::rand::Rng;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// A Direction (all six).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum D6 { Down, Up, North, South, West, East }
impl D6 {
    fn parse(s: &str) -> D6 { match s { "down" => D6::Down, "up" => D6::Up, "north" => D6::North, "south" => D6::South, "west" => D6::West, _ => D6::East } }
    fn step(self) -> [i32; 3] { match self { D6::Down => [0, -1, 0], D6::Up => [0, 1, 0], D6::North => [0, 0, -1], D6::South => [0, 0, 1], D6::West => [-1, 0, 0], D6::East => [1, 0, 0] } }
    fn opposite(self) -> D6 { match self { D6::Down => D6::Up, D6::Up => D6::Down, D6::North => D6::South, D6::South => D6::North, D6::West => D6::East, D6::East => D6::West } }
    fn cw(self) -> D6 { match self { D6::North => D6::East, D6::East => D6::South, D6::South => D6::West, D6::West => D6::North, d => d } }
    /// Rotation.rotate (by ordinal: NONE, CLOCKWISE_90, CLOCKWISE_180, COUNTERCLOCKWISE_90).
    fn rotate(self, r: u8) -> D6 { match r { 1 => self.cw(), 2 => self.cw().cw(), 3 => self.cw().cw().cw(), _ => self } }
}

/// A jigsaw block as filterBlocks returns it (position placed, orientation rotated) with its block entity's fields.
#[derive(Clone, Debug)]
pub struct Jb { pub pos: [i32; 3], pub front: D6, pub top: D6, pub name: String, pub target: String, pub pool: String, pub rollable: bool, pub placement: i32, pub selection: i32 }

/// A pool element.
#[derive(Clone, Debug, PartialEq)]
pub enum El { Empty, Single { legacy: bool, loc: String, rigid: bool, procs: String }, Feature { feature: String, rigid: bool }, List { els: Vec<El>, rigid: bool } }
impl El {
    fn from_json(j: &J, proj: Option<bool>) -> El {
        let rigid = proj.unwrap_or(j.at(2).s() == "rigid");
        match j.at(0).s() {
            "empty" => El::Empty,
            "list" => El::List { els: j.at(1).arr().iter().map(|e| El::from_json(e, Some(rigid))).collect(), rigid },
            "feature" => El::Feature { feature: j.at(1).s().to_string(), rigid },
            // processors: a processor list id (gen_wgs.py names inline lists "<pool>#<n>")
            t => El::Single { legacy: t == "legacy", loc: j.at(1).s().to_string(), rigid, procs: j.at(3).s().to_string() },
        }
    }
    pub fn rigid(&self) -> bool { match self { El::Empty => false, El::Single { rigid, .. } | El::Feature { rigid, .. } | El::List { rigid, .. } => *rigid } }
    /// The element's toString as the oracle prints it (the feature and list forms only up to their first bracket).
    pub fn describe(&self) -> String {
        match self {
            El::Empty => "Empty".into(),
            El::Single { legacy, loc, .. } => format!("{}Single[Left[{loc}]]", if *legacy { "Legacy" } else { "" }),
            El::Feature { .. } => "Feature".into(),
            El::List { .. } => "List".into(),
        }
    }
    /// getShuffledJigsawBlocks.
    pub fn jigsaws(&self, pos: [i32; 3], rot: u8, r: &mut Rng) -> Vec<Jb> {
        match self {
            El::Empty => vec![],
            El::List { els, .. } => els.first().map_or(vec![], |e| e.jigsaws(pos, rot, r)),
            El::Feature { .. } => vec![Jb { pos, front: D6::Down, top: D6::South, name: "minecraft:bottom".into(), target: "minecraft:empty".into(),
                pool: "minecraft:empty".into(), rollable: true, placement: 0, selection: 0 }],
            El::Single { loc, .. } => {
                let mut v = template_jigsaws(loc, pos, rot);
                shuffle(&mut v, r);
                v.sort_by_key(|j| std::cmp::Reverse(j.selection));
                v
            }
        }
    }
    /// getBoundingBox.
    pub fn bbox(&self, pos: [i32; 3], rot: u8) -> BB {
        match self {
            El::Empty => [pos[0], pos[1], pos[2], pos[0], pos[1], pos[2]],
            El::Feature { .. } => [pos[0], pos[1], pos[2], pos[0], pos[1], pos[2]],
            El::List { els, .. } => super::encapsulate(els.iter().filter(|e| **e != El::Empty).map(|e| e.bbox(pos, rot)).collect::<Vec<_>>().iter()).unwrap_or([0; 6]),
            El::Single { loc, .. } => template_box(pos, rot, [0, 0, 0], 0, template_size(loc).unwrap_or([1, 1, 1])),
        }
    }
}
/// Util.shuffle.
pub fn shuffle<T>(v: &mut [T], r: &mut Rng) { let n = v.len(); for j in (2..=n).rev() { let k = r.next_int_b(j as i32) as usize; v.swap(j - 1, k); } }

/// StructureTemplate.filterBlocks(pos, settings with the rotation, JIGSAW, true) of a template's first palette.
fn template_jigsaws(loc: &str, pos: [i32; 3], rot: u8) -> Vec<Jb> {
    let d = data().get("jigsaws").get(loc);
    // getRandomPalette: one palette in every jigsaw template of 1.21.1 (gen_wgs.py keeps all; a second one would need the palette draw)
    d.at(0).arr().iter().map(|j| {
        let p = transform([j.at(0).i() as i32, j.at(1).i() as i32, j.at(2).i() as i32], 0, rot, [0, 0, 0]);
        Jb { pos: [p[0] + pos[0], p[1] + pos[1], p[2] + pos[2]], front: D6::parse(j.at(3).s()).rotate(rot), top: D6::parse(j.at(4).s()).rotate(rot),
            name: j.at(5).s().to_string(), target: j.at(6).s().to_string(), pool: j.at(7).s().to_string(), rollable: j.at(8).s() == "rollable",
            placement: j.at(9).i() as i32, selection: j.at(10).i() as i32 }
    }).collect()
}

/// A StructureTemplatePool: the fallback, the templates list (each element repeated by its weight) and getMaxSize (the tallest element box
/// at the origin, unrotated; computed once here, vanilla caches it on first use).
#[derive(Debug)]
pub struct Pool { pub fallback: String, pub templates: Vec<El>, pub max_size: i32 }
pub fn pools() -> &'static HashMap<String, Pool> {
    static P: std::sync::OnceLock<HashMap<String, Pool>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        data().get("pools").obj().iter().map(|(k, v)| {
            let mut t = vec![];
            for e in v.at(1).arr() { let el = El::from_json(e.at(1), None); for _ in 0..e.at(0).i() { t.push(el.clone()); } }
            let max_size = t.iter().filter(|e| **e != El::Empty).map(|e| { let b = e.bbox([0, 0, 0], 0); b[4] - b[1] + 1 }).max().unwrap_or(0);
            (k.clone(), Pool { fallback: v.at(0).s().to_string(), templates: t, max_size })
        }).collect()
    })
}

/// PoolAliasLookup.create: the resolved aliases (empty without bindings).
fn aliases(bindings: &J, pos: [i32; 3], seed: i64) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if bindings.arr().is_empty() { return out; }
    let mut r = Rng::legacy(seed).fork_positional().at(pos[0], pos[1], pos[2]);
    fn pick<'j>(list: &'j [J], r: &mut Rng) -> Option<&'j J> {
        let total: i64 = list.iter().map(|e| e.get("weight").i()).sum();
        if total == 0 { return None; }
        let mut i = r.next_int_b(total as i32) as i64;
        for e in list { i -= e.get("weight").i(); if i < 0 { return Some(e); } }
        None
    }
    fn resolve(b: &J, r: &mut Rng, out: &mut HashMap<String, String>) {
        match b.get("type").s() {
            "minecraft:direct" => { out.insert(b.get("alias").s().to_string(), b.get("target").s().to_string()); }
            "minecraft:random" => { if let Some(e) = pick(b.get("targets").arr(), r) { out.insert(b.get("alias").s().to_string(), e.get("data").s().to_string()); } }
            "minecraft:random_group" => { if let Some(e) = pick(b.get("groups").arr(), r) { for x in e.get("data").arr() { resolve(x, r, out); } } }
            _ => {}
        }
    }
    for b in bindings.arr() { resolve(b, &mut r, &mut out); }
    out
}

/// The free space a piece must fit in: a box with the boxes taken out of it (the VoxelShape of JigsawPlacement, all on whole blocks).
#[derive(Clone, Debug)]
struct Free { outer: BB, holes: Vec<BB> }
impl Free {
    fn fits(&self, b: &BB) -> bool {
        b[0] >= self.outer[0] && b[1] >= self.outer[1] && b[2] >= self.outer[2] && b[3] <= self.outer[3] && b[4] <= self.outer[4] && b[5] <= self.outer[5]
            && !self.holes.iter().any(|h| super::intersects(h, b))
    }
}

/// A PoolElementStructurePiece under construction.
struct PP { el: El, pos: [i32; 3], rot: u8, gld: i32, bb: BB, junctions: Vec<[i32; 3]> }

pub fn find<'b>(ctx: &mut Ctx, s: &'b J) -> Option<Stub<'b>> {
    let (min_y, h) = (ctx.min_y().max(ctx.wg.level_min_y), ctx.wg.rs.settings.height.min(ctx.wg.level_height));
    let sh = s.get("start_height");
    let y = if sh.get("type").s() == "minecraft:uniform" {
        let a = crate::wg::surface::anchor(sh.get("min_inclusive"), min_y, h).ok()?;
        let b = crate::wg::surface::anchor(sh.get("max_inclusive"), min_y, h).ok()?;
        if a > b { a } else { ctx.rng.next_int_b(b - a + 1) + a }
    } else {
        let c = if sh.get("value").is_null() { sh } else { sh.get("value") };
        crate::wg::surface::anchor(c, min_y, h).ok()?
    };
    let pos = [ctx.cx << 4, y, ctx.cz << 4];
    let al = aliases(s.get("pool_aliases"), pos, ctx.seed);
    let look = move |k: &str| al.get(k).cloned().unwrap_or_else(|| k.to_string());
    let max_depth = s.get("size").i() as i32;
    let hack = s.get("use_expansion_hack").b();
    let proj = s.get("project_start_to_heightmap");
    let max_dist = s.get("max_distance_from_center").i() as i32;
    let pad = s.get("dimension_padding");
    let (pad_b, pad_t) = if pad.is_null() { (0, 0) } else if let J::Num(n) = pad { (*n as i32, *n as i32) } else { (pad.get("bottom").i() as i32, pad.get("top").i() as i32) };
    // addPieces
    let rot = ctx.rng.next_int_b(4) as u8;
    let start_pool = s.get("start_pool").s();
    let pool = pools().get(&look(start_pool)).or_else(|| pools().get(start_pool))?;
    let el = if pool.templates.is_empty() { El::Empty } else { pool.templates[ctx.rng.next_int_b(pool.templates.len() as i32) as usize].clone() };
    if el == El::Empty { return None; }
    let p2 = if s.get("start_jigsaw_name").is_null() { pos } else {
        let name = s.get("start_jigsaw_name").s();
        el.jigsaws(pos, rot, &mut ctx.rng).into_iter().find(|j| j.name == name)?.pos
    };
    let v = [p2[0] - pos[0], p2[1] - pos[1], p2[2] - pos[2]];
    let p3 = [pos[0] - v[0], pos[1] - v[1], pos[2] - v[2]];
    let mut first = PP { bb: el.bbox(p3, rot), el, pos: p3, rot, gld: 1, junctions: vec![] };
    let b = first.bb;
    let (k, l) = ((b[3] + b[0]) / 2, (b[5] + b[2]) / 2);
    let m = if proj.is_null() { p3[1] } else {
        pos[1] + ctx.base_height(k, l, if proj.s() == "OCEAN_FLOOR_WG" { Hm::OceanFloorWg } else { Hm::WorldSurfaceWg })
    };
    let n = b[1] + first.gld;
    first.bb = super::moved(&first.bb, 0, m - n, 0);
    first.pos[1] += m - n;
    let o = m + v[1];
    let (lmin, lmax) = (ctx.wg.level_min_y, ctx.wg.level_min_y + ctx.wg.level_height);
    Some(Stub { pos: [k, o, l], build: Box::new(move |ctx: &mut Ctx| {
        let mut list = vec![first];
        if max_depth > 0 {
            let region = [k - max_dist, (o - max_dist).max(lmin + pad_b), l - max_dist, k + max_dist, (o + max_dist + 1).min(lmax - pad_t) - 1, l + max_dist];
            let mut frees = vec![Free { outer: region, holes: vec![b_of(&list[0])] }];
            let mut placer = Placer { max_depth, hack, ctx, look: &look, queue: BTreeMap::new() };
            placer.children(&mut list, &mut frees, 0, 0, 0);
            while let Some((pi, fi, depth)) = placer.next() { placer.children(&mut list, &mut frees, pi, fi, depth); }
        }
        list.into_iter().map(|p| Piece { id: "minecraft:jigsaw", bb: p.bb, o: None, depth: 0,
            k: K::Pool { el: p.el.describe(), pos: p.pos, rot: p.rot, gld: p.gld, rigid: p.el.rigid(), junctions: p.junctions, elem: p.el } }).collect()
    }) })
}
fn b_of(p: &PP) -> BB { p.bb }

struct Placer<'c, 'd, 'w> { max_depth: i32, hack: bool, ctx: &'c mut Ctx<'w>, look: &'d dyn Fn(&str) -> String, queue: BTreeMap<i32, VecDeque<(usize, usize, i32)>> }
impl Placer<'_, '_, '_> {
    /// SequencedPriorityIterator.next: the oldest entry of the highest priority.
    fn next(&mut self) -> Option<(usize, usize, i32)> {
        let (&p, q) = self.queue.iter_mut().next_back()?;
        let e = q.pop_front();
        if q.is_empty() { self.queue.remove(&p); }
        e
    }
    fn pool(&self, key: &str) -> Option<&'static Pool> { pools().get(&(self.look)(key)) }
    /// Placer.tryPlacingChildren of piece `pi` with its free space `fi`.
    fn children(&mut self, list: &mut Vec<PP>, frees: &mut Vec<Free>, pi: usize, fi: usize, depth: i32) {
        let (el, pos, rot, bb) = (list[pi].el.clone(), list[pi].pos, list[pi].rot, list[pi].bb);
        let bl2 = el.rigid();
        let mut free2: Option<usize> = None;
        let j = bb[1];
        let jbs = el.jigsaws(pos, rot, &mut self.ctx.rng);
        'outer: for jb in jbs {
            let dir = jb.front;
            let p2 = jb.pos;
            let st = dir.step();
            let p3 = [p2[0] + st[0], p2[1] + st[1], p2[2] + st[2]];
            let k = p2[1] - j;
            let mut l = -1;
            let Some(pool) = self.pool(&jb.pool) else { continue };
            let pkey = (self.look)(&jb.pool);
            if pool.templates.is_empty() && pkey != "minecraft:empty" { continue; }
            let Some(fb) = pools().get(&pool.fallback) else { continue };
            if fb.templates.is_empty() && pool.fallback != "minecraft:empty" { continue; }
            let inside = p3[0] >= bb[0] && p3[0] <= bb[3] && p3[1] >= bb[1] && p3[1] <= bb[4] && p3[2] >= bb[2] && p3[2] <= bb[5];
            let f3 = if inside {
                *free2.get_or_insert_with(|| { frees.push(Free { outer: bb, holes: vec![] }); frees.len() - 1 })
            } else { fi };
            let mut cands: Vec<El> = vec![];
            if depth != self.max_depth { let mut t = pool.templates.clone(); shuffle(&mut t, &mut self.ctx.rng); cands.extend(t); }
            let mut t = fb.templates.clone();
            shuffle(&mut t, &mut self.ctx.rng);
            cands.extend(t);
            let m = jb.placement;
            for el2 in cands {
                if el2 == El::Empty { break; }
                let mut rots = [0u8, 1, 2, 3];
                shuffle(&mut rots, &mut self.ctx.rng);
                for rot2 in rots {
                    let list2 = el2.jigsaws([0, 0, 0], rot2, &mut self.ctx.rng);
                    let bb2 = el2.bbox([0, 0, 0], rot2);
                    let n = if self.hack && bb2[4] - bb2[1] + 1 <= 16 {
                        list2.iter().map(|x| {
                            let s = x.front.step();
                            let q = [x.pos[0] + s[0], x.pos[1] + s[1], x.pos[2] + s[2]];
                            if !(q[0] >= bb2[0] && q[0] <= bb2[3] && q[1] >= bb2[1] && q[1] <= bb2[4] && q[2] >= bb2[2] && q[2] <= bb2[5]) { return 0; }
                            match self.pool(&x.pool) {
                                None => 0,
                                Some(p) => p.max_size.max(pools().get(&p.fallback).map_or(0, |f| f.max_size)),
                            }
                        }).max().unwrap_or(0)
                    } else { 0 };
                    for jb2 in &list2 {
                        // JigsawBlock.canAttach
                        if !(jb.front == jb2.front.opposite() && (jb.rollable || jb.top == jb2.top) && jb.target == jb2.name) { continue; }
                        let p4 = jb2.pos;
                        let p5 = [p3[0] - p4[0], p3[1] - p4[1], p3[2] - p4[2]];
                        let bb3 = el2.bbox(p5, rot2);
                        let o = bb3[1];
                        let bl4 = el2.rigid();
                        let p = p4[1];
                        let q = k - p + jb.front.step()[1];
                        let rr = if bl2 && bl4 { j + q } else {
                            if l == -1 { l = self.ctx.base_height(p2[0], p2[2], Hm::WorldSurfaceWg); }
                            l - p
                        };
                        let s = rr - o;
                        let mut bb4 = super::moved(&bb3, 0, s, 0);
                        let p6 = [p5[0], p5[1] + s, p5[2]];
                        if n > 0 {
                            let t = (n + 1).max(bb4[4] - bb4[1]);
                            bb4[4] = bb4[4].max(bb4[1] + t);
                        }
                        if frees[f3].fits(&bb4) {
                            frees[f3].holes.push(bb4);
                            let t = list[pi].gld;
                            let u = if bl4 { t - q } else { 1 };
                            let v = if bl2 { j + k } else if bl4 { rr + p } else {
                                if l == -1 { l = self.ctx.base_height(p2[0], p2[2], Hm::WorldSurfaceWg); }
                                l + q / 2
                            };
                            list[pi].junctions.push([p3[0], v - k + t, p3[2]]);
                            list.push(PP { el: el2.clone(), pos: p6, rot: rot2, gld: u, bb: bb4, junctions: vec![[p2[0], v - p + u, p2[2]]] });
                            if depth < self.max_depth {
                                self.queue.entry(m).or_default().push_back((list.len() - 1, f3, depth + 1));
                            }
                            continue 'outer;
                        }
                    }
                }
            }
        }
    }
}
