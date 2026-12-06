//! Item frames, glow item frames and paintings of vanilla 1.21.1 (unit DT14, docs/proposed/fabric-engine/unit-DT14.md):
//!   BlockAttachedEntity / HangingEntity / ItemFrame / GlowItemFrame / Painting: the box by face (calculateBoundingBox, the position its
//!     centre), survives (no block collision; the frame: the block behind solid or a diode, fixed frames always; the painting: every cell
//!     of its support box solid or a diode; no other hanging entity in the box), BlockAttachedEntity.tick's check every 100 ticks
//!     (checkInterval++ == 100) that discards it and drops its item;
//!   HangingEntityItem / ItemFrameItem.useOn (mayPlace: a painting not on a vertical face, a frame inside the build height; the entity is
//!     made, and its id and random drawn, before survives is asked), Painting.create (the `placeable` tag's variants that survive, the
//!     largest area kept, one drawn with the painting's random);
//!   ItemFrame.interact (the item put in, one taken from the stack; with an item: the rotation + 1 of 8), hurt by a player (an item drops
//!     with the ItemDropChance draw, an empty frame breaks and drops itself; a fixed frame ignores a survival player), dropItem's order
//!     (the frame item, then its content), updateNeighbourForOutputSignal on every setItem / setRotation, the comparator reading of a
//!     frame behind a conductor (rotation + 1; ComparatorBlock.getItemFrame: exactly one frame facing the comparator's way, Rs.frames);
//!   the saved keys (Facing, TileX / Y / Z, Item, ItemRotation, ItemDropChance, Invisible, Fixed; the painting's variant and facing; Entity's)
//!     and the summon tag; the clients' ClientboundAddEntityPacket (the block position, data = the 3D facing) and entity data (frame: 8 the
//!     item, 9 the rotation; painting: 8 the variant; the invisible flag), the removal.
//! Not modelled: maps in frames, pistons and explosions on hanging entities, the sounds.
use super::items::{Item, Slot};
use super::mob::boss::vibration::Ge;
use super::mob::meets;
use super::save_ents::{dl, fl, item_tag};
use super::Server;
use crate::jrand::JRandom;
use crate::json::J;
use crate::nbt::{comp, uuid as nuuid, N};
use std::collections::{HashMap, HashSet};

/// The kinds of hanging entity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HK { Frame, Glow, Painting }
impl HK {
    pub fn name(self) -> &'static str { match self { HK::Frame => "item_frame", HK::Glow => "glow_item_frame", HK::Painting => "painting" } }
    pub fn of(n: &str) -> Option<HK> { match n.trim_start_matches("minecraft:") { "item_frame" => Some(HK::Frame), "glow_item_frame" => Some(HK::Glow), "painting" => Some(HK::Painting), _ => None } }
    pub fn frame(self) -> bool { self != HK::Painting }
}

/// PaintingVariants (name, width, height) in the `placeable` tag's order (PaintingVariantTagsProvider), then the four that are not placeable.
pub const VARIANTS: [(&str, i32, i32); 50] = [("kebab", 1, 1), ("aztec", 1, 1), ("alban", 1, 1), ("aztec2", 1, 1), ("bomb", 1, 1), ("plant", 1, 1), ("wasteland", 1, 1),
    ("pool", 2, 1), ("courbet", 2, 1), ("sea", 2, 1), ("sunset", 2, 1), ("creebet", 2, 1), ("wanderer", 1, 2), ("graham", 1, 2), ("match", 2, 2), ("bust", 2, 2),
    ("stage", 2, 2), ("void", 2, 2), ("skull_and_roses", 2, 2), ("wither", 2, 2), ("fighters", 4, 2), ("pointer", 4, 4), ("pigscene", 4, 4), ("burning_skull", 4, 4),
    ("skeleton", 4, 3), ("donkey_kong", 4, 3), ("baroque", 2, 2), ("humble", 2, 2), ("meditative", 1, 1), ("prairie_ride", 1, 2), ("unpacked", 4, 4), ("backyard", 3, 4),
    ("bouquet", 3, 3), ("cavebird", 3, 3), ("changing", 4, 2), ("cotan", 3, 3), ("endboss", 3, 3), ("fern", 3, 3), ("finding", 4, 2), ("lowmist", 4, 2), ("orb", 4, 4),
    ("owlemons", 3, 3), ("passage", 4, 2), ("pond", 3, 4), ("sunflowers", 3, 3), ("tides", 3, 3), ("earth", 2, 2), ("wind", 2, 2), ("water", 2, 2), ("fire", 2, 2)];
