//! The points of interest (net.minecraft.world.entity.ai.village.poi, 1.21.1): PoiTypes, PoiRecord, PoiSection, PoiManager with its village
//! DistanceTracker (SectionTracker over DynamicGraphMinFixedPoint and LeveledPriorityQueue), and ServerLevel's isVillage family. Owned by the
//! level: `s.rt.poi` (ServerLevel.getPoiManager). `build` scans the loaded blocks when the server opens the level
//! (PoiManager.checkConsistencyWithBlocks); afterwards every block change that keeps its new state reaches `on_block_state_change`
//! (ServerLevel.onBlockStateChange) from the end of Level.setBlock (redstone.rs `after_put`, or `Sim::set` without the level rules).
//!
//! The deferral of onBlockStateChange: it hands the remove and the add to `MinecraftServer.execute`, which runs them at once on the server
//! thread outside a task (everything inside tickServer) and queues them while a task is running (a client packet, a console command). Here a
//! request other than `tick` is such a task: the changes wait in `tasks` and run when the request has been handled (`run_tasks`). Vanilla
//! runs them after the tasks already queued before them, i.e. possibly after a few more packets; that lag is not modelled.
//!
//! Orders: chunks as ChunkPos.rangeClosed (x fastest, then z), sections bottom up, and within a section's type the java.util.HashSet order of
//! the records (bucket of Vec3i.hashCode, then insertion; `RecordSet`). The order of the TYPES within a section is a HashMap keyed by
//! Holder identity hashes, different in every JVM run: here the order in which the section first saw each type.
//!
//! Not modelled: poi/r.X.Z.mca (neither read nor written: every record is rebuilt from the blocks with all tickets free), SectionStorage's
//! dirty-column writes, PoiManager.ensureLoadedAndValid (every chunk is loaded), chunk unloading, HashSet's treeified buckets (9 or more
//! records of one type and section in one bucket).
use crate::data::Data;
use crate::jrand::{self, JRandom};
use crate::sim::Sim;
use crate::tile::{Section, HEIGHT, MINY, SECS};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

pub type P = [i32; 3];
/// SectionPos as (x, y, z).
pub type Sec = (i32, i32, i32);
/// LevelHeightAccessor.getMinSection / getMaxSection (exclusive).
const MIN_SECTION: i32 = MINY >> 4;
const MAX_SECTION: i32 = (MINY + HEIGHT) >> 4;

/// SectionPos.of(BlockPos).
pub fn section_of(p: P) -> Sec { (p[0] >> 4, p[1] >> 4, p[2] >> 4) }
/// Vec3i.distSqr (corner to corner).
pub fn dist_sqr(a: P, b: P) -> f64 { let d = |k: usize| a[k] as f64 - b[k] as f64; d(0) * d(0) + d(1) * d(1) + d(2) * d(2) }

// ---- types ----
/// The types of PoiTypes, in registration order (PoiTypes.bootstrap).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PoiType { Armorer, Butcher, Cartographer, Cleric, Farmer, Fisherman, Fletcher, Leatherworker, Librarian, Mason, Shepherd, Toolsmith, Weaponsmith, Home, Meeting, Beehive, BeeNest, NetherPortal, Lodestone, LightningRod }

pub const TYPES: [PoiType; 20] = [PoiType::Armorer, PoiType::Butcher, PoiType::Cartographer, PoiType::Cleric, PoiType::Farmer, PoiType::Fisherman, PoiType::Fletcher, PoiType::Leatherworker,
    PoiType::Librarian, PoiType::Mason, PoiType::Shepherd, PoiType::Toolsmith, PoiType::Weaponsmith, PoiType::Home, PoiType::Meeting, PoiType::Beehive, PoiType::BeeNest, PoiType::NetherPortal, PoiType::Lodestone, PoiType::LightningRod];

impl PoiType {
    /// The registry key (PoiTypes.createKey).
    pub fn name(self) -> &'static str {
        ["armorer", "butcher", "cartographer", "cleric", "farmer", "fisherman", "fletcher", "leatherworker", "librarian", "mason", "shepherd", "toolsmith", "weaponsmith", "home", "meeting",
            "beehive", "bee_nest", "nether_portal", "lodestone", "lightning_rod"][self as usize]
    }
    /// PoiType.maxTickets (PoiTypes.bootstrap).
    pub fn max_tickets(self) -> i32 { match self { PoiType::Meeting => 32, PoiType::Beehive | PoiType::BeeNest | PoiType::NetherPortal | PoiType::Lodestone | PoiType::LightningRod => 0, _ => 1 } }
    /// PoiType.validRange: the search distance a villager accepts it from.
    pub fn valid_range(self) -> i32 { if self == PoiType::Meeting { 6 } else { 1 } }
    /// PoiTypeTags.ACQUIRABLE_JOB_SITE (PoiTypeTagsProvider).
    pub fn is_acquirable_job_site(self) -> bool { (self as usize) <= PoiType::Weaponsmith as usize }
    /// PoiTypeTags.VILLAGE: the job sites, home and meeting.
    pub fn is_village(self) -> bool { self.is_acquirable_job_site() || matches!(self, PoiType::Home | PoiType::Meeting) }
    /// PoiTypeTags.BEE_HOME.
    pub fn is_bee_home(self) -> bool { matches!(self, PoiType::Beehive | PoiType::BeeNest) }
    /// PoiTypes.forState: every state of the type's blocks, for beds only the HEAD halves.
    pub fn for_state(d: &Data, id: u16) -> Option<PoiType> {
        Some(match d.block(id).name.as_str() {
            "blast_furnace" => PoiType::Armorer, "smoker" => PoiType::Butcher, "cartography_table" => PoiType::Cartographer, "brewing_stand" => PoiType::Cleric,
            "composter" => PoiType::Farmer, "barrel" => PoiType::Fisherman, "fletching_table" => PoiType::Fletcher,
            "cauldron" | "lava_cauldron" | "water_cauldron" | "powder_snow_cauldron" => PoiType::Leatherworker,
            "lectern" => PoiType::Librarian, "stonecutter" => PoiType::Mason, "loom" => PoiType::Shepherd, "smithing_table" => PoiType::Toolsmith, "grindstone" => PoiType::Weaponsmith,
            "bell" => PoiType::Meeting, "beehive" => PoiType::Beehive, "bee_nest" => PoiType::BeeNest, "nether_portal" => PoiType::NetherPortal, "lodestone" => PoiType::Lodestone,
            "lightning_rod" => PoiType::LightningRod,
            n if n.ends_with("_bed") => if d.prop_any(id, "part").as_deref() == Some("head") { PoiType::Home } else { return None },
            _ => return None,
        })
    }
}

/// PoiManager.Occupancy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Occupancy { HasSpace, IsOccupied, Any }
impl Occupancy {
    /// Occupancy.getTest.
    pub fn test(self, r: &PoiRecord) -> bool { match self { Occupancy::HasSpace => r.has_space(), Occupancy::IsOccupied => r.is_occupied(), Occupancy::Any => true } }
}

