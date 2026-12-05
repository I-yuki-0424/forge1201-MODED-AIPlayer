//! Loot tables as vanilla 1.21.1 runs them (net.minecraft.world.level.storage.loot), read from the game's own tables (data/loot-1.21.1.json,
//! tools/sim/gen_loot.py: every block and entity table verbatim from the server jar, the tags they name, Blocks' dropsLike):
//!   LootTable.getRandomItems: the context's random is the table's RandomSequence (RandomSequences.get: Xoroshiro from the world seed, the salt
//!     and the MD5 of the table id; LootContext.Builder.create), the level random only for a table without one; createStackSplitter.
//!   LootPool.addRandomItems: the pool's conditions, rolls.getInt + floor(bonusRolls.getFloat * luck), addRandomItem (expand every entry,
//!     weights max(floor(weight + quality * luck), 0); one entry: no draw; else nextInt(total)); the pool's functions after the entry's.
//!   Entries: item, loot_table (NestedLootTable: the other table on the same context), alternatives / sequence / group (CompositeEntryBase
//!     with their compose rules), tag (expand: one entry per item; else every item), empty, dynamic (the decorated pot's sherds: nothing here).
//!   Functions (each with its own conditions, tested when it runs): set_count, apply_bonus (binomial_with_bonus_count, ore_drops,
//!     uniform_bonus_count), explosion_decay, limit_count, enchanted_count_increase, furnace_smelt, set_damage, copy_components /
//!     copy_name (custom_name, container from the block entity), copy_state, set_potion.
//!   Conditions: survives_explosion, match_tool (ItemPredicate: items / tags, count, the minecraft:enchantments sub-predicate), table_bonus,
//!     random_chance, random_chance_with_enchanted_bonus, killed_by_player, block_state_property, inverted, any_of, all_of,
//!     entity_properties (type and tags, flags.is_on_fire, equipment.mainhand), damage_source_properties (source entity type, the
//!     is_lightning tag), location_check (a block predicate at an offset).
//! enchant_randomly / enchant_with_levels: mob/enchant.rs (unit U9).
//! Not modelled: set_components (no table of blocks or entities uses it), luck (players' luck attribute is 0), type_specific entity predicates (slime size, raider captain: false).
use super::items::Item;
use super::Server;
use crate::data::Data;
use crate::json::{self, J};
use crate::rsupport::{self, Rand, Xoro};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The game's loot data (data/loot-1.21.1.json).
pub struct Loot { pub tables: HashMap<String, J>, pub tags: HashMap<String, Vec<String>>, pub structures: J, pub drops_like: HashMap<String, String> }
const RAW: &str = include_str!("../../data/loot-1.21.1.json");
const BARTER: &str = include_str!("../../data/piglin_bartering-1.21.1.json");
static LOOT: OnceLock<Loot> = OnceLock::new();
pub fn loot() -> &'static Loot {
    LOOT.get_or_init(|| {
        let j = json::parse(RAW).unwrap_or(J::Null);
        let mut tables: HashMap<String, J> = j.get("tables").obj().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        // gameplay/piglin_bartering (data/piglin_bartering-1.21.1.json, from the server jar; unit U5)
        tables.insert("gameplay/piglin_bartering".into(), json::parse(BARTER).unwrap_or(J::Null));
        let tags = j.get("tags").obj().iter().map(|(k, v)| (k.clone(), v.arr().iter().map(|x| x.s().to_string()).collect())).collect();
        let drops_like = j.get("drops_like").obj().iter().map(|(k, v)| (k.clone(), v.s().to_string())).collect();
        Loot { tables, tags, structures: j.get("structures").clone(), drops_like }
    })
}
fn bare(s: &str) -> &str { s.trim_start_matches("minecraft:") }

