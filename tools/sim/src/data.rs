//! The simulator's tables (tools/sim/gen_data.js → data/data.json): blocks, recipes, vocabularies, foods.
use crate::json::{self, J};
use std::collections::HashMap;

#[derive(Clone)]
pub struct Block { pub name: String, pub hard: f64, pub diggable: bool, pub kind: Kind, pub cat: u8, pub harvest: Option<Vec<String>>, pub drops: Vec<String>, pub mult: Vec<(String, f64)>,
    /// Shape indexes into `Data::shapes` (tables with block states only): the boxes a view ray hits (world.js shapesOf) and the collision boxes.
    pub aim: u16, pub coll: u16,
    /// The state's properties the player movement reads (fluid level, waterlogged, scaffolding distance / bottom, trapdoor open / facing, drag).
    pub props: Vec<(String, String)> }
/// The walking kind of a block (world.js kindOf when the tables have block states: `Partial` = some other collision shape, an obstacle that is
/// neither ground nor passable; `Danger` = never step in or on: lava, fire, magma, cactus ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Air, Passable, Solid, Liquid, Climb, Partial, Danger }
pub const NO_SHAPE: u16 = u16::MAX;
/// A crafting recipe: result, count, the ingredient counts, whether it needs the 3x3 table; for the 1.21.1 tables also the grid of a shaped
/// recipe (`shape`, rows of item names, "" = empty) or the ingredients of a shapeless one (`ingr`).
pub struct Recipe { pub result: String, pub count: u32, pub need: Vec<(String, u32)>, pub table: bool, pub shape: Vec<Vec<String>>, pub ingr: Vec<String> }
pub struct Data {
    pub items: Vec<String>, pub entities: Vec<String>, pub item_ix: crate::wg::fx::FxMap<String, u16>, pub ent_ix: crate::wg::fx::FxMap<String, u16>,
    pub blocks: Vec<Block>, pub block_ix: crate::wg::fx::FxMap<String, u16>, pub recipes: Vec<Recipe>, pub foods: HashMap<String, (f64, f64)>, pub unknown: u16, pub air: u16,
    pub cmds: Vec<String>, pub categories: Vec<String>,
    /// Block ids are block STATE ids (tables of a version with `states`): `blocks[state]` is that state's block with its own kind and shapes,
    /// `bid(name)` gives the default state.
    pub states: bool, pub shapes: Vec<Vec<[f64; 6]>>,
    /// Per block name: its first state id and its properties in protocol order with their values (state id from properties, region files).
    pub props_of: crate::wg::fx::FxMap<String, (u16, Vec<(String, Vec<String>)>)>,
    /// Minecraft version of the tables ("" = the built-in 1.20.1 set).
    pub version: String,
    /// Per state id: how much sky light the block takes away (minecraft-data filterLight; 0 = the sky shows through). Tables with `fl` only.
    pub light: Vec<u8>,
    /// Per item name: (max stack size, max damage) (Item.Properties stacksTo / durability). Tables with `istack` only.
    pub istack: HashMap<String, (u32, u32)>,
    /// Per state id: the block-state facts read from the running game (data/blockfacts-1.21.1.json); empty for other tables (`fact` derives
    /// them from the walking kind then).
    pub facts: Vec<Facts>,
    /// The light engine's face occlusion shapes (LightEngine.getOcclusionShape), indexed by `Facts::occ`: per Direction a 16 x 16 coverage
    /// of the face (bit v * 16 + u). Entry 0 stands for an empty shape (LightEngine.isEmptyShape).
    pub occ: Vec<[[u64; 4]; 6]>,
}
/// BlockState.getPistonPushReaction (PushReaction).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Push { #[default] Normal, Destroy, Block, PushOnly }
/// One state's facts as the 1.21.1 game answers them (tools that dumped them: the aipserver mod; queried in an empty world at the origin):
/// BlockState.isRedstoneConductor, getPistonPushReaction, isFaceSturdy per face for SupportType FULL / CENTER / RIGID (bit d =
/// Direction.get3DDataValue: down, up, north, south, west, east), isSignalSource, hasAnalogOutputSignal, isRandomlyTicking, canBeReplaced,
/// FireBlock burn / ignite odds, ignitedByLava, getLightEmission, getLightBlock, propagatesSkylightDown, blocksMotion, hasBlockEntity.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub conductor: bool, pub push: Push, pub full: u8, pub center: u8, pub rigid: u8, pub source: bool, pub analog: bool, pub random: bool,
    pub replaceable: bool, pub burn: u8, pub ignite: u8, pub lava_ignites: bool, pub light: u8, pub light_block: u8, pub sky_down: bool,
    pub motion: bool, pub be: bool,
    /// BlockBehaviour.useShapeForLightOcclusion, BlockState.canOcclude, and the face occlusion shapes (`Data::occ`, 0 = empty shape).
    pub use_shape: bool, pub can_occlude: bool, pub occ: u16,
}
const RAW: &str = include_str!("../data/data.json");
/// The facts of every 1.21.1 block state, row = [id, name, conductor, push, sturdyFull, sturdyCenter, sturdyRigid, signalSource, analog,
/// randomTicks, replaceable, burnOdds, igniteOdds, ignitedByLava, lightEmission, lightBlock, skyDown, blocksMotion, hasBlockEntity,
/// useShapeForLightOcclusion, canOcclude, faces] (faces: tools/aipserver-mod Dump.java).
const FACTS_1211: &str = include_str!("../data/blockfacts-1.21.1.json");
/// One face code of the dump: "0" empty, "f" full, else 64 hex digits, most significant first.
fn face_bits(c: &str) -> [u64; 4] {
    match c {
        "0" => [0; 4],
        "f" => [u64::MAX; 4],
        h => { let mut b = [0u64; 4]; for i in 0..4 { b[3 - i] = h.get(i * 16..i * 16 + 16).and_then(|x| u64::from_str_radix(x, 16).ok()).unwrap_or(0); } b }
    }
}
fn parse_facts(raw: &str, n: usize) -> Result<(Vec<Facts>, Vec<[[u64; 4]; 6]>), String> {
    let j = json::parse(raw)?;
    let mut v = vec![Facts::default(); n];
    let mut occ: Vec<[[u64; 4]; 6]> = vec![[[0; 4]; 6]];
    let mut occ_ix: HashMap<String, u16> = HashMap::new();
    for r in j.arr() {
        let id = r.at(0).i() as usize;
        if id >= n { continue; }
        let b = |k: usize| r.at(k).i() != 0;
        let u = |k: usize| r.at(k).i().clamp(0, 255) as u8;
        let push = match r.at(3).s() { "destroy" => Push::Destroy, "block" => Push::Block, "push_only" => Push::PushOnly, _ => Push::Normal };
        v[id] = Facts { conductor: b(2), push, full: u(4), center: u(5), rigid: u(6), source: b(7), analog: b(8), random: b(9), replaceable: b(10), burn: u(11),
            ignite: u(12), lava_ignites: b(13), light: u(14), light_block: u(15), sky_down: b(16), motion: b(17), be: b(18),
            use_shape: b(19), can_occlude: b(20), occ: 0 };
        let f = r.at(21).s();
        if !f.is_empty() {
            let k = *occ_ix.entry(f.to_string()).or_insert_with(|| {
                let mut e = [[0u64; 4]; 6];
                for (d, c) in f.split(',').enumerate().take(6) { e[d] = face_bits(c); }
                occ.push(e);
                (occ.len() - 1) as u16
            });
            v[id].occ = k;
        }
    }
    Ok((v, occ))
}