// ---- records and sections ----
/// PoiRecord: shared between the section's two indexes and the callers; only PoiManager changes its tickets.
#[derive(Debug)]
pub struct PoiRecord { pos: P, ty: PoiType, free: Cell<i32> }
impl PoiRecord {
    /// PoiRecord(pos, type, setDirty): all tickets free.
    fn new(pos: P, ty: PoiType) -> PoiRecord { PoiRecord { pos, ty, free: Cell::new(ty.max_tickets()) } }
    /// PoiRecord.getPos.
    pub fn pos(&self) -> P { self.pos }
    /// PoiRecord.getPoiType.
    pub fn poi_type(&self) -> PoiType { self.ty }
    /// PoiRecord.getFreeTickets.
    pub fn free_tickets(&self) -> i32 { self.free.get() }
    /// PoiRecord.hasSpace.
    pub fn has_space(&self) -> bool { self.free.get() > 0 }
    /// PoiRecord.isOccupied.
    pub fn is_occupied(&self) -> bool { self.free.get() != self.ty.max_tickets() }
    /// PoiRecord.acquireTicket (true: the section is dirty).
    fn acquire_ticket(&self) -> bool { if self.free.get() <= 0 { false } else { self.free.set(self.free.get() - 1); true } }
    /// PoiRecord.releaseTicket (true: the section is dirty).
    fn release_ticket(&self) -> bool { if self.free.get() >= self.ty.max_tickets() { false } else { self.free.set(self.free.get() + 1); true } }
}

/// The java.util.HashSet<PoiRecord> of one type (PoiSection.byType's values; equals and hashCode are the position's), kept in iteration order:
/// by bucket (HashMap.hash of Vec3i.hashCode), insertion order within one; the table starts at 16, doubles past 3/4 full and never shrinks.
struct RecordSet { v: Vec<Rc<PoiRecord>>, cap: u32 }
impl RecordSet {
    fn new() -> RecordSet { RecordSet { v: vec![], cap: 16 } }
    fn bucket(p: P, cap: u32) -> u32 {
        let h = p[1].wrapping_add(p[2].wrapping_mul(31)).wrapping_mul(31).wrapping_add(p[0]) as u32;
        (h ^ (h >> 16)) & (cap - 1)
    }
    /// HashSet.add: an equal element (same position) stays, the new one is not taken.
    fn add(&mut self, r: Rc<PoiRecord>) {
        if self.v.iter().any(|x| x.pos == r.pos) { return; }
        let (cap, b) = (self.cap, Self::bucket(r.pos, self.cap));
        let i = self.v.partition_point(|x| Self::bucket(x.pos, cap) <= b);
        self.v.insert(i, r);
        if self.v.len() as u32 > self.cap / 4 * 3 {
            self.cap *= 2;
            let cap = self.cap;
            self.v.sort_by_key(|x| Self::bucket(x.pos, cap));                    // stable: HashMap.resize keeps the order within a split bucket
        }
    }
    /// HashSet.remove.
    fn remove(&mut self, p: P) { if let Some(i) = self.v.iter().position(|x| x.pos == p) { self.v.remove(i); } }
}

/// PoiSection.
pub struct PoiSection {
    records: HashMap<P, Rc<PoiRecord>>,
    by_type: Vec<(PoiType, RecordSet)>,
    valid: bool,
}
impl PoiSection {
    /// PoiSection(setDirty): a new section is valid.
    fn new() -> PoiSection { PoiSection { records: HashMap::new(), by_type: vec![], valid: true } }
    /// PoiSection.isValid.
    pub fn is_valid(&self) -> bool { self.valid }
    /// PoiSection.getRecords.
    fn records<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, occ: Occupancy) -> impl Iterator<Item = &'a Rc<PoiRecord>> + 'a {
        self.by_type.iter().filter(move |e| pred(e.0)).flat_map(|e| e.1.v.iter()).filter(move |r| occ.test(r))
    }
    /// PoiSection.add(PoiRecord): false when the position already has this type. A position that has ANOTHER type ("POI data mismatch") is
    /// overwritten in `records` while the old record stays in its type's set, as in vanilla.
    fn add_record(&mut self, r: Rc<PoiRecord>) -> bool {
        if self.records.get(&r.pos).map_or(false, |x| x.ty == r.ty) { return false; }
        self.records.insert(r.pos, r.clone());
        let i = match self.by_type.iter().position(|e| e.0 == r.ty) { Some(i) => i, None => { self.by_type.push((r.ty, RecordSet::new())); self.by_type.len() - 1 } };
        self.by_type[i].1.add(r);
        true
    }
    /// PoiSection.add(pos, type) (true: the section is dirty).
    fn add(&mut self, p: P, t: PoiType) -> bool { self.add_record(Rc::new(PoiRecord::new(p, t))) }
    /// PoiSection.remove (false: "POI data mismatch: never registered").
    fn remove(&mut self, p: P) -> bool {
        let Some(r) = self.records.remove(&p) else { return false };
        if let Some(e) = self.by_type.iter_mut().find(|e| e.0 == r.ty) { e.1.remove(r.pos); }
        true
    }
    /// PoiSection.refresh: an invalid section is rebuilt from `found` (updateFromSection's order); a position it had keeps its old record,
    /// tickets and type included (computeIfAbsent). True when it was rebuilt.
    fn refresh(&mut self, found: &[(P, PoiType)]) -> bool {
        if self.valid { return false; }
        let old = std::mem::take(&mut self.records);
        self.by_type.clear();
        for &(p, t) in found { let r = old.get(&p).cloned().unwrap_or_else(|| Rc::new(PoiRecord::new(p, t))); self.add_record(r); }
        self.valid = true;
        true
    }
}

// ---- the village distance tracker ----
const LEVELS: usize = 7;
const NO_COMPUTED: u8 = 255;

/// One LongLinkedOpenHashSet of LeveledPriorityQueue: insertion order, no duplicates.
#[derive(Default)]
struct LinkedSet { order: BTreeMap<u64, Sec>, at: HashMap<Sec, u64>, next: u64 }
impl LinkedSet {
    fn add(&mut self, s: Sec) { if !self.at.contains_key(&s) { self.at.insert(s, self.next); self.order.insert(self.next, s); self.next += 1; } }
    fn remove(&mut self, s: Sec) { if let Some(k) = self.at.remove(&s) { self.order.remove(&k); } }
    fn pop_first(&mut self) -> Option<Sec> { let (_, s) = self.order.pop_first()?; self.at.remove(&s); Some(s) }
    fn is_empty(&self) -> bool { self.order.is_empty() }
}

