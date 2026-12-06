//! PointedDripstoneBlock's ticks (unit DT9, docs/proposed/fabric-engine/unit-DT9.md): the scheduled tick (a stalagmite that cannot survive
//! is destroyed with drops, else spawnFallingStalactite: every stalactite block from the ticked one down falls, the tip's FallingBlockEntity
//! hurting entities max(1 + dy, 6) per block up to 40) and randomTick (maybeTransferFluid with the first nextFloat: a cauldron below the
//! tip gets its block tick in 50 + distance, mud above the root turns to clay; then nextFloat < 0.011377778 at a stalactite's root:
//! growStalactiteOrStalagmiteIfPossible under a dripstone block with a water source above, nextBoolean: the tip grows down or a stalagmite
//! grows up from the floor below, merged tips where they meet). components.rs schedules the tick (updateShape), gravity.rs breaks a
//! falling dripstone that cannot survive where it lands.
use crate::redstone::{get, level_set, pr, with, P};
use crate::sim::Sim;

const DOWN: usize = 0;
const UP: usize = 1;
fn at(p: P, dir: usize, k: i32) -> P { if dir == UP { [p[0], p[1] + k, p[2]] } else { [p[0], p[1] - k, p[2]] } }
fn is_pd(s: &Sim, st: u16) -> bool { nm(&s.d, st) == "pointed_dripstone" }
fn tip_dir(s: &Sim, st: u16) -> usize { if pr(&s.d, st, "vertical_direction") == "up" { UP } else { DOWN } }
fn is_pd_dir(s: &Sim, st: u16, dir: usize) -> bool { is_pd(s, st) && tip_dir(s, st) == dir }
/// isTip (TIP_MERGE counts when `merge`).
fn is_tip(s: &Sim, st: u16, merge: bool) -> bool { is_pd(s, st) && { let t = pr(&s.d, st, "thickness"); t == "tip" || merge && t == "tip_merge" } }
fn is_air(s: &Sim, st: u16) -> bool { nm(&s.d, st).ends_with("air") }
/// FluidState.isEmpty is false.
fn has_fluid(s: &Sim, st: u16) -> bool {
    matches!(nm(&s.d, st), "water" | "lava" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column") || pr(&s.d, st, "waterlogged") == "true"
}
fn nm(d: &crate::data::Data, id: u16) -> &str { &d.block(id).name }
/// The cell's fluid is water (Level.isWaterAt / getFluidState().getType() == WATER).
fn water_at(s: &Sim, st: u16) -> bool { let n = nm(&s.d, st); has_fluid(s, st) && n != "lava" }
/// isValidPointedDripstonePlacement: the block behind is sturdy on that face or a dripstone of the same direction.
pub fn valid_placement(s: &Sim, p: P, dir: usize) -> bool { let b = get(s, at(p, dir ^ 1, 1)); s.d.sturdy(b, dir) || is_pd_dir(s, b, dir) }
/// canSurvive of a pointed dripstone state at p.
pub fn survives(s: &Sim, p: P, st: u16) -> bool { valid_placement(s, p, tip_dir(s, st)) }
/// findBlockVertical: from p along dir, up to i - 1 cells, the first that `stop` takes while each passed one `go` takes.
fn find_vertical(s: &Sim, p: P, dir: usize, go: &dyn Fn(u16) -> bool, stop: &dyn Fn(u16) -> bool, i: i32) -> Option<P> {
    for j in 1..i {
        let q = at(p, dir, j);
        let st = get(s, q);
        if stop(st) { return Some(q); }
        if s.blk(q[0], q[1], q[2]).is_none() || !go(st) { return None; }
    }
    None
}
fn find_tip(s: &Sim, p: P, st: u16, i: i32, merge: bool) -> Option<P> {
    if is_tip(s, st, merge) { return Some(p); }
    let d = tip_dir(s, st);
    find_vertical(s, p, d, &|b| is_pd_dir(s, b, d), &|b| is_tip(s, b, merge), i)
}
/// canDripThrough: air, or no full render, no fluid, and no collision box in the 6..10 column.
fn can_drip_through(s: &Sim, st: u16) -> bool {
    if is_air(s, st) { return true; }
    if crate::fluid::full_cube(&s.d, st) || has_fluid(s, st) { return false; }
    !crate::fluid::coll(&s.d, st).iter().any(|b| b[0] < 0.625 && b[3] > 0.375 && b[2] < 0.625 && b[5] > 0.375 && b[4] > 0.0 && b[1] < 1.0)
}

/// PointedDripstoneBlock.tick.
pub fn tick(s: &mut Sim, p: P, st: u16) {
    if tip_dir(s, st) == UP && !survives(s, p, st) { crate::redstone::level_destroy(s, p, true); return; }
    // spawnFallingStalactite
    let mut q = p; let mut b = st;
    while is_pd_dir(s, b, DOWN) {
        let id = crate::gravity::fall_id(s, q, b);
        if is_tip(s, b, true) { let i = (1 + p[1] - q[1]).max(6); crate::gravity::set_hurts(s, id, i as f32, 40); break; }
        q = at(q, DOWN, 1); b = get(s, q);
    }
}
/// PointedDripstoneBlock.randomTick.
pub fn random_tick(s: &mut Sim, p: P, st: u16) {
    let f = s.rt.random.next_float();
    transfer_fluid(s, p, st, f);
    if s.rt.random.next_float() < 0.011377778 && start_pos(s, p, st) { grow_if_possible(s, p, st); }
}
/// isStalactiteStartPos.
fn start_pos(s: &Sim, p: P, st: u16) -> bool { is_pd_dir(s, st, DOWN) && !is_pd(s, get(s, at(p, UP, 1))) }
/// maybeTransferFluid.
fn transfer_fluid(s: &mut Sim, p: P, st: u16, f: f32) {
    if f > 0.17578125 && f > 0.05859375 { return; }
    if !start_pos(s, p, st) { return; }
    // getFluidAboveStalactite: the block above the root (findRootBlock, 11)
    let Some(root) = find_vertical(s, p, UP, &|b| is_pd_dir(s, b, DOWN), &|b| !is_pd(s, b), 11) else { return };
    let src = at(root, UP, 1);
    let sst = get(s, src);
    let mud = nm(&s.d, sst) == "mud" && !s.fl.nether;
    let water = mud || (water_at(s, sst));
    let lava = !mud && nm(&s.d, sst) == "lava";
    let g = if water { 0.17578125 } else if lava { 0.05859375 } else { return };
    if f >= g { return; }
    let Some(tip) = find_tip(s, p, st, 11, false) else { return };
    if mud {
        let clay = s.d.bid("clay");
        level_set(s, src, clay, 3);                                                // Block.pushEntitiesUp: not modelled
        return;
    }
    // findFillableCauldronBelowStalactiteTip: down through canDripThrough cells to a cauldron that takes the fluid
    let fill = |b: u16| { let n = nm(&s.d, b); n == "cauldron" || (water && n == "water_cauldron" && pr(&s.d, b, "level") != "3") };
    if let Some(c) = find_vertical(s, tip, DOWN, &|b| can_drip_through(s, b), &|b| fill(b), 11) {
        let i = tip[1] - c[1];
        let cs = get(s, c);
        crate::redstone::schedule_block(s, c, cs, 50 + i as i64);
    }
}
/// growStalactiteOrStalagmiteIfPossible.
fn grow_if_possible(s: &mut Sim, p: P, st: u16) {
    let (a1, a2) = (get(s, at(p, UP, 1)), get(s, at(p, UP, 2)));
    if !(nm(&s.d, a1) == "dripstone_block" && nm(&s.d, a2) == "water" && pr(&s.d, a2, "level") == "0") { return; }
    let Some(tip) = find_tip(s, p, st, 7, false) else { return };
    let ts = get(s, tip);
    // canDrip: a stalactite tip, not waterlogged; canTipGrow
    if !(is_pd_dir(s, ts, DOWN) && pr(&s.d, ts, "thickness") == "tip" && pr(&s.d, ts, "waterlogged") != "true" && tip_can_grow(s, tip, ts)) { return; }
    if s.rt.random.next_bool() { grow(s, tip, DOWN); } else { grow_stalagmite_below(s, tip); }
}
fn tip_can_grow(s: &Sim, p: P, st: u16) -> bool {
    let d = tip_dir(s, st);
    let b = get(s, at(p, d, 1));
    if has_fluid(s, b) { return false; }
    is_air(s, b) || (is_tip(s, b, false) && tip_dir(s, b) == d ^ 1)
}
fn grow_stalagmite_below(s: &mut Sim, p: P) {
    let mut q = p;
    for _ in 0..10 {
        q = at(q, DOWN, 1);
        let b = get(s, q);
        if has_fluid(s, b) { return; }
        if is_tip(s, b, false) && tip_dir(s, b) == UP && tip_can_grow(s, q, b) { grow(s, q, UP); return; }
        let below = get(s, at(q, DOWN, 1));
        if valid_placement(s, q, UP) && !water_at(s, below) { grow(s, at(q, DOWN, 1), UP); return; }
        if !can_drip_through(s, b) { return; }
    }
}
/// grow: merged tips into a facing tip, else a new tip in air or water.
fn grow(s: &mut Sim, p: P, dir: usize) {
    let q = at(p, dir, 1);
    let b = get(s, q);
    if is_tip(s, b, false) && tip_dir(s, b) == dir ^ 1 {
        // createMergedTips
        let (lo, hi) = if tip_dir(s, b) == UP { (q, at(q, UP, 1)) } else { (at(q, DOWN, 1), q) };
        create(s, hi, DOWN, "tip_merge"); create(s, lo, UP, "tip_merge");
    } else if is_air(s, b) || nm(&s.d, b) == "water" { create(s, q, dir, "tip"); }
}
/// createDripstone: flags 3, waterlogged in water.
fn create(s: &mut Sim, p: P, dir: usize, th: &str) {
    let w = water_at(s, get(s, p));
    let base = s.d.bid("pointed_dripstone");
    let st = with(&s.d, with(&s.d, with(&s.d, base, "vertical_direction", if dir == UP { "up" } else { "down" }), "thickness", th), "waterlogged", if w { "true" } else { "false" });
    level_set(s, p, st, 3);
}
