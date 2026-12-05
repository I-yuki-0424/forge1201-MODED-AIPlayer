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
        if container_of(&self.name_at(c)).is_none() { return; }
        if let Some(Nbt::List(l)) = t.get("Items") {
            let d = self.d.clone();
            let new: Vec<(usize, Item)> = l.iter().filter_map(|e| Some((e.get("Slot")?.num() as usize, Item::from_nbt(e, &d)?))).collect();
            if let Some(v) = self.be(c) { for s in v.iter_mut() { *s = None; } for (k, it) in new { if let Some(s) = v.get_mut(k) { *s = Some(it); } } }
        }
        self.container_silent(c);
    }
    /// SummonCommand of `minecraft:item`: new ItemEntity(EntityType, Level) (its random's two draws), Entity.load of the command's tag
    /// (Motion, Rotation, Fire, Health, Age, PickupDelay absent: all 0), moveTo the position.
    pub(super) fn summon_item(&mut self, pos: [f64; 3], tag: &str) -> String {
        let d = self.d.clone();
        let Some(it) = parse_snbt(tag).and_then(|t| t.get("Item").and_then(|i| Item::from_nbt(i, &d))) else { return "Unable to summon entity".into() };
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, pos, [0.0; 3], 0);
        if let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) { e.hp = 0.0; e.fire = 0; e.yrot = 0.0; }
        self.keep(id, it);
        "Summoned new Item".into()
    }
    /// Block.dropResources(state, level, pos, blockEntity): the block's loot table with an empty tool, each stack through popResource.
    pub(super) fn drop_resources(&mut self, c: [i32; 3], st: u16) {
        for it in self.block_loot(c, st, Some(Item::new("air", 0)), None, None, None) { self.pop(c, it); }
    }
}