/// LeveledPriorityQueue.
struct Queue { q: [LinkedSet; LEVELS], first: usize }
impl Queue {
    fn new() -> Queue { Queue { q: Default::default(), first: LEVELS } }
    fn is_empty(&self) -> bool { self.first >= LEVELS }
    /// removeFirstLong.
    fn pop(&mut self) -> Option<Sec> {
        if self.is_empty() { return None; }
        let s = self.q[self.first].pop_first();
        if self.q[self.first].is_empty() { self.check_first(LEVELS); }
        s
    }
    fn dequeue(&mut self, s: Sec, level: usize, upto: usize) {
        self.q[level].remove(s);
        if self.q[level].is_empty() && self.first == level { self.check_first(upto); }
    }
    fn enqueue(&mut self, s: Sec, level: usize) { self.q[level].add(s); if self.first > level { self.first = level; } }
    /// checkFirstQueuedLevel.
    fn check_first(&mut self, upto: usize) {
        let from = self.first;
        self.first = upto;
        for k in from + 1..upto { if !self.q[k].is_empty() { self.first = k; break; } }
    }
}

/// PoiManager.DistanceTracker (SectionTracker(7, 16, 256)): the Chebyshev distance in sections to the nearest village centre. A source is
/// Long.MAX_VALUE in vanilla, `None` here.
struct DistanceTracker { levels: HashMap<Sec, u8>, computed: HashMap<Sec, u8>, queue: Queue }
impl DistanceTracker {
    fn new() -> DistanceTracker { DistanceTracker { levels: HashMap::new(), computed: HashMap::new(), queue: Queue::new() } }
    /// DistanceTracker.getLevel (default 7).
    fn level(&self, s: Sec) -> i32 { self.levels.get(&s).map_or(7, |&l| l as i32) }
    /// DistanceTracker.setLevel: only a level above 6 is removed; a section whose village went keeps a stored 6.
    fn set_level(&mut self, s: Sec, l: i32) { if l > 6 { self.levels.remove(&s); } else { self.levels.insert(s, l as u8); } }
    /// DynamicGraphMinFixedPoint.calculatePriority.
    fn priority(a: i32, b: i32) -> usize { a.min(b).min(LEVELS as i32 - 1).max(0) as usize }
    fn clamp(l: i32) -> i32 { l.clamp(0, LEVELS as i32 - 1) }
    /// SectionTracker.getComputedLevel(node, excluded, from): the least level any neighbour but `excluded` offers (the node itself stands
    /// for the source).
    fn computed_level(&self, node: Sec, excluded: Option<Sec>, from: i32, source: &dyn Fn(Sec) -> i32) -> i32 {
        let mut best = from;
        for x in -1..=1 { for y in -1..=1 { for z in -1..=1 {
            let q = (node.0 + x, node.1 + y, node.2 + z);
            let q = if q == node { None } else { Some(q) };
            if q != excluded {
                let l = match q { None => source(node), Some(n) => self.level(n) + 1 };
                if best > l { best = l; }
                if best == 0 { return 0; }
            }
        } } }
        best
    }
    /// DynamicGraphMinFixedPoint.checkEdge(from, node, level, level of node, computed level of node, decreasing).
    fn check_edge(&mut self, from: Option<Sec>, node: Sec, level: i32, current: i32, computed: u8, dec: bool, source: &dyn Fn(Sec) -> i32) {
        let (level, current) = (Self::clamp(level), Self::clamp(current));
        let fresh = computed == NO_COMPUTED;
        let computed = if fresh { current } else { computed as i32 };
        let next = if dec { computed.min(level) } else { Self::clamp(self.computed_level(node, from, level, source)) };
        let old_pri = Self::priority(current, computed);
        if current != next {
            let pri = Self::priority(current, next);
            if old_pri != pri && !fresh { self.queue.dequeue(node, old_pri, pri); }
            self.queue.enqueue(node, pri);
            self.computed.insert(node, next as u8);
        } else if !fresh {
            self.queue.dequeue(node, old_pri, LEVELS);
            self.computed.remove(&node);
        }
    }
    /// SectionTracker.update(section, level, false) from the source.
    fn update(&mut self, node: Sec, level: i32, source: &dyn Fn(Sec) -> i32) {
        let (cur, comp) = (self.level(node), *self.computed.get(&node).unwrap_or(&NO_COMPUTED));
        self.check_edge(None, node, level, cur, comp, false, source);
    }
    /// DynamicGraphMinFixedPoint.checkNeighbor.
    fn check_neighbor(&mut self, from: Sec, node: Sec, from_level: i32, dec: bool, source: &dyn Fn(Sec) -> i32) {
        let comp = *self.computed.get(&node).unwrap_or(&NO_COMPUTED);
        let offer = Self::clamp(from_level + 1);                                    // computeLevelFromNeighbor
        if dec {
            let cur = self.level(node);
            self.check_edge(Some(from), node, offer, cur, comp, true, source);
        } else {
            let fresh = comp == NO_COMPUTED;
            let have = if fresh { Self::clamp(self.level(node)) } else { comp as i32 };
            if offer == have {
                let cur = if fresh { have } else { self.level(node) };
                self.check_edge(Some(from), node, LEVELS as i32 - 1, cur, comp, false, source);
            }
        }
    }
    /// SectionTracker.checkNeighborsAfterUpdate.
    fn neighbors_after_update(&mut self, node: Sec, level: i32, dec: bool, source: &dyn Fn(Sec) -> i32) {
        if dec && level >= LEVELS as i32 - 2 { return; }
        for x in -1..=1 { for y in -1..=1 { for z in -1..=1 {
            if (x, y, z) != (0, 0, 0) { self.check_neighbor(node, (node.0 + x, node.1 + y, node.2 + z), level, dec, source); }
        } } }
    }
    /// DistanceTracker.runAllUpdates -> DynamicGraphMinFixedPoint.runUpdates(Integer.MAX_VALUE).
    fn run_all(&mut self, source: &dyn Fn(Sec) -> i32) {
        while let Some(s) = self.queue.pop() {
            let cur = Self::clamp(self.level(s));
            let next = self.computed.remove(&s).unwrap_or(NO_COMPUTED) as i32;
            if next < cur {
                self.set_level(s, next);
                self.neighbors_after_update(s, next, true, source);
            } else if next > cur {
                self.set_level(s, LEVELS as i32 - 1);
                if next != LEVELS as i32 - 1 {
                    self.queue.enqueue(s, Self::priority(LEVELS as i32 - 1, next));
                    self.computed.insert(s, next as u8);
                }
                self.neighbors_after_update(s, cur, false, source);
            }
        }
    }
}

/// PoiManager.isVillageCenter: the section holds an occupied record of the village tag.
fn is_village_center(sections: &HashMap<Sec, PoiSection>, s: Sec) -> bool {
    sections.get(&s).map_or(false, |x| x.records(&PoiType::is_village, Occupancy::IsOccupied).next().is_some())
}

// ---- the manager ----
/// PoiManager.
pub struct PoiManager {
    /// The level's POI index has been built (`build`); before that block changes are not followed.
    pub built: bool,
    /// A server task is running: onBlockStateChange's changes wait in `tasks` (module doc).
    pub in_task: bool,
    /// (position, Some(type) = add, None = remove).
    tasks: Vec<(P, Option<PoiType>)>,
    /// PoiTypes.TYPE_BY_STATE.
    states: Vec<Option<PoiType>>,
    sections: HashMap<Sec, PoiSection>,
    tracker: DistanceTracker,
}
impl Default for PoiManager {
    fn default() -> PoiManager { PoiManager { built: false, in_task: false, tasks: vec![], states: vec![], sections: HashMap::new(), tracker: DistanceTracker::new() } }
}

