//! Unit W5: StructureTemplate placement. The templates of the jar (data/wgt-1.21.1.bin by gen_wgs.py) loaded as StructureTemplate.load
//! sorts them (full blocks, other blocks, block entities, each by y, x, z), StructurePlaceSettings, StructureTemplate.placeInWorld (palette
//! pick, processBlockInfos with every processor type of 1.21.1, the box clip, the barrier before a block entity, waterlogging with the
//! LiquidBlockContainer loop, updateShapeAtEdge and Block.updateFromNeighbourShapes unless the shape is known, entities), filterBlocks,
//! and BlockState.mirror / rotate.
use super::simple::transform;
use super::{data, BB};
use crate::json::J;
use crate::nbt::N;
use crate::wg::feature::bs::{bs, Dir as D, S, F_LAVA, F_SOURCE, F_WATER};
use crate::wg::feature::place::{IntP, Rule};
use crate::wg::feature::region::{Hm, World};
use crate::wg::rand::{get_seed, Rng};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const BIN: &[u8] = include_bytes!("../../../data/wgt-1.21.1.bin");

/// A StructureBlockInfo: position in the template (or in the world once processed), state, block entity data.
#[derive(Clone, Debug)]
pub struct Info { pub pos: [i32; 3], pub s: S, pub nbt: Option<N> }
impl Info {
    /// StructureBlockInfo.equals (the record's fields).
    pub fn same(&self, o: &Info) -> bool {
        self.pos == o.pos && self.s == o.s && match (&self.nbt, &o.nbt) { (None, None) => true, (Some(a), Some(b)) => crate::nbt::same(a, b, 0.0), _ => false }
    }
}
/// A StructureTemplate: size, palettes (each a block list in load order), entities (pos, blockPos, nbt).
pub struct Template { pub size: [i32; 3], pub palettes: Vec<Vec<Info>>, pub entities: Vec<([f64; 3], [i32; 3], N)> }

