//! PolarBear and MushroomCow (vanilla 1.21.1).
//!   PolarBear: registerGoals (PolarBearMeleeAttackGoal: standing up and the warning sound while the attack is 10 ticks or less away within
//!     the target's width + 3, PanicGoal 2.0 with PANIC_CAUSES for a cub and PANIC_ENVIRONMENTAL_CAUSES for an adult, FollowParentGoal 1.25,
//!     RandomStrollGoal, PolarBearHurtByTargetGoal (a cub alerts the adults and stops), PolarBearAttackPlayersGoal (adults near a cub, interval
//!     20, half the follow range), the angry player target, foxes, ResetUniversalAngerTargetGoal), DATA_STANDING_ID, warningSoundTicks,
//!     NeutralMob's anger, AgeableMobGroupData(1.0), getWaterSlowDown 0.98, checkPolarBearSpawnRules (ice in the frozen oceans).
//!   MushroomCow: Cow's goals, DATA_TYPE (red / brown), a bowl (mushroom stew, or suspicious stew after a brown one ate a small flower),
//!     shears (the cow that replaces it with the health, the yaw and persistence; five mushrooms of its colour), the small flower for a brown
//!     one (the particles' draws), milking (Cow.mobInteract), getOffspringType (1 in 1024 a mutation when both parents match), the
//!     mycelium spawn rule. Lightning (thunderHit's conversion) is not modelled: // UNIT lightning. The stew's effects component is not kept.
//!   PolarBearAttackPlayersGoal's mustReach path check is not modelled (// UNIT target reach).
use super::super::goals::{self, Cond, G};
use super::super::{Kind, Mob, Server};
use super::{look, pv, rl, st, tg, GP, PW};