impl PoiManager {
    /// Unit W10: a chunk beyond the window left the level: its records leave the index (the distance tracker told) and its sections go.
    pub fn w10_unload(&mut self, cx: i32, cz: i32) {
        let keys: Vec<Sec> = self.sections.keys().filter(|s| s.0 == cx && s.2 == cz).copied().collect();
        for k in keys {
            let mut ps: Vec<P> = self.sections.get(&k).map_or(vec![], |s| s.records.keys().copied().collect());
            ps.sort_unstable();
            for p in ps { self.remove(p); }
            self.sections.remove(&k);
        }
    }
    /// PoiTypes.forState from the table made by `build`.
    pub fn type_of_state(&self, id: u16) -> Option<PoiType> { self.states.get(id as usize).copied().flatten() }
    /// SectionStorage.getOrLoad (outsideStoredRange: empty).
    pub fn section(&self, s: Sec) -> Option<&PoiSection> { if s.1 < MIN_SECTION || s.1 >= MAX_SECTION { None } else { self.sections.get(&s) } }
    /// PoiManager.setDirty: the tracker hears of the section.
    fn set_dirty(&mut self, s: Sec) {
        let sections = &self.sections;
        let source = move |q: Sec| if is_village_center(sections, q) { 0 } else { 7 };
        self.tracker.update(s, source(s), &source);
    }
    /// DistanceTracker.runAllUpdates.
    fn run_all_updates(&mut self) {
        let sections = &self.sections;
        self.tracker.run_all(&move |q: Sec| if is_village_center(sections, q) { 0 } else { 7 });
    }
    /// The tracker has queued updates (DynamicGraphMinFixedPoint.hasWork).
    pub fn has_updates(&self) -> bool { !self.tracker.queue.is_empty() }

    /// PoiManager.add (SectionStorage.getOrCreate throws outside the build height; here nothing happens).
    pub fn add(&mut self, p: P, t: PoiType) {
        let s = section_of(p);
        if s.1 < MIN_SECTION || s.1 >= MAX_SECTION { return; }
        if self.sections.entry(s).or_insert_with(PoiSection::new).add(p, t) { self.set_dirty(s); }
    }
    /// SectionStorage's read of a stored record (poi/*.mca): the free tickets of the record of that type at p (the index is rebuilt from the
    /// blocks; unit M). False when there is no such record.
    pub fn set_free_tickets(&mut self, p: P, ty: &str, n: i32) -> bool {
        let s = section_of(p);
        let Some(r) = self.sections.get(&s).and_then(|x| x.records.get(&p)) else { return false };
        if r.ty.name() != ty.trim_start_matches("minecraft:") { return false; }
        r.free.set(n.clamp(0, r.ty.max_tickets()));
        self.set_dirty(s);
        true
    }
    /// PoiManager.remove.
    pub fn remove(&mut self, p: P) {
        let s = section_of(p);
        if self.sections.get_mut(&s).map_or(false, |x| x.remove(p)) { self.set_dirty(s); }
    }
    /// PoiManager.checkConsistencyWithBlocks for one block section; `found` is updateFromSection's list (empty when !mayHavePoi).
    pub fn check_consistency_with_blocks(&mut self, s: Sec, found: &[(P, PoiType)]) {
        if let Some(x) = self.sections.get_mut(&s) {
            if x.refresh(found) { self.set_dirty(s); }
        } else {
            for &(p, t) in found { self.add(p, t); }
        }
    }
    /// PoiManager.exists.
    pub fn exists(&self, p: P, pred: &dyn Fn(PoiType) -> bool) -> bool { self.get_type(p).map_or(false, pred) }
    /// PoiManager.existsAtPosition.
    pub fn exists_at_position(&self, t: PoiType, p: P) -> bool { self.get_type(p) == Some(t) }
    /// PoiManager.getType (PoiSection.getType: from `records`).
    pub fn get_type(&self, p: P) -> Option<PoiType> { self.section(section_of(p))?.records.get(&p).map(|r| r.ty) }
    /// PoiManager.getFreeTickets.
    pub fn get_free_tickets(&self, p: P) -> i32 { self.section(section_of(p)).and_then(|x| x.records.get(&p)).map_or(0, |r| r.free.get()) }

