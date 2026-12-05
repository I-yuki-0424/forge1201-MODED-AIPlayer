//! StrongholdStructure.generatePieces (retried with seed + i until a portal room is placed) and StrongholdPieces' piece generation: the piece
//! weights (library deeper than 4, portal room deeper than 5), the imposed five-way crossing after the start's stairs,
//! generatePieceFromSmallDoor with the FillerCorridor fallback, generateAndAddPiece (depth 50, 112 blocks), each piece's createPiece box,
//! its constructor's draws (entry door, the crossing and straight flags, the room type) and addChildren, then moveBelowSeaLevel.
use super::{collides, intersects, make_box, move_below_sea_level, orient_box, Ctx, Dir, Piece, Stub, BB, K};
use crate::wg::rand::Rng;

/// The piece classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sh { Straight, PrisonHall, LeftTurn, RightTurn, RoomCrossing, StraightStairsDown, StairsDown, FiveCrossing, ChestCorridor, Library, PortalRoom, Filler, Start }
impl Sh {
    fn id(self) -> &'static str {
        match self {
            Sh::Straight => "minecraft:shs", Sh::PrisonHall => "minecraft:shph", Sh::LeftTurn => "minecraft:shlt", Sh::RightTurn => "minecraft:shrt",
            Sh::RoomCrossing => "minecraft:shrc", Sh::StraightStairsDown => "minecraft:shssd", Sh::StairsDown => "minecraft:shsd",
            Sh::FiveCrossing => "minecraft:sh5c", Sh::ChestCorridor => "minecraft:shcc", Sh::Library => "minecraft:shli", Sh::PortalRoom => "minecraft:shpr",
            Sh::Filler => "minecraft:shfc", Sh::Start => "minecraft:shstart",
        }
    }
}
/// The fields each piece draws in its constructor: entry door (SmallDoorType ordinal), flags (straight left/right, crossing low/high), room type.
#[derive(Clone, Debug, PartialEq)]
pub struct ShData { pub kind: Sh, pub door: u8, pub flags: [bool; 4], pub room: i32, pub tall: bool, pub steps: i32 }

struct W { kind: Sh, weight: i32, count: i32, max: i32 }
impl W {
    fn do_place(&self, l: i32) -> bool {
        let base = self.max == 0 || self.count < self.max;
        match self.kind { Sh::Library => base && l > 4, Sh::PortalRoom => base && l > 5, _ => base }
    }
    fn valid(&self) -> bool { self.max == 0 || self.count < self.max }
}
struct St { start: BB, prev: Option<Sh>, portal: bool, pending: Vec<usize>, cur: Vec<W>, total: i32, imposed: Option<Sh> }

pub fn find<'b>(ctx: &mut Ctx) -> Stub<'b> {
    let (cx, cz) = (ctx.cx, ctx.cz);
    Stub { pos: [cx << 4, 0, cz << 4], build: Box::new(move |ctx: &mut Ctx| {
        let mut i = 0i64;
        loop {
            ctx.rng.set_large_feature_seed(ctx.seed.wrapping_add(i), cx, cz);
            i += 1;
            let mut st = St { start: [0; 6], prev: None, portal: false, pending: vec![], total: 0, imposed: None,
                cur: [(Sh::Straight, 40, 0), (Sh::PrisonHall, 5, 5), (Sh::LeftTurn, 20, 0), (Sh::RightTurn, 20, 0), (Sh::RoomCrossing, 10, 6),
                    (Sh::StraightStairsDown, 5, 5), (Sh::StairsDown, 5, 5), (Sh::FiveCrossing, 5, 4), (Sh::ChestCorridor, 5, 4), (Sh::Library, 10, 2),
                    (Sh::PortalRoom, 20, 1)].map(|(kind, weight, max)| W { kind, weight, count: 0, max }).into_iter().collect() };
            let r = &mut ctx.rng;
            let d = Dir::random(r);
            let b = make_box((cx << 4) + 2, 64, (cz << 4) + 2, d, 5, 11, 5);
            st.start = b;
            let mut pieces = vec![Piece { id: Sh::Start.id(), bb: b, o: Some(d), depth: 0,
                k: K::Sh(ShData { kind: Sh::Start, door: 0, flags: [false; 4], room: 0, tall: false, steps: 0 }) }];
            children(&mut pieces, &mut st, 0, r);
            while !st.pending.is_empty() {
                let j = r.next_int_b(st.pending.len() as i32) as usize;
                let p = st.pending.remove(j);
                children(&mut pieces, &mut st, p, r);
            }
            let (sea, min_y) = (ctx.sea_level(), ctx.min_y());
            move_below_sea_level(&mut pieces, sea, min_y, &mut ctx.rng, 10);
            if !pieces.is_empty() && st.portal { return pieces; }
        }
    }) }
}

