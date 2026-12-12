//! drive.js's functions that read only what they are given (the world through [`Look`], positions, counts): exact, and checked against
//! the JS by tests/build_drive_l3.rs over scripts/bot/build_drive_fixtures.js.

use crate::build::job::OBlock;
use crate::build::ledger::Cell;
use crate::build::state::{self as S, St};
use crate::work::js;
use crate::work::ordmap::{bump, Counts, OrdMap};
use aipcore::jsmath;

/// world.js `seen(bot, c)` with its `shape` (the block's boundingBox: 'empty' or not), and `bot.blockAt(p, false)` read the same way.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub st: St,
    /// `shape === 'empty'` / `boundingBox === 'empty'`
    pub empty: bool,
}

/// The world as the pure parts read it: None where the chunk is not loaded.
pub trait Look {
    fn look(&mut self, x: i32, y: i32, z: i32) -> Option<Seen>;
}

/// `FLUID(h)`: water, lava, or a waterlogged block.
pub fn fluid(h: Option<&St>) -> bool {
    h.is_some_and(|h| {
        h.name == "water" || h.name == "lava" || h.prop("waterlogged") == Some("true")
    })
}
fn wet_name(q: &Seen) -> bool {
    q.st.name == "water" || q.st.name == "lava" || q.st.prop("waterlogged") == Some("true")
}

/// drive.js `CONNECTS`: /(_pane|^iron_bars|_bars|_wall|_fence)$/
pub fn connects(n: &str) -> bool {
    n.ends_with("_pane") || n.ends_with("_bars") || n.ends_with("_wall") || n.ends_with("_fence")
}

/// drive.js `NATURAL` (pickBoxSpot's niche)
pub fn natural(n: &str) -> bool {
    matches!(
        n,
        "dirt"
            | "grass_block"
            | "coarse_dirt"
            | "podzol"
            | "rooted_dirt"
            | "mud"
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
            | "packed_ice"
            | "moss_block"
    ) || n
        .strip_suffix("_terracotta")
        .is_some_and(|p| crate::work::pat::az_(p, false))
}

/// drive.js `QUARRY`
pub fn quarry_block(n: &str) -> bool {
    matches!(
        n,
        "dirt"
            | "grass_block"
            | "coarse_dirt"
            | "podzol"
            | "rooted_dirt"
            | "stone"
            | "cobblestone"
            | "andesite"
            | "diorite"
            | "granite"
            | "tuff"
            | "deepslate"
            | "cobbled_deepslate"
            | "netherrack"
            | "blackstone"
            | "basalt"
    )
}

/// `/^(seagrass|tall_seagrass|kelp|kelp_plant|bubble_column)$/`
fn sea_plant(n: &str) -> bool {
    matches!(
        n,
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column"
    )
}

/// `bodyIn(bot, c)`: does a body (a player's box: 0.6 wide, 1.8 high) reach into cell c? `bodies`: the players' entities' positions as
/// the bot sees them, its own appended when it is not among them.
pub fn body_in(bodies: &[[f64; 3]], c: Cell) -> bool {
    let (x, y, z) = (f64::from(c.0), f64::from(c.1), f64::from(c.2));
    bodies.iter().any(|q| {
        q[0] + 0.3 > x
            && q[0] - 0.3 < x + 1.0
            && q[2] + 0.3 > z
            && q[2] - 0.3 < z + 1.0
            && q[1] + 1.8 > y
            && q[1] < y + 1.0
    })
}

/// `underCrew(job, bot, x, y, z)` over the crew's positions as the bot sees them (`crewAt`).
pub fn under_crew(crew: &[[f64; 3]], x: i32, y: i32, z: i32) -> bool {
    crew.iter().any(|q| {
        (q[0] - (f64::from(x) + 0.5)).abs() < 0.8
            && (q[2] - (f64::from(z) + 0.5)).abs() < 0.8
            && q[1] >= f64::from(y) + 0.5
            && q[1] <= f64::from(y) + 3.2
    })
}

const N6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 0, 1],
    [0, 0, -1],
    [0, 1, 0],
    [0, -1, 0],
];

