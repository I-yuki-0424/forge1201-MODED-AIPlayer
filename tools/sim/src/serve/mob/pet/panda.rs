//! Panda (vanilla 1.21.1, unit U10):
//!   the genes (Gene.getRandom from nextInt(16), getVariantFromGenes with the recessive brown and weak, setGeneFromParents with the 1 in 32
//!   mutations, setAttributes: weak 10 health, lazy speed 0.07), finalizeSpawn (two genes from the level's random, AgeableMobGroupData(0.2)),
//!   the entity data (17 unhappy, 18 sneeze, 19 eat counters, 20 / 21 the genes, 22 the flags: 2 sneeze, 4 roll, 8 sit, 16 on back),
//!   registerGoals in order (FloatGoal, PandaPanicGoal on PANIC_ENVIRONMENTAL_CAUSES, PandaBreedGoal with the bamboo search and the unhappy
//!   counter, PandaAttackGoal 1.2, TemptGoal (bamboo), PandaAvoidGoal of players 8 and monsters 4 for the worried, PandaSitGoal,
//!   PandaLieOnBackGoal, PandaSneezeGoal, PandaLookAtPlayerGoal, RandomLookAroundGoal, PandaRollGoal, FollowParentGoal 1.25,
//!   WaterAvoidingRandomStrollGoal; PandaHurtByTargetGoal alerting aggressive pandas), canPerformAction, PandaMoveControl, tick (the worried
//!   sit in thunder from unit U9's weather, the unhappy counter, the sneeze with its slime ball (PANDA_SNEEZE) and the jump of the pandas
//!   around, the roll's motion over 32 ticks, handleEating with its draws and the particle draws), pickUpItem (bamboo or cake in the main
//!   hand, a guaranteed drop), hurt (stops sitting), doHurtTarget (didBite), mobInteract (off its back, a baby ages up, love, else it sits
//!   and eats the item), the saved genes.
//! Differences: Math.random in the eating particles is not the level's random (no draw here); the sneeze particle is client-side.
use super::super::goals::{self, Cond, Tgt, G};
use super::super::{meets, bb_of, Kind, Mob, Server};
use super::super::super::items::Item;
use super::{st, GP, PW};

/// Panda.Gene: (name, recessive) by id.
pub const GENES: [(&str, bool); 7] = [("normal", false), ("lazy", false), ("worried", false), ("playful", false), ("brown", true), ("weak", true), ("aggressive", false)];
pub const NORMAL: u8 = 0; pub const LAZY: u8 = 1; pub const WORRIED: u8 = 2; pub const PLAYFUL: u8 = 3; pub const BROWN: u8 = 4; pub const WEAK: u8 = 5; pub const AGGRESSIVE: u8 = 6;
pub const SNEEZE: u8 = 2; pub const ROLL: u8 = 4; pub const SIT: u8 = 8; pub const ON_BACK: u8 = 16;