fn data(kind: Sh) -> ShData { ShData { kind, door: 0, flags: [false; 4], room: 0, tall: false, steps: 0 } }

/// findAndCreatePieceFactory: the box, the collision check, the constructor's draws.
#[allow(clippy::too_many_arguments)]
fn create(pieces: &[Piece], kind: Sh, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) -> Option<Piece> {
    let ok = |b: &BB| b[1] > 10 && !collides(pieces, b);
    let shape = match kind {
        Sh::Straight | Sh::ChestCorridor => (-1, -1, 0, 5, 5, 7),
        Sh::PrisonHall => (-1, -1, 0, 9, 5, 11),
        Sh::LeftTurn | Sh::RightTurn => (-1, -1, 0, 5, 5, 5),
        Sh::RoomCrossing => (-4, -1, 0, 11, 7, 11),
        Sh::StraightStairsDown => (-1, -7, 0, 5, 11, 8),
        Sh::StairsDown => (-1, -7, 0, 5, 11, 5),
        Sh::FiveCrossing => (-4, -3, 0, 10, 9, 11),
        Sh::PortalRoom => (-4, -1, 0, 11, 8, 16),
        Sh::Library => (-4, -1, 0, 14, 11, 15),
        Sh::Filler | Sh::Start => return None,
    };
    let mut b = orient_box(i, j, k, shape.0, shape.1, shape.2, shape.3, shape.4, shape.5, d);
    if !ok(&b) {
        if kind != Sh::Library { return None; }
        b = orient_box(i, j, k, -4, -1, 0, 14, 6, 15, d);
        if !ok(&b) { return None; }
    }
    let mut x = data(kind);
    if kind != Sh::PortalRoom { x.door = small_door(r); }
    match kind {
        Sh::FiveCrossing => { x.flags = [r.next_bool(), r.next_bool(), r.next_bool(), r.next_int_b(3) > 0]; }
        Sh::Straight => { let a = r.next_int_b(2) == 0; let c = r.next_int_b(2) == 0; x.flags = [a, c, false, false]; }
        Sh::RoomCrossing => x.room = r.next_int_b(5),
        Sh::Library => x.tall = b[4] - b[1] + 1 > 6,
        _ => {}
    }
    Some(Piece { id: kind.id(), bb: b, o: Some(d), depth: l, k: K::Sh(x) })
}
/// StrongholdPiece.randomSmallDoor.
fn small_door(r: &mut Rng) -> u8 { match r.next_int_b(5) { 2 => 1, 3 => 2, 4 => 3, _ => 0 } }

