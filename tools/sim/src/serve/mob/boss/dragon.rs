//! EnderDragon, EnderDragonPart and the phases of vanilla 1.21.1 (unit U13, docs/proposed/fabric-engine/unit-U13.md):
//!   the constructor: the eight parts (head 1 x 1, neck 3 x 3, body 5 x 3, three tails 2 x 2, two wings 4 x 2) with the entity ids after the
//!     dragon's (the client numbers them id + 1 .. id + 8), noPhysics, the phase manager in HOVERING.
//!   aiStep (the whole of it: no LivingEntity.aiStep): the fight link by UUID, flapTime, dying: three draws; else checkCrystals (a 1 in 10
//!     scan of the crystals within 32, heal 1 every 10 ticks from the nearest), the 64 latency positions, the phase's doServerTick (and the
//!     new phase's once when it changed), the steering towards getFlyTargetLocation (fly speed, turn speed, yRotA, moveRelative 0.06 x the
//!     alignment, the noPhysics move, x 0.8 when inWall, the drag), the parts' positions, knockBack of the entities under the wings (push 4 /
//!     d^2 sideways and 0.2 up, 5 mob_attack when not sitting and not hurt by a mob in the last 2 ticks), 10 mob_attack to the entities at the
//!     head and the neck (each box inflated by 1), checkWalls of head, neck and body (blocks that are not air or DRAGON_TRANSPARENT go when
//!     mobGriefing and not DRAGON_IMMUNE, else inWall; level event 2008 at a random cell of the box), the fight's updateDragon.
//!   hurt(part, source, f): nothing while DYING, the phase's onHurt (sitting phases: arrows and wind charges are set on fire for 1 s and do
//!     nothing), any part but the head f / 4 + min(f, 1), under 0.01 nothing, only a player's or an explosion's damage counts (reallyHurt);
//!     dead and not sitting: health 1 and DYING; sitting: 25 % of the max health taken -> TAKEOFF. onCrystalDestroyed: 10 explosion damage to
//!     the head when it was the nearest crystal, the phase's onCrystalDestroyed (HoldingPattern: strafe the player).
//!   tickDeath: the fight's updateDragon, dragonDeathTime, the draws from 180 to 200, xp 12000 for the first kill of a fight else 500 (8 % every
//!     5 ticks after 150, 20 % at 200), global level event 1028 at 1, the rise of 0.1, at 200 setDragonKilled and removal.
//!   the path graph: findClosestNode (24 nodes: 12 at radius 60, 8 at 40 (+10 up), 4 at 20, at least sea level + 10 above the
//!     MOTION_BLOCKING_NO_LEAVES heightmap; the outer ring only while crystals live), nodeAdjacency, findPath (A* on the 24 nodes with
//!     BinaryHeap, the closest node when the goal is unreachable, an extra final node).
//!   the phases (EnderDragonPhase ids 0-10 and their cached instances: a phase keeps its fields between visits as vanilla's instances do):
//!     HoldingPattern, StrafePlayer (DragonFireball after 5 charged ticks within 10 degrees), LandingApproach, Landing, Takeoff,
//!     SittingFlaming (the dragon's breath AreaEffectCloud of radius 5 for 200 ticks after 10, four flames then TAKEOFF), SittingScanning,
//!     SittingAttacking, ChargingPlayer, Dying, Hover.
//!   DATA_PHASE (16), the saved DragonPhase and DragonDeathTime, addEffect refused, never despawns (not even on peaceful), xp 0 from die().
//! Differences: the parts are not entities of the level: a player's attack names a part by its id (`dragon_part_target`), every other hit
//! (arrows, explosions, projectiles) lands on the dragon's own 16 x 8 box as the body. A player's lastHurtByMobTimestamp is not kept (the
//! wing knockback hurts a player every tick it is under a wing; the invulnerability frames still hold). The player's push from a wing is sent
//! as its velocity only when the hurt counted (vanilla sends nothing else for a pushed player either).
use super::super::{bb_of, dist2, meets, wrap, Kind, Liv, Mob, Server, Src, DEG};
use super::{st, sv, ShotKind};
use crate::jrand::{mth_cos, mth_sin};
use crate::json::J;

pub const HOLDING_PATTERN: u8 = 0;
pub const STRAFE_PLAYER: u8 = 1;
pub const LANDING_APPROACH: u8 = 2;
pub const LANDING: u8 = 3;
pub const TAKEOFF: u8 = 4;
pub const SITTING_FLAMING: u8 = 5;
pub const SITTING_SCANNING: u8 = 6;
pub const SITTING_ATTACKING: u8 = 7;
pub const CHARGING_PLAYER: u8 = 8;
pub const DYING: u8 = 9;
pub const HOVERING: u8 = 10;
/// EnderDragonPhase names (toString without the id).
pub const PHASE_NAMES: [&str; 11] = ["HoldingPattern", "StrafePlayer", "LandingApproach", "Landing", "Takeoff", "SittingFlaming", "SittingScanning", "SittingAttacking", "ChargingPlayer", "Dying", "Hover"];
/// EnderDragonPhase.getById: an unknown id is HOLDING_PATTERN.
pub fn phase_by_id(i: i64) -> u8 { if (0..11).contains(&i) { i as u8 } else { HOLDING_PATTERN } }

/// The parts in subEntities order: name, width, height.
pub const PARTS: [(&str, f32, f32); 8] = [("head", 1.0, 1.0), ("neck", 3.0, 3.0), ("body", 5.0, 3.0), ("tail", 2.0, 2.0), ("tail", 2.0, 2.0), ("tail", 2.0, 2.0), ("wing", 4.0, 2.0), ("wing", 4.0, 2.0)];
pub const HEAD: usize = 0;
pub const NECK: usize = 1;
pub const BODY: usize = 2;
pub const WING1: usize = 6;
pub const WING2: usize = 7;
/// EnderDragon.findClosestNode's nodeAdjacency.
pub const ADJACENCY: [u32; 24] = [6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313, 1581057, 3166214, 2138120, 6373424, 4358208, 12910976, 9044480, 9706496, 15216640, 13688832, 11763712, 8257536];

/// A Path of the dragon: the node positions and nextNodeIndex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DPath { pub nodes: Vec<[i32; 3]>, pub next: usize }
impl DPath {
    pub fn done(&self) -> bool { self.next >= self.nodes.len() }
    pub fn advance(&mut self) { self.next += 1; }
    pub fn next_pos(&self) -> [i32; 3] { self.nodes.get(self.next).copied().unwrap_or([0; 3]) }
}

/// The phase instances' fields (EnderDragonPhaseManager.phases: one instance per phase, made on first use and kept).
#[derive(Clone, Debug, Default)]
pub struct Phases {
    // DragonHoldingPatternPhase: currentPath, targetLocation, clockwise
    pub hp_path: Option<DPath>, pub hp_target: Option<[f64; 3]>, pub hp_clockwise: bool,
    // DragonStrafePlayerPhase: fireballCharge, currentPath, targetLocation, attackTarget, holdingPatternClockwise
    pub sp_charge: i32, pub sp_path: Option<DPath>, pub sp_target: Option<[f64; 3]>, pub sp_attack: Option<i32>, pub sp_clockwise: bool,
    // DragonLandingApproachPhase
    pub la_path: Option<DPath>, pub la_target: Option<[f64; 3]>,
    // DragonLandingPhase
    pub ld_target: Option<[f64; 3]>,
    // DragonTakeoffPhase: firstTick, currentPath, targetLocation
    pub to_first: bool, pub to_path: Option<DPath>, pub to_target: Option<[f64; 3]>,
    // DragonSittingFlamingPhase: flameTicks, flameCount, flame
    pub sf_ticks: i32, pub sf_count: i32, pub sf_flame: Option<i32>,
    // DragonSittingScanningPhase.scanningTime, DragonSittingAttackingPhase.attackingTicks
    pub ss_time: i32, pub sa_ticks: i32,
    // DragonChargePlayerPhase: targetLocation, timeSinceCharge
    pub cp_target: Option<[f64; 3]>, pub cp_since: i32,
    // DragonDeathPhase: targetLocation, time
    pub dy_target: Option<[f64; 3]>, pub dy_time: i32,
    // DragonHoverPhase.targetLocation
    pub hv_target: Option<[f64; 3]>,
}

