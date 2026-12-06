//! Players seeing each other (ChunkMap.TrackedEntity / ServerEntity for EntityType.PLAYER): the tab list (ClientboundPlayerInfoUpdatePacket
//! on join for everyone, ClientboundPlayerInfoRemovePacket on quit), the entity spawned to every player within view distance
//! (min(tracking range, view distance x 16) horizontally and the entity's chunk inside the viewer's chunk-tracking view; the front end's SIM_VIEW
//! chunks), ServerEntity.sendChanges every updateInterval (2) ticks: a relative move when the position moved 7.6293945E-6 (squared) from the last
//! sent one or every 60 ticks, an absolute teleport when the move overflows a short, 400 ticks passed since the last teleport or the ground flag
//! changed, looks as angle bytes, the crouching flag and pose (entity_metadata) when the entity data is dirty, then the head rotation; and
//! entity_destroy when it leaves the range, dies or quits; a respawned player is spawned again.
use super::Server;
use crate::json::J;

/// Mth.floor(angle * 256 / 360) (f32 as the game computes it): the angle in 1/256 turns, not wrapped.
fn angle_i(a: f64) -> i64 { ((a as f32) * 256.0f32 / 360.0f32).floor() as i64 }
/// The same as the byte the packet carries.
fn angle(a: f64) -> f64 { angle_i(a) as i8 as f64 }
/// ClientboundMoveEntityPacket threshold: ServerEntity compares `positionCodec.delta(pos).lengthSqr() >= 7.6293945E-6F`.
const MOVE_SQR: f64 = 7.6293945E-6f32 as f64;

/// ChunkTrackingView.isWithinDistance(centre, view distance, chunk, includeOuterChunksAdjacentToViewBorder = true): what ChunkMap.isChunkTracked asks.
pub fn chunk_tracked(view: [i32; 2], dist: i32, chunk: [i32; 2]) -> bool {
    let n = ((chunk[0] - view[0]).abs() - 1).max(0) as i64;
    let o = ((chunk[1] - view[1]).abs() - 1).max(0) as i64;
    let p = (n.max(o) - 1).max(0);
    let q = n.min(o);
    q * q + p * p < (dist as i64) * (dist as i64)
}