pub const PLACEABLE: usize = 46;
/// The registry id of a variant: the data pack's alphabetical order (the synced registry).
pub fn variant_net_id(v: usize) -> i32 { let n = VARIANTS[v.min(49)].0; VARIANTS.iter().filter(|x| x.0 < n).count() as i32 }
/// Registry.getAny: the first variant by id (a painting's default).
pub fn default_variant() -> usize { (0..VARIANTS.len()).min_by_key(|&i| VARIANTS[i].0).unwrap_or(0) }

/// Direction.step by the 3D data value (down, up, north, south, west, east).
pub const STEP: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
/// Direction.get2DDataValue (south 0, west 1, north 2, east 3; vertical -1) and its inverse.
pub fn two_d(dir: usize) -> i32 { match dir { 3 => 0, 4 => 1, 2 => 2, 5 => 3, _ => -1 } }
pub fn from_2d(v: i32) -> usize { [3, 4, 2, 5][(v.rem_euclid(4)) as usize] }
/// Direction.getCounterClockWise around Y.
fn ccw(dir: usize) -> usize { match dir { 2 => 4, 4 => 3, 3 => 5, 5 => 2, d => d } }

/// One hanging entity.
#[derive(Clone, Debug)]
pub struct Hang {
    pub id: i32, pub uuid: u128, pub kind: HK, pub pos: [i32; 3], pub dir: usize, pub variant: usize,
    pub item: Slot, pub rot: i32, pub drop: f32, pub fixed: bool, pub invisible: bool,
    /// BlockAttachedEntity.checkInterval; Entity's remainingFireTicks and airSupply (what a summon's tag left).
    pub check: i32, pub fire: i32, pub air: i32, pub removed: bool, pub rng: JRandom,
    /// The entity data changed since the clients were told.
    pub dirty: bool,
}
impl Hang {
    /// calculateBoundingBox (ItemFrame / Painting).
    pub fn bb(&self) -> [f64; 6] {
        let s = STEP[self.dir];
        let c = [self.pos[0] as f64 + 0.5 - 0.46875 * s[0] as f64, self.pos[1] as f64 + 0.5 - 0.46875 * s[1] as f64, self.pos[2] as f64 + 0.5 - 0.46875 * s[2] as f64];
        let axis = if s[0] != 0 { 0 } else if s[1] != 0 { 1 } else { 2 };
        let (c, size) = if self.kind.frame() {
            (c, [if axis == 0 { 0.0625 } else { 0.75 }, if axis == 1 { 0.0625 } else { 0.75 }, if axis == 2 { 0.0625 } else { 0.75 }])
        } else {
            let (w, h) = (VARIANTS[self.variant].1, VARIANTS[self.variant].2);
            let off = |n: i32| if n % 2 == 0 { 0.5 } else { 0.0 };
            let t = STEP[ccw(self.dir)];
            let c = [c[0] + off(w) * t[0] as f64, c[1] + off(h), c[2] + off(w) * t[2] as f64];
            (c, [if axis == 0 { 0.0625 } else { w as f64 }, h as f64, if axis == 2 { 0.0625 } else { w as f64 }])
        };
        [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0, c[2] - size[2] / 2.0, c[0] + size[0] / 2.0, c[1] + size[1] / 2.0, c[2] + size[2] / 2.0]
    }
    /// The position: the box's centre (AABB.getCenter, Mth.lerp(0.5, min, max)).
    pub fn at(&self) -> [f64; 3] { let b = self.bb(); [b[0] + 0.5 * (b[3] - b[0]), b[1] + 0.5 * (b[4] - b[1]), b[2] + 0.5 * (b[5] - b[2])] }
    /// The rotation: setDirection's yRot (2D x 90) and xRot (a frame on a vertical face: -90 x the step).
    pub fn rot_yx(&self) -> (f32, f32) { if self.dir < 2 { (0.0, if self.kind.frame() { -90.0 * STEP[self.dir][1] as f32 } else { 0.0 }) } else { ((two_d(self.dir) * 90) as f32, 0.0) } }
    /// ItemFrame.getAnalogOutput.
    pub fn analog(&self) -> i32 { if self.item.is_none() { 0 } else { self.rot % 8 + 1 } }
}

