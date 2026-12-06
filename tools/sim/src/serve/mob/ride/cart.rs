//! Minecarts as vanilla 1.21.1: AbstractMinecart.tick (gravity, the rail under the cart or one below, moveAlongTrack with the EXITS table,
//! slopes, powered rails' boost and brake, the start from a conductor, the player's push, applyNaturalSlowdown, getPos / getPosOffs,
//! activator rails (activateMinecart), comeOffTrack, the yaw with its flip, the entities taken on or pushed, the fluids), AbstractMinecart.push
//! (two carts share their motion; a furnace cart pushes), Minecart (rideable: an activator rail ejects and shakes it), MinecartChest,
//! MinecartFurnace (fuel 3600 a coal up to 32000, xPush / zPush, its own slowdown and speed), MinecartHopper (HopperBlockEntity.suckInItems
//! from the container above or the items around; an activator rail turns it off), MinecartTNT (the fuse, the explosion by speed, falls,
//! collisions, activator rails), MinecartItem.useOn, DetectorRailBlock's carts (its search box, the comparator reading of a container cart).
use super::super::Server;
use super::{vcell, Vehicle, VKind};
use super::super::super::items::Item;
use crate::jrand::{mth_cos, mth_sin};

type P = [i32; 3];
fn rail(n: &str) -> bool { matches!(n, "rail" | "powered_rail" | "detector_rail" | "activator_rail") }
/// AbstractMinecart.EXITS of a RailShape.
pub fn exits(shape: &str) -> ([i32; 3], [i32; 3]) {
    let (w, e, n, s) = ([-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]);
    let below = |v: [i32; 3]| [v[0], v[1] - 1, v[2]];
    match shape {
        "east_west" => (w, e), "ascending_east" => (below(w), e), "ascending_west" => (w, below(e)), "ascending_north" => (n, below(s)), "ascending_south" => (below(n), s),
        "south_east" => (s, e), "south_west" => (s, w), "north_west" => (n, w), "north_east" => (n, e),
        _ => (n, s),
    }
}
/// Entity.getDirection().getClockWise() (flipped: the opposite's): 0 north, 1 east, 2 south, 3 west.
pub fn motion_direction(v: &Vehicle) -> usize {
    // Direction.fromYRot: from2DDataValue(floor(yaw / 90 + 0.5) & 3) with 0 south, 1 west, 2 north, 3 east
    let d2 = ((v.yaw as f64 / 90.0 + 0.5).floor() as i64 & 3) as usize;
    let dir = [2, 3, 0, 1][d2];
    if v.flipped { (dir + 3) % 4 } else { (dir + 1) % 4 }
}
fn hlen(v: [f64; 3]) -> f64 { (v[0] * v[0] + v[2] * v[2]).sqrt() }
fn hsq(v: [f64; 3]) -> f64 { v[0] * v[0] + v[2] * v[2] }

