//! Port of src/build/job.js: one build, shared by every bot of its crew. The target, the work a survey found, who holds which piece of it,
//! the stage the build is in, and the end. Each bot claims a station and the tasks it can reach from there (drive.rs does them). No world
//! reads of its own: the bot that claims lends its view ([`JobBot`]).
//!
//! Stages, each starting when the one before has no task left (a survey decides; every survey sees the whole box again):
//!   prepare (seal, fill, clear), place (every block by its recipe, bottom-up within a window of layers, dependencies first), late (fluids,
//!   portals, contents), settle (a few seconds for the circuit, then one more survey: nothing left = done).
//!
//! Ownership (docs/proposed/bot-rust/build-crews.md): a `BuildJob` is behind one lock per crew; every method runs to its end under it, as a
//! JS method ran to its end on the one thread (the survey too: the JS yielded every 8000 cells, see the doc). The facts the crew planner
//! reads (`JobFacts`: tasks' kinds, claims, stations, ledger, target ...) live in `f` and are kept in step with the job's own maps by the
//! writers here (`set_task`, `del_task`, `set_kind`, `claim_set` ...), so a `CrewRules` borrows them without a copy.

use super::facts::{self, box_dist, eye_of, JobFacts};
use super::ledger::{Cell, Clock, Entry, Mark, TempLedger};
use super::machine;
use super::state::{self as S, St};
use super::target::Target;
use super::task::{key, Kind, Stage, Task, TaskRef};
use crate::proto::json::Json;
use crate::work::js;
use crate::work::ordmap::{bump, Counts, OrdMap};
use crate::work::pat::{alt, az_};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const REACH: f64 = 4.4;
pub const WINDOW: i32 = 7;
pub const MAX_FAILS: f64 = 8.0;
pub const BATCH: usize = 64;
pub const ROUNDS: u32 = 3;
pub const TEMP_ROUNDS: u32 = 3;
pub const PER_SECTOR: usize = 2;
pub const TILE: i32 = 4;
pub const REVIVE_MS: f64 = 90000.0;
pub const REVIVE_MAX: u32 = 3;
pub const PIT_ROUNDS: u32 = 3;
pub const FEW_LEFT: usize = 150;
pub const FEW_MS: f64 = 300000.0;
pub const STALL_MS: f64 = 40000.0;
pub const QUIET_TAIL: usize = 40;
const N6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
const N5W: [[i32; 3]; 5] = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]];

/// `NOPROGRESS_MS` (env BUILD_NOPROGRESS_S, default 180 s).
pub fn noprogress_ms() -> f64 {
    let s = std::env::var("BUILD_NOPROGRESS_S").ok();
    js::number_or(s.as_deref(), 180.0) * 1000.0
}

/// job.js `TERRAIN`: natural ground a stance may be dug into (outside the box).
pub fn terrain(n: &str) -> bool {
    matches!(
        n,
        "dirt"
            | "grass_block"
            | "coarse_dirt"
            | "podzol"
            | "rooted_dirt"
            | "mud"
            | "clay"
            | "stone"
            | "deepslate"
            | "cobblestone"
            | "andesite"
            | "diorite"
            | "granite"
            | "tuff"
            | "calcite"
            | "gravel"
            | "sand"
            | "red_sand"
            | "sandstone"
            | "red_sandstone"
            | "terracotta"
            | "netherrack"
            | "basalt"
            | "blackstone"
            | "soul_sand"
            | "soul_soil"
            | "crimson_nylium"
            | "warped_nylium"
            | "snow_block"
            | "moss_block"
            | "end_stone"
            | "smooth_basalt"
            | "dripstone_block"
    ) || n.strip_suffix("_terracotta").is_some_and(|p| az_(p, true))
        || n.strip_suffix("_ore").is_some_and(|p| az_(p, false))
}

/// job.js `NATURAL`: a block terrain makes.
pub fn natural(n: &str) -> bool {
    alt(
        n,
        &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "deepslate",
            "tuff",
            "calcite",
            "dirt",
            "coarse_dirt",
            "rooted_dirt",
            "podzol",
            "mycelium",
            "grass_block",
            "mud",
            "clay",
            "sand",
            "red_sand",
            "sandstone",
            "red_sandstone",
            "gravel",
            "snow_block",
            "ice",
            "packed_ice",
            "blue_ice",
            "obsidian",
            "netherrack",
            "basalt",
            "blackstone",
            "end_stone",
            "terracotta",
            "moss_block",
            "dripstone_block",
            "amethyst_block",
            "budding_amethyst",
            "magma_block",
            "soul_sand",
            "soul_soil",
            "glowstone",
            "pumpkin",
            "melon",
            "cobblestone",
            "mossy_cobblestone",
            "bedrock",
        ],
        &["_terracotta", "_ore", "_log", "_wood", "_leaves"],
        &[],
    )
}