/// The level's hanging entities and armour stands' own state.
#[derive(Default)]
pub struct Store { pub list: Vec<Hang>, pub sent: HashSet<i32>, pub stands: HashMap<i32, super::mob::armor_stand::Stand> }

/// BlockStateBase.isSolid (calculateSolid; forceSolidOn for signs, banners and pressure plates) or DiodeBlock.isDiode.
fn solid(d: &crate::data::Data, id: u16) -> bool {
    let n = d.block(id).name.as_str();
    if n.ends_with("_sign") || n.ends_with("_banner") || n.ends_with("_pressure_plate") { return true; }
    let bx = crate::fluid::coll(d, id);
    if bx.is_empty() { return false; }
    let mut m = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
    for x in bx { for k in 0..3 { m[k] = m[k].min(x[k]); m[k + 3] = m[k + 3].max(x[k + 3]); } }
    let s = [m[3] - m[0], m[4] - m[1], m[5] - m[2]];
    (s[0] + s[1] + s[2]) / 3.0 >= 0.7291666666666666 || s[1] >= 1.0
}
fn diode(d: &crate::data::Data, id: u16) -> bool { matches!(d.block(id).name.as_str(), "repeater" | "comparator") }

impl Server {
    fn hang_new(&mut self, kind: HK, pos: [i32; 3], dir: usize) -> Hang {
        let id = self.alloc_eid();
        let rng = self.ents.rng();
        Hang { id, uuid: ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | 0xA, kind, pos, dir, variant: default_variant(), item: None, rot: 0, drop: 1.0,
            fixed: false, invisible: false, check: 0, fire: -1, air: 300, removed: false, rng, dirty: false }
    }
    /// HangingEntity.survives / ItemFrame.survives.
    pub fn hang_survives(&self, h: &Hang) -> bool {
        if h.kind.frame() && h.fixed { return true; }
        let bb = h.bb();
        if super::mob::collides(&self.s, &bb) { return false; }
        let blk = |c: [i32; 3]| self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        if h.kind.frame() {
            let s = STEP[h.dir];
            let b = blk([h.pos[0] - s[0], h.pos[1] - s[1], h.pos[2] - s[2]]);
            if !(solid(&self.d, b) || h.dir >= 2 && diode(&self.d, b)) { return false; }
        } else {
            // calculateSupportBox: the box moved half a block against the facing, deflated by 1e-7; every cell in it
            let s = STEP[h.dir];
            let q = [bb[0] - 0.5 * s[0] as f64 + 1e-7, bb[1] - 0.5 * s[1] as f64 + 1e-7, bb[2] - 0.5 * s[2] as f64 + 1e-7, bb[3] - 0.5 * s[0] as f64 - 1e-7, bb[4] - 0.5 * s[1] as f64 - 1e-7, bb[5] - 0.5 * s[2] as f64 - 1e-7];
            for x in q[0].floor() as i32..=q[3].floor() as i32 { for y in q[1].floor() as i32..=q[4].floor() as i32 { for z in q[2].floor() as i32..=q[5].floor() as i32 {
                let b = blk([x, y, z]);
                if !(solid(&self.d, b) || diode(&self.d, b)) { return false; }
            } } }
        }
        !self.ents.hang.list.iter().any(|o| o.id != h.id && !o.removed && meets(&o.bb(), &bb))
    }
    /// ComparatorBlock.getItemFrame's view of the frames at a cell facing a way (Rs.frames: how many, the reading of one).
    fn frame_sync(&mut self, pos: [i32; 3], dir: usize) {
        let v: Vec<i32> = self.ents.hang.list.iter().filter(|h| !h.removed && h.kind.frame() && h.pos == pos && h.dir == dir).map(|h| h.analog()).collect();
        if v.is_empty() { self.s.rs.frames.remove(&(pos, dir)); } else { self.s.rs.frames.insert((pos, dir), (v.len() as u32, v[0])); }
    }
    fn hang_add(&mut self, h: Hang) { let (p, d, f) = (h.pos, h.dir, h.kind.frame()); self.ents.hang.list.push(h); if f { self.frame_sync(p, d); } }
    fn hang_ix(&self, id: i32) -> Option<usize> { self.ents.hang.list.iter().position(|h| h.id == id && !h.removed) }