/// `holdsFluid(bot, x, y, z)`: water or lava (or a waterlogged block) beside or over or under it.
pub fn holds_fluid(w: &mut dyn Look, x: i32, y: i32, z: i32) -> bool {
    N6.iter().any(|d| {
        w.look(x + d[0], y + d[1], z + d[2])
            .is_some_and(|q| wet_name(&q))
    })
}

/// `lavaWithin(bot, c, r)`: lava within r (Chebyshev) of c that can run (an open, non-lava cell beside or under it).
pub fn lava_within(w: &mut dyn Look, c: Cell, r: i32) -> bool {
    for dx in -r..=r {
        for dy in -r..=r {
            for dz in -r..=r {
                let p = (c.0 + dx, c.1 + dy, c.2 + dz);
                if !w.look(p.0, p.1, p.2).is_some_and(|q| q.st.name == "lava") {
                    continue;
                }
                for e in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, -1, 0]] {
                    if w.look(p.0 + e[0], p.1 + e[1], p.2 + e[2])
                        .is_some_and(|o| o.empty && o.st.name != "lava")
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// `shutsInAt(bot, f, c)`: would a block in cell c leave a body with its feet at f without a way out (no side with both cells open,
/// nothing open over the head)?
pub fn shuts_in_at(w: &mut dyn Look, f: Cell, c: Cell) -> bool {
    let mut at = |x: i32, y: i32, z: i32| {
        if (x, y, z) == c {
            return false;
        }
        w.look(x, y, z).is_some_and(|b| b.empty)
    };
    let near = (c.0 - f.0).abs() <= 1 && (c.2 - f.2).abs() <= 1 && c.1 >= f.1 && c.1 <= f.1 + 2;
    if !near {
        return false;
    }
    let up = at(f.0, f.1 + 2, f.2) && at(f.0, f.1 + 3, f.2);
    let side = [[1, 0], [-1, 0], [0, 1], [0, -1]]
        .iter()
        .any(|d| at(f.0 + d[0], f.1, f.2 + d[1]) && at(f.0 + d[0], f.1 + 1, f.2 + d[1]));
    !up && !side
}

/// The box (`job.t.box`): corner and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bx {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub sx: i32,
    pub sy: i32,
    pub sz: i32,
}

/// `closesIn(job, bot, c)`: would a block in cell c close the last way out of the space a crew member stands in? `me`: the bot's feet,
/// `crew`: the other crew members' positions (`crewAt`). Each member within 16 inside the box floods the cells a body can pass from its
/// feet with c solid, up to [`super::CLOSE_CELLS`]; none reaching a column outside the footprint or a cell over the box: true.
pub fn closes_in(w: &mut dyn Look, b: Bx, me: Cell, crew: &[[f64; 3]], c: Cell) -> bool {
    let free = |w: &mut dyn Look, x: i32, y: i32, z: i32| {
        if (x, y, z) == c {
            return false;
        }
        w.look(x, y, z)
            .is_some_and(|h| h.empty && !fluid(Some(&h.st)))
    };
    let out = |x: i32, y: i32, z: i32| {
        x < b.x || x >= b.x + b.sx || z < b.z || z >= b.z + b.sz || y >= b.y + b.sy
    };
    let mut members = vec![me];
    for q in crew {
        members.push((
            q[0].floor() as i32,
            (q[1] + 0.16).floor() as i32,
            q[2].floor() as i32,
        ));
    }
    members.retain(|f| {
        (f.0 - c.0).abs() <= 16
            && (f.2 - c.2).abs() <= 16
            && (f.1 - c.1).abs() <= 16
            && !out(f.0, f.1, f.2)
    });
    for f in members {
        let mut seen: std::collections::HashSet<Cell> = std::collections::HashSet::new();
        seen.insert(f);
        let mut q = vec![f];
        let mut exit = false;
        let mut i = 0;
        while i < q.len() && !exit {
            if q.len() > super::CLOSE_CELLS {
                exit = true;
                break;
            }
            let (x, y, z) = q[i];
            for d in N6 {
                let (xx, yy, zz) = (x + d[0], y + d[1], z + d[2]);
                let kk = (xx, yy, zz);
                if seen.contains(&kk) || kk == c {
                    continue;
                }
                if out(xx, yy, zz) {
                    exit = true;
                    break;
                }
                if !free(w, xx, yy, zz) || !(free(w, xx, yy + 1, zz) || free(w, xx, yy - 1, zz)) {
                    continue;
                }
                seen.insert(kk);
                q.push(kk);
            }
            i += 1;
        }
        if !exit {
            return true;
        }
    }
    false
}

/// `underBody(bot, c)`: is c one of the blocks under the body's corners? `p`: the bot's position (None: no entity).
pub fn under_body(p: Option<[f64; 3]>, c: Cell) -> bool {
    let Some(p) = p else { return false };
    let y = (p[1] + 0.01).floor() as i32 - 1;
    if c.1 != y {
        return false;
    }
    for dx in [-0.299, 0.299] {
        for dz in [-0.299, 0.299] {
            if (p[0] + dx).floor() as i32 == c.0 && (p[2] + dz).floor() as i32 == c.2 {
                return true;
            }
        }
    }
    false
}

/// A task's kind as `holds` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldKind {
    SealFill,
    ClearUntemp,
    Scaffold,
    /// ignite with a portal: the cell where the portal must stand
    Portal(Cell),
    /// any other: the wanted state
    Want,
}

/// `holds(job, bot, tk)`: (ok, why). `h`: what the task's cell holds (None: not loaded); `portal`: the portal cell's block when the kind
/// is [`HoldKind::Portal`]; `want`: the cell's wanted state.
pub fn holds(
    kind: HoldKind,
    h: Option<&St>,
    portal: Option<&St>,
    want: &St,
) -> (bool, Option<String>) {
    let Some(h) = h else {
        return (false, Some("not loaded".into()));
    };
    let still = || (false, Some(format!("still {}", h.name)));
    match kind {
        HoldKind::SealFill => {
            if !fluid(Some(h)) && !sea_plant(&h.name) {
                (true, None)
            } else {
                still()
            }
        }
        HoldKind::ClearUntemp => {
            if S::is_air(&h.name) {
                (true, None)
            } else {
                still()
            }
        }
        HoldKind::Scaffold => {
            if !S::is_air(&h.name) && !fluid(Some(h)) {
                (true, None)
            } else {
                still()
            }
        }
        HoldKind::Portal(_) => {
            if portal.is_some_and(|p| p.name == "nether_portal") {
                (true, None)
            } else {
                (
                    false,
                    Some(format!(
                        "portal not lit ({})",
                        portal.map_or("null".to_string(), |p| p.name.clone())
                    )),
                )
            }
        }
        HoldKind::Want => {
            if S::matches(want, h) || S::dynamic_pair(want, h) {
                (true, None)
            } else {
                (
                    false,
                    Some(format!(
                        "got {}",
                        S::str_of(&h.name, &S::decided_props(&h.name, &h.props))
                    )),
                )
            }
        }
    }
}

/// `keepRubble(job)`'s closure: the build's and the supply's items, and of the temporary kinds 320 in all.
pub struct KeepRubble {
    temps: f64,
    pub kinds: Vec<String>,
    pub build: std::collections::HashSet<String>,
    pub available: std::collections::HashSet<String>,
}
impl KeepRubble {
    pub fn new(
        kinds: Vec<String>,
        build: std::collections::HashSet<String>,
        available: std::collections::HashSet<String>,
    ) -> KeepRubble {
        KeepRubble {
            temps: 320.0,
            kinds,
            build,
            available,
        }
    }
    pub fn keep(&mut self, n: &str, count: f64) -> bool {
        if self.kinds.iter().any(|k| k == n) && !self.build.contains(n) {
            if self.temps <= 0.0 {
                return false;
            }
            self.temps -= count;
            return true;
        }
        self.build.contains(n) || self.available.contains(n)
    }
}

/// `o[k] = v` on a JS object of counts (a new key at the end).
pub fn set_count(o: &mut Counts, k: &str, v: f64) {
    match o.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => o.push((k.to_string(), v)),
    }
}
pub fn get_count(o: &Counts, k: &str) -> f64 {
    o.iter().find(|e| e.0 == k).map_or(0.0, |e| e.1)
}
fn has_count(o: &Counts, k: &str) -> bool {
    o.iter().any(|e| e.0 == k)
}