/// `ownKind(t, name)`: a block of the build's items that terrain never makes.
pub fn own_kind(t: &Target, name: &str) -> bool {
    let n = S::bare(name);
    !natural(n) && t.item_count(n).is_some()
}

/// survey.js `REPLACEABLE` (vanilla canBeReplaced apart from fluids).
pub fn replaceable(n: &str) -> bool {
    matches!(
        n,
        "air"
            | "cave_air"
            | "void_air"
            | "short_grass"
            | "tall_grass"
            | "fern"
            | "large_fern"
            | "dead_bush"
            | "bush"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "vine"
            | "glow_lichen"
            | "snow"
            | "seagrass"
            | "tall_seagrass"
            | "crimson_roots"
            | "warped_roots"
            | "nether_sprouts"
            | "hanging_roots"
            | "fire"
            | "soul_fire"
            | "light"
            | "structure_void"
            | "leaf_litter"
            | "resin_clump"
            | "sculk_vein"
    )
}

/// survey.js `FLUID(s)`: water, lava or a bubble column (the waterlogged term of the JS is `&& false`).
pub fn fluid_seen(s: Option<&St>) -> bool {
    s.is_some_and(|s| s.name == "water" || s.name == "lava" || s.name == "bubble_column")
}

fn wet(h: &St) -> bool {
    h.name == "water" || h.name == "lava" || h.prop("waterlogged") == Some("true")
}

/// `(cell) -> state | AIR` of place.js's world accessor: a block with its outline boxes (cell-local).
#[derive(Clone, Debug, PartialEq)]
pub struct OBlock {
    pub name: String,
    pub props: js::Props,
    pub shapes: Vec<[f64; 6]>,
}
impl OBlock {
    /// place.js `AIR`.
    pub fn air() -> OBlock {
        OBlock {
            name: "air".into(),
            props: Vec::new(),
            shapes: Vec::new(),
        }
    }
    /// A full cube of `name` (the claim's own blocks and a pillar's top in the click search).
    pub fn cube(name: &str) -> OBlock {
        OBlock {
            name: name.to_string(),
            props: Vec::new(),
            shapes: vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
        }
    }
}

/// The cells a caller has just changed for the click search (`over`: key -> state).
pub type Over = HashMap<Cell, OBlock>;

/// A stance: the feet cell, and the lean over an edge (`{...f, lean: [dx, dz]}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stance {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub lean: Option<[i32; 2]>,
}
impl Stance {
    pub fn at(c: Cell) -> Stance {
        Stance {
            x: c.0,
            y: c.1,
            z: c.2,
            lean: None,
        }
    }
    pub fn cell(&self) -> Cell {
        (self.x, self.y, self.z)
    }
}

/// move.js `View.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VKind {
    Free,
    Solid,
    Avoid,
    Water,
    Unknown,
}

/// The claim's picture of the world as movement sees it (move.js `View` with the bot's mover rules), over one reading of the world for the
/// whole claim (the JS claim is synchronous: no packet lands inside it).
pub trait StanceView {
    fn kind(&mut self, x: i32, y: i32, z: i32) -> VKind;
    fn free(&mut self, x: i32, y: i32, z: i32) -> bool {
        matches!(self.kind(x, y, z), VKind::Free | VKind::Water)
    }
    fn fits(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.free(x, y, z) && self.free(x, y + 1, z)
    }
    fn stands(&mut self, x: i32, y: i32, z: i32) -> bool;
    fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool;
    fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool;
    fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool;
    /// `view.raw(x, y, z).name` (None: not loaded)
    fn raw_name(&mut self, x: i32, y: i32, z: i32) -> Option<String>;
}

/// What the survey gives the job (survey.js `survey`'s result).
#[derive(Clone, Debug, Default)]
pub struct SurveyOut {
    pub tasks: Vec<Task>,
    pub unknown: usize,
    pub right: usize,
    pub dynamic: usize,
    pub have: Vec<Option<St>>,
    pub phased: usize,
    pub kept: Vec<Task>,
}

/// What a job reads through the bot whose view it borrows (world.js `seen`, move.js `feet` and `View`, place.js `botWorld` / `ways` /
/// `clickable`, recover.js `getBack`, survey.js `survey`). `Way` / `Click`: place.js's answers, opaque to the job.
pub trait JobBot {
    type Way: Clone + std::fmt::Debug + Send;
    type Click: Clone + std::fmt::Debug + Send;
    /// `bot.username`
    fn username(&self) -> String;
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St>;
    /// move.js `feet(bot)`
    fn feet(&mut self) -> Cell;
    /// `botWorld(bot, over).block(x, y, z)`
    fn block(&mut self, over: &Over, x: i32, y: i32, z: i32) -> Option<OBlock>;
    /// `P.ways(botWorld(bot, over), tk, want, item, [f], {max: 1, noUnder})[0]`
    fn way(
        &mut self,
        over: &Over,
        tk: &Task,
        want: &St,
        item: &str,
        f: Stance,
        no_under: bool,
    ) -> Option<Self::Way>;
    /// `P.clickable(botWorld(bot, over), at, f, {faces: up_only ? ['up'] : default})`
    fn clickable(&mut self, over: &Over, at: Cell, f: Stance, up_only: bool)
        -> Option<Self::Click>;
    /// recover.js `getBack(bot, block, item)`: Ok, or the reason
    fn get_back(&mut self, block: &str, item: &str) -> Result<(), String>;
    /// `this.pool ? [...this.pool.bots] : [[name, bot]]` filtered by `b.entity && getBack(b, block, item).ok`: the names, in the pool's order
    fn crew_get_back(&mut self, block: &str, item: &str) -> Vec<String>;
    /// `survey(this.t, bot, {lit: new Set()})`
    fn survey(&mut self, t: &Target) -> SurveyOut;
    /// `new View(bot, moverRules.get(name) || {canDig: () => false})` over the job's facts
    fn view<'a>(&'a mut self, f: &'a JobFacts) -> Box<dyn StanceView + 'a>;
}

