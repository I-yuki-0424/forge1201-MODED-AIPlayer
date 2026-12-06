//! Unit W7: OceanMonumentPieces. The MonumentBuilding's constructor (generateRoomGraph: the 5 x 5 x 3 grid of RoomDefinitions with
//! vanilla's mixed-up setConnection for z steps, the core room, Util.shuffle and the opening removal kept only while findSource still
//! reaches the entry, the room fitters in vanilla's order, the wings and the penthouse) and every piece's postProcess. The bodies of the
//! postProcess methods are a line-by-line translation of the Java (the decompiler's local names kept); the elder guardians spawnElder
//! adds are recorded in the Sink.
#![allow(dead_code, unused_mut, unused_variables, unused_assignments, clippy::too_many_arguments, clippy::needless_late_init)]
use super::pieces::Sp;
use super::tmpl::Sink;
use super::{intersects, intersects_xz, make_box, moved, Dir, BB};
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::World;
use crate::wg::rand::Rng;

pub const NONE: usize = usize::MAX;
/// RoomDefinition: index (grid index or 1001..1003), connections and hasOpening by Direction.get3DDataValue, claimed, isSource, scanIndex.
#[derive(Clone, Debug, PartialEq)]
pub struct Room { pub index: i32, pub con: [usize; 6], pub open: [bool; 6], pub claimed: bool, pub source: bool, pub scan: i32 }
/// The room graph: RoomDefinitions as an arena (the Java objects reference each other).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Graph { pub rooms: Vec<Room> }
impl Graph {
    fn add(&mut self, index: i32) -> usize { self.rooms.push(Room { index, con: [NONE; 6], open: [false; 6], claimed: false, source: false, scan: 0 }); self.rooms.len() - 1 }
    pub fn op(&self, r: usize, d: usize) -> bool { r != NONE && self.rooms[r].open[d] }
    pub fn con(&self, r: usize, d: usize) -> usize { if r == NONE { NONE } else { self.rooms[r].con[d] } }
    pub fn idx(&self, r: usize) -> i32 { if r == NONE { 0 } else { self.rooms[r].index } }
    pub fn count(&self, r: usize) -> i32 { (0..6).filter(|&d| self.op(r, d)).count() as i32 }
    fn claim(&mut self, r: usize) { if r != NONE { self.rooms[r].claimed = true; } }
    fn claimed(&self, r: usize) -> bool { r != NONE && self.rooms[r].claimed }
    /// RoomDefinition.setConnection.
    fn set(&mut self, a: usize, d: usize, b: usize) { self.rooms[a].con[d] = b; self.rooms[b].con[d ^ 1] = a; }
    fn update_openings(&mut self, r: usize) { for d in 0..6 { self.rooms[r].open[d] = self.rooms[r].con[d] != NONE; } }
    /// RoomDefinition.findSource.
    fn find_source(&mut self, r: usize, i: i32) -> bool {
        if self.rooms[r].source { return true; }
        self.rooms[r].scan = i;
        for j in 0..6 {
            let c = self.rooms[r].con[j];
            if c != NONE && self.rooms[r].open[j] && self.rooms[c].scan != i && self.find_source(c, i) { return true; }
        }
        false
    }
}
/// The child piece classes; Simple and Wing keep their mainDesign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Entry, Core, DoubleX, DoubleXY, DoubleY, DoubleYZ, DoubleZ, Simple(i32), SimpleTop, Wing(i32), Penthouse }
#[derive(Clone, Debug, PartialEq)]
pub struct Child { pub kind: Kind, pub bb: BB, pub room: usize }
/// MonumentBuilding's own fields: the room graph and childPieces.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Building { pub g: Graph, pub children: Vec<Child> }

/// Direction.values() steps (DOWN, UP, NORTH, SOUTH, WEST, EAST).
const STEP: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const DOWN: usize = 0;
const UP: usize = 1;
const NORTH: usize = 2;
const SOUTH: usize = 3;
const WEST: usize = 4;
const EAST: usize = 5;
fn room_index(i: i32, j: i32, k: i32) -> i32 { j * 25 + k * 5 + i }

/// OceanMonumentPiece.makeBoundingBox(direction, roomDefinition, i, j, k).
fn room_box(d: Dir, index: i32, i: i32, j: i32, k: i32) -> BB {
    let (m, n, o) = (index % 5, index / 5 % 5, index / 25);
    let b = make_box(0, 0, 0, d, i * 8, j * 4, k * 8);
    match d {
        Dir::North => moved(&b, m * 8, o * 4, -(n + k) * 8 + 1),
        Dir::South => moved(&b, m * 8, o * 4, n * 8),
        Dir::West => moved(&b, -(n + k) * 8 + 1, o * 4, m * 8),
        Dir::East => moved(&b, n * 8, o * 4, m * 8),
    }
}
fn from_corners(a: (i32, i32, i32), b: (i32, i32, i32)) -> BB { [a.0.min(b.0), a.1.min(b.1), a.2.min(b.2), a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)] }

/// MonumentBuilding(random, x, z, direction): the building's box and its fields.
pub fn building_new(r: &mut Rng, x: i32, z: i32, d: Dir) -> (BB, Building) {
    let bb = make_box(x, 39, z, d, 58, 23, 58);
    let sp = Sp::new(bb, Some(d));
    let mut g = Graph::default();
    // generateRoomGraph
    let mut grid = [NONE; 75];
    for i in 0..5 { for j in 0..4 { let l = room_index(i, 0, j); grid[l as usize] = g.add(l); } }
    for i in 0..5 { for j in 0..4 { let l = room_index(i, 1, j); grid[l as usize] = g.add(l); } }
    for i in 1..4 { for j in 0..2 { let l = room_index(i, 2, j); grid[l as usize] = g.add(l); } }
    let source = grid[room_index(2, 0, 0) as usize];
    for i in 0..5 { for j in 0..5 { for k in 0..3 {
        let l = grid[room_index(i, k, j) as usize];
        if l == NONE { continue; }
        for (dir, st) in STEP.iter().enumerate() {
            let (m, n, o) = (i + st.0, k + st.1, j + st.2);
            if !(0..5).contains(&m) || !(0..5).contains(&o) || !(0..3).contains(&n) { continue; }
            let p = grid[room_index(m, n, o) as usize];
            if p == NONE { continue; }
            // vanilla: a step along z connects through the opposite direction
            if o == j { g.set(l, dir, p); } else { g.set(l, dir ^ 1, p); }
        }
    } } }
    let top = g.add(1003);
    let left = g.add(1001);
    let right = g.add(1002);
    g.set(grid[room_index(2, 2, 0) as usize], UP, top);
    g.set(grid[room_index(0, 1, 0) as usize], SOUTH, left);
    g.set(grid[room_index(4, 1, 0) as usize], SOUTH, right);
    g.claim(top);
    g.claim(left);
    g.claim(right);
    g.rooms[source].source = true;
    let core = grid[room_index(r.next_int_b(4), 0, 2) as usize];
    g.claim(core);
    let (ce, cn, cu) = (g.con(core, EAST), g.con(core, NORTH), g.con(core, UP));
    g.claim(ce);
    g.claim(cn);
    g.claim(g.con(ce, NORTH));
    g.claim(cu);
    g.claim(g.con(ce, UP));
    g.claim(g.con(cn, UP));
    g.claim(g.con(g.con(ce, NORTH), UP));
    let mut list: Vec<usize> = vec![];
    for &l in grid.iter() { if l != NONE { g.update_openings(l); list.push(l); } }
    g.update_openings(top);
    super::jigsaw::shuffle(&mut list, r);
    let mut q = 1;
    for &rd in &list {
        let (mut rr, mut m) = (0, 0);
        while rr < 2 && m < 5 {
            m += 1;
            let n = r.next_int_b(6) as usize;
            if g.rooms[rd].open[n] {
                let o = n ^ 1;
                let c = g.rooms[rd].con[n];
                g.rooms[rd].open[n] = false;
                g.rooms[c].open[o] = false;
                let a = g.find_source(rd, q);
                q += 1;
                let ok = a && { let b = g.find_source(c, q); q += 1; b };
                if ok { rr += 1; } else { g.rooms[rd].open[n] = true; g.rooms[c].open[o] = true; }
            }
        }
    }
    list.push(top);
    list.push(left);
    list.push(right);
    // the constructor
    g.claim(source);
    let rb = |g: &Graph, k: Kind, room: usize, i: i32, j: i32, l: i32| Child { kind: k, bb: room_box(d, g.idx(room), i, j, l), room };
    let mut children = vec![rb(&g, Kind::Entry, source, 1, 1, 1), rb(&g, Kind::Core, core, 2, 2, 2)];
    for &rd in &list {
        if g.claimed(rd) || g.idx(rd) >= 75 { continue; }
        let (oe, ou, on) = (g.op(rd, EAST) && !g.claimed(g.con(rd, EAST)), g.op(rd, UP) && !g.claimed(g.con(rd, UP)), g.op(rd, NORTH) && !g.claimed(g.con(rd, NORTH)));
        let e_up = { let e = g.con(rd, EAST); g.op(e, UP) && !g.claimed(g.con(e, UP)) };
        let n_up = { let n = g.con(rd, NORTH); g.op(n, UP) && !g.claimed(g.con(n, UP)) };
        if oe && ou && e_up {
            // FitDoubleXYRoom
            let e = g.con(rd, EAST);
            g.claim(rd); g.claim(e); g.claim(g.con(rd, UP)); g.claim(g.con(e, UP));
            children.push(rb(&g, Kind::DoubleXY, rd, 2, 2, 1));
        } else if on && ou && n_up {
            // FitDoubleYZRoom
            let n = g.con(rd, NORTH);
            g.claim(rd); g.claim(n); g.claim(g.con(rd, UP)); g.claim(g.con(n, UP));
            children.push(rb(&g, Kind::DoubleYZ, rd, 1, 2, 2));
        } else if on {
            // FitDoubleZRoom (its fallback to the south neighbour never applies after fits, kept as vanilla has it)
            let mut r2 = rd;
            if !g.op(rd, NORTH) || g.claimed(g.con(rd, NORTH)) { r2 = g.con(rd, SOUTH); }
            g.claim(r2); g.claim(g.con(r2, NORTH));
            children.push(rb(&g, Kind::DoubleZ, r2, 1, 1, 2));
        } else if oe {
            g.claim(rd); g.claim(g.con(rd, EAST));
            children.push(rb(&g, Kind::DoubleX, rd, 2, 1, 1));
        } else if ou {
            g.claim(rd); g.claim(g.con(rd, UP));
            children.push(rb(&g, Kind::DoubleY, rd, 1, 2, 1));
        } else if !g.op(rd, WEST) && !g.op(rd, EAST) && !g.op(rd, NORTH) && !g.op(rd, SOUTH) && !g.op(rd, UP) {
            g.claim(rd);
            children.push(rb(&g, Kind::SimpleTop, rd, 1, 1, 1));
        } else {
            g.claim(rd);
            let design = r.next_int_b(3);
            children.push(rb(&g, Kind::Simple(design), rd, 1, 1, 1));
        }
    }
    let p = sp.pos(9, 0, 22);
    for c in children.iter_mut() { c.bb = moved(&c.bb, p.0, p.1, p.2); }
    let b1 = from_corners(sp.pos(1, 1, 1), sp.pos(23, 8, 21));
    let b2 = from_corners(sp.pos(34, 1, 1), sp.pos(56, 8, 21));
    let b3 = from_corners(sp.pos(22, 13, 22), sp.pos(35, 17, 35));
    let k = r.next_int();
    children.push(Child { kind: Kind::Wing(k & 1), bb: b1, room: NONE });
    children.push(Child { kind: Kind::Wing(k.wrapping_add(1) & 1), bb: b2, room: NONE });
    children.push(Child { kind: Kind::Penthouse, bb: b3, room: NONE });
    (bb, Building { g, children })
}