impl Server {
    /// The rail at the cart's cell or the one below it (AbstractMinecart.tick / getPos): (cell, name, shape).
    fn rail_at(&self, x: f64, y: f64, z: f64) -> Option<(P, String, String)> {
        let (i, mut j, k) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        if rail(&self.name_at([i, j - 1, k])) { j -= 1; }
        let c = [i, j, k];
        let n = self.name_at(c);
        if !rail(&n) { return None; }
        let sh = self.prop(c, "shape");
        Some((c, n, sh))
    }
    /// AbstractMinecart.getPos: the point on the rail's line nearest to (d, e, f).
    pub fn cart_track_pos(&self, d: f64, e: f64, f: f64) -> Option<[f64; 3]> {
        let (c, _, sh) = self.rail_at(d, e, f)?;
        let (a, b) = exits(&sh);
        let (i, j, k) = (c[0] as f64, c[1] as f64, c[2] as f64);
        let (g, h, l) = (i + 0.5 + a[0] as f64 * 0.5, j + 0.0625 + a[1] as f64 * 0.5, k + 0.5 + a[2] as f64 * 0.5);
        let (m, n, o) = (i + 0.5 + b[0] as f64 * 0.5, j + 0.0625 + b[1] as f64 * 0.5, k + 0.5 + b[2] as f64 * 0.5);
        let (p, q, r) = (m - g, (n - h) * 2.0, o - l);
        let s = if p == 0.0 { f - k } else if r == 0.0 { d - i } else { ((d - g) * p + (f - l) * r) * 2.0 };
        let (x, mut y, z) = (g + p * s, h + q * s, l + r * s);
        if q < 0.0 { y += 1.0; } else if q > 0.0 { y += 0.5; }
        Some([x, y, z])
    }
    /// AbstractMinecart.getMaxSpeed (MinecartFurnace's own).
    fn cart_max_speed(v: &Vehicle) -> f64 { if v.kind == VKind::FurnaceMinecart { (if v.in_water { 3.0 } else { 4.0 }) / 20.0 } else { (if v.in_water { 4.0 } else { 8.0 }) / 20.0 } }
    /// AbstractMinecart.tick's part with the cart out of the level (the entities around and the subtypes' ends follow in cart_after_tick).
    pub fn cart_tick(&mut self, v: &mut Vehicle) {
        if v.hurt > 0 { v.hurt -= 1; }
        if v.damage > 0.0 { v.damage -= 1.0; }
        if v.pos[1] < (crate::tile::MINY - 64) as f64 { v.removed = true; return; }
        // applyGravity
        v.vel[1] -= if v.in_water { 0.005 } else { 0.04 };
        let rail = self.rail_at(v.pos[0], v.pos[1], v.pos[2]);
        v.on_rails = rail.is_some();
        match rail {
            Some((bp, name, shape)) => {
                self.move_along_track(v, bp, &name, &shape);
                if name == "activator_rail" { let on = self.prop(bp, "powered") == "true"; self.activate_cart(v, on); }
            }
            None => self.come_off_track(v),
        }
        if v.removed { return; }
        // checkInsideBlocks: detector rails (DetectorRailBlock.entityInside when not powered), told once the cart is back
        let b = v.bb();
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            if self.name_at([x, y, z]) == "detector_rail" && self.prop([x, y, z], "powered") != "true" { self.ents.ride.detectors.push([x, y, z]); }
        } } }
        v.pitch = 0.0;
        let (d, e) = (v.old[0] - v.pos[0], v.old[2] - v.pos[2]);
        if d * d + e * e > 0.001 {
            v.yaw = (super::super::atan2(e, d) * 180.0 / std::f64::consts::PI) as f32;
            if v.flipped { v.yaw += 180.0; }
        }
        let f = super::super::wrap(v.yaw - v.yaw_o) as f64;
        if f < -170.0 || f >= 170.0 { v.yaw += 180.0; v.flipped = !v.flipped; }
        v.yaw %= 360.0;                                                            // setRot(getYRot(), getXRot()) (unit DT8)
    }
    /// AbstractMinecart.comeOffTrack.
    fn come_off_track(&mut self, v: &mut Vehicle) {
        let d = Self::cart_max_speed(v);
        v.vel = [v.vel[0].clamp(-d, d), v.vel[1], v.vel[2].clamp(-d, d)];
        if v.ground { v.vel = [v.vel[0] * 0.5, v.vel[1] * 0.5, v.vel[2] * 0.5]; }
        let m = v.vel;
        self.vmove(v, m, false);
        if !v.ground { v.vel = [v.vel[0] * 0.95, v.vel[1] * 0.95, v.vel[2] * 0.95]; }
    }
    /// AbstractMinecart.moveAlongTrack (MinecartFurnace's push kept along the track).
    fn move_along_track(&mut self, v: &mut Vehicle, bp: P, name: &str, shape: &str) {
        v.fall = 0.0;
        let (mut d, mut e, mut f) = (v.pos[0], v.pos[1], v.pos[2]);
        let vec3 = self.cart_track_pos(d, e, f);
        e = bp[1] as f64;
        let (mut bl, mut bl2) = (false, false);
        if name == "powered_rail" { bl = self.prop(bp, "powered") == "true"; bl2 = !bl; }
        let mut g = 0.0078125;
        if v.in_water { g *= 0.2; }
        match shape {
            "ascending_east" => { v.vel[0] -= g; e += 1.0; }
            "ascending_west" => { v.vel[0] += g; e += 1.0; }
            "ascending_north" => { v.vel[2] += g; e += 1.0; }
            "ascending_south" => { v.vel[2] -= g; e += 1.0; }
            _ => {}
        }
        let (a, b) = exits(shape);
        let (mut h, mut i) = ((b[0] - a[0]) as f64, (b[2] - a[2]) as f64);
        let j = (h * h + i * i).sqrt();
        if v.vel[0] * h + v.vel[2] * i < 0.0 { h = -h; i = -i; }
        let l = hlen(v.vel).min(2.0);
        v.vel = [l * h / j, v.vel[1], l * i / j];
        // the player in the seat pushes a slow cart
        if let Some(&first) = self.passengers_of(v.id).first() {
            if self.players.iter().any(|p| p.eid == first) {
                let pv = self.ents.ride.pvel.get(&first).copied().unwrap_or([0.0; 3]);
                if hsq(pv) > 1.0E-4 && hsq(v.vel) < 0.01 { v.vel[0] += pv[0] * 0.1; v.vel[2] += pv[2] * 0.1; bl2 = false; }
            }
        }
        if bl2 {
            if hlen(v.vel) < 0.03 { v.vel = [0.0; 3]; } else { v.vel = [v.vel[0] * 0.5, 0.0, v.vel[2] * 0.5]; }
        }
        let (o, p) = (bp[0] as f64 + 0.5 + a[0] as f64 * 0.5, bp[2] as f64 + 0.5 + a[2] as f64 * 0.5);
        let (q, r) = (bp[0] as f64 + 0.5 + b[0] as f64 * 0.5, bp[2] as f64 + 0.5 + b[2] as f64 * 0.5);
        let (h, i) = (q - o, r - p);
        let s = if h == 0.0 { f - bp[2] as f64 } else if i == 0.0 { d - bp[0] as f64 } else { ((d - o) * h + (f - p) * i) * 2.0 };
        d = o + h * s; f = p + i * s;
        v.pos = [d, e, f];
        let t = if self.passengers_of(v.id).is_empty() { 1.0 } else { 0.75 };
        let u = Self::cart_max_speed(v);
        let m = [(t * v.vel[0]).clamp(-u, u), 0.0, (t * v.vel[2]).clamp(-u, u)];
        self.vmove(v, m, false);
        if v.removed { return; }
        let (fx, fz) = (v.pos[0].floor() as i32 - bp[0], v.pos[2].floor() as i32 - bp[2]);
        if a[1] != 0 && fx == a[0] && fz == a[2] { v.pos[1] += a[1] as f64; }
        else if b[1] != 0 && fx == b[0] && fz == b[2] { v.pos[1] += b[1] as f64; }
        self.natural_slowdown(v);
        let vec34 = self.cart_track_pos(v.pos[0], v.pos[1], v.pos[2]);
        if let (Some(n4), Some(n3)) = (vec34, vec3) {
            let dv = (n3[1] - n4[1]) * 0.05;
            let w = hlen(v.vel);
            if w > 0.0 { v.vel = [v.vel[0] * (w + dv) / w, v.vel[1], v.vel[2] * (w + dv) / w]; }
            v.pos[1] = n4[1];
        }
        let (x, y) = (v.pos[0].floor() as i32, v.pos[2].floor() as i32);
        if x != bp[0] || y != bp[2] { let w = hlen(v.vel); v.vel = [w * (x - bp[0]) as f64, v.vel[1], w * (y - bp[2]) as f64]; }
        if bl {
            let w = hlen(v.vel);
            if w > 0.01 { v.vel[0] += v.vel[0] / w * 0.06; v.vel[2] += v.vel[2] / w * 0.06; }
            else {
                let (mut aa, mut ab) = (v.vel[0], v.vel[2]);
                let cond = |s: &Self, c: P| s.bf(c).conductor;
                if shape == "east_west" {
                    if cond(self, [bp[0] - 1, bp[1], bp[2]]) { aa = 0.02; } else if cond(self, [bp[0] + 1, bp[1], bp[2]]) { aa = -0.02; }
                } else if shape == "north_south" {
                    if cond(self, [bp[0], bp[1], bp[2] - 1]) { ab = 0.02; } else if cond(self, [bp[0], bp[1], bp[2] + 1]) { ab = -0.02; }
                } else { return self.furnace_track(v); }
                v.vel = [aa, v.vel[1], ab];
            }
        }
        self.furnace_track(v);
    }
    /// MinecartFurnace.moveAlongTrack's end: the push follows the cart's direction.
    fn furnace_track(&mut self, v: &mut Vehicle) {
        if v.kind != VKind::FurnaceMinecart { return; }
        let f = hsq(v.vel);
        let g = v.push[0] * v.push[0] + v.push[1] * v.push[1];
        if g > 1.0E-4 && f > 0.001 { let (h, i) = (f.sqrt(), g.sqrt()); v.push = [v.vel[0] / h * i, v.vel[2] / h * i]; }
    }
    /// applyNaturalSlowdown (MinecartFurnace's first).
    fn natural_slowdown(&mut self, v: &mut Vehicle) {
        if v.kind == VKind::FurnaceMinecart {
            let mut d = v.push[0] * v.push[0] + v.push[1] * v.push[1];
            if d > 1.0E-7 {
                d = d.sqrt(); v.push = [v.push[0] / d, v.push[1] / d];
                let mut m = [v.vel[0] * 0.8 + v.push[0], 0.0, v.vel[2] * 0.8 + v.push[1]];
                if v.in_water { m = [m[0] * 0.1, 0.0, m[2] * 0.1]; }
                v.vel = m;
            } else { v.vel = [v.vel[0] * 0.98, 0.0, v.vel[2] * 0.98]; }
        }
        let d = if self.passengers_of(v.id).is_empty() { 0.96 } else { 0.997 };
        v.vel = [v.vel[0] * d, 0.0, v.vel[2] * d];
        if v.in_water { let k = 0.95f32 as f64; v.vel = [v.vel[0] * k, 0.0, v.vel[2] * k]; }
    }
    /// activateMinecart of each kind on an activator rail.
    fn activate_cart(&mut self, v: &mut Vehicle, on: bool) {
        match v.kind {
            VKind::Minecart => if on {
                if !self.passengers_of(v.id).is_empty() { self.ents.ride.eject_after.push(v.id); }
                if v.hurt == 0 { v.hurt_dir = -v.hurt_dir; v.hurt = 10; v.damage = 50.0; v.hurt_marked = true; v.impulse = true; }
            },
            VKind::HopperMinecart => { if v.enabled != !on { v.enabled = !on; } }
            VKind::TntMinecart => if on && v.fuse < 0 { v.fuse = 80; self.ents.ev.push(super::super::track::Ev::Status(v.id, 10)); },
            _ => {}
        }
    }
    /// A minecart's fall onto the ground (Entity.causeFallDamage: MinecartTNT explodes from 3 blocks).
    pub fn cart_fall(&mut self, v: &mut Vehicle) {
        if v.kind == VKind::TntMinecart && v.fall >= 3.0 { let h = (v.fall / 10.0) as f64; self.ents.ride.explode.push((v.id, h * h)); }
    }
    /// The rest of AbstractMinecart.tick and the subtypes' ticks with the cart back in the level: detector rails, the entities around
    /// (a moving rideable cart takes mobs on, else pushes; any cart pushes the carts it touches), the fluids, the furnace's fuel, the
    /// hopper's suck, the TNT's fuse and collision.
    pub fn cart_after_tick(&mut self, id: i32) {
        for c in std::mem::take(&mut self.ents.ride.detectors) { self.sync_carts(); crate::redstone::inside_cell(&mut self.s, c); }
        let Some(v) = self.vehicle(id).cloned() else { return };
        if !v.removed {
            let b = v.bb();
            let q = [b[0] - 0.2f32 as f64, b[1], b[2] - 0.2f32 as f64, b[3] + 0.2f32 as f64, b[4], b[5] + 0.2f32 as f64];
            if v.kind == VKind::Minecart && hsq(v.vel) > 0.01 {
                for e in self.vehicle_neighbours(id, q, true) {
                    let player = self.players.iter().any(|p| p.eid == e);
                    let golem = self.ents.get(e).map_or(false, |m| m.kind == super::Kind::IronGolem);
                    let cart = self.vehicle(e).map_or(false, |x| x.kind.cart());
                    if !player && !golem && !cart && self.passengers_of(id).is_empty() && self.vehicle_id(e).is_none() { self.start_riding(e, id, false); }
                    else { self.push_by(e, id); }
                }
            } else {
                for e in self.vehicle_neighbours(id, q, false) {
                    if self.vehicle_id(e) == Some(id) { continue; }
                    if self.vehicle(e).map_or(false, |x| x.kind.cart() && !x.removed) { self.push_by(e, id); }
                }
            }
        }
        // updateInWaterStateAndDoFluidPushing, lava, firstTick; the subtypes
        if let Some(mut v) = self.vtake(id) {
            if !v.removed {
                self.vehicle_fluids(&mut v);
                v.first_tick = false;
                if v.kind == VKind::FurnaceMinecart {
                    if v.fuel > 0 { v.fuel -= 1; }
                    if v.fuel <= 0 { v.push = [0.0; 2]; }
                    if v.fuel > 0 { let _ = v.rng.next_int_b(4); }
                }
                if v.kind == VKind::TntMinecart {
                    let d = hsq(v.vel);
                    if v.fuse > 0 { v.fuse -= 1; } else if v.fuse == 0 { self.ents.ride.explode.push((id, d)); }
                    if v.hcoll && d >= 0.01f32 as f64 { self.ents.ride.explode.push((id, d)); }
                }
            }
            self.vput(v);
        }
        for id in std::mem::take(&mut self.ents.ride.lava_pending) { self.vehicle_hurt(id, 4.0, super::super::Src::env("lava"), false); }
        for id in std::mem::take(&mut self.ents.ride.eject_after) { self.eject_passengers(id); }
        if self.vehicle(id).map_or(false, |v| v.kind == VKind::HopperMinecart && v.enabled && !v.removed) { self.cart_suck(id); }
        for (tid, d) in std::mem::take(&mut self.ents.ride.explode) { self.cart_explode(tid, d); }
        self.sync_carts();
    }
    /// MinecartTNT.explode: radius 4 + random x 1.5 x min(sqrt(speed), 5), TNT interaction; the cart is gone.
    fn cart_explode(&mut self, id: i32, d: f64) {
        let Some(v) = self.vehicle_mut(id) else { return };
        if v.removed { return; }
        let e = d.sqrt().min(5.0);
        let r = (4.0 + v.rng.next_double() * 1.5 * e) as f32;
        let (p, primed) = (v.pos, v.fuse > -1);
        v.removed = true;
        let calc = super::super::boss::Calc { primed_cart: primed, ..super::super::boss::Calc::default() };   // EntityBasedExplosionDamageCalculator (unit DT12)
        self.explode_with(Some(id), p, r, super::super::boom::Interaction::Destroy, None, &calc);
    }
    /// MinecartHopper.suckInItems: HopperBlockEntity.suckInItems at (x, y + 0.5 + 1, z) (the container above through its down face, else
    /// the item entities over it unless a full block is there: isGridAligned is false, so never), then the items within the cart's box
    /// inflated by 0.25, 0, 0.25.
    fn cart_suck(&mut self, id: i32) {
        let Some(v) = self.vehicle(id).cloned() else { return };
        let above = [v.pos[0].floor() as i32, (v.pos[1] + 0.5 + 1.0).floor() as i32, v.pos[2].floor() as i32];
        let (x, y, z) = (v.pos[0], v.pos[1] + 0.5, v.pos[2]);
        let suck = [x - 0.5, y - 0.5 + 0.6875, z - 0.5, x + 0.5, y - 0.5 + 2.0, z + 0.5];
        let b = v.bb();
        let near = [b[0] - 0.25, b[1], b[2] - 0.25, b[3] + 0.25, b[4], b[5] + 0.25];
        if self.suck_into_cell(above, vcell(id), 5, suck) { return; }
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), &near)).map(|e| e.id).collect();
        for e in ids { if self.absorb_into_cell(vcell(id), 5, e) { return; } }
    }
    /// The carts the detector rails see (DetectorRailBlock.getInteractingMinecartOfType) with each one's comparator reading
    /// (AbstractContainerMenu.getRedstoneSignalFromContainer; -1 for carts without a container).
    pub fn sync_carts(&mut self) {
        let d = self.d.clone();
        let list: Vec<([f64; 6], i32)> = self.ents.ride.vehicles.iter().flatten().filter(|v| v.kind.cart() && !v.removed).map(|v| {
            let n = v.kind.size();
            if n == 0 { return (v.bb(), -1); }
            let f: f32 = self.bes.get(&vcell(v.id)).map_or(0.0, |s| s.iter().flatten().map(|it| it.n as f32 / it.max(&d).min(99) as f32).sum::<f32>()) / n as f32;
            (v.bb(), (f * 14.0).floor() as i32 + (f > 0.0) as i32)
        }).collect();
        self.s.rs.carts = list;
    }
    /// AbstractMinecart.push(Entity) of the cart `this` by `other`.
    pub fn cart_push(&mut self, this: i32, other: i32) {
        if self.vehicle_id(other) == Some(this) { return; }
        let (Some(a), Some(b)) = (self.ent_pos(this), self.ent_pos(other)) else { return };
        let (mut d, mut e) = (b[0] - a[0], b[2] - a[2]);
        let mut f = d * d + e * e;
        if f < 1.0E-4f32 as f64 { return; }
        f = f.sqrt(); d /= f; e /= f;
        let g = (1.0 / f).min(1.0);
        d *= g; e *= g; d *= 0.1f32 as f64; e *= 0.1f32 as f64; d *= 0.5; e *= 0.5;
        let other_kind = self.vehicle(other).filter(|x| x.kind.cart()).map(|x| x.kind);
        let Some(ok) = other_kind else { self.ent_push(this, [-d, 0.0, -e]); self.ent_push(other, [d / 4.0, 0.0, e / 4.0]); return };
        let this_kind = self.vehicle(this).map_or(VKind::Minecart, |x| x.kind);
        let norm = |x: f64, z: f64| { let l = (x * x + z * z).sqrt(); if l < 1.0E-5 { [0.0, 0.0] } else { [x / l, z / l] } };
        let v3 = norm(b[0] - a[0], b[2] - a[2]);
        let yaw = self.ent_yaw(this) * super::super::DEG;
        let v32 = norm(mth_cos(yaw) as f64, mth_sin(yaw) as f64);
        if (v3[0] * v32[0] + v3[1] * v32[1]).abs() < 0.8f32 as f64 { return; }
        let (v33, v34) = (self.ent_vel(this), self.ent_vel(other));
        let furnace = VKind::FurnaceMinecart;
        if ok == furnace && this_kind != furnace {
            self.ent_set_vel(this, [v33[0] * 0.2, v33[1], v33[2] * 0.2]); self.ent_push(this, [v34[0] - d, 0.0, v34[2] - e]);
            self.ent_set_vel(other, [v34[0] * 0.95, v34[1], v34[2] * 0.95]);
        } else if ok != furnace && this_kind == furnace {
            self.ent_set_vel(other, [v34[0] * 0.2, v34[1], v34[2] * 0.2]); self.ent_push(other, [v33[0] + d, 0.0, v33[2] + e]);
            self.ent_set_vel(this, [v33[0] * 0.95, v33[1], v33[2] * 0.95]);
        } else {
            let (k, l) = ((v34[0] + v33[0]) / 2.0, (v34[2] + v33[2]) / 2.0);
            self.ent_set_vel(this, [v33[0] * 0.2, v33[1], v33[2] * 0.2]); self.ent_push(this, [k - d, 0.0, l - e]);
            self.ent_set_vel(other, [v34[0] * 0.2, v34[1], v34[2] * 0.2]); self.ent_push(other, [k + d, 0.0, l + e]);
        }
    }
    /// MinecartItem.useOn: on a rail a cart of the item's type at the rail (0.0625 up, 0.5 more on a slope); the item shrinks even in
    /// creative; anything else FAILs.
    pub fn minecart_use_on(&mut self, pi: usize, slot: usize, c: P, it: &Item) -> bool {
        let Some((k, _)) = super::vehicle_of_item(&it.id) else { return false };
        if !k.cart() || !rail(&self.name_at(c)) { return false; }
        let d = if self.prop(c, "shape").starts_with("ascending") { 0.5 } else { 0.0 };
        self.add_vehicle(k, 0, [c[0] as f64 + 0.5, c[1] as f64 + 0.0625 + d, c[2] as f64 + 0.5], 0.0);
        if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } }
        true
    }
}