/// generatePieceFromSmallDoor.
#[allow(clippy::too_many_arguments)]
fn from_small_door(pieces: &[Piece], st: &mut St, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) -> Option<Piece> {
    // updatePieceWeight
    let any = st.cur.iter().any(|w| w.max > 0 && w.count < w.max);
    st.total = st.cur.iter().map(|w| w.weight).sum();
    if !any { return None; }
    if let Some(imp) = st.imposed.take() {
        if let Some(p) = create(pieces, imp, r, i, j, k, d, l) { return Some(p); }
    }
    let mut m = 0;
    while m < 5 {
        m += 1;
        let mut n = r.next_int_b(st.total);
        for wi in 0..st.cur.len() {
            n -= st.cur[wi].weight;
            if n < 0 {
                if !st.cur[wi].do_place(l) || Some(st.cur[wi].kind) == st.prev { break; }
                let kind = st.cur[wi].kind;
                if let Some(p) = create(pieces, kind, r, i, j, k, d, l) {
                    st.cur[wi].count += 1;
                    st.prev = Some(kind);
                    if !st.cur[wi].valid() { st.cur.remove(wi); }
                    return Some(p);
                }
            }
        }
    }
    // FillerCorridor.findPieceBox
    let b = orient_box(i, j, k, -1, -1, 0, 5, 5, 4, d);
    let c = pieces.iter().find(|p| intersects(&p.bb, &b))?;
    if c.bb[1] != b[1] { return None; }
    for mm in (1..=2).rev() {
        let bb = orient_box(i, j, k, -1, -1, 0, 5, 5, mm, d);
        if !intersects(&c.bb, &bb) {
            let fb = orient_box(i, j, k, -1, -1, 0, 5, 5, mm + 1, d);
            if fb[1] <= 1 { return None; }
            let mut x = data(Sh::Filler);
            x.steps = if d.z_axis() { fb[5] - fb[2] + 1 } else { fb[3] - fb[0] + 1 };
            return Some(Piece { id: Sh::Filler.id(), bb: fb, o: Some(d), depth: l, k: K::Sh(x) });
        }
    }
    None
}
/// StrongholdPieces.generateAndAddPiece.
#[allow(clippy::too_many_arguments)]
fn add(pieces: &mut Vec<Piece>, st: &mut St, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) {
    if l > 50 { return; }
    if (i - st.start[0]).abs() > 112 || (k - st.start[2]).abs() > 112 { return; }
    if let Some(p) = from_small_door(pieces, st, r, i, j, k, d, l + 1) {
        pieces.push(p);
        st.pending.push(pieces.len() - 1);
    }
}
fn forward(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North => add(pieces, st, r, b[0] + i, b[1] + j, b[2] - 1, d, g),
        Dir::South => add(pieces, st, r, b[0] + i, b[1] + j, b[5] + 1, d, g),
        Dir::West => add(pieces, st, r, b[0] - 1, b[1] + j, b[2] + i, d, g),
        Dir::East => add(pieces, st, r, b[3] + 1, b[1] + j, b[2] + i, d, g),
    }
}
fn left(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North | Dir::South => add(pieces, st, r, b[0] - 1, b[1] + i, b[2] + j, Dir::West, g),
        Dir::West | Dir::East => add(pieces, st, r, b[0] + j, b[1] + i, b[2] - 1, Dir::North, g),
    }
}
fn right(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North | Dir::South => add(pieces, st, r, b[3] + 1, b[1] + i, b[2] + j, Dir::East, g),
        Dir::West | Dir::East => add(pieces, st, r, b[0] + j, b[1] + i, b[5] + 1, Dir::South, g),
    }
}
fn children(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng) {
    let K::Sh(x) = pieces[idx].k.clone() else { return };
    let o = pieces[idx].o;
    match x.kind {
        Sh::Start => { st.imposed = Some(Sh::FiveCrossing); forward(pieces, st, idx, r, 1, 1); }
        Sh::StairsDown | Sh::ChestCorridor | Sh::PrisonHall | Sh::StraightStairsDown => forward(pieces, st, idx, r, 1, 1),
        Sh::Straight => {
            forward(pieces, st, idx, r, 1, 1);
            if x.flags[0] { left(pieces, st, idx, r, 1, 2); }
            if x.flags[1] { right(pieces, st, idx, r, 1, 2); }
        }
        Sh::FiveCrossing => {
            let (mut i, mut j) = (3, 5);
            if matches!(o, Some(Dir::West) | Some(Dir::North)) { i = 8 - i; j = 8 - j; }
            forward(pieces, st, idx, r, 5, 1);
            if x.flags[0] { left(pieces, st, idx, r, i, 1); }
            if x.flags[1] { left(pieces, st, idx, r, j, 7); }
            if x.flags[2] { right(pieces, st, idx, r, i, 1); }
            if x.flags[3] { right(pieces, st, idx, r, j, 7); }
        }
        Sh::LeftTurn => if o != Some(Dir::North) && o != Some(Dir::East) { right(pieces, st, idx, r, 1, 1) } else { left(pieces, st, idx, r, 1, 1) },
        Sh::RightTurn => if o != Some(Dir::North) && o != Some(Dir::East) { left(pieces, st, idx, r, 1, 1) } else { right(pieces, st, idx, r, 1, 1) },
        Sh::RoomCrossing => {
            forward(pieces, st, idx, r, 4, 1);
            left(pieces, st, idx, r, 1, 4);
            right(pieces, st, idx, r, 1, 4);
        }
        Sh::PortalRoom => st.portal = true,
        Sh::Library | Sh::Filler => {}
    }
}