    /// PoiManager.getInChunk: the sections bottom up.
    pub fn get_in_chunk<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, cx: i32, cz: i32, occ: Occupancy) -> impl Iterator<Item = Rc<PoiRecord>> + 'a {
        (MIN_SECTION..MAX_SECTION).filter_map(move |sy| self.sections.get(&(cx, sy, cz))).flat_map(move |s| s.records(pred, occ)).cloned()
    }
    /// PoiManager.getInSquare: the chunks within floorDiv(distance, 16) + 1 (ChunkPos.rangeClosed), then |dx|, |dz| <= distance (y is free).
    pub fn get_in_square<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, at: P, distance: i32, occ: Occupancy) -> impl Iterator<Item = Rc<PoiRecord>> + 'a {
        let j = distance.div_euclid(16) + 1;
        let (cx, cz) = (at[0] >> 4, at[2] >> 4);
        (cz - j..=cz + j).flat_map(move |z| (cx - j..=cx + j).map(move |x| (x, z)))
            .flat_map(move |(x, z)| self.get_in_chunk(pred, x, z, occ))
            .filter(move |r| (r.pos[0] - at[0]).abs() <= distance && (r.pos[2] - at[2]).abs() <= distance)
    }
    /// PoiManager.getInRange: getInSquare, then distSqr <= distance^2.
    pub fn get_in_range<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, at: P, distance: i32, occ: Occupancy) -> impl Iterator<Item = Rc<PoiRecord>> + 'a {
        let max = distance.wrapping_mul(distance) as f64;
        self.get_in_square(pred, at, distance, occ).filter(move |r| dist_sqr(r.pos, at) <= max)
    }
    /// PoiManager.getCountInRange.
    pub fn get_count_in_range(&self, pred: &dyn Fn(PoiType) -> bool, at: P, distance: i32, occ: Occupancy) -> usize { self.get_in_range(pred, at, distance, occ).count() }
    /// PoiManager.findAll: lazy, so `filter` is asked only as far as the caller reads (as the Java stream).
    pub fn find_all<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, mut filter: impl FnMut(P) -> bool + 'a, at: P, distance: i32, occ: Occupancy) -> impl Iterator<Item = P> + 'a {
        self.get_in_range(pred, at, distance, occ).map(|r| r.pos).filter(move |&p| filter(p))
    }
    /// PoiManager.findAllWithType (lazy).
    pub fn find_all_with_type<'a>(&'a self, pred: &'a dyn Fn(PoiType) -> bool, mut filter: impl FnMut(P) -> bool + 'a, at: P, distance: i32, occ: Occupancy) -> impl Iterator<Item = (PoiType, P)> + 'a {
        self.get_in_range(pred, at, distance, occ).filter(move |r| filter(r.pos)).map(|r| (r.ty, r.pos))
    }
    /// PoiManager.findAllClosestFirstWithType: `sorted` reads everything first (`filter` is asked about every record), stable by distSqr.
    pub fn find_all_closest_first_with_type(&self, pred: &dyn Fn(PoiType) -> bool, filter: impl FnMut(P) -> bool, at: P, distance: i32, occ: Occupancy) -> Vec<(PoiType, P)> {
        let mut v: Vec<(PoiType, P)> = self.find_all_with_type(pred, filter, at, distance, occ).collect();
        v.sort_by(|a, b| dist_sqr(a.1, at).total_cmp(&dist_sqr(b.1, at)));
        v
    }
    /// PoiManager.find: the first in iteration order.
    pub fn find(&self, pred: &dyn Fn(PoiType) -> bool, filter: impl FnMut(P) -> bool, at: P, distance: i32, occ: Occupancy) -> Option<P> { self.find_all(pred, filter, at, distance, occ).next() }
    /// PoiManager.findClosest(predicate, pos, distance, occupancy): Stream.min keeps the first of equals.
    pub fn find_closest(&self, pred: &dyn Fn(PoiType) -> bool, at: P, distance: i32, occ: Occupancy) -> Option<P> { self.find_closest_where(pred, |_| true, at, distance, occ) }
    /// PoiManager.findClosest(predicate, filter, pos, distance, occupancy).
    pub fn find_closest_where(&self, pred: &dyn Fn(PoiType) -> bool, filter: impl FnMut(P) -> bool, at: P, distance: i32, occ: Occupancy) -> Option<P> {
        self.find_all(pred, filter, at, distance, occ).min_by(|a, b| dist_sqr(*a, at).total_cmp(&dist_sqr(*b, at)))
    }
    /// PoiManager.findClosestWithType.
    pub fn find_closest_with_type(&self, pred: &dyn Fn(PoiType) -> bool, at: P, distance: i32, occ: Occupancy) -> Option<(PoiType, P)> {
        self.get_in_range(pred, at, distance, occ).min_by(|a, b| dist_sqr(a.pos, at).total_cmp(&dist_sqr(b.pos, at))).map(|r| (r.ty, r.pos))
    }
    /// PoiManager.take: one ticket of the first record with space (iteration order, not the closest) that `filter` accepts.
    pub fn take(&mut self, pred: &dyn Fn(PoiType) -> bool, mut filter: impl FnMut(PoiType, P) -> bool, at: P, distance: i32) -> Option<P> {
        let r = self.get_in_range(pred, at, distance, Occupancy::HasSpace).find(|r| filter(r.ty, r.pos))?;
        if r.acquire_ticket() { self.set_dirty(section_of(r.pos)); }
        Some(r.pos)
    }
    /// PoiManager.getRandom: Util.toShuffledList of everything in range (nextInt(n) .. nextInt(2)), then the first `filter` accepts.
    pub fn get_random(&self, pred: &dyn Fn(PoiType) -> bool, mut filter: impl FnMut(P) -> bool, occ: Occupancy, at: P, distance: i32, random: &mut JRandom) -> Option<P> {
        let mut v: Vec<P> = self.get_in_range(pred, at, distance, occ).map(|r| r.pos).collect();
        jrand::shuffle(&mut v, random);
        v.into_iter().find(|&p| filter(p))
    }
    /// PoiManager.release -> PoiSection.release: None where vanilla throws "POI never registered"; Some(false) when no ticket was out.
    pub fn release(&mut self, p: P) -> Option<bool> {
        let s = section_of(p);
        let r = self.section(s)?.records.get(&p)?.clone();
        let done = r.release_ticket();
        self.set_dirty(s);
        Some(done)
    }
    /// PoiManager.sectionsToVillage (ServerLevel.sectionsToVillage): 0..=5, or 6 / 7 for "none near" (6 where a village once reached).
    pub fn sections_to_village(&mut self, s: Sec) -> i32 {
        self.run_all_updates();
        self.tracker.level(s)
    }
    /// ServerLevel.isCloseToVillage.
    pub fn is_close_to_village(&mut self, p: P, sections: i32) -> bool { sections <= 6 && self.sections_to_village(section_of(p)) <= sections }
    /// ServerLevel.isVillage(BlockPos).
    pub fn is_village(&mut self, p: P) -> bool { self.is_close_to_village(p, 1) }
    /// ServerLevel.isVillage(SectionPos): of its centre block.
    pub fn is_village_section(&mut self, s: Sec) -> bool { self.is_village([s.0 * 16 + 8, s.1 * 16 + 8, s.2 * 16 + 8]) }
}

