//! Boats and chest boats as vanilla 1.21.1 (Boat, ChestBoat, BoatItem): Boat.tick (getStatus with isUnderwater / checkInWater /
//! getGroundFriction, the 60 ticks under water that eject the passengers, the hurt and damage counters, Entity.baseTick's fluid pushing and
//! splash, floatBoat, the move, tickBubbleColumn, the paddles with their sound draws, checkInsideBlocks for bubble columns, the boarding and
//! pushing of the entities around), checkFallDamage (a fall over 3 blocks onto land breaks it into 3 planks and 2 sticks), BoatItem.use.
//! A boat a player controls is moved by the client (handleMoveVehicle, ride/mod.rs): the server keeps its motion at zero.
use super::super::Server;
use super::{Status, Vehicle};
use crate::jrand::{mth_cos, mth_sin};
use super::super::super::items::Item;

impl Server {
    /// Entity.move for a vehicle (no step-up): the collision with the blocks, the sideways motion zeroed on a collision, the fall distance
    /// (checkFallDamage: Boat's and the default for minecarts), Block.updateEntityAfterFallOn, the speed factor (rails count 1 for minecarts).
    pub fn vmove(&mut self, v: &mut Vehicle, d: [f64; 3], player: bool) {
        let b = v.bb();
        let q = [b[0] + d[0].min(0.0), b[1] + d[1].min(0.0), b[2] + d[2].min(0.0), b[3] + d[0].max(0.0), b[4] + d[1].max(0.0), b[5] + d[2].max(0.0)];
        let mut shapes: Vec<[f64; 6]> = super::super::colliders(&self.s, &q).into_iter().flatten().collect();
        self.vehicle_entity_collisions(v, q, &mut shapes);
        let m = crate::physics::collide_with_shapes(d, b, &shapes);
        if m[0] * m[0] + m[1] * m[1] + m[2] * m[2] > 1.0E-7 { v.pos = [v.pos[0] + m[0], v.pos[1] + m[1], v.pos[2] + m[2]]; }
        let eq = |a: f64, b: f64| (b - a).abs() < 1.0E-5f32 as f64;
        let (bx, bz) = (!eq(d[0], m[0]), !eq(d[2], m[2]));
        v.hcoll = bx || bz;
        v.vcoll = d[1] != m[1];
        v.ground = v.vcoll && d[1] < 0.0;
        // checkFallDamage
        if v.kind.boat() { self.boat_fall(v, m[1]); }
        else if v.ground { if v.fall > 0.0 { self.cart_fall(v); } v.fall = 0.0; } else if m[1] < 0.0 { v.fall -= m[1] as f32; }
        if v.removed { return; }
        if v.hcoll { v.vel = [if bx { 0.0 } else { v.vel[0] }, v.vel[1], if bz { 0.0 } else { v.vel[2] }]; }
        if d[1] != m[1] { v.vel[1] = 0.0; }
        // Entity.move's end: no fire or lava in the box deflated by 1.0E-6 -> remainingFireTicks <= 0 becomes -getFireImmuneTicks()
        // (vehicles do not burn here: a vehicle in fire or lava keeps its value)
        if v.fire <= 0 && v.fire != -1 {
            let b = v.bb();
            let q = [b[0] + 1e-6, b[1] + 1e-6, b[2] + 1e-6, b[3] - 1e-6, b[4] - 1e-6, b[5] - 1e-6];
            let mut burning = false;
            for x in q[0].floor() as i32..=q[3].floor() as i32 { for y in q[1].floor() as i32..=q[4].floor() as i32 { for z in q[2].floor() as i32..=q[5].floor() as i32 {
                if matches!(self.s.name(x, y, z), "fire" | "soul_fire" | "lava") { burning = true; }
            } } }
            if !burning { v.fire = -1; }
        }
        if player { return; }
        // getBlockSpeedFactor: the block at the position (water and bubble columns count as theirs), else the one below
        let c = v.cell();
        let n = self.name_at(c);
        let f = if v.kind.cart() && matches!(n.as_str(), "rail" | "powered_rail" | "detector_rail" | "activator_rail") { 1.0 }
            else { let here = self.bf(c).speed; if n == "water" || n == "bubble_column" || here != 1.0 { here } else { self.bf([c[0], (v.pos[1] - 0.500001).floor() as i32, c[2]]).speed } };
        v.vel = [v.vel[0] * f as f64, v.vel[1], v.vel[2] * f as f64];
    }
    /// Level.getEntityCollisions(vehicle, box) (unit DT12): the boxes of the entities Boat.canVehicleCollide lets through (canBeCollidedWith:
    /// boats and shulkers; isPushable: minecarts, boats, living entities alive, not spectators, not on a ladder), not of the same root vehicle;
    /// nothing for a box of size under 1.0E-7.
    fn vehicle_entity_collisions(&mut self, v: &Vehicle, q: [f64; 6], out: &mut Vec<[f64; 6]>) {
        if ((q[3] - q[0]) + (q[4] - q[1]) + (q[5] - q[2])) / 3.0 < 1.0E-7 { return; }
        let e = 1.0E-7;
        let near = self.vehicle_neighbours(v.id, [q[0] - e, q[1] - e, q[2] - e, q[3] + e, q[4] + e, q[5] + e], false);
        let root = self.root_vehicle(v.id);
        for id in near {
            let shulker = self.ents.get(id).map_or(false, |m| m.kind == super::super::Kind::Shulker && m.alive());
            if !(shulker || self.ent_pushable(id)) || self.root_vehicle(id) == root { continue; }
            if let Some(b) = self.ent_box(id) { out.push(b); }
        }
    }
    /// Boat.checkFallDamage.
    fn boat_fall(&mut self, v: &mut Vehicle, dy: f64) {
        v.last_yd = v.vel[1];
        if self.vehicle_id(v.id).is_some() { return; }
        if v.ground {
            if v.fall > 3.0 {
                if v.status != Some(Status::OnLand) { v.fall = 0.0; return; }
                if !v.removed {
                    v.removed = true;
                    if self.rule("doEntityDrops") {
                        let planks = format!("{}_planks", super::WOODS.get(v.wood as usize).copied().unwrap_or("oak"));
                        for _ in 0..3 { self.drop_item(v.pos, Item::new(&planks, 1)); }
                        for _ in 0..2 { self.drop_item(v.pos, Item::new("stick", 1)); }
                    }
                }
            }
            v.fall = 0.0;
        } else if self.water_height([v.pos[0].floor() as i32, v.pos[1].floor() as i32 - 1, v.pos[2].floor() as i32]).is_none() && dy < 0.0 { v.fall -= dy as f32; }
    }
    fn drop_item(&mut self, p: [f64; 3], it: Item) {
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, p, vel, 10);
        self.ent_items.insert(id, it);
    }
    /// Entity.updateInWaterStateAndDoFluidPushing with the splash (doWaterSplashEffect's draws) and lava (lavaHurt: 4 fire damage).
    pub fn vehicle_fluids(&mut self, v: &mut Vehicle) {
        let b = v.bb();
        let was = v.in_water;
        let (w, hw) = crate::fluid::entity_push(&mut self.s, b, &mut v.vel, false, 0.014);
        v.fh_water = hw;
        if w {
            if !was && !v.first_tick {
                let _ = v.rng.next_float(); let _ = v.rng.next_float();
                let n = (1.0 + v.w() * 20.0).ceil() as i32;
                for _ in 0..n { for _ in 0..3 { let _ = v.rng.next_double(); } }
                for _ in 0..n { for _ in 0..2 { let _ = v.rng.next_double(); } }
            }
            v.fall = 0.0; v.in_water = true;
        } else { v.in_water = false; }
        let (_, hl) = crate::fluid::entity_push(&mut self.s, b, &mut v.vel, true, 0.0023333333333333335);
        v.fh_lava = hl;
        if !v.first_tick && v.fh_lava > 0.0 {
            v.fall *= 0.5;
            let id = v.id;
            self.ents.ride.lava_pending.push(id);
        }
    }
    /// Boat.getStatus.
    fn boat_status(&mut self, v: &mut Vehicle) -> Status {
        if let Some(s) = self.boat_underwater(v) { v.water_level = v.bb()[4]; return s; }
        if self.boat_in_water(v) { return Status::InWater; }
        let f = self.ground_friction(v);
        if f > 0.0 { v.land_friction = f; Status::OnLand } else { Status::InAir }
    }
    /// Boat.isUnderwater.
    fn boat_underwater(&mut self, v: &Vehicle) -> Option<Status> {
        let b = v.bb(); let d = b[4] + 0.001;
        let mut bl = false;
        for o in b[0].floor() as i32..b[3].ceil() as i32 { for p in b[4].floor() as i32..d.ceil() as i32 { for q in b[2].floor() as i32..b[5].ceil() as i32 {
            if let Some(h) = self.water_height([o, p, q]) {
                if d < (p as f32 + h) as f64 {
                    let src = crate::fluid::fluid_at(&mut self.s, [o, p, q]).map_or(false, |f| f.source);
                    if !src { return Some(Status::UnderFlowingWater); }
                    bl = true;
                }
            }
        } } }
        bl.then_some(Status::UnderWater)
    }
    /// Boat.checkInWater (the water level as it goes).
    fn boat_in_water(&mut self, v: &mut Vehicle) -> bool {
        let b = v.bb();
        let mut bl = false;
        v.water_level = -f64::MAX;
        for o in b[0].floor() as i32..b[3].ceil() as i32 { for p in b[1].floor() as i32..(b[1] + 0.001).ceil() as i32 { for q in b[2].floor() as i32..b[5].ceil() as i32 {
            if let Some(h) = self.water_height([o, p, q]) { let f = (p as f32 + h) as f64; v.water_level = v.water_level.max(f); bl |= b[1] < f; }
        } } }
        bl
    }
    /// Boat.getGroundFriction: the friction of the blocks under the box (corners left out, lily pads ignored), averaged.
    pub fn ground_friction(&self, v: &Vehicle) -> f32 {
        let b = v.bb();
        let a2 = [b[0], b[1] - 0.001, b[2], b[3], b[1], b[5]];
        let (i, j) = (a2[0].floor() as i32 - 1, a2[3].ceil() as i32 + 1);
        let (k, l) = (a2[1].floor() as i32 - 1, a2[4].ceil() as i32 + 1);
        let (m, n) = (a2[2].floor() as i32 - 1, a2[5].ceil() as i32 + 1);
        let (mut f, mut o) = (0.0f32, 0);
        for p in i..j { for q in m..n {
            let r = (p == i || p == j - 1) as i32 + (q == m || q == n - 1) as i32;
            if r == 2 { continue; }
            for s in k..l {
                if r > 0 && (s == k || s == l - 1) { continue; }
                if self.name_at([p, s, q]) == "lily_pad" { continue; }
                let id = self.s.blk(p, s, q).unwrap_or(self.d.air);
                let hit = crate::fluid::coll(&self.d, id).iter().any(|c| {
                    let w = [c[0] + p as f64, c[1] + s as f64, c[2] + q as f64, c[3] + p as f64, c[4] + s as f64, c[5] + q as f64];
                    (0..3).all(|t| w[t] < a2[t + 3] && w[t + 3] > a2[t])
                });
                if hit { f += self.bf([p, s, q]).friction; o += 1; }
            }
        } }
        f / o as f32
    }
    /// Boat.tick (the server's part).
    pub fn boat_tick(&mut self, v: &mut Vehicle) {
        v.old_status = v.status;
        let st = self.boat_status(v);
        v.status = Some(st);
        if st != Status::UnderWater && st != Status::UnderFlowingWater { v.out_of_control = 0.0; } else { v.out_of_control += 1.0; }
        if v.out_of_control >= 60.0 { self.ents.ride.eject_after.push(v.id); }
        if v.hurt > 0 { v.hurt -= 1; }
        if v.damage > 0.0 { v.damage -= 1.0; }
        // Entity.tick -> baseTick
        self.vehicle_fluids(v);
        if v.pos[1] < (crate::tile::MINY - 64) as f64 { v.removed = true; return; }
        v.first_tick = false;
        // Entity.baseTick's end: Leashable.tickLeash (mob/mech.rs)
        if v.leash.is_some() { self.mech_boat_tick_leash(v); }
        let ctl = self.controlling_passenger(v.id);
        let ctl_player = ctl.map_or(false, |c| self.players.iter().any(|p| p.eid == c));
        if !ctl_player {
            // isControlledByLocalInstance: the server moves it (no player at the helm)
            if !self.passengers_of(v.id).first().map_or(false, |f| self.players.iter().any(|p| p.eid == *f)) { v.paddle = [false, false]; }
            self.float_boat(v, ctl_player);
            let d = v.vel;
            self.vmove(v, d, false);
        } else { v.vel = [0.0; 3]; }
        // tickBubbleColumn
        if !v.above_bubble { v.bubble_time = 0; }
        let mut i = v.bubble_time;
        if i > 0 {
            i -= 1; v.bubble_time = i;
            let j = 60 - i - 1;
            if j > 0 && i == 0 {
                v.bubble_time = 0;
                if v.bubble_down { v.vel[1] += -0.7; self.ents.ride.eject_after.push(v.id); }
                else { let pl = self.passengers_of(v.id).iter().any(|p| self.players.iter().any(|x| x.eid == *p)); v.vel[1] = if pl { 2.7 } else { 0.6 }; }
            }
            v.above_bubble = false;
        }
        // the paddles (getPaddleState needs a controlling passenger) and their sound's pitch draw
        for k in 0..2 {
            if v.paddle[k] && ctl.is_some() {
                let p = v.paddle_pos[k];
                let st = self.boat_status_now(v);
                let sound = matches!(st, Status::InWater | Status::UnderWater | Status::UnderFlowingWater | Status::OnLand);
                if ((p % (std::f32::consts::PI * 2.0)) as f64) <= (std::f32::consts::PI / 4.0) as f64 && (((p + std::f32::consts::PI / 8.0) % (std::f32::consts::PI * 2.0)) as f64) >= (std::f32::consts::PI / 4.0) as f64 && sound { let _ = v.rng.next_float(); }
                v.paddle_pos[k] = p + std::f32::consts::PI / 8.0;
            } else { v.paddle_pos[k] = 0.0; }
        }
        // checkInsideBlocks: bubble columns
        let b = v.bb();
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            if self.name_at([x, y, z]) != "bubble_column" { continue; }
            let drag = self.prop([x, y, z], "drag") == "true";
            if self.name_at([x, y + 1, z]).ends_with("air") {
                // Boat.onAboveBubbleCol (the particle and splash sound draws)
                v.above_bubble = true; v.bubble_down = drag;
                if v.bubble_time == 0 { v.bubble_time = 60; }
                let _ = v.rng.next_float(); let _ = v.rng.next_float();
                if v.rng.next_int_b(20) == 0 { let _ = v.rng.next_float(); }
            } else {
                // Entity.onInsideBubbleColumn
                v.vel[1] = if drag { (v.vel[1] - 0.03).max(-0.3) } else { (v.vel[1] + 0.06).min(0.7) };
                v.fall = 0.0;
            }
        } } }
    }
    /// getPaddleSound reads getStatus again.
    fn boat_status_now(&mut self, v: &mut Vehicle) -> Status { let (wl, lf) = (v.water_level, v.land_friction); let s = self.boat_status(v); v.water_level = wl; v.land_friction = lf; s }
    /// Boat.floatBoat.
    fn float_boat(&mut self, v: &mut Vehicle, ctl_player: bool) {
        let mut d = -0.04f64;
        let mut e = 0.0f64;
        v.inv_friction = 0.05;
        let st = v.status.unwrap_or(Status::InAir);
        if v.old_status == Some(Status::InAir) && st != Status::InAir && st != Status::OnLand {
            v.water_level = v.pos[1] + v.h() as f64;
            let f = (self.water_level_above(v) - v.h()) as f64 + 0.101;
            let b = v.bb(); let dy = f - v.pos[1];
            if !super::super::collides(&self.s, &[b[0], b[1] + dy, b[2], b[3], b[4] + dy, b[5]]) { v.pos[1] = f; v.vel[1] = 0.0; v.last_yd = 0.0; }
            v.status = Some(Status::InWater);
        } else {
            match st {
                Status::InWater => { e = (v.water_level - v.pos[1]) / v.h() as f64; v.inv_friction = 0.9; }
                Status::UnderFlowingWater => { d = -7.0E-4; v.inv_friction = 0.9; }
                Status::UnderWater => { e = 0.01f32 as f64; v.inv_friction = 0.45; }
                Status::InAir => v.inv_friction = 0.9,
                Status::OnLand => { v.inv_friction = v.land_friction; if ctl_player { v.land_friction /= 2.0; } }
            }
            v.vel = [v.vel[0] * v.inv_friction as f64, v.vel[1] + d, v.vel[2] * v.inv_friction as f64];
            v.delta_rot *= v.inv_friction;
            if e > 0.0 { v.vel[1] = (v.vel[1] + e * (0.04 / 0.65)) * 0.75; }
        }
    }
    /// Boat.getWaterLevelAbove.
    fn water_level_above(&mut self, v: &Vehicle) -> f32 {
        let b = v.bb();
        let (i, j) = (b[0].floor() as i32, b[3].ceil() as i32);
        let (k, l) = (b[4].floor() as i32, (b[4] - v.last_yd).ceil() as i32);
        let (m, n) = (b[2].floor() as i32, b[5].ceil() as i32);
        'rows: for o in k..l {
            let mut f = 0.0f32;
            for p in i..j { for q in m..n {
                if let Some(h) = self.water_height([p, o, q]) { f = f.max(h); }
                if f >= 1.0 { continue 'rows; }
            } }
            if f < 1.0 { return o as f32 + f; }
        }
        (l + 1) as f32
    }
    /// Boat.tick's end with the boat back in the level: the entities in its box inflated by 0.2, -0.01, 0.2 board it (living, not players
    /// or water animals, narrower than the boat, while a seat is free and no player steers) or are pushed (Boat.push).
    pub fn boat_after_tick(&mut self, id: i32) {
        self.vehicle_lava_and_ejects();
        let Some(v) = self.vehicle(id).cloned() else { return };
        if v.removed { return; }
        let b = v.bb();
        let q = [b[0] - 0.2f32 as f64, b[1] + 0.01f32 as f64, b[2] - 0.2f32 as f64, b[3] + 0.2f32 as f64, b[4] - 0.01f32 as f64, b[5] + 0.2f32 as f64];
        let list = self.vehicle_neighbours(id, q, true);
        if list.is_empty() { return; }
        let ctl_player = self.controlling_passenger(id).map_or(false, |c| self.players.iter().any(|p| p.eid == c));
        for e in list {
            if self.vehicle_id(id) == Some(e) { continue; }
            let mob = self.ents.get(e).map(|m| (m.w, m.alive()));
            let room = self.passengers_of(id).len() < v.kind.max_passengers();
            if !ctl_player && room && self.vehicle_id(e).is_none() && mob.map_or(false, |(w, alive)| alive && w < v.w()) { self.start_riding(e, id, false); }
            else { self.push_by(id, e); }
        }
    }
    /// The entities (players, mobs, vehicles) whose box meets `q`, besides `id`; with `pushable` only those EntitySelector.pushableBy
    /// lets through (not spectators, isPushable).
    pub fn vehicle_neighbours(&mut self, id: i32, q: [f64; 6], pushable: bool) -> Vec<i32> {
        let mut out: Vec<i32> = self.entities_in(q, Some(id)).into_iter().filter(|l| !l.spectator).map(|l| l.id).collect();
        out.extend(self.ents.ride.vehicles.iter().flatten().filter(|v| v.id != id && !v.removed && super::super::meets(&v.bb(), &q)).map(|v| v.id));
        if pushable { out.retain(|e| self.ent_pushable(*e)); }
        out
    }
    /// The lava hurts and the ejections the vehicles' ticks asked for, with the vehicle back in the level.
    fn vehicle_lava_and_ejects(&mut self) {
        for id in std::mem::take(&mut self.ents.ride.lava_pending) { self.vehicle_hurt(id, 4.0, super::super::Src::env("lava"), false); }
        for id in std::mem::take(&mut self.ents.ride.eject_after) { self.eject_passengers(id); }
    }
    /// BoatItem.use: the player's look clipped against blocks and fluids within the reach; nothing when it misses or the eyes are inside an
    /// entity's box; a boat (yaw of the player) at the hit point unless it would collide; one item used (not in creative).
    pub fn boat_use(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        let Some((kind, wood)) = super::vehicle_of_item(&it.id) else { return false };
        if !kind.boat() { return false; }
        let p = &self.players[pi];
        let (eye, yaw, pitch, creative) = (p.eye(), p.yaw, p.pitch, p.creative());
        let reach = p.block_range();
        let (pb, me) = (bb_player(p.pos, p.height()), p.eid);
        let dir = crate::fluid::look(yaw, pitch);
        let to = [eye[0] + dir[0] * reach, eye[1] + dir[1] * reach, eye[2] + dir[2] * reach];
        // ClipContext.Fluid.ANY: the first of the block hit and the first fluid cell
        let block = super::super::clip(&self.s, eye, to);
        let fluid = crate::fluid::clip(&mut self.s, eye, dir, reach, false);
        let fluid_hit = fluid.map(|(c, _)| { let top = c[1] as f64 + self.water_height(c).map_or(8.0 / 9.0, |h| h as f64); let t = if dir[1].abs() > 1e-9 { (top - eye[1]) / dir[1] } else { 0.0 }; [eye[0] + dir[0] * t, top, eye[2] + dir[2] * t] });
        let hit = match (block, fluid_hit) {
            (Some((b, _)), Some(f)) => if super::dist2(f, eye) < super::dist2(b, eye) { f } else { b },
            (Some((b, _)), None) => b, (None, Some(f)) => f, (None, None) => return false,
        };
        // an entity whose box (pick radius 0) holds the eyes
        let look = [pb[0] + dir[0].min(0.0) * 5.0 - 1.0, pb[1] + dir[1].min(0.0) * 5.0 - 1.0, pb[2] + dir[2].min(0.0) * 5.0 - 1.0, pb[3] + dir[0].max(0.0) * 5.0 + 1.0, pb[4] + dir[1].max(0.0) * 5.0 + 1.0, pb[5] + dir[2].max(0.0) * 5.0 + 1.0];
        let inside = self.vehicle_neighbours(me, look, false).into_iter().any(|e| self.ent_box(e).map_or(false, |b| (0..3).all(|k| eye[k] >= b[k] && eye[k] < b[k + 3])));
        if inside { return false; }
        let (w, h) = kind.dims();
        if super::super::collides(&self.s, &super::super::bb_of(hit, w, h)) { return true; }
        self.add_vehicle(kind, wood, hit, yaw as f32);
        if !creative { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        self.sync(pi);
        true
    }
}

fn bb_player(p: [f64; 3], h: f64) -> [f64; 6] { [p[0] - 0.3, p[1], p[2] - 0.3, p[0] + 0.3, p[1] + h, p[2] + 0.3] }
/// The boat a player steers: Boat.controlBoat's motion on the client for a given input (left, right, up, down), for the tests and bots
/// that predict it.
pub fn control_boat(v: &mut Vehicle, input: [bool; 4]) {
    let mut f = 0.0f32;
    if input[0] { v.delta_rot -= 1.0; }
    if input[1] { v.delta_rot += 1.0; }
    if input[1] != input[0] && !input[2] && !input[3] { f += 0.005; }
    v.yaw += v.delta_rot;
    if input[2] { f += 0.04; }
    if input[3] { f -= 0.005; }
    v.vel = [v.vel[0] + (mth_sin(-v.yaw * super::super::DEG) * f) as f64, v.vel[1], v.vel[2] + (mth_cos(v.yaw * super::super::DEG) * f) as f64];
    v.paddle = [input[1] && !input[0] || input[2], input[0] && !input[1] || input[2]];
}
