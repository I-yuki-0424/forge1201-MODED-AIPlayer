//! NetherFortressStructure.findGenerationPoint / generatePieces and NetherFortressPieces' piece generation: the bridge and castle piece
//! weights with their place counts, generatePiece (five tries, then a BridgeEndFiller), generateAndAddPiece (112 blocks from the start),
//! generateChildForward/Left/Right, every piece's createPiece box (orientBox, isOkBox: minY > 10) and addChildren, the pending children
//! drawn at random, and moveInsideHeights(48, 70).
use super::{collides, make_box, move_inside_heights, orient_box, Ctx, Dir, Piece, Stub, BB, K};
use crate::wg::rand::Rng;

/// The piece classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nf {
    BridgeStraight, BridgeCrossing, RoomCrossing, StairsRoom, MonsterThrone, CastleEntrance, CastleSmallCorridor, CastleSmallCorridorCrossing,
    CastleSmallCorridorRightTurn, CastleSmallCorridorLeftTurn, CastleCorridorStairs, CastleCorridorTBalcony, CastleStalkRoom, BridgeEndFiller, Start,
}
impl Nf {
    pub fn id(self) -> &'static str {
        match self {
            Nf::BridgeStraight => "minecraft:nebs", Nf::BridgeCrossing => "minecraft:nebcr", Nf::RoomCrossing => "minecraft:nerc",
            Nf::StairsRoom => "minecraft:nesr", Nf::MonsterThrone => "minecraft:nemt", Nf::CastleEntrance => "minecraft:nece",
            Nf::CastleSmallCorridor => "minecraft:nesc", Nf::CastleSmallCorridorCrossing => "minecraft:nescsc",
            Nf::CastleSmallCorridorRightTurn => "minecraft:nescrt", Nf::CastleSmallCorridorLeftTurn => "minecraft:nesclt",
            Nf::CastleCorridorStairs => "minecraft:neccs", Nf::CastleCorridorTBalcony => "minecraft:nectb", Nf::CastleStalkRoom => "minecraft:necsr",
            Nf::BridgeEndFiller => "minecraft:nebef",
            // the StartPiece is a BridgeCrossing subclass registered under the crossing's type
            Nf::Start => "minecraft:nebcr",
        }
    }
    /// The createPiece box: orientBox offsets and sizes.
    fn shape(self) -> (i32, i32, i32, i32, i32, i32) {
        match self {
            Nf::BridgeStraight => (-1, -3, 0, 5, 10, 19),
            Nf::BridgeCrossing | Nf::Start => (-8, -3, 0, 19, 10, 19),
            Nf::RoomCrossing => (-2, 0, 0, 7, 9, 7),
            Nf::StairsRoom => (-2, 0, 0, 7, 11, 7),
            Nf::MonsterThrone => (-2, 0, 0, 7, 8, 9),
            Nf::CastleEntrance | Nf::CastleStalkRoom => (-5, -3, 0, 13, 14, 13),
            Nf::CastleSmallCorridor | Nf::CastleSmallCorridorCrossing | Nf::CastleSmallCorridorRightTurn | Nf::CastleSmallCorridorLeftTurn => (-1, 0, 0, 5, 7, 5),
            Nf::CastleCorridorStairs => (-1, -7, 0, 5, 14, 10),
            Nf::CastleCorridorTBalcony => (-3, 0, 0, 9, 7, 9),
            Nf::BridgeEndFiller => (-1, -3, 0, 5, 10, 8),
        }
    }
}

/// PieceWeight with its placeCount.
#[derive(Clone, Debug)]
struct W { kind: Nf, weight: i32, count: i32, max: i32, in_row: bool }
impl W {
    fn new(kind: Nf, weight: i32, max: i32, in_row: bool) -> W { W { kind, weight, count: 0, max, in_row } }
    fn can_place(&self) -> bool { self.max == 0 || self.count < self.max }
}
/// StartPiece's state: previousPiece (by class: the weights are shared objects, one per class), the two lists, pendingChildren.
struct St { start: BB, prev: Option<Nf>, bridge: Vec<W>, castle: Vec<W>, pending: Vec<usize> }

