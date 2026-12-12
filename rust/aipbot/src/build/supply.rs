//! Port of src/build/supply.js: survival supply. What the materials containers hold (loose stacks and the contents of shulker boxes inside
//! them), and a bot's trip to fill its pack with what it needs. A shulker box is unpacked as a player does it: take the box out of the chest,
//! set it down beside the chest (the DEPOT), open it, take, break it (it drops itself with what is left), pick it up, put it back into the
//! chest. Items only ever come out of the containers; nothing is made from nothing.
//!
//! Pure parts (exact, L3: tests/build_supply_l3.rs): [`box_holds_of`], [`carried`], [`free_slots`], [`empty_box`], [`supply_boxes`],
//! [`stack_of`], [`container_totals`], [`counts`], [`temp_from`], [`TEMPS`]. The parts that drive a bot ([`open`], [`near`], [`close_safe`],
//! [`shift`], [`take`], [`read_supply`], [`deposit`], [`put_back`], [`fetch`], [`deposit_empty`], [`repack`], [`drop_rubble`]) are async fns
//! over [`Hands`] (the bot's client through the skills runner's `Io`) and a [`Walker`] (what supply and pool need from the crew's mover:
//! move.js's `goto`, `view`, `dig`, `placeItem`, `canReachGoal`, `feet`), kept statement by statement; the JS waits in ms are on the bot's
//! wall clock (`sleep_wall`, game-paced in the simulator).

use crate::bot::Bot;
use crate::build::pauses::{Pauses, Within};
use crate::client::inv::Item;
use crate::nav::env::Step;
use crate::skills::exec::Io;
use crate::skills::options::Rules;
use crate::work::js::{hypot, hypot3};
use crate::work::ordmap::{bump, Counts};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// `/(^|_)shulker_box$/`
pub fn is_shulker(n: &str) -> bool {
    n == "shulker_box" || n.ends_with("_shulker_box")
}
/// `SUP_TOOLISH`: `/(_pickaxe|_axe|_shovel|_hoe|shears|shulker_box)$/`
pub fn sup_toolish(n: &str) -> bool {
    is_tool(n) || n.ends_with("shulker_box")
}
/// `TOOL`: `/(_pickaxe|_axe|_shovel|_hoe|shears)$/`
pub fn is_tool(n: &str) -> bool {
    ["_pickaxe", "_axe", "_shovel", "_hoe", "shears"]
        .iter()
        .any(|s| n.ends_with(s))
}

/// A stack as supply and pool read it (`bot.inventory.items()` or `win.containerItems()`): slot, name, count, item id, and what a shulker
/// box holds (`boxHolds`, empty for anything else without a container component).
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub slot: usize,
    pub name: String,
    pub count: f64,
    pub type_: i32,
    pub holds: Counts,
}

/// `boxHolds(bot, it)` over the entries of the stack's `container` component (`(itemId, itemCount)` of each object entry; null and
/// non-object entries are left out by the caller): `{ item: count }` in first-seen order, an id the registry does not know skipped, a
/// count of 0 (or none) counting 1.
pub fn box_holds_of(
    entries: &[(Option<i64>, f64)],
    name_of: &dyn Fn(i64) -> Option<String>,
) -> Counts {
    let mut out = Counts::new();
    for (id, n) in entries {
        let Some(name) = id.and_then(name_of) else {
            continue;
        };
        let n = if *n == 0.0 || n.is_nan() { 1.0 } else { *n };
        bump(&mut out, &name, n);
    }
    out
}

/// `boxHolds(bot, it)` of a live stack (its `container` component as the client decoded it).
pub fn box_holds(bot: &Bot, it: &Item) -> Counts {
    crate::work::bot::moves::shulker_holds(bot, it)
        .into_iter()
        .map(|(k, n)| (k, n as f64))
        .collect()
}
/// A live stack as a [`Stack`].
pub fn stack(bot: &Bot, slot: usize, it: &Item) -> Stack {
    Stack {
        slot,
        name: it.name.to_string(),
        count: f64::from(it.count),
        type_: it.id,
        holds: box_holds(bot, it),
    }
}
/// `bot.inventory.items()` as stacks.
pub fn pack(bot: &Bot) -> Vec<Stack> {
    bot.inv
        .inventory
        .items()
        .into_iter()
        .map(|(s, i)| stack(bot, s, i))
        .collect()
}
/// `win.containerItems()` of the open window as stacks.
pub fn window_items(bot: &Bot) -> Vec<Stack> {
    bot.inv.current.as_ref().map_or(Vec::new(), |w| {
        w.container_items()
            .into_iter()
            .map(|(s, i)| stack(bot, s, i))
            .collect()
    })
}

/// What the bot carries: `{ item: count }` (shulker boxes count as boxes, not as what is inside).
pub fn carried(pack: &[Stack]) -> Counts {
    let mut o = Counts::new();
    for it in pack {
        bump(&mut o, &it.name, it.count);
    }
    o
}
/// `o[k] || 0` of a counts map.
pub fn get(o: &Counts, k: &str) -> f64 {
    o.iter().find(|e| e.0 == k).map_or(0.0, |e| e.1)
}
/// `o[k] !== undefined`
pub fn has(o: &Counts, k: &str) -> bool {
    o.iter().any(|e| e.0 == k)
}
/// `freeSlots(bot)`: 36 less the stacks in slots 9..44.
pub fn free_slots(pack: &[Stack]) -> f64 {
    36.0 - pack.iter().filter(|i| i.slot >= 9 && i.slot < 45).count() as f64
}
/// An empty box is a building material like any other block (the Nether blueprint has shulker boxes in it).
pub fn empty_box(it: &Stack) -> bool {
    is_shulker(&it.name) && it.holds.is_empty()
}
/// The supply's boxes in the pack, told by name as well as by contents: a box whose contents the client does not show is the supply's
/// unless the blueprint builds with that box (`build`: the blueprint's items).
pub fn supply_boxes<'a>(pack: &'a [Stack], build: Option<&HashSet<String>>) -> Vec<&'a Stack> {
    pack.iter()
        .filter(|i| {
            is_shulker(&i.name)
                && (!i.holds.is_empty() || !build.is_some_and(|b| b.contains(&i.name)))
        })
        .collect()
}
/// How many of `name` one slot holds (`stack`: the registry's stackSize, None when it does not know the item; 0 counts as 64).
pub fn stack_of(stack: Option<u32>) -> f64 {
    match stack {
        Some(s) if s != 0 => f64::from(s),
        _ => 64.0,
    }
}
/// `stackOf(bot, name)` of a live bot.
pub fn stack_of_bot(bot: &Bot, name: &str) -> f64 {
    stack_of(bot.kit.reg.item_by_name(name).map(|d| d.stack_size))
}
/// What a container's stacks hold, its boxes' contents included (readSupply's totals, storeRead's `holdsAll`): added to `all`.
pub fn container_totals(items: &[Stack], all: &mut Counts) {
    for it in items {
        if is_shulker(&it.name) && !empty_box(it) {
            for (k, n) in &it.holds {
                bump(all, k, *n);
            }
        } else {
            bump(all, &it.name, it.count);
        }
    }
}
/// `counts(w)`: the window's stacks by name (boxes as boxes).
pub fn counts(items: &[Stack]) -> Counts {
    carried(items)
}