/// RandomSequences (the saved data `random_sequences`): per sequence id a Xoroshiro stream made on first use from the world seed (unless
/// include_world_seed is off) xor the salt, and the id (unless include_sequence_id is off).
#[derive(Default, Clone, Debug)]
pub struct Seqs { pub world_seed: i64, pub salt: i32, pub no_world_seed: bool, pub no_sequence_id: bool, pub map: HashMap<String, Xoro> }
impl Seqs {
    pub fn new(world_seed: i64) -> Seqs { Seqs { world_seed, ..Seqs::default() } }
    /// RandomSequences.get (createSequence on first use).
    pub fn get(&mut self, id: &str) -> &mut Xoro {
        let l = (if self.no_world_seed { 0 } else { self.world_seed }) ^ self.salt as i64;
        let with_id = !self.no_sequence_id;
        self.map.entry(id.to_string()).or_insert_with(|| rsupport::sequence(l, if with_id { Some(id) } else { None }))
    }
    /// RandomSequences.load: salt, the two flags (default true), the saved streams ("source": [seedLo, seedHi]).
    pub fn load(world_seed: i64, root: &crate::nbt::N) -> Seqs {
        use crate::nbt::N;
        let t = root.get("data").unwrap_or(root);
        let flag = |k: &str| t.get(k).map_or(true, |v| v.int() != 0);
        let mut s = Seqs { world_seed, salt: t.get("salt").map_or(0, |v| v.int() as i32), no_world_seed: !flag("include_world_seed"), no_sequence_id: !flag("include_sequence_id"), map: HashMap::new() };
        if let Some(N::Comp(v)) = t.get("sequences") {
            for (k, e) in v {
                let src = e.get("source");
                let p: Vec<i64> = match src { Some(N::Longs(l)) => l.clone(), Some(N::List(l)) => l.iter().map(|x| x.int()).collect(), _ => vec![] };
                if p.len() == 2 { s.map.insert(k.clone(), Xoro::from_parts(p[0], p[1])); }
            }
        }
        s
    }
}