/// BlockTags.SMALL_FLOWERS.
pub fn small_flower(id: &str) -> bool {
    matches!(id, "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy"
        | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower")
}
pub fn brown(m: &Mob) -> bool { pv(m).variant == 1 }

pub fn register(_srv: &mut Server, m: &mut Mob) {
    let g = &mut m.goals; let t = &mut m.targets;
    if m.kind == Kind::Mooshroom {
        g.add(0, G::Float); g.add(1, G::Panic { speed: 2.0, pos: [0.0; 3] }); g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 });
        g.add(3, G::Tempt { speed: 1.25, items: &["wheat"], player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
        g.add(4, G::FollowParent { speed: 1.25, parent: None, recalc: 0 }); g.add(5, super::stroll(1.0, 0.001)); g.add(6, look(6.0)); g.add(7, rl());
        return;
    }
    // PolarBear.registerGoals (super's is Mob's: none)
    g.add(0, G::Float);
    g.add(1, G::Pet(GP::BearMelee(Box::new(G::Melee { speed: 1.25, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false }))));
    g.add(1, G::Pet(GP::Panic { env: true, rabbit: false, g: Box::new(G::Panic { speed: 2.0, pos: [0.0; 3] }) }));
    g.add(4, G::FollowParent { speed: 1.25, parent: None, recalc: 0 });
    g.add(5, G::Stroll { speed: 1.0, interval: 120, prob: 0.0, want: [0.0; 3], force: false });
    g.add(6, look(6.0)); g.add(7, rl());
    t.add(1, G::Pet(GP::BearHurtBy(Box::new(G::HurtBy { t: tg(true), ts: 0, alert: false }))));
    t.add(2, G::Pet(GP::BearPlayers { t: tg(true), target: None }));
    t.add(3, G::Pet(super::target(PW::AngryPlayer, true, 10, false)));
    t.add(4, G::Pet(super::target(PW::Fox, true, 10, false)));
    t.add(5, G::Pet(GP::ResetAnger { ts: 0 }));
}
/// PolarBearAttackPlayersGoal.canUse: an adult, a player within half the follow range (interval 20), a cub within 8 / 4.
pub fn players_can_use(srv: &mut Server, m: &mut Mob, target: &mut Option<i32>) -> bool {
    if m.baby { return false; }
    if m.rng.next_int_b(goals::reduced(20)) != 0 { return false; }
    let c = Cond::combat(m.a.follow.value() * 0.5);
    *target = srv.nearest_player(m, &c, [m.pos[0], m.eye_y(), m.pos[2]]);
    if target.is_none() { return false; }
    let b = m.bb();
    srv.entities_in([b[0] - 8.0, b[1] - 4.0, b[2] - 8.0, b[3] + 8.0, b[4] + 4.0, b[5] + 8.0], None).iter().any(|l| l.kind == Some(Kind::PolarBear) && l.baby)
}
/// PolarBearHurtByTargetGoal.start's cub part: the adult bears within the follow range (10 up and down) without a target take the attacker,
/// then the goal stops.
pub fn cub_alert(srv: &mut Server, m: &mut Mob) {
    if !m.baby { return; }
    let d = m.a.follow.value();
    let c = [m.pos[0], m.pos[1], m.pos[2]];
    let who = m.hurt_by;
    for l in srv.entities_in([c[0] - d, c[1] - 10.0, c[2] - d, c[0] + 1.0 + d, c[1] + 1.0 + 10.0, c[2] + 1.0 + d], Some(m.id)) {
        if l.kind != Some(Kind::PolarBear) || l.baby { continue; }
        if let Some(o) = srv.ents.get_mut(l.id) { if o.target.is_none() { o.target = who; } }
    }
    m.target = None;
}
/// PolarBearMeleeAttackGoal.checkAndPerformAttack after MeleeAttackGoal.tick: standing while the next attack nears, the warning sound.
pub fn melee_after_into(m: &mut Mob, t: &super::super::Liv, before: i32, a: &mut i32) {
    let attacked = before.max(1) - 1 <= 0 && *a == 20 && m.in_melee_range(t);
    if attacked { set_standing(m, false); return; }
    let w = (t.w + 3.0) as f64;
    if super::super::dist2(m.pos, t.pos) < w * w {
        if *a <= 0 { set_standing(m, false); *a = 20; }
        if *a <= 10 {
            set_standing(m, true);
            // playWarningSound: makeSound's pitch, then 40 ticks of quiet
            if pv(m).jump_delay <= 0 { m.voice(); st(m).jump_delay = 40; }
        }
    } else { *a = 20; set_standing(m, false); }
}
pub fn set_standing(m: &mut Mob, b: bool) { if pv(m).lying != b { st(m).lying = b; m.dirty.own = true; } }

impl Server {
    /// PolarBear.tick: warningSoundTicks counts down (kept in the rabbit's jump delay field), updatePersistentAnger.
    pub fn bear_tick(&mut self, m: &mut Mob) {
        if pv(m).jump_delay > 0 { st(m).jump_delay -= 1; }
        let before = m.own.anger_time;
        self.update_persistent_anger(m, true);
        if m.own.anger_time != before { m.dirty.own = true; }
    }
    /// MushroomCow.mobInteract (and Cow's milking).
    pub fn mooshroom_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if held == "bowl" && !m.baby {
            let stew = if pv(m).fox_flags != 0 { st(m).fox_flags = 0; "suspicious_stew" } else { "mushroom_stew" };
            self.fill_hand(pi, slot, stew);
            return true;
        }
        if held == "shears" && m.alive() && !m.baby {
            self.mooshroom_shear(m);
            super::hurt_hand(self, pi, slot, 1);
            return true;
        }
        if brown(m) && small_flower(held) {
            if pv(m).fox_flags != 0 { for _ in 0..2 { for _ in 0..3 { m.rng.next_double(); } } }
            else {
                // SuspiciousEffectHolder: every small flower has its effect
                self.consume_hand(pi, slot, 1);
                for _ in 0..4 { for _ in 0..3 { m.rng.next_double(); } }
                st(m).fox_flags = 1;
            }
            return true;
        }
        if held == "bucket" && !m.baby { self.fill_hand(pi, slot, "milk_bucket"); return true; }
        self.animal_mob_interact(pi, m, slot, held)
    }
    /// MushroomCow.shear: a cow takes its place (health, body yaw, persistence), five mushrooms at its middle with ItemEntity's motion.
    pub fn mooshroom_shear(&mut self, m: &mut Mob) {
        let mut c = self.new_mob(Kind::Cow, m.pos, m.yaw);
        c.pitch = m.pitch; c.hp = m.hp; c.body = m.body; c.persistent = m.persistent;
        m.removed = true;
        self.add_mob(c);
        let item = if brown(m) { "brown_mushroom" } else { "red_mushroom" };
        for _ in 0..5 {
            let r = &mut self.s.rt.random;
            let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
            let id = crate::fluid::spawn(&mut self.s, item, 1, [m.pos[0], m.pos[1] + m.h as f64, m.pos[2]], vel, 10);
            self.ent_items.insert(id, super::super::super::items::Item::new(item, 1));
        }
    }
    /// MushroomCow.getOffspringType.
    pub fn mooshroom_offspring(&mut self, m: &mut Mob, o: &Mob) -> i32 {
        let (a, b) = (pv(m).variant, pv(o).variant);
        if a == b && m.rng.next_int_b(1024) == 0 { 1 - a } else if m.rng.next_bool() { a } else { b }
    }
}
/// checkPolarBearSpawnRules / checkMushroomSpawnRules.
pub fn spawn_rule(srv: &mut Server, kind: Kind, p: [i32; 3]) -> Option<bool> {
    let below = srv.s.name(p[0], p[1] - 1, p[2]).to_string();
    match kind {
        Kind::Mooshroom => Some(below == "mycelium" && super::bright_enough(srv, p)),
        Kind::PolarBear => {
            let b = srv.ents.biomes.at(p).to_string();
            if matches!(b.as_str(), "frozen_ocean" | "deep_frozen_ocean") { Some(super::bright_enough(srv, p) && below == "ice") }
            else { Some(below == "grass_block" && super::bright_enough(srv, p)) }
        }
        _ => None,
    }
}