#[derive(Clone, Debug, Default)]
pub struct PandaSt {
    pub unhappy: i32, pub sneeze: i32, pub eat: i32, pub main: u8, pub hidden: u8, pub flags: u8,
    /// gotBamboo, didBite, rollCounter, rollDelta, sitAmount(O), onBackAmount(O), rollAmount(O).
    pub got_bamboo: bool, pub did_bite: bool, pub roll_counter: i32, pub roll_delta: [f64; 3],
    pub sit_amt: [f32; 2], pub back_amt: [f32; 2], pub roll_amt: [f32; 2],
}
fn p(m: &Mob) -> PandaSt { m.pet.as_ref().map(|x| x.panda.clone()).unwrap_or_default() }
fn pm(m: &mut Mob) -> &mut PandaSt { &mut st(m).panda }
pub fn flag(m: &Mob, f: u8) -> bool { m.pet.as_ref().map_or(false, |x| x.panda.flags & f != 0) }
fn set_flag(m: &mut Mob, f: u8, b: bool) { let x = pm(m); let n = if b { x.flags | f } else { x.flags & !f }; if n != x.flags { x.flags = n; m.dirty.own = true; } }
fn set_eat_counter(m: &mut Mob, i: i32) { if p(m).eat != i { pm(m).eat = i; m.dirty.own = true; } }
fn set_unhappy(m: &mut Mob, i: i32) { if p(m).unhappy != i { pm(m).unhappy = i; m.dirty.own = true; } }
fn set_sneeze_counter(m: &mut Mob, i: i32) { if p(m).sneeze != i { pm(m).sneeze = i; m.dirty.own = true; } }
pub fn eating(m: &Mob) -> bool { p(m).eat > 0 }
fn eat(m: &mut Mob, b: bool) { set_eat_counter(m, if b { 1 } else { 0 }); }
fn sit(m: &mut Mob, b: bool) { set_flag(m, SIT, b); }
fn sneeze(m: &mut Mob, b: bool) { set_flag(m, SNEEZE, b); if !b { set_sneeze_counter(m, 0); } }
/// Gene.getVariantFromGenes.
pub fn variant(m: &Mob) -> u8 { let x = p(m); if GENES[x.main as usize].1 { if x.main == x.hidden { x.main } else { NORMAL } } else { x.main } }
pub fn set_genes(m: &mut Mob, main: u8, hidden: u8) { let x = pm(m); x.main = main.min(6); x.hidden = hidden.min(6); m.dirty.own = true; }
/// Gene.getRandom.
pub fn random_gene(r: &mut crate::jrand::JRandom) -> u8 {
    let i = r.next_int_b(16);
    match i { 0 => LAZY, 1 => WORRIED, 2 => PLAYFUL, 4 => AGGRESSIVE, _ if i < 9 => WEAK, _ if i < 11 => BROWN, _ => NORMAL }
}
fn thundering(srv: &Server) -> bool { srv.s.rt.wx.is_thundering() }
/// Panda.isScared: worried in thunder.
pub fn scared(srv: &Server, m: &Mob) -> bool { variant(m) == WORRIED && thundering(srv) }
/// Panda.canPerformAction.
pub fn can_perform(srv: &Server, m: &Mob) -> bool { !flag(m, ON_BACK) && !scared(srv, m) && !eating(m) && !flag(m, ROLL) && !flag(m, SIT) }
fn food(id: &str) -> bool { id == "bamboo" }
fn food_or_cake(id: &str) -> bool { id == "bamboo" || id == "cake" }
/// Panda.setAttributes.
fn set_attributes(m: &mut Mob) {
    let v = variant(m);
    if v == WEAK { m.a.max_health.base = 10.0; }
    if v == LAZY { m.a.speed.base = 0.07f32 as f64; }
}
fn main_hand(m: &Mob) -> Option<&Item> { m.equip[0].as_ref() }
fn set_main_hand(m: &mut Mob, it: Option<Item>) { m.equip[0] = it; m.dirty.equip = true; }

/// The panda's goals (pet::GP::Panda).
#[derive(Clone, Debug)]
pub enum GPa {
    Panic(Box<GP>), Breed(Box<G>, i32), Attack(Box<G>), Avoid(Box<GP>), Sit(i32), LieOnBack(i32), Sneeze, Look(Box<G>), Roll, HurtBy(Box<G>),
}
impl GPa {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, LOOK, MOVE, TARGET};
        match self { GPa::Panic(_) | GPa::Avoid(_) | GPa::Sit(_) => MOVE, GPa::Breed(..) | GPa::Attack(_) => MOVE | LOOK, GPa::Look(_) => LOOK, GPa::Roll => MOVE | LOOK | JUMP, GPa::HurtBy(_) => TARGET, _ => 0 }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GPa::Attack(_)) }
}

