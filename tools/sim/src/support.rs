//! Support and shape rules of plain blocks (unit DT7, docs/proposed/fabric-engine/unit-DT7.md): Block.updateShape / canSurvive of the blocks
//! that pop off when their support goes (torches, ladders, carpets, snow layers, banners, signs, hanging signs, vines, beds, chorus), the
//! shape properties of fences and stairs, the sponge (SpongeBlock.tryAbsorbWater) and the composter's ready tick. A child of redstone.rs:
//! it uses that file's Level.setBlock, scheduled ticks and drops; redstone.rs calls in here before components.rs.
use super::*;

/// BlockState.isSolid (BlockBehaviour.BlockStateBase.calculateSolid without forceSolidOn/Off): the collision shape's bounds have an average
/// size >= 0.7291666666666666 or a full height.
fn solid(d: &Data, id: u16) -> bool {
    let b = crate::fluid::coll(d, id);
    if b.is_empty() { return false; }
    let mut m = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
    for x in b { for k in 0..3 { m[k] = m[k].min(x[k]); m[k + 3] = m[k + 3].max(x[k + 3]); } }
    let (sx, sy, sz) = (m[3] - m[0], m[4] - m[1], m[5] - m[2]);
    (sx + sy + sz) / 3.0 >= 0.7291666666666666 || sy >= 1.0
}
/// Block.isFaceFull(collisionShape, UP): one collision box covers the whole top face.
fn top_full(d: &Data, id: u16) -> bool { crate::fluid::coll(d, id).iter().any(|b| b[4] >= 1.0 && b[0] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[5] >= 1.0) }
/// SnowLayerBlock.canSurvive.
fn snow_survives(d: &Data, below: u16) -> bool {
    match nm(d, below) {
        "ice" | "packed_ice" | "barrier" => false,                        // BlockTags.SNOW_LAYER_CANNOT_SURVIVE_ON
        "honey_block" | "soul_sand" | "mud" => true,                      // BlockTags.SNOW_LAYER_CAN_SURVIVE_ON
        "snow" => pr(d, below, "layers") == "8" || top_full(d, below),
        _ => top_full(d, below),
    }
}
fn wooden_fence(n: &str) -> bool { n.ends_with("_fence") && n != "nether_brick_fence" }
/// FenceBlock.connectsTo(neighbour, its face sturdy, dir): not an exception (leaves, barrier, pumpkins, melon, shulker boxes) and sturdy, the
/// same kind of fence (wooden or not), or a fence gate across.
fn fence_connects(d: &Data, me: &str, st: u16, sturdy_face: bool, dir: usize) -> bool {
    let n = nm(d, st);
    let exception = n.ends_with("_leaves") || matches!(n, "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin") || n == "shulker_box" || n.ends_with("_shulker_box");
    let same = n.ends_with("_fence") && wooden_fence(n) == wooden_fence(me);
    let gate = n.ends_with("_fence_gate") && (facing(d, st) >> 1) == (cw(dir) >> 1);
    (!exception && sturdy_face) || same || gate
}
fn stairs(n: &str) -> bool { n.ends_with("_stairs") }
/// StairBlock.getStairsShape.
fn stairs_shape(s: &Sim, p: P, st: u16) -> &'static str {
    let d = &s.d;
    let (f, half) = (facing(d, st), pr(d, st, "half"));
    let take = |dir: usize| { let b = get(s, off(p, dir)); !stairs(nm(d, b)) || facing(d, b) != f || pr(d, b, "half") != half };
    let a = get(s, off(p, f));
    if stairs(nm(d, a)) && pr(d, a, "half") == half {
        let f1 = facing(d, a);
        if (f1 >> 1) != (f >> 1) && take(opp(f1)) { return if f1 == ccw(f) { "outer_left" } else { "outer_right" }; }
    }
    let b = get(s, off(p, opp(f)));
    if stairs(nm(d, b)) && pr(d, b, "half") == half {
        let f2 = facing(d, b);
        if (f2 >> 1) != (f >> 1) && take(f2) { return if f2 == ccw(f) { "inner_left" } else { "inner_right" }; }
    }
    "straight"
}
/// ChorusPlantBlock.canSurvive.
fn chorus_plant_survives(s: &Sim, p: P) -> bool {
    let d = &s.d;
    let below = get(s, off(p, DOWN));
    let bl = !air(d, get(s, off(p, UP))) && !air(d, below);
    for h in HORIZ {
        let q = off(p, h);
        if nm(d, get(s, q)) == "chorus_plant" {
            if bl { return false; }
            let b4 = get(s, off(q, DOWN));
            if matches!(nm(d, b4), "chorus_plant" | "end_stone") { return true; }
        }
    }
    matches!(nm(d, below), "chorus_plant" | "end_stone")
}
/// ChorusFlowerBlock.canSurvive.
fn chorus_flower_survives(s: &Sim, p: P) -> bool {
    let d = &s.d;
    let below = get(s, off(p, DOWN));
    if matches!(nm(d, below), "chorus_plant" | "end_stone") { return true; }
    if !air(d, below) { return false; }
    let mut bl = false;
    for h in HORIZ {
        let n = get(s, off(p, h));
        if nm(d, n) == "chorus_plant" { if bl { return false; } bl = true; } else if !air(d, n) { return false; }
    }
    bl
}
/// VineBlock.getUpdatedState (MultifaceBlock.canAttachTo: the neighbour's support face full).
fn vine_state(s: &Sim, p: P, mut st: u16) -> u16 {
    let d = &s.d;
    let up = off(p, UP);
    if on(d, st, "up") { st = with(d, st, "up", tf(sturdy(d, get(s, up), UP, false))); }
    let above = get(s, up);
    for h in HORIZ {
        let k = DIR[h];
        if !on(d, st, k) { continue; }
        // canSupportAtFace, then the vine above with the same face
        let bl = sturdy(d, get(s, off(p, h)), opp(h), false) || (nm(d, above) == "vine" && on(d, above, k));
        st = with(d, st, k, tf(bl));
    }
    st
}
fn vine_faces(d: &Data, st: u16) -> bool { ["up", "north", "south", "west", "east"].iter().any(|k| on(d, st, k)) }

