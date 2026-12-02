//! Port of src/work/builder (the Litematica station builder, TASK-20261117-070; docs/proposed/bot-rust/builder.md): a blueprint becomes cells in
//! placement order and units ([`plan`], [`order`], [`cells`]), a bot picks a STATION to place many of them from ([`stations`]), fetches what they
//! need in one trip ([`supply`]), keeps its own area of the structure ([`posts`]); [`gate`] is the ledger's gate of a unit; [`run`] runs one unit
//! over the work env (NAV walks, blind placements with orient's recipes, read back); [`job`] is the build job (jobs/build.js `createBuildJob`).
//!
//! The JS is the oracle: every pure function here gives the JS result exactly (tests/builder_l3.rs against scripts/bot/builder_fixtures.js),
//! including the orders JS gets from Map / Set insertion and stable sorts. The world comes in as a [`View`] (state ids, read from the shared world
//! store, no object per read).

pub mod cells;
pub mod costsim;
pub mod gate;
pub mod job;
pub mod l4;
pub mod l4_unit;
pub mod order;
pub mod plan;
pub mod policy;
pub mod posts;
pub mod run;
pub mod stations;
pub mod supply;
pub mod trips;

pub use aipcore::walk::K;

/// A direction of orient.js's `DIR`, in the planner's order of preference of a support (`DIRS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    Down,
    North,
    South,
    East,
    West,
    Up,
}

/// `['down', 'north', 'south', 'east', 'west', 'up']`.
pub const DIRS: [Dir; 6] = [
    Dir::Down,
    Dir::North,
    Dir::South,
    Dir::East,
    Dir::West,
    Dir::Up,
];

impl Dir {
    pub fn name(self) -> &'static str {
        match self {
            Dir::Down => "down",
            Dir::North => "north",
            Dir::South => "south",
            Dir::East => "east",
            Dir::West => "west",
            Dir::Up => "up",
        }
    }
    pub fn of(s: &str) -> Option<Dir> {
        Some(match s {
            "down" => Dir::Down,
            "north" => Dir::North,
            "south" => Dir::South,
            "east" => Dir::East,
            "west" => Dir::West,
            "up" => Dir::Up,
            _ => return None,
        })
    }
    /// `DIR[d]`.
    pub fn v(self) -> [i32; 3] {
        match self {
            Dir::North => [0, 0, -1],
            Dir::South => [0, 0, 1],
            Dir::West => [-1, 0, 0],
            Dir::East => [1, 0, 0],
            Dir::Up => [0, 1, 0],
            Dir::Down => [0, -1, 0],
        }
    }
    /// `OPP[d]`.
    pub fn opp(self) -> Dir {
        match self {
            Dir::North => Dir::South,
            Dir::South => Dir::North,
            Dir::West => Dir::East,
            Dir::East => Dir::West,
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
        }
    }
}

/// A cell position.
pub type P3 = [i32; 3];

/// `at(c, d)`.
#[inline]
pub fn at(c: P3, d: Dir) -> P3 {
    let v = d.v();
    [c[0] + v[0], c[1] + v[1], c[2] + v[2]]
}

/// A cell's key in the plan: its position, `w` for the water of a waterlogged block (JS `"x,y,z"` / `"x,y,zw"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub p: P3,
    pub w: bool,
}

impl Key {
    pub fn pos(p: P3) -> Key {
        Key { p, w: false }
    }
    pub fn text(&self) -> String {
        format!(
            "{},{},{}{}",
            self.p[0],
            self.p[1],
            self.p[2],
            if self.w { "w" } else { "" }
        )
    }
    /// The JS key back ("x,y,z" or "x,y,zw").
    pub fn parse(s: &str) -> Option<Key> {
        let (s, w) = match s.strip_suffix('w') {
            Some(t) => (t, true),
            None => (s, false),
        };
        let mut it = s.split(',').map(|v| v.parse::<i32>().ok());
        let p = [it.next()??, it.next()??, it.next()??];
        it.next().is_none().then_some(Key { p, w })
    }
}

/// `"x,y,z"`.
pub fn pkey(p: P3) -> String {
    format!("{},{},{}", p[0], p[1], p[2])
}

/// The world as the builder reads it (world.js `fromBot`: `kindAt`, `nameAt`, `blockAt(...).getProperties()`), by state id: a read is a
/// lookup, no Block object. `sid` None: the cell is not loaded.
pub trait View {
    fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32>;
    /// world.js `kindOf` of a state
    fn kind_of(&self, s: u32) -> K;
    /// the block's name without `minecraft:` (mineflayer's `name`)
    fn name_of(&self, s: u32) -> &str;
    /// `String(getProperties()[k])` (None: the block has no such property)
    fn prop_of(&self, s: u32, k: &str) -> Option<&str>;

    /// `kindAt` ('unknown' when not loaded).
    fn kind(&mut self, x: i32, y: i32, z: i32) -> K {
        match self.sid(x, y, z) {
            Some(s) => self.kind_of(s),
            None => K::Unknown,
        }
    }
    /// `String(w.nameAt(x, y, z) || '').replace(/^minecraft:/, '')`: '' when not loaded.
    fn name(&mut self, x: i32, y: i32, z: i32) -> &str {
        match self.sid(x, y, z) {
            Some(s) => self.name_of(s),
            None => "",
        }
    }
}

