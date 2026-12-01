//! The per-state table of aipcore (`aipcore::table::Table`) built natively from the Registry: what src/core/table.js `rows` computes in JS from prismarine
//! Blocks and its contributors (common, src/skills/world.js coreBits, src/build/move.js crewFlags, src/nav/rust.js, src/core/kinds.js,
//! src/native/physics/core.js, src/core/dig.js), with their name rules in [`super::rules`]. The JS table build was 8.6 % of move_a's CPU; this one reads
//! no Block objects. Parity with the JS rows: tests/data_table.rs.

use aipcore::flags as F;
use aipcore::table::Table;

use super::defs::{Box6, PropValue};
use super::registry::Registry;
use super::rules;

/// The buffers `Table::load` takes, plus the dig indices needed to feed `aipcore::dig`.
#[derive(Clone, Debug)]
pub struct TableRows {
    /// 4 per state: flags low word, flags high word, first box, box count.
    pub ints: Vec<u32>,
    /// `aipcore::flags::NUMS` per state.
    pub nums: Vec<f64>,
    /// 6 per box. Boxes are shared by the states of one shape (a state's first box points into its shape's run).
    pub boxes: Vec<f64>,
    pub dig: DigIndex,
}

impl TableRows {
    pub fn states(&self) -> usize {
        self.ints.len() / 4
    }
    pub fn flags(&self, s: u32) -> u64 {
        let i = s as usize * 4;
        u64::from(self.ints[i]) | u64::from(self.ints[i + 1]) << 32
    }
    pub fn num(&self, s: u32, col: usize) -> f64 {
        self.nums[s as usize * F::NUMS + col]
    }
    /// The collision boxes of a state.
    pub fn state_boxes(&self, s: u32) -> impl Iterator<Item = Box6> + '_ {
        let i = s as usize * 4;
        let (a, n) = (self.ints[i + 2] as usize, self.ints[i + 3] as usize);
        (a..a + n).map(move |k| {
            let mut b = [0.0; 6];
            b.copy_from_slice(&self.boxes[k * 6..k * 6 + 6]);
            b
        })
    }
    pub fn table(&self) -> Result<Table, &'static str> {
        Table::load(&self.ints, &self.nums, &self.boxes)
    }
}

/// The dig-time indices of src/core/dig.js: block materials and harvest sets as small numbers (assigned in state order, at most 15 of each: 15 = "did
/// not fit"), and the held tool's row for `aipcore::dig::Params`.
#[derive(Clone, Debug, Default)]
pub struct DigIndex {
    /// Material names by index.
    pub mats: Vec<String>,
    /// Harvest sets by index: `None` = any hand, `Some(ids)` = these item ids.
    pub sets: Vec<Option<Vec<u32>>>,
}

pub const DIG_MAX: usize = 15;

impl DigIndex {
    /// src/core/dig.js `tool(registry, id)`: the held tool's speed per material index (its multiplier, else 1) and the mask of harvest sets it satisfies.
    pub fn tool(&self, reg: &Registry, held: Option<u32>) -> (Vec<f64>, u32) {
        let speed = self
            .mats
            .iter()
            .map(|m| {
                held.and_then(|h| reg.tool_multiplier(m, h))
                    .filter(|&v| v != 0.0 && !v.is_nan())
                    .unwrap_or(1.0)
            })
            .collect();
        let mut mask = 0u32;
        for (i, s) in self.sets.iter().enumerate() {
            let ok = match s {
                None => true,
                Some(ids) => held.is_some_and(|h| ids.contains(&h)),
            };
            if ok {
                mask |= 1 << i;
            }
        }
        (speed, mask)
    }
}

fn prop_is_true(v: Option<PropValue<'_>>) -> bool {
    matches!(v, Some(PropValue::Bool(true)))
}