pub fn find<'b>(ctx: &mut Ctx) -> Stub<'b> {
    let (cx, cz) = (ctx.cx, ctx.cz);
    Stub { pos: [cx << 4, 64, cz << 4], build: Box::new(move |ctx: &mut Ctx| generate(&mut ctx.rng, (cx << 4) + 2, (cz << 4) + 2)) }
}

fn generate(r: &mut Rng, x: i32, z: i32) -> Vec<Piece> {
    let d = Dir::random(r);
    let b = make_box(x, 64, z, d, 19, 10, 19);
    let mut pieces = vec![Piece { id: Nf::Start.id(), bb: b, o: Some(d), depth: 0, k: K::Nf { kind: Nf::Start, chest: false, seed: 0 } }];
    let mut st = St {
        start: b, prev: None,
        bridge: vec![W::new(Nf::BridgeStraight, 30, 0, true), W::new(Nf::BridgeCrossing, 10, 4, false), W::new(Nf::RoomCrossing, 10, 4, false),
            W::new(Nf::StairsRoom, 10, 3, false), W::new(Nf::MonsterThrone, 5, 2, false), W::new(Nf::CastleEntrance, 5, 1, false)],
        castle: vec![W::new(Nf::CastleSmallCorridor, 25, 0, true), W::new(Nf::CastleSmallCorridorCrossing, 15, 5, false),
            W::new(Nf::CastleSmallCorridorRightTurn, 5, 10, false), W::new(Nf::CastleSmallCorridorLeftTurn, 5, 10, false),
            W::new(Nf::CastleCorridorStairs, 10, 3, true), W::new(Nf::CastleCorridorTBalcony, 7, 2, false), W::new(Nf::CastleStalkRoom, 5, 2, false)],
        pending: vec![],
    };
    children(&mut pieces, &mut st, 0, r);
    while !st.pending.is_empty() {
        let i = r.next_int_b(st.pending.len() as i32) as usize;
        let p = st.pending.remove(i);
        children(&mut pieces, &mut st, p, r);
    }
    move_inside_heights(&mut pieces, r, 48, 70);
    pieces
}

/// createPiece of a class (the constructors that draw: BridgeEndFiller.selfSeed, the turns' isNeedingChest).
#[allow(clippy::too_many_arguments)]
fn create(pieces: &[Piece], kind: Nf, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) -> Option<Piece> {
    let (a, b, c, w, h, dd) = kind.shape();
    let bx = orient_box(i, j, k, a, b, c, w, h, dd, d);
    if bx[1] <= 10 || collides(pieces, &bx) { return None; }
    let (mut chest, mut seed) = (false, 0);
    match kind {
        Nf::BridgeEndFiller => seed = r.next_int(),
        Nf::CastleSmallCorridorRightTurn | Nf::CastleSmallCorridorLeftTurn => chest = r.next_int_b(3) == 0,
        _ => {}
    }
    Some(Piece { id: kind.id(), bb: bx, o: Some(d), depth: l, k: K::Nf { kind, chest, seed } })
}

/// NetherBridgePiece.generatePiece.
#[allow(clippy::too_many_arguments)]
fn generate_piece(pieces: &[Piece], st: &mut St, castle: bool, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) -> Option<Piece> {
    let list = if castle { &st.castle } else { &st.bridge };
    // updatePieceWeight
    let any = list.iter().any(|w| w.max > 0 && w.count < w.max);
    let m: i32 = if any { list.iter().map(|w| w.weight).sum() } else { -1 };
    let ok = m > 0 && l <= 30;
    let mut n = 0;
    while n < 5 && ok {
        n += 1;
        let mut o = r.next_int_b(m);
        let len = if castle { st.castle.len() } else { st.bridge.len() };
        for wi in 0..len {
            let w = if castle { &st.castle[wi] } else { &st.bridge[wi] };
            o -= w.weight;
            if o < 0 {
                if !w.can_place() || (Some(w.kind) == st.prev && !w.in_row) { break; }
                let kind = w.kind;
                if let Some(p) = create(pieces, kind, r, i, j, k, d, l) {
                    let list = if castle { &mut st.castle } else { &mut st.bridge };
                    list[wi].count += 1;
                    st.prev = Some(kind);
                    if !list[wi].can_place() { list.remove(wi); }
                    return Some(p);
                }
            }
        }
    }
    create(pieces, Nf::BridgeEndFiller, r, i, j, k, d, l)
}

