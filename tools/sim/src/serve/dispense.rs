//! The dispenser behaviours of DispenseItemBehavior.bootStrap that unit DT3 ported (vanilla 1.21.1):
//!   ProjectileDispenseBehavior (DispenserBlock.registerProjectileBehavior) for the projectiles whose entity the server has: arrows and
//!     tipped arrows (Arrow, Pickup.ALLOWED, a tipped arrow's potion as its hit effects at an eighth of their duration), snowballs and
//!     splash / lingering potions: the projectile at DispenseConfig's position (DispenserBlock.getDispensePosition(0.7, (0, 0.1, 0))), then
//!     Projectile.shoot(facing, power, uncertainty) on the projectile's own random (Entity.random: Ents::rng, the dt runner's EntitySeed),
//!     the stack shrunk by one. ArrowItem / SnowballItem: power 1.1, uncertainty 6; ThrowablePotionItem: power 1.1 x 1.25, uncertainty 3.
//!     Not ported (their entities do not exist here, so the dispenser still throws them as items): spectral arrows, eggs, experience
//!     bottles, firework rockets, fire charges and wind charges (these two draw their direction from Level.random: FireChargeItem /
//!     WindChargeItem.asProjectile).
//!   ShulkerBoxDispenseBehavior: BlockItem.place through a DirectionalPlaceContext at the cell in front (the clicked face: the facing when
//!     the cell below is empty, else UP), the item's contents into the block entity; a box that cannot go there stays (setSuccess(false)).
use super::items::Item;
use super::mob::arrow::Arrow;
use super::mob::Ent;
use super::Server;
use crate::jrand::JRandom;
use crate::nbt::N;
use std::collections::HashMap;

/// AbstractArrow.pickup and pickupItemStack of the arrows a dispenser shot (every other arrow here is a mob's: DISALLOWED, plain).
#[derive(Default, Clone, Debug)]
pub struct Store { pub arrows: HashMap<i32, (u8, Item)> }

/// ProjectileItem.DispenseConfig of the ported projectiles: (power, uncertainty).
pub fn config(item: &str) -> Option<(f32, f32)> {
    match item {
        "arrow" | "tipped_arrow" | "snowball" => Some((1.1, 6.0)),
        "splash_potion" | "lingering_potion" => Some((1.1f32 * 1.25f32, 6.0f32 * 0.5f32)),
        _ => None,
    }
}
/// Projectile.getMovementToShoot (Vec3.normalize, a triangle(0, 0.0172275 x uncertainty) per axis on the entity's random, x power) and
/// Projectile.shoot's rotation (Mth.atan2 x 180.0F / (float) PI): the motion, yaw and pitch.
pub fn shoot(rng: &mut JRandom, d: [f64; 3], power: f32, h: f32) -> ([f64; 3], f32, f32) {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let n = if l < 1.0E-5f32 as f64 { [0.0; 3] } else { [d[0] / l, d[1] / l, d[2] / l] };
    let s = 0.0172275 * h as f64;
    let w = [n[0] + rng.triangle(0.0, s), n[1] + rng.triangle(0.0, s), n[2] + rng.triangle(0.0, s)];
    let w = [w[0] * power as f64, w[1] * power as f64, w[2] * power as f64];
    let i = (w[0] * w[0] + w[2] * w[2]).sqrt();
    (w, crate::deg::to_deg(super::mob::atan2(w[0], w[2])), crate::deg::to_deg(super::mob::atan2(w[1], i)))
}