/// An entity as the loot predicates read it: its type, whether it burns, its main hand.
#[derive(Clone, Debug, Default)]
pub struct EntInfo { pub ty: String, pub on_fire: bool, pub mainhand: Option<Item> }
/// LootParams: what the tables may read. `tool` None = no TOOL parameter; an explosion passes the empty stack (air).
pub struct Ctx<'a> {
    pub d: &'a Data, pub luck: f32,
    pub origin: [f64; 3], pub state: Option<u16>, pub tool: Option<Item>, pub explosion_radius: Option<f32>,
    pub this: Option<EntInfo>, pub attacker: Option<EntInfo>, pub direct: Option<EntInfo>, pub last_player: bool, pub damage: Option<&'a str>,
    /// BLOCK_ENTITY: its Items (slot, stack) and custom name, when the block has one.
    pub be: Option<(Vec<(u8, Item)>, Option<String>)>,
    /// The level's block states (location_check).
    pub world: Option<&'a dyn Fn([i32; 3]) -> Option<u16>>,
}
impl<'a> Ctx<'a> {
    pub fn new(d: &'a Data) -> Ctx<'a> { Ctx { d, luck: 0.0, origin: [0.0; 3], state: None, tool: None, explosion_radius: None, this: None, attacker: None, direct: None, last_player: false, damage: None, be: None, world: None } }
}

/// A stack in the making: the item and its count as ItemStack keeps it (getCount is 0 once the count is not positive).
struct St { it: Item, n: i32 }
impl St { fn count(&self) -> i32 { self.n.max(0) } }

/// NumberProvider.getInt / getFloat: a constant (a bare number or {type: constant}), uniform, binomial.
fn num_f(j: &J, r: &mut dyn Rand) -> f32 {
    match j { J::Num(n) => *n as f32, J::Obj(_) => match bare(j.get("type").s()) {
        "uniform" => { let a = num_f(j.get("min"), r); let b = num_f(j.get("max"), r); if a >= b { a } else { r.next_float() * (b - a) + a } }
        "binomial" => num_i(j, r) as f32,
        _ => j.get("value").f() as f32,
    }, _ => 0.0 }
}
/// NumberProvider.getInt (for loot_fill.rs).
pub fn num_int(j: &J, r: &mut dyn Rand) -> i32 { num_i(j, r) }
fn num_i(j: &J, r: &mut dyn Rand) -> i32 {
    match j { J::Obj(_) => match bare(j.get("type").s()) {
        "uniform" => { let a = num_i(j.get("min"), r); let b = num_i(j.get("max"), r); if a >= b { a } else { r.next_int_b(b - a + 1) + a } }
        "binomial" => { let n = num_i(j.get("n"), r); let p = num_f(j.get("p"), r); let mut k = 0; for _ in 0..n { if r.next_float() < p { k += 1; } } k }
        _ => (num_f(j, r)).round() as i32,
    }, _ => num_f(j, r).round() as i32 }
}
/// MinMaxBounds.Ints.matches (a bare int is exact).
fn ints_match(j: &J, v: i32) -> bool {
    match j { J::Num(n) => v == *n as i32, J::Obj(_) => (j.get("min").is_null() || v >= j.get("min").i() as i32) && (j.get("max").is_null() || v <= j.get("max").i() as i32), _ => true }
}
/// A HolderSet in its codec form (an id, a #tag, a list of ids) holds `id`.
fn holds(set: &J, kind: &str, id: &str) -> bool {
    match set {
        J::Str(s) => if let Some(t) = s.strip_prefix('#') { loot().tags.get(&format!("{}/{}", kind, bare(t))).map_or(false, |v| v.iter().any(|x| x == id)) } else { bare(s) == id },
        J::Arr(v) => v.iter().any(|x| holds(x, kind, id)),
        _ => false,
    }
}
fn ench_level(it: Option<&Item>, e: &str) -> i32 { it.map_or(0, |i| i.level(bare(e))) }
/// EnchantmentPredicate.containedIn over the stack's enchantments.
fn ench_pred(p: &J, it: &Item) -> bool {
    let lv = p.get("levels");
    if !p.get("enchantments").is_null() {
        return it.c.ench.iter().any(|(e, l)| *l > 0 && holds(p.get("enchantments"), "enchantment", bare(e)) && (lv.is_null() || ints_match(lv, *l)));
    }
    if lv.is_null() { !it.c.ench.is_empty() } else { it.c.ench.iter().any(|e| ints_match(lv, e.1)) }
}
/// ItemPredicate.test: items, count, the sub-predicates the tables use (minecraft:enchantments: every predicate holds).
fn item_pred(p: &J, it: &Item, n: i32) -> bool {
    if !p.get("items").is_null() && !holds(p.get("items"), "item", &it.id) { return false; }
    if !p.get("count").is_null() && !ints_match(p.get("count"), n) { return false; }
    let e = p.get("predicates").get("minecraft:enchantments");
    if !e.is_null() && !e.arr().iter().all(|q| ench_pred(q, it)) { return false; }
    true
}
/// EntityPredicate.matches for the fields the tables use.
fn ent_pred(p: &J, e: Option<&EntInfo>) -> bool {
    let Some(e) = e else { return false };
    if !p.get("type").is_null() && !holds(p.get("type"), "entity_type", &e.ty) { return false; }
    if p.get("flags").get("is_on_fire").b() && !e.on_fire { return false; }
    let mh = p.get("equipment").get("mainhand");
    if !mh.is_null() { let empty = Item::new("air", 0); let it = e.mainhand.as_ref().unwrap_or(&empty); if !item_pred(mh, it, it.n as i32) { return false; } }
    let ts = p.get("type_specific");
    if !ts.is_null() {
        // the slime predicate (SlimePredicate: the size) for the slime being looted (mob/loot.rs sets it); the others are false
        if bare(ts.get("type").s()) != "slime" || !matches!(e.ty.as_str(), "slime" | "magma_cube") { return false; }
        let Some(n) = SLIME_SIZE.with(|c| c.get()) else { return false };
        return ts.get("size").is_null() || ints_match(ts.get("size"), n);
    }
    true
}
thread_local!(/** The looted slime's size for ent_pred's slime predicate. */ pub static SLIME_SIZE: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) });
/// StatePropertiesPredicate.matches: exact values, or a {min, max} range of int values.
fn props_match(p: &J, d: &Data, s: u16) -> bool {
    let props = d.props_of_state(s);
    p.obj().iter().all(|(k, v)| {
        let Some(have) = props.iter().find(|x| &x.0 == k).map(|x| x.1.clone()) else { return false };
        match v {
            J::Str(x) => *x == have,
            J::Obj(_) => { let h = have.parse::<i64>(); match h { Ok(h) => (v.get("min").is_null() || h >= v.get("min").s().parse::<i64>().unwrap_or(i64::MIN)) && (v.get("max").is_null() || h <= v.get("max").s().parse::<i64>().unwrap_or(i64::MAX)), Err(_) => false } }
            _ => false,
        }
    })
}
/// LootItemCondition.test.
fn cond(c: &J, x: &Ctx, r: &mut dyn Rand) -> bool {
    match bare(c.get("condition").s()) {
        "survives_explosion" => match x.explosion_radius { Some(f) => r.next_float() <= 1.0 / f, None => true },
        "match_tool" => match &x.tool { Some(t) => item_pred(c.get("predicate"), t, t.n as i32), None => false },
        "table_bonus" => {
            let i = ench_level(x.tool.as_ref(), c.get("enchantment").s()) as usize;
            let v = c.get("chances").arr();
            if v.is_empty() { return false; }
            let f = v[i.min(v.len() - 1)].f() as f32;
            r.next_float() < f
        }
        "random_chance" => { let f = num_f(c.get("chance"), r); r.next_float() < f }
        "random_chance_with_enchanted_bonus" => {
            let i = ench_level(x.attacker.as_ref().and_then(|a| a.mainhand.as_ref()), c.get("enchantment").s());
            let f = if i > 0 { level_based(c.get("enchanted_chance"), i) } else { c.get("unenchanted_chance").f() as f32 };
            r.next_float() < f
        }
        "killed_by_player" => x.last_player,
        "block_state_property" => match x.state { Some(s) => x.d.block(s).name == bare(c.get("block").s()) && props_match(c.get("properties"), x.d, s), None => false },
        "inverted" => !cond(c.get("term"), x, r),
        "any_of" => c.get("terms").arr().iter().any(|t| cond(t, x, r)),
        "all_of" => c.get("terms").arr().iter().all(|t| cond(t, x, r)),
        "entity_properties" => {
            let e = match c.get("entity").s() { "this" => x.this.as_ref(), "attacker" => x.attacker.as_ref(), "direct_attacker" => x.direct.as_ref(), _ => None };
            ent_pred(c.get("predicate"), e)
        }
        "damage_source_properties" => {
            let p = c.get("predicate");
            let Some(ty) = x.damage else { return false };
            if p.get("tags").arr().iter().any(|t| { let want = t.get("expected").b(); let is = bare(t.get("id").s()) == "is_lightning" && ty == "lightning_bolt"; is != want }) { return false; }
            p.get("source_entity").is_null() || ent_pred(p.get("source_entity"), x.attacker.as_ref())
        }
        "location_check" => {
            let at = [x.origin[0].floor() as i32 + c.get("offsetX").i() as i32, x.origin[1].floor() as i32 + c.get("offsetY").i() as i32, x.origin[2].floor() as i32 + c.get("offsetZ").i() as i32];
            let b = c.get("predicate").get("block");
            if b.is_null() { return true; }
            let Some(s) = x.world.and_then(|w| w(at)) else { return false };
            (b.get("blocks").is_null() || holds(b.get("blocks"), "block", &x.d.block(s).name)) && props_match(b.get("state"), x.d, s)
        }
        _ => true,
    }
}
/// LevelBasedValue.calculate: a constant, linear (base + per_level_above_first * (level - 1)).
fn level_based(j: &J, i: i32) -> f32 {
    match j { J::Num(n) => *n as f32, _ => match bare(j.get("type").s()) { "linear" => j.get("base").f() as f32 + j.get("per_level_above_first").f() as f32 * (i - 1) as f32, _ => j.get("value").f() as f32 } }
}
fn conds(v: &J, x: &Ctx, r: &mut dyn Rand) -> bool { v.arr().iter().all(|c| cond(c, x, r)) }

