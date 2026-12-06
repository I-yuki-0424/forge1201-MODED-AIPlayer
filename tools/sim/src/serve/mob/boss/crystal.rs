//! EndCrystal and EndCrystalItem of vanilla 1.21.1 (unit U13):
//!   the entity: 2 x 2, fire immune, `time` = nextInt(100000) of its own random, DATA_BEAM_TARGET (8, an optional block position) and
//!     DATA_SHOW_BOTTOM (9, true by default), tracking range 16 chunks and no position updates; tick: time + 1, and with a dragon fight in the
//!     level a fire (BaseFireBlock.getState) in its cell when the cell is air.
//!   hurt: refused when invulnerable (unless BYPASSES_INVULNERABILITY), for fire (fire immune), or from the dragon; else removed, an explosion
//!     of power 6 at its position (BLOCK interaction, the attacker as the indirect source) unless the damage was an explosion's, and
//!     onDestroyedBy: the fight's onCrystalDestroyed.
//!   EndCrystalItem.useOn: on obsidian or bedrock with air above and no entity in the 1 x 2 x 1 box above: a crystal at the cell's bottom
//!     centre with the bottom hidden, the fight's tryRespawn, one item used unless creative.
//!   saved: beam_target (int array), ShowBottom; the level's entities file loads them.
//! Differences: crystals tick after the entity list (with the other projectiles of the family), not in spawn order; checkInsideBlocks and
//! portals are not run; the getEntities order of a box is spawn order; blocksBuilding (no block placed into a crystal) is not modelled.
use super::super::{bb_of, dist2, meets, Server, Src};
use crate::json::J;
use crate::nbt::N;

/// An EndCrystal in the level.
#[derive(Clone, Debug)]
pub struct Crystal {
    pub id: i32, pub uuid: u128, pub pos: [f64; 3], pub yaw: f32, pub time: i32, pub beam: Option<[i32; 3]>, pub show_bottom: bool,
    /// Entity.invulnerable (SpikeFeature's crystals of a respawn), removed, the entity data changed.
    pub invulnerable: bool, pub removed: bool, pub dirty: bool,
}
impl Crystal {
    pub fn bb(&self) -> [f64; 6] { bb_of(self.pos, 2.0, 2.0) }
    pub fn cell(&self) -> [i32; 3] { [self.pos[0].floor() as i32, self.pos[1].floor() as i32, self.pos[2].floor() as i32] }
}
fn bp(p: [i32; 3]) -> J { J::o(vec![("x", J::n(p[0] as f64)), ("y", J::n(p[1] as f64)), ("z", J::n(p[2] as f64))]) }