/// The temporary block: plain, solid, not falling, not in the blueprint; the first the containers hold.
pub const TEMPS: [&str; 12] = [
    "dirt",
    "cobblestone",
    "pumpkin",
    "netherrack",
    "cobbled_deepslate",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "oak_planks",
    "spruce_planks",
    "birch_planks",
];
/// `tempFrom(totals, used)`: `only` = tempblocks.js `only()` (the operator's names on the test worlds, else empty).
pub fn temp_from(only: &[String], totals: &Counts, used: &HashSet<String>) -> Option<String> {
    let list: Vec<&str> = if only.is_empty() {
        TEMPS.to_vec()
    } else {
        only.iter().map(String::as_str).collect()
    };
    list.into_iter()
        .find(|s| get(totals, s) > 0.0 && !used.contains(*s))
        .map(str::to_string)
}

// ---- the walker (move.js Mover) as supply and pool use it ------------------------------------------------------------------------------

/// A goal of a walk: the cells it accepts.
pub type Goal = Arc<dyn Fn(i32, i32, i32) -> bool + Send + Sync>;
/// A cancel read at each check (`cancel.cancelled`, a getter in the pool's walks).
pub type CancelFn = Arc<dyn Fn() -> bool + Send + Sync>;

/// `mv.goto(to, {goal, cancel, maxNodes, tries})`: None where the JS passed nothing (the Mover's defaults).
#[derive(Clone, Default)]
pub struct GotoOpts {
    pub goal: Option<Goal>,
    pub cancel: Option<CancelFn>,
    pub max_nodes: Option<u32>,
    pub tries: Option<u32>,
}
/// A walk's result (`{ok, why}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Walked {
    pub ok: bool,
    pub why: Option<String>,
}

/// move.js `View` as supply and pool read it.
pub trait WalkView: Send + Sync {
    fn free(&self, x: i32, y: i32, z: i32) -> bool;
    /// `stands(x, y, z)` with `doomedToo` (the default)
    fn stands(&self, x: i32, y: i32, z: i32) -> bool;
    fn fits(&self, x: i32, y: i32, z: i32) -> bool {
        self.free(x, y, z) && self.free(x, y + 1, z)
    }
}
pub type View = Arc<dyn WalkView>;

/// What supply and pool need from the crew's walker (src/build/move.js `Mover`; build/mover.rs implements it).
pub trait Walker: Send {
    /// move.js `feet(bot)`
    fn feet(&self) -> [i32; 3];
    /// `mv.view()`: a fresh view of the world
    fn view(&mut self) -> View;
    /// `mv.goto(to, o)`; Err: it threw
    fn goto<'a>(&'a mut self, to: [i32; 3], o: GotoOpts) -> Step<'a, Result<Walked, String>>;
    /// `mv.canReachGoal(goal, to, {maxNodes, budgetMs})`: the route's length, or None
    fn can_reach_goal<'a>(
        &'a mut self,
        goal: Goal,
        to: [i32; 3],
        max_nodes: u32,
        budget_ms: f64,
    ) -> Step<'a, Option<usize>>;
    /// `mv.dig(c)`
    fn dig<'a>(&'a mut self, c: [i32; 3]) -> Step<'a, bool>;
    /// `mv.placeItem(name, c, {facing})`: Ok for `true`, Err(the JS's string)
    fn place_item<'a>(
        &'a mut self,
        name: &'a str,
        c: [i32; 3],
        facing: &'a str,
    ) -> Step<'a, Result<(), String>>;
}

/// fetch's `spot()`: a free cell for the next depot box (drive.js).
pub trait SpotFinder: Send {
    fn spot<'a>(&'a mut self) -> Step<'a, Option<DepotBox>>;
}
/// readSupply's `reach(c)`: brings the bot within reach of container c.
pub trait Reach: Send {
    fn reach<'a>(&'a mut self, c: [i32; 3]) -> Step<'a, Walked>;
}

// ---- the crew's shared supply state ----------------------------------------------------------------------------------------------------

