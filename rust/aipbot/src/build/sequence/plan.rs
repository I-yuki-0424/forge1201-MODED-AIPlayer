//! The order planner (docs/proposed/BUILD-ORDER-v1.md): a greedy rollout over the cells that can be placed now, picking the one a linear
//! policy scores highest, with the dry build (`dry`) as the world. A cell can be placed now when it has a stance (with nothing to click
//! beside it, a temporary support is placed and removed: `SUPPORT_TEMP` more temporary blocks): a cell within reach (eye to cell centre <= 4.5) connected to it through air, two cells of air, on a
//! floor or on a pillar of temporary blocks (its height is the stance's cost). Placing a cell re-checks the cells near it only.
//!
//! The policy's features are cheap facts of a cell and the state; their weights are what `train` learns against the dry build's score.
//! The result: the order, and per step the stance (a bot's tour follows it), its pillar height, and the dry build's faults.

use super::dry::{Dry, Fault};
use super::graph::{Cell, Preds};
use crate::work::jobs::blueprint::Blueprint;
use forgeaip_sim::data::Data;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

pub const N_FEAT: usize = 16;
pub const FEATURES: [&str; N_FEAT] = [
    "height",          // y / 16
    "layer_lag",       // -(y - lowest unbuilt y) / 4
    "pillar",          // temporary blocks the stance needs
    "travel",          // stance distance from the last stance / 8
    "support",         // neighbours that stand / 6
    "closes",          // unbuilt neighbours this cell would close in (their last open side)
    "redstone", // a redstone component (wire, diode, observer, piston, rail, torch, dropper, hopper ...)
    "power_source", // emits power on its own (redstone block, torch, lever, daylight detector ...)
    "observer_unseen", // an observer whose watched cell is not built yet
    "fluid",    // water / lava source
    "gravity",  // sand, gravel, concrete powder, anvil
    "needs_floor", // breaks without the block under it
    "density",  // unbuilt blueprint cells within 2 / 20
    "column",   // unbuilt blueprint cells straight above / 10
    "piston",   // piston or sticky piston
    "open_sides", // open (air) sides of the cell / 6
];

/// Weights that order roughly as the claim loop did: lowest layer first, nearest next.
pub fn layer_weights() -> [f64; N_FEAT] {
    let mut w = [0.0; N_FEAT];
    w[1] = 4.0;
    w[3] = -1.0;
    w[2] = -0.5;
    w
}

const REACH: f64 = 4.5;
const EYE: f64 = 1.62;
const SEARCH: i32 = 4;
/// Pillars of temporary blocks may be as tall as the world (their height is their cost).
const MAX_PILLAR: i32 = 384;
/// A cell with nothing to click gets a temporary support beside it: placed and removed again.
const SUPPORT_TEMP: i32 = 2;
const DIRS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn redstone(n: &str) -> bool {
    matches!(
        n,
        "redstone_wire"
            | "repeater"
            | "comparator"
            | "observer"
            | "piston"
            | "sticky_piston"
            | "dropper"
            | "dispenser"
            | "hopper"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "redstone_lamp"
            | "note_block"
            | "target"
            | "lever"
            | "daylight_detector"
            | "tripwire_hook"
            | "tripwire"
            | "crafter"
            | "tnt"
    ) || n.ends_with("rail")
        || n.ends_with("_button")
        || n.ends_with("_pressure_plate")
}

fn power_source(n: &str) -> bool {
    matches!(
        n,
        "redstone_block"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "lever"
            | "daylight_detector"
            | "target"
            | "observer"
    ) || n.ends_with("_button")
}

fn fluid(n: &str) -> bool {
    n == "water" || n == "lava"
}

fn gravity(n: &str) -> bool {
    forgeaip_sim::sim::gravity_block(n) || n.ends_with("anvil")
}

fn facing(decided: &[(String, String)]) -> Option<[i32; 3]> {
    let f = decided.iter().find(|(k, _)| k == "facing")?.1.as_str();
    Some(match f {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        _ => [0, -1, 0],
    })
}

