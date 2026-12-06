//! Breeding, feeding and the farm animals' own interactions as vanilla 1.21.1 runs them (unit U2, docs/proposed/fabric-engine/unit-U2.md):
//!   AgeableMob:    setAge (the baby flag and the dimensions at the boundary), ageUp with forcedAge, getSpeedUpSecondsWhenFeeding, the baby's
//!                  dimensions (getAgeScale).
//!   Animal:        mobInteract (food: in love at age 0, a baby grows), setInLove (600, the love cause, entity event 18), canMate,
//!                  spawnChildFromBreeding / finalizeSpawnChildFromBreeding (both parents age 6000, love reset, event 18, the experience
//!                  orb's draw), actuallyHurt's resetLove, the food tags (ItemTags.*_FOOD).
//!   BreedGoal:     getFreePartner (getNearbyEntities over the box inflated by 8, non-combat 8 ignoring sight, the partner class), canUse,
//!                  canContinueToUse (60 ticks, the partner not panicking), tick (look, move, adjustedTickDelay(60), closer than 3).
//!   Cow:           a bucket milks (ItemUtils.createFilledResult). MilkBucketItem: drunk in 32 ticks, removeAllEffects, the bucket back.
//!   Sheep:         shears (shear: 1-3 wool with the sheep's own random motion, the shears worn), DyeItem.interactLivingEntity, the lamb's
//!                  colour from the two-dye crafting recipes (getOffspringColor) or a parent's (Level.random.nextBoolean).
//!   Pig:           Saddleable (SaddleItem.interactLivingEntity), riding (getControllingPassenger with a carrot on a stick, tickRidden,
//!                  getRiddenInput (0, 0, 1), getRiddenSpeed with ItemBasedSteering's boostFactor), FoodOnAStickItem.use (boost:
//!                  140 + nextInt(841) ticks, 7 damage, a fishing rod when it breaks), the dismount cells (getDismountLocationForPassenger),
//!                  dropEquipment's saddle. Pig.thunderHit (a zombified piglin) needs lightning: // UNIT nether.
//!   LivingEntity:  travelRidden on the server (the rider's client moves the vehicle: tickRidden, then the motion zeroed and the blocks inside
//!                  checked) and ServerGamePacketListenerImpl.handleMoveVehicle for a living vehicle.
use super::super::items::Item;
use super::goals::{reduced, set_look_at};
use super::{bb_of, collides, Kind, Mob, Server};
use crate::json::J;

/// ItemTags.*_FOOD of the animals of this unit (Animal.isFood).
pub fn is_food(k: Kind, id: &str) -> bool {
    match k {
        Kind::Cow | Kind::Sheep => id == "wheat",
        Kind::Pig => matches!(id, "carrot" | "potato" | "beetroot"),
        Kind::Chicken => matches!(id, "wheat_seeds" | "melon_seeds" | "pumpkin_seeds" | "beetroot_seeds" | "torchflower_seeds" | "pitcher_pod"),
        Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse => matches!(id, "wheat" | "sugar" | "hay_block" | "apple" | "golden_carrot" | "golden_apple" | "enchanted_golden_apple"),
        Kind::Llama | Kind::TraderLlama => matches!(id, "wheat" | "hay_block"),
        Kind::Camel => id == "cactus",
        // Hoglin (HOGLIN_FOOD) and Strider (STRIDER_FOOD): unit U5
        Kind::Hoglin => id == "crimson_fungus",
        Kind::Strider => id == "warped_fungus",
        k if super::pet::mine(k) => super::pet::is_food(k, id),
        // Turtle, Axolotl, Frog: unit U8 (mob/amphib/)
        k => super::amphib::is_food(k, id).unwrap_or(false),
    }
}
/// AgeableMob.getSpeedUpSecondsWhenFeeding.
pub fn speed_up_seconds(i: i32) -> i32 { ((i / 20) as f32 * 0.1f32) as i32 }
/// LivingEntity.getAgeScale of a baby (Camel 0.45) applied to the type's dimensions (EntityDimensions.scale: width, height and eyes).
pub fn scale_baby(m: &mut Mob) {
    let f = if m.kind == Kind::Camel { 0.45 } else if m.kind == Kind::Turtle { 0.3 } else if m.kind == Kind::Armadillo { 0.6 } else { 0.5 };
    let (w, h, eye) = m.kind.dims();
    m.w = w * f; m.h = h * f; m.eye = eye * f;
}
/// The partner class of BreedGoal (getNearbyEntities by class: subclasses count): AbstractHorse for the horses, Llama (and TraderLlama)
/// for the llama, the type's own class otherwise.
fn partner_class(me: Kind, other: Kind) -> bool {
    use Kind::*;
    match me {
        Horse | Donkey | Mule | SkeletonHorse | ZombieHorse | Camel => matches!(other, Horse | Donkey | Mule | SkeletonHorse | ZombieHorse | Camel | Llama | TraderLlama),
        Llama => matches!(other, Llama | TraderLlama),
        k => other == k,
    }
}
/// The two-dye shapeless crafting recipes of 1.21.1 (data/minecraft/recipe/*_dye_from_*): the colour two sheep's dyes make, if any.
pub fn mix_dyes(a: u8, b: u8) -> Option<u8> {
    // DyeColor ids: 0 white, 1 orange, 2 magenta, 3 light blue, 4 yellow, 5 lime, 6 pink, 7 gray, 8 light gray, 9 cyan, 10 purple, 11 blue,
    // 12 brown, 13 green, 14 red, 15 black
    const R: [(u8, u8, u8); 9] = [(14, 4, 1), (10, 6, 2), (11, 0, 3), (13, 0, 5), (14, 0, 6), (15, 0, 7), (7, 0, 8), (11, 13, 9), (11, 14, 10)];
    R.iter().find(|r| (r.0 == a && r.1 == b) || (r.0 == b && r.1 == a)).map(|r| r.2)
}
pub const DYES: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];

