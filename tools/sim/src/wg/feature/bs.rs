//! Block states for the features stage (unit W3a): the 1.21.1 state ids of data/data-1.21.1.json with the facts the features read
//! (BlockState.isAir, getFluidState, liquid, blocksMotion, canBeReplaced, isSolid (the legacy solid flag of BlockBehaviour.calculateSolid),
//! isFaceSturdy, isSolidRender, LeavesBlock), the block tags of the jar (data "block_tags", in each tag's own order) and the state strings
//! the oracle writes (BlockStateParser.serialize: properties sorted by name).
use crate::data::Data;
use crate::json::J;
use std::collections::HashMap;

/// A block state: its 1.21.1 state id.
pub type S = u16;

/// Direction in vanilla's order (Direction.values(): down, up, north, south, west, east; the index is get3DDataValue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir { Down, Up, North, South, West, East }
pub const DIRS: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];
/// Direction.Plane.HORIZONTAL's order.
pub const HORIZ: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];
impl Dir {
    pub fn off(self) -> (i32, i32, i32) {
        match self { Dir::Down => (0, -1, 0), Dir::Up => (0, 1, 0), Dir::North => (0, 0, -1), Dir::South => (0, 0, 1), Dir::West => (-1, 0, 0), Dir::East => (1, 0, 0) }
    }
    pub fn idx(self) -> usize { self as usize }
    pub fn opp(self) -> Dir {
        match self { Dir::Down => Dir::Up, Dir::Up => Dir::Down, Dir::North => Dir::South, Dir::South => Dir::North, Dir::West => Dir::East, Dir::East => Dir::West }
    }
    pub fn name(self) -> &'static str {
        match self { Dir::Down => "down", Dir::Up => "up", Dir::North => "north", Dir::South => "south", Dir::West => "west", Dir::East => "east" }
    }
    pub fn from_name(s: &str) -> Option<Dir> { DIRS.iter().copied().find(|d| d.name() == s) }
    /// getClockWise (horizontal only; vertical ones stay).
    pub fn cw(self) -> Dir { match self { Dir::North => Dir::East, Dir::East => Dir::South, Dir::South => Dir::West, Dir::West => Dir::North, d => d } }
    pub fn ccw(self) -> Dir { match self { Dir::North => Dir::West, Dir::West => Dir::South, Dir::South => Dir::East, Dir::East => Dir::North, d => d } }
    pub fn horizontal(self) -> bool { !matches!(self, Dir::Down | Dir::Up) }
    /// Direction.Axis of the direction: "x", "y", "z".
    pub fn axis(self) -> &'static str { match self { Dir::Down | Dir::Up => "y", Dir::North | Dir::South => "z", _ => "x" } }
}
pub fn rel(p: (i32, i32, i32), d: Dir) -> (i32, i32, i32) { let o = d.off(); (p.0 + o.0, p.1 + o.1, p.2 + o.2) }
pub fn reln(p: (i32, i32, i32), d: Dir, n: i32) -> (i32, i32, i32) { let o = d.off(); (p.0 + o.0 * n, p.1 + o.1 * n, p.2 + o.2 * n) }

pub const F_AIR: u32 = 1;
pub const F_WATER: u32 = 2;
pub const F_LAVA: u32 = 4;
pub const F_SOURCE: u32 = 8;
pub const F_LIQUID: u32 = 16;
pub const F_MOTION: u32 = 32;
pub const F_REPL: u32 = 64;
pub const F_SOLID: u32 = 128;
pub const F_LEAVES: u32 = 256;
pub const F_SOLID_RENDER: u32 = 512;

// BlockBehaviour.Properties.forceSolidOn / forceSolidOff of Blocks (only blocks the features meet matter; the walls, signs and plates are
// listed for completeness)
const FORCE_SOLID_ON: &[&str] = &["cobweb", "moving_piston", "cake", "chain", "turtle_egg", "dead_tube_coral_block", "dead_brain_coral_block",
    "dead_bubble_coral_block", "dead_fire_coral_block", "dead_horn_coral_block", "dead_tube_coral", "dead_brain_coral", "dead_bubble_coral",
    "dead_fire_coral", "dead_horn_coral", "dead_tube_coral_fan", "dead_brain_coral_fan", "dead_bubble_coral_fan", "dead_fire_coral_fan",
    "dead_horn_coral_fan", "dead_tube_coral_wall_fan", "dead_brain_coral_wall_fan", "dead_bubble_coral_wall_fan", "dead_fire_coral_wall_fan",
    "dead_horn_coral_wall_fan", "conduit", "bamboo_sapling", "bamboo", "bell", "lantern", "soul_lantern", "amethyst_cluster", "sculk_vein",
    "lightning_rod", "pointed_dripstone"];