/// How far from its chest a depot box still belongs to that chest's trips.
pub const DEPOT_R: f64 = 16.0;
/// A box of the depot (`{x, y, z, fx, fy, fz, facing, holds}`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepotBox {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub fx: Option<i32>,
    pub fy: Option<i32>,
    pub fz: Option<i32>,
    pub facing: Option<String>,
    /// what it was last seen holding (None: never looked into)
    pub holds: Option<Counts>,
}
impl DepotBox {
    pub fn cell(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
}
/// A depot box shared by reference, as the JS object is (a bot that took it out of the depot still writes `holds` into it).
pub type BoxRef = Arc<Mutex<DepotBox>>;
/// The crew's depot (`job.depot`).
pub type Depot = Arc<Mutex<Vec<BoxRef>>>;
/// `locks`: cell key -> (by, until).
pub type Locks = Arc<Mutex<HashMap<String, (String, f64)>>>;

fn lk<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// `depot.splice(depot.indexOf(c), 1)` (an object no longer there: indexOf -1, and splice(-1, 1) removes the LAST box: kept).
fn splice_unguarded(depot: &Depot, c: &BoxRef) {
    let mut d = lk(depot);
    match d.iter().position(|b| Arc::ptr_eq(b, c)) {
        Some(i) => {
            d.remove(i);
        }
        None => {
            d.pop();
        }
    }
}
/// `const k = depot.indexOf(c); if (k >= 0) depot.splice(k, 1)`
fn splice_guarded(depot: &Depot, c: &BoxRef) {
    let mut d = lk(depot);
    if let Some(i) = d.iter().position(|b| Arc::ptr_eq(b, c)) {
        d.remove(i);
    }
}

/// A materials container as fetch and storeRead see it (`site`: its cell, `holdsAll` / `holdsAt` the ledger's last read).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Site {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub holds_all: Option<Counts>,
    pub holds_at: f64,
}
impl Site {
    pub fn cell(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
}

// ---- the bot's hands -------------------------------------------------------------------------------------------------------------------

/// One bot as supply and pool drive it: its client (the runner's `Io`), its world rules, the host's pause table, the item watch's toss hook.
#[derive(Clone)]
pub struct Hands {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    /// `bot.username`
    pub name: String,
    pub pauses: Option<Arc<Mutex<Pauses>>>,
    /// the item watch's wrapper of bot.toss / tossStack: called with the bot's position + 1.3 up before every toss
    pub on_toss: Option<Arc<dyn Fn([f64; 3]) + Send + Sync>>,
    /// the listeners pool.js put on the bot (`entitySpawn`, `playerCollect`), fed by the drive's event pump
    pub taps: Option<Arc<Mutex<Taps>>>,
}

/// A playerCollect the bot saw: the collected entity, who took it (username or entity name, '?'), where the entity was, when.
#[derive(Clone, Debug, PartialEq)]
pub struct Collect {
    pub collected: i64,
    pub by: String,
    pub pos: [f64; 3],
    pub at: f64,
}
/// One listener's record: item entities seen to spawn (id -> Date.now, a JS Map: a second spawn of an id updates its time in place) and
/// the collects seen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tap {
    pub spawned: Vec<(i64, f64)>,
    pub collects: Vec<Collect>,
}
/// The open listeners of one bot (`bot.on(...)` / `bot.removeListener(...)` of pool.js serve and ask).
#[derive(Debug, Default)]
pub struct Taps {
    next: u64,
    open: Vec<(u64, Tap)>,
}
impl Taps {
    pub fn listen(&mut self) -> u64 {
        self.next += 1;
        self.open.push((self.next, Tap::default()));
        self.next
    }
    pub fn unlisten(&mut self, id: u64) {
        self.open.retain(|e| e.0 != id);
    }
    /// entitySpawn of an item entity.
    pub fn spawned(&mut self, id: i64, at: f64) {
        for (_, t) in &mut self.open {
            match t.spawned.iter_mut().find(|e| e.0 == id) {
                Some(e) => e.1 = at,
                None => t.spawned.push((id, at)),
            }
        }
    }
    /// playerCollect of an item entity.
    pub fn collected(&mut self, c: Collect) {
        for (_, t) in &mut self.open {
            t.collects.push(c.clone());
        }
    }
    pub fn tap(&self, id: u64) -> Option<&Tap> {
        self.open.iter().find(|e| e.0 == id).map(|e| &e.1)
    }
}

impl Hands {
    /// A new listener (0 without taps).
    pub fn listen(&self) -> u64 {
        self.taps.as_ref().map_or(0, |t| lk(t).listen())
    }
    pub fn unlisten(&self, id: u64) {
        if let Some(t) = &self.taps {
            lk(t).unlisten(id);
        }
    }
    /// The listener's spawned item entities (id, Date.now).
    pub fn tapped(&self, id: u64) -> Vec<(i64, f64)> {
        self.taps.as_ref().map_or(Vec::new(), |t| {
            lk(t).tap(id).map_or(Vec::new(), |x| x.spawned.clone())
        })
    }
    /// The listener's collects.
    pub fn collects(&self, id: u64) -> Vec<Collect> {
        self.taps.as_ref().map_or(Vec::new(), |t| {
            lk(t).tap(id).map_or(Vec::new(), |x| x.collects.clone())
        })
    }
    /// `Object.values(bot.entities)` of item entities: (id, position), in JS key order.
    pub fn item_entities(&self) -> Vec<(i64, [f64; 3])> {
        let b = self.io.bot();
        let reg = &b.kit.reg;
        b.session
            .state
            .entities()
            .into_iter()
            .filter(|e| e.name(reg) == Some("item"))
            .map(|e| (i64::from(e.id), e.position))
            .collect()
    }
    /// `Date.now()`: the bot's wall clock.
    pub fn date_now(&self) -> f64 {
        self.io.bot().act.at.wall
    }
    pub fn within_begin(&self, label: &str) -> Option<Within> {
        self.pauses
            .as_ref()
            .map(|p| lk(p).within_begin(Some(&self.name), label))
    }
    pub fn within_end(&self, w: Option<Within>) {
        if let (Some(p), Some(w)) = (self.pauses.as_ref(), w) {
            lk(p).within_end(w);
        }
    }
    /// pauses.js `sleep(ms, label)`.
    pub async fn sleep(&self, ms: f64, label: &str) {
        let w = self.within_begin(label);
        crate::nav::env::sleep_wall(self.io.clone(), ms).await;
        self.within_end(w);
    }
    /// supply.js `sleep(ms)` (label 'server: container').
    pub async fn sleep_c(&self, ms: f64) {
        self.sleep(ms, "server: container").await;
    }
    pub fn pack(&self) -> Vec<Stack> {
        pack(&self.io.bot())
    }
    pub fn carried(&self) -> Counts {
        carried(&self.pack())
    }
    pub fn free_slots(&self) -> f64 {
        free_slots(&self.pack())
    }
    pub fn window_items(&self) -> Vec<Stack> {
        window_items(&self.io.bot())
    }
    pub fn window_open(&self) -> bool {
        self.io.bot().inv.current.is_some()
    }
    /// `bot.entity.position`
    pub fn pos(&self) -> [f64; 3] {
        self.io.bot().act.body.entity.pos
    }
    /// `bot.blockAt(c)`: the block's name and whether its boundingBox is 'block' (None: not loaded).
    pub fn block_at(&self, c: [i32; 3]) -> Option<(String, bool)> {
        let b = self.io.bot();
        let w = crate::skills::world::Wv::of(&b, &self.rules);
        let mut w = w;
        let s = w.sid(c[0], c[1], c[2])?;
        let reg = &b.kit.reg;
        let name = crate::skills::world::state_name(reg, s).to_string();
        let solid = reg
            .block_of_state(s)
            .is_some_and(|d| d.bounding_box == crate::data::BoundingBox::Block);
        Some((name, solid))
    }
    /// `bot.clickWindow(slot, button, mode)`
    pub fn click(&self, slot: usize, button: i8, mode: i32) -> Result<(), String> {
        let slot = i16::try_from(slot).map_err(|_| format!("slot {slot}"))?;
        self.io
            .bot()
            .click(slot, button, mode)
            .map(|_| ())
            .map_err(|e| crate::skills::commands::item::inv_message(&e))
    }
    /// `bot.closeWindow(win)` (when a window is open).
    pub fn close_window(&self) {
        let mut b = self.io.bot();
        if b.inv.current.is_some() {
            crate::skills::commands::gui::close_window(&mut b);
        }
    }
    fn toss_hook(&self) {
        if let Some(f) = &self.on_toss {
            let p = self.pos();
            f([p[0], p[1] + 1.3, p[2]]);
        }
    }
    /// `bot.tossStack(it)` (through the item watch's wrapper).
    pub fn toss_stack(&self, slot: usize) -> Result<(), String> {
        self.toss_hook();
        self.io
            .bot()
            .inv_op(|inv, out| inv.toss_stack(slot as i64, out))
            .map_err(|e| crate::skills::commands::item::inv_message(&e))
    }
    /// `bot.toss(id, null, n)` (through the item watch's wrapper).
    pub fn toss(&self, id: i32, n: f64) -> Result<(), String> {
        self.toss_hook();
        self.io
            .bot()
            .inv_op(|inv, out| inv.toss(id, Some(n as i64), out))
            .map_err(|e| crate::skills::commands::item::inv_message(&e))
    }
    /// `w.withdraw(type, null, n)`
    pub fn withdraw(&self, id: i32, n: f64) -> Result<(), String> {
        self.io
            .bot()
            .inv_op(|inv, out| inv.withdraw(id, Some(n as i64), out))
            .map_err(|e| crate::skills::commands::item::inv_message(&e))
    }
}

