//! MineshaftStructure.findGenerationPoint / generatePiecesAndAdjust and MineshaftPieces' piece generation (createRandomShaftPiece,
//! generateAndAddPiece, the four piece types' constructors, find*, addChildren), normal and mesa.
use super::{bb, center, collides, move_below_sea_level, moved, offset_vertically, Ctx, Dir, Hm, Piece, Stub, BB, K};
use crate::wg::rand::Rng;

/// The fields of the four piece types.
#[derive(Clone, Debug, PartialEq)]
pub enum Ms {
    /// `spawner`: hasPlacedSpider (set by postProcess, unit W5).
    Corridor { rails: bool, spider: bool, num: i32, spawner: bool },
    /// MineShaftCrossing.direction (the constructor's, not setOrientation: the piece's orientation stays null) and isTwoFloored.
    Crossing { dir: Dir, two: bool },
    Room { entrances: Vec<BB> },
    Stairs,
}

pub fn find<'b>(ctx: &mut Ctx, mesa: bool) -> Stub<'b> {
    ctx.rng.next_double();
    let (cx, cz) = (ctx.cx, ctx.cz);
    let mut pieces = vec![];
    let room = Piece { id: "minecraft:msroom", bb: bb((cx << 4) + 2, 50, (cz << 4) + 2, 0, 0, 0), o: None, depth: 0, k: K::Ms { mesa, v: Ms::Room { entrances: vec![] } } };
    // MineShaftRoom(0, random, x, z, type): the box draws in argument order
    let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
    let a = ctx.rng.next_int_b(6);
    let b = ctx.rng.next_int_b(6);
    let c = ctx.rng.next_int_b(6);
    pieces.push(Piece { bb: bb(x, 50, z, x + 7 + a, 54 + b, z + 7 + c), ..room });
    let start = pieces[0].bb;
    children(&mut pieces, 0, start, mesa, &mut ctx.rng);
    let i = ctx.sea_level();
    let adj = if mesa {
        let all = super::encapsulate(pieces.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
        let c = center(&all);
        let j = ctx.base_height(c[0], c[2], Hm::WorldSurfaceWg);
        let k = if j <= i { i } else { ctx.rng.next_int_b(j - i + 1) + i };
        let l = k - c[1];
        offset_vertically(&mut pieces, l);
        l
    } else {
        let min_y = ctx.min_y();
        move_below_sea_level(&mut pieces, i, min_y, &mut ctx.rng, 10)
    };
    Stub { pos: [(cx << 4) + 8, 50 + adj, cz << 4], build: Box::new(move |_| pieces) }
}

fn piece(id: &'static str, bb: BB, o: Option<Dir>, depth: i32, mesa: bool, v: Ms) -> Piece { Piece { id, bb, o, depth, k: K::Ms { mesa, v } } }

/// createRandomShaftPiece.
#[allow(clippy::too_many_arguments)]
fn create(pieces: &[Piece], r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32, mesa: bool) -> Option<Piece> {
    let m = r.next_int_b(100);
    if m >= 80 {
        // MineShaftCrossing.findCrossing
        let h = if r.next_int_b(4) == 0 { 6 } else { 2 };
        let b = match d { Dir::South => bb(-1, 0, 0, 3, h, 4), Dir::West => bb(-4, 0, -1, 0, h, 3), Dir::East => bb(0, 0, -1, 4, h, 3), Dir::North => bb(-1, 0, -4, 3, h, 0) };
        let b = moved(&b, i, j, k);
        if collides(pieces, &b) { return None; }
        Some(piece("minecraft:mscrossing", b, None, l, mesa, Ms::Crossing { dir: d, two: b[4] - b[1] + 1 > 3 }))
    } else if m >= 70 {
        // MineShaftStairs.findStairs
        let b = match d { Dir::South => bb(0, -5, 0, 2, 2, 8), Dir::West => bb(-8, -5, 0, 0, 2, 2), Dir::East => bb(0, -5, 0, 8, 2, 2), Dir::North => bb(0, -5, -8, 2, 2, 0) };
        let b = moved(&b, i, j, k);
        if collides(pieces, &b) { return None; }
        Some(piece("minecraft:msstairs", b, Some(d), l, mesa, Ms::Stairs))
    } else {
        // MineShaftCorridor.findCorridorSize, then the constructor's draws
        let mut n = r.next_int_b(3) + 2;
        while n > 0 {
            let m = n * 5;
            let b = match d { Dir::South => bb(0, 0, 0, 2, 2, m - 1), Dir::West => bb(-(m - 1), 0, 0, 0, 2, 2), Dir::East => bb(0, 0, 0, m - 1, 2, 2), Dir::North => bb(0, 0, -(m - 1), 2, 2, 0) };
            let b = moved(&b, i, j, k);
            if !collides(pieces, &b) {
                let rails = r.next_int_b(3) == 0;
                let spider = !rails && r.next_int_b(23) == 0;
                let num = if d.z_axis() { (b[5] - b[2] + 1) / 5 } else { (b[3] - b[0] + 1) / 5 };
                return Some(piece("minecraft:mscorridor", b, Some(d), l, mesa, Ms::Corridor { rails, spider, num, spawner: false }));
            }
            n -= 1;
        }
        None
    }
}

/// generateAndAddPiece: the new piece's index.
#[allow(clippy::too_many_arguments)]
fn add(pieces: &mut Vec<Piece>, start: BB, mesa: bool, r: &mut Rng, i: i32, j: i32, k: i32, d: Dir, l: i32) -> Option<usize> {
    if l > 8 { return None; }
    if (i - start[0]).abs() > 80 || (k - start[2]).abs() > 80 { return None; }
    let p = create(pieces, r, i, j, k, d, l + 1, mesa)?;
    pieces.push(p);
    let idx = pieces.len() - 1;
    children(pieces, idx, start, mesa, r);
    Some(idx)
}

/// addChildren of piece `idx` (structurePiece = the start room: its box and type).
fn children(pieces: &mut Vec<Piece>, idx: usize, start: BB, mesa: bool, r: &mut Rng) {
    let (b, o, i) = (pieces[idx].bb, pieces[idx].o, pieces[idx].depth);
    let K::Ms { v, .. } = pieces[idx].k.clone() else { return };
    match v {
        Ms::Corridor { .. } => {
            let j = r.next_int_b(4);
            if let Some(d) = o {
                let y = |r: &mut Rng| b[1] - 1 + r.next_int_b(3);
                match d {
                    Dir::North => {
                        if j <= 1 { let yy = y(r); add(pieces, start, mesa, r, b[0], yy, b[2] - 1, d, i); }
                        else if j == 2 { let yy = y(r); add(pieces, start, mesa, r, b[0] - 1, yy, b[2], Dir::West, i); }
                        else { let yy = y(r); add(pieces, start, mesa, r, b[3] + 1, yy, b[2], Dir::East, i); }
                    }
                    Dir::South => {
                        if j <= 1 { let yy = y(r); add(pieces, start, mesa, r, b[0], yy, b[5] + 1, d, i); }
                        else if j == 2 { let yy = y(r); add(pieces, start, mesa, r, b[0] - 1, yy, b[5] - 3, Dir::West, i); }
                        else { let yy = y(r); add(pieces, start, mesa, r, b[3] + 1, yy, b[5] - 3, Dir::East, i); }
                    }
                    Dir::West => {
                        if j <= 1 { let yy = y(r); add(pieces, start, mesa, r, b[0] - 1, yy, b[2], d, i); }
                        else if j == 2 { let yy = y(r); add(pieces, start, mesa, r, b[0], yy, b[2] - 1, Dir::North, i); }
                        else { let yy = y(r); add(pieces, start, mesa, r, b[0], yy, b[5] + 1, Dir::South, i); }
                    }
                    Dir::East => {
                        if j <= 1 { let yy = y(r); add(pieces, start, mesa, r, b[3] + 1, yy, b[2], d, i); }
                        else if j == 2 { let yy = y(r); add(pieces, start, mesa, r, b[3] - 3, yy, b[2] - 1, Dir::North, i); }
                        else { let yy = y(r); add(pieces, start, mesa, r, b[3] - 3, yy, b[5] + 1, Dir::South, i); }
                    }
                }
            }
            if i < 8 {
                if o != Some(Dir::North) && o != Some(Dir::South) {
                    let mut k = b[0] + 3;
                    while k + 3 <= b[3] {
                        let l = r.next_int_b(5);
                        if l == 0 { add(pieces, start, mesa, r, k, b[1], b[2] - 1, Dir::North, i + 1); }
                        else if l == 1 { add(pieces, start, mesa, r, k, b[1], b[5] + 1, Dir::South, i + 1); }
                        k += 5;
                    }
                } else {
                    let mut k = b[2] + 3;
                    while k + 3 <= b[5] {
                        let l = r.next_int_b(5);
                        if l == 0 { add(pieces, start, mesa, r, b[0] - 1, b[1], k, Dir::West, i + 1); }
                        else if l == 1 { add(pieces, start, mesa, r, b[3] + 1, b[1], k, Dir::East, i + 1); }
                        k += 5;
                    }
                }
            }
        }
        Ms::Crossing { dir, two } => {
            match dir {
                Dir::North => {
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[2] - 1, Dir::North, i);
                    add(pieces, start, mesa, r, b[0] - 1, b[1], b[2] + 1, Dir::West, i);
                    add(pieces, start, mesa, r, b[3] + 1, b[1], b[2] + 1, Dir::East, i);
                }
                Dir::South => {
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[5] + 1, Dir::South, i);
                    add(pieces, start, mesa, r, b[0] - 1, b[1], b[2] + 1, Dir::West, i);
                    add(pieces, start, mesa, r, b[3] + 1, b[1], b[2] + 1, Dir::East, i);
                }
                Dir::West => {
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[2] - 1, Dir::North, i);
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[5] + 1, Dir::South, i);
                    add(pieces, start, mesa, r, b[0] - 1, b[1], b[2] + 1, Dir::West, i);
                }
                Dir::East => {
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[2] - 1, Dir::North, i);
                    add(pieces, start, mesa, r, b[0] + 1, b[1], b[5] + 1, Dir::South, i);
                    add(pieces, start, mesa, r, b[3] + 1, b[1], b[2] + 1, Dir::East, i);
                }
            }
            if two {
                if r.next_bool() { add(pieces, start, mesa, r, b[0] + 1, b[1] + 3 + 1, b[2] - 1, Dir::North, i); }
                if r.next_bool() { add(pieces, start, mesa, r, b[0] - 1, b[1] + 3 + 1, b[2] + 1, Dir::West, i); }
                if r.next_bool() { add(pieces, start, mesa, r, b[3] + 1, b[1] + 3 + 1, b[2] + 1, Dir::East, i); }
                if r.next_bool() { add(pieces, start, mesa, r, b[0] + 1, b[1] + 3 + 1, b[5] + 1, Dir::South, i); }
            }
        }
        Ms::Room { .. } => {
            let j = (b[4] - b[1] + 1 - 3 - 1).max(1);
            let (xs, zs) = (b[3] - b[0] + 1, b[5] - b[2] + 1);
            let mut ents = vec![];
            for side in 0..4 {
                let span = if side < 2 { xs } else { zs };
                let mut k = 0;
                while k < span {
                    k += r.next_int_b(span);
                    if k + 3 > span { break; }
                    let yy = b[1] + r.next_int_b(j) + 1;
                    let got = match side {
                        0 => add(pieces, start, mesa, r, b[0] + k, yy, b[2] - 1, Dir::North, i),
                        1 => add(pieces, start, mesa, r, b[0] + k, yy, b[5] + 1, Dir::South, i),
                        2 => add(pieces, start, mesa, r, b[0] - 1, yy, b[2] + k, Dir::West, i),
                        _ => add(pieces, start, mesa, r, b[3] + 1, yy, b[2] + k, Dir::East, i),
                    };
                    if let Some(g) = got {
                        let c = pieces[g].bb;
                        ents.push(match side {
                            0 => bb(c[0], c[1], b[2], c[3], c[4], b[2] + 1),
                            1 => bb(c[0], c[1], b[5] - 1, c[3], c[4], b[5]),
                            2 => bb(b[0], c[1], c[2], b[0] + 1, c[4], c[5]),
                            _ => bb(b[3] - 1, c[1], c[2], b[3], c[4], c[5]),
                        });
                    }
                    k += 4;
                }
            }
            if let K::Ms { v: Ms::Room { entrances }, .. } = &mut pieces[idx].k { *entrances = ents; }
        }
        Ms::Stairs => {
            if let Some(d) = o {
                match d {
                    Dir::North => { add(pieces, start, mesa, r, b[0], b[1], b[2] - 1, Dir::North, i); }
                    Dir::South => { add(pieces, start, mesa, r, b[0], b[1], b[5] + 1, Dir::South, i); }
                    Dir::West => { add(pieces, start, mesa, r, b[0] - 1, b[1], b[2], Dir::West, i); }
                    Dir::East => { add(pieces, start, mesa, r, b[3] + 1, b[1], b[2], Dir::East, i); }
                }
            }
        }
    }
}