const FORCE_SOLID_OFF: &[&str] = &["ladder", "snow", "end_rod", "chorus_plant", "chorus_flower", "azalea", "flowering_azalea", "big_dripleaf"];
/// Blocks whose hasPostProcess is always true (Blocks: brown and red mushroom, magma block).
const POST_PROCESS: &[&str] = &["brown_mushroom", "red_mushroom", "magma_block"];
/// LiquidBlockContainers whose fluid is always a water source (kelp, seagrass, bubble column).
const ALWAYS_WATER: &[&str] = &["kelp", "kelp_plant", "seagrass", "tall_seagrass", "bubble_column"];

pub struct Bs {
    pub d: Data,
    /// state -> the default state of its block (the block's identity)
    blk: Vec<u16>,
    flags: Vec<u32>,
    tags: HashMap<String, Vec<u16>>,
    tag_sets: crate::wg::fx::FxMap<String, crate::wg::fx::FxSet<u16>>,
    by_name: crate::wg::fx::FxMap<String, u16>,
    pub air: S, pub cave_air: S, pub void_air: S, pub water: S, pub lava: S,
}
pub fn bs() -> &'static Bs {
    static B: std::sync::OnceLock<Bs> = std::sync::OnceLock::new();
    B.get_or_init(Bs::load)
}
fn bare(n: &str) -> &str { n.strip_prefix("minecraft:").unwrap_or(n) }

