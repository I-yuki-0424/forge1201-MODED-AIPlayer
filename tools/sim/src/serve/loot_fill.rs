//! Unit W9: a generated container's loot (RandomizableContainer.unpackLootTable) as vanilla 1.21.1 fills it, on first access only:
//!   LootTable.fill(container, params(ORIGIN = the block's centre, CHEST), seed): the context's random is `new LegacyRandomSource(seed)` for a
//!     seed != 0 (LootContext.Builder.withOptionalRandomSeed), else the table's RandomSequence, else the level's random; getRandomItems
//!     (loot.rs, with createStackSplitter), getAvailableSlots (the empty slots, Util.shuffle), shuffleAndSplitItems (split stacks of more
//!     than one until the free slots are used, Mth.nextInt / nextBoolean, Util.shuffle), then each stack into the last free slot.
//!   The functions only chest tables use (loot.rs calls `func_more`): set_stew_effect, set_instrument, set_ominous_bottle_amplifier,
//!     set_name, set_enchantments; exploration_map marks the map and the server searches after the fill (loot_map.rs).
//!   Where: Server::be (opening, dispensing, the crafter's reads: RandomizableContainerBlockEntity.getItem / setItem / removeItem),
//!     drop_be (Containers.dropContents of a broken block), the hopper's container access, the comparator reading (a peek: the stacks the
//!     fill would give, the table kept until the next access). Only the generator's tags (Gen.bes) are unpacked: containers of the region
//!     files a level opened with keep the server's earlier behaviour (worlds with saved regions behave as before).
use super::items::{Item, Slot};
use super::loot::{self, Ctx};
use super::Server;
use crate::jrand::JRandom;
use crate::json::J;
use crate::nbt::N;
use crate::rsupport::{Rand, Xoro};

/// A loot context's random with nextBoolean (LegacyRandomSource or a RandomSequence's Xoroshiro).
pub trait FillRand: Rand { fn next_boolean(&mut self) -> bool; }
impl FillRand for JRandom { fn next_boolean(&mut self) -> bool { self.next_bool() } }
impl FillRand for Xoro { fn next_boolean(&mut self) -> bool { self.next_bool() } }

/// Mth.nextInt(random, a, b).
fn next_int(r: &mut dyn FillRand, a: i32, b: i32) -> i32 { if a >= b { a } else { r.next_int_b(b - a + 1) + a } }
/// Util.shuffle.
fn shuffle<T>(v: &mut [T], r: &mut dyn FillRand) { let n = v.len(); for j in (2..=n).rev() { let k = r.next_int_b(j as i32) as usize; v.swap(j - 1, k); } }

/// LootTable.fill on `slots` with the context's random `r` (the stacks of getRandomItems drawn on the same random first).
pub fn fill<R: FillRand>(table: &str, x: &Ctx, slots: &mut [Slot], r: &mut R) {
    let mut list: Vec<Item> = loot::roll_with(table, x, &mut *r);
    // getAvailableSlots
    let mut free: Vec<usize> = (0..slots.len()).filter(|&i| slots[i].is_none()).collect();
    shuffle(&mut free, &mut *r);
    // shuffleAndSplitItems
    let mut many: Vec<Item> = vec![];
    list.retain(|it| { if it.n == 0 { false } else if it.n > 1 { many.push(it.clone()); false } else { true } });
    while free.len() as i64 - list.len() as i64 - many.len() as i64 > 0 && !many.is_empty() {
        let i = next_int(&mut *r, 0, many.len() as i32 - 1) as usize;
        let mut a = many.remove(i);
        let j = next_int(&mut *r, 1, a.n as i32 / 2);
        let b = a.split(j as u32);
        if a.n > 1 && r.next_boolean() { many.push(a); } else { list.push(a); }
        if b.n > 1 && r.next_boolean() { many.push(b); } else { list.push(b); }
    }
    list.extend(many);
    shuffle(&mut list, &mut *r);
    for it in list {
        let Some(k) = free.pop() else { return };   // "Tried to over-fill a container"
        if let Some(s) = slots.get_mut(k) { *s = if it.n == 0 { None } else { Some(it) }; }
    }
}