/// OceanMonumentPiece's constants.
struct C { base_gray: S, base_light: S, base_black: S, dot_deco_data: S, lamp_block: S, fill_block: S }
fn consts() -> C {
    let b = bs();
    C { base_gray: b.id("prismarine"), base_light: b.id("prismarine_bricks"), base_black: b.id("dark_prismarine"), dot_deco_data: b.id("prismarine_bricks"),
        lamp_block: b.id("sea_lantern"), fill_block: b.water }
}
/// A piece's view: StructurePiece's helpers with its box and orientation, and OceanMonumentPiece's own.
struct V<'a> { sp: Sp, sink: &'a mut Sink, sea: i32 }
impl V<'_> {
    fn generate_box(&self, w: &mut World, bb: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, e: S, f: S, skip: bool) { self.sp.gen_box(w, bb, i, j, k, l, m, n, e, f, skip, &|_, _| true) }
    fn place_block(&self, w: &mut World, s: S, i: i32, j: i32, k: i32, bb: &BB) { self.sp.place(w, s, i, j, k, bb) }
    fn get_block(&self, w: &World, i: i32, j: i32, k: i32, bb: &BB) -> S { self.sp.get(w, i, j, k, bb) }
    fn fill_column_down(&self, w: &mut World, s: S, i: i32, j: i32, k: i32, bb: &BB) { self.sp.fill_column_down(w, s, i, j, k, bb) }
    /// OceanMonumentPiece.generateWaterBox.
    fn generate_water_box(&self, w: &mut World, bb: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32) {
        let b = bs();
        let water = b.water;
        for o in j..=m { for p in i..=l { for q in k..=n {
            let s = self.get_block(w, p, o, q, bb);
            if matches!(b.name(s), "ice" | "packed_ice" | "blue_ice" | "water") { continue; }
            if self.sp.y(o) >= self.sea && s != water { self.place_block(w, b.air, p, o, q, bb); } else { self.place_block(w, water, p, o, q, bb); }
        } } }
    }
    /// OceanMonumentPiece.generateDefaultFloor.
    fn generate_default_floor(&self, w: &mut World, bb: &BB, i: i32, j: i32, bl: bool) {
        let c = consts();
        let (g, l) = (c.base_gray, c.base_light);
        if bl {
            self.generate_box(w, bb, i, 0, j, i + 2, 0, j + 7, g, g, false);
            self.generate_box(w, bb, i + 5, 0, j, i + 7, 0, j + 7, g, g, false);
            self.generate_box(w, bb, i + 3, 0, j, i + 4, 0, j + 2, g, g, false);
            self.generate_box(w, bb, i + 3, 0, j + 5, i + 4, 0, j + 7, g, g, false);
            self.generate_box(w, bb, i + 3, 0, j + 2, i + 4, 0, j + 2, l, l, false);
            self.generate_box(w, bb, i + 3, 0, j + 5, i + 4, 0, j + 5, l, l, false);
            self.generate_box(w, bb, i + 2, 0, j + 3, i + 2, 0, j + 4, l, l, false);
            self.generate_box(w, bb, i + 5, 0, j + 3, i + 5, 0, j + 4, l, l, false);
        } else {
            self.generate_box(w, bb, i, 0, j, i + 7, 0, j + 7, g, g, false);
        }
    }
    /// OceanMonumentPiece.generateBoxOnFillOnly.
    fn generate_box_on_fill_only(&self, w: &mut World, bb: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, s: S) {
        let water = bs().water;
        for o in j..=m { for p in i..=l { for q in k..=n {
            if self.get_block(w, p, o, q, bb) == water { self.place_block(w, s, p, o, q, bb); }
        } } }
    }
    /// OceanMonumentPiece.chunkIntersects.
    fn chunk_intersects(&self, bb: &BB, i: i32, j: i32, k: i32, l: i32) -> bool {
        let (m, n, o, p) = (self.sp.x(i, j), self.sp.z(i, j), self.sp.x(k, l), self.sp.z(k, l));
        intersects_xz(bb, m.min(o), n.min(p), m.max(o), n.max(p))
    }
    /// OceanMonumentPiece.spawnElder: the elder guardian at the block's centre (finalizeSpawn uses the level's random, not the piece's).
    fn spawn_elder(&mut self, w: &mut World, bb: &BB, i: i32, j: i32, k: i32) {
        let p = self.sp.pos(i, j, k);
        if super::pieces::inside(bb, p) { self.sink.entities.push(("minecraft:elder_guardian".into(), [p.0 as f64 + 0.5, p.1 as f64, p.2 as f64 + 0.5], super::tmpl::How::Plain { finalize: true, persist: false, hut: false })); }
    }
}