/// LootItemConditionalFunction.apply: the function's conditions, then run.
fn func(f: &J, mut s: St, x: &Ctx, r: &mut dyn Rand) -> St {
    if !conds(f.get("conditions"), x, r) { return s; }
    match bare(f.get("function").s()) {
        "set_count" => { let base = if f.get("add").b() { s.count() } else { 0 }; s.n = base + num_i(f.get("count"), r); }
        "apply_bonus" => {
            let i = ench_level(x.tool.as_ref(), f.get("enchantment").s());
            let n = s.count();
            let p = f.get("parameters");
            s.n = match bare(f.get("formula").s()) {
                "binomial_with_bonus_count" => { let (extra, prob) = (p.get("extra").i() as i32, p.get("probability").f() as f32); let mut k = n; for _ in 0..i + extra { if r.next_float() < prob { k += 1; } } k }
                "ore_drops" => if i > 0 { let k = (r.next_int_b(i + 2) - 1).max(0); n * (k + 1) } else { n },
                _ => n + r.next_int_b(p.get("bonusMultiplier").i() as i32 * i + 1),
            };
        }
        "explosion_decay" => if let Some(rad) = x.explosion_radius { let f = 1.0 / rad; let n = s.count(); let mut k = 0; for _ in 0..n { if r.next_float() <= f { k += 1; } } s.n = k; },
        "limit_count" => {
            let l = f.get("limit");
            let n = s.count();
            let lo = if l.get("min").is_null() { None } else { Some(num_i(l.get("min"), r)) };
            let hi = if l.get("max").is_null() { None } else { Some(num_i(l.get("max"), r)) };
            s.n = match (lo, hi) { (Some(a), Some(b)) => n.max(a).min(b), (Some(a), None) => n.max(a), (None, Some(b)) => n.min(b), _ => n };
        }
        "enchanted_count_increase" => {
            if let Some(a) = &x.attacker {
                let i = ench_level(a.mainhand.as_ref(), f.get("enchantment").s());
                if i != 0 {
                    let v = i as f32 * num_f(f.get("count"), r);
                    s.n = s.count() + v.round() as i32;
                    let lim = f.get("limit").i() as i32;
                    if lim > 0 { s.n = s.count().min(lim); }
                }
            }
        }
        "furnace_smelt" => if s.count() > 0 { if let Some(o) = super::craft::smelting(&s.it.id) { s.it = Item::new(&o, 1); } },
        "set_damage" => {
            let max = x.d.max_damage(&s.it.id) as i32;
            if max > 0 {
                let add = if f.get("add").b() { 1.0 - s.it.c.damage as f32 / max as f32 } else { 0.0 };
                let g = 1.0 - (num_f(f.get("damage"), r) + add).clamp(0.0, 1.0);
                s.it.c.damage = ((g * max as f32).floor() as i32).max(0) as u32;
            }
        }
        "copy_name" => if let Some((_, Some(n))) = &x.be { s.it.c.name = Some(n.clone()); },
        "copy_components" => if let Some((items, name)) = &x.be {
            for c in f.get("include").arr() {
                match bare(c.s()) { "custom_name" => if name.is_some() { s.it.c.name = name.clone(); }, "container" => s.it.c.container = items.clone(), _ => {} }
            }
        },
        "copy_state" => if let Some(st) = x.state {
            let props = x.d.props_of_state(st);
            let v: Vec<String> = f.get("properties").arr().iter().filter_map(|k| props.iter().find(|p| p.0 == k.s()).map(|p| format!("{}:\"{}\"", p.0, p.1))).collect();
            if !v.is_empty() { s.it.c.extra.retain(|e| e.0 != "block_state"); s.it.c.extra.push(("block_state".into(), format!("{{{}}}", v.join(",")))); s.it.c.extra.sort(); }
        },
        "set_potion" => { s.it.c.extra.retain(|e| e.0 != "potion_contents"); s.it.c.extra.push(("potion_contents".into(), format!("{{potion:\"{}\"}}", f.get("id").s()))); s.it.c.extra.sort(); }
        // EnchantRandomlyFunction and EnchantWithLevelsFunction (mob/enchant.rs)
        "enchant_randomly" => { let o = super::mob::enchant::options_of(f.get("options")); let only = f.get("only_compatible").is_null() || f.get("only_compatible").b(); super::mob::enchant::enchant_randomly(&mut s.it, &o, only, r); }
        "enchant_with_levels" => {
            let lv = num_i(f.get("levels"), r);
            let o = super::mob::enchant::options_of(f.get("options"));
            let pool: Vec<&str> = if o.is_empty() { super::mob::enchant_data::ALL.iter().map(|d| d.name).collect() } else { o };
            super::mob::enchant::enchant_item(r, &mut s.it, lv, &pool);
        }
        _ => super::loot_fill::func_more(f, &mut s.it, x, r),   // the chest tables' functions (unit W9); set_components: not modelled
    }
    s
}
fn funcs(v: &J, mut s: St, x: &Ctx, r: &mut dyn Rand) -> St { for f in v.arr() { s = func(f, s, x, r); } s }