impl Data {
    /// The built-in tables (minecraft-data 1.20.1 + the RL vocabulary): what `run` and the RL training use.
    pub fn load() -> Data { Data::parse(RAW).expect("data.json") }
    /// Tables of another version (gen_data.js with SIM_MC_VERSION, e.g. data/data-1.21.1.json) for replaying traces recorded on it.
    pub fn from_file(path: &str) -> Result<Data, String> { Data::parse(&std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path, e))?) }
    pub fn parse(raw: &str) -> Result<Data, String> {
        let j = json::parse(raw)?;
        let strs = |k: &str| -> Vec<String> { j.get(k).arr().iter().map(|x| x.s().to_string()).collect() };
        let items = strs("items");
        let entities = strs("entities");
        let item_ix = items.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
        let ent_ix = entities.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
        let mut blocks = Vec::new();
        let mut block_ix = crate::wg::fx::FxMap::default();
        for (i, b) in j.get("blocks").arr().iter().enumerate() {
            if b.is_null() { blocks.push(Block { name: format!("?{}", i), hard: -1.0, diggable: false, kind: Kind::Solid, cat: 9, harvest: None, drops: vec![], mult: vec![], aim: NO_SHAPE, coll: NO_SHAPE, props: vec![] }); continue; }
            let kind = match b.get("k").s() { "air" => Kind::Air, "liquid" => Kind::Liquid, "climb" => Kind::Climb, "passable" => Kind::Passable, _ => Kind::Solid };
            let harvest = if b.get("ht").is_null() { None } else { Some(b.get("ht").arr().iter().map(|x| x.s().to_string()).collect()) };
            blocks.push(Block { name: b.get("n").s().to_string(), hard: b.get("h").f(), diggable: b.get("d").b(), kind, cat: b.get("c").i() as u8, harvest,
                drops: b.get("dr").arr().iter().map(|x| x.s().to_string()).collect(), mult: b.get("tm").obj().iter().map(|(k, v)| (k.clone(), v.f())).collect(), aim: NO_SHAPE, coll: NO_SHAPE, props: vec![] });
            block_ix.insert(b.get("n").s().to_string(), i as u16);
        }
        // per-state tables: one Block per state id, with the state's own kind and shapes; names point at the default state
        let has_states = !j.get("states").is_null();
        let mut props_of = crate::wg::fx::FxMap::default();
        let shapes: Vec<Vec<[f64; 6]>> = j.get("shapes").arr().iter().map(|l| l.arr().iter().map(|b| { let mut a = [0.0; 6]; for (k, v) in a.iter_mut().enumerate() { *v = b.at(k).f(); } a }).collect()).collect();
        if has_states {
            let base = std::mem::take(&mut blocks);
            let defaults: Vec<i64> = j.get("blocks").arr().iter().map(|b| if b.is_null() { -1 } else { b.get("ds").i() }).collect();
            for st in j.get("states").arr() {
                if st.is_null() { blocks.push(Block { name: "?".into(), hard: -1.0, diggable: false, kind: Kind::Solid, cat: 9, harvest: None, drops: vec![], mult: vec![], aim: NO_SHAPE, coll: NO_SHAPE, props: vec![] }); continue; }
                let mut b = base[st.at(0).i() as usize].clone();
                b.kind = match st.at(1).s() { "air" => Kind::Air, "solid" => Kind::Solid, "partial" => Kind::Partial, "water" | "liquid" => Kind::Liquid, "climb" => Kind::Climb, "danger" => Kind::Danger, _ => Kind::Solid };
                b.aim = st.at(2).i() as u16; b.coll = st.at(3).i() as u16;
                b.props = st.at(4).obj().iter().map(|(k, v)| (k.clone(), v.s().to_string())).collect();
                blocks.push(b);
            }
            block_ix.clear();
            for b in j.get("blocks").arr() {
                if b.is_null() || b.get("sp").is_null() { continue; }
                let sp = b.get("sp").arr().iter().map(|p| (p.at(0).s().to_string(), p.at(1).arr().iter().map(|v| v.s().to_string()).collect())).collect();
                props_of.insert(b.get("n").s().to_string(), (b.get("ms").i() as u16, sp));
            }
            for (i, b) in base.iter().enumerate() { if defaults[i] >= 0 { block_ix.insert(b.name.clone(), defaults[i] as u16); } }
        }
        let unknown = blocks.len() as u16;
        blocks.push(Block { name: "unknown".into(), hard: -1.0, diggable: false, kind: Kind::Solid, cat: 9, harvest: None, drops: vec![], mult: vec![], aim: NO_SHAPE, coll: NO_SHAPE, props: vec![] });
        let recipes = j.get("recipes").arr().iter().map(|r| Recipe { result: r.get("r").s().to_string(), count: r.get("c").i() as u32,
            need: r.get("n").obj().iter().map(|(k, v)| (k.clone(), v.i() as u32)).collect(), table: r.get("t").b(),
            shape: r.get("s").arr().iter().map(|row| row.arr().iter().map(|x| x.s().to_string()).collect()).collect(), ingr: r.get("i").arr().iter().map(|x| x.s().to_string()).collect() }).collect();
        let foods = j.get("foods").obj().iter().map(|(k, v)| (k.clone(), (v.at(0).f(), v.at(1).f()))).collect();
        let air = *block_ix.get("air").unwrap_or(&0);
        let fl: HashMap<String, u8> = j.get("blocks").arr().iter().filter(|b| !b.get("fl").is_null()).map(|b| (b.get("n").s().to_string(), b.get("fl").i() as u8)).collect();
        let light = blocks.iter().map(|b| *fl.get(&b.name).unwrap_or(&15)).collect();
        let istack = items.iter().zip(j.get("istack").arr()).map(|(n, v)| (n.clone(), (v.at(0).i() as u32, v.at(1).i() as u32))).collect();
        let version = j.get("version").s().to_string();
        let (facts, occ) = if has_states && version == "1.21.1" { parse_facts(FACTS_1211, blocks.len())? } else { (vec![], vec![[[0; 4]; 6]]) };
        Ok(Data { facts, occ, light, istack, items, entities, item_ix, ent_ix, blocks, block_ix, recipes, foods, unknown, air, cmds: strs("cmds"), categories: strs("categories"), version, states: has_states, shapes, props_of })
    }
    /// The facts of a state (`facts`); tables without them: a solid block is a full sturdy conductor, air and plants are replaceable.
    pub fn fact(&self, id: u16) -> Facts {
        if let Some(f) = self.facts.get(id as usize) { return *f; }
        let k = self.block(id).kind;
        let solid = k == Kind::Solid;
        let m = if solid { 63 } else { 0 };
        Facts { conductor: solid, push: if matches!(k, Kind::Air | Kind::Passable | Kind::Liquid) { Push::Destroy } else { Push::Normal }, full: m, center: m, rigid: m,
            replaceable: matches!(k, Kind::Air | Kind::Liquid), motion: solid || k == Kind::Partial, light_block: if solid { 15 } else { 0 }, ..Facts::default() }
    }
    /// BlockState.isFaceSturdy(face, SupportType.FULL / CENTER / RIGID): bit `face` (Direction.get3DDataValue) of the table's masks.
    pub fn sturdy(&self, id: u16, face: usize) -> bool { self.fact(id).full >> face & 1 != 0 }
    pub fn sturdy_center(&self, id: u16, face: usize) -> bool { self.fact(id).center >> face & 1 != 0 }
    pub fn sturdy_rigid(&self, id: u16, face: usize) -> bool { self.fact(id).rigid >> face & 1 != 0 }
    pub fn item(&self, n: &str) -> u16 { *self.item_ix.get(n).unwrap_or(&0) }
    pub fn ent(&self, n: &str) -> u16 { *self.ent_ix.get(n).unwrap_or(&0) }
    pub fn block(&self, id: u16) -> &Block { self.blocks.get(id as usize).unwrap_or(&self.blocks[self.unknown as usize]) }
    /// The state id of block `name` with properties `props` (prismarine-block fromProperties: the last property varies fastest; a property not
    /// given counts as its first value). None for a name the tables do not know.
    pub fn state_of(&self, name: &str, props: &[(String, String)]) -> Option<u16> {
        let (min, sp) = self.props_of.get(name)?;
        let mut data = 0usize; let mut off = 1usize;
        for (k, vals) in sp.iter().rev() {
            if let Some((_, v)) = props.iter().find(|p| &p.0 == k) { data += off * vals.iter().position(|x| x == v).unwrap_or(0); }
            off *= vals.len().max(1);
        }
        Some(*min + data as u16)
    }
    /// The properties of a state id (inverse of state_of).
    pub fn props_of_state(&self, id: u16) -> Vec<(String, String)> {
        let b = self.block(id);
        let (min, sp) = match self.props_of.get(&b.name) { Some(x) => x, None => return vec![] };
        let mut rest = id.saturating_sub(*min) as usize;
        let mut out = vec![];
        for (k, vals) in sp.iter().rev() { let n = vals.len().max(1); out.push((k.clone(), vals.get(rest % n).cloned().unwrap_or_default())); rest /= n; }
        out.reverse(); out
    }
    /// Any property of a state (from its id; `prop` holds only the ones the movement reads).
    pub fn prop_any(&self, id: u16, k: &str) -> Option<String> { self.prop_str(id, k).map(|v| v.to_string()) }
    /// `prop_any` without building the state's whole property list (unit E2): the value's name in the table.
    pub fn prop_str(&self, id: u16, k: &str) -> Option<&str> {
        let b = self.block(id);
        let (min, sp) = self.props_of.get(&b.name)?;
        let mut rest = id.saturating_sub(*min) as usize;
        let mut found = None;
        for (key, vals) in sp.iter().rev() {
            let n = vals.len().max(1);
            if key == k { found = Some(vals.get(rest % n).map_or("", |v| v.as_str())); }
            rest /= n;
        }
        found
    }
    /// The state with property `k` at value index `vi` of the table's list (unit E2: setValue as id arithmetic; the other properties keep
    /// their values). None when the block has no such property or index.
    pub fn with_prop_index(&self, id: u16, k: &str, vi: usize) -> Option<u16> {
        let b = self.block(id);
        let (min, sp) = self.props_of.get(&b.name)?;
        let rest = id.checked_sub(*min)? as usize;
        let mut stride = 1usize;
        for (key, vals) in sp.iter().rev() {
            let n = vals.len().max(1);
            if key == k {
                if vi >= vals.len() { return None; }
                let cur = (rest / stride) % n;
                return u16::try_from(*min as usize + rest - cur * stride + vi * stride).ok();
            }
            stride *= n;
        }
        None
    }
    pub fn prop(&self, id: u16, k: &str) -> Option<&str> { self.block(id).props.iter().find(|p| p.0 == k).map(|p| p.1.as_str()) }
    /// Max stack size of an item (64 when the tables do not say).
    pub fn stack_size(&self, item: &str) -> u32 { self.istack.get(item).map_or(64, |v| v.0.max(1)) }
    /// Max damage of an item (0: it takes no damage).
    pub fn max_damage(&self, item: &str) -> u32 { self.istack.get(item).map_or(0, |v| v.1) }
    pub fn bid(&self, n: &str) -> u16 { *self.block_ix.get(n).unwrap_or(&self.unknown) }
    /// The aim boxes of a block (state) in cell coordinates: the state's own shapes with per-state tables, else a full cube for anything solid.
    pub fn aim_boxes(&self, id: u16) -> &[[f64; 6]] {
        const FULL: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let b = self.block(id);
        if b.aim != NO_SHAPE { return &self.shapes[b.aim as usize]; }
        if b.kind == Kind::Solid { &FULL } else { &[] }
    }
}
pub fn kind_json(k: Kind) -> J { J::st(match k { Kind::Air => "air", Kind::Passable => "passable", Kind::Solid => "solid", Kind::Liquid => "liquid", Kind::Climb => "climb", Kind::Partial => "partial", Kind::Danger => "danger" }) }