/// MonumentBuilding.postProcess and its children's.
pub fn post_process(w: &mut World, own: &BB, o: Dir, m: &Building, r: &mut Rng, bb: &BB, sink: &mut Sink) {
    let sea = w.wg.rs.settings.sea_level;
    let c = consts();
    let mut s = V { sp: Sp::new(*own, Some(o)), sink, sea };
    let s = &mut s;
    let i = sea.max(64) - own[1];
    s.generate_water_box(w, bb, 0, 0, 0, 58, i, 58);
    wing(s, w, r, bb, &c, false, 0);
    wing(s, w, r, bb, &c, true, 33);
    entrance_archs(s, w, r, bb, &c);
    entrance_wall(s, w, r, bb, &c);
    roof(s, w, r, bb, &c);
    lower_wall(s, w, r, bb, &c);
    middle_wall(s, w, r, bb, &c);
    upper_wall(s, w, r, bb, &c);
    for j in 0..7 {
        let mut k = 0;
        while k < 7 {
            if k == 0 && j == 3 { k = 6; }
            let (l, mm) = (j * 9, k * 9);
            for n in 0..4 { for oo in 0..4 {
                s.place_block(w, c.base_light, l + n, 0, mm + oo, bb);
                s.fill_column_down(w, c.base_light, l + n, -1, mm + oo, bb);
            } }
            if j != 0 && j != 6 { k += 6; } else { k += 1; }
        }
    }
    for j in 0..5 {
        s.generate_water_box(w, bb, -1 - j, j * 2, -1 - j, -1 - j, 23, 58 + j);
        s.generate_water_box(w, bb, 58 + j, j * 2, -1 - j, 58 + j, 23, 58 + j);
        s.generate_water_box(w, bb, -j, j * 2, -1 - j, 57 + j, 23, -1 - j);
        s.generate_water_box(w, bb, -j, j * 2, 58 + j, 57 + j, 23, 58 + j);
    }
    for ch in &m.children {
        if !intersects(&ch.bb, bb) { continue; }
        let mut v = V { sp: Sp::new(ch.bb, Some(o)), sink: &mut *s.sink, sea };
        let (g, room0) = (&m.g, ch.room);
        match ch.kind {
            Kind::Entry => entry(&mut v, w, r, bb, &c, g, room0),
            Kind::Core => core(&mut v, w, r, bb, &c, g, room0),
            Kind::DoubleX => double_x(&mut v, w, r, bb, &c, g, room0),
            Kind::DoubleXY => double_xy(&mut v, w, r, bb, &c, g, room0),
            Kind::DoubleY => double_y(&mut v, w, r, bb, &c, g, room0),
            Kind::DoubleYZ => double_yz(&mut v, w, r, bb, &c, g, room0),
            Kind::DoubleZ => double_z(&mut v, w, r, bb, &c, g, room0),
            Kind::Simple(d) => simple(&mut v, w, r, bb, &c, g, room0, d),
            Kind::SimpleTop => simple_top(&mut v, w, r, bb, &c, g, room0),
            Kind::Wing(d) => wing_room(&mut v, w, r, bb, &c, d),
            Kind::Penthouse => penthouse(&mut v, w, r, bb, &c),
        }
    }
}

// ---------------------------------------------------------------- translated bodies
// MonumentBuilding.generateWing
fn wing(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, bl: bool, i: i32) {
    let mut j: i32 = 24;
    if s.chunk_intersects(bb, i, 0, i + 23, 20) {
        s.generate_box(w, bb, i + 0, 0, 0, i + 24, 0, 20, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, i + 0, 1, 0, i + 24, 10, 20);
        let mut k = 0;
        while k < 4 {
            s.generate_box(w, bb, i + k, k + 1, k, i + k, k + 1, 20, c.base_light, c.base_light, false);
            s.generate_box(w, bb, i + k + 7, k + 5, k + 7, i + k + 7, k + 5, 20, c.base_light, c.base_light, false);
            s.generate_box(w, bb, i + 17 - k, k + 5, k + 7, i + 17 - k, k + 5, 20, c.base_light, c.base_light, false);
            s.generate_box(w, bb, i + 24 - k, k + 1, k, i + 24 - k, k + 1, 20, c.base_light, c.base_light, false);
            s.generate_box(w, bb, i + k + 1, k + 1, k, i + 23 - k, k + 1, k, c.base_light, c.base_light, false);
            s.generate_box(w, bb, i + k + 8, k + 5, k + 7, i + 16 - k, k + 5, k + 7, c.base_light, c.base_light, false);
            k += 1;
        }
        s.generate_box(w, bb, i + 4, 4, 4, i + 6, 4, 20, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, i + 7, 4, 4, i + 17, 4, 6, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, i + 18, 4, 4, i + 20, 4, 20, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, i + 11, 8, 11, i + 13, 8, 20, c.base_gray, c.base_gray, false);
        s.place_block(w, c.dot_deco_data, i + 12, 9, 12, bb);
        s.place_block(w, c.dot_deco_data, i + 12, 9, 15, bb);
        s.place_block(w, c.dot_deco_data, i + 12, 9, 18, bb);
        let mut k: i32 = i + (if bl { 19 } else { 5 });
        let mut l: i32 = i + (if bl { 5 } else { 19 });
        let mut m = 20;
        while m >= 5 {
            s.place_block(w, c.dot_deco_data, k, 5, m, bb);
            m -= 3;
        }
        let mut m = 19;
        while m >= 7 {
            s.place_block(w, c.dot_deco_data, l, 5, m, bb);
            m -= 3;
        }
        let mut m = 0;
        while m < 4 {
            let mut n: i32 = if bl { i + 24 - (17 - m * 3) } else { i + 17 - m * 3 };
            s.place_block(w, c.dot_deco_data, n, 5, 5, bb);
            m += 1;
        }
        s.place_block(w, c.dot_deco_data, l, 5, 5, bb);
        s.generate_box(w, bb, i + 11, 1, 12, i + 13, 7, 12, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, i + 12, 1, 11, i + 12, 7, 13, c.base_gray, c.base_gray, false);
    }
}

// MonumentBuilding.generateEntranceArchs
fn entrance_archs(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 22, 5, 35, 17) {
        s.generate_water_box(w, bb, 25, 0, 0, 32, 8, 20);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 24, 2, 5 + i * 4, 24, 4, 5 + i * 4, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 22, 4, 5 + i * 4, 23, 4, 5 + i * 4, c.base_light, c.base_light, false);
            s.place_block(w, c.base_light, 25, 5, 5 + i * 4, bb);
            s.place_block(w, c.base_light, 26, 6, 5 + i * 4, bb);
            s.place_block(w, c.lamp_block, 26, 5, 5 + i * 4, bb);
            s.generate_box(w, bb, 33, 2, 5 + i * 4, 33, 4, 5 + i * 4, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 34, 4, 5 + i * 4, 35, 4, 5 + i * 4, c.base_light, c.base_light, false);
            s.place_block(w, c.base_light, 32, 5, 5 + i * 4, bb);
            s.place_block(w, c.base_light, 31, 6, 5 + i * 4, bb);
            s.place_block(w, c.lamp_block, 31, 5, 5 + i * 4, bb);
            s.generate_box(w, bb, 27, 6, 5 + i * 4, 30, 6, 5 + i * 4, c.base_gray, c.base_gray, false);
            i += 1;
        }
    }
}

// MonumentBuilding.generateEntranceWall
fn entrance_wall(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 15, 20, 42, 21) {
        s.generate_box(w, bb, 15, 0, 21, 42, 0, 21, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 26, 1, 21, 31, 3, 21);
        s.generate_box(w, bb, 21, 12, 21, 36, 12, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 17, 11, 21, 40, 11, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 16, 10, 21, 41, 10, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 15, 7, 21, 42, 9, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 16, 6, 21, 41, 6, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 17, 5, 21, 40, 5, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 21, 4, 21, 36, 4, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 22, 3, 21, 26, 3, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 31, 3, 21, 35, 3, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 23, 2, 21, 25, 2, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 32, 2, 21, 34, 2, 21, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 28, 4, 20, 29, 4, 21, c.base_light, c.base_light, false);
        s.place_block(w, c.base_light, 27, 3, 21, bb);
        s.place_block(w, c.base_light, 30, 3, 21, bb);
        s.place_block(w, c.base_light, 26, 2, 21, bb);
        s.place_block(w, c.base_light, 31, 2, 21, bb);
        s.place_block(w, c.base_light, 25, 1, 21, bb);
        s.place_block(w, c.base_light, 32, 1, 21, bb);
        let mut i = 0;
        while i < 7 {
            s.place_block(w, c.base_black, 28 - i, 6 + i, 21, bb);
            s.place_block(w, c.base_black, 29 + i, 6 + i, 21, bb);
            i += 1;
        }
        let mut i = 0;
        while i < 4 {
            s.place_block(w, c.base_black, 28 - i, 9 + i, 21, bb);
            s.place_block(w, c.base_black, 29 + i, 9 + i, 21, bb);
            i += 1;
        }
        s.place_block(w, c.base_black, 28, 12, 21, bb);
        s.place_block(w, c.base_black, 29, 12, 21, bb);
        let mut i = 0;
        while i < 3 {
            s.place_block(w, c.base_black, 22 - i * 2, 8, 21, bb);
            s.place_block(w, c.base_black, 22 - i * 2, 9, 21, bb);
            s.place_block(w, c.base_black, 35 + i * 2, 8, 21, bb);
            s.place_block(w, c.base_black, 35 + i * 2, 9, 21, bb);
            i += 1;
        }
        s.generate_water_box(w, bb, 15, 13, 21, 42, 15, 21);
        s.generate_water_box(w, bb, 15, 1, 21, 15, 6, 21);
        s.generate_water_box(w, bb, 16, 1, 21, 16, 5, 21);
        s.generate_water_box(w, bb, 17, 1, 21, 20, 4, 21);
        s.generate_water_box(w, bb, 21, 1, 21, 21, 3, 21);
        s.generate_water_box(w, bb, 22, 1, 21, 22, 2, 21);
        s.generate_water_box(w, bb, 23, 1, 21, 24, 1, 21);
        s.generate_water_box(w, bb, 42, 1, 21, 42, 6, 21);
        s.generate_water_box(w, bb, 41, 1, 21, 41, 5, 21);
        s.generate_water_box(w, bb, 37, 1, 21, 40, 4, 21);
        s.generate_water_box(w, bb, 36, 1, 21, 36, 3, 21);
        s.generate_water_box(w, bb, 33, 1, 21, 34, 1, 21);
        s.generate_water_box(w, bb, 35, 1, 21, 35, 2, 21);
    }
}