/// Block.updateShape of the blocks here, or None for every other block.
pub(super) fn update_shape(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16) -> Option<u16> {
    let d = s.d.clone();
    let n = nm(&d, st);
    let wall_ok = |s: &Sim, f: usize| sturdy(&d, get(s, off(p, opp(f))), f, false);
    Some(match n {
        // TorchBlock: canSupportCenter below
        "torch" | "soul_torch" => if dir == DOWN && !sturdy(&d, nst, UP, true) { d.air } else { st },
        // WallTorchBlock / LadderBlock: the sturdy face behind
        "wall_torch" | "soul_wall_torch" | "ladder" => { let f = facing(&d, st); if dir == opp(f) && !wall_ok(s, f) { d.air } else { st } }
        // CarpetBlock: any update, something below
        _ if n.ends_with("_carpet") => if air(&d, get(s, off(p, DOWN))) { d.air } else { st },
        // SnowLayerBlock: any update, canSurvive
        "snow" => if !snow_survives(&d, get(s, off(p, DOWN))) { d.air } else { st },
        // BannerBlock / StandingSignBlock: a solid block below; WallBannerBlock / WallSignBlock: a solid block behind
        _ if n.ends_with("_wall_banner") || (n.ends_with("_wall_sign") && !n.ends_with("_hanging_sign")) => {
            let f = facing(&d, st);
            if dir == opp(f) && !solid(&d, get(s, off(p, opp(f)))) { d.air } else { st }
        }
        _ if n.ends_with("_banner") || (n.ends_with("_sign") && !n.ends_with("_hanging_sign")) => if dir == DOWN && !solid(&d, nst) { d.air } else { st },
        // CeilingHangingSignBlock: the centre of the face above (WallHangingSignBlock keeps canSurvive's default: it never pops)
        _ if n.ends_with("_hanging_sign") && !n.ends_with("_wall_hanging_sign") => if dir == UP && !sturdy(&d, nst, DOWN, true) { d.air } else { st },
        // BedBlock: the other half's direction holds the other half or the bed goes
        _ if n.ends_with("_bed") => {
            let f = facing(&d, st);
            let foot = pr(&d, st, "part") == "foot";
            if dir != if foot { f } else { opp(f) } { return Some(st); }
            if nm(&d, nst) == n && pr(&d, nst, "part") != pr(&d, st, "part") { with(&d, st, "occupied", pr(&d, nst, "occupied")) } else { d.air }
        }
        // VineBlock: DOWN keeps it; else the faces again, none left -> air
        "vine" => if dir == DOWN { st } else { let v = vine_state(s, p, st); if vine_faces(&d, v) { v } else { d.air } },
        // FenceBlock: the horizontal sides' connections
        _ if n.ends_with("_fence") => if dir >> 1 != 0 { with(&d, st, DIR[dir], tf(fence_connects(&d, n, nst, sturdy(&d, nst, opp(dir), false), dir))) } else { st },
        // StairBlock: the shape from the horizontal neighbours
        _ if stairs(n) => if dir >> 1 != 0 { with(&d, st, "shape", stairs_shape(s, p, st)) } else { st },
        // ChorusPlantBlock: a tick in 1 when it no longer survives, else the connection to that side
        "chorus_plant" => {
            if !chorus_plant_survives(s, p) { schedule(s, p, st, 1, NORMAL); return Some(st); }
            let bl = matches!(nm(&d, nst), "chorus_plant" | "chorus_flower") || (dir == DOWN && nm(&d, nst) == "end_stone");
            with(&d, st, DIR[dir], tf(bl))
        }
        "chorus_flower" => { if dir != UP && !chorus_flower_survives(s, p) { schedule(s, p, st, 1, NORMAL); } st }
        _ => return None,
    })
}
/// Block.tick of the blocks here; false for every other block.
pub(super) fn tick(s: &mut Sim, p: P, st: u16) -> bool {
    let d = s.d.clone();
    match nm(&d, st) {
        "chorus_plant" => { if !chorus_plant_survives(s, p) { destroy_block(s, p, true, REC); } true }
        "chorus_flower" => { if !chorus_flower_survives(s, p) { destroy_block(s, p, true, REC); } true }
        // ComposterBlock.tick: level 7 -> 8 (READY)
        "composter" => { if pr(&d, st, "level") == "7" { set_block(s, p, with(&d, st, "level", "8"), 3, REC); } true }
        _ => false,
    }
}
/// Block.onPlace of the blocks here; false for every other block.
pub(super) fn on_place(s: &mut Sim, p: P, st: u16, old: u16) -> bool {
    let d = s.d.clone();
    match nm(&d, st) {
        "sponge" => { if nm(&d, old) != "sponge" { try_absorb(s, p); } true }
        // ComposterBlock.onPlace: level 7 schedules the 20-tick ready tick
        "composter" => { if pr(&d, st, "level") == "7" { schedule(s, p, st, 20, NORMAL); } true }
        _ => false,
    }
}
/// SpongeBlock.neighborChanged.
pub(super) fn neighbor_changed(s: &mut Sim, p: P, st: u16) -> bool {
    if nm(&s.d, st) != "sponge" { return false; }
    try_absorb(s, p);
    true
}
/// SpongeBlock.tryAbsorbWater: removeWaterBreadthFirstSearch (BlockPos.breadthFirstTraversal, depth 6, at most 65 cells, Direction.values()
/// order), then wet sponge with flags 2 when more than the sponge's own cell was taken.
fn try_absorb(s: &mut Sim, p: P) {
    let mut q: VecDeque<(P, i32)> = VecDeque::new();
    let mut seen = std::collections::HashSet::new();
    q.push_back((p, 0));
    let mut k = 0;
    while let Some((c, l)) = q.pop_front() {
        if !seen.insert(c) || !absorb_cell(s, p, c) { continue; }
        k += 1;
        if k >= 65 { break; }
        if l < 6 { for dir in ALL { q.push_back((off(c, dir), l + 1)); } }
    }
    if k > 1 { let w = s.d.bid("wet_sponge"); set_block(s, p, w, 2, REC); }
}
fn absorb_cell(s: &mut Sim, start: P, c: P) -> bool {
    if c == start { return true; }
    let water = crate::fluid::fluid_at(s, c).map_or(false, |f| f.f == crate::fluid::Fl::Water);
    if !water { return false; }
    let st = get(s, c);
    let d = s.d.clone();
    let n = nm(&d, st);
    // BucketPickup.pickupBlock: a source (flags 11) or a waterlogged block (flags 3)
    let liquid = n == "water";
    let src = liquid && pr(&d, st, "level") == "0";
    if (src || pr(&d, st, "waterlogged") == "true") && crate::fluid::fill_bucket(s, c).is_some() { return true; }
    if liquid { set_block(s, c, d.air, 3, REC); return true; }
    if !matches!(n, "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") { return false; }
    s.rs.out.push(Effect::Drop(c, st));
    set_block(s, c, d.air, 3, REC);
    true
}
/// A sound's pitch from Level.random (PistonBaseBlock.triggerEvent): behind any drop still waiting in `out` (the server pops drops after
/// the block step; vanilla pops them inside moveBlocks, before the sound), as components.rs's pitch_draw.
pub(super) fn pitch_draw(s: &mut Sim) {
    if s.rs.out.iter().any(|e| matches!(e, Effect::Drop(..))) { s.rs.out.push(Effect::Draw); } else { let _ = s.rt.random.next_float(); }
}
