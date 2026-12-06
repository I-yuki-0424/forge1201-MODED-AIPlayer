//! Block entity tags of /setblock and /fill, /data merge's setChanged, /summon of an item entity, and block drops through the loot tables
//! (unit DT7, docs/proposed/fabric-engine/unit-DT7.md).
use super::containers::container_of;
use super::items::{parse_snbt, Item, Nbt};
use super::Server;

/// The block state part of a block argument (`name[props]{nbt}`) and its tag.
pub fn split_spec(spec: &str) -> (&str, Option<&str>) {
    let cut = spec.find('{').filter(|&i| spec[..i].matches('[').count() == spec[..i].matches(']').count());
    match cut { Some(i) => (&spec[..i], Some(&spec[i..])), None => (spec, None) }
}

impl Server {
    /// BlockInput.place's `blockEntity.loadWithComponents(tag)`: a container's Items (no setChanged: the comparators read the live contents
    /// when the command's blockUpdated reaches them).
    pub(super) fn load_be_tag(&mut self, c: [i32; 3], tag: &str) {
        let Some(t) = parse_snbt(tag) else { return };
        if self.dt9_load(c, &t) { return; }                                        // campfires, jukeboxes, lecterns, brewing times (unit DT9)
        if container_of(&self.name_at(c)).is_none() { return; }
        if let Some(Nbt::List(l)) = t.get("Items") {
            let d = self.d.clone();
            let new: Vec<(usize, Item)> = l.iter().filter_map(|e| Some((e.get("Slot")?.num() as usize, Item::from_nbt(e, &d)?))).collect();
            if let Some(v) = self.be(c) { for s in v.iter_mut() { *s = None; } for (k, it) in new { if let Some(s) = v.get_mut(k) { *s = Some(it); } } }
        }
        // AbstractFurnaceBlockEntity.loadAdditional: BurnTime, CookTime, CookTimeTotal (absent: 0; a total of 0 never smelts)
        if matches!(self.name_at(c).as_str(), "furnace" | "blast_furnace" | "smoker") {
            let g = |k: &str| t.get(k).map_or(0, |x| x.num() as i32);
            let mut f = super::craft::Furn::default();
            f.lit = g("BurnTime"); f.cook = g("CookTime"); f.total = g("CookTimeTotal"); f.pin = true;
            self.furn.insert(c, f);
        }
        self.container_silent(c);
    }
    /// SummonCommand of `minecraft:item`: new ItemEntity(EntityType, Level) (its random's two draws), Entity.load of the command's tag
    /// (Motion, Rotation, Fire, Health, Age, PickupDelay absent: all 0), moveTo the position.
    pub(super) fn summon_item(&mut self, pos: [f64; 3], tag: &str) -> String {
        let d = self.d.clone();
        let t = parse_snbt(tag);
        let Some(it) = t.as_ref().and_then(|t| t.get("Item").and_then(|i| Item::from_nbt(i, &d))) else { return "Unable to summon entity".into() };
        let delay = t.as_ref().and_then(|t| t.get("PickupDelay")).map_or(0, |v| if let Nbt::Num(x) = v { *x as i32 } else { 0 });   // ItemEntity.readAdditionalSaveData (unit DT11)
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, pos, [0.0; 3], 0);
        if let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) { e.hp = 0.0; e.fire = 0; e.yrot = 0.0; e.delay = delay; }
        self.keep(id, it);
        "Summoned new Item".into()
    }
    /// Block.dropResources(state, level, pos, blockEntity): the block's loot table with an empty tool, each stack through popResource.
    pub(super) fn drop_resources(&mut self, c: [i32; 3], st: u16) {
        for it in self.block_loot(c, st, Some(Item::new("air", 0)), None, None, None) { self.pop(c, it); }
    }
}