/// How a task is done from a stance (`_way`): a placement's click, a face to dig, a fix's click, a portal's lighting, a pour (it brings its
/// own aim), a container's click, or the descent of a temporary column (`{way: true, descend: true}`).
#[derive(Clone, Debug)]
pub enum Way<W, C> {
    Ways(W),
    Dig(C),
    Fix(C),
    Light { light: Cell, click: C },
    Pour,
    Contents(C),
    Descend,
}

/// A batch entry (`{...tk, way}`): a copy of the task as it was at the claim, and how.
#[derive(Clone, Debug)]
pub struct Claimed<W, C> {
    pub tk: Task,
    pub way: Way<W, C>,
}
impl<W, C> Claimed<W, C> {
    pub fn descend(&self) -> bool {
        matches!(self.way, Way::Descend)
    }
}

/// A claim's answer.
#[derive(Clone, Debug)]
pub enum Claim<W, C> {
    /// `{station, tasks, run?}`
    Work {
        station: Cell,
        tasks: Vec<Claimed<W, C>>,
        run: Option<[i32; 2]>,
    },
    /// `{need: {item: n}}`
    Need(Counts),
    /// `{moveOff: true}`
    MoveOff,
}

/// A bot's record in the job (`job.bots`): its station (feet cell and the one over it) and its position at the claim.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BotRec {
    pub station: Option<[Cell; 2]>,
    pub pos: Option<Cell>,
}

/// One area of the ground plan (`_parts`).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub x0: i32,
    pub x1: i32,
    pub z0: i32,
    pub z1: i32,
    pub work: f64,
}

/// The mover's flood from where the bot stands (drive.js `job.floods`): cost per reachable cell, the temporary blocks the best way to it
/// places, whether the search ran out of cells (complete).
#[derive(Clone, Debug, Default)]
pub struct Flood {
    pub from: String,
    pub at: f64,
    pub cost: HashMap<Cell, f64>,
    pub placed: HashMap<Cell, f64>,
    pub complete: bool,
}

/// `job.reachOf.get(name)`.
#[derive(Clone, Debug, Default)]
pub struct ReachOf {
    pub from: String,
    pub cells: HashSet<Cell>,
}

/// One history line of the surveys.
#[derive(Clone, Debug)]
pub struct Hist {
    pub t: f64,
    pub why: String,
    pub stage: Stage,
    pub right: usize,
    pub dynamic: usize,
    pub unknown: usize,
    pub by: Counts,
    pub parked: usize,
}

/// `job.result` when the build ends by itself.
#[derive(Clone, Debug)]
pub struct BuildResult {
    pub ok: bool,
    pub right: usize,
    pub dynamic: usize,
    pub parked: Vec<(String, String)>,
    pub minutes: f64,
    pub stats: OrdMap<String, Json>,
}