fn index() -> &'static HashMap<String, (usize, usize)> {
    static I: std::sync::OnceLock<HashMap<String, (usize, usize)>> = std::sync::OnceLock::new();
    I.get_or_init(|| {
        let mut m = HashMap::new();
        if BIN.get(0..4) != Some(b"WGT1".as_slice()) { return m; }
        let rd = |p: usize, n: usize| -> usize { BIN.get(p..p + n).map_or(0, |b| b.iter().fold(0usize, |a, &x| a << 8 | x as usize)) };
        let n = rd(4, 4);
        let mut p = 8;
        for _ in 0..n {
            let l = rd(p, 2);
            let name = String::from_utf8_lossy(BIN.get(p + 2..p + 2 + l).unwrap_or(&[])).into_owned();
            let len = rd(p + 2 + l, 4);
            m.insert(name, (p + 6 + l, len));
            p += 6 + l + len;
        }
        m
    })
}
/// A block state from its NBT form (NbtUtils.readBlockState: Name and Properties; unknown values keep the default).
pub fn state_of(n: &N) -> S {
    let b = bs();
    let Some(mut s) = b.block(n.get("Name").map_or("", |x| x.str())) else { return b.air };
    if let Some(N::Comp(p)) = n.get("Properties") { for (k, v) in p { s = b.set(s, k, v.str()); } }
    s
}
/// Blocks with BlockBehaviour.Properties.dynamicShape.
const DYNAMIC: &[&str] = &["moving_piston", "bamboo", "scaffolding", "powder_snow", "pointed_dripstone", "big_dripleaf"];
/// !hasDynamicShape && isCollisionShapeFullBlock.
fn full_block(s: S) -> bool {
    let b = bs();
    if DYNAMIC.contains(&b.name(s)) { return false; }
    let Some(bl) = b.d.blocks.get(s as usize) else { return false };
    b.d.shapes.get(bl.coll as usize).map_or(false, |v| v.len() == 1 && v[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}
fn load(raw: &[u8]) -> Option<Template> {
    let t = crate::nbt::parse(&crate::inflate::inflate(raw).ok()?).ok()?;
    let ints = |n: Option<&N>| -> [i32; 3] { let l = n.map_or(&[][..], |x| x.list()); [0, 1, 2].map(|i| l.get(i).map_or(0, |v| v.int() as i32)) };
    let size = ints(t.get("size"));
    let pals: Vec<&[N]> = match t.get("palettes") { Some(p) => p.list().iter().map(|l| l.list()).collect(), None => vec![t.get("palette").map_or(&[][..], |p| p.list())] };
    let blocks = t.get("blocks").map_or(&[][..], |b| b.list());
    let mut palettes = vec![];
    for pal in pals {
        let states: Vec<S> = pal.iter().map(state_of).collect();
        let (mut full, mut other, mut be) = (vec![], vec![], vec![]);
        for b in blocks {
            let s = states.get(b.get("state").map_or(0, |x| x.int()) as usize).copied().unwrap_or(bs().air);
            let i = Info { pos: ints(b.get("pos")), s, nbt: b.get("nbt").cloned() };
            if i.nbt.is_some() { be.push(i) } else if full_block(s) { full.push(i) } else { other.push(i) }
        }
        for l in [&mut full, &mut other, &mut be] { l.sort_by_key(|i| (i.pos[1], i.pos[0], i.pos[2])); }
        full.extend(other);
        full.extend(be);
        palettes.push(full);
    }
    let mut entities = vec![];
    for e in t.get("entities").map_or(&[][..], |x| x.list()) {
        let pl = e.get("pos").map_or(&[][..], |x| x.list());
        let pos = [0, 1, 2].map(|i| if let Some(N::Double(d)) = pl.get(i) { *d } else { 0.0 });
        if let Some(n) = e.get("nbt") { entities.push((pos, ints(e.get("blockPos")), n.clone())); }
    }
    Some(Template { size, palettes, entities })
}
/// StructureTemplateManager.getOrCreate (cached).
pub fn template(name: &str) -> Option<Arc<Template>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, Arc<Template>>>> = std::sync::OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(m) = c.lock() { if let Some(t) = m.get(name) { return Some(t.clone()); } }
    let &(o, l) = index().get(name)?;
    let t = Arc::new(load(BIN.get(o..o + l)?)?);
    if let Ok(mut m) = c.lock() { m.insert(name.to_string(), t.clone()); }
    Some(t)
}

// ---------------------------------------------------------------- BlockState.rotate / mirror

const HD: [&str; 4] = ["north", "east", "south", "west"];
/// Rotation.rotate(direction) by ordinal (NONE, CLOCKWISE_90, CLOCKWISE_180, COUNTERCLOCKWISE_90).
pub fn rot_dir(d: &str, rot: u8) -> &str { match HD.iter().position(|x| *x == d) { Some(i) => HD[(i + rot as usize) % 4], None => d } }
/// Mirror.mirror(direction) by ordinal (NONE, LEFT_RIGHT, FRONT_BACK).
pub fn mirror_dir(d: &str, m: u8) -> &str {
    match (m, d) { (1, "north") => "south", (1, "south") => "north", (2, "east") => "west", (2, "west") => "east", _ => d }
}
const RAILS: [&str; 10] = ["north_south", "east_west", "ascending_east", "ascending_west", "ascending_north", "ascending_south", "south_east", "south_west", "north_west", "north_east"];
fn rail_map(v: &str, f: &dyn Fn(&str) -> String) -> String {
    let t: Vec<String> = v.split('_').map(|x| if x == "ascending" { x.to_string() } else { f(x) }).collect();
    let a = t.join("_");
    if RAILS.contains(&a.as_str()) { return a; }
    if t.len() == 2 { let b = format!("{}_{}", t[1], t[0]); if RAILS.contains(&b.as_str()) { return b; } }
    v.to_string()
}
/// BlockState.rotate(rotation): facing, the four connection properties, axis, rotation (16 steps), rail shapes.
pub fn rotate(s: S, rot: u8) -> S {
    if rot == 0 { return s; }
    let b = bs();
    let props = b.d.props_of_state(s);
    let mut o = s;
    for (k, v) in &props {
        match k.as_str() {
            "facing" => o = b.set(o, k, rot_dir(v, rot)),
            "north" | "east" | "south" | "west" => o = b.set(o, rot_dir(k, rot), v),
            "axis" if rot % 2 == 1 => o = b.set(o, k, match v.as_str() { "x" => "z", "z" => "x", x => x }),
            "rotation" => if let Ok(r) = v.parse::<i32>() { o = b.set(o, k, &((r + rot as i32 * 4) % 16).to_string()) },
            "shape" if b.tag(s, "minecraft:rails") => o = b.set(o, k, &rail_map(v, &|x| rot_dir(x, rot).to_string())),
            _ => {}
        }
    }
    o
}
/// BlockState.mirror(mirror): the blocks that implement it (facing blocks by rotating, connections, rotation, rails, chest type, door hinge;
/// stairs keep their shape and turn by 180 only when facing along the mirrored axis, else unchanged as StairBlock.mirror does).
pub fn mirror(s: S, m: u8) -> S {
    if m == 0 { return s; }
    let b = bs();
    let props = b.d.props_of_state(s);
    let name = b.name(s).to_string();
    let get = |k: &str| props.iter().find(|e| e.0 == k).map(|e| e.1.clone());
    if b.tag(s, "minecraft:stairs") {
        let f = get("facing").unwrap_or_default();
        let along = if m == 1 { f == "north" || f == "south" } else { f == "east" || f == "west" };
        if !along { return s; }
        let o = rotate(s, 2);
        let sh = get("shape").unwrap_or_default();
        let swapped = match sh.as_str() { "inner_left" => "inner_right", "inner_right" => "inner_left", "outer_left" => "outer_right", "outer_right" => "outer_left", x => x };
        return b.set(o, "shape", swapped);
    }
    let mut o = s;
    for (k, v) in &props {
        match k.as_str() {
            "facing" => o = b.set(o, k, mirror_dir(v, m)),
            "north" | "east" | "south" | "west" => o = b.set(o, mirror_dir(k, m), v),
            "rotation" => if let Ok(r) = v.parse::<i32>() {
                // Mirror.mirror(rotation, 16)
                let (j, kk) = (16, 8);
                let l = if r > kk { r - j } else { r };
                o = b.set(o, k, &(if m == 2 { (j - l) % j } else { (kk - l + j) % j }).to_string());
            },
            "shape" if b.tag(s, "minecraft:rails") => o = b.set(o, k, &rail_map(v, &|x| mirror_dir(x, m).to_string())),
            _ => {}
        }
    }
    if name == "chest" || name == "trapped_chest" {
        if let Some(t) = get("type") { o = b.set(o, "type", match t.as_str() { "left" => "right", "right" => "left", x => x }); }
    }
    if b.tag(s, "minecraft:doors") { if let Some(h) = get("hinge") { o = b.set(o, "hinge", if h == "left" { "right" } else { "left" }); } }
    o
}

// ---------------------------------------------------------------- processors

/// A PosRuleTest.
#[derive(Clone, Debug)]
pub enum PosTest { True, Linear { min_c: f32, max_c: f32, min_d: i32, max_d: i32 }, Axis { min_c: f32, max_c: f32, min_d: i32, max_d: i32, axis: u8 } }
/// A ProcessorRule (the block entity modifier only touches the NBT; AppendLoot draws a long from the rule's random).
#[derive(Clone, Debug)]
pub struct PRule { pub input: Rule, pub loc: Rule, pub pos: PosTest, pub out: S, pub modifier: J }
/// A StructureProcessor.
#[derive(Clone, Debug)]
pub enum Proc {
    Ignore(Vec<S>), Rule(Vec<PRule>), Rot { blocks: Option<Vec<S>>, integrity: f32 }, Gravity { hm: Hm, off: i32 }, Age(f32), Blackstone,
    LavaSubmerged, Protected(String), Capped { delegate: Box<Proc>, limit: IntP }, Jigsaw, Nop,
}
fn lerp_clamped(a: f32, b: f32, t: f32) -> f32 { if t < 0.0 { a } else if t > 1.0 { b } else { a + t * (b - a) } }
fn inverse_lerp(x: f32, a: f32, b: f32) -> f32 { (x - a) / (b - a) }
impl PosTest {
    fn parse(j: &J) -> PosTest {
        let f = |k: &str, d: f64| if j.get(k).is_null() { d } else { j.get(k).f() };
        let (min_c, max_c, min_d, max_d) = (f("min_chance", 0.0) as f32, f("max_chance", 0.0) as f32, f("min_dist", 0.0) as i32, f("max_dist", 0.0) as i32);
        match j.get("predicate_type").s() {
            "minecraft:linear_pos" => PosTest::Linear { min_c, max_c, min_d, max_d },
            "minecraft:axis_aligned_linear_pos" => PosTest::Axis { min_c, max_c, min_d, max_d, axis: match j.get("axis").s() { "x" => 0, "z" => 2, _ => 1 } },
            _ => PosTest::True,
        }
    }
    fn test(&self, p2: [i32; 3], p3: [i32; 3], r: &mut Rng) -> bool {
        match *self {
            PosTest::True => true,
            PosTest::Linear { min_c, max_c, min_d, max_d } => {
                let i = (p2[0] - p3[0]).abs() + (p2[1] - p3[1]).abs() + (p2[2] - p3[2]).abs();
                r.next_float() <= lerp_clamped(min_c, max_c, inverse_lerp(i as f32, min_d as f32, max_d as f32))
            }
            PosTest::Axis { min_c, max_c, min_d, max_d, axis } => {
                let i = (p2[axis as usize] - p3[axis as usize]).abs();
                r.next_float() <= lerp_clamped(min_c, max_c, inverse_lerp(i as f32, min_d as f32, max_d as f32))
            }
        }
    }
}
fn holder_set(j: &J) -> Vec<S> { crate::wg::feature::place::blocks_of(j) }
impl Proc {
    pub fn parse(j: &J) -> Proc {
        let b = bs();
        match j.get("processor_type").s() {
            "minecraft:block_ignore" => Proc::Ignore(j.get("blocks").arr().iter().map(|e| b.parse(e)).collect()),
            "minecraft:rule" => Proc::Rule(j.get("rules").arr().iter().map(|r| PRule {
                input: Rule::parse(r.get("input_predicate")), loc: Rule::parse(r.get("location_predicate")),
                pos: if r.get("position_predicate").is_null() { PosTest::True } else { PosTest::parse(r.get("position_predicate")) },
                out: b.parse(r.get("output_state")), modifier: r.get("block_entity_modifier").clone() }).collect()),
            "minecraft:block_rot" => Proc::Rot { blocks: if j.get("rottable_blocks").is_null() { None } else { Some(holder_set(j.get("rottable_blocks"))) }, integrity: j.get("integrity").f() as f32 },
            "minecraft:gravity" => Proc::Gravity { hm: Hm::parse(j.get("heightmap").s()).unwrap_or(Hm::WorldSurfaceWg), off: j.get("offset").i() as i32 },
            "minecraft:block_age" => Proc::Age(j.get("mossiness").f() as f32),
            "minecraft:blackstone_replace" => Proc::Blackstone,
            "minecraft:lava_submerged_block" => Proc::LavaSubmerged,
            "minecraft:protected_blocks" => Proc::Protected(j.get("value").s().trim_start_matches('#').to_string()),
            "minecraft:capped" => Proc::Capped { delegate: Box::new(Proc::parse(j.get("delegate"))), limit: IntP::parse(j.get("limit")) },
            "minecraft:jigsaw_replacement" => Proc::Jigsaw,
            _ => Proc::Nop,
        }
    }
    /// A processor list: an id of worldgen/processor_list, an inline {"processors": [...]} or a list.
    pub fn list(j: &J) -> Vec<Proc> {
        let l = match j { J::Str(id) => data().get("processor_lists").get(id).get("processors"), J::Arr(_) => j, _ => j.get("processors") };
        l.arr().iter().map(Proc::parse).collect()
    }
    /// StructureProcessor.processBlock(level, pos (template position), pivot, original info, current info, settings).
    fn process(&self, w: &mut World, _pos: [i32; 3], pivot: [i32; 3], orig: &Info, cur: Info, st: &mut Settings) -> Option<Info> {
        let b = bs();
        let wp = (cur.pos[0], cur.pos[1], cur.pos[2]);
        match self {
            Proc::Nop => Some(cur),
            Proc::Ignore(l) => if l.iter().any(|&x| b.is(cur.s, x)) { None } else { Some(cur) },
            Proc::Rule(rules) => {
                let mut r = Rng::legacy(get_seed(cur.pos[0], cur.pos[1], cur.pos[2]));
                let here = w.get(wp);
                for ru in rules {
                    if ru.input.test(cur.s, &mut r) && ru.loc.test(here, &mut r) && ru.pos.test(cur.pos, pivot, &mut r) {
                        let nbt = modify(&ru.modifier, &mut r, cur.nbt.clone());
                        return Some(Info { pos: cur.pos, s: ru.out, nbt });
                    }
                }
                Some(cur)
            }
            Proc::Rot { blocks, integrity } => {
                let f = st.with_rng(cur.pos, |r| r.next_float());
                let rot = blocks.as_ref().map_or(true, |l| l.iter().any(|&x| b.is(orig.s, x)));
                if rot && !(f <= *integrity) { None } else { Some(cur) }
            }
            Proc::Gravity { hm, off } => {
                let i = w.height(*hm, cur.pos[0], cur.pos[2]) + off;
                Some(Info { pos: [cur.pos[0], i + orig.pos[1], cur.pos[2]], s: cur.s, nbt: cur.nbt })
            }
            Proc::Age(m) => { let s = st.with_rng(cur.pos, |r| age(*m, cur.s, r)); Some(match s { Some(s) => Info { s, ..cur }, None => cur }) }
            Proc::Blackstone => Some(Info { s: blackstone(cur.s), ..cur }),
            Proc::LavaSubmerged => {
                let lava = b.name(w.get(wp)) == "lava";
                if lava && !full_shape(cur.s) { Some(Info { s: b.lava, ..cur }) } else { Some(cur) }
            }
            Proc::Protected(t) => if b.tag(w.get(wp), &format!("minecraft:{}", t.trim_start_matches("minecraft:"))) { None } else { Some(cur) },
            Proc::Capped { .. } => Some(cur),
            Proc::Jigsaw => {
                if b.name(cur.s) != "jigsaw" { return Some(cur); }
                let Some(n) = &cur.nbt else { return Some(cur) };
                let fs = n.get("final_state").map_or("", |x| x.str());
                let s = b.from_str(fs.split('{').next().unwrap_or(fs))?;
                if b.name(s) == "structure_void" { None } else { Some(Info { pos: cur.pos, s, nbt: None }) }
            }
        }
    }
    /// StructureProcessor.finalizeProcessing (CappedProcessor only).
    fn finalize(&self, w: &mut World, pos: [i32; 3], pivot: [i32; 3], orig: &[Info], mut cur: Vec<Info>, st: &mut Settings) -> Vec<Info> {
        let Proc::Capped { delegate, limit } = self else { return cur };
        if limit.max() == 0 || cur.is_empty() || orig.len() != cur.len() { return cur; }
        let mut r = Rng::legacy(w.wg.rs.seed).fork_positional().at(pos[0], pos[1], pos[2]);
        let i = limit.sample(&mut r).min(cur.len() as i32);
        if i < 1 { return cur; }
        let mut idx: Vec<usize> = (0..cur.len()).collect();
        crate::wg::feature::place::shuffle(&mut idx, &mut r);
        let mut j = 0;
        for k in idx {
            if j >= i { break; }
            let c = cur[k].clone();
            if let Some(n) = delegate.process(w, pos, pivot, &orig[k], c.clone(), st) {
                if !n.same(&c) { j += 1; cur[k] = n; }
            }
        }
        cur
    }
}
/// RuleBlockEntityModifier.apply: AppendLoot draws the loot table seed.
fn modify(m: &J, r: &mut Rng, nbt: Option<N>) -> Option<N> {
    match m.get("type").s() {
        "minecraft:append_loot" => {
            let mut n = nbt.unwrap_or(N::Comp(vec![]));
            n.put("LootTable", N::Str(m.get("loot_table").s().to_string()));
            n.put("LootTableSeed", N::Long(r.next_long()));
            Some(n)
        }
        "minecraft:clear" => Some(N::Comp(vec![])),
        "minecraft:append_static" => nbt,
        _ => nbt,
    }
}
/// Block.isShapeFullBlock(state.getShape(...)): the outline shape is the unit cube.
fn full_shape(s: S) -> bool {
    let b = bs();
    let Some(bl) = b.d.blocks.get(s as usize) else { return false };
    b.d.shapes.get(bl.aim as usize).map_or(false, |v| v.len() == 1 && v[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}
/// BlockState.isSolidRender: canOcclude and a full-cube occlusion shape (the dumped faces when the block uses its shape for light
/// occlusion, else its outline shape). bs's F_SOLID_RENDER misses the second case (stone has no dumped faces): unit-W5.md.
pub fn solid_render(s: S) -> bool {
    let b = bs();
    let f = b.d.fact(s);
    if !f.can_occlude { return false; }
    if f.occ != 0 { return b.d.occ.get(f.occ as usize).map_or(false, |o| o.iter().all(|face| face.iter().all(|&w| w == u64::MAX))); }
    full_shape(s)
}
/// BlockAgeProcessor.
fn age(m: f32, s: S, r: &mut Rng) -> Option<S> {
    let b = bs();
    let n = b.name(s);
    let rand_stairs = |r: &mut Rng, block: &str| -> S {
        let d = ["north", "east", "south", "west"][r.next_int_b(4) as usize];
        let h = ["top", "bottom"][r.next_int_b(2) as usize];
        b.set(b.set(b.id(block), "facing", d), "half", h)
    };
    let pick = |r: &mut Rng, a: &[S], c: &[S]| -> S { if r.next_float() < m { c[r.next_int_b(c.len() as i32) as usize] } else { a[r.next_int_b(a.len() as i32) as usize] } };
    if n == "stone_bricks" || n == "stone" || n == "chiseled_stone_bricks" {
        if r.next_float() >= 0.5 { return None; }
        let a = [b.id("cracked_stone_bricks"), rand_stairs(r, "stone_brick_stairs")];
        let c = [b.id("mossy_stone_bricks"), rand_stairs(r, "mossy_stone_brick_stairs")];
        Some(pick(r, &a, &c))
    } else if b.tag(s, "minecraft:stairs") {
        let (f, h) = (b.get(s, "facing").unwrap_or_default(), b.get(s, "half").unwrap_or_default());
        if r.next_float() >= 0.5 { return None; }
        let a = [b.id("stone_slab"), b.id("stone_brick_slab")];
        let c = [b.set(b.set(b.id("mossy_stone_brick_stairs"), "facing", &f), "half", &h), b.id("mossy_stone_brick_slab")];
        Some(pick(r, &a, &c))
    } else if b.tag(s, "minecraft:slabs") {
        if r.next_float() < m { Some(b.id("mossy_stone_brick_slab")) } else { None }
    } else if b.tag(s, "minecraft:walls") {
        if r.next_float() < m { Some(b.id("mossy_stone_brick_wall")) } else { None }
    } else if n == "obsidian" {
        if r.next_float() < 0.15 { Some(b.id("crying_obsidian")) } else { None }
    } else { None }
}
/// BlackstoneReplaceProcessor.
fn blackstone(s: S) -> S {
    let b = bs();
    let to = match b.name(s) {
        "cobblestone" | "mossy_cobblestone" => "blackstone", "stone" => "polished_blackstone", "stone_bricks" | "mossy_stone_bricks" => "polished_blackstone_bricks",
        "cobblestone_stairs" | "mossy_cobblestone_stairs" => "blackstone_stairs", "stone_stairs" => "polished_blackstone_stairs",
        "stone_brick_stairs" | "mossy_stone_brick_stairs" => "polished_blackstone_brick_stairs", "cobblestone_slab" | "mossy_cobblestone_slab" => "blackstone_slab",
        "smooth_stone_slab" | "stone_slab" => "polished_blackstone_slab", "stone_brick_slab" | "mossy_stone_brick_slab" => "polished_blackstone_brick_slab",
        "stone_brick_wall" | "mossy_stone_brick_wall" => "polished_blackstone_brick_wall", "cobblestone_wall" | "mossy_cobblestone_wall" => "blackstone_wall",
        "chiseled_stone_bricks" => "chiseled_polished_blackstone", "cracked_stone_bricks" => "cracked_polished_blackstone_bricks", "iron_bars" => "chain",
        _ => return s,
    };
    let mut o = b.id(to);
    for k in ["facing", "half", "type"] { if let Some(v) = b.get(s, k) { o = b.set(o, k, &v); } }
    o
}

// ---------------------------------------------------------------- StructurePlaceSettings and placeInWorld

/// StructurePlaceSettings.
pub struct Settings {
    pub mirror: u8, pub rot: u8, pub pivot: [i32; 3], pub bb: Option<BB>, pub ignore_entities: bool, pub waterlog: bool,
    pub random: Option<Rng>, pub procs: Vec<Proc>, pub known_shape: bool,
    /// setFinalizeEntities (unit W9: the template entities' finalizeSpawn; SinglePoolElement sets it).
    pub finalize: bool,
}
impl Default for Settings {
    fn default() -> Settings { Settings { mirror: 0, rot: 0, pivot: [0; 3], bb: None, ignore_entities: false, waterlog: true, random: None, procs: vec![], known_shape: false, finalize: false } }
}
impl Settings {
    /// getRandom(pos): the settings' random, else RandomSource.create(Mth.getSeed(pos)).
    pub fn with_rng<T>(&mut self, p: [i32; 3], f: impl FnOnce(&mut Rng) -> T) -> T {
        match self.random.as_mut() { Some(r) => f(r), None => f(&mut Rng::legacy(get_seed(p[0], p[1], p[2]))) }
    }
}
fn inside(b: &BB, p: [i32; 3]) -> bool { p[0] >= b[0] && p[0] <= b[3] && p[1] >= b[1] && p[1] <= b[4] && p[2] >= b[2] && p[2] <= b[5] }
fn tp(p: [i32; 3]) -> (i32, i32, i32) { (p[0], p[1], p[2]) }

/// What placement leaves beside the blocks: entities (id, position, how the level makes it) and block entities (position and data).
#[derive(Default, Debug)]
pub struct Sink { pub entities: Vec<(String, [f64; 3], How)>, pub block_entities: Vec<([i32; 3], N)> }
/// How a piece's entity is made when its chunk joins the level (unit W9; the draws of finalizeSpawn and of a marker's count are the
/// WorldGenRegion's random of the chunk being decorated, which the server holds: serve/wgen_w9.rs).
#[derive(Clone, Debug)]
pub enum How {
    /// EntityType.create, moveTo(pos, 0, 0), setPersistenceRequired when `persist`, finalizeSpawn(STRUCTURE) when `finalize`; `hut`: the
    /// swamp hut's cat (Cat.finalizeSpawn: inside a structure of CATS_SPAWN_AS_BLACK).
    Plain { finalize: bool, persist: bool, hut: bool },
    /// StructureTemplate.placeEntities: the template's tag with Pos set, UUID removed and Rotation the rotated / mirrored yaw;
    /// finalizeSpawn(STRUCTURE) when the settings finalize entities (SinglePoolElement: the jigsaw pieces).
    Template { nbt: N, finalize: bool },
    /// WoodlandMansionPiece.handleDataMarker's mobs ("Mage", "Warrior", "Group of Allays": nextInt(3) + 1 allays from the region's random).
    Marker(String),
    /// EntityType.create and setPos only (EndCityPiece's "Sentry" shulker: no finalizeSpawn; its yaw is LivingEntity's Math.random).
    Bare,
}
impl Default for How { fn default() -> How { How::Plain { finalize: true, persist: true, hut: false } } }
/// Entity.rotate(rotation) + Entity.mirror(mirror) - getYRot, as StructureTemplate.placeEntities turns a template entity's yaw.
pub fn turn_yaw(y: f32, rot: u8, mirror: u8) -> f32 {
    let wrap = |f: f32| { let mut g = f % 360.0; if g >= 180.0 { g -= 360.0; } if g < -180.0 { g += 360.0; } g };
    let f = wrap(y);
    let r = match rot { 2 => f + 180.0, 3 => f + 270.0, 1 => f + 90.0, _ => f };
    let m = match mirror { 2 => -f, 1 => 180.0 - f, _ => f };
    r + m - y
}

/// StructureTemplate.processBlockInfos.
pub fn process_infos(w: &mut World, pos: [i32; 3], pivot: [i32; 3], st: &mut Settings, list: &[Info]) -> Vec<Info> {
    let mut orig = vec![];
    let mut out = vec![];
    let procs = std::mem::take(&mut st.procs);
    for i in list {
        let p = transform(i.pos, st.mirror, st.rot, st.pivot);
        let mut cur = Some(Info { pos: [p[0] + pos[0], p[1] + pos[1], p[2] + pos[2]], s: i.s, nbt: i.nbt.clone() });
        for pr in &procs { let Some(c) = cur else { break }; cur = pr.process(w, pos, pivot, i, c, st); }
        if let Some(c) = cur { out.push(c); orig.push(i.clone()); }
    }
    for pr in &procs { out = pr.finalize(w, pos, pivot, &orig, out, st); }
    st.procs = procs;
    out
}
fn fluid_source(s: S) -> bool { bs().has(s, F_SOURCE) }
fn water_source(s: S) -> bool { let b = bs(); b.has(s, F_WATER) && b.has(s, F_SOURCE) }
/// SimpleWaterloggedBlock.placeLiquid: waterlogged when the fluid is a water source.
fn place_liquid(w: &mut World, p: (i32, i32, i32), s: S, fluid_state: S) -> bool {
    let b = bs();
    if b.get_str(s, "waterlogged") == Some("false") && water_source(fluid_state) { w.set(p, b.set_bool(s, "waterlogged", true)); return true; }
    false
}
fn liquid_container(s: S) -> bool { let b = bs(); b.has_prop(s, "waterlogged") || matches!(b.name(s), "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") }

/// StructureTemplate.placeInWorld(level, pos, pivot, settings, random, flags): true when anything could be placed.
pub fn place_in_world(t: &Template, w: &mut World, pos: [i32; 3], pivot: [i32; 3], st: &mut Settings, r: &mut Rng, sink: &mut Sink) -> bool {
    if t.palettes.is_empty() { return false; }
    let n = t.palettes.len() as i32;
    let pi = st.with_rng(pos, |r| r.next_int_b(n)) as usize;
    let list = &t.palettes[pi];
    if (list.is_empty() && (st.ignore_entities || t.entities.is_empty())) || t.size.iter().any(|&v| v < 1) { return false; }
    let b = bs();
    let infos = process_infos(w, pos, pivot, st, list);
    let (mut l2, mut l3, mut placed): (Vec<(i32, i32, i32)>, Vec<(i32, i32, i32)>, Vec<(i32, i32, i32)>) = (vec![], vec![], vec![]);
    for i in infos {
        if let Some(bb) = &st.bb { if !inside(bb, i.pos) { continue; } }
        let p = tp(i.pos);
        let fluid = if st.waterlog { Some(w.get(p)) } else { None };
        let s = rotate(mirror(i.s, st.mirror), st.rot);
        if i.nbt.is_some() { w.set(p, b.id("barrier")); }
        if w.set(p, s) {
            placed.push(p);
            if let Some(n) = &i.nbt {
                let mut n = n.clone();
                // a RandomizableContainer gets LootTableSeed from the placement's random
                let name = b.name(s);
                if matches!(name, "chest" | "trapped_chest" | "barrel" | "decorated_pot" | "crafter" | "hopper" | "dispenser" | "dropper") || name.ends_with("shulker_box") {
                    n.put("LootTableSeed", N::Long(r.next_long()));
                }
                sink.block_entities.push((i.pos, n));
            }
            if let Some(f) = fluid {
                if fluid_source(s) { l3.push(p); } else if liquid_container(s) {
                    place_liquid(w, p, s, f);
                    if !fluid_source(f) { l2.push(p); }
                }
            }
        }
    }
    let dirs = [D::Up, D::North, D::East, D::South, D::West];
    let mut changed = true;
    while changed && !l2.is_empty() {
        changed = false;
        let mut k = 0;
        while k < l2.len() {
            let p = l2[k];
            let mut f2 = w.get(p);
            for d in dirs {
                if fluid_source(f2) { break; }
                let o = d.off();
                let q = (p.0 + o.0, p.1 + o.1, p.2 + o.2);
                let f3 = w.get(q);
                if fluid_source(f3) && !l3.contains(&q) { f2 = f3; }
            }
            if fluid_source(f2) {
                let s2 = w.get(p);
                if liquid_container(s2) { place_liquid(w, p, s2, f2); changed = true; l2.remove(k); continue; }
            }
            k += 1;
        }
    }
    if !placed.is_empty() && !st.known_shape {
        let set: std::collections::HashSet<(i32, i32, i32)> = placed.iter().copied().collect();
        // updateShapeAtEdge: every face of the placed cells that borders a cell not placed
        for &p in &placed {
            for d in crate::wg::feature::bs::DIRS {
                let o = d.off();
                let q = (p.0 + o.0, p.1 + o.1, p.2 + o.2);
                if set.contains(&q) { continue; }
                let (s1, s2) = (w.get(p), w.get(q));
                let s3 = update_shape(w, s1, d, s2, p);
                if s3 != s1 { w.set(p, s3); }
                let s4 = update_shape(w, s2, d.opp(), s3, q);
                if s4 != s2 { w.set(q, s4); }
            }
        }
        // Block.updateFromNeighbourShapes (UPDATE_SHAPE_ORDER: west, east, north, south, down, up)
        for &p in &placed {
            let s0 = w.get(p);
            let mut s = s0;
            for d in [D::West, D::East, D::North, D::South, D::Down, D::Up] {
                let o = d.off();
                let q = (p.0 + o.0, p.1 + o.1, p.2 + o.2);
                s = update_shape(w, s, d, w.get(q), p);
            }
            if s != s0 { w.set(p, s); }
        }
    }
    if !st.ignore_entities {
        for (ep, bp, nbt) in &t.entities {
            let q = transform(*bp, st.mirror, st.rot, st.pivot);
            let q = [q[0] + pos[0], q[1] + pos[1], q[2] + pos[2]];
            if st.bb.as_ref().map_or(true, |bb| inside(bb, q)) {
                let v = transform_vec(*ep, st.mirror, st.rot, st.pivot);
                let at = [v[0] + pos[0] as f64, v[1] + pos[1] as f64, v[2] + pos[2] as f64];
                // the tag as createEntityIgnoreException loads it: Pos set, UUID removed; the yaw moveTo gives it after rotate / mirror
                let mut n = nbt.clone();
                n.put("Pos", N::List(at.iter().map(|&x| N::Double(x)).collect()));
                n.remove("UUID");
                let fl = |x: Option<&N>| match x { Some(N::Float(f)) => *f, Some(N::Double(f)) => *f as f32, Some(o) => o.int() as f32, None => 0.0 };
                let rot = nbt.get("Rotation").map_or(&[][..], |l| l.list());
                let (y0, pitch) = (fl(rot.first()), fl(rot.get(1)));
                n.put("Rotation", N::List(vec![N::Float(turn_yaw(y0, st.rot, st.mirror)), N::Float(pitch)]));
                sink.entities.push((nbt.get("id").map_or("", |x| x.str()).to_string(), at, How::Template { nbt: n, finalize: st.finalize }));
            }
        }
    }
    true
}
/// StructureTemplate.transform(Vec3, mirror, rotation, pivot).
pub fn transform_vec(v: [f64; 3], m: u8, rot: u8, pivot: [i32; 3]) -> [f64; 3] {
    let (mut d, e, mut f) = (v[0], v[1], v[2]);
    match m { 1 => f = 1.0 - f, 2 => d = 1.0 - d, _ => {} }
    let (i, j) = (pivot[0] as f64, pivot[2] as f64);
    match rot { 3 => [i - j + f, e, i + j + 1.0 - d], 1 => [i + j + 1.0 - f, e, j - i + d], 2 => [i + i + 1.0 - d, e, j + j + 1.0 - f], _ => [d, e, f] }
}
/// StructureTemplate.filterBlocks(pos, settings, block): the palette's blocks of that block, transformed (no processors).
pub fn filter_blocks(t: &Template, pos: [i32; 3], st: &mut Settings, block: &str) -> Vec<Info> {
    if t.palettes.is_empty() { return vec![]; }
    let n = t.palettes.len() as i32;
    let pi = st.with_rng(pos, |r| r.next_int_b(n)) as usize;
    let b = bs();
    t.palettes[pi].iter().filter(|i| b.name(i.s) == block).map(|i| {
        let p = transform(i.pos, st.mirror, st.rot, st.pivot);
        Info { pos: [p[0] + pos[0], p[1] + pos[1], p[2] + pos[2]], s: rotate(i.s, st.rot), nbt: i.nbt.clone() }
    }).collect()
}

// ---------------------------------------------------------------- BlockState.updateShape (the blocks templates leave at their edges)

fn is_exception(s: S) -> bool {
    let b = bs();
    b.tag(s, "minecraft:leaves") || b.tag(s, "minecraft:shulker_boxes") || matches!(b.name(s), "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin")
}
/// updateShape for fences, iron bars and panes (connections), stairs (shape), walls (unit W7), and feature::tree's blocks (unit W7).
pub fn update_shape(w: &World, s: S, d: D, ns: S, p: (i32, i32, i32)) -> S {
    let b = bs();
    if b.tag(s, "minecraft:walls") { return wall_update(w, s, d, ns, p); }
    // unit W7: the blocks feature::tree models (snowy dirt, vines, cocoa, multifaces, double plants, bushes that cannot survive)
    if !d.horizontal() { return crate::wg::feature::tree::update_shape(w, s, d, ns, p, p); }
    let n = b.name(s);
    let key = d.name();
    if b.tag(s, "minecraft:fences") {
        let sturdy = b.sturdy(ns, d.opp());
        let same = b.tag(ns, "minecraft:fences") && b.tag(ns, "minecraft:wooden_fences") == b.tag(s, "minecraft:wooden_fences");
        let gate = b.tag(ns, "minecraft:fence_gates") && b.get(ns, "facing").map_or(false, |f| { let a = |x: &str| matches!(x, "east" | "west"); a(&f) != a(d.opp().name()) });
        return b.set_bool(s, key, !is_exception(ns) && sturdy || same || gate);
    }
    if n == "iron_bars" || n.ends_with("glass_pane") {
        let sturdy = b.sturdy(ns, d.opp());
        let bars = { let m = b.name(ns); m == "iron_bars" || m.ends_with("glass_pane") };
        return b.set_bool(s, key, !is_exception(ns) && sturdy || bars || b.tag(ns, "minecraft:walls"));
    }
    if b.tag(s, "minecraft:stairs") { return b.set(s, "shape", stairs_shape(w, s, p)); }
    crate::wg::feature::tree::update_shape(w, s, d, ns, p, p)
}
/// WallBlock.updateShape (unit W7): DOWN keeps the state, UP is topUpdate with the new block above, a side is sideUpdate (connectsTo with the
/// neighbour's sturdy face, the block above this wall read from the level).
fn wall_update(w: &World, s: S, d: D, ns: S, p: (i32, i32, i32)) -> S {
    let b = bs();
    if d == D::Down { return s; }
    let con = |f: &str| b.get(s, f).map_or(false, |v| v != "none");
    let (mut n, mut e, mut so, mut we) = (con("north"), con("east"), con("south"), con("west"));
    let above = if d == D::Up { ns } else {
        let d2 = d.opp();
        let gate = b.tag(ns, "minecraft:fence_gates") && b.get(ns, "facing").map_or(false, |f| {
            let x = |v: &str| matches!(v, "east" | "west");
            x(&f) == x(d2.cw().name())
        });
        let m = b.name(ns);
        let c = b.tag(ns, "minecraft:walls") || (!is_exception(ns) && b.sturdy(ns, d2)) || m == "iron_bars" || m.ends_with("glass_pane") || gate;
        match d { D::North => n = c, D::East => e = c, D::South => so = c, _ => we = c }
        w.get((p.0, p.1 + 1, p.2))
    };
    // the above block's collision shape, its face toward DOWN: the boxes touching its bottom, as x-z rectangles
    let face: Vec<[f64; 4]> = {
        let blk = b.d.block(above);
        if blk.coll == crate::data::NO_SHAPE { vec![] } else {
            b.d.shapes.get(blk.coll as usize).map_or(vec![], |l| l.iter().filter(|c| c[1] <= 1e-7).map(|c| [c[0], c[2], c[3], c[5]]).collect())
        }
    };
    let covered = |t: [f64; 4]| -> bool {
        // isCovered: nothing of the test rectangle outside the face's union (checked on the grid of every box edge)
        let mut xs = vec![t[0], t[2]]; let mut zs = vec![t[1], t[3]];
        for f in &face { xs.extend([f[0], f[2]]); zs.extend([f[1], f[3]]); }
        xs.sort_by(|a, b| a.total_cmp(b)); zs.sort_by(|a, b| a.total_cmp(b));
        for i in 0..xs.len() - 1 { for j in 0..zs.len() - 1 {
            let (cx, cz) = ((xs[i] + xs[i + 1]) / 2.0, (zs[j] + zs[j + 1]) / 2.0);
            if xs[i + 1] - xs[i] < 1e-9 || zs[j + 1] - zs[j] < 1e-9 || cx < t[0] || cx > t[2] || cz < t[1] || cz > t[3] { continue; }
            if !face.iter().any(|f| cx >= f[0] && cx <= f[2] && cz >= f[1] && cz <= f[3]) { return false; }
        } }
        true
    };
    let q = |v: f64| v / 16.0;
    let side = |c: bool, t: [f64; 4]| if !c { "none" } else if covered(t) { "tall" } else { "low" };
    let (sn, se, ss, sw) = (side(n, [q(7.0), q(0.0), q(9.0), q(9.0)]), side(e, [q(7.0), q(7.0), q(16.0), q(9.0)]),
        side(so, [q(7.0), q(7.0), q(9.0), q(16.0)]), side(we, [q(0.0), q(7.0), q(9.0), q(9.0)]));
    let s3 = b.set(b.set(b.set(b.set(s, "north", sn), "east", se), "south", ss), "west", sw);
    // shouldRaisePost
    let up = if b.tag(above, "minecraft:walls") && b.get_str(above, "up") == Some("true") { true } else {
        let (bl2, bl3, bl4, bl5) = (ss == "none", sw == "none", se == "none", sn == "none");
        if (bl5 && bl2 && bl3 && bl4) || bl5 != bl2 || bl3 != bl4 { true }
        else if (sn == "tall" && ss == "tall") || (se == "tall" && sw == "tall") { false }
        else { b.tag(above, "minecraft:wall_post_override") || covered([q(7.0), q(7.0), q(9.0), q(9.0)]) }
    };
    b.set_bool(s3, "up", up)
}
fn stairs_shape(w: &World, s: S, p: (i32, i32, i32)) -> &'static str {
    let b = bs();
    let st = |x: S| b.tag(x, "minecraft:stairs");
    let f = b.get(s, "facing").unwrap_or_default();
    let half = b.get(s, "half");
    let dir = D::from_name(&f).unwrap_or(D::North);
    let at = |d: D| { let o = d.off(); w.get((p.0 + o.0, p.1 + o.1, p.2 + o.2)) };
    let can_take = |d: D| { let x = at(d); !st(x) || b.get(x, "facing") != Some(f.clone()) || b.get(x, "half") != half };
    let s2 = at(dir);
    if st(s2) && b.get(s2, "half") == half {
        let d2 = D::from_name(&b.get(s2, "facing").unwrap_or_default()).unwrap_or(D::North);
        if d2.axis() != dir.axis() && can_take(d2.opp()) { return if d2 == dir.ccw() { "outer_left" } else { "outer_right" }; }
    }
    let s3 = at(dir.opp());
    if st(s3) && b.get(s3, "half") == half {
        let d3 = D::from_name(&b.get(s3, "facing").unwrap_or_default()).unwrap_or(D::North);
        if d3.axis() != dir.axis() && can_take(d3) { return if d3 == dir.ccw() { "inner_left" } else { "inner_right" }; }
    }
    "straight"
}
/// LevelReader.getFluidState(pos).is(FluidTags.WATER).
pub fn is_water(s: S) -> bool { bs().has(s, F_WATER) }
pub fn is_lava(s: S) -> bool { bs().has(s, F_LAVA) }
