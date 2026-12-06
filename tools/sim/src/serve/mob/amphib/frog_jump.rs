//! The frog's LONG_JUMP activity of vanilla 1.21.1 (FrogAi.initJumpActivity, unit DT12): LongJumpMidJump(TIME_BETWEEN_LONG_JUMPS 100-140,
//! FROG_STEP) at 0 and LongJumpToPreferredBlock(100-140, height 2, width 4, 3.5714288, FROG_PREFER_JUMP_TO, 0.5, isAcceptableLandingSpot)
//! at 1, valid without a tempting player, a breed target, the cooldown and IS_IN_WATER.
//!   LongJumpToRandomPos: checkExtraStartConditions (on ground, dry, not on honey; else the cooldown sample / 2 from the level's random),
//!   canStillUse (the start position, tries left, a chosen jump or candidates; else the cooldown sample / 2 and LOOK_TARGET erased), start
//!   (every cell of the box but the frog's own with the weight ceil(distSqr), BlockPos.betweenClosed order), tick (40 ticks after the choice:
//!   yRot from the body, discardFriction, the vector stretched by the jump boost, LONG_JUMP_MID_JUMP), pickCandidate (WeightedRandom from the
//!   level's random, removed; the landing test; calculateOptimalJumpVector; LOOK_TARGET; a jump only where createPath(pos, 0, 8) cannot reach).
//!   LongJumpToPreferredBlock: start draws the frog's nextFloat < 0.5; wanting preferred blocks, getJumpCandidate drains the list until a
//!   candidate stands on FROG_PREFER_JUMP_TO, else returns the first of the others (so pickCandidate tries one per tick then).
//!   LongJumpMidJump: the LONG_JUMPING pose and discardFriction while airborne; on stopping the landing slow-down (x 0.1 on ground), the
//!   pose back, the memory erased and the cooldown 100-140 from the level's random.
//! Difference: calculateOptimalJumpVector's Collections.shuffle draws from java.util.Collections' own unseeded Random on the real server
//! (dt.md, seeding table); here the angles keep the order 65, 70, 75, 80 (no draw). It matters only for a chosen jump.
use super::super::brain::behavior::{Ctl, Task};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker};
use super::super::{Mob, Server};
use super::st;
use MemSt::{Absent, Present, Registered};

const LONG_JUMPING: u8 = 6;
/// Entity.discardFriction of a long-jumping frog (LivingEntity.travel keeps the motion).
pub fn discard_friction(m: &Mob) -> bool { m.amph.as_ref().map_or(false, |a| a.discard_friction) }
fn set_pose(m: &mut Mob, p: u8) { if st(m).pose != p { st(m).pose = p; m.dirty.own = true; } }
/// TIME_BETWEEN_LONG_JUMPS.sample(level.random): UniformInt(100, 140).
fn sample(srv: &mut Server) -> i32 { srv.s.rt.random.next_int_b(41) + 100 }

/// FrogAi.initJumpActivity.
pub fn add_activity(br: &mut Brain) {
    br.add_activity_with_conditions(Act::LongJump, vec![(0, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::LongJumpMidJump, Present)], 100, 100, MidJump)),
        (1, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::LongJumpCooldownTicks, Absent), (Mem::LongJumpMidJump, Absent)], 200, 200, LongJump::default()))],
        vec![(Mem::TemptingPlayer, Absent), (Mem::BreedTarget, Absent), (Mem::LongJumpCooldownTicks, Absent), (Mem::IsInWater, Absent)]);
}

/// LongJumpMidJump(TIME_BETWEEN_LONG_JUMPS, FROG_STEP).
#[derive(Clone, Debug)]
struct MidJump;
impl Task for MidJump {
    fn name(&self) -> &'static str { "LongJumpMidJump" }
    fn still(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { !m.ground }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { st(m).discard_friction = true; set_pose(m, LONG_JUMPING); }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        // the landing sound has a fixed pitch (no draw)
        if m.ground { m.vel = [m.vel[0] * 0.1f32 as f64, m.vel[1], m.vel[2] * 0.1f32 as f64]; }
        st(m).discard_friction = false; set_pose(m, super::frog::STANDING);
        br.erase(Mem::LongJumpMidJump);
        let c = sample(srv);
        br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c));
    }
}