/// What `needsFor` reads of the bot and the job.
pub struct NeedsIn<'a> {
    /// `SUP.carried(bot)`
    pub have: &'a Counts,
    /// `job.supply.totals` (None: no supply read)
    pub totals: Option<&'a OrdMap<String, f64>>,
    /// `SUP.stackOf(bot, it)`
    pub stack_of: &'a dyn Fn(&str) -> f64,
    /// `tempKinds()`
    pub kinds: &'a [String],
    pub build: &'a dyn Fn(&str) -> bool,
    pub temp_item: Option<&'a str>,
    /// the pack's item names, each with `worn(bot, i)`
    pub tools: &'a [(String, bool)],
}

/// `needsFor(job, bot, need)`: what a trip fetches. The bill is the caller's ([`pack_bill`]: sized to the pack): it is wanted whole, less what
/// the pack already holds (one stock for the whole crew: no share of it, the stock index says what is there); tools one stack at a time.
/// What the index says is in no chest is not asked for (`trips::needs_for` drops it).
pub fn needs_for(i: &NeedsIn<'_>, need: &Counts) -> Counts {
    let mut out = Counts::new();
    for (it, n) in need {
        let mut cap = *n;
        if (i.stack_of)(it) == 1.0 {
            cap = jsmath::min(cap, 9.0);
        }
        let want = cap - get_count(i.have, it);
        if want > 0.0 {
            set_count(&mut out, it, want);
        }
    }
    let temps: f64 = i
        .kinds
        .iter()
        .filter(|t| !(i.build)(t))
        .map(|t| get_count(i.have, t))
        .sum();
    if let Some(t) = i.temp_item.filter(|t| !t.is_empty()) {
        if temps < 128.0 {
            set_count(&mut out, t, 320.0 - temps);
        }
    }
    for tool in ["pickaxe", "shovel", "axe"] {
        let suf = format!("_{tool}");
        let n = i
            .tools
            .iter()
            .filter(|(nm, worn)| nm.ends_with(&suf) && !worn)
            .count() as f64;
        let want = if tool == "pickaxe" { 2.0 } else { 1.0 };
        if n < want {
            if let Some(best) = i
                .totals
                .and_then(|t| t.keys().find(|k| k.ends_with(&suf)).cloned())
            {
                set_count(&mut out, &best, want - n);
            }
        }
    }
    out
}

