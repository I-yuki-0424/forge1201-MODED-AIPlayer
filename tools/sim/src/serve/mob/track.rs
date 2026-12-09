//! The mobs, arrows and primed TNT as the clients see them (ChunkMap.TrackedEntity / ServerEntity): paired with every player within
//! min(tracking range, view distance) whose chunk view holds the entity's chunk (spawn_entity, then sendPairingData: the entity data that is
//! not at its default, the syncable attributes, the equipment, the head rotation), then sendChanges every updateInterval (mobs 3, TNT 10,
//! arrows 20): the motion first (trackDelta) when it moved more than 1e-7 squared, the move (relative, look, both, or a teleport on overflow,
//! every 400 ticks or a ground change), the dirty data, the head rotation; hurtMarked's motion to the entity and its watchers; the hurt
//! (damage_event), swing (animation 0), status (3 death, 10 eating grass, 60 the death poof) and explosion packets; entity_destroy.
use super::{Kind, Server};
use crate::json::J;

/// What happened this tick for the clients.
#[derive(Clone, Debug)]
pub enum Ev {
    Spawn(i32), SpawnArrow(i32), SpawnTnt(i32), Gone(i32), Status(i32, i8), Swing(i32),
    Damage(i32, &'static str, Option<i32>, Option<i32>, Option<[f64; 3]>),
    /// SetEntityMotion to the entity's own client (players) and its watchers.
    Velocity(i32, [f64; 3]),
    Explode(usize, [f64; 3], f32, Vec<[i32; 3]>, [f64; 3], super::boom::Interaction),
}

fn angle_i(a: f32) -> i64 { (a * 256.0f32 / 360.0f32).floor() as i64 }
fn vel_json(v: [f64; 3]) -> J { let q = |x: f64| J::n((x.clamp(-3.9, 3.9) * 8000.0) as i64 as f64); J::o(vec![("x", q(v[0])), ("y", q(v[1])), ("z", q(v[2]))]) }
/// The damage types' registry ids (1.21.1 order of data/minecraft/damage_type), for damage_event.
fn damage_type_id(t: &str) -> i32 {
    const T: [&str; 49] = ["arrow", "bad_respawn_point", "cactus", "campfire", "cramming", "dragon_breath", "drown", "dry_out", "explosion", "fall", "falling_anvil", "falling_block",
        "falling_stalactite", "fireball", "fireworks", "fly_into_wall", "freeze", "generic", "generic_kill", "hot_floor", "in_fire", "in_wall", "indirect_magic", "lava", "lightning_bolt",
        "mace_smash", "magic", "mob_attack", "mob_attack_no_aggro", "mob_projectile", "on_fire", "out_of_world", "outside_border", "player_attack", "player_explosion", "sonic_boom", "spit",
        "stalagmite", "starve", "sting", "sweet_berry_bush", "thorns", "thrown", "trident", "unattributed_fireball", "wind_charge", "wither", "wither_skull", "generic"];
    T.iter().position(|x| *x == t).unwrap_or(17) as i32
}

/// SIM_VIEW (the view distance in chunks the front end serves, default 4), read once (unit E3: it was read and parsed per watcher per tick).
pub(crate) fn sim_view() -> i32 { static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_VIEW").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(4.0) as i32) }

impl Server {
    fn view_r(&self) -> i32 { sim_view() }
    pub(crate) fn watches(&self, v: usize, pos: [f64; 3], range_chunks: i32) -> bool {
        let view = self.view_r();
        let p = &self.players[v];
        if p.dead { return false; }
        let r = (range_chunks.min(view) * 16) as f64;
        let (dx, dz) = (pos[0] - p.pos[0], pos[2] - p.pos[2]);
        dx * dx + dz * dz <= r * r && super::super::tracking::chunk_tracked([(p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4], view, [(pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4])
    }
    pub(super) fn to_watchers(&mut self, id: i32, name: &str, j: J) {
        // unit E3: the last watcher gets the packet itself, the others a copy
        let Some(last) = (0..self.players.len()).rev().find(|&v| self.players[v].tracking.contains(&id)) else { return };
        for v in 0..last { if self.players[v].tracking.contains(&id) { self.send(v, name, j.clone()); } }
        self.send(last, name, j);
    }
    /// The entity data of a mob as (index, type, value): all of it at pairing, the dirty parts afterwards.
    fn mob_meta(&self, id: i32, all: bool) -> Vec<J> {
        let Some(m) = self.ents.get(id) else { return vec![] };
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let d = m.dirty;
        // DATA_SHARED_FLAGS_ID: on fire (bit 0), invisible (5) and glowing (6) from the effects (effect.rs)
        let flags = if m.fire > 0 { 1 } else { 0 } | m.fx.shared_flags() | self.stand_shared_flags(m.id);   // unit DT14: an invisible armour stand
        if (all && flags != 0) || (!all && d.flags) { out.push(e(0, "byte", J::n(flags as f64))); }
        if !all && d.living_flags || all && m.using.is_some() { out.push(e(8, "byte", J::n(if m.using.is_some() { 1.0 } else { 0.0 }))); }
        if all || d.health { out.push(e(9, "float", J::n(m.hp as f64))); }
        let mf = (m.left_handed as i64) << 1 | (m.aggressive as i64) << 2;
        if m.kind != Kind::ArmorStand && ((all && mf != 0) || (!all && d.mob_flags)) { out.push(e(15, "byte", J::n(mf as f64))); }
        if all || d.own {
            match m.kind {
                Kind::Zombie => { if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); } if m.own.converting { out.push(e(18, "boolean", J::Bool(true))); } }
                Kind::Creeper => { if !all || m.own.swell_dir != -1 { out.push(e(16, "int", J::n(m.own.swell_dir as f64))); } if m.own.powered { out.push(e(17, "boolean", J::Bool(true))); } if m.own.ignited { out.push(e(18, "boolean", J::Bool(true))); } }
                Kind::Spider | Kind::CaveSpider => { if !all || m.own.climbing { out.push(e(16, "byte", J::n(m.own.climbing as i64 as f64))); } }
                Kind::Sheep => { if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); } let w = m.own.color as i64 | if m.own.sheared { 16 } else { 0 }; if !all || w != 0 { out.push(e(17, "byte", J::n(w as f64))); } }
                Kind::Cow | Kind::Chicken => { if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); } }
                // Pig.DATA_SADDLE_ID 17, DATA_BOOST_TIME 18; AbstractHorse and its kinds (mob/horse/)
                Kind::Pig => { if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); } if !all || m.own.saddle { out.push(e(17, "boolean", J::Bool(m.own.saddle))); } if !all || m.own.boost_total != 0 { out.push(e(18, "int", J::n(m.own.boost_total as f64))); } }
                k if k.family() == super::Fam::Horse => out.extend(super::horse::meta(m, all)),
                k if k.family() == super::Fam::Illager => out.extend(self.ill_meta(m, all)),
                Kind::Witch => { out.extend(self.ill_meta(m, all)); out.extend(self.u1_meta(m, all)); }
                Kind::SnowGolem => out.extend(self.ill_meta(m, all)),
                Kind::Skeleton => out.extend(self.u1_meta(m, all)),
                k if super::undead::mine(k) => out.extend(self.u1_meta(m, all)),
                k if super::cave::mine(k) => out.extend(self.cave_meta(m, all)),
                k if super::amphib::mine(k) && k != Kind::Tadpole => out.extend(self.amph_meta(m, all)),
                Kind::Shulker => out.extend(self.shulker_meta(m, all)),
                Kind::ArmorStand => out.extend(self.stand_meta(m, all)),   // unit DT14 (armor_stand.rs)
                k if super::boss::mine(k) => out.extend(self.boss_meta(m, all)),
                k if super::water::mine(k) => out.extend(self.water_meta(m, all)),
                k if super::nether::mine(k) => out.extend(self.neth_meta(m, all)),
                k if super::pet::mine(k) => out.extend(self.pet_meta(m, all)),
                // IronGolem.DATA_FLAGS_ID: bit 0 isPlayerCreated
                Kind::IronGolem => { if !all || m.own.player_created { out.push(e(16, "byte", J::n(m.own.player_created as i64 as f64))); } }
                // AgeableMob.DATA_BABY_ID 16, AbstractVillager.DATA_UNHAPPY_COUNTER 17, Villager.DATA_VILLAGER_DATA 18; Entity.DATA_POSE 6 and
                // LivingEntity.DATA_SLEEPING_POS_ID 14 while asleep
                Kind::Villager => if let Some(v) = m.vil.as_ref() {
                    if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); }
                    if !all || v.unhappy != 0 { out.push(e(17, "int", J::n(v.unhappy as f64))); }
                    out.push(e(18, "villager_data", J::o(vec![("villagerType", J::n(v.ty as i64 as f64)), ("villagerProfession", J::n(v.prof as i64 as f64)), ("level", J::n(v.level as f64))])));
                    if !all || v.sleeping.is_some() { out.push(e(6, "pose", J::n(if v.sleeping.is_some() { 2.0 } else { 0.0 }))); }
                    match v.sleeping {
                        Some(p) => out.push(e(14, "optional_block_pos", J::o(vec![("x", J::n(p[0] as f64)), ("y", J::n(p[1] as f64)), ("z", J::n(p[2] as f64))]))),
                        None => if !all { out.push(e(14, "optional_block_pos", J::Null)); },
                    }
                },
                _ => {}
            }
        }
        out
    }
    fn spawn_mob_to(&mut self, v: usize, id: i32) {
        let Some(m) = self.ents.get(id) else { return };
        let (kind, pos, yaw, pitch, head, vel, uuid) = (m.kind, m.pos, m.yaw, m.pitch, m.head, m.vel, m.uuid);
        let equip: Vec<J> = m.equip.iter().enumerate().filter_map(|(s, it)| it.as_ref().map(|it| J::o(vec![("slot", J::n(s as f64)), ("item", it.json())]))).collect();
        let speed = m.a.speed.value();
        let hp = m.a.max_health.value();
        self.bundle_delimiter(v);   // ServerEntity.addPairing: ClientboundBundlePacket(sendPairingData)
        self.send(v, "mob_spawn", J::o(vec![("entityId", J::n(id)), ("type", J::st(kind.name())), ("uuid", J::st(&format!("{:032x}", uuid))), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])),
            ("yaw", J::n(angle_i(yaw) as i8 as f64)), ("pitch", J::n(angle_i(pitch) as i8 as f64)), ("headPitch", J::n(angle_i(head) as i8 as f64)), ("velocity", vel_json(vel))]));
        let meta = self.mob_meta(id, true);
        if !meta.is_empty() { self.send(v, "mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(meta))])); }
        let attr = |k: &str, val: f64| J::o(vec![("key", J::st(k)), ("value", J::n(val)), ("modifiers", J::Arr(vec![]))]);
        self.send(v, "entity_attributes", J::o(vec![("entityId", J::n(id)), ("properties", J::Arr(vec![attr("generic.max_health", hp), attr("generic.movement_speed", speed)]))]));
        if !equip.is_empty() { self.send(v, "entity_equipment", J::o(vec![("entityId", J::n(id)), ("equipments", J::Arr(equip))])); }
        self.send(v, "entity_head_rotation", J::o(vec![("entityId", J::n(id)), ("headYaw", J::n(angle_i(head) as i8 as f64))]));
        self.bundle_delimiter(v);
        self.players[v].tracking.insert(id);
    }
    /// The ClientboundBundlePacket's delimiter (one before and one after a pairing's packets: ServerEntity.addPairing).
    pub(crate) fn bundle_delimiter(&mut self, v: usize) { self.send(v, "bundle_delimiter", J::o(vec![])); }
    /// EntityType.trackDeltas (the kinds this server pairs as objects: end crystals, evoker fangs, leash knots, paintings and item frames are not).
    pub(crate) fn track_deltas(kind: &str) -> bool { !matches!(kind, "end_crystal" | "evoker_fangs" | "leash_knot" | "painting" | "item_frame" | "glow_item_frame" | "llama_spit" | "wither" | "bat" | "player") }
    /// ServerEntity.addPairing of a non-living entity: one bundle of ClientboundAddEntityPacket (the position base, the last sent rotation and
    /// motion), `meta` (the entity data not at its default: ClientboundSetEntityDataPacket) and, for the kinds that track deltas,
    /// ClientboundSetEntityMotionPacket(lastSentMovement) (ServerEntity.sendPairingData: `bl && !(entity instanceof LivingEntity)`). The 1.21.1
    /// client does NOT read the packet's own velocity (Entity.recreateFromPacket): without the motion packet a thrown snowball stands still on
    /// the client and falls until the next sendChanges (10 ticks later), the owner's report (unit h-proj).
    pub(crate) fn spawn_object_with(&mut self, v: usize, id: i32, kind: &str, pos: [f64; 3], vel: [f64; 3], yaw: f32, pitch: f32, data: i64, meta: Option<(&'static str, J)>) {
        self.bundle_delimiter(v);
        self.spawn_object_packet(v, id, kind, pos, vel, yaw, pitch, data);
        if let Some((n, m)) = meta { self.send(v, n, m); }
        if Self::track_deltas(kind) { self.send(v, "entity_velocity", J::o(vec![("entityId", J::n(id)), ("velocity", vel_json(vel))])); }
        self.bundle_delimiter(v);
        self.players[v].tracking.insert(id);
    }
    pub(crate) fn spawn_object_to(&mut self, v: usize, id: i32, kind: &str, pos: [f64; 3], vel: [f64; 3], yaw: f32, pitch: f32, data: i64) { self.spawn_object_with(v, id, kind, pos, vel, yaw, pitch, data, None) }
    fn spawn_object_packet(&mut self, v: usize, id: i32, kind: &str, pos: [f64; 3], vel: [f64; 3], yaw: f32, pitch: f32, data: i64) {
        self.send(v, "mob_spawn", J::o(vec![("entityId", J::n(id)), ("type", J::st(kind)), ("uuid", J::st(&format!("{:032x}", (id as u128) << 64 | 0x4000_8000_0000_0000_0000u128))), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])),
            ("yaw", J::n(angle_i(yaw) as i8 as f64)), ("pitch", J::n(angle_i(pitch) as i8 as f64)), ("headPitch", J::n(0.0)), ("velocity", vel_json(vel)), ("data", J::n(data as f64))]));
    }
    pub(crate) fn destroy_for(&mut self, v: usize, id: i32) { if self.players[v].tracking.remove(&id) { self.send(v, "entity_destroy", J::o(vec![("entityIds", J::Arr(vec![J::n(id)]))])); } }
    /// The events of the entity phase and ServerEntity.sendChanges of every mob, arrow and primed TNT; then the pairing changes.
    pub fn track_mobs(&mut self) {
        for ev in std::mem::take(&mut self.ents.ev) {
            match ev {
                Ev::Gone(id) => for v in 0..self.players.len() { self.destroy_for(v, id); },
                Ev::Status(id, s) => self.to_watchers(id, "entity_status", J::o(vec![("entityId", J::n(id)), ("entityStatus", J::n(s as f64))])),
                Ev::Swing(id) => self.to_watchers(id, "animation", J::o(vec![("entityId", J::n(id)), ("animation", J::n(0.0))])),
                Ev::Damage(id, ty, cause, direct, pos) => {
                    let mut kv = vec![("entityId", J::n(id)), ("sourceTypeId", J::n(damage_type_id(ty) as f64)), ("sourceCauseId", J::n(cause.map_or(0, |c| c + 1) as f64)), ("sourceDirectId", J::n(direct.map_or(0, |c| c + 1) as f64))];
                    if let Some(p) = pos { if direct.is_none() { kv.push(("sourcePosition", J::o(vec![("x", J::n(p[0])), ("y", J::n(p[1])), ("z", J::n(p[2]))]))); } }
                    let j = J::o(kv);
                    // ClientLevel gets it from broadcastDamageEvent: every player tracking the entity and the entity itself
                    for v in 0..self.players.len() { if self.players[v].eid == id || self.players[v].tracking.contains(&id) { self.send(v, "damage_event", j.clone()); } }
                }
                Ev::Velocity(id, vel) => {
                    let j = J::o(vec![("entityId", J::n(id)), ("velocity", vel_json(vel))]);
                    for v in 0..self.players.len() { if self.players[v].eid == id || self.players[v].tracking.contains(&id) { self.send(v, "entity_velocity", j.clone()); } }
                }
                Ev::Explode(pi, c, r, blocks, kb, inter) => {
                    let (fx, fy, fz) = (c[0].floor() as i32, c[1].floor() as i32, c[2].floor() as i32);
                    let off: Vec<J> = blocks.iter().map(|b| J::o(vec![("x", J::n((b[0] - fx) as f64)), ("y", J::n((b[1] - fy) as f64)), ("z", J::n((b[2] - fz) as f64))])).collect();
                    let bi = match inter { super::boom::Interaction::Keep => 0, super::boom::Interaction::Destroy => 1, super::boom::Interaction::DestroyWithDecay => 2, super::boom::Interaction::Trigger => 3 };
                    self.send(pi, "explosion", J::o(vec![("x", J::n(c[0])), ("y", J::n(c[1])), ("z", J::n(c[2])), ("radius", J::n(r as f64)), ("affectedBlockOffsets", J::Arr(off)),
                        ("playerMotionX", J::n(kb[0] as f32 as f64)), ("playerMotionY", J::n(kb[1] as f32 as f64)), ("playerMotionZ", J::n(kb[2] as f32 as f64)), ("block_interaction_type", J::n(bi as f64))]));
                }
                Ev::Spawn(_) | Ev::SpawnArrow(_) | Ev::SpawnTnt(_) => {}
            }
        }
        // pairing
        let mobs: Vec<(i32, [f64; 3], i32)> = self.ents.live().map(|m| (m.id, m.pos, m.kind.tracking())).collect();
        let arrows: Vec<(i32, [f64; 3], [f64; 3], f32, f32, Option<i32>)> = self.ents.arrows.iter().filter(|a| !a.removed).map(|a| (a.id, a.pos, a.vel, a.yaw, a.pitch, a.owner)).collect();
        let tnt: Vec<(i32, [f64; 3], [f64; 3], i32)> = self.ents.tnt.iter().filter(|t| !t.removed).map(|t| (t.id, t.pos, t.vel, t.fuse)).collect();
        for v in 0..self.players.len() {
            for &(id, pos, range) in &mobs {
                let w = self.watches(v, pos, range);
                let has = self.players[v].tracking.contains(&id);
                if w && !has { self.spawn_mob_to(v, id); } else if !w && has { self.destroy_for(v, id); }
            }
            for &(id, pos, vel, yaw, pitch, owner) in &arrows {
                let w = self.watches(v, pos, 4); let has = self.players[v].tracking.contains(&id);
                if w && !has { let ty = if self.ents.arrows.iter().any(|a| a.id == id && a.trident) { "trident" } else { "arrow" }; self.spawn_object_to(v, id, ty, pos, vel, yaw, pitch, owner.map_or(0, |o| o as i64 + 1)); } else if !w && has { self.destroy_for(v, id); }
            }
            for &(id, pos, vel, fuse) in &tnt {
                let w = self.watches(v, pos, 10); let has = self.players[v].tracking.contains(&id);
                if w && !has {
                    self.spawn_object_with(v, id, "tnt", pos, vel, 0.0, 0.0, 0, Some(("mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(vec![J::Arr(vec![J::n(8.0), J::st("int"), J::n(fuse as f64)])]))]))));
                } else if !w && has { self.destroy_for(v, id); }
            }
        }
        // ServerEntity.sendChanges
        let ids: Vec<i32> = mobs.iter().map(|m| m.0).collect();
        for id in ids { self.send_mob_changes(id); }
        for (id, pos, vel, _, _, _) in arrows { self.send_object_changes(id, pos, vel, 20, true); }
        for (id, pos, vel, _) in tnt { self.send_object_changes(id, pos, vel, 10, false); }
        self.track_vehicles();
        // thrown potions, clouds and experience orbs (thrown.rs)
        self.track_thrown();
        self.track_balls();
        self.track_bolts();
        // evoker fangs, snowballs, door breaking, banners taken (mob/illager/spell.rs)
        self.track_ill();
        self.track_bullets();
        // wither skulls and wind charges (mob/boss/)
        self.track_boss();
        // leash knots (u15.rs)
        self.track_knots();
        // item frames and paintings (serve/hanging.rs, unit DT14)
        self.track_hangs();
    }
    fn send_mob_changes(&mut self, id: i32) {
        // a passenger sends only its look (ServerEntity.sendChanges' isPassenger branch); the first move after riding is a teleport
        let (riding, was_riding) = (self.vehicle_id(id).is_some(), self.ents.ride.was_riding.contains(&id));
        let Some(m) = self.ents.get(id) else { return };
        let (pos, yaw, pitch, head, ground, vel, impulse, hurt) = (m.pos, m.yaw, m.pitch, m.head, m.ground, m.vel, m.impulse, m.hurt_marked);
        let dirty = { let d = m.dirty; d.flags || d.health || d.mob_flags || d.own || d.living_flags };
        let equip = m.dirty.equip;
        let (mut base, mut y0, mut x0, mut h0) = match m.sent { Some(s) => s, None => (pos, angle_i(yaw), angle_i(pitch), angle_i(head)) };
        let tick = m.track_ticks;
        let mut delay = m.track_delay;
        let mut tg = if m.sent.is_none() { ground } else { m.track_ground };
        let mut sent_vel = m.sent_vel;
        let mut pk: Vec<(&str, J)> = vec![];
        if tick % 3 == 0 || impulse || dirty {
            if !riding { delay += 1; }
            let (i, j) = (angle_i(yaw), angle_i(pitch));
            let moved = (0..3).map(|k| (pos[k] - base[k]).powi(2)).sum::<f64>() >= 7.6293945E-6f32 as f64;
            let bl3 = moved || tick % 60 == 0;
            let bl4 = (i - y0).abs() >= 1 || (j - x0).abs() >= 1;
            let enc: Vec<i64> = (0..3).map(|k| (pos[k] * 4096.0).round() as i64 - (base[k] * 4096.0).round() as i64).collect();
            let far = enc.iter().any(|v| *v < -32768 || *v > 32767);
            let idj = ("entityId", J::n(id));
            let (ya, xa) = (i as i8 as f64, j as i8 as f64);
            let (mut sp, mut sl) = (false, false);
            let mut mv: Option<(&str, J)> = None;
            if riding { if bl4 { mv = Some(("entity_look", J::o(vec![idj.clone(), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); sl = true; } sp = true; }
            else if far || delay > 400 || tg != ground || was_riding {
                tg = ground; delay = 0;
                mv = Some(("entity_teleport", J::o(vec![idj, ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                sp = true; sl = true;
            } else if !bl3 || !bl4 {
                if bl3 { mv = Some(("rel_entity_move", J::o(vec![idj, ("dX", J::n(enc[0] as f64)), ("dY", J::n(enc[1] as f64)), ("dZ", J::n(enc[2] as f64)), ("onGround", J::Bool(ground))]))); sp = true; }
                else if bl4 { mv = Some(("entity_look", J::o(vec![idj, ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); sl = true; }
            } else {
                mv = Some(("entity_move_look", J::o(vec![idj, ("dX", J::n(enc[0] as f64)), ("dY", J::n(enc[1] as f64)), ("dZ", J::n(enc[2] as f64)), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                sp = true; sl = true;
            }
            if tick > 0 && !riding {
                let d: f64 = (0..3).map(|k| (vel[k] - sent_vel[k]).powi(2)).sum();
                let l: f64 = vel.iter().map(|x| x * x).sum();
                if d > 1.0E-7 || d > 0.0 && l == 0.0 { sent_vel = vel; pk.push(("entity_velocity", J::o(vec![("entityId", J::n(id)), ("velocity", vel_json(vel))]))); }
            }
            if let Some(x) = mv { pk.push(x); }
            if dirty { let meta = self.mob_meta(id, false); if !meta.is_empty() { pk.push(("mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(meta))]))); } }
            if sp { base = pos; }
            if sl { y0 = i; x0 = j; }
            let ix = angle_i(head);
            if (ix - h0).abs() >= 1 { pk.push(("entity_head_rotation", J::o(vec![("entityId", J::n(id)), ("headYaw", J::n(ix as i8 as f64))]))); h0 = ix; }
        }
        if equip {
            let m = self.ents.get(id).unwrap();
            let eq: Vec<J> = (0..6).map(|s| J::o(vec![("slot", J::n(s as f64)), ("item", m.equip[s].as_ref().map_or(J::Null, |i| i.json()))])).collect();
            pk.push(("entity_equipment", J::o(vec![("entityId", J::n(id)), ("equipments", J::Arr(eq))])));
        }
        let hurt_pk = if hurt { Some(J::o(vec![("entityId", J::n(id)), ("velocity", vel_json(vel))])) } else { None };
        if let Some(m) = self.ents.get_mut(id) {
            if tick % 3 == 0 || impulse || dirty { m.impulse = false; m.dirty = super::Dirty::default(); }
            m.dirty.equip = false;
            m.sent = Some((base, y0, x0, h0)); m.track_ticks = tick + 1; m.track_delay = delay; m.track_ground = tg; m.sent_vel = sent_vel; m.hurt_marked = false;
        }
        if tick % 3 == 0 || impulse || dirty { if riding { self.ents.ride.was_riding.insert(id); } else { self.ents.ride.was_riding.remove(&id); } }
        for (n, j) in pk { self.to_watchers(id, n, j); }
        if let Some(j) = hurt_pk { self.to_watchers(id, "entity_velocity", j); }
    }
    /// sendChanges for an arrow or primed TNT: a teleport when it moved (arrows: always position and look together), the motion.
    pub(super) fn send_object_changes(&mut self, id: i32, pos: [f64; 3], vel: [f64; 3], interval: i64, _arrow: bool) {
        let key = id;
        let st = self.obj_sent.entry(key).or_insert((pos, vel, 0));
        let tick = st.2;
        let mut out = vec![];
        if tick % interval == 0 {
            let d: f64 = (0..3).map(|k| (vel[k] - st.1[k]).powi(2)).sum();
            if tick > 0 && d > 1.0E-7 { st.1 = vel; out.push(("entity_velocity", J::o(vec![("entityId", J::n(id)), ("velocity", vel_json(vel))]))); }
            let moved = (0..3).map(|k| (pos[k] - st.0[k]).powi(2)).sum::<f64>() >= 7.6293945E-6f32 as f64;
            if moved || tick % 60 == 0 { st.0 = pos; out.push(("entity_teleport", J::o(vec![("entityId", J::n(id)), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(0.0)), ("pitch", J::n(0.0)), ("onGround", J::Bool(false))]))); }
        }
        st.2 = tick + 1;
        for (n, j) in out { self.to_watchers(id, n, j); }
    }
}
