//! The players' combat record and the death line (TASK-20261208-094, unit deaths, docs/proposed/sim-real/unit-deaths.md).
//! Vanilla's CombatTracker keeps the recent damage of a player and the death message ("X was slain by Zombie") is printed to the server log;
//! the simulated server printed nothing, so a simulated run could not be compared with the real death messages. This module records every
//! damage a player takes (type, the attacker's kind, the amount dealt after armour, the health left, the tick and the day time) and prints one
//! `[sim] death` line per death with the killer and a tally since the last death. With `SIM_DMG_TRACE=1` every damage also prints a line.
//! Only stderr is written: no game state and no random draw depend on it.
use super::super::Server;

/// One damage a player took.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub tick: i64, pub day: i64, pub ty: String, pub by: Option<&'static str>, pub dealt: f32, pub hp: f32, pub pos: [f64; 3] }

/// The record per player name (cleared at each death); `ticking` = the mob whose tick runs (it is out of the table meanwhile).
#[derive(Default)]
pub struct Log { pub hits: Vec<(String, Hit)>, pub deaths: Vec<(String, Hit, usize)>, pub ticking: Option<(i32, &'static str)> }

/// DamageType's death message id for the damage types a walking player meets (death.attack.<id>), as the vanilla log words it.
pub fn message(name: &str, ty: &str, by: Option<&str>) -> String {
    let by = by.map(pretty);
    match (ty, by) {
        ("mob_attack", Some(k)) => format!("{name} was slain by {k}"),
        ("arrow", Some(k)) => format!("{name} was shot by {k}"),
        ("explosion", Some(k)) | ("player_explosion", Some(k)) => format!("{name} was blown up by {k}"),
        ("explosion", None) => format!("{name} blew up"),
        ("drown", _) => format!("{name} drowned"),
        ("fall", _) => format!("{name} hit the ground too hard"),
        ("lava", _) => format!("{name} tried to swim in lava"),
        ("on_fire", _) | ("onFire", _) | ("in_fire", _) => format!("{name} burned to death"),
        ("in_wall", _) => format!("{name} suffocated in a wall"),
        ("starve", _) => format!("{name} starved to death"),
        (t, Some(k)) => format!("{name} died ({t}) by {k}"),
        (t, None) => format!("{name} died ({t})"),
    }
}
/// The entity type's display name (minecraft:cave_spider -> Cave Spider).
fn pretty(k: &str) -> String {
    k.trim_start_matches("minecraft:").split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ")
}
/// DamageType.exhaustion (DamageTypes.bootstrap): 0.0 for these types (and the server's older camel-case names of some), 0.1 for every
/// other (unit deaths: dd_witch_player, poison and harming are `magic`/`indirect_magic`, 0.0; the sim added 0.1 a hit).
pub fn exhaustion(ty: &str) -> f64 {
    const ZERO: &[&str] = &["on_fire", "in_wall", "cramming", "drown", "starve", "fall", "fly_into_wall", "out_of_world", "generic", "magic", "wither",
        "dragon_breath", "freeze", "stalagmite", "indirect_magic", "sonic_boom", "outside_border", "generic_kill", "onFire", "outOfWorld", "inWall"];
    if ZERO.contains(&ty) { 0.0 } else { 0.1 }
}
pub fn trace() -> bool { static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *T.get_or_init(|| std::env::var("SIM_DMG_TRACE").is_ok_and(|v| v == "1")) }

impl Server {
    /// ServerLevel.addNewPlayer / addRespawnedPlayer: the player goes to the end of the entity list (EntityTickList, a linked map by id: a
    /// respawned ServerPlayer is a new entry after the mobs already there), so ServerPlayer.tick's timers count down in that order against the
    /// mobs' and projectiles' hits (unit deaths: dd_witch_player, a harming potion 10 ticks after poison: invulnerableTime 10, not 11).
    pub fn player_to_entity_list(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        self.ents.order.retain(|e| *e != super::Ent::Player(eid));
        self.ents.order.push(super::Ent::Player(eid));
    }
    /// A damage the player took: `dealt` is what came off the health (after armour and enchantments), `by` the attacking entity.
    pub fn note_hurt(&mut self, pi: usize, ty: &str, by: Option<i32>, dealt: f32) {
        let by = by.and_then(|a| self.ents.get(a).map(|m| m.kind.name()).or(self.ents.deaths.ticking.filter(|t| t.0 == a).map(|t| t.1)));
        let p = &self.players[pi];
        let h = Hit { tick: self.now, day: self.day, ty: ty.to_string(), by, dealt, hp: (p.hp as f32 - dealt).max(0.0), pos: p.pos };
        if trace() { eprintln!("[sim] hurt t{} day {} {} {} by {} dealt {:.2} hp {:.2} at {:.1},{:.1},{:.1}", h.tick, h.day.rem_euclid(24000), p.name, h.ty, h.by.unwrap_or("-"), h.dealt, h.hp, h.pos[0], h.pos[1], h.pos[2]); }
        let name = p.name.clone();
        self.ents.deaths.hits.push((name, h));
    }
    /// PlayerList.respawn makes a NEW ServerPlayer (with the old id) and removes the dead one: a mob whose target or lastHurtByMob is the
    /// old object sees a dead entity (TargetGoal.canContinueToUse: canAttack fails; LivingEntity.baseTick drops a dead lastHurtByMob) and
    /// must find the new player again by its own targeting. The simulated player keeps its entity, so a mob that killed it went on
    /// chasing the respawned player with no new search (the w3 S bot of unit deaths' baseline: 10 deaths at the spawn in one night).
    pub fn mobs_forget_respawned(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        for m in self.ents.mobs.iter_mut().flatten() {
            if m.target == Some(eid) { m.target = None; }
            if m.hurt_by == Some(eid) { m.hurt_by = None; }
        }
    }
    /// ServerPlayer.die's death message: the last damage the player took names the cause (CombatTracker.getDeathMessage, simplified to the
    /// last entry; no fall-assist wording), with the hits since the last death.
    pub fn log_death(&mut self, pi: usize) {
        let name = self.players[pi].name.clone();
        let log = &mut self.ents.deaths;
        let mine: Vec<Hit> = log.hits.iter().filter(|(n, _)| *n == name).map(|(_, h)| h.clone()).collect();
        log.hits.retain(|(n, _)| *n != name);
        let pos = self.players[pi].pos;
        let last = mine.last().cloned().unwrap_or(Hit { tick: self.now, day: self.day, ty: "generic_kill".into(), by: None, dealt: 0.0, hp: 0.0, pos });
        let mut tally: Vec<(String, usize, f32)> = vec![];
        for h in &mine {
            let k = format!("{}/{}", h.ty, h.by.unwrap_or("-"));
            match tally.iter_mut().find(|t| t.0 == k) { Some(t) => { t.1 += 1; t.2 += h.dealt; } None => tally.push((k, 1, h.dealt)) }
        }
        let t: Vec<String> = tally.iter().map(|(k, n, d)| format!("{k} x{n} {d:.1}")).collect();
        eprintln!("[sim] death t{} day {} {} at {:.0},{:.0},{:.0}; hits since last death: {}", self.now, self.day.rem_euclid(24000), message(&name, &last.ty, last.by), pos[0], pos[1], pos[2], t.join(", "));
        log.deaths.push((name, last, mine.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deaths094_messages() {
        assert_eq!(message("MvN2", "mob_attack", Some("minecraft:zombie")), "MvN2 was slain by Zombie");
        assert_eq!(message("MvN2", "arrow", Some("skeleton")), "MvN2 was shot by Skeleton");
        assert_eq!(message("MvN3", "explosion", Some("creeper")), "MvN3 was blown up by Creeper");
        assert_eq!(message("MvW4", "drown", None), "MvW4 drowned");
        assert_eq!(pretty("minecraft:cave_spider"), "Cave Spider");
        assert_eq!((exhaustion("magic"), exhaustion("indirect_magic"), exhaustion("mob_attack"), exhaustion("arrow"), exhaustion("mob_attack_no_aggro")), (0.0, 0.0, 0.1, 0.1, 0.1));
    }
    use crate::serve::tests::{cmd, world};
    use crate::serve::mob::Kind;
    fn zombie(s: &crate::serve::Server) -> (i32, [f64; 3]) { let m = s.ents.mobs.iter().flatten().find(|m| m.kind == Kind::Zombie).expect("a zombie"); (m.id, m.vel) }
    /// LivingEntity.pushEntities of the server player (dd_zombie_player): a zombie overlapping the player on its +x side is pushed to +x,
    /// the player to -x, by Entity.push's 0.05 / sqrt(absMax).
    #[test]
    fn deaths094_player_pushes_a_zombie() {
        let mut s = world();
        cmd(&mut s, "summon minecraft:zombie 0.9 64 0.5 {NoAI:1b}");
        let (_, v0) = zombie(&s);
        s.players[0].vel = [0.0; 3];
        s.player_push_entities(0);
        let (_, v1) = zombie(&s);
        let d = 0.4f64; let g = (1.0 / d.sqrt()).min(1.0); let k = d / d.sqrt() * g * 0.05f32 as f64;
        assert!((v1[0] - v0[0] - k).abs() < 1e-12, "{:?} {:?}", v0, v1);
        assert!((s.players[0].vel[0] + k).abs() < 1e-12, "{:?}", s.players[0].vel);
        assert_eq!(v1[2], v0[2]);
    }
    /// LivingEntity.knockback on a player keeps half of its server motion and sets the result as its motion (dd_zombie_player step 9).
    #[test]
    fn deaths094_knockback_keeps_half_the_motion() {
        let mut s = world();
        s.players[0].vel = [0.2, -0.0784, 0.0]; s.players[0].ground = true;
        s.player_knockback(0, 0.4, 1.0, 0.0);
        let v = s.players[0].vel;
        assert!((v[0] - (0.1 - 0.4)).abs() < 1e-12 && v[1] == 0.4f64.min(-0.0392 + 0.4) && v[2] == 0.0, "{:?}", v);
    }
    /// The death line's record: a mob's hit names it, also while the mob itself is ticking (out of the table), and a death clears the hits.
    #[test]
    fn deaths094_death_names_the_attacker() {
        let mut s = world();
        cmd(&mut s, "summon minecraft:zombie 3.5 64 0.5 {NoAI:1b}");
        let (zid, _) = zombie(&s);
        s.note_hurt(0, "mob_attack", Some(zid), 3.0);
        s.ents.deaths.ticking = Some((zid + 1000, "skeleton"));
        s.note_hurt(0, "arrow", Some(zid + 1000), 2.0);
        s.ents.deaths.ticking = None;
        s.die(0);
        let (name, last, n) = s.ents.deaths.deaths.last().cloned().expect("a death");
        assert_eq!((name.as_str(), last.ty.as_str(), last.by, n), ("A", "arrow", Some("skeleton"), 2));
        assert_eq!(message(&name, &last.ty, last.by), "A was shot by Skeleton");
        assert!(s.ents.deaths.hits.is_empty());
        // the respawned player is a new entity: the zombie that had it as its target has none
        if let Some(m) = s.ents.mobs.iter_mut().flatten().find(|m| m.id == zid) { m.target = Some(s.players[0].eid); m.hurt_by = Some(s.players[0].eid); }
        s.respawn_player(0);
        let m = s.ents.mobs.iter().flatten().find(|m| m.id == zid).expect("the zombie");
        assert_eq!((m.target, m.hurt_by, s.players[0].dead), (None, None, false));
        // a mob aims at the player's eye as EntityDimensions holds it: the float 1.62F
        assert_eq!(s.player_liv(0).eye, 1.62f32 as f64);
    }
    /// ServerPlayer.tick's timers at the player's place in the entity list: a joined player ticks before a mob summoned later, a respawned one
    /// after it; one countdown a tick either way (dd_witch_player).
    #[test]
    fn deaths094_player_timers_in_entity_order() {
        use crate::serve::mob::Ent;
        let mut s = world();
        cmd(&mut s, "summon minecraft:zombie 3.5 64 0.5 {NoAI:1b}");
        let (zid, _) = zombie(&s);
        let eid = s.players[0].eid;
        let at = |s: &crate::serve::Server, e: Ent| s.ents.order.iter().position(|x| *x == e);
        assert!(at(&s, Ent::Player(eid)) < at(&s, Ent::Mob(zid)), "{:?}", s.ents.order);
        s.players[0].invulnerable_time = 20;
        crate::serve::tests::q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!((s.players[0].invulnerable_time, s.players[0].timers_ticked), (19, false));
        s.die(0);
        s.respawn_player(0);
        assert!(at(&s, Ent::Player(eid)) > at(&s, Ent::Mob(zid)), "{:?}", s.ents.order);
        assert_eq!(s.ents.order.iter().filter(|e| **e == Ent::Player(eid)).count(), 1);
        // without its place (another dimension's list) the countdown still runs once, after the entities
        s.ents.order.retain(|e| *e != Ent::Player(eid));
        s.players[0].invulnerable_time = 20;
        crate::serve::tests::q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.players[0].invulnerable_time, 19);
    }
    /// A harming splash on a player: knocked away from the potion's position (ThrownPotion.calculateHorizontalHurtKnockbackDirection), and
    /// the potion in flight is saved as minecraft:potion with its splash_potion item.
    #[test]
    fn deaths094_potion_knockback_and_save() {
        let mut s = world();
        let p = s.players[0].pos;
        s.players[0].spawn_invulnerable = 0;
        let mut t = s.new_thrown(None, [p[0] + 1.0, p[1] + 1.0, p[2]], "harming", false);
        t.vel = [0.0, 0.0, 0.0];
        let id = s.add_thrown(t);
        let tag = s.more_entity_tags().into_iter().map(|(_, t)| t).find(|t| t.get("id").map_or(false, |v| v.str() == "minecraft:potion")).expect("the potion saved");
        let item = tag.get("Item").expect("its item");
        assert_eq!(item.get("id").map(|v| v.str().to_string()), Some("minecraft:splash_potion".to_string()));
        assert_eq!(s.thrown_pos(id), Some([p[0] + 1.0, p[1] + 1.0, p[2]]));
        s.players[0].vel = [0.0; 3];
        s.liv_instant(s.players[0].eid, crate::serve::effect::Eff::InstantDamage, 0, 1.0, Some(id), None);
        let v = s.players[0].vel;
        assert!(v[0] < -0.3 && v[2] == 0.0, "{:?}", v);
    }
}
