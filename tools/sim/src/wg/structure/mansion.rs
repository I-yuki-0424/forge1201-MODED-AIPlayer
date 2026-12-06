//! Unit W7: the woodland mansion. WoodlandMansionStructure.findGenerationPoint (getLowestYIn5by5BoxOffset7Blocks, y >= 60) and afterPlace
//! (the cobblestone columns under the pieces), WoodlandMansionPieces: MansionGrid (the corridor random walk, cleanEdges, identifyRooms,
//! setupThirdFloor), MansionPiecePlacer (outer walls, roofs, corridors, carpets, inner walls, the rooms of the three floor collections) and
//! WoodlandMansionPiece (a TemplateStructurePiece of woodland_mansion/<name>, its chest and mob data markers).
use super::simple::{template_box, template_size};
use super::{Ctx, Dir, Piece, Stub, Tx, BB, K};
use crate::wg::feature::bs::bs;
use crate::wg::feature::region::World;
use crate::wg::rand::Rng;

// horizontal directions in clockwise order (Direction.Plane.HORIZONTAL's order); UP and "null" as extra values
const N: u8 = 0;
const E: u8 = 1;
const S: u8 = 2;
const W: u8 = 3;
const UP: u8 = 4;
const NONE: u8 = 5;
fn step(d: u8) -> (i32, i32) { [(0, -1), (1, 0), (0, 1), (-1, 0)][d as usize & 3] }
fn cw(d: u8) -> u8 { (d + 1) & 3 }
fn ccw(d: u8) -> u8 { (d + 3) & 3 }
fn opp(d: u8) -> u8 { (d + 2) & 3 }
/// Rotation.rotate(direction) (Rotation by ordinal: NONE, CLOCKWISE_90, CLOCKWISE_180, COUNTERCLOCKWISE_90).
fn rd(rot: u8, d: u8) -> u8 { (d + rot) & 3 }
fn rel(p: [i32; 3], d: u8, n: i32) -> [i32; 3] { let (x, z) = step(d); [p[0] + x * n, p[1], p[2] + z * n] }
fn up(p: [i32; 3], n: i32) -> [i32; 3] { [p[0], p[1] + n, p[2]] }

const CORR: i32 = 8388608;
/// SimpleGrid.
#[derive(Clone)]
struct Grid { g: Vec<i32>, w: i32, h: i32, out: i32 }
impl Grid {
    fn new(w: i32, h: i32, out: i32) -> Grid { Grid { g: vec![0; (w * h) as usize], w, h, out } }
    fn set(&mut self, i: i32, j: i32, k: i32) { if i >= 0 && i < self.w && j >= 0 && j < self.h { self.g[(i * self.h + j) as usize] = k; } }
    fn set_box(&mut self, i: i32, j: i32, k: i32, l: i32, m: i32) { for n in j..=l { for o in i..=k { self.set(o, n, m); } } }
    fn get(&self, i: i32, j: i32) -> i32 { if i >= 0 && i < self.w && j >= 0 && j < self.h { self.g[(i * self.h + j) as usize] } else { self.out } }
    fn setif(&mut self, i: i32, j: i32, k: i32, l: i32) { if self.get(i, j) == k { self.set(i, j, l); } }
    fn edges_to(&self, i: i32, j: i32, k: i32) -> bool { self.get(i - 1, j) == k || self.get(i + 1, j) == k || self.get(i, j + 1) == k || self.get(i, j - 1) == k }
}
fn is_house(g: &Grid, i: i32, j: i32) -> bool { matches!(g.get(i, j), 1..=4) }

