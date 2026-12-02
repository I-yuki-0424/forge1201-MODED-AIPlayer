//! The pure rules of src/work/builder/run.js: is a cell right (`right`), can it be placed now (`cellReady`, `readyLocal`), the late cells
//! (`refreshLate`), and the ledger's gate of a unit (`gateOf`, `plainOpen`). The job's shared state is [`Crew`].

use super::cells::{self, Cell, Kind};
use super::plan::Plan;
use super::posts::{self, Posts, Units};
use super::{at, Key, View, K, P3};
use std::collections::{HashMap, HashSet};

/// Units ahead of the first unfinished one of its area that may be started.
pub const WINDOW: usize = 14;

/// The build job's state the crew shares (jobs/build.js `job` and the fields run.js adds to it).
#[derive(Clone, Debug, Default)]
pub struct Crew {
    /// `plan.lateOk` (None: never set; the job sets Some(false) at its start)
    pub late_ok: Option<bool>,
    pub late_at: f64,
    pub last_progress: f64,
    /// `job.first[z]`
    pub first: Vec<Option<usize>>,
    /// `job.plainCache[z]` = (t, v)
    pub plain_cache: Vec<Option<(f64, bool)>>,
    pub posts: Posts,
    pub waits: HashMap<usize, u32>,
    pub no_station: HashMap<usize, u32>,
    pub budget: HashMap<usize, u32>,
    pub strand: HashMap<String, Strand>,
    pub strand_hist: HashMap<String, Vec<f64>>,
    pub dig_walk: HashMap<P3, u32>,
    pub audit_round: u32,
    pub audit_at: f64,
    pub audit_best: Option<usize>,
    pub audit_stale: u32,
    pub audit_gave_up: bool,
    pub tidy_rounds: u32,
    /// the bot whose world `job.world` is (the last to run a unit): the gate reads its view
    pub world_of: Option<String>,
}

/// `job.strand[me]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strand {
    pub at: P3,
    pub n: u32,
}

/// `nm(w, ...)`.
fn nm(w: &mut dyn View, p: P3) -> &str {
    w.name(p[0], p[1], p[2])
}

/// `presentAt(w, p)`: a block a click can land on.
pub fn present_at(w: &mut dyn View, p: P3) -> bool {
    let Some(s) = w.sid(p[0], p[1], p[2]) else {
        return false;
    };
    let k = w.kind_of(s);
    let n = w.name_of(s);
    k != K::Unknown
        && k != K::Water
        && k != K::Liquid
        && !n.is_empty()
        && !cells::replaceable(n)
        && n != "lava"
}

/// `right(c, w)`: the block with the placement-decided properties, a source of the fluid, or the water in a waterlogged block.
pub fn right(c: &Cell, w: &mut dyn View) -> bool {
    let s = w.sid(c.p[0], c.p[1], c.p[2]);
    if c.waterlog {
        return s.and_then(|s| w.prop_of(s, "waterlogged")) == Some("true");
    }
    if cells::kind_of_cell(c) == Kind::Fluid {
        return match s {
            Some(s) => {
                w.name_of(s) == c.block
                    && match w.prop_of(s, "level") {
                        None => true,
                        Some(l) => l.is_empty() || l == "0",
                    }
            }
            None => false,
        };
    }
    match s {
        Some(_) => cells::state_matches(w, s, c),
        None => false,
    }
}

/// `placedName(c, w)`.
pub fn placed_name(c: &Cell, w: &mut dyn View) -> bool {
    !c.waterlog && nm(w, c.p) == c.block
}

fn pre_ok(plan: &Plan, c: &Cell, w: &mut dyn View, local: Option<&HashSet<Key>>) -> bool {
    for k in &c.pre {
        if local.is_some_and(|l| l.contains(k)) {
            continue;
        }
        let Some(q) = plan.key_cell(k) else { continue };
        let ok = if q.waterlog {
            right(q, w)
        } else {
            nm(w, q.p) == q.block
        };
        if !ok {
            return false;
        }
    }
    true
}

/// `cellReady(plan, c, w)`.
pub fn cell_ready(plan: &Plan, late_ok: Option<bool>, c: &Cell, w: &mut dyn View) -> bool {
    if !pre_ok(plan, c, w, None) {
        return false;
    }
    if (c.late || c.ignite) && late_ok == Some(false) {
        return false;
    }
    if c.waterlog || c.seed {
        return true;
    }
    match c.sup {
        None => true,
        Some(d) => present_at(w, at(c.p, d)),
    }
}

/// `readyLocal(plan, c, w, local)`.
pub fn ready_local(plan: &Plan, c: &Cell, w: &mut dyn View, local: &HashSet<Key>) -> bool {
    pre_ok(plan, c, w, Some(local))
}

