//! Cat and Ocelot (vanilla 1.21.1): Cat.registerGoals (CatTemptGoal, CatRelaxOnOwnerGoal, CatLieOnBedGoal, CatSitOnBlockGoal with
//! MoveToBlockGoal, OcelotAttackGoal, the rabbit target), the variants (finalizeSpawn after AgeableMob's: FULL_MOON_SPAWNS on a full moon,
//! else DEFAULT_SPAWNS, from the level's random; all black and persistent inside a swamp hut), taming with raw cod or salmon (1 in 3,
//! sitting), the collar dye, feeding a tame cat (its nutrition), customServerAiStep's pose and sprint from the move speed (0.6 crouching,
//! 1.33 sprinting), removeWhenFarAway (wild and older than 2400 ticks). Ocelot: DATA_TRUSTING (1 in 3 per fish while the player is within
//! 3, events 41 / 40, persistent), OcelotAvoidEntityGoal (players while not trusting: added again by reassessTrustingGoals),
//! OcelotTemptGoal, the chicken target, removeWhenFarAway, checkSpawnObstruction (mod.rs ocelot_obstruction), AgeableMobGroupData(1.0).
//! Creepers flee cats and ocelots (Creeper's AvoidEntityGoal: // UNIT base creeper), phantoms too (Phantom: // UNIT cave phantom).
use super::super::goals::{reduced, set_look_at, G};
use super::super::{Kind, Mob, Server};
use super::{follow, is_tame, look, owner, panic, pv, set_ordered_to_sit, set_sitting_pose, st, stroll, target, GP, Mtb, PW};

/// The cat variants in registry order (tabby .. all_black); the default is black.
pub const VARIANTS: [&str; 11] = ["tabby", "black", "red", "siamese", "british_shorthair", "calico", "persian", "ragdoll", "white", "jellie", "all_black"];
pub const ALL_BLACK: i32 = 10;
const CAT_FOOD: &[&str] = &["cod", "salmon"];

/// Cat.registerGoals and Ocelot's (with reassessTrustingGoals' avoid goal at the end).
pub fn register(_srv: &mut Server, m: &mut Mob) {
    let tempt = |cat: bool| GP::Tempt { g: Box::new(G::Tempt { speed: 0.6, items: CAT_FOOD, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] }), cat, selected: None };
    let g = &mut m.goals; let t = &mut m.targets;
    if m.kind == Kind::Cat {
        g.add(1, G::Float); g.add(1, G::Pet(panic(1.5, false))); g.add(2, G::Pet(GP::Sit)); g.add(3, G::Pet(GP::RelaxOnOwner)); g.add(4, G::Pet(tempt(true)));
        g.add(5, G::Pet(GP::OnBlock { mtb: Mtb::new(1.1, 8, 6), bed: true }));
        g.add(6, G::Pet(follow(1.0, 10.0, 5.0)));
        g.add(7, G::Pet(GP::OnBlock { mtb: Mtb::new(0.8, 8, 1), bed: false }));
        g.add(8, G::Leap { target: None, yd: 0.3 });
        g.add(9, G::Pet(GP::OcelotAttack { target: None, time: 0 }));
        g.add(10, G::Breed { speed: 0.8, partner: None, love: 0 });
        g.add(11, stroll(0.8, 1.0000001E-5));
        g.add(12, look(10.0));
        t.add(1, G::Pet(target(PW::Rabbit, false, 10, true)));
        t.add(1, G::Pet(target(PW::Turtle, false, 10, true)));
        st(m).collar = 14; st(m).variant = 1;
    } else {
        g.add(1, G::Float); g.add(3, G::Pet(tempt(false))); g.add(7, G::Leap { target: None, yd: 0.3 }); g.add(8, G::Pet(GP::OcelotAttack { target: None, time: 0 }));
        g.add(9, G::Breed { speed: 0.8, partner: None, love: 0 }); g.add(10, stroll(0.8, 1.0000001E-5)); g.add(11, look(10.0));
        t.add(1, G::Pet(target(PW::Chicken, false, 0, false)));
        t.add(1, G::Pet(GP::Target { t: super::tg(false), want: PW::Turtle, interval: reduced(10), non_tame: false, target: None }));
        reassess_trusting(m);
    }
}
/// Ocelot.reassessTrustingGoals: the player avoid goal (16, 0.8, 1.33) at priority 4 while not trusting.
pub fn reassess_trusting(m: &mut Mob) {
    if let Some(i) = m.goals.list.iter().position(|w| matches!(w.g, G::Pet(GP::Avoid { who: PW::Player, .. }))) {
        if m.goals.list[i].running { m.nav.stop(); }
        m.goals.list.remove(i);
        for l in m.goals.locked.iter_mut() { if let Some(k) = *l { if k == i { *l = None; } else if k > i { *l = Some(k - 1); } } }
    }
    if !pv(m).trusting { m.goals.add(4, G::Pet(super::avoid(PW::Player, 16.0, 0.8, 1.33))); }
}
/// Cat / Ocelot.customServerAiStep: the pose (crouching at speed 0.6) and the sprint flag (1.33) from the move control (not synched here).
pub fn custom_step(m: &mut Mob) { let _ = m.mv.op == 1 && (m.mv.speed == 0.6 || m.mv.speed == 1.33); }
/// Cat.removeWhenFarAway / Ocelot's.
pub fn remove_when_far(m: &Mob) -> bool { if m.kind == Kind::Cat { !is_tame(m) && m.tick_count > 2400 } else { !pv(m).trusting && m.tick_count > 2400 } }

