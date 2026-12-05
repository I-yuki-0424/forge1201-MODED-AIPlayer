//! Portals (unit U16): standing in one (Entity.setAsInsidePortal, PortalProcessor, Entity.handlePortal), the nether portal's destination
//! (NetherPortalBlock.getPortalDestination / getExitPortal / createDimensionTransition, PortalForcer.findClosestPortalPosition through the
//! POI manager's nether_portal records and createPortal, BlockUtil.getLargestRectangleAround, PortalShape.getRelativePosition), the end
//! portal (EndPortalBlock: to the End onto EndPlatformFeature's obsidian platform at (100, 48, 0), from the End the credits once and then
//! the respawn point), eyes of ender in end portal frames (EnderEyeItem.useOn, EndPortalFrameBlock's portal pattern).
//!
//! Players only: mobs and items standing in a portal do not travel. Differences: PortalShape.findCollisionFreePosition (the nearest free
//! box) is not searched, the exit position is used as computed; the world border is the vanilla default (never reached); the portal
//! tickets are not modelled; a gateway's block event (the beam) is not sent, and its exit far out is outside the loaded window.
use super::dims::{self, PortalKind, END, NETHER, OVERWORLD};
use super::Server;
use crate::json::J;

type P = [i32; 3];

/// Direction.Axis of a portal block: 0 x, 2 z.
fn axis_of(s: &Server, c: P) -> Option<usize> { match s.prop(c, "axis").as_str() { "x" => Some(0), "z" => Some(2), _ => None } }
fn add(p: P, k: usize, n: i32) -> P { let mut q = p; q[k] += n; q }

/// BlockUtil.getLargestRectangleAround(pos, axis, 21, Y, 21, pred): the min corner and the sizes along the axis and up.
pub fn largest_rectangle(pos: P, axis: usize, i: i32, j: i32, pred: &dyn Fn(P) -> bool) -> (P, i32, i32) {
    let limit = |from: P, k: usize, step: i32, max: i32| { let mut n = 0; let mut c = from; while n < max { c = add(c, k, step); if !pred(c) { break; } n += 1; } n };
    let k = limit(pos, axis, -1, i);
    let l = limit(pos, axis, 1, i);
    let m = k;
    let mut b: Vec<(i32, i32)> = vec![(0, 0); (k + 1 + l) as usize];
    b[k as usize] = (limit(pos, 1, -1, j), limit(pos, 1, 1, j));
    let n = b[k as usize].0;
    for o in 1..=k { let prev = b[(m - (o - 1)) as usize]; let at = add(pos, axis, -o); b[(m - o) as usize] = (limit(at, 1, -1, prev.0), limit(at, 1, 1, prev.1)); }
    for o in 1..=l { let prev = b[(m + o - 1) as usize]; let at = add(pos, axis, o); b[(m + o) as usize] = (limit(at, 1, -1, prev.0), limit(at, 1, 1, prev.1)); }
    let (mut o, mut p, mut q, mut r) = (0, 0, 0, 0);
    let mut is = vec![0i32; b.len()];
    for s in (0..=n).rev() {
        for (t, bt) in b.iter().enumerate() { let u = n - bt.0; let v = n + bt.1; is[t] = if s >= u && s <= v { v + 1 - s } else { 0 }; }
        let ((lo, hi), h) = max_rectangle_location(&is);
        let u = 1 + hi - lo;
        if u * h > q * r { o = lo; p = s; q = u; r = h; }
    }
    (add(add(pos, axis, o - m), 1, p - n), q, r)
}
/// BlockUtil.getMaxRectangleLocation: the largest rectangle under a histogram ((first, last), height).
pub fn max_rectangle_location(is: &[i32]) -> ((i32, i32), i32) {
    let (mut i, mut j, mut k) = (0i32, 0i32, 0i32);
    let mut st: Vec<i32> = vec![0];
    for l in 1..=is.len() as i32 {
        let m = if l == is.len() as i32 { 0 } else { is[l as usize] };
        while let Some(&top) = st.last() {
            let n = is[top as usize];
            if m >= n { st.push(l); break; }
            st.pop();
            let o = st.last().map_or(0, |t| t + 1);
            if n * (l - o) > k * (j - i) { j = l; i = o; k = n; }
        }
        if st.is_empty() { st.push(l); }
    }
    ((i, j - 1), k)
}
/// BlockPos.spiralAround(pos, r, first, second): the (x, z) of the spiral from the centre.
pub fn spiral_around(c: P, r: i32, d1: P, d2: P) -> Vec<(i32, i32)> {
    let dirs = [d1, d2, [-d1[0], -d1[1], -d1[2]], [-d2[0], -d2[1], -d2[2]]];
    let (mut last, legs) = ([c[0] + d2[0], c[1], c[2] + d2[2]], 4 * r);
    let (mut leg, mut size, mut idx) = (-1i32, 0i32, 0i32);
    let mut out = vec![];
    loop {
        let d = dirs[((leg + 4) % 4) as usize];
        last = [last[0] + d[0], last[1], last[2] + d[2]];
        if idx >= size { if leg >= legs { break; } leg += 1; idx = 0; size = leg / 2 + 1; }
        idx += 1;
        out.push((last[0], last[2]));
    }
    out
}
/// PortalShape.getRelativePosition(rect, axis, pos, width, height).
pub fn relative_position(rect: (P, i32, i32), axis: usize, pos: [f64; 3], w: f64, h: f64) -> [f64; 3] {
    let (bp, a1, a2) = rect;
    let d = a1 as f64 - w;
    let e = a2 as f64 - h;
    let g = if d > 0.0 { let f = bp[axis] as f64 + w / 2.0; ((pos[axis] - f) / d).clamp(0.0, 1.0) } else { 0.5 };
    let f = if e > 0.0 { ((pos[1] - bp[1] as f64) / e).clamp(0.0, 1.0) } else { 0.0 };
    let a2x = if axis == 0 { 2 } else { 0 };
    [g, f, pos[a2x] - (bp[a2x] as f64 + 0.5)]
}