/// A stance for placing c: (stance cell, pillar height), the cheapest by pillar then distance.
fn stance(dry: &Dry, c: [i32; 3]) -> Option<([i32; 3], i32)> {
    let mut seen: HashSet<[i32; 3]> = HashSet::new();
    let mut q = VecDeque::new();
    seen.insert(c);
    q.push_back(c);
    let mut best: Option<([i32; 3], i32, f64)> = None;
    while let Some(p) = q.pop_front() {
        // p is air (or c itself); a stance is p with air above, not c or the cell under c
        if p != c && add(p, [0, 1, 0]) != c && !dry.occupied(add(p, [0, 1, 0])) {
            let e = [
                p[0] as f64 + 0.5 - (c[0] as f64 + 0.5),
                p[1] as f64 + EYE - (c[1] as f64 + 0.5),
                p[2] as f64 + 0.5 - (c[2] as f64 + 0.5),
            ];
            let dist = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
            if dist <= REACH {
                let mut h = 0;
                while h <= MAX_PILLAR && !dry.occupied(add(p, [0, -1 - h, 0])) {
                    h += 1;
                }
                if h <= MAX_PILLAR {
                    let better = match best {
                        None => true,
                        Some((_, bh, bd)) => h < bh || (h == bh && dist < bd),
                    };
                    if better {
                        best = Some((p, h, dist));
                    }
                }
            }
        }
        for d in DIRS {
            let n = add(p, d);
            if (n[0] - c[0]).abs() > SEARCH
                || (n[1] - c[1]).abs() > SEARCH
                || (n[2] - c[2]).abs() > SEARCH
            {
                continue;
            }
            if seen.contains(&n) || dry.occupied(n) {
                continue;
            }
            seen.insert(n);
            q.push_back(n);
        }
    }
    best.map(|(p, h, _)| (p, h))
}

#[derive(Default, Clone, Debug)]
pub struct Score {
    pub cells: usize,
    pub placed: usize,
    pub stuck: usize,
    pub disturbed: usize,
    pub spill: usize,
    pub outside: usize,
    pub refused: usize,
    pub final_wrong: usize,
    pub pillar: i64,
    pub travel: f64,
    /// stuck cells by cause: a predecessor that never stood, or no stance
    pub stuck_pred: usize,
    pub stuck_stance: usize,
    /// placements the order did not allow, made to break a cycle of hard edges
    pub cycle_breaks: usize,
}

impl Score {
    /// The loss per cell the trainer minimises: correctness first (a stuck or faulty cell costs far more than any walk), then efficiency.
    pub fn loss(&self) -> f64 {
        let faults = (self.disturbed + self.spill + self.outside + self.final_wrong) as f64;
        let n = self.cells.max(1) as f64;
        (100.0 * self.stuck as f64 + 20.0 * faults + 1.0 * self.pillar as f64 + 0.05 * self.travel)
            / n
    }
}

/// The dry build's faults: (step, cell, fault).
pub type Faults = Vec<(usize, [i32; 3], Fault)>;

pub struct Step {
    pub cell: [i32; 3],
    pub stance: [i32; 3],
    pub pillar: i32,
}

/// The tie-break among the cells the order allows: lowest layer first, nearest next, few temporaries, and never close in a cell that is
/// still to be built (its last open side).
pub fn tie_weights() -> [f64; N_FEAT] {
    let mut w = layer_weights();
    w[5] = -8.0;
    w
}