/// One expanded entry (LootPoolEntry): the singleton container and, for an expanded tag, the item it stands for.
struct Leaf<'j> { e: &'j J, item: Option<String> }
/// LootPoolEntryContainer.expand: whether it ran; the leaves it gave.
fn expand<'j>(e: &'j J, x: &Ctx, r: &mut dyn Rand, out: &mut Vec<Leaf<'j>>) -> bool {
    let ty = bare(e.get("type").s());
    if !conds(e.get("conditions"), x, r) { return false; }
    match ty {
        "alternatives" => { for c in e.get("children").arr() { if expand(c, x, r, out) { return true; } } false }
        "sequence" => { for c in e.get("children").arr() { if !expand(c, x, r, out) { return false; } } true }
        "group" => { for c in e.get("children").arr() { expand(c, x, r, out); } true }
        "tag" if e.get("expand").b() => {
            for it in loot().tags.get(&format!("item/{}", bare(e.get("name").s()))).map_or(&[][..], |v| &v[..]) { out.push(Leaf { e, item: Some(it.clone()) }); }
            true
        }
        _ => { out.push(Leaf { e, item: None }); true }
    }
}
/// LootPoolEntry.createItemStack of a leaf, through the entry's functions then `k` (the pool's and the table's functions, the splitter).
fn create(l: &Leaf, x: &Ctx, r: &mut dyn Rand, depth: u32, k: &mut dyn FnMut(St, &Ctx, &mut dyn Rand)) {
    let e = l.e;
    let emit = |it: &str, k: &mut dyn FnMut(St, &Ctx, &mut dyn Rand), r: &mut dyn Rand| { let s = funcs(e.get("functions"), St { it: Item::new(it, 1), n: 1 }, x, r); k(s, x, r); };
    match bare(e.get("type").s()) {
        "item" => emit(bare(e.get("name").s()), k, r),
        "tag" => match &l.item {
            Some(it) => emit(it, k, r),
            None => for it in loot().tags.get(&format!("item/{}", bare(e.get("name").s()))).cloned().unwrap_or_default() { emit(&it, k, r); },
        },
        "loot_table" => {
            // NestedLootTable: the other table's pools on this context (its own random sequence is not used), then this entry's functions
            let v = e.get("value");
            if let J::Str(id) = v {
                if let Some(t) = loot().tables.get(bare(id)) { if depth < 8 { let mut kk = |s: St, x: &Ctx, r: &mut dyn Rand| { let s = funcs(e.get("functions"), s, x, r); k(s, x, r); }; raw(t, x, r, depth + 1, &mut kk); } }
            }
        }
        _ => {}   // empty; dynamic (DynamicLoot: the block entity's sherds, none here)
    }
}
/// LootTable.getRandomItemsRaw: every pool, the table's functions on each stack.
fn raw(t: &J, x: &Ctx, r: &mut dyn Rand, depth: u32, out: &mut dyn FnMut(St, &Ctx, &mut dyn Rand)) {
    for pool in t.get("pools").arr() {
        if !conds(pool.get("conditions"), x, r) { continue; }
        let n = num_i(pool.get("rolls"), r) + (num_f(pool.get("bonus_rolls"), r) * x.luck).floor() as i32;
        for _ in 0..n {
            let mut list: Vec<Leaf> = vec![];
            for e in pool.get("entries").arr() { expand(e, x, r, &mut list); }
            let w = |l: &Leaf| ((l.e.get("weight").as_f().unwrap_or(1.0) as f32 + l.e.get("quality").as_f().unwrap_or(0.0) as f32 * x.luck).floor() as i32).max(0);
            list.retain(|l| w(l) > 0);
            let total: i32 = list.iter().map(|l| w(l)).sum();
            if total == 0 || list.is_empty() { continue; }
            let pick = if list.len() == 1 { 0 } else {
                let mut j = r.next_int_b(total);
                let mut k = list.len();
                for (i, l) in list.iter().enumerate() { j -= w(l); if j < 0 { k = i; break; } }
                k
            };
            let Some(l) = list.get(pick) else { continue };
            let mut k = |s: St, x: &Ctx, r: &mut dyn Rand| { let s = funcs(pool.get("functions"), s, x, r); let s = funcs(t.get("functions"), s, x, r); out(s, x, r); };
            create(l, x, r, depth, &mut k);
        }
    }
}
trait AsF { fn as_f(&self) -> Option<f64>; }
impl AsF for J { fn as_f(&self) -> Option<f64> { if let J::Num(n) = self { Some(*n) } else { None } } }