impl Bs {
    fn load() -> Bs {
        let d = Data::parse(include_str!("../../../data/data-1.21.1.json")).unwrap_or_else(|_| Data::load());
        let n = d.blocks.len();
        let mut by_name: crate::wg::fx::FxMap<String, u16> = Default::default();
        for (name, &id) in &d.block_ix { by_name.insert(name.clone(), id); }
        let mut blk = vec![0u16; n];
        for (i, b) in d.blocks.iter().enumerate() { blk[i] = *by_name.get(&b.name).unwrap_or(&(i as u16)); }
        let id = |s: &str| *by_name.get(s).unwrap_or(&0);
        let (water, lava) = (id("water"), id("lava"));
        let mut flags = vec![0u32; n];
        for i in 0..n {
            let b = &d.blocks[i];
            let f = d.fact(i as u16);
            let name = b.name.as_str();
            let mut x = 0;
            if matches!(name, "air" | "cave_air" | "void_air") { x |= F_AIR; }
            let props = d.props_of_state(i as u16);
            let p = |k: &str| props.iter().find(|e| e.0 == k).map(|e| e.1.as_str());
            if name == "water" || name == "lava" {
                x |= F_LIQUID | if name == "water" { F_WATER } else { F_LAVA };
                if p("level") == Some("0") { x |= F_SOURCE; }
            } else if p("waterlogged") == Some("true") || ALWAYS_WATER.contains(&name) { x |= F_WATER | F_SOURCE; }
            if f.motion { x |= F_MOTION; }
            if f.replaceable { x |= F_REPL; }
            if name.ends_with("_leaves") { x |= F_LEAVES; }
            // BlockBehaviour.calculateSolid: the collision shape's bounds, average size >= 0.7291666666666666 or height >= 1
            let solid = if FORCE_SOLID_ON.contains(&name) { true } else if FORCE_SOLID_OFF.contains(&name) { false } else {
                match d.shapes.get(b.coll as usize) {
                    Some(bx) if !bx.is_empty() && b.coll != crate::data::NO_SHAPE => {
                        let mut lo = [f64::MAX; 3]; let mut hi = [f64::MIN; 3];
                        for c in bx { for k in 0..3 { lo[k] = lo[k].min(c[k]); hi[k] = hi[k].max(c[k + 3]); } }
                        let (xs, ys, zs) = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
                        (xs + ys + zs) / 3.0 >= 0.7291666666666666 || ys >= 1.0
                    }
                    _ => false,
                }
            };
            if solid { x |= F_SOLID; }
            // isSolidRender: canOcclude and a full-cube occlusion shape. The dumped faces are LightEngine's, empty unless
            // useShapeForLightOcclusion; the others occlude with their shape, full when every face is sturdy
            let full_occ = if f.use_shape { d.occ.get(f.occ as usize).map_or(false, |o| f.occ != 0 && o.iter().all(|face| face.iter().all(|&w| w == u64::MAX))) }
                else { f.full & 0x3f == 0x3f };
            if f.can_occlude && full_occ { x |= F_SOLID_RENDER; }
            flags[i] = x;
        }
        let mut tags = HashMap::new();
        let mut tag_sets: crate::wg::fx::FxMap<String, crate::wg::fx::FxSet<u16>> = Default::default();
        for (k, v) in super::super::data().get("block_tags").obj() {
            let l: Vec<u16> = v.arr().iter().filter_map(|b| by_name.get(bare(b.s())).copied()).collect();
            tag_sets.insert(k.clone(), l.iter().copied().collect::<crate::wg::fx::FxSet<u16>>());
            tags.insert(k.clone(), l);
        }
        Bs { air: id("air"), cave_air: id("cave_air"), void_air: id("void_air"), water, lava, d, blk, flags, tags, tag_sets, by_name }
    }
    /// The default state of a block id ("minecraft:stone" or "stone"); None for an unknown block.
    pub fn block(&self, name: &str) -> Option<S> { self.by_name.get(bare(name)).copied() }
    /// Like `block`, air for an unknown block.
    pub fn id(&self, name: &str) -> S { self.block(name).unwrap_or(self.air) }
    /// The block of a state (its default state).
    pub fn blk(&self, s: S) -> u16 { self.blk.get(s as usize).copied().unwrap_or(0) }
    pub fn is(&self, s: S, block: S) -> bool { self.blk(s) == self.blk(block) }
    pub fn name(&self, s: S) -> &str { &self.d.block(s).name }
    pub fn flags(&self, s: S) -> u32 { self.flags.get(s as usize).copied().unwrap_or(0) }
    pub fn air(&self, s: S) -> bool { self.flags(s) & F_AIR != 0 }
    pub fn has(&self, s: S, f: u32) -> bool { self.flags(s) & f != 0 }
    /// A state from {"Name": ..., "Properties": {...}} (the state codec; properties not given keep the default).
    pub fn parse(&self, j: &J) -> S {
        let Some(def) = self.block(j.get("Name").s()) else { return self.air };
        let mut s = def;
        for (k, v) in j.get("Properties").obj() { s = self.set(s, k, v.s()); }
        s
    }
    /// A state from its serialized form "minecraft:name[k=v,...]".
    pub fn from_str(&self, spec: &str) -> Option<S> {
        let (name, props) = match spec.find('[') { Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')), None => (spec, "") };
        let mut s = self.block(name)?;
        for kv in props.split(',').filter(|x| !x.is_empty()) { if let Some((k, v)) = kv.split_once('=') { s = self.set(s, k, v); } }
        Some(s)
    }
    /// BlockStateParser.serialize: "minecraft:name[k=v,...]", properties sorted by name.
    pub fn to_str(&self, s: S) -> String {
        let mut p = self.d.props_of_state(s);
        p.sort();
        let n = self.name(s);
        if p.is_empty() { format!("minecraft:{n}") } else { format!("minecraft:{n}[{}]", p.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")) }
    }
    pub fn get(&self, s: S, k: &str) -> Option<String> { self.d.prop_any(s, k) }
    /// `get` without allocating.
    pub fn get_str(&self, s: S, k: &str) -> Option<&str> { self.d.prop_str(s, k) }
    pub fn has_prop(&self, s: S, k: &str) -> bool { self.d.props_of.get(self.name(s)).map_or(false, |(_, sp)| sp.iter().any(|p| p.0 == k)) }
    /// setValue / trySetValue: the state with property k = v (unchanged when the block has no such property or value).
    pub fn set(&self, s: S, k: &str, v: &str) -> S {
        let Some((_, sp)) = self.d.props_of.get(self.name(s)) else { return s };
        let Some(vi) = sp.iter().find(|p| p.0 == k).and_then(|p| p.1.iter().position(|x| x == v)) else { return s };
        // unit E2: the id arithmetic of state_of over the state's own values (the general path below stays for anything else)
        if let Some(t) = self.d.with_prop_index(s, k, vi) { return t; }
        let name = self.name(s).to_string();
        let mut kv = self.d.props_of_state(s);
        for e in kv.iter_mut() { if e.0 == k { e.1 = v.to_string(); } }
        self.d.state_of(&name, &kv).unwrap_or(s)
    }
    pub fn set_bool(&self, s: S, k: &str, v: bool) -> S { self.set(s, k, if v { "true" } else { "false" }) }
    pub fn set_int(&self, s: S, k: &str, v: i32) -> S { self.set(s, k, &v.to_string()) }
    pub fn tag(&self, s: S, t: &str) -> bool { self.tag_sets.get(t).map_or(false, |set| set.contains(&self.blk(s))) }
    /// A tag's blocks (default states) in the tag's order.
    pub fn tag_list(&self, t: &str) -> &[u16] { self.tags.get(t).map_or(&[], |v| v.as_slice()) }
    /// isFaceSturdy(face, FULL).
    pub fn sturdy(&self, s: S, face: Dir) -> bool { self.d.sturdy(s, face.idx()) }
    /// isFaceSturdy(face, CENTER) (Block.canSupportCenter).
    pub fn sturdy_center(&self, s: S, face: Dir) -> bool { self.d.sturdy_center(s, face.idx()) }
    /// getFluidState().is(FluidTags.WATER) / LAVA.
    pub fn water(&self, s: S) -> bool { self.has(s, F_WATER) }
    pub fn lava(&self, s: S) -> bool { self.has(s, F_LAVA) }
    pub fn fluid(&self, s: S) -> bool { self.has(s, F_WATER | F_LAVA) }
    /// FluidState.isSource.
    pub fn source(&self, s: S) -> bool { self.has(s, F_SOURCE) }
    pub fn post_process(&self, s: S) -> bool { POST_PROCESS.contains(&self.name(s)) }
    pub fn has_block_entity(&self, s: S) -> bool { self.d.fact(s).be }
}