// ---- the trips -------------------------------------------------------------------------------------------------------------------------

/// Open the container at c (the mover has brought the bot within reach): mineflayer's `openContainer` (activateBlock, then `windowOpen`)
/// raced with a 5 s sleep under 'server: container opens'. Kept from the JS race: the sleep's own label ('server: container') stays on the
/// bot's label stack until its 5 s are up, also when the window opened at once (the race does not cancel the timer).
pub async fn open(h: &Hands, c: [i32; 3]) -> Result<(), String> {
    if h.block_at(c).is_none() {
        return Err("not loaded".into());
    }
    let outer = h.within_begin("server: container opens");
    let inner = h.within_begin("server: container");
    let t0 = h.date_now();
    let opens0 = {
        let mut b = h.io.bot();
        let opens0 = b.inv.window_opens;
        let job = crate::skills::commands::gui::activate_block(&mut b, c);
        drop(b);
        h.io.spawn(job);
        opens0
    };
    let mut opened = false;
    loop {
        if h.io.bot().inv.window_opens > opens0 {
            opened = true;
            break;
        }
        if h.date_now() >= t0 + 5000.0 {
            break;
        }
        let after = h.io.sig().ticks;
        crate::skills::exec::NextTick {
            io: h.io.clone(),
            after,
        }
        .await;
    }
    if !opened {
        h.within_end(inner);
        h.within_end(outer);
        return Err("the container did not open".into());
    }
    h.within_end(outer);
    // the race's sleep runs on to its 5 s: its label ends then
    if let (Some(p), Some(w)) = (h.pauses.as_ref(), inner) {
        let mut p = lk(p);
        let at = p.now() + (t0 + 5000.0 - h.date_now());
        p.within_end_at(w, at);
    }
    // the window's items can come a moment after it opens: an empty window is read again before it counts as empty (owner 2026-11-23
    // problem 8)
    for _ in 0..6 {
        if !h.window_items().is_empty() {
            break;
        }
        h.sleep_c(150.0).await;
    }
    Ok(())
}

