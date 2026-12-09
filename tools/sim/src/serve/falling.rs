//! The level inputs of random ticks, fire and falling blocks (ticking.rs, fire.rs, gravity.rs), and the falling blocks as the clients see
//! them. Packets follow ServerEntity for EntityType.FALLING_BLOCK (updateInterval 20): spawn_entity (ClientboundAddEntityPacket with the
//! block state as its data: `falling` carries the state id, the front end turns it into the falling_block type and objectData) when it
//! appears; every 20 ticks of its life the position (entity_teleport) when it moved and the motion (entity_velocity) when it changed;
//! entity_destroy when it is gone (landed, broken, despawned). Every player tracks every falling block (no view distance).
use super::entities::ITEM_EID;
use super::Server;
use crate::gravity::FallEv;
use crate::json::J;

fn vel_json(v: [f64; 3]) -> J { let q = |x: f64| J::n((x.clamp(-3.9, 3.9) * 8000.0) as i64 as f64); J::o(vec![("x", q(v[0])), ("y", q(v[1])), ("z", q(v[2]))]) }

impl Server {
    fn all(&mut self, name: &str, p: J) { for pi in 0..self.players.len() { self.send(pi, name, p.clone()); } }
    /// What the level reads from the server before a tick: the players near enough for random ticks (not spectators), randomTickSpeed,
    /// doFireTick, doEntityDrops, the difficulty and the day time (Level.updateSkyBrightness runs before tickTime moves it).
    pub(super) fn level_inputs(&mut self) {
        let rule = |k: &str| self.rules.get(k).cloned();
        self.s.rt.speed = rule("randomTickSpeed").and_then(|v| v.parse().ok()).unwrap_or(3);
        self.s.rt.spawning = self.ents.on;
        self.s.rt.fire_tick = rule("doFireTick").map_or(true, |v| v == "true");
        self.s.rt.entity_drops = rule("doEntityDrops").map_or(true, |v| v == "true");
        self.s.rt.difficulty = self.difficulty as i32;
        self.s.rt.day = self.day;
        self.s.rt.players = self.players.iter().filter(|p| p.gm != 3 && !p.dead).map(|p| p.pos).collect();
        if let Some(p) = self.s.rt.phantom { self.s.rt.players.push(p); }
    }
    /// gravity.rs's falling-block events and ServerEntity.sendChanges for the live ones.
    pub(super) fn track_falling(&mut self) {
        for ev in std::mem::take(&mut self.s.rt.fev) {
            match ev {
                FallEv::Spawn(id) => if let Some(e) = self.s.rt.falling.iter().find(|e| e.id == id).cloned() {
                    self.sent_falling.insert(id, (e.pos, e.vel));
                    let eid = J::n((ITEM_EID + id as i64) as f64);
                    // ServerEntity.addPairing: one bundle of the add packet and the motion (trackDeltas; the client ignores the add packet's velocity)
                    self.all("bundle_delimiter", J::o(vec![]));
                    self.all("spawn_entity", J::o(vec![("entityId", eid.clone()), ("x", J::n(e.pos[0])), ("y", J::n(e.pos[1])), ("z", J::n(e.pos[2])), ("velocity", vel_json(e.vel)), ("falling", J::n(e.state as f64))]));
                    self.all("entity_velocity", J::o(vec![("entityId", eid), ("velocity", vel_json(e.vel))]));
                    self.all("bundle_delimiter", J::o(vec![]));
                },
                FallEv::Gone(id) => if self.sent_falling.remove(&id).is_some() { self.all("entity_destroy", J::o(vec![("entityIds", J::Arr(vec![J::n((ITEM_EID + id as i64) as f64)]))])); },
            }
        }
        let due: Vec<(u32, [f64; 3], [f64; 3], bool)> = self.s.rt.falling.iter().filter(|e| e.time > 0 && e.time % 20 == 0).map(|e| (e.id, e.pos, e.vel, e.ground)).collect();
        for (id, pos, vel, ground) in due {
            let Some(&(p0, v0)) = self.sent_falling.get(&id) else { continue };
            let eid = J::n((ITEM_EID + id as i64) as f64);
            let moved = (0..3).any(|k| ((pos[k] * 4096.0).round() - (p0[k] * 4096.0).round()).abs() >= 1.0);
            if moved { self.all("entity_teleport", J::o(vec![("entityId", eid.clone()), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(0)), ("pitch", J::n(0)), ("onGround", J::Bool(ground))])); }
            let dv: f64 = (0..3).map(|k| (vel[k] - v0[k]).powi(2)).sum();
            if dv > 1e-7 { self.all("entity_velocity", J::o(vec![("entityId", eid), ("velocity", vel_json(vel))])); }
            self.sent_falling.insert(id, (if moved { pos } else { p0 }, if dv > 1e-7 { vel } else { v0 }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    /// Sand set over air falls as an entity: spawn_entity with the state (`falling`), then entity_destroy when it lands, the cell's changes.
    #[test]
    fn a_falling_block_is_spawned_and_destroyed_for_the_clients() {
        let mut s = world();
        q(&mut s, r#"{"op":"join","p":"A"}"#);
        let y = s.top(8, 8) + 6;
        cmd(&mut s, &format!("setblock 8 {} 8 minecraft:sand", y));
        let mut spawn = vec![]; let mut gone = vec![];
        for _ in 0..60 {
            let a = q(&mut s, r#"{"op":"tick"}"#);
            for p in a.get("out").arr() { match p.at(1).s() { "spawn_entity" if !p.at(2).get("falling").is_null() => spawn.push(p.at(2).clone()), "entity_destroy" => gone.push(p.at(2).clone()), _ => {} } }
        }
        assert_eq!(spawn.len(), 1, "one spawn for the one player");
        assert_eq!(spawn[0].get("falling").i() as u16, s.d.bid("sand"));
        assert_eq!(gone.len(), 1);
        assert_eq!(s.name_at([8, y - 6, 8]), "sand");
    }
}
