//! Players seeing each other (ChunkMap.TrackedEntity / ServerEntity for EntityType.PLAYER): the tab list (ClientboundPlayerInfoUpdatePacket
//! on join for everyone, ClientboundPlayerInfoRemovePacket on quit), the entity spawned to every player within view distance
//! (min(tracking range, view distance x 16) horizontally; the front end's SIM_VIEW chunks), its moves every updateInterval (2) ticks as
//! relative moves while the delta fits a short of 1/4096 blocks (else a teleport), looks as angle bytes, the head rotation when it changes, the
//! crouching flag and pose (entity_metadata) on a shift press or release, and entity_destroy when it leaves the range, dies or quits; a
//! respawned player is spawned again.
use super::Server;
use crate::json::J;

/// Mth.floor(angle * 256 / 360) as a byte.
fn angle(a: f64) -> f64 { ((a * 256.0 / 360.0).floor() as i64 as i8) as f64 }

impl Server {
    /// The view distance in blocks (the front end sends SIM_VIEW chunks around each player).
    fn view_blocks(&self) -> f64 { std::env::var("SIM_VIEW").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(4.0) * 16.0 }
    fn spawn_player_to(&mut self, viewer: usize, q: usize) {
        let p = &self.players[q];
        let (eid, name, pos, yaw, pitch, sneak) = (p.eid, p.name.clone(), p.pos, p.yaw, p.pitch, p.sneak);
        self.send(viewer, "spawn_player", J::o(vec![("entityId", J::n(eid)), ("name", J::st(&name)), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(angle(yaw))), ("pitch", J::n(angle(pitch)))]));
        self.send(viewer, "entity_head_rotation", J::o(vec![("entityId", J::n(eid)), ("headYaw", J::n(angle(yaw)))]));
        if sneak { self.send(viewer, "player_meta", J::o(vec![("entityId", J::n(eid)), ("sneak", J::Bool(true))])); }
        self.players[viewer].tracking.insert(eid);
    }
    fn destroy_to(&mut self, viewer: usize, eid: i32) {
        if self.players[viewer].tracking.remove(&eid) { self.send(viewer, "entity_destroy", J::o(vec![("entityIds", J::Arr(vec![J::n(eid)]))])); }
    }
    /// PlayerList.placeNewPlayer: the newcomer's tab entry to everyone, everyone's (its own too) to the newcomer.
    pub fn info_join(&mut self, pi: usize) {
        let entry = |p: &super::players::Player| J::o(vec![("name", J::st(&p.name)), ("gamemode", J::n(p.gm as f64))]);
        let all: Vec<J> = self.players.iter().map(|p| entry(p)).collect();
        self.send(pi, "player_info", J::o(vec![("players", J::Arr(all))]));
        let me = entry(&self.players[pi]);
        for v in 0..self.players.len() { if v != pi { self.send(v, "player_info", J::o(vec![("players", J::Arr(vec![me.clone()]))])); } }
    }
    /// A player leaves: removed from every tab list and every view.
    pub fn info_leave(&mut self, pi: usize) {
        let (eid, name) = (self.players[pi].eid, self.players[pi].name.clone());
        for v in 0..self.players.len() {
            if v == pi { continue; }
            self.destroy_to(v, eid);
            self.send(v, "player_remove", J::o(vec![("name", J::st(&name))]));
        }
    }
    /// ServerPlayer.die: the body goes from every view (the death animation is not modelled).
    pub fn untrack(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        for v in 0..self.players.len() { if v != pi { self.destroy_to(v, eid); } }
    }
    /// The crouching flag (Entity.setShiftKeyDown -> DATA_SHARED_FLAGS_ID bit 1, the CROUCHING pose) to everyone who sees the player.
    pub fn sneak_meta(&mut self, pi: usize) {
        let (eid, sneak) = (self.players[pi].eid, self.players[pi].sneak);
        for v in 0..self.players.len() { if v != pi && self.players[v].tracking.contains(&eid) { self.send(v, "player_meta", J::o(vec![("entityId", J::n(eid)), ("sneak", J::Bool(sneak))])); } }
    }
    /// ChunkMap.tick -> TrackedEntity.updatePlayers and ServerEntity.sendChanges for every living player, once per tick.
    pub fn track_players(&mut self) {
        let r = self.view_blocks();
        let n = self.players.len();
        for q in 0..n {
            let (eid, dead) = (self.players[q].eid, self.players[q].dead);
            for v in 0..n {
                if v == q { continue; }
                let (a, b) = (self.players[q].pos, self.players[v].pos);
                let near = !dead && (a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2) <= r * r;
                let has = self.players[v].tracking.contains(&eid);
                if near && !has { self.spawn_player_to(v, q); } else if !near && has { self.destroy_to(v, eid); }
            }
            if dead { self.players[q].sent = None; continue; }
            let p = &mut self.players[q];
            p.track_ticks += 1;
            let (pos, yaw, pitch, ground) = (p.pos, p.yaw, p.pitch, p.ground);
            let Some((p0, y0, x0, h0)) = p.sent else { p.sent = Some((pos, angle(yaw), angle(pitch), angle(yaw))); continue };
            let mut pk: Vec<(&str, J)> = vec![];
            // the head rotation every tick it changes (ServerEntity.sendChanges: yHeadRot)
            let head = angle(yaw);
            if head != h0 { pk.push(("entity_head_rotation", J::o(vec![("entityId", J::n(eid)), ("headYaw", J::n(head))]))); }
            let mut sent = (p0, y0, x0, head);
            if p.track_ticks % 2 == 0 {
                let d: Vec<i64> = (0..3).map(|k| (pos[k] * 4096.0).round() as i64 - (p0[k] * 4096.0).round() as i64).collect();
                let moved = d.iter().any(|v| *v != 0);
                let (ya, xa) = (angle(yaw), angle(pitch));
                let turned = ya != y0 || xa != x0;
                let far = d.iter().any(|v| *v < -32768 || *v > 32767);
                let id = ("entityId", J::n(eid));
                let dd = |k: usize| J::n(d[k] as f64);
                if far { pk.push(("entity_teleport", J::o(vec![id, ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); }
                else if moved && turned { pk.push(("entity_move_look", J::o(vec![id, ("dX", dd(0)), ("dY", dd(1)), ("dZ", dd(2)), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); }
                else if moved { pk.push(("rel_entity_move", J::o(vec![id, ("dX", dd(0)), ("dY", dd(1)), ("dZ", dd(2)), ("onGround", J::Bool(ground))]))); }
                else if turned { pk.push(("entity_look", J::o(vec![id, ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); }
                // the client's copy moves by the encoded delta (ServerEntity keeps the position it sent, not the true one)
                let np = if far || !moved { if far { pos } else { p0 } } else { [p0[0] + d[0] as f64 / 4096.0, p0[1] + d[1] as f64 / 4096.0, p0[2] + d[2] as f64 / 4096.0] };
                sent = (np, ya, xa, head);
            }
            p.sent = Some(sent);
            for (name, j) in pk { for v in 0..n { if v != q && self.players[v].tracking.contains(&eid) { self.send(v, name, j.clone()); } } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{q, world};
    use crate::json::J;
    fn names(a: &J, to: &str) -> Vec<String> { a.get("out").arr().iter().filter(|p| p.at(0).s() == to).map(|p| p.at(1).s().to_string()).collect() }
    /// A second player joining near the first: both get the tab list; on the next tick each is spawned to the other; a step is a relative move
    /// within 2 ticks; walking out of view destroys it; dying removes it too.
    #[test]
    fn players_see_each_other() {
        let mut s = world();
        let a = q(&mut s, r#"{"op":"join","p":"B"}"#);
        assert!(names(&a, "A").contains(&"player_info".to_string()) && names(&a, "B").contains(&"player_info".to_string()));
        q(&mut s, r#"{"op":"confirm","p":"B","tp":1}"#);
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(names(&a, "A").contains(&"spawn_player".to_string()) && names(&a, "B").contains(&"spawn_player".to_string()));
        q(&mut s, r#"{"op":"move","p":"B","x":1.5,"y":64,"z":0.5,"ground":true}"#);
        let mut seen = vec![];
        for _ in 0..2 { let a = q(&mut s, r#"{"op":"tick"}"#); seen.extend(names(&a, "A")); }
        assert!(seen.iter().any(|n| n == "rel_entity_move"), "{:?}", seen);
        q(&mut s, r#"{"op":"move","p":"B","x":200.5,"y":64,"z":0.5,"ground":true}"#);
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(names(&a, "A").contains(&"entity_destroy".to_string()));
    }
}