/// Panda's constructor (canPickUpLoot) and registerGoals.
pub fn register(_srv: &mut Server, m: &mut Mob) {
    m.can_pick_up = true;
    let melee = G::Melee { speed: 1.2f32 as f64, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false };
    let g = &mut m.goals;
    let w = |x: GPa| G::Pet(GP::Panda(x));
    g.add(0, G::Float);
    g.add(2, w(GPa::Panic(Box::new(super::panic(2.0, true)))));
    g.add(2, w(GPa::Breed(Box::new(G::Breed { speed: 1.0, partner: None, love: 0 }), 0)));
    g.add(3, w(GPa::Attack(Box::new(melee))));
    g.add(4, G::Tempt { speed: 1.0, items: &["bamboo"], player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
    g.add(6, w(GPa::Avoid(Box::new(super::avoid(PW::Player, 8.0, 2.0, 2.0)))));
    g.add(6, w(GPa::Avoid(Box::new(super::avoid(PW::Monster, 4.0, 2.0, 2.0)))));
    g.add(7, w(GPa::Sit(0)));
    g.add(8, w(GPa::LieOnBack(0)));
    g.add(8, w(GPa::Sneeze));
    g.add(9, w(GPa::Look(Box::new(super::look(6.0)))));
    g.add(10, super::rl());
    g.add(12, w(GPa::Roll));
    g.add(13, G::FollowParent { speed: 1.25, parent: None, recalc: 0 });
    g.add(14, super::stroll(1.0, 0.001));
    m.targets.add(1, w(GPa::HurtBy(Box::new(G::HurtBy { t: Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() }, ts: 0, alert: false }))));
}

/// PandaBreedGoal.canFindBamboo: three layers up, the ring order of 8.
fn can_find_bamboo(srv: &Server, m: &Mob) -> bool {
    let b = m.cell();
    let step = |v: i32| if v > 0 { -v } else { 1 - v };
    for i in 0..3 { for j in 0..8 {
        let mut k = 0;
        while k <= j {
            let mut l = if k < j && k > -j { j } else { 0 };
            while l <= j { if srv.s.name(b[0] + k, b[1] + i, b[2] + l) == "bamboo" { return true; } l = step(l); }
            k = step(k);
        }
    } }
    false
}
/// The item entities of PANDA_ITEMS in the box inflated by d.
fn panda_items(srv: &Server, m: &Mob, d: f64) -> Vec<(u32, [f64; 3])> {
    let b = m.bb();
    let q = [b[0] - d, b[1] - d, b[2] - d, b[3] + d, b[4] + d, b[5] + d];
    srv.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && food_or_cake(&e.item) && meets(&bb_of(e.pos, 0.25, 0.25), &q)).map(|e| (e.id, e.pos)).collect()
}
/// Panda.tryToSit.
fn try_to_sit(m: &mut Mob) { if !m.in_water { m.zza = 0.0; m.nav.stop(); sit(m, true); } }

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GPa) -> bool {
    match g {
        GPa::Panic(x) => super::can_use(srv, m, x),
        GPa::Breed(x, cd) => {
            if !goals::goal_can_use(srv, m, x) || p(m).unhappy != 0 { return false; }
            if can_find_bamboo(srv, m) { return true; }
            if *cd <= m.tick_count {
                set_unhappy(m, 32);
                *cd = m.tick_count + 600;
                let c = Cond::non_combat(8.0);
                let pl = srv.nearest_player(m, &c, m.pos);
                for w in m.goals.list.iter_mut() { if let G::Pet(GP::Panda(GPa::Look(l))) = &mut w.g { if let G::LookAt { at, .. } = &mut **l { *at = pl; } } }
            }
            false
        }
        GPa::Attack(x) => can_perform(srv, m) && goals::goal_can_use(srv, m, x),
        GPa::Avoid(x) => variant(m) == WORRIED && can_perform(srv, m) && super::can_use(srv, m, x),
        GPa::Sit(cd) => {
            if *cd <= m.tick_count && !m.baby && !m.in_water && can_perform(srv, m) && p(m).unhappy <= 0 { !panda_items(srv, m, 6.0).is_empty() || main_hand(m).is_some() } else { false }
        }
        GPa::LieOnBack(cd) => *cd < m.tick_count && variant(m) == LAZY && can_perform(srv, m) && m.rng.next_int_b(goals::reduced(400)) == 1,
        GPa::Sneeze => {
            if m.baby && can_perform(srv, m) { if variant(m) == WEAK && m.rng.next_int_b(goals::reduced(500)) == 1 { true } else { m.rng.next_int_b(goals::reduced(6000)) == 1 } } else { false }
        }
        GPa::Look(x) => {
            let G::LookAt { dist, prob, at, .. } = &mut **x else { return false };
            if m.rng.next_float() >= *prob { return false; }
            if at.is_none() { let c = Cond { not_riding_only: true, ..Cond::non_combat(*dist as f64) }; let eye = [m.pos[0], m.eye_y(), m.pos[2]]; *at = srv.nearest_player(m, &c, eye); }
            can_perform(srv, m) && at.is_some()
        }
        GPa::Roll => {
            if !((m.baby || variant(m) == PLAYFUL) && m.ground) { return false; }
            if !can_perform(srv, m) { return false; }
            let f = m.yaw * (std::f32::consts::PI / 180.0);
            let (g2, h) = (-crate::jrand::mth_sin(f), crate::jrand::mth_cos(f));
            let i = if g2.abs() as f64 > 0.5 { (g2 as f64).signum() as i32 } else { 0 };
            let j = if h.abs() as f64 > 0.5 { (h as f64).signum() as i32 } else { 0 };
            let c = m.cell();
            if srv.bf([c[0] + i, c[1] - 1, c[2] + j]).air { return true; }
            if variant(m) == PLAYFUL && m.rng.next_int_b(goals::reduced(60)) == 1 { true } else { m.rng.next_int_b(goals::reduced(500)) == 1 }
        }
        GPa::HurtBy(x) => goals::goal_can_use(srv, m, x),
    }
}
fn sit_continue(m: &mut Mob) -> bool {
    if !m.in_water && (variant(m) == LAZY || m.rng.next_int_b(goals::reduced(600)) != 1) { m.rng.next_int_b(goals::reduced(2000)) != 1 } else { false }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GPa) -> bool {
    match g {
        GPa::Panic(x) => { if flag(m, SIT) { m.nav.stop(); return false; } super::can_continue(srv, m, x) }
        GPa::Breed(x, _) | GPa::Attack(x) => goals::goal_continue(srv, m, x),
        GPa::Avoid(x) => super::can_continue(srv, m, x),
        GPa::Sit(_) | GPa::LieOnBack(_) => sit_continue(m),
        GPa::Sneeze | GPa::Roll => false,
        GPa::Look(x) => matches!(**x, G::LookAt { at: Some(_), .. }) && goals::goal_continue(srv, m, x),
        GPa::HurtBy(x) => { let q = p(m); if !q.got_bamboo && !q.did_bite { goals::goal_continue(srv, m, x) } else { m.target = None; false } }
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GPa) {
    match g {
        GPa::Panic(x) | GPa::Avoid(x) => super::start(srv, m, x),
        GPa::Breed(x, _) | GPa::Attack(x) | GPa::Look(x) => goals::goal_start(srv, m, x),
        GPa::Sit(cd) => {
            let list = panda_items(srv, m, 8.0);
            if let (Some(&(_, pos)), None) = (list.first(), main_hand(m)) { srv.move_to_reach(m, pos, 1, 1.2f32 as f64); }
            else if main_hand(m).is_some() { try_to_sit(m); }
            *cd = 0;
        }
        GPa::LieOnBack(cd) => { set_flag(m, ON_BACK, true); *cd = 0; }
        GPa::Sneeze => sneeze(m, true),
        GPa::Roll => set_flag(m, ROLL, true),
        GPa::HurtBy(x) => {
            // HurtByTargetGoal.alertOthers with Panda's alertOther: pandas without a target whose mob flag is aggressive take the attacker
            let d = m.a.follow.value();
            let c = m.pos;
            let b = [c[0] - d, c[1] - 10.0, c[2] - d, c[0] + 1.0 + d, c[1] + 1.0 + 10.0, c[2] + 1.0 + d];
            let who = m.hurt_by;
            for l in srv.entities_in(b, Some(m.id)) {
                if l.kind != Some(Kind::Panda) { continue; }
                if let Some(o) = srv.ents.get_mut(l.id) { if o.target.is_none() && o.aggressive { o.target = who; } }
            }
            goals::goal_start(srv, m, x);
        }
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GPa) {
    match g {
        GPa::Panic(x) | GPa::Avoid(x) => super::stop(srv, m, x),
        GPa::Breed(x, _) | GPa::Attack(x) | GPa::Look(x) | GPa::HurtBy(x) => goals::goal_stop(srv, m, x),
        GPa::Sit(cd) => {
            if let Some(it) = main_hand(m).cloned() {
                srv.spawn_at_item(m, it, 0.0);
                set_main_hand(m, None);
                let i = if variant(m) == LAZY { m.rng.next_int_b(50) + 10 } else { m.rng.next_int_b(150) + 10 };
                *cd = m.tick_count + i * 20;
            }
            sit(m, false);
        }
        GPa::LieOnBack(cd) => { set_flag(m, ON_BACK, false); *cd = m.tick_count + 200; }
        GPa::Sneeze | GPa::Roll => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GPa) {
    match g {
        GPa::Panic(x) | GPa::Avoid(x) => super::tick(srv, m, x),
        GPa::Breed(x, _) | GPa::Attack(x) | GPa::HurtBy(x) => goals::goal_tick(srv, m, x),
        GPa::Look(x) => { if matches!(**x, G::LookAt { at: Some(_), .. }) { goals::goal_tick(srv, m, x); } }
        GPa::Sit(_) => { if !flag(m, SIT) && main_hand(m).is_some() { try_to_sit(m); } }
        _ => {}
    }
}

impl Server {
    /// Panda.finalizeSpawn before AgeableMob's: the genes from the level's random, setAttributes, AgeableMobGroupData(0.2).
    pub fn panda_finalize(&mut self, m: &mut Mob, group: &mut Option<super::super::spawn::Group>) {
        let a = random_gene(&mut self.s.rt.random); let b = random_gene(&mut self.s.rt.random);
        set_genes(m, a, b);
        set_attributes(m);
        m.hp = m.a.max_health.value() as f32;
        if group.is_none() { *group = Some(super::super::spawn::Group::Ageable { count: 0, baby_chance: 0.2, should_spawn_baby: true }); }
    }
    /// Panda.getBreedOffspring: setGeneFromParents (the child's random; each parent's own for its gene), setAttributes.
    pub fn panda_offspring(&mut self, m: &mut Mob, o: &mut Mob, c: &mut Mob) {
        let one = |x: &mut Mob| { let q = p(x); if x.rng.next_bool() { q.main } else { q.hidden } };
        let (a, b) = if c.rng.next_bool() { (one(m), one(o)) } else { (one(o), one(m)) };
        set_genes(c, a, b);
        if c.rng.next_int_b(32) == 0 { let g = random_gene(&mut c.rng); pm(c).main = g; }
        if c.rng.next_int_b(32) == 0 { let g = random_gene(&mut c.rng); pm(c).hidden = g; }
        set_attributes(c);
        c.hp = c.a.max_health.value() as f32;
    }
    /// Mob.aiStep's pickup with Panda.pickUpItem: bamboo or cake into an empty main hand, a guaranteed drop.
    pub fn panda_pickup(&mut self, m: &mut Mob) {
        if !m.can_pick_up || !m.alive() || m.dead || !self.rule("mobGriefing") { return; }
        let b = m.bb();
        let q = [b[0] - 1.0, b[1], b[2] - 1.0, b[3] + 1.0, b[4], b[5] + 1.0];
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && meets(&bb_of(e.pos, 0.25, 0.25), &q)).map(|e| e.id).collect();
        for id in ids {
            if main_hand(m).is_some() { return; }
            let Some(e) = self.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { continue };
            if !food_or_cake(&e.item) { continue; }
            let it = self.ent_items.get(&id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n));
            let n = it.n;
            set_main_hand(m, Some(it));
            m.drop_chance[0] = 2.0;
            m.persistent = true;
            self.take_item_entity(id, n);
        }
    }
    /// Panda.tick after Entity.tick.
    pub fn panda_tick(&mut self, m: &mut Mob) {
        if variant(m) == WORRIED {
            if thundering(self) && !m.in_water { sit(m, true); eat(m, false); } else if !eating(m) { sit(m, false); }
        }
        let t = m.target.and_then(|t| self.liv(t));
        if t.is_none() { let x = pm(m); x.got_bamboo = false; x.did_bite = false; }
        if p(m).unhappy > 0 {
            if let Some(l) = &t { goals::mob_look_at(m, l, 90.0, 90.0); }
            let u = p(m).unhappy - 1; set_unhappy(m, u);
        }
        if flag(m, SNEEZE) {
            let c = p(m).sneeze + 1; set_sneeze_counter(m, c);
            if c > 20 { sneeze(m, false); self.panda_after_sneeze(m); }
        }
        if flag(m, ROLL) { self.panda_roll(m); } else { pm(m).roll_counter = 0; }
        if flag(m, SIT) { m.pitch = 0.0; }
        let (s, b, r) = (flag(m, SIT), flag(m, ON_BACK), flag(m, ROLL));
        let step = |a: &mut [f32; 2], on: bool| { a[1] = a[0]; a[0] = if on { (a[0] + 0.15).min(1.0) } else { (a[0] - 0.19).max(0.0) }; };
        step(&mut pm(m).sit_amt, s);
        self.panda_eating(m);
        step(&mut pm(m).back_amt, b);
        step(&mut pm(m).roll_amt, r);
    }
    /// Panda.handleEating (with addEatingParticles' draws of the panda's random).
    fn panda_eating(&mut self, m: &mut Mob) {
        let held = main_hand(m).is_some();
        if !eating(m) && flag(m, SIT) && !scared(self, m) && held && m.rng.next_int_b(80) == 1 { eat(m, true); }
        else if !held || !flag(m, SIT) { eat(m, false); }
        if eating(m) {
            if p(m).eat % 5 == 0 { for _ in 0..6 { for _ in 0..2 { m.rng.next_float(); } m.rng.next_float(); m.rng.next_float(); m.rng.next_float(); } }
            if p(m).eat > 80 && m.rng.next_int_b(20) == 1 {
                if p(m).eat > 100 && main_hand(m).map_or(false, |i| food_or_cake(&i.id)) { set_main_hand(m, None); sit(m, false); }
                eat(m, false);
                return;
            }
            let c = p(m).eat + 1; set_eat_counter(m, c);
        }
    }
    /// Panda.handleRoll.
    fn panda_roll(&mut self, m: &mut Mob) {
        pm(m).roll_counter += 1;
        let rc = p(m).roll_counter;
        if rc > 32 { set_flag(m, ROLL, false); return; }
        let v = m.vel;
        if rc == 1 {
            let f = m.yaw * (std::f32::consts::PI / 180.0);
            let g = if m.baby { 0.1f32 } else { 0.2 };
            let d = [v[0] + (-crate::jrand::mth_sin(f) * g) as f64, 0.0, v[2] + (crate::jrand::mth_cos(f) * g) as f64];
            pm(m).roll_delta = d;
            m.vel = [d[0], 0.27, d[2]];
        } else if rc != 7 && rc != 15 && rc != 23 {
            let d = p(m).roll_delta; m.vel = [d[0], v[1], d[2]];
        } else { m.vel = [0.0, if m.ground { 0.27 } else { v[1] }, 0.0]; }
    }
    /// Panda.afterSneeze: the adult pandas around on the ground jump, then the PANDA_SNEEZE gift (a slime ball).
    fn panda_after_sneeze(&mut self, m: &mut Mob) {
        let b = m.bb();
        let q = [b[0] - 10.0, b[1] - 10.0, b[2] - 10.0, b[3] + 10.0, b[4] + 10.0, b[5] + 10.0];
        for l in self.entities_in(q, None) {
            if l.kind != Some(Kind::Panda) { continue; }
            if l.id == m.id { if !m.baby && m.ground && !m.in_water && can_perform(self, m) { self.jump_from_ground(m); } continue; }
            let Some(&ix) = self.ents.ix.get(&l.id) else { continue };
            let Some(mut o) = self.ents.mobs[ix].take() else { continue };
            if !o.baby && o.ground && !o.in_water && can_perform(self, &o) { self.jump_from_ground(&mut o); }
            self.ents.mobs[ix] = Some(o);
        }
        if self.rule("doMobLoot") { self.spawn_at(m, "slime_ball", 1, 0.0); }
    }
    /// Panda.mobInteract.
    pub fn panda_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if scared(self, m) { return false; }
        if flag(m, ON_BACK) { set_flag(m, ON_BACK, false); return true; }
        if !food(held) { return false; }
        if m.target.is_some() { pm(m).got_bamboo = true; }
        if m.baby {
            self.consume_hand(pi, slot, 1);
            let a = ((-m.own.age / 20) as f32 * 0.1) as i32;
            self.age_up(m, a, true);
        } else if m.own.age == 0 && m.own.in_love <= 0 && super::can_fall_in_love(m) {
            self.consume_hand(pi, slot, 1);
            let e = self.players[pi].eid;
            self.set_in_love(m, Some(e));
        } else {
            if flag(m, SIT) || m.in_water { return false; }
            try_to_sit(m);
            eat(m, true);
            if let Some(it) = main_hand(m).cloned() { if !self.players[pi].creative() { self.spawn_at_item(m, it, 0.0); } }
            set_main_hand(m, Some(Item::new(held, 1)));
            self.consume_hand(pi, slot, 1);
        }
        true
    }
}
/// Panda.hurt: it stops sitting.
pub fn hurt_pre(m: &mut Mob) { sit(m, false); }
/// Panda.doHurtTarget: a panda that is not aggressive bites once.
pub fn did_bite(m: &mut Mob) { if m.kind == Kind::Panda && variant(m) != AGGRESSIVE { pm(m).did_bite = true; } }
/// PandaMoveControl: no MoveControl.tick unless it can perform an action.
pub fn move_blocked(srv: &Server, m: &Mob) -> bool { m.kind == Kind::Panda && !can_perform(srv, m) }