impl Server {
    /// The dispenser's flint and steel on a block that can be lit (CampfireBlock / CandleBlock / CandleCakeBlock.canLight): LIT, setBlockAndUpdate.
    pub(super) fn light_block(&mut self, p: [i32; 3]) -> bool {
        let n = self.name_at(p);
        let campfire = n == "campfire" || n == "soul_campfire";
        let candle = n == "candle" || n.ends_with("_candle");
        let cake = n == "candle_cake" || n.ends_with("_candle_cake");
        if !(campfire || candle || cake) || self.prop_at(p, "lit") != "false" || self.prop_at(p, "waterlogged") == "true" { return false; }
        let Some(b) = self.s.blk(p[0], p[1], p[2]) else { return false };
        let mut kv = self.d.props_of_state(b);
        if let Some(e) = kv.iter_mut().find(|e| e.0 == "lit") { e.1 = "true".into(); }
        let Some(st) = self.d.state_of(&n, &kv) else { return false };
        crate::redstone::level_set(&mut self.s, p, st, 3)
    }
    /// BeehiveBlock.releaseBeesAndResetHoneyLevel's state part: HONEY_LEVEL 0 with flags 3 (the bees inside are mob code).
    fn reset_honey(&mut self, p: [i32; 3]) {
        let Some(b) = self.s.blk(p[0], p[1], p[2]) else { return };
        let n = self.name_at(p);
        let mut kv = self.d.props_of_state(b);
        if let Some(e) = kv.iter_mut().find(|e| e.0 == "honey_level") { e.1 = "0".into(); }
        if let Some(st) = self.d.state_of(&n, &kv) { crate::redstone::level_set(&mut self.s, p, st, 3); }
    }
    fn full_hive(&self, p: [i32; 3]) -> bool { matches!(self.name_at(p).as_str(), "beehive" | "bee_nest") && self.prop_at(p, "honey_level") == "5" }
    /// ShearsDispenseItemBehavior.tryShearBeehive: honey level 5: three honeycomb (BeehiveBlock.dropHoneycomb: one popResource), the level reset.
    pub(super) fn shear_hive(&mut self, p: [i32; 3]) -> bool {
        if !self.full_hive(p) { return false; }
        self.pop(p, Item::new("honeycomb", 3));
        self.reset_honey(p);
        true
    }
    /// SolidBucketItem.emptyContents from a dispenser: powder snow into an empty cell (flags 3).
    pub(super) fn place_powder_snow(&mut self, p: [i32; 3]) -> Option<&'static str> {
        if !self.name_at(p).ends_with("air") { return None; }
        let st = self.d.bid("powder_snow");
        crate::redstone::level_set(&mut self.s, p, st, 3);
        Some("bucket")
    }
    /// The GLASS_BOTTLE and HONEYCOMB behaviours of DispenseItemBehavior.bootStrap: a full beehive gives a honey bottle (its level reset),
    /// water a water bottle (DefaultDispenseItemBehavior.consumeWithRemainder); a waxable block in front is waxed (HoneycombItem.getWaxed,
    /// setBlockAndUpdate); otherwise both throw the item (DefaultDispenseItemBehavior.execute). True when the item was one of them.
    pub(super) fn dispense_dt7(&mut self, c: [i32; 3], f: [i32; 3], k: usize, it: &Item) -> bool {
        let front = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        match it.id.as_str() {
            "glass_bottle" => {
                let rem = if self.full_hive(front) { self.reset_honey(front); Some(Item::new("honey_bottle", 1)) }
                    else if crate::fluid::fluid_at(&mut self.s, front).map_or(false, |x| x.f == crate::fluid::Fl::Water) {
                        let d = self.d.clone();
                        parse_snbt(r#"{id:"minecraft:potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:water"}}}"#).and_then(|t| Item::from_nbt(&t, &d))
                    } else { None };
                match rem { Some(r) => self.consume_with_remainder(c, f, k, r), None => self.throw_one(c, f, k) }
                true
            }
            "honeycomb" => {
                match waxed(&self.name_at(front)) {
                    Some(w) => {
                        let Some(b) = self.s.blk(front[0], front[1], front[2]) else { return true };
                        let kv = self.d.props_of_state(b);
                        if let Some(st) = self.d.state_of(&w, &kv) { crate::redstone::level_set(&mut self.s, front, st, 3); }
                        self.take_one(c, k);
                    }
                    None => self.throw_one(c, f, k),
                }
                true
            }
            // CARVED_PUMPKIN: into an empty cell that completes a golem's base (CarvedPumpkinBlock.canSpawnGolem), setBlock flags 3 (its onPlace
            // builds the golem), BLOCK_PLACE; otherwise the armour behaviour as before
            "carved_pumpkin" => {
                use super::mob::golem;
                if !self.name_at(front).ends_with("air") { return false; }
                let snow = golem::Builder::start().aisle(&[" ", "#", "#"]).where_('#', golem::snow_block).build();
                if snow.find(&self.s, front).is_none() && golem::iron_golem_base().find(&self.s, front).is_none() { return false; }
                let st = self.d.bid("carved_pumpkin");
                crate::redstone::level_set(&mut self.s, front, st, 3);
                self.game_event(super::mob::boss::vibration::Ge::BlockPlace, [front[0] as f64 + 0.5, front[1] as f64 + 0.5, front[2] as f64 + 0.5], None, Some(st));
                self.take_one(c, k);
                true
            }
            _ => false,
        }
    }
    fn take_one(&mut self, c: [i32; 3], k: usize) { if let Some(v) = self.be(c) { if let Some(x) = v[k].as_mut() { x.n -= 1; if x.n == 0 { v[k] = None; } } } }
    fn throw_one(&mut self, c: [i32; 3], f: [i32; 3], k: usize) {
        let Some(one) = self.be(c).and_then(|v| v[k].as_ref().map(|x| x.with(1))) else { return };
        self.take_one(c, k);
        self.throw_from(c, f, one);
    }
    /// DefaultDispenseItemBehavior.consumeWithRemainder: the slot shrinks; empty -> the remainder takes the slot, else it goes into the first
    /// empty or matching slot (DispenserBlockEntity.insertItem), else it is thrown.
    fn consume_with_remainder(&mut self, c: [i32; 3], f: [i32; 3], k: usize, rem: Item) {
        let n = self.be(c).and_then(|v| v[k].as_ref().map(|x| x.n)).unwrap_or(0);
        if n <= 1 { if let Some(v) = self.be(c) { v[k] = Some(rem); } return; }
        self.take_one(c, k);
        let d = self.d.clone();
        let mut put = false;
        if let Some(v) = self.be(c) { if let Some(s) = v.iter_mut().find(|s| s.as_ref().map_or(true, |h| h.same(&rem) && h.n < rem.max(&d))) { match s { Some(h) => h.n += 1, None => *s = Some(rem.clone()) } put = true; } }
        if !put { self.throw_from(c, f, rem); }
    }
}
/// HoneycombItem.WAXABLES: the copper family's waxed counterpart.
fn waxed(n: &str) -> Option<String> {
    if n.starts_with("waxed_") { return None; }
    let copper = n.contains("copper") && !n.ends_with("copper_ore") && n != "raw_copper_block";
    if copper { Some(format!("waxed_{}", n)) } else { None }
}
/// BlockHitResult.getDirection from the hit point on cell `c`'s surface: the face whose plane the point lies on (Direction 3D data order).
pub fn hit_face(hp: [f64; 3], c: [i32; 3]) -> usize {
    let mut best = (f64::MAX, 2usize);
    for (k, faces) in [(0usize, [4usize, 5]), (1, [0, 1]), (2, [2, 3])] {
        let lo = (hp[k] - c[k] as f64).abs(); let hi = (hp[k] - c[k] as f64 - 1.0).abs();
        if lo < best.0 { best = (lo, faces[0]); }
        if hi < best.0 { best = (hi, faces[1]); }
    }
    best.1
}
