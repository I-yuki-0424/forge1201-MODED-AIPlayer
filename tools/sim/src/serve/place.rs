//! Using an item on a block (ServerGamePacketListenerImpl.handleUseItemOn -> ServerPlayerGameMode.useItemOn): the clicked block's own use first
//! (containers open, property toggles, beds set the respawn point) unless the player sneaks with something in hand, then the item: a block item
//! places (BlockItem.place) with the state Block.getStateForPlacement gives per family (the rules src/work/jobs/orient.js models).
use super::containers::{container_of, is_shulker, Kind as Menu};
use super::items::Item;
use super::Server;
use crate::json::J;

impl Server {
    /// handleUseItemOn: the sequence is acknowledged first; out of reach (Player.canInteractWithBlock(pos, 1.0)) or a hit point further than
    /// 1.0000001 from the block's centre nothing is sent at all; in reach the client always gets the clicked cell and the one in front of the face
    /// back. At or above the build height nothing is used and "build.tooHigh" goes to the action bar; a top-face placement that was refused at the
    /// last row says it too. No use while a teleport is awaited.
    pub fn use_on(&mut self, pi: usize, q: &J) {
        let c = [q.get("x").i() as i32, q.get("y").i() as i32, q.get("z").i() as i32];
        let face = (q.get("face").i().clamp(0, 5)) as usize;
        let cur = [q.get("cx").f(), q.get("cy").f(), q.get("cz").f()];
        self.ack(pi, q);
        let p = &self.players[pi];
        // the hit location is rebuilt as BlockPos + the cursor floats in doubles (FriendlyByteBuf.readBlockHitResult) and compared with
        // Vec3.atCenterOf(pos) (unit h-place: the same rounding far from the origin)
        if !p.can_reach(c, 1.0) || !(0..3).all(|k| ((c[k] as f64 + cur[k]) - (c[k] as f64 + 0.5)).abs() < 1.0000001) { return; }
        let top = crate::tile::MINY + crate::tile::HEIGHT;
        let hand = q.get("hand").i() as usize;
        let too_high = |s: &mut Server| s.say(pi, "build.tooHigh", &format!("Height limit for building is {}", top - 1), true);
        if c[1] < top {
            if p.tp_wait.is_none() && !p.dead {
                let placing = { let it = self.players[pi].inv[if hand == 1 { 45 } else { 36 + self.players[pi].held }].as_ref(); it.map_or(false, |i| self.d.bid(&block_of_item(&i.id)) != self.d.unknown || i.id.ends_with("bucket")) };
                let used = self.use_item_on(pi, hand, c, face, cur);
                if face == 1 && !used && c[1] >= top - 1 && placing { too_high(self); }
            }
        } else { too_high(self); }
        let n = DIRS[face].1;
        self.block_update(pi, c); self.block_update(pi, [c[0] + n[0], c[1] + n[1], c[2] + n[2]]);
    }
    /// ServerPlayerGameMode.useItemOn. True when the action was consumed (InteractionResult.consumesAction: the block's own use, an item's use
    /// on the block, a placement).
    fn use_item_on(&mut self, pi: usize, hand: usize, c: [i32; 3], face: usize, cur: [f64; 3]) -> bool {
        let p = &self.players[pi];
        if p.gm == 3 { if let Some((k, _)) = container_of(&self.name_at(c)) { self.open_menu(pi, k, vec![c]); return true; } if self.name_at(c) == "crafting_table" { self.open_menu(pi, Menu::Crafting, vec![c]); return true; } return false; }
        let slot = if hand == 1 { 45 } else { 36 + p.held };
        let holding = p.inv[36 + p.held].is_some() || p.inv[45].is_some();
        // BeehiveBlock.useItemOn (mob/pet/bee.rs)
        if !(p.sneak && holding) && self.bee_hive_use_item(pi, slot, c) { return true; }
        let p = &self.players[pi];
        if !(p.sneak && holding) && hand == 0 && self.interact(pi, c, face, cur) { return true; }
        let Some(it) = self.players[pi].inv[slot].clone() else { return false };
        if self.item_use_on(pi, slot, c, face, cur, &it) { return true; }
        if self.place(pi, slot, c, face, cur, &it) {
            if !self.players[pi].creative() {
                let s = &mut self.players[pi].inv[slot];
                if let Some(x) = s { x.n -= 1; if x.n == 0 { *s = None; } }
            }
            return true;
        }
        false
    }
    /// Items used on a block that are not placed (Item.useOn). FlintAndSteelItem.useOn: a campfire or candle is lit; else fire goes into the
    /// cell in front of the face when BaseFireBlock.canBePlacedAt (empty, and fire survives on the block below or the cell is in an empty
    /// obsidian frame), and BaseFireBlock.onPlace turns it into a portal when the frame is complete (PortalShape); the item takes 1 damage.
    /// Buckets have no useOn (PASS): the client follows with use_item (`use_item`). Anything else falls through to placement.
    fn item_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, _cur: [f64; 3], it: &Item) -> bool {
        if self.minecart_use_on(pi, slot, c, it) { return true; }
        // BoneMealItem.useOn, HoeItem.useOn (item_use.rs)
        if self.dt2_use_on(pi, slot, c, face, it) { return true; }
        // AxeItem / ShovelItem / HoneycombItem.useOn, rooted dirt, cauldrons, carving pumpkins (dt8.rs)
        if self.dt8_use_on(pi, slot, c, face, it) { return true; }
        // EndCrystalItem.useOn (mob/boss/crystal.rs)
        if self.crystal_use_on(pi, slot, c, it) { return true; }
        // HangingEntityItem / ArmorStandItem.useOn (hanging.rs, mob/armor_stand.rs; unit DT14)
        if self.hang_use_on(pi, slot, c, face, it) || self.stand_use_on(pi, slot, c, face, it) { return true; }
        // EnderEyeItem.useOn (portal.rs)
        if self.ender_eye_use_on(pi, slot, c, it) { return true; }
        // TntBlock.useItemOn: flint and steel or a fire charge primes it (mob/mech.rs)
        if self.mech_tnt_use(pi, slot, c, it) { return true; }
        if it.id != "flint_and_steel" { return false; }
        let name = self.name_at(c);
        let lit = |s: &Server| s.prop(c, "lit") == "false" && s.prop(c, "waterlogged") != "true";
        if (name == "campfire" || name == "soul_campfire" || name.ends_with("candle") || name.ends_with("candle_cake")) && lit(self) {
            self.s.rt.random.next_float();                                         // playSound's pitch: level.getRandom().nextFloat() (unit DT2)
            self.set_props(c, &[("lit", "true".into())]);
            // FlintAndSteelItem.useOn: BLOCK_CHANGE (mob/mech.rs)
            self.mech_player_event(pi, super::mob::boss::vibration::Ge::BlockChange, c);
        } else {
            let n = DIRS[face].1;
            let t = [c[0] + n[0], c[1] + n[1], c[2] + n[2]];
            if !self.name_at(t).ends_with("air") { return true; }
            // BaseFireBlock.inPortalDimension: the overworld and the nether only (dims.rs)
            match if self.dims.dim == super::dims::END { None } else { portal_shape(self, t) } {
                Some(cells) => { self.s.rt.random.next_float(); let st = self.d.state_of("nether_portal", &[("axis".into(), cells.0.into())]).unwrap_or(self.d.air); for q in cells.1 { self.s.set(q[0], q[1], q[2], st); }
                    // FireBlock.onPlace after BaseFireBlock.onPlace made the portal: the fire's tick is still scheduled (unit DT8)
                    let d = 30 + self.s.rt.random.next_int_b(10); let f = self.d.bid("fire"); crate::redstone::schedule_block(&mut self.s, t, f, d as i64); }
                None if crate::fire::can_be_placed_at(&self.s, t) => {
                    // BaseFireBlock.getState: soul fire on soul sand / soul soil, else fire with its faces towards burnable blocks
                    self.s.rt.random.next_float();                                 // playSound's pitch: level.getRandom().nextFloat() (unit DT2)
                    let st = crate::fire::fire_state(&self.s, t); self.s.set(t[0], t[1], t[2], st);
                }
                None => return true,
            }
            // FlintAndSteelItem.useOn: BLOCK_PLACE of the fire (mob/mech.rs)
            self.mech_player_event(pi, super::mob::boss::vibration::Ge::BlockPlace, t);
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
        // MilkBucketItem and FoodOnAStickItem (mob/breed.rs)
        if self.fam_use_item(pi, slot, &it) { return; }
        // SnowballItem.use (dt8.rs)
        if self.dt8_use_item(pi, slot, &it) { return; }
        // EggItem.use, ExperienceBottleItem.use (dt10.rs)
        if self.dt10_use_item(pi, slot, &it) { return; }
        if self.boat_use(pi, slot, &it) { return; }
        // potions: drinking, throwing splash and lingering ones (mob/thrown.rs)
        if self.use_potion(pi, slot, &it) { return; }
        // WindChargeItem.use (mob/boss/wind.rs)
        if self.use_wind_charge(pi, slot, &it) { return; }
        // MobBucketItem: water and the fish it holds (mob/water/)
        if self.amph_bucket_use(pi, slot, &it) || self.water_bucket_use(pi, slot, &it) { return; }
        // OminousBottleItem.use (mob/illager/raid.rs)
        if self.use_ominous(pi, slot, &it) { return; }
        if !matches!(it.id.as_str(), "bucket" | "water_bucket" | "lava_bucket" | "powder_snow_bucket") { return; }
        let Some(u) = crate::fluid::use_bucket(&mut self.s, eye, yaw, pitch, &it.id) else { return };
        // BucketItem.use: FLUID_PICKUP / emptyContents' FLUID_PLACE (mob/mech.rs)
        if let Some(&c) = u.cells.first() { self.mech_player_event(pi, if it.id == "bucket" { super::mob::boss::vibration::Ge::FluidPickup } else { super::mob::boss::vibration::Ge::FluidPlace }, c); }
        if creative {
            if it.id == "bucket" && !self.players[pi].inv.iter().any(|s| s.as_ref().map_or(false, |x| x.id == u.item)) { let d = self.d.clone(); if let Some(l) = self.players[pi].add(Item::new(u.item, 1), &d) { self.throw(pi, l); } }
            return;
        }
        if it.n <= 1 { self.players[pi].inv[slot] = Some(Item::new(u.item, 1)); return; }
        self.players[pi].inv[slot] = Some(it.with(it.n - 1));
        let d = self.d.clone();
        if let Some(l) = self.players[pi].add(Item::new(u.item, 1), &d) { self.throw(pi, l); }
    }
    pub(super) fn set_props(&mut self, c: [i32; 3], kv: &[(&str, String)]) {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return };
        let name = self.d.block(b).name.clone();
        let mut p = self.d.props_of_state(b);
        for (k, v) in kv { if let Some(e) = p.iter_mut().find(|e| e.0 == *k) { e.1 = v.clone(); } }
        if let Some(st) = self.d.state_of(&name, &p) { if st != b { self.s.set(c[0], c[1], c[2], st); } }
    }
    pub(super) fn prop(&self, c: [i32; 3], k: &str) -> String { self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, k)).unwrap_or_default() }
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
        // FenceBlock.useWithoutItem: LeadItem.bindPlayerMobs (mob/leash.rs)
        if name.ends_with("_fence") && self.bind_player_mobs(pi, c) { return true; }
        if let Some((kind, _)) = container_of(&name) {
            if name == "chest" || name == "trapped_chest" {
                // ChestBlock: no menu while a conductor is above either half (isChestBlockedAt); the click is used either way. The double chest's
                // menu shows the right half first (DoubleBlockCombiner FIRST = type right)
                let partner = self.chest_partner(c);
                let blocked = self.conductor([c[0], c[1] + 1, c[2]]) || partner.map_or(false, |o| self.conductor([o[0], o[1] + 1, o[2]]));
                if !blocked {
                    match partner { Some(o) => { let cells = if self.prop(c, "type") == "right" { vec![c, o] } else { vec![o, c] }; self.open_menu(pi, Menu::Chest(6), cells); } None => self.open_menu(pi, kind, vec![c]) }
                    // PiglinAi.angerNearbyPiglins(player, true) (mob/piglin.rs)
                    self.anger_nearby_piglins(pi, true);
                }
            } else if is_shulker(&name) {
                // ShulkerBoxBlock.canOpen: the lid's path (half a block beyond the facing side) free of collision boxes
                let f = DIRS.iter().find(|d| d.0 == self.prop(c, "facing")).map(|d| d.1).unwrap_or([0, 1, 0]);
                let n = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
                let mut lid = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
                for k in 0..3 { if f[k] > 0 { lid[k + 3] = 0.5; } else if f[k] < 0 { lid[k] = 0.5; } }
                let shut = self.s.blk(n[0], n[1], n[2]).map_or(true, |b| { let bl = self.d.block(b); bl.coll != crate::data::NO_SHAPE && self.d.shapes[bl.coll as usize].iter().any(|x| (0..3).all(|k| x[k] < lid[k + 3] - 1e-6 && x[k + 3] > lid[k] + 1e-6)) });
                if !shut { self.open_menu(pi, kind, vec![c]); self.anger_nearby_piglins(pi, true); }
            } else { self.open_menu(pi, kind, vec![c]); if name == "barrel" { self.anger_nearby_piglins(pi, true); } }
            return true;
        }
        // the block's game event after its use (mob/mech.rs)
        let old = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        match name.as_str() {
            "crafting_table" => self.open_menu(pi, Menu::Crafting, vec![c]),
            // EnderChestBlock.useWithoutItem: no menu under a conductor (mob/mech.rs)
            "ender_chest" => if !self.conductor([c[0], c[1] + 1, c[2]]) { self.mech_open_ender(pi, c); self.anger_nearby_piglins(pi, true); },
            // RepeaterBlock (delay 1 -> 4 -> 1), ComparatorBlock (compare <-> subtract), LeverBlock.pull, ButtonBlock.press, DaylightDetectorBlock
            // (inverted), NoteBlock (note + 1 of 25, the note played), DoorBlock / TrapDoorBlock (not iron: BlockSetType.canOpenByHand; a door's
            // other half follows by its shape update), FenceGateBlock (opening turns it to the player's facing when it faced the player):
            // redstone.rs's use_block with vanilla's flags, neighbour updates and scheduled ticks
            "repeater" | "comparator" | "lever" | "daylight_detector" | "note_block" => { crate::redstone::use_block(&mut self.s, c); }
            n if n.ends_with("_button") => { crate::redstone::use_block(&mut self.s, c); }
            n if (n.ends_with("_trapdoor") && n != "iron_trapdoor") || (n.ends_with("_door") && n != "iron_door") => { crate::redstone::use_block(&mut self.s, c); }
            n if n.ends_with("_fence_gate") => { let me = dir_of_yrot(self.players[pi].yaw); crate::redstone::use_block_facing(&mut self.s, c, Some(me)); }
            n if n.ends_with("_bed") => self.use_bed(pi, c),
            _ => return false,
        }
        self.mech_used_block(pi, c, old);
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
    /// BlockItem.place: the cell (the clicked one when it can be replaced, else the one in front of the face), the state for the click and the look
    /// (Block.getStateForPlacement), `canSurvive` there, no body in its collision boxes (Level.isUnobstructed), then the block and its block entity
    /// (a shulker box keeps the item's contents). A block of the same kind with room (slab, snow layer, candle, sea pickle, turtle egg) is grown
    /// instead of replaced (BlockState.canBeReplaced(context)).
    fn place(&mut self, pi: usize, _slot: usize, c: [i32; 3], face: usize, cur: [f64; 3], it: &Item) -> bool {
        let item = block_of_item(&it.id);
        if self.d.bid(&item) == self.d.unknown { return false; }
        let clicked = DIRS[face].0;
        let hy = cur[1];
        let Some(cb) = self.s.blk(c[0], c[1], c[2]) else { return false };
        let (yaw, pitch, sneak) = (self.players[pi].yaw, self.players[pi].pitch, self.players[pi].sneak);
        // Direction.orderedByNearest(player) reads getViewYRot(1) = yHeadRot, the yaw of the player's last tick (unit h-place)
        let head = self.players[pi].conn.head.unwrap_or(yaw);
        // SlabBlock.canBeReplaced: the same slab, single, clicked on its open half
        let slab_here = |s: &Server, b: u16, on_clicked: bool| -> bool {
            if s.d.block(b).name != item || !item.ends_with("_slab") { return false; }
            match s.d.prop_any(b, "type").as_deref() {
                Some("bottom") => !on_clicked || clicked == "up" || (hy > 0.5 && horiz(clicked)),
                Some("top") => !on_clicked || clicked == "down" || (hy <= 0.5 && horiz(clicked)),
                _ => false,
            }
        };
        // SnowLayerBlock / CandleBlock / SeaPickleBlock / TurtleEggBlock.canBeReplaced: the same block with room, the item in hand (a snow layer
        // clicked on its top, else any side; the others only when not sneaking)
        let stack = stackable(&item);
        let stack_here = |s: &Server, b: u16, on_clicked: bool| -> bool {
            let Some((prop, max)) = stack else { return false };
            if s.d.block(b).name != item || !s.d.prop_any(b, prop).and_then(|v| v.parse::<u32>().ok()).map_or(false, |n| n < max) { return false; }
            if item == "snow" { !on_clicked || clicked == "up" } else { !sneak }
        };
        // SnowLayerBlock.canBeReplaced: a snow layer only when it is a single one (stacking more of the same is `stack_here`); else
        // BlockBehaviour.canBeReplaced(BlockPlaceContext): the state's replaceable flag (the game's table), not for the block's own item
        let repl = |s: &Server, b: u16| { let n = &s.d.block(b).name; if n == "snow" { return s.d.prop_any(b, "layers").as_deref() == Some("1"); } s.d.fact(b).replaceable && *n != item };
        // ScaffoldingBlockItem.updatePlacementContext: a click on scaffolding goes along it (sneaking: the clicked face's way (isInside: the
        // opposite; the client's insideBlock flag is not passed, so false); else up, or the player's horizontal direction for a click on the
        // top) to the first cell that is not scaffolding, which must be replaceable; at most 7 horizontal steps, up to the world's top
        let scaffold = item == "scaffolding";
        let t = if scaffold && self.d.block(cb).name == "scaffolding" {
            let dir = if sneak { clicked } else if clicked == "up" { dir_of_yrot(yaw) } else { "up" };
            let v = DIRS.iter().find(|d| d.0 == dir).map(|d| d.1).unwrap_or([0, 1, 0]);
            let (mut m, mut i, mut found) = (c, 0, None);
            m = [m[0] + v[0], m[1] + v[1], m[2] + v[2]];
            while i < 7 {
                if !(crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT).contains(&m[1]) {
                    let top = crate::tile::MINY + crate::tile::HEIGHT;
                    if m[1] >= top { self.say(pi, "build.tooHigh", &format!("Height limit for building is {}", top - 1), true); }
                    break;
                }
                let Some(b) = self.s.blk(m[0], m[1], m[2]) else { break };
                if self.d.block(b).name != "scaffolding" { if repl(self, b) { found = Some(m); } break; }
                m = [m[0] + v[0], m[1] + v[1], m[2] + v[2]];
                if horiz(dir) { i += 1; }
            }
            let Some(m) = found else { return false };
            m
        } else if repl(self, cb) || slab_here(self, cb, true) || stack_here(self, cb, true) { c } else { let n = DIRS[face].1; [c[0] + n[0], c[1] + n[1], c[2] + n[2]] };
        // ScaffoldingBlockItem.updatePlacementContext on anything else: nothing where getDistance is 7
        if scaffold && self.d.block(cb).name != "scaffolding" && crate::redstone::scaffold_distance(&self.s, t) == 7 { return false; }
        let replacing = t == c;
        let Some(tb) = self.s.blk(t[0], t[1], t[2]) else { return false };
        let merge = slab_here(self, tb, replacing);
        let grow = stack_here(self, tb, replacing);
        if !(repl(self, tb) || merge || grow) || !(crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT).contains(&t[1]) { return false; }
        let tn = self.d.block(tb).name.clone();
        // the neighbour in `dn` holds up a block at `t` with its full face (isFaceSturdy), `solid`: with the rules of the families that ask only for a solid block
        let solid = |dn: &str| { let v = DIRS.iter().find(|d| d.0 == dn).map(|d| d.1).unwrap_or([0, -1, 0]); self.solid(t[0] + v[0], t[1] + v[1], t[2] + v[2]) };
        let sturdy = |dn: &str, centre: bool| { let v = DIRS.iter().find(|d| d.0 == dn).map(|d| d.1).unwrap_or([0, -1, 0]); self.face_sturdy([t[0] + v[0], t[1] + v[1], t[2] + v[2]], opp(dn), centre) };
        let Some((name, mut props)) = (if merge { Some((item.clone(), vec![("type".to_string(), "double".to_string())])) }
            else if grow { stack.map(|(p, _)| (item.clone(), vec![(p.to_string(), (self.prop(t, p).parse::<u32>().unwrap_or(1) + 1).to_string())])) }
            else if let Some(r) = super::place_h::placement_wall(&item, clicked, replacing, yaw, head, pitch, &solid, &sturdy, self.name_at(c) == item && self.prop(c, "facing") == clicked) { r }
            else if let Some(r) = placement_attached_head(&item, clicked, replacing, yaw, head, pitch, &sturdy) { r }
            else { placement_head(&item, clicked, hy, yaw, head, pitch, &solid) }) else { return false };
        if name == "chest" || name == "trapped_chest" { let ty = self.chest_type(t, &name, clicked, sneak, &props); props.push(("type".into(), ty.0)); if let Some(fc) = ty.1 { props.retain(|p| p.0 != "facing"); props.push(("facing".into(), fc)); } }
        let mut kv = if grow { self.d.props_of_state(tb) } else { self.d.props_of_state(self.d.bid(&name)) };
        // TrapDoorBlock.getStateForPlacement: a side click on a block in front keeps the face and takes the half from the hit point; a click that
        // replaced the clicked block, or on the top or bottom, faces away from the player
        if name.ends_with("_trapdoor") && replacing {
            props.retain(|p| p.0 != "facing" && p.0 != "half");
            props.push(("facing".into(), opp(dir_of_yrot(yaw)).into())); props.push(("half".into(), if clicked == "up" { "bottom" } else { "top" }.into()));
        }
        for (k, v) in &props { if let Some(e) = kv.iter_mut().find(|e| &e.0 == k) { e.1 = v.clone(); } }
        // ScaffoldingBlock.getStateForPlacement: DISTANCE = getDistance, BOTTOM = isBottom (WATERLOGGED below)
        if scaffold && !grow { let i = crate::redstone::scaffold_distance(&self.s, t); set0(&mut kv, "distance", &i.to_string()); set0(&mut kv, "bottom", if crate::redstone::scaffold_bottom(&self.s, t, i) { "true" } else { "false" }); }
        // CrafterBlock.getStateForPlacement: TRIGGERED = level.hasNeighborSignal(clickedPos)
        if name == "crafter" && !grow { let on = crate::redstone::neighbor_signal(&self.s, t); if let Some(e) = kv.iter_mut().find(|e| e.0 == "triggered") { e.1 = on.to_string(); } }
        // PointedDripstoneBlock.getStateForPlacement: the tip points opposite to the nearest looking vertical direction (Direction.getFacingAxis Y:
        // xRot < 0 is UP), flipped by calculateTipDirection when that side cannot hold it (none: not placed); calculateDripstoneThickness with
        // `merge` = !isSecondaryUseActive
        if name == "pointed_dripstone" && !grow {
            let is_pd = |q: [i32; 3], d: &str| self.name_at(q) == "pointed_dripstone" && self.prop(q, "vertical_direction") == d;
            let at = |d: &str| { let v = DIRS.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or([0, 0, 0]); [t[0] + v[0], t[1] + v[1], t[2] + v[2]] };
            // isValidPointedDripstonePlacement: the block behind the tip (pos.relative(d.opposite)) has a sturdy face d, or is a dripstone pointing d
            let valid = |d: &str| sturdy(opp(d), false) || is_pd(at(opp(d)), d);
            let want = opp(if pitch < 0.0 { "up" } else { "down" });
            let tip = if valid(want) { want } else if valid(opp(want)) { opp(want) } else { return false };
            let th = crate::redstone::dripstone_thickness(&self.s, t, tip, !sneak);
            set0(&mut kv, "vertical_direction", tip); set0(&mut kv, "thickness", th);
        }
        // fluidState.getType() == Fluids.WATER: a water source waterlogs, flowing water does not
        let source = tn == "water" && self.d.prop_any(tb, "level").as_deref().map_or(true, |l| l == "0");
        if source && !merge && !grow { if let Some(e) = kv.iter_mut().find(|e| e.0 == "waterlogged") { e.1 = "true".into(); } }
        let set = |kv: &mut Vec<(String, String)>, k: &str, v: &str| { if let Some(e) = kv.iter_mut().find(|e| e.0 == k) { e.1 = v.to_string(); } };
        if name.ends_with("_door") { set(&mut kv, "half", "lower"); let rel = [cur[0] - (t[0] - c[0]) as f64, cur[1] - (t[1] - c[1]) as f64, cur[2] - (t[2] - c[2]) as f64]; let h = self.door_hinge(t, dir_of_yrot(yaw), rel); set(&mut kv, "hinge", h); }
        if name.ends_with("stairs") { let f = kv.iter().find(|e| e.0 == "facing").map(|e| e.1.clone()).unwrap_or_default(); let h = kv.iter().find(|e| e.0 == "half").map(|e| e.1.clone()).unwrap_or_default(); let sh = self.stairs_shape(t, &f, &h); set(&mut kv, "shape", sh); }
        // FenceGateBlock.getStateForPlacement: in_wall when a wall stands on either side of its axis
        if name.ends_with("_fence_gate") {
            let wall = |d: &str| { let v = DIRS.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or([0, 0, 0]); let n = self.name_at([t[0] + v[0], t[1], t[2] + v[2]]); n.ends_with("_wall") };
            let f = dir_of_yrot(yaw);
            let in_wall = if axis(f) == 'z' { wall("west") || wall("east") } else { wall("north") || wall("south") };
            set(&mut kv, "in_wall", if in_wall { "true" } else { "false" });
        }
        let st = self.d.state_of(&name, &kv).unwrap_or(self.d.bid(&name));
        // BlockItem.canPlace: state.canSurvive(level, pos)
        if !self.can_survive(&name, &kv, t) { return false; }
        // the second block of beds (the head in the cell the placer faces: BedBlock.getStateForPlacement) and doors (the upper half: DoorBlock)
        let mut second = None;
        if name.ends_with("_bed") {
            let fv = DIRS.iter().find(|d| d.0 == dir_of_yrot(yaw)).map(|d| d.1).unwrap_or([0, 0, 1]);
            let h = [t[0] + fv[0], t[1], t[2] + fv[2]];
            if !self.s.blk(h[0], h[1], h[2]).map_or(false, |b| repl(self, b)) { return false; }
            let mut hk = kv.clone(); if let Some(e) = hk.iter_mut().find(|e| e.0 == "part") { e.1 = "head".into(); }
            second = self.d.state_of(&name, &hk).map(|s| (h, s));
        }
        if name.ends_with("_door") {
            // DoorBlock.getStateForPlacement: below the build height and the cell above replaceable
            let h = [t[0], t[1] + 1, t[2]];
            if h[1] >= crate::tile::MINY + crate::tile::HEIGHT || !self.s.blk(h[0], h[1], h[2]).map_or(false, |b| repl(self, b)) { return false; }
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
        // BlockItem.place: GameEvent.BLOCK_PLACE (mob/boss/vibration.rs)
        let pl = self.player_liv(pi);
        self.game_event(super::mob::boss::vibration::Ge::BlockPlace, [t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5], Some(&pl), Some(st));
        if name == "chest" || name == "trapped_chest" { self.chest_join(t); }
        // BlockItem.updateCustomBlockEntityTag / applyComponents: a shulker box item's contents become the block entity's Items
        if is_shulker(&name) && !it.c.container.is_empty() { if let Some(v) = self.be(t) { for (k, x) in &it.c.container { if let Some(s) = v.get_mut(*k as usize) { *s = Some(x.clone()); } } } }
        true
    }
    /// The collision boxes of the block at `c` (a full cube for a solid block without its own shape).
    pub(super) fn boxes_at(&self, c: [i32; 3]) -> Vec<[f64; 6]> {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] };
        let bl = self.d.block(b);
        if bl.coll != crate::data::NO_SHAPE { self.d.shapes.get(bl.coll as usize).cloned().unwrap_or_default() }
        else if bl.kind == crate::data::Kind::Solid { vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] } else { vec![] }
    }
    /// BlockState.isFaceSturdy(face, FULL) of the block at `c`: a collision box on the face's plane covering the whole face; `centre`: Block.canSupportCenter,
    /// the 2x2 middle of it.
    pub fn face_sturdy(&self, c: [i32; 3], face: &str, centre: bool) -> bool {
        let (ax, hi) = match face { "down" => (1, false), "up" => (1, true), "north" => (2, false), "south" => (2, true), "west" => (0, false), _ => (0, true) };
        let (lo, up) = if centre { (0.4375, 0.5625) } else { (0.0, 1.0) };
        self.boxes_at(c).iter().any(|b| (if hi { b[ax + 3] >= 1.0 - 1e-6 } else { b[ax] <= 1e-6 }) && (0..3).filter(|&a| a != ax).all(|a| b[a] <= lo + 1e-6 && b[a + 3] >= up - 1e-6))
    }
    /// BlockState.isCollisionShapeFullBlock.
    fn full_cube(&self, c: [i32; 3]) -> bool { self.boxes_at(c) == vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] }
    /// BlockState.canSurvive for the blocks the bots place (BlockItem.canPlace): rails and pressure plates need support below, carpets anything
    /// below, plants soil, a door a sturdy top below, a cactus sand with no solid block beside it, a ladder a sturdy block behind, a cake a solid one below.
    pub fn can_survive(&self, name: &str, kv: &[(String, String)], t: [i32; 3]) -> bool {
        let below = [t[0], t[1] - 1, t[2]];
        let bn = self.name_at(below);
        let get = |k: &str| kv.iter().find(|e| e.0 == k).map(|e| e.1.as_str()).unwrap_or("");
        match name {
            "rail" | "powered_rail" | "detector_rail" | "activator_rail" => self.face_sturdy(below, "up", false) || bn == "hopper",
            n if n.ends_with("_pressure_plate") => self.face_sturdy(below, "up", false) || self.face_sturdy(below, "up", true),
            n if n.ends_with("_carpet") => !bn.ends_with("air"),
            n if n.ends_with("_door") => get("half") != "lower" || self.face_sturdy(below, "up", false),
            "cactus" => (matches!(bn.as_str(), "sand" | "red_sand" | "cactus")) && ["north", "south", "west", "east"].iter().all(|d| { let v = DIRS.iter().find(|x| x.0 == *d).map(|x| x.1).unwrap_or([0; 3]); !self.solid(t[0] + v[0], t[1], t[2] + v[2]) }),
            "dead_bush" => matches!(bn.as_str(), "sand" | "red_sand" | "suspicious_sand" | "terracotta" | "dirt" | "grass_block" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt" | "moss_block" | "mud" | "muddy_mangrove_roots" | "farmland") || bn.ends_with("_terracotta") || bn.ends_with("_sand"),
            "wheat" | "beetroots" | "potatoes" | "carrots" | "melon_stem" | "pumpkin_stem" => bn == "farmland",
            n if is_bush(n) => is_soil(&bn),
            "ladder" => { let f = get("facing"); let v = DIRS.iter().find(|x| x.0 == f).map(|x| x.1).unwrap_or([0; 3]); f.is_empty() || self.face_sturdy([t[0] - v[0], t[1] - v[1], t[2] - v[2]], f, false) }
            "cake" => self.solid(below[0], below[1], below[2]),
            _ => true,
        }
    }
    /// StairBlock.getStairsShape: a stair behind or in front across the axis, of the same half, makes a corner unless the cell on that corner's
    /// other side already has the same stair.
    fn stairs_shape(&self, t: [i32; 3], facing: &str, half: &str) -> &'static str {
        let at = |d: &str| -> [i32; 3] { let v = DIRS.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or([0; 3]); [t[0] + v[0], t[1] + v[1], t[2] + v[2]] };
        let stair = |c: [i32; 3]| -> Option<(String, String)> { if self.name_at(c).ends_with("stairs") { Some((self.prop(c, "facing"), self.prop(c, "half"))) } else { None } };
        let can_take = |d: &str| stair(at(d)).map_or(true, |(f2, h2)| f2 != facing || h2 != half);
        if let Some((f2, h2)) = stair(at(facing)) { if h2 == half && axis(&f2) != axis(facing) && can_take(opp(&f2)) { return if f2 == ccw(facing) { "outer_left" } else { "outer_right" }; } }
        if let Some((f3, h3)) = stair(at(opp(facing))) { if h3 == half && axis(&f3) != axis(facing) && can_take(&f3) { return if f3 == ccw(facing) { "inner_left" } else { "inner_right" }; } }
        "straight"
    }
    /// DoorBlock.getHinge: the side with a full block beside the door's two cells pushes the hinge to the other; a door beside it takes the hinge
    /// next to it; else the side of the hit point.
    fn door_hinge(&self, t: [i32; 3], facing: &str, cur: [f64; 3]) -> &'static str {
        let step = |d: &str| DIRS.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or([0; 3]);
        let (ccwd, cwd) = (ccw(facing), cw(facing));
        let (l, r) = (step(ccwd), step(cwd));
        let (lc, lc2) = ([t[0] + l[0], t[1], t[2] + l[2]], [t[0] + l[0], t[1] + 1, t[2] + l[2]]);
        let (rc, rc2) = ([t[0] + r[0], t[1], t[2] + r[2]], [t[0] + r[0], t[1] + 1, t[2] + r[2]]);
        let i = (if self.full_cube(lc) { -1 } else { 0 }) + (if self.full_cube(lc2) { -1 } else { 0 }) + (if self.full_cube(rc) { 1 } else { 0 }) + (if self.full_cube(rc2) { 1 } else { 0 });
        let door = |c: [i32; 3]| self.name_at(c).ends_with("_door") && self.prop(c, "half") == "lower";
        let (bl, bl2) = (door(lc), door(rc));
        if (!bl || bl2) && i <= 0 {
            if (!bl2 || bl) && i >= 0 {
                let f = step(facing);
                let (dx, dz) = (cur[0], cur[2]);
                if (f[0] >= 0 || !(dz < 0.5)) && (f[0] <= 0 || !(dz > 0.5)) && (f[2] >= 0 || !(dx > 0.5)) && (f[2] <= 0 || !(dx < 0.5)) { "left" } else { "right" }
            } else { "left" }
        } else { "right" }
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
        // sneaking never pairs by itself (`type == SINGLE && !bl`): a side click joins the chest in front, any other click stays single
        if sneak {
            if horiz(clicked) { if let Some(f2) = partner(opp(clicked)) { if horiz(&f2) && axis(&f2) != axis(clicked) { return (if ccw(&f2) == opp(clicked) { "right" } else { "left" }.into(), Some(f2)); } } }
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
fn set0(kv: &mut [(String, String)], k: &str, v: &str) { if let Some(e) = kv.iter_mut().find(|e| e.0 == k) { e.1 = v.to_string(); } }
pub(super) fn cw(d: &str) -> &'static str { match d { "north" => "east", "east" => "south", "south" => "west", _ => "north" } }
pub(super) fn ccw(d: &str) -> &'static str { match d { "north" => "west", "west" => "south", "south" => "east", _ => "north" } }
pub(super) fn axis(d: &str) -> char { if d == "east" || d == "west" { 'x' } else if d == "up" || d == "down" { 'y' } else { 'z' } }

pub const DIRS: [(&str, [i32; 3]); 6] = [("down", [0, -1, 0]), ("up", [0, 1, 0]), ("north", [0, 0, -1]), ("south", [0, 0, 1]), ("west", [-1, 0, 0]), ("east", [1, 0, 0])];
pub fn opp(d: &str) -> &'static str { match d { "north" => "south", "south" => "north", "west" => "east", "east" => "west", "up" => "down", _ => "up" } }
pub fn horiz(d: &str) -> bool { d != "up" && d != "down" }
/// orient.js dirOfYRot: the horizontal direction of a game yaw (0 south, 90 west, 180 north, 270 east).
pub fn dir_of_yrot(y: f64) -> &'static str { ["south", "west", "north", "east"][(((y / 90.0 + 0.5).floor() as i64 % 4 + 4) % 4) as usize] }
/// The block an item places (orient.js itemOf, reversed for the items whose block has another name).
pub fn block_of_item(item: &str) -> String { match item { "redstone" => "redstone_wire".into(), "string" => "tripwire".into(), "wheat_seeds" => "wheat".into(), i => i.to_string() } }

/// Mth.sin: the game's lookup table (65536 steps of the circle, computed in double and stored as float), not the libm value (the two differ in the
/// last digit at the cardinal angles, which decides ties such as a yaw of exactly 180).
pub(super) fn mth_sin(x: f32) -> f32 { (((x * 10430.378f32) as i32 & 65535) as f64 * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32 }
/// Mth.cos: the same table a quarter turn on.
pub(super) fn mth_cos(x: f32) -> f32 { (((x * 10430.378f32 + 16384.0f32) as i32 & 65535) as f64 * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32 }
/// Direction.orderedByNearest(entity): the six directions by how closely the look vector points along them (the largest component first).
pub fn ordered_by_nearest(yaw: f64, pitch: f64) -> [&'static str; 6] {
    let (f, g) = (pitch as f32 * 0.017453292f32, -(yaw as f32) * 0.017453292f32);
    let (h, i, j, k) = (mth_sin(f), mth_cos(f), mth_sin(g), mth_cos(g));
    let (bl, bl2, bl3) = (j > 0.0, h < 0.0, k > 0.0);
    let (l, m, n) = (if bl { j } else { -j }, if bl2 { -h } else { h }, if bl3 { k } else { -k });
    let (o, p) = (l * i, n * i);
    let (d1, d2, d3) = (if bl { "east" } else { "west" }, if bl2 { "up" } else { "down" }, if bl3 { "south" } else { "north" });
    let arr = |a: &'static str, b: &'static str, c: &'static str| [a, b, c, opp(c), opp(b), opp(a)];
    if l > n { if m > o { arr(d2, d1, d3) } else if p > m { arr(d1, d3, d2) } else { arr(d1, d2, d3) } }
    else if m > p { arr(d2, d3, d1) } else if o > m { arr(d3, d1, d2) } else { arr(d3, d2, d1) }
}
/// BlockPlaceContext.getNearestLookingDirections: the same, with the opposite of the clicked face moved to the front unless the clicked block
/// itself is replaced.
pub fn nearest_looking(yaw: f64, pitch: f64, clicked: &str, replacing: bool) -> [&'static str; 6] {
    let mut d = ordered_by_nearest(yaw, pitch);
    if !replacing {
        let want = opp(clicked);
        if let Some(i) = d.iter().position(|x| *x == want) { if i > 0 { d.copy_within(0..i, 1); d[0] = want; } }
    }
    d
}
/// The blocks that grow by one when the same item is placed on them: (property, maximum): snow layers, candles, sea pickles, turtle eggs.
pub fn stackable(item: &str) -> Option<(&'static str, u32)> {
    match item { "snow" => Some(("layers", 8)), "sea_pickle" => Some(("pickles", 4)), "turtle_egg" => Some(("eggs", 4)), i if i == "candle" || i.ends_with("_candle") => Some(("candles", 4)), _ => None }
}
/// BushBlock.mayPlaceOn: the soils (BlockTags.DIRT and farmland).
pub fn is_soil(n: &str) -> bool { matches!(n, "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "mycelium" | "rooted_dirt" | "moss_block" | "mud" | "muddy_mangrove_roots" | "farmland") }
/// The plain bushes (flowers, grass, fern, saplings) that need soil below.
pub fn is_bush(n: &str) -> bool {
    matches!(n, "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "torchflower" | "short_grass" | "fern")
        || n.ends_with("_sapling")
}
/// FaceAttachedHorizontalDirectionalBlock (lever, buttons) and LanternBlock getStateForPlacement: the nearest looking directions in order, the
/// first the block can hold on to (`sturdy(direction, centre)`: the neighbour in that direction carries it) gives the state. None when the item is
/// of another family; Some(None) when no direction holds it.
#[cfg(test)]
pub fn placement_attached(name: &str, clicked: &str, replacing: bool, yaw: f64, pitch: f64, sturdy: &dyn Fn(&str, bool) -> bool) -> Option<Option<(String, Vec<(String, String)>)>> {
    placement_attached_head(name, clicked, replacing, yaw, yaw, pitch, sturdy)
}
/// The same with the looking order from the head yaw `head` (yHeadRot) and the facing from the body yaw `yaw` (getHorizontalDirection: yRot).
pub fn placement_attached_head(name: &str, clicked: &str, replacing: bool, yaw: f64, head: f64, pitch: f64, sturdy: &dyn Fn(&str, bool) -> bool) -> Option<Option<(String, Vec<(String, String)>)>> {
    let lever = name == "lever" || name.ends_with("_button");
    let lantern = name == "lantern" || name == "soul_lantern";
    let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    // TripWireHookBlock.getStateForPlacement: the first horizontal looking direction whose block carries it, facing away from that block
    if name == "tripwire_hook" {
        for d in nearest_looking(head, pitch, clicked, replacing) {
            if axis(d) != 'y' && sturdy(d, false) { return Some(Some((name.to_string(), p(&[("attached", "false"), ("facing", opp(d)), ("powered", "false")])))); }
        }
        return Some(None);
    }
    if !lever && !lantern { return None; }
    let facing = dir_of_yrot(yaw);
    for d in nearest_looking(head, pitch, clicked, replacing) {
        if axis(d) == 'y' {
            if lever && sturdy(d, false) { return Some(Some((name.to_string(), p(&[("face", if d == "up" { "ceiling" } else { "floor" }), ("facing", facing)])))); }
            if lantern && sturdy(d, true) { return Some(Some((name.to_string(), p(&[("hanging", if d == "up" { "true" } else { "false" })])))); }
        } else if lever && sturdy(d, false) { return Some(Some((name.to_string(), p(&[("face", "wall"), ("facing", opp(d))])))); }
    }
    Some(None)
}

/// Block.getStateForPlacement per family (orient.js model): (block name, properties) or None when the game refuses.
pub fn placement(name: &str, clicked: &str, hy: f64, yaw: f64, pitch: f64, solid: &dyn Fn(&str) -> bool) -> Option<(String, Vec<(String, String)>)> {
    placement_head(name, clicked, hy, yaw, yaw, pitch, solid)
}
/// The same with getNearestLookingDirection from the head yaw `head` (yHeadRot); getHorizontalDirection and getRotation stay on `yaw` (yRot).
pub fn placement_head(name: &str, clicked: &str, hy: f64, yaw: f64, head: f64, pitch: f64, solid: &dyn Fn(&str) -> bool) -> Option<(String, Vec<(String, String)>)> {
    let facing = dir_of_yrot(yaw);
    // SkullBlock.getStateForPlacement on a top face: RotationSegment.convertToSegment(the player's yaw) (unit DT8)
    if (name.ends_with("_skull") || (name.ends_with("_head") && name != "piston_head")) && clicked == "up" {
        return Some((name.to_string(), vec![("rotation".to_string(), ((yaw as f32 / 22.5 + 0.5).floor() as i64 & 15).to_string())]));
    }
    // BlockPlaceContext.getNearestLookingDirection: Direction.orderedByNearest(player)[0]
    let look = ordered_by_nearest(head, pitch)[0];
    let top = clicked == "down" || (horiz(clicked) && hy > 0.5);
    let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    let n = name.to_string();
    let fam = if name.ends_with("stairs") { "stairs" } else if name.ends_with("_slab") { "slab" } else if name.ends_with("_trapdoor") { "trapdoor" }
        else if matches!(name, "repeater" | "comparator") { "diode" } else if name == "hopper" { "hopper" } else if matches!(name, "chest" | "trapped_chest") { "chest" }
        else if matches!(name, "piston" | "sticky_piston" | "dispenser" | "dropper" | "barrel") { "nearest" } else if name == "observer" { "observer" }
        else if matches!(name, "furnace" | "blast_furnace" | "smoker" | "loom" | "stonecutter" | "lectern" | "anvil" | "chipped_anvil" | "damaged_anvil" | "carved_pumpkin" | "jack_o_lantern" | "ender_chest") { "facing_opposite" }
        else if name.ends_with("_fence_gate") { "gate" } else if name.ends_with("_bed") { "bed" } else if name.ends_with("_door") { "door" }
        else if name == "crafter" { "crafter" } else if matches!(name, "rail" | "powered_rail" | "detector_rail" | "activator_rail") { "rail" }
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
        // CrafterBlock.getStateForPlacement: front = the nearest looking direction, opposite; top = the horizontal direction's opposite for a front
        // DOWN, the horizontal direction for UP, else UP (FrontAndTop names `front_top`); TRIGGERED is set by the caller (hasNeighborSignal)
        "crafter" => { let front = opp(look); let top = match front { "down" => opp(facing), "up" => facing, _ => "up" }; (n, vec![("orientation".to_string(), format!("{}_{}", front, top))]) }
        // BaseRailBlock.getStateForPlacement: EAST_WEST when the player's horizontal direction is east or west, else NORTH_SOUTH (onPlace's
        // RailState.place starts from it)
        "rail" => (n, p(&[("shape", if axis(facing) == 'x' { "east_west" } else { "north_south" })])),
        // ShulkerBoxBlock.getStateForPlacement: facing = the clicked face (the lid opens away from what it was put against)
        "shulker" => (n, p(&[("facing", clicked)])),
        "gate" => (n, p(&[("facing", facing)])),
        "bed" => (n, p(&[("facing", facing), ("part", "foot")])),
        // DoorBlock.getStateForPlacement refuses only by the cell above (checked by the caller); a click on a bottom face that does not replace
        // the clicked block has that block above (unit h-place: a replaced cell clicked on its bottom face is placed)
        "door" => (n, p(&[("facing", facing)])),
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
    /// Direction.orderedByNearest and BlockPlaceContext.getNearestLookingDirections: the look's largest component first, the opposite of the
    /// clicked face moved to the front when the clicked block is not replaced; a lever takes the first direction it can hold on to.
    #[test]
    fn nearest_looking_directions_and_attached_blocks() {
        assert_eq!(ordered_by_nearest(0.0, 0.0)[0], "south");
        assert_eq!(ordered_by_nearest(90.0, 0.0)[0], "west");
        assert_eq!(ordered_by_nearest(0.0, 80.0)[0], "down");
        assert_eq!(ordered_by_nearest(0.0, -80.0)[0], "up");
        // 40 degrees down at yaw 0: the horizontal part (cos 40 = 0.77) still wins over the vertical (sin 40 = 0.64), at 45 degrees the vertical does
        assert_eq!(ordered_by_nearest(0.0, 40.0)[0], "south");
        assert_eq!(ordered_by_nearest(0.0, 50.0)[0], "down");
        let n = nearest_looking(0.0, 0.0, "up", false);
        assert_eq!((n[0], n[1]), ("down", "south"));
        assert_eq!(nearest_looking(0.0, 0.0, "up", true)[0], "south");
        // a lever clicked on the top of a block (it hangs from nothing above): the floor, facing the player's direction
        let (nm, p) = placement_attached("lever", "up", false, 90.0, 0.0, &|d, _| d == "down").unwrap().unwrap();
        assert_eq!((nm.as_str(), p), ("lever", vec![("face".to_string(), "floor".to_string()), ("facing".to_string(), "west".to_string())]));
        // clicked on the north face of a block (the lever goes on the wall in front of that block, looking north): a wall lever facing south
        let (_, p) = placement_attached("stone_button", "south", false, 180.0, 0.0, &|d, _| d == "north").unwrap().unwrap();
        assert_eq!(p, vec![("face".to_string(), "wall".to_string()), ("facing".to_string(), "south".to_string())]);
        assert!(placement_attached("lever", "up", false, 0.0, 0.0, &|_, _| false).unwrap().is_none());
        // a lantern hangs when it is looked up at and the block above can carry it by its centre
        let (_, p) = placement_attached("lantern", "down", false, 0.0, -80.0, &|d, c| d == "up" && c).unwrap().unwrap();
        assert_eq!(p, vec![("hanging".to_string(), "true".to_string())]);
        assert!(placement_attached("oak_planks", "up", false, 0.0, 0.0, &|_, _| true).is_none());
    }
    use super::super::tests::{cmd, q, world};
    fn names(a: &J) -> Vec<String> { a.get("out").arr().iter().map(|p| p.at(1).s().to_string()).collect() }
    const TOP: &str = r#""x":1,"y":63,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5"#;
    fn place_on_top(s: &mut Server, item: &str) -> String {
        cmd(s, "clear A");
        cmd(s, &format!("give A minecraft:{} 8", item));
        q(s, &format!(r#"{{"op":"use_on","p":"A","hand":0,{},"seq":1}}"#, TOP));
        s.name_at([1, 64, 0])
    }
    /// A click on the top of (x, y, z) by A looking with (yaw, pitch), sneaking or not; the state placed above it.
    fn place_looking(s: &mut Server, item: &str, c: [i32; 3], yaw: f64, pitch: f64, sneak: bool) -> String {
        cmd(s, "clear A");
        cmd(s, &format!("give A minecraft:{} 8", item));
        s.players[0].yaw = yaw; s.players[0].pitch = pitch; s.players[0].sneak = sneak;
        q(s, &format!(r#"{{"op":"use_on","p":"A","hand":0,"x":{},"y":{},"z":{},"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}}"#, c[0], c[1], c[2]));
        let t = [c[0], c[1] + 1, c[2]];
        let b = s.s.blk(t[0], t[1], t[2]).unwrap_or(0);
        let mut v = s.d.props_of_state(b); v.sort();
        format!("{}{:?}", s.name_at(t), v.iter().map(|(k, x)| format!("{}={}", k, x)).collect::<Vec<_>>())
    }
    /// CrafterBlock.getStateForPlacement (reported by TASK-090: the sim gave north_up for every click): front = the nearest looking direction's
    /// opposite, top from the horizontal direction for UP / DOWN fronts, TRIGGERED from the neighbour signal.
    #[test]
    fn crafter_placement_follows_the_look_and_the_signal() {
        let mut s = world();
        assert!(place_looking(&mut s, "crafter", [1, 63, 0], 270.0, 0.0, false).contains("orientation=west_up"), "looking east");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        assert!(place_looking(&mut s, "crafter", [1, 63, 0], 270.0, 80.0, false).contains("orientation=up_east"), "looking down while facing east");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        assert!(place_looking(&mut s, "crafter", [1, 63, 0], 90.0, -80.0, false).contains("orientation=down_east"), "looking up while facing west");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        let st = place_looking(&mut s, "crafter", [1, 63, 0], 0.0, 0.0, false);
        assert!(st.contains("orientation=north_up") && st.contains("triggered=false"), "{}", st);
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        cmd(&mut s, "setblock 2 64 0 minecraft:redstone_block");
        assert!(place_looking(&mut s, "crafter", [1, 63, 0], 0.0, 0.0, false).contains("triggered=true"));
    }
    /// BaseRailBlock.getStateForPlacement: EAST_WEST when the player faces east or west, else NORTH_SOUTH, for every rail.
    #[test]
    fn rail_placement_starts_from_the_player_direction() {
        let mut s = world();
        for (rail, yaw, shape) in [("rail", 270.0, "east_west"), ("rail", 0.0, "north_south"), ("powered_rail", 90.0, "east_west"), ("activator_rail", 180.0, "north_south"), ("detector_rail", 270.0, "east_west")] {
            cmd(&mut s, "setblock 1 64 0 minecraft:air");
            let st = place_looking(&mut s, rail, [1, 63, 0], yaw, 30.0, false);
            assert!(st.starts_with(rail) && st.contains(&format!("shape={}", shape)), "{} at yaw {}: {}", rail, yaw, st);
        }
    }
    /// PointedDripstoneBlock.getStateForPlacement: the tip opposite to the vertical look, flipped when that side cannot hold it; a tip meeting
    /// an opposite tip merges unless the player sneaks (calculateDripstoneThickness).
    #[test]
    fn pointed_dripstone_placement_tips_and_merges() {
        let mut s = world();
        assert!(place_looking(&mut s, "pointed_dripstone", [1, 63, 0], 0.0, 80.0, false).contains("vertical_direction=up"), "on the floor, looking down");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        // looking up: the tip would point down, but nothing above holds it, so it flips up onto the stone
        let st = place_looking(&mut s, "pointed_dripstone", [1, 63, 0], 0.0, -60.0, false);
        assert!(st.contains("vertical_direction=up") && st.contains("thickness=tip"), "{}", st);
        // a stalactite hanging at y 66 from stone at y 67; a stalagmite placed at y 65 on the one at y 64 meets its tip
        cmd(&mut s, "setblock 1 67 0 minecraft:stone");
        cmd(&mut s, "setblock 1 66 0 minecraft:pointed_dripstone[vertical_direction=down,thickness=tip]");
        assert!(place_looking(&mut s, "pointed_dripstone", [1, 64, 0], 0.0, 80.0, false).contains("thickness=tip_merge"));
        // updateShape: the stalactite it met merges too, and the one under the new tip becomes a frustum
        assert_eq!(s.prop([1, 66, 0], "thickness"), "tip_merge");
        assert_eq!(s.prop([1, 64, 0], "thickness"), "frustum");
        cmd(&mut s, "setblock 1 65 0 minecraft:air");
        let st = place_looking(&mut s, "pointed_dripstone", [1, 64, 0], 0.0, 80.0, true);
        assert!(st.contains("vertical_direction=up") && st.contains("thickness=tip\""), "sneaking keeps an unmerged tip: {}", st);
        // nothing holds it on either side (the top of a bottom slab is no sturdy face, nothing above): not placed
        cmd(&mut s, "fill 1 64 0 1 67 0 minecraft:air");
        cmd(&mut s, "setblock 1 63 0 minecraft:oak_slab[type=bottom]");
        assert!(place_looking(&mut s, "pointed_dripstone", [1, 63, 0], 0.0, 80.0, false).starts_with("air"));
    }
    /// A click with scaffolding in hand on face `face` (DIRS index) of c, A looking with (yaw, pitch), sneaking or not.
    fn click_scaffold(s: &mut Server, c: [i32; 3], face: usize, yaw: f64, sneak: bool) {
        cmd(s, "clear A");
        cmd(s, "give A minecraft:scaffolding 64");
        s.players[0].yaw = yaw; s.players[0].pitch = 0.0; s.players[0].sneak = sneak;
        let n = DIRS[face].1;
        let cur = [0.5 + 0.5 * n[0] as f64, 0.5 + 0.5 * n[1] as f64, 0.5 + 0.5 * n[2] as f64];
        q(s, &format!(r#"{{"op":"use_on","p":"A","hand":0,"x":{},"y":{},"z":{},"face":{},"cx":{},"cy":{},"cz":{},"seq":1}}"#, c[0], c[1], c[2], face, cur[0], cur[1], cur[2]));
    }
    fn scaf(s: &Server, c: [i32; 3]) -> Option<(String, String)> { (s.name_at(c) == "scaffolding").then(|| (s.prop(c, "distance"), s.prop(c, "bottom"))) }
    /// ScaffoldingBlockItem.updatePlacementContext + ScaffoldingBlock (reported by TASK-090: a click on a column's foot placed nothing above):
    /// a side click on scaffolding goes up the column to its first free cell, a top click goes the player's way, a sneaking click the clicked
    /// face's way; distance and bottom from getDistance; at distance 7 it falls, and a column without its base breaks.
    #[test]
    fn scaffolding_rises_spreads_and_falls_as_vanilla() {
        let mut s = world();
        cmd(&mut s, "gamerule doTileDrops false");
        cmd(&mut s, "setblock 3 64 0 minecraft:scaffolding[distance=0,bottom=false]");
        // three clicks on the east face of the foot: the column grows to y 67, every cell distance 0
        for _ in 0..3 { click_scaffold(&mut s, [3, 64, 0], 5, 270.0, false); }
        for y in 64..=67 { assert_eq!(scaf(&s, [3, y, 0]), Some(("0".into(), "false".into())), "y {}", y); }
        assert!(scaf(&s, [3, 68, 0]).is_none());
        // a click on the top of the column's top cell while facing east: the cell east of it, distance 1, bottom (nothing below it)
        click_scaffold(&mut s, [3, 67, 0], 1, 270.0, false);
        assert_eq!(scaf(&s, [4, 67, 0]), Some(("1".into(), "true".into())));
        // sneaking clicks on the arm's east face: the arm grows east, one more each time, up to distance 6
        for k in 2..=6 { click_scaffold(&mut s, [4, 67, 0], 5, 270.0, true); assert_eq!(scaf(&s, [3 + k, 67, 0]), Some((k.to_string(), "true".into())), "k {}", k); }
        // the seventh: placed at distance 7 (no survival check for scaffolding), then it falls at its first tick
        click_scaffold(&mut s, [4, 67, 0], 5, 270.0, true);
        assert_eq!(scaf(&s, [10, 67, 0]).map(|v| v.0), Some("7".into()));
        for _ in 0..3 { q(&mut s, r#"{"op":"tick"}"#); }
        assert!(scaf(&s, [10, 67, 0]).is_none(), "fell");
        // on air far from any scaffolding (getDistance 7): nothing placed
        click_scaffold(&mut s, [-3, 63, 3], 1, 0.0, false);
        assert_eq!(s.name_at([-3, 64, 3]), "scaffolding", "on stone: distance 0");
        cmd(&mut s, "setblock -3 64 3 minecraft:air");
        cmd(&mut s, "setblock -3 66 3 minecraft:glass");
        click_scaffold(&mut s, [-3, 66, 3], 0, 0.0, false);
        assert_eq!(s.name_at([-3, 65, 3]), "air", "under glass, nothing near: getDistance 7");
        // the column loses its base: the cells above break one after another (each tick 1 after its neighbour changed)
        cmd(&mut s, "setblock 3 64 0 minecraft:air");
        for _ in 0..40 { q(&mut s, r#"{"op":"tick"}"#); }
        for y in 65..=67 { assert!(scaf(&s, [3, y, 0]).is_none(), "y {} broke", y); }
        assert!((4..=9).all(|x| scaf(&s, [x, 67, 0]).is_none()), "the arm went with it");
    }
    /// BlockItem.canPlace -> canSurvive: a rail needs a sturdy top below, a flower soil, a carpet something below, a door a sturdy top, a crop farmland.
    #[test]
    fn blocks_that_cannot_survive_are_not_placed() {
        let mut s = world();
        assert_eq!(place_on_top(&mut s, "rail"), "rail");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        assert_eq!(place_on_top(&mut s, "dandelion"), "air", "stone is no soil");
        cmd(&mut s, "setblock 1 63 0 minecraft:grass_block");
        assert_eq!(place_on_top(&mut s, "dandelion"), "dandelion");
        assert_eq!(place_on_top(&mut s, "wheat_seeds"), "dandelion", "the cell is taken; farmland is needed");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        assert_eq!(place_on_top(&mut s, "wheat_seeds"), "air");
        cmd(&mut s, "setblock 1 63 0 minecraft:farmland");
        assert_eq!(place_on_top(&mut s, "wheat_seeds"), "wheat");
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        cmd(&mut s, "setblock 1 63 0 minecraft:oak_slab[type=bottom]");
        assert_eq!(place_on_top(&mut s, "oak_pressure_plate"), "air", "the top of a bottom slab is not a full face");
        cmd(&mut s, "setblock 1 63 0 minecraft:oak_slab[type=top]");
        assert_eq!(place_on_top(&mut s, "oak_pressure_plate"), "oak_pressure_plate");
        assert!(s.can_survive("oak_door", &[("half".into(), "lower".into())], [1, 64, 0]) && !s.can_survive("oak_door", &[("half".into(), "lower".into())], [1, 70, 0]));
    }
    /// StairBlock.getStairsShape, DoorBlock.getHinge and FenceGateBlock in_wall, read from the world around the new block.
    #[test]
    fn stairs_door_and_gate_states_read_the_neighbours() {
        let mut s = world();
        // east-facing stairs with a north-facing stair in front of it (east): an outer corner, left because that stair faces counter-clockwise (north)
        cmd(&mut s, "setblock 1 64 0 minecraft:oak_stairs[facing=north,half=bottom]");
        assert_eq!(s.stairs_shape([0, 64, 0], "east", "bottom"), "outer_left");
        assert_eq!(s.stairs_shape([0, 64, 0], "east", "top"), "straight");
        cmd(&mut s, "setblock 1 64 0 minecraft:oak_stairs[facing=south,half=bottom]");
        assert_eq!(s.stairs_shape([0, 64, 0], "east", "bottom"), "outer_right");
        // behind (west) a stair facing north: an inner corner
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        cmd(&mut s, "setblock -1 64 0 minecraft:oak_stairs[facing=north,half=bottom]");
        assert_eq!(s.stairs_shape([0, 64, 0], "east", "bottom"), "inner_left");
        // a door facing south (yaw 0): a full block on its left (east, counter-clockwise) keeps the hinge left, one on its right (west) moves it right
        assert_eq!(s.door_hinge([5, 64, 5], "south", [0.5, 0.5, 0.5]), "left");
        cmd(&mut s, "setblock 6 64 5 minecraft:stone");
        assert_eq!(s.door_hinge([5, 64, 5], "south", [0.5, 0.5, 0.5]), "left");
        cmd(&mut s, "setblock 6 64 5 minecraft:air");
        cmd(&mut s, "setblock 4 64 5 minecraft:stone");
        assert_eq!(s.door_hinge([5, 64, 5], "south", [0.5, 0.5, 0.5]), "right");
        // the hit point decides without neighbours: facing south, a hit on the west half (x < 0.5) gives the right hinge
        assert_eq!(s.door_hinge([9, 64, 9], "south", [0.2, 0.5, 0.5]), "right");
        assert_eq!(s.door_hinge([9, 64, 9], "south", [0.8, 0.5, 0.5]), "left");
    }
    /// A sneaking click on the top never pairs a chest (`type == SINGLE && !bl`), a click without sneaking pairs with the single chest beside it.
    #[test]
    fn sneaking_keeps_a_chest_single() {
        let mut s = world();
        cmd(&mut s, "setblock 3 64 0 minecraft:chest[facing=south,type=single]");
        let props = vec![("facing".to_string(), "south".to_string())];
        assert_eq!(s.chest_type([4, 64, 0], "chest", "up", true, &props).0, "single");
        assert_eq!(s.chest_type([4, 64, 0], "chest", "up", false, &props).0, "left");
    }
    /// Snow layers, candles, sea pickles and turtle eggs grow by one when the same item is placed on them (BlockState.canBeReplaced(context)); a
    /// snow layer only from its top.
    #[test]
    fn same_item_stacking() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:snow 8");
        cmd(&mut s, "give A minecraft:candle 8");
        cmd(&mut s, "setblock 1 64 0 minecraft:snow[layers=3]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
        assert_eq!(s.prop([1, 64, 0], "layers"), "4");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":5,"cx":1,"cy":0.2,"cz":0.5,"seq":2}"#);
        assert_eq!(s.prop([1, 64, 0], "layers"), "4", "a side click puts the snow beside it");
        assert_eq!(s.name_at([2, 64, 0]), "snow");
        q(&mut s, r#"{"op":"held","p":"A","slot":1}"#);
        cmd(&mut s, "setblock 1 65 0 minecraft:candle[candles=2]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":65,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":3}"#);
        assert_eq!(s.prop([1, 65, 0], "candles"), "3");
    }
    /// Waterlogging needs a water source (FluidState.getType() == WATER): flowing water is replaced instead.
    #[test]
    fn only_a_water_source_waterlogs() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:oak_stairs 4");
        cmd(&mut s, "setblock 1 64 0 minecraft:water[level=0]");
        cmd(&mut s, "setblock 2 64 0 minecraft:water[level=3]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":63,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
        assert_eq!(s.prop([1, 64, 0], "waterlogged"), "true");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":63,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":2}"#);
        assert_eq!(s.name_at([2, 64, 0]), "oak_stairs");
        assert_eq!(s.prop([2, 64, 0], "waterlogged"), "false");
    }
    /// handleUseItemOn: out of reach nothing at all is sent (not even the block updates); in reach both cells; above the build height the action bar
    /// says "build.tooHigh"; a refused placement on the top of the last row too.
    #[test]
    fn use_on_packets_follow_the_game() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:cobblestone 8");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":40,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
        assert!(names(&a).is_empty(), "{:?}", names(&a));
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":63,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":2}"#);
        assert_eq!(names(&a), ["block_change", "block_change"]);
        s.players[0].pos = [0.5, 316.0, 0.5];
        cmd(&mut s, "setblock 0 319 0 minecraft:stone");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":319,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":3}"#);
        let chat: Vec<J> = a.get("out").arr().iter().filter(|p| p.at(1).s() == "system_chat").map(|p| p.at(2).clone()).collect();
        assert_eq!((chat.len(), chat[0].get("translate").s(), chat[0].get("isActionBar").b()), (1, "build.tooHigh", true));
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":320,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":4}"#);
        assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "system_chat"));
        // a hit point more than 1.0000001 from the block's centre is refused outright
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":316,"z":0,"face":1,"cx":2.5,"cy":1,"cz":0.5,"seq":5}"#);
        assert!(names(&a).is_empty());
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