/// MansionGrid.
struct MGrid { base: Grid, third: Grid, rooms: [Grid; 3], ex: i32, ey: i32 }
impl MGrid {
    fn new(r: &mut Rng) -> MGrid {
        let (ex, ey) = (7, 4);
        let mut base = Grid::new(11, 11, 5);
        base.set_box(ex, ey, ex + 1, ey + 1, 3);
        base.set_box(ex - 1, ey, ex - 1, ey + 1, 2);
        base.set_box(ex + 2, ey - 2, ex + 3, ey + 3, 5);
        base.set_box(ex + 1, ey - 2, ex + 1, ey - 1, 1);
        base.set_box(ex + 1, ey + 2, ex + 1, ey + 3, 1);
        base.set(ex - 1, ey - 1, 1);
        base.set(ex - 1, ey + 2, 1);
        base.set_box(0, 0, 11, 1, 5);
        base.set_box(0, 9, 11, 11, 5);
        corridor(&mut base, r, ex, ey - 2, W, 6);
        corridor(&mut base, r, ex, ey + 3, W, 6);
        corridor(&mut base, r, ex - 2, ey - 1, W, 3);
        corridor(&mut base, r, ex - 2, ey + 2, W, 3);
        while clean_edges(&mut base) {}
        let mut rooms = [Grid::new(11, 11, 5), Grid::new(11, 11, 5), Grid::new(11, 11, 5)];
        identify_rooms(&base, &mut rooms[0], r);
        identify_rooms(&base, &mut rooms[1], r);
        rooms[0].set_box(ex + 1, ey, ex + 1, ey + 1, CORR);
        rooms[1].set_box(ex + 1, ey, ex + 1, ey + 1, CORR);
        let third = Grid::new(base.w, base.h, 5);
        let mut m = MGrid { base, third, rooms, ex, ey };
        m.setup_third_floor(r);
        let (t, mut r2) = (m.third.clone(), m.rooms[2].clone());
        identify_rooms(&t, &mut r2, r);
        m.rooms[2] = r2;
        m
    }
    fn is_room_id(&self, i: i32, j: i32, k: usize, l: i32) -> bool { (self.rooms[k].get(i, j) & 65535) == l }
    fn room_1x2_dir(&self, i: i32, j: i32, k: usize, l: i32) -> u8 {
        for d in [N, E, S, W] { let (x, z) = step(d); if self.is_room_id(i + x, j + z, k, l) { return d; } }
        NONE
    }
    fn setup_third_floor(&mut self, r: &mut Rng) {
        let mut list = vec![];
        for i in 0..self.third.h { for j in 0..self.third.w {
            let k = self.rooms[1].get(j, i);
            if k & 983040 == 131072 && k & 2097152 == 2097152 { list.push((j, i)); }
        } }
        if list.is_empty() { let (w, h) = (self.third.w, self.third.h); self.third.set_box(0, 0, w, h, 5); return; }
        let (a, b) = list[r.next_int_b(list.len() as i32) as usize];
        let jx = self.rooms[1].get(a, b);
        self.rooms[1].set(a, b, jx | 4194304);
        let d = self.room_1x2_dir(a, b, 1, jx & 65535);
        let (dx, dz) = step(d);
        let (l, m) = (a + dx, b + dz);
        for n in 0..self.third.h { for o in 0..self.third.w {
            if !is_house(&self.base, o, n) { self.third.set(o, n, 5); }
            else if o == a && n == b { self.third.set(o, n, 3); }
            else if o == l && n == m { self.third.set(o, n, 3); self.rooms[2].set(o, n, CORR); }
        } }
        let list2: Vec<u8> = [N, E, S, W].into_iter().filter(|&d2| { let (x, z) = step(d2); self.third.get(l + x, m + z) == 0 }).collect();
        if list2.is_empty() {
            let (w, h) = (self.third.w, self.third.h);
            self.third.set_box(0, 0, w, h, 5);
            self.rooms[1].set(a, b, jx);
        } else {
            let d3 = list2[r.next_int_b(list2.len() as i32) as usize];
            let (x, z) = step(d3);
            corridor(&mut self.third, r, l + x, m + z, d3, 4);
            while clean_edges(&mut self.third) {}
        }
    }
}
/// MansionGrid.recursiveCorridor.
fn corridor(g: &mut Grid, r: &mut Rng, i: i32, j: i32, d: u8, k: i32) {
    if k <= 0 { return; }
    let (dx, dz) = step(d);
    g.set(i, j, 1);
    g.setif(i + dx, j + dz, 0, 1);
    for _ in 0..8 {
        let d2 = [S, W, N, E][r.next_int_b(4) as usize];
        if d2 != opp(d) && (d2 != E || !r.next_bool()) {
            let (m, n) = (i + dx, j + dz);
            let (x2, z2) = step(d2);
            if g.get(m + x2, n + z2) == 0 && g.get(m + x2 * 2, n + z2 * 2) == 0 {
                corridor(g, r, i + dx + x2, j + dz + z2, d2, k - 1);
                break;
            }
        }
    }
    let (a, b) = (step(cw(d)), step(ccw(d)));
    g.setif(i + a.0, j + a.1, 0, 2);
    g.setif(i + b.0, j + b.1, 0, 2);
    g.setif(i + dx + a.0, j + dz + a.1, 0, 2);
    g.setif(i + dx + b.0, j + dz + b.1, 0, 2);
    g.setif(i + dx * 2, j + dz * 2, 0, 2);
    g.setif(i + a.0 * 2, j + a.1 * 2, 0, 2);
    g.setif(i + b.0 * 2, j + b.1 * 2, 0, 2);
}
/// MansionGrid.cleanEdges.
fn clean_edges(g: &mut Grid) -> bool {
    let mut bl = false;
    for i in 0..g.h { for j in 0..g.w {
        if g.get(j, i) != 0 { continue; }
        let h = |a: i32, b: i32| is_house(g, a, b) as i32;
        let k = h(j + 1, i) + h(j - 1, i) + h(j, i + 1) + h(j, i - 1);
        if k >= 3 { g.set(j, i, 2); bl = true; }
        else if k == 2 {
            let l = h(j + 1, i + 1) + h(j - 1, i + 1) + h(j + 1, i - 1) + h(j - 1, i - 1);
            if l <= 1 { g.set(j, i, 2); bl = true; }
        }
    } }
    bl
}
/// MansionGrid.identifyRooms.
fn identify_rooms(g: &Grid, g2: &mut Grid, r: &mut Rng) {
    let mut list = vec![];
    for i in 0..g.h { for j in 0..g.w { if g.get(j, i) == 2 { list.push((j, i)); } } }
    crate::wg::feature::place::shuffle(&mut list, r);
    let mut i = 10;
    for (k, l) in list {
        if g2.get(k, l) != 0 { continue; }
        let (mut m, mut n, mut o, mut p, mut q) = (k, k, l, l, 65536);
        if g2.get(k + 1, l) == 0 && g2.get(k, l + 1) == 0 && g2.get(k + 1, l + 1) == 0 && g.get(k + 1, l) == 2 && g.get(k, l + 1) == 2 && g.get(k + 1, l + 1) == 2 {
            n = k + 1; p = l + 1; q = 262144;
        } else if g2.get(k - 1, l) == 0 && g2.get(k, l + 1) == 0 && g2.get(k - 1, l + 1) == 0 && g.get(k - 1, l) == 2 && g.get(k, l + 1) == 2 && g.get(k - 1, l + 1) == 2 {
            m = k - 1; p = l + 1; q = 262144;
        } else if g2.get(k - 1, l) == 0 && g2.get(k, l - 1) == 0 && g2.get(k - 1, l - 1) == 0 && g.get(k - 1, l) == 2 && g.get(k, l - 1) == 2 && g.get(k - 1, l - 1) == 2 {
            m = k - 1; o = l - 1; q = 262144;
        } else if g2.get(k + 1, l) == 0 && g.get(k + 1, l) == 2 { n = k + 1; q = 131072; }
        else if g2.get(k, l + 1) == 0 && g.get(k, l + 1) == 2 { p = l + 1; q = 131072; }
        else if g2.get(k - 1, l) == 0 && g.get(k - 1, l) == 2 { m = k - 1; q = 131072; }
        else if g2.get(k, l - 1) == 0 && g.get(k, l - 1) == 2 { o = l - 1; q = 131072; }
        let mut rr = if r.next_bool() { m } else { n };
        let mut s = if r.next_bool() { o } else { p };
        let mut t = 2097152;
        if !g.edges_to(rr, s, 1) {
            rr = if rr == m { n } else { m };
            s = if s == o { p } else { o };
            if !g.edges_to(rr, s, 1) {
                s = if s == o { p } else { o };
                if !g.edges_to(rr, s, 1) {
                    rr = if rr == m { n } else { m };
                    s = if s == o { p } else { o };
                    if !g.edges_to(rr, s, 1) { t = 0; rr = m; s = o; }
                }
            }
        }
        for u in o..=p { for v in m..=n { g2.set(v, u, if v == rr && u == s { 1048576 | t | q | i } else { q | i }); } }
        i += 1;
    }
}