impl Server {
    // ---- standing in a portal ----
    /// entityInside of a portal block for the player at `pi` whose box is `b`: Entity.setAsInsidePortal (alive, not riding; the end portal
    /// only when the box meets its shape y 6/16..12/16; in the End the end portal shows the credits to a player who has not seen them).
    pub fn portal_inside(&mut self, pi: usize, c: P, b: [f64; 6]) {
        let (eid, dead) = (self.players[pi].eid, self.players[pi].dead || self.players[pi].hp <= 0.0);
        if dead { return; }
        let kind = match self.s.name(c[0], c[1], c[2]) { "nether_portal" => PortalKind::Nether, "end_portal" => PortalKind::End, "end_gateway" => return self.gateway_inside(pi, c), _ => return };
        if kind == PortalKind::End {
            let (lo, hi) = (c[1] as f64 + 6.0 / 16.0, c[1] as f64 + 12.0 / 16.0);
            if !(b[1] < hi && b[4] > lo) { return; }
            if self.dims.dim == END && !self.dims.seen_credits.contains(&eid) { self.show_end_credits(pi); return; }
        }
        let st = self.dims.portal.entry(eid).or_default();
        // Player.getDimensionChangingDelay: 10
        if st.cooldown > 0 { st.cooldown = 10; return; }
        if st.kind == Some(kind) { st.entry = c; st.inside = true; } else { *st = dims::Portal { kind: Some(kind), entry: c, time: 0, inside: true, cooldown: st.cooldown }; }
    }
    /// Entity.handlePortal: the cooldown counts down; the processor (PortalProcessor.processPortalTeleportation) counts the ticks inside
    /// (decaying by 4 a tick outside) and, past the portal's transition time, sets the cooldown and travels; an expired one is dropped.
    /// True when the player went to another level.
    pub fn portal_tick(&mut self, pi: usize) -> bool {
        let Some(p) = self.players.get(pi) else { return false };
        let (eid, alive, gm) = (p.eid, !p.dead && p.hp > 0.0, p.gm);
        let Some(st) = self.dims.portal.get_mut(&eid) else { return false };
        if st.cooldown > 0 { st.cooldown -= 1; }
        let Some(kind) = st.kind else { if st.cooldown == 0 { self.dims.portal.remove(&eid); } return false };
        let delay = match kind {
            // NetherPortalBlock.getPortalTransitionTime: a player waits playersNetherPortalDefaultDelay (80), with invulnerable abilities
            // playersNetherPortalCreativeDelay (1)
            PortalKind::Nether => {
                let (k, d) = if gm == 1 || gm == 3 { ("playersNetherPortalCreativeDelay", 1) } else { ("playersNetherPortalDefaultDelay", 80) };
                self.rules.get(k).and_then(|v| v.parse::<i32>().ok()).unwrap_or(d).max(1)
            }
            _ => 0,
        };
        let Some(st) = self.dims.portal.get_mut(&eid) else { return false };
        let fire = if !st.inside { st.time = (st.time - 4).max(0); false } else { st.inside = false; alive && { let t = st.time; st.time += 1; t >= delay } };
        if fire {
            st.cooldown = 10;
            let entry = st.entry;
            return self.portal_travel(pi, kind, entry);
        }
        if st.time <= 0 { st.kind = None; }
        false
    }
    fn portal_travel(&mut self, pi: usize, kind: PortalKind, entry: P) -> bool {
        match kind {
            PortalKind::Nether => match self.nether_destination(pi, entry) { Some((to, pos, yaw, pitch)) => self.change_dimension(pi, to, pos, yaw, pitch, true), None => false },
            PortalKind::End => self.end_travel(pi),
            PortalKind::Gateway => match self.gateway_destination(entry) {
                Some(v) => { let (yaw, pitch) = (self.players[pi].yaw, self.players[pi].pitch); let d = self.dims.dim; self.change_dimension(pi, d, v, yaw, pitch, false) }
                None => false,
            },
        }
    }