/// An order for the blueprint: a topological order of `preds` (a cell goes only when every predecessor stands in the dry world; fluids
/// after every other cell), the tie-break `w` among the cells it allows; the dry build judges it as it goes.
pub fn rollout(
    d: Rc<Data>,
    bp: &Blueprint,
    w: &[f64; N_FEAT],
    preds: &Preds,
) -> (Vec<Step>, Score, Faults) {
    let mut dry = Dry::new(d, bp);
    let cells: Vec<[i32; 3]> = {
        let mut v: Vec<[i32; 3]> = dry.want.keys().copied().collect();
        v.sort();
        v
    };
    let mut score = Score {
        cells: cells.len(),
        ..Score::default()
    };
    // cached stance per candidate; invalidated near every placement
    let mut cache: HashMap<[i32; 3], Option<([i32; 3], i32)>> = HashMap::new();
    let mut fcache: HashMap<[i32; 3], [f64; N_FEAT]> = HashMap::new();
    let mut last = [0, 0, 0];
    let mut steps = Vec::new();
    let mut tries: HashMap<[i32; 3], u32> = HashMap::new();
    let mut nfaults = 0usize;
    loop {
        let open: Vec<[i32; 3]> = cells
            .iter()
            .copied()
            .filter(|c| {
                !dry.standing[c] && !dry.occupied(*c) && tries.get(c).copied().unwrap_or(0) < 3
            })
            .collect();
        if open.is_empty() {
            break;
        }
        let low = open.iter().map(|c| c[1]).min().unwrap_or(0);
        // candidates: cells touching something that stands (or the ground) first; the floating ones only when none of those can go
        // a predecessor counts once it stands or was placed (a placed cell the world then disturbed is the solver's fault to repair,
        // not a reason to hold everything after it)
        let allowed = |c: &[i32; 3]| {
            preds.get(c).is_none_or(|v| {
                v.iter().all(|(p, _)| {
                    dry.standing.get(p).copied().unwrap_or(true) || tries.contains_key(p)
                })
            })
        };
        let (fluids, solids): (Vec<[i32; 3]>, Vec<[i32; 3]>) = open
            .iter()
            .filter(|c| allowed(c))
            .partition(|c| fluid(&dry.want[*c].name));
        let (touching, floating): (Vec<[i32; 3]>, Vec<[i32; 3]>) = solids
            .iter()
            .partition(|&&c| DIRS.iter().any(|&dd| dry.occupied(add(c, dd))));
        let mut best: Option<(f64, [i32; 3], [i32; 3], i32)> = None;
        for set in [&touching, &floating, &fluids] {
            for &c in set {
                let support = DIRS.iter().any(|&dd| {
                    let n = add(c, dd);
                    n[1] < 0 || dry.clickable(n)
                });
                let st = *cache.entry(c).or_insert_with(|| stance(&dry, c));
                let Some((sp, h)) = st else { continue };
                let h = if support { h } else { h + SUPPORT_TEMP };
                // the cell's own features change only when something near it does (cached, dropped near every placement); the
                // ones that follow the crew (layer lag, pillar, travel) are set fresh
                let mut f = *fcache
                    .entry(c)
                    .or_insert_with(|| features(&dry, c, sp, h, last, low));
                f[1] = -((c[1] - low) as f64) / 4.0;
                f[2] = h as f64;
                let t = [
                    (sp[0] - last[0]) as f64,
                    (sp[1] - last[1]) as f64,
                    (sp[2] - last[2]) as f64,
                ];
                f[3] = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt() / 8.0;
                let s: f64 = f.iter().zip(w.iter()).map(|(a, b)| a * b).sum();
                if best.is_none_or(|b| s > b.0) {
                    best = Some((s, c, sp, h));
                }
            }
            if best.is_some() {
                break;
            }
        }
        // nothing the order allows can go: a cycle of hard edges (observers watching each other) or a chain behind one; break it at
        // the open cell with the fewest unmet predecessors (where a temporary measure belongs: counted)
        if best.is_none() {
            let unmet = |c: &[i32; 3]| {
                preds.get(c).map_or(0, |v| {
                    v.iter()
                        .filter(|(p, _)| {
                            !dry.standing.get(p).copied().unwrap_or(true) && !tries.contains_key(p)
                        })
                        .count()
                })
            };
            let mut ranked: Vec<[i32; 3]> = open.iter().copied().filter(|c| !allowed(c)).collect();
            ranked.sort_by_key(|c| (unmet(c), c[1]));
            for c in ranked {
                if let Some((sp, h)) = *cache.entry(c).or_insert_with(|| stance(&dry, c)) {
                    best = Some((0.0, c, sp, h));
                    score.cycle_breaks += 1;
                    break;
                }
            }
        }
        let Some((_, c, sp, h)) = best else {
            break;
        };
        *tries.entry(c).or_default() += 1;
        dry.place(c);
        score.placed += 1;
        score.pillar += h as i64;
        let t = [
            (sp[0] - last[0]) as f64,
            (sp[1] - last[1]) as f64,
            (sp[2] - last[2]) as f64,
        ];
        if !steps.is_empty() {
            score.travel += (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        }
        last = sp;
        steps.push(Step {
            cell: c,
            stance: sp,
            pillar: h,
        });
        let r = SEARCH + 2;
        let far = |k: &[i32; 3], at: [i32; 3]| {
            (k[0] - at[0]).abs() > r || (k[1] - at[1]).abs() > r || (k[2] - at[2]).abs() > r
        };
        cache.retain(|k, _| far(k, c));
        // the column feature looks 16 up: the cells under the placed one lose theirs too
        fcache.retain(|k, _| {
            far(k, c) && !(k[0] == c[0] && k[2] == c[2] && k[1] < c[1] && k[1] >= c[1] - 17)
        });
        // a block that popped, ran or was pushed (the dry build's faults) changes what is near it too
        for (_, at, _) in &dry.faults[nfaults..] {
            cache.retain(|k, _| far(k, *at));
            fcache.retain(|k, _| {
                far(k, *at)
                    && !(k[0] == at[0] && k[2] == at[2] && k[1] < at[1] && k[1] >= at[1] - 17)
            });
        }
        nfaults = dry.faults.len();
    }
    score.stuck = cells.iter().filter(|c| !dry.standing[*c]).count();
    let mut why: HashMap<String, usize> = HashMap::new();
    for c in cells.iter().filter(|c| !dry.standing[*c]) {
        let blocked: Vec<&(Cell, &str)> = preds
            .get(c)
            .map(|v| {
                v.iter()
                    .filter(|(p, _)| !dry.standing.get(p).copied().unwrap_or(true))
                    .collect()
            })
            .unwrap_or_default();
        if blocked.is_empty() {
            score.stuck_stance += 1;
        } else {
            score.stuck_pred += 1;
            for (_, r) in blocked {
                *why.entry(r.to_string()).or_default() += 1;
            }
        }
    }
    if std::env::var("SEQ_DEBUG").is_ok() {
        eprintln!(
            "  stuck: {} by predecessors {why:?}, {} without a stance",
            score.stuck_pred, score.stuck_stance
        );
    }
    score.final_wrong = dry.finish();
    for (_, _, f) in &dry.faults {
        match f {
            Fault::Disturbed => score.disturbed += 1,
            Fault::Spill => score.spill += 1,
            Fault::Outside => score.outside += 1,
            Fault::Refused => score.refused += 1,
            Fault::Final => {}
        }
    }
    if std::env::var("SEQ_DEBUG").is_ok() {
        for (step, c, f) in dry.faults.iter().take(40) {
            eprintln!(
                "  step {step} {c:?} {f:?} want {} has {}",
                dry.want.get(c).map_or("-", |w| w.spec.as_str()),
                dry.state_at(*c)
            );
        }
    }
    let faults = std::mem::take(&mut dry.faults);
    (steps, score, faults)
}

fn features(
    dry: &Dry,
    c: [i32; 3],
    sp: [i32; 3],
    h: i32,
    last: [i32; 3],
    low: i32,
) -> [f64; N_FEAT] {
    let w = &dry.want[&c];
    let n = w.name.as_str();
    let mut f = [0.0; N_FEAT];
    f[0] = c[1] as f64 / 16.0;
    f[1] = -((c[1] - low) as f64) / 4.0;
    f[2] = h as f64;
    let t = [
        (sp[0] - last[0]) as f64,
        (sp[1] - last[1]) as f64,
        (sp[2] - last[2]) as f64,
    ];
    f[3] = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt() / 8.0;
    let mut support = 0;
    let mut closes = 0;
    let mut open = 0;
    for d in DIRS {
        let m = add(c, d);
        if dry.occupied(m) {
            support += 1;
            continue;
        }
        open += 1;
        if dry.want.contains_key(&m) && !dry.standing[&m] {
            // m's open sides other than c
            let free = DIRS.iter().filter(|&&e| {
                let k = add(m, e);
                k != c && !dry.occupied(k)
            });
            if free.count() == 0 {
                closes += 1;
            }
        }
    }
    f[4] = support as f64 / 6.0;
    f[5] = closes as f64;
    f[6] = redstone(n) as i32 as f64;
    f[7] = power_source(n) as i32 as f64;
    if n == "observer" {
        if let Some(fc) = facing(&w.decided) {
            let watched = add(c, fc);
            if dry.want.contains_key(&watched) && !dry.standing[&watched] {
                f[8] = 1.0;
            }
        }
    }
    f[9] = fluid(n) as i32 as f64;
    f[10] = gravity(n) as i32 as f64;
    f[11] = forgeaip_sim::sim::needs_floor(n) as i32 as f64;
    let mut dens = 0;
    for dx in -2..=2 {
        for dy in -2..=2 {
            for dz in -2..=2 {
                let m = add(c, [dx, dy, dz]);
                if dry.want.contains_key(&m) && !dry.standing[&m] {
                    dens += 1;
                }
            }
        }
    }
    f[12] = dens as f64 / 20.0;
    let mut col = 0;
    for y in c[1] + 1..(c[1] + 17).min(dry.size[1].abs()) {
        let m = [c[0], y, c[2]];
        if dry.want.contains_key(&m) && !dry.standing[&m] {
            col += 1;
        }
    }
    f[13] = col as f64 / 10.0;
    f[14] = (n == "piston" || n == "sticky_piston") as i32 as f64;
    f[15] = open as f64 / 6.0;
    f
}
