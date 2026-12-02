//! Using an item on a block (ServerGamePacketListenerImpl.handleUseItemOn -> ServerPlayerGameMode.useItemOn): the clicked block's own use first
//! (containers open, property toggles, beds set the respawn point) unless the player sneaks with something in hand, then the item: a block item
//! places (BlockItem.place) with the state Block.getStateForPlacement gives per family (the rules src/work/jobs/orient.js models).
use super::containers::{container_of, is_shulker, Kind as Menu};
use super::items::Item;
use super::Server;
use crate::json::J;

impl Server {
    /// handleUseItemOn: in reach (Player.canInteractWithBlock(pos, 1.0)) and no teleport awaited; the client always gets the clicked cell and the
    /// one in front of the face back, then the sequence acknowledged.
    pub fn use_on(&mut self, pi: usize, q: &J) {
        let c = [q.get("x").i() as i32, q.get("y").i() as i32, q.get("z").i() as i32];
        let face = (q.get("face").i().clamp(0, 5)) as usize;
        let cur = [q.get("cx").f(), q.get("cy").f(), q.get("cz").f()];
        let p = &self.players[pi];
        if p.can_reach(c, 1.0) && p.tp_wait.is_none() && !p.dead { self.use_item_on(pi, q.get("hand").i() as usize, c, face, cur); }
        let n = DIRS[face].1;
        self.block_update(pi, c); self.block_update(pi, [c[0] + n[0], c[1] + n[1], c[2] + n[2]]);
        self.ack(pi, q);
    }
    /// ServerPlayerGameMode.useItemOn.
    fn use_item_on(&mut self, pi: usize, hand: usize, c: [i32; 3], face: usize, cur: [f64; 3]) {
        let p = &self.players[pi];
        if p.gm == 3 { if let Some((k, _)) = container_of(&self.name_at(c)) { self.open_menu(pi, k, vec![c]); } return; }
        let slot = if hand == 1 { 45 } else { 36 + p.held };
        let holding = p.inv[36 + p.held].is_some() || p.inv[45].is_some();
        if !(p.sneak && holding) && hand == 0 && self.interact(pi, c, face, cur) { return; }
        let Some(it) = self.players[pi].inv[slot].clone() else { return };
        if self.item_use_on(pi, slot, c, face, cur, &it) { return; }
        if self.place(pi, slot, c, face, cur, &it) && !self.players[pi].creative() {
            let s = &mut self.players[pi].inv[slot];
            if let Some(x) = s { x.n -= 1; if x.n == 0 { *s = None; } }
        }
    }
    /// Items used on a block that are not placed (Item.useOn). FlintAndSteelItem.useOn: a campfire or candle is lit; else fire goes into the
    /// cell in front of the face when BaseFireBlock.canBePlacedAt (empty, and fire survives on the block below or the cell is in an empty
    /// obsidian frame), and BaseFireBlock.onPlace turns it into a portal when the frame is complete (PortalShape); the item takes 1 damage.
    /// Buckets have no useOn (PASS): the client follows with use_item (`use_item`). Anything else falls through to placement.
    fn item_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, _cur: [f64; 3], it: &Item) -> bool {
        if it.id != "flint_and_steel" { return false; }
        let name = self.name_at(c);
        let lit = |s: &Server| s.prop(c, "lit") == "false" && s.prop(c, "waterlogged") != "true";
        if (name == "campfire" || name == "soul_campfire" || name.ends_with("candle") || name.ends_with("candle_cake")) && lit(self) {
            self.set_props(c, &[("lit", "true".into())]);
        } else {
            let n = DIRS[face].1;
            let t = [c[0] + n[0], c[1] + n[1], c[2] + n[2]];
            if !self.name_at(t).ends_with("air") { return true; }
            match portal_shape(self, t) {
                Some(cells) => { let st = self.d.state_of("nether_portal", &[("axis".into(), cells.0.into())]).unwrap_or(self.d.air); for q in cells.1 { self.s.set(q[0], q[1], q[2], st); } }
                None if self.solid(t[0], t[1] - 1, t[2]) => {
                    // BaseFireBlock.getState: soul fire on soul sand / soul soil, else fire
                    let below = self.name_at([t[0], t[1] - 1, t[2]]);
                    let f = if below == "soul_sand" || below == "soul_soil" { "soul_fire" } else { "fire" };
                    let st = self.d.bid(f); self.s.set(t[0], t[1], t[2], st);
                }
                None => return true,
            }
        }
        if !self.players[pi].creative() { let held = self.players[pi].held; if slot == 36 + held { self.wear(pi, 1); } else if let Some(x) = self.players[pi].inv[slot].as_mut() { x.c.damage += 1; } }
        true
    }
    /// handleUseItem -> ServerPlayerGameMode.useItem: a bucket (BucketItem.use: the player's eye and look, fluid.rs) fills from a source or
    /// empties; the hand gets ItemUtils.createFilledResult (survival: the filled bucket replaces a single bucket, else one is used and the filled
    /// one goes into the pack; creative: the hand stays, the filled bucket is added once) or BucketItem.getEmptySuccessItem (an empty bucket in
    /// survival).
    pub fn use_item(&mut self, pi: usize, hand: usize) {
        let p = &self.players[pi];
        if p.dead || p.gm == 3 || p.tp_wait.is_some() { return; }
        let slot = if hand == 1 { 45 } else { 36 + p.held };
        let Some(it) = p.inv[slot].clone() else { return };
        let (eye, yaw, pitch, creative) = (p.eye(), p.yaw, p.pitch, p.creative());
        if self.start_eating(pi, slot, &it) { return; }
        if !matches!(it.id.as_str(), "bucket" | "water_bucket" | "lava_bucket" | "powder_snow_bucket") { return; }
        let Some(u) = crate::fluid::use_bucket(&mut self.s, eye, yaw, pitch, &it.id) else { return };
        if creative {
            if it.id == "bucket" && !self.players[pi].inv.iter().any(|s| s.as_ref().map_or(false, |x| x.id == u.item)) { let d = self.d.clone(); if let Some(l) = self.players[pi].add(Item::new(u.item, 1), &d) { self.throw(pi, l); } }
            return;
        }
        if it.n <= 1 { self.players[pi].inv[slot] = Some(Item::new(u.item, 1)); return; }
        self.players[pi].inv[slot] = Some(it.with(it.n - 1));
        let d = self.d.clone();
        if let Some(l) = self.players[pi].add(Item::new(u.item, 1), &d) { self.throw(pi, l); }
    }
    fn set_props(&mut self, c: [i32; 3], kv: &[(&str, String)]) {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return };
        let name = self.d.block(b).name.clone();
        let mut p = self.d.props_of_state(b);
        for (k, v) in kv { if let Some(e) = p.iter_mut().find(|e| e.0 == *k) { e.1 = v.clone(); } }
        if let Some(st) = self.d.state_of(&name, &p) { if st != b { self.s.set(c[0], c[1], c[2], st); } }
    }
    fn prop(&self, c: [i32; 3], k: &str) -> String { self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, k)).unwrap_or_default() }
    /// A full opaque cube (BlockBehaviour.isRedstoneConductor / isSuffocating for the blocks the tests meet): a full collision box that lets no
    /// light through.
    fn conductor(&self, c: [i32; 3]) -> bool {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return true };
        let bl = self.d.block(b);
        bl.coll != crate::data::NO_SHAPE && self.d.shapes[bl.coll as usize] == vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] && self.d.light.get(b as usize).copied().unwrap_or(15) >= 15
    }
    /// BlockBehaviour.useWithoutItem of the blocks the bots click. True when the click was used (no placement follows).
    fn interact(&mut self, pi: usize, c: [i32; 3], _face: usize, _cur: [f64; 3]) -> bool {
        let name = self.name_at(c);
        if let Some((kind, _)) = container_of(&name) {
            if name == "chest" || name == "trapped_chest" {
                // ChestBlock: no menu while a conductor is above either half (isChestBlockedAt); the click is used either way. The double chest's
                // menu shows the right half first (DoubleBlockCombiner FIRST = type right)
                let partner = self.chest_partner(c);
                let blocked = self.conductor([c[0], c[1] + 1, c[2]]) || partner.map_or(false, |o| self.conductor([o[0], o[1] + 1, o[2]]));
                if !blocked {
                    match partner { Some(o) => { let cells = if self.prop(c, "type") == "right" { vec![c, o] } else { vec![o, c] }; self.open_menu(pi, Menu::Chest(6), cells); } None => self.open_menu(pi, kind, vec![c]) }
                }
            } else if is_shulker(&name) {
                // ShulkerBoxBlock.canOpen: the lid's path (half a block beyond the facing side) free of collision boxes
                let f = DIRS.iter().find(|d| d.0 == self.prop(c, "facing")).map(|d| d.1).unwrap_or([0, 1, 0]);
                let n = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
                let mut lid = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
                for k in 0..3 { if f[k] > 0 { lid[k + 3] = 0.5; } else if f[k] < 0 { lid[k] = 0.5; } }
                let shut = self.s.blk(n[0], n[1], n[2]).map_or(true, |b| { let bl = self.d.block(b); bl.coll != crate::data::NO_SHAPE && self.d.shapes[bl.coll as usize].iter().any(|x| (0..3).all(|k| x[k] < lid[k + 3] - 1e-6 && x[k + 3] > lid[k] + 1e-6)) });
                if !shut { self.open_menu(pi, kind, vec![c]); }
            } else { self.open_menu(pi, kind, vec![c]); }
            return true;
        }
        let toggle = |s: &Server, k: &str| (s.prop(c, k) != "true").to_string();
        match name.as_str() {
            "crafting_table" => self.open_menu(pi, Menu::Crafting, vec![]),
            // RepeaterBlock (delay 1 -> 4 -> 1), ComparatorBlock (compare <-> subtract), LeverBlock.pull, ButtonBlock.press: redstone.rs's use_block,
            // with their neighbour updates and scheduled ticks; DaylightDetectorBlock, NoteBlock (note + 1 of 25)
            "repeater" | "comparator" | "lever" => { crate::redstone::use_block(&mut self.s, c); }
            n if n.ends_with("_button") => { crate::redstone::use_block(&mut self.s, c); }
            "daylight_detector" => { let v = toggle(self, "inverted"); self.set_props(c, &[("inverted", v)]); }
            "note_block" => { let n = (self.prop(c, "note").parse::<i32>().unwrap_or(0) + 1) % 25; self.set_props(c, &[("note", n.to_string())]); }
            // TrapDoorBlock / DoorBlock: not iron (BlockSetType.canOpenByHand); a door's other half follows (DoorBlock.updateShape)
            n if n.ends_with("_trapdoor") && n != "iron_trapdoor" => { let v = toggle(self, "open"); self.set_props(c, &[("open", v)]); }
            n if n.ends_with("_door") && n != "iron_door" => {
                let v = toggle(self, "open");
                let other = if self.prop(c, "half") == "lower" { [c[0], c[1] + 1, c[2]] } else { [c[0], c[1] - 1, c[2]] };
                self.set_props(c, &[("open", v.clone())]);
                if self.name_at(other) == n { self.set_props(other, &[("open", v)]); }
            }
            // FenceGateBlock: closing keeps the facing; opening turns it to the player's facing when the player stands on its far side
            n if n.ends_with("_fence_gate") => {
                if self.prop(c, "open") == "true" { self.set_props(c, &[("open", "false".into())]); }
                else {
                    let me = dir_of_yrot(self.players[pi].yaw);
                    let f = if self.prop(c, "facing") == opp(me) { me.to_string() } else { self.prop(c, "facing") };
                    self.set_props(c, &[("open", "true".into()), ("facing", f)]);
                }
            }
            n if n.ends_with("_bed") => self.use_bed(pi, c),
            _ => return false,
        }
        true
    }
    /// BedBlock.useWithoutItem -> ServerPlayer.startSleepInBed: within 3 blocks (2 up or down) of either half, the cells above free; the respawn
    /// point set ("block.minecraft.set_spawn" when it changed); by day "block.minecraft.bed.no_sleep" over the hotbar. Sleeping through the
    /// night is not modelled: at night the click sets the point and the player stays awake.
    fn use_bed(&mut self, pi: usize, c: [i32; 3]) {
        let facing = self.prop(c, "facing");
        let f = DIRS.iter().find(|d| d.0 == facing).map(|d| d.1).unwrap_or([0, 0, -1]);
        let head = if self.prop(c, "part") == "head" { c } else { [c[0] + f[0], c[1], c[2] + f[2]] };
        if !self.name_at(head).ends_with("_bed") { return; }
        let foot = [head[0] - f[0], head[1], head[2] - f[2]];
        let pos = self.players[pi].pos;
        let near = |b: [i32; 3]| (pos[0] - (b[0] as f64 + 0.5)).abs() <= 3.0 && (pos[1] - b[1] as f64).abs() <= 2.0 && (pos[2] - (b[2] as f64 + 0.5)).abs() <= 3.0;
        if !near(head) && !near(foot) { return self.say(pi, "block.minecraft.bed.too_far_away", "You may not rest now; the bed is too far away", true); }
        if self.conductor([head[0], head[1] + 1, head[2]]) || self.conductor([foot[0], foot[1] + 1, foot[2]]) { return self.say(pi, "block.minecraft.bed.obstructed", "This bed is obstructed", true); }
        let yaw = self.players[pi].yaw;
        if self.players[pi].spawn.map(|s| s.0) != Some(head) { self.say(pi, "block.minecraft.set_spawn", "Respawn point set", false); }
        self.players[pi].spawn = Some((head, yaw, false));
        let t = self.day.rem_euclid(24000);
        if !(12542..23460).contains(&t) { self.say(pi, "block.minecraft.bed.no_sleep", "You can sleep only at night or during thunderstorms", true); }
    }
    /// ChestBlock.getConnectedDirection: the other half of a double chest at `c` (type left: clockwise of facing; right: counter-clockwise).
    pub fn chest_partner(&self, c: [i32; 3]) -> Option<[i32; 3]> {
        let n = self.name_at(c);
        if n != "chest" && n != "trapped_chest" { return None; }
        let t = self.prop(c, "type");
        if t == "single" || t.is_empty() { return None; }
        let fc = self.prop(c, "facing");
        let d = if t == "left" { cw(&fc) } else { ccw(&fc) };
        let v = DIRS.iter().find(|x| x.0 == d)?.1;
        let o = [c[0] + v[0], c[1], c[2] + v[2]];
        (self.name_at(o) == n && self.prop(o, "facing") == fc && self.prop(o, "type") != t).then_some(o)
    }
    /// ChestBlock.updateShape: a half whose partner is gone becomes single.
    pub fn chest_single(&mut self, c: [i32; 3]) { if matches!(self.name_at(c).as_str(), "chest" | "trapped_chest") { self.set_props(c, &[("type", "single".into())]); } }
    /// BlockItem.place: the cell (the clicked one when it can be replaced, else the one in front of the face), the state for the click and the look,
    /// no body in its collision boxes (Level.isUnobstructed), then the block and its block entity (a shulker box keeps the item's contents).
    fn place(&mut self, pi: usize, _slot: usize, c: [i32; 3], face: usize, cur: [f64; 3], it: &Item) -> bool {
        let item = block_of_item(&it.id);
        if self.d.bid(&item) == self.d.unknown { return false; }
        let clicked = DIRS[face].0;
        let hy = cur[1];
        let Some(cb) = self.s.blk(c[0], c[1], c[2]) else { return false };
        // SlabBlock.canBeReplaced: the same slab, single, clicked on its open half
        let slab_here = |s: &Server, b: u16, on_clicked: bool| -> bool {
            if s.d.block(b).name != item || !item.ends_with("_slab") { return false; }
            match s.d.prop_any(b, "type").as_deref() {
                Some("bottom") => !on_clicked || clicked == "up" || (hy > 0.5 && horiz(clicked)),
                Some("top") => !on_clicked || clicked == "down" || (hy <= 0.5 && horiz(clicked)),
                _ => false,
            }
        };
        let repl = |s: &Server, b: u16| { let n = &s.d.block(b).name; crate::sim::replaceable(n) || n == "water" || n == "lava" };
        let t = if repl(self, cb) || slab_here(self, cb, true) { c } else { let n = DIRS[face].1; [c[0] + n[0], c[1] + n[1], c[2] + n[2]] };
        let Some(tb) = self.s.blk(t[0], t[1], t[2]) else { return false };
        let merge = slab_here(self, tb, t == c);
        if !(repl(self, tb) || merge) || !(crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT).contains(&t[1]) { return false; }
        let tn = self.d.block(tb).name.clone();
        let (yaw, pitch, sneak) = (self.players[pi].yaw, self.players[pi].pitch, self.players[pi].sneak);
        let solid = |dn: &str| { let v = DIRS.iter().find(|d| d.0 == dn).map(|d| d.1).unwrap_or([0, -1, 0]); self.solid(t[0] + v[0], t[1] + v[1], t[2] + v[2]) };
        let Some((name, mut props)) = (if merge { Some((item.clone(), vec![("type".to_string(), "double".to_string())])) } else { placement(&item, clicked, hy, yaw, pitch, &solid) }) else { return false };
        if name == "chest" || name == "trapped_chest" { let ty = self.chest_type(t, &name, clicked, sneak, &props); props.push(("type".into(), ty.0)); if let Some(fc) = ty.1 { props.retain(|p| p.0 != "facing"); props.push(("facing".into(), fc)); } }
        let mut kv = self.d.props_of_state(self.d.bid(&name));
        for (k, v) in &props { if let Some(e) = kv.iter_mut().find(|e| &e.0 == k) { e.1 = v.clone(); } }
        if tn == "water" && !merge { if let Some(e) = kv.iter_mut().find(|e| e.0 == "waterlogged") { e.1 = "true".into(); } }
        if name.ends_with("_door") { if let Some(e) = kv.iter_mut().find(|e| e.0 == "half") { e.1 = "lower".into(); } }
        let st = self.d.state_of(&name, &kv).unwrap_or(self.d.bid(&name));
        // the second block of beds (the head in the cell the placer faces: BedBlock.getStateForPlacement) and doors (the upper half: DoorBlock)
        let mut second = None;
        if name.ends_with("_bed") {
            let fv = DIRS.iter().find(|d| d.0 == dir_of_yrot(yaw)).map(|d| d.1).unwrap_or([0, 0, 1]);
            let h = [t[0] + fv[0], t[1], t[2] + fv[2]];
            if !self.s.blk(h[0], h[1], h[2]).map_or(false, |b| crate::sim::replaceable(&self.d.block(b).name)) { return false; }
            let mut hk = kv.clone(); if let Some(e) = hk.iter_mut().find(|e| e.0 == "part") { e.1 = "head".into(); }
            second = self.d.state_of(&name, &hk).map(|s| (h, s));
        }
        if name.ends_with("_door") {
            let h = [t[0], t[1] + 1, t[2]];
            if !self.s.blk(h[0], h[1], h[2]).map_or(false, |b| repl(self, b)) { return false; }
            let mut hk = kv.clone(); if let Some(e) = hk.iter_mut().find(|e| e.0 == "half") { e.1 = "upper".into(); }
            second = self.d.state_of(&name, &hk).map(|s| (h, s));
        }
        // Level.isUnobstructed: no player (spectators aside) in the new block's collision boxes
        let bl = self.d.block(st);
        if bl.coll != crate::data::NO_SHAPE {
            let boxes = self.d.shapes[bl.coll as usize].clone();
            if self.players.iter().any(|p| p.gm != 3 && !p.dead && boxes.iter().any(|b| p.overlaps(t, b))) { return false; }
        }
        self.drop_be(t);
        self.s.set(t[0], t[1], t[2], st);
        if let Some((h, s)) = second { self.s.set(h[0], h[1], h[2], s); }
        if name == "chest" || name == "trapped_chest" { self.chest_join(t); }
        // BlockItem.updateCustomBlockEntityTag / applyComponents: a shulker box item's contents become the block entity's Items
        if is_shulker(&name) && !it.c.container.is_empty() { if let Some(v) = self.be(t) { for (k, x) in &it.c.container { if let Some(s) = v.get_mut(*k as usize) { *s = Some(x.clone()); } } } }
        true
    }
    /// ChestBlock.getStateForPlacement: (type, facing override). Sneaking on a chest's side joins that chest; otherwise a single chest of the same
    /// facing to the left or right of the new one is joined.
    fn chest_type(&self, t: [i32; 3], name: &str, clicked: &str, sneak: bool, props: &[(String, String)]) -> (String, Option<String>) {
        let facing = props.iter().find(|p| p.0 == "facing").map_or("north".to_string(), |p| p.1.clone());
        let partner = |dir: &str| -> Option<String> {
            let v = DIRS.iter().find(|x| x.0 == dir)?.1;
            let o = [t[0] + v[0], t[1], t[2] + v[2]];
            (self.name_at(o) == name && self.prop(o, "type") == "single").then(|| self.prop(o, "facing"))
        };
        if horiz(clicked) && sneak {
            if let Some(f2) = partner(opp(clicked)) { if horiz(&f2) && axis(&f2) != axis(clicked) { return (if ccw(&f2) == opp(clicked) { "right" } else { "left" }.into(), Some(f2)); } }
            return ("single".into(), None);
        }
        if partner(cw(&facing)).as_deref() == Some(facing.as_str()) { ("left".into(), None) }
        else if partner(ccw(&facing)).as_deref() == Some(facing.as_str()) { ("right".into(), None) }
        else { ("single".into(), None) }
    }
    /// ChestBlock.updateShape on the neighbour: the single chest the new half points at becomes the other half.
    fn chest_join(&mut self, t: [i32; 3]) {
        let ty = self.prop(t, "type");
        if ty == "single" { return; }
        let fc = self.prop(t, "facing");
        let d = if ty == "left" { cw(&fc) } else { ccw(&fc) };
        let Some(v) = DIRS.iter().find(|x| x.0 == d).map(|x| x.1) else { return };
        let o = [t[0] + v[0], t[1], t[2] + v[2]];
        if self.prop(o, "type") == "single" && self.prop(o, "facing") == fc { self.set_props(o, &[("type", if ty == "left" { "right" } else { "left" }.into())]); }
    }
}
fn cw(d: &str) -> &'static str { match d { "north" => "east", "east" => "south", "south" => "west", _ => "north" } }
fn ccw(d: &str) -> &'static str { match d { "north" => "west", "west" => "south", "south" => "east", _ => "north" } }
fn axis(d: &str) -> char { if d == "east" || d == "west" { 'x' } else if d == "up" || d == "down" { 'y' } else { 'z' } }