    // ---- the nether portal ----
    /// NetherPortalBlock.getPortalDestination for the player: the other level of the pair, the position scaled (8 or 1/8), the closest
    /// portal there or a new one, and the place in it matching the place in the portal left.
    pub fn nether_destination(&mut self, pi: usize, entry: P) -> Option<(u8, [f64; 3], f64, f64)> {
        let p = &self.players[pi];
        let (pos, yaw, pitch, h) = (p.pos, p.yaw, p.pitch, p.height());
        self.nether_destination_for(entry, pos, yaw, pitch, 0.6f32 as f64, h as f32 as f64).map(|x| (x.0, x.1, x.2, x.3))
    }
    /// The nether portal's destination for an entity at `pos` of width `w` and height `h` (the level left active): the level, the position,
    /// the yaw and pitch, and whether the portal there turns the entity (its motion turned too: createDimensionTransition's vec33).
    pub fn nether_destination_for(&mut self, entry: P, pos: [f64; 3], yaw: f64, pitch: f64, w: f64, h: f64) -> Option<(u8, [f64; 3], f64, f64, bool)> {
        let from = self.dims.dim;
        let to = if from == NETHER { OVERWORLD } else { NETHER };
        if !self.ensure_level(to) { return None; }
        let k = dims::teleportation_scale(from, to);
        let target = [(pos[0] * k).floor() as i32, pos[1].floor() as i32, (pos[2] * k).floor() as i32];
        // getDimensionTransitionFromExit's half in the level left: the rectangle of the portal and the place in it
        let st = self.s.blk(entry[0], entry[1], entry[2]);
        let (axis, rel) = match axis_of(self, entry) {
            Some(a) => { let rect = largest_rectangle(entry, a, 21, 21, &|c| self.s.blk(c[0], c[1], c[2]) == st); (a, relative_position(rect, a, pos, w, h)) }
            None => (0, [0.5, 0.0, 0.0]),
        };
        let to_nether = to == NETHER;
        self.with_level(to, |s| {
            // unit W6: the destination's chunks generated where missing (the portal search and createPortal read them; the portal ticket)
            s.gen_around(target[0] >> 4, target[2] >> 4, 3);
            let rect = match s.find_closest_portal(target, to_nether) {
                Some(f) => { let fs = s.s.blk(f[0], f[1], f[2]); let a = axis_of(s, f).unwrap_or(0); largest_rectangle(f, a, 21, 21, &|c| s.s.blk(c[0], c[1], c[2]) == fs) }
                None => s.create_portal(target, axis)?,
            };
            // createDimensionTransition
            let (bp, d, e) = rect;
            let axis2 = axis_of(s, bp).unwrap_or(0);
            let turn = if axis == axis2 { 0.0 } else { 90.0 };
            let hh = w / 2.0 + (d as f64 - w) * rel[0];
            let j = (e as f64 - h) * rel[1];
            let kk = 0.5 + rel[2];
            let x = axis2 == 0;
            let v = [bp[0] as f64 + if x { hh } else { kk }, bp[1] as f64 + j, bp[2] as f64 + if x { kk } else { hh }];
            Some((to, v, (yaw as f32 + turn as f32) as f64, pitch, turn != 0.0))
        })?
    }
    /// PortalForcer.findClosestPortalPosition: the nether_portal POI records within 16 (to the nether) or 128 (to the overworld) on x and z
    /// that are still portal blocks, the nearest (distSqr, then the lowest y; the first found on a tie).
    pub fn find_closest_portal(&mut self, at: P, to_nether: bool) -> Option<P> {
        let r = if to_nether { 16 } else { 128 };
        let pred = |t: crate::poi::PoiType| t == crate::poi::PoiType::NetherPortal;
        let all: Vec<P> = self.s.rt.poi.get_in_square(&pred, at, r, crate::poi::Occupancy::Any).map(|rec| rec.pos()).collect();
        let mut best: Option<(f64, i32, P)> = None;
        for p in all {
            if axis_of(self, p).is_none() { continue; }
            let d = crate::poi::dist_sqr(p, at);
            if best.map_or(true, |b| d < b.0 || (d == b.0 && p[1] < b.1)) { best = Some((d, p[1], p)); }
        }
        best.map(|b| b.2)
    }
    fn replaceable(&self, c: P) -> bool {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return false };
        let n = self.d.block(b).name.as_str();
        let fluid = matches!(n, "water" | "lava" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || self.d.prop_any(b, "waterlogged").as_deref() == Some("true");
        self.d.fact(b).replaceable && !fluid
    }
    fn solid_at(&self, c: P) -> bool { self.s.blk(c[0], c[1], c[2]).map_or(false, |b| self.d.fact(b).motion) }
    /// PortalForcer.canHostFrame.
    fn can_host_frame(&self, p: P, dir: P, i: i32) -> bool {
        let d2 = [-dir[2], 0, dir[0]];
        for j in -1..3 { for k in -1..4 {
            let c = [p[0] + dir[0] * j + d2[0] * i, p[1] + k, p[2] + dir[2] * j + d2[2] * i];
            if k < 0 && !self.solid_at(c) { return false; }
            if k >= 0 && !self.replaceable(c) { return false; }
        } }
        true
    }
    /// PortalForcer.createPortal(pos, axis): the best place in a spiral of 16 around (a frame on solid ground with room on both sides, else
    /// on one side), else a platform of obsidian at y clamped to 70 .. top - 9; the obsidian frame and the 2 x 3 portal blocks.
    pub fn create_portal(&mut self, at: P, axis: usize) -> Option<(P, i32, i32)> {
        let dir: P = if axis == 0 { [1, 0, 0] } else { [0, 0, 1] };
        let d2 = [-dir[2], 0, dir[0]];
        let (mut d, mut e) = (-1.0f64, -1.0f64);
        let (mut best, mut best1): (Option<P>, Option<P>) = (None, None);
        let top = dims::portal_top(self.dims.dim);
        let min = dims::dim_type(self.dims.dim).min_y.max(crate::tile::MINY);
        for (x, z) in spiral_around(at, 16, [1, 0, 0], [0, 0, 1]) {
            let k = top.min(self.top(x, z));
            let mut l = k;
            while l >= min {
                let c = [x, l, z];
                if self.replaceable(c) {
                    let m = l;
                    while l > min && self.replaceable([x, l - 1, z]) { l -= 1; }
                    if l + 4 <= top {
                        let n = m - l;
                        if n <= 0 || n >= 3 {
                            let c = [x, l, z];
                            if self.can_host_frame(c, dir, 0) {
                                let f = crate::poi::dist_sqr(at, c);
                                if self.can_host_frame(c, dir, -1) && self.can_host_frame(c, dir, 1) && (d == -1.0 || d > f) { d = f; best = Some(c); }
                                if d == -1.0 && (e == -1.0 || e > f) { e = f; best1 = Some(c); }
                            }
                        }
                    }
                }
                l -= 1;
            }
        }
        if d == -1.0 && e != -1.0 { best = best1; d = e; }
        let air = self.d.air;
        let obs = self.d.bid("obsidian");
        let p = match best {
            Some(p) if d != -1.0 => p,
            _ => {
                let o = (min + 1).max(70);
                let q = top - 9;
                if q < o { return None; }
                let p = [at[0] - dir[0], at[1].clamp(o, q), at[2] - dir[2]];
                for lx in -1..2 { for m in 0..2 { for n in -1..3 {
                    let st = if n < 0 { obs } else { air };
                    self.s.set(p[0] + m * dir[0] + lx * d2[0], p[1] + n, p[2] + m * dir[2] + lx * d2[2], st);
                } } }
                p
            }
        };
        for o in -1..3 { for q in -1..4 { if o == -1 || o == 2 || q == -1 || q == 3 { self.s.set(p[0] + o * dir[0], p[1] + q, p[2] + o * dir[2], obs); } } }
        let st = self.d.state_of("nether_portal", &[("axis".into(), if axis == 0 { "x" } else { "z" }.into())]).unwrap_or(air);
        for o in 0..2 { for k in 0..3 { self.s.set(p[0] + o * dir[0], p[1] + k, p[2] + o * dir[2], st); } }
        Some((p, 2, 3))
    }