/// A WoodlandMansionPiece before it becomes a Piece: template name, position, rotation, mirror.
struct Mp { name: String, pos: [i32; 3], rot: u8, mirror: u8 }
struct Pd { pos: [i32; 3], rot: u8, wall: &'static str }
/// MansionPiecePlacer.
struct Placer<'r> { r: &'r mut Rng, sx: i32, sy: i32, list: Vec<Mp> }
impl Placer<'_> {
    fn add(&mut self, name: &str, pos: [i32; 3], rot: u8) { self.add_m(name, pos, rot, 0); }
    fn add_m(&mut self, name: &str, pos: [i32; 3], rot: u8, mirror: u8) { self.list.push(Mp { name: name.to_string(), pos, rot: rot & 3, mirror }); }
    fn wall_piece(&mut self, pd: &mut Pd) {
        let p = rel(pd.pos, rd(pd.rot, E), 7);
        self.add(pd.wall, p, pd.rot);
        pd.pos = rel(pd.pos, rd(pd.rot, S), 8);
    }
    fn turn(&mut self, pd: &mut Pd) {
        pd.pos = rel(pd.pos, rd(pd.rot, S), -1);
        self.add("wall_corner", pd.pos, pd.rot);
        pd.pos = rel(pd.pos, rd(pd.rot, S), -7);
        pd.pos = rel(pd.pos, rd(pd.rot, W), -6);
        pd.rot = (pd.rot + 1) & 3;
    }
    fn inner_turn(&mut self, pd: &mut Pd) {
        pd.pos = rel(pd.pos, rd(pd.rot, S), 6);
        pd.pos = rel(pd.pos, rd(pd.rot, E), 8);
        pd.rot = (pd.rot + 3) & 3;
    }
    fn outer_walls(&mut self, pd: &mut Pd, g: &Grid, mut d: u8, i: i32, j: i32, k: i32, l: i32) {
        let (mut m, mut n, d0) = (i, j, d);
        loop {
            let (dx, dz) = step(d);
            if !is_house(g, m + dx, n + dz) {
                self.turn(pd);
                d = cw(d);
                if m != k || n != l || d0 != d { self.wall_piece(pd); }
            } else if is_house(g, m + dx + step(ccw(d)).0, n + dz + step(ccw(d)).1) {
                self.inner_turn(pd);
                m += dx;
                n += dz;
                d = ccw(d);
            } else {
                m += dx;
                n += dz;
                if m != k || n != l || d0 != d { self.wall_piece(pd); }
            }
            if !(m != k || n != l || d0 != d) { break; }
        }
    }
    fn cell(&self, p: [i32; 3], rot: u8, i: i32, j: i32) -> [i32; 3] { rel(rel(p, rd(rot, S), 8 + (i - self.sy) * 8), rd(rot, E), (j - self.sx) * 8) }
    fn roof(&mut self, bp: [i32; 3], rot: u8, g: &Grid, g2: Option<&Grid>) {
        let h = |a: i32, b: i32| is_house(g, a, b);
        for i in 0..g.h { for j in 0..g.w {
            let p2 = self.cell(bp, rot, i, j);
            let bl = g2.is_some_and(|t| is_house(t, j, i));
            if h(j, i) && !bl {
                self.add("roof", up(p2, 3), rot);
                if !h(j + 1, i) { self.add("roof_front", rel(p2, rd(rot, E), 6), rot); }
                if !h(j - 1, i) { self.add("roof_front", rel(rel(p2, rd(rot, E), 0), rd(rot, S), 7), rot + 2); }
                if !h(j, i - 1) { self.add("roof_front", rel(p2, rd(rot, W), 1), rot + 3); }
                if !h(j, i + 1) { self.add("roof_front", rel(rel(p2, rd(rot, E), 6), rd(rot, S), 6), rot + 1); }
            }
        } }
        if let Some(t) = g2 {
            for i in 0..g.h { for jx in 0..g.w {
                let p = self.cell(bp, rot, i, jx);
                if h(jx, i) && is_house(t, jx, i) {
                    if !h(jx + 1, i) { self.add("small_wall", rel(p, rd(rot, E), 7), rot); }
                    if !h(jx - 1, i) { self.add("small_wall", rel(rel(p, rd(rot, W), 1), rd(rot, S), 6), rot + 2); }
                    if !h(jx, i - 1) { self.add("small_wall", rel(rel(p, rd(rot, W), 0), rd(rot, N), 1), rot + 3); }
                    if !h(jx, i + 1) { self.add("small_wall", rel(rel(p, rd(rot, E), 6), rd(rot, S), 7), rot + 1); }
                    if !h(jx + 1, i) {
                        if !h(jx, i - 1) { self.add("small_wall_corner", rel(rel(p, rd(rot, E), 7), rd(rot, N), 2), rot); }
                        if !h(jx, i + 1) { self.add("small_wall_corner", rel(rel(p, rd(rot, E), 8), rd(rot, S), 7), rot + 1); }
                    }
                    if !h(jx - 1, i) {
                        if !h(jx, i - 1) { self.add("small_wall_corner", rel(rel(p, rd(rot, W), 2), rd(rot, N), 1), rot + 3); }
                        if !h(jx, i + 1) { self.add("small_wall_corner", rel(rel(p, rd(rot, W), 1), rd(rot, S), 8), rot + 2); }
                    }
                }
            } }
        }
        for i in 0..g.h { for j in 0..g.w {
            let p = self.cell(bp, rot, i, j);
            let bl = g2.is_some_and(|t| is_house(t, j, i));
            if !(h(j, i) && !bl) { continue; }
            if !h(j + 1, i) {
                let p3 = rel(p, rd(rot, E), 6);
                if !h(j, i + 1) { self.add("roof_corner", rel(p3, rd(rot, S), 6), rot); }
                else if h(j + 1, i + 1) { self.add("roof_inner_corner", rel(p3, rd(rot, S), 5), rot); }
                if !h(j, i - 1) { self.add("roof_corner", p3, rot + 3); }
                else if h(j + 1, i - 1) { self.add("roof_inner_corner", rel(rel(p, rd(rot, E), 9), rd(rot, N), 2), rot + 1); }
            }
            if !h(j - 1, i) {
                let p3 = rel(rel(p, rd(rot, E), 0), rd(rot, S), 0);
                if !h(j, i + 1) { self.add("roof_corner", rel(p3, rd(rot, S), 6), rot + 1); }
                else if h(j - 1, i + 1) { self.add("roof_inner_corner", rel(rel(p3, rd(rot, S), 8), rd(rot, W), 3), rot + 3); }
                if !h(j, i - 1) { self.add("roof_corner", p3, rot + 2); }
                else if h(j - 1, i - 1) { self.add("roof_inner_corner", rel(p3, rd(rot, S), 1), rot + 2); }
            }
        } }
    }
    // FloorRoomCollection by floor (0: FirstFloorRoomCollection, 1 and 2: SecondFloorRoomCollection)
    fn r1x1(&mut self, f: usize) -> String { if f == 0 { format!("1x1_a{}", self.r.next_int_b(5) + 1) } else { format!("1x1_b{}", self.r.next_int_b(4) + 1) } }
    fn r1x1_secret(&mut self) -> String { format!("1x1_as{}", self.r.next_int_b(4) + 1) }
    fn r1x2_side(&mut self, f: usize, bl: bool) -> String {
        if f == 0 { format!("1x2_a{}", self.r.next_int_b(9) + 1) } else if bl { "1x2_c_stairs".into() } else { format!("1x2_c{}", self.r.next_int_b(4) + 1) }
    }
    fn r1x2_front(&mut self, f: usize, bl: bool) -> String {
        if f == 0 { format!("1x2_b{}", self.r.next_int_b(5) + 1) } else if bl { "1x2_d_stairs".into() } else { format!("1x2_d{}", self.r.next_int_b(5) + 1) }
    }
    fn r1x2_secret(&mut self, f: usize) -> String { if f == 0 { format!("1x2_s{}", self.r.next_int_b(2) + 1) } else { format!("1x2_se{}", self.r.next_int_b(1) + 1) } }
    fn r2x2(&mut self, f: usize) -> String { if f == 0 { format!("2x2_a{}", self.r.next_int_b(4) + 1) } else { format!("2x2_b{}", self.r.next_int_b(5) + 1) } }
    fn room_1x1(&mut self, bp: [i32; 3], rot: u8, d: u8, f: usize) {
        let mut rot2 = 0u8;
        let mut name = self.r1x1(f);
        if d != E {
            if d == N { rot2 = 3; } else if d == W { rot2 = 2; } else if d == S { rot2 = 1; } else { name = self.r1x1_secret(); }
        }
        // StructureTemplate.getZeroPositionWithTransform(1, 0, 0, NONE, rot2, 7, 7), then BlockPos.rotate(rotation)
        let z = match rot2 { 3 => [1, 0, 6], 1 => [7, 0, 0], 2 => [7, 0, 6], _ => [1, 0, 0] };
        let rot3 = (rot2 + rot) & 3;
        let z = match rot { 1 => [-z[2], 0, z[0]], 2 => [-z[0], 0, -z[2]], 3 => [z[2], 0, -z[0]], _ => z };
        self.add(&name, [bp[0] + z[0], bp[1], bp[2] + z[2]], rot3);
    }
    fn room_1x2(&mut self, bp: [i32; 3], rot: u8, d: u8, d2: u8, f: usize, bl: bool) {
        let (e, s, w, n) = (rd(rot, E), rd(rot, S), rd(rot, W), rd(rot, N));
        match (d2, d) {
            (E, S) => { let x = self.r1x2_side(f, bl); self.add(&x, rel(bp, e, 1), rot); }
            (E, N) => { let x = self.r1x2_side(f, bl); self.add_m(&x, rel(rel(bp, e, 1), s, 6), rot, 1); }
            (W, N) => { let x = self.r1x2_side(f, bl); self.add(&x, rel(rel(bp, e, 7), s, 6), rot + 2); }
            (W, S) => { let x = self.r1x2_side(f, bl); self.add_m(&x, rel(bp, e, 7), rot, 2); }
            (S, E) => { let x = self.r1x2_side(f, bl); self.add_m(&x, rel(bp, e, 1), rot + 1, 1); }
            (S, W) => { let x = self.r1x2_side(f, bl); self.add(&x, rel(bp, e, 7), rot + 1); }
            (N, W) => { let x = self.r1x2_side(f, bl); self.add_m(&x, rel(rel(bp, e, 7), s, 6), rot + 1, 2); }
            (N, E) => { let x = self.r1x2_side(f, bl); self.add(&x, rel(rel(bp, e, 1), s, 6), rot + 3); }
            (S, N) => { let x = self.r1x2_front(f, bl); self.add(&x, rel(rel(bp, e, 1), n, 8), rot); }
            (N, S) => { let x = self.r1x2_front(f, bl); self.add(&x, rel(rel(bp, e, 7), s, 14), rot + 2); }
            (W, E) => { let x = self.r1x2_front(f, bl); self.add(&x, rel(bp, e, 15), rot + 1); }
            (E, W) => { let x = self.r1x2_front(f, bl); self.add(&x, rel(rel(bp, w, 7), s, 6), rot + 3); }
            (UP, E) => { let x = self.r1x2_secret(f); self.add(&x, rel(bp, e, 15), rot + 1); }
            (UP, S) => { let x = self.r1x2_secret(f); self.add(&x, rel(rel(bp, e, 1), n, 0), rot); }
            _ => {}
        }
    }
    fn room_2x2(&mut self, bp: [i32; 3], rot: u8, d: u8, d2: u8, f: usize) {
        let (i, j, rot2, mirror) = match (d2, d) {
            (E, S) => (-7, 0, rot, 0),
            (E, N) => (-7, 6, rot, 1),
            (N, E) => (1, 14, rot + 3, 0),
            (N, W) => (7, 14, rot + 3, 1),
            (S, W) => (7, -8, rot + 1, 0),
            (S, E) => (1, -8, rot + 1, 1),
            (W, N) => (15, 6, rot + 2, 0),
            (W, S) => (15, 0, rot, 2),
            _ => (0, 0, rot, 0),
        };
        let p = rel(rel(bp, rd(rot, E), i), rd(rot, S), j);
        let x = self.r2x2(f);
        self.add_m(&x, p, rot2, mirror);
    }
    fn create(&mut self, bp: [i32; 3], rot: u8, mg: &MGrid) {
        let mut pd = Pd { pos: bp, rot, wall: "wall_flat" };
        // entrance
        self.add("entrance", rel(pd.pos, rd(pd.rot, W), 9), pd.rot);
        pd.pos = rel(pd.pos, rd(pd.rot, S), 16);
        let mut pd2 = Pd { pos: up(pd.pos, 8), rot: pd.rot, wall: "wall_window" };
        let (g, g2) = (&mg.base, &mg.third);
        self.sx = mg.ex + 1;
        self.sy = mg.ey + 1;
        let (i, j) = (mg.ex + 1, mg.ey);
        let (sx, sy) = (self.sx, self.sy);
        self.outer_walls(&mut pd, g, S, sx, sy, i, j);
        self.outer_walls(&mut pd2, g, S, sx, sy, i, j);
        let mut pd3 = Pd { pos: up(pd.pos, 19), rot: pd.rot, wall: "wall_window" };
        'found: for k in 0..g2.h { for l in (0..g2.w).rev() {
            if is_house(g2, l, k) {
                pd3.pos = rel(pd3.pos, rd(rot, S), 8 + (k - sy) * 8);
                pd3.pos = rel(pd3.pos, rd(rot, E), (l - sx) * 8);
                self.wall_piece(&mut pd3);
                self.outer_walls(&mut pd3, g2, S, l, k, l, k);
                break 'found;
            }
        } }
        self.roof(up(bp, 16), rot, g, Some(g2));
        self.roof(up(bp, 27), rot, g2, None);
        for lx in 0..3usize {
            let p2 = up(bp, 8 * lx as i32 + if lx == 2 { 3 } else { 0 });
            let g3 = &mg.rooms[lx];
            let g4 = if lx == 2 { g2 } else { g };
            let (cs, cw_) = if lx == 0 { ("carpet_south_1", "carpet_west_1") } else { ("carpet_south_2", "carpet_west_2") };
            let corr = |a: i32, b: i32| g4.get(a, b) == 1 || (g3.get(a, b) & CORR) == CORR;
            for m in 0..g4.h { for n in 0..g4.w {
                if g4.get(n, m) != 1 { continue; }
                let p3 = self.cell(p2, rot, m, n);
                self.add("corridor_floor", p3, rot);
                if corr(n, m - 1) { self.add("carpet_north", up(rel(p3, rd(rot, E), 1), 1), rot); }
                if corr(n + 1, m) { self.add("carpet_east", up(rel(rel(p3, rd(rot, S), 1), rd(rot, E), 5), 1), rot); }
                if corr(n, m + 1) { self.add(cs, rel(rel(p3, rd(rot, S), 5), rd(rot, W), 1), rot); }
                if corr(n - 1, m) { self.add(cw_, rel(rel(p3, rd(rot, W), 1), rd(rot, N), 1), rot); }
            } }
            let (s3, s4) = if lx == 0 { ("indoors_wall_1", "indoors_door_1") } else { ("indoors_wall_2", "indoors_door_2") };
            for o in 0..g4.h { for p in 0..g4.w {
                let mut bl2 = lx == 2 && g4.get(p, o) == 3;
                if !(g4.get(p, o) == 2 || bl2) { continue; }
                let q = g3.get(p, o);
                let r = q & 983040;
                let s = q & 65535;
                bl2 = bl2 && (q & CORR) == CORR;
                let mut list2 = vec![];
                if q & 2097152 == 2097152 { for d in [N, E, S, W] { let (x, z) = step(d); if g4.get(p + x, o + z) == 1 { list2.push(d); } } }
                let d2 = if !list2.is_empty() { list2[self.r.next_int_b(list2.len() as i32) as usize] } else if q & 1048576 == 1048576 { UP } else { NONE };
                let p4 = rel(rel(p2, rd(rot, S), 8 + (o - sy) * 8), rd(rot, E), -1 + (p - sx) * 8);
                if is_house(g4, p - 1, o) && !mg.is_room_id(p - 1, o, lx, s) { self.add(if d2 == W { s4 } else { s3 }, p4, rot); }
                if g4.get(p + 1, o) == 1 && !bl2 { self.add(if d2 == E { s4 } else { s3 }, rel(p4, rd(rot, E), 8), rot); }
                if is_house(g4, p, o + 1) && !mg.is_room_id(p, o + 1, lx, s) {
                    self.add(if d2 == S { s4 } else { s3 }, rel(rel(p4, rd(rot, S), 7), rd(rot, E), 7), rot + 1);
                }
                if g4.get(p, o - 1) == 1 && !bl2 { self.add(if d2 == N { s4 } else { s3 }, rel(rel(p4, rd(rot, N), 1), rd(rot, E), 7), rot + 1); }
                if r == 65536 { self.room_1x1(p4, rot, d2, lx); }
                else if r == 131072 && d2 != NONE {
                    let d3 = mg.room_1x2_dir(p, o, lx, s);
                    self.room_1x2(p4, rot, d3, d2, lx, q & 4194304 == 4194304);
                } else if r == 262144 && d2 != NONE && d2 != UP {
                    let mut d3 = cw(d2);
                    let (x, z) = step(d3);
                    if !mg.is_room_id(p + x, o + z, lx, s) { d3 = opp(d3); }
                    self.room_2x2(p4, rot, d3, d2, lx);
                } else if r == 262144 && d2 == UP {
                    self.add_m("2x2_s1", rel(p4, rd(rot, E), 1), rot, 0);
                }
            } }
        }
    }
}

