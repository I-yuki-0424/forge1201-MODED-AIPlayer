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

/// The record per player name (cleared at each death).
#[derive(Default)]
pub struct Log { pub hits: Vec<(String, Hit)>, pub deaths: Vec<(String, Hit, usize)> }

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
pub fn trace() -> bool { static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *T.get_or_init(|| std::env::var("SIM_DMG_TRACE").is_ok_and(|v| v == "1")) }

impl Server {
    /// A damage the player took: `dealt` is what came off the health (after armour and enchantments), `by` the attacking entity.
    pub fn note_hurt(&mut self, pi: usize, ty: &str, by: Option<i32>, dealt: f32) {
        let by = by.and_then(|a| self.ents.get(a)).map(|m| m.kind.name());
        let p = &self.players[pi];
        let h = Hit { tick: self.now, day: self.day, ty: ty.to_string(), by, dealt, hp: (p.hp as f32 - dealt).max(0.0), pos: p.pos };
        if trace() { eprintln!("[sim] hurt t{} day {} {} {} by {} dealt {:.2} hp {:.2} at {:.1},{:.1},{:.1}", h.tick, h.day.rem_euclid(24000), p.name, h.ty, h.by.unwrap_or("-"), h.dealt, h.hp, h.pos[0], h.pos[1], h.pos[2]); }
        let name = p.name.clone();
        self.ents.deaths.hits.push((name, h));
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
    }
}
