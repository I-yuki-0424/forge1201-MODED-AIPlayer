//! What the entities ask of a block state, one table per state id built once: WalkNodeEvaluator.getPathTypeFromState, isAir, the
//! collision shape's top (VoxelShape.max(Y)), isCollisionShapeFullBlock, isSolid (BlockStateBase.calculateSolid), isSolidRender, the fluid,
//! the block tags the mobs read (DOORS, FENCES, WALLS, CLIMBABLE, FIRE, PREVENT_MOB_SPAWNING_INSIDE), Block.getFriction / getSpeedFactor /
//! getJumpFactor, isSuffocating, isPathfindable(LAND), BlockBehaviour.Properties.isValidSpawn and EntityType.isBlockDangerous's block part.
use crate::data::Data;

/// PathType in ordinal order (EnumSet iteration order) with PathType.getMalus.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Pt { Blocked, Open, Walkable, WalkableDoor, Trapdoor, PowderSnow, DangerPowderSnow, Fence, Lava, Water, WaterBorder, Rail, UnpassableRail,
    DangerFire, DamageFire, DangerOther, DamageOther, DoorOpen, DoorWoodClosed, DoorIronClosed, Breach, Leaves, StickyHoney, Cocoa, DamageCautious, DangerTrapdoor }
pub const PT_N: usize = 26;
impl Pt {
    pub fn malus(self) -> f32 {
        use Pt::*;
        match self { Blocked | PowderSnow | Fence | Lava | UnpassableRail | DamageOther | DoorWoodClosed | DoorIronClosed | Leaves => -1.0,
            Water | WaterBorder | DangerFire | DangerOther | StickyHoney => 8.0, DamageFire => 16.0, Breach => 4.0, _ => 0.0 }
    }
    pub fn from_u8(i: u8) -> Pt { unsafe_free_pt(i) }
}
fn unsafe_free_pt(i: u8) -> Pt {
    use Pt::*;
    const ALL: [Pt; PT_N] = [Blocked, Open, Walkable, WalkableDoor, Trapdoor, PowderSnow, DangerPowderSnow, Fence, Lava, Water, WaterBorder, Rail, UnpassableRail,
        DangerFire, DamageFire, DangerOther, DamageOther, DoorOpen, DoorWoodClosed, DoorIronClosed, Breach, Leaves, StickyHoney, Cocoa, DamageCautious, DangerTrapdoor];
    ALL[(i as usize).min(PT_N - 1)]
}

/// isValidSpawn of a block (Blocks.java): the default rule, never, always, ocelots and parrots, polar bears, fire-immune types.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpawnRule { Default, Never, Always, OcelotParrot, PolarBear, FireImmune }

#[derive(Clone, Copy, Debug)]
pub struct Bf {
    pub pt: Pt, pub air: bool, pub solid: bool, pub solid_render: bool, pub full: bool, pub empty: bool,
    /// VoxelShape.max(Y) of the collision shape (0 when empty, which WalkNodeEvaluator.getFloorLevel treats as 0).
    pub top: f64,
    /// 0 none, 1 water, 2 lava (BlockState.getFluidState); `source`: the fluid is a source (or waterlogged).
    pub fluid: u8, pub source: bool,
    pub doors: bool, pub fences: bool, pub walls: bool, pub gate: bool, pub climbable: bool, pub trapdoor: bool,
    pub friction: f32, pub speed: f32, pub jump: f32, pub suffocating: bool, pub spawn: SpawnRule, pub no_spawn_inside: bool,
    pub burning: bool, pub danger: bool, pub conductor: bool, pub signal: bool, pub light: u8, pub sturdy_up: bool,
    pub bubble: bool, pub cauldron: bool, pub powder: bool, pub honey: bool, pub ladder: bool,
}

pub struct Table { pub v: Vec<Bf> }
impl Table {
    pub fn build(d: &Data) -> Table { Table { v: (0..d.blocks.len()).map(|i| describe(d, i as u16)).collect() } }
    #[inline] pub fn get(&self, id: u16) -> &Bf { &self.v[(id as usize).min(self.v.len() - 1)] }
}

fn coll(d: &Data, id: u16) -> &[[f64; 6]] { crate::fluid::coll(d, id) }

