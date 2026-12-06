//! Fox (vanilla 1.21.1), the part this unit runs: the type by biome (SPAWNS_SNOW_FOXES) and FoxGroupData (the third and later of a pack are
//! babies), populateDefaultEquipmentSlots (the level's draws: 1 in 5 an item in the mouth), setTargetGoals by type, DATA_FLAGS_ID (sitting,
//! crouching, interested, pouncing, sleeping, faceplanted, defending), the trusted players (FoxBreedGoal: the love causes trust the cub),
//! tick's wake-up (water, a target), aiStep's eating of the held food (ticksSinceEaten 600, the chewing draw after 560), the sleeping fox's
//! frozen input, SleepGoal (day, shelter, nothing alertable within 12 / 6, the countdown), FoxEatBerriesGoal (MoveToBlockGoal 1.2 / 12 / 1,
//! accepted distance 2, 40 ticks of waiting, sweet berry bushes: 1 + nextInt(2) (+1 at age 3) berries, one into the mouth, age 1; glow berries),
//! FoxPanicGoal, the player / wolf avoid goals with the trust and defending conditions, FoxMeleeAttackGoal's and FoxLookAtPlayerGoal's
//! conditions, hurt waking it, the dropped held item on death.
//! Open (// UNIT fox): StalkPreyGoal and FoxPounceGoal, SeekShelterGoal, FaceplantGoal, FoxSearchForItemsGoal (picking items up),
//! PerchAndSearchGoal, FoxStrollThroughVillageGoal, DefendTrustedTargetGoal, the polar bear avoid goal.
use super::super::super::items::Item;
use super::super::goals::{self, reduced, set_wanted, Cond, G};
use super::super::{Kind, Mob, Server};
use super::cat::{find_nearest_block, mtb_start};
use super::{pv, st, tg, GP, Mtb, PW};

pub const SITTING: u8 = 1; pub const CROUCHING: u8 = 4; pub const INTERESTED: u8 = 8; pub const POUNCING: u8 = 16; pub const SLEEPING: u8 = 32; pub const FACEPLANTED: u8 = 64; pub const DEFENDING: u8 = 128;
pub fn flag(m: &Mob, f: u8) -> bool { pv(m).fox_flags & f != 0 }
pub fn set_flag(m: &mut Mob, f: u8, b: bool) { let p = st(m); let n = if b { p.fox_flags | f } else { p.fox_flags & !f }; if n != p.fox_flags { p.fox_flags = n; m.dirty.own = true; } }
/// Fox.clearStates.
pub fn clear_states(m: &mut Mob) { for f in [INTERESTED, CROUCHING, SLEEPING, SITTING, FACEPLANTED] { set_flag(m, f, false); } }
/// BiomeTags.SPAWNS_SNOW_FOXES.
pub fn snow_biome(b: &str) -> bool { super::rabbit::white_biome(b) }
/// Fox.trusts.
pub fn trusts(m: &Mob, id: i32) -> bool { pv(m).trusted.contains(&Some(id)) }
/// Fox.addTrustedUUID: the first slot when empty, else the second.
pub fn add_trusted(m: &mut Mob, id: i32) { let p = st(m); if p.trusted[0].is_some() { p.trusted[1] = Some(id); } else { p.trusted[0] = Some(id); } m.dirty.own = true; }

/// The fox's goals (mod.rs `GP::Fox`).
#[derive(Clone, Debug)]
pub enum GF {
    /// A vanilla goal with the fox's extra canUse (FoxFloatGoal, FoxPanicGoal, FoxMeleeAttackGoal, FoxFollowParentGoal, FoxLookAtPlayerGoal).
    Wrap(Box<G>, Cond_),
    /// SleepGoal (countdown).
    Sleep { countdown: i32 },
    /// FoxEatBerriesGoal (MoveToBlockGoal, ticksWaited).
    Berries { mtb: Mtb, waited: i32 },
    /// SeekShelterGoal (FleeSunGoal 1.25; interval, the wanted position) (unit DT12).
    Shelter { interval: i32, want: [f64; 3] },
    /// FoxSearchForItemsGoal (unit DT12).
    Items,
    /// PerchAndSearchGoal (relX, relZ, lookTime, looksRemaining) (unit DT12).
    Perch { rel: [f64; 2], look_time: i32, looks: i32 },
    /// DefendTrustedTargetGoal (a NearestAttackableTargetGoal with randomInterval reducedTickDelay(10)) (unit DT12).
    Defend,
}
/// The extra conditions of the wrapped goals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond_ { Float, Panic, Melee, Parent, Look }
impl GF {
    pub fn flags(&self) -> u8 {
        match self {
            GF::Wrap(g, _) => goals::flags_of_pub(g), GF::Sleep { .. } => goals::MOVE | goals::LOOK | goals::JUMP, GF::Berries { .. } => goals::MOVE | goals::JUMP,
            GF::Shelter { .. } | GF::Items => goals::MOVE, GF::Perch { .. } => goals::MOVE | goals::LOOK, GF::Defend => goals::TARGET,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GF::Berries { .. }) || matches!(self, GF::Wrap(g, _) if goals::every_tick_pub(g)) }
}