impl Server {
    /// Cat.finalizeSpawn after super's: the moon's variant list, then the swamp hut's black cat.
    pub fn cat_finalize_post(&mut self, m: &mut Mob) {
        let full = (self.day / 24000).rem_euclid(8) == 0;
        let n = if full { 11 } else { 10 };
        let v = self.s.rt.random.next_int_b(n);
        st(m).variant = v; m.dirty.own = true;
        let c = m.cell();
        if self.saved.structs.mobs_at("creature", c, false).map_or(false, |l| l.iter().any(|e| e.0 == "cat")) { st(m).variant = ALL_BLACK; m.persistent = true; }
    }
    /// Cat.mobInteract.
    pub fn cat_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        let eid = self.players[pi].eid;
        let food = CAT_FOOD.contains(&held);
        if is_tame(m) {
            if owner(m) == Some(eid) {
                if let Some(c) = held.strip_suffix("_dye").and_then(|c| super::super::breed::DYES.iter().position(|d| *d == c)) {
                    if c as u8 != pv(m).collar { st(m).collar = c as u8; m.dirty.own = true; self.consume_hand(pi, slot, 1); m.persistent = true; return true; }
                } else if food && m.hp < m.max_hp() {
                    self.consume_hand(pi, slot, 1);
                    if m.hp > 0.0 { m.set_hp(m.hp + 2.0); }
                    return true;
                }
                let r = self.animal_mob_interact(pi, m, slot, held);
                if !r { let s = super::ordered_to_sit(m); set_ordered_to_sit(m, !s); return true; }
                return r;
            }
        } else if food {
            self.consume_hand(pi, slot, 1);
            if m.rng.next_int_b(3) == 0 { super::tame(m, eid); set_ordered_to_sit(m, true); self.ents.ev.push(super::super::track::Ev::Status(m.id, 7)); }
            else { self.ents.ev.push(super::super::track::Ev::Status(m.id, 6)); }
            m.persistent = true;
            return true;
        }
        let r = self.animal_mob_interact(pi, m, slot, held);
        if r { m.persistent = true; }
        r
    }
    /// Ocelot.mobInteract: a fish while not trusting and the player within 3 (distanceToSqr < 9).
    pub fn ocelot_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if CAT_FOOD.contains(&held) && !pv(m).trusting && super::super::dist2(m.pos, self.players[pi].pos) < 9.0 {
            self.consume_hand(pi, slot, 1);
            if m.rng.next_int_b(3) == 0 {
                st(m).trusting = true; m.dirty.own = true; reassess_trusting(m);
                // spawnTrustingParticles: 7 gaussian triples
                for _ in 0..7 { for _ in 0..3 { m.rng.next_gaussian(); } }
                self.ents.ev.push(super::super::track::Ev::Status(m.id, 41));
                m.persistent = true;
            } else {
                for _ in 0..7 { for _ in 0..3 { m.rng.next_gaussian(); } }
                self.ents.ev.push(super::super::track::Ev::Status(m.id, 40));
            }
            return true;
        }
        self.animal_mob_interact(pi, m, slot, held)
    }
}