/// The 8 cells round c (supply's near) or 4 (repack), filtered to where a body fits and stands, nearest first (stable).
fn stances(v: &View, c: [i32; 3], p: [f64; 3], d: &[(i32, i32)]) -> Vec<[i32; 3]> {
    let mut adj: Vec<[i32; 3]> = d
        .iter()
        .map(|(dx, dz)| [c[0] + dx, c[1], c[2] + dz])
        .filter(|q| v.fits(q[0], q[1], q[2]) && v.stands(q[0], q[1] - 1, q[2]))
        .collect();
    let dist = |q: &[i32; 3]| hypot(f64::from(q[0]) - p[0], f64::from(q[2]) - p[2]);
    adj.sort_by(|a, b| {
        dist(a)
            .partial_cmp(&dist(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    adj
}

/// Next to container c (within reach, nothing between): a depot box opened from the far side of the chest did not open (live 2026-11-22).
pub async fn near(h: &Hands, mover: &mut dyn Walker, c: [i32; 3]) -> Result<(), String> {
    let p = h.pos();
    let d = hypot3(
        f64::from(c[0]) + 0.5 - p[0],
        f64::from(c[1]) + 0.5 - (p[1] + 1.62),
        f64::from(c[2]) + 0.5 - p[2],
    );
    if d <= 3.0 {
        return Ok(());
    }
    let v = mover.view();
    let adj = stances(
        &v,
        c,
        p,
        &[
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
        ],
    );
    for q in adj.into_iter().take(3) {
        let r = mover
            .goto(
                q,
                GotoOpts {
                    max_nodes: Some(5000),
                    ..GotoOpts::default()
                },
            )
            .await?;
        if r.ok {
            return Ok(());
        }
    }
    Ok(())
}

/// Close a container window with nothing left on the cursor: an item held on the cursor is dropped at the bot's feet when the window
/// closes (b081u4). It goes into an empty slot of the container, else of the pack, first.
pub async fn close_safe(h: &Hands) {
    let slot = {
        let b = h.io.bot();
        b.inv.current.as_ref().and_then(|w| {
            w.selected.as_ref()?;
            let empty = |i: usize| w.slots.get(i).is_some_and(|s| s.is_none());
            (0..w.inventory_start)
                .find(|i| empty(*i))
                .or_else(|| (w.inventory_start..w.inventory_end).find(|i| empty(*i)))
        })
    };
    if let Some(slot) = slot {
        if h.click(slot, 0, 0).is_ok() {
            h.sleep_c(80.0).await;
        }
    }
    h.close_window();
}
/// Shift-click window slot `slot` (into the pack, or from the pack into the container).
pub async fn shift(h: &Hands, slot: usize) -> Result<(), String> {
    h.click(slot, 0, 1)?;
    h.sleep_c(80.0).await;
    Ok(())
}
/// Take n of stack `it` from the open window: the whole stack by shift-click, part of it by a withdraw (only while less than a quarter of
/// the stack is wanted). Returns the count taken.
pub async fn take(h: &Hands, it: &Stack, n: f64) -> Result<f64, String> {
    if n * 4.0 < it.count && it.count > 4.0 {
        let c0 = get(&h.carried(), &it.name);
        let w = h.within_begin("server: container");
        let r = h.withdraw(it.type_, n);
        h.within_end(w);
        if r.is_err() {
            return Ok(0.0);
        }
        h.sleep_c(250.0).await;
        let got = get(&h.carried(), &it.name) - c0;
        return Ok(if got > 0.0 { got } else { n });
    }
    shift(h, it.slot).await?;
    Ok(it.count)
}

/// A container readSupply could not read.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub at: [i32; 3],
    pub why: Option<String>,
}
/// readSupply's result `{ totals, read, failed }`.
#[derive(Clone, Debug, PartialEq)]
pub struct SupplyRead {
    pub totals: Counts,
    /// the stock index: what each container read holds (its boxes' contents included)
    pub holds: Vec<([i32; 3], Counts)>,
    pub read: Vec<[i32; 3]>,
    pub failed: Vec<Failed>,
}
/// What the containers hold (opened one by one, nothing moved). `reach(c)` brings the bot within reach of container c.
pub async fn read_supply(
    h: &Hands,
    sites: &[[i32; 3]],
    reach: &mut dyn Reach,
    log: &(dyn Fn(&str) + Send + Sync),
) -> SupplyRead {
    let mut out = SupplyRead {
        totals: Counts::new(),
        holds: Vec::new(),
        read: Vec::new(),
        failed: Vec::new(),
    };
    for s in sites {
        let r = reach.reach(*s).await;
        if !r.ok {
            out.failed.push(Failed { at: *s, why: r.why });
            continue;
        }
        if let Err(e) = open(h, *s).await {
            out.failed.push(Failed {
                at: *s,
                why: Some(e),
            });
            continue;
        }
        let mut here = Counts::new();
        container_totals(&h.window_items(), &mut here);
        for (k, n) in &here {
            bump(&mut out.totals, k, *n);
        }
        out.holds.push((*s, here));
        close_safe(h).await;
        out.read.push(*s);
        log(&format!("supply: {} {} {} read", s[0], s[1], s[2]));
    }
    out
}

/// What the chest holds now, its boxes' contents included, as the window shows it (`site.holdsAll`, `holdsAt`: the ledger's read).
pub fn store_read(h: &Hands, site: &mut Site) {
    let mut all = Counts::new();
    container_totals(&h.window_items(), &mut all);
    site.holds_all = Some(all);
    site.holds_at = h.date_now();
}

/// The player slot `it.slot` of the pack as a slot of the open window (`win.inventoryStart + (it.slot - 9)`).
fn win_slot(h: &Hands, pack_slot: usize) -> usize {
    let start =
        h.io.bot()
            .inv
            .current
            .as_ref()
            .map_or(9, |w| w.inventory_start);
    (start + pack_slot).saturating_sub(9)
}

/// Items by name back into the container at site (what the bot carries of them, all of it). Returns `{ item: count }` put back.
pub async fn deposit(h: &Hands, site: &mut Site, names: &[String]) -> Result<Counts, String> {
    open(h, site.cell()).await?;
    let mut out = Counts::new();
    let r: Result<(), String> = async {
        for it in h.pack() {
            if !names.contains(&it.name) {
                continue;
            }
            shift(h, win_slot(h, it.slot)).await?;
            bump(&mut out, &it.name, it.count);
        }
        h.sleep_c(200.0).await;
        store_read(h, site);
        Ok(())
    }
    .await;
    close_safe(h).await;
    h.sleep_c(250.0).await;
    r.map(|_| out)
}

/// Every shulker box the bot carries back into the container at site.
pub async fn put_back(
    h: &Hands,
    site: &mut Site,
    build: Option<&HashSet<String>>,
) -> Result<(), String> {
    open(h, site.cell()).await?;
    let r: Result<(), String> = async {
        let pk = h.pack();
        for it in supply_boxes(&pk, build) {
            shift(h, win_slot(h, it.slot)).await?;
        }
        h.sleep_c(200.0).await;
        store_read(h, site);
        Ok(())
    }
    .await;
    close_safe(h).await;
    r
}

/// Up to n empty shulker boxes from the pack into the container at site.
pub async fn deposit_empty(h: &Hands, site: &Site, n: f64) -> Result<(), String> {
    open(h, site.cell()).await?;
    let mut n = n;
    let r: Result<(), String> = async {
        for it in h.pack() {
            if n <= 0.0 {
                break;
            }
            if !empty_box(&it) {
                continue;
            }
            shift(h, win_slot(h, it.slot)).await?;
            n -= it.count;
        }
        Ok(())
    }
    .await;
    close_safe(h).await;
    h.sleep_c(250.0).await;
    r
}

/// fetch's options (`{ log, depot, locks, me, cancel, build }`).
pub struct FetchOpts<'a> {
    pub log: &'a (dyn Fn(&str) + Send + Sync),
    pub depot: Depot,
    pub locks: Locks,
    /// `me` (default bot.username)
    pub me: String,
    pub cancel: CancelFn,
    pub build: Option<&'a HashSet<String>>,
}
/// fetch's result: `{ got, short, absent }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fetched {
    pub got: Counts,
    pub short: Counts,
    pub absent: Vec<String>,
}

fn lock_key(c: [i32; 3]) -> String {
    format!("{},{},{}", c[0], c[1], c[2])
}
fn holds_of(c: &BoxRef) -> Option<Counts> {
    lk(c).holds.clone()
}
fn cell_of(c: &BoxRef) -> [i32; 3] {
    lk(c).cell()
}

/// The trip's state shared by fetch's closures (`want`, `present`, `complete`, `retired`, `reshelve`).
struct Trip<'a> {
    h: &'a Hands,
    o: &'a FetchOpts<'a>,
    needs: &'a Counts,
    before: Counts,
    want: Counts,
    present: Counts,
    end: f64,
    complete: bool,
    retired: f64,
    reshelve: bool,
}

