//! A player's movement as the server accepts it: ServerGamePacketListenerImpl.handleMovePlayer for a player on foot (1.21.1), its connection tick
//! and teleports. The client reports a position; the server runs `Player.move(PLAYER, position - lastGood)` through the collision rules
//! (Entity.collide: box against the block shapes, step-up of 0.6, a sneaking player kept on the edge), refuses a move that is too fast ("moved
//! too quickly": more than 100 (300 with an elytra) squared blocks from where the tick began, per packet since the last tick) or ends more than 0.25
//! blocks from the position the collision allows ("moved wrongly") or inside a block it was not in before, answers a refusal with a teleport to
//! the last position and waits for its confirmation (moves are ignored meanwhile; a move 20 ticks after it resends it), and kicks a player that
//! hovers more than 80 ticks (unless allow-flight, the test profile's setting: SIM_ALLOW_FLIGHT=0 turns it off) or sends NaN.
//!
//! Not modelled: the server player's own motion (`getDeltaMovement` is 0 in the speed test: it is at most a jump's 0.2 squared blocks against 100),
//! entities that collide (boats, shulkers), the world border, riding, sleeping, the elytra (command 8 is not handled, so the 300 limit never
//! applies), the cobweb and honey slow-down of `Player.move`, the fall-distance clip through climbable blocks over a move of a block or more, and
//! creative flight (creative and spectator players are not kept on an edge).
use super::Server;
use crate::json::J;
use crate::physics::collide_with_shapes;

type Bx = [f64; 6];
/// `1.0E-5F` as the double the game computes with.
const DEFLATE: f64 = 1.0e-5f32 as f64;
/// The step height attribute (generic.step_height 0.6) as the float `maxUpStep()` returns.
const STEP: f32 = 0.6;

fn intersects(a: &Bx, b: &Bx) -> bool { (0..3).all(|k| a[k] < b[k + 3] && a[k + 3] > b[k]) }
fn shifted(b: &Bx, d: [f64; 3]) -> Bx { [b[0] + d[0], b[1] + d[1], b[2] + d[2], b[3] + d[0], b[4] + d[1], b[5] + d[2]] }
/// AABB.expandTowards.
fn expand(b: &Bx, d: [f64; 3]) -> Bx { let mut o = *b; for k in 0..3 { if d[k] < 0.0 { o[k] += d[k]; } else { o[k + 3] += d[k]; } } o }
fn deflate(b: &Bx, e: f64) -> Bx { [b[0] + e, b[1] + e, b[2] + e, b[3] - e, b[4] - e, b[5] - e] }
/// Math.signum: 0 for 0.
fn sig(x: f64) -> f64 { if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 } }
/// Mth.wrapDegrees (float).
fn wrap_degrees(a: f32) -> f32 { let mut f = a % 360.0; if f >= 180.0 { f -= 360.0; } if f < -180.0 { f += 360.0; } f }
fn is_air(n: &str) -> bool { matches!(n, "air" | "cave_air" | "void_air") }