// MonumentBuilding.generateRoofPiece
fn roof(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 21, 21, 36, 36) {
        s.generate_box(w, bb, 21, 0, 22, 36, 0, 36, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 21, 1, 22, 36, 23, 36);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 21 + i, 13 + i, 21 + i, 36 - i, 13 + i, 21 + i, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 21 + i, 13 + i, 36 - i, 36 - i, 13 + i, 36 - i, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 21 + i, 13 + i, 22 + i, 21 + i, 13 + i, 35 - i, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 36 - i, 13 + i, 22 + i, 36 - i, 13 + i, 35 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        s.generate_box(w, bb, 25, 16, 25, 32, 16, 32, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 25, 17, 25, 25, 19, 25, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 32, 17, 25, 32, 19, 25, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 25, 17, 32, 25, 19, 32, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 32, 17, 32, 32, 19, 32, c.base_light, c.base_light, false);
        s.place_block(w, c.base_light, 26, 20, 26, bb);
        s.place_block(w, c.base_light, 27, 21, 27, bb);
        s.place_block(w, c.lamp_block, 27, 20, 27, bb);
        s.place_block(w, c.base_light, 26, 20, 31, bb);
        s.place_block(w, c.base_light, 27, 21, 30, bb);
        s.place_block(w, c.lamp_block, 27, 20, 30, bb);
        s.place_block(w, c.base_light, 31, 20, 31, bb);
        s.place_block(w, c.base_light, 30, 21, 30, bb);
        s.place_block(w, c.lamp_block, 30, 20, 30, bb);
        s.place_block(w, c.base_light, 31, 20, 26, bb);
        s.place_block(w, c.base_light, 30, 21, 27, bb);
        s.place_block(w, c.lamp_block, 30, 20, 27, bb);
        s.generate_box(w, bb, 28, 21, 27, 29, 21, 27, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 27, 21, 28, 27, 21, 29, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 28, 21, 30, 29, 21, 30, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 30, 21, 28, 30, 21, 29, c.base_gray, c.base_gray, false);
    }
}

// MonumentBuilding.generateLowerWall
fn lower_wall(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 0, 21, 6, 58) {
        s.generate_box(w, bb, 0, 0, 21, 6, 0, 57, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 0, 1, 21, 6, 7, 57);
        s.generate_box(w, bb, 4, 4, 21, 6, 4, 53, c.base_gray, c.base_gray, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, i, i + 1, 21, i, i + 1, 57 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 23;
        while i < 53 {
            s.place_block(w, c.dot_deco_data, 5, 5, i, bb);
            i += 3;
        }
        s.place_block(w, c.dot_deco_data, 5, 5, 52, bb);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, i, i + 1, 21, i, i + 1, 57 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        s.generate_box(w, bb, 4, 1, 52, 6, 3, 52, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 5, 1, 51, 5, 3, 53, c.base_gray, c.base_gray, false);
    }
    if s.chunk_intersects(bb, 51, 21, 58, 58) {
        s.generate_box(w, bb, 51, 0, 21, 57, 0, 57, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 51, 1, 21, 57, 7, 57);
        s.generate_box(w, bb, 51, 4, 21, 53, 4, 53, c.base_gray, c.base_gray, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 57 - i, i + 1, 21, 57 - i, i + 1, 57 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 23;
        while i < 53 {
            s.place_block(w, c.dot_deco_data, 52, 5, i, bb);
            i += 3;
        }
        s.place_block(w, c.dot_deco_data, 52, 5, 52, bb);
        s.generate_box(w, bb, 51, 1, 52, 53, 3, 52, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 52, 1, 51, 52, 3, 53, c.base_gray, c.base_gray, false);
    }
    if s.chunk_intersects(bb, 0, 51, 57, 57) {
        s.generate_box(w, bb, 7, 0, 51, 50, 0, 57, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 7, 1, 51, 50, 10, 57);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, i + 1, i + 1, 57 - i, 56 - i, i + 1, 57 - i, c.base_light, c.base_light, false);
            i += 1;
        }
    }
}