    /// HangingEntityItem.useOn / ItemFrameItem.mayPlace for item frames, glow item frames and paintings. True when the item was one.
    pub fn hang_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, it: &Item) -> bool {
        let Some(kind) = HK::of(&it.id) else { return false };
        let n = STEP[face];
        let p = [c[0] + n[0], c[1] + n[1], c[2] + n[2]];
        let top = crate::tile::MINY + crate::tile::HEIGHT;
        if self.players[pi].gm == 2 { return true; }                            // mayUseItemAt: an adventure player may not build
        if kind == HK::Painting && face < 2 { return true; }
        if kind.frame() && !(crate::tile::MINY..top).contains(&p[1]) { return true; }
        let mut h = self.hang_new(kind, p, face);
        if kind == HK::Painting {
            // Painting.create: the placeable variants that survive here, the largest area kept, one drawn with the painting's random
            let mut list = vec![];
            for v in 0..PLACEABLE { h.variant = v; if self.hang_survives(&h) { list.push(v); } }
            if list.is_empty() { return true; }
            let a = list.iter().map(|&v| VARIANTS[v].1 * VARIANTS[v].2).max().unwrap_or(0);
            list.retain(|&v| VARIANTS[v].1 * VARIANTS[v].2 >= a);
            let k = h.rng.next_int_b(list.len() as i32) as usize;
            h.variant = list[k];
        }
        if !self.hang_survives(&h) { return true; }
        let (eid, at) = (self.players[pi].eid, h.at());
        self.game_event_by(Ge::EntityPlace, at, Some(eid));
        self.hang_add(h);
        if !self.players[pi].creative() { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// ItemFrame.setItem / setRotation's updateNeighbourForOutputSignal(pos, AIR) after the reading changed.
    fn frame_changed(&mut self, i: usize) {
        let (p, d) = (self.ents.hang.list[i].pos, self.ents.hang.list[i].dir);
        self.ents.hang.list[i].dirty = true;
        self.frame_sync(p, d);
        crate::redstone::container_changed(&mut self.s, p);
    }
    /// HangingEntity.spawnAtLocation(stack, 0): 0.15 along the facing from the position, the level's random motion, the default pickup delay.
    fn hang_spawn_item(&mut self, i: usize, it: Item) {
        let h = &self.ents.hang.list[i];
        let (s, at) = (STEP[h.dir], h.at());
        let pos = [at[0] + (s[0] as f32 * 0.15f32) as f64, at[1], at[2] + (s[2] as f32 * 0.15f32) as f64];
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, pos, vel, 10);
        self.keep(id, it);
    }
    /// ItemFrame.dropItem(entity, withFrame) / Painting.dropItem; `creative`: the entity is a player with infinite materials.
    fn hang_drop(&mut self, i: usize, creative: bool, with_frame: bool) {
        let (kind, fixed) = (self.ents.hang.list[i].kind, self.ents.hang.list[i].fixed);
        if !kind.frame() {
            if self.rule("doEntityDrops") && !creative { self.hang_spawn_item(i, Item::new("painting", 1)); }
            return;
        }
        if fixed { return; }
        let item = self.ents.hang.list[i].item.take();
        self.frame_changed(i);
        if !self.rule("doEntityDrops") || creative { return; }
        if with_frame { self.hang_spawn_item(i, Item::new(kind.name(), 1)); }
        if let Some(it) = item {
            let h = &mut self.ents.hang.list[i];
            if h.rng.next_float() < h.drop { self.hang_spawn_item(i, it.with(1)); }
        }
    }
    /// Entity.kill / discard: gone from the level (and from the comparators' view).
    fn hang_remove(&mut self, i: usize) {
        let h = &mut self.ents.hang.list[i];
        h.removed = true;
        let (p, d, f) = (h.pos, h.dir, h.kind.frame());
        if f { self.frame_sync(p, d); }
    }

    /// Player.attack on a hanging entity (skipAttackInteraction's hurt by the player's attack). True when the target was one.
    pub fn hang_attacked(&mut self, pi: usize, target: i32) -> bool {
        let Some(i) = self.hang_ix(target) else { return false };
        if self.players[pi].dead || self.players[pi].gm == 3 { return true; }
        let creative = self.players[pi].creative();
        let (kind, fixed, full, at, eid) = { let h = &self.ents.hang.list[i]; (h.kind, h.fixed, h.item.is_some(), h.at(), self.players[pi].eid) };
        if kind.frame() {
            if fixed && !creative { return true; }
            if full && !fixed {
                self.hang_drop(i, creative, false);
                self.game_event_by(Ge::BlockChange, at, Some(eid));
                return true;
            }
        }
        // BlockAttachedEntity.hurt: kill, then dropItem(the player)
        self.hang_remove(i);
        self.game_event_by(Ge::EntityDie, at, Some(eid));
        self.hang_drop(i, creative, true);
        true
    }
    /// ItemFrame.interact (Player.interactOn; a painting: PASS). True when the target was a hanging entity.
    pub fn hang_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(i) = self.hang_ix(target) else { return false };
        let h = &self.ents.hang.list[i];
        if !h.kind.frame() || h.fixed { return true; }
        let p = &self.players[pi];
        if p.dead || p.gm == 3 { return true; }
        let (bb, e) = (h.bb(), p.eye());
        let r = if p.creative() { 5.0 } else { 3.0 } + 1.0;
        let dd: f64 = (0..3).map(|k| (bb[k] - e[k]).max(e[k] - bb[k + 3]).max(0.0).powi(2)).sum();
        if !(dd < r * r) { return true; }
        let (creative, eid, at) = (p.creative(), p.eid, h.at());
        if h.item.is_none() {
            let Some(held) = self.players[pi].inv[slot].clone() else { return true };
            self.ents.hang.list[i].item = Some(held.with(1));
            self.frame_changed(i);
            self.game_event_by(Ge::BlockChange, at, Some(eid));
            if !creative { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
            self.sync(pi);
        } else {
            let h = &mut self.ents.hang.list[i];
            h.rot = (h.rot + 1) % 8;
            self.frame_changed(i);
            self.game_event_by(Ge::BlockChange, at, Some(eid));
        }
        true
    }
    /// BlockAttachedEntity.tick of every hanging entity: survives asked when checkInterval++ reaches 100 (discard, then dropItem(null)).
    pub fn tick_hangs(&mut self) {
        for i in 0..self.ents.hang.list.len() {
            let (removed, y) = { let h = &self.ents.hang.list[i]; (h.removed, h.pos[1]) };
            if removed { continue; }
            if y < crate::tile::MINY - 64 { self.hang_remove(i); continue; }  // checkBelowWorld
            let c = { let h = &mut self.ents.hang.list[i]; let c = h.check; h.check += 1; if c == 100 { h.check = 0; } c };
            if c != 100 { continue; }
            if !self.hang_survives(&self.ents.hang.list[i]) { self.hang_remove(i); self.hang_drop(i, false, true); }
        }
        // the armour stands' state leaves with them (mob/armor_stand.rs)
        if !self.ents.hang.stands.is_empty() { let ix = &self.ents.ix; self.ents.hang.stands.retain(|id, _| ix.contains_key(id)); }
    }
    /// Removed hanging entities leave the list once the clients were told.
    fn sweep_hangs(&mut self) { let sent = &self.ents.hang.sent; self.ents.hang.list.retain(|h| !h.removed || sent.contains(&h.id)); }

    /// The saved form (Entity.saveWithoutId, BlockAttachedEntity, ItemFrame / Painting.addAdditionalSaveData).
    pub fn hang_tag(&self, h: &Hang) -> N {
        let (y, x) = h.rot_yx();
        let b = |v: bool| N::Byte(v as i8);
        let mut v: Vec<(&str, N)> = vec![("id", N::Str(format!("minecraft:{}", h.kind.name()))), ("Pos", dl(&h.at())), ("Motion", dl(&[0.0; 3])), ("Rotation", fl(&[y, x])),
            ("FallDistance", N::Float(0.0)), ("Fire", N::Short(h.fire.clamp(-32768, 32767) as i16)), ("Air", N::Short(h.air as i16)), ("OnGround", b(false)),
            ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(h.uuid)), ("TileX", N::Int(h.pos[0])), ("TileY", N::Int(h.pos[1])), ("TileZ", N::Int(h.pos[2]))];
        if h.kind.frame() {
            if let Some(it) = &h.item { v.push(("Item", item_tag(it))); v.push(("ItemRotation", N::Byte(h.rot as i8))); v.push(("ItemDropChance", N::Float(h.drop))); }
            v.extend([("Facing", N::Byte(h.dir as i8)), ("Invisible", b(h.invisible)), ("Fixed", b(h.fixed))]);
        } else {
            v.push(("variant", N::Str(format!("minecraft:{}", VARIANTS[h.variant].0))));
            v.push(("facing", N::Byte(two_d(h.dir) as i8)));
        }
        comp(v)
    }
    /// The hanging entities EntityStorage saves (save_more.rs `more_entity_tags`).
    pub fn hang_tags(&self) -> Vec<((i32, i32), N)> {
        self.ents.hang.list.iter().filter(|h| !h.removed).map(|h| ((h.pos[0] >> 4, h.pos[2] >> 4), self.hang_tag(h))).collect()
    }
    /// EntityType.loadEntityRecursive of a hanging entity's tag, then moveTo `at` when given (SummonCommand): Entity.load (Air, Fire as
    /// getShort: 0 when absent), BlockAttachedEntity's TileX / Y / Z, ItemFrame / Painting.readAdditionalSaveData. None: not one.
    pub fn hang_load(&mut self, t: &N, at: Option<[f64; 3]>) -> Option<i32> {
        let kind = HK::of(t.get("id")?.str())?;
        let int = |k: &str, d: i64| t.get(k).map_or(d, |v| v.int());
        let posl = t.get("Pos").map_or(&[][..], |l| l.list());
        let pf = |i: usize| posl.get(i).map_or(0.0, |v| match v { N::Double(x) => *x, N::Float(x) => *x as f64, x => x.int() as f64 });
        let cell = [pf(0).floor() as i32, pf(1).floor() as i32, pf(2).floor() as i32];
        let tile = [int("TileX", 0) as i32, int("TileY", 0) as i32, int("TileZ", 0) as i32];
        // BlockAttachedEntity.readAdditionalSaveData: the tile within 16 of the block position, else the position stays unset
        let near = (0..3).map(|k| ((tile[k] - cell[k]) as f64).powi(2)).sum::<f64>() < 256.0;
        let mut pos = if near { tile } else { cell };
        let dir = if kind.frame() { (int("Facing", 0).clamp(0, 5)) as usize } else { from_2d(int("facing", 0) as i32) };
        if let Some(a) = at { pos = [a[0].floor() as i32, a[1].floor() as i32, a[2].floor() as i32]; }
        let mut h = self.hang_new(kind, pos, dir);
        h.air = int("Air", 300) as i32; h.fire = int("Fire", 0) as i32;
        h.invisible = kind.frame() && int("Invisible", 0) != 0;
        if kind.frame() {
            let d = self.d.clone();
            h.item = t.get("Item").and_then(|e| Item::from_nbt(&super::saved::to_item_nbt(e), &d)).map(|i| i.with(1));
            if h.item.is_some() {
                h.rot = (int("ItemRotation", 0) as i32).rem_euclid(256) % 8;
                if let Some(x) = t.get("ItemDropChance") { h.drop = match x { N::Float(v) => *v, N::Double(v) => *v as f32, v => v.int() as f32 }; }
            }
            h.fixed = int("Fixed", 0) != 0;
        } else if let Some(v) = t.get("variant").map(|v| v.str().trim_start_matches("minecraft:").to_string()) {
            if let Some(k) = VARIANTS.iter().position(|x| x.0 == v) { h.variant = k; }
        }
        if let Some(u) = t.get("UUID").and_then(|u| match u { N::Ints(v) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None }) { h.uuid = u; }
        let id = h.id;
        self.hang_add(h);
        Some(id)
    }
    /// SummonCommand for a hanging entity (no survives check: it stays until its first check).
    pub fn summon_hang(&mut self, t: &str, pos: [f64; 3], tag: &str) -> Option<String> {
        let kind = HK::of(t)?;
        let mut n = if tag.trim().is_empty() { N::Comp(vec![]) } else { match super::save_ents::snbt(tag) { Some(n) => n, None => return Some("Unable to summon entity".into()) } };
        n.put("id", N::Str(format!("minecraft:{}", kind.name())));
        self.hang_load(&n, Some(pos))?;
        Some(format!("Summoned new {}", match kind { HK::Frame => "Item Frame", HK::Glow => "Glow Item Frame", HK::Painting => "Painting" }))
    }
    /// The dt runner's `interact` / `attack` candidates of a type: (squared distance of the position to `p`, id).
    pub fn hang_near(&self, ty: &str, p: [f64; 3]) -> Vec<(f64, i32)> {
        self.ents.hang.list.iter().filter(|h| !h.removed && h.kind.name() == ty).map(|h| { let a = h.at(); ((0..3).map(|k| (a[k] - p[k]).powi(2)).sum::<f64>(), h.id) }).collect()
    }

    /// The clients' view: ClientboundAddEntityPacket (the block position, data = the 3D facing, the rotation) and the entity data that
    /// differs from the defaults to every player within 10 chunks; the changed data after; the removal.
    pub fn track_hangs(&mut self) {
        if self.ents.hang.list.is_empty() && self.ents.hang.sent.is_empty() { return; }
        for i in 0..self.ents.hang.list.len() {
            let h = self.ents.hang.list[i].clone();
            for v in 0..self.players.len() {
                let p = [h.pos[0] as f64, h.pos[1] as f64, h.pos[2] as f64];
                let w = !h.removed && self.watches(v, if h.kind.frame() { h.at() } else { p }, 10);
                let has = self.players[v].tracking.contains(&h.id);
                if w && !has {
                    let (y, x) = h.rot_yx();
                    self.spawn_object_to(v, h.id, h.kind.name(), p, [0.0; 3], y, x, h.dir as i64);
                    for (n, j) in hang_meta(&h, true) { self.send(v, n, j); }
                    self.ents.hang.sent.insert(h.id);
                } else if !w && has { self.destroy_for(v, h.id); }
                else if w && has && h.dirty { for (n, j) in hang_meta(&h, false) { self.send(v, n, j); } }
            }
            self.ents.hang.list[i].dirty = false;
        }
        let gone: Vec<i32> = self.ents.hang.sent.iter().copied().filter(|id| !self.ents.hang.list.iter().any(|h| h.id == *id && !h.removed)).collect();
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } self.ents.hang.sent.remove(&id); }
        self.sweep_hangs();
    }
}