/// The view of a bot's world in the host (skills::world::Wv: the bot's snapshot of the shared store with its predictions in front).
impl View for crate::skills::world::Wv<'_> {
    fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        crate::skills::world::Wv::sid(self, x, y, z)
    }
    fn kind_of(&self, s: u32) -> K {
        crate::skills::world::kind_of_state(self.table, s, self.no_vines)
    }
    fn name_of(&self, s: u32) -> &str {
        crate::work::pat::bare(crate::skills::world::state_name(self.reg, s))
    }
    fn prop_of(&self, s: u32, k: &str) -> Option<&str> {
        self.reg.state_property(s, k).map(|v| match v {
            crate::data::PropValue::Bool(true) => "true",
            crate::data::PropValue::Bool(false) => "false",
            crate::data::PropValue::Str(t) => t,
        })
    }
}

/// The virtual world of costsim.js and tests/test_build_plan_pure.js: ground (stone) at and below `deck`, blocks set by the simulation; a
/// block's kind from its name (THIN: air, PART: partial, lava: danger); `blockAt` gives its properties with `level: '0'` and `waterlogged:
/// 'true'` for a cell poured into. States are interned (name, props) so reads are lookups.
#[derive(Clone, Debug, Default)]
pub struct VWorld {
    pub deck: i32,
    /// costsim.js's THIN (portals, soul fire and rails too); false: test_build_plan_pure.js's (torch, sign, wire, repeater, comparator)
    pub costsim: bool,
    cells: std::collections::HashMap<P3, u32>,
    wl: std::collections::HashSet<P3>,
    states: Vec<(String, crate::work::js::Props)>,
    index: std::collections::HashMap<(String, crate::work::js::Props), u32>,
}

/// costsim.js THIN (`all`) or test_build_plan_pure.js's.
fn vthin(n: &str, all: bool) -> bool {
    let base = ["torch", "sign", "redstone_wire", "repeater", "comparator"];
    base.iter().any(|s| n.ends_with(s))
        || (all
            && ["nether_portal", "soul_fire", "rail"]
                .iter()
                .any(|s| n.ends_with(s)))
}
/// costsim.js PART.
fn vpart(n: &str) -> bool {
    [
        "stairs",
        "trapdoor",
        "hopper",
        "chest",
        "bed",
        "piston",
        "composter",
        "fence_gate",
        "wall",
        "slab",
    ]
    .iter()
    .any(|s| n.ends_with(s))
}

impl VWorld {
    pub fn new(deck: i32, costsim: bool) -> VWorld {
        let mut w = VWorld {
            deck,
            costsim,
            ..VWorld::default()
        };
        w.intern("stone", &[]); // 0
        w.intern("air", &[]); // 1
        w
    }
    fn intern(&mut self, name: &str, props: &[(String, String)]) -> u32 {
        let k = (name.to_string(), props.to_vec());
        if let Some(&s) = self.index.get(&k) {
            return s;
        }
        let s = self.states.len() as u32;
        self.states.push(k.clone());
        self.index.insert(k, s);
        s
    }
    /// `set(x, y, z, name, props)`.
    pub fn set(&mut self, p: P3, name: &str, props: &[(String, String)]) {
        let s = self.intern(name, props);
        self.cells.insert(p, s);
    }
    /// `waterlog(x, y, z)`.
    pub fn waterlog(&mut self, p: P3) {
        self.wl.insert(p);
    }
    fn get(&self, p: P3) -> u32 {
        match self.cells.get(&p) {
            Some(&s) => s,
            None if p[1] <= self.deck => 0,
            None => 1,
        }
    }
    /// The state as the builder reads it: a waterlogged cell is its own state (bit 31).
    fn state_at(&self, p: P3) -> u32 {
        self.get(p) | if self.wl.contains(&p) { 1 << 31 } else { 0 }
    }
}

impl View for VWorld {
    fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        Some(self.state_at([x, y, z]))
    }
    fn kind_of(&self, s: u32) -> K {
        let n = self.name_of(s);
        if n == "air" {
            K::Air
        } else if n == "water" {
            K::Water
        } else if n == "lava" {
            K::Danger
        } else if vthin(n, self.costsim) {
            K::Air
        } else if vpart(n) {
            K::Partial
        } else {
            K::Solid
        }
    }
    fn name_of(&self, s: u32) -> &str {
        self.states
            .get((s & !(1 << 31)) as usize)
            .map_or("air", |e| e.0.as_str())
    }
    /// `{ ...b.props, level: '0', ...(waterlogged ? { waterlogged: 'true' } : {}) }`
    fn prop_of(&self, s: u32, k: &str) -> Option<&str> {
        if k == "level" {
            return Some("0");
        }
        if k == "waterlogged" && s & (1 << 31) != 0 {
            return Some("true");
        }
        self.states
            .get((s & !(1 << 31)) as usize)
            .and_then(|e| crate::work::js::get(&e.1, k))
    }
}