/// Fox.registerGoals (the target goals come with finalizeSpawn's setTargetGoals).
pub fn register(_srv: &mut Server, m: &mut Mob) {
    let w = |g: G, c: Cond_| G::Pet(GP::Fox(GF::Wrap(Box::new(g), c)));
    let countdown = m.rng.next_int_b(reduced(140));
    let g = &mut m.goals;
    g.add(0, w(G::Float, Cond_::Float));
    g.add(2, w(G::Panic { speed: 2.2, pos: [0.0; 3] }, Cond_::Panic));
    g.add(3, G::Breed { speed: 1.0, partner: None, love: 0 });
    g.add(4, G::Pet(super::avoid(PW::Player, 16.0, 1.6, 1.4)));
    g.add(4, G::Pet(super::avoid(PW::Wolf, 8.0, 1.6, 1.4)));
    g.add(6, G::Pet(GP::Fox(GF::Shelter { interval: reduced(100), want: [0.0; 3] })));
    g.add(7, w(G::Melee { speed: 1.2, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false }, Cond_::Melee));
    g.add(7, G::Pet(GP::Fox(GF::Sleep { countdown })));
    g.add(8, w(G::FollowParent { speed: 1.25, parent: None, recalc: 0 }, Cond_::Parent));
    g.add(10, G::Pet(GP::Fox(GF::Berries { mtb: Mtb::new(1.2, 12, 1), waited: 0 })));
    g.add(10, G::Leap { target: None, yd: 0.4 });
    g.add(11, super::stroll(1.0, 0.001));
    g.add(11, G::Pet(GP::Fox(GF::Items)));
    g.add(12, w(G::LookAt { dist: 24.0, prob: 0.02, at: None, time: 0 }, Cond_::Look));
    g.add(13, G::Pet(GP::Fox(GF::Perch { rel: [0.0; 2], look_time: 0, looks: 0 })));
    m.targets.add(3, G::Pet(GP::Fox(GF::Defend)));
    // UNIT fox: ClimbOnTopOfPowderSnowGoal, FaceplantGoal, the polar bear avoid goal, StalkPreyGoal, FoxPounceGoal, FoxStrollThroughVillageGoal
    // (no draws by day, without prey, powder snow or a faceplant)
}
/// Fox.setTargetGoals: red foxes hunt on land first, snow foxes fish first.
pub fn set_target_goals(m: &mut Mob) {
    let land = || G::Pet(super::target(PW::FoxPrey, false, 10, false));
    let turtle = || G::Pet(GP::Target { t: tg(false), want: PW::Turtle, interval: reduced(10), non_tame: false, target: None });
    let fish = || G::Pet(super::target(PW::FoxFish, false, 20, false));
    m.targets.list.retain(|w| !matches!(w.g, G::Pet(GP::Target { want: PW::FoxPrey | PW::Turtle | PW::FoxFish, .. })));
    m.targets.locked = Default::default();
    if pv(m).variant == 0 { m.targets.add(4, land()); m.targets.add(4, turtle()); m.targets.add(6, fish()); }
    else { m.targets.add(4, fish()); m.targets.add(6, land()); m.targets.add(6, turtle()); }
}
/// Fox.hurt: wakes up (clearStates is LivingEntity.hurt's wake-up for a sleeping fox: setSleeping(false)).
pub fn hurt_pre(m: &mut Mob) { set_flag(m, SLEEPING, false); }
/// The fox's readAdditionalSaveData: Trusted (not mapped: players carry no UUID), Sleeping, Type, Sitting, Crouching.
pub fn read(m: &mut Mob, t: &crate::nbt::N, s: &dyn Fn(&str) -> Option<String>, int: &dyn Fn(&str) -> Option<i32>) {
    set_flag(m, SLEEPING, int("Sleeping").unwrap_or(0) != 0);
    if let Some(ty) = s("Type") { st(m).variant = if ty == "snow" { 1 } else { 0 }; }
    set_flag(m, SITTING, int("Sitting").unwrap_or(0) != 0);
    set_flag(m, CROUCHING, int("Crouching").unwrap_or(0) != 0);
    set_target_goals(m);
    let _ = t;
}
/// Edible items (DataComponents.FOOD) a fox may chew.
fn edible(id: &str) -> bool { matches!(id, "sweet_berries" | "glow_berries" | "apple" | "bread" | "carrot" | "potato" | "baked_potato" | "beef" | "cooked_beef" | "chicken" | "cooked_chicken" | "porkchop" | "cooked_porkchop" | "mutton" | "cooked_mutton" | "rabbit" | "cooked_rabbit" | "cod" | "cooked_cod" | "salmon" | "cooked_salmon" | "melon_slice" | "cookie" | "rotten_flesh" | "golden_apple" | "golden_carrot" | "beetroot" | "dried_kelp" | "pumpkin_pie") }

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GF) -> bool {
    match g {
        GF::Wrap(g, c) => {
            let ok = match c {
                Cond_::Float => true,
                Cond_::Panic => !flag(m, DEFENDING),
                Cond_::Melee => !flag(m, SITTING) && !flag(m, SLEEPING) && !flag(m, CROUCHING) && !flag(m, FACEPLANTED),
                Cond_::Parent => !flag(m, DEFENDING),
                Cond_::Look => true,
            };
            if !ok { return false; }
            let r = goals::goal_can_use(srv, m, g);
            if *c == Cond_::Float { return m.in_water && m.fh_water > 0.25 || m.in_lava(); }
            r && (*c != Cond_::Look || (!flag(m, FACEPLANTED) && !flag(m, INTERESTED)))
        }
        GF::Sleep { countdown } => {
            if !(m.xxa == 0.0 && m.yya == 0.0 && m.zza == 0.0) { return false; }
            can_sleep(srv, m, countdown) || flag(m, SLEEPING)
        }
        GF::Berries { mtb, .. } => {
            if flag(m, SLEEPING) { return false; }
            if mtb.next_start > 0 { mtb.next_start -= 1; return false; }
            mtb.next_start = reduced(200 + m.rng.next_int_b(200));
            match find_nearest_block(srv, m, mtb.range, mtb.vrange, &mut |s: &mut Server, p| berries_at(s, p)) { Some(p) => { mtb.pos = p; true } None => false }
        }
        GF::Shelter { interval, want } => {
            if flag(m, SLEEPING) || m.target.is_some() { return false; }
            let c = m.cell();
            if srv.s.rt.wx.is_thundering() && crate::weather::can_see_sky(&mut srv.s, c) { return hide_pos(srv, m, want); }
            if *interval > 0 { *interval -= 1; return false; }
            *interval = 100;
            // ServerLevel.isVillage: no village sections here (no POI sections counted: // UNIT villages)
            srv.is_day() && crate::weather::can_see_sky(&mut srv.s, c) && hide_pos(srv, m, want)
        }
        GF::Items => {
            if m.equip[0].is_some() || m.target.is_some() || m.hurt_by.is_some() || !can_move(m) { return false; }
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            first_item(srv, m).is_some() && m.equip[0].is_none()
        }
        GF::Perch { .. } => {
            m.hurt_by.is_none() && m.rng.next_float() < 0.02 && !flag(m, SLEEPING) && m.target.is_none() && m.nav.is_done() && !alertable(srv, m)
                && !flag(m, POUNCING) && !flag(m, CROUCHING)
        }
        GF::Defend => {
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            // the trusted entities' attackers: players carry no getLastHurtByMob here (// UNIT fox), so nothing to defend
            false
        }
    }
}
/// FleeSunGoal.getHidePos (and setWantedPos): ten random cells within 10 / 3 / 10 of the fox, the first without sky and with a walk target
/// value below 0, at its bottom centre.
fn hide_pos(srv: &mut Server, m: &mut Mob, want: &mut [f64; 3]) -> bool {
    let c = m.cell();
    for _ in 0..10 {
        let p = [c[0] + m.rng.next_int_b(20) - 10, c[1] + m.rng.next_int_b(6) - 3, c[2] + m.rng.next_int_b(20) - 10];
        if !crate::weather::can_see_sky(&mut srv.s, p) && goals::walk_target(srv, m, p) < 0.0 { *want = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; return true; }
    }
    false
}
/// Fox.canMove.
fn can_move(m: &Mob) -> bool { !flag(m, SLEEPING) && !flag(m, SITTING) && !flag(m, FACEPLANTED) }
/// The first item entity within the fox's box inflated by 8 that ALLOWED_ITEMS lets through (no pickup delay, alive); the item list's order.
fn first_item(srv: &Server, m: &Mob) -> Option<[f64; 3]> {
    let b = m.bb();
    let q = [b[0] - 8.0, b[1] - 8.0, b[2] - 8.0, b[3] + 8.0, b[4] + 8.0, b[5] + 8.0];
    srv.s.fl.items.iter().find(|e| e.n > 0 && e.delay == 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), &q)).map(|e| e.pos)
}
/// PerchAndSearchGoal.resetLook: a random direction, then lookTime adjustedTickDelay(80 + nextInt(20)).
fn reset_look(m: &mut Mob, rel: &mut [f64; 2], look_time: &mut i32) {
    let d = std::f64::consts::PI * 2.0 * m.rng.next_double();
    *rel = [d.cos(), d.sin()];
    *look_time = reduced(80 + m.rng.next_int_b(20));
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GF) -> bool {
    match g {
        GF::Wrap(g, c) => { if *c == Cond_::Melee && (flag(m, SITTING) || flag(m, SLEEPING)) { return false; } goals::goal_continue(srv, m, g) }
        GF::Sleep { countdown } => can_sleep(srv, m, countdown),
        GF::Berries { mtb, .. } => mtb.try_ticks >= -mtb.max_stay && mtb.try_ticks <= 1200 && berries_at(srv, mtb.pos),
        GF::Shelter { .. } => !m.nav.is_done(),
        GF::Items => true,
        GF::Perch { looks, .. } => *looks > 0,
        GF::Defend => false,
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GF) {
    match g {
        GF::Wrap(g, c) => { if *c == Cond_::Float { clear_states(m); } if *c == Cond_::Melee { set_flag(m, INTERESTED, false); set_flag(m, CROUCHING, false); } goals::goal_start(srv, m, g) }
        GF::Sleep { .. } => {
            set_flag(m, SITTING, false); set_flag(m, CROUCHING, false); set_flag(m, INTERESTED, false); m.jumping = false;
            set_flag(m, SLEEPING, true); m.nav.stop();
            let p = m.pos; set_wanted(m, p, 0.0);
        }
        GF::Berries { mtb, waited } => { *waited = 0; set_flag(m, SITTING, false); mtb_start(srv, m, mtb); }
        GF::Shelter { want, .. } => { clear_states(m); let w = *want; srv.move_to_pos(m, w, 1.25); }
        GF::Items => { if let Some(p) = first_item(srv, m) { srv.move_to_pos(m, p, 1.2); } }
        GF::Perch { rel, look_time, looks } => { reset_look(m, rel, look_time); *looks = 2 + m.rng.next_int_b(3); set_flag(m, SITTING, true); m.nav.stop(); }
        GF::Defend => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GF) {
    match g {
        GF::Wrap(g, _) => goals::goal_stop(srv, m, g),
        GF::Sleep { countdown } => { *countdown = m.rng.next_int_b(reduced(140)); clear_states(m); }
        GF::Berries { .. } | GF::Shelter { .. } | GF::Items | GF::Defend => {}
        GF::Perch { .. } => set_flag(m, SITTING, false),
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GF) {
    match g {
        GF::Wrap(g, _) => goals::goal_tick(srv, m, g),
        GF::Sleep { .. } | GF::Shelter { .. } | GF::Defend => {}
        GF::Items => { if m.equip[0].is_none() { if let Some(p) = first_item(srv, m) { srv.move_to_pos(m, p, 1.2); } } }
        GF::Perch { rel, look_time, looks } => {
            *look_time -= 1;
            if *look_time <= 0 { *looks -= 1; reset_look(m, rel, look_time); }
            let w = [m.pos[0] + rel[0], m.eye_y(), m.pos[2] + rel[1]];
            goals::set_look_at(m, w, 75.0, 40.0);                                // getMaxHeadYRot 75, getMaxHeadXRot 40
        }
        GF::Berries { mtb, waited } => {
            if mtb.reached { if *waited >= 40 { srv.fox_pick_berries(m, mtb.pos); } else { *waited += 1; } }
            else if m.rng.next_float() < 0.05 { /* the sniff sound */ }
            // MoveToBlockGoal.tick with acceptedDistance 2 and a new path every 100 tries
            let t = [mtb.pos[0], mtb.pos[1] + 1, mtb.pos[2]];
            let c = [t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5];
            if !(super::super::dist2(c, m.pos) < 4.0) {
                mtb.reached = false; mtb.try_ticks += 1;
                if mtb.try_ticks % 100 == 0 { srv.move_to_pos(m, [t[0] as f64 + 0.5, t[1] as f64, t[2] as f64 + 0.5], mtb.speed); }
            } else { mtb.reached = true; mtb.try_ticks -= 1; }
        }
    }
}
/// SleepGoal.canSleep: the countdown, then day, shelter above the box's top, nothing alertable, not in powder snow.
fn can_sleep(srv: &mut Server, m: &mut Mob, countdown: &mut i32) -> bool {
    if *countdown > 0 { *countdown -= 1; return false; }
    srv.is_day() && has_shelter(srv, m) && !alertable(srv, m)
}
/// FoxBehaviorGoal.hasShelter: no sky seen from the box's top (the sky light below 15) and a walk target value of at least 0.
fn has_shelter(srv: &mut Server, m: &Mob) -> bool {
    let b = m.bb();
    let p = [m.pos[0].floor() as i32, b[4].floor() as i32, m.pos[2].floor() as i32];
    let sky = crate::weather::can_see_sky(&mut srv.s, p);                    // LevelReader.canSeeSky: sky light 15 (glass lets it through; unit DT12)
    !sky && goals::walk_target(srv, m, p) >= 0.0
}
/// FoxBehaviorGoal.alertable: a living entity within 12 / 6 the fox would be alerted by (FoxAlertableEntitiesSelector: a hostile mob, or a
/// player not trusted that is not sneaking (ignoring sight)).
fn alertable(srv: &mut Server, m: &mut Mob) -> bool {
    let b = m.bb();
    let c = Cond { los: false, ..Cond::combat(12.0) };
    for l in srv.entities_in([b[0] - 12.0, b[1] - 6.0, b[2] - 12.0, b[3] + 12.0, b[4] + 6.0, b[5] + 12.0], Some(m.id)) {
        let hit = match l.kind { Some(k) => k.monster() || k == Kind::Wolf, None => !l.sneak && !trusts(m, l.id) };
        if hit && srv.cond_test(m, &c, &l) { return true; }
    }
    false
}
/// FoxEatBerriesGoal.isValidTarget: a sweet berry bush of age 2 or more, or cave vines with berries.
fn berries_at(srv: &Server, p: [i32; 3]) -> bool {
    let id = srv.s.blk(p[0], p[1], p[2]).unwrap_or(srv.d.air);
    let n = srv.d.block(id).name.as_str();
    if n == "sweet_berry_bush" { return srv.d.prop_any(id, "age").and_then(|a| a.parse::<i32>().ok()).map_or(false, |a| a >= 2); }
    matches!(n, "cave_vines" | "cave_vines_plant") && srv.d.prop_any(id, "berries").as_deref() == Some("true")
}

impl Server {
    /// Fox.finalizeSpawn: the type (the pack's), the baby from the third, setTargetGoals, the mouth's item, then AgeableMob's.
    pub fn fox_finalize(&mut self, m: &mut Mob, _reason: &str, group: &mut Option<super::super::spawn::Group>) {
        use super::super::spawn::Group;
        let b = self.ents.biomes.at(m.cell()).to_string();
        let mut ty = if snow_biome(&b) { 1 } else { 0 };
        let mut baby = false;
        match group { Some(Group::Herd { variant, count, .. }) => { ty = *variant; if *count >= 2 { baby = true; } } _ => { *group = Some(Group::Herd { count: 0, baby_chance: 0.05, should_spawn_baby: false, variant: ty }); } }
        st(m).variant = ty; m.dirty.own = true;
        if baby { self.set_age(m, -24000); }
        set_target_goals(m);
        let r = &mut self.s.rt.random;
        if r.next_float() < 0.2 {
            let f = r.next_float();
            let it = if f < 0.05 { "emerald" } else if f < 0.2 { "egg" } else if f < 0.4 { if r.next_bool() { "rabbit_foot" } else { "rabbit_hide" } } else if f < 0.6 { "wheat" } else if f < 0.8 { "leather" } else { "feather" };
            m.equip[0] = Some(Item::new(it, 1)); m.dirty.equip = true;
        }
        self.pet_ageable(m, group);
    }
    /// Fox.getBreedOffspring's type and FoxBreedGoal.breed's trust: the love causes of both parents.
    pub fn fox_offspring(&mut self, m: &mut Mob, o: &mut Mob, c: &mut Mob) {
        let v = if m.rng.next_bool() { pv(m).variant } else { pv(o).variant };
        st(c).variant = v; set_target_goals(c);
        let (a, b) = (m.own.love_cause, o.own.love_cause);
        if let Some(a) = a { add_trusted(c, a); }
        if let Some(b) = b { if Some(b) != a { add_trusted(c, b); } }
    }
    /// Fox.tick after super.tick: water or a target wakes it; water or sleep stops the sitting.
    pub fn fox_tick(&mut self, m: &mut Mob) {
        let bl = m.in_water;
        if bl || m.target.is_some() { set_flag(m, SLEEPING, false); }
        if bl || flag(m, SLEEPING) { set_flag(m, SITTING, false); }
    }
    /// Fox.aiStep before super.aiStep: ticksSinceEaten and the held food, the target's states, the sleeping fox's frozen input.
    pub fn fox_ai_step_pre(&mut self, m: &mut Mob) {
        if m.alive() {
            st(m).eaten += 1;
            let held = m.equip[0].as_ref().map(|i| i.id.clone()).unwrap_or_default();
            if edible(&held) && m.target.is_none() && m.ground && !flag(m, SLEEPING) {
                if pv(m).eaten > 600 {
                    // finishUsingItem: one eaten (the food's effects are not modelled)
                    if let Some(it) = m.equip[0].as_mut() { it.n -= 1; if it.n == 0 { m.equip[0] = None; } }
                    m.dirty.equip = true;
                    st(m).eaten = 0;
                } else if pv(m).eaten > 560 && m.rng.next_float() < 0.1 { self.ents.ev.push(super::super::track::Ev::Status(m.id, 45)); }
            }
            if m.target.and_then(|t| self.liv(t)).map_or(true, |l| !l.alive) { set_flag(m, CROUCHING, false); set_flag(m, INTERESTED, false); }
        }
        if flag(m, SLEEPING) { m.jumping = false; m.xxa = 0.0; m.zza = 0.0; }
    }
    /// Fox.aiStep after super.aiStep: the defending fox's aggro sound draw.
    pub fn fox_ai_step_post(&mut self, m: &mut Mob) { if flag(m, DEFENDING) { let _ = m.rng.next_float() < 0.05; } }
    /// FoxEatBerriesGoal.onReachedTarget (mobGriefing).
    fn fox_pick_berries(&mut self, m: &mut Mob, p: [i32; 3]) {
        if !self.rule("mobGriefing") { return; }
        let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
        let name = self.d.block(id).name.clone();
        if name == "sweet_berry_bush" {
            let age: i32 = self.d.prop_any(id, "age").and_then(|a| a.parse().ok()).unwrap_or(0);
            let mut j = 1 + self.s.rt.random.next_int_b(2) + if age == 3 { 1 } else { 0 };
            if m.equip[0].is_none() { m.equip[0] = Some(Item::new("sweet_berries", 1)); m.dirty.equip = true; j -= 1; }
            if j > 0 { self.pop(p, Item::new("sweet_berries", j as u32)); }
            if let Some(s2) = self.d.state_of("sweet_berry_bush", &[("age".to_string(), "1".to_string())]) { crate::redstone::level_set(&mut self.s, p, s2, 2); }
        } else if name == "cave_vines" || name == "cave_vines_plant" {
            // CaveVines.use: the berries drop (Block.popResource) and the state loses them
            self.pop(p, Item::new("glow_berries", 1));
            let props: Vec<(String, String)> = self.d.props_of_state(id).into_iter().map(|(k, v)| if k == "berries" { (k, "false".to_string()) } else { (k, v) }).collect();
            if let Some(s2) = self.d.state_of(&name, &props) { crate::redstone::level_set(&mut self.s, p, s2, 2); }
        }
    }
    /// Fox.dropAllDeathLoot: the mouth's item drops (with the equipment drop chance of 2 for an item it picked up: always here).
    pub fn fox_drop_held(&mut self, m: &mut Mob) { if let Some(it) = m.equip[0].take() { self.spawn_at_item(m, it, 0.0); m.dirty.equip = true; } }
}