// MonumentBuilding.generateMiddleWall
fn middle_wall(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 7, 21, 13, 50) {
        s.generate_box(w, bb, 7, 0, 21, 13, 0, 50, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 7, 1, 21, 13, 10, 50);
        s.generate_box(w, bb, 11, 8, 21, 13, 8, 53, c.base_gray, c.base_gray, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, i + 7, i + 5, 21, i + 7, i + 5, 54, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 21;
        while i <= 45 {
            s.place_block(w, c.dot_deco_data, 12, 9, i, bb);
            i += 3;
        }
    }
    if s.chunk_intersects(bb, 44, 21, 50, 54) {
        s.generate_box(w, bb, 44, 0, 21, 50, 0, 50, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 44, 1, 21, 50, 10, 50);
        s.generate_box(w, bb, 44, 8, 21, 46, 8, 53, c.base_gray, c.base_gray, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 50 - i, i + 5, 21, 50 - i, i + 5, 54, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 21;
        while i <= 45 {
            s.place_block(w, c.dot_deco_data, 45, 9, i, bb);
            i += 3;
        }
    }
    if s.chunk_intersects(bb, 8, 44, 49, 54) {
        s.generate_box(w, bb, 14, 0, 44, 43, 0, 50, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 14, 1, 44, 43, 10, 50);
        let mut i = 12;
        while i <= 45 {
            s.place_block(w, c.dot_deco_data, i, 9, 45, bb);
            s.place_block(w, c.dot_deco_data, i, 9, 52, bb);
            if i == 12 || i == 18 || i == 24 || i == 33 || i == 39 || i == 45 {
                s.place_block(w, c.dot_deco_data, i, 9, 47, bb);
                s.place_block(w, c.dot_deco_data, i, 9, 50, bb);
                s.place_block(w, c.dot_deco_data, i, 10, 45, bb);
                s.place_block(w, c.dot_deco_data, i, 10, 46, bb);
                s.place_block(w, c.dot_deco_data, i, 10, 51, bb);
                s.place_block(w, c.dot_deco_data, i, 10, 52, bb);
                s.place_block(w, c.dot_deco_data, i, 11, 47, bb);
                s.place_block(w, c.dot_deco_data, i, 11, 50, bb);
                s.place_block(w, c.dot_deco_data, i, 12, 48, bb);
                s.place_block(w, c.dot_deco_data, i, 12, 49, bb);
            }
            i += 3;
        }
        let mut ix = 0;
        while ix < 3 {
            s.generate_box(w, bb, 8 + ix, 5 + ix, 54, 49 - ix, 5 + ix, 54, c.base_gray, c.base_gray, false);
            ix += 1;
        }
        s.generate_box(w, bb, 11, 8, 54, 46, 8, 54, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 14, 8, 44, 43, 8, 53, c.base_gray, c.base_gray, false);
    }
}

// MonumentBuilding.generateUpperWall
fn upper_wall(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    if s.chunk_intersects(bb, 14, 21, 20, 43) {
        s.generate_box(w, bb, 14, 0, 21, 20, 0, 43, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 14, 1, 22, 20, 14, 43);
        s.generate_box(w, bb, 18, 12, 22, 20, 12, 39, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 18, 12, 21, 20, 12, 21, c.base_light, c.base_light, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, i + 14, i + 9, 21, i + 14, i + 9, 43 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 23;
        while i <= 39 {
            s.place_block(w, c.dot_deco_data, 19, 13, i, bb);
            i += 3;
        }
    }
    if s.chunk_intersects(bb, 37, 21, 43, 43) {
        s.generate_box(w, bb, 37, 0, 21, 43, 0, 43, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 37, 1, 22, 43, 14, 43);
        s.generate_box(w, bb, 37, 12, 22, 39, 12, 39, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 37, 12, 21, 39, 12, 21, c.base_light, c.base_light, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 43 - i, i + 9, 21, 43 - i, i + 9, 43 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 23;
        while i <= 39 {
            s.place_block(w, c.dot_deco_data, 38, 13, i, bb);
            i += 3;
        }
    }
    if s.chunk_intersects(bb, 15, 37, 42, 43) {
        s.generate_box(w, bb, 21, 0, 37, 36, 0, 43, c.base_gray, c.base_gray, false);
        s.generate_water_box(w, bb, 21, 1, 37, 36, 14, 43);
        s.generate_box(w, bb, 21, 12, 37, 36, 12, 39, c.base_gray, c.base_gray, false);
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 15 + i, i + 9, 43 - i, 42 - i, i + 9, 43 - i, c.base_light, c.base_light, false);
            i += 1;
        }
        let mut i = 21;
        while i <= 36 {
            s.place_block(w, c.dot_deco_data, i, 13, 38, bb);
            i += 3;
        }
    }
}

// OceanMonumentCoreRoom.postProcess
fn core(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    s.generate_box_on_fill_only(w, bb, 1, 8, 0, 14, 8, 14, c.base_gray);
    let mut i: i32 = 7;
    let mut block_state = c.base_light;
    s.generate_box(w, bb, 0, 7, 0, 0, 7, 15, block_state, block_state, false);
    s.generate_box(w, bb, 15, 7, 0, 15, 7, 15, block_state, block_state, false);
    s.generate_box(w, bb, 1, 7, 0, 15, 7, 0, block_state, block_state, false);
    s.generate_box(w, bb, 1, 7, 15, 14, 7, 15, block_state, block_state, false);
    let mut ix = 1;
    while ix <= 6 {
        block_state = c.base_light;
        if ix == 2 || ix == 6 {
            block_state = c.base_gray;
        }
        let mut j = 0;
        while j <= 15 {
            s.generate_box(w, bb, j, ix, 0, j, ix, 1, block_state, block_state, false);
            s.generate_box(w, bb, j, ix, 6, j, ix, 9, block_state, block_state, false);
            s.generate_box(w, bb, j, ix, 14, j, ix, 15, block_state, block_state, false);
            j += 15;
        }
        s.generate_box(w, bb, 1, ix, 0, 1, ix, 0, block_state, block_state, false);
        s.generate_box(w, bb, 6, ix, 0, 9, ix, 0, block_state, block_state, false);
        s.generate_box(w, bb, 14, ix, 0, 14, ix, 0, block_state, block_state, false);
        s.generate_box(w, bb, 1, ix, 15, 14, ix, 15, block_state, block_state, false);
        ix += 1;
    }
    s.generate_box(w, bb, 6, 3, 6, 9, 6, 9, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 7, 4, 7, 8, 5, 8, bs().id("gold_block"), bs().id("gold_block"), false);
    let mut ix = 3;
    while ix <= 6 {
        let mut k = 6;
        while k <= 9 {
            s.place_block(w, c.lamp_block, k, ix, 6, bb);
            s.place_block(w, c.lamp_block, k, ix, 9, bb);
            k += 3;
        }
        ix += 3;
    }
    s.generate_box(w, bb, 5, 1, 6, 5, 2, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 9, 5, 2, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 1, 6, 10, 2, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 1, 9, 10, 2, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 1, 5, 6, 2, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 1, 5, 9, 2, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 1, 10, 6, 2, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 1, 10, 9, 2, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 2, 5, 5, 6, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 2, 10, 5, 6, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 2, 5, 10, 6, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 2, 10, 10, 6, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 7, 1, 5, 7, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 7, 1, 10, 7, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 7, 9, 5, 7, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 7, 9, 10, 7, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 7, 5, 6, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 7, 10, 6, 7, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 7, 5, 14, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 7, 10, 14, 7, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 1, 2, 2, 1, 3, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 1, 2, 3, 1, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 13, 1, 2, 13, 1, 3, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 12, 1, 2, 12, 1, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 1, 12, 2, 1, 13, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 1, 13, 3, 1, 13, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 13, 1, 12, 13, 1, 13, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 12, 1, 13, 12, 1, 13, c.base_light, c.base_light, false);
}

// OceanMonumentDoubleXRoom.postProcess
fn double_x(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    let mut room = g.con(room0, 5);
    let mut room2 = room0;
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 8, 0, g.op(room, 0));
        s.generate_default_floor(w, bb, 0, 0, g.op(room2, 0));
    }
    if g.con(room2, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 4, 1, 7, 4, 6, c.base_gray);
    }
    if g.con(room, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 8, 4, 1, 14, 4, 6, c.base_gray);
    }
    s.generate_box(w, bb, 0, 3, 0, 0, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 15, 3, 0, 15, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 0, 15, 3, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 7, 14, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 2, 0, 0, 2, 7, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 15, 2, 0, 15, 2, 7, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 1, 2, 0, 15, 2, 0, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 1, 2, 7, 14, 2, 7, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 0, 1, 0, 0, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 15, 1, 0, 15, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 0, 15, 1, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 7, 14, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 0, 10, 1, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 2, 0, 9, 2, 3, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 5, 3, 0, 10, 3, 4, c.base_light, c.base_light, false);
    s.place_block(w, c.lamp_block, 6, 2, 3, bb);
    s.place_block(w, c.lamp_block, 9, 2, 3, bb);
    if g.op(room2, 3) {
        s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
    }
    if g.op(room2, 2) {
        s.generate_water_box(w, bb, 3, 1, 7, 4, 2, 7);
    }
    if g.op(room2, 4) {
        s.generate_water_box(w, bb, 0, 1, 3, 0, 2, 4);
    }
    if g.op(room, 3) {
        s.generate_water_box(w, bb, 11, 1, 0, 12, 2, 0);
    }
    if g.op(room, 2) {
        s.generate_water_box(w, bb, 11, 1, 7, 12, 2, 7);
    }
    if g.op(room, 5) {
        s.generate_water_box(w, bb, 15, 1, 3, 15, 2, 4);
    }
}

// OceanMonumentDoubleXYRoom.postProcess
fn double_xy(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    let mut room = g.con(room0, 5);
    let mut room2 = room0;
    let mut room3 = g.con(room2, 1);
    let mut room4 = g.con(room, 1);
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 8, 0, g.op(room, 0));
        s.generate_default_floor(w, bb, 0, 0, g.op(room2, 0));
    }
    if g.con(room3, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 8, 1, 7, 8, 6, c.base_gray);
    }
    if g.con(room4, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 8, 8, 1, 14, 8, 6, c.base_gray);
    }
    let mut i = 1;
    while i <= 7 {
        let mut block_state = c.base_light;
        if i == 2 || i == 6 {
            block_state = c.base_gray;
        }
        s.generate_box(w, bb, 0, i, 0, 0, i, 7, block_state, block_state, false);
        s.generate_box(w, bb, 15, i, 0, 15, i, 7, block_state, block_state, false);
        s.generate_box(w, bb, 1, i, 0, 15, i, 0, block_state, block_state, false);
        s.generate_box(w, bb, 1, i, 7, 14, i, 7, block_state, block_state, false);
        i += 1;
    }
    s.generate_box(w, bb, 2, 1, 3, 2, 7, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 1, 2, 4, 7, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 1, 5, 4, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 13, 1, 3, 13, 7, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 11, 1, 2, 12, 7, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 11, 1, 5, 12, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 3, 5, 3, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 1, 3, 10, 3, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 7, 2, 10, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 5, 2, 5, 7, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 5, 2, 10, 7, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 5, 5, 5, 7, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 10, 5, 5, 10, 7, 5, c.base_light, c.base_light, false);
    s.place_block(w, c.base_light, 6, 6, 2, bb);
    s.place_block(w, c.base_light, 9, 6, 2, bb);
    s.place_block(w, c.base_light, 6, 6, 5, bb);
    s.place_block(w, c.base_light, 9, 6, 5, bb);
    s.generate_box(w, bb, 5, 4, 3, 6, 4, 4, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 4, 3, 10, 4, 4, c.base_light, c.base_light, false);
    s.place_block(w, c.lamp_block, 5, 4, 2, bb);
    s.place_block(w, c.lamp_block, 5, 4, 5, bb);
    s.place_block(w, c.lamp_block, 10, 4, 2, bb);
    s.place_block(w, c.lamp_block, 10, 4, 5, bb);
    if g.op(room2, 3) {
        s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
    }
    if g.op(room2, 2) {
        s.generate_water_box(w, bb, 3, 1, 7, 4, 2, 7);
    }
    if g.op(room2, 4) {
        s.generate_water_box(w, bb, 0, 1, 3, 0, 2, 4);
    }
    if g.op(room, 3) {
        s.generate_water_box(w, bb, 11, 1, 0, 12, 2, 0);
    }
    if g.op(room, 2) {
        s.generate_water_box(w, bb, 11, 1, 7, 12, 2, 7);
    }
    if g.op(room, 5) {
        s.generate_water_box(w, bb, 15, 1, 3, 15, 2, 4);
    }
    if g.op(room3, 3) {
        s.generate_water_box(w, bb, 3, 5, 0, 4, 6, 0);
    }
    if g.op(room3, 2) {
        s.generate_water_box(w, bb, 3, 5, 7, 4, 6, 7);
    }
    if g.op(room3, 4) {
        s.generate_water_box(w, bb, 0, 5, 3, 0, 6, 4);
    }
    if g.op(room4, 3) {
        s.generate_water_box(w, bb, 11, 5, 0, 12, 6, 0);
    }
    if g.op(room4, 2) {
        s.generate_water_box(w, bb, 11, 5, 7, 12, 6, 7);
    }
    if g.op(room4, 5) {
        s.generate_water_box(w, bb, 15, 5, 3, 15, 6, 4);
    }
}

