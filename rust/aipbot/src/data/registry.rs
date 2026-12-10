//! The Registry: every id <-> name map, the block-state decoder, the collision shapes and the tables of one game's registries.
//!
//! A Registry starts from the generated vanilla tables ([`Registry::vanilla`], pc 1.21.1) and takes more through the same API a server's own data
//! uses: [`Registry::apply_registry_data`] and [`Registry::apply_tags`] for the configuration phase, `add_block` / `add_item` / `add_entity` for
//! entries a later protocol layer learns (a modded server's registry sync). Nothing above this module hardcodes a vanilla id: logic asks the Registry
//! by name ([`Registry::block_id`], [`Registry::item_id`], ...).

use std::collections::HashMap;

use super::defs::*;
use super::dynamic::{bare, DimensionType, DynRegistry, RegistryData, TagSet, TagTable};
use super::reader::Rd;

const BLOCKS: &[u8] = include_bytes!("gen/blocks.bin");
const ITEMS: &[u8] = include_bytes!("gen/items.bin");
const ENTITIES: &[u8] = include_bytes!("gen/entities.bin");
const MISC: &[u8] = include_bytes!("gen/misc.bin");
const RECIPES: &[u8] = include_bytes!("gen/recipes.bin");

/// "No shape known" in the per-state shape column (prismarine: `shapes` undefined).
pub const NO_SHAPE: u32 = u32::MAX;
const NO_BLOCK: u32 = u32::MAX;