/// The pack slots `count` of `it` fill when `have` of it are carried already (a partial stack tops up for free).
fn bill_slots(count: f64, have: f64, stack: f64) -> f64 {
    (jsmath::max(0.0, count - have) / jsmath::max(stack, 1.0)).ceil()
}

/// (TASK-097, U3a) A supply trip's bill: `want` (what the claim is blocked on) first, then `upcoming` (the bot's next place tasks' items in
/// claim order), as long as the pack can hold it: at most `slots` free slots, partial stacks of what is carried (`have`) counted. The first
/// entry that does not fit whole ends the bill (the part of it that fits is in). Never more than the pack holds, so a trip cannot fill it
/// with one material and leave no room for the rest. Items `skip` says are out of stock take no slot.
pub fn pack_bill(
    want: &[(String, f64)],
    upcoming: &mut dyn Iterator<Item = (String, f64)>,
    have: &Counts,
    stack_of: &dyn Fn(&str) -> f64,
    slots: f64,
    skip: &dyn Fn(&str) -> bool,
) -> Counts {
    let mut bill = Counts::new();
    let mut used = 0.0;
    for (it, n) in want.iter().cloned().chain(upcoming) {
        if !(n > 0.0) || skip(&it) {
            continue;
        }
        let (st, h) = (stack_of(&it), get_count(have, &it));
        let cur = get_count(&bill, &it);
        let cur_slots = bill_slots(cur, h, st);
        // the most of it the slots left hold: (slots left + its own) stacks, less what is carried
        let top = h + (slots - used + cur_slots) * jsmath::max(st, 1.0);
        let m = jsmath::min(n, jsmath::max(0.0, (top - cur).floor()));
        if m > 0.0 {
            used += bill_slots(cur + m, h, st) - cur_slots;
            set_count(&mut bill, &it, cur + m);
        }
        if m < n {
            break;
        }
    }
    bill
}

