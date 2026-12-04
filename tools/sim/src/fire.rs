//! Fire as vanilla 1.21.1 runs it (FireBlock, BaseFireBlock, SoulFireBlock, LavaFluid.randomTick), for the test server's level (ticking.rs
//! dispatches here when `rt.on`). Burn and ignite odds come from the game's own table (data/blockfacts-1.21.1.json: FireBlock.getBurnOdds /
//! getIgniteOdds per state, 0 when waterlogged); every draw is Level.random's, in vanilla's order.
//!
//! - FireBlock.tick (scheduled, 30-39 ticks: getFireTickDelay): reschedules itself first; with doFireTick: removed when it cannot survive
//!   (and the tick goes on: vanilla's order), age + nextInt(3) / 2 (setBlock flags 4), on infiniburn blocks (netherrack, magma) it never
//!   burns out, else it goes out without a burnable neighbour (unless on a sturdy top at age <= 3) or at age 15 with 1/4 when the block
//!   under it cannot burn; then checkBurnOut on the six sides (300 sideways, 250 up and down) and the spread into the 3 x 6 x 3 box above
//!   (odds (ignite + 40 + difficulty * 7) / (age + 30), against nextInt(100 + 100 per level above 1)).
//! - BaseFireBlock.getState: soul fire over soul sand / soul soil, else FireBlock.getStateForPlacement (the faces towards burnable blocks
//!   when the block below neither burns nor has a sturdy top). onPlace: removed when it cannot survive (portal lighting is serve/place.rs's).
//! - SoulFireBlock: survives only on its base blocks; no tick, no spread.
//! - LavaFluid.randomTick: 1-2 steps up into air next to a burnable block, or 3 tries at the cells beside it whose top is empty.
//!
//! Rain (weather.rs): the fire goes out in rain, burning blocks are not relit and the spread skips rained-on cells.
//! Not modelled: the INCREASED_FIRE_BURNOUT biomes (no biomes), TNT ignition (TntBlock.explode:
//! no TNT entity or explosions yet; a burnt TNT block is just removed, the hook is `tnt_caught_fire`), the client-only age updates (flag 4:
//! the client is sent the change all the same here), fire damage to entities.
use crate::redstone::{self as rs, P};
use crate::sim::{Sim, FACES};

const UP: usize = 1;
fn get(s: &Sim, p: P) -> u16 { rs::get(s, p) }
fn add(p: P, d: [i32; 3]) -> P { [p[0] + d[0], p[1] + d[1], p[2] + d[2]] }
fn below(p: P) -> P { [p[0], p[1] - 1, p[2]] }
fn name(s: &Sim, id: u16) -> &str { &s.d.block(id).name }
fn is_air(s: &Sim, id: u16) -> bool { matches!(name(s, id), "air" | "cave_air" | "void_air") }
/// FireBlock.getIgniteOdds(state) / getBurnOdds(state) (the game's table).
fn ignite(s: &Sim, id: u16) -> i32 { s.d.fact(id).ignite as i32 }
fn burn(s: &Sim, id: u16) -> i32 { s.d.fact(id).burn as i32 }
/// FireBlock.canBurn.
pub fn can_burn(s: &Sim, id: u16) -> bool { ignite(s, id) > 0 }
fn age(s: &Sim, id: u16) -> i32 { rs::pr(&s.d, id, "age").parse().unwrap_or(0) }