// OceanMonumentDoubleYRoom.postProcess
fn double_y(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 0, 0, g.op(room0, 0));
    }
    let mut room = g.con(room0, 1);
    if g.con(room, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 8, 1, 6, 8, 6, c.base_gray);
    }
    s.generate_box(w, bb, 0, 4, 0, 0, 4, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 4, 0, 7, 4, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 4, 0, 6, 4, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 4, 7, 6, 4, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 4, 1, 2, 4, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 4, 2, 1, 4, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 4, 1, 5, 4, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 4, 2, 6, 4, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 4, 5, 2, 4, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 4, 5, 1, 4, 5, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 4, 5, 5, 4, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 4, 5, 6, 4, 5, c.base_light, c.base_light, false);
    let mut room2 = room0;
    let mut i = 1;
    while i <= 5 {
        let mut j: i32 = 0;
        if g.op(room2, 3) {
            s.generate_box(w, bb, 2, i, j, 2, i + 2, j, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 5, i, j, 5, i + 2, j, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 3, i + 2, j, 4, i + 2, j, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 0, i, j, 7, i + 2, j, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 0, i + 1, j, 7, i + 1, j, c.base_gray, c.base_gray, false);
        }
        let mut var13: i32 = 7;
        if g.op(room2, 2) {
            s.generate_box(w, bb, 2, i, var13, 2, i + 2, var13, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 5, i, var13, 5, i + 2, var13, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 3, i + 2, var13, 4, i + 2, var13, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 0, i, var13, 7, i + 2, var13, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 0, i + 1, var13, 7, i + 1, var13, c.base_gray, c.base_gray, false);
        }
        let mut k: i32 = 0;
        if g.op(room2, 4) {
            s.generate_box(w, bb, k, i, 2, k, i + 2, 2, c.base_light, c.base_light, false);
            s.generate_box(w, bb, k, i, 5, k, i + 2, 5, c.base_light, c.base_light, false);
            s.generate_box(w, bb, k, i + 2, 3, k, i + 2, 4, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, k, i, 0, k, i + 2, 7, c.base_light, c.base_light, false);
            s.generate_box(w, bb, k, i + 1, 0, k, i + 1, 7, c.base_gray, c.base_gray, false);
        }
        let mut var14: i32 = 7;
        if g.op(room2, 5) {
            s.generate_box(w, bb, var14, i, 2, var14, i + 2, 2, c.base_light, c.base_light, false);
            s.generate_box(w, bb, var14, i, 5, var14, i + 2, 5, c.base_light, c.base_light, false);
            s.generate_box(w, bb, var14, i + 2, 3, var14, i + 2, 4, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, var14, i, 0, var14, i + 2, 7, c.base_light, c.base_light, false);
            s.generate_box(w, bb, var14, i + 1, 0, var14, i + 1, 7, c.base_gray, c.base_gray, false);
        }
        room2 = room;
        i += 4;
    }
}

// OceanMonumentDoubleYZRoom.postProcess
fn double_yz(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    let mut room = g.con(room0, 2);
    let mut room2 = room0;
    let mut room3 = g.con(room, 1);
    let mut room4 = g.con(room2, 1);
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 0, 8, g.op(room, 0));
        s.generate_default_floor(w, bb, 0, 0, g.op(room2, 0));
    }
    if g.con(room4, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 8, 1, 6, 8, 7, c.base_gray);
    }
    if g.con(room3, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 8, 8, 6, 8, 14, c.base_gray);
    }
    let mut i = 1;
    while i <= 7 {
        let mut block_state = c.base_light;
        if i == 2 || i == 6 {
            block_state = c.base_gray;
        }
        s.generate_box(w, bb, 0, i, 0, 0, i, 15, block_state, block_state, false);
        s.generate_box(w, bb, 7, i, 0, 7, i, 15, block_state, block_state, false);
        s.generate_box(w, bb, 1, i, 0, 6, i, 0, block_state, block_state, false);
        s.generate_box(w, bb, 1, i, 15, 6, i, 15, block_state, block_state, false);
        i += 1;
    }
    let mut i = 1;
    while i <= 7 {
        let mut block_state = c.base_black;
        if i == 2 || i == 6 {
            block_state = c.lamp_block;
        }
        s.generate_box(w, bb, 3, i, 7, 4, i, 8, block_state, block_state, false);
        i += 1;
    }
    if g.op(room2, 3) {
        s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
    }
    if g.op(room2, 5) {
        s.generate_water_box(w, bb, 7, 1, 3, 7, 2, 4);
    }
    if g.op(room2, 4) {
        s.generate_water_box(w, bb, 0, 1, 3, 0, 2, 4);
    }
    if g.op(room, 2) {
        s.generate_water_box(w, bb, 3, 1, 15, 4, 2, 15);
    }
    if g.op(room, 4) {
        s.generate_water_box(w, bb, 0, 1, 11, 0, 2, 12);
    }
    if g.op(room, 5) {
        s.generate_water_box(w, bb, 7, 1, 11, 7, 2, 12);
    }
    if g.op(room4, 3) {
        s.generate_water_box(w, bb, 3, 5, 0, 4, 6, 0);
    }
    if g.op(room4, 5) {
        s.generate_water_box(w, bb, 7, 5, 3, 7, 6, 4);
        s.generate_box(w, bb, 5, 4, 2, 6, 4, 5, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 2, 6, 3, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 5, 6, 3, 5, c.base_light, c.base_light, false);
    }
    if g.op(room4, 4) {
        s.generate_water_box(w, bb, 0, 5, 3, 0, 6, 4);
        s.generate_box(w, bb, 1, 4, 2, 2, 4, 5, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 2, 1, 3, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 5, 1, 3, 5, c.base_light, c.base_light, false);
    }
    if g.op(room3, 2) {
        s.generate_water_box(w, bb, 3, 5, 15, 4, 6, 15);
    }
    if g.op(room3, 4) {
        s.generate_water_box(w, bb, 0, 5, 11, 0, 6, 12);
        s.generate_box(w, bb, 1, 4, 10, 2, 4, 13, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 10, 1, 3, 10, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 13, 1, 3, 13, c.base_light, c.base_light, false);
    }
    if g.op(room3, 5) {
        s.generate_water_box(w, bb, 7, 5, 11, 7, 6, 12);
        s.generate_box(w, bb, 5, 4, 10, 6, 4, 13, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 10, 6, 3, 10, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 13, 6, 3, 13, c.base_light, c.base_light, false);
    }
}

// OceanMonumentDoubleZRoom.postProcess
fn double_z(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    let mut room = g.con(room0, 2);
    let mut room2 = room0;
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 0, 8, g.op(room, 0));
        s.generate_default_floor(w, bb, 0, 0, g.op(room2, 0));
    }
    if g.con(room2, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 4, 1, 6, 4, 7, c.base_gray);
    }
    if g.con(room, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 4, 8, 6, 4, 14, c.base_gray);
    }
    s.generate_box(w, bb, 0, 3, 0, 0, 3, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 3, 0, 7, 3, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 0, 7, 3, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 15, 6, 3, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 2, 0, 0, 2, 15, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 7, 2, 0, 7, 2, 15, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 1, 2, 0, 7, 2, 0, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 1, 2, 15, 6, 2, 15, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 0, 1, 0, 0, 1, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 1, 0, 7, 1, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 0, 7, 1, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 15, 6, 1, 15, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 1, 1, 1, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 1, 1, 6, 1, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 1, 1, 3, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 3, 1, 6, 3, 2, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 13, 1, 1, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 1, 13, 6, 1, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 13, 1, 3, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 3, 13, 6, 3, 14, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 1, 6, 2, 3, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 6, 5, 3, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 1, 9, 2, 3, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 9, 5, 3, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 2, 6, 4, 2, 6, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 3, 2, 9, 4, 2, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 2, 2, 7, 2, 2, 8, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 2, 7, 5, 2, 8, c.base_light, c.base_light, false);
    s.place_block(w, c.lamp_block, 2, 2, 5, bb);
    s.place_block(w, c.lamp_block, 5, 2, 5, bb);
    s.place_block(w, c.lamp_block, 2, 2, 10, bb);
    s.place_block(w, c.lamp_block, 5, 2, 10, bb);
    s.place_block(w, c.base_light, 2, 3, 5, bb);
    s.place_block(w, c.base_light, 5, 3, 5, bb);
    s.place_block(w, c.base_light, 2, 3, 10, bb);
    s.place_block(w, c.base_light, 5, 3, 10, bb);
    if g.op(room2, 3) {
        s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
    }
    if g.op(room2, 5) {
        s.generate_water_box(w, bb, 7, 1, 3, 7, 2, 4);
    }
    if g.op(room2, 4) {
        s.generate_water_box(w, bb, 0, 1, 3, 0, 2, 4);
    }
    if g.op(room, 2) {
        s.generate_water_box(w, bb, 3, 1, 15, 4, 2, 15);
    }
    if g.op(room, 4) {
        s.generate_water_box(w, bb, 0, 1, 11, 0, 2, 12);
    }
    if g.op(room, 5) {
        s.generate_water_box(w, bb, 7, 1, 11, 7, 2, 12);
    }
}

