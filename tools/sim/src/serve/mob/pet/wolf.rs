//! Wolf (vanilla 1.21.1): registerGoals, the variants by biome (WolfVariants.getSpawnVariant, the pack's WolfPackData), taming with bones
//! (1 in 3, sitting), the collar dye, wolf armour (setBodyArmorItem, shears, the armadillo scute repair of 1/8, Wolf.actuallyHurt: the armour
//! takes ceil(damage) instead of the health unless BYPASSES_WOLF_ARMOR), feeding a tame wolf (2 x nutrition), BegGoal's DATA_INTERESTED_ID,
//! the wetness and the shake (events 8 and 56, the splash particles' draws), NeutralMob's anger (updatePersistentAnger, the anger time
//! synched as DATA_REMAINING_ANGER_TIME), WolfAvoidEntityGoal (llamas by strength), the prey and skeleton targets.
use super::super::super::items::Item;
use super::super::goals::{reduced, Cond, Tgt, G};
use super::super::{Mob, Server, Src};
use super::{avoid, follow, is_tame, look, owner, panic, pv, rl, set_ordered_to_sit, st, stroll, target, tg, GP, PW};
use crate::jrand::mth_sin;

/// The wolf variants in their synched (registry) order.
pub const VARIANTS: [&str; 9] = ["ashen", "black", "chestnut", "pale", "rusty", "snowy", "spotted", "striped", "woods"];
pub const PALE: i32 = 3;
/// WolfVariants.getSpawnVariant: the variant whose biomes hold the biome, else pale.
pub fn spawn_variant(b: &str) -> i32 {
    let n = match b {
        "taiga" => "pale", "savanna" | "savanna_plateau" | "windswept_savanna" => "spotted", "grove" => "snowy", "old_growth_pine_taiga" => "black",
        "snowy_taiga" => "ashen", "jungle" | "sparse_jungle" | "bamboo_jungle" => "rusty", "forest" => "woods", "old_growth_spruce_taiga" => "chestnut",
        "badlands" | "eroded_badlands" | "wooded_badlands" => "striped", _ => "pale",
    };
    VARIANTS.iter().position(|v| *v == n).map_or(PALE, |i| i as i32)
}
/// ItemTags.WOLF_FOOD (#meat and the fish).
pub fn is_meat(id: &str) -> bool { nutrition(id).is_some() }
/// The food's nutrition (FoodProperties) of the wolf's foods.
pub fn nutrition(id: &str) -> Option<i32> {
    Some(match id {
        "beef" | "porkchop" | "rabbit" => 3, "cooked_beef" | "cooked_porkchop" => 8, "chicken" | "mutton" | "cod" | "salmon" => 2, "cooked_chicken" | "cooked_mutton" | "cooked_salmon" => 6,
        "cooked_rabbit" | "cooked_cod" => 5, "rotten_flesh" => 4, "tropical_fish" | "pufferfish" => 1, "rabbit_stew" => 10, _ => return None,
    })
}
/// DamageTypeTags.BYPASSES_WOLF_ARMOR.
pub fn bypasses_wolf_armor(t: &str) -> bool { matches!(t, "out_of_world" | "generic_kill" | "cramming" | "drown" | "dry_out" | "freeze" | "in_wall" | "indirect_magic" | "magic" | "outside_border" | "starve" | "thorns" | "wither") }
/// The wolf armour's durability (ArmorItem.Type.BODY with the armadillo material: 4 x 16).
pub const ARMOR_MAX: u32 = 64;

/// Wolf.registerGoals (and the constructor's powder snow malus).
pub fn register(_srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    let fol = m.a.follow.value();
    let g = &mut m.goals; let t = &mut m.targets;
    g.add(1, G::Float);
    g.add(1, G::Pet(panic(1.5, true)));
    g.add(2, G::Pet(GP::Sit));
    g.add(3, G::Pet(avoid(PW::Llama, 24.0, 1.5, 1.5)));
    g.add(4, G::Leap { target: None, yd: 0.4 });
    g.add(5, G::Melee { speed: 1.0, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false });
    g.add(6, G::Pet(follow(1.0, 10.0, 2.0)));
    g.add(7, G::Breed { speed: 1.0, partner: None, love: 0 });
    g.add(8, stroll(1.0, 0.001));
    g.add(9, G::Pet(GP::Beg { player: None, look: 0 }));
    g.add(10, look(8.0)); g.add(10, rl());
    t.add(1, G::Pet(GP::Owner { by: true, t: tg(false), ts: 0, who: None }));
    t.add(2, G::Pet(GP::Owner { by: false, t: tg(false), ts: 0, who: None }));
    t.add(3, G::HurtBy { t: tg(true), ts: 0, alert: true });
    t.add(4, G::Pet(GP::Target { t: Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() }, want: PW::AngryPlayer, interval: reduced(10), non_tame: false, target: None }));
    t.add(5, G::Pet(target(PW::Prey, false, 10, true)));
    t.add(6, G::Pet(target(PW::Turtle, false, 10, true)));
    t.add(7, G::Pet(target(PW::Skeleton, false, 10, false)));
    t.add(8, G::Pet(GP::ResetAnger { ts: 0 }));
    let _ = (fol, Cond::combat(0.0));
    m.malus[Pt::PowderSnow as usize] = Some(-1.0); m.malus[Pt::DangerPowderSnow as usize] = Some(-1.0);
    super::st(m).collar = 14;
    super::st(m).variant = PALE;
}