/// NetherBridgePiece.generateAndAddPiece (the far case makes a BridgeEndFiller that is not added, but its draw happens).
#[allow(clippy::too_many_arguments)]
fn add(pieces: &mut Vec<Piece>, st: &mut St, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32, castle: bool) {
    if (i - st.start[0]).abs() <= 112 && (k - st.start[2]).abs() <= 112 {
        if let Some(p) = generate_piece(pieces, st, castle, r, i, j, k, d, l + 1) {
            pieces.push(p);
            st.pending.push(pieces.len() - 1);
        }
    } else {
        create(pieces, Nf::BridgeEndFiller, r, i, j, k, d, l);
    }
}
fn forward(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32, castle: bool) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North => add(pieces, st, r, b[0] + i, b[1] + j, b[2] - 1, d, g, castle),
        Dir::South => add(pieces, st, r, b[0] + i, b[1] + j, b[5] + 1, d, g, castle),
        Dir::West => add(pieces, st, r, b[0] - 1, b[1] + j, b[2] + i, d, g, castle),
        Dir::East => add(pieces, st, r, b[3] + 1, b[1] + j, b[2] + i, d, g, castle),
    }
}
fn left(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32, castle: bool) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North | Dir::South => add(pieces, st, r, b[0] - 1, b[1] + i, b[2] + j, Dir::West, g, castle),
        Dir::West | Dir::East => add(pieces, st, r, b[0] + j, b[1] + i, b[2] - 1, Dir::North, g, castle),
    }
}
fn right(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng, i: i32, j: i32, castle: bool) {
    let (b, o, g) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let Some(d) = o else { return };
    match d {
        Dir::North | Dir::South => add(pieces, st, r, b[3] + 1, b[1] + i, b[2] + j, Dir::East, g, castle),
        Dir::West | Dir::East => add(pieces, st, r, b[0] + j, b[1] + i, b[5] + 1, Dir::South, g, castle),
    }
}

/// addChildren of piece `idx`.
fn children(pieces: &mut Vec<Piece>, st: &mut St, idx: usize, r: &mut Rng) {
    let K::Nf { kind, .. } = pieces[idx].k else { return };
    match kind {
        Nf::BridgeCrossing | Nf::Start => {
            forward(pieces, st, idx, r, 8, 3, false);
            left(pieces, st, idx, r, 3, 8, false);
            right(pieces, st, idx, r, 3, 8, false);
        }
        Nf::BridgeStraight => forward(pieces, st, idx, r, 1, 3, false),
        Nf::CastleCorridorStairs | Nf::CastleSmallCorridor => forward(pieces, st, idx, r, 1, 0, true),
        Nf::CastleCorridorTBalcony => {
            let i = if matches!(pieces[idx].o, Some(Dir::West) | Some(Dir::North)) { 5 } else { 1 };
            let c = r.next_int_b(8) > 0;
            left(pieces, st, idx, r, 0, i, c);
            let c = r.next_int_b(8) > 0;
            right(pieces, st, idx, r, 0, i, c);
        }
        Nf::CastleEntrance => forward(pieces, st, idx, r, 5, 3, true),
        Nf::CastleSmallCorridorCrossing => {
            forward(pieces, st, idx, r, 1, 0, true);
            left(pieces, st, idx, r, 0, 1, true);
            right(pieces, st, idx, r, 0, 1, true);
        }
        Nf::CastleSmallCorridorLeftTurn => left(pieces, st, idx, r, 0, 1, true),
        Nf::CastleSmallCorridorRightTurn => right(pieces, st, idx, r, 0, 1, true),
        Nf::CastleStalkRoom => {
            forward(pieces, st, idx, r, 5, 3, true);
            forward(pieces, st, idx, r, 5, 11, true);
        }
        Nf::RoomCrossing => {
            forward(pieces, st, idx, r, 2, 0, false);
            left(pieces, st, idx, r, 0, 2, false);
            right(pieces, st, idx, r, 0, 2, false);
        }
        Nf::StairsRoom => right(pieces, st, idx, r, 6, 2, false),
        Nf::MonsterThrone | Nf::BridgeEndFiller => {}
    }
}