/// How an added block gets its collision shapes.
#[derive(Clone, Debug)]
pub enum BlockShapes {
    /// No shape known (prismarine's `shapes` undefined).
    Unknown,
    /// Every state has this shape.
    Same(u32),
    /// One shape per state, in state order.
    PerState(Vec<u32>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError(pub String);

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegistryError {}

fn err<T>(m: impl Into<String>) -> Result<T, RegistryError> {
    Err(RegistryError(m.into()))
}

#[derive(Clone, Debug, Default)]
pub struct Registry {
    version: String,
    blocks: Vec<Option<BlockDef>>,
    block_names: HashMap<String, u32>,
    state_block: Vec<u32>,
    state_shape: Vec<u32>,
    boxes: Vec<Box6>,
    shapes: Vec<(u32, u32)>,
    items: Vec<Option<ItemDef>>,
    item_names: HashMap<String, u32>,
    entities: Vec<Option<EntityDef>>,
    entity_names: HashMap<String, u32>,
    enchantments: Vec<EnchantDef>,
    enchantment_names: HashMap<String, u32>,
    foods: HashMap<u32, FoodDef>,
    effects: Vec<EffectDef>,
    effect_names: HashMap<String, u32>,
    biomes: Vec<BiomeDef>,
    biome_names: HashMap<String, u32>,
    attributes: Vec<AttributeDef>,
    attribute_names: HashMap<String, u32>,
    attribute_resources: HashMap<String, u32>,
    materials: Vec<(String, Vec<(u32, f64)>)>,
    material_names: HashMap<String, u32>,
    recipes: Vec<(u32, Vec<Recipe>)>,
    recipe_keys: HashMap<u32, u32>,
    dynamic: HashMap<String, DynRegistry>,
    tags: TagTable,
}

fn slot<T>(v: &mut Vec<Option<T>>, id: u32) -> &mut Option<T> {
    if v.len() <= id as usize {
        v.resize_with(id as usize + 1, || None);
    }
    &mut v[id as usize]
}

/// minecraft-data 1.21.1 files the 101 blocks of `#needs_stone_tool`, `#needs_iron_tool` and `#needs_diamond_tool` (iron, copper, gold,
/// diamond ... ores, obsidian) under `incorrect_for_wooden_tool`, the wooden tools' deniesDrops tag, which gives the wooden tools speed 2 and
/// every other pickaxe nothing. Vanilla has all of them in `#mineable/pickaxe` only (VanillaBlockTagsProvider; the server side:
/// docs/proposed/sim-real/unit-h-ore.md), so they take the pickaxe material: tier speed for dig time and the pickaxe class for `tool_for`.
pub fn vanilla_material(m: String) -> String {
    if m == "incorrect_for_wooden_tool" {
        "mineable/pickaxe".to_string()
    } else {
        m
    }
}

impl Registry {
    /// The vanilla tables of pc 1.21.1 (minecraft-data 3.119.0, see data/gen/STAMP). Parsing is about a millisecond; share one Registry between bots
    /// of the same server (an `Arc`), extend a private copy for a modded one.
    pub fn vanilla() -> Registry {
        match Registry::try_vanilla() {
            Ok(r) => r,
            Err(e) => panic!("embedded vanilla tables are corrupt: {e}"),
        }
    }

    pub fn try_vanilla() -> Result<Registry, String> {
        let mut r = Registry {
            version: "1.21.1".to_string(),
            ..Default::default()
        };
        r.load_blocks()?;
        r.load_items()?;
        r.load_entities()?;
        r.load_misc()?;
        r.load_recipes()?;
        Ok(r)
    }

    /// An empty Registry (a game with nothing vanilla in it; tests).
    pub fn empty(version: &str) -> Registry {
        Registry {
            version: version.to_string(),
            ..Default::default()
        }
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    fn load_blocks(&mut self) -> Result<(), String> {
        let mut rd = Rd::new(BLOCKS, b"AIPB")?;
        let np = rd.u16()? as usize;
        let pool = (0..np).map(|_| rd.f64()).collect::<Result<Vec<_>, _>>()?;
        let ns = rd.u32()?;
        for _ in 0..ns {
            let n = rd.u8()?;
            let start = self.boxes.len() as u32;
            for _ in 0..n {
                let mut b = [0.0; 6];
                for v in b.iter_mut() {
                    *v = *pool
                        .get(rd.u8()? as usize)
                        .ok_or("data: shape pool index")?;
                }
                self.boxes.push(b);
            }
            self.shapes.push((start, u32::from(n)));
        }
        let nb = rd.u32()?;
        for _ in 0..nb {
            let id = rd.u32()?;
            let name = rd.string()?;
            let display_name = rd.string()?;
            let hardness = rd.f64()?;
            let resistance = rd.f64()?;
            let stack_size = rd.u32()?;
            let diggable = rd.bool()?;
            let material = vanilla_material(rd.string()?);
            let transparent = rd.bool()?;
            let emit_light = rd.u8()?;
            let filter_light = rd.u8()?;
            let min_state = rd.u32()?;
            let max_state = rd.u32()?;
            let default_state = rd.u32()?;
            let bounding_box = if rd.u8()? == 0 {
                BoundingBox::Block
            } else {
                BoundingBox::Empty
            };
            let np = rd.u8()?;
            let mut props = Vec::new();
            for _ in 0..np {
                let pname = rd.string()?;
                let kind = match rd.u8()? {
                    0 => PropKind::Bool,
                    1 => PropKind::Enum,
                    2 => PropKind::Int,
                    k => return Err(format!("data: property kind {k}")),
                };
                let nv = rd.u8()?;
                let values = if kind == PropKind::Bool {
                    Vec::new()
                } else {
                    (0..nv).map(|_| rd.string()).collect::<Result<_, _>>()?
                };
                props.push(Property {
                    name: pname,
                    kind,
                    values,
                });
            }
            let harvest_tools = if rd.bool()? {
                let n = rd.u16()?;
                Some((0..n).map(|_| rd.u32()).collect::<Result<Vec<_>, _>>()?)
            } else {
                None
            };
            let nd = rd.u16()?;
            let drops = (0..nd).map(|_| rd.u32()).collect::<Result<Vec<_>, _>>()?;
            let def = BlockDef {
                id,
                name,
                display_name,
                hardness,
                resistance,
                stack_size,
                diggable,
                material,
                transparent,
                emit_light,
                filter_light,
                min_state,
                max_state,
                default_state,
                bounding_box,
                props,
                harvest_tools,
                drops,
            };
            self.insert_block(def).map_err(|e| e.0)?;
        }
        let n = rd.u32()? as usize;
        for s in 0..n {
            let v = rd.u16()?;
            if self.state_block.get(s).copied().unwrap_or(NO_BLOCK) == NO_BLOCK {
                return Err(format!("data: state {s} has no block"));
            }
            self.state_shape[s] = if v == 0xffff { NO_SHAPE } else { u32::from(v) };
        }
        rd.done()
    }

    fn insert_block(&mut self, def: BlockDef) -> Result<(), RegistryError> {
        if def.max_state < def.min_state
            || def.default_state < def.min_state
            || def.default_state > def.max_state
        {
            return err(format!("block {}: bad state range", def.name));
        }
        let strides: u64 = def
            .props
            .iter()
            .map(|p| u64::from(p.num_values()))
            .product();
        if strides != u64::from(def.state_count()) {
            return err(format!(
                "block {}: {} states but properties make {}",
                def.name,
                def.state_count(),
                strides
            ));
        }
        if self
            .blocks
            .get(def.id as usize)
            .is_some_and(|b| b.is_some())
        {
            return err(format!("block id {} taken", def.id));
        }
        if self.block_names.contains_key(&def.name) {
            return err(format!("block name {} taken", def.name));
        }
        for s in def.min_state..=def.max_state {
            if self
                .state_block
                .get(s as usize)
                .is_some_and(|&b| b != NO_BLOCK)
            {
                return err(format!("state {s} of {} is taken", def.name));
            }
        }
        let hi = def.max_state as usize + 1;
        if self.state_block.len() < hi {
            self.state_block.resize(hi, NO_BLOCK);
            self.state_shape.resize(hi, NO_SHAPE);
        }
        for s in def.min_state..=def.max_state {
            self.state_block[s as usize] = def.id;
        }
        self.block_names.insert(def.name.clone(), def.id);
        let id = def.id;
        *slot(&mut self.blocks, id) = Some(def);
        Ok(())
    }

    fn load_items(&mut self) -> Result<(), String> {
        let mut rd = Rd::new(ITEMS, b"AIPI")?;
        let n = rd.u32()?;
        for _ in 0..n {
            let id = rd.u32()?;
            let name = rd.string()?;
            let display_name = rd.string()?;
            let stack_size = rd.u32()?;
            let md = rd.u32()?;
            let enchant_categories = rd.opt_strings()?;
            let repair_with = rd.opt_strings()?;
            let def = ItemDef {
                id,
                name,
                display_name,
                stack_size,
                max_durability: (md != u32::MAX).then_some(md),
                enchant_categories,
                repair_with,
            };
            self.add_item(def).map_err(|e| e.0)?;
        }
        rd.done()
    }

    fn load_entities(&mut self) -> Result<(), String> {
        let mut rd = Rd::new(ENTITIES, b"AIPE")?;
        let n = rd.u32()?;
        for _ in 0..n {
            let def = EntityDef {
                id: rd.u32()?,
                internal_id: rd.u32()?,
                name: rd.string()?,
                display_name: rd.string()?,
                width: rd.f64()?,
                height: rd.f64()?,
                kind: rd.string()?,
                category: rd.string()?,
                metadata_keys: rd.strings()?,
            };
            self.add_entity(def).map_err(|e| e.0)?;
        }
        rd.done()
    }

    fn load_misc(&mut self) -> Result<(), String> {
        let mut rd = Rd::new(MISC, b"AIPM")?;
        for _ in 0..rd.u32()? {
            let e = EnchantDef {
                id: rd.u32()?,
                name: rd.string()?,
                display_name: rd.string()?,
                max_level: rd.u32()?,
                min_cost: (rd.f64()?, rd.f64()?),
                max_cost: (rd.f64()?, rd.f64()?),
                treasure_only: rd.bool()?,
                curse: rd.bool()?,
                exclude: rd.strings()?,
                category: rd.string()?,
                weight: rd.u32()?,
                tradeable: rd.bool()?,
                discoverable: rd.bool()?,
            };
            self.enchantment_names
                .insert(e.name.clone(), self.enchantments.len() as u32);
            self.enchantments.push(e);
        }
        for _ in 0..rd.u32()? {
            let f = FoodDef {
                id: rd.u32()?,
                name: rd.string()?,
                stack_size: rd.u32()?,
                display_name: rd.string()?,
                food_points: rd.f64()?,
                saturation: rd.f64()?,
                effective_quality: rd.f64()?,
                saturation_ratio: rd.f64()?,
            };
            self.foods.insert(f.id, f);
        }
        for _ in 0..rd.u32()? {
            let e = EffectDef {
                id: rd.u32()?,
                name: rd.string()?,
                display_name: rd.string()?,
                kind: rd.string()?,
            };
            self.effect_names
                .insert(e.name.clone(), self.effects.len() as u32);
            self.effects.push(e);
        }
        for _ in 0..rd.u32()? {
            let b = BiomeDef {
                id: rd.u32()?,
                name: rd.string()?,
                category: rd.string()?,
                temperature: rd.f64()?,
                has_precipitation: rd.bool()?,
                dimension: rd.string()?,
                display_name: rd.string()?,
                color: rd.i32()?,
            };
            self.biome_names
                .insert(b.name.clone(), self.biomes.len() as u32);
            self.biomes.push(b);
        }
        for _ in 0..rd.u32()? {
            let a = AttributeDef {
                name: rd.string()?,
                resource: rd.string()?,
                min: rd.f64()?,
                max: rd.f64()?,
                default: rd.f64()?,
            };
            let i = self.attributes.len() as u32;
            self.attribute_names.insert(a.name.clone(), i);
            self.attribute_resources
                .insert(bare(&a.resource).to_string(), i);
            self.attributes.push(a);
        }
        for _ in 0..rd.u32()? {
            let name = rd.string()?;
            let n = rd.u32()?;
            let mut v = Vec::with_capacity(n as usize);
            for _ in 0..n {
                v.push((rd.u32()?, rd.f64()?));
            }
            self.material_names
                .insert(name.clone(), self.materials.len() as u32);
            self.materials.push((name, v));
        }
        rd.done()
    }

    fn load_recipes(&mut self) -> Result<(), String> {
        let mut rd = Rd::new(RECIPES, b"AIPR")?;
        for _ in 0..rd.u32()? {
            let key = rd.u32()?;
            let n = rd.u16()?;
            let mut list = Vec::with_capacity(n as usize);
            for _ in 0..n {
                let result_id = rd.u32()?;
                let result_count = rd.u32()?;
                let shape = match rd.u8()? {
                    0 => {
                        let rows = u32::from(rd.u8()?);
                        let cols = u32::from(rd.u8()?);
                        let cells = (0..rows * cols)
                            .map(|_| rd.i32())
                            .collect::<Result<Vec<_>, _>>()?;
                        RecipeShape::Shaped { rows, cols, cells }
                    }
                    1 => {
                        let n = rd.u8()?;
                        RecipeShape::Shapeless(
                            (0..n).map(|_| rd.i32()).collect::<Result<Vec<_>, _>>()?,
                        )
                    }
                    k => return Err(format!("data: recipe kind {k}")),
                };
                list.push(Recipe {
                    result_id,
                    result_count,
                    shape,
                });
            }
            self.recipe_keys.insert(key, self.recipes.len() as u32);
            self.recipes.push((key, list));
        }
        rd.done()
    }

    // ---- extension: what a server or a mod adds

    /// A collision shape (a list of boxes); returns its id. Equal shapes are not merged: add once and reuse the id.
    pub fn add_shape(&mut self, boxes: &[Box6]) -> u32 {
        let start = self.boxes.len() as u32;
        self.boxes.extend_from_slice(boxes);
        self.shapes.push((start, boxes.len() as u32));
        (self.shapes.len() - 1) as u32
    }

    /// Append a block with its state range; `shapes` says what each state collides with. Fails when the id, the name or a state is taken.
    pub fn add_block(&mut self, def: BlockDef, shapes: BlockShapes) -> Result<(), RegistryError> {
        if def.max_state < def.min_state {
            return err(format!("block {}: bad state range", def.name));
        }
        let (min, max) = (def.min_state as usize, def.max_state as usize);
        let check = |s: u32| {
            if (s as usize) < self.shapes.len() || s == NO_SHAPE {
                Ok(())
            } else {
                err(format!("block {}: shape {s} unknown", def.name))
            }
        };
        match &shapes {
            BlockShapes::Unknown => {}
            BlockShapes::Same(s) => check(*s)?,
            BlockShapes::PerState(v) => {
                if v.len() as u32 != def.state_count() {
                    return err(format!(
                        "block {}: {} shapes for {} states",
                        def.name,
                        v.len(),
                        def.state_count()
                    ));
                }
                for &s in v {
                    check(s)?;
                }
            }
        }
        self.insert_block(def)?;
        for s in min..=max {
            self.state_shape[s] = match &shapes {
                BlockShapes::Unknown => NO_SHAPE,
                BlockShapes::Same(v) => *v,
                BlockShapes::PerState(v) => v[s - min],
            };
        }
        Ok(())
    }

    pub fn add_item(&mut self, def: ItemDef) -> Result<(), RegistryError> {
        if self.items.get(def.id as usize).is_some_and(|b| b.is_some())
            || self.item_names.contains_key(&def.name)
        {
            return err(format!("item {} ({}) taken", def.id, def.name));
        }
        self.item_names.insert(def.name.clone(), def.id);
        let id = def.id;
        *slot(&mut self.items, id) = Some(def);
        Ok(())
    }

    pub fn add_entity(&mut self, def: EntityDef) -> Result<(), RegistryError> {
        if self
            .entities
            .get(def.id as usize)
            .is_some_and(|b| b.is_some())
            || self.entity_names.contains_key(&def.name)
        {
            return err(format!("entity {} ({}) taken", def.id, def.name));
        }
        self.entity_names.insert(def.name.clone(), def.id);
        let id = def.id;
        *slot(&mut self.entities, id) = Some(def);
        Ok(())
    }

    /// The configuration phase's `registry_data` of one dynamic registry: replaces the registry of that id (a server sends each once).
    pub fn apply_registry_data(&mut self, d: &RegistryData) {
        let r = DynRegistry::from_data(d);
        self.dynamic.insert(r.id.clone(), r);
    }

    /// The configuration phase's `update_tags`: replaces the tags it names.
    pub fn apply_tags(&mut self, sets: &[TagSet]) {
        self.tags.apply(sets);
    }

    // ---- blocks and states

    pub fn block(&self, id: u32) -> Option<&BlockDef> {
        self.blocks.get(id as usize).and_then(|b| b.as_ref())
    }
    pub fn block_id(&self, name: &str) -> Option<u32> {
        self.block_names.get(bare(name)).copied()
    }
    pub fn block_by_name(&self, name: &str) -> Option<&BlockDef> {
        self.block_id(name).and_then(|i| self.block(i))
    }
    /// Highest block id + 1.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }
    pub fn blocks(&self) -> impl Iterator<Item = &BlockDef> {
        self.blocks.iter().flatten()
    }
    /// Highest state id + 1 (state ids below it may still belong to no block when a mod left a gap).
    pub fn state_count(&self) -> u32 {
        self.state_block.len() as u32
    }
    pub fn block_of_state(&self, state: u32) -> Option<&BlockDef> {
        match self.state_block.get(state as usize) {
            Some(&b) if b != NO_BLOCK => self.block(b),
            _ => None,
        }
    }
    /// The block id and the index of the state within the block.
    pub fn state_split(&self, state: u32) -> Option<(u32, u32)> {
        let b = self.block_of_state(state)?;
        Some((b.id, state - b.min_state))
    }
    /// The name of a state's block ("" for a state no block owns, as prismarine's Block does).
    pub fn state_name(&self, state: u32) -> &str {
        self.block_of_state(state).map_or("", |b| b.name.as_str())
    }

    /// The property values of a state, in declaration order (prismarine's `getProperties()`).
    pub fn state_properties(&self, state: u32) -> Option<Vec<(&str, PropValue<'_>)>> {
        let b = self.block_of_state(state)?;
        let mut data = state - b.min_state;
        let mut out = Vec::with_capacity(b.props.len());
        for p in b.props.iter().rev() {
            let n = p.num_values();
            out.push((p.name.as_str(), p.value(data % n)?));
            data /= n;
        }
        out.reverse();
        Some(out)
    }

    /// One property of a state.
    pub fn state_property(&self, state: u32, name: &str) -> Option<PropValue<'_>> {
        let b = self.block_of_state(state)?;
        let mut data = state - b.min_state;
        for p in b.props.iter().rev() {
            let n = p.num_values();
            if p.name == name {
                return p.value(data % n);
            }
            data /= n;
        }
        None
    }

    /// The state of `block` with these property values (text; "true"/"false" for a bool). A property left out takes its first value, as prismarine's
    /// `Block.fromProperties` does (not the block's default state: use `BlockDef::default_state` for that).
    pub fn state_from_properties(
        &self,
        block: u32,
        props: &[(&str, &str)],
    ) -> Result<u32, RegistryError> {
        let Some(b) = self.block(block) else {
            return err(format!("no block {block}"));
        };
        let mut idx = vec![0u32; b.props.len()];
        for (k, v) in props {
            let Some(i) = b.props.iter().position(|p| p.name == *k) else {
                return err(format!("{} has no property {k}", b.name));
            };
            let Some(vi) = b.props[i].index_of(v) else {
                return err(format!("{}.{k} has no value {v}", b.name));
            };
            idx[i] = vi;
        }
        let mut data = 0u32;
        for (p, i) in b.props.iter().zip(&idx) {
            data = data * p.num_values() + i;
        }
        Ok(b.min_state + data)
    }

    /// The collision shape id of a state (`NO_SHAPE` when unknown).
    pub fn shape_id(&self, state: u32) -> u32 {
        self.state_shape
            .get(state as usize)
            .copied()
            .unwrap_or(NO_SHAPE)
    }
    /// The collision boxes of a state; `None` when its shape is unknown (prismarine: `shapes` undefined), `Some(&[])` when it has no collision.
    pub fn shapes(&self, state: u32) -> Option<&[Box6]> {
        self.shape_boxes(self.shape_id(state))
    }
    pub fn shape_boxes(&self, shape: u32) -> Option<&[Box6]> {
        let &(a, n) = self.shapes.get(shape as usize)?;
        Some(&self.boxes[a as usize..(a + n) as usize])
    }
    pub fn shape_count(&self) -> usize {
        self.shapes.len()
    }

    /// prismarine-block's `canHarvest(heldItemType)`: true for blocks any hand harvests; else the held item (falsy ids are no tool) must be listed.
    pub fn can_harvest(&self, block: &BlockDef, held: Option<u32>) -> bool {
        match &block.harvest_tools {
            None => true,
            Some(t) => held
                .filter(|&h| h != 0)
                .is_some_and(|h| t.binary_search(&h).is_ok()),
        }
    }

    // ---- items, entities and the other tables

    pub fn item(&self, id: u32) -> Option<&ItemDef> {
        self.items.get(id as usize).and_then(|b| b.as_ref())
    }
    pub fn item_id(&self, name: &str) -> Option<u32> {
        self.item_names.get(bare(name)).copied()
    }
    pub fn item_by_name(&self, name: &str) -> Option<&ItemDef> {
        self.item_id(name).and_then(|i| self.item(i))
    }
    pub fn item_count(&self) -> usize {
        self.items.len()
    }
    pub fn items(&self) -> impl Iterator<Item = &ItemDef> {
        self.items.iter().flatten()
    }
    pub fn entity(&self, id: u32) -> Option<&EntityDef> {
        self.entities.get(id as usize).and_then(|b| b.as_ref())
    }
    pub fn entity_id(&self, name: &str) -> Option<u32> {
        self.entity_names.get(bare(name)).copied()
    }
    pub fn entity_by_name(&self, name: &str) -> Option<&EntityDef> {
        self.entity_id(name).and_then(|i| self.entity(i))
    }
    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }
    pub fn entities(&self) -> impl Iterator<Item = &EntityDef> {
        self.entities.iter().flatten()
    }
    /// The legacy numeric enchantment table of minecraft-data (1.21 servers number theirs through the dynamic `enchantment` registry).
    pub fn enchantments(&self) -> &[EnchantDef] {
        &self.enchantments
    }
    pub fn enchantment_by_name(&self, name: &str) -> Option<&EnchantDef> {
        self.enchantment_names
            .get(bare(name))
            .map(|&i| &self.enchantments[i as usize])
    }
    /// Food by item id.
    pub fn food(&self, item: u32) -> Option<&FoodDef> {
        self.foods.get(&item)
    }
    pub fn foods(&self) -> impl Iterator<Item = &FoodDef> {
        let mut v: Vec<&FoodDef> = self.foods.values().collect();
        v.sort_by_key(|f| f.id);
        v.into_iter()
    }
    pub fn effects(&self) -> &[EffectDef] {
        &self.effects
    }
    /// By minecraft-data's capitalised name ("Haste"), the key prismarine's `effectsByName` uses.
    pub fn effect_by_name(&self, name: &str) -> Option<&EffectDef> {
        self.effect_names
            .get(name)
            .map(|&i| &self.effects[i as usize])
    }
    pub fn effect(&self, id: u32) -> Option<&EffectDef> {
        self.effects.iter().find(|e| e.id == id)
    }
    /// The biomes of minecraft-data. A server numbers its own biomes through the dynamic `worldgen/biome` registry: see [`Registry::biome_name`].
    pub fn biomes(&self) -> &[BiomeDef] {
        &self.biomes
    }
    pub fn biome_by_name(&self, name: &str) -> Option<&BiomeDef> {
        self.biome_names
            .get(bare(name))
            .map(|&i| &self.biomes[i as usize])
    }
    pub fn attributes(&self) -> &[AttributeDef] {
        &self.attributes
    }
    pub fn attribute_by_name(&self, name: &str) -> Option<&AttributeDef> {
        self.attribute_names
            .get(name)
            .map(|&i| &self.attributes[i as usize])
    }
    /// By the resource name the server sends ("minecraft:generic.movement_speed" or without the namespace).
    pub fn attribute_by_resource(&self, resource: &str) -> Option<&AttributeDef> {
        self.attribute_resources
            .get(bare(resource))
            .map(|&i| &self.attributes[i as usize])
    }
    /// minecraft-data's tool multipliers of a block material: (item id, multiplier) pairs, ascending ids.
    pub fn material(&self, name: &str) -> Option<&[(u32, f64)]> {
        self.material_names
            .get(name)
            .map(|&i| self.materials[i as usize].1.as_slice())
    }
    pub fn material_names(&self) -> impl Iterator<Item = &str> {
        self.materials.iter().map(|m| m.0.as_str())
    }
    /// The multiplier of `material` for the held item, `None` when it has none.
    pub fn tool_multiplier(&self, material: &str, item: u32) -> Option<f64> {
        self.material(material)?
            .iter()
            .find(|&&(i, _)| i == item)
            .map(|&(_, m)| m)
    }
    /// The recipes whose result is `item` (minecraft-data's `recipes[item]`).
    pub fn recipes_for(&self, item: u32) -> &[Recipe] {
        self.recipe_keys
            .get(&item)
            .map_or(&[], |&i| self.recipes[i as usize].1.as_slice())
    }
    /// Every result key in file order with its recipes.
    pub fn recipes(&self) -> impl Iterator<Item = (u32, &[Recipe])> {
        self.recipes.iter().map(|(k, v)| (*k, v.as_slice()))
    }

    // ---- the server's data

    /// A dynamic registry the server sent ("dimension_type", "worldgen/biome", "enchantment", "damage_type", ...).
    pub fn dynamic(&self, registry: &str) -> Option<&DynRegistry> {
        self.dynamic.get(bare(registry))
    }
    pub fn tags(&self) -> &TagTable {
        &self.tags
    }
    /// The name of biome `idx` as the server numbers it, else (no server data yet) minecraft-data's table.
    pub fn biome_name(&self, idx: u32) -> Option<&str> {
        match self.dynamic("worldgen/biome") {
            Some(d) => d.name(idx),
            None => self
                .biomes
                .iter()
                .find(|b| b.id == idx)
                .map(|b| b.name.as_str()),
        }
    }
    /// A `dimension_type` entry by its position in the server's registry.
    pub fn dimension_type(&self, idx: u32) -> Option<DimensionType> {
        self.dynamic("dimension_type")?
            .entries
            .get(idx as usize)?
            .data
            .as_deref()
            .and_then(DimensionType::from_nbt)
    }
    /// A `dimension_type` entry by key ("minecraft:overworld").
    pub fn dimension_type_by_name(&self, name: &str) -> Option<DimensionType> {
        let d = self.dynamic("dimension_type")?;
        self.dimension_type(d.index_of(name)?)
    }
}