impl Server {
    // ---- AgeableMob ----
    /// AgeableMob.setAge: crossing 0 changes DATA_BABY_ID and the dimensions (ageBoundaryReached; a boat too small is not modelled).
    pub fn set_age(&mut self, m: &mut Mob, i: i32) {
        let j = m.own.age;
        m.own.age = i;
        if (j < 0 && i >= 0) || (j >= 0 && i < 0) { self.set_baby(m, i < 0); self.amph_age_boundary(m); }
    }
    /// AgeableMob.ageUp(seconds, forced).
    pub fn age_up(&mut self, m: &mut Mob, i: i32, forced: bool) {
        let k = m.own.age;
        let mut j = k + i * 20;
        if j > 0 { j = 0; }
        let l = j - k;
        self.set_age(m, j);
        if forced { m.own.forced_age += l; }
        if m.own.age == 0 { let f = m.own.forced_age; self.set_age(m, f); }
    }
    // ---- Animal ----
    /// Animal.setInLove(player): 600 ticks, the love cause, entity event 18 (the hearts).
    pub fn set_in_love(&mut self, m: &mut Mob, player: Option<i32>) {
        m.own.in_love = 600;
        if player.is_some() { m.own.love_cause = player; }
        self.ents.ev.push(super::track::Ev::Status(m.id, 18));
    }
    /// Animal.actuallyHurt: resetLove first (Camel stands up at once).
    pub(super) fn animal_actually_hurt(&mut self, m: &mut Mob) {
        m.own.in_love = 0;
        if m.kind == Kind::Camel { self.camel_stand_up_instantly(m); }
    }
    /// Animal.canMate and the kinds' overrides.
    pub fn can_mate(&self, m: &Mob, o: &Mob) -> bool {
        if o.id == m.id { return false; }
        if m.hb.is_some() { return super::horse::can_mate(self, m, o); }
        if super::pet::mine(m.kind) { return self.pet_can_mate(m, o); }
        o.kind == m.kind && m.own.in_love > 0 && o.own.in_love > 0
    }
    /// PathfinderMob.isPanicking of a goal mob: its PanicGoal is running.
    pub fn is_panicking(&self, m: &Mob) -> bool {
        if let Some(b) = m.brain.as_ref() { return b.has(super::brain::Mem::IsPanicking); }
        m.goals.list.iter().any(|w| w.running && matches!(w.g, super::goals::G::Panic { .. }))
    }
    /// ItemStack.consume(1, player): nothing in creative.
    pub(super) fn consume_hand(&mut self, pi: usize, slot: usize, n: u32) {
        if self.players[pi].creative() { return; }
        if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n = it.n.saturating_sub(n); if it.n == 0 { self.players[pi].inv[slot] = None; } }
    }
    /// ItemStack.hurtAndBreak on a hand slot (creative: none; Unbreaking is not drawn here).
    fn hurt_hand(&mut self, pi: usize, slot: usize, n: u32) -> bool {
        if self.players[pi].creative() { return false; }
        let max = self.players[pi].inv[slot].as_ref().map_or(0, |i| self.d.max_damage(&i.id));
        let Some(it) = self.players[pi].inv[slot].as_mut() else { return false };
        if max == 0 || it.c.unbreakable { return false; }
        it.c.damage += n;
        if it.c.damage >= max { self.players[pi].inv[slot] = None; return true; }
        false
    }
    /// Player.interactOn -> Mob.interact -> the animal's mobInteract, then ItemStack.interactLivingEntity when that passed. `slot` is the
    /// hand's inventory slot. Leads, name tags and spawn eggs (checkAndHandleImportantInteractions) are not modelled.
    pub fn animal_interact(&mut self, pi: usize, target: i32, slot: usize) {
        let Some(&i) = self.ents.ix.get(&target) else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        if m.alive() {
            let used = self.mob_interact(pi, &mut m, slot);
            if !used { self.item_interact_living(pi, &mut m, slot); }
        }
        self.ents.mobs[i] = Some(m);
        self.sync(pi);
    }
    /// The kind's mobInteract: true when it consumed the action.
    fn mob_interact(&mut self, pi: usize, m: &mut Mob, slot: usize) -> bool {
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        match m.kind {
            k if k.family() == super::Fam::Horse => return self.horse_interact(pi, m, slot, &held),
            Kind::Strider => return self.strider_interact(pi, m, slot, &held),
            // Hoglin.mobInteract: a consumed action makes it persistent
            Kind::Hoglin => { let r = self.animal_mob_interact(pi, m, slot, &held); if r { m.persistent = true; } return r; }
            // SnowGolem.mobInteract (mob/illager/snow.rs)
            Kind::SnowGolem if held == "shears" && super::illager::snow::ready_for_shearing(m) => { self.snow_golem_shear(m); self.mech_sheared(pi, m.pos); self.hurt_hand(pi, slot, 1); return true; }
            Kind::Cow if held == "bucket" && !m.baby => { self.fill_hand(pi, slot, "milk_bucket"); return true; }
            Kind::Sheep if held == "shears" => {
                if m.alive() && !m.own.sheared && !m.baby { self.shear(m); self.mech_sheared(pi, m.pos); self.hurt_hand(pi, slot, 1); }
                return true;
            }
            Kind::Pig => {
                let food = is_food(m.kind, &held);
                let eid = self.players[pi].eid;
                if !food && m.own.saddle && self.passengers_of(m.id).is_empty() && !self.players[pi].sneak {
                    self.start_riding(eid, m.id, false);
                    return true;
                }
                if self.animal_mob_interact(pi, m, slot, &held) { return true; }
                if held == "saddle" { return self.saddle_interact(pi, m, slot); }
                return false;
            }
            _ => {}
        }
        self.animal_mob_interact(pi, m, slot, &held)
    }
    /// Animal.mobInteract.
    pub(super) fn animal_mob_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if !is_food(m.kind, held) { return false; }
        let i = m.own.age;
        if i == 0 && m.own.in_love <= 0 && super::amphib::can_fall_in_love(m) && super::pet::can_fall_in_love(m) {
            self.amph_use_item(pi, m.kind, slot);
            let eid = self.players[pi].eid;
            self.set_in_love(m, Some(eid));
            return true;
        }
        if m.baby {
            self.amph_use_item(pi, m.kind, slot);
            self.age_up(m, speed_up_seconds(-i), true);
            return true;
        }
        false
    }
    /// ItemStack.interactLivingEntity after a passed mobInteract: SaddleItem (Pig), DyeItem (Sheep).
    fn item_interact_living(&mut self, pi: usize, m: &mut Mob, slot: usize) -> bool {
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        if held == "saddle" && m.kind == Kind::Pig { return self.saddle_interact(pi, m, slot); }
        if let Some(c) = held.strip_suffix("_dye").and_then(|c| DYES.iter().position(|d| *d == c)) {
            // DyeItem: an unsheared sheep of another colour; shrink(1) even in creative (Player.interactOn gives the copy back there)
            if m.kind == Kind::Sheep && m.alive() && !m.own.sheared && m.own.color != c as u8 {
                m.own.color = c as u8; m.dirty.own = true;
                self.consume_hand(pi, slot, 1);
                return true;
            }
        }
        false
    }
    /// SaddleItem.interactLivingEntity: a living, unsaddled, saddleable animal takes one saddle (itemStack.split(1): creative too, but
    /// Player.interactOn gives the copy back there).
    pub(super) fn saddle_interact(&mut self, pi: usize, m: &mut Mob, slot: usize) -> bool {
        if m.kind == Kind::Pig {
            if !m.alive() || m.own.saddle || m.baby { return false; }
            m.own.saddle = true; m.dirty.own = true;
            self.consume_hand(pi, slot, 1);
            return true;
        }
        if m.hb.is_some() && m.alive() && !super::horse::saddled(m) && super::horse::saddleable(m) {
            if let Some(h) = m.hb.as_mut() { h.inv[0] = Some(Item::new("saddle", 1)); }
            super::horse::sync_saddle(m);
            self.consume_hand(pi, slot, 1);
            return true;
        }
        false
    }
    /// ItemUtils.createFilledResult(hand, player, filled) with limitCreativeStackSize: creative keeps the hand and adds one filled item when
    /// the inventory has none; survival uses one and the filled item replaces it or goes to the pack (thrown when full).
    pub(super) fn fill_hand(&mut self, pi: usize, slot: usize, filled: &str) {
        let d = self.d.clone();
        if self.players[pi].creative() {
            if !self.players[pi].inv.iter().any(|s| s.as_ref().map_or(false, |x| x.id == filled)) { if let Some(l) = self.players[pi].add(Item::new(filled, 1), &d) { self.throw(pi, l); } }
            return;
        }
        let Some(it) = self.players[pi].inv[slot].clone() else { return };
        if it.n <= 1 { self.players[pi].inv[slot] = Some(Item::new(filled, 1)); return; }
        self.players[pi].inv[slot] = Some(it.with(it.n - 1));
        if let Some(l) = self.players[pi].add(Item::new(filled, 1), &d) { self.throw(pi, l); }
    }
    /// Sheep.shear: 1 + nextInt(3) wool of its colour, each at the feet + 1 with the item's level-random motion plus the sheep's own push.
    pub fn shear(&mut self, m: &mut Mob) {
        m.own.sheared = true; m.dirty.own = true;
        let n = 1 + m.rng.next_int_b(3);
        let wool = format!("{}_wool", DYES[(m.own.color & 15) as usize]);
        for _ in 0..n {
            let r = &mut self.s.rt.random;
            let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
            let id = crate::fluid::spawn(&mut self.s, &wool, 1, [m.pos[0], m.pos[1] + 1.0, m.pos[2]], vel, 10);
            self.ent_items.insert(id, Item::new(&wool, 1));
            let dx = ((m.rng.next_float() - m.rng.next_float()) * 0.1f32) as f64;
            let dy = (m.rng.next_float() * 0.05f32) as f64;
            let dz = ((m.rng.next_float() - m.rng.next_float()) * 0.1f32) as f64;
            if let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) { e.vel = [e.vel[0] + dx, e.vel[1] + dy, e.vel[2] + dz]; }
        }
    }
    /// LivingEntity.dropEquipment of the kinds: Pig's saddle, AbstractHorse's inventory and AbstractChestedHorse's chest.
    pub(super) fn fam_drop_equipment(&mut self, m: &mut Mob) {
        if m.kind == Kind::Pig && m.own.saddle { self.spawn_at(m, "saddle", 1, 0.0); }
        if m.hb.is_some() { self.horse_drop_equipment(m); }
    }

    // ---- BreedGoal ----
    /// BreedGoal.getFreePartner: the closest mate that is not panicking among the partner class in the box inflated by 8.
    fn free_partner(&mut self, m: &mut Mob) -> Option<i32> {
        let b = m.bb();
        let q = [b[0] - 8.0, b[1] - 8.0, b[2] - 8.0, b[3] + 8.0, b[4] + 8.0, b[5] + 8.0];
        let c = super::goals::Cond { los: false, ..super::goals::Cond::non_combat(8.0) };
        let mut best: Option<(f64, i32)> = None;
        for l in self.entities_in(q, Some(m.id)) {
            let Some(k) = l.kind else { continue };
            if !partner_class(m.kind, k) || !self.cond_test(m, &c, &l) { continue; }
            let Some(o) = self.ents.get(l.id) else { continue };
            if !self.can_mate(m, o) || self.is_panicking(o) { continue; }
            let d = super::dist2(m.pos, l.pos);
            if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
        }
        best.map(|b| b.1)
    }
    pub(super) fn animal_in_love(&self, m: &Mob) -> bool { m.own.in_love > 0 }
}
/// BreedGoal.canUse.
pub fn breed_can_use(srv: &mut Server, m: &mut Mob, partner: &mut Option<i32>) -> bool {
    if !srv.animal_in_love(m) { return false; }
    *partner = srv.free_partner(m);
    partner.is_some()
}
/// BreedGoal.canContinueToUse.
pub fn breed_continue(srv: &mut Server, _m: &mut Mob, partner: Option<i32>, love: i32) -> bool {
    let Some(o) = partner.and_then(|p| srv.ents.get(p)) else { return false };
    o.alive() && o.own.in_love > 0 && love < 60 && !srv.is_panicking(o)
}
/// BreedGoal.tick: look at the partner (10, the max head x rotation 40), path to it, and breed after adjustedTickDelay(60) when closer than 3.
pub fn breed_tick(srv: &mut Server, m: &mut Mob, speed: f64, partner: &mut Option<i32>, love: &mut i32) {
    let Some(l) = partner.and_then(|p| srv.liv(p)) else { return };
    set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 40.0);
    srv.move_to_entity(m, &l, speed);
    *love += 1;
    if *love >= reduced(60) && super::dist2(m.pos, l.pos) < 9.0 { srv.spawn_child_from_breeding(m, l.id); }
}

