//! Rails: vanilla's `RailState` (net/minecraft/world/level/block/RailState.java, 1.21.1) as a forward model, and a plan that builds a
//! blueprint's rails to their exact shapes. A rail's shape is not chosen by the click: it follows the connectable rails around it when it is
//! placed (and a later rail can bend an earlier one), so curves and "art" shapes (a south_east rail with nothing to its east) need an order
//! and temporary rails that are removed afterwards (removing a plain rail never changes a neighbour's shape). Pure.

use std::collections::{HashMap, HashSet};

pub type P = [i32; 3];

pub fn is_rail(n: &str) -> bool {
    matches!(
        n,
        "rail" | "powered_rail" | "detector_rail" | "activator_rail"
    )
}

/// `RailState.updateConnections`: the cells a shape connects to.
pub fn links(p: P, shape: &str) -> Vec<P> {
    let [x, y, z] = p;
    let (n, s, w, e) = ([x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]);
    let up = |q: P| [q[0], q[1] + 1, q[2]];
    match shape {
        "north_south" => vec![n, s],
        "east_west" => vec![w, e],
        "ascending_east" => vec![w, up(e)],
        "ascending_west" => vec![up(w), e],
        "ascending_north" => vec![up(n), s],
        "ascending_south" => vec![n, up(s)],
        "south_east" => vec![e, s],
        "south_west" => vec![w, s],
        "north_west" => vec![w, n],
        "north_east" => vec![e, n],
        _ => Vec::new(),
    }
}

/// The rails a model reads and writes: (block name, shape) per cell.
pub trait RailMap {
    fn rail(&self, p: P) -> Option<(String, String)>;
    fn set(&mut self, p: P, v: Option<(String, String)>);
}

impl RailMap for HashMap<P, (String, String)> {
    fn rail(&self, p: P) -> Option<(String, String)> {
        self.get(&p).cloned()
    }
    fn set(&mut self, p: P, v: Option<(String, String)>) {
        match v {
            Some(v) => {
                self.insert(p, v);
            }
            None => {
                self.remove(&p);
            }
        }
    }
}

/// A read-only world (`base`) with the model's own changes on top.
pub struct Overlay<'a> {
    pub base: &'a dyn Fn(P) -> Option<(String, String)>,
    pub ch: HashMap<P, Option<(String, String)>>,
}

impl RailMap for Overlay<'_> {
    fn rail(&self, p: P) -> Option<(String, String)> {
        match self.ch.get(&p) {
            Some(v) => v.clone(),
            None => (self.base)(p).filter(|v| is_rail(&v.0)),
        }
    }
    fn set(&mut self, p: P, v: Option<(String, String)>) {
        self.ch.insert(p, v);
    }
}

struct Rs {
    pos: P,
    name: String,
    straight: bool,
    conns: Vec<P>,
}

fn rs(pos: P, name: &str, shape: &str) -> Rs {
    Rs {
        pos,
        name: name.to_string(),
        straight: name != "rail",
        conns: links(pos, shape),
    }
}

fn get_rail(m: &dyn RailMap, p: P) -> Option<Rs> {
    for q in [p, [p[0], p[1] + 1, p[2]], [p[0], p[1] - 1, p[2]]] {
        if let Some((n, s)) = m.rail(q) {
            return Some(rs(q, &n, &s));
        }
    }
    None
}

fn has_conn(r: &Rs, p: P) -> bool {
    r.conns.iter().any(|c| c[0] == p[0] && c[2] == p[2])
}

fn remove_soft(m: &dyn RailMap, r: &mut Rs) {
    let mut out = Vec::new();
    for c in &r.conns {
        if let Some(o) = get_rail(m, *c) {
            if has_conn(&o, r.pos) {
                out.push(o.pos);
            }
        }
    }
    r.conns = out;
}

fn can_connect(r: &Rs, o: &Rs) -> bool {
    has_conn(r, o.pos) || r.conns.len() != 2
}

fn is_rail_at(m: &dyn RailMap, p: P) -> bool {
    m.rail(p).is_some()
}