/// The dragon's own state (EnderDragon's fields).
#[derive(Clone, Debug)]
pub struct Drg {
    /// positions[64][0..2] (yaw, y) and posPointer.
    pub positions: Vec<[f64; 2]>, pub ptr: i32,
    /// The parts' positions (subEntities, feet) and their sizes are PARTS.
    pub parts: [[f64; 3]; 8],
    pub o_flap: f32, pub flap: f32, pub in_wall: bool, pub death_time: i32, pub y_rot_a: f32,
    pub nearest_crystal: Option<i32>,
    /// dragonFight != null, fightOrigin.
    pub fight: bool, pub origin: [i32; 3],
    /// The current phase (None before the constructor's setPhase) and the instances.
    pub phase: Option<u8>, pub ph: Phases,
    pub sitting_dmg: f32,
    /// nodes (empty until findClosestNode builds them).
    pub nodes: Vec<[i32; 3]>,
    /// Inside reallyHurt (LivingEntity.hurt runs without the dragon's own hurt).
    pub really: bool,
}
impl Default for Drg {
    fn default() -> Drg {
        Drg { positions: vec![[0.0; 2]; 64], ptr: -1, parts: [[0.0; 3]; 8], o_flap: 0.0, flap: 0.0, in_wall: false, death_time: 0, y_rot_a: 0.0, nearest_crystal: None,
            fight: false, origin: [0; 3], phase: None, ph: Phases::default(), sitting_dmg: 0.0, nodes: vec![], really: false }
    }
}
/// The level's state of the dragon fight: the fight, the end crystals, the part a player's attack named.
#[derive(Clone, Debug, Default)]
pub struct Store { pub fight: Option<super::fight::Fight>, pub crystals: Vec<super::crystal::Crystal>, pub part: Option<(i32, usize)> }

pub fn dv(m: &Mob) -> &Drg { static D: std::sync::OnceLock<Drg> = std::sync::OnceLock::new(); sv(m).drg.as_deref().unwrap_or_else(|| D.get_or_init(Drg::default)) }
pub fn dg(m: &mut Mob) -> &mut Drg { st(m).drg.get_or_insert_with(Box::default) }
pub fn phase(m: &Mob) -> u8 { dv(m).phase.unwrap_or(HOVERING) }
/// DragonPhaseInstance.isSitting: the three sitting phases and Hover.
pub fn sitting(p: u8) -> bool { matches!(p, SITTING_FLAMING | SITTING_SCANNING | SITTING_ATTACKING | HOVERING) }
/// getFlySpeed.
pub fn fly_speed(p: u8) -> f32 { match p { LANDING => 1.5, CHARGING_PLAYER | DYING => 3.0, HOVERING => 1.0, _ => 0.6 } }
/// getTurnSpeed (Landing's own: min(f, 40) / f).
pub fn turn_speed(m: &Mob, p: u8) -> f32 {
    let f = (m.vel[0] * m.vel[0] + m.vel[2] * m.vel[2]).sqrt() as f32 + 1.0;
    let g = f.min(40.0);
    if p == LANDING { g / f } else { 0.7 / g / f }
}
/// getFlyTargetLocation.
pub fn fly_target(m: &Mob) -> Option<[f64; 3]> {
    let h = &dv(m).ph;
    match phase(m) { HOLDING_PATTERN => h.hp_target, STRAFE_PLAYER => h.sp_target, LANDING_APPROACH => h.la_target, LANDING => h.ld_target, TAKEOFF => h.to_target,
        CHARGING_PLAYER => h.cp_target, DYING => h.dy_target, HOVERING => h.hv_target, _ => None }
}
/// The part's box (EntityDimensions.scalable at its position).
pub fn part_bb(m: &Mob, i: usize) -> [f64; 6] { bb_of(dv(m).parts[i], PARTS[i].1, PARTS[i].2) }
/// The constructor: the parts take the next eight entity ids, the phase manager starts in HOVERING.
pub fn init(srv: &mut Server, m: &mut Mob) {
    if srv.next_eid == m.id + 1 { srv.next_eid += 8; }
    dg(m);
    set_phase_quiet(m, HOVERING);
}
/// The phase manager's setPhase without a level (the constructor, a load): end, the data, begin.
fn set_phase_quiet(m: &mut Mob, p: u8) {
    if dv(m).phase == Some(p) { return; }
    dg(m).phase = Some(p);
    m.dirty.own = true;
    begin(m, p);
}
/// DragonPhaseInstance.begin.
fn begin(m: &mut Mob, p: u8) {
    let h = &mut dg(m).ph;
    match p {
        HOLDING_PATTERN => { h.hp_path = None; h.hp_target = None; }
        STRAFE_PLAYER => { h.sp_charge = 0; h.sp_target = None; h.sp_path = None; h.sp_attack = None; }
        LANDING_APPROACH => { h.la_path = None; h.la_target = None; }
        LANDING => h.ld_target = None,
        TAKEOFF => { h.to_first = true; h.to_path = None; h.to_target = None; }
        SITTING_FLAMING => { h.sf_ticks = 0; h.sf_count += 1; }
        SITTING_SCANNING => h.ss_time = 0,
        SITTING_ATTACKING => h.sa_ticks = 0,
        CHARGING_PLAYER => { h.cp_target = None; h.cp_since = 0; }
        DYING => { h.dy_target = None; h.dy_time = 0; }
        _ => h.hv_target = None,
    }
}
/// DATA_PHASE (16).
pub fn meta(m: &Mob, all: bool) -> Vec<J> {
    let p = phase(m);
    if all && p == HOVERING { return vec![]; }
    vec![J::Arr(vec![J::n(16.0), J::st("int"), J::n(p as f64)])]
}
/// Vec3.normalize (under 1.0E-5F: zero).
fn norm(v: [f64; 3]) -> [f64; 3] { let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); if d < 1.0E-5f32 as f64 { [0.0; 3] } else { [v[0] / d, v[1] / d, v[2] / d] } }
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
/// Mth.wrapDegrees(double).
fn wrap_d(d: f64) -> f64 { let mut e = d % 360.0; if e >= 180.0 { e -= 360.0; } if e < -180.0 { e += 360.0; } e }
/// BlockPos.distToCenterSqr(position).
fn dist_center(b: [i32; 3], p: [f64; 3]) -> f64 { dist2([b[0] as f64 + 0.5, b[1] as f64 + 0.5, b[2] as f64 + 0.5], p) }
/// getLatencyPos(i, 1.0): the yaw and y of i ticks ago.
fn latency(m: &Mob, i: i32) -> [f64; 2] { let d = dv(m); d.positions[((d.ptr - i) & 63) as usize] }
/// DRAGON_IMMUNE.
pub fn dragon_immune(n: &str) -> bool {
    matches!(n, "barrier" | "bedrock" | "end_portal" | "end_portal_frame" | "end_gateway" | "command_block" | "repeating_command_block" | "chain_command_block"
        | "structure_block" | "jigsaw" | "moving_piston" | "obsidian" | "crying_obsidian" | "end_stone" | "iron_bars" | "respawn_anchor" | "reinforced_deepslate")
}
/// DRAGON_TRANSPARENT: light and #fire.
pub fn dragon_transparent(n: &str) -> bool { matches!(n, "light" | "fire" | "soul_fire") }