impl Trip<'_> {
    fn over(&self) -> bool {
        (self.o.cancel)() || self.h.date_now() > self.end
    }
    fn still(&self) -> Vec<(String, f64)> {
        self.want.iter().filter(|e| e.1 > 0.0).cloned().collect()
    }
    fn took(&mut self, name: &str, n: f64) {
        if let Some(e) = self.want.iter_mut().find(|e| e.0 == name) {
            e.1 = (e.1 - n).max(0.0);
        }
    }
    fn saw(&mut self, name: &str, n: f64) {
        if has(self.needs, name) {
            bump(&mut self.present, name, n);
        }
    }
    fn lock(&self, c: [i32; 3]) -> bool {
        let k = lock_key(c);
        let now = self.h.date_now();
        let mut l = lk(&self.o.locks);
        if let Some((by, until)) = l.get(&k) {
            if *by != self.o.me && *until > now {
                return false;
            }
        }
        l.insert(k, (self.o.me.clone(), self.h.date_now() + 30000.0));
        true
    }
    fn unlock(&self, c: [i32; 3]) {
        let k = lock_key(c);
        let mut l = lk(&self.o.locks);
        if l.get(&k).is_some_and(|h| h.0 == self.o.me) {
            l.remove(&k);
        }
    }
    async fn wait_lock(&self, c: [i32; 3], ms: f64) -> bool {
        let t = self.h.date_now() + ms;
        while !self.lock(c) {
            if self.h.date_now() > t || self.over() {
                return false;
            }
            self.h.sleep(250.0, "wait: chest held by another bot").await;
        }
        true
    }
    /// `giveBack(w, name)`: whole stacks of the surplus back into the open window.
    async fn give_back(&self, name: &str) -> Result<(), String> {
        if !has(self.needs, name) {
            return Ok(());
        }
        let mut over =
            get(&self.h.carried(), name) - get(&self.before, name) - get(self.needs, name);
        for it in self.h.pack() {
            if over < it.count || it.name != name {
                continue;
            }
            shift(self.h, win_slot(self.h, it.slot)).await?;
            over -= it.count;
        }
        Ok(())
    }
    /// `takeFrom(c)`: near the box, open, take what is wanted, hand surplus back, read what it holds now.
    async fn take_from(&mut self, mover: &mut dyn Walker, c: &BoxRef) -> Result<(), String> {
        let cell = cell_of(c);
        near(self.h, mover, cell).await?;
        open(self.h, cell).await?;
        let r: Result<(), String> = async {
            let mut names: Vec<String> = Vec::new();
            for it in self.h.window_items() {
                self.saw(&it.name, it.count);
                if self.h.free_slots() <= 1.0 || self.still().is_empty() {
                    continue;
                }
                if get(&self.want, &it.name) > 0.0 && (!is_shulker(&it.name) || empty_box(&it)) {
                    let n = take(self.h, &it, get(&self.want, &it.name)).await?;
                    self.took(&it.name, n);
                    if !names.contains(&it.name) {
                        names.push(it.name.clone());
                    }
                }
            }
            self.h.sleep_c(300.0).await;
            for n in &names {
                self.give_back(n).await?;
            }
            self.h.sleep_c(120.0).await;
            lk(c).holds = Some(counts(&self.h.window_items()));
            Ok(())
        }
        .await;
        close_safe(self.h).await;
        self.h.sleep_c(250.0).await;
        r
    }
    /// `retire(c)`: an emptied box broken (the bot is beside it, the drop lands in its reach), picked up, out of the depot.
    async fn retire(&mut self, mover: &mut dyn Walker, c: &BoxRef) {
        let cell = cell_of(c);
        let boxes = |h: &Hands| h.pack().iter().filter(|i| is_shulker(&i.name)).count();
        let n0 = boxes(self.h);
        if !mover.dig(cell).await {
            return;
        }
        for _ in 0..30 {
            if boxes(self.h) > n0 {
                break;
            }
            self.h.sleep_c(100.0).await;
        }
        splice_guarded(&self.o.depot, c);
        if boxes(self.h) > n0 {
            self.retired += 1.0;
        } else {
            (self.o.log)(&format!(
                "supply: the emptied box from {},{},{} was not picked up",
                cell[0], cell[1], cell[2]
            ));
        }
    }
    /// `useBox(c)`
    async fn use_box(&mut self, mover: &mut dyn Walker, c: &BoxRef) {
        if let Err(e) = self.take_from(mover, c).await {
            // a box opens only into a free lid cell: a block someone put there (a pillar, rubble) is dug away and the box tried once more
            let b = lk(c).clone();
            let l = [
                b.x + b.fx.unwrap_or(0),
                b.y + b.fy.unwrap_or(1),
                b.z + b.fz.unwrap_or(0),
            ];
            let mut again = false;
            if let Some((lname, solid)) = self.h.block_at(l) {
                if solid
                    && !is_shulker(&lname)
                    && !lname.contains("chest")
                    && !lname.contains("barrel")
                {
                    (self.o.log)(&format!(
                        "supply: depot box at {},{},{} is shut by {lname} at {},{},{}: dug away",
                        b.x, b.y, b.z, l[0], l[1], l[2]
                    ));
                    again = mover.dig(l).await;
                }
            }
            if again && self.take_from(mover, c).await.is_err() {
                again = false;
            }
            if !again {
                self.complete = false;
                (self.o.log)(&format!(
                    "supply: depot box at {},{},{}: {e}",
                    b.x, b.y, b.z
                ));
                // a box that does not open: broken with what it holds (a shulker box keeps it), picked up and put back into the chest,
                // from where the next trip sets it down somewhere free
                let sb = |h: &Hands| supply_boxes(&h.pack(), self.o.build).len();
                let n0 = sb(self.h);
                if mover.dig(b.cell()).await {
                    for _ in 0..30 {
                        if sb(self.h) > n0 {
                            break;
                        }
                        self.h.sleep_c(100.0).await;
                    }
                    splice_guarded(&self.o.depot, c);
                    if sb(self.h) > n0 {
                        self.reshelve = true;
                        (self.o.log)(&format!(
                            "supply: the box from {},{},{} was taken up to be set down again",
                            b.x, b.y, b.z
                        ));
                    }
                }
                return;
            }
        }
        if holds_of(c).is_some_and(|h| h.is_empty()) {
            self.retire(mover, c).await;
        }
    }
}