/// The functions of the chest tables loot.rs does not run itself (LootItemConditionalFunction.run after its conditions held).
pub fn func_more(f: &J, it: &mut Item, x: &Ctx, r: &mut dyn Rand) {
    let num_i = |j: &J, r: &mut dyn Rand| loot::num_int(j, r);
    match f.get("function").s().trim_start_matches("minecraft:") {
        // SetStewEffectFunction: Util.getRandom(effects), its duration (x 20 unless instantaneous) added to the stew's effects
        "set_stew_effect" => if it.id == "suspicious_stew" && !f.get("effects").arr().is_empty() {
            let v = f.get("effects").arr();
            let e = &v[r.next_int_b(v.len() as i32) as usize];
            let id = e.get("type").s();
            let mut d = num_i(e.get("duration"), r);
            if !matches!(id.trim_start_matches("minecraft:"), "instant_health" | "instant_damage" | "saturation") { d *= 20; }
            let one = if d == 160 { format!("{{id:\"{}\"}}", ns(id)) } else { format!("{{id:\"{}\",duration:{}}}", ns(id), d) };
            let mut list: Vec<String> = it.c.extra.iter().find(|e| e.0 == "suspicious_stew_effects").map_or(vec![], |e| { let s = e.1.trim(); let s = &s[1..s.len().saturating_sub(1).max(1)]; if s.is_empty() { vec![] } else { vec![s.to_string()] } });
            list.push(one);
            put_extra(it, "suspicious_stew_effects", format!("[{}]", list.join(",")));
        },
        // SetInstrumentFunction: Registry.getRandomElementOf(tag): Util.getRandomSafe over the tag's members
        "set_instrument" => {
            let tag = f.get("options").s().trim_start_matches('#').trim_start_matches("minecraft:");
            let members: &[&str] = match tag { "regular_goat_horns" => &["ponder_goat_horn", "sing_goat_horn", "seek_goat_horn", "feel_goat_horn"],
                "screaming_goat_horns" => &["admire_goat_horn", "call_goat_horn", "yearn_goat_horn", "dream_goat_horn"],
                _ => &["ponder_goat_horn", "sing_goat_horn", "seek_goat_horn", "feel_goat_horn", "admire_goat_horn", "call_goat_horn", "yearn_goat_horn", "dream_goat_horn"] };
            let k = r.next_int_b(members.len() as i32) as usize;
            put_extra(it, "instrument", format!("\"minecraft:{}\"", members[k]));
        }
        // SetOminousBottleAmplifierFunction: Mth.clamp(amplifier, 0, 4) (0 is the ominous bottle's default: no patch)
        "set_ominous_bottle_amplifier" => {
            let a = num_i(f.get("amplifier"), r).clamp(0, 4);
            it.c.extra.retain(|e| e.0 != "ominous_bottle_amplifier");
            if !(it.id == "ominous_bottle" && a == 0) { put_extra(it, "ominous_bottle_amplifier", a.to_string()); }
        }
        // SetNameFunction (no entity to resolve against): custom_name or item_name
        "set_name" => {
            let n = f.get("name");
            let txt = n.dump();
            if f.get("target").s() == "item_name" { put_extra(it, "item_name", snbt_str(&txt)); } else { it.c.name = Some(txt); }
        }
        // SetEnchantmentsFunction: each level from its provider; a book becomes an enchanted book; add or set (a level <= 0 removes)
        "set_enchantments" => {
            let lv: Vec<(String, i32)> = f.get("enchantments").obj().iter().map(|(k, v)| (k.trim_start_matches("minecraft:").to_string(), num_i(v, r))).collect();
            if it.id == "book" { it.id = "enchanted_book".into(); }
            let add = f.get("add").b();
            let v = if it.id == "enchanted_book" { &mut it.c.stored } else { &mut it.c.ench };
            for (k, l) in lv {
                let cur = v.iter().find(|e| e.0 == k).map_or(0, |e| e.1);
                let l = if add { cur + l } else { l.max(0) };
                if l <= 0 { v.retain(|e| e.0 != k); } else if let Some(e) = v.iter_mut().find(|e| e.0 == k) { e.1 = l; } else { v.push((k, l)); }
            }
        }
        // ExplorationMapFunction: the empty map marked, the search made after the fill (loot_map.rs)
        "exploration_map" => { let _ = x; super::loot_map::mark(f, it); }
        _ => {}
    }
}
fn ns(id: &str) -> String { if id.contains(':') { id.to_string() } else { format!("minecraft:{}", id) } }
/// A string as SNBT writes it (StringTag.quoteAndEscape: single quotes when the text holds a double quote).
fn snbt_str(s: &str) -> String {
    let q = if s.contains('"') { '\'' } else { '"' };
    let mut o = String::new(); o.push(q);
    for ch in s.chars() { if ch == q || ch == '\\' { o.push('\\'); } o.push(ch); }
    o.push(q); o
}
fn put_extra(it: &mut Item, k: &str, v: String) { it.c.extra.retain(|e| e.0 != k); it.c.extra.push((k.to_string(), v)); it.c.extra.sort(); }