/// LootTable.getRandomItems(params) on a given random source: the stacks after createStackSplitter (empty stacks are kept out: popResource
/// and spawnAtLocation make nothing of them).
pub fn roll_with(table: &str, x: &Ctx, r: &mut dyn Rand) -> Vec<Item> {
    let mut v = vec![];
    let Some(t) = loot().tables.get(bare(table)) else { return v };
    let d = x.d;
    let mut out = |s: St, _: &Ctx, _: &mut dyn Rand| {
        let n = s.count();
        if n <= 0 { return; }
        let max = s.it.max(d) as i32;
        if n < max { v.push(s.it.with(n as u32)); } else { let mut i = n; while i > 0 { let k = i.min(max); i -= k; v.push(s.it.with(k as u32)); } }
    };
    raw(t, x, r, 0, &mut out);
    v
}
/// The same with the table's own random: its RandomSequence (`random_sequence`) from `seqs`, else `level` (Level.random).
pub fn roll(table: &str, x: &Ctx, seqs: &mut Seqs, level: &mut dyn Rand) -> Vec<Item> {
    let Some(t) = loot().tables.get(bare(table)) else { return vec![] };
    let seq = t.get("random_sequence").s().to_string();
    if seq.is_empty() { roll_with(table, x, level) } else { let r = seqs.get(&seq); roll_with(table, x, r) }
}
/// Block.getLootTable: blocks/<name>, or the table of the block it drops like.
pub fn block_table(name: &str) -> String { format!("blocks/{}", loot().drops_like.get(name).map_or(name, |s| s.as_str())) }