impl Server {
    /// Animal.spawnChildFromBreeding: the kind's getBreedOffspring, setBaby(true), moveTo the parent (yaw and pitch 0), then
    /// finalizeSpawnChildFromBreeding and addFreshEntityWithPassengers.
    pub fn spawn_child_from_breeding(&mut self, m: &mut Mob, partner: i32) {
        let Some(&pi) = self.ents.ix.get(&partner) else { return };
        let Some(mut o) = self.ents.mobs[pi].take() else { return };
        // TurtleBreedGoal.breed, Frog.spawnChildFromBreeding (mob/amphib/)
        if self.amph_breed(m, &mut o) { self.ents.mobs[pi] = Some(o); return; }
        // Sniffer.spawnChildFromBreeding: an egg item (mob/pet/sniffer.rs)
        if m.kind == Kind::Sniffer { self.sniffer_breed(m, &mut o); self.ents.mobs[pi] = Some(o); return; }
        let child = self.breed_offspring(m, &mut o);
        if let Some(mut c) = child {
            self.set_age(&mut c, -24000);
            c.pos = m.pos; c.old = m.pos; c.yaw = 0.0; c.yaw_o = 0.0; c.pitch = 0.0; c.head = 0.0; c.body = 0.0; c.body_ctl.1 = 0.0;
            // finalizeSpawnChildFromBreeding: the stats of the love cause, both parents 6000 and out of love, event 18, the orb
            self.set_age(m, 6000); self.set_age(&mut o, 6000);
            m.own.in_love = 0; o.own.in_love = 0;
            self.ents.ev.push(super::track::Ev::Status(m.id, 18));
            if self.rule("doMobLoot") { let xp = m.rng.next_int_b(7) + 1; self.add_orb(m.pos, xp); }   // new ExperienceOrb at the parent (unit DT12)
            self.add_mob(c);
        }
        self.ents.mobs[pi] = Some(o);
    }
    /// AgeableMob.getBreedOffspring of each kind (EntityType.create: the constructor's goals and draws, no finalizeSpawn).
    fn breed_offspring(&mut self, m: &mut Mob, o: &mut Mob) -> Option<Mob> {
        let pos = m.pos;
        match m.kind {
            Kind::Cow | Kind::Pig | Kind::Chicken => Some(self.new_mob(m.kind, pos, 0.0)),
            Kind::Sheep => {
                let mut c = self.new_mob(Kind::Sheep, pos, 0.0);
                // Sheep.getOffspringColor: the crafting result of the two dyes, else a parent's colour (Level.random.nextBoolean)
                c.own.color = match mix_dyes(m.own.color, o.own.color) { Some(x) => x, None => if self.s.rt.random.next_int_b(2) != 0 { m.own.color } else { o.own.color } };
                Some(c)
            }
            k if k.family() == super::Fam::Horse => self.horse_offspring(m, o),
            Kind::Hoglin | Kind::Strider => Some(self.hoglin_offspring(m)),
            k if super::pet::mine(k) => self.pet_offspring(m, o),
            Kind::Axolotl => Some(self.axolotl_offspring(m, o)),
            _ => None,
        }
    }