/// A container block's size by its block name, else by its block entity id (the cell may already hold another block).
fn size_of(name: &str, id: &str) -> usize {
    if let Some((_, n)) = super::containers::container_of(name) { return n; }
    match id.trim_start_matches("minecraft:") { "dispenser" | "dropper" => 9, "hopper" => 5, _ => 27 }
}
fn at(t: &N) -> Option<[i32; 3]> { Some([t.get("x")?.int() as i32, t.get("y")?.int() as i32, t.get("z")?.int() as i32]) }

impl Server {
    /// The generator's LootTable and LootTableSeed at `p` while not yet unpacked (a map lookup and the chunk's few generated tags).
    pub fn loot_pending(&self, p: [i32; 3]) -> Option<(String, i64, String)> {
        let g = self.wgen.as_ref()?;
        let t = g.bes.get(&(p[0] >> 4, p[2] >> 4))?.iter().find(|t| at(t) == Some(p) && t.get("LootTable").is_some())?;
        Some((t.get("LootTable")?.str().to_string(), t.get("LootTableSeed").map_or(0, |v| v.int()), t.get("id").map_or(String::new(), |v| v.str().to_string())))
    }
    /// RandomizableContainer.unpackLootTable(null): the table taken off the tag (setLootTable(null)), LootTable.fill into the Items.
    pub fn unpack_loot(&mut self, p: [i32; 3]) {
        if self.wgen.is_none() { return; }
        let Some((table, seed, id)) = self.loot_pending(p) else { return };
        if let Some(t) = self.wgen.as_mut().and_then(|g| g.bes.get_mut(&(p[0] >> 4, p[2] >> 4))).and_then(|v| v.iter_mut().find(|t| at(t) == Some(p) && t.get("LootTable").is_some())) {
            t.remove("LootTable"); t.remove("LootTableSeed");
        }
        let n = size_of(&self.name_at(p), &id);
        if !self.bes.contains_key(&p) { crate::redstone::register_ticker(&mut self.s, p); }
        let mut slots = self.bes.remove(&p).unwrap_or_default();
        if slots.len() != n { slots = vec![None; n]; }
        let d = self.d.clone();
        let mut x = Ctx::new(&d);
        x.origin = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
        if seed != 0 { fill(&table, &x, &mut slots, &mut JRandom::new(seed)); } else {
            let seq = loot::loot().tables.get(table.trim_start_matches("minecraft:")).map_or(String::new(), |t| t.get("random_sequence").s().to_string());
            if seq.is_empty() { let mut lv = std::mem::replace(&mut self.s.rt.random, JRandom::new(0)); fill(&table, &x, &mut slots, &mut lv); self.s.rt.random = lv; }
            else { let r = self.saved.seqs.get(&seq); fill(&table, &x, &mut slots, r); }
        }
        if let Some(g) = self.wgen.as_mut() { g.w9_maps(&mut slots, x.origin); }
        self.bes.insert(p, slots);
        self.be_dirty = true;
    }
    /// The Items a comparator reads at `p` while the loot is still packed (the fill of a seeded table, which draws on nothing else).
    pub fn loot_peek(&self, p: [i32; 3]) -> Option<Vec<Slot>> {
        let (table, seed, id) = self.loot_pending(p)?;
        if seed == 0 { return None; }
        let mut slots = vec![None; size_of(&self.name_at(p), &id)];
        let x = { let mut x = Ctx::new(&self.d); x.origin = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5]; x };
        fill(&table, &x, &mut slots, &mut JRandom::new(seed));
        super::loot_map::strip(&mut slots);
        Some(slots)
    }
}

#[cfg(test)]
#[path = "loot_fill_tests.rs"]
mod wg9_tests;