/// WoodlandMansionStructure.findGenerationPoint and generatePieces.
pub fn find<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let rot = ctx.rng.next_int_b(4) as u8;
    let (i, j) = match rot { 1 => (-5, 5), 2 => (-5, -5), 3 => (5, -5), _ => (5, 5) };
    let (k, l) = ((ctx.cx << 4) + 7, (ctx.cz << 4) + 7);
    let y = ctx.lowest_y(k, l, i, j);
    if y < 60 { return None; }
    let pos = [k, y, l];
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| pieces(&mut ctx.rng, pos, rot)) })
}
/// WoodlandMansionPieces.generateMansion: the grid, then the placer, on the same random.
pub fn pieces(r: &mut Rng, pos: [i32; 3], rot: u8) -> Vec<Piece> {
    let mg = MGrid::new(r);
    let mut pl = Placer { r, sx: 0, sy: 0, list: vec![] };
    pl.create(pos, rot, &mg);
    pl.list.into_iter().map(|m| {
        let name = format!("minecraft:woodland_mansion/{}", m.name);
        let size = template_size(&name).unwrap_or([1, 1, 1]);
        Piece { id: "minecraft:wmp", bb: template_box(m.pos, m.rot, [0, 0, 0], m.mirror, size), o: Some(Dir::North), depth: 0,
            k: K::Template { name, pos: m.pos, rot: m.rot, mirror: m.mirror, pivot: [0, 0, 0], x: Tx::None } }
    }).collect()
}