impl Server {
    /// The DT3 behaviours for the item `one` of slot `k` of the dispenser at `c` facing `f`. True when one of them handled it (the
    /// caller then only marks the dispenser changed); false: the caller's own behaviours go on.
    pub fn dispense_more(&mut self, c: [i32; 3], f: [i32; 3], k: usize, one: &Item) -> bool {
        if super::containers::is_shulker(&one.id) { self.dispense_shulker(c, f, k, one); return true; }
        // ArmorItem.dispenseArmor (mob/armor_stand.rs, unit DT14)
        if self.dispense_armor(c, f, k, one) { return true; }
        if one.id == "firework_rocket" { self.dt10_dispense_rocket(c, f, one); self.dispenser_take(c, k); return true; }   // dt10.rs
        if one.id == "fire_charge" { self.dt10_dispense_fire_charge(c, f); self.dispenser_take(c, k); return true; }   // dt10.rs
        let Some((power, unc)) = config(&one.id) else { return false };
        // DispenserBlock.getDispensePosition(source, 0.7, (0, 0.1, 0)): the block's centre + 0.7 x the facing + the offset
        let pos = [c[0] as f64 + 0.5 + 0.7 * f[0] as f64, c[1] as f64 + 0.5 + 0.7 * f[1] as f64 + 0.1, c[2] as f64 + 0.5 + 0.7 * f[2] as f64];
        let dir = [f[0] as f64, f[1] as f64, f[2] as f64];
        // asProjectile: the entity (its id, then its random: Entity.<init>)
        let id = self.next_eid; self.next_eid += 1;
        let mut rng = self.ents.rng();
        let (vel, yaw, pitch) = shoot(&mut rng, dir, power, unc);
        match one.id.as_str() {
            "arrow" | "tipped_arrow" => {
                // Arrow.doPostHurtEffects: the potion's effects at max(duration / 8, 1)
                let fx = if one.id == "tipped_arrow" { super::mob::potion::of_item(one).map_or(vec![], |p| p.effects.iter().map(|e| super::effect::Inst::new(e.0, (e.1 / 8).max(1), e.2)).collect()) } else { vec![] };
                let a = Arrow { id, pos, vel, yaw, pitch, yaw_o: yaw, pitch_o: pitch, owner: None, left_owner: false, damage: 2.0, in_ground: false, last_state: None, life: 0, shake: 0,
                    removed: false, rng, in_water: false, first: true, fire: -1, hit_ground_sent: false, fx, trident: false, dealt: false };
                // AbstractArrow.pickup = ALLOWED (ArrowItem.asProjectile); the store forgets the arrows gone
                let alive: Vec<i32> = self.ents.arrows.iter().map(|a| a.id).collect();
                self.ents.disp.arrows.retain(|i, _| alive.contains(i));
                self.ents.disp.arrows.insert(id, (1, one.with(1)));
                self.ents.arrows.push(a);
                self.ents.order.push(Ent::Arrow(id));
                self.ents.ev.push(super::mob::track::Ev::SpawnArrow(id));
            }
            "snowball" => {
                self.ents.ill.snowballs.push(super::mob::illager::spell::Snowball { id, pos, vel, yaw, pitch, owner: None, left_owner: false, removed: false, rng });
                self.ents.order.push(Ent::Thrown(id));
            }
            _ => {
                let name = super::mob::potion::of_item(one).map_or("water", |p| p.name);
                // new ThrownPotion(level, x, y, z) (no owner), shot
                let t = super::mob::thrown::Thrown { id, pos, vel, yaw, pitch, owner: None, left_owner: false, potion: name, lingering: one.id == "lingering_potion", rng, removed: false, in_water: false };
                self.add_thrown(t);
            }
        }
        self.dispenser_take(c, k);
        true
    }
    /// One item out of the dispenser's slot `k` (ItemStack.shrink(1) and the slot set back).
    fn dispenser_take(&mut self, c: [i32; 3], k: usize) {
        if let Some(v) = self.be(c) { if let Some(x) = v.get_mut(k).and_then(|s| s.as_mut()) { x.n -= 1; if x.n == 0 { v[k] = None; } } }
    }
    /// ShulkerBoxDispenseBehavior.execute: BlockItem.place(new DirectionalPlaceContext(level, front, facing, stack, clicked face)).
    fn dispense_shulker(&mut self, c: [i32; 3], f: [i32; 3], k: usize, one: &Item) {
        let t = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        let facing = super::place::DIRS.iter().find(|d| d.1 == f).map_or("north", |d| d.0);
        // level.isEmptyBlock(front.below()) ? facing : UP
        let below_empty = self.s.blk(t[0], t[1] - 1, t[2]).map_or(true, |b| self.d.block(b).name.ends_with("air"));
        let clicked = if below_empty { facing } else { "up" };
        // DirectionalPlaceContext.canPlace: the state there canBeReplaced (and inside the build height)
        let Some(tb) = self.s.blk(t[0], t[1], t[2]) else { return };
        if !self.d.fact(tb).replaceable || !(crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT).contains(&t[1]) { return; }
        // ShulkerBoxBlock.getStateForPlacement: FACING = the clicked face
        let mut kv = self.d.props_of_state(self.d.bid(&one.id));
        if let Some(e) = kv.iter_mut().find(|e| e.0 == "facing") { e.1 = clicked.to_string(); }
        let st = self.d.state_of(&one.id, &kv).unwrap_or(self.d.bid(&one.id));
        // BlockItem.canPlace: Level.isUnobstructed (the full box against the players and mobs that block building)
        let b = [t[0] as f64, t[1] as f64, t[2] as f64, t[0] as f64 + 1.0, t[1] as f64 + 1.0, t[2] as f64 + 1.0];
        if self.players.iter().any(|p| p.gm != 3 && !p.dead && p.overlaps(t, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])) { return; }
        if self.entities_in(b, None).iter().any(|l| l.alive && l.player.is_none()) { return; }
        self.drop_be(t);
        self.s.set(t[0], t[1], t[2], st);
        // BlockItem.place: GameEvent.BLOCK_PLACE (no player), the item's contents into the block entity, the stack consumed
        self.game_event(super::mob::boss::vibration::Ge::BlockPlace, [t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5], None, Some(st));
        if !one.c.container.is_empty() { if let Some(v) = self.be(t) { for (j, x) in &one.c.container { if let Some(s) = v.get_mut(*j as usize) { *s = Some(x.clone()); } } } }
        self.dispenser_take(c, k);
    }
    /// Snowball (ThrowableItemProjectile, Projectile, Entity.saveWithoutId) as EntityStorage saves it: Item, Owner, LeftOwner, HasBeenShot.
    pub fn snowball_tag(&self, b: &super::mob::illager::spell::Snowball) -> N {
        if self.keys.rockets.contains_key(&b.id) { return self.rocket_tag(b); }    // a firework rocket (dt10.rs)
        let ty = self.keys.thrown_as.get(&b.id).copied().unwrap_or("snowball");     // an egg or experience bottle (dt10.rs)
        let mut t = crate::nbt::comp(vec![("id", N::Str(format!("minecraft:{}", ty))), ("Pos", super::save_ents::dl(&b.pos)), ("Motion", super::save_ents::dl(&b.vel)),
            ("Rotation", super::save_ents::fl(&[b.yaw, b.pitch])), ("FallDistance", N::Float(0.0)), ("Fire", N::Short(-1)), ("Air", N::Short(300)), ("OnGround", N::Byte(0)),
            ("Invulnerable", N::Byte(0)), ("PortalCooldown", N::Int(0)), ("UUID", crate::nbt::uuid(((b.id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | 0x5))]);
        if let Some(u) = b.owner.and_then(|o| self.uuid_of(o)) { t.put("Owner", crate::nbt::uuid(u)); }
        if b.left_owner { t.put("LeftOwner", N::Byte(1)); }
        t.put("HasBeenShot", N::Byte(self.ents.u15.shot.contains(&b.id) as i8));
        t.put("Item", super::save_ents::item_tag(&Item::new(ty, 1)));
        t
    }
    /// The saved AbstractArrow.pickup and `item` of an arrow (a dispensed one's from the store).
    pub fn arrow_pickup_tag(&self, id: i32, t: &mut N) {
        if let Some((p, it)) = self.ents.disp.arrows.get(&id) { t.put("pickup", N::Byte(*p as i8)); t.put("item", super::save_ents::item_tag(it)); }
    }
}
