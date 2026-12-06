//! Unit W7: JungleTemplePiece.postProcess (the jungle pyramid): MossStoneSelector boxes, the tripwire and dispenser traps, the lever
//! puzzle with its sticky pistons, the two chests; placed-once flags (bits: main chest 1, hidden chest 2, trap 1 4, trap 2 8).
use super::pieces::{inside, Sp};
use super::post::Ctx;
use super::{Piece, BB, K};
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::{Hm, World};
use crate::wg::rand::Rng;

/// ScatteredFeaturePiece.updateAverageGroundHeight (the swamp hut's, with MOTION_BLOCKING_NO_LEAVES).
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

/// generateBox with the MossStoneSelector (a draw for every cell, inside the area or not).
#[allow(clippy::too_many_arguments)]
fn mbox(w: &mut World, sp: &Sp, b: &BB, r: &mut Rng, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32) {
    let x = bs();
    let (cob, mossy) = (x.id("cobblestone"), x.id("mossy_cobblestone"));
    for o in j..=m { for p in i..=l { for q in k..=n {
        let s = if r.next_float() < 0.4 { cob } else { mossy };
        sp.place(w, s, p, o, q, b);
    } } }
}
fn air_box(w: &mut World, sp: &Sp, b: &BB, i: i32, j: i32, k: i32, l: i32, m: i32, n: i32) {
    for o in j..=m { for p in i..=l { for q in k..=n { sp.place(w, bs().air, p, o, q, b); } } }
}

pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let b = c.bb;
    if !average_ground(w, p, &b, 0) { return; }
    let K::Scattered { w: width, d: depth, mut flags, .. } = p.k.clone() else { return };
    let sp = Sp::new(p.bb, p.o);
    let x = bs();
    macro_rules! m { ($($a:expr),*) => { mbox(w, &sp, &b, r, $($a),*) }; }
    macro_rules! a { ($($a:expr),*) => { air_box(w, &sp, &b, $($a),*) }; }
    macro_rules! pb { ($s:expr, $i:expr, $j:expr, $k:expr) => { sp.place(w, $s, $i, $j, $k, &b) }; }
    m!(0, -4, 0, width - 1, 0, depth - 1);
    m!(2, 1, 2, 9, 2, 2); m!(2, 1, 12, 9, 2, 12); m!(2, 1, 3, 2, 2, 11); m!(9, 1, 3, 9, 2, 11);
    m!(1, 3, 1, 10, 6, 1); m!(1, 3, 13, 10, 6, 13); m!(1, 3, 2, 1, 6, 12); m!(10, 3, 2, 10, 6, 12);
    m!(2, 3, 2, 9, 3, 12); m!(2, 6, 2, 9, 6, 12); m!(3, 7, 3, 8, 7, 11); m!(4, 8, 4, 7, 8, 10);
    a!(3, 1, 3, 8, 2, 11); a!(4, 3, 6, 7, 3, 9); a!(2, 4, 2, 9, 5, 12); a!(4, 6, 5, 7, 6, 9); a!(5, 7, 6, 6, 7, 8);
    a!(5, 1, 2, 6, 2, 2); a!(5, 2, 12, 6, 2, 12); a!(5, 5, 1, 6, 5, 1); a!(5, 5, 13, 6, 5, 13);
    pb!(x.air, 1, 5, 5); pb!(x.air, 10, 5, 5); pb!(x.air, 1, 5, 9); pb!(x.air, 10, 5, 9);
    for i in [0, 14] { m!(2, 4, i, 2, 5, i); m!(4, 4, i, 4, 5, i); m!(7, 4, i, 7, 5, i); m!(9, 4, i, 9, 5, i); }
    m!(5, 6, 0, 6, 6, 0);
    for i in [0, 11] {
        for j in (2..=12).step_by(2) { m!(i, 4, j, i, 5, j); }
        m!(i, 6, 5, i, 6, 5); m!(i, 6, 9, i, 6, 9);
    }
    m!(2, 7, 2, 2, 9, 2); m!(9, 7, 2, 9, 9, 2); m!(2, 7, 12, 2, 9, 12); m!(9, 7, 12, 9, 9, 12);
    m!(4, 9, 4, 4, 9, 4); m!(7, 9, 4, 7, 9, 4); m!(4, 9, 10, 4, 9, 10); m!(7, 9, 10, 7, 9, 10); m!(5, 9, 7, 6, 9, 7);
    let st = |f: &str| x.set(x.id("cobblestone_stairs"), "facing", f);
    let (s1, s2, s3, s4) = (st("east"), st("west"), st("south"), st("north"));
    pb!(s4, 5, 9, 6); pb!(s4, 6, 9, 6); pb!(s3, 5, 9, 8); pb!(s3, 6, 9, 8);
    pb!(s4, 4, 0, 0); pb!(s4, 5, 0, 0); pb!(s4, 6, 0, 0); pb!(s4, 7, 0, 0);
    pb!(s4, 4, 1, 8); pb!(s4, 4, 2, 9); pb!(s4, 4, 3, 10); pb!(s4, 7, 1, 8); pb!(s4, 7, 2, 9); pb!(s4, 7, 3, 10);
    m!(4, 1, 9, 4, 1, 9); m!(7, 1, 9, 7, 1, 9); m!(4, 1, 10, 7, 2, 10); m!(5, 4, 5, 6, 4, 5);
    pb!(s1, 4, 4, 5); pb!(s2, 7, 4, 5);
    for k in 0..4 { pb!(s3, 5, -k, 6 + k); pb!(s3, 6, -k, 6 + k); a!(5, -k, 7 + k, 6, -k, 9 + k); }
    a!(1, -3, 12, 10, -1, 13); a!(1, -3, 1, 3, -1, 13); a!(1, -3, 1, 9, -1, 5);
    for k in (1..=13).step_by(2) { m!(1, -3, k, 1, -2, k); }
    for k in (2..=12).step_by(2) { m!(1, -1, k, 3, -1, k); }
    m!(2, -2, 1, 5, -2, 1); m!(7, -2, 1, 9, -2, 1); m!(6, -3, 1, 6, -3, 1); m!(6, -1, 1, 6, -1, 1);
    let hook = |f: &str| x.set(x.set(x.id("tripwire_hook"), "facing", f), "attached", "true");
    let wire = |a: &str, b2: &str| x.set(x.set(x.set(x.id("tripwire"), a, "true"), b2, "true"), "attached", "true");
    let red = |v: &[(&str, &str)]| -> S { let mut s = x.id("redstone_wire"); for (k, val) in v { s = x.set(s, k, val); } s };
    pb!(hook("east"), 1, -3, 8); pb!(hook("west"), 4, -3, 8); pb!(wire("east", "west"), 2, -3, 8); pb!(wire("east", "west"), 3, -3, 8);
    let s5 = red(&[("north", "side"), ("south", "side")]);
    for z in (2..=7).rev() { pb!(s5, 5, -3, z); }
    pb!(red(&[("north", "side"), ("west", "side")]), 5, -3, 1);
    pb!(red(&[("east", "side"), ("west", "side")]), 4, -3, 1);
    let mossy = x.id("mossy_cobblestone");
    pb!(mossy, 3, -3, 1);
    if flags & 4 == 0 && dispenser(w, &sp, &b, r, 3, -2, 1, "north", c) { flags |= 4; }
    pb!(x.set(x.id("vine"), "south", "true"), 3, -2, 2);
    pb!(hook("north"), 7, -3, 1); pb!(hook("south"), 7, -3, 5);
    for z in 2..=4 { pb!(wire("north", "south"), 7, -3, z); }
    pb!(red(&[("east", "side"), ("west", "side")]), 8, -3, 6);
    pb!(red(&[("west", "side"), ("south", "side")]), 9, -3, 6);
    pb!(red(&[("north", "side"), ("south", "up")]), 9, -3, 5);
    pb!(mossy, 9, -3, 4);
    pb!(s5, 9, -2, 4);
    if flags & 8 == 0 && dispenser(w, &sp, &b, r, 9, -2, 3, "west", c) { flags |= 8; }
    let vine_e = x.set(x.id("vine"), "east", "true");
    pb!(vine_e, 8, -1, 3); pb!(vine_e, 8, -2, 3);
    if flags & 1 == 0 && Sp::create_chest_at(w, &b, r, sp.pos(8, -3, 3), c, "minecraft:chests/jungle_temple") { flags |= 1; }
    for (i, j, k) in [(9, -3, 2), (8, -3, 1), (4, -3, 5), (5, -2, 5), (5, -1, 5), (6, -3, 5), (7, -2, 5), (7, -1, 5), (8, -3, 5)] { pb!(mossy, i, j, k); }
    m!(9, -1, 1, 9, -1, 5);
    a!(8, -3, 8, 10, -1, 10);
    let chis = x.id("chiseled_stone_bricks");
    pb!(chis, 8, -2, 11); pb!(chis, 9, -2, 11); pb!(chis, 10, -2, 11);
    let lever = x.set(x.set(x.id("lever"), "facing", "north"), "face", "wall");
    pb!(lever, 8, -2, 12); pb!(lever, 9, -2, 12); pb!(lever, 10, -2, 12);
    m!(8, -3, 8, 8, -3, 10); m!(10, -3, 8, 10, -3, 10);
    pb!(mossy, 10, -2, 9);
    pb!(s5, 8, -2, 9); pb!(s5, 8, -2, 10);
    pb!(red(&[("north", "side"), ("south", "side"), ("east", "side"), ("west", "side")]), 10, -1, 9);
    let piston = |f: &str| x.set(x.id("sticky_piston"), "facing", f);
    pb!(piston("up"), 9, -2, 8); pb!(piston("west"), 10, -2, 8); pb!(piston("west"), 10, -1, 8);
    pb!(x.set(x.id("repeater"), "facing", "north"), 10, -2, 10);
    if flags & 2 == 0 && Sp::create_chest_at(w, &b, r, sp.pos(9, -3, 10), c, "minecraft:chests/jungle_temple") { flags |= 2; }
    if let K::Scattered { flags: f, .. } = &mut p.k { *f = flags; }
}

/// StructurePiece.createDispenser: placeBlock (turned with the piece) and the loot table seed.
#[allow(clippy::too_many_arguments)]
fn dispenser(w: &mut World, sp: &Sp, b: &BB, r: &mut Rng, i: i32, j: i32, k: i32, facing: &str, c: &mut Ctx) -> bool {
    let x = bs();
    let p = sp.pos(i, j, k);
    if !inside(b, p) || x.name(w.get(p)) == "dispenser" { return false; }
    sp.place(w, x.set(x.id("dispenser"), "facing", facing), i, j, k, b);
    let seed = r.next_long();
    c.sink.block_entities.push(([p.0, p.1, p.2], crate::nbt::comp(vec![("LootTable", crate::nbt::N::Str("minecraft:dispensers/jungle_temple".into())),
        ("LootTableSeed", crate::nbt::N::Long(seed))])));
    true
}