fn up(p: P) -> P {
    [p[0], p[1] + 1, p[2]]
}

fn connect_to(m: &mut dyn RailMap, r: &mut Rs, o: &Rs) {
    r.conns.push(o.pos);
    let [x, y, z] = r.pos;
    let (n, s, w, e) = ([x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]);
    let (bn, bs, bw, be) = (
        has_conn(r, n),
        has_conn(r, s),
        has_conn(r, w),
        has_conn(r, e),
    );
    let mut sh: Option<&str> = None;
    if bn || bs {
        sh = Some("north_south");
    }
    if bw || be {
        sh = Some("east_west");
    }
    if !r.straight {
        if bs && be && !bn && !bw {
            sh = Some("south_east");
        }
        if bs && bw && !bn && !be {
            sh = Some("south_west");
        }
        if bn && bw && !bs && !be {
            sh = Some("north_west");
        }
        if bn && be && !bs && !bw {
            sh = Some("north_east");
        }
    }
    if sh == Some("north_south") {
        if is_rail_at(m, up(n)) {
            sh = Some("ascending_north");
        }
        if is_rail_at(m, up(s)) {
            sh = Some("ascending_south");
        }
    }
    if sh == Some("east_west") {
        if is_rail_at(m, up(e)) {
            sh = Some("ascending_east");
        }
        if is_rail_at(m, up(w)) {
            sh = Some("ascending_west");
        }
    }
    let sh = sh.unwrap_or("north_south");
    m.set(r.pos, Some((r.name.clone(), sh.to_string())));
}

fn has_neighbor(m: &dyn RailMap, me: &Rs, p: P) -> bool {
    match get_rail(m, p) {
        Some(mut o) => {
            remove_soft(m, &mut o);
            can_connect(&o, me)
        }
        None => false,
    }
}

/// `BaseRailBlock.getStateForPlacement` + `onPlace` -> `RailState.place(powered, true, shape)`: a rail `name` put into cell `pos` with the
/// player facing `horizontal` (the initial shape), the neighbours bent towards it as vanilla does. Returns the rail's own shape.
pub fn place(m: &mut dyn RailMap, pos: P, name: &str, horizontal: &str, powered: bool) -> String {
    let init = if horizontal == "east" || horizontal == "west" {
        "east_west"
    } else {
        "north_south"
    };
    m.set(pos, Some((name.to_string(), init.to_string())));
    let me = rs(pos, name, init);
    let [x, y, z] = pos;
    let (n, s, w, e) = ([x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]);
    let (b3, b4, b5, b6) = (
        has_neighbor(m, &me, n),
        has_neighbor(m, &me, s),
        has_neighbor(m, &me, w),
        has_neighbor(m, &me, e),
    );
    let mut sh: Option<&str> = None;
    let (b7, b8) = (b3 || b4, b5 || b6);
    if b7 && !b8 {
        sh = Some("north_south");
    }
    if b8 && !b7 {
        sh = Some("east_west");
    }
    let (b9, b10, b11, b12) = (b4 && b6, b4 && b5, b3 && b6, b3 && b5);
    if !me.straight {
        if b9 && !b3 && !b5 {
            sh = Some("south_east");
        }
        if b10 && !b3 && !b6 {
            sh = Some("south_west");
        }
        if b12 && !b4 && !b6 {
            sh = Some("north_west");
        }
        if b11 && !b4 && !b5 {
            sh = Some("north_east");
        }
    }
    if sh.is_none() {
        if b7 && b8 {
            sh = Some(init);
        } else if b7 {
            sh = Some("north_south");
        } else if b8 {
            sh = Some("east_west");
        }
        if !me.straight {
            let order: [(bool, &str); 4] = if powered {
                [
                    (b9, "south_east"),
                    (b10, "south_west"),
                    (b11, "north_east"),
                    (b12, "north_west"),
                ]
            } else {
                [
                    (b12, "north_west"),
                    (b11, "north_east"),
                    (b10, "south_west"),
                    (b9, "south_east"),
                ]
            };
            for (b, v) in order {
                if b {
                    sh = Some(v);
                }
            }
        }
    }
    if sh == Some("north_south") {
        if is_rail_at(m, up(n)) {
            sh = Some("ascending_north");
        }
        if is_rail_at(m, up(s)) {
            sh = Some("ascending_south");
        }
    }
    if sh == Some("east_west") {
        if is_rail_at(m, up(e)) {
            sh = Some("ascending_east");
        }
        if is_rail_at(m, up(w)) {
            sh = Some("ascending_west");
        }
    }
    let sh = sh.unwrap_or(init).to_string();
    m.set(pos, Some((name.to_string(), sh.clone())));
    let me = rs(pos, name, &sh);
    for c in me.conns.clone() {
        if let Some(mut o) = get_rail(m, c) {
            remove_soft(m, &mut o);
            if can_connect(&o, &me) {
                connect_to(m, &mut o, &me);
            }
        }
    }
    sh
}