/// Fill the pack from the container at `site` with `needs` (`{item: count}`, as much as fits). Shulker boxes are set down beside the chest
/// as a DEPOT and stay there while they hold something (shared by the crew, each with what it was last seen holding); the bots take from
/// them like from a chest. A box that holds nothing the bot wants is not opened, and a box emptied is broken by the bot that emptied it,
/// picked up and put back into the chest. Several bots fetch at once: one bot per box (`locks`), the chest one bot at a time. What it got
/// is counted from the pack. Returns `{got, short, absent}`; Err where the JS threw out of fetch (a walk or a window that threw outside the
/// guarded steps).
pub async fn fetch(
    h: &Hands,
    site: &mut Site,
    needs: &Counts,
    mover: &mut dyn Walker,
    spot: &mut dyn SpotFinder,
    o: &FetchOpts<'_>,
) -> Result<Fetched, String> {
    let before = h.carried();
    let mut t = Trip {
        h,
        o,
        needs,
        before: before.clone(),
        want: needs.clone(),
        present: Counts::new(),
        end: h.date_now() + 120000.0,
        complete: true,
        retired: 0.0,
        reshelve: false,
    };
    // 1. the depot boxes already standing: only those that hold something it wants (or were never looked into), one bot per box
    let tool_first = |c: &BoxRef, still: &[(String, f64)]| -> i32 {
        match holds_of(c) {
            Some(hd) if still.iter().any(|(k, _)| is_tool(k) && get(&hd, k) > 0.0) => 0,
            _ => 1,
        }
    };
    // the depot boxes beside THIS chest (the crew works a row of chests: a box beside another one is that trip's)
    let sc0 = site.cell();
    let mut boxes: Vec<BoxRef> = lk(&o.depot)
        .iter()
        .filter(|c| {
            let b = cell_of(c);
            hypot(f64::from(b[0] - sc0[0]), f64::from(b[2] - sc0[2])) <= DEPOT_R
        })
        .cloned()
        .collect();
    {
        let still = t.still();
        boxes.sort_by_key(|c| tool_first(c, &still));
    }
    for c in &boxes {
        if t.still().is_empty() || h.free_slots() <= 1.0 || t.over() {
            t.complete = false;
            break;
        }
        let cell = cell_of(c);
        match h.block_at(cell) {
            Some((n, _)) if is_shulker(&n) => {}
            _ => {
                splice_unguarded(&o.depot, c);
                continue;
            }
        }
        if let Some(hd) = holds_of(c) {
            for (k, n) in &hd {
                t.saw(k, *n);
            }
            if !t.still().iter().any(|(k, _)| get(&hd, k) > 0.0) {
                if hd.is_empty() && t.lock(cell) {
                    let r = near(h, mover, cell).await;
                    if r.is_ok() {
                        t.retire(mover, c).await;
                    }
                    t.unlock(cell);
                    r?;
                }
                continue;
            }
        }
        if !t.wait_lock(cell, 5000.0).await {
            t.complete = false;
            continue;
        }
        t.use_box(mover, c).await;
        t.unlock(cell);
    }
    // 2. loose stacks in the chest, and which boxes hold the rest
    let mut useful: Vec<(usize, Counts, f64)> = Vec::new();
    let sc = site.cell();
    // the chest: one bot in it at a time (its window's slots go stale when another takes from it), a short turn
    let go = !t.still().is_empty()
        && h.free_slots() > 1.0
        && !t.over()
        && t.wait_lock(sc, 20000.0).await;
    if go {
        let r: Result<(), String> = async {
            near(h, mover, sc).await?;
            open(h, sc).await?;
            if h.window_items().is_empty() {
                t.complete = false;
            }
            // what the chest holds, its boxes' contents included (the build's material ledger)
            store_read(h, site);
            let inner: Result<(), String> = async {
                for it in h.window_items() {
                    if is_shulker(&it.name) && !empty_box(&it) {
                        for (k, n) in &it.holds {
                            t.saw(k, *n);
                        }
                    } else {
                        t.saw(&it.name, it.count);
                    }
                    if h.free_slots() <= 1.0 {
                        continue;
                    }
                    if empty_box(&it) && get(&t.want, &it.name) > 0.0 {
                        let n = take(h, &it, get(&t.want, &it.name)).await?;
                        t.took(&it.name, n);
                        continue;
                    }
                    if is_shulker(&it.name) {
                        // tools first (bots dug stone by hand for minutes)
                        let score = t.still().iter().fold(0.0, |a, (k, n)| {
                            a + n.min(get(&it.holds, k)) * if is_tool(k) { 1000.0 } else { 1.0 }
                        });
                        if score > 0.0 {
                            useful.push((it.slot, it.holds.clone(), score));
                        }
                    } else if get(&t.want, &it.name) > 0.0 {
                        let n = take(h, &it, get(&t.want, &it.name)).await?;
                        t.took(&it.name, n);
                    }
                }
                h.sleep_c(300.0).await;
                for (n, _) in needs.iter() {
                    if !sup_toolish(n) {
                        t.give_back(n).await?;
                    }
                }
                h.sleep_c(150.0).await;
                store_read(h, site);
                Ok(())
            }
            .await;
            close_safe(h).await;
            h.sleep_c(250.0).await;
            inner
        }
        .await;
        t.unlock(sc);
        r?;
    } else if !t.still().is_empty() {
        t.complete = false;
    }
    // 3. a box out of the chest into the depot, then taken from
    useful.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    for (slot, bh, _) in useful {
        // (a full pack or the trip's time ends the boxes not looked into: what they hold is not 'absent', b081v4)
        if t.still().is_empty() {
            break;
        }
        if h.free_slots() <= 2.0 || t.over() {
            if t.still().iter().any(|(k, _)| get(&bh, k) > 0.0) {
                t.complete = false;
            }
            break;
        }
        if !t.still().iter().any(|(k, _)| get(&bh, k) > 0.0) {
            continue; // what it held was taken from other boxes meanwhile
        }
        let s0: HashSet<usize> = supply_boxes(&h.pack(), o.build)
            .iter()
            .map(|i| i.slot)
            .collect();
        near(h, mover, sc).await?; // back beside the chest (the last box may have been set down a few cells away)
        if !t.wait_lock(sc, 20000.0).await {
            break;
        }
        let r: Result<(), String> = async {
            open(h, sc).await?;
            let inner: Result<(), String> = async {
                let cur = {
                    let b = h.io.bot();
                    b.inv
                        .current
                        .as_ref()
                        .and_then(|w| w.slots.get(slot).cloned().flatten())
                        .map(|i| stack(&b, slot, &i))
                };
                if let Some(cur) = cur {
                    if is_shulker(&cur.name) && !empty_box(&cur) {
                        shift(h, slot).await?;
                    }
                }
                h.sleep_c(150.0).await;
                store_read(h, site);
                Ok(())
            }
            .await;
            close_safe(h).await;
            h.sleep_c(250.0).await;
            inner
        }
        .await;
        t.unlock(sc);
        r?;
        // (the pack's slot may come a moment after the click: looked for up to 1.5 s, by name; contents as the chest showed them, bx.h)
        let mut bx: Option<Stack> = None;
        for _ in 0..15 {
            if bx.is_some() {
                break;
            }
            bx = supply_boxes(&h.pack(), o.build)
                .into_iter()
                .find(|q| !s0.contains(&q.slot))
                .cloned();
            if bx.is_none() {
                h.sleep_c(100.0).await;
            }
        }
        let Some(bx) = bx else {
            (o.log)(&format!(
                "supply: the box in slot {slot} did not come out (another bot took it)"
            ));
            continue;
        };
        // facing up: a box opens toward its facing (one set down sideways against rock never opened, live 2026-11-22)
        let at = spot.spot().await;
        let pr = match &at {
            Some(a) => {
                let facing = a.facing.clone().unwrap_or_else(|| "up".into());
                mover.place_item(&bx.name, a.cell(), &facing).await
            }
            None => Err("no free cell for the depot".to_string()),
        };
        if let Err(pr) = pr {
            let w = at
                .as_ref()
                .map_or(String::new(), |a| format!(" at {},{},{}", a.x, a.y, a.z));
            (o.log)(&format!("supply: could not set a box down{w}: {pr}"));
            near(h, mover, sc).await?;
            put_back(h, site, o.build).await?;
            break;
        }
        let Some(mut at) = at else {
            break;
        };
        at.holds = Some(bh.clone());
        let cell = at.cell();
        let c: BoxRef = Arc::new(Mutex::new(at));
        lk(&o.depot).push(c.clone());
        if t.lock(cell) {
            t.use_box(mover, &c).await;
            t.unlock(cell);
        }
    }
    // emptied boxes back into the chest (they are the supply's, and the Nether blueprint builds with shulker boxes), and any supply box
    // still in the pack (b081w4)
    if (t.reshelve || !supply_boxes(&h.pack(), o.build).is_empty())
        && t.wait_lock(sc, 20000.0).await
    {
        let r = async {
            near(h, mover, sc).await?;
            put_back(h, site, o.build).await
        }
        .await;
        if let Err(e) = r {
            (o.log)(&format!("supply: the box not put back: {e}"));
        }
        t.unlock(sc);
    }
    if t.retired != 0.0 && t.wait_lock(sc, 20000.0).await {
        let r = async {
            near(h, mover, sc).await?;
            deposit_empty(h, site, t.retired).await
        }
        .await;
        if let Err(e) = r {
            (o.log)(&format!("supply: empty boxes not put back: {e}"));
        }
        t.unlock(sc);
    }
    // whole stacks over the need go back into the chest (whatever the windows did)
    h.sleep_c(400.0).await;
    {
        let c0 = h.carried();
        let over: Vec<String> = needs
            .iter()
            .filter(|(k, n)| {
                !sup_toolish(k) && get(&c0, k) - get(&before, k) - n >= stack_of_bot(&h.io.bot(), k)
            })
            .map(|(k, _)| k.clone())
            .collect();
        if !over.is_empty() && t.wait_lock(sc, 20000.0).await {
            let r: Result<(), String> = async {
                near(h, mover, sc).await?;
                open(h, sc).await?;
                let inner: Result<(), String> = async {
                    for k in &over {
                        t.give_back(k).await?;
                    }
                    Ok(())
                }
                .await;
                close_safe(h).await;
                h.sleep_c(250.0).await;
                inner?;
                (o.log)(&format!(
                    "supply: surplus of {} handed back",
                    over.join(", ")
                ));
                Ok(())
            }
            .await;
            if let Err(e) = r {
                (o.log)(&format!("supply: surplus not handed back: {e}"));
            }
            t.unlock(sc);
        }
    }
    let after = h.carried();
    let mut got = Counts::new();
    for (k, n) in &after {
        if *n > get(&before, k) && has(needs, k) {
            got.push((k.clone(), n - get(&before, k))); // (not what it picked up on the way)
        }
    }
    let mut short = Counts::new();
    for (k, n) in needs {
        if n - get(&got, k) > 0.0 {
            short.push((k.clone(), n - get(&got, k)));
        }
    }
    // absent: what none of the containers holds any more (only these are "out of stock"; a full pack is not the chest being empty)
    let absent = if t.complete {
        needs
            .iter()
            .filter(|(k, _)| get(&t.present, k) == 0.0 && get(&got, k) == 0.0)
            .map(|(k, _)| k.clone())
            .collect()
    } else {
        Vec::new()
    };
    Ok(Fetched { got, short, absent })
}