/// The panda's entity data.
pub fn meta(m: &Mob, all: bool, out: &mut Vec<crate::json::J>) {
    use crate::json::J;
    let e = |k: i64, t: &str, v: f64| J::Arr(vec![J::n(k as f64), J::st(t), J::n(v)]);
    let x = p(m);
    if x.unhappy != 0 || !all { out.push(e(17, "int", x.unhappy as f64)); }
    if x.sneeze != 0 || !all { out.push(e(18, "int", x.sneeze as f64)); }
    if x.eat != 0 || !all { out.push(e(19, "int", x.eat as f64)); }
    if x.main != 0 || !all { out.push(e(20, "byte", x.main as f64)); }
    if x.hidden != 0 || !all { out.push(e(21, "byte", x.hidden as f64)); }
    if x.flags != 0 || !all { out.push(e(22, "byte", x.flags as f64)); }
}
/// Panda.readAdditionalSaveData.
pub fn read(m: &mut Mob, t: &crate::nbt::N) {
    let g = |k: &str| { let s = t.get(k).map(|v| v.str().to_string()).unwrap_or_default(); GENES.iter().position(|x| x.0 == s).unwrap_or(0) as u8 };
    let (a, b) = (g("MainGene"), g("HiddenGene"));
    set_genes(m, a, b);
}