impl Server {
    /// The view distance in chunks (the front end sends SIM_VIEW chunks around each player).
    fn view_chunks(&self) -> i32 { super::mob::track::sim_view() }
    fn spawn_player_to(&mut self, viewer: usize, q: usize) {
        let p = &self.players[q];
        let (eid, name, pos, yaw, pitch, sneak) = (p.eid, p.name.clone(), p.pos, p.yaw, p.pitch, p.sneak);
        self.send(viewer, "spawn_player", J::o(vec![("entityId", J::n(eid)), ("name", J::st(&name)), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(angle(yaw))), ("pitch", J::n(angle(pitch)))]));
        self.send(viewer, "entity_head_rotation", J::o(vec![("entityId", J::n(eid)), ("headYaw", J::n(angle(yaw)))]));
        if sneak { self.send(viewer, "player_meta", J::o(vec![("entityId", J::n(eid)), ("sneak", J::Bool(true))])); }
        self.pair_living(viewer, q);
        self.players[viewer].tracking.insert(eid);
    }
    /// ServerEntity.sendPairingData for a LivingEntity, after the entity data: the syncable attributes (ClientboundUpdateAttributesPacket), then
    /// the non-empty equipment slots in EquipmentSlot order (ClientboundSetEquipmentPacket: mainhand 0, offhand 1, feet 2, legs 3, chest 4, head 5).
    /// The attributes are Player.createAttributes' with their base values (the creative reach modifiers in creative); which of them the game's
    /// attribute map has instantiated by then is not known here, so all of them go (unverified against a capture).
    fn pair_living(&mut self, viewer: usize, q: usize) {
        let p = &self.players[q];
        let (eid, creative) = (p.eid, p.creative());
        let attr = |k: &str, v: f64, m: Vec<J>| J::o(vec![("key", J::st(k)), ("value", J::n(v)), ("modifiers", J::Arr(m))]);
        let modifier = |id: &str, amount: f64| J::o(vec![("uuid", J::st(id)), ("amount", J::n(amount)), ("operation", J::n(0))]);
        let (block_mod, entity_mod) = if creative { (vec![modifier("minecraft:creative_mode_block_range", 0.5)], vec![modifier("minecraft:creative_mode_entity_range", 2.0)]) } else { (vec![], vec![]) };
        let props = vec![
            attr("generic.armor", 0.0, vec![]), attr("generic.armor_toughness", 0.0, vec![]), attr("generic.attack_damage", 1.0, vec![]), attr("generic.attack_speed", 4.0, vec![]),
            attr("player.block_break_speed", 1.0, vec![]), attr("player.block_interaction_range", 4.5, block_mod), attr("generic.burning_time", 1.0, vec![]),
            attr("generic.explosion_knockback_resistance", 0.0, vec![]), attr("player.entity_interaction_range", 3.0, entity_mod), attr("generic.fall_damage_multiplier", 1.0, vec![]),
            attr("generic.gravity", 0.08, vec![]), attr("generic.jump_strength", 0.42f32 as f64, vec![]), attr("generic.knockback_resistance", 0.0, vec![]), attr("generic.luck", 0.0, vec![]),
            attr("generic.max_absorption", 0.0, vec![]), attr("generic.max_health", 20.0, vec![]), attr("player.mining_efficiency", 0.0, vec![]), attr("generic.movement_efficiency", 0.0, vec![]),
            attr("generic.movement_speed", 0.1f32 as f64, vec![]), attr("generic.oxygen_bonus", 0.0, vec![]), attr("generic.safe_fall_distance", 3.0, vec![]), attr("generic.scale", 1.0, vec![]),
            attr("player.sneaking_speed", 0.3, vec![]), attr("generic.step_height", 0.6, vec![]), attr("player.submerged_mining_speed", 0.2, vec![]),
            attr("player.sweeping_damage_ratio", 0.0, vec![]), attr("generic.water_movement_efficiency", 0.0, vec![]),
        ];
        self.send(viewer, "entity_attributes", J::o(vec![("entityId", J::n(eid)), ("properties", J::Arr(props))]));
        let p = &self.players[q];
        let slots = [(0, 36 + p.held.min(8)), (1, 45), (2, 8), (3, 7), (4, 6), (5, 5)];
        let eq: Vec<J> = slots.iter().filter_map(|(s, i)| p.inv[*i].as_ref().map(|it| J::o(vec![("slot", J::n(*s)), ("item", it.json())]))).collect();
        if !eq.is_empty() { self.send(viewer, "entity_equipment", J::o(vec![("entityId", J::n(eid)), ("equipments", J::Arr(eq))])); }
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
    /// The crouching flag (Entity.setShiftKeyDown -> DATA_SHARED_FLAGS_ID bit 1, the CROUCHING pose) changed: the entity data is dirty, and
    /// ServerEntity.sendChanges sends it with the tick's other changes (`track_players`).
    pub fn sneak_meta(&mut self, pi: usize) { self.players[pi].meta_dirty = true; }
    /// ChunkMap.tick -> TrackedEntity.updatePlayers and ServerEntity.sendChanges for every living player, once per tick.
    pub fn track_players(&mut self) {
        let view = self.view_chunks();
        let r = view as f64 * 16.0;
        let n = self.players.len();
        // unit E3: each player's position and chunk once (nothing in the loop moves a player)
        let pc: Vec<([f64; 3], [i32; 2])> = self.players.iter().map(|p| (p.pos, [(p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4])).collect();
        for q in 0..n {
            let (eid, dead) = (self.players[q].eid, self.players[q].dead);
            for v in 0..n {
                if v == q { continue; }
                let ((a, ca), (b, cb)) = (pc[q], pc[v]);
                // TrackedEntity.updatePlayer: within min(range, view distance x 16) horizontally and the entity's chunk tracked by the viewer
                let in_range = (a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2) <= r * r;
                let near = !dead && in_range && chunk_tracked(cb, view, ca);
                let has = self.players[v].tracking.contains(&eid);
                if near && !has { self.spawn_player_to(v, q); } else if !near && has { self.destroy_to(v, eid); }
            }
            if dead { self.players[q].sent = None; continue; }
            self.send_changes(q);
        }
    }
    /// ServerEntity.sendChanges (updateInterval 2, the position codec's base is the exact position last sent, as ServerEntity.positionCodec).
    fn send_changes(&mut self, q: usize) {
        let eid = self.players[q].eid;
        let p = &mut self.players[q];
        // the ServerEntity is made at the first tick: the position, looks and ground flag at that moment are what was "sent"
        let (pos, yaw, pitch, ground) = (p.pos, p.yaw, p.pitch, p.ground);
        let (mut base, mut y0, mut x0, mut h0) = match p.sent {
            Some((b, y, x, h)) => (b, y as i64, x as i64, h as i64),
            None => { p.track_ticks = 0; p.track_delay = 0; p.track_ground = ground; (pos, angle_i(yaw), angle_i(pitch), angle_i(yaw)) }
        };
        let tick = p.track_ticks;
        let dirty = p.meta_dirty;
        // the air supply (DATA_AIR_SUPPLY_ID) changed: the entity data is dirty too (unit DT13)
        let air_dirty = p.air != p.air_sent;
        let mut pk: Vec<(&str, J)> = vec![];
        let mut own: Option<J> = None;
        if tick % 2 == 0 || dirty || air_dirty {
            p.track_delay += 1;
            let (i, j) = (angle_i(yaw), angle_i(pitch));
            let moved = (0..3).map(|k| (pos[k] - base[k]).powi(2)).sum::<f64>() >= MOVE_SQR;
            let pos_changed = moved || tick % 60 == 0;
            let turned = (i - y0).abs() >= 1 || (j - x0).abs() >= 1;
            let enc: Vec<i64> = (0..3).map(|k| (pos[k] * 4096.0).round() as i64 - (base[k] * 4096.0).round() as i64).collect();
            let far = enc.iter().any(|v| *v < -32768 || *v > 32767);
            let id = ("entityId", J::n(eid));
            let dd = |k: usize| J::n(enc[k] as f64);
            let (ya, xa) = (i as i8 as f64, j as i8 as f64);
            let (mut sent_pos, mut sent_look) = (false, false);
            if far || p.track_delay > 400 || p.track_ground != ground {
                p.track_ground = ground; p.track_delay = 0;
                pk.push(("entity_teleport", J::o(vec![id, ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                sent_pos = true; sent_look = true;
            } else if !pos_changed || !turned {
                if pos_changed { pk.push(("rel_entity_move", J::o(vec![id, ("dX", dd(0)), ("dY", dd(1)), ("dZ", dd(2)), ("onGround", J::Bool(ground))]))); sent_pos = true; }
                else if turned { pk.push(("entity_look", J::o(vec![id, ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); sent_look = true; }
            } else {
                pk.push(("entity_move_look", J::o(vec![id, ("dX", dd(0)), ("dY", dd(1)), ("dZ", dd(2)), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                sent_pos = true; sent_look = true;
            }
            // sendDirtyEntityData: the crouching flag and pose
            if dirty { p.meta_dirty = false; pk.push(("player_meta", J::o(vec![("entityId", J::n(eid)), ("sneak", J::Bool(p.sneak)), ("onFire", J::Bool(p.fire_flag))]))); }
            // the air supply, broadcastAndSend: to the watchers and to the player itself (its client's air bar; mineflayer's oxygenLevel; unit DT13)
            if air_dirty {
                p.air_sent = p.air;
                let m = J::o(vec![("entityId", J::n(eid)), ("metadata", J::Arr(vec![J::Arr(vec![J::n(1.0), J::st("int"), J::n(p.air as f64)])]))]);
                pk.push(("mob_meta", m.clone())); own = Some(m);
            }
            if sent_pos { base = pos; }
            if sent_look { y0 = i; x0 = j; }
            // the head rotation (yHeadRot = the yaw here), after the move packet
            let ix = angle_i(yaw);
            if (ix - h0).abs() >= 1 { pk.push(("entity_head_rotation", J::o(vec![("entityId", J::n(eid)), ("headYaw", J::n(ix as i8 as f64))]))); h0 = ix; }
        }
        p.track_ticks = tick + 1;
        p.sent = Some((base, y0 as f64, x0 as f64, h0 as f64));
        if let Some(m) = own { self.send(q, "mob_meta", m); }                   // unit DT13: the player's own air
        // unit E5: the watchers once (send does not change tracking); the last one takes the packet, the others a clone
        if pk.is_empty() { return; }
        let ws: Vec<usize> = (0..self.players.len()).filter(|&v| v != q && self.players[v].tracking.contains(&eid)).collect();
        let Some((&last, rest)) = ws.split_last() else { return };
        for (name, j) in pk { for &v in rest { self.send(v, name, j.clone()); } self.send(last, name, j); }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{q, world};
    use super::*;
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
        assert!(seen.iter().any(|n| n == "rel_entity_move" || n == "entity_teleport"), "{:?}", seen);
        super::super::tests::put(&mut s, 1, 200.5, 64.0, 0.5);
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(names(&a, "A").contains(&"entity_destroy".to_string()));
    }
    /// ServerEntity.sendChanges: still, a position packet only at tickCount % 60 == 0 (a zero delta); a move under 7.6293945E-6 squared (0.0027
    /// block) sends nothing, a bigger one a relative move on the next even tick; the ground flag changing sends an absolute teleport; a turn sends a
    /// look and then the head rotation after it; 400 ticks without a teleport send one.
    #[test]
    fn server_entity_intervals_and_thresholds() {
        let mut s = world();
        q(&mut s, r#"{"op":"join","p":"B"}"#);
        q(&mut s, r#"{"op":"confirm","p":"B","tp":1}"#);
        q(&mut s, r#"{"op":"move","p":"B","x":2.5,"y":64,"z":0.5,"ground":true}"#);
        let mut all: Vec<(i64, Vec<String>)> = vec![];
        // tick 0 of B's ServerEntity is the first track_players call after joining: a zero-delta position packet (0 % 60 == 0), also paired that tick
        for t in 0..122 { let a = q(&mut s, r#"{"op":"tick"}"#); all.push((t, names(&a, "A"))); }
        let moves: Vec<i64> = all.iter().filter(|(_, n)| n.iter().any(|x| x == "rel_entity_move")).map(|e| e.0).collect();
        assert_eq!(moves, vec![0, 60, 120], "zero-delta packets every 60 ticks: {:?}", all);
        // a tiny move: the exact delta is below the threshold, no packet in the next 2 ticks
        q(&mut s, r#"{"op":"move","p":"B","x":2.501,"y":64,"z":0.5,"ground":true}"#);
        let mut seen = vec![];
        for _ in 0..2 { seen.extend(names(&q(&mut s, r#"{"op":"tick"}"#), "A")); }
        assert!(!seen.iter().any(|n| n == "rel_entity_move" || n == "entity_move_look"), "{:?}", seen);
        // 0.01 further: over the threshold (0.011 total), one relative move with the delta from the last base (0.011 * 4096 = 45)
        q(&mut s, r#"{"op":"move","p":"B","x":2.511,"y":64,"z":0.5,"ground":true}"#);
        let mut mv = None;
        for _ in 0..2 { let a = q(&mut s, r#"{"op":"tick"}"#); for p in a.get("out").arr() { if p.at(0).s() == "A" && p.at(1).s() == "rel_entity_move" { mv = Some(p.at(2).get("dX").i()); } } }
        assert_eq!(mv, Some(45));
        // leaving the ground: an absolute teleport with onGround false
        q(&mut s, r#"{"op":"move","p":"B","x":2.511,"y":64.42,"z":0.5,"ground":false}"#);
        let mut tp = None;
        for _ in 0..2 { let a = q(&mut s, r#"{"op":"tick"}"#); for p in a.get("out").arr() { if p.at(0).s() == "A" && p.at(1).s() == "entity_teleport" { tp = Some(p.at(2).get("onGround").b()); } } }
        assert_eq!(tp, Some(false));
        // a turn: the look, then the head rotation
        q(&mut s, r#"{"op":"move","p":"B","yaw":90.0,"pitch":0.0}"#);
        let mut order = vec![];
        for _ in 0..2 { order.extend(names(&q(&mut s, r#"{"op":"tick"}"#), "A")); }
        let look = order.iter().position(|n| n == "entity_look").expect("look");
        let head = order.iter().position(|n| n == "entity_head_rotation").expect("head");
        assert!(look < head, "{:?}", order);
    }
    /// ChunkTrackingView.isWithinDistance with the border chunks (`contains`): the 4-chunk view reaches 4 chunks along an axis, and a diagonal
    /// chunk only while its rounded distance is under the view distance.
    #[test]
    fn chunk_tracking_view() {
        assert!(chunk_tracked([0, 0], 4, [0, 0]) && chunk_tracked([0, 0], 4, [4, 0]) && chunk_tracked([0, 0], 4, [5, 0]));
        assert!(!chunk_tracked([0, 0], 4, [6, 0]));
        assert!(chunk_tracked([0, 0], 4, [3, 3]) && !chunk_tracked([0, 0], 4, [5, 5]));
    }
    /// ServerEntity.sendPairingData of a player: after the spawn, the syncable attributes, then the non-empty equipment slots in EquipmentSlot order
    /// (mainhand 0, offhand 1, feet 2, legs 3, chest 4, head 5), as the viewer sees them.
    #[test]
    fn pairing_carries_the_attributes_and_the_equipment() {
        let mut s = world();
        s.players[0].inv[36] = Some(super::super::items::Item::new("diamond_sword", 1));
        s.players[0].inv[6] = Some(super::super::items::Item::new("iron_chestplate", 1));
        s.players[0].inv[8] = Some(super::super::items::Item::new("iron_boots", 1));
        q(&mut s, r#"{"op":"join","p":"B"}"#);
        q(&mut s, r#"{"op":"confirm","p":"B","tp":1}"#);
        let a = q(&mut s, r#"{"op":"tick"}"#);
        let mine: Vec<String> = names(&a, "B");
        let at = |n: &str| mine.iter().position(|x| x == n).unwrap_or(usize::MAX);
        assert!(at("spawn_player") < at("entity_attributes") && at("entity_attributes") < at("entity_equipment"), "{:?}", mine);
        let pk = |n: &str| a.get("out").arr().iter().find(|p| p.at(0).s() == "B" && p.at(1).s() == n).map(|p| p.at(2).clone()).unwrap();
        let eq = pk("entity_equipment");
        let slots: Vec<(i64, String)> = eq.get("equipments").arr().iter().map(|e| (e.get("slot").i(), e.get("item").get("id").s().to_string())).collect();
        assert_eq!(slots, [(0, "diamond_sword".to_string()), (2, "iron_boots".to_string()), (4, "iron_chestplate".to_string())]);
        let at = pk("entity_attributes");
        let hp = at.get("properties").arr().iter().find(|p| p.get("key").s() == "generic.max_health").unwrap().get("value").f();
        assert_eq!((at.get("entityId").i(), hp), (s.players[0].eid as i64, 20.0));
    }
}