impl Server {
    /// new EndCrystal(level, x, y, z) added to the level.
    pub fn add_crystal(&mut self, pos: [f64; 3], yaw: f32) -> i32 {
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let time = rng.next_int_b(100000);
        let uuid = ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | 0xC0;
        self.ents.boss.dragon.crystals.push(Crystal { id, uuid, pos, yaw, time, beam: None, show_bottom: true, invulnerable: false, removed: false, dirty: false });
        id
    }
    pub fn crystal(&self, id: i32) -> Option<&Crystal> { self.ents.boss.dragon.crystals.iter().find(|c| c.id == id && !c.removed) }
    pub fn crystal_mut(&mut self, id: i32) -> Option<&mut Crystal> { self.ents.boss.dragon.crystals.iter_mut().find(|c| c.id == id && !c.removed) }
    /// The live crystals whose box meets `b` (getEntitiesOfClass(EndCrystal)).
    pub fn crystals_in(&self, b: [f64; 6]) -> Vec<i32> { self.ents.boss.dragon.crystals.iter().filter(|c| !c.removed && meets(&c.bb(), &b)).map(|c| c.id).collect() }
    /// setBeamTarget.
    pub fn crystal_set_beam(&mut self, id: i32, b: Option<[i32; 3]>) { if let Some(c) = self.crystal_mut(id) { if c.beam != b { c.beam = b; c.dirty = true; } } }
    /// EndCrystal.hurt. Whether it counted.
    pub fn crystal_hurt(&mut self, id: i32, src: Src) -> bool {
        let Some(c) = self.crystal(id) else { return false };
        if c.invulnerable && !src.bypasses_invulnerability() || src.is_fire() { return false; }
        if src.attacker.and_then(|a| self.ents.get(a)).map_or(false, |m| m.kind == super::super::Kind::EnderDragon) { return false; }
        let pos = c.pos;
        if let Some(c) = self.crystal_mut(id) { c.removed = true; }
        if !src.is_explosion() {
            let inter = if self.rule("blockExplosionDropDecay") { super::super::boom::Interaction::DestroyWithDecay } else { super::super::boom::Interaction::Destroy };
            self.explode(Some(id), pos, 6.0, inter, src.attacker);
        }
        self.crystal_destroyed(id, pos, src);
        true
    }
    /// onDestroyedBy: the fight's onCrystalDestroyed.
    fn crystal_destroyed(&mut self, id: i32, pos: [f64; 3], src: Src) {
        if self.ents.boss.dragon.fight.is_some() { self.fight_crystal_destroyed(id, [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32], src); }
    }
    /// The crystals' ticks (after the entity list): time, the fire under a fight; the removed ones leave.
    pub fn tick_crystals(&mut self) {
        let fight = self.ents.boss.dragon.fight.is_some();
        let n = self.ents.boss.dragon.crystals.len();
        for i in 0..n {
            let Some(c) = self.ents.boss.dragon.crystals.get_mut(i) else { break };
            if c.removed { continue; }
            c.time += 1;
            let p = c.cell();
            if fight && matches!(self.s.name(p[0], p[1], p[2]), "air" | "cave_air" | "void_air") && self.s.blk(p[0], p[1], p[2]).is_some() {
                let st = crate::fire::fire_state(&self.s, p);
                crate::redstone::level_set(&mut self.s, p, st, 3);
            }
        }
        let gone: Vec<i32> = self.ents.boss.dragon.crystals.iter().filter(|c| c.removed).map(|c| c.id).collect();
        self.ents.boss.dragon.crystals.retain(|c| !c.removed);
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } }
    }
    /// The crystals' packets: AddEntity within 16 chunks with the entity data that is not the default, the changed data to the watchers.
    pub fn track_crystals(&mut self) {
        let list: Vec<(i32, [f64; 3], f32, Option<[i32; 3]>, bool, bool)> = self.ents.boss.dragon.crystals.iter().filter(|c| !c.removed).map(|c| (c.id, c.pos, c.yaw, c.beam, c.show_bottom, c.dirty)).collect();
        let meta = |beam: Option<[i32; 3]>, show: bool, all: bool| -> Vec<J> {
            let mut out = vec![];
            match beam { Some(b) => out.push(J::Arr(vec![J::n(8.0), J::st("optional_block_pos"), bp(b)])), None => if !all { out.push(J::Arr(vec![J::n(8.0), J::st("optional_block_pos"), J::Null])); } }
            if !all || !show { out.push(J::Arr(vec![J::n(9.0), J::st("boolean"), J::Bool(show)])); }
            out
        };
        for v in 0..self.players.len() {
            for &(id, pos, yaw, beam, show, _) in &list {
                let (w, has) = (self.watches(v, pos, 16), self.players[v].tracking.contains(&id));
                if w && !has {
                    self.spawn_object_to(v, id, "end_crystal", pos, [0.0; 3], yaw, 0.0, 0);
                    let md = meta(beam, show, true);
                    if !md.is_empty() { self.send(v, "mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(md))])); }
                } else if !w && has { self.destroy_for(v, id); }
            }
        }
        for &(id, _, _, beam, show, dirty) in &list {
            if !dirty { continue; }
            let j = J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(meta(beam, show, false)))]);
            for v in 0..self.players.len() { if self.players[v].tracking.contains(&id) { self.send(v, "mob_meta", j.clone()); } }
            if let Some(c) = self.ents.boss.dragon.crystals.iter_mut().find(|c| c.id == id) { c.dirty = false; }
        }
    }
    /// EndCrystalItem.useOn. True when the item was an end crystal.
    pub fn crystal_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], it: &crate::serve::items::Item) -> bool {
        if it.id != "end_crystal" { return false; }
        let n = self.s.name(c[0], c[1], c[2]).to_string();
        if n != "obsidian" && n != "bedrock" { return true; }
        let a = [c[0], c[1] + 1, c[2]];
        if !matches!(self.s.name(a[0], a[1], a[2]), "air" | "cave_air" | "void_air") { return true; }
        let (d, e, f) = (a[0] as f64, a[1] as f64, a[2] as f64);
        let b = [d, e, f, d + 1.0, e + 2.0, f + 1.0];
        if !self.entities_in(b, None).is_empty() || !self.crystals_in(b).is_empty() { return true; }
        let id = self.add_crystal([d + 0.5, e, f + 0.5], 0.0);
        if let Some(x) = self.crystal_mut(id) { x.show_bottom = false; }
        if self.ents.boss.dragon.fight.is_some() { self.fight_try_respawn(); }
        if !self.players[pi].creative() { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// Player.attack on a crystal: hurt by the player's attack. True when the target was a crystal.
    pub fn crystal_attacked(&mut self, pi: usize, target: i32) -> bool {
        if self.crystal(target).is_none() { return false; }
        if self.players[pi].dead || self.players[pi].gm == 3 { return true; }
        let p = &self.players[pi];
        let (eid, pos) = (p.eid, p.pos);
        self.crystal_hurt(target, Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: Some(pos), direct_vel: None });
        true
    }
    /// The explosion's damage to the crystals within its reach (Explosion.explode's entity loop; any damage destroys one).
    pub fn explode_crystals(&mut self, c: [f64; 3], q: f32, source: Option<i32>, src: Src, bx: [f64; 6]) {
        let list: Vec<(i32, [f64; 3])> = self.ents.boss.dragon.crystals.iter().filter(|x| !x.removed && Some(x.id) != source && meets(&x.bb(), &bx)).map(|x| (x.id, x.pos)).collect();
        for (id, p) in list {
            let dist = dist2(p, c).sqrt() / q as f64;
            if dist > 1.0 { continue; }
            let z = dist2([p[0], p[1] + (2.0f32 * 0.85f32) as f64, p[2]], c).sqrt();
            if z == 0.0 { continue; }
            self.crystal_hurt(id, src);
        }
    }
    /// An arrow's hit on a crystal (findHitEntity: nearer than `best`, the box + 0.3 on the move): the crystal hurt, the arrow gone.
    pub fn crystal_arrow_hit(&mut self, a: &mut super::super::arrow::Arrow, from: [f64; 3], to: [f64; 3], sweep: [f64; 6], best: Option<f64>) -> bool {
        if a.dealt || self.ents.boss.dragon.crystals.is_empty() { return false; }
        let mut hit: Option<(f64, i32)> = None;
        for c in self.ents.boss.dragon.crystals.iter().filter(|c| !c.removed && meets(&c.bb(), &sweep)) {
            let b = c.bb(); let b = [b[0] - 0.3, b[1] - 0.3, b[2] - 0.3, b[3] + 0.3, b[4] + 0.3, b[5] + 0.3];
            if let Some(t) = super::super::arrow::segment_enters(&b, from, to) {
                let p = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, from[2] + (to[2] - from[2]) * t];
                let e = dist2(p, from);
                if hit.map_or(true, |h| e < h.0) { hit = Some((e, c.id)); }
            }
        }
        let Some((e, id)) = hit else { return false };
        if best.map_or(false, |b| b <= e) { return false; }
        let src = Src { ty: "arrow", attacker: a.owner, direct: Some(a.id), pos: Some(a.pos), direct_vel: Some(a.vel) };
        if self.crystal_hurt(id, src) { a.removed = true; true } else { false }
    }
    /// EntityType.loadEntityRecursive of an end_crystal: Pos, Rotation, UUID, Invulnerable, beam_target, ShowBottom.
    pub fn load_crystal(&mut self, t: &N) -> Option<i32> {
        let pos = t.get("Pos").map(|l| l.list())?;
        let num = |n: &N| match n { N::Double(v) => *v, N::Float(v) => *v as f64, _ => n.int() as f64 };
        if pos.len() < 3 { return None; }
        let p = [num(&pos[0]), num(&pos[1]), num(&pos[2])];
        if p.iter().any(|v| !v.is_finite()) { return None; }
        let yaw = t.get("Rotation").and_then(|r| r.list().first().map(num)).unwrap_or(0.0) as f32;
        let id = self.add_crystal(p, yaw);
        let beam = match t.get("beam_target") { Some(N::Ints(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]), _ => None };
        let show = t.get("ShowBottom").map_or(true, |v| v.int() != 0);
        let inv = t.get("Invulnerable").map_or(false, |v| v.int() != 0);
        let uuid = match t.get("UUID") { Some(N::Ints(v)) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None };
        if let Some(c) = self.crystal_mut(id) { c.beam = beam; c.show_bottom = show; c.invulnerable = inv; if let Some(u) = uuid { c.uuid = u; } }
        Some(id)
    }
    /// addAdditionalSaveData of a crystal (with the entity's id, position and the flags this server keeps).
    pub fn save_crystal(&self, id: i32) -> Option<N> {
        let c = self.crystal(id)?;
        let mut v: Vec<(String, N)> = vec![("id".into(), N::Str("minecraft:end_crystal".into())), ("Pos".into(), N::List(c.pos.iter().map(|&x| N::Double(x)).collect())),
            ("Rotation".into(), N::List(vec![N::Float(c.yaw), N::Float(0.0)])), ("Invulnerable".into(), N::Byte(c.invulnerable as i8))];
        // Entity.saveWithoutId's other keys: a crystal never moves, its fire stays at -getFireImmuneTicks (unit DT10)
        for (k, x) in [("Motion", N::List(vec![N::Double(0.0); 3])), ("FallDistance", N::Float(0.0)), ("Fire", N::Short(-1)), ("Air", N::Short(300)), ("OnGround", N::Byte(0)), ("PortalCooldown", N::Int(0))] { v.push((k.into(), x)); }
        if let Some(b) = c.beam { v.push(("beam_target".into(), N::Ints(b.to_vec()))); }
        v.push(("ShowBottom".into(), N::Byte(c.show_bottom as i8)));
        Some(N::Comp(v))
    }
}