    // ---- riding a living vehicle ----
    /// Pig.getControllingPassenger and AbstractHorse's: the first passenger when it is a player in the saddle (the pig wants a carrot on a
    /// stick in either hand). None: the generic rule (ride/) decides.
    pub fn fam_controller(&self, v: i32, first: i32) -> Option<i32> { self.fam_controller_of(self.ents.get(v)?, first) }
    /// Entity.getControllingPassenger of a mob held out of the list while it ticks.
    pub fn controller_of(&self, m: &Mob) -> Option<i32> {
        let first = *self.ents.ride.passengers.get(&m.id)?.first()?;
        self.fam_controller_of(m, first).or_else(|| self.ents.get(first).map(|_| first))
    }
    fn fam_controller_of(&self, m: &Mob, first: i32) -> Option<i32> {
        let pi = self.players.iter().position(|p| p.eid == first)?;
        if m.kind == Kind::Pig {
            let p = &self.players[pi];
            let stick = |s: &super::super::items::Slot| s.as_ref().map_or(false, |i| i.id == "carrot_on_a_stick");
            return (m.own.saddle && (stick(p.held_item()) || stick(&p.inv[45]))).then_some(first);
        }
        if m.hb.is_some() && super::horse::saddled(m) { return Some(first); }
        // Strider.getControllingPassenger: a player with a warped fungus on a stick
        if m.kind == Kind::Strider { let p = &self.players[pi]; let st = |s: &super::super::items::Slot| s.as_ref().map_or(false, |i| i.id == "warped_fungus_on_a_stick"); return (m.own.saddle && (st(p.held_item()) || st(&p.inv[45]))).then_some(first); }
        None
    }
    /// LivingEntity.aiStep's travelRidden for a player-controlled mob: getRiddenInput, tickRidden, and (the rider's client moves it: not
    /// controlled by a local instance) the animation, zero motion and tryCheckInsideBlocks. False when no player controls it.
    pub(super) fn travel_ridden(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        if !m.alive() { return false; }
        let Some(pi) = self.controller_of(m).and_then(|c| self.players.iter().position(|p| p.eid == c)) else { return false };
        if m.kind == Kind::Pig || m.kind == Kind::Strider {
            // Pig.tickRidden (and Strider.tickRidden): the player's look, ItemBasedSteering.tickBoost
            let (yaw, pitch) = (self.players[pi].yaw as f32, self.players[pi].pitch as f32);
            m.yaw = yaw % 360.0; m.pitch = (pitch * 0.5) % 360.0;
            m.yaw_o = m.yaw; m.body = m.yaw; m.head = m.yaw;
            if m.own.boosting { let t = m.own.boost_time; m.own.boost_time += 1; if t > m.own.boost_total { m.own.boosting = false; } }
        } else if m.hb.is_some() {
            let inp = self.horse_ridden_input(m, pi, input);
            self.horse_tick_ridden(m, pi, inp);
        }
        m.vel = [0.0; 3];
        self.inside_blocks(m);
        true
    }
    /// Entity.getDismountLocationForPassenger of Pig (the cells around in the motion direction, the rider's poses) and AbstractHorse.
    pub fn fam_dismount(&mut self, v: i32, rider: i32) -> Option<[f64; 3]> {
        let m = self.ents.get(v)?;
        if m.hb.is_some() { return self.horse_dismount(v, rider); }
        if m.kind != Kind::Pig { return None; }
        let (pos, yaw) = (m.pos, m.yaw);
        // Entity.getMotionDirection = Direction.fromYRot: 2D value floor(yaw / 90 + 0.5) & 3 (south, west, north, east) -> (north, east, south, west)
        let d2 = ((yaw as f64 / 90.0 + 0.5).floor() as i32) & 3;
        let dir = ((d2 + 2) & 3) as usize;
        let bp = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
        for (w, h) in self.rider_poses(rider) {
            for js in super::ride::offsets_for(dir) {
                let c = [bp[0] + js[0], bp[1], bp[2] + js[1]];
                let d = self.block_floor_height(c);
                if d.is_finite() && d < 1.0 {
                    let p = [c[0] as f64 + 0.5, c[1] as f64 + d, c[2] as f64 + 0.5];
                    if !collides(&self.s, &bb_of(p, w, h)) { return Some(p); }
                }
            }
        }
        None
    }
    /// LivingEntity.getDismountPoses' (width, height): Player STANDING, CROUCHING, SWIMMING; a mob STANDING.
    pub(super) fn rider_poses(&self, rider: i32) -> Vec<(f32, f32)> {
        if self.players.iter().any(|p| p.eid == rider) { return vec![(0.6, 1.8), (0.6, 1.5), (0.6, 0.6)]; }
        vec![self.ents.get(rider).map_or((0.6, 1.8), |m| (m.w, m.h))]
    }
    /// CollisionGetter.getBlockFloorHeight(pos): the top of the cell's collision shape, else the one below's top less 1 when that is full
    /// height, else -infinity.
    pub(super) fn block_floor_height(&self, c: [i32; 3]) -> f64 {
        let top = |q: [i32; 3]| { let id = self.s.blk(q[0], q[1], q[2]).unwrap_or(self.d.air); crate::fluid::coll(&self.d, id).iter().map(|b| b[4]).fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.max(y)))) };
        match top(c) { Some(y) => y, None => match top([c[0], c[1] - 1, c[2]]) { Some(d) if d >= 1.0 => d - 1.0, _ => f64::NEG_INFINITY } }
    }
    /// ServerGamePacketListenerImpl.handleMoveVehicle for a living root vehicle: the "moved too quickly" check (10 blocks less its motion),
    /// Entity.move(PLAYER) from the last good position, the "moved wrongly" check (0.25 sideways, a collision after), else the client's position.
    pub fn move_mob_vehicle(&mut self, pi: usize, root: i32, to: [f64; 3], rot: [f32; 2], first: [f64; 3], lastg: [f64; 3]) {
        let Some(&ix) = self.ents.ix.get(&root) else { return };
        let Some(mut m) = self.ents.mobs[ix].take() else { return };
        let (d, e, f) = (m.pos[0], m.pos[1], m.pos[2]);
        let (g, h, i) = (to[0].clamp(-3.0e7, 3.0e7), to[1].clamp(-2.0e7, 2.0e7), to[2].clamp(-3.0e7, 3.0e7));
        let (j, k) = (super::wrap(rot[0]), super::wrap(rot[1]));
        let (l, mm, n) = (g - first[0], h - first[1], i - first[2]);
        let o: f64 = m.vel.iter().map(|x| x * x).sum();
        let deflate = |b: [f64; 6]| [b[0] + 0.0625, b[1] + 0.0625, b[2] + 0.0625, b[3] - 0.0625, b[4] - 0.0625, b[5] - 0.0625];
        let mut back = l * l + mm * mm + n * n - o > 100.0;
        if !back {
            let bl = !collides(&self.s, &deflate(m.bb()));
            self.do_move(&mut m, [g - lastg[0], h - lastg[1] - 1.0E-6, i - lastg[2]]);
            let (l, n) = (g - m.pos[0], i - m.pos[2]);
            let bl3 = l * l + n * n > 0.0625;
            m.pos = [g, h, i]; m.yaw = j % 360.0; m.pitch = k.clamp(-90.0, 90.0) % 360.0;
            let bl4 = !collides(&self.s, &deflate(m.bb()));
            if bl && (bl3 || !bl4) { m.pos = [d, e, f]; back = true; }
            else { let eid = self.players[pi].eid; if let Some(gd) = self.ents.ride.vgood.get_mut(&eid) { gd.2 = [g, h, i]; } }
        }
        let p = (m.pos, m.yaw, m.pitch);
        self.refile(&mut m);
        self.ents.mobs[ix] = Some(m);
        if back { self.send(pi, "vehicle_move", J::o(vec![("x", J::n(p.0[0])), ("y", J::n(p.0[1])), ("z", J::n(p.0[2])), ("yaw", J::n(p.1 as f64)), ("pitch", J::n(p.2 as f64))])); }
    }
    /// ServerboundPlayerCommandPacket's riding actions: START_RIDING_JUMP (5, data = the jump bar 0-100: PlayerRideableJumping.canJump and
    /// data > 0 -> handleStartJump), STOP_RIDING_JUMP (6), OPEN_INVENTORY (7: HasCustomInventoryScreen).
    pub fn ride_command(&mut self, pi: usize, a: i32, data: i32) {
        let eid = self.players[pi].eid;
        let Some(v) = self.vehicle_id(eid).filter(|_| matches!(a, 5..=7)) else { return };
        // getControlledVehicle: the vehicle this player controls
        if a != 7 && self.controlling_passenger(v) != Some(eid) { return; }
        let Some(&ix) = self.ents.ix.get(&v) else { return };
        let Some(mut m) = self.ents.mobs[ix].take() else { return };
        if m.hb.is_some() {
            match a {
                5 => if super::horse::can_jump(&m) && data > 0 { self.horse_start_jump(&mut m, data); },
                7 => self.horse_open_inventory(pi, &mut m),
                _ => {}
            }
        }
        self.ents.mobs[ix] = Some(m);
    }

    // ---- items ----
    /// Item.use of MilkBucketItem (ItemUtils.startUsingInstantly: 32 ticks, always) and FoodOnAStickItem (the pig's boost). True when used.
    pub fn fam_use_item(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        if it.id == "milk_bucket" { self.players[pi].using = Some((slot, 32)); return true; }
        if it.id == "warped_fungus_on_a_stick" { return self.strider_boost(pi, slot); }
        if it.id != "carrot_on_a_stick" { return false; }
        let eid = self.players[pi].eid;
        let Some(v) = self.vehicle_id(eid) else { return false };
        if self.controlling_passenger(v) != Some(eid) { return false; }
        let Some(m) = self.ents.get_mut(v) else { return false };
        if m.kind != Kind::Pig || m.own.boosting { return false; }
        // ItemBasedSteering.boost
        m.own.boosting = true; m.own.boost_time = 0; m.own.boost_total = m.rng.next_int_b(841) + 140; m.dirty.own = true;
        // hurtAndConvertOnBreak(7, FISHING_ROD)
        if self.hurt_hand(pi, slot, 7) { self.players[pi].inv[slot] = Some(Item::new("fishing_rod", 1)); }
        true
    }
    /// MilkBucketItem.finishUsingItem: removeAllEffects, then ItemUtils.createFilledResult(stack, player, bucket, false): one used (not in
    /// creative) and the bucket replaces it or goes to the pack.
    pub fn milk_done(&mut self, pi: usize, slot: usize, it: Item) {
        self.player_clear_effects(pi);
        let d = self.d.clone();
        let creative = self.players[pi].creative();
        let rest = if creative { it.n } else { it.n - 1 };
        if rest == 0 { self.players[pi].inv[slot] = Some(Item::new("bucket", 1)); return; }
        self.players[pi].inv[slot] = Some(it.with(rest));
        if let Some(l) = self.players[pi].add(Item::new("bucket", 1), &d) { self.throw(pi, l); }
    }
    /// The saved fields of the animals (Animal InLove, AgeableMob ForcedAge, Pig Saddle) and AbstractHorse's kinds.
    pub fn read_family(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map_or(0, |v| v.int() as i32);
        m.own.in_love = int("InLove");
        m.own.forced_age = int("ForcedAge");
        if m.kind == Kind::Pig { m.own.saddle = int("Saddle") != 0; }
        if m.hb.is_some() { self.read_horse(m, t); }
    }
}
#[cfg(test)]
#[path = "breed_tests.rs"]
mod tests;