/// The entity data packets of a hanging entity: the frame's DATA_ITEM (8, as the item entities' `entity_metadata`) and DATA_ROTATION (9),
/// the painting's DATA_PAINTING_VARIANT_ID (8), Entity.DATA_SHARED_FLAGS_ID's invisible bit; `all` = the pairing (non-default values only).
pub fn hang_meta(h: &Hang, all: bool) -> Vec<(&'static str, J)> {
    let mut out = vec![];
    let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
    let mut meta = vec![];
    if h.invisible && all { meta.push(e(0, "byte", J::n(32.0))); }
    if h.kind.frame() {
        if !all || h.item.is_some() { out.push(("entity_metadata", J::o(vec![("entityId", J::n(h.id)), ("item", h.item.as_ref().map_or(J::Null, |i| i.json()))]))); }
        if !all || h.rot != 0 { meta.push(e(9, "int", J::n(h.rot as f64))); }
    } else if !all || h.variant != default_variant() {
        let (n, w, ht) = VARIANTS[h.variant];
        meta.push(e(8, "painting_variant", J::o(vec![("width", J::n(w)), ("height", J::n(ht)), ("assetId", J::st(&format!("minecraft:{}", n)))])));
    }
    if !meta.is_empty() { out.push(("mob_meta", J::o(vec![("entityId", J::n(h.id)), ("metadata", J::Arr(meta))]))); }
    out
}

#[cfg(test)]
#[path = "hang_tests.rs"]
mod tests;