/// `worn(bot, it)`: at a fifth of its life (at least 12 uses left). `max`: the item's maxDurability (None or 0: no durability).
pub fn worn(max: Option<f64>, damage: f64) -> bool {
    match max {
        Some(m) if m != 0.0 => m - damage < jsmath::max(12.0, m * 0.2),
        _ => false,
    }
}

/// One row of `materials(job)`.
#[derive(Clone, Debug, PartialEq)]
pub struct MatRow {
    pub it: String,
    pub supplied: f64,
    pub placed: f64,
    pub packs: f64,
    pub store: f64,
    pub unaccounted: f64,
    pub ground: f64,
    pub despawned: f64,
    pub dug_lost: f64,
    pub other: f64,
    pub need_left: f64,
    pub spawned: Counts,
}

/// What `materials` and `outOfStock` read.
pub struct StockIn<'a> {
    /// `job.supply.totals` (None: not read)
    pub sup: Option<&'a OrdMap<String, f64>>,
    /// the items of the place tasks still open and parked, in the JS order (tasks first, then parked)
    pub left_items: &'a [String],
    /// `job.packs` values, in order
    pub packs: &'a [Counts],
    /// the stock index: each supply chest's `holdsAll` (None: that chest not read yet); empty: no site
    pub site_holds: &'a [Option<Counts>],
    /// the depot boxes' `holds`
    pub depot_holds: &'a [Counts],
    /// item watch `ground()`, `despawned()`, `summary()` (None: no watch)
    pub ground: &'a Counts,
    pub gone: &'a Counts,
    pub summary: &'a [(String, Counts)],
    /// `job.t.items` (item, count needed)
    pub items: &'a [(String, f64)],
    pub lost: &'a OrdMap<String, f64>,
}

fn sum_into(dst: &mut Counts, src: &Counts) {
    for (k, n) in src {
        bump(dst, k, *n);
    }
}

/// `materials(job)`: supplied = placed + packs + store + unaccounted, per item with something supplied, worst first.
pub fn materials(i: &StockIn<'_>) -> Vec<MatRow> {
    let mut left = Counts::new();
    for it in i.left_items {
        bump(&mut left, it, 1.0);
    }
    let mut packs = Counts::new();
    for p in i.packs {
        sum_into(&mut packs, p);
    }
    let mut store = Counts::new();
    for h in i.site_holds.iter().flatten() {
        sum_into(&mut store, h);
    }
    for h in i.depot_holds {
        sum_into(&mut store, h);
    }
    let mut out = Vec::new();
    for (it, need) in i.items {
        let sup = i.sup.and_then(|s| s.get(it).copied()).unwrap_or(0.0);
        if sup == 0.0 || sup.is_nan() {
            continue;
        }
        let placed = jsmath::max(0.0, need - get_count(&left, it));
        let un = sup - placed - get_count(&packs, it) - get_count(&store, it);
        let g = get_count(i.ground, it);
        let d = get_count(i.gone, it);
        let dl = i.lost.get(it).copied().unwrap_or(0.0);
        out.push(MatRow {
            it: it.clone(),
            supplied: sup,
            placed,
            packs: get_count(&packs, it),
            store: get_count(&store, it),
            unaccounted: un,
            ground: g,
            despawned: d,
            dug_lost: dl,
            other: un - g - d - dl,
            need_left: get_count(&left, it),
            spawned: i
                .summary
                .iter()
                .find(|e| e.0 == *it)
                .map(|e| e.1.clone())
                .unwrap_or_default(),
        });
    }
    out.sort_by(|a, b| crate::build::job::js_cmp(b.unaccounted - a.unaccounted));
    out
}

/// `outOfStock(job)`: the build's items the stock index says nobody has any more (in no chest, no depot box, no pack, not on the ground):
/// the index answers, no timer. Nothing is out while a chest is not read yet.
pub fn out_of_stock(i: &StockIn<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(held) = stocked(i.site_holds, i.depot_holds) else {
        return out;
    };
    let mut packs = Counts::new();
    for p in i.packs {
        sum_into(&mut packs, p);
    }
    for (it, _) in i.items {
        if !held.contains(it)
            && !(get_count(&packs, it) > 0.0)
            && !(get_count(i.ground, it) > 0.0)
            && !crate::build::supply::is_tool(it)
            && !out.contains(it)
        {
            out.push(it.clone());
        }
    }
    out
}