impl Server {
    /// The player's bounding box (0.6 wide, the pose's height) at `pos`.
    fn box_at(&self, pi: usize, pos: [f64; 3]) -> Bx { let h = self.players[pi].height(); [pos[0] - 0.3, pos[1], pos[2] - 0.3, pos[0] + 0.3, pos[1] + h, pos[2] + 0.3] }
    /// Level.getBlockCollisions(player, bx): the collision shape (as its boxes, for the player's EntityCollisionContext: scaffolding and powder
    /// snow depend on its height and sneaking, serve/ctx.rs) of every cell with a shape that intersects `bx`; cells of unloaded chunks and outside
    /// the world have none.
    fn cell_shapes(&self, pi: usize, bx: &Bx) -> Vec<Vec<Bx>> {
        let ctx = self.player_ctx(pi);
        let (lo, hi) = (|v: f64| (v - 1e-7).floor() as i32, |v: f64| (v + 1e-7).floor() as i32);
        let mut out = vec![];
        for cy in lo(bx[1]) - 1..=hi(bx[4]) { for cz in lo(bx[2])..=hi(bx[5]) { for cx in lo(bx[0])..=hi(bx[3]) {
            let Some(b) = self.s.blk(cx, cy, cz) else { continue };
            let bl = self.d.block(b);
            if bl.coll == crate::data::NO_SHAPE && bl.kind != crate::data::Kind::Solid && !super::ctx::Ctx::dynamic(&self.d, b) { continue; }
            let boxes: Vec<Bx> = self.boxes_for([cx, cy, cz], &ctx).iter().map(|s| shifted(s, [cx as f64, cy as f64, cz as f64])).collect();
            if boxes.iter().any(|s| intersects(s, bx)) { out.push(boxes); }
        } } }
        out
    }
    /// Level.noCollision(player, box): no block shape intersects the box.
    fn no_collision(&self, pi: usize, bx: &Bx) -> bool { self.cell_shapes(pi, bx).is_empty() }
    /// Player.canFallAtLeast: nothing solid in the column `f` below the feet, shifted by (dx, dz).
    fn can_fall_at_least(&self, pi: usize, dx: f64, dz: f64, f: f32) -> bool {
        let b = self.box_at(pi, self.players[pi].pos);
        self.no_collision(pi, &[b[0] + dx, b[1] - f as f64 - DEFLATE, b[2] + dz, b[3] + dx, b[1], b[5] + dz])
    }
    /// Player.maybeBackOffFromEdge (Entity.move, MoverType.PLAYER): a sneaking player standing above ground does not walk off an edge: the move
    /// is shortened in 0.05 steps while the box would be over a drop of the step height.
    fn back_off(&self, pi: usize, v: [f64; 3]) -> [f64; 3] {
        let p = &self.players[pi];
        // Player.isAboveGround
        let above = p.ground || ((p.fall as f32) < STEP && !self.can_fall_at_least(pi, 0.0, 0.0, STEP - p.fall as f32));
        if p.gm == 1 || p.gm == 3 || v[1] > 0.0 || !p.sneak || !above { return v; }
        let (mut d, mut e) = (v[0], v[2]);
        let (h, i) = (sig(d) * 0.05, sig(e) * 0.05);
        while d != 0.0 && self.can_fall_at_least(pi, d, 0.0, STEP) { if d.abs() <= 0.05 { d = 0.0; break; } d -= h; }
        while e != 0.0 && self.can_fall_at_least(pi, 0.0, e, STEP) { if e.abs() <= 0.05 { e = 0.0; break; } e -= i; }
        while d != 0.0 && e != 0.0 && self.can_fall_at_least(pi, d, e, STEP) {
            if d.abs() <= 0.05 { d = 0.0; } else { d -= h; }
            if e.abs() <= 0.05 { e = 0.0; } else { e -= i; }
        }
        [d, v[1], e]
    }
    /// Entity.collide: the move `v` of the player's box against the block shapes (y, then the longer horizontal axis first), and when it was stopped
    /// horizontally while on the ground or landing, the step-up: the highest shape edges within 0.6 above the feet tried in rising order, the first
    /// that gets further horizontally taken.
    fn collide(&self, pi: usize, v: [f64; 3]) -> [f64; 3] {
        let bx = self.box_at(pi, self.players[pi].pos);
        let flat = |c: &Vec<Vec<Bx>>| -> Vec<Bx> { c.iter().flatten().copied().collect() };
        let v32 = if v.iter().map(|x| x * x).sum::<f64>() == 0.0 { v } else { collide_with_shapes(v, bx, &flat(&self.cell_shapes(pi, &expand(&bx, v)))) };
        let (bl, bl2, bl3) = (v[0] != v32[0], v[1] != v32[1], v[2] != v32[2]);
        let bl4 = bl2 && v[1] < 0.0;
        if STEP > 0.0 && (bl4 || self.players[pi].ground) && (bl || bl3) {
            let b2 = if bl4 { shifted(&bx, [0.0, v32[1], 0.0]) } else { bx };
            let mut b3 = expand(&b2, [v[0], STEP as f64, v[2]]);
            if !bl4 { b3 = expand(&b3, [0.0, -DEFLATE, 0.0]); }
            let cells = self.cell_shapes(pi, &b3);
            let list = flat(&cells);
            let f = v32[1] as f32;
            // collectCandidateStepUpHeights: the shape's Y coordinates above the box's feet, as floats, but not the one the y move reached
            let mut hs: Vec<f32> = vec![];
            for s in &list { for y in [s[1], s[4]] { let h = (y - b2[1]) as f32; if !(h < 0.0) && h != f && h <= STEP && !hs.contains(&h) { hs.push(h); } } }
            hs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for g in hs {
                let v33 = collide_with_shapes([v[0], g as f64, v[2]], b2, &list);
                if v33[0] * v33[0] + v33[2] * v33[2] > v32[0] * v32[0] + v32[2] * v32[2] { return [v33[0], v33[1] - (bx[1] - b2[1]), v33[2]]; }
            }
        }
        v32
    }
    /// Entity.move(MoverType.PLAYER, v) for a player: the move through `back_off` and `collide`, the position, and verticalCollisionBelow (the
    /// onGround flag it sets is the client's again afterwards; ServerPlayer.checkFallDamage does nothing). A spectator has no physics.
    fn player_move(&mut self, pi: usize, v: [f64; 3]) {
        if self.players[pi].gm == 3 { let p = &mut self.players[pi]; for k in 0..3 { p.pos[k] += v[k]; } return; }
        let v = self.back_off(pi, v);
        let v32 = self.collide(pi, v);
        let p = &mut self.players[pi];
        if v32.iter().map(|x| x * x).sum::<f64>() > 1.0e-7 { for k in 0..3 { p.pos[k] += v32[k]; } }
        p.conn.vcb = v[1] != v32[1] && v[1] < 0.0;
        p.ground = p.conn.vcb;
    }
    /// AABB cells of `Level.getBlockStates` are all air (ServerGamePacketListenerImpl.noBlocksAround): the box grown 0.0625 and 0.55 downwards.
    fn no_blocks_around(&self, pi: usize) -> bool {
        let b = self.box_at(pi, self.players[pi].pos);
        let (x0, y0, z0, x1, y1, z1) = ((b[0] - 0.0625).floor() as i32, (b[1] - 0.0625 - 0.55).floor() as i32, (b[2] - 0.0625).floor() as i32, (b[3] + 0.0625).floor() as i32, (b[4] + 0.0625).floor() as i32, (b[5] + 0.0625).floor() as i32);
        (y0..=y1).all(|y| (z0..=z1).all(|z| (x0..=x1).all(|x| self.s.blk(x, y, z).map_or(true, |_| is_air(&self.name_at([x, y, z]))))))
    }
    /// A cell with water in it (the water fluid: the block, a bubble column, kelp and seagrass, or a waterlogged block).
    pub fn water_at(&self, c: [i32; 3]) -> bool {
        let n = self.name_at(c);
        matches!(n.as_str(), "water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || self.s.blk(c[0], c[1], c[2]).map_or(false, |b| self.d.prop(b, "waterlogged") == Some("true"))
    }
    /// Entity.updateSwimming: a swimmer keeps swimming while sprinting in water; others start sprinting with the eyes under water in a water cell.
    /// Player.updatePlayerPose then gives the 0.6 high swimming box (the pose follows the next tick).
    pub fn update_swimming(&mut self, pi: usize) {
        let p = &self.players[pi];
        let (pos, h, sprint, swim) = (p.pos, p.height(), p.sprint, p.swim);
        let cell = |y: f64| [pos[0].floor() as i32, y.floor() as i32, pos[2].floor() as i32];
        let in_water = self.water_at(cell(pos[1] + 0.001)) || self.water_at(cell(pos[1] + h - 0.001)) || self.water_at(cell(pos[1] + h / 2.0));
        let under = in_water && self.water_at(cell(p.eye()[1]));
        self.players[pi].swim = if swim { sprint && in_water } else { sprint && under && self.water_at(cell(pos[1])) };
    }

    // ---- the connection ----
    /// ServerGamePacketListenerImpl.resetPosition: firstGood and lastGood are the player's position.
    pub(super) fn reset_position(&mut self, pi: usize) { let p = &mut self.players[pi]; p.conn.first_good = p.pos; p.conn.last_good = p.pos; }
    /// Entity.absRotateTo: the yaw modulo 360, the pitch clamped and modulo 360 (floats).
    fn abs_rotate(&mut self, pi: usize, yaw: f64, pitch: f64) { let p = &mut self.players[pi]; p.yaw = (yaw as f32 % 360.0) as f64; p.pitch = ((pitch.clamp(-90.0, 90.0) as f32) % 360.0) as f64; }
    /// ServerGamePacketListenerImpl.teleport (no relative flags): the player goes to the position (absMoveTo), the client is sent it with the next
    /// teleport id and moves are ignored until it confirms (awaitingPositionFromClient). Unlike ServerPlayer.teleportTo it keeps the fall distance.
    pub fn conn_teleport(&mut self, pi: usize, x: f64, y: f64, z: f64, yaw: f64, pitch: f64) {
        let p = &mut self.players[pi];
        let (cx, cz) = (x.clamp(-3.0e7, 3.0e7), z.clamp(-3.0e7, 3.0e7));
        p.pos = [cx, y, cz];
        let id = p.next_tp; p.next_tp += 1; p.tp_wait = Some(id);
        p.conn.awaiting = [x, y, z]; p.conn.tp_time = p.conn.tick;
        self.abs_rotate(pi, yaw, pitch);
        self.send(pi, "position", J::o(vec![("x", J::n(x)), ("y", J::n(y)), ("z", J::n(z)), ("yaw", J::n(yaw)), ("pitch", J::n(pitch)), ("flags", J::n(0)), ("teleportId", J::n(id))]));
    }
    /// handleAcceptTeleportPacket: the id of the last teleport moves the player to the awaited position and makes it the last good one; a second
    /// confirmation of it is a protocol error.
    pub fn accept_teleport(&mut self, pi: usize, id: i32) {
        if id != self.players[pi].next_tp - 1 { return; }
        if self.players[pi].tp_wait.is_none() { return self.kick(pi, "multiplayer.disconnect.invalid_player_movement"); }
        let (yaw, pitch) = (self.players[pi].yaw, self.players[pi].pitch);
        let a = self.players[pi].conn.awaiting;
        self.players[pi].pos = [a[0].clamp(-3.0e7, 3.0e7), a[1], a[2].clamp(-3.0e7, 3.0e7)];
        self.abs_rotate(pi, yaw, pitch);
        let p = &mut self.players[pi];
        p.conn.last_good = a; p.tp_wait = None;
    }
    /// ServerGamePacketListenerImpl.disconnect: the player gets the reason (a translation key) and is gone from the server at once.
    pub fn kick(&mut self, pi: usize, key: &str) {
        self.send(pi, "kick", J::o(vec![("translate", J::st(key))]));
        self.close_menu(pi, false); self.info_leave(pi); self.players.remove(pi);
    }
    /// updateAwaitingTeleport: true while a teleport is awaited (the move is ignored); 20 ticks after it was sent it is sent again.
    fn updating_teleport(&mut self, pi: usize) -> bool {
        if self.players[pi].tp_wait.is_none() { let p = &mut self.players[pi]; p.conn.tp_time = p.conn.tick; return false; }
        if self.players[pi].conn.tick - self.players[pi].conn.tp_time > 20 {
            let (a, yaw, pitch) = (self.players[pi].conn.awaiting, self.players[pi].yaw, self.players[pi].pitch);
            self.conn_teleport(pi, a[0], a[1], a[2], yaw, pitch);
        }
        true
    }
    /// ServerGamePacketListenerImpl.tick after the acknowledgement: resetPosition, ServerPlayer.doTick (`food_phase`), tickCount, the move packets
    /// counted as known, and the floating check: a player hovering (clientIsFloating) for more than 80 ticks is kicked. False when it was kicked.
    pub fn conn_tick(&mut self, pi: usize) -> bool {
        self.reset_position(pi);
        self.food_phase(pi);
        let p = &mut self.players[pi];
        p.conn.tick += 1; p.conn.known = p.conn.moves;
        if p.conn.floating && !p.dead {
            p.conn.air_ticks += 1;
            // getMaximumFlyingTicks: ceil(80 * max(0.08 / gravity, 1)) with the player's gravity 0.08
            if p.conn.air_ticks > 80 { self.kick(pi, "multiplayer.disconnect.flying"); return false; }
        } else { p.conn.floating = false; p.conn.air_ticks = 0; }
        // Entity.handlePortal in the player's baseTick (portal.rs): false when it went to another level
        !self.portal_tick(pi)
    }

    /// ServerGamePacketListenerImpl.handleMovePlayer: see the module comment. `q` carries the packet's x, y, z (absent: the player's own), yaw and
    /// pitch (absent likewise) and the ground flag.
    pub(super) fn moved(&mut self, pi: usize, q: &J) {
        let get = |k: &str, d: f64| if q.get(k).is_null() { d } else { q.get(k).f() };
        let cur = self.players[pi].pos;
        let (x, y, z) = (get("x", cur[0]), get("y", cur[1]), get("z", cur[2]));
        let (yaw, pitch) = (get("yaw", self.players[pi].yaw), get("pitch", self.players[pi].pitch));
        let client_ground = if q.get("ground").is_null() { self.players[pi].ground } else { q.get("ground").b() };
        // containsInvalidValues
        if x.is_nan() || y.is_nan() || z.is_nan() || !(yaw as f32).is_finite() || !(pitch as f32).is_finite() { return self.kick(pi, "multiplayer.disconnect.invalid_player_movement"); }
        if self.players[pi].conn.tick == 0 { self.reset_position(pi); }
        if self.updating_teleport(pi) { return; }
        if self.ride_look(pi, yaw, pitch) { return; }
        let (d, e, f) = (x.clamp(-3.0e7, 3.0e7), y.clamp(-2.0e7, 2.0e7), z.clamp(-3.0e7, 3.0e7));
        let (g, h) = (wrap_degrees(yaw as f32) as f64, wrap_degrees(pitch as f32) as f64);
        let [i, j, k] = self.players[pi].pos;
        let fg = self.players[pi].conn.first_good;
        let (mut l, mut m, mut n) = (d - fg[0], e - fg[1], f - fg[2]);
        // "moved too quickly": the squared distance from where the tick began (less the player's own motion, taken as 0) over 100 per move packet since
        // the last tick (a burst of more than 5 counts as one); only while the game runs normally
        if !self.frozen {
            let c = &mut self.players[pi].conn;
            c.moves += 1;
            let mut cnt = c.moves - c.known;
            if cnt > 5 { cnt = 1; }
            if l * l + m * m + n * n - 0.0 > 100.0 * cnt as f64 {
                let (yw, pt) = (self.players[pi].yaw, self.players[pi].pitch);
                return self.conn_teleport(pi, i, j, k, yw, pt);
            }
        }
        let old = self.box_at(pi, [i, j, k]);
        let lg = self.players[pi].conn.last_good;
        l = d - lg[0]; m = e - lg[1]; n = f - lg[2];
        let rising = m > 0.0;
        // Player.jumpFromGround (food exhaustion; the motion it sets is not modelled)
        if self.players[pi].ground && !client_ground && rising { self.jump_exhaustion(pi); }
        let was_vcb = self.players[pi].conn.vcb;
        self.player_move(pi, [l, m, n]);
        // Entity.move ends with checkInsideBlocks (not for spectators: noPhysics): pressure plates and tripwire under the moved box
        if self.players[pi].gm != 3 {
            self.sync_bodies();
            let b = self.box_at(pi, self.players[pi].pos);
            for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
                if crate::redstone::triggers(&self.name_at([x, y, z])) { crate::redstone::inside_cell(&mut self.s, [x, y, z]); }
                // NetherPortalBlock / EndPortalBlock / EndGatewayBlock.entityInside (portal.rs)
                if matches!(self.s.name(x, y, z), "nether_portal" | "end_portal" | "end_gateway") { self.portal_inside(pi, [x, y, z], b); }
            } } }
            // fire and campfires inside, the fire count's reset and extinguishing (burn.rs)
            self.player_move_fire(pi);
            // Block.stepOn on the ground: SculkShriekerBlock.stepOn -> tryShriek for the player (getOnPosLegacy: 0.2 below the feet)
            if self.players[pi].ground {
                let p = self.players[pi].pos;
                let c = [p[0].floor() as i32, (p[1] - 0.2).floor() as i32, p[2].floor() as i32];
                if self.name_at(c) == "sculk_shrieker" { self.try_shriek(c, Some(pi)); }
                // TurtleEggBlock.stepOn (mob/u15.rs)
                if self.name_at(c) == "turtle_egg" { let sneak = self.players[pi].sneak; self.turtle_egg_step_on(super::mob::u15::Who::Player { sneak }, c); }
            }
        }
        // `m` is zeroed by the game's test `m > -0.5 || m < 0.5` (always true): only the horizontal error counts
        let pos = self.players[pi].pos;
        let (l2, n2) = (d - pos[0], f - pos[2]);
        let gm = self.players[pi].gm;
        let wrong = l2 * l2 + n2 * n2 > 0.0625 && gm != 1 && gm != 3;
        let ok = gm == 3 || ((!wrong || !self.no_collision(pi, &old)) && !self.colliding_anything_new(pi, &old, self.box_at(pi, [d, e, f])));
        if ok {
            self.players[pi].pos = [d, e, f];
            self.abs_rotate(pi, g, h);
            self.players[pi].conn.floating = !was_vcb && gm != 3 && gm != 1 && !self.allow_flight && self.no_blocks_around(pi);
            let p = &mut self.players[pi];
            p.ground = client_ground;
            let dy = p.pos[1] - j;
            self.check_fall(pi, dy, client_ground);
            if rising { self.players[pi].fall = 0.0; }
            self.move_exhaustion(pi, [i, j, k]);
            self.players[pi].conn.last_good = self.players[pi].pos;
        } else {
            self.conn_teleport(pi, i, j, k, g, h);
            self.check_fall(pi, 0.0, client_ground);
        }
    }
    /// isPlayerCollidingWithAnythingNew: a shape at the new position (the box `nb`) that does not touch the old box (both grown smaller by 1.0E-5):
    /// a block the player was not already inside.
    fn colliding_anything_new(&self, pi: usize, old: &Bx, nb: Bx) -> bool {
        let o = deflate(old, DEFLATE);
        self.cell_shapes(pi, &deflate(&nb, DEFLATE)).iter().any(|shape| !shape.iter().any(|b| intersects(b, &o)))
    }
    /// ServerPlayer.doCheckFallDamage -> Entity.checkFallDamage: touching water, a climbable block or a cobweb resets the fall; on the ground the
    /// block under the feet takes the fall (`land`: its fallOn and the damage); in the air a move down adds to it (as a float). Creative and spectator
    /// players have no fall.
    fn check_fall(&mut self, pi: usize, dy: f64, ground: bool) {
        let (pos, gm) = (self.players[pi].pos, self.players[pi].gm);
        if gm == 1 || gm == 3 { self.players[pi].fall = 0.0; return; }
        let feet = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
        let f0 = self.name_at(feet);
        // touching water (Entity.updateInWaterStateAndDoWaterCurrentPushing), a climbable block (LivingEntity.onClimbable) or a cobweb
        // (makeStuckInBlock) resets the fall
        if self.water_at(feet) || self.water_at([feet[0], feet[1] + 1, feet[2]]) || crate::sim::shapeless_climb(&f0) || matches!(f0.as_str(), "ladder" | "scaffolding" | "cobweb" | "powder_snow") { self.players[pi].fall = 0.0; }
        if ground {
            let fall = self.players[pi].fall;
            self.players[pi].fall = 0.0;
            if fall > 0.0 {
                // Block.fallOn of the block under the feet (Entity.getOnPosLegacy)
                let (dmg, cause) = self.land(pi, fall);
                if dmg > 0.0 && self.rules.get("fallDamage").map_or(true, |v| v == "true") { self.hurt(pi, dmg, cause); }
            }
        } else if dy < 0.0 { let p = &mut self.players[pi]; p.fall = (p.fall as f32 - dy as f32) as f64; }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, put, q, world};
    use super::*;
    fn mv(s: &mut Server, x: f64, y: f64, z: f64, ground: bool) -> J { q(s, &format!(r#"{{"op":"move","p":"A","x":{},"y":{},"z":{},"ground":{}}}"#, x, y, z, ground)) }
    fn positions(a: &J) -> Vec<J> { a.get("out").arr().iter().filter(|p| p.at(1).s() == "position").map(|p| p.at(2).clone()).collect() }
    fn tick(s: &mut Server) -> J { q(s, r#"{"op":"tick"}"#) }
    /// handleMovePlayer "moved too quickly": more than 100 squared blocks from where the tick began (per packet since the last tick) is refused with
    /// a teleport to the server's position; the moves that follow are ignored until the client confirms it; a 9-block move is fine.
    #[test]
    fn a_move_of_more_than_ten_blocks_in_a_tick_is_refused() {
        let mut s = world();
        tick(&mut s);
        let a = mv(&mut s, 11.5, 64.0, 0.5, true);
        assert_eq!(s.players[0].pos, [0.5, 64.0, 0.5]);
        let tp = positions(&a);
        assert_eq!((tp.len(), tp[0].get("x").f(), tp[0].get("teleportId").i()), (1, 0.5, 2));
        let a = mv(&mut s, 3.5, 64.0, 0.5, true);
        assert!(positions(&a).is_empty() && s.players[0].pos[0] == 0.5, "ignored while the teleport is awaited");
        q(&mut s, r#"{"op":"confirm","p":"A","tp":2}"#);
        tick(&mut s);
        mv(&mut s, 9.5, 64.0, 0.5, true);
        assert_eq!(s.players[0].pos[0], 9.5);
        // the limit is 100 per move packet since the last tick: the third packet of a tick may cover 15 blocks (225 <= 300) ...
        tick(&mut s);
        mv(&mut s, 9.5, 64.0, 0.5, true); mv(&mut s, 9.5, 64.0, 0.5, true);
        assert!(positions(&mv(&mut s, 24.5, 64.0, 0.5, true)).is_empty());
        assert_eq!(s.players[0].pos[0], 24.5);
        // ... but a burst of more than 5 counts as one (the game's guard against packet floods)
        tick(&mut s);
        for _ in 0..6 { mv(&mut s, 24.5, 64.0, 0.5, true); }
        assert_eq!(positions(&mv(&mut s, 39.5, 64.0, 0.5, true)).len(), 1);
        assert_eq!(s.players[0].pos[0], 24.5);
    }
    /// Entity.move's checkInsideBlocks: a player's move onto a stone pressure plate presses it at once (BasePressurePlateBlock.entityInside); the
    /// plate re-checks 20 ticks later and stays down while the player stands on it, then turns off on the first check after the player left.
    #[test]
    fn a_player_walking_onto_a_pressure_plate_presses_it() {
        let mut s = world();
        tick(&mut s);
        cmd(&mut s, "setblock 2 64 0 minecraft:stone_pressure_plate");
        cmd(&mut s, "setblock 2 64 1 minecraft:redstone_wire");
        mv(&mut s, 1.5, 64.0, 0.5, true);
        assert_eq!(s.prop([2, 64, 0], "powered"), "false");
        mv(&mut s, 2.5, 64.0625, 0.5, true);
        assert_eq!((s.prop([2, 64, 0], "powered"), s.prop([2, 64, 1], "power")), ("true".into(), "15".into()));
        for _ in 0..25 { tick(&mut s); }
        assert_eq!(s.prop([2, 64, 0], "powered"), "true");
        mv(&mut s, 0.5, 64.0, 0.5, true);
        for _ in 0..20 { tick(&mut s); }
        assert_eq!((s.prop([2, 64, 0], "powered"), s.prop([2, 64, 1], "power")), ("false".into(), "0".into()));
    }
    /// updateAwaitingTeleport: a move packet 20 ticks after an unconfirmed teleport sends it again (with the next id); sooner it only waits.
    #[test]
    fn an_unconfirmed_teleport_is_resent_after_twenty_ticks() {
        let mut s = world();
        tick(&mut s);
        mv(&mut s, 30.5, 64.0, 0.5, true);
        for _ in 0..20 { tick(&mut s); }
        assert!(positions(&mv(&mut s, 1.5, 64.0, 0.5, true)).is_empty(), "20 ticks: not yet (tickCount - time > 20)");
        tick(&mut s);
        let a = mv(&mut s, 1.5, 64.0, 0.5, true);
        let tp = positions(&a);
        assert_eq!((tp.len(), tp[0].get("teleportId").i()), (1, 3));
        // the old id is stale now: it does not release the wait
        q(&mut s, r#"{"op":"confirm","p":"A","tp":2}"#);
        assert!(s.players[0].tp_wait.is_some());
        q(&mut s, r#"{"op":"confirm","p":"A","tp":3}"#);
        assert!(s.players[0].tp_wait.is_none());
        tick(&mut s);
        mv(&mut s, 1.5, 64.0, 0.5, true);
        assert_eq!(s.players[0].pos[0], 1.5);
    }
    /// "moved wrongly" (the collision allows a move more than 0.25 blocks shorter) and a box that ends inside a block it was not in: both refused
    /// with a teleport back (the look of the packet, wrapped to -180..180, goes with it); a move that stays clear is accepted.
    #[test]
    fn walls_stop_the_move_and_refuse_the_packet() {
        let mut s = world();
        cmd(&mut s, "fill 2 64 -3 2 66 3 minecraft:stone");
        tick(&mut s);
        let a = q(&mut s, r#"{"op":"move","p":"A","x":3.5,"y":64,"z":0.5,"yaw":270,"pitch":0,"ground":true}"#);
        let tp = positions(&a);
        assert_eq!((tp.len(), s.players[0].pos[0], tp[0].get("yaw").f()), (1, 0.5, -90.0));
        q(&mut s, r#"{"op":"confirm","p":"A","tp":2}"#);
        tick(&mut s);
        // 0.1 into the wall: within 0.25 of what the collision allows, but a shape the old box was not in
        assert_eq!(positions(&mv(&mut s, 1.8, 64.0, 0.5, true)).len(), 1);
        q(&mut s, r#"{"op":"confirm","p":"A","tp":3}"#);
        tick(&mut s);
        assert!(positions(&mv(&mut s, 1.7, 64.0, 0.5, true)).is_empty());
        assert_eq!(s.players[0].pos[0], 1.7);
        // a creative player is not "moved wrongly" but still may not enter a block
        s.players[0].gm = 1;
        tick(&mut s);
        assert_eq!(positions(&mv(&mut s, 2.5, 64.0, 0.5, true)).len(), 1);
    }
    /// Entity.collide's step-up: stopped by a half block while on the ground, the move goes on at the slab's height; not on a full block, and not
    /// in the air.
    #[test]
    fn collide_steps_up_a_slab_but_not_a_block() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:stone_slab[type=bottom]");
        cmd(&mut s, "setblock 1 64 2 minecraft:stone");
        s.players[0].ground = true;
        assert_eq!(s.collide(0, [1.0, 0.0, 0.0]), [1.0, 0.5, 0.0]);
        s.players[0].pos = [0.5, 64.0, 2.5];
        let v = s.collide(0, [1.0, 0.0, 0.0]);
        assert!((v[0] - 0.2).abs() < 1e-9 && v[1] == 0.0, "{:?}", v);
        s.players[0].pos = [0.5, 64.0, 0.5]; s.players[0].ground = false;
        let v = s.collide(0, [1.0, 0.0, 0.0]);
        assert!((v[0] - 0.2).abs() < 1e-9 && v[1] == 0.0, "{:?}", v);
    }
    /// ScaffoldingBlock.getCollisionShape through the player's EntityCollisionContext (the TASK-090 report: a bot could never enter a column): a
    /// player walking into a scaffolding column from the side is not stopped and the server accepts every move; inside it moves up freely.
    #[test]
    fn scaffolding_ctx_side_entry_and_climb_are_accepted() {
        let mut s = world();
        cmd(&mut s, "fill 0 64 0 0 76 0 minecraft:scaffolding[distance=0]");
        put(&mut s, 0, -2.5, 64.0, 0.5);
        s.players[0].ground = true;
        tick(&mut s);
        for i in 1..=15 {
            let a = mv(&mut s, -2.5 + 0.2 * i as f64, 64.0, 0.5, true);
            assert!(positions(&a).is_empty(), "refused at step {}: {:?}", i, s.players[0].pos);
            tick(&mut s);
        }
        assert!((s.players[0].pos[0] - 0.5).abs() < 1e-9, "{:?}", s.players[0].pos);
        assert_eq!(s.collide(0, [0.0, 0.2, 0.0]), [0.0, 0.2, 0.0], "nothing above inside the column");
        for i in 1..=10 {
            let a = mv(&mut s, 0.5, 64.0 + 0.2 * i as f64, 0.5, false);
            assert!(positions(&a).is_empty(), "climb refused at step {}: {:?}", i, s.players[0].pos);
            tick(&mut s);
        }
        assert!((s.players[0].pos[1] - 66.0).abs() < 1e-9, "{:?}", s.players[0].pos);
    }
    /// STABLE_SHAPE for a player above the column's top cell: it stands on it; sneaking (isDescending) it falls through.
    #[test]
    fn scaffolding_ctx_stands_on_top_and_sneaking_descends() {
        let mut s = world();
        cmd(&mut s, "fill 0 64 0 0 76 0 minecraft:scaffolding[distance=0]");
        put(&mut s, 0, 0.5, 77.0, 0.5);
        assert_eq!(s.collide(0, [0.0, -0.5, 0.0]), [0.0, 0.0, 0.0], "standing on top");
        s.players[0].sneak = true;
        assert_eq!(s.collide(0, [0.0, -0.5, 0.0]), [0.0, -0.5, 0.0], "sneaking descends");
        s.players[0].sneak = false;
        s.players[0].pos = [0.5, 70.5, 0.5];
        assert_eq!(s.collide(0, [0.0, -0.5, 0.0]), [0.0, -0.5, 0.0], "inside the column nothing holds the player");
        // the old static shape: the side of the column stopped a player walking into it
        s.players[0].pos = [-1.0, 64.0, 0.5]; s.players[0].ground = true;
        assert_eq!(s.collide(0, [0.5, 0.0, 0.0]), [0.5, 0.0, 0.0], "walks into the column's cell");
    }
    /// UNSTABLE_SHAPE_BOTTOM: a hanging bottom scaffolding (distance > 0, bottom) holds a player above the cell below it, sneaking too; a stable
    /// one (distance 0) does not.
    #[test]
    fn scaffolding_ctx_unstable_bottom_floor() {
        let mut s = world();
        cmd(&mut s, "setblock 0 70 0 minecraft:scaffolding[distance=3,bottom=true]");
        put(&mut s, 0, 0.5, 70.5, 0.5);
        let v = s.collide(0, [0.0, -1.0, 0.0]);
        assert!((v[1] + 0.375).abs() < 1e-9, "lands on the 2-pixel floor: {:?}", v);
        s.players[0].sneak = true;
        let v = s.collide(0, [0.0, -1.0, 0.0]);
        assert!((v[1] + 0.375).abs() < 1e-9, "sneaking too: {:?}", v);
        s.players[0].sneak = false;
        cmd(&mut s, "setblock 0 70 0 minecraft:scaffolding[distance=0,bottom=true]");
        assert_eq!(s.collide(0, [0.0, -1.0, 0.0]), [0.0, -1.0, 0.0]);
    }
    /// Player.maybeBackOffFromEdge: a sneaking player on the ground does not move further than the edge (0.05 steps); standing, or creative, it does.
    #[test]
    fn a_sneaking_player_is_kept_on_the_edge() {
        let mut s = world();
        cmd(&mut s, "fill 1 63 -3 5 63 3 minecraft:air");
        s.players[0].ground = true;
        assert_eq!(s.back_off(0, [0.8, 0.0, 0.0]), [0.8, 0.0, 0.0]);
        s.players[0].sneak = true;
        let v = s.back_off(0, [0.8, 0.0, 0.0]);
        assert!((v[0] - 0.75).abs() < 1e-9, "{:?}", v);
        assert_eq!(s.back_off(0, [0.8, 0.3, 0.0]), [0.8, 0.3, 0.0], "moving up");
        s.players[0].gm = 1;
        assert_eq!(s.back_off(0, [0.8, 0.0, 0.0]), [0.8, 0.0, 0.0]);
    }
    /// ServerGamePacketListenerImpl.tick: a player hovering (no block within 0.55 below, not on the ground by the collision) more than 80 ticks is
    /// kicked, unless allow-flight (the test profile's setting) or creative.
    #[test]
    fn hovering_is_kicked_unless_flight_is_allowed() {
        for allow in [true, false] {
            let mut s = world();
            s.allow_flight = allow;
            put(&mut s, 0, 0.5, 90.0, 0.5);
            tick(&mut s);
            mv(&mut s, 0.5, 90.0, 0.5, false);
            let mut gone = None;
            for t in 1..=90 { let a = tick(&mut s); if a.get("out").arr().iter().any(|p| p.at(1).s() == "kick") { gone = Some((t, a)); break; } }
            if allow { assert!(gone.is_none() && s.players.len() == 1); continue; }
            let (t, a) = gone.expect("kicked");
            assert!((80..=82).contains(&t) && s.players.is_empty(), "{}", t);
            let k = a.get("out").arr().iter().find(|p| p.at(1).s() == "kick").unwrap().at(2).clone();
            assert_eq!(k.get("translate").s(), "multiplayer.disconnect.flying");
        }
        // standing on the ground resets it
        let mut s = world(); s.allow_flight = false;
        tick(&mut s);
        mv(&mut s, 0.5, 64.0, 0.5, true);
        for _ in 0..100 { tick(&mut s); }
        assert_eq!(s.players.len(), 1);
    }
    /// Entity.checkBelowWorld every tick, in every game mode: 4 damage below y -128, a hit through the 20-tick cooldown every 10 ticks (invulnerableTime
    /// above 10 lets only a bigger hit through); a creative player takes it too.
    #[test]
    fn the_void_hurts_every_tick_in_every_game_mode() {
        let mut s = world();
        s.players[0].gm = 1;
        s.rules.insert("naturalRegeneration".into(), "false".into());
        put(&mut s, 0, 0.5, -200.0, 0.5);
        tick(&mut s);
        assert_eq!(s.players[0].hp, 16.0);
        for _ in 0..19 { tick(&mut s); }
        assert_eq!(s.players[0].hp, 12.0, "ticks 1 and 11");
        s.hurt(0, 3.0, "cactus");
        assert_eq!(s.players[0].hp, 12.0, "creative: only what bypasses invulnerability");
    }
    /// Player.jumpFromGround costs 0.05 food exhaustion (before the move, so also for a refused packet); a look-only packet keeps the position and
    /// wraps the yaw; a rising move resets the fall distance.
    #[test]
    fn look_wrapping_jump_cost_and_rising_resets_the_fall() {
        let mut s = world();
        tick(&mut s);
        q(&mut s, r#"{"op":"move","p":"A","yaw":450.0,"pitch":95.0,"ground":true}"#);
        assert_eq!((s.players[0].pos, s.players[0].yaw, s.players[0].pitch), ([0.5, 64.0, 0.5], 90.0, 90.0));
        s.players[0].exh = 0.0;
        mv(&mut s, 0.5, 64.42, 0.5, false);
        assert!((s.players[0].exh - 0.05).abs() < 1e-9);
        s.players[0].fall = 2.0;
        mv(&mut s, 0.5, 64.9, 0.5, false);
        assert_eq!(s.players[0].fall, 0.0);
    }
}
