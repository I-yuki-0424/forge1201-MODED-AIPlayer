//! src/work/builder/posts.js: one area of the structure per bot, kept ("once an assignment is decided, keep it"); another bot's area only
//! when the bot has none, its own is finished or idle, and away from where the keeper works. Pure: the ledger's unit states and bots come in
//! through [`Units`].

use super::plan::Plan;
use crate::work::js;
use std::collections::HashMap;

pub const KEEP_MS: f64 = 120000.0;
pub const IDLE_MS: f64 = 6000.0;
pub const APART: f64 = 14.0;
pub const DONE: u8 = 2;
pub const STUCK: u8 = 3;

/// What the builder reads of the crew ledger (crew.js `Ledger`, region `b0`).
pub trait Units {
    /// `r.state[u]`: 0 pending, 1 leased, 2 done, 3 stuck
    fn state(&self, u: usize) -> u8;
    /// `r.attempts[u]`
    fn attempts(&self, u: usize) -> u32;
    /// `ledger.bots.get(id)`: (alive, leftAt)
    fn bot(&self, id: &str) -> Option<(bool, f64)>;
}

/// `makePosts()`.
#[derive(Clone, Debug, Default)]
pub struct Posts {
    /// `owner[z]` (a hole is None)
    pub owner: Vec<Option<String>>,
    pub of: HashMap<String, i64>,
    pub own_at: HashMap<String, f64>,
    /// where a keeper works: the centre of its unit (x, z)
    pub at: HashMap<String, [f64; 2]>,
    pub fetched: HashMap<String, f64>,
}

impl Posts {
    fn owner_of(&self, z: usize) -> Option<&str> {
        self.owner.get(z).and_then(|o| o.as_deref())
    }
}

/// `finished(plan, job, z)`.
pub fn finished(plan: &Plan, l: &dyn Units, z: usize) -> bool {
    let [a, b] = plan.zone_units[z];
    (a..b).all(|i| matches!(l.state(i), DONE | STUCK))
}
/// `remaining(plan, job, z)`.
pub fn remaining(plan: &Plan, l: &dyn Units, z: usize) -> usize {
    let [a, b] = plan.zone_units[z];
    (a..b)
        .filter(|&i| !matches!(l.state(i), DONE | STUCK))
        .count()
}
/// `present(job, id, now)`.
pub fn present(l: &dyn Units, id: &str, now: f64) -> bool {
    l.bot(id)
        .is_some_and(|(alive, left_at)| alive || now - left_at < KEEP_MS)
}

/// `postOf(plan, job, id, pos, now)`: the area the bot keeps, or -1.
pub fn post_of(
    plan: &Plan,
    p: &mut Posts,
    l: &dyn Units,
    id: &str,
    pos: Option<[f64; 2]>,
    now: f64,
) -> i64 {
    if let Some(&z) = p.of.get(id) {
        if z >= 0 && p.owner_of(z as usize) == Some(id) {
            return z;
        }
    }
    let mut best: i64 = -1;
    let mut bd = f64::INFINITY;
    for k in 0..plan.zones_n {
        let taken = p.owner_of(k).is_some_and(|o| o != id && present(l, o, now));
        if taken || finished(plan, l, k) {
            continue;
        }
        let c = plan.zone_centre[k];
        let d = match pos {
            Some(pp) => js::hypot(c[0] - pp[0], c[1] - pp[1]),
            None => k as f64,
        };
        if d < bd {
            best = k as i64;
            bd = d;
        }
    }
    if best < 0 {
        p.of.insert(id.to_string(), -1);
        return -1;
    }
    let b = best as usize;
    if p.owner.len() <= b {
        p.owner.resize(b + 1, None);
    }
    p.owner[b] = Some(id.to_string());
    p.of.insert(id.to_string(), best);
    p.own_at.insert(id.to_string(), now);
    best
}

/// `allows(plan, job, u, id, pos, now)`.
pub fn allows(
    plan: &Plan,
    p: &mut Posts,
    l: &dyn Units,
    u: usize,
    id: &str,
    pos: Option<[f64; 2]>,
    now: f64,
) -> bool {
    let z = plan.zone_of_unit[u] as i64;
    let mine = post_of(plan, p, l, id, pos, now);
    if z == mine {
        return true;
    }
    if mine >= 0
        && !finished(plan, l, mine as usize)
        && now - p.own_at.get(id).copied().unwrap_or(0.0) < IDLE_MS
    {
        return false;
    }
    if let Some(k) = p.owner_of(z as usize) {
        if !k.is_empty() && k != id && present(l, k, now) {
            if let Some(at) = p.at.get(k) {
                let c = plan.centre[u];
                if js::hypot(c[0] - at[0], c[2] - at[1]) < APART {
                    return false;
                }
            }
        }
    }
    true
}

/// `order(plan, job, cands, {pos, bot}, now)`: its own area first (of the first four the nearest), then other areas, the one with the most
/// left first; a unit with a floating piece last in either.
pub fn order(
    plan: &Plan,
    p: &mut Posts,
    l: &dyn Units,
    cands: &[usize],
    pos: [f64; 2],
    bot: &str,
    now: f64,
) -> Vec<usize> {
    let mine = post_of(plan, p, l, bot, Some(pos), now);
    let sd = |u: usize| i32::from(plan.seed_unit[u]);
    let zone = |u: usize| plan.zone_of_unit[u] as i64;
    let mut own: Vec<usize> = cands.iter().copied().filter(|&u| zone(u) == mine).collect();
    own.sort_by(|&a, &b| sd(a).cmp(&sd(b)).then(a.cmp(&b)));
    if !own.is_empty() {
        p.own_at.insert(bot.to_string(), now);
    }
    let dist = |u: usize| js::hypot(plan.centre[u][0] - pos[0], plan.centre[u][2] - pos[1]);
    let mut head: Vec<usize> = own
        .iter()
        .copied()
        .filter(|&u| sd(u) == 0)
        .take(4)
        .collect();
    head.sort_by(|&a, &b| {
        let d = dist(a) - dist(b);
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    let left = |u: usize| remaining(plan, l, plan.zone_of_unit[u]) as i64;
    let mut foreign: Vec<usize> = cands.iter().copied().filter(|&u| zone(u) != mine).collect();
    foreign.sort_by(|&a, &b| {
        sd(a)
            .cmp(&sd(b))
            .then((left(b) - left(a)).cmp(&0))
            .then(a.cmp(&b))
    });
    let mut out = head.clone();
    out.extend(own.iter().copied().filter(|u| !head.contains(u)));
    out.extend(foreign);
    out
}

/// `working(plan, job, id, u)`.
pub fn working(plan: &Plan, p: &mut Posts, id: &str, u: usize) {
    let c = plan.centre[u];
    p.at.insert(id.to_string(), [c[0], c[2]]);
}
/// `resting(job, id)`.
pub fn resting(p: &mut Posts, id: &str) {
    p.at.remove(id);
}