/// The A* of EnderDragon.findPath over the 24 nodes (BinaryHeap with the f costs): from node i to node j, the nodes from `l0` on; the
/// extra final node `extra`. None when the search never left the start.
pub fn find_path(nodes: &[[i32; 3]], i: usize, j: usize, extra: Option<[i32; 3]>, l0: usize) -> Option<DPath> {
    if nodes.len() < 24 { return None; }
    let dist = |a: usize, b: usize| { let (x, y, z) = ((nodes[b][0] - nodes[a][0]) as f32, (nodes[b][1] - nodes[a][1]) as f32, (nodes[b][2] - nodes[a][2]) as f32); (x * x + y * y + z * z).sqrt() };
    let (mut f, mut g, mut h) = ([0f32; 24], [0f32; 24], [0f32; 24]);
    let mut came: [Option<usize>; 24] = [None; 24];
    let mut closed = [false; 24];
    let mut hix = [-1i32; 24];
    let mut heap: Vec<usize> = vec![];
    fn up(heap: &mut [usize], hix: &mut [i32; 24], f: &[f32; 24], mut i: usize) {
        let n = heap[i]; let fv = f[n];
        while i > 0 { let j = (i - 1) >> 1; let m = heap[j]; if !(fv < f[m]) { break; } heap[i] = m; hix[m] = i as i32; i = j; }
        heap[i] = n; hix[n] = i as i32;
    }
    fn down(heap: &mut [usize], hix: &mut [i32; 24], f: &[f32; 24], mut i: usize) {
        let n = heap[i]; let fv = f[n]; let size = heap.len();
        loop {
            let j = 1 + (i << 1); let k = j + 1;
            if j >= size { break; }
            let a = heap[j]; let ga = f[a];
            let (b, hb) = if k >= size { (usize::MAX, f32::INFINITY) } else { (heap[k], f[heap[k]]) };
            if ga < hb { if !(ga < fv) { break; } heap[i] = a; hix[a] = i as i32; i = j; } else { if !(hb < fv) { break; } heap[i] = b; hix[b] = i as i32; i = k; }
        }
        heap[i] = n; hix[n] = i as i32;
    }
    g[i] = 0.0; h[i] = dist(i, j); f[i] = h[i];
    heap.push(i); hix[i] = 0;
    let mut best = i;
    while !heap.is_empty() {
        // BinaryHeap.pop
        let n5 = heap[0];
        let last = heap.pop().unwrap_or(n5);
        if !heap.is_empty() { heap[0] = last; down(&mut heap, &mut hix, &f, 0); }
        hix[n5] = -1;
        if nodes[n5] == nodes[j] { return Some(reconstruct(nodes, &came, j, extra)); }
        if dist(n5, j) < dist(best, j) { best = n5; }
        closed[n5] = true;
        for nx in l0..24 {
            if ADJACENCY[n5] & (1 << nx) == 0 || closed[nx] { continue; }
            let ff = g[n5] + dist(n5, nx);
            if hix[nx] < 0 || ff < g[nx] {
                came[nx] = Some(n5); g[nx] = ff; h[nx] = dist(nx, j);
                if hix[nx] >= 0 {
                    // BinaryHeap.changeCost
                    let old = f[nx]; f[nx] = g[nx] + h[nx]; let at = hix[nx] as usize;
                    if f[nx] < old { up(&mut heap, &mut hix, &f, at) } else { down(&mut heap, &mut hix, &f, at) }
                } else { f[nx] = g[nx] + h[nx]; heap.push(nx); let at = heap.len() - 1; hix[nx] = at as i32; up(&mut heap, &mut hix, &f, at); }
            }
        }
    }
    if best == i { None } else { Some(reconstruct(nodes, &came, best, extra)) }
}
/// reconstructPath (with the extra node after the end).
fn reconstruct(nodes: &[[i32; 3]], came: &[Option<usize>; 24], end: usize, extra: Option<[i32; 3]>) -> DPath {
    let mut list = vec![nodes[end]];
    let mut c = end;
    let mut guard = 0;
    while let Some(p) = came[c] { list.push(nodes[p]); c = p; guard += 1; if guard > 24 { break; } }
    list.reverse();
    if let Some(e) = extra { list.push(e); }
    DPath { nodes: list, next: 0 }
}
/// findClosestNode(x, y, z) over the built nodes from `j0` on.
pub fn closest_node(nodes: &[[i32; 3]], p: [f64; 3], j0: usize) -> usize {
    let n = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
    let mut g = 10000.0f32; let mut i = 0;
    for (k, q) in nodes.iter().enumerate().skip(j0) {
        let (a, b, c) = ((n[0] - q[0]) as f32, (n[1] - q[1]) as f32, (n[2] - q[2]) as f32);
        let h = a * a + b * b + c * c;
        if h < g { g = h; i = k; }
    }
    i
}
/// The node positions of findClosestNode: rings of 12 (radius 60), 8 (radius 40, 10 higher) and 4 (radius 20); y at least sea level + 10.
pub fn node_xz(i: usize) -> (i32, i32, i32) {
    let pi = std::f32::consts::PI;
    let d = std::f64::consts::PI;
    let (r, k, step, j) = if i < 12 { (60.0f32, i, (d / 12.0) as f32, 5) } else if i < 20 { (40.0, i - 12, (d / 8.0) as f32, 15) } else { (20.0, i - 20, (d / 4.0) as f32, 5) };
    let a = 2.0f32 * (-pi + step * k as f32);
    ((r * mth_cos(a)).floor() as i32, (r * mth_sin(a)).floor() as i32, j)
}

impl Server {
    /// The fight's crystalsAlive when the dragon has a fight.
    fn dragon_fight_crystals(&self, m: &Mob) -> Option<i32> { if dv(m).fight { self.ents.boss.dragon.fight.as_ref().map(|f| f.crystals_alive) } else { None } }
    /// findClosestNode(): the nodes built on first use.
    pub fn dragon_closest_node(&mut self, m: &mut Mob) -> usize { let p = m.pos; self.dragon_closest_node_at(m, p) }
    pub fn dragon_closest_node_at(&mut self, m: &mut Mob, p: [f64; 3]) -> usize {
        if dv(m).nodes.is_empty() {
            let sea = super::super::undead::SEA;
            let nodes: Vec<[i32; 3]> = (0..24).map(|i| { let (l, mm, j) = node_xz(i); [l, (sea + 10).max(super::super::illager::motion_blocking_no_leaves(self, l, mm) + j), mm] }).collect();
            dg(m).nodes = nodes;
        }
        let j0 = if self.dragon_fight_crystals(m).map_or(true, |c| c == 0) { 12 } else { 0 };
        closest_node(&dv(m).nodes, p, j0)
    }
    fn dragon_find_path(&mut self, m: &mut Mob, i: usize, j: usize, extra: Option<[i32; 3]>) -> Option<DPath> {
        let l0 = if self.dragon_fight_crystals(m).map_or(true, |c| c == 0) { 12 } else { 0 };
        find_path(&dv(m).nodes, i, j, extra, l0)
    }
    /// The podium's top: getHeightmapPos(MOTION_BLOCKING_NO_LEAVES, EndPodiumFeature.getLocation(fightOrigin)).
    pub fn dragon_podium(&self, m: &Mob) -> [i32; 3] { let o = dv(m).origin; [o[0], super::super::illager::motion_blocking_no_leaves(self, o[0], o[2]), o[2]] }
    /// EnderDragonPhaseManager.setPhase.
    pub fn dragon_set_phase(&mut self, m: &mut Mob, p: u8) {
        let cur = dv(m).phase;
        if cur == Some(p) { return; }
        // DragonSittingFlamingPhase.end: the flame goes
        if cur == Some(SITTING_FLAMING) { if let Some(id) = dg(m).ph.sf_flame.take() { if let Some(c) = self.ents.thrown.clouds.iter_mut().find(|c| c.id == id) { c.removed = true; } } }
        dg(m).phase = Some(p);
        m.dirty.own = true;
        begin(m, p);
    }
    /// LivingEntity.hasLineOfSight without the Sensing cache (the strafe's own check).
    fn dragon_los(&self, m: &Mob, l: &Liv) -> bool {
        let a = [m.pos[0], m.eye_y(), m.pos[2]]; let b = [l.pos[0], l.eye_y(), l.pos[2]];
        dist2(a, b).sqrt() <= 128.0 && super::super::clip(&self.s, a, b).is_none()
    }

