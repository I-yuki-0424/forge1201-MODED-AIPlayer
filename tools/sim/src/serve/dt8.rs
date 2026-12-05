//! Unit DT8: fixes found by catalogue 2 of the differential test (entities and player actions, docs/proposed/fabric-engine/unit-DT8.md).

/// WorldCoordinate.parseDouble(reader, centerCorrect = true) for x and z of a Vec3Argument (SummonCommand): an absolute number written
/// without a '.' is the block's centre (+0.5); relative and local coordinates are not corrected.
pub fn coord_centered(tok: &str, base: f64) -> Option<f64> {
    let v = super::world::coord(tok, base)?;
    Some(if tok.starts_with('~') || tok.starts_with('^') || tok.contains('.') { v } else { v + 0.5 })
}

use super::items::Item;
use super::place::{dir_of_yrot, DIRS};
use super::Server;

/// WeatheringCopper.getPrevious by name: exposed -> plain, weathered -> exposed, oxidized -> weathered (unwaxed blocks only).
pub fn copper_previous(n: &str) -> Option<String> {
    if let Some(r) = n.strip_prefix("exposed_") { return Some(if r == "copper" { "copper_block".into() } else { r.to_string() }); }
    if let Some(r) = n.strip_prefix("weathered_") { return Some(format!("exposed_{}", r)); }
    n.strip_prefix("oxidized_").map(|r| format!("weathered_{}", r))
}
/// HoneycombItem.WAXABLES by name: the copper family (blocks, cut, slabs, stairs, chiseled, doors, trapdoors, grates, bulbs).
pub fn copper_waxed(n: &str) -> Option<String> {
    let base = ["copper_block", "copper", "cut_copper", "cut_copper_slab", "cut_copper_stairs", "chiseled_copper", "copper_door", "copper_trapdoor", "copper_grate", "copper_bulb"];
    let r = ["exposed_", "weathered_", "oxidized_"].iter().find_map(|p| n.strip_prefix(p)).unwrap_or(n);
    (base.contains(&r) && (r != "copper" || n != "copper")).then(|| format!("waxed_{}", n))
}

/// SummonCommand.createEntity -> EntityType.loadEntityRecursive -> Entity.load of the command's tag (only `id`): the families'
/// readAdditionalSaveData run on an empty tag before finalizeSpawn, so what they read takes its absent value (Bat BatFlags 0: not
/// resting; Allay CanDuplicate false; Dolphin Moistness 0; Slime Size 0 + 1 ...). Entity / LivingEntity / Mob's own keys stay as the
/// constructor left them (unit DT8).
pub fn summon_load(srv: &mut Server, m: &mut super::mob::Mob) {
    use super::mob as mb;
    let t = crate::nbt::N::Comp(vec![]);
    if mb::cave::mine(m.kind) { srv.cave_read(m, &t); }
    if mb::water::mine(m.kind) { srv.water_read(m, &t); }
    if mb::nether::mine(m.kind) { srv.neth_read(m, &t); }
    if mb::pet::mine(m.kind) { srv.pet_read(m, &t); }
    if mb::amphib::mine(m.kind) { srv.amph_read(m, &t); }
    if m.kind == mb::Kind::Shulker { srv.shulker_read(m, &t); }
    if mb::boss::mine(m.kind) { srv.boss_read(m, &t); }
    if m.kind.animal() { srv.read_family(m, &t); }
    if m.ill.is_some() { srv.read_illager(m, &t); }
}
/// The kinds whose checkFallDamage does nothing (FlyingMob: ghast, phantom; Bat, Bee, Parrot, Allay): no fall distance, no fallOn.
pub fn no_fall_check(k: super::mob::Kind) -> bool {
    use super::mob::Kind as K;
    matches!(k, K::Ghast | K::Phantom | K::Bat | K::Bee | K::Parrot | K::Allay)
}
/// The constructors that call setCanPickUpLoot(true): Fox, Dolphin, Pillager, Villager, AbstractPiglin (Panda's own, for adults, in panda.rs).
pub fn ctor_can_pick_up(k: super::mob::Kind) -> bool {
    use super::mob::Kind as K;
    matches!(k, K::Fox | K::Dolphin | K::Pillager | K::Villager | K::Piglin | K::PiglinBrute)
}