/// WoodlandMansionPiece.handleDataMarker: the chests (facing turned by the rotation only, createChest with the woodland_mansion table);
/// "Mage", "Warrior" and "Group of Allays" spawn their mobs (the sink's Marker: the allays' count and every finalizeSpawn draw on the
/// WorldGenRegion's random, which the server holds) and clear the marker's cell.
pub fn marker(w: &mut World, m: &str, q: [i32; 3], r: &mut Rng, bb: &BB, rot: u8, sink: &mut super::tmpl::Sink) {
    let b = bs();
    if let Some(side) = m.strip_prefix("Chest") {
        let mut s = b.id("chest");
        let d = match side { "West" => Some(W), "East" => Some(E), "South" => Some(S), "North" => Some(N), _ => None };
        if let Some(d) = d { s = b.set(s, "facing", ["north", "east", "south", "west"][rd(rot, d) as usize]); }
        let p = (q[0], q[1], q[2]);
        if !super::pieces::inside(bb, p) || b.name(w.get(p)) == "chest" { return; }
        w.set(p, s);
        let seed = r.next_long();
        sink.block_entities.push((q, crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str("minecraft:chests/woodland_mansion".into())),
            ("LootTableSeed", crate::nbt::N::Long(seed))])));
    } else if matches!(m, "Mage" | "Warrior" | "Group of Allays") {
        // the mobs (unit W9: made by the server with the region's random), then the marker's cell cleared
        // (once: the marker inside the chunk being decorated; StructureTemplate.filterBlocks keeps the settings' box only)
        let id = match m { "Mage" => "minecraft:evoker", "Warrior" => "minecraft:vindicator", _ => "minecraft:allay" };
        if super::pieces::inside(bb, (q[0], q[1], q[2])) { sink.entities.push((id.into(), [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5], super::tmpl::How::Marker(m.to_string()))); }
        w.set((q[0], q[1], q[2]), b.air);
    }
}

/// WoodlandMansionStructure.afterPlace: below the pieces' lowest y, every column whose cell at that y is not empty and inside a piece is
/// filled with cobblestone down through air and liquids.
pub fn after_place(w: &mut World, pieces: &[Piece], bb: &BB) {
    let Some(b2) = super::encapsulate(pieces.iter().map(|p| &p.bb)) else { return };
    let b = bs();
    let i = w.min_y();
    let j = b2[1];
    let cob = b.id("cobblestone");
    for k in bb[0]..=bb[3] { for l in bb[2]..=bb[5] {
        let p = (k, j, l);
        if b.air(w.get(p)) || !super::pieces::inside(&b2, p) || !pieces.iter().any(|x| super::pieces::inside(&x.bb, p)) { continue; }
        let mut m = j - 1;
        while m > i {
            let s = w.get((k, m, l));
            if !b.air(s) && !matches!(b.name(s), "water" | "lava") { break; }
            w.set((k, m, l), cob);
            m -= 1;
        }
    } }
}
