//! Unit W5: NetherFortressPieces' postProcess for every piece class (bridges, crossings, the end filler with its own seeded random,
//! castle rooms, corridors with their chests, the stalk room, the monster throne with its blaze spawner, the entrance's lava).
use super::fortress::Nf;
use super::pieces::{inside, Sp};
use super::post::Ctx;
use super::{Piece, K};
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::World;
use crate::wg::rand::Rng;

pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let K::Nf { kind, chest, seed } = p.k.clone() else { return };
    let b = c.bb;
    let sp = Sp::new(p.bb, p.o);
    let x = bs();
    let t = |_: &World, _: (i32, i32, i32)| true;
    let (nb, air) = (x.id("nether_bricks"), x.air);
    let fence = x.id("nether_brick_fence");
    let f = |dirs: &[&str]| { let mut s = fence; for d in dirs { s = x.set_bool(s, d, true); } s };
    let (ns, we) = (f(&["north", "south"]), f(&["west", "east"]));
    macro_rules! bx { ($a:expr, $b2:expr, $c2:expr, $d:expr, $e:expr, $g:expr, $s:expr) => { sp.gen_box(w, &b, $a, $b2, $c2, $d, $e, $g, $s, $s, false, &t) }; }
    macro_rules! pb { ($s:expr, $i:expr, $j:expr, $k:expr) => { sp.place(w, $s, $i, $j, $k, &b) }; }
    macro_rules! fc { ($i:expr, $j:expr, $k:expr) => { sp.fill_column_down(w, nb, $i, $j, $k, &b) }; }
    let mut chest_now = chest;
    match kind {
        Nf::BridgeCrossing | Nf::Start => {
            bx!(7, 3, 0, 11, 4, 18, nb); bx!(0, 3, 7, 18, 4, 11, nb); bx!(8, 5, 0, 10, 7, 18, air); bx!(0, 5, 8, 18, 7, 10, air);
            bx!(7, 5, 0, 7, 5, 7, nb); bx!(7, 5, 11, 7, 5, 18, nb); bx!(11, 5, 0, 11, 5, 7, nb); bx!(11, 5, 11, 11, 5, 18, nb);
            bx!(0, 5, 7, 7, 5, 7, nb); bx!(11, 5, 7, 18, 5, 7, nb); bx!(0, 5, 11, 7, 5, 11, nb); bx!(11, 5, 11, 18, 5, 11, nb);
            bx!(7, 2, 0, 11, 2, 5, nb); bx!(7, 2, 13, 11, 2, 18, nb); bx!(7, 0, 0, 11, 1, 3, nb); bx!(7, 0, 15, 11, 1, 18, nb);
            for i in 7..=11 { for j in 0..=2 { fc!(i, -1, j); fc!(i, -1, 18 - j); } }
            bx!(0, 2, 7, 5, 2, 11, nb); bx!(13, 2, 7, 18, 2, 11, nb); bx!(0, 0, 7, 3, 1, 11, nb); bx!(15, 0, 7, 18, 1, 11, nb);
            for i in 0..=2 { for j in 7..=11 { fc!(i, -1, j); fc!(18 - i, -1, j); } }
        }
        Nf::BridgeEndFiller => {
            let mut r2 = Rng::legacy(seed as i64);
            for i in 0..=4 { for j in 3..=4 { let k = r2.next_int_b(8); bx!(i, j, 0, i, j, k, nb); } }
            let i = r2.next_int_b(8); bx!(0, 5, 0, 0, 5, i, nb);
            let i = r2.next_int_b(8); bx!(4, 5, 0, 4, 5, i, nb);
            for i in 0..=4 { let j = r2.next_int_b(5); bx!(i, 2, 0, i, 2, j, nb); }
            for i in 0..=4 { for j in 0..=1 { let k = r2.next_int_b(3); bx!(i, j, 0, i, j, k, nb); } }
        }
        Nf::BridgeStraight => {
            bx!(0, 3, 0, 4, 4, 18, nb); bx!(1, 5, 0, 3, 7, 18, air); bx!(0, 5, 0, 0, 5, 18, nb); bx!(4, 5, 0, 4, 5, 18, nb);
            bx!(0, 2, 0, 4, 2, 5, nb); bx!(0, 2, 13, 4, 2, 18, nb); bx!(0, 0, 0, 4, 1, 3, nb); bx!(0, 0, 15, 4, 1, 18, nb);
            for i in 0..=4 { for j in 0..=2 { fc!(i, -1, j); fc!(i, -1, 18 - j); } }
            let (s2, s3) = (x.set_bool(ns, "east", true), x.set_bool(ns, "west", true));
            bx!(0, 1, 1, 0, 4, 1, s2); bx!(0, 3, 4, 0, 4, 4, s2); bx!(0, 3, 14, 0, 4, 14, s2); bx!(0, 1, 17, 0, 4, 17, s2);
            bx!(4, 1, 1, 4, 4, 1, s3); bx!(4, 3, 4, 4, 4, 4, s3); bx!(4, 3, 14, 4, 4, 14, s3); bx!(4, 1, 17, 4, 4, 17, s3);
        }
        Nf::CastleCorridorStairs => {
            let st = x.set(x.id("nether_brick_stairs"), "facing", "south");
            for i in 0..=9 {
                let j = 1.max(7 - i);
                let k = (j + 5).max(14 - i).min(13);
                bx!(0, 0, i, 4, j, i, nb); bx!(1, j + 1, i, 3, k - 1, i, air);
                if i <= 6 { pb!(st, 1, j + 1, i); pb!(st, 2, j + 1, i); pb!(st, 3, j + 1, i); }
                bx!(0, k, i, 4, k, i, nb); bx!(0, j + 1, i, 0, k - 1, i, nb); bx!(4, j + 1, i, 4, k - 1, i, nb);
                if i & 1 == 0 { bx!(0, j + 2, i, 0, j + 3, i, ns); bx!(4, j + 2, i, 4, j + 3, i, ns); }
                for m in 0..=4 { fc!(m, -1, i); }
            }
        }
        Nf::CastleCorridorTBalcony => {
            bx!(0, 0, 0, 8, 1, 8, nb); bx!(0, 2, 0, 8, 5, 8, air); bx!(0, 6, 0, 8, 6, 5, nb); bx!(0, 2, 0, 2, 5, 0, nb); bx!(6, 2, 0, 8, 5, 0, nb);
            bx!(1, 3, 0, 1, 4, 0, we); bx!(7, 3, 0, 7, 4, 0, we); bx!(0, 2, 4, 8, 2, 8, nb); bx!(1, 1, 4, 2, 2, 4, air); bx!(6, 1, 4, 7, 2, 4, air);
            bx!(1, 3, 8, 7, 3, 8, we);
            pb!(f(&["east", "south"]), 0, 3, 8); pb!(f(&["west", "south"]), 8, 3, 8);
            bx!(0, 3, 6, 0, 3, 7, ns); bx!(8, 3, 6, 8, 3, 7, ns); bx!(0, 3, 4, 0, 5, 5, nb); bx!(8, 3, 4, 8, 5, 5, nb);
            bx!(1, 3, 5, 2, 5, 5, nb); bx!(6, 3, 5, 7, 5, 5, nb); bx!(1, 4, 5, 1, 5, 5, we); bx!(7, 4, 5, 7, 5, 5, we);
            for i in 0..=5 { for j in 0..=8 { fc!(j, -1, i); } }
        }
        Nf::CastleEntrance | Nf::CastleStalkRoom => {
            bx!(0, 3, 0, 12, 4, 12, nb); bx!(0, 5, 0, 12, 13, 12, air); bx!(0, 5, 0, 1, 12, 12, nb); bx!(11, 5, 0, 12, 12, 12, nb);
            bx!(2, 5, 11, 4, 12, 12, nb); bx!(8, 5, 11, 10, 12, 12, nb); bx!(5, 9, 11, 7, 12, 12, nb); bx!(2, 5, 0, 4, 12, 1, nb);
            bx!(8, 5, 0, 10, 12, 1, nb); bx!(5, 9, 0, 7, 12, 1, nb); bx!(2, 11, 2, 10, 12, 10, nb);
            let entrance = kind == Nf::CastleEntrance;
            if entrance { bx!(5, 8, 0, 7, 8, 0, fence); }
            for i in (1..=11).step_by(2) {
                bx!(i, 10, 0, i, 11, 0, we); bx!(i, 10, 12, i, 11, 12, we); bx!(0, 10, i, 0, 11, i, ns); bx!(12, 10, i, 12, 11, i, ns);
                pb!(nb, i, 13, 0); pb!(nb, i, 13, 12); pb!(nb, 0, 13, i); pb!(nb, 12, 13, i);
                if i != 11 { pb!(we, i + 1, 13, 0); pb!(we, i + 1, 13, 12); pb!(ns, 0, 13, i + 1); pb!(ns, 12, 13, i + 1); }
            }
            pb!(f(&["north", "east"]), 0, 13, 0); pb!(f(&["south", "east"]), 0, 13, 12); pb!(f(&["south", "west"]), 12, 13, 12); pb!(f(&["north", "west"]), 12, 13, 0);
            let (s3, s4) = (x.set_bool(ns, "west", true), x.set_bool(ns, "east", true));
            for i in (3..=9).step_by(2) { bx!(1, 7, i, 1, 8, i, s3); bx!(11, 7, i, 11, 8, i, s4); }
            if entrance {
                floor_13(w, &sp, &b, nb, &t);
                bx!(5, 5, 5, 7, 5, 7, nb); bx!(6, 1, 6, 6, 4, 6, air);
                pb!(nb, 6, 0, 6); pb!(x.lava, 6, 5, 6);
            } else {
                let s5 = x.set(x.id("nether_brick_stairs"), "facing", "north");
                for j in 0..=6 {
                    let k = j + 4;
                    for l in 5..=7 { pb!(s5, l, 5 + j, k); }
                    if (5..=8).contains(&k) { bx!(5, 5, k, 7, j + 4, k, nb); } else if (9..=10).contains(&k) { bx!(5, 8, k, 7, j + 4, k, nb); }
                    if j >= 1 { bx!(5, 6 + j, k, 7, 9 + j, k, air); }
                }
                for j in 5..=7 { pb!(s5, j, 12, 11); }
                bx!(5, 6, 7, 5, 7, 7, s4); bx!(7, 6, 7, 7, 7, 7, s3); bx!(5, 13, 12, 7, 13, 12, air);
                bx!(2, 5, 2, 3, 5, 3, nb); bx!(2, 5, 9, 3, 5, 10, nb); bx!(2, 5, 4, 2, 5, 8, nb); bx!(9, 5, 2, 10, 5, 3, nb); bx!(9, 5, 9, 10, 5, 10, nb); bx!(10, 5, 4, 10, 5, 8, nb);
                let (s6, s7) = (x.set(s5, "facing", "east"), x.set(s5, "facing", "west"));
                for k in [2, 3, 9, 10] { pb!(s7, 4, 5, k); }
                for k in [2, 3, 9, 10] { pb!(s6, 8, 5, k); }
                let (soul, wart) = (x.id("soul_sand"), x.id("nether_wart"));
                bx!(3, 4, 4, 4, 4, 8, soul); bx!(8, 4, 4, 9, 4, 8, soul); bx!(3, 5, 4, 4, 5, 8, wart); bx!(8, 5, 4, 9, 5, 8, wart);
                floor_13(w, &sp, &b, nb, &t);
            }
        }
        Nf::CastleSmallCorridorCrossing => {
            bx!(0, 0, 0, 4, 1, 4, nb); bx!(0, 2, 0, 4, 5, 4, air); bx!(0, 2, 0, 0, 5, 0, nb); bx!(4, 2, 0, 4, 5, 0, nb); bx!(0, 2, 4, 0, 5, 4, nb); bx!(4, 2, 4, 4, 5, 4, nb);
            bx!(0, 6, 0, 4, 6, 4, nb);
            for i in 0..=4 { for j in 0..=4 { fc!(i, -1, j); } }
        }
        Nf::CastleSmallCorridorLeftTurn | Nf::CastleSmallCorridorRightTurn => {
            bx!(0, 0, 0, 4, 1, 4, nb); bx!(0, 2, 0, 4, 5, 4, air);
            let cp = if kind == Nf::CastleSmallCorridorLeftTurn {
                bx!(4, 2, 0, 4, 5, 4, nb); bx!(4, 3, 1, 4, 4, 1, ns); bx!(4, 3, 3, 4, 4, 3, ns); bx!(0, 2, 0, 0, 5, 0, nb); bx!(0, 2, 4, 3, 5, 4, nb);
                bx!(1, 3, 4, 1, 4, 4, we); bx!(3, 3, 4, 3, 4, 4, we);
                (3, 2, 3)
            } else {
                bx!(0, 2, 0, 0, 5, 4, nb); bx!(0, 3, 1, 0, 4, 1, ns); bx!(0, 3, 3, 0, 4, 3, ns); bx!(4, 2, 0, 4, 5, 0, nb); bx!(1, 2, 4, 4, 5, 4, nb);
                bx!(1, 3, 4, 1, 4, 4, we); bx!(3, 3, 4, 3, 4, 4, we);
                (1, 2, 3)
            };
            if chest_now && inside(&b, sp.pos(cp.0, cp.1, cp.2)) {
                chest_now = false;
                Sp::create_chest_at(w, &b, r, sp.pos(cp.0, cp.1, cp.2), c, "minecraft:chests/nether_bridge");
            }
            bx!(0, 6, 0, 4, 6, 4, nb);
            for i in 0..=4 { for j in 0..=4 { fc!(i, -1, j); } }
        }
        Nf::CastleSmallCorridor => {
            bx!(0, 0, 0, 4, 1, 4, nb); bx!(0, 2, 0, 4, 5, 4, air); bx!(0, 2, 0, 0, 5, 4, nb); bx!(4, 2, 0, 4, 5, 4, nb);
            bx!(0, 3, 1, 0, 4, 1, ns); bx!(0, 3, 3, 0, 4, 3, ns); bx!(4, 3, 1, 4, 4, 1, ns); bx!(4, 3, 3, 4, 4, 3, ns); bx!(0, 6, 0, 4, 6, 4, nb);
            for i in 0..=4 { for j in 0..=4 { fc!(i, -1, j); } }
        }
        Nf::MonsterThrone => {
            bx!(0, 2, 0, 6, 7, 7, air); bx!(1, 0, 0, 5, 1, 7, nb); bx!(1, 2, 1, 5, 2, 7, nb); bx!(1, 3, 2, 5, 3, 7, nb); bx!(1, 4, 3, 5, 4, 7, nb);
            bx!(1, 2, 0, 1, 4, 2, nb); bx!(5, 2, 0, 5, 4, 2, nb); bx!(1, 5, 2, 1, 5, 3, nb); bx!(5, 5, 2, 5, 5, 3, nb); bx!(0, 5, 3, 0, 5, 8, nb);
            bx!(6, 5, 3, 6, 5, 8, nb); bx!(1, 5, 8, 5, 5, 8, nb);
            pb!(f(&["west"]), 1, 6, 3); pb!(f(&["east"]), 5, 6, 3); pb!(f(&["east", "north"]), 0, 6, 3); pb!(f(&["west", "north"]), 6, 6, 3);
            bx!(0, 6, 4, 0, 6, 7, ns); bx!(6, 6, 4, 6, 6, 7, ns);
            pb!(f(&["east", "south"]), 0, 6, 8); pb!(f(&["west", "south"]), 6, 6, 8);
            bx!(1, 6, 8, 5, 6, 8, we); pb!(f(&["east"]), 1, 7, 8); bx!(2, 7, 8, 4, 7, 8, we); pb!(f(&["west"]), 5, 7, 8);
            pb!(f(&["east"]), 2, 8, 8); pb!(we, 3, 8, 8); pb!(f(&["west"]), 4, 8, 8);
            // `chest` holds hasPlacedSpawner here (MonsterThrone has no chest)
            if !chest_now {
                let q = sp.pos(3, 5, 5);
                if inside(&b, q) {
                    chest_now = true;
                    w.set(q, x.id("spawner"));
                    c.sink.block_entities.push(([q.0, q.1, q.2], crate::nbt::comp(vec![("SpawnData", crate::nbt::comp(vec![("entity",
                        crate::nbt::comp(vec![("id", crate::nbt::N::Str("minecraft:blaze".into()))]))]))])));
                }
            }
            for i in 0..=6 { for j in 0..=6 { fc!(i, -1, j); } }
        }
        Nf::RoomCrossing => {
            bx!(0, 0, 0, 6, 1, 6, nb); bx!(0, 2, 0, 6, 7, 6, air); bx!(0, 2, 0, 1, 6, 0, nb); bx!(0, 2, 6, 1, 6, 6, nb); bx!(5, 2, 0, 6, 6, 0, nb);
            bx!(5, 2, 6, 6, 6, 6, nb); bx!(0, 2, 0, 0, 6, 1, nb); bx!(0, 2, 5, 0, 6, 6, nb); bx!(6, 2, 0, 6, 6, 1, nb); bx!(6, 2, 5, 6, 6, 6, nb);
            bx!(2, 6, 0, 4, 6, 0, nb); bx!(2, 5, 0, 4, 5, 0, we); bx!(2, 6, 6, 4, 6, 6, nb); bx!(2, 5, 6, 4, 5, 6, we);
            bx!(0, 6, 2, 0, 6, 4, nb); bx!(0, 5, 2, 0, 5, 4, ns); bx!(6, 6, 2, 6, 6, 4, nb); bx!(6, 5, 2, 6, 5, 4, ns);
            for i in 0..=6 { for j in 0..=6 { fc!(i, -1, j); } }
        }
        Nf::StairsRoom => {
            bx!(0, 0, 0, 6, 1, 6, nb); bx!(0, 2, 0, 6, 10, 6, air); bx!(0, 2, 0, 1, 8, 0, nb); bx!(5, 2, 0, 6, 8, 0, nb); bx!(0, 2, 1, 0, 8, 6, nb);
            bx!(6, 2, 1, 6, 8, 6, nb); bx!(1, 2, 6, 5, 8, 6, nb);
            bx!(0, 3, 2, 0, 5, 4, ns); bx!(6, 3, 2, 6, 5, 2, ns); bx!(6, 3, 4, 6, 5, 4, ns);
            pb!(nb, 5, 2, 5);
            bx!(4, 2, 5, 4, 3, 5, nb); bx!(3, 2, 5, 3, 4, 5, nb); bx!(2, 2, 5, 2, 5, 5, nb); bx!(1, 2, 5, 1, 6, 5, nb); bx!(1, 7, 1, 5, 7, 4, nb);
            bx!(6, 8, 2, 6, 8, 4, air); bx!(2, 6, 0, 4, 8, 0, nb); bx!(2, 5, 0, 4, 5, 0, we);
            for i in 0..=6 { for j in 0..=6 { fc!(i, -1, j); } }
        }
    }
    if chest_now != chest { if let K::Nf { chest, .. } = &mut p.k { *chest = chest_now; } }
}
/// The floor of the castle entrance and the stalk room (the same boxes and columns in both).
fn floor_13(w: &mut World, sp: &Sp, b: &super::BB, nb: S, t: &dyn Fn(&World, (i32, i32, i32)) -> bool) {
    for (a, b2, c, d, e, f) in [(4, 2, 0, 8, 2, 12), (0, 2, 4, 12, 2, 8), (4, 0, 0, 8, 1, 3), (4, 0, 9, 8, 1, 12), (0, 0, 4, 3, 1, 8), (9, 0, 4, 12, 1, 8)] {
        sp.gen_box(w, b, a, b2, c, d, e, f, nb, nb, false, t);
    }
    for i in 4..=8 { for j in 0..=2 { sp.fill_column_down(w, nb, i, -1, j, b); sp.fill_column_down(w, nb, i, -1, 12 - j, b); } }
    for i in 0..=2 { for j in 4..=8 { sp.fill_column_down(w, nb, i, -1, j, b); sp.fill_column_down(w, nb, 12 - i, -1, j, b); } }
}