impl Server {
    /// Wolf.tick after Animal.tick: wet in water or a bubble column (rain is not modelled), the shake's clock and its particles' draws.
    pub fn wolf_tick(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        let bubble = self.bf(m.cell()).bubble;
        let wet = m.in_water || bubble;
        let p = m.pet.get_or_insert_with(Box::default);
        if wet {
            p.wet = true;
            if p.shaking { self.ents.ev.push(super::super::track::Ev::Status(m.id, 56)); p.shaking = false; p.shake = 0.0; p.shake_o = 0.0; }
        } else if (p.wet || p.shaking) && p.shaking {
            if p.shake == 0.0 { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
            p.shake_o = p.shake; p.shake += 0.05;
            if p.shake_o >= 2.0 { p.wet = false; p.shaking = false; p.shake_o = 0.0; p.shake = 0.0; }
            if p.shake > 0.4 {
                let i = (mth_sin((p.shake - 0.4) * std::f32::consts::PI) * 7.0) as i32;
                for _ in 0..i { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
            }
        }
    }
    /// Wolf.aiStep after super.aiStep: a wet wolf on the ground that is not pathfinding starts shaking (event 8); updatePersistentAnger.
    pub fn wolf_ai_step(&mut self, m: &mut Mob) {
        let p = pv(m);
        if p.wet && !p.shaking && m.nav.is_done() && m.ground {
            let p = st(m); p.shaking = true; p.shake = 0.0; p.shake_o = 0.0;
            self.ents.ev.push(super::super::track::Ev::Status(m.id, 8));
        }
        let before = m.own.anger_time;
        self.update_persistent_anger(m, true);
        if m.own.anger_time != before { m.dirty.own = true; }
    }
    /// Wolf.actuallyHurt when the armour can absorb it: the armour takes ceil(f) (broken at its durability), the health nothing.
    pub fn wolf_armor_absorb(&mut self, m: &mut Mob, src: &Src, f: f32) -> bool {
        if pv(m).armor.as_ref().map_or(true, |i| i.id != "wolf_armor") || bypasses_wolf_armor(src.ty) { return false; }
        let p = st(m);
        if let Some(a) = p.armor.as_mut() { if !a.c.unbreakable { a.c.damage += f.ceil() as u32; if a.c.damage >= ARMOR_MAX { p.armor = None; } } }
        m.dirty.equip = true;
        true
    }
    /// Wolf.mobInteract (true: consumed).
    pub fn wolf_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        let eid = self.players[pi].eid;
        let owned = owner(m) == Some(eid);
        if is_tame(m) {
            if let Some(n) = nutrition(held).filter(|_| m.hp < m.max_hp()) {
                self.consume_hand(pi, slot, 1);
                if m.hp > 0.0 { m.set_hp(m.hp + 2.0 * n as f32); }
                return true;
            }
            if let Some(c) = held.strip_suffix("_dye").and_then(|c| super::super::breed::DYES.iter().position(|d| *d == c)) {
                if owned {
                    if c as u8 != pv(m).collar { st(m).collar = c as u8; m.dirty.own = true; self.consume_hand(pi, slot, 1); return true; }
                    return self.animal_mob_interact(pi, m, slot, held);
                }
            }
            let has_armor = pv(m).armor.as_ref().map_or(false, |i| i.id == "wolf_armor");
            if held == "wolf_armor" && owned && pv(m).armor.is_none() && !m.baby {
                st(m).armor = Some(Item::new("wolf_armor", 1)); m.dirty.equip = true;
                self.consume_hand(pi, slot, 1);
                return true;
            }
            if held == "shears" && owned && has_armor {
                super::hurt_hand(self, pi, slot, 1);
                if let Some(a) = st(m).armor.take() { m.dirty.equip = true; self.spawn_at_item(m, a, 0.0); }
                return true;
            }
            if held == "armadillo_scute" && super::sitting_pose(m) && has_armor && owned && pv(m).armor.as_ref().map_or(false, |a| a.c.damage > 0) {
                // itemStack.shrink(1): creative too
                if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n -= 1; if it.n == 0 { self.players[pi].inv[slot] = None; } }
                if let Some(a) = st(m).armor.as_mut() { let i = (ARMOR_MAX as f32 * 0.125f32) as u32; a.c.damage = a.c.damage.saturating_sub(i); }
                m.dirty.equip = true;
                return true;
            }
            let r = self.animal_mob_interact(pi, m, slot, held);
            if !r && owned {
                let s = super::ordered_to_sit(m);
                set_ordered_to_sit(m, !s);
                m.jumping = false; m.nav.stop(); m.target = None;
                return true;
            }
            return r;
        }
        if held == "bone" && m.own.anger_time <= 0 {
            self.consume_hand(pi, slot, 1);
            // tryToTame: 1 in 3
            if m.rng.next_int_b(3) == 0 {
                super::tame(m, eid); m.nav.stop(); m.target = None; set_ordered_to_sit(m, true);
                self.ents.ev.push(super::super::track::Ev::Status(m.id, 7));
            } else { self.ents.ev.push(super::super::track::Ev::Status(m.id, 6)); }
            return true;
        }
        self.animal_mob_interact(pi, m, slot, held)
    }
}