fn describe(d: &Data, id: u16) -> Bf {
    let b = d.block(id);
    let n = b.name.as_str();
    let pv = |k: &str| d.prop_any(id, k);
    let shapes = coll(d, id);
    let empty = shapes.is_empty();
    let full = shapes == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let top = shapes.iter().map(|s| s[4]).fold(0.0f64, f64::max);
    let air = matches!(n, "air" | "cave_air" | "void_air");
    let waterlogged = pv("waterlogged").as_deref() == Some("true");
    let fluid = if n == "water" || waterlogged || matches!(n, "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") { 1 } else if n == "lava" { 2 } else { 0 };
    let source = (fluid != 0 && pv("level").map_or(true, |l| l == "0")) || waterlogged;
    let f = d.fact(id);
    // BlockStateBase.calculateSolid: a non-empty collision shape whose bounds average at least 0.7291666666666666 per axis, or a full height
    let solid = !empty && {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for s in shapes { for k in 0..3 { lo[k] = lo[k].min(s[k]); hi[k] = hi[k].max(s[k + 3]); } }
        let size = ((hi[0] - lo[0]) + (hi[1] - lo[1]) + (hi[2] - lo[2])) / 3.0;
        size >= 0.7291666666666666 || hi[1] - lo[1] >= 1.0
    };
    let doors = n.ends_with("_door");
    let fences = n.ends_with("_fence");
    let walls = n.ends_with("_wall") && !n.ends_with("_wall_sign") && !n.ends_with("_wall_banner") && !n.ends_with("_wall_head") && !n.ends_with("_wall_skull") && !n.ends_with("_wall_fan") && !n.ends_with("_wall_torch") && !n.ends_with("_wall_hanging_sign");
    let gate = n.ends_with("_fence_gate");
    let trapdoor = n.ends_with("_trapdoor");
    let climbable = matches!(n, "ladder" | "vine" | "scaffolding" | "weeping_vines" | "weeping_vines_plant" | "twisting_vines" | "twisting_vines_plant" | "cave_vines" | "cave_vines_plant");
    let open = pv("open").as_deref() == Some("true");
    let lit = pv("lit").as_deref() == Some("true");
    let burning = matches!(n, "fire" | "soul_fire" | "lava" | "magma_block" | "lava_cauldron") || (matches!(n, "campfire" | "soul_campfire") && lit);
    // BlockBehaviour.isPathfindable(LAND): the overrides, else !isCollisionShapeFullBlock
    let pathfindable = match n {
        _ if doors || trapdoor || gate => open,
        "snow" => pv("layers").and_then(|l| l.parse::<i32>().ok()).unwrap_or(1) < 5,
        "powder_snow" | "water" => true,
        "lava" => false,
        _ if n.ends_with("_slab") || n.ends_with("_stairs") || fences || walls || n.ends_with("_pane") || n == "iron_bars" || n.ends_with("cauldron") || n.ends_with("_bed")
            || n.ends_with("anvil") || n.starts_with("potted_") || n == "flower_pot" || n.ends_with("_wall_hanging_sign") || n.ends_with("lantern") && !n.contains("jack")
            || n.ends_with("chest") || n.ends_with("campfire") || n.ends_with("skull") || n.ends_with("_head") || n.ends_with("candle_cake") || n.ends_with("sculk_sensor") => false,
        "bamboo" | "chorus_plant" | "cactus" | "brewing_stand" | "cocoa" | "conduit" | "enchanting_table" | "dragon_egg" | "farmland" | "composter" | "heavy_core"
        | "end_portal_frame" | "hopper" | "cake" | "lectern" | "dirt_path" | "pointed_dripstone" | "soul_sand" | "sniffer_egg" | "stonecutter" | "sea_pickle"
        | "decorated_pot" | "respawn_anchor" | "grindstone" | "mud" | "end_rod" | "lightning_rod" | "chain" | "bell" => false,
        _ => !full,
    };
    use Pt::*;
    let pt = if air { Open }
        else if trapdoor || matches!(n, "lily_pad" | "big_dripleaf") { Trapdoor }
        else if n == "powder_snow" { PowderSnow }
        else if matches!(n, "cactus" | "sweet_berry_bush") { DamageOther }
        else if n == "honey_block" { StickyHoney }
        else if n == "cocoa" { Cocoa }
        else if matches!(n, "wither_rose" | "pointed_dripstone") { DamageCautious }
        else if fluid == 2 { Lava }
        else if burning { DamageFire }
        else if doors { if open { DoorOpen } else if n == "iron_door" { DoorIronClosed } else { DoorWoodClosed } }
        else if matches!(n, "rail" | "powered_rail" | "detector_rail" | "activator_rail") { Rail }
        else if n.ends_with("_leaves") { Leaves }
        else if fences || walls || (gate && !open) { Fence }
        else if !pathfindable { Blocked }
        else if fluid == 1 { Water }
        else { Open };
    let spawn = if matches!(n, "bedrock" | "glass" | "tinted_glass" | "barrier" | "chorus_flower") || n.ends_with("_stained_glass") || trapdoor || n.ends_with("copper_grate") { SpawnRule::Never }
        else if matches!(n, "soul_sand" | "carved_pumpkin" | "jack_o_lantern" | "redstone_lamp" | "mud") { SpawnRule::Always }
        else if n.ends_with("_leaves") { SpawnRule::OcelotParrot }
        else if matches!(n, "ice" | "frosted_ice") { SpawnRule::PolarBear }
        else if n == "magma_block" { SpawnRule::FireImmune }
        else { SpawnRule::Default };
    let glassy = n.contains("glass") || n.ends_with("_leaves") || n == "barrier";
    Bf {
        pt, air, solid, full, empty, top, fluid, source,
        solid_render: full && f.light_block >= 15,
        doors, fences, walls, gate, climbable, trapdoor,
        friction: match n { "ice" | "packed_ice" | "frosted_ice" => 0.98, "blue_ice" => 0.989, "slime_block" => 0.8, _ => 0.6 },
        speed: if matches!(n, "soul_sand" | "honey_block") { 0.4 } else { 1.0 },
        jump: if n == "honey_block" { 0.5 } else { 1.0 },
        suffocating: f.motion && full && !glassy,
        spawn, no_spawn_inside: matches!(n, "rail" | "powered_rail" | "detector_rail" | "activator_rail"),
        burning, danger: matches!(n, "wither_rose" | "sweet_berry_bush" | "cactus" | "powder_snow"),
        conductor: f.conductor, signal: f.source, light: f.light, sturdy_up: d.sturdy(id, 1),
        bubble: n == "bubble_column", cauldron: n.ends_with("cauldron"), powder: n == "powder_snow", honey: n == "honey_block", ladder: n == "ladder",
    }
}