/// The end of a build: every depot box broken (the bot next to it: the drop lands in its reach) and put back into the chest. Returns the
/// boxes not brought back.
pub async fn repack(
    h: &Hands,
    site: &mut Site,
    depot: &Depot,
    mover: &mut dyn Walker,
    log: &(dyn Fn(&str) + Send + Sync),
    build: Option<&HashSet<String>>,
) -> Result<f64, String> {
    let mut lost = 0.0;
    let all: Vec<BoxRef> = lk(depot).clone();
    for c in &all {
        let cell = cell_of(c);
        match h.block_at(cell) {
            Some((n, _)) if is_shulker(&n) => {}
            _ => {
                splice_unguarded(depot, c);
                continue;
            }
        }
        let v = mover.view();
        let adj = stances(&v, cell, h.pos(), &[(1, 0), (-1, 0), (0, 1), (0, -1)]);
        if let Some(q) = adj.first() {
            mover
                .goto(
                    *q,
                    GotoOpts {
                        max_nodes: Some(5000),
                        ..GotoOpts::default()
                    },
                )
                .await?;
        }
        let sb = |h: &Hands| supply_boxes(&h.pack(), build).len();
        let n0 = sb(h);
        mover.dig(cell).await;
        for _ in 0..30 {
            if sb(h) > n0 {
                break;
            }
            h.sleep_c(100.0).await;
        }
        if sb(h) <= n0 {
            lost += 1.0;
            log(&format!(
                "supply: the depot box from {},{},{} was not picked up",
                cell[0], cell[1], cell[2]
            ));
        }
        splice_unguarded(depot, c);
        if sb(h) >= 6 || lk(depot).is_empty() {
            put_back(h, site, build).await?;
        }
    }
    if !supply_boxes(&h.pack(), build).is_empty() {
        put_back(h, site, build).await?;
    }
    Ok(lost)
}

/// Throw away what the job has no use for (rubble of clearing) when the pack is getting full; keeps `keep(name, count)`, tools and boxes.
/// Thrown items despawn after five minutes. Returns the stacks thrown.
pub async fn drop_rubble(
    h: &Hands,
    keep: &mut (dyn FnMut(&str, f64) -> bool + Send),
    min_free: f64,
) -> f64 {
    if h.free_slots() >= min_free {
        return 0.0;
    }
    let mut n = 0.0;
    for it in h.pack() {
        if keep(&it.name, it.count) || is_tool(&it.name) || is_shulker(&it.name) {
            continue;
        }
        if h.toss_stack(it.slot).is_ok() {
            n += 1.0;
        }
        if h.free_slots() >= min_free + 4.0 {
            break;
        }
    }
    n
}
