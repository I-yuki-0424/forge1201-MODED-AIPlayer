//! Unit DT11: what the server itself does with a player's body between the client's move packets (docs/proposed/fabric-engine/unit-DT11.md).
//! ServerGamePacketListenerImpl.tick runs ServerPlayer.doTick -> Player.tick -> LivingEntity.aiStep -> travel with no input (the server
//! player's xxa/zza are 0 and it never jumps by itself): the friction, gravity, water and lava drag of LivingEntity.travel move the player by
//! its own motion (Entity.move(SELF)), then the listener puts it back where the tick began (absMoveTo(firstGood)); what stays is the motion,
//! the on-ground flag, and what the move touched (stepOn, entityInside). Entity.move is shared with the client's moves (MoverType.PLAYER,
//! moving.rs): the stuck multiplier of cobwebs and berry bushes, the horizontal collision zeroing the motion, updateEntityAfterFallOn (the
//! slime and bed bounces), stepOn (magma, redstone ore, turtle eggs, the sculk shrieker), checkInsideBlocks (plates, tripwire, portals,
//! cactus, berry bush, cobweb, fire) and the block speed factor (soul sand, honey). Also LivingEntity.baseTick's air supply (drowning), the
//! in-wall suffocation and the hurt time.
//! Not modelled: the fluid current's push (Entity.updateFluidHeightAndDoFluidPushing), bubble columns, honey sliding, powder snow freezing
//! and walking, the elytra, creative flight (abilities.flying), the respiration enchantment's draw, Player.updatePlayerPose's box (only its eye
//! height for isInWall).
use super::mob::DEG;
use super::Server;
use crate::jrand::{mth_cos, mth_sin};

type Bx = [f64; 6];
fn hit(a: &Bx, b: &Bx) -> bool { (0..3).all(|k| a[k] < b[k + 3] && a[k + 3] > b[k]) }