/// FireBlock.getStateForPlacement(level, pos).
fn fire_placement(s: &Sim, p: P) -> u16 {
    let d = &s.d;
    let b = get(s, below(p));
    let mut st = d.bid("fire");
    if !can_burn(s, b) && !d.sturdy(b, UP) {
        // Direction.values() without DOWN: up, north, south, west, east (FACES order)
        for (k, n) in [(1, "up"), (2, "north"), (3, "south"), (4, "west"), (5, "east")] {
            st = rs::with(d, st, n, if can_burn(s, get(s, add(p, FACES[k]))) { "true" } else { "false" });
        }
    }
    st
}
/// BaseFireBlock.getState: soul fire over SOUL_FIRE_BASE_BLOCKS, else fire's placement state.
pub fn fire_state(s: &Sim, p: P) -> u16 {
    if matches!(name(s, get(s, below(p))), "soul_sand" | "soul_soil") { s.d.bid("soul_fire") } else { fire_placement(s, p) }
}
/// FireBlock.isValidFireLocation: a burnable block on any side.
fn valid_location(s: &Sim, p: P) -> bool { FACES.iter().any(|f| can_burn(s, get(s, add(p, *f)))) }
/// canSurvive of fire (FireBlock: a sturdy top below or a burnable neighbour) or soul fire (its base block below).
pub fn can_survive(s: &Sim, p: P, st: u16) -> bool {
    if name(s, st) == "soul_fire" { return matches!(name(s, get(s, below(p))), "soul_sand" | "soul_soil"); }
    s.d.sturdy(get(s, below(p)), UP) || valid_location(s, p)
}
/// BaseFireBlock.canBePlacedAt (without the portal case, which serve/place.rs checks first): an air cell where getState survives.
pub fn can_be_placed_at(s: &Sim, p: P) -> bool { is_air(s, get(s, p)) && { let st = fire_state(s, p); can_survive(s, p, st) } }
/// FireBlock.getStateWithAge: getState there, with the age when it is fire.
fn with_age(s: &Sim, p: P, a: i32) -> u16 {
    let st = fire_state(s, p);
    if name(s, st) == "fire" { rs::with(&s.d, st, "age", &a.to_string()) } else { st }
}
/// FireBlock.updateShape / SoulFireBlock.updateShape.
pub fn update_shape(s: &mut Sim, p: P, st: u16, n: &str) -> u16 {
    if !can_survive(s, p, st) { return s.d.air; }
    if n == "soul_fire" { s.d.bid("soul_fire") } else { with_age(s, p, age(s, st)) }
}
/// BaseFireBlock.onPlace (a new fire that cannot survive is removed) and FireBlock.onPlace (the first tick in 30-39).
pub fn on_place(s: &mut Sim, p: P, st: u16, old: u16, n: &str) {
    if name(s, old) != n && !can_survive(s, p, st) { rs::remove(s, p); }
    if n == "fire" { let d = 30 + s.rt.random.next_int_b(10); let id = s.d.bid("fire"); rs::schedule_block(s, p, id, d as i64); }
}
/// TntBlock.explode when fire burns TNT: no primed TNT entity exists yet, so nothing beyond the removal happens.
fn tnt_caught_fire(s: &mut Sim, p: P) { s.rt.tnt_lit.push(p); }
/// FireBlock.checkBurnOut(level, pos, chance, random, age).
fn check_burn_out(s: &mut Sim, p: P, chance: i32, a: i32) {
    let st = get(s, p);
    let k = burn(s, st);
    if s.rt.random.next_int_b(chance) < k {
        if s.rt.random.next_int_b(a + 10) < 5 && !crate::weather::raining_at(s, p) {
            let l = (a + s.rt.random.next_int_b(5) / 4).min(15);
            let f = with_age(s, p, l);
            rs::set_flags(s, p, f, 3);
        } else { rs::remove(s, p); }
        if name(s, st) == "tnt" { tnt_caught_fire(s, p); }
    }
}
/// FireBlock.getIgniteOdds(level, pos): 0 unless the cell is air, else the best ignite odds of its six neighbours.
fn ignite_odds_at(s: &Sim, p: P) -> i32 {
    if !is_air(s, get(s, p)) { return 0; }
    FACES.iter().map(|f| ignite(s, get(s, add(p, *f)))).max().unwrap_or(0)
}
/// FireBlock.isNearRain: it rains on the cell or one of its four sides.
fn near_rain(s: &mut Sim, p: P) -> bool {
    [[0, 0, 0], [-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]].iter().any(|d| crate::weather::raining_at(s, add(p, *d)))
}
/// FireBlock.tick.
pub fn tick(s: &mut Sim, p: P, st: u16) {
    let fire = s.d.bid("fire");
    let delay = 30 + s.rt.random.next_int_b(10);                                  // getFireTickDelay(level.random)
    rs::schedule_block(s, p, fire, delay as i64);
    if !s.rt.fire_tick { return; }
    if !can_survive(s, p, st) { rs::remove(s, p); }                                // the tick goes on with the old state
    let bs = get(s, below(p));
    let infini = matches!(name(s, bs), "netherrack" | "magma_block");            // dimensionType().infiniburn(): #infiniburn_overworld
    let i = age(s, st);
    // the rain puts it out (weather.rs): isRaining && isNearRain && nextFloat < 0.2 + age x 0.03
    if !infini && s.rt.wx.is_raining() && near_rain(s, p) && s.rt.random.next_float() < 0.2 + i as f32 * 0.03 { rs::remove(s, p); return; }
    let j = (i + s.rt.random.next_int_b(3) / 2).min(15);
    if i != j { let u = rs::with(&s.d, st, "age", &j.to_string()); rs::set_flags(s, p, u, 4); }
    if !infini {
        if !valid_location(s, p) {
            if !s.d.sturdy(get(s, below(p)), UP) || i > 3 { rs::remove(s, p); }
            return;
        }
        if i == 15 && s.rt.random.next_int_b(4) == 0 && !can_burn(s, get(s, below(p))) { rs::remove(s, p); return; }
    }
    let k = 0;                                                                     // BiomeTags.INCREASED_FIRE_BURNOUT: no biomes
    check_burn_out(s, add(p, [1, 0, 0]), 300 + k, i);
    check_burn_out(s, add(p, [-1, 0, 0]), 300 + k, i);
    check_burn_out(s, add(p, [0, -1, 0]), 250 + k, i);
    check_burn_out(s, add(p, [0, 1, 0]), 250 + k, i);
    check_burn_out(s, add(p, [0, 0, -1]), 300 + k, i);
    check_burn_out(s, add(p, [0, 0, 1]), 300 + k, i);
    let diff = s.rt.difficulty;
    for l in -1..=1 { for m in -1..=1 { for n in -1..=4 {
        if l == 0 && n == 0 && m == 0 { continue; }
        let o = if n > 1 { 100 + (n - 1) * 100 } else { 100 };
        let q = add(p, [l, n, m]);
        let odds = ignite_odds_at(s, q);
        if odds > 0 {
            let r = (odds + 40 + diff * 7) / (i + 30);
            if r > 0 && s.rt.random.next_int_b(o) <= r && (!s.rt.wx.is_raining() || !near_rain(s, q)) {
                let a = (i + s.rt.random.next_int_b(5) / 4).min(15);
                let f = with_age(s, q, a);
                rs::set_flags(s, q, f, 3);
            }
        }
    } } }
}
/// LavaFluid.isFlammable: the block at p can be lit by lava (BlockState.ignitedByLava, the game's table); an unloaded chunk cannot.
fn lava_flammable(s: &Sim, p: P) -> bool { s.blk(p[0], p[1], p[2]).map_or(false, |id| s.d.fact(id).lava_ignites) }
/// LavaFluid.randomTick (with doFireTick).
pub fn lava_random_tick(s: &mut Sim, p: P) {
    if !s.rt.fire_tick { return; }
    let i = s.rt.random.next_int_b(3);
    if i > 0 {
        let mut q = p;
        for _ in 0..i {
            let dx = s.rt.random.next_int_b(3) - 1; let dz = s.rt.random.next_int_b(3) - 1;
            q = add(q, [dx, 1, dz]);
            let Some(st) = s.blk(q[0], q[1], q[2]) else { return };                // !level.isLoaded
            if is_air(s, st) {
                if FACES.iter().any(|f| lava_flammable(s, add(q, *f))) { let f = fire_state(s, q); rs::set_flags(s, q, f, 3); return; }
            } else if s.d.fact(st).motion { return; }
        }
    } else {
        for _ in 0..3 {
            let dx = s.rt.random.next_int_b(3) - 1; let dz = s.rt.random.next_int_b(3) - 1;
            let q = add(p, [dx, 0, dz]);
            if s.blk(q[0], q[1], q[2]).is_none() { return; }
            let up = add(q, [0, 1, 0]);
            if is_air(s, get(s, up)) && lava_flammable(s, q) { let f = fire_state(s, q); rs::set_flags(s, up, f, 3); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticking::tests::{adv, world};

    /// A fire's first tick comes 30-39 ticks after it is placed (getFireTickDelay); on stone with nothing burnable around it ages and goes out
    /// once it is older than 3 (valid location fails, sturdy top below); on netherrack it never goes out.
    #[test]
    fn fire_ticks_ages_and_burns_out() {
        let (mut s, c) = world();
        let fire = s.d.bid("fire");
        s.set(c, 64, c, fire);
        assert_eq!(s.rs.ticks.count(), 1);
        let first = s.rs.ticks.next_due().unwrap() - s.rs.time;
        assert!((30..40).contains(&first), "{}", first);
        adv(&mut s, 1000);
        assert_eq!(name(&s, get(&s, [c, 64, c])), "air", "burnt out on stone");
        let nr = s.d.bid("netherrack");
        s.set(c + 3, 63, c, nr);
        s.set(c + 3, 64, c, fire);
        adv(&mut s, 3000);
        assert_eq!(name(&s, get(&s, [c + 3, 64, c])), "fire", "infiniburn");
        assert_eq!(age(&s, get(&s, [c + 3, 64, c])), 15);
    }
    /// The spread odds: a fire beside planks lights the air around them and burns the planks away; the same with doFireTick off does nothing.
    #[test]
    fn fire_spreads_through_planks_by_the_odds_table() {
        let (mut s, c) = world();
        let (planks, fire) = (s.d.bid("oak_planks"), s.d.bid("fire"));
        for x in 0..6 { for z in 0..6 { s.set(c + x, 64, c + z, planks); } }
        s.set(c - 1, 64, c, fire);
        assert_eq!(name(&s, get(&s, [c - 1, 64, c])), "fire", "a planks neighbour keeps it");
        adv(&mut s, 2000);
        let left = (0..6).flat_map(|x| (0..6).map(move |z| (x, z))).filter(|&(x, z)| name(&s, get(&s, [c + x, 64, c + z])) == "oak_planks").count();
        assert!(left < 36, "planks burnt: {} left", left);
        // the odds as FireBlock computes them: planks ignite 5 -> (5 + 40 + 2 * 7) / (age + 30)
        assert_eq!((5 + 40 + 2 * 7) / 30, 1);
        let (mut s, c) = world();
        s.rt.fire_tick = false;
        for x in 0..3 { s.set(c + x, 64, c, planks); }
        s.set(c - 1, 64, c, fire);
        adv(&mut s, 2000);
        assert_eq!((0..3).filter(|&x| name(&s, get(&s, [c + x, 64, c])) == "oak_planks").count(), 3);
        assert_eq!(name(&s, get(&s, [c - 1, 64, c])), "fire");
    }
    /// getState: soul fire over soul sand; fire next to a burnable wall carries the face towards it; can_be_placed_at needs support.
    #[test]
    fn fire_placement_states() {
        let (mut s, c) = world();
        let ss = s.d.bid("soul_sand");
        s.set(c, 64, c, ss);
        assert_eq!(name(&s, fire_state(&s, [c, 65, c])), "soul_fire");
        let planks = s.d.bid("oak_planks");
        s.set(c + 5, 66, c, planks);
        let st = fire_state(&s, [c + 4, 66, c]);
        assert_eq!(rs::pr(&s.d, st, "east"), "true");
        assert!(can_be_placed_at(&s, [c + 4, 66, c]) && can_be_placed_at(&s, [c, 64, c + 3]) && !can_be_placed_at(&s, [c + 8, 70, c]));
    }
}