// ---- the level ----
/// Opens the level's POI index (PoiManager.checkConsistencyWithBlocks for every loaded section that may hold one, as ChunkSerializer.read
/// does when there is no saved record): the chunks of the tile with the edits made so far, each section in SectionPos.blocksInside order
/// (x fastest, then y, then z).
pub fn build(s: &mut Sim) {
    let d = s.d.clone();
    let tile = s.tile.clone();
    let mut m = PoiManager { built: true, states: (0..d.blocks.len()).map(|i| PoiType::for_state(&d, i as u16)).collect(), ..Default::default() };
    // mayHavePoi: the palettes, and the sections an edit put such a state into
    let mut todo: BTreeSet<(i32, i32, i32)> = BTreeSet::new();                       // (cz, cx, sy)
    for (cx, cz) in tile.loaded() {
        let Some(c) = tile.chunk(cx, cz) else { continue };
        for (i, sec) in c.secs.iter().enumerate().take(SECS) {
            let may = |id: &u16| m.type_of_state(*id).is_some();
            if match sec { Section::Uniform(b) => may(b), Section::Pal(p, _) => p.iter().any(may), Section::Raw(v) => v.iter().any(may) } { todo.insert((cz, cx, i as i32 + MIN_SECTION)); }
        }
    }
    for (&(x, y, z), &b) in &s.edits {
        if m.type_of_state(b).is_some() && (MINY..MINY + HEIGHT).contains(&y) { todo.insert((z >> 4, x >> 4, y >> 4)); }
    }
    for (cz, cx, sy) in todo {
        let mut found = vec![];
        for z in 0..16 { for y in 0..16 { for x in 0..16 {
            let p = [cx * 16 + x, sy * 16 + y, cz * 16 + z];
            if let Some(t) = s.blk(p[0], p[1], p[2]).and_then(|b| m.type_of_state(b)) { found.push((p, t)); }
        } } }
        m.check_consistency_with_blocks((cx, sy, cz), &found);
    }
    s.rt.poi = m;
}
/// ServerLevel.onBlockStateChange: a change of POI type removes the old record and adds the new one, each through MinecraftServer.execute.
pub fn on_block_state_change(s: &mut Sim, p: P, old: u16, new: u16) {
    let m = &mut s.rt.poi;
    if !m.built { return; }
    let (a, b) = (m.type_of_state(old), m.type_of_state(new));
    if a == b { return; }
    if a.is_some() { execute(m, p, None); }
    if b.is_some() { execute(m, p, b); }
}
/// MinecraftServer.execute (ReentrantBlockableEventLoop.scheduleExecutables): queued while a task runs, else run at once.
fn execute(m: &mut PoiManager, p: P, add: Option<PoiType>) {
    if m.in_task { m.tasks.push((p, add)); } else { match add { Some(t) => m.add(p, t), None => m.remove(p) } }
}
/// The task that queued them is over: BlockableEventLoop.pollTask runs the changes in order.
pub fn run_tasks(s: &mut Sim) {
    let m = &mut s.rt.poi;
    m.in_task = false;
    for (p, add) in std::mem::take(&mut m.tasks) { execute(m, p, add); }
}
/// PoiManager.tick (ServerChunkCache.tick's "unload" step -> ChunkMap.tick): the village distances brought up to date.
pub fn tick(s: &mut Sim) { s.rt.poi.run_all_updates(); }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::tests::{q, world};
    use crate::tile::{Chunk, Tile};

    fn st(d: &Data, name: &str, props: &[(&str, &str)]) -> u16 {
        let p: Vec<(String, String)> = props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        d.state_of(name, &p).unwrap()
    }
    fn manager(recs: &[(P, PoiType)]) -> PoiManager { let mut m = PoiManager::default(); for &(p, t) in recs { m.add(p, t); } m }
    fn any(_: PoiType) -> bool { true }

    /// PoiTypes: beds count by their HEAD half only (16 colours x 4 facings x occupied or not), job sites by every state, tickets and ranges.
    #[test]
    fn poi_types_of_states_beds_by_the_head_and_job_sites() {
        let d = crate::serve::tests::d();
        let of = |name: &str, props: &[(&str, &str)]| PoiType::for_state(&d, st(&d, name, props));
        assert_eq!(of("red_bed", &[("part", "head")]), Some(PoiType::Home));
        assert_eq!(of("red_bed", &[("part", "foot")]), None);
        assert_eq!(of("white_bed", &[("part", "head"), ("facing", "east"), ("occupied", "true")]), Some(PoiType::Home));
        let count = |t: PoiType| (0..d.blocks.len()).filter(|&i| PoiType::for_state(&d, i as u16) == Some(t)).count();
        assert_eq!(count(PoiType::Home), 16 * 4 * 2);
        assert_eq!(count(PoiType::Leatherworker), 1 + 1 + 3 + 3);                    // cauldron, lava, water and powder snow levels
        for (n, t) in [("blast_furnace", PoiType::Armorer), ("smoker", PoiType::Butcher), ("cartography_table", PoiType::Cartographer), ("brewing_stand", PoiType::Cleric),
            ("composter", PoiType::Farmer), ("barrel", PoiType::Fisherman), ("fletching_table", PoiType::Fletcher), ("water_cauldron", PoiType::Leatherworker), ("lectern", PoiType::Librarian),
            ("stonecutter", PoiType::Mason), ("loom", PoiType::Shepherd), ("smithing_table", PoiType::Toolsmith), ("grindstone", PoiType::Weaponsmith), ("bell", PoiType::Meeting),
            ("beehive", PoiType::Beehive), ("bee_nest", PoiType::BeeNest), ("nether_portal", PoiType::NetherPortal), ("lodestone", PoiType::Lodestone), ("lightning_rod", PoiType::LightningRod)] {
            assert_eq!(PoiType::for_state(&d, d.bid(n)), Some(t), "{}", n);
        }
        assert_eq!(PoiType::for_state(&d, d.bid("furnace")), None);
        assert_eq!((PoiType::Home.max_tickets(), PoiType::Meeting.max_tickets(), PoiType::Meeting.valid_range(), PoiType::BeeNest.max_tickets(), PoiType::Farmer.valid_range()), (1, 32, 6, 0, 1));
        assert_eq!(TYPES.iter().filter(|t| t.is_village()).count(), 15);
        assert_eq!(TYPES.iter().filter(|t| t.is_acquirable_job_site()).count(), 13);
        assert!(PoiType::BeeNest.is_bee_home() && !PoiType::Lodestone.is_village() && TYPES.iter().enumerate().all(|(i, t)| *t as usize == i));
    }

    /// getInSquare is |dx|, |dz| <= d at any height, getInRange adds distSqr <= d^2; take acquires the only ticket, release gives it back
    /// (false when none was out, None for a position never registered). Types of 0 tickets are neither free nor occupied.
    #[test]
    fn poi_range_filters_and_occupancy_follow_take_and_release() {
        let mut m = manager(&[([10, 64, 10], PoiType::Home), ([10, 200, 0], PoiType::Home), ([11, 64, 0], PoiType::Home), ([2, 64, 0], PoiType::Lodestone)]);
        let o = [0, 64, 0];
        let home = |t: PoiType| t == PoiType::Home;
        let sq: Vec<P> = m.get_in_square(&home, o, 10, Occupancy::Any).map(|r| r.pos()).collect();
        assert_eq!(sq, vec![[10, 64, 10], [10, 200, 0]]);
        assert_eq!(m.get_count_in_range(&home, o, 10, Occupancy::Any), 0);              // 200 > 100, 18596 > 100
        assert_eq!(m.get_count_in_range(&home, o, 15, Occupancy::Any), 2);              // (11, 0, 0) and (10, 0, 10): 121, 200 <= 225
        assert_eq!(m.get_count_in_range(&home, o, 14, Occupancy::Any), 1);              // 200 > 196
        assert_eq!(m.get_count_in_range(&any, o, 3, Occupancy::HasSpace), 0);
        assert_eq!(m.get_count_in_range(&any, o, 3, Occupancy::IsOccupied), 0);
        assert_eq!(m.get_count_in_range(&any, o, 3, Occupancy::Any), 1);

        assert_eq!(m.take(&home, |_, p| p[0] == 10, o, 15), Some([10, 64, 10]));
        assert_eq!(m.get_free_tickets([10, 64, 10]), 0);
        assert_eq!(m.get_count_in_range(&home, o, 15, Occupancy::HasSpace), 1);
        assert_eq!(m.find_closest(&home, o, 15, Occupancy::IsOccupied), Some([10, 64, 10]));
        assert_eq!(m.take(&home, |_, p| p[0] == 10, o, 15), None);
        assert_eq!(m.release([10, 64, 10]), Some(true));
        assert_eq!(m.release([10, 64, 10]), Some(false));
        assert_eq!(m.release([5, 64, 5]), None);
        assert_eq!(m.release([500, 64, 5]), None);
        assert_eq!(m.get_count_in_range(&home, o, 15, Occupancy::HasSpace), 2);
        // a bell has 32 tickets
        m.add([0, 65, 0], PoiType::Meeting);
        let bell = |t: PoiType| t == PoiType::Meeting;
        for _ in 0..32 { assert_eq!(m.take(&bell, |_, _| true, o, 4), Some([0, 65, 0])); }
        assert_eq!(m.take(&bell, |_, _| true, o, 4), None);
        assert!(m.exists_at_position(PoiType::Meeting, [0, 65, 0]) && m.get_type([2, 64, 0]) == Some(PoiType::Lodestone) && !m.exists([2, 65, 0], &any));
    }

    /// findClosest: the least distSqr, ties to the first in iteration order (chunks x then z, sections upwards, the HashSet's buckets inside a
    /// section: (1, 64, 0) before (5, 64, 0) although added later); take goes by that order, not by distance; sorted is stable.
    #[test]
    fn poi_find_closest_breaks_ties_by_vanilla_iteration_order() {
        // one section: Vec3i.hashCode (64 * 31 + x) & 15 = x
        let mut m = manager(&[([5, 64, 0], PoiType::Home), ([1, 64, 0], PoiType::Home)]);
        assert_eq!(m.find_closest(&any, [3, 64, 0], 8, Occupancy::Any), Some([1, 64, 0]));
        assert_eq!(m.find_closest(&any, [4, 64, 0], 8, Occupancy::Any), Some([5, 64, 0]));
        assert_eq!(m.take(&any, |_, _| true, [5, 64, 0], 8), Some([1, 64, 0]), "take is the first found, not the closest");
        // two chunks at the same distance: chunk x -1 comes before chunk x 0; two sections: the lower one first
        let m = manager(&[([4, 64, 0], PoiType::Home), ([-4, 64, 0], PoiType::Home)]);
        assert_eq!(m.find_closest(&any, [0, 64, 0], 8, Occupancy::Any), Some([-4, 64, 0]));
        let m = manager(&[([0, 84, 0], PoiType::Home), ([0, 44, 0], PoiType::Home), ([0, 64, 3], PoiType::Lodestone)]);
        assert_eq!(m.find_closest_with_type(&|t| t == PoiType::Home, [0, 64, 0], 32, Occupancy::Any), Some((PoiType::Home, [0, 44, 0])));
        assert_eq!(m.find_closest_where(&any, |p| p[1] > 70, [0, 64, 0], 32, Occupancy::Any), Some([0, 84, 0]));
        let mut asked = 0;
        let v = m.find_all_closest_first_with_type(&any, |_| { asked += 1; true }, [0, 64, 0], 32, Occupancy::Any);
        assert_eq!(v, vec![(PoiType::Lodestone, [0, 64, 3]), (PoiType::Home, [0, 44, 0]), (PoiType::Home, [0, 84, 0])]);
        assert_eq!(asked, 3);
        // the lazy stream asks no further than it is read
        let mut asked = 0;
        assert_eq!(m.find(&any, |_| { asked += 1; true }, [0, 64, 0], 32, Occupancy::Any), Some([0, 44, 0]));
        assert_eq!(asked, 1);
    }

    /// The 13th element doubles the HashSet's table to 32: (0, 79, 0) (hash 2449: bucket 1 of 16, 17 of 32) moves from the front to the end.
    /// A position registered under a second type leaves the first record behind in its type's set (PoiSection.add's "mismatch").
    #[test]
    fn poi_section_order_follows_the_java_hash_set() {
        let (a, b) = ([0, 79, 0], [2, 64, 0]);
        let mut m = manager(&[(b, PoiType::Home), (a, PoiType::Home)]);
        for x in 3..13 { m.add([x, 64, 0], PoiType::Home); }
        let order = |m: &PoiManager| -> Vec<P> { m.get_in_chunk(&any, 0, 0, Occupancy::Any).map(|r| r.pos()).collect() };
        assert_eq!((order(&m).len(), order(&m)[0], order(&m)[1]), (12, a, b));
        m.add([13, 64, 0], PoiType::Home);
        assert_eq!((order(&m).len(), order(&m)[0], order(&m)[12]), (13, b, a));
        // the table does not shrink
        for x in 3..14 { m.remove([x, 64, 0]); }
        assert_eq!(order(&m), vec![b, a]);

        let mut m = manager(&[(b, PoiType::Home)]);
        m.add(b, PoiType::Home);
        m.add(b, PoiType::Farmer);
        assert_eq!((order(&m), m.get_type(b)), (vec![b, b], Some(PoiType::Farmer)));
        m.remove(b);
        assert_eq!((m.get_count_in_range(&|t| t == PoiType::Home, b, 1, Occupancy::Any), m.get_type(b)), (1, None), "the ghost stays");
    }

    /// getRandom shuffles the whole list: with seed 42 the draws are nextInt(4) = 2, nextInt(3) = 0, nextInt(2) = 1 (next(31) = 1562431130,
    /// 117392763, 1467211248), so [x1, x2, x3, x4] becomes [x4, x2, x1, x3]; the filter is applied afterwards and costs no draw.
    #[test]
    fn poi_get_random_draws_the_shuffle_of_the_java() {
        let m = manager(&(1..=4).map(|x| ([x, 64, 0], PoiType::Home)).collect::<Vec<_>>());
        let mut three = JRandom::new(42);
        assert_eq!([three.next_int_b(4), three.next_int_b(3), three.next_int_b(2)], [2, 0, 1]);
        for (skip, want) in [(vec![], Some(4)), (vec![4], Some(2)), (vec![4, 2], Some(1)), (vec![4, 2, 1], Some(3)), (vec![4, 2, 1, 3], None)] {
            let mut r = JRandom::new(42);
            let got = m.get_random(&any, |p| !skip.contains(&p[0]), Occupancy::Any, [0, 64, 0], 16, &mut r);
            assert_eq!((got.map(|p| p[0]), r.state()), (want, three.state()), "{:?}", skip);
        }
        // nothing and one record: no draw
        for n in [100, 1] {
            let mut r = JRandom::new(42);
            m.get_random(&any, |_| true, Occupancy::Any, [n, 64, 0], if n == 1 { 0 } else { 5 }, &mut r);
            assert_eq!(r.state(), JRandom::new(42).state());
        }
    }

    /// A bell is a village centre only while a ticket is out. Distances are Chebyshev in sections up to 5; 6 and beyond read 7, except
    /// where a village went: those sections keep a stored 6 (DistanceTracker.setLevel).
    #[test]
    fn poi_sections_to_village_over_sections_with_a_bell() {
        let bell = [8, 72, 8];                                                       // section (0, 4, 0)
        let mut m = manager(&[(bell, PoiType::Meeting), ([8 + 8 * 16, 72, 8], PoiType::Meeting)]);
        assert_eq!(m.sections_to_village((0, 4, 0)), 7);
        assert!(!m.is_village(bell));
        assert_eq!(m.take(&any, |_, _| true, bell, 2), Some(bell));
        for (s, want) in [((0, 4, 0), 0), ((1, 5, -1), 1), ((2, 4, 1), 2), ((0, 1, 0), 3), ((-5, 4, 0), 5), ((-5, 9, 5), 5), ((-6, 4, 0), 7), ((0, 10, 0), 7)] {
            assert_eq!(m.sections_to_village(s), want, "{:?}", s);
        }
        assert!(m.is_village(bell) && m.is_village([31, 72, 8]) && !m.is_village([32, 72, 8]) && m.is_village_section((1, 3, 1)));
        assert!(m.is_close_to_village([80, 72, 8], 5) && !m.is_close_to_village([80, 72, 8], 4) && !m.is_close_to_village(bell, 7));
        // the second bell: the nearer one counts
        assert_eq!(m.take(&any, |_, _| true, [136, 72, 8], 2), Some([136, 72, 8]));
        assert_eq!([m.sections_to_village((4, 4, 0)), m.sections_to_village((6, 4, 0)), m.sections_to_village((3, 4, 0))], [4, 2, 3]);
        assert_eq!(m.release([136, 72, 8]), Some(true));
        assert_eq!([m.sections_to_village((3, 4, 0)), m.sections_to_village((8, 4, 0)), m.sections_to_village((5, 4, 0))], [3, 6, 5]);
        assert_eq!(m.release(bell), Some(true));
        assert_eq!([m.sections_to_village((0, 4, 0)), m.sections_to_village((-5, 4, 0)), m.sections_to_village((-6, 4, 0))], [6, 6, 7]);
        assert!(m.is_close_to_village(bell, 6) && !m.is_village(bell));
        // a non-village type never makes a centre
        let mut m = manager(&[([0, 0, 0], PoiType::Beehive)]);
        assert_eq!((m.take(&any, |_, _| true, [0, 0, 0], 1), m.sections_to_village((0, 0, 0))), (None, 7));
    }

    /// onBlockStateChange through the server: a command's changes wait for the end of its task, a change of state within a type keeps the
    /// record and its tickets, another type replaces it; outside a task they are immediate. PoiManager.tick runs the distance updates.
    #[test]
    fn poi_block_changes_add_and_remove_records() {
        let mut s = world();
        let d = s.d.clone();
        assert!(s.s.rt.poi.built);
        q(&mut s, r#"{"op":"cmd","line":"setblock 3 64 3 minecraft:lectern"}"#);
        assert_eq!(s.s.rt.poi.get_type([3, 64, 3]), Some(PoiType::Librarian));
        assert_eq!(s.s.rt.poi.take(&any, |_, _| true, [3, 64, 3], 1), Some([3, 64, 3]));
        assert!(s.s.rt.poi.has_updates());
        q(&mut s, r#"{"op":"tick"}"#);
        assert!(!s.s.rt.poi.has_updates());
        assert_eq!(s.s.rt.poi.sections_to_village((0, 4, 0)), 0);
        let powered = st(&d, "lectern", &[("facing", "east"), ("has_book", "true"), ("powered", "false")]);
        s.s.set(3, 64, 3, powered);
        assert_eq!((s.s.rt.poi.get_type([3, 64, 3]), s.s.rt.poi.get_free_tickets([3, 64, 3])), (Some(PoiType::Librarian), 0));
        s.s.set(3, 64, 3, d.bid("composter"));
        assert_eq!((s.s.rt.poi.get_type([3, 64, 3]), s.s.rt.poi.get_free_tickets([3, 64, 3])), (Some(PoiType::Farmer), 1));
        s.s.set(3, 64, 3, d.air);
        assert_eq!(s.s.rt.poi.get_type([3, 64, 3]), None);
        assert_eq!(s.s.rt.poi.sections_to_village((0, 4, 0)), 6);

        s.s.rt.poi.in_task = true;
        s.s.set(4, 64, 4, d.bid("bell"));
        assert_eq!(s.s.rt.poi.get_type([4, 64, 4]), None, "queued while a task runs");
        run_tasks(&mut s.s);
        assert_eq!(s.s.rt.poi.get_type([4, 64, 4]), Some(PoiType::Meeting));
        // without the level's rules Sim::set reports the change itself
        s.s.redstone = false; s.s.fluids = false;
        s.s.set(5, 64, 5, d.bid("loom"));
        assert_eq!(s.s.rt.poi.get_type([5, 64, 5]), Some(PoiType::Shepherd));
        s.s.set(5, 64, 5, d.air);
        assert_eq!(s.s.rt.poi.get_type([5, 64, 5]), None);
    }

    /// The scan at opening: POI states from the tile's palettes and from edits, in blocksInside order, every ticket free; a refresh of an
    /// invalid section keeps the records it had.
    #[test]
    fn poi_initial_scan_reads_the_blocks() {
        let d = crate::serve::tests::d();
        let (bell, head, foot) = (d.bid("bell"), st(&d, "red_bed", &[("part", "head")]), st(&d, "red_bed", &[("part", "foot")]));
        let mut cells = vec![0u16; 4096];
        let ix = |x: usize, y: usize, z: usize| y << 8 | z << 4 | x;
        cells[ix(1, 2, 3)] = bell; cells[ix(4, 0, 4)] = head; cells[ix(4, 0, 5)] = foot;
        let mut secs: Vec<Section> = (0..SECS).map(|_| Section::Uniform(0)).collect();
        secs[8] = Section::from_blocks(&cells);                                        // y 64..80
        let tile = Rc::new(Tile { extra: Default::default(), name: "t".into(), site: [0, 64, 0], cx0: 2, cz0: -1, w: 1, h: 1, chunks: vec![Some(Chunk { secs })] });
        let mut s = Sim::new(d.clone(), tile, 1);
        s.set(33, -60, -16, d.bid("grindstone"));                                      // before the index exists
        s.set(33, 66, -13, d.air);                                                     // the bell goes again
        s.set(34, 66, -13, d.bid("smoker"));
        build(&mut s);
        let m = &s.rt.poi;
        let all: Vec<(P, PoiType)> = m.get_in_chunk(&any, 2, -1, Occupancy::Any).map(|r| (r.pos(), r.poi_type())).collect();
        // z is the slowest axis of the scan: the smoker (local z 3) is met before the bed (z 4), so its type comes first
        assert_eq!(all, vec![([33, -60, -16], PoiType::Weaponsmith), ([34, 66, -13], PoiType::Butcher), ([36, 64, -12], PoiType::Home)]);
        assert_eq!(m.get_count_in_range(&any, [36, 64, -12], 200, Occupancy::HasSpace), 3);
        assert!(m.section((2, 4, -1)).map_or(false, |x| x.is_valid()) && m.section((2, 5, -1)).is_none());
        let mut m = std::mem::take(&mut s.rt.poi);
        assert_eq!(m.take(&any, |_, _| true, [36, 64, -12], 0), Some([36, 64, -12]));
        if let Some(x) = m.sections.get_mut(&(2, 4, -1)) { x.valid = false; }
        m.check_consistency_with_blocks((2, 4, -1), &[([36, 64, -12], PoiType::Home)]);
        assert_eq!((m.get_free_tickets([36, 64, -12]), m.get_type([34, 66, -13])), (0, None));
    }
}