// OceanMonumentEntryRoom.postProcess
fn entry(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    s.generate_box(w, bb, 0, 3, 0, 2, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 3, 0, 7, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 2, 0, 1, 2, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, 2, 0, 7, 2, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 1, 0, 0, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 1, 0, 7, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 1, 7, 7, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 0, 2, 3, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 5, 1, 0, 6, 3, 0, c.base_light, c.base_light, false);
    if g.op(room0, 2) {
        s.generate_water_box(w, bb, 3, 1, 7, 4, 2, 7);
    }
    if g.op(room0, 4) {
        s.generate_water_box(w, bb, 0, 1, 3, 1, 2, 4);
    }
    if g.op(room0, 5) {
        s.generate_water_box(w, bb, 6, 1, 3, 7, 2, 4);
    }
}

// OceanMonumentPenthouse.postProcess
fn penthouse(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C) {
    s.generate_box(w, bb, 2, -1, 2, 11, -1, 11, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, -1, 0, 1, -1, 11, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 12, -1, 0, 13, -1, 11, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 2, -1, 0, 11, -1, 1, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 2, -1, 12, 11, -1, 13, c.base_gray, c.base_gray, false);
    s.generate_box(w, bb, 0, 0, 0, 0, 0, 13, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 13, 0, 0, 13, 0, 13, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 0, 0, 12, 0, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 0, 13, 12, 0, 13, c.base_light, c.base_light, false);
    let mut i = 2;
    while i <= 11 {
        s.place_block(w, c.lamp_block, 0, 0, i, bb);
        s.place_block(w, c.lamp_block, 13, 0, i, bb);
        s.place_block(w, c.lamp_block, i, 0, 0, bb);
        i += 3;
    }
    s.generate_box(w, bb, 2, 0, 3, 4, 0, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 9, 0, 3, 11, 0, 9, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 4, 0, 9, 9, 0, 11, c.base_light, c.base_light, false);
    s.place_block(w, c.base_light, 5, 0, 8, bb);
    s.place_block(w, c.base_light, 8, 0, 8, bb);
    s.place_block(w, c.base_light, 10, 0, 10, bb);
    s.place_block(w, c.base_light, 3, 0, 10, bb);
    s.generate_box(w, bb, 3, 0, 3, 3, 0, 7, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 10, 0, 3, 10, 0, 7, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 6, 0, 10, 7, 0, 10, c.base_black, c.base_black, false);
    let mut i: i32 = 3;
    let mut j = 0;
    while j < 2 {
        let mut k = 2;
        while k <= 8 {
            s.generate_box(w, bb, i, 0, k, i, 2, k, c.base_light, c.base_light, false);
            k += 3;
        }
        i = 10;
        j += 1;
    }
    s.generate_box(w, bb, 5, 0, 10, 5, 2, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 8, 0, 10, 8, 2, 10, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 6, -1, 7, 7, -1, 8, c.base_black, c.base_black, false);
    s.generate_water_box(w, bb, 6, -1, 3, 7, -1, 4);
    s.spawn_elder(w, bb, 6, 1, 6);
}

// OceanMonumentSimpleRoom.postProcess
fn simple(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize, main_design: i32) {
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 0, 0, g.op(room0, 0));
    }
    if g.con(room0, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 4, 1, 6, 4, 6, c.base_gray);
    }
    let mut bl = main_design != 0 && r.next_bool() && !g.op(room0, 0) && !g.op(room0, 1) && g.count(room0) > 1;
    if main_design == 0 {
        s.generate_box(w, bb, 0, 1, 0, 2, 1, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 3, 0, 2, 3, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 2, 0, 0, 2, 2, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 1, 2, 0, 2, 2, 0, c.base_gray, c.base_gray, false);
        s.place_block(w, c.lamp_block, 1, 2, 1, bb);
        s.generate_box(w, bb, 5, 1, 0, 7, 1, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 5, 3, 0, 7, 3, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 2, 0, 7, 2, 2, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 5, 2, 0, 6, 2, 0, c.base_gray, c.base_gray, false);
        s.place_block(w, c.lamp_block, 6, 2, 1, bb);
        s.generate_box(w, bb, 0, 1, 5, 2, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 3, 5, 2, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 2, 5, 0, 2, 7, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 1, 2, 7, 2, 2, 7, c.base_gray, c.base_gray, false);
        s.place_block(w, c.lamp_block, 1, 2, 6, bb);
        s.generate_box(w, bb, 5, 1, 5, 7, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 5, 3, 5, 7, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 2, 5, 7, 2, 7, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 5, 2, 7, 6, 2, 7, c.base_gray, c.base_gray, false);
        s.place_block(w, c.lamp_block, 6, 2, 6, bb);
        if g.op(room0, 3) {
            s.generate_box(w, bb, 3, 3, 0, 4, 3, 0, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 3, 3, 0, 4, 3, 1, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 3, 2, 0, 4, 2, 0, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 3, 1, 0, 4, 1, 1, c.base_light, c.base_light, false);
        }
        if g.op(room0, 2) {
            s.generate_box(w, bb, 3, 3, 7, 4, 3, 7, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 3, 3, 6, 4, 3, 7, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 3, 2, 7, 4, 2, 7, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 3, 1, 6, 4, 1, 7, c.base_light, c.base_light, false);
        }
        if g.op(room0, 4) {
            s.generate_box(w, bb, 0, 3, 3, 0, 3, 4, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 0, 3, 3, 1, 3, 4, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 0, 2, 3, 0, 2, 4, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 0, 1, 3, 1, 1, 4, c.base_light, c.base_light, false);
        }
        if g.op(room0, 5) {
            s.generate_box(w, bb, 7, 3, 3, 7, 3, 4, c.base_light, c.base_light, false);
        } else {
            s.generate_box(w, bb, 6, 3, 3, 7, 3, 4, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 7, 2, 3, 7, 2, 4, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 6, 1, 3, 7, 1, 4, c.base_light, c.base_light, false);
        }
    } else if main_design == 1 {
        s.generate_box(w, bb, 2, 1, 2, 2, 3, 2, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 2, 1, 5, 2, 3, 5, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 5, 1, 5, 5, 3, 5, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 5, 1, 2, 5, 3, 2, c.base_light, c.base_light, false);
        s.place_block(w, c.lamp_block, 2, 2, 2, bb);
        s.place_block(w, c.lamp_block, 2, 2, 5, bb);
        s.place_block(w, c.lamp_block, 5, 2, 5, bb);
        s.place_block(w, c.lamp_block, 5, 2, 2, bb);
        s.generate_box(w, bb, 0, 1, 0, 1, 3, 0, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 1, 1, 0, 3, 1, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 1, 7, 1, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 1, 6, 0, 3, 6, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 7, 7, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 1, 6, 7, 3, 6, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 1, 0, 7, 3, 0, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 1, 1, 7, 3, 1, c.base_light, c.base_light, false);
        s.place_block(w, c.base_gray, 1, 2, 0, bb);
        s.place_block(w, c.base_gray, 0, 2, 1, bb);
        s.place_block(w, c.base_gray, 1, 2, 7, bb);
        s.place_block(w, c.base_gray, 0, 2, 6, bb);
        s.place_block(w, c.base_gray, 6, 2, 7, bb);
        s.place_block(w, c.base_gray, 7, 2, 6, bb);
        s.place_block(w, c.base_gray, 6, 2, 0, bb);
        s.place_block(w, c.base_gray, 7, 2, 1, bb);
        if !g.op(room0, 3) {
            s.generate_box(w, bb, 1, 3, 0, 6, 3, 0, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 1, 2, 0, 6, 2, 0, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 1, 1, 0, 6, 1, 0, c.base_light, c.base_light, false);
        }
        if !g.op(room0, 2) {
            s.generate_box(w, bb, 1, 3, 7, 6, 3, 7, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 1, 2, 7, 6, 2, 7, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 1, 1, 7, 6, 1, 7, c.base_light, c.base_light, false);
        }
        if !g.op(room0, 4) {
            s.generate_box(w, bb, 0, 3, 1, 0, 3, 6, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 0, 2, 1, 0, 2, 6, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 0, 1, 1, 0, 1, 6, c.base_light, c.base_light, false);
        }
        if !g.op(room0, 5) {
            s.generate_box(w, bb, 7, 3, 1, 7, 3, 6, c.base_light, c.base_light, false);
            s.generate_box(w, bb, 7, 2, 1, 7, 2, 6, c.base_gray, c.base_gray, false);
            s.generate_box(w, bb, 7, 1, 1, 7, 1, 6, c.base_light, c.base_light, false);
        }
    } else if main_design == 2 {
        s.generate_box(w, bb, 0, 1, 0, 0, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 1, 0, 7, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 0, 6, 1, 0, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 1, 7, 6, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 2, 0, 0, 2, 7, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 7, 2, 0, 7, 2, 7, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 1, 2, 0, 6, 2, 0, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 1, 2, 7, 6, 2, 7, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 0, 3, 0, 0, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 3, 0, 7, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 3, 0, 6, 3, 0, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 1, 3, 7, 6, 3, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 0, 1, 3, 0, 2, 4, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 7, 1, 3, 7, 2, 4, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 3, 1, 0, 4, 2, 0, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 3, 1, 7, 4, 2, 7, c.base_black, c.base_black, false);
        if g.op(room0, 3) {
            s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
        }
        if g.op(room0, 2) {
            s.generate_water_box(w, bb, 3, 1, 7, 4, 2, 7);
        }
        if g.op(room0, 4) {
            s.generate_water_box(w, bb, 0, 1, 3, 0, 2, 4);
        }
        if g.op(room0, 5) {
            s.generate_water_box(w, bb, 7, 1, 3, 7, 2, 4);
        }
    }
    if bl {
        s.generate_box(w, bb, 3, 1, 3, 4, 1, 4, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 3, 2, 3, 4, 2, 4, c.base_gray, c.base_gray, false);
        s.generate_box(w, bb, 3, 3, 3, 4, 3, 4, c.base_light, c.base_light, false);
    }
}