/// One step of a rail plan: the temporary rails that stand (and no others) when target rail `c` is placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub c: P,
    pub temps: Vec<P>,
}

/// A group of target rails that touch each other, built in `steps` order.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub steps: Vec<Step>,
}

/// The item temporary rails are made of.
pub const TEMP: &str = "rail";

fn n4(p: P) -> [P; 4] {
    let [x, y, z] = p;
    [[x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]]
}

type W = HashMap<P, (String, String)>;

/// The world after the targets `placed` are built (their own shapes; every temporary rail is gone between steps).
fn base_of(tg: &HashMap<P, (String, String)>, placed: &[P]) -> W {
    placed.iter().map(|p| (*p, tg[p].clone())).collect()
}

/// Puts the step's temporary rails in (in every order, all with either look: the bots' order is not fixed), then target `c`: true when
/// in each case some look gives `c` its shape and every placed target keeps its own.
fn try_step(
    tg: &HashMap<P, (String, String)>,
    placed: &[P],
    temps: &[P],
    c: P,
    sims: &mut usize,
) -> bool {
    let base = base_of(tg, placed);
    let right = |m: &W| placed.iter().all(|p| m.get(p) == tg.get(p));
    let mut order: Vec<P> = temps.to_vec();
    let mut perms: Vec<Vec<P>> = Vec::new();
    permute(&mut order, 0, &mut perms);
    if temps.is_empty() {
        perms.push(Vec::new());
    }
    let (tn, ts) = &tg[&c];
    for pm in &perms {
        for look in ["north", "east"] {
            let mut m = base.clone();
            for p in pm {
                *sims += 1;
                place(&mut m, *p, TEMP, look, false);
            }
            if !right(&m) {
                return false;
            }
            let ok = ["north", "east"].iter().any(|h| {
                *sims += 1;
                let mut m2 = m.clone();
                &place(&mut m2, c, tn, h, false) == ts && right(&m2)
            });
            if !ok {
                return false;
            }
        }
    }
    true
}

fn permute(v: &mut Vec<P>, k: usize, out: &mut Vec<Vec<P>>) {
    if v.is_empty() {
        return;
    }
    if k == v.len() {
        out.push(v.clone());
        return;
    }
    for i in k..v.len() {
        v.swap(k, i);
        permute(v, k + 1, out);
        v.swap(k, i);
    }
}

/// The largest set of temporary rails one step may use.
const MAX_TEMPS: usize = 4;