    // ---- the end portal ----
    /// EndPortalBlock.getPortalDestination for the player: to the End (the obsidian platform made, at (100.5, 49, 0.5) facing west), or
    /// from the End to the respawn point (findRespawnPositionAndUseSpawnBlock) or the world spawn in the overworld.
    fn end_travel(&mut self, pi: usize) -> bool {
        if self.dims.dim == END {
            if !self.ensure_level(OVERWORLD) { return false; }
            // the respawn point is read in the overworld, with the player there
            return self.change_dimension_with(pi, OVERWORLD, true, |s, n| {
                let pitch = s.players[n].pitch;
                match s.respawn_point(n) { Some((v, y)) => (v, y, pitch), None => (s.world_spawn(), s.players[n].yaw, pitch) }
            });
        }
        if !self.ensure_level(END) { return false; }
        self.with_level(END, |s| { s.gen_around(6, 0, 2); s.end_platform([100, 49, 0], true) });
        let pitch = self.players[pi].pitch;
        self.change_dimension(pi, END, [100.5, 49.0, 0.5], 90.0, pitch, true)
    }
    /// EndPlatformFeature.createEndPlatform(level, pos, drop): 5 x 5 of obsidian under pos and three layers of air over it (z, then x,
    /// then y); a cell that differs is destroyed first (its drops when `drop`).
    pub fn end_platform(&mut self, p: P, drop: bool) {
        let (obs, air) = (self.d.bid("obsidian"), self.d.air);
        for i in -2..=2 { for j in -2..=2 { for k in -1..3 {
            let c = [p[0] + j, p[1] + k, p[2] + i];
            let want = if k == -1 { obs } else { air };
            let Some(b) = self.s.blk(c[0], c[1], c[2]) else { continue };
            if self.d.block(b).name == self.d.block(want).name { continue; }
            // UNIT drops: Level.destroyBlock's drops of the replaced block are not made (`drop`)
            let _ = drop;
            self.s.set(c[0], c[1], c[2], want);
        } } }
    }
    /// EnderEyeItem.useOn: an end portal frame without an eye gets one (the item used, level event 1503); a complete ring of frames with
    /// eyes facing in (EndPortalFrameBlock.getOrCreatePortalShape) fills its 3 x 3 inside with end portal blocks (global level event 1038).
    /// False when the item is not an eye of ender.
    pub fn ender_eye_use_on(&mut self, pi: usize, slot: usize, c: P, it: &super::items::Item) -> bool {
        if it.id != "ender_eye" { return false; }
        if self.name_at(c) != "end_portal_frame" || self.prop(c, "eye") == "true" { return false; }
        self.set_props(c, &[("eye", "true".into())]);
        if !self.players[pi].creative() { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        self.level_event(1503, c, 0);
        if let Some(m) = portal_frame_pattern().find(&self.s, c) {
            let b = m.front_top_left;
            let q = [b[0] - 3, b[1], b[2] - 3];
            let ep = self.d.bid("end_portal");
            for i in 0..3 { for j in 0..3 { self.s.set(q[0] + i, q[1], q[2] + j, ep); } }
            let j = J::o(vec![("effectId", J::n(1038)), ("location", J::o(vec![("x", J::n(q[0] + 1)), ("y", J::n(q[1])), ("z", J::n(q[2] + 1))])), ("data", J::n(0)), ("global", J::Bool(true))]);
            for v in 0..self.players.len() { self.send(v, "world_event", j.clone()); }
        }
        true
    }
}

fn frame(s: &crate::sim::Sim, st: Option<u16>, facing: &str) -> bool {
    st.map_or(false, |b| s.d.block(b).name == "end_portal_frame" && s.d.prop_any(b, "eye").as_deref() == Some("true") && s.d.prop_any(b, "facing").as_deref() == Some(facing))
}
fn frame_s(s: &crate::sim::Sim, st: Option<u16>) -> bool { frame(s, st, "south") }
fn frame_w(s: &crate::sim::Sim, st: Option<u16>) -> bool { frame(s, st, "west") }
fn frame_n(s: &crate::sim::Sim, st: Option<u16>) -> bool { frame(s, st, "north") }
fn frame_e(s: &crate::sim::Sim, st: Option<u16>) -> bool { frame(s, st, "east") }
/// EndPortalFrameBlock.getOrCreatePortalShape: "?vvv?", ">???<" x 3, "?^^^?" ('^' facing south, '>' west, 'v' north, '<' east).
pub fn portal_frame_pattern() -> super::mob::golem::BlockPattern {
    super::mob::golem::Builder::start().aisle(&["?vvv?", ">???<", ">???<", ">???<", "?^^^?"])
        .where_('?', |_, _| true).where_('^', frame_s).where_('>', frame_w).where_('v', frame_n).where_('<', frame_e).build()
}

/// TheEndGatewayBlockEntity's state: age, teleportCooldown, exitPortal, exactTeleport (kept per level and cell in `Dims.gateways`).
#[derive(Clone, Debug, Default)]
pub struct Gateway { pub age: i64, pub cooldown: i32, pub exit: Option<P>, pub exact: bool }

/// BlockPos.asLong.
pub fn as_long(p: P) -> i64 { ((p[0] as i64 & 0x3FF_FFFF) << 38) | ((p[2] as i64 & 0x3FF_FFFF) << 12) | (p[1] as i64 & 0xFFF) }

impl Server {
    fn gateway(&mut self, c: P) -> &mut Gateway { let d = self.dims.dim; self.dims.gateways.entry((d, c)).or_default() }
    /// TheEndGatewayBlockEntity.portalTick: the age, the cooldown counting down, else every 2400 ticks of age triggerCooldown (40; its
    /// block event (1, 0) only shows the beam on the clients and is not sent).
    pub fn gateway_tick(&mut self, c: P) {
        let g = self.gateway(c);
        g.age += 1;
        if g.cooldown > 0 { g.cooldown -= 1; } else if g.age % 2400 == 0 { g.cooldown = 40; }
    }
    /// EndGatewayBlock.entityInside: not cooling down, the entity is inside it and the gateway's cooldown starts.
    fn gateway_inside(&mut self, pi: usize, c: P) {
        if self.gateway(c).cooldown > 0 { return; }
        let eid = self.players[pi].eid;
        let st = self.dims.portal.entry(eid).or_default();
        if st.cooldown > 0 { st.cooldown = 10; } else if st.kind == Some(PortalKind::Gateway) { st.entry = c; st.inside = true; } else { *st = dims::Portal { kind: Some(PortalKind::Gateway), entry: c, time: 0, inside: true, cooldown: 0 }; }
        self.gateway(c).cooldown = 40;
    }
    /// EndGatewayBlock.getPortalDestination: TheEndGatewayBlockEntity.getPortalPosition (in the End without an exit: findOrCreateValidTeleportPos,
    /// a new gateway 10 above it leading back, its place the exit), then the exit itself when exact, else findExitPosition (the tallest
    /// block within 5 of two above the exit, one above it); the bottom centre of that cell, in the same level.
    pub fn gateway_destination(&mut self, c: P) -> Option<[f64; 3]> {
        if self.gateway(c).exit.is_none() && self.dims.dim == END {
            let p = self.find_or_create_valid_teleport_pos(c);
            let p2 = [p[0], p[1] + 10, p[2]];
            self.place_end_gateway(p2);
            self.dims.gateways.insert((END, p2), Gateway { exit: Some(c), exact: false, ..Default::default() });
            self.gateway(c).exit = Some(p2);
        }
        let g = self.gateway(c).clone();
        let e = g.exit?;
        let b = if g.exact { e } else { let t = self.find_tallest_block([e[0], e[1] + 2, e[2]], 5, false); [t[0], t[1] + 1, t[2]] };
        Some([b[0] as f64 + 0.5, b[1] as f64, b[2] as f64 + 0.5])
    }
    fn gw_full_block(&self, c: P) -> bool { self.s.blk(c[0], c[1], c[2]).map_or(false, |b| self.d.fact(b).full == 0x3F) }
    /// TheEndGatewayBlockEntity.findTallestBlock.
    fn find_tallest_block(&self, p: P, i: i32, all: bool) -> P {
        let (min, max) = (dims::dim_type(self.dims.dim).min_y, dims::portal_top(self.dims.dim).max(dims::dim_type(self.dims.dim).min_y + dims::dim_type(self.dims.dim).height - 1));
        let mut best: Option<P> = None;
        for j in -i..=i { for k in -i..=i {
            if j == 0 && k == 0 && !all { continue; }
            let mut l = max;
            while l > best.map_or(min, |b| b[1]) {
                let c = [p[0] + j, l, p[2] + k];
                if self.gw_full_block(c) && (all || self.name_at(c) != "bedrock") { best = Some(c); break; }
                l -= 1;
            }
        } }
        best.unwrap_or(p)
    }
    /// LevelChunk.getHighestFilledSectionIndex == -1 (the blocks set outside the window count).
    fn chunk_empty(&self, cx: i32, cz: i32) -> bool {
        let air = self.d.air;
        let loaded = self.s.tile.get(cx * 16, 0, cz * 16).is_some();
        if loaded {
            let (x0, z0) = (cx - self.s.tile.cx0, cz - self.s.tile.cz0);
            if let Some(Some(ch)) = self.s.tile.chunks.get((z0 * self.s.tile.w + x0) as usize) { if ch.secs.iter().any(|s| !matches!(s, crate::tile::Section::Uniform(b) if *b == air)) { return false; } }
        }
        !self.s.edits.iter().any(|(k, b)| k.0 >> 4 == cx && k.2 >> 4 == cz && *b != air)
    }
    /// The highest non-air cell of a chunk (getHighestSectionPosition's section), None when empty.
    fn chunk_top(&self, cx: i32, cz: i32) -> Option<i32> {
        let (lo, hi) = (crate::tile::MINY, crate::tile::MINY + crate::tile::HEIGHT - 1);
        (lo..=hi).rev().find(|&y| (0..16).any(|x| (0..16).any(|z| self.s.blk(cx * 16 + x, y, cz * 16 + z).map_or(false, |b| b != self.d.air))))
    }
    /// TheEndGatewayBlockEntity.findOrCreateValidTeleportPos: along the gateway's direction from the origin, 1024 out, back past non-empty
    /// chunks and on past empty ones (16 steps of 16 each at most); end stone with two cells free above nearest the origin in that chunk,
    /// else an END_ISLAND (EndIslandFeature with RandomSource.create(pos.asLong())) at y 75; the tallest full block within 16 of it.
    fn find_or_create_valid_teleport_pos(&mut self, c: P) -> P {
        let (x, z) = (c[0] as f64, c[2] as f64);
        let d = (x * x + z * z).sqrt();
        let v = if d < 1.0e-5f32 as f64 { [0.0, 0.0] } else { [x / d, z / d] };
        let mut w = [v[0] * 1024.0, v[1] * 1024.0];
        let ch = |w: [f64; 2]| ((w[0] / 16.0).floor() as i32, (w[1] / 16.0).floor() as i32);
        let mut j = 16;
        while { let (a, b) = ch(w); !self.chunk_empty(a, b) } && { let t = j; j -= 1; t > 0 } { w = [w[0] + v[0] * -16.0, w[1] + v[1] * -16.0]; }
        let mut j = 16;
        while { let (a, b) = ch(w); self.chunk_empty(a, b) } && { let t = j; j -= 1; t > 0 } { w = [w[0] + v[0] * 16.0, w[1] + v[1] * 16.0]; }
        let (cx, cz) = ch(w);
        let es = self.d.bid("end_stone");
        let mut found: Option<(f64, P)> = None;
        if let Some(top) = self.chunk_top(cx, cz) {
            let hi = (top >> 4 << 4) + 15;
            for z in cz * 16..cz * 16 + 16 { for y in 30..=hi { for x in cx * 16..cx * 16 + 16 {
                if self.s.blk(x, y, z) != Some(es) || self.gw_full_block([x, y + 1, z]) || self.gw_full_block([x, y + 2, z]) { continue; }
                let e = (x as f64 + 0.5).powi(2) + (y as f64 + 0.5).powi(2) + (z as f64 + 0.5).powi(2);
                if found.map_or(true, |f| e < f.0) { found = Some((e, [x, y, z])); }
            } } }
        }
        let p = match found {
            Some((_, p)) => p,
            None => {
                let p = [(w[0] + 0.5).floor() as i32, 75, (w[1] + 0.5).floor() as i32];
                let mut r = crate::jrand::JRandom::new(as_long(p));
                let mut f = r.next_int_b(3) as f32 + 4.0;
                let mut i = 0;
                while f > 0.5 {
                    for j in (-f).floor() as i32..=f.ceil() as i32 { for k in (-f).floor() as i32..=f.ceil() as i32 {
                        if ((j * j + k * k) as f32) <= (f + 1.0) * (f + 1.0) { self.s.set(p[0] + j, p[1] + i, p[2] + k, es); }
                    } }
                    f -= r.next_int_b(2) as f32 + 0.5;
                    i -= 1;
                }
                p
            }
        };
        self.find_tallest_block(p, 16, true)
    }
}

/// new PortalShape(level, pos, axis) (0 x, 2 z): (isValid, numPortalBlocks, width, height).
pub fn portal_shape_at(s: &crate::sim::Sim, pos: P, axis: usize) -> (bool, i32, i32, i32) {
    let name = |c: P| s.name(c[0], c[1], c[2]).to_string();
    let empty = |c: P| { let n = name(c); matches!(n.as_str(), "air" | "cave_air" | "void_air" | "fire" | "soul_fire" | "nether_portal") };
    let frame = |c: P| name(c) == "obsidian";
    // rightDir: WEST for axis x, SOUTH for axis z
    let r: P = if axis == 0 { [-1, 0, 0] } else { [0, 0, 1] };
    let at = |b: P, k: i32, up: i32| [b[0] + r[0] * k, b[1] + up, b[2] + r[2] * k];
    let edge = |b: P, dir: i32| -> i32 {
        for i in 0..=21 { let c = at(b, dir * i, 0); if !empty(c) { return if frame(c) { i } else { 0 }; } if !frame([c[0], c[1] - 1, c[2]]) { break; } }
        0
    };
    let mut b = pos;
    let lo = (pos[1] - 21).max(crate::tile::MINY);
    while b[1] > lo && empty([b[0], b[1] - 1, b[2]]) { b[1] -= 1; }
    let j = edge(b, -1) - 1;
    if j < 0 { return (false, 0, 1, 1); }
    let bl = at(b, -j, 0);
    let w = edge(bl, 1);
    let w = if (2..=21).contains(&w) { w } else { 0 };
    let (mut h, mut n) = (0, 0);
    if w > 0 {
        let mut top = 21;
        'rows: for i in 0..21 {
            if !frame(at(bl, -1, i)) || !frame(at(bl, w, i)) { top = i; break; }
            for k in 0..w { let c = at(bl, k, i); if !empty(c) { top = i; break 'rows; } if name(c) == "nether_portal" { n += 1; } }
        }
        h = if (3..=21).contains(&top) && (0..w).all(|k| frame(at(bl, k, top))) { top } else { 0 };
    }
    ((2..=21).contains(&w) && (3..=21).contains(&h), n, w, h)
}
/// NetherPortalBlock.updateShape: a change beside the portal along its axis or above / below it (not a portal block) breaks it unless
/// the PortalShape of its axis is complete (every cell inside the frame a portal block). `dir`: 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
pub fn nether_portal_shape(s: &crate::sim::Sim, p: P, st: u16, dir: usize, nst: u16) -> u16 {
    let axis2 = if s.d.prop_any(st, "axis").as_deref() == Some("z") { 2 } else { 0 };
    let axis = match dir { 0 | 1 => 1, 2 | 3 => 2, _ => 0 };
    let side = axis2 != axis && axis != 1;
    if side || s.d.block(nst).name == "nether_portal" { return st; }
    let (valid, n, w, h) = portal_shape_at(s, p, axis2);
    if valid && n == w * h { st } else { s.d.air }
}

impl Server {
    // ---- mobs in portals ----
    /// entityInside of a portal block for a mob (canUsePortal: alive and not riding; the dragon and the wither never): setAsInsidePortal,
    /// the end portal only when the box meets its shape.
    pub fn mob_portal_inside(&mut self, m: &mut super::mob::Mob, c: P, b: [f64; 6]) {
        use super::mob::Kind;
        if !m.alive() || m.removed || matches!(m.kind, Kind::EnderDragon | Kind::Wither) { return; }
        let kind = match self.s.name(c[0], c[1], c[2]) { "nether_portal" => PortalKind::Nether, "end_portal" => PortalKind::End, _ => return };
        if kind == PortalKind::End && !(b[1] < c[1] as f64 + 12.0 / 16.0 && b[4] > c[1] as f64 + 6.0 / 16.0) { return; }
        let st = self.dims.portal.entry(m.id).or_default();
        // Entity.getDimensionChangingDelay: 300
        if st.cooldown > 0 { st.cooldown = 300; return; }
        if st.kind == Some(kind) { st.entry = c; st.inside = true; } else { *st = dims::Portal { kind: Some(kind), entry: c, time: 0, inside: true, cooldown: st.cooldown }; }
    }
    /// Entity.handlePortal for a mob: the transition time of both portals is 0 for anything but a player; on firing the cooldown (300) and
    /// Entity.changeDimension: the mob leaves its level (removeAfterChangingDimensions) and a copy of it (restoreFrom) is added to the
    /// other level after the tick (`dims_transfers`).
    pub fn mob_portal_tick(&mut self, m: &mut super::mob::Mob) {
        let id = m.id;
        let Some(st) = self.dims.portal.get_mut(&id) else { return };
        if st.cooldown > 0 { st.cooldown -= 1; }
        let Some(kind) = st.kind else { if st.cooldown == 0 { self.dims.portal.remove(&id); } return };
        let fire = if !st.inside { st.time = (st.time - 4).max(0); false } else { st.inside = false; m.alive() && { st.time += 1; true } };
        if fire {
            st.cooldown = 300;
            let entry = st.entry;
            if kind == PortalKind::Gateway { return; }
            let mut copy = m.clone();
            copy.removed = false;
            m.removed = true;
            let d = self.dims.dim;
            self.dims.mob_moves.push((d, copy, kind, entry));
            return;
        }
        if st.time <= 0 { st.kind = None; }
    }
    /// The mobs that went through a portal: the destination (computed in the level left), then a new entity (the next id) in the other level
    /// at it, with the turned motion, its portal cooldown carried over.
    pub(super) fn dims_transfers(&mut self) {
        for (src, mut m, kind, entry) in std::mem::take(&mut self.dims.mob_moves) {
            let old = m.id;
            let bb = m.bb();
            let (w, h) = (bb[3] - bb[0], bb[4] - bb[1]);
            let dest = self.with_level(src, |s| match kind {
                PortalKind::Nether => s.nether_destination_for(entry, m.pos, m.yaw as f64, m.pitch as f64, w, h),
                PortalKind::End if src == END => { let sp = s.with_level(OVERWORLD, |o| o.world_spawn_cell()).or_else(|| { s.ensure_level(OVERWORLD); s.with_level(OVERWORLD, |o| o.world_spawn_cell()) })?; Some((OVERWORLD, sp, m.yaw as f64, m.pitch as f64, false)) }
                PortalKind::End => { if !s.ensure_level(END) { return None; } s.with_level(END, |e| e.end_platform([100, 49, 0], true)); Some((END, [100.5, 50.0, 0.5], 90.0, m.pitch as f64, false)) }
                PortalKind::Gateway => None,
            }).flatten();
            let Some((to, pos, yaw, pitch, turn)) = dest else { continue };
            self.with_level(to, |s| {
                m.id = s.next_eid; s.next_eid += 1;
                m.pos = pos; m.old = pos; m.yaw = yaw as f32; m.yaw_o = m.yaw; m.pitch = pitch as f32; m.pitch_o = m.pitch;
                if turn { m.vel = [m.vel[2], m.vel[1], -m.vel[0]]; }
                m.sent = None; m.track_ticks = 0; m.target = None;
                if let Some(p) = s.dims.portal.remove(&old) { s.dims.portal.insert(m.id, p); }
                s.add_mob(m);
            });
        }
    }
    /// The shared spawn's cell bottom centre (getSharedSpawnPos().getBottomCenter()).
    fn world_spawn_cell(&self) -> [f64; 3] { let sp = self.world_spawn(); [sp[0].floor() + 0.5, sp[1].floor(), sp[2].floor() + 0.5] }
}