/// LongJumpToPreferredBlock (over LongJumpToRandomPos) with the frog's constants.
#[derive(Clone, Debug, Default)]
struct LongJump { cands: Vec<([i32; 3], i32)>, not_preferred: Vec<([i32; 3], i32)>, wanting: bool, initial: Option<[f64; 3]>, chosen: Option<[f64; 3]>, tries: i32, prepare: i64 }
impl Task for LongJump {
    fn name(&self) -> &'static str { "LongJumpToPreferredBlock" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        let c = m.cell();
        let bl = m.ground && !m.in_water && !m.in_lava() && srv.s.name(c[0], c[1], c[2]) != "honey_block";
        if !bl { let c = sample(srv) / 2; br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c)); }
        bl
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        // isInWaterOrBubble: the Rust in_water covers the bubble column's water
        let bl = self.initial == Some(m.pos) && self.tries > 0 && !m.in_water && (self.chosen.is_some() || !self.cands.is_empty());
        if !bl && !br.has(Mem::LongJumpMidJump) { let c = sample(srv) / 2; br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c)); br.erase(Mem::LookTarget); }
        bl
    }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        self.chosen = None; self.tries = 20; self.initial = Some(m.pos);
        let c = m.cell();
        self.cands.clear();
        // BlockPos.betweenClosedStream(width 4, height 2): x fastest, then y, then z
        for z in c[2] - 4..=c[2] + 4 { for y in c[1] - 2..=c[1] + 2 { for x in c[0] - 4..=c[0] + 4 {
            if [x, y, z] == c { continue; }
            let d = ((x - c[0]) as f64).powi(2) + ((y - c[1]) as f64).powi(2) + ((z - c[2]) as f64).powi(2);
            self.cands.push(([x, y, z], d.ceil() as i32));
        } } }
        self.not_preferred.clear();
        self.wanting = m.rng.next_float() < 0.5;
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        if let Some(j) = self.chosen {
            if t - self.prepare >= 40 {
                m.yaw = m.body;
                st(m).discard_friction = true;
                let d = (j[0] * j[0] + j[1] * j[1] + j[2] * j[2]).sqrt();
                let e = d + m.fx.jump_boost() as f64;
                m.vel = [j[0] * (e / d), j[1] * (e / d), j[2] * (e / d)]; m.impulse = true;
                br.put(Mem::LongJumpMidJump, MemVal::Bool(true));
            }
        } else { self.tries -= 1; self.pick(srv, m, br, t); }
    }
}
/// BlockTags.FROG_PREFER_JUMP_TO.
fn preferred(n: &str) -> bool { matches!(n, "lily_pad" | "big_dripleaf") }
impl LongJump {
    /// LongJumpToRandomPos.getJumpCandidate: WeightedRandom.getRandomItem from the level's random, removed from the list.
    fn draw(&mut self, srv: &mut Server) -> Option<([i32; 3], i32)> {
        let total: i64 = self.cands.iter().map(|c| c.1 as i64).sum();
        if total <= 0 { return None; }
        let mut i = srv.s.rt.random.next_int_b(total.min(i32::MAX as i64) as i32);
        let k = self.cands.iter().position(|c| { i -= c.1; i < 0 })?;
        Some(self.cands.remove(k))
    }
    /// LongJumpToPreferredBlock.getJumpCandidate.
    fn candidate(&mut self, srv: &mut Server) -> Option<([i32; 3], i32)> {
        if !self.wanting { return self.draw(srv); }
        while !self.cands.is_empty() {
            if let Some(c) = self.draw(srv) {
                let p = c.0;
                if preferred(srv.s.name(p[0], p[1] - 1, p[2])) { return Some(c); }
                self.not_preferred.push(c);
            }
        }
        if self.not_preferred.is_empty() { None } else { Some(self.not_preferred.remove(0)) }
    }
    fn pick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        while !self.cands.is_empty() {
            let Some((p, _)) = self.candidate(srv) else { continue };
            let c = m.cell();
            if (c[0] == p[0] && c[2] == p[2]) || !landing_ok(srv, m, p) { continue; }
            let v = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
            let f = (m.a.jump.value() * 3.5714288f32 as f64) as f32;
            let Some(j) = [65, 70, 75, 80].iter().find_map(|&a| super::super::pet::goat::jump_vector_dims(srv, m, v, f, a, m.w, m.h)) else { continue };
            br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p)));
            let path = srv.amph_create_path_f(m, p, 0, 8.0).flatten();
            if path.as_ref().map_or(true, |pa| !pa.reached) { self.chosen = Some(j); self.prepare = t; return; }
        }
    }
}
/// FrogAi.isAcceptableLandingSpot: no fluid in, below or above; on or in FROG_PREFER_JUMP_TO always; a trapdoor cell (or air over a
/// trapdoor) always; else LongJumpToRandomPos.defaultAcceptableLandingSpot (a solid-render floor, no malus).
fn landing_ok(srv: &Server, m: &Mob, p: [i32; 3]) -> bool {
    let (below, above) = ([p[0], p[1] - 1, p[2]], [p[0], p[1] + 1, p[2]]);
    if srv.bf(p).fluid != 0 || srv.bf(below).fluid != 0 || srv.bf(above).fluid != 0 { return false; }
    let (n, nb) = (srv.s.name(p[0], p[1], p[2]), srv.s.name(below[0], below[1], below[2]));
    if preferred(n) || preferred(nb) { return true; }
    use super::super::blocks::Pt;
    let pt = super::super::path::path_type_static(&srv.s, &srv.ents.table, p);
    let pt2 = super::super::path::path_type_static(&srv.s, &srv.ents.table, below);
    if pt == Pt::Trapdoor || (n.ends_with("air") && pt2 == Pt::Trapdoor) { return true; }
    srv.bf(below).solid_render && !super::super::goals::has_malus(srv, m, p)
}
