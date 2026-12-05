//! Unit W5: StrongholdPieces' postProcess: SmoothStoneSelector, generateSmallDoor (opening, wood door, grates, iron door) and every piece
//! class (straight, prison hall, turns, room crossing with its three types, straight stairs, stairs and the start, five-way crossing,
//! chest corridor, library short and tall, portal room with its eyes, lava and silverfish spawner, filler corridor).
use super::pieces::{inside, Sp};
use super::post::Ctx;
use super::stronghold::Sh;
use super::{Dir, Piece, K};
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::World;
use crate::wg::rand::Rng;

/// SmoothStoneSelector.next.
fn smooth(r: &mut Rng, edge: bool) -> S {
    let x = bs();
    if !edge { return x.cave_air; }
    let f = r.next_float();
    x.id(if f < 0.2 { "cracked_stone_bricks" } else if f < 0.5 { "mossy_stone_bricks" } else if f < 0.55 { "infested_stone_bricks" } else { "stone_bricks" })
}
/// generateBox with the SmoothStoneSelector.
#[allow(clippy::too_many_arguments)]
fn sbox(w: &mut World, sp: &Sp, b: &super::BB, r: &mut Rng, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, skip_air: bool) {
    for o in j..=m { for p in i..=l { for q in k..=n {
        if skip_air && bs().air(sp.get(w, p, o, q, b)) { continue; }
        let s = smooth(r, o == j || o == m || p == i || p == l || q == k || q == n);
        sp.place(w, s, p, o, q, b);
    } } }
}
/// StrongholdPiece.generateSmallDoor (SmallDoorType by ordinal).
fn door(w: &mut World, sp: &Sp, b: &super::BB, t: u8, i: i32, j: i32, k: i32) {
    let x = bs();
    let tt = |_: &World, _: (i32, i32, i32)| true;
    let sb = x.id("stone_bricks");
    let bars = |d: &[&str]| { let mut s = x.id("iron_bars"); for e in d { s = x.set_bool(s, e, true); } s };
    let frame = |w: &mut World| { for (a, c) in [(i, j), (i, j + 1), (i, j + 2), (i + 1, j + 2), (i + 2, j + 2), (i + 2, j + 1), (i + 2, j)] { sp.place(w, sb, a, c, k, b); } };
    match t {
        0 => sp.gen_box(w, b, i, j, k, i + 2, j + 2, k, x.cave_air, x.cave_air, false, &tt),
        1 => { frame(w); sp.place(w, x.id("oak_door"), i + 1, j, k, b); sp.place(w, x.set(x.id("oak_door"), "half", "upper"), i + 1, j + 1, k, b); }
        2 => {
            sp.place(w, x.cave_air, i + 1, j, k, b); sp.place(w, x.cave_air, i + 1, j + 1, k, b);
            sp.place(w, bars(&["west"]), i, j, k, b); sp.place(w, bars(&["west"]), i, j + 1, k, b);
            for a in [i, i + 1, i + 2] { sp.place(w, bars(&["east", "west"]), a, j + 2, k, b); }
            sp.place(w, bars(&["east"]), i + 2, j + 1, k, b); sp.place(w, bars(&["east"]), i + 2, j, k, b);
        }
        _ => {
            frame(w);
            sp.place(w, x.id("iron_door"), i + 1, j, k, b); sp.place(w, x.set(x.id("iron_door"), "half", "upper"), i + 1, j + 1, k, b);
            sp.place(w, x.set(x.id("stone_button"), "facing", "north"), i + 2, j + 1, k + 1, b);
            sp.place(w, x.set(x.id("stone_button"), "facing", "south"), i + 2, j + 1, k - 1, b);
        }
    }
}

pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let K::Sh(d) = p.k.clone() else { return };
    let b = c.bb;
    let sp = Sp::new(p.bb, p.o);
    let x = bs();
    let t = |_: &World, _: (i32, i32, i32)| true;
    let (sb, air, slab) = (x.id("stone_bricks"), x.cave_air, x.id("smooth_stone_slab"));
    macro_rules! bx { ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $g:expr, $s:expr) => { sp.gen_box(w, &b, $a, $b2, $c2, $d, $e, $g, $s, $s, false, &t) }; }
    macro_rules! sb { ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $g:expr, $skip:expr) => { sbox(w, &sp, &b, r, $a, $b2, $c2, $d, $e, $g, $skip) }; }
    macro_rules! pb { ($s:expr, $i:expr, $j:expr, $k:expr) => { sp.place(w, $s, $i, $j, $k, &b) }; }
    let torch = |f: &str| x.set(x.id("wall_torch"), "facing", f);
    let mut flag0 = d.flags[0];
    match d.kind {
        Sh::Straight => {
            sb!(0, 0, 0, 4, 4, 6, true);
            door(w, &sp, &b, d.door, 1, 1, 0); door(w, &sp, &b, 0, 1, 1, 6);
            for (i, k, f) in [(1, 1, "east"), (3, 1, "west"), (1, 5, "east"), (3, 5, "west")] { sp.maybe_block(w, &b, r, 0.1, i, 2, k, torch(f), &t); }
            if d.flags[0] { bx!(0, 1, 2, 0, 3, 4, air); }
            if d.flags[1] { bx!(4, 1, 2, 4, 3, 4, air); }
        }
        Sh::PrisonHall => {
            sb!(0, 0, 0, 8, 4, 10, true);
            door(w, &sp, &b, d.door, 1, 1, 0);
            bx!(1, 1, 10, 3, 3, 10, air);
            for k in [1, 3, 7, 9] { sb!(4, 1, k, 4, 3, k, false); }
            let bars = |e: &[&str]| { let mut s = x.id("iron_bars"); for f in e { s = x.set_bool(s, f, true); } s };
            for i in 1..=3 {
                pb!(bars(&["north", "south"]), 4, i, 4); pb!(bars(&["north", "south", "east"]), 4, i, 5); pb!(bars(&["north", "south"]), 4, i, 6);
                pb!(bars(&["west", "east"]), 5, i, 5); pb!(bars(&["west", "east"]), 6, i, 5); pb!(bars(&["west", "east"]), 7, i, 5);
            }
            pb!(bars(&["north", "south"]), 4, 3, 2); pb!(bars(&["north", "south"]), 4, 3, 8);
            let dr = x.set(x.id("iron_door"), "facing", "west");
            let up = x.set(dr, "half", "upper");
            pb!(dr, 4, 1, 2); pb!(up, 4, 2, 2); pb!(dr, 4, 1, 8); pb!(up, 4, 2, 8);
        }
        Sh::LeftTurn | Sh::RightTurn => {
            sb!(0, 0, 0, 4, 4, 4, true);
            door(w, &sp, &b, d.door, 1, 1, 0);
            let ne = matches!(p.o, Some(Dir::North) | Some(Dir::East));
            let at4 = (d.kind == Sh::LeftTurn) != ne;
            if at4 { bx!(4, 1, 1, 4, 3, 3, air); } else { bx!(0, 1, 1, 0, 3, 3, air); }
        }
        Sh::RoomCrossing => {
            sb!(0, 0, 0, 10, 6, 10, true);
            door(w, &sp, &b, d.door, 4, 1, 0);
            bx!(4, 1, 10, 6, 3, 10, air); bx!(0, 1, 4, 0, 3, 6, air); bx!(10, 1, 4, 10, 3, 6, air);
            match d.room {
                0 => {
                    pb!(sb, 5, 1, 5); pb!(sb, 5, 2, 5); pb!(sb, 5, 3, 5);
                    pb!(torch("west"), 4, 3, 5); pb!(torch("east"), 6, 3, 5); pb!(torch("south"), 5, 3, 4); pb!(torch("north"), 5, 3, 6);
                    for (i, k) in [(4, 4), (4, 5), (4, 6), (6, 4), (6, 5), (6, 6), (5, 4), (5, 6)] { pb!(slab, i, 1, k); }
                }
                1 => {
                    for i in 0..5 { pb!(sb, 3, 1, 3 + i); pb!(sb, 7, 1, 3 + i); pb!(sb, 3 + i, 1, 3); pb!(sb, 3 + i, 1, 7); }
                    pb!(sb, 5, 1, 5); pb!(sb, 5, 2, 5); pb!(sb, 5, 3, 5); pb!(x.water, 5, 4, 5);
                }
                2 => {
                    let cb = x.id("cobblestone");
                    for i in 1..=9 { pb!(cb, 1, 3, i); pb!(cb, 9, 3, i); }
                    for i in 1..=9 { pb!(cb, i, 3, 1); pb!(cb, i, 3, 9); }
                    for (i, j, k) in [(5, 1, 4), (5, 1, 6), (5, 3, 4), (5, 3, 6), (4, 1, 5), (6, 1, 5), (4, 3, 5), (6, 3, 5)] { pb!(cb, i, j, k); }
                    for i in 1..=3 { pb!(cb, 4, i, 4); pb!(cb, 6, i, 4); pb!(cb, 4, i, 6); pb!(cb, 6, i, 6); }
                    pb!(x.id("wall_torch"), 5, 3, 5);
                    let pl = x.id("oak_planks");
                    for i in 2..=8 {
                        pb!(pl, 2, 3, i); pb!(pl, 3, 3, i);
                        if i <= 3 || i >= 7 { pb!(pl, 4, 3, i); pb!(pl, 5, 3, i); pb!(pl, 6, 3, i); }
                        pb!(pl, 7, 3, i); pb!(pl, 8, 3, i);
                    }
                    let ld = x.set(x.id("ladder"), "facing", "west");
                    pb!(ld, 9, 1, 3); pb!(ld, 9, 2, 3); pb!(ld, 9, 3, 3);
                    Sp::create_chest_at(w, &b, r, sp.pos(3, 4, 8), c, "minecraft:chests/stronghold_crossing");
                }
                _ => {}
            }
        }
        Sh::StraightStairsDown => {
            sb!(0, 0, 0, 4, 10, 7, true);
            door(w, &sp, &b, d.door, 1, 7, 0); door(w, &sp, &b, 0, 1, 1, 7);
            let st = x.set(x.id("cobblestone_stairs"), "facing", "south");
            for i in 0..6 {
                for a in 1..=3 { pb!(st, a, 6 - i, 1 + i); }
                if i < 5 { for a in 1..=3 { pb!(sb, a, 5 - i, 1 + i); } }
            }
        }
        Sh::StairsDown | Sh::Start => {
            sb!(0, 0, 0, 4, 10, 4, true);
            door(w, &sp, &b, d.door, 1, 7, 0); door(w, &sp, &b, 0, 1, 1, 4);
            for (s, i, j, k) in [(sb, 2, 6, 1), (sb, 1, 5, 1), (slab, 1, 6, 1), (sb, 1, 5, 2), (sb, 1, 4, 3), (slab, 1, 5, 3), (sb, 2, 4, 3), (sb, 3, 3, 3),
                (slab, 3, 4, 3), (sb, 3, 3, 2), (sb, 3, 2, 1), (slab, 3, 3, 1), (sb, 2, 2, 1), (sb, 1, 1, 1), (slab, 1, 2, 1), (sb, 1, 1, 2), (slab, 1, 1, 3)] { pb!(s, i, j, k); }
        }
        Sh::FiveCrossing => {
            sb!(0, 0, 0, 9, 8, 10, true);
            door(w, &sp, &b, d.door, 4, 3, 0);
            // flags: leftLow, leftHigh, rightLow, rightHigh
            if d.flags[0] { bx!(0, 3, 1, 0, 5, 3, air); }
            if d.flags[2] { bx!(9, 3, 1, 9, 5, 3, air); }
            if d.flags[1] { bx!(0, 5, 7, 0, 7, 9, air); }
            if d.flags[3] { bx!(9, 5, 7, 9, 7, 9, air); }
            bx!(5, 1, 10, 7, 3, 10, air);
            sb!(1, 2, 1, 8, 2, 6, false); sb!(4, 1, 5, 4, 4, 9, false); sb!(8, 1, 5, 8, 4, 9, false); sb!(1, 4, 7, 3, 4, 9, false); sb!(1, 3, 5, 3, 3, 6, false);
            bx!(1, 3, 4, 3, 3, 4, slab); bx!(1, 4, 6, 3, 4, 6, slab);
            sb!(5, 1, 7, 7, 1, 8, false);
            bx!(5, 1, 9, 7, 1, 9, slab); bx!(5, 2, 7, 7, 2, 7, slab); bx!(4, 5, 7, 4, 5, 9, slab); bx!(8, 5, 7, 8, 5, 9, slab);
            bx!(5, 5, 7, 7, 5, 9, x.set(slab, "type", "double"));
            pb!(torch("south"), 6, 5, 6);
        }
        Sh::ChestCorridor => {
            sb!(0, 0, 0, 4, 4, 6, true);
            door(w, &sp, &b, d.door, 1, 1, 0); door(w, &sp, &b, 0, 1, 1, 6);
            bx!(3, 1, 2, 3, 1, 4, sb);
            let ss = x.id("stone_brick_slab");
            pb!(ss, 3, 1, 1); pb!(ss, 3, 1, 5); pb!(ss, 3, 2, 2); pb!(ss, 3, 2, 4);
            for i in 2..=4 { pb!(ss, 2, 1, i); }
            // flags[0] holds hasPlacedChest
            if !flag0 && inside(&b, sp.pos(3, 2, 3)) { flag0 = true; Sp::create_chest_at(w, &b, r, sp.pos(3, 2, 3), c, "minecraft:chests/stronghold_corridor"); }
        }
        Sh::Library => library(w, &sp, &b, r, c, d.tall, d.door),
        Sh::PortalRoom => {
            sb!(0, 0, 0, 10, 7, 15, false);
            door(w, &sp, &b, 2, 4, 1, 0);
            sb!(1, 6, 1, 1, 6, 14, false); sb!(9, 6, 1, 9, 6, 14, false); sb!(2, 6, 1, 8, 6, 2, false); sb!(2, 6, 14, 8, 6, 14, false);
            sb!(1, 1, 1, 2, 1, 4, false); sb!(8, 1, 1, 9, 1, 4, false);
            bx!(1, 1, 1, 1, 1, 3, x.lava); bx!(9, 1, 1, 9, 1, 3, x.lava);
            sb!(3, 1, 8, 7, 1, 12, false);
            bx!(4, 1, 9, 6, 1, 11, x.lava);
            let ns = x.set_bool(x.set_bool(x.id("iron_bars"), "north", true), "south", true);
            let we = x.set_bool(x.set_bool(x.id("iron_bars"), "west", true), "east", true);
            for j in (3..14).step_by(2) { bx!(0, 3, j, 0, 4, j, ns); bx!(10, 3, j, 10, 4, j, ns); }
            for j in (2..9).step_by(2) { bx!(j, 3, 15, j, 4, 15, we); }
            let st = x.set(x.id("stone_brick_stairs"), "facing", "north");
            sb!(4, 1, 5, 6, 1, 7, false); sb!(4, 2, 6, 6, 2, 7, false); sb!(4, 3, 7, 6, 3, 7, false);
            for k in 4..=6 { pb!(st, k, 1, 4); pb!(st, k, 2, 5); pb!(st, k, 3, 6); }
            let fr = |f: &str, e: bool| x.set_bool(x.set(x.id("end_portal_frame"), "facing", f), "eye", e);
            let mut eyes = [false; 12];
            let mut all = true;
            for e in eyes.iter_mut() { *e = r.next_float() > 0.9; all &= *e; }
            for (n, (f, i, k)) in [("north", 4, 8), ("north", 5, 8), ("north", 6, 8), ("south", 4, 12), ("south", 5, 12), ("south", 6, 12),
                ("east", 3, 9), ("east", 3, 10), ("east", 3, 11), ("west", 7, 9), ("west", 7, 10), ("west", 7, 11)].into_iter().enumerate() {
                pb!(fr(f, eyes[n]), i, 3, k);
            }
            if all { for i in 4..=6 { for k in 9..=11 { pb!(x.id("end_portal"), i, 3, k); } } }
            // flags[0] holds hasPlacedSpawner
            if !flag0 {
                let q = sp.pos(5, 3, 6);
                if inside(&b, q) {
                    flag0 = true;
                    w.set(q, x.id("spawner"));
                    c.sink.block_entities.push(([q.0, q.1, q.2], crate::nbt::comp(vec![("SpawnData", crate::nbt::comp(vec![("entity",
                        crate::nbt::comp(vec![("id", crate::nbt::N::Str("minecraft:silverfish".into()))]))]))])));
                }
            }
        }
        Sh::Filler => {
            for i in 0..d.steps {
                for a in 0..=4 { pb!(sb, a, 0, i); }
                for j in 1..=3 { pb!(sb, 0, j, i); pb!(air, 1, j, i); pb!(air, 2, j, i); pb!(air, 3, j, i); pb!(sb, 4, j, i); }
                for a in 0..=4 { pb!(sb, a, 4, i); }
            }
        }
    }
    if flag0 != d.flags[0] { if let K::Sh(e) = &mut p.k { e.flags[0] = flag0; } }
}