impl Server {
    /// BlockBehaviour.getDrops with the BLOCK parameters (origin, tool, the breaker, the block entity, the explosion radius under
    /// DESTROY_WITH_DECAY), on the table's random sequence.
    pub fn block_loot(&mut self, c: [i32; 3], state: u16, tool: Option<Item>, this: Option<EntInfo>, radius: Option<f32>, be: Option<(Vec<(u8, Item)>, Option<String>)>) -> Vec<Item> {
        let d = self.d.clone();
        let table = block_table(&d.block(state).name);
        let mut level = std::mem::replace(&mut self.s.rt.random, crate::jrand::JRandom::new(0));
        let s = &self.s;
        let look = |p: [i32; 3]| s.blk(p[0], p[1], p[2]);
        let mut x = Ctx::new(&d);
        x.origin = [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5]; x.state = Some(state); x.tool = tool; x.this = this; x.explosion_radius = radius; x.be = be;
        x.world = Some(&look);
        let v = roll(&table, &x, &mut self.saved.seqs, &mut level);
        self.s.rt.random = level;
        v
    }
}

#[cfg(test)]
#[path = "loot_tests.rs"]
mod scenario;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jrand::JRandom;
    fn d() -> Data { Data::parse(super::super::DATA_1211).unwrap() }
    fn tool(id: &str, ench: &[(&str, i32)]) -> Item { let mut i = Item::new(id, 1); i.c.ench = ench.iter().map(|e| (e.0.to_string(), e.1)).collect(); i }
    /// The tables load; stone drops cobblestone with a pickaxe, itself with Silk Touch; wall torches drop like torches.
    #[test]
    fn stone_silk_touch_and_drops_like_loot9j() {
        let d = d();
        assert!(loot().tables.len() > 1000);
        assert_eq!(block_table("wall_torch"), "blocks/torch");
        let mut x = Ctx::new(&d); x.state = Some(d.bid("stone")); x.tool = Some(tool("iron_pickaxe", &[]));
        let mut r = Xoro::new(1);
        assert_eq!(roll_with("blocks/stone", &x, &mut r).iter().map(|i| (i.id.clone(), i.n)).collect::<Vec<_>>(), vec![("cobblestone".to_string(), 1)]);
        x.tool = Some(tool("iron_pickaxe", &[("silk_touch", 1)]));
        assert_eq!(roll_with("blocks/stone", &x, &mut r)[0].id, "stone");
    }
    /// ore_drops: Fortune III multiplies by 1..4 (nextInt(5) - 1, at least 0, plus one), the same draw as the formula on the same stream.
    #[test]
    fn ore_drops_fortune_loot9j() {
        let d = d();
        let mut x = Ctx::new(&d); x.state = Some(d.bid("diamond_ore")); x.tool = Some(tool("iron_pickaxe", &[("fortune", 3)]));
        let mut seen = [false; 5];
        for s in 0..200 {
            let mut r = Xoro::new(s); let mut q = Xoro::new(s);
            let v = roll_with("blocks/diamond_ore", &x, &mut r);
            let want = (q.next_int_b(5) - 1).max(0) + 1;
            assert_eq!(v.len(), 1); assert_eq!(v[0].id, "diamond"); assert_eq!(v[0].n as i32, want);
            seen[v[0].n as usize] = true;
        }
        assert!(seen[1] && seen[2] && seen[4]);
    }
    /// Leaves: shears drop the leaves (no draw); by hand the sapling chance (table_bonus 0.05), the stick pool, the apple pool for oak.
    #[test]
    fn leaves_shears_and_chances_loot9j() {
        let d = d();
        let mut x = Ctx::new(&d); x.state = Some(d.bid("oak_leaves")); x.tool = Some(tool("shears", &[]));
        let mut r = Xoro::new(7);
        let before = r.clone();
        assert_eq!(roll_with("blocks/oak_leaves", &x, &mut r).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["oak_leaves"]);
        assert_eq!(r, before, "shears: no draw");
        x.tool = Some(Item::new("air", 0));
        let (mut sap, mut apple) = (0, 0);
        for s in 0..4000 { let mut r = Xoro::new(s); for i in roll_with("blocks/oak_leaves", &x, &mut r) { if i.id == "oak_sapling" { sap += 1; } if i.id == "apple" { apple += 1; } } }
        assert!((120..290).contains(&sap), "sapling {}", sap);
        assert!((5..45).contains(&apple), "apple {}", apple);
    }
    /// Explosions: survives_explosion is a nextFloat <= 1 / radius; a radius of 1 always keeps the drop.
    #[test]
    fn survives_explosion_loot9j() {
        let d = d();
        let mut x = Ctx::new(&d); x.state = Some(d.bid("dirt")); x.tool = Some(Item::new("air", 0)); x.explosion_radius = Some(1.0);
        assert_eq!(roll_with("blocks/dirt", &x, &mut Xoro::new(3)).len(), 1);
        x.explosion_radius = Some(4.0);
        let kept: usize = (0..2000).map(|s| roll_with("blocks/dirt", &x, &mut Xoro::new(s)).len()).sum();
        assert!((400..600).contains(&kept), "{}", kept);
        // the draw is the first nextFloat of the stream
        for s in 0..50 { let mut q = Xoro::new(s); let keep = q.next_float() <= 0.25; assert_eq!(roll_with("blocks/dirt", &x, &mut Xoro::new(s)).len() == 1, keep); }
    }
    /// Entities: a sheep's coloured table gives the wool first, then the nested entities/sheep (mutton, cooked when burning); zombies'
    /// rotten flesh with looting (enchanted_count_increase), the rare iron only when killed by a player.
    #[test]
    fn entity_tables_loot9j() {
        let d = d();
        let mut x = Ctx::new(&d); x.this = Some(EntInfo { ty: "sheep".into(), on_fire: true, mainhand: None });
        let v = roll_with("entities/sheep/red", &x, &mut Xoro::new(5));
        assert_eq!(v[0].id, "red_wool"); assert!(v[1..].iter().all(|i| i.id == "cooked_mutton") && v.len() >= 2);
        let mut x = Ctx::new(&d); x.this = Some(EntInfo { ty: "zombie".into(), ..Default::default() });
        let plain: u32 = (0..500).map(|s| roll_with("entities/zombie", &x, &mut JRandom::new(s)).iter().filter(|i| i.id == "rotten_flesh").map(|i| i.n).sum::<u32>()).sum();
        assert!(!(0..1000).any(|s| roll_with("entities/zombie", &x, &mut JRandom::new(s)).iter().any(|i| i.id == "iron_ingot")));
        x.attacker = Some(EntInfo { ty: "player".into(), on_fire: false, mainhand: Some(tool("diamond_sword", &[("looting", 3)])) }); x.last_player = true;
        let loot3: u32 = (0..500).map(|s| roll_with("entities/zombie", &x, &mut JRandom::new(s)).iter().filter(|i| i.id == "rotten_flesh").map(|i| i.n).sum::<u32>()).sum();
        assert!(loot3 > plain + 500, "{} {}", plain, loot3);
        assert!((0..2000).any(|s| roll_with("entities/zombie", &x, &mut JRandom::new(s)).iter().any(|i| i.id == "iron_ingot")));
    }
    /// A creeper killed by a skeleton drops one disc of the tag, picked by weight among the expanded entries.
    #[test]
    fn creeper_disc_by_skeleton_loot9j() {
        let d = d();
        let mut x = Ctx::new(&d); x.this = Some(EntInfo { ty: "creeper".into(), ..Default::default() }); x.attacker = Some(EntInfo { ty: "skeleton".into(), ..Default::default() });
        let v = roll_with("entities/creeper", &x, &mut JRandom::new(9));
        assert_eq!(v.iter().filter(|i| i.id.starts_with("music_disc_")).count(), 1);
        x.attacker = Some(EntInfo { ty: "zombie".into(), ..Default::default() });
        assert!(!roll_with("entities/creeper", &x, &mut JRandom::new(9)).iter().any(|i| i.id.starts_with("music_disc_")));
    }
    /// RandomSequences: one stream per table id, advanced by each roll; loaded flags and salt; the shulker box copies its contents.
    #[test]
    fn sequences_and_block_entity_copy_loot9j() {
        let d = d();
        let mut s = Seqs::new(1234);
        let a = s.get("minecraft:blocks/gravel").clone();
        assert_eq!(a, crate::rsupport::sequence(1234, Some("minecraft:blocks/gravel")));
        let mut x = Ctx::new(&d); x.state = Some(d.bid("gravel")); x.tool = Some(Item::new("air", 0));
        let mut lvl = JRandom::new(0);
        roll("blocks/gravel", &x, &mut s, &mut lvl);
        assert_ne!(*s.get("minecraft:blocks/gravel"), a, "the stream advanced");
        assert_eq!(lvl.state(), JRandom::new(0).state(), "the level random is untouched");
        s.no_world_seed = true; s.salt = 5; s.map.clear();
        assert_eq!(*s.get("minecraft:x"), crate::rsupport::sequence(5, Some("minecraft:x")));
        let box_ = d.bid("red_shulker_box");
        let mut x = Ctx::new(&d); x.state = Some(box_); x.tool = Some(Item::new("air", 0)); x.be = Some((vec![(3, Item::new("dirt", 5))], Some("Box".into())));
        let v = roll_with(&block_table("red_shulker_box"), &x, &mut Xoro::new(1));
        assert_eq!(v.len(), 1); assert_eq!(v[0].c.container.len(), 1); assert_eq!(v[0].c.name.as_deref(), Some("Box"));
    }
}