// OceanMonumentSimpleTopRoom.postProcess
fn simple_top(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, g: &Graph, room0: usize) {
    if g.idx(room0) / 25 > 0 {
        s.generate_default_floor(w, bb, 0, 0, g.op(room0, 0));
    }
    if g.con(room0, 1) == NONE {
        s.generate_box_on_fill_only(w, bb, 1, 4, 1, 6, 4, 6, c.base_gray);
    }
    let mut i = 1;
    while i <= 6 {
        let mut j = 1;
        while j <= 6 {
            if r.next_int_b(3) != 0 {
                let mut k: i32 = 2 + (if r.next_int_b(4) == 0 { 0 } else { 1 });
                let mut block_state = bs().id("wet_sponge");
                s.generate_box(w, bb, i, k, j, i, 3, j, block_state, block_state, false);
            }
            j += 1;
        }
        i += 1;
    }
    s.generate_box(w, bb, 0, 1, 0, 0, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 1, 0, 7, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 0, 6, 1, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 1, 7, 6, 1, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 2, 0, 0, 2, 7, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 7, 2, 0, 7, 2, 7, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 1, 2, 0, 6, 2, 0, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 1, 2, 7, 6, 2, 7, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 0, 3, 0, 0, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 7, 3, 0, 7, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 0, 6, 3, 0, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 1, 3, 7, 6, 3, 7, c.base_light, c.base_light, false);
    s.generate_box(w, bb, 0, 1, 3, 0, 2, 4, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 7, 1, 3, 7, 2, 4, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 3, 1, 0, 4, 2, 0, c.base_black, c.base_black, false);
    s.generate_box(w, bb, 3, 1, 7, 4, 2, 7, c.base_black, c.base_black, false);
    if g.op(room0, 3) {
        s.generate_water_box(w, bb, 3, 1, 0, 4, 2, 0);
    }
}

// OceanMonumentWingRoom.postProcess
fn wing_room(s: &mut V, w: &mut World, r: &mut Rng, bb: &BB, c: &C, main_design: i32) {
    if main_design == 0 {
        let mut i = 0;
        while i < 4 {
            s.generate_box(w, bb, 10 - i, 3 - i, 20 - i, 12 + i, 3 - i, 20, c.base_light, c.base_light, false);
            i += 1;
        }
        s.generate_box(w, bb, 7, 0, 6, 15, 0, 16, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 6, 0, 6, 6, 3, 20, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 16, 0, 6, 16, 3, 20, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 1, 7, 7, 1, 20, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 15, 1, 7, 15, 1, 20, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 7, 1, 6, 9, 3, 6, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 13, 1, 6, 15, 3, 6, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 8, 1, 7, 9, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 13, 1, 7, 14, 1, 7, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 9, 0, 5, 13, 0, 5, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 10, 0, 7, 12, 0, 7, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 8, 0, 10, 8, 0, 12, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 14, 0, 10, 14, 0, 12, c.base_black, c.base_black, false);
        let mut i = 18;
        while i >= 7 {
            s.place_block(w, c.lamp_block, 6, 3, i, bb);
            s.place_block(w, c.lamp_block, 16, 3, i, bb);
            i -= 3;
        }
        s.place_block(w, c.lamp_block, 10, 0, 10, bb);
        s.place_block(w, c.lamp_block, 12, 0, 10, bb);
        s.place_block(w, c.lamp_block, 10, 0, 12, bb);
        s.place_block(w, c.lamp_block, 12, 0, 12, bb);
        s.place_block(w, c.lamp_block, 8, 3, 6, bb);
        s.place_block(w, c.lamp_block, 14, 3, 6, bb);
        s.place_block(w, c.base_light, 4, 2, 4, bb);
        s.place_block(w, c.lamp_block, 4, 1, 4, bb);
        s.place_block(w, c.base_light, 4, 0, 4, bb);
        s.place_block(w, c.base_light, 18, 2, 4, bb);
        s.place_block(w, c.lamp_block, 18, 1, 4, bb);
        s.place_block(w, c.base_light, 18, 0, 4, bb);
        s.place_block(w, c.base_light, 4, 2, 18, bb);
        s.place_block(w, c.lamp_block, 4, 1, 18, bb);
        s.place_block(w, c.base_light, 4, 0, 18, bb);
        s.place_block(w, c.base_light, 18, 2, 18, bb);
        s.place_block(w, c.lamp_block, 18, 1, 18, bb);
        s.place_block(w, c.base_light, 18, 0, 18, bb);
        s.place_block(w, c.base_light, 9, 7, 20, bb);
        s.place_block(w, c.base_light, 13, 7, 20, bb);
        s.generate_box(w, bb, 6, 0, 21, 7, 4, 21, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 15, 0, 21, 16, 4, 21, c.base_light, c.base_light, false);
        s.spawn_elder(w, bb, 11, 2, 16);
    } else if main_design == 1 {
        s.generate_box(w, bb, 9, 3, 18, 13, 3, 20, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 9, 0, 18, 9, 2, 18, c.base_light, c.base_light, false);
        s.generate_box(w, bb, 13, 0, 18, 13, 2, 18, c.base_light, c.base_light, false);
        let mut i: i32 = 9;
        let mut j: i32 = 20;
        let mut k: i32 = 5;
        let mut l = 0;
        while l < 2 {
            s.place_block(w, c.base_light, i, 6, 20, bb);
            s.place_block(w, c.lamp_block, i, 5, 20, bb);
            s.place_block(w, c.base_light, i, 4, 20, bb);
            i = 13;
            l += 1;
        }
        s.generate_box(w, bb, 7, 3, 7, 15, 3, 14, c.base_light, c.base_light, false);
        let mut var14: i32 = 10;
        let mut l = 0;
        while l < 2 {
            s.generate_box(w, bb, var14, 0, 10, var14, 6, 10, c.base_light, c.base_light, false);
            s.generate_box(w, bb, var14, 0, 12, var14, 6, 12, c.base_light, c.base_light, false);
            s.place_block(w, c.lamp_block, var14, 0, 10, bb);
            s.place_block(w, c.lamp_block, var14, 0, 12, bb);
            s.place_block(w, c.lamp_block, var14, 4, 10, bb);
            s.place_block(w, c.lamp_block, var14, 4, 12, bb);
            var14 = 12;
            l += 1;
        }
        var14 = 8;
        let mut l = 0;
        while l < 2 {
            s.generate_box(w, bb, var14, 0, 7, var14, 2, 7, c.base_light, c.base_light, false);
            s.generate_box(w, bb, var14, 0, 14, var14, 2, 14, c.base_light, c.base_light, false);
            var14 = 14;
            l += 1;
        }
        s.generate_box(w, bb, 8, 3, 8, 8, 3, 13, c.base_black, c.base_black, false);
        s.generate_box(w, bb, 14, 3, 8, 14, 3, 13, c.base_black, c.base_black, false);
        s.spawn_elder(w, bb, 11, 5, 13);
    }
}