/// What the stock index holds: every item some chest or depot box holds (None: no chest, or one not read yet: the index cannot say an
/// item is out). An item that is not in the set is out of stock, whatever the pack carries.
pub fn stocked(
    sites: &[Option<Counts>],
    depot: &[Counts],
) -> Option<std::collections::HashSet<String>> {
    if sites.is_empty() || sites.iter().any(Option::is_none) {
        return None;
    }
    let mut set = std::collections::HashSet::new();
    for h in sites.iter().flatten().chain(depot) {
        set.extend(h.iter().filter(|e| e.1 > 0.0).map(|e| e.0.clone()));
    }
    Some(set)
}

/// Whether `h` holds anything of `wants`.
pub fn holds_wanted(h: &Counts, wants: &Counts) -> bool {
    wants.iter().any(|(k, n)| *n > 0.0 && get_count(h, k) > 0.0)
}

/// The stock index with the depot: a shulker box set down beside a chest (`depot`: its cell and what it was last seen holding) is that
/// chest's stock too (the nearest chest within `r` blocks). A chest not read yet stays unknown.
pub fn with_depot(
    sites: &[(Cell, Option<&Counts>)],
    depot: &[(Cell, Counts)],
    r: f64,
) -> Vec<Option<Counts>> {
    let mut out: Vec<Option<Counts>> = sites.iter().map(|s| s.1.cloned()).collect();
    for (b, h) in depot {
        let d = |c: &Cell| js::hypot2(f64::from(c.0 - b.0), f64::from(c.2 - b.2));
        let near = sites
            .iter()
            .enumerate()
            .filter(|(_, s)| d(&s.0) <= r)
            .min_by(|a, b| d(&a.1 .0).total_cmp(&d(&b.1 .0)));
        if let Some((i, _)) = near {
            if let Some(o) = out[i].as_mut() {
                sum_into(o, h);
            }
        }
    }
    out
}

/// The chest a supply trip goes to (the stock index): the nearest one that holds a wanted item. Chests holding an item other than the
/// temporary block and the tools come first (those two are in one chest at the head of the row), then any chest holding a wanted item,
/// then chests not read yet, then the nearest. `sites`: each chest's cell and what the index says it holds (None: not read).
pub fn pick_site(
    sites: &[(Cell, Option<&Counts>)],
    from: [f64; 3],
    wants: &Counts,
    temp: Option<&str>,
) -> Option<usize> {
    let has = |h: &Counts, main: bool| {
        wants.iter().any(|(k, n)| {
            *n > 0.0
                && get_count(h, k) > 0.0
                && (!main || (!crate::build::supply::is_tool(k) && Some(k.as_str()) != temp))
        })
    };
    let class = |h: Option<&Counts>| match h {
        Some(h) if has(h, true) => 0,
        Some(h) if holds_wanted(h, wants) => 1,
        None => 2,
        _ => 3,
    };
    let dist = |c: &Cell| {
        js::hypot2(f64::from(c.0) - from[0], f64::from(c.2) - from[2])
            + (f64::from(c.1) - from[1]).abs() * 2.0
    };
    sites
        .iter()
        .enumerate()
        .min_by(|a, b| {
            class(a.1 .1)
                .cmp(&class(b.1 .1))
                .then(dist(&a.1 .0).total_cmp(&dist(&b.1 .0)))
        })
        .map(|e| e.0)
}

/// A cell's block as `edgeOf` and `pickBoxSpot` read it is the planner view's; the click search's block of a task's cell is an
/// [`OBlock`] (re-exported for the drive's callers).
pub type Block = OBlock;

/// `toFixed(2)` of a number (the logs).
pub fn fx2(v: f64) -> String {
    crate::build::mover::to_fixed(v, 2)
}

/// `String(n)` of a number.
pub fn ns(v: f64) -> String {
    js::num_str(v)
}

/// `JSON.stringify(o)` of counts.
pub fn counts_str(o: &Counts) -> String {
    crate::build::pool::counts_json(o).to_string()
}

/// `has` for counts.
pub fn counts_has(o: &Counts, k: &str) -> bool {
    has_count(o, k)
}

/// `toFixed(1)` of a number (the logs).
pub fn fx1(v: f64) -> String {
    crate::build::mover::to_fixed(v, 1)
}