/// The temporary rails that make target `c` come out right on top of `placed` (fewest first), None when no set does. Candidates: the
/// cells beside `c`, and the cells beside a placed neighbour of `c` (a rail that would otherwise bend towards `c` is held by them).
fn temps_for(
    tg: &HashMap<P, (String, String)>,
    placed: &[P],
    c: P,
    free: &dyn Fn(P) -> bool,
    sims: &mut usize,
) -> Option<Vec<P>> {
    let mut cand: Vec<P> = Vec::new();
    let add = |p: P, cand: &mut Vec<P>| {
        if p != c && !placed.contains(&p) && !cand.contains(&p) && (tg.contains_key(&p) || free(p))
        {
            cand.push(p);
        }
    };
    for q in n4(c) {
        add(q, &mut cand);
    }
    for q in n4(c) {
        if placed.contains(&q) {
            for r in n4(q) {
                add(r, &mut cand);
            }
        }
    }
    let n = cand.len().min(12);
    let mut subsets: Vec<Vec<P>> = (0..(1u32 << n))
        .filter(|b| (b.count_ones() as usize) <= MAX_TEMPS)
        .map(|b| {
            (0..n)
                .filter(|i| b & (1 << i) != 0)
                .map(|i| cand[i])
                .collect()
        })
        .collect();
    subsets.sort_by_key(|s: &Vec<P>| s.len());
    subsets
        .into_iter()
        .find(|t| try_step(tg, placed, t, c, sims))
}

/// Depth-first over the order of the targets. The world between steps is fixed by the set of targets placed, so a set that led nowhere
/// once is not tried again (`dead`), and one working set of temporary rails per target is enough.
fn search(
    tg: &HashMap<P, (String, String)>,
    keys: &[P],
    placed: &mut Vec<P>,
    steps: &mut Vec<Step>,
    free: &dyn Fn(P) -> bool,
    dead: &mut HashSet<u64>,
    sims: &mut usize,
) -> bool {
    if placed.len() == keys.len() {
        return true;
    }
    let mask: u64 = keys
        .iter()
        .enumerate()
        .filter(|(_, p)| placed.contains(p))
        .fold(0, |m, (i, _)| m | (1u64 << i));
    if dead.contains(&mask) || *sims > budget() {
        return false;
    }
    for &c in keys {
        if placed.contains(&c) {
            continue;
        }
        let Some(temps) = temps_for(tg, placed, c, free, sims) else {
            continue;
        };
        placed.push(c);
        steps.push(Step { c, temps });
        if search(tg, keys, placed, steps, free, dead, sims) {
            return true;
        }
        placed.pop();
        steps.pop();
        if *sims > budget() {
            return false;
        }
    }
    dead.insert(mask);
    false
}

/// The work the planner may spend on one group (single rail placements simulated).
const SIMS: usize = 3_000_000;

thread_local! {
    static BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(SIMS) };
}

fn budget() -> usize {
    BUDGET.with(|b| b.get())
}

/// `plan` with another work budget per group (the static order planner of build/sequence: thousands of groups, a small budget each).
pub fn plan_budget(
    rails: &[(P, String, String)],
    free: &dyn Fn(P) -> bool,
    sims: usize,
) -> Vec<Group> {
    let old = BUDGET.with(|b| b.replace(sims));
    let out = plan(rails, free);
    BUDGET.with(|b| b.set(old));
    out
}

