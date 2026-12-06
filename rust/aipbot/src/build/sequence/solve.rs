//! Counterexample-guided repair of the order (docs/proposed/BUILD-ORDER-v1.md section 3; Fable's design, 2026-12-06): order by the hard
//! edges (`graph`), run the dry build, and for every fault add an edge between the cell placed at that step (the disturber) and the cell
//! it disturbed, then order again; until no fault is left, or the faults that remain cannot be ordered away (a cycle, or both options
//! tried): those need a temporary measure. Every learned edge keeps the fault that produced it, so the order explains itself.
//!
//! Options per fault, the first tried first, the second when the same fault comes back:
//! - Disturbed (a built cell changed when d went in): the victim after d; else d after the victim's other neighbours.
//! - Spill (a cell still to build got a block when d went in): that cell before d; else d after its own neighbours.
//! - Outside (a block appeared outside the blueprint): d after its neighbours within 1; else within 2.

use super::dry::Fault;
use super::graph::{self, Cell, Preds};
use super::plan::{self, Faults, Score, Step, N_FEAT};
use crate::work::jobs::blueprint::Blueprint;
use forgeaip_sim::data::Data;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct Solved {
    pub steps: Vec<Step>,
    pub score: Score,
    pub faults: Faults,
    /// every edge: (before, after, why)
    pub edges: Vec<(Cell, Cell, String)>,
    pub rounds: usize,
    /// per round: faults (not counting Final) and stuck cells
    pub history: Vec<(usize, usize)>,
    /// faults no edge removed: (disturber, victim, kind)
    pub unresolved: Vec<(Cell, Cell, String)>,
}

/// Would a -> b close a cycle (b reaches a already)?
fn reaches(preds: &Preds, from: Cell, to: Cell) -> bool {
    // an edge from -> to closes a cycle when `to` is already a predecessor (transitively) of `from`
    let mut stack = vec![from];
    let mut seen = HashSet::new();
    while let Some(c) = stack.pop() {
        if c == to {
            return true;
        }
        if !seen.insert(c) {
            continue;
        }
        if let Some(v) = preds.get(&c) {
            stack.extend(v.iter().map(|(p, _)| *p));
        }
    }
    false
}

fn add_edge(preds: &mut Preds, a: Cell, b: Cell, why: &'static str) -> bool {
    if a == b || reaches(preds, a, b) {
        return false;
    }
    let v = preds.entry(b).or_default();
    if v.iter().any(|(p, _)| *p == a) {
        return true;
    }
    v.push((a, why));
    true
}

fn neighbours(c: Cell, r: i32, want: &HashSet<Cell>) -> Vec<Cell> {
    let mut out = Vec::new();
    for dx in -r..=r {
        for dy in -r..=r {
            for dz in -r..=r {
                let n = [c[0] + dx, c[1] + dy, c[2] + dz];
                if n != c && want.contains(&n) && (dx.abs() + dy.abs() + dz.abs()) <= r {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// Apply one option for a fault; true when at least one edge went in.
fn apply(
    preds: &mut Preds,
    want: &HashSet<Cell>,
    d: Cell,
    v: Cell,
    kind: &Fault,
    option: u8,
) -> bool {
    match (kind, option) {
        (Fault::Disturbed, 0) => add_edge(preds, d, v, "fault: disturbed by"),
        (Fault::Disturbed, _) => {
            let mut any = false;
            for n in neighbours(v, 1, want) {
                if n != d {
                    any |= add_edge(
                        preds,
                        n,
                        d,
                        "fault: disturber after the victim's neighbours",
                    );
                }
            }
            any
        }
        (Fault::Spill, 0) => want.contains(&v) && add_edge(preds, v, d, "fault: spilled into"),
        (Fault::Spill, _) | (Fault::Outside, 0) => {
            let mut any = false;
            for n in neighbours(d, 1, want) {
                any |= add_edge(preds, n, d, "fault: last among its neighbours");
            }
            any
        }
        (Fault::Outside, _) => {
            let mut any = false;
            for n in neighbours(d, 2, want) {
                any |= add_edge(preds, n, d, "fault: last within 2");
            }
            any
        }
        _ => false,
    }
}

pub fn solve(d: Rc<Data>, bp: &Blueprint, w: &[f64; N_FEAT], max_rounds: usize) -> Solved {
    let dry0 = super::dry::Dry::new(d.clone(), bp);
    let want: HashSet<Cell> = dry0.want.keys().copied().collect();
    let mut preds = graph::preds(&dry0.want);
    drop(dry0);
    // (disturber, victim, kind) -> the option tried last
    let mut tried: HashMap<(Cell, Cell, String), u8> = HashMap::new();
    let mut unresolved: HashSet<(Cell, Cell, String)> = HashSet::new();
    let mut history = Vec::new();
    let mut rounds = 0;
    loop {
        rounds += 1;
        let (steps, score, faults) = plan::rollout(d.clone(), bp, w, &preds);
        let real: Vec<&(usize, Cell, Fault)> = faults
            .iter()
            .filter(|(_, _, f)| !matches!(f, Fault::Final | Fault::Refused))
            .collect();
        history.push((real.len(), score.stuck));
        if real.is_empty() || rounds >= max_rounds {
            return finish(steps, score, faults, &preds, rounds, history, unresolved);
        }
        let mut changed = false;
        let mut seen_now: HashSet<(Cell, Cell, String)> = HashSet::new();
        for (step, v, kind) in real {
            let Some(dist) = step
                .checked_sub(1)
                .and_then(|i| steps.get(i))
                .map(|s| s.cell)
            else {
                continue;
            };
            // a block that does not keep its state when set alone (an extended piston without power, a powered rail without its
            // source): its neighbours first
            let selfish = dist == *v;
            let key = (dist, *v, format!("{kind:?}"));
            if !seen_now.insert(key.clone()) || unresolved.contains(&key) {
                continue;
            }
            let option = match tried.get(&key) {
                None => 0,
                Some(0) => 1,
                Some(_) => {
                    unresolved.insert(key);
                    continue;
                }
            };
            tried.insert(key.clone(), option);
            if selfish {
                let mut any = false;
                for n in neighbours(*v, 1 + option as i32, &want) {
                    any |= add_edge(&mut preds, n, *v, "fault: holds only with its neighbours");
                }
                if any {
                    changed = true;
                } else {
                    unresolved.insert(key);
                }
                continue;
            }
            if apply(&mut preds, &want, dist, *v, kind, option) {
                changed = true;
            } else if option == 0 && apply(&mut preds, &want, dist, *v, kind, 1) {
                tried.insert(key, 1);
                changed = true;
            } else {
                unresolved.insert(key);
            }
        }
        if !changed {
            return finish(steps, score, faults, &preds, rounds, history, unresolved);
        }
    }
}

fn finish(
    steps: Vec<Step>,
    score: Score,
    faults: Faults,
    preds: &Preds,
    rounds: usize,
    history: Vec<(usize, usize)>,
    unresolved: HashSet<(Cell, Cell, String)>,
) -> Solved {
    let mut edges: Vec<(Cell, Cell, String)> = preds
        .iter()
        .flat_map(|(b, v)| v.iter().map(move |(a, why)| (*a, *b, why.to_string())))
        .collect();
    edges.sort();
    let mut unresolved: Vec<(Cell, Cell, String)> = unresolved.into_iter().collect();
    unresolved.sort();
    Solved {
        steps,
        score,
        faults,
        edges,
        rounds,
        history,
        unresolved,
    }
}