impl Server {
    /// The state of block `name` with the properties of the state at `c` that it shares (Block.withPropertiesOf).
    fn with_props_of(&self, c: [i32; 3], name: &str) -> Option<u16> {
        let b = self.s.blk(c[0], c[1], c[2])?;
        if self.d.props_of.contains_key(name) { return self.d.state_of(name, &self.d.props_of_state(b)); }
        let st = self.d.bid(name);
        (self.d.block(st).name == name).then_some(st)
    }
    fn dt8_wear(&mut self, pi: usize, slot: usize) {
        if self.players[pi].creative() { return; }
        let held = self.players[pi].held;
        if slot == 36 + held { self.wear(pi, 1); } else if let Some(x) = self.players[pi].inv[slot].as_mut() { x.c.damage += 1; }
    }
    /// Block.popResourceFromFace: an item pushed out of the clicked face (level.random), pickup delay 10.
    pub(super) fn pop_from_face(&mut self, c: [i32; 3], face: usize, item: &str, n: u32) {
        let st = DIRS[face].1;
        let (d, e) = (0.25 / 2.0, 0.25 / 2.0);
        let r = &mut self.s.rt.random;
        let mut nd = |lo: f64, hi: f64| lo + r.next_double() * (hi - lo);
        let x = c[0] as f64 + 0.5 + if st[0] == 0 { nd(-0.25, 0.25) } else { st[0] as f64 * (0.5 + d) };
        let y = c[1] as f64 + 0.5 + if st[1] == 0 { nd(-0.25, 0.25) } else { st[1] as f64 * (0.5 + e) } - e;
        let z = c[2] as f64 + 0.5 + if st[2] == 0 { nd(-0.25, 0.25) } else { st[2] as f64 * (0.5 + d) };
        let l = if st[0] == 0 { nd(-0.1, 0.1) } else { st[0] as f64 * 0.1 };
        let m = if st[1] == 0 { nd(0.0, 0.1) } else { st[1] as f64 * 0.1 + 0.1 };
        let k = if st[2] == 0 { nd(-0.1, 0.1) } else { st[2] as f64 * 0.1 };
        crate::fluid::spawn(&mut self.s, item, n, [x, y, z], [l, m, k], 10);
    }
    /// Creeper.mobInteract: a creeper igniter (flint and steel, fire charge) plays the sound (the creeper's random), ignites it, and is worn
    /// or used. True when the click was taken.
    pub(super) fn dt8_mob_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(id) = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()) else { return false };
        if !matches!(id.as_str(), "flint_and_steel" | "fire_charge") { return false; }
        let Some(m) = self.ents.get_mut(target) else { return false };
        if m.kind != super::mob::Kind::Creeper || m.dead { return false; }
        let _ = m.rng.next_float();
        if !m.own.ignited { m.own.ignited = true; m.dirty.own = true; }
        if !self.players[pi].creative() {
            if id == "fire_charge" { if let Some(x) = &mut self.players[pi].inv[slot] { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } } else { self.dt8_wear(pi, slot); }
        }
        true
    }
    /// SnowballItem.use (unit DT8): the throw sound's pitch from level.random, new Snowball(level, player) at the eyes - 0.1,
    /// shootFromRotation(player, xRot, yRot, 0, 1.5, 1.0) (the player's own motion taken as still), one used. True when it was a snowball.
    pub(super) fn dt8_use_item(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        use crate::jrand::{mth_cos, mth_sin};
        use super::mob::DEG;
        if it.id != "snowball" { return false; }
        let _ = self.s.rt.random.next_float();
        let p = &self.players[pi];
        // Entity.getEyeY: the float eye height 1.62F
        let (eye, yaw, pitch, eid, creative) = ([p.pos[0], p.pos[1] + 1.62f32 as f64, p.pos[2]], p.yaw as f32, p.pitch as f32, p.eid, p.creative());
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let f = -mth_sin(yaw * DEG) * mth_cos(pitch * DEG);
        let g = -mth_sin(pitch * DEG);
        let h = mth_cos(yaw * DEG) * mth_cos(pitch * DEG);
        let (vel, y, x) = super::mob::thrown::shoot(&mut rng, [f as f64, g as f64, h as f64], 1.5, 1.0);
        let pos = [eye[0], eye[1] - 0.1f32 as f64, eye[2]];
        self.ents.ill.snowballs.push(super::mob::illager::spell::Snowball { id, pos, vel, yaw: y, pitch: x, owner: Some(eid), left_owner: false, removed: false, rng });
        self.ents.order.push(super::mob::Ent::Thrown(id));
        if !creative { if let Some(s) = self.players[pi].inv[slot].as_mut() { s.n -= 1; if s.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// Unit DT8: AxeItem.useOn (strip, scrape, wax off), ShovelItem.useOn (paths, dousing a campfire), HoneycombItem.useOn, HoeItem's rooted
    /// dirt, CauldronInteraction (buckets and bottles), PumpkinBlock.useItemOn with shears. True when the click was consumed.
    pub(super) fn dt8_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, it: &Item) -> bool {
        let name = self.name_at(c);
        let id = it.id.trim_start_matches("minecraft:");
        let set = |s: &mut Server, st: u16| { crate::redstone::level_set(&mut s.s, c, st, 11); };
        if id.ends_with("_axe") {
            // AxeItem.evaluateNewBlockState: STRIPPABLES (the axis kept), WeatheringCopper.getPrevious, WAX_OFF_BY_BLOCK (properties kept)
            let strip = format!("stripped_{}", name);
            let to = if !name.starts_with("stripped_") && (name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae") || name == "bamboo_block")
                && self.d.props_of.contains_key(&strip) {
                let ax = self.prop(c, "axis");
                self.d.state_of(&strip, &[("axis".into(), ax)])
            } else if let Some(p) = copper_previous(&name) { self.with_props_of(c, &p) }
            else if let Some(p) = name.strip_prefix("waxed_") { self.with_props_of(c, p) } else { None };
            let Some(st) = to else { return false };
            set(self, st); self.dt8_wear(pi, slot); return true;
        }
        if id == "honeycomb" {
            let Some(st) = copper_waxed(&name).and_then(|w| self.with_props_of(c, &w)) else { return false };
            if !self.players[pi].creative() { if let Some(x) = &mut self.players[pi].inv[slot] { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
            set(self, st); return true;
        }
        if id.ends_with("_shovel") {
            if face == 0 { return false; }
            let flat = matches!(name.as_str(), "grass_block" | "dirt" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt");
            let up = self.name_at([c[0], c[1] + 1, c[2]]);
            let st = if flat && matches!(up.as_str(), "air" | "cave_air" | "void_air") { self.d.bid("dirt_path") }
                else if name.ends_with("campfire") && self.prop(c, "lit") == "true" { let mut p = self.d.props_of_state(self.s.blk(c[0], c[1], c[2]).unwrap_or(0)); for e in p.iter_mut() { if e.0 == "lit" { e.1 = "false".into(); } } match self.d.state_of(&name, &p) { Some(s) => s, None => return false } }
                else { return false };
            set(self, st); self.dt8_wear(pi, slot); return true;
        }
        if id.ends_with("_hoe") && name == "rooted_dirt" {
            // HoeItem.changeIntoStateAndDropItem(DIRT, HANGING_ROOTS): no air check
            let st = self.d.bid("dirt"); set(self, st);
            self.pop_from_face(c, face, "hanging_roots", 1); self.dt8_wear(pi, slot); return true;
        }
        if id == "shears" && name == "pumpkin" {
            // PumpkinBlock.useItemOn: the clicked face, or the player's facing's opposite on a top or bottom face
            let d2 = if face <= 1 { match dir_of_yrot(self.players[pi].yaw as f64) { "south" => 2, "north" => 3, "west" => 5, _ => 4 } } else { face };
            let Some(st) = self.d.state_of("carved_pumpkin", &[("facing".into(), DIRS[d2].0.into())]) else { return false };
            set(self, st);
            let n = DIRS[d2].1;
            let pos = [c[0] as f64 + 0.5 + n[0] as f64 * 0.65, c[1] as f64 + 0.1, c[2] as f64 + 0.5 + n[2] as f64 * 0.65];
            // new ItemEntity(level, x, y, z, stack): the constructor's motion draws, then setDeltaMovement's two
            let _ = crate::fluid::item_ctor_motion(&mut self.s.rt.random);
            let r = &mut self.s.rt.random;
            let vx = 0.05 * n[0] as f64 + r.next_double() * 0.02;
            let vz = 0.05 * n[2] as f64 + r.next_double() * 0.02;
            crate::fluid::spawn(&mut self.s, "pumpkin_seeds", 4, pos, [vx, 0.05, vz], 0);
            self.dt8_wear(pi, slot); return true;
        }
        // FlowerPotBlock.useItemOn: an empty pot takes a plant that has a potted block (flags 3)
        if name == "flower_pot" {
            let potted = format!("potted_{}", id);
            let st = self.d.bid(&potted);
            if self.d.block(st).name != potted { return false; }
            crate::redstone::level_set(&mut self.s, c, st, 3);
            if !self.players[pi].creative() { if let Some(x) = &mut self.players[pi].inv[slot] { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
            return true;
        }
        // CauldronInteraction: EMPTY (water / lava bucket), WATER (bucket, bottle, water bucket)
        let level = self.prop(c, "level").parse::<i32>().unwrap_or(0);
        let to = match (name.as_str(), id) {
            ("cauldron", "water_bucket") | ("water_cauldron", "water_bucket") => self.d.state_of("water_cauldron", &[("level".into(), "3".into())]),
            ("cauldron", "lava_bucket") => Some(self.d.bid("lava_cauldron")),
            ("cauldron", "powder_snow_bucket") => self.d.state_of("powder_snow_cauldron", &[("level".into(), "3".into())]),
            ("water_cauldron", "bucket") if level == 3 => Some(self.d.bid("cauldron")),
            ("lava_cauldron", "bucket") => Some(self.d.bid("cauldron")),
            // LayeredCauldronBlock.lowerFillLevel
            ("water_cauldron", "glass_bottle") => if level <= 1 { Some(self.d.bid("cauldron")) } else { self.d.state_of("water_cauldron", &[("level".into(), (level - 1).to_string())]) },
            _ => None,
        };
        let Some(st) = to else { return false };
        set(self, st);
        if !self.players[pi].creative() {
            let back = match id { "water_bucket" | "lava_bucket" | "powder_snow_bucket" => Some("bucket"), "bucket" => Some(if name == "lava_cauldron" { "lava_bucket" } else { "water_bucket" }), "glass_bottle" => Some("potion"), _ => None };
            if let Some(b) = back { if let Some(x) = &mut self.players[pi].inv[slot] { if x.n <= 1 { *x = Item::new(b, 1); } else { x.n -= 1; } } }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dte_summon_centres_whole_block_coordinates() {
        assert_eq!(coord_centered("4", 0.0), Some(4.5)); assert_eq!(coord_centered("-3", 0.0), Some(-2.5));
        assert_eq!(coord_centered("4.0", 0.0), Some(4.0)); assert_eq!(coord_centered("~1", 2.0), Some(3.0));
    }
    #[test]
    fn dte_flying_kinds_keep_no_fall_distance_and_constructors_pick_up_loot() {
        use super::super::mob::Kind;
        assert!(no_fall_check(Kind::Bat) && no_fall_check(Kind::Ghast) && !no_fall_check(Kind::Chicken) && !no_fall_check(Kind::Blaze));
        assert!(ctor_can_pick_up(Kind::Fox) && ctor_can_pick_up(Kind::Pillager) && !ctor_can_pick_up(Kind::Cow));
    }
    #[test]
    fn dte_copper_names_follow_weathering_and_wax_maps() {
        assert_eq!(copper_previous("exposed_copper").as_deref(), Some("copper_block")); assert_eq!(copper_previous("oxidized_cut_copper").as_deref(), Some("weathered_cut_copper"));
        assert_eq!(copper_previous("copper_block"), None); assert_eq!(copper_waxed("copper_block").as_deref(), Some("waxed_copper_block"));
        assert_eq!(copper_waxed("weathered_copper_bulb").as_deref(), Some("waxed_weathered_copper_bulb")); assert_eq!(copper_waxed("copper_ore"), None); assert_eq!(copper_waxed("waxed_copper_block"), None);
    }
}