/// `refreshLate(plan, job, w)`.
pub fn refresh_late(plan: &Plan, crew: &mut Crew, w: &mut dyn View, now: f64) {
    if crew.late_at != 0.0 && now - crew.late_at < 3000.0 {
        return;
    }
    crew.late_at = now;
    let (mut left, mut plain) = (0u32, 0u32);
    for c in &plan.cells {
        if c.late || c.ignite {
            continue;
        }
        plain += 1;
        if !right(c, w) {
            left += 1;
        }
    }
    let lp = if crew.last_progress != 0.0 {
        crew.last_progress
    } else {
        now
    };
    crew.late_ok = Some(left as f64 <= 3f64.max(0.01 * plain as f64) || now - lp > 180000.0);
}

fn settled(l: &dyn Units, u: usize) -> bool {
    matches!(l.state(u), posts::DONE | posts::STUCK)
}

/// `plainOpen(plan, job, z, r)`: is some unit of area z without a floating piece pending and ready to go? Cached for a second.
pub fn plain_open(
    plan: &Plan,
    crew: &mut Crew,
    z: usize,
    l: &dyn Units,
    mut w: Option<&mut (dyn View + '_)>,
    now: f64,
) -> bool {
    if crew.plain_cache.len() <= z {
        crew.plain_cache.resize(z + 1, None);
    }
    if let Some((t, v)) = crew.plain_cache[z] {
        if now - t < 1000.0 {
            return v;
        }
    }
    let [a, b] = plan.zone_units[z];
    let late_ok = crew.late_ok;
    let mut v = false;
    let mut u = a;
    while u < b && !v {
        if l.state(u) != 0 || plan.seed_unit[u] {
            u += 1;
            continue;
        }
        match w.as_deref_mut() {
            None => v = plan.deps[u].iter().all(|&d| settled(l, d)),
            Some(w) => {
                for &qi in &plan.units[u] {
                    let q = &plan.cells[qi];
                    if !(placed_name(q, w) && right(q, w)) && cell_ready(plan, late_ok, q, w) {
                        v = true;
                        break;
                    }
                }
            }
        }
        u += 1;
    }
    crew.plain_cache[z] = Some((now, v));
    v
}

/// `gateOf(plan, job, u, id, pos)`: may unit u be claimed now (by bot `id` at `pos`)? `w`: `job.world` (None before any bot ran a unit).
#[allow(clippy::too_many_arguments)]
pub fn gate_of(
    plan: &Plan,
    crew: &mut Crew,
    l: &dyn Units,
    u: usize,
    id: Option<&str>,
    pos: Option<[f64; 2]>,
    mut w: Option<&mut (dyn View + '_)>,
    now: f64,
) -> bool {
    if let Some(id) = id {
        if !posts::allows(plan, &mut crew.posts, l, u, id, pos, now) {
            return false;
        }
    }
    if let Some(w) = w.as_deref_mut() {
        refresh_late(plan, crew, w, now);
    }
    if plan.mode.layered() && now - crew.last_progress < 60000.0 {
        let lv = if plan.mode == super::order::Mode::ZLayer {
            &plan.zone_levels[plan.zone_of_unit[u]]
        } else {
            &plan.levels
        };
        let list = &lv.list;
        let mut low = 0usize;
        while low < list.len() && lv.units(list[low]).iter().all(|&v| settled(l, v)) {
            low += 1;
        }
        // list.indexOf(L): -1 when absent
        let mine = list
            .iter()
            .position(|&x| x == plan.unit_layer[u])
            .map_or(-1, |i| i as i64);
        if mine > (low + plan.level_window) as i64 {
            return false;
        }
    }
    if plan.mode == super::order::Mode::Area {
        let z = plan.zone_of_unit[u];
        let [a, b] = plan.zone_units[z];
        if crew.first.len() <= z {
            crew.first.resize(z + 1, None);
        }
        // Math.max(job.first[z] || a, a): 0 is falsy
        let mut f = match crew.first[z] {
            Some(v) if v != 0 => v.max(a),
            _ => a,
        };
        while f < b && (settled(l, f) || l.attempts(f) > 0) {
            f += 1;
        }
        crew.first[z] = Some(f);
        let seed = plan.seed_unit[u];
        if u > f + WINDOW
            && now - crew.last_progress < if seed { 90000.0 } else { 15000.0 }
            && !(seed && !plain_open(plan, crew, z, l, w.as_deref_mut(), now))
        {
            return false;
        }
    }
    let Some(w) = w else {
        return plan.deps[u].iter().all(|&d| settled(l, d));
    };
    let late_ok = crew.late_ok;
    let mut any = false;
    for &ci in &plan.units[u] {
        let c = &plan.cells[ci];
        if placed_name(c, w) && right(c, w) {
            continue;
        }
        any = true;
        if cell_ready(plan, late_ok, c, w) {
            return true;
        }
    }
    !any
}

/// The state numbers the gate and the posts read.
pub fn state_name(s: u8) -> &'static str {
    match s {
        0 => "pending",
        1 => "leased",
        2 => "done",
        _ => "stuck",
    }
}