/// Rows of every state id of the registry (0 .. `state_count`); a state no block owns gets no bits and the level column -1, as in JS.
pub fn table_rows(reg: &Registry) -> TableRows {
    let n = reg.state_count() as usize;
    let mut ints = vec![0u32; n * 4];
    let mut nums = vec![0.0f64; n * F::NUMS];
    let mut boxes: Vec<f64> = Vec::new();
    // the registry's shape runs, once
    let mut first = Vec::with_capacity(reg.shape_count());
    for sh in 0..reg.shape_count() as u32 {
        first.push(boxes.len() as u32 / 6);
        for b in reg.shape_boxes(sh).unwrap_or(&[]) {
            boxes.extend_from_slice(b);
        }
    }
    let mut dig = DigIndex::default();
    let mut dig_blocks: std::collections::HashMap<u32, (u64, u64)> =
        std::collections::HashMap::new();
    for s in 0..n as u32 {
        let i = s as usize;
        nums[i * F::NUMS + F::N_LEVEL] = -1.0;
        let Some(b) = reg.block_of_state(s) else {
            continue;
        };
        let name = b.name.as_str();
        let shapes: &[Box6] = reg.shapes(s).unwrap_or(&[]);
        let prop = |k: &str| reg.state_property(s, k);
        let mut f = 0u64;
        let num = |nums: &mut Vec<f64>, col: usize, v: f64| nums[i * F::NUMS + col] = v;

        // common (src/core/flags.js `common`)
        if matches!(name, "air" | "cave_air" | "void_air") {
            f |= F::AIR;
        }
        match b.bounding_box {
            super::defs::BoundingBox::Empty => f |= F::EMPTY_BOX,
            super::defs::BoundingBox::Block => f |= F::BLOCK_BOX,
        }
        if name == "water" {
            f |= F::WATER;
        }
        if name == "lava" {
            f |= F::LAVA;
        }
        if name == "fire" || name == "soul_fire" {
            f |= F::FIRE;
        }
        if shapes.len() == 1 && shapes[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] {
            f |= F::FULL_CUBE;
        }
        num(&mut nums, F::N_HARDNESS, b.hardness);
        let level = prop("level").map(|v| v.number());
        if let (Some(l), true) = (level, name == "water" || name == "lava") {
            num(&mut nums, F::N_LEVEL, l);
        }

        // walking kind (world.js coreBits, kinds.js, nav/rust.js)
        let kind = rules::kind_of(name, b.bounding_box, shapes);
        match kind {
            rules::Kind::Danger => f |= F::W_DANGER,
            rules::Kind::Water => f |= F::W_WATER,
            rules::Kind::Climb => f |= F::W_CLIMB,
            rules::Kind::Liquid => f |= F::W_LIQUID,
            rules::Kind::Solid => f |= F::W_SOLID,
            rules::Kind::Partial => f |= F::W_PARTIAL,
            rules::Kind::Air => {}
        }
        if name == "vine" {
            num(&mut nums, F::N_WALK0, 1.0);
        }
        if matches!(kind, rules::Kind::Air | rules::Kind::Climb) {
            f |= F::R_PASS;
        }
        if kind == rules::Kind::Solid {
            f |= F::R_SOLID;
        }
        if kind == rules::Kind::Water {
            f |= F::R_WATER;
        }
        if rules::is_interactive(name) {
            f |= F::R_INTERACTIVE;
        }
        let mut code = kind.code();
        if name == "vine" && kind == rules::Kind::Climb {
            code = 7;
        }
        if code & 1 != 0 {
            f |= F::NAV_K0;
        }
        if code & 2 != 0 {
            f |= F::NAV_K1;
        }
        if code & 4 != 0 {
            f |= F::NAV_K2;
        }
        if rules::is_sky_block(name) {
            f |= F::NAV_NOSKY;
        }
        if rules::is_falling(name) {
            f |= F::NAV_FALLING;
        }

        // crew (move.js crewFlags)
        if rules::crew_avoid_in(name) {
            f |= F::CREW_AVOID_IN;
        }
        if rules::crew_climb(name) {
            f |= F::CREW_CLIMB;
        }
        if rules::crew_no_stand(name) {
            f |= F::CREW_NO_STAND;
        }
        if rules::crew_placeable(name) {
            f |= F::CREW_PLACEABLE;
        }
        if rules::crew_offset(name) {
            f |= F::CREW_OFFSET;
        }
        if name == "powder_snow" {
            f |= F::CREW_POWDER;
        }
        if name == "fire" {
            f |= F::CREW_FIRE;
        }
        if name == "water" && level.unwrap_or(0.0) >= 8.0 {
            f |= F::CREW_FALLING;
        }
        if rules::stands_on(name, b.bounding_box, shapes) {
            f |= F::CREW_STANDS;
        }
        num(
            &mut nums,
            F::N_CREW0,
            rules::partial_on(name, b.bounding_box, shapes).unwrap_or(-1.0),
        );

        // physics (native/physics/blocks.js describe, core.js contribute)
        if rules::ph_climbable(name) {
            f |= F::PH_CLIMBABLE;
        }
        if rules::ph_fence_like(name) {
            f |= F::PH_FENCE_LIKE;
        }
        if !shapes.is_empty() && name != "cobweb" && name != "bamboo_sapling" {
            f |= F::PH_BLOCKS_MOTION;
        }
        if name.ends_with("ice") {
            f |= F::PH_ICE;
        }
        // fluid: (is lava, amount, falling)
        let lvl = level.unwrap_or(0.0);
        let fluid = if name == "water" || name == "lava" {
            Some((
                name == "lava",
                if lvl == 0.0 || lvl >= 8.0 {
                    8u32
                } else {
                    (8.0 - lvl) as u32
                },
                lvl >= 8.0,
            ))
        } else if name == "bubble_column"
            || rules::ph_water_plant(name)
            || prop_is_true(prop("waterlogged"))
        {
            Some((false, 8, false))
        } else {
            None
        };
        if let Some((lava, _, falling)) = fluid {
            f |= F::PH_FLUID;
            if lava {
                f |= F::PH_LAVA;
            }
            if falling {
                f |= F::PH_FALLING;
            }
        }
        if name == "water" || name == "bubble_column" {
            f |= F::PH_SPEED_WATER;
        }
        let milli = |friction: u32, speed: u32, jump: u32| {
            f64::from(friction + speed * 1024 + jump * 1_048_576)
        };
        num(
            &mut nums,
            F::N_PHYS0,
            milli(
                rules::ph_friction_milli(name),
                rules::ph_speed_milli(name),
                rules::ph_jump_milli(name),
            ),
        );
        let kind_code: u32 = if name == "slime_block" {
            1
        } else if name == "honey_block" {
            2
        } else if name == "cobweb" {
            3
        } else if name == "sweet_berry_bush" {
            4
        } else if name == "powder_snow" {
            5
        } else if name == "scaffolding" {
            6
        } else if name == "bubble_column" {
            7
        } else if name.ends_with("_bed") {
            8
        } else if name == "ladder" {
            9
        } else if name.ends_with("_trapdoor") {
            10
        } else {
            0
        };
        let facing = match prop("facing") {
            None => 0,
            Some(v) => match v.text() {
                "north" => 1,
                "south" => 2,
                "west" => 3,
                "east" => 4,
                "up" => 5,
                "down" => 6,
                _ => 7,
            },
        };
        let distance = prop("distance").map_or(0.0, |v| v.number());
        let p1 = kind_code
            + fluid.map_or(0, |x| x.1) * 16
            + if name == "bubble_column" && prop_is_true(prop("drag")) {
                256
            } else {
                0
            }
            + if prop_is_true(prop("open")) { 512 } else { 0 }
            + facing * 1024
            + if prop_is_true(prop("bottom")) {
                8192
            } else {
                0
            }
            + if distance != 0.0 { 16384 } else { 0 };
        num(&mut nums, F::N_PHYS1, f64::from(p1));

        // dig (src/core/dig.js contributor): indices by first appearance in state order, per block
        let (mi, hi) = *dig_blocks.entry(b.id).or_insert_with(|| {
            let mi = match dig.mats.iter().position(|m| *m == b.material) {
                Some(p) => p,
                None if dig.mats.len() < DIG_MAX => {
                    dig.mats.push(b.material.clone());
                    dig.mats.len() - 1
                }
                None => DIG_MAX,
            };
            let hi = match dig.sets.iter().position(|x| *x == b.harvest_tools) {
                Some(p) => p,
                None if dig.sets.len() < DIG_MAX => {
                    dig.sets.push(b.harvest_tools.clone());
                    dig.sets.len() - 1
                }
                None => DIG_MAX,
            };
            (mi as u64, hi as u64)
        });
        f |= mi << F::DIG_MAT_SHIFT | hi << F::DIG_HAR_SHIFT;

        ints[i * 4] = f as u32;
        ints[i * 4 + 1] = (f >> 32) as u32;
        let sh = reg.shape_id(s);
        let (a, cnt) = match reg.shape_boxes(sh) {
            Some(bx) => (first[sh as usize], bx.len() as u32),
            None => (0, 0),
        };
        ints[i * 4 + 2] = a;
        ints[i * 4 + 3] = cnt;
    }
    TableRows {
        ints,
        nums,
        boxes,
        dig,
    }
}