    /// EnderDragon.aiStep (server side).
    pub fn dragon_ai_step(&mut self, m: &mut Mob) {
        // the fight link: a dragon whose UUID the fight names
        if !dv(m).fight && self.ents.boss.dragon.fight.as_ref().map_or(false, |f| f.dragon_uuid == Some(m.uuid)) {
            dg(m).fight = true; dg(m).origin = self.ents.boss.dragon.fight.as_ref().map_or([0; 3], |f| f.origin);
        }
        dg(m).o_flap = dv(m).flap;
        if m.hp <= 0.0 { for _ in 0..3 { m.rng.next_float(); } return; }
        self.dragon_check_crystals(m);
        let v = m.vel;
        let mut g = 0.2f32 / ((v[0] * v[0] + v[2] * v[2]).sqrt() as f32 * 10.0 + 1.0);
        g *= 2.0f64.powf(v[1]) as f32;
        let add = if sitting(phase(m)) { 0.1 } else if dv(m).in_wall { g * 0.5 } else { g };
        dg(m).flap += add;
        m.yaw = wrap(m.yaw);
        // the latency positions
        if dv(m).ptr < 0 { let (y, py) = (m.yaw as f64, m.pos[1]); for p in dg(m).positions.iter_mut() { *p = [y, py]; } }
        { let d = dg(m); d.ptr += 1; if d.ptr == 64 { d.ptr = 0; } }
        let (y, py) = (m.yaw as f64, m.pos[1]);
        { let d = dg(m); let k = d.ptr as usize; d.positions[k] = [y, py]; }
        // the phase's doServerTick, the new one's once when it changed
        let p = phase(m);
        self.dragon_phase_tick(m, p);
        if m.removed { return; }
        let p2 = phase(m);
        if p2 != p { self.dragon_phase_tick(m, p2); }
        let p = phase(m);
        if let Some(t) = fly_target(m) { self.dragon_fly(m, t, p); }
        m.body = m.yaw;
        let old = dv(m).parts;
        let s = ((latency(m, 5)[1] - latency(m, 10)[1]) as f32) * 10.0 * DEG;
        let (t, u) = (mth_cos(s), mth_sin(s));
        let vv = m.yaw * DEG;
        let (w, x) = (mth_sin(vv), mth_cos(vv));
        self.dragon_part(m, BODY, (w * 0.5) as f64, 0.0, (-x * 0.5) as f64);
        self.dragon_part(m, WING1, (x * 4.5) as f64, 2.0, (w * 4.5) as f64);
        self.dragon_part(m, WING2, (x * -4.5) as f64, 2.0, (w * -4.5) as f64);
        if m.hurt_time == 0 {
            for wing in [WING1, WING2] {
                let b = part_bb(m, wing);
                let q = [b[0] - 4.0, b[1] - 2.0 - 2.0, b[2] - 4.0, b[3] + 4.0, b[4] + 2.0 - 2.0, b[5] + 4.0];
                let list = self.entities_in(q, Some(m.id));
                self.dragon_knock_back(m, list);
            }
            for part in [HEAD, NECK] {
                let b = part_bb(m, part);
                let q = [b[0] - 1.0, b[1] - 1.0, b[2] - 1.0, b[3] + 1.0, b[4] + 1.0, b[5] + 1.0];
                let list = self.entities_in(q, Some(m.id));
                self.dragon_hurt_list(m, list);
            }
        }
        let ya = m.yaw * DEG - dv(m).y_rot_a * 0.01;
        let (yy, zz) = (mth_sin(ya), mth_cos(ya));
        let aa = if sitting(phase(m)) { -1.0f32 } else { (latency(m, 5)[1] - latency(m, 0)[1]) as f32 };
        self.dragon_part(m, HEAD, (yy * 6.5 * t) as f64, (aa + u * 6.5) as f64, (-zz * 6.5 * t) as f64);
        self.dragon_part(m, NECK, (yy * 5.5 * t) as f64, (aa + u * 5.5) as f64, (-zz * 5.5 * t) as f64);
        let ds = latency(m, 5);
        for ab in 0..3 {
            let es = latency(m, 12 + ab * 2);
            let ac = m.yaw * DEG + (wrap_d(es[0] - ds[0]) as f32) * DEG;
            let (nx, o) = (mth_sin(ac), mth_cos(ac));
            let ad = (ab + 1) as f32 * 2.0;
            self.dragon_part(m, 3 + ab as usize, (-(w * 1.5 + nx * ad) * t) as f64, es[1] - ds[1] - ((ad + 1.5) * u) as f64 + 1.5, ((x * 1.5 + o * ad) * t) as f64);
        }
        let (hb, nb, bb) = (part_bb(m, HEAD), part_bb(m, NECK), part_bb(m, BODY));
        let a = self.dragon_check_walls(m, hb);
        let b = self.dragon_check_walls(m, nb);
        let c = self.dragon_check_walls(m, bb);
        dg(m).in_wall = a | b | c;
        self.fight_update_dragon(m);
        let _ = old;
    }
    fn dragon_part(&mut self, m: &mut Mob, i: usize, d: f64, e: f64, f: f64) { let p = [m.pos[0] + d, m.pos[1] + e, m.pos[2] + f]; dg(m).parts[i] = p; }
    /// The steering of aiStep towards the phase's target.
    fn dragon_fly(&mut self, m: &mut Mob, t: [f64; 3], p: u8) {
        let d = t[0] - m.pos[0];
        let mut e = t[1] - m.pos[1];
        let j = t[2] - m.pos[2];
        let k = d * d + e * e + j * j;
        let l = fly_speed(p);
        let mm = (d * d + j * j).sqrt();
        if mm > 0.0 { e = (e / mm).clamp(-l as f64, l as f64); }
        m.vel[1] += e * 0.01;
        m.yaw = wrap(m.yaw);
        let v33 = norm([t[0] - m.pos[0], t[1] - m.pos[1], t[2] - m.pos[2]]);
        let v34 = norm([mth_sin(m.yaw * DEG) as f64, m.vel[1], -(mth_cos(m.yaw * DEG) as f64)]);
        let n = ((dot(v34, v33) as f32 + 0.5) / 1.5).max(0.0);
        if d.abs() > 1.0E-5f32 as f64 || j.abs() > 1.0E-5f32 as f64 {
            let o = wrap(180.0 - super::super::atan2(d, j) as f32 * (180.0f32 / std::f32::consts::PI) - m.yaw).clamp(-50.0, 50.0);
            let ts = turn_speed(m, p);
            let dd = dg(m); dd.y_rot_a *= 0.8; dd.y_rot_a += o * ts;
            let ra = dd.y_rot_a;
            m.yaw += ra * 0.1;
        }
        let o = (2.0 / (k + 1.0)) as f32;
        self.move_relative(m, 0.06 * (n * o + (1.0 - o)), [0.0, 0.0, -1.0]);
        // Entity.move with noPhysics: the position moves by the motion (x 0.8 in a wall)
        let mv = if dv(m).in_wall { let s = 0.8f32 as f64; [m.vel[0] * s, m.vel[1] * s, m.vel[2] * s] } else { m.vel };
        m.pos = [m.pos[0] + mv[0], m.pos[1] + mv[1], m.pos[2] + mv[2]];
        let v35 = norm(m.vel);
        let q = 0.8 + 0.15 * (dot(v35, v34) + 1.0) / 2.0;
        m.vel = [m.vel[0] * q, m.vel[1] * 0.91f32 as f64, m.vel[2] * q];
    }
    /// checkCrystals.
    fn dragon_check_crystals(&mut self, m: &mut Mob) {
        if let Some(c) = dv(m).nearest_crystal {
            if !self.ents.boss.dragon.crystals.iter().any(|x| x.id == c && !x.removed) { dg(m).nearest_crystal = None; }
            else if m.tick_count % 10 == 0 && m.hp < m.max_hp() { let h = m.hp + 1.0; m.set_hp(h); }
        }
        if m.rng.next_int_b(10) == 0 {
            let b = m.bb();
            let q = [b[0] - 32.0, b[1] - 32.0, b[2] - 32.0, b[3] + 32.0, b[4] + 32.0, b[5] + 32.0];
            let mut best: Option<(f64, i32)> = None;
            for c in self.ents.boss.dragon.crystals.iter().filter(|c| !c.removed && meets(&c.bb(), &q)) {
                let e = dist2(c.pos, m.pos);
                if best.map_or(true, |b| e < b.0) { best = Some((e, c.id)); }
            }
            dg(m).nearest_crystal = best.map(|b| b.1);
        }
    }
    fn dragon_src(m: &Mob) -> Src { Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None } }
    /// knockBack: the living entities under a wing, pushed from the body's centre, 5 damage when not sitting.
    fn dragon_knock_back(&mut self, m: &mut Mob, list: Vec<Liv>) {
        let b = part_bb(m, BODY);
        let (d, e) = ((b[0] + b[3]) / 2.0, (b[2] + b[5]) / 2.0);
        let sit = sitting(phase(m));
        for l in list {
            if l.creative || l.spectator || !l.alive { continue; }
            let (f, g) = (l.pos[0] - d, l.pos[2] - e);
            let h = (f * f + g * g).max(0.1);
            let push = [f / h * 4.0, 0.2f32 as f64, g / h * 4.0];
            let (ts, tc) = match l.player { Some(pi) => (0, self.players[pi].tick_count as i32), None => self.ents.get(l.id).map_or((0, 0), |o| (o.hurt_by_ts, o.tick_count)) };
            if l.player.is_none() { if let Some(o) = self.ents.get_mut(l.id) { o.vel = [o.vel[0] + push[0], o.vel[1] + push[1], o.vel[2] + push[2]]; o.impulse = true; } }
            if !sit && ts < tc - 2 {
                let ok = self.hurt_any(l.id, 5.0, Self::dragon_src(m));
                if ok && l.player.is_some() { self.ents.ev.push(super::super::track::Ev::Velocity(l.id, push)); }
            }
        }
    }
    /// hurt(List): 10 mob_attack damage to every living entity.
    fn dragon_hurt_list(&mut self, m: &mut Mob, list: Vec<Liv>) {
        for l in list { if l.creative || l.spectator || !l.alive { continue; } self.hurt_any(l.id, 10.0, Self::dragon_src(m)); }
    }
    /// checkWalls: whether a block that stays is in the box.
    pub fn dragon_check_walls(&mut self, m: &mut Mob, b: [f64; 6]) -> bool {
        let (i, j, k, l, mm, n) = (b[0].floor() as i32, b[1].floor() as i32, b[2].floor() as i32, b[3].floor() as i32, b[4].floor() as i32, b[5].floor() as i32);
        let (mut bl, mut bl2) = (false, false);
        let grief = self.rule("mobGriefing");
        for o in i..=l { for p in j..=mm { for q in k..=n {
            let name = self.s.name(o, p, q).to_string();
            if matches!(name.as_str(), "air" | "cave_air" | "void_air") || dragon_transparent(&name) { continue; }
            if grief && !dragon_immune(&name) {
                let f = crate::fluid::legacy_block(&mut self.s, [o, p, q]);
                bl2 = crate::redstone::level_set(&mut self.s, [o, p, q], f, 3) || bl2;
            } else { bl = true; }
        } } }
        if bl2 {
            let x = i + m.rng.next_int_b(l - i + 1); let y = j + m.rng.next_int_b(mm - j + 1); let z = k + m.rng.next_int_b(n - k + 1);
            self.level_event(2008, [x, y, z], 0);
        }
        bl
    }

    /// The phases' doServerTick.
    pub fn dragon_phase_tick(&mut self, m: &mut Mob, p: u8) {
        match p {
            HOLDING_PATTERN => {
                let d = dv(m).ph.hp_target.map_or(0.0, |t| dist2(t, m.pos));
                if d < 100.0 || d > 22500.0 || m.hcoll || m.vcoll { self.holding_new_target(m); }
            }
            STRAFE_PLAYER => self.strafe_tick(m),
            LANDING_APPROACH => {
                let d = dv(m).ph.la_target.map_or(0.0, |t| dist2(t, m.pos));
                if d < 100.0 || d > 22500.0 || m.hcoll || m.vcoll { self.landing_approach_new_target(m); }
            }
            LANDING => {
                if dv(m).ph.ld_target.is_none() { let b = self.dragon_podium(m); dg(m).ph.ld_target = Some([b[0] as f64 + 0.5, b[1] as f64, b[2] as f64 + 0.5]); }
                if dv(m).ph.ld_target.map_or(false, |t| dist2(t, m.pos) < 1.0) { dg(m).ph.sf_count = 0; self.dragon_set_phase(m, SITTING_SCANNING); }
            }
            TAKEOFF => {
                if !dv(m).ph.to_first && dv(m).ph.to_path.is_some() {
                    let b = self.dragon_podium(m);
                    if !(dist_center(b, m.pos) < 100.0) { self.dragon_set_phase(m, HOLDING_PATTERN); }
                } else { dg(m).ph.to_first = false; self.takeoff_new_target(m); }
            }
            SITTING_FLAMING => self.flaming_tick(m),
            SITTING_SCANNING => self.scanning_tick(m),
            SITTING_ATTACKING => { let t = dv(m).ph.sa_ticks; dg(m).ph.sa_ticks += 1; if t >= 40 { self.dragon_set_phase(m, SITTING_FLAMING); } }
            CHARGING_PLAYER => {
                if dv(m).ph.cp_target.is_none() { self.dragon_set_phase(m, HOLDING_PATTERN); }
                else if dv(m).ph.cp_since > 0 && { let t = dv(m).ph.cp_since; dg(m).ph.cp_since += 1; t >= 10 } { self.dragon_set_phase(m, HOLDING_PATTERN); }
                else {
                    let d = dv(m).ph.cp_target.map_or(0.0, |t| dist2(t, m.pos));
                    if d < 100.0 || d > 22500.0 || m.hcoll || m.vcoll { dg(m).ph.cp_since += 1; }
                }
            }
            DYING => {
                dg(m).ph.dy_time += 1;
                if dv(m).ph.dy_target.is_none() { let o = dv(m).origin; let y = crate::weather::motion_blocking(&self.s, o[0], o[2]); dg(m).ph.dy_target = Some([o[0] as f64 + 0.5, y as f64, o[2] as f64 + 0.5]); }
                let d = dv(m).ph.dy_target.map_or(0.0, |t| dist2(t, m.pos));
                if !(d < 100.0) && !(d > 22500.0) && !m.hcoll && !m.vcoll { m.set_hp(1.0); } else { m.set_hp(0.0); }
            }
            _ => { if dv(m).ph.hv_target.is_none() { dg(m).ph.hv_target = Some(m.pos); } }
        }
    }
    /// navigateToNextPathNode of a phase's path: the next node, 0 to 20 above it.
    fn dragon_next_node(m: &mut Mob, path: &mut Option<DPath>) -> Option<[f64; 3]> {
        let p = path.as_mut()?;
        if p.done() { return None; }
        let v = p.next_pos();
        p.advance();
        let mut f;
        loop { f = (v[1] as f32 + m.rng.next_float() * 20.0) as f64; if !(f < v[1] as f64) { break; } }
        Some([v[0] as f64, f, v[2] as f64])
    }
    /// The node index the holding pattern flies to next (clockwise or not, the inner ring without crystals).
    fn ring_next(&mut self, m: &mut Mob, j: usize, clockwise: &mut bool, ge: bool) -> usize {
        let mut ix = j as i32;
        if m.rng.next_int_b(8) == 0 { *clockwise = !*clockwise; ix = j as i32 + 6; }
        if *clockwise { ix += 1; } else { ix -= 1; }
        let c = self.dragon_fight_crystals(m);
        if c.map_or(false, |c| if ge { c >= 0 } else { c > 0 }) { ix %= 12; if ix < 0 { ix += 12; } } else { ix -= 12; ix &= 7; ix += 12; }
        ix as usize
    }
    /// DragonHoldingPatternPhase.findNewTarget.
    fn holding_new_target(&mut self, m: &mut Mob) {
        if dv(m).ph.hp_path.as_ref().map_or(false, |p| p.done()) {
            let b = self.dragon_podium(m);
            let i = self.dragon_fight_crystals(m).unwrap_or(0);
            if m.rng.next_int_b(i + 3) == 0 { self.dragon_set_phase(m, LANDING_APPROACH); return; }
            let c = super::super::goals::Cond { combat: true, range: 0.0, los: false, test_invisible: true, not_riding_only: false };
            let player = self.nearest_player(m, &c, [b[0] as f64, b[1] as f64, b[2] as f64]);
            let d = match player.and_then(|p| self.liv(p)) { Some(l) => dist_center(b, l.pos) / 512.0, None => 64.0 };
            if let Some(pl) = player {
                if m.rng.next_int_b((d + 2.0) as i32) == 0 || m.rng.next_int_b(i + 2) == 0 { self.strafe_player(m, pl); return; }
            }
        }
        if dv(m).ph.hp_path.as_ref().map_or(true, |p| p.done()) {
            let j = self.dragon_closest_node(m);
            let mut cw = dv(m).ph.hp_clockwise;
            let ix = self.ring_next(m, j, &mut cw, true);
            dg(m).ph.hp_clockwise = cw;
            let mut path = self.dragon_find_path(m, j, ix, None);
            if let Some(p) = path.as_mut() { p.advance(); }
            dg(m).ph.hp_path = path;
        }
        let mut path = dg(m).ph.hp_path.take();
        if let Some(t) = Self::dragon_next_node(m, &mut path) { dg(m).ph.hp_target = Some(t); }
        dg(m).ph.hp_path = path;
    }
    /// strafePlayer: STRAFE_PLAYER with the target.
    fn strafe_player(&mut self, m: &mut Mob, pl: i32) { self.dragon_set_phase(m, STRAFE_PLAYER); self.strafe_set_target(m, pl); }
    /// DragonStrafePlayerPhase.setTarget.
    fn strafe_set_target(&mut self, m: &mut Mob, pl: i32) {
        dg(m).ph.sp_attack = Some(pl);
        let Some(l) = self.liv(pl) else { return };
        let i = self.dragon_closest_node(m);
        let j = self.dragon_closest_node_at(m, l.pos);
        let (k, ll) = (l.pos[0].floor() as i32, l.pos[2].floor() as i32);
        let (d, e) = (k as f64 - m.pos[0], ll as f64 - m.pos[2]);
        let f = (d * d + e * e).sqrt();
        let g = (0.4f32 as f64 + f / 80.0 - 1.0).min(10.0);
        let mm = (l.pos[1] + g).floor() as i32;
        let mut path = self.dragon_find_path(m, i, j, Some([k, mm, ll]));
        if let Some(p) = path.as_mut() {
            p.advance();
            if let Some(t) = Self::dragon_next_node(m, &mut path) { dg(m).ph.sp_target = Some(t); }
        }
        dg(m).ph.sp_path = path;
    }
    /// DragonStrafePlayerPhase.doServerTick.
    fn strafe_tick(&mut self, m: &mut Mob) {
        let Some(t) = dv(m).ph.sp_attack.and_then(|a| self.liv(a)) else { self.dragon_set_phase(m, HOLDING_PATTERN); return };
        if dv(m).ph.sp_path.as_ref().map_or(false, |p| p.done()) {
            let (f, g) = (t.pos[0] - m.pos[0], t.pos[2] - m.pos[2]);
            let h = (f * f + g * g).sqrt();
            let i = (0.4f32 as f64 + h / 80.0 - 1.0).min(10.0);
            dg(m).ph.sp_target = Some([t.pos[0], t.pos[1] + i, t.pos[2]]);
        }
        let d = dv(m).ph.sp_target.map_or(0.0, |x| dist2(x, m.pos));
        if d < 100.0 || d > 22500.0 { self.strafe_new_target(m); }
        if dist2(t.pos, m.pos) < 4096.0 {
            if self.dragon_los(m, &t) {
                dg(m).ph.sp_charge += 1;
                let v3 = norm([t.pos[0] - m.pos[0], 0.0, t.pos[2] - m.pos[2]]);
                let v32 = norm([mth_sin(m.yaw * DEG) as f64, 0.0, -(mth_cos(m.yaw * DEG) as f64)]);
                let j = dot(v32, v3) as f32;
                let k = ((j as f64).acos() * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 + 0.5;
                if dv(m).ph.sp_charge >= 5 && k >= 0.0 && k < 10.0 {
                    let v33 = super::super::cave::view_vector(m.pitch, m.yaw);
                    let hp = dv(m).parts[HEAD];
                    let (l, mm, n) = (hp[0] - v33[0], hp[1] + 0.5 * PARTS[HEAD].2 as f64 + 0.5, hp[2] - v33[2]);
                    let v34 = [t.pos[0] - l, t.pos[1] + 0.5 * t.h as f64 - mm, t.pos[2] - n];
                    self.level_event(1017, m.cell(), 0);
                    // new DragonFireball(level, dragon, direction normalised): the motion normalise(direction) x 0.1, then moveTo(l, m, n, 0, 0)
                    let dir = norm(norm(v34));
                    self.shoot_shot(ShotKind::Dragon, Some(m.id), [l, mm, n], [dir[0] * 0.1, dir[1] * 0.1, dir[2] * 0.1], 0.0, 0.0, 0.1);
                    dg(m).ph.sp_charge = 0;
                    if let Some(p) = dg(m).ph.sp_path.as_mut() { while !p.done() { p.advance(); } }
                    self.dragon_set_phase(m, HOLDING_PATTERN);
                }
            } else if dv(m).ph.sp_charge > 0 { dg(m).ph.sp_charge -= 1; }
        } else if dv(m).ph.sp_charge > 0 { dg(m).ph.sp_charge -= 1; }
    }
    /// DragonStrafePlayerPhase.findNewTarget.
    fn strafe_new_target(&mut self, m: &mut Mob) {
        if dv(m).ph.sp_path.as_ref().map_or(true, |p| p.done()) {
            let i = self.dragon_closest_node(m);
            let mut cw = dv(m).ph.sp_clockwise;
            let j = self.ring_next(m, i, &mut cw, false);
            dg(m).ph.sp_clockwise = cw;
            let mut path = self.dragon_find_path(m, i, j, None);
            if let Some(p) = path.as_mut() { p.advance(); }
            dg(m).ph.sp_path = path;
        }
        let mut path = dg(m).ph.sp_path.take();
        if let Some(t) = Self::dragon_next_node(m, &mut path) { dg(m).ph.sp_target = Some(t); }
        dg(m).ph.sp_path = path;
    }
    /// DragonLandingApproachPhase.findNewTarget.
    fn landing_approach_new_target(&mut self, m: &mut Mob) {
        if dv(m).ph.la_path.as_ref().map_or(true, |p| p.done()) {
            let i = self.dragon_closest_node(m);
            let b = self.dragon_podium(m);
            let c = super::super::goals::Cond { combat: true, range: 0.0, los: false, test_invisible: true, not_riding_only: false };
            let player = self.nearest_player(m, &c, [b[0] as f64, b[1] as f64, b[2] as f64]).and_then(|p| self.liv(p));
            let j = match player {
                Some(l) => { let v = norm([l.pos[0], 0.0, l.pos[2]]); self.dragon_closest_node_at(m, [-v[0] * 40.0, 105.0, -v[2] * 40.0]) }
                None => self.dragon_closest_node_at(m, [40.0, b[1] as f64, 0.0]),
            };
            let mut path = self.dragon_find_path(m, i, j, Some(b));
            if let Some(p) = path.as_mut() { p.advance(); }
            dg(m).ph.la_path = path;
        }
        let mut path = dg(m).ph.la_path.take();
        if let Some(t) = Self::dragon_next_node(m, &mut path) { dg(m).ph.la_target = Some(t); }
        let done = path.as_ref().map_or(false, |p| p.done());
        dg(m).ph.la_path = path;
        if done { self.dragon_set_phase(m, LANDING); }
    }
    /// getHeadLookVector(1.0): Landing and Takeoff look down by the distance to the podium, the sitting phases 45 degrees down.
    pub fn dragon_head_look(&self, m: &Mob) -> [f64; 3] {
        let p = phase(m);
        if p == LANDING || p == TAKEOFF {
            let b = self.dragon_podium(m);
            let g = ((dist_center(b, m.pos)).sqrt() as f32 / 4.0).max(1.0);
            let h = 6.0 / g;
            super::super::cave::view_vector(-h * 1.5 * 5.0, m.yaw)
        } else if sitting(p) { super::super::cave::view_vector(-45.0, m.yaw) } else { super::super::cave::view_vector(m.pitch, m.yaw) }
    }
    /// DragonTakeoffPhase.findNewTarget.
    fn takeoff_new_target(&mut self, m: &mut Mob) {
        let i = self.dragon_closest_node(m);
        let v = self.dragon_head_look(m);
        let mut j = self.dragon_closest_node_at(m, [-v[0] * 40.0, 105.0, -v[2] * 40.0]) as i32;
        if self.dragon_fight_crystals(m).map_or(false, |c| c > 0) { j %= 12; if j < 0 { j += 12; } } else { j -= 12; j &= 7; j += 12; }
        let mut path = self.dragon_find_path(m, i, j as usize, None);
        // navigateToNextPathNode: advance, then the next node
        if let Some(p) = path.as_mut() {
            p.advance();
            if !p.done() {
                if let Some(t) = Self::dragon_next_node(m, &mut path) { dg(m).ph.to_target = Some(t); }
            }
        }
        dg(m).ph.to_path = path;
    }
    /// DragonSittingFlamingPhase.doServerTick.
    fn flaming_tick(&mut self, m: &mut Mob) {
        dg(m).ph.sf_ticks += 1;
        let t = dv(m).ph.sf_ticks;
        if t >= 200 {
            let p = if dv(m).ph.sf_count >= 4 { TAKEOFF } else { SITTING_SCANNING };
            self.dragon_set_phase(m, p);
        } else if t == 10 {
            let hp = dv(m).parts[HEAD];
            let v = norm([hp[0] - m.pos[0], 0.0, hp[2] - m.pos[2]]);
            let d = hp[0] + v[0] * 5.0 / 2.0;
            let e = hp[2] + v[2] * 5.0 / 2.0;
            let g = hp[1] + 0.5 * PARTS[HEAD].2 as f64;
            let mut h = g;
            let mut c = [d.floor() as i32, g.floor() as i32, e.floor() as i32];
            while matches!(self.s.name(c[0], c[1], c[2]), "air" | "cave_air" | "void_air") {
                h -= 1.0;
                if h < 0.0 { h = g; break; }
                c = [d.floor() as i32, h.floor() as i32, e.floor() as i32];
            }
            h = (h.floor() as i32 + 1) as f64;
            let id = self.dragon_cloud(Some(m.id), [d, h, e], 5.0, 200, 0.0, 0);
            dg(m).ph.sf_flame = Some(id);
        }
    }
    /// new AreaEffectCloud(level, x, y, z) with the dragon's breath, an owner, the radius, duration, radius per tick and HARM of `amp` (wait
    /// time 20, reapplication delay 20).
    pub fn dragon_cloud(&mut self, owner: Option<i32>, at: [f64; 3], radius: f32, duration: i32, per_tick: f32, amp: i32) -> i32 {
        let id = self.next_eid; self.next_eid += 1;
        let c = super::super::thrown::Cloud { id, pos: at, owner, potion: "", radius, radius_on_use: 0.0, radius_per_tick: per_tick, wait: 20, duration, duration_on_use: 0, reapply: 20,
            tick_count: 0, waiting: false, victims: vec![], removed: false, sent_radius: radius, fx: vec![(crate::serve::effect::Eff::InstantDamage, if amp > 0 { 1 } else { 0 }, amp)] };
        self.ents.thrown.clouds.push(c);
        self.ents.order.push(super::super::Ent::Thrown(id));
        id
    }
    /// DragonSittingScanningPhase.doServerTick.
    fn scanning_tick(&mut self, m: &mut Mob) {
        dg(m).ph.ss_time += 1;
        let c = super::super::goals::Cond::combat(20.0);
        let y = m.pos[1];
        let at = m.pos;
        let found = self.nearest_player_where(m, &c, at, &|_s, _m, l| (l.pos[1] - y).abs() <= 10.0).and_then(|p| self.liv(p));
        if let Some(l) = found {
            if dv(m).ph.ss_time > 25 { self.dragon_set_phase(m, SITTING_ATTACKING); return; }
            let v3 = norm([l.pos[0] - m.pos[0], 0.0, l.pos[2] - m.pos[2]]);
            let v32 = norm([mth_sin(m.yaw * DEG) as f64, 0.0, -(mth_cos(m.yaw * DEG) as f64)]);
            let f = dot(v32, v3) as f32;
            let g = ((f as f64).acos() * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 + 0.5;
            if g < 0.0 || g > 10.0 {
                let hp = dv(m).parts[HEAD];
                let (d, e) = (l.pos[0] - hp[0], l.pos[2] - hp[2]);
                let h = wrap_d(180.0 - super::super::atan2(d, e) * 180.0f32 as f64 / std::f32::consts::PI as f64 - m.yaw as f64).clamp(-100.0, 100.0);
                let mut i = (d * d + e * e).sqrt() as f32 + 1.0;
                let j = i;
                if i > 40.0 { i = 40.0; }
                let dd = dg(m); dd.y_rot_a *= 0.8; dd.y_rot_a += h as f32 * (0.7 / i / j);
                let ra = dd.y_rot_a;
                m.yaw += ra;
            }
        } else if dv(m).ph.ss_time >= 100 {
            let c = super::super::goals::Cond::combat(150.0);
            let l = self.nearest_player(m, &c, at).and_then(|p| self.liv(p));
            self.dragon_set_phase(m, TAKEOFF);
            if let Some(l) = l { self.dragon_set_phase(m, CHARGING_PLAYER); dg(m).ph.cp_target = Some(l.pos); }
        }
    }

    /// EnderDragon.hurt(part, source, f) (EnderDragon.hurt(source, f) is the body's). Some(result) when it decided; None inside reallyHurt.
    pub fn dragon_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        if dv(m).really { return None; }
        let part = match self.ents.boss.dragon.part { Some((d, i)) if d == m.id => { self.ents.boss.dragon.part = None; i } _ => BODY };
        Some(self.dragon_hurt_part(m, part, f, src))
    }
    pub fn dragon_hurt_part(&mut self, m: &mut Mob, part: usize, mut f: f32, src: Src) -> bool {
        let p = phase(m);
        if p == DYING { return false; }
        // AbstractDragonSittingPhase.onHurt: an arrow or a (player's) wind charge is set on fire for a second and does nothing
        if matches!(p, SITTING_FLAMING | SITTING_SCANNING | SITTING_ATTACKING) {
            if let Some(d) = src.direct {
                let arrow = self.ents.arrows.iter().any(|a| a.id == d);
                let wind = self.ents.boss.shots.iter().any(|s| s.id == d && matches!(s.kind, ShotKind::Wind { breeze: false, .. }));
                if arrow || wind {
                    if let Some(a) = self.ents.arrows.iter_mut().find(|a| a.id == d) { a.fire = a.fire.max(20); }
                    f = 0.0;
                }
            }
        }
        if part != HEAD { f = f / 4.0 + f.min(1.0); }
        if f < 0.01 { return false; }
        let by_player = src.attacker.map_or(false, |a| self.players.iter().any(|p| p.eid == a));
        if by_player || src.is_explosion() {
            let g = m.hp;
            dg(m).really = true;
            self.mob_hurt(m, f, src);
            dg(m).really = false;
            if m.hp <= 0.0 && !sitting(phase(m)) { m.set_hp(1.0); self.dragon_set_phase(m, DYING); }
            if sitting(phase(m)) {
                let s = dv(m).sitting_dmg + g - m.hp;
                dg(m).sitting_dmg = s;
                if s > 0.25 * m.max_hp() { dg(m).sitting_dmg = 0.0; self.dragon_set_phase(m, TAKEOFF); }
            }
        }
        true
    }
    /// A player's attack on a part id (the client's dragon id + 1 + index): the dragon's id, the part remembered for its hurt.
    pub fn dragon_part_target(&mut self, target: i32) -> i32 {
        if self.ents.get(target).is_some() { return target; }
        for k in 1..=8 {
            if self.ents.get(target - k).map_or(false, |m| m.kind == Kind::EnderDragon) { self.ents.boss.dragon.part = Some((target - k, (k - 1) as usize)); return target - k; }
        }
        target
    }
    /// EnderDragon.onCrystalDestroyed.
    pub fn dragon_crystal_destroyed(&mut self, m: &mut Mob, crystal: i32, cell: [i32; 3], src: Src) {
        let attacker_player = src.attacker.filter(|a| self.players.iter().any(|p| p.eid == *a));
        let player = attacker_player.or_else(|| {
            // getNearestPlayer(CRYSTAL_DESTROY_TARGETING, x, y, z): forCombat, no attacker (no range or sight)
            let at = [cell[0] as f64, cell[1] as f64, cell[2] as f64];
            let mut best: Option<(f64, i32)> = None;
            for pi in 0..self.players.len() {
                let l = self.player_liv(pi);
                if !l.enemy_ok() || self.difficulty == 0 { continue; }
                let d = dist2(l.pos, at);
                if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
            }
            best.map(|b| b.1)
        });
        if dv(m).nearest_crystal == Some(crystal) {
            let ty = if player.is_some() { "player_explosion" } else { "explosion" };
            self.dragon_hurt_part(m, HEAD, 10.0, Src { ty, attacker: player, direct: Some(crystal), pos: None, direct_vel: None });
        }
        // DragonHoldingPatternPhase.onCrystalDestroyed
        if phase(m) == HOLDING_PATTERN {
            if let Some(pl) = player { if self.liv(pl).map_or(false, |l| l.enemy_ok()) { self.strafe_player(m, pl); } }
        }
    }
    /// EnderDragon.tickDeath.
    pub fn dragon_tick_death(&mut self, m: &mut Mob) {
        self.fight_update_dragon(m);
        dg(m).death_time += 1;
        let t = dv(m).death_time;
        if (180..=200).contains(&t) { for _ in 0..3 { m.rng.next_float(); } }
        let bl = self.rule("doMobLoot");
        let first = dv(m).fight && self.ents.boss.dragon.fight.as_ref().map_or(false, |f| !f.previously_killed);
        let i = if first { 12000 } else { 500 };
        if t > 150 && t % 5 == 0 && bl { self.award_xp(m.pos, (i as f32 * 0.08).floor() as i32); }
        if t == 1 { self.level_event(1028, m.cell(), 0); }
        m.pos[1] += 0.1f32 as f64;
        if t == 200 {
            if bl { self.award_xp(m.pos, (i as f32 * 0.2).floor() as i32); }
            if dv(m).fight { self.fight_dragon_killed(m); }
            m.removed = true;
        }
    }
    /// readAdditionalSaveData: DragonPhase, DragonDeathTime.
    pub fn dragon_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        if let Some(p) = t.get("DragonPhase") { let p = phase_by_id(p.int()); self.dragon_set_phase(m, p); }
        if let Some(d) = t.get("DragonDeathTime") { dg(m).death_time = d.int() as i32; }
    }
    /// addAdditionalSaveData's own keys.
    pub fn dragon_save(m: &Mob) -> Vec<(String, crate::nbt::N)> {
        vec![("DragonPhase".into(), crate::nbt::N::Int(phase(m) as i32)), ("DragonDeathTime".into(), crate::nbt::N::Int(dv(m).death_time))]
    }
    /// DragonFireball.onHit: not on its owner; else the dragon's breath cloud (radius 3 growing to 7 over 600 ticks, HARM II) at the
    /// fireball or at the first living entity within 4 (the box inflated by 4, 2, 4), level event 2006. Whether the fireball is gone.
    pub(super) fn dragon_fireball_hit(&mut self, b: &mut super::Shot, ent: Option<i32>) -> bool {
        if ent.is_some() && ent == b.owner { return false; }
        let bb = b.bb();
        let q = [bb[0] - 4.0, bb[1] - 2.0, bb[2] - 4.0, bb[3] + 4.0, bb[4] + 2.0, bb[5] + 4.0];
        let mut at = b.pos;
        for l in self.entities_in(q, None) { if dist2(b.pos, l.pos) < 16.0 { at = l.pos; break; } }
        let owner = b.owner.filter(|o| self.liv(*o).is_some());
        self.level_event(2006, [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32], 1);
        self.dragon_cloud(owner, at, 3.0, 600, (7.0 - 3.0) / 600.0, 1);
        true
    }
    /// A new dragon in the level (EntityType.ENDER_DRAGON.create, moveTo, addFreshEntity), linked to the fight when `fight`.
    pub fn spawn_dragon(&mut self, pos: [f64; 3], yaw: f32, fight: Option<[i32; 3]>) -> i32 {
        let mut m = self.new_mob(Kind::EnderDragon, pos, yaw);
        if let Some(o) = fight { dg(&mut m).fight = true; dg(&mut m).origin = o; self.dragon_set_phase(&mut m, HOLDING_PATTERN); }
        self.add_mob(m)
    }
}