impl Server {
    /// Entity.isInWater after updateInWaterStateAndDoFluidPushing and updateFluidOnEyes (the baseTick's start): touching water, the eye in
    /// it (the fluid's height in the eye's cell as a float, 8/9 for a source under air, above the eye's y).
    pub(super) fn player_fluids(&mut self, pi: usize) {
        let w = self.player_in_water(pi);
        let p = &self.players[pi];
        let d = p.eye()[1];
        let c = [p.pos[0].floor() as i32, d.floor() as i32, p.pos[2].floor() as i32];
        let eye = self.water_at(c) && {
            let h: f32 = if self.water_at([c[0], c[1] + 1, c[2]]) { 1.0 } else { self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop(b, "level")).and_then(|l| l.parse::<i32>().ok()).map_or(8.0f32 / 9.0, |l| if l == 0 || l >= 8 { 8.0f32 / 9.0 } else { (8 - l) as f32 / 9.0 }) };
            (c[1] as f32 + h) as f64 > d
        };
        let p = &mut self.players[pi];
        p.in_water = w; p.eye_water = eye;
        // updateInWaterStateAndDoWaterCurrentPushing: touching water resets the fall distance every base tick (unit DT13: the real server's 0 after a
        // client's sink packet, n3_dt13_sink; ServerPlayer.checkFallDamage is empty, so the server's own travel step adds nothing back)
        if w { p.fall = 0.0; }
    }
    /// LivingEntity.baseTick after Entity.baseTick: isInWall (1 in_wall damage), the air supply (one less a tick with the eye in water but not in a
    /// bubble column, drowning damage 2 when it reaches -20, then 0; out of water 4 more a tick up to 300), the hurt time counting down.
    pub(super) fn player_base_tick(&mut self, pi: usize) {
        if !self.players[pi].dead && self.player_in_wall(pi) { self.hurt(pi, 1.0, "in_wall"); }
        if self.players.get(pi).map_or(true, |p| p.dead) { return; }
        let p = &self.players[pi];
        let e = p.eye();
        let ec = [e[0].floor() as i32, e[1].floor() as i32, e[2].floor() as i32];
        if p.eye_water && self.name_at(ec) != "bubble_column" {
            let breathe = p.fx.has(super::effect::Eff::WaterBreathing) || p.fx.has(super::effect::Eff::ConduitPower) || p.gm == 1 || p.gm == 3;
            if !breathe {
                self.players[pi].air -= 1;
                if self.players[pi].air == -20 { self.players[pi].air = 0; self.hurt(pi, 2.0, "drown"); }
            }
        } else if p.air < 300 { self.players[pi].air = (p.air + 4).min(300); }
    }
    /// LivingEntity.baseTick's end: the hurt time counts down.
    pub(super) fn player_hurt_time(&mut self, pi: usize) { let p = &mut self.players[pi]; if p.hurt_time > 0 { p.hurt_time -= 1; } }
    /// Entity.isInWall: a suffocating block whose collision shape meets the 0.48 wide, 1.0E-6 high box at the eyes (not for spectators).
    fn player_in_wall(&self, pi: usize) -> bool {
        let p = &self.players[pi];
        if p.gm == 3 { return false; }
        let e = [p.pos[0], p.pos[1] + p.pose_eye, p.pos[2]];
        let b = [e[0] - 0.24, e[1] - 5.0e-7, e[2] - 0.24, e[0] + 0.24, e[1] + 5.0e-7, e[2] + 0.24];
        for y in b[1].floor() as i32..=b[4].floor() as i32 { for z in b[2].floor() as i32..=b[5].floor() as i32 { for x in b[0].floor() as i32..=b[3].floor() as i32 {
            if !self.bf([x, y, z]).suffocating { continue; }
            if self.boxes_at([x, y, z]).iter().any(|s| hit(&[s[0] + x as f64, s[1] + y as f64, s[2] + z as f64, s[3] + x as f64, s[4] + y as f64, s[5] + z as f64], &b)) { return true; }
        } } }
        false
    }
    /// The eye height of the pose Player.updatePlayerPose would give (only for isInWall; the body keeps its own box): the wanted pose (swimming,
    /// crouching, standing) when its box fits (Level.noCollision of the box less 1.0E-7), else crouching, else swimming (eyes 1.62, 1.27, 0.4).
    /// Player.tick's end: updatePlayerPose (kept as its eye height).
    pub(super) fn player_pose(&mut self, pi: usize) { let e = self.pose_eye(pi); self.players[pi].pose_eye = e; }
    fn pose_eye(&self, pi: usize) -> f64 {
        let p = &self.players[pi];
        let fits = |h: f64| self.no_collision(pi, &[p.pos[0] - 0.3 + 1e-7, p.pos[1] + 1e-7, p.pos[2] - 0.3 + 1e-7, p.pos[0] + 0.3 - 1e-7, p.pos[1] + h - 1e-7, p.pos[2] + 0.3 - 1e-7]);
        let want = if p.swim { (0.6, 0.4) } else if p.sneak { (1.5, 1.27) } else { (1.8, 1.62) };
        if p.gm == 3 || fits(want.0) { want.1 } else if fits(1.5) { 1.27 } else if fits(0.6) { 0.4 } else { p.pose_eye }
    }
    /// TeleportCommand.performTeleport after the teleport of a player (not fall flying): the motion's y zeroed and on the ground.
    pub(super) fn tp_landed(&mut self, pi: usize) { if let Some(p) = self.players.get_mut(pi) { p.vel[1] = 0.0; p.ground = true; } }
    /// LivingEntity.jumpFromGround for the jump handleMovePlayer infers: the motion's y the jump power (0.42 times the block's jump factor, plus
    /// jump boost), sprinting 0.2 more towards the look. Player.jumpFromGround's exhaustion is `jump_exhaustion`.
    pub(super) fn player_jump(&mut self, pi: usize) {
        let below = self.speed_cell(pi);
        let p = &self.players[pi];
        let jf = { let f = self.bf(p.pos.map(|v| v.floor() as i32)).jump; if f == 1.0 { self.bf(below).jump } else { f } };
        let boost = p.fx.amp(super::effect::Eff::JumpBoost).map_or(0.0, |a| 0.1 * (a + 1) as f32);
        let f = 0.42f32 * jf + boost;
        if f <= 1.0e-5 { return; }
        let p = &mut self.players[pi];
        p.vel[1] = f as f64;
        if p.sprint { let g = p.yaw as f32 * DEG; p.vel[0] += -mth_sin(g) as f64 * 0.2; p.vel[2] += mth_cos(g) as f64 * 0.2; }
    }
    /// getBlockPosBelowThatAffectsMyMovement (getOnPos(0.500001F)): the friction and speed factor's block.
    fn speed_cell(&self, pi: usize) -> [i32; 3] {
        let p = &self.players[pi];
        let y = (p.pos[1] - 0.500001f32 as f64).floor() as i32;
        match self.supporting_block(pi) { Some(c) => [c[0], y, c[2]], None => [p.pos[0].floor() as i32, y, p.pos[2].floor() as i32] }
    }
    /// LivingEntity.onClimbable for a player: the feet's block is climbable (ladders, vines, scaffolding) or an open trapdoor over a ladder.
    pub(super) fn player_climbing(&self, pi: usize) -> bool {
        let p = &self.players[pi];
        if p.gm == 3 { return false; }
        let c = p.pos.map(|v| v.floor() as i32);
        let n = self.name_at(c);
        crate::sim::shapeless_climb(&n) || matches!(n.as_str(), "ladder" | "scaffolding")
            || (n.ends_with("_trapdoor") && self.prop(c, "open") == "true" && self.name_at([c[0], c[1] - 1, c[2]]) == "ladder")
    }
    /// Entity.isFree: no collision and no liquid in the box moved by `d`.
    fn player_free(&self, pi: usize, d: [f64; 3]) -> bool {
        let p = &self.players[pi];
        let h = p.height();
        let b = [p.pos[0] - 0.3 + d[0], p.pos[1] + d[1], p.pos[2] - 0.3 + d[2], p.pos[0] + 0.3 + d[0], p.pos[1] + h + d[1], p.pos[2] + 0.3 + d[2]];
        if !self.no_collision(pi, &b) { return false; }
        for x in b[0].floor() as i32..b[3].ceil() as i32 { for y in b[1].floor() as i32..b[4].ceil() as i32 { for z in b[2].floor() as i32..b[5].ceil() as i32 { if self.bf([x, y, z]).fluid != 0 { return false; } } } }
        true
    }
    /// getFluidFallingAdjustedMovement.
    fn fluid_falling(&self, pi: usize, d: f64, falling: bool, v: [f64; 3]) -> [f64; 3] {
        if d == 0.0 || self.players[pi].sprint { return v; }
        let y = if falling && (v[1] - 0.005).abs() >= 0.003 && (v[1] - d / 16.0).abs() < 0.003 { -0.003 } else { v[1] - d / 16.0 };
        [v[0], y, v[2]]
    }
    /// Player.aiStep after the touches: playShoulderEntityAmbientSound(getShoulderEntityLeft()), then the right one. The shoulder tags are empty
    /// compounds, not null, and not "Silent", so each draws `level.random.nextInt(200)` (a parrot's sound only when one sits there and it is 0):
    /// two Level.random draws per living player per tick (found by the DT_TRACE of n3_fire: Player.aiStep -> playShoulderEntityAmbientSound).
    pub(super) fn player_shoulder_draws(&mut self, pi: usize) {
        if self.players[pi].dead { return; }                                     // (a dead player's aiStep is not modelled)
        self.s.rt.random.next_int_b(200);
        self.s.rt.random.next_int_b(200);
    }
    /// The physics part of ServerPlayer.doTick: LivingEntity.aiStep (motion components under 0.003 dropped, then travel with no input) and
    /// Player.travel (a swimmer's pull towards the look). The caller (conn_tick) moves the player back to firstGood afterwards.
    pub(super) fn player_travel(&mut self, pi: usize) {
        if self.players[pi].dead || self.players[pi].gm == 3 { return; }
        // ServerPlayer.travel: the movement statistics (and their exhaustion) of the server's own move
        let from = self.players[pi].pos;
        self.living_travel(pi);
        if self.players.get(pi).map_or(false, |p| !p.dead) { self.move_exhaustion(pi, from); }
    }
    fn living_travel(&mut self, pi: usize) {
        {
            let p = &mut self.players[pi];
            for k in 0..3 { if p.vel[k].abs() < 0.003 { p.vel[k] = 0.0; } }
            if p.fx.has(super::effect::Eff::SlowFalling) || p.fx.has(super::effect::Eff::Levitation) { p.fall = 0.0; }
        }
        // Player.travel: a swimmer is pulled towards its look's y
        if self.players[pi].swim {
            let p = &self.players[pi];
            let d = -mth_sin(p.pitch as f32 * DEG) as f64;
            let e = if d < -0.2 { 0.085 } else { 0.06 };
            let c = [p.pos[0].floor() as i32, (p.pos[1] + 1.0 - 0.1).floor() as i32, p.pos[2].floor() as i32];
            if d <= 0.0 || self.bf(c).fluid != 0 { let p = &mut self.players[pi]; p.vel[1] += (d - p.vel[1]) * e; }
        }
        let p = &self.players[pi];
        let mut d = 0.08f64;
        let bl = p.vel[1] <= 0.0;
        if bl && p.fx.has(super::effect::Eff::SlowFalling) { d = d.min(0.01); }
        if p.in_water {
            let e = p.pos[1];
            let f = if p.sprint { 0.9f32 } else { 0.8f32 };
            let v = p.vel; self.entity_move(pi, v, false);
            let mut v = self.players[pi].vel;
            if self.players[pi].hcoll && self.player_climbing(pi) { v[1] = 0.2; }
            let v = [v[0] * f as f64, v[1] * 0.8f32 as f64, v[2] * f as f64];
            let v = self.fluid_falling(pi, d, bl, v);
            self.players[pi].vel = v;
            if self.players[pi].hcoll && self.player_free(pi, [v[0], v[1] + 0.6f32 as f64 - self.players[pi].pos[1] + e, v[2]]) { self.players[pi].vel[1] = 0.3f32 as f64; }
        } else if self.player_in_lava(pi) {
            let e = p.pos[1];
            let v = p.vel; self.entity_move(pi, v, false);
            let v = self.players[pi].vel;
            let v = if self.player_lava_height(pi) <= 0.4 { let v = [v[0] * 0.5, v[1] * 0.8f32 as f64, v[2] * 0.5]; self.fluid_falling(pi, d, bl, v) } else { [v[0] * 0.5, v[1] * 0.5, v[2] * 0.5] };
            let mut v = v;
            if d != 0.0 { v[1] += -d / 4.0; }
            self.players[pi].vel = v;
            if self.players[pi].hcoll && self.player_free(pi, [v[0], v[1] + 0.6f32 as f64 - self.players[pi].pos[1] + e, v[2]]) { self.players[pi].vel[1] = 0.3f32 as f64; }
        } else {
            let bp = self.speed_cell(pi);
            let fr = self.bf(bp).friction;
            let fxx = if p.ground { fr * 0.91 } else { 0.91 };
            // handleRelativeFrictionAndCalculateMovement: moveRelative of no input, handleOnClimbable, the move
            if self.player_climbing(pi) {
                let p = &mut self.players[pi];
                p.fall = 0.0;
                let c = 0.15f32 as f64;
                let mut g = p.vel[1].max(-c);
                let c0 = p.pos.map(|v| v.floor() as i32);
                if g < 0.0 && self.name_at(c0) != "scaffolding" && self.players[pi].sneak { g = 0.0; }
                let p = &mut self.players[pi];
                p.vel = [p.vel[0].clamp(-c, c), g, p.vel[2].clamp(-c, c)];
            }
            let v = self.players[pi].vel; self.entity_move(pi, v, false);
            let mut v = self.players[pi].vel;
            if self.players[pi].hcoll && self.player_climbing(pi) { v[1] = 0.2; }
            let q = match self.players[pi].fx.amp(super::effect::Eff::Levitation) { Some(a) => v[1] + (0.05 * (a + 1) as f64 - v[1]) * 0.2, None => v[1] - d };
            self.players[pi].vel = [v[0] * fxx as f64, q * 0.98f32 as f64, v[2] * fxx as f64];
        }
    }
    /// The lava's height in the player's box (Entity.getFluidHeight(LAVA)): the highest lava surface above the feet among the cells it meets.
    fn player_lava_height(&self, pi: usize) -> f64 {
        let p = &self.players[pi];
        let b = [p.pos[0] - 0.3 + 0.001, p.pos[1] + 0.001, p.pos[2] - 0.3 + 0.001, p.pos[0] + 0.3 - 0.001, p.pos[1] + p.height() - 0.001, p.pos[2] + 0.3 - 0.001];
        let mut best = 0.0f64;
        for x in b[0].floor() as i32..b[3].ceil() as i32 { for y in b[1].floor() as i32..b[4].ceil() as i32 { for z in b[2].floor() as i32..b[5].ceil() as i32 {
            if self.name_at([x, y, z]) != "lava" { continue; }
            let h = if self.name_at([x, y + 1, z]) == "lava" { 1.0 } else { self.s.blk(x, y, z).and_then(|s| self.d.prop(s, "level")).and_then(|l| l.parse::<i32>().ok()).map_or(8.0f32 / 9.0, |l| if l == 0 || l >= 8 { 8.0f32 / 9.0 } else { (8 - l) as f32 / 9.0 }) as f64 };
            let top = y as f64 + h;
            if top >= b[1] { best = best.max(top - b[1]); }
        } } }
        best
    }
    /// Entity.move(MoverType.SELF or PLAYER, v) for a player: the stuck multiplier (it zeroes the motion), Player.maybeBackOffFromEdge, the
    /// collision, the position, the collision flags and the on-ground flag, the motion zeroed on a horizontal collision, the block under the feet's
    /// updateEntityAfterFallOn (slime, bed: a bounce unless sneaking; else the motion's y zeroed) when the y move was stopped, stepOn on the ground,
    /// checkInsideBlocks, the speed factor, and the fire ticks' reset outside fire.
    pub(super) fn entity_move(&mut self, pi: usize, v: [f64; 3], client: bool) {
        if self.players[pi].gm == 3 { let p = &mut self.players[pi]; for k in 0..3 { p.pos[k] += v[k]; } return; }
        let mut v = v;
        { let p = &mut self.players[pi]; let s = p.stuck; if s[0] * s[0] + s[1] * s[1] + s[2] * s[2] > 1.0e-7 { v = [v[0] * s[0], v[1] * s[1], v[2] * s[2]]; p.stuck = [0.0; 3]; p.vel = [0.0; 3]; } }
        let v = self.back_off(pi, v);
        let v32 = self.collide(pi, v);
        let p = &mut self.players[pi];
        if v32.iter().map(|x| x * x).sum::<f64>() > 1.0e-7 { for k in 0..3 { p.pos[k] += v32[k]; } }
        let eq = |a: f64, b: f64| (b - a).abs() < 1.0e-5f32 as f64;
        let (hx, hz) = (!eq(v[0], v32[0]), !eq(v[2], v32[2]));
        p.hcoll = hx || hz;
        p.conn.vcb = v[1] != v32[1] && v[1] < 0.0;
        p.ground = p.conn.vcb;
        if hx { p.vel[0] = 0.0; }
        if hz { p.vel[2] = 0.0; }
        if v[1] != v32[1] {
            let c = self.on_pos_legacy(pi);
            let n = self.name_at(c);
            let p = &mut self.players[pi];
            let bounce = if p.sneak { 0.0 } else if n == "slime_block" { 1.0 } else if n.ends_with("_bed") { 0.66f32 as f64 } else { 0.0 };
            if bounce == 0.0 { p.vel[1] = 0.0; } else if p.vel[1] < 0.0 { p.vel[1] = -p.vel[1] * bounce; }
        }
        if self.players[pi].ground { self.player_step_on(pi); }
        self.player_inside(pi, client);
        let h = self.player_speed_factor(pi) as f64;
        let p = &mut self.players[pi];
        p.vel[0] *= h; p.vel[2] *= h;
    }
    /// Block.stepOn of the block under the feet (getOnPosLegacy, 0.2 below): the sculk shrieker, turtle eggs (mob/u15.rs), magma (1 hot_floor
    /// damage unless stepping carefully), redstone ore (lit unless stepping carefully: RedStoneOreBlock.interact).
    fn player_step_on(&mut self, pi: usize) {
        let p = self.players[pi].pos;
        let c = [p[0].floor() as i32, (p[1] - 0.2).floor() as i32, p[2].floor() as i32];
        let n = self.name_at(c);
        let sneak = self.players[pi].sneak;
        match n.as_str() {
            "sculk_shrieker" => self.try_shriek(c, Some(pi)),
            "turtle_egg" => self.turtle_egg_step_on(super::mob::u15::Who::Player { sneak }, c),
            "magma_block" if !sneak => self.hurt(pi, 1.0, "hot_floor"),
            "redstone_ore" | "deepslate_redstone_ore" if !sneak && self.prop(c, "lit") != "true" => {
                self.set_props(c, &[("lit", "true".to_string())]);
            }
            _ => {}
        }
    }
    /// Entity.checkInsideBlocks after a move (the box less 1.0E-7): pressure plates and tripwire, portals, cactus (1 cactus damage), the sweet
    /// berry bush (stuck 0.8, 0.75, 0.8; 1 damage at age > 0 when the move since the last level tick was 0.003 or more on x or z), the cobweb
    /// (stuck 0.25, 0.05, 0.25); then fire and campfires (burn.rs). Stuck resets the fall distance (makeStuckInBlock).
    fn player_inside(&mut self, pi: usize, _client: bool) {
        self.sync_bodies();
        let b = self.box_at_pos(pi);
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            if self.players.get(pi).map_or(true, |p| p.dead) { return; }
            let n = self.name_at([x, y, z]);
            if crate::redstone::triggers(&n) { crate::redstone::inside_cell(&mut self.s, [x, y, z]); }
            match n.as_str() {
                // NetherPortalBlock / EndPortalBlock / EndGatewayBlock.entityInside (portal.rs)
                "nether_portal" | "end_portal" | "end_gateway" => self.portal_inside(pi, [x, y, z], b),
                "cactus" => self.hurt(pi, 1.0, "cactus"),
                // BigDripleafBlock.entityInside (redstone.rs)
                "big_dripleaf" => { let (g, py) = (self.players[pi].ground, self.players[pi].pos[1]); crate::redstone::dripleaf_tilt(&mut self.s, [x, y, z], g, py); }
                "cobweb" => { let p = &mut self.players[pi]; p.fall = 0.0; p.stuck = [0.25, 0.05f32 as f64, 0.25]; }
                // PowderSnowBlock.entityInside: stuck (0.9, 1.5, 0.9) with the feet in powder snow (unit DT12; a burning player's melting: not modelled)
                "powder_snow" => { let f = self.players[pi].pos.map(|v| v.floor() as i32); if self.name_at(f) == "powder_snow" { let p = &mut self.players[pi]; p.fall = 0.0; p.stuck = [0.9f32 as f64, 1.5, 0.9f32 as f64]; } }
                "sweet_berry_bush" => {
                    { let p = &mut self.players[pi]; p.fall = 0.0; p.stuck = [0.8f32 as f64, 0.75, 0.8f32 as f64]; }
                    let p = &self.players[pi];
                    if self.prop([x, y, z], "age") != "0" && (p.pos[0] != p.old_pos[0] || p.pos[2] != p.old_pos[2]) {
                        let (dx, dz) = ((p.pos[0] - p.old_pos[0]).abs(), (p.pos[2] - p.old_pos[2]).abs());
                        if dx >= 0.003 || dz >= 0.003 { self.hurt(pi, 1.0, "sweet_berry_bush"); }
                    }
                }
                _ => {}
            }
        } } }
        // fire and campfires inside, the fire count's reset and extinguishing (burn.rs)
        if self.players.get(pi).map_or(false, |p| !p.dead) { self.player_move_fire(pi); }
    }
    fn box_at_pos(&self, pi: usize) -> Bx { let p = &self.players[pi]; let h = p.height(); [p.pos[0] - 0.3, p.pos[1], p.pos[2] - 0.3, p.pos[0] + 0.3, p.pos[1] + h, p.pos[2] + 0.3] }
    /// Entity.getBlockSpeedFactor: the feet's block's (soul sand, honey 0.4), else when it is 1 (and not water or a bubble column) the block below's.
    fn player_speed_factor(&self, pi: usize) -> f32 {
        let c = self.players[pi].pos.map(|v| v.floor() as i32);
        let f = self.bf(c).speed;
        let n = self.name_at(c);
        if n == "water" || n == "bubble_column" { return f; }
        if f == 1.0 { self.bf(self.speed_cell(pi)).speed } else { f }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, put, q, world};
    fn mv(s: &mut super::Server, x: f64, y: f64, z: f64, ground: bool) { q(s, &format!(r#"{{"op":"move","p":"A","x":{},"y":{},"z":{},"ground":{}}}"#, x, y, z, ground)); }
    /// The real server (scripts/dt n3_stand): a player standing on the ground keeps a motion of (0, -0.0784, 0) from the server's own travel.
    #[test]
    fn dt11_standing_player_keeps_the_gravity_motion() {
        let mut s = world();
        for _ in 0..3 { mv(&mut s, 0.5, 64.0, 0.5, true); q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[0].vel[1], -0.0784000015258789);
        assert_eq!(s.players[0].pos, [0.5, 64.0, 0.5]);
    }
    /// SlimeBlock.updateEntityAfterFallOn: the server's own move lands on slime and turns the motion up; the position goes back to firstGood.
    #[test]
    fn dt11_slime_bounces_the_server_motion() {
        let mut s = world();
        cmd(&mut s, "setblock 0 63 0 minecraft:slime_block");
        put(&mut s, 0, 0.5, 64.0, 0.5);
        s.players[0].vel = [0.0, -0.6, 0.0]; s.players[0].ground = false;
        q(&mut s, r#"{"op":"tick"}"#);
        assert!(s.players[0].vel[1] > 0.4, "{:?}", s.players[0].vel);
        assert_eq!(s.players[0].pos, [0.5, 64.0, 0.5]);
    }
    /// LivingEntity.baseTick: the air goes down one a tick with the eyes in water, 4 up a tick out of it.
    #[test]
    fn dt11_air_supply_under_water() {
        let mut s = world();
        cmd(&mut s, "fill -1 64 -1 1 66 1 minecraft:water");
        for _ in 0..10 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[0].air, 290);
        cmd(&mut s, "fill -1 64 -1 1 66 1 minecraft:air");
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.players[0].air, 294);
    }
    /// The hurt time is 10 after a full hit and counts down in the base tick.
    #[test]
    fn dt11_hurt_time_after_a_hit() {
        let mut s = world();
        s.players[0].spawn_invulnerable = 0;
        s.hurt(0, 2.0, "cactus");
        assert_eq!(s.players[0].hurt_time, 10);
        for _ in 0..4 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[0].hurt_time, 6);
    }
    /// A sprint jump: the motion's y 0.42 and 0.2 towards the look (yaw -90: +x).
    #[test]
    fn dt11_sprint_jump_impulse() {
        let mut s = world();
        q(&mut s, r#"{"op":"tick"}"#);
        q(&mut s, r#"{"op":"action","p":"A","a":3}"#);
        s.players[0].yaw = -90.0; s.players[0].ground = true;
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64.42,"z":0.5,"yaw":-90,"pitch":0,"ground":false}"#);
        assert!((s.players[0].vel[1] - 0.41999998688697815).abs() < 1e-12 && (s.players[0].vel[0] - 0.2).abs() < 1e-6, "{:?}", s.players[0].vel);
    }
}
#[cfg(test)]
mod dt11_more {
    use super::super::tests::{cmd, put, q, world};
    /// BigDripleafBlock: a player standing on the leaf tilts it UNSTABLE, PARTIAL 10 ticks later, FULL 10 after that (the real server: tilt=full
    /// with its tick 92 ticks away after 30 ticks, scripts/dt n3_dripleaf).
    #[test]
    fn dt11_dripleaf_tilts_under_a_player() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:big_dripleaf[facing=west]");
        put(&mut s, 0, 1.5, 64.9375, 0.5);
        s.players[0].ground = true;
        q(&mut s, r#"{"op":"tick"}"#);
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.prop([1, 64, 0], "tilt"), "unstable", "the server's own move lands on the leaf");
        for _ in 0..10 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.prop([1, 64, 0], "tilt"), "partial");
    }
    /// Entity.isInWall reads the pose of the last tick: the first tick with a block at the head hurts, then the swimming pose (eyes 0.4) fits.
    #[test]
    fn dt11_in_wall_once_then_the_crawling_pose() {
        let mut s = world();
        s.players[0].spawn_invulnerable = 0;
        q(&mut s, r#"{"op":"tick"}"#);
        cmd(&mut s, "setblock 0 65 0 minecraft:stone");
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.players[0].hp, 19.0);
        assert_eq!(s.players[0].pose_eye, 0.4);
        for _ in 0..30 { q(&mut s, r#"{"op":"tick"}"#); }
        assert!(s.players[0].hp >= 19.0);
    }
}
#[cfg(test)]
mod dt11_draws {
    use super::super::tests::world;
    use crate::jrand::JRandom;
    /// Player.aiStep's two playShoulderEntityAmbientSound calls: two Level.random nextInt(200) draws a tick (the real server's trace, n3_fire).
    #[test]
    fn dt11_shoulder_sounds_draw_level_random_twice() {
        let mut s = world();
        s.s.rt.random = JRandom::new(5);
        s.player_shoulder_draws(0);
        let mut r = JRandom::new(5);
        r.next_int_b(200); r.next_int_b(200);
        assert_eq!(s.s.rt.random.next_int(), r.next_int());
    }
}