pub const DIRS: [(&str, [i32; 3]); 6] = [("down", [0, -1, 0]), ("up", [0, 1, 0]), ("north", [0, 0, -1]), ("south", [0, 0, 1]), ("west", [-1, 0, 0]), ("east", [1, 0, 0])];
pub fn opp(d: &str) -> &'static str { match d { "north" => "south", "south" => "north", "west" => "east", "east" => "west", "up" => "down", _ => "up" } }
pub fn horiz(d: &str) -> bool { d != "up" && d != "down" }
/// orient.js dirOfYRot: the horizontal direction of a game yaw (0 south, 90 west, 180 north, 270 east).
pub fn dir_of_yrot(y: f64) -> &'static str { ["south", "west", "north", "east"][(((y / 90.0 + 0.5).floor() as i64 % 4 + 4) % 4) as usize] }
/// The block an item places (orient.js itemOf, reversed for the items whose block has another name).
pub fn block_of_item(item: &str) -> String { match item { "redstone" => "redstone_wire".into(), "string" => "tripwire".into(), "wheat_seeds" => "wheat".into(), i => i.to_string() } }

/// Block.getStateForPlacement per family (orient.js model): (block name, properties) or None when the game refuses.
pub fn placement(name: &str, clicked: &str, hy: f64, yaw: f64, pitch: f64, solid: &dyn Fn(&str) -> bool) -> Option<(String, Vec<(String, String)>)> {
    let facing = dir_of_yrot(yaw);
    let look = if pitch < -45.0 { "up" } else if pitch > 45.0 { "down" } else { facing };
    let top = clicked == "down" || (horiz(clicked) && hy > 0.5);
    let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    let n = name.to_string();
    let fam = if name.ends_with("stairs") { "stairs" } else if name.ends_with("_slab") { "slab" } else if name.ends_with("_trapdoor") { "trapdoor" }
        else if matches!(name, "repeater" | "comparator") { "diode" } else if name == "hopper" { "hopper" } else if matches!(name, "chest" | "trapped_chest") { "chest" }
        else if matches!(name, "piston" | "sticky_piston" | "dispenser" | "dropper" | "barrel") { "nearest" } else if name == "observer" { "observer" }
        else if matches!(name, "furnace" | "blast_furnace" | "smoker" | "loom" | "stonecutter" | "lectern" | "anvil" | "chipped_anvil" | "damaged_anvil" | "carved_pumpkin" | "jack_o_lantern" | "ender_chest") { "facing_opposite" }
        else if name.ends_with("_fence_gate") { "gate" } else if name.ends_with("_bed") { "bed" } else if name.ends_with("_door") { "door" }
        else if matches!(name, "torch" | "soul_torch" | "redstone_torch") { "torch" } else if (name.ends_with("_sign") && !name.ends_with("hanging_sign")) || name.ends_with("_banner") { "sign" } else if name == "shulker_box" || name.ends_with("_shulker_box") { "shulker" } else if name == "redstone_wire" { "wire" } else if name == "ladder" { "ladder" }
        else if name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae") || matches!(name, "basalt" | "polished_basalt" | "bone_block" | "hay_block" | "chain" | "purpur_pillar" | "quartz_pillar") { "pillar" }
        else { "plain" };
    Some(match fam {
        "plain" => (n, vec![]),
        "stairs" => (n, p(&[("facing", facing), ("half", if top { "top" } else { "bottom" })])),
        "slab" => (n, p(&[("type", if clicked == "up" { "bottom" } else if clicked == "down" { "top" } else if top { "top" } else { "bottom" })])),
        "trapdoor" => if horiz(clicked) { (n, p(&[("facing", clicked), ("half", if hy > 0.5 { "top" } else { "bottom" })])) } else { (n, p(&[("facing", opp(facing)), ("half", if clicked == "up" { "bottom" } else { "top" })])) },
        // DiodeBlock.getStateForPlacement (facing: the player's horizontal direction, opposite) and canSurvive (a rigid block below), whatever face
        // was clicked: a side click puts it in front of that face (build_t's comparator clicked onto a barrel's side came out air here, 2026-12-02)
        "diode" => if solid("down") { (n, p(&[("facing", opp(facing))])) } else { return None },
        "hopper" => (n, p(&[("facing", if horiz(clicked) { opp(clicked) } else { "down" })])),
        "chest" | "facing_opposite" => (n, p(&[("facing", opp(facing))])),
        "nearest" => (n, p(&[("facing", opp(look))])),
        "observer" => (n, p(&[("facing", look)])),
        // ShulkerBoxBlock.getStateForPlacement: facing = the clicked face (the lid opens away from what it was put against)
        "shulker" => (n, p(&[("facing", clicked)])),
        "gate" => (n, p(&[("facing", facing)])),
        "bed" => (n, p(&[("facing", facing), ("part", "foot")])),
        "door" => if clicked == "down" { return None } else { (n, p(&[("facing", facing)])) },
        "pillar" => (n, p(&[("axis", if clicked == "up" || clicked == "down" { "y" } else if clicked == "east" || clicked == "west" { "x" } else { "z" })])),
        "ladder" => if horiz(clicked) { (n, p(&[("facing", clicked)])) } else { return None },
        // RedStoneWireBlock.canSurvive: what is below, whatever face was clicked (as the diode)
        "wire" => if solid("down") { (n, vec![]) } else { return None },
        "torch" => {
            if clicked == "down" { return None; }
            if clicked == "up" { if solid("down") { (n, vec![]) } else { return None } }
            else { let wall = if name == "torch" { "wall_torch".to_string() } else { name.replace("_torch", "_wall_torch") }; if solid(opp(clicked)) { (wall, p(&[("facing", clicked)])) } else { return None } }
        }
        // StandingAndWallBlockItem (signs, banners): a side face takes the wall block facing out of it (on a sturdy block behind), the top the
        // standing block turned to the player (SignBlock rotation: RotationSegment.convertToSegment(yaw + 180)), the bottom nothing
        "sign" => match clicked {
            "up" => { let r = ((((yaw + 180.0) * 16.0 / 360.0) + 0.5).floor() as i64).rem_euclid(16).to_string(); (n, vec![("rotation".to_string(), r)]) }
            "down" => return None,
            c => if solid(opp(c)) { (name.replacen("_sign", "_wall_sign", 1).replacen("_banner", "_wall_banner", 1), p(&[("facing", c)])) } else { return None },
        },
        _ => (n, vec![]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Placement as the game gives it (orient.js model): stairs face the way the player looks, a log follows the clicked face, a torch on a side
    /// face is a wall torch facing away from the wall.
    #[test]
    fn placement_follows_the_click_and_the_look() {
        let solid = |_: &str| true;
        assert_eq!(placement("oak_stairs", "up", 0.25, 180.0, 0.0, &solid).unwrap().1, vec![("facing".to_string(), "north".to_string()), ("half".to_string(), "bottom".to_string())]);
        assert_eq!(placement("oak_log", "east", 0.5, 0.0, 0.0, &solid).unwrap().1, vec![("axis".to_string(), "x".to_string())]);
        let (n, p) = placement("torch", "south", 0.5, 0.0, 0.0, &solid).unwrap();
        assert_eq!((n.as_str(), p), ("wall_torch", vec![("facing".to_string(), "south".to_string())]));
        let (n, p) = placement("oak_sign", "east", 0.5, 0.0, 0.0, &solid).unwrap();
        assert_eq!((n.as_str(), p), ("oak_wall_sign", vec![("facing".to_string(), "east".to_string())]));
        assert_eq!(placement("oak_sign", "up", 1.0, 0.0, 0.0, &solid).unwrap().1, vec![("rotation".to_string(), "8".to_string())]);
        assert_eq!(placement("red_shulker_box", "east", 0.5, 0.0, 0.0, &solid).unwrap().1, vec![("facing".to_string(), "east".to_string())]);
        assert!(placement("repeater", "up", 0.5, 0.0, 0.0, &|_| false).is_none());
        // a comparator or a wire clicked onto a side face (yaw 270: the player looks east, the comparator faces west)
        assert_eq!(placement("comparator", "east", 0.2, 270.0, 0.0, &solid).unwrap().1, vec![("facing".to_string(), "west".to_string())]);
        assert!(placement("comparator", "east", 0.2, 270.0, 0.0, &|d| d != "down").is_none());
        assert_eq!(placement("redstone_wire", "north", 0.5, 0.0, 0.0, &solid), Some(("redstone_wire".to_string(), vec![])));
        assert!(placement("redstone_wire", "north", 0.5, 0.0, 0.0, &|d| d != "down").is_none());
    }
}

/// PortalShape.findEmptyPortalShape(level, pos, X) then Z: the cells of an empty obsidian frame around `p` (inside 2..21 wide, 3..21 high,
/// filled with air or fire only), with the axis; None when there is none.
pub fn portal_shape(s: &Server, p: [i32; 3]) -> Option<(&'static str, Vec<[i32; 3]>)> {
    let empty = |c: [i32; 3]| { let n = s.name_at(c); n.ends_with("air") || n == "fire" || n == "soul_fire" || n == "nether_portal" };
    let frame = |c: [i32; 3]| s.name_at(c) == "obsidian";
    // rightDir: WEST for axis X, SOUTH for axis Z
    for (axis, r) in [("x", [-1, 0, 0]), ("z", [0, 0, 1])] {
        let at = |b: [i32; 3], k: i32, up: i32| [b[0] + r[0] * k, b[1] + up, b[2] + r[2] * k];
        // getDistanceUntilEdgeAboveFrame: empty cells over frame blocks up to a frame block on the side
        let edge = |b: [i32; 3], dir: i32| -> i32 {
            for i in 0..=21 { let q = at(b, dir * i, 0); if !empty(q) { return if frame(q) { i } else { 0 }; } if !frame([q[0], q[1] - 1, q[2]]) { return 0; } }
            0
        };
        // calculateBottomLeft: down to the floor, then to the left end
        let mut b = p;
        let lo = (p[1] - 21).max(crate::tile::MINY);
        while b[1] > lo && empty([b[0], b[1] - 1, b[2]]) { b[1] -= 1; }
        let j = edge(b, -1) - 1;
        if j < 0 { continue; }
        let bl = at(b, -j, 0);
        let w = edge(bl, 1);
        if !(2..=21).contains(&w) { continue; }
        // getDistanceUntilTop: side frames and empty cells row by row; hasTopFrame
        let mut h = 21; let mut portals = 0;
        'rows: for i in 0..21 {
            if !frame(at(bl, -1, i)) || !frame(at(bl, w, i)) { h = i; break; }
            for k in 0..w { let q = at(bl, k, i); if !empty(q) { h = i; break 'rows; } if s.name_at(q) == "nether_portal" { portals += 1; } }
        }
        if !(3..=21).contains(&h) || !(0..w).all(|k| frame(at(bl, k, h))) || portals != 0 { continue; }
        return Some((axis, (0..h).flat_map(|i| (0..w).map(move |k| (i, k))).map(|(i, k)| at(bl, k, i)).collect()));
    }
    None
}