/// The plan for a blueprint's rails: `rails` (cell, name, shape), `free(cell)`: a temporary rail may stand there (a cell the blueprint
/// leaves empty or fills later, with a floor under it). Rails are grouped by touch (horizontal neighbours, one up or down); a group whose
/// rails come out right in any order without temporary rails, or that no plan is found for, gets no plan (None in its place is dropped).
pub fn plan(rails: &[(P, String, String)], free: &dyn Fn(P) -> bool) -> Vec<Group> {
    let all: HashMap<P, (String, String)> = rails
        .iter()
        .map(|(p, n, s)| (*p, (n.clone(), s.clone())))
        .collect();
    let mut seen: HashSet<P> = HashSet::new();
    let mut keys: Vec<P> = all.keys().copied().collect();
    keys.sort();
    let mut out = Vec::new();
    for k in keys {
        if seen.contains(&k) {
            continue;
        }
        let mut comp = vec![k];
        seen.insert(k);
        let mut i = 0;
        while i < comp.len() {
            let p = comp[i];
            i += 1;
            // two cells apart count too: a temporary rail between them touches both
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    if dx.abs() + dz.abs() > 2 {
                        continue;
                    }
                    for dy in -1..=1 {
                        let r = [p[0] + dx, p[1] + dy, p[2] + dz];
                        if all.contains_key(&r) && seen.insert(r) {
                            comp.push(r);
                        }
                    }
                }
            }
        }
        let tg: HashMap<P, (String, String)> = comp.iter().map(|p| (*p, all[p].clone())).collect();
        if comp.len() > 64 {
            continue;
        }
        comp.sort();
        let mut placed = Vec::new();
        let mut steps = Vec::new();
        let (mut dead, mut sims) = (HashSet::new(), 0usize);
        if search(
            &tg,
            &comp,
            &mut placed,
            &mut steps,
            free,
            &mut dead,
            &mut sims,
        ) {
            if steps.iter().all(|s| s.temps.is_empty()) && tg.len() == 1 {
                continue;
            }
            out.push(Group { steps });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w() -> W {
        HashMap::new()
    }

    #[test]
    fn a_lone_rail_follows_the_look() {
        let mut m = w();
        assert_eq!(place(&mut m, [0, 0, 0], "rail", "east", false), "east_west");
        let mut m = w();
        assert_eq!(
            place(&mut m, [0, 0, 0], "rail", "south", false),
            "north_south"
        );
    }

    #[test]
    fn a_corner_bends_and_bends_its_neighbour() {
        let mut m = w();
        place(&mut m, [0, 0, 1], "rail", "north", false);
        place(&mut m, [1, 0, 0], "rail", "north", false);
        assert_eq!(
            place(&mut m, [0, 0, 0], "rail", "north", false),
            "south_east"
        );
        assert_eq!(m[&[1, 0, 0]].1, "east_west");
        assert_eq!(m[&[0, 0, 1]].1, "north_south");
    }

    #[test]
    fn unpowered_three_way_prefers_south_east() {
        let mut m = w();
        for p in [[0, 0, -1], [0, 0, 1], [1, 0, 0]] {
            m.insert(p, ("rail".into(), "north_south".into()));
        }
        // the north and south rails point at the cell, the east one does not (its links are soft: no rails there)
        assert_eq!(
            place(&mut m, [0, 0, 0], "rail", "north", false),
            "south_east"
        );
        let mut m2 = w();
        for p in [[0, 0, -1], [0, 0, 1], [1, 0, 0]] {
            m2.insert(p, ("rail".into(), "north_south".into()));
        }
        assert_eq!(
            place(&mut m2, [0, 0, 0], "rail", "north", true),
            "north_east"
        );
    }

    #[test]
    fn three_south_east_rails_in_a_column_get_a_plan() {
        let rails: Vec<(P, String, String)> = (4..=6)
            .map(|z| ([3, 1, z], "rail".to_string(), "south_east".to_string()))
            .collect();
        let free = |p: P| p[1] == 1 && (0..16).contains(&p[0]) && (0..16).contains(&p[2]);
        let g = plan(&rails, &free);
        assert_eq!(g.len(), 1);
        replay(&rails, &g);
    }

    #[test]
    fn a_loop_of_two_columns_gets_a_plan_on_its_own_cells() {
        let mut rails: Vec<(P, String, String)> = Vec::new();
        rails.push(([7, 1, 8], "rail".into(), "south_east".into()));
        rails.push(([8, 1, 8], "rail".into(), "south_west".into()));
        for z in 9..=11 {
            rails.push(([7, 1, z], "powered_rail".into(), "north_south".into()));
            rails.push(([8, 1, z], "powered_rail".into(), "north_south".into()));
        }
        rails.push(([7, 1, 12], "rail".into(), "north_east".into()));
        rails.push(([8, 1, 12], "rail".into(), "north_west".into()));
        let g = plan(&rails, &|_| false);
        assert_eq!(g.len(), 1);
        replay(&rails, &g);
    }

    /// Replays a plan as the job runs it: per step the last step's temporary rails go, this step's go in (forwards and backwards, both
    /// looks), then the target with whichever look gives its shape; at the end every target has its shape and no temporary rail is left.
    fn replay(rails: &[(P, String, String)], groups: &[Group]) {
        let tg: HashMap<P, (String, String)> = rails
            .iter()
            .map(|(p, n, s)| (*p, (n.clone(), s.clone())))
            .collect();
        for rev in [false, true] {
            for look in ["north", "east"] {
                let mut m = w();
                for g in groups {
                    let mut done: Vec<P> = Vec::new();
                    for s in &g.steps {
                        m.retain(|p, _| {
                            !g.steps.iter().any(|q| q.temps.contains(p)) || done.contains(p)
                        });
                        let mut ts = s.temps.clone();
                        if rev {
                            ts.reverse();
                        }
                        for t in &ts {
                            place(&mut m, *t, TEMP, look, false);
                        }
                        let (n, want) = &tg[&s.c];
                        let ok = ["north", "east"].iter().any(|h| {
                            let mut m2 = m.clone();
                            let got = place(&mut m2, s.c, n, h, false);
                            if &got == want {
                                m = m2;
                                true
                            } else {
                                false
                            }
                        });
                        assert!(ok, "step {:?}: no look gives {want}", s.c);
                        done.push(s.c);
                        for d in &done {
                            assert_eq!(m[d], tg[d], "{d:?} bent at step {:?}", s.c);
                        }
                    }
                    m.retain(|p, _| tg.contains_key(p));
                }
            }
        }
    }

    fn ci_rails() -> Vec<(P, String, String)> {
        let mut r: Vec<(P, String, String)> = Vec::new();
        let mut add =
            |x: i32, z: i32, n: &str, s: &str| r.push(([x, 1, z], n.to_string(), s.to_string()));
        for z in 4..=6 {
            add(3, z, "rail", "south_east");
        }
        add(7, 4, "rail", "south_west");
        add(7, 5, "rail", "south_east");
        add(7, 6, "rail", "south_west");
        add(7, 8, "rail", "south_east");
        add(8, 8, "rail", "south_west");
        add(7, 12, "rail", "north_east");
        add(8, 12, "rail", "north_west");
        for z in 8..=12 {
            add(3, z, "rail", "north_south");
            add(5, z, "powered_rail", "north_south");
        }
        for z in 9..=11 {
            add(7, z, "powered_rail", "north_south");
            add(8, z, "powered_rail", "north_south");
        }
        r
    }

    #[test]
    fn the_ci_sample_s_ground_rails_get_an_exact_plan() {
        let rails = ci_rails();
        // the CI sample's layer y1 around the rails: what stands there (the oak sign at 8,5 may make way for a temporary rail)
        let taken: Vec<[i32; 2]> = vec![
            [1, 2],
            [5, 2],
            [10, 2],
            [1, 3],
            [7, 3],
            [5, 4],
            [10, 4],
            [1, 5],
            [5, 5],
            [5, 6],
            [8, 6],
            [10, 6],
            [1, 7],
            [8, 7],
            [9, 7],
            [10, 7],
            [1, 8],
            [10, 8],
            [10, 9],
            [11, 9],
            [1, 10],
            [10, 10],
            [1, 11],
            [10, 11],
            [10, 12],
            [10, 13],
        ];
        let free = |p: P| {
            p[1] == 1
                && (0..16).contains(&p[0])
                && (0..16).contains(&p[2])
                && !taken.contains(&[p[0], p[2]])
        };
        let t0 = std::time::Instant::now();
        let g = plan(&rails, &free);
        for (i, gr) in g.iter().enumerate() {
            eprintln!("group {i}: {} steps", gr.steps.len());
            for s in &gr.steps {
                eprintln!("  {:?} temps {:?}", s.c, s.temps);
            }
        }
        eprintln!("planned in {:?}", t0.elapsed());
        let covered: usize = g.iter().map(|gr| gr.steps.len()).sum();
        assert_eq!(covered, rails.len(), "every rail is in a plan");
        replay(&rails, &g);
    }
}