// ---- MoveToBlockGoal ----
/// MoveToBlockGoal.findNearestBlock from the mob's cell (the vertical offsets 0, 1, -1, 2, ... less one; the rings outwards).
pub fn find_nearest_block(srv: &mut Server, m: &Mob, range: i32, vrange: i32, valid: &mut dyn FnMut(&mut Server, [i32; 3]) -> bool) -> Option<[i32; 3]> {
    let bp = m.cell();
    let mut k = 0;
    while k <= vrange {
        for l in 0..range {
            let mut mm = 0;
            while mm <= l {
                let mut n = if mm < l && mm > -l { l } else { 0 };
                while n <= l {
                    let p = [bp[0] + mm, bp[1] + k - 1, bp[2] + n];
                    if valid(srv, p) { return Some(p); }
                    n = if n > 0 { -n } else { 1 - n };
                }
                mm = if mm > 0 { -mm } else { 1 - mm };
            }
        }
        k = if k > 0 { -k } else { 1 - k };
    }
    None
}
/// MoveToBlockGoal.canUse (nextStartTick, then the search).
pub fn mtb_can_use(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, next: i32, valid: &mut dyn FnMut(&mut Server, [i32; 3]) -> bool) -> bool {
    if mtb.next_start > 0 { mtb.next_start -= 1; return false; }
    mtb.next_start = next;
    match find_nearest_block(srv, m, mtb.range, mtb.vrange, valid) { Some(p) => { mtb.pos = p; true } None => false }
}
/// MoveToBlockGoal.start: the path to the block's top, tryTicks 0, maxStayTicks from two draws.
pub fn mtb_start(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb) {
    let p = mtb.pos;
    srv.move_to_pos(m, [p[0] as f64 + 0.5, (p[1] + 1) as f64, p[2] as f64 + 0.5], mtb.speed);
    mtb.try_ticks = 0;
    let a = m.rng.next_int_b(1200) + 1200;
    mtb.max_stay = m.rng.next_int_b(a) + 1200;
}
/// MoveToBlockGoal.tick (acceptedDistance 1, getMoveToTarget the cell above, a new path every 40 tries).
pub fn mtb_tick(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb) {
    let t = [mtb.pos[0], mtb.pos[1] + 1, mtb.pos[2]];
    let c = [t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5];
    if !(super::super::dist2(c, m.pos) < 1.0) {
        mtb.reached = false; mtb.try_ticks += 1;
        if mtb.try_ticks % 40 == 0 { srv.move_to_pos(m, [t[0] as f64 + 0.5, t[1] as f64, t[2] as f64 + 0.5], mtb.speed); }
    } else { mtb.reached = true; mtb.try_ticks -= 1; }
}
fn mtb_continue(mtb: &Mtb) -> bool { mtb.try_ticks >= -mtb.max_stay && mtb.try_ticks <= 1200 }
/// CatLieOnBedGoal.isValidTarget (a bed with air above) / CatSitOnBlockGoal.isValidTarget (a closed chest, a lit furnace, a bed's foot).
fn valid_cat_block(srv: &mut Server, p: [i32; 3], bed: bool) -> bool {
    let above = srv.s.name(p[0], p[1] + 1, p[2]);
    if !above.ends_with("air") { return false; }
    let id = srv.s.blk(p[0], p[1], p[2]).unwrap_or(srv.d.air);
    let n = srv.d.block(id).name.as_str();
    if bed { return n.ends_with("_bed"); }
    if n == "chest" { return true; }   // ChestBlockEntity.getOpenCount < 1: no player keeps a chest open here between ticks
    if n == "furnace" { return srv.d.prop_any(id, "lit").as_deref() == Some("true"); }
    n.ends_with("_bed") && srv.d.prop_any(id, "part").as_deref() != Some("head")
}
pub fn on_block_can_use(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, bed: bool) -> bool {
    if !is_tame(m) || super::ordered_to_sit(m) { return false; }
    if bed && pv(m).lying { return false; }
    let next = if bed { reduced(40) } else { reduced(200 + m.rng.next_int_b(200)) };
    mtb_can_use(srv, m, mtb, next, &mut |s: &mut Server, p| valid_cat_block(s, p, bed))
}
pub fn on_block_continue(srv: &mut Server, _m: &mut Mob, mtb: &mut Mtb, bed: bool) -> bool { mtb_continue(mtb) && valid_cat_block(srv, mtb.pos, bed) }
pub fn on_block_start(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, _bed: bool) { mtb_start(srv, m, mtb); set_sitting_pose(m, false); }
pub fn on_block_stop(m: &mut Mob, bed: bool) { if bed { set_lying(m, false); } else { set_sitting_pose(m, false); } }
pub fn on_block_tick(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, bed: bool) {
    mtb_tick(srv, m, mtb);
    if bed { set_sitting_pose(m, false); let r = mtb.reached; if !r { set_lying(m, false); } else if !pv(m).lying { set_lying(m, true); } }
    else { let r = mtb.reached; set_sitting_pose(m, r); }
    let _ = set_look_at;
}
pub fn set_lying(m: &mut Mob, b: bool) { if pv(m).lying != b { st(m).lying = b; m.dirty.own = true; } }