/// The pit phase (job.planPit): the box of columns to dig, the pit job (the work layer's, created by the caller), done, the cells, when.
#[derive(Clone, Debug)]
pub struct PitPhase {
    pub box_: PitBox,
    pub done: bool,
    pub stalled: bool,
    pub cells: usize,
    pub at: f64,
    pub method: String,
    pub lanes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitBox {
    pub x0: i32,
    pub x1: i32,
    pub z0: i32,
    pub z1: i32,
    pub top: i32,
    pub bottom: i32,
}

/// A bot's ten-minute record (`record(name)`).
#[derive(Clone, Debug, Default)]
pub struct Rec {
    pub ok: Vec<f64>,
    pub bad: Vec<f64>,
    pub empty: Vec<f64>,
}

/// The supply as read (supply.js readSupply's totals, the part the job reads).
#[derive(Clone, Debug, Default)]
pub struct SupplyTotals {
    pub totals: OrdMap<String, f64>,
}

/// An insertion-ordered set of task references by identity (a JS `Set` of task objects).
#[derive(Clone, Debug, Default)]
pub struct RefSet {
    m: OrdMap<usize, TaskRef>,
}
impl RefSet {
    fn id(t: &TaskRef) -> usize {
        t.addr()
    }
    pub fn add(&mut self, t: &TaskRef) {
        self.m.set(Self::id(t), t.clone());
    }
    pub fn delete(&mut self, t: &TaskRef) {
        self.m.delete(&Self::id(t));
    }
    pub fn has(&self, t: &TaskRef) -> bool {
        self.m.has(&Self::id(t))
    }
    pub fn list(&self) -> Vec<TaskRef> {
        self.m.values().cloned().collect()
    }
    pub fn len(&self) -> usize {
        self.m.len()
    }
    pub fn is_empty(&self) -> bool {
        self.m.is_empty()
    }
}

/// The options (`this.o`).
#[derive(Clone, Debug)]
pub struct Opts {
    pub reach: f64,
    pub window: i32,
}

/// job.js `bodyCovers(f, c)`.
pub fn body_covers(f: Cell, c: Cell) -> bool {
    c.0 == f.0 && c.2 == f.2 && (c.1 == f.1 || c.1 == f.1 + 1)
}

/// job.js `stationsAround(c, reach, down)`: feet cells around a task cell, nearest first (stable by score, as V8's sort).
pub fn stations_around(c: Cell, reach: f64, down: bool) -> Vec<Cell> {
    let r = reach.floor() as i32;
    let mut out: Vec<(Cell, f64)> = Vec::new();
    for dy in -3..=6 {
        for dx in -r..=r {
            for dz in -r..=r {
                let d = js::hypot(dx as f64, dz as f64);
                if d > reach {
                    continue;
                }
                let s = d * 0.5 + ((dy - if down { 0 } else { 1 }) as f64).abs();
                out.push(((c.0 + dx, c.1 + dy, c.2 + dz), s));
            }
        }
    }
    out.sort_by(|a, b| js_cmp(a.1 - b.1));
    out.into_iter().map(|e| e.0).collect()
}

/// A JS comparator's result as an ordering (NaN and 0 keep the order, as V8's stable sort does).
pub fn js_cmp(d: f64) -> std::cmp::Ordering {
    if d < 0.0 {
        std::cmp::Ordering::Less
    } else if d > 0.0 {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

/// `${Math.floor(x / 8)},...`: a task's bucket.
pub fn bucket_of(x: i32, y: i32, z: i32) -> String {
    format!(
        "{},{},{}",
        x.div_euclid(8),
        y.div_euclid(8),
        z.div_euclid(8)
    )
}

/// 'x,y,z' -> cell (None for `portal@...` and container goals' keys).
pub fn cell_of_key(k: &str) -> Option<Cell> {
    let mut it = k.split(',');
    let x = it.next()?.parse().ok()?;
    let y = it.next()?.parse().ok()?;
    let z = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((x, y, z))
}

fn c3(c: [i32; 3]) -> Cell {
    (c[0], c[1], c[2])
}

/// `String(...).replace(/-?\d+/g, '#')`.
pub fn hash_digits(s: &str) -> String {
    let mut out = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let neg = b[i] == '-' && i + 1 < b.len() && b[i + 1].is_ascii_digit();
        if b[i].is_ascii_digit() || neg {
            i += if neg { 1 } else { 0 };
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            out.push('#');
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `s.slice(0, n)` in UTF-16 units (the messages are ASCII apart from names).
pub fn head(s: &str, n: usize) -> String {
    super::ledger::utf16_head(s, n)
}

/// `JSON.stringify` of a counter object.
pub fn counts_json(c: &Counts) -> String {
    Json::Obj(c.iter().map(|(k, v)| (k.clone(), Json::Num(*v))).collect()).to_string()
}

/// The state as `S.str(name, S.decidedProps(name, props)).replace('minecraft:', '')`.
pub fn state_str(w: &St) -> String {
    S::str_of(&w.name, &S::decided_props(&w.name, &w.props)).replacen("minecraft:", "", 1)
}

mod claim;
pub mod load;
pub mod order;
pub mod rails;
mod stage;
pub mod tour;
mod work;
pub use claim::{bridge_from, Done, Prev};
pub use stage::wet_around;
pub use work::{Blocked, Cand, Leftover};

/// The pit the job's terrain goes through (src/work/jobs/pit.js, the work layer's; created by the caller's factory): what the job asks of it.
pub trait PitHandle: Send {
    /// `impl.wrapUp()`
    fn wrap_up(&mut self);
    /// `JSON.stringify(impl.ledger.progress())`
    fn progress(&self) -> String;
    /// `impl.plan.regions.length`
    fn regions(&self) -> usize;
}
/// `pit.createPitJob(box, PIT_LEDGER, {lanes, method, road: false, plants: true})`.
pub type PitFactory = Arc<dyn Fn(PitBox, usize, &str) -> Box<dyn PitHandle> + Send + Sync>;

/// The place claims' averages for the minute's log line (`job.pstat`).
#[derive(Clone, Debug, Default)]
pub struct PStat {
    pub n: f64,
    pub ready: f64,
    pub doable: f64,
    pub reach: f64,
    pub batch: f64,
    pub no_way: f64,
}

/// One build (job.js `BuildJob`).
pub struct BuildJob {
    pub t: Arc<Target>,
    pub o: Opts,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    pub now: Clock,
    /// the facts the crew planner reads: target, ledger, tasks' kinds, claims, stations, columns, routes, depot, sites, anchor
    pub f: JobFacts,
    pub stage: Stage,
    pub tasks: OrdMap<String, TaskRef>,
    pub buckets: OrdMap<String, Vec<TaskRef>>,
    pub claims: OrdMap<String, String>,
    pub fails: OrdMap<String, f64>,
    pub parked: OrdMap<String, String>,
    pub cool: OrdMap<String, f64>,
    pub bots: OrdMap<String, BotRec>,
    pub skips: OrdMap<String, f64>,
    pub no_stance: OrdMap<String, f64>,
    pub rounds: u32,
    pub temp_rounds: u32,
    pub history: Vec<Hist>,
    pub started: f64,
    pub done: bool,
    pub result: Option<BuildResult>,
    /// the items the supply holds (None: not read yet)
    pub available: Option<OrdMap<String, ()>>,
    pub seal_item: String,
    pub untemps: RefSet,
    pub sector: OrdMap<String, usize>,
    pub temp_item: Option<String>,
    /// walk, dig, place, trip, idle, claim, peer (ms)
    pub time: OrdMap<String, f64>,
    pub stats: OrdMap<String, Json>,
    /// tempblocks.js `only()`: the operator's temporary block kinds
    pub temp_only: Vec<String>,
    pub pit_factory: Option<PitFactory>,
    pub pit_impl: Option<Box<dyn PitHandle>>,
    // (the fields JS adds on first use)
    pub survey_at: f64,
    pub poured_once: bool,
    pub endgame: bool,
    pub wrapping: bool,
    pub fluid_left: bool,
    pub pit_rounds: u32,
    pub pit_phase: Option<PitPhase>,
    /// the survey generation `this.tasks` / `this.buckets` belong to (JS compares the Map objects)
    pub gen: u64,
    pit_for: Option<u64>,
    pub contents_done: HashSet<String>,
    pub parked_tk: OrdMap<String, (TaskRef, f64)>,
    pub revived: OrdMap<String, u32>,
    pub scaffold_for: OrdMap<String, String>,
    pub unblocks: OrdMap<String, Option<String>>,
    pub lost: OrdMap<String, f64>,
    pub supply: Option<SupplyTotals>,
    pub out_of_stock: Option<OrdMap<String, ()>>,
    pub parts: Option<(Vec<Part>, bool)>,
    /// (TASK-092, A1) the crew's tour areas (`job/tour.rs`), recomputed after a load
    pub tour: tour::Tours,
    tile_sec: Option<(i32, i32, Vec<i32>)>,
    local: Option<(i32, i32, Vec<f64>)>,
    /// Height bands of the blueprint (absolute y ranges split at vertical gaps) and each band's tile window (`frontier_now`).
    bands: Vec<(i32, i32)>,
    /// The cells of the target's scaffolding columns above their foot: raised from the foot (`drive::column`), never claimed.
    col_cells: Option<HashSet<Cell>>,
    band_low: Vec<Vec<f64>>,
    pub frontier_max: f64,
    front_dirty: bool,
    front_at: f64,
    pub frontier: f64,
    pub clear_top: f64,
    pub win_boost: f64,
    pub relaxed: bool,
    pub stall_since: f64,
    /// The planned partial order (`BUILD_ORDER`, job/order.rs): a place task waits for its predecessors.
    pub plan: Option<order::Plan>,
    pub settle_at: f64,
    few: Option<(f64, usize, f64)>,
    pub used: OrdMap<String, OrdMap<String, f64>>,
    pub scaffolds: HashSet<String>,
    pub scaf_next: OrdMap<String, String>,
    known: OrdMap<String, OrdMap<Cell, (Option<f64>, f64)>>,
    bad: OrdMap<String, OrdMap<Cell, f64>>,
    sn: OrdMap<String, (f64, Counts)>,
    cn: Option<(f64, Counts)>,
    recs: OrdMap<String, Rec>,
    pub ok_at: f64,
    quiet_logged: bool,
    pub nothing_why: Option<String>,
    pub last_claim_info: Option<String>,
    pub pstat: Option<PStat>,
    probe_log: OrdMap<String, Vec<f64>>,
    pub probes: OrdMap<String, Vec<Cell>>,
    pub pocketed: OrdMap<String, ()>,
    pub reach_of: OrdMap<String, ReachOf>,
    pub floods: OrdMap<String, Flood>,
    pub temps_of: OrdMap<String, f64>,
    /// `job.ownBlock` is set (drive.js sets it at a bot's start)
    pub own_block: bool,
    /// `job.moverRules.has(name)`
    pub mover_rules: HashSet<String>,
    ign: Option<(u64, Vec<TaskRef>)>,
    offer_at: f64,
    revive_at: f64,
    pub frontier_at: f64,
    diag_at: f64,
    /// the rail plan's progress per group (job/rails.rs)
    pub rail_phase: Vec<rails::RailPhase>,
    /// place tasks of planned rails (and their temporary rails) that must wait for their step
    pub rail_hold: HashSet<String>,
}

fn stats0() -> OrdMap<String, Json> {
    let mut s = OrdMap::new();
    for k in [
        "placed",
        "cleared",
        "scaffolds",
        "sealed",
        "filled",
        "fixed",
        "poured",
        "lit",
        "contents",
        "untemp",
        "failed",
        "surveys",
        "escapes",
        "trips",
    ] {
        s.set(k.to_string(), Json::Num(0.0));
    }
    s
}

impl BuildJob {
    /// `new BuildJob(target, opts)`: the log and the clock (`opts.sealItem`, `available`, `tempItem` are fields).
    pub fn new(t: Arc<Target>, now: Clock, log: Arc<dyn Fn(&str) + Send + Sync>) -> BuildJob {
        let started = now();
        let plan = match order::Plan::from_env(t.bx) {
            Ok(p) => {
                if let Some(p) = &p {
                    log(&format!(
                        "[build] planned order: {} cells with predecessors",
                        p.after.len()
                    ));
                }
                p
            }
            Err(e) => {
                log(&format!("[build] {e}; building without a planned order"));
                None
            }
        };
        let mut time = OrdMap::new();
        for k in [
            "walk", "dig", "place", "trip", "idle", "claim", "peer", "untemp",
        ] {
            time.set(k.to_string(), 0.0);
        }
        BuildJob {
            f: {
                let mut f = JobFacts::new(t.clone(), TempLedger::new(now.clone()));
                f.scaffold_cols = crate::build::drive::column::columns(&t);
                // the plan's access columns too (TASK-092): no bot digs through them while they stand (wrap-up takes them out again)
                if let Some(p) = plan.as_ref() {
                    f.scaffold_cols.extend(p.columns.iter().map(|&(x, z, top)| {
                        crate::build::drive::column::Column {
                            x,
                            z,
                            y0: t.bx[1],
                            y1: top,
                            temp: true,
                        }
                    }));
                }
                f
            },
            t,
            o: Opts {
                reach: REACH,
                window: WINDOW,
            },
            log,
            now,
            stage: Stage::Survey,
            tasks: OrdMap::new(),
            buckets: OrdMap::new(),
            claims: OrdMap::new(),
            fails: OrdMap::new(),
            parked: OrdMap::new(),
            cool: OrdMap::new(),
            bots: OrdMap::new(),
            skips: OrdMap::new(),
            no_stance: OrdMap::new(),
            rounds: 0,
            temp_rounds: 0,
            history: Vec::new(),
            started,
            done: false,
            result: None,
            available: None,
            seal_item: "smooth_stone".into(),
            untemps: RefSet::default(),
            sector: OrdMap::new(),
            tour: tour::Tours::default(),
            temp_item: None,
            time,
            stats: stats0(),
            temp_only: Vec::new(),
            pit_factory: None,
            pit_impl: None,
            survey_at: 0.0,
            poured_once: false,
            endgame: false,
            wrapping: false,
            fluid_left: false,
            pit_rounds: 0,
            pit_phase: None,
            gen: 0,
            pit_for: None,
            contents_done: HashSet::new(),
            parked_tk: OrdMap::new(),
            revived: OrdMap::new(),
            scaffold_for: OrdMap::new(),
            unblocks: OrdMap::new(),
            lost: OrdMap::new(),
            supply: None,
            out_of_stock: None,
            parts: None,
            tile_sec: None,
            local: None,
            bands: Vec::new(),
            col_cells: None,
            band_low: Vec::new(),
            frontier_max: f64::INFINITY,
            front_dirty: false,
            front_at: 0.0,
            frontier: f64::INFINITY,
            clear_top: f64::NEG_INFINITY,
            win_boost: 0.0,
            relaxed: false,
            stall_since: 0.0,
            plan,
            settle_at: 0.0,
            few: None,
            used: OrdMap::new(),
            scaffolds: HashSet::new(),
            scaf_next: OrdMap::new(),
            known: OrdMap::new(),
            bad: OrdMap::new(),
            sn: OrdMap::new(),
            cn: None,
            recs: OrdMap::new(),
            ok_at: 0.0,
            quiet_logged: false,
            nothing_why: None,
            last_claim_info: None,
            pstat: None,
            probe_log: OrdMap::new(),
            probes: OrdMap::new(),
            pocketed: OrdMap::new(),
            reach_of: OrdMap::new(),
            floods: OrdMap::new(),
            temps_of: OrdMap::new(),
            own_block: false,
            mover_rules: HashSet::new(),
            ign: None,
            offer_at: 0.0,
            revive_at: 0.0,
            frontier_at: 0.0,
            diag_at: 0.0,
            rail_phase: Vec::new(),
            rail_hold: HashSet::new(),
        }
    }

    pub fn ms(&self) -> f64 {
        (self.now)()
    }
    pub fn say(&self, m: &str) {
        (self.log)(m)
    }
    /// `this.stats[k]++` (a key not there yet: `(this.stats[k] || 0) + 1`).
    pub fn inc(&mut self, k: &str) {
        let v = self.stat(k);
        self.stats.set(k.to_string(), Json::Num(v + 1.0));
    }
    pub fn stat(&self, k: &str) -> f64 {
        self.stats
            .get(&k.to_string())
            .and_then(Json::num)
            .unwrap_or(0.0)
    }
    pub fn ledger(&self) -> &TempLedger {
        &self.f.ledger
    }

    // ---- the maps and their mirror in `f` -----------------------------------------------------------------------------------------------

    /// `this.tasks.set(k, tk)`.
    pub fn set_task(&mut self, tr: &TaskRef) {
        let (k, kind) = {
            let t = tr.get();
            (t.k.clone(), t.kind)
        };
        if let Some(c) = cell_of_key(&k) {
            self.f.tasks.insert(c, kind.name().to_string());
        }
        self.tasks.set(k, tr.clone());
    }
    /// `this.tasks.delete(k)`.
    pub fn del_task(&mut self, k: &str) -> Option<TaskRef> {
        if let Some(c) = cell_of_key(k) {
            self.f.tasks.remove(&c);
        }
        self.tasks.delete(&k.to_string())
    }
    /// `tk.kind = kind` on a task object (the mirror follows when it is the map's).
    pub fn set_kind(&mut self, tr: &TaskRef, kind: Kind) {
        let k = {
            let mut t = tr.get();
            t.kind = kind;
            t.k.clone()
        };
        if self.tasks.get(&k).is_some_and(|q| q.ptr_eq(tr)) {
            if let Some(c) = cell_of_key(&k) {
                self.f.tasks.insert(c, kind.name().to_string());
            }
        }
    }
    fn rebuild_task_mirror(&mut self) {
        self.f.tasks.clear();
        for (k, tr) in self.tasks.iter() {
            if let Some(c) = cell_of_key(k) {
                self.f.tasks.insert(c, tr.get().kind.name().to_string());
            }
        }
    }
    pub fn task(&self, k: &str) -> Option<TaskRef> {
        self.tasks.get(&k.to_string()).cloned()
    }
    pub fn has_task(&self, k: &str) -> bool {
        self.tasks.has(&k.to_string())
    }
    /// `this.claims.set(k, name)`.
    pub fn claim_set(&mut self, k: &str, name: &str) {
        if let Some(c) = cell_of_key(k) {
            self.f.claims.insert(c, name.to_string());
        }
        self.claims.set(k.to_string(), name.to_string());
    }
    /// `this.claims.delete(k)`.
    pub fn claim_del(&mut self, k: &str) {
        if let Some(c) = cell_of_key(k) {
            self.f.claims.remove(&c);
        }
        self.claims.delete(&k.to_string());
    }
    fn claims_clear(&mut self) {
        self.claims.clear();
        self.f.claims.clear();
    }
    /// `this.bots.set(name, rec)`.
    pub fn bot_set(&mut self, name: &str, r: BotRec) {
        match &r.station {
            Some(st) => {
                self.f.bots.insert(name.to_string(), st.to_vec());
            }
            None => {
                self.f.bots.remove(name);
            }
        }
        self.bots.set(name.to_string(), r);
    }
    pub fn bot_del(&mut self, name: &str) {
        self.f.bots.remove(name);
        self.bots.delete(&name.to_string());
    }
    fn push_bucket(&mut self, tr: &TaskRef) {
        let bk = {
            let t = tr.get();
            bucket_of(t.x, t.y, t.z)
        };
        match self.buckets.get_mut(&bk) {
            Some(v) => v.push(tr.clone()),
            None => self.buckets.set(bk, vec![tr.clone()]),
        }
    }
    /// `this.tasks.get(tk.k) === tk`.
    fn live(&self, tr: &TaskRef) -> bool {
        let k = tr.get().k.clone();
        self.tasks.get(&k).is_some_and(|q| q.ptr_eq(tr))
    }

    // ---- items ---------------------------------------------------------------------------------------------------------------------

    /// `_itemOf(tk)`.
    pub fn item_of(&self, tk: &Task) -> Option<String> {
        match tk.kind {
            Kind::Fill | Kind::Seal | Kind::Scaffold => Some(
                self.temp_item
                    .clone()
                    .unwrap_or_else(|| self.seal_item.clone()),
            ),
            Kind::Ignite => Some("flint_and_steel".into()),
            Kind::Contents => tk
                .goal
                .and_then(|g| self.t.contents.get(g))
                .map(|g| g.item.clone()),
            _ => self.recipe(tk).and_then(|r| r.item),
        }
    }
    /// `this.t.recipeOf(tk)` (none outside the box).
    pub fn recipe(&self, tk: &Task) -> Option<super::rules::Recipe> {
        if tk.i < 0 {
            return None;
        }
        self.t
            .recipe_of(tk.i as usize, tk.want.as_ref().map(|w| (w, tk.cell())))
            .ok()
            .flatten()
    }
    /// `this.t.wantOf(tk)`.
    pub fn want(&self, tk: &Task) -> St {
        match &tk.want {
            Some(w) => w.clone(),
            None => self.t.state_of(tk.i.max(0) as usize).clone(),
        }
    }
    /// `_contentsTask(g)`.
    pub fn contents_task(&self, gi: usize) -> Task {
        let g = &self.t.contents[gi];
        let mut t = Task::new(g.k.clone(), Kind::Contents, g.i as i64, [g.x, g.y, g.z]);
        t.goal = Some(gi);
        if g.closed {
            t.stage_as = Some(Stage::Place);
        }
        t
    }
    /// `_contentsAfter(tk)`.
    pub fn contents_after(&mut self, tk: &Task) {
        let Some(gs) = self.t.contents_at.get(&(tk.x, tk.y, tk.z)).cloned() else {
            return;
        };
        for gi in gs {
            let g = &self.t.contents[gi];
            if !g.closed
                || self.contents_done.contains(&g.k)
                || self.has_task(&g.k)
                || self.parked.has(&g.k)
            {
                continue;
            }
            let t = TaskRef::new(self.contents_task(gi));
            self.set_task(&t);
            self.push_bucket(&t);
        }
    }
    /// `_closesUnfilled(tk, bot)`.
    pub fn closes_unfilled<B: JobBot>(&self, tk: &Task, bot: &mut B) -> bool {
        if self.t.contents_at.is_empty() {
            return false;
        }
        for [dx, dy, dz] in N6 {
            let c = (tk.x + dx, tk.y + dy, tk.z + dz);
            let Some(gs) = self.t.contents_at.get(&c) else {
                continue;
            };
            let held = gs.iter().any(|&gi| {
                let g = &self.t.contents[gi];
                g.closed && !self.contents_done.contains(&g.k) && !self.parked.has(&g.k)
            });
            if !held {
                continue;
            }
            let open: Vec<[i32; 3]> = N6
                .iter()
                .copied()
                .filter(
                    |[ex, ey, ez]| match bot.seen(c.0 + ex, c.1 + ey, c.2 + ez) {
                        None => true,
                        Some(h) => S::is_air(&h.name) || replaceable(&h.name),
                    },
                )
                .collect();
            if open.len() == 1 && open[0] == [-dx, -dy, -dz] {
                return true;
            }
        }
        false
    }
    fn count_of(&self, tk: &Task) -> f64 {
        if tk.kind == Kind::Contents {
            tk.goal
                .and_then(|g| self.t.contents.get(g))
                .map_or(f64::NAN, |g| g.count)
        } else {
            1.0
        }
    }
    /// `_closedGoals(tk)`: indexes into `t.contents`.
    pub fn closed_goals(&self, tk: &Task) -> Vec<usize> {
        if tk.kind != Kind::Place {
            return Vec::new();
        }
        let gs = self
            .t
            .contents_at
            .get(&(tk.x, tk.y, tk.z))
            .cloned()
            .unwrap_or_default();
        gs.into_iter()
            .filter(|&gi| {
                let g = &self.t.contents[gi];
                g.closed
                    && !self.contents_done.contains(&g.k)
                    && !self.parked.has(&g.k)
                    && self.available.as_ref().is_none_or(|a| a.has(&g.item))
            })
            .collect()
    }
    /// `_needs(tk)`.
    pub fn needs(&self, tk: &Task) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        if let Some(it) = self.item_of(tk) {
            out.push((it, self.count_of(tk)));
        }
        for gi in self.closed_goals(tk) {
            let g = &self.t.contents[gi];
            out.push((g.item.clone(), g.count));
        }
        out
    }
    /// `_addNeeds(need, tk, skip)`.
    pub fn add_needs(&self, need: &mut Counts, tk: &Task, skip: &dyn Fn(&str) -> bool) {
        for (it, n) in self.needs(tk) {
            if !skip(&it) {
                bump(need, &it, n);
            }
        }
    }
    /// `_carries(tk, has)`.
    pub fn carries(&self, tk: &Task, has: &dyn Fn(&str) -> f64) -> bool {
        self.needs(tk).iter().all(|(it, n)| has(it) >= *n)
    }
    fn item_ok(&self, tk: &Task) -> bool {
        if matches!(tk.kind, Kind::Clear | Kind::Fix) {
            return true;
        }
        match self.item_of(tk) {
            None => true,
            Some(it) => self.available.as_ref().is_some_and(|a| a.has(&it)),
        }
    }
}