/// StrongholdPieces.Library.postProcess.
fn library(w: &mut World, sp: &Sp, b: &super::BB, r: &mut Rng, c: &mut Ctx, tall: bool, entry: u8) {
    let x = bs();
    let t = |_: &World, _: (i32, i32, i32)| true;
    let (pl, shelf) = (x.id("oak_planks"), x.id("bookshelf"));
    macro_rules! bx { ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $g:expr, $s:expr) => { sp.gen_box(w, b, $a, $b2, $c2, $d, $e, $g, $s, $s, false, &t) }; }
    macro_rules! pb { ($s:expr, $i:expr, $j:expr, $k:expr) => { sp.place(w, $s, $i, $j, $k, b) }; }
    let i = if tall { 11 } else { 6 };
    sbox(w, sp, b, r, 0, 0, 0, 13, i - 1, 14, true);
    door(w, sp, b, entry, 4, 1, 0);
    sp.gen_maybe_box(w, b, r, 0.07, 2, 1, 1, 11, 4, 13, x.id("cobweb"), x.id("cobweb"), false, false, &t);
    let torch = |f: &str| x.set(x.id("wall_torch"), "facing", f);
    for l in 1..=13 {
        let s = if (l - 1) % 4 == 0 { pl } else { shelf };
        bx!(1, 1, l, 1, 4, l, s); bx!(12, 1, l, 12, 4, l, s);
        if s == pl { pb!(torch("east"), 2, 3, l); pb!(torch("west"), 11, 3, l); }
        if tall { bx!(1, 6, l, 1, 9, l, s); bx!(12, 6, l, 12, 9, l, s); }
    }
    for l in (3..12).step_by(2) { bx!(3, 1, l, 4, 3, l, shelf); bx!(6, 1, l, 7, 3, l, shelf); bx!(9, 1, l, 10, 3, l, shelf); }
    if tall {
        bx!(1, 5, 1, 3, 5, 13, pl); bx!(10, 5, 1, 12, 5, 13, pl); bx!(4, 5, 1, 9, 5, 2, pl); bx!(4, 5, 12, 9, 5, 13, pl);
        pb!(pl, 9, 5, 11); pb!(pl, 8, 5, 11); pb!(pl, 9, 5, 10);
        let f = |d: &[&str]| { let mut s = x.id("oak_fence"); for e in d { s = x.set_bool(s, e, true); } s };
        let (we, ns) = (f(&["west", "east"]), f(&["north", "south"]));
        bx!(3, 6, 3, 3, 6, 11, ns); bx!(10, 6, 3, 10, 6, 9, ns); bx!(4, 6, 2, 9, 6, 2, we); bx!(4, 6, 12, 7, 6, 12, we);
        pb!(f(&["north", "east"]), 3, 6, 2); pb!(f(&["south", "east"]), 3, 6, 12); pb!(f(&["north", "west"]), 10, 6, 2);
        for m in 0..=2 { pb!(f(&["south", "west"]), 8 + m, 6, 12 - m); if m != 2 { pb!(f(&["north", "east"]), 8 + m, 6, 11 - m); } }
        let ld = x.set(x.id("ladder"), "facing", "south");
        for y in 1..=7 { pb!(ld, 10, y, 13); }
        let (e4, w5) = (f(&["east"]), f(&["west"]));
        pb!(e4, 6, 9, 7); pb!(w5, 7, 9, 7); pb!(e4, 6, 8, 7); pb!(w5, 7, 8, 7);
        let s6 = f(&["north", "south", "west", "east"]);
        pb!(s6, 6, 7, 7); pb!(s6, 7, 7, 7); pb!(e4, 5, 7, 7); pb!(w5, 8, 7, 7);
        pb!(f(&["east", "north"]), 6, 7, 6); pb!(f(&["east", "south"]), 6, 7, 8); pb!(f(&["west", "north"]), 7, 7, 6); pb!(f(&["west", "south"]), 7, 7, 8);
        let tc = x.id("torch");
        for (a, y, k) in [(5, 8, 7), (8, 8, 7), (6, 8, 6), (6, 8, 8), (7, 8, 6), (7, 8, 8)] { pb!(tc, a, y, k); }
    }
    Sp::create_chest_at(w, b, r, sp.pos(3, 3, 5), c, "minecraft:chests/stronghold_library");
    if tall { pb!(x.cave_air, 12, 9, 1); Sp::create_chest_at(w, b, r, sp.pos(12, 8, 1), c, "minecraft:chests/stronghold_library"); }
}
