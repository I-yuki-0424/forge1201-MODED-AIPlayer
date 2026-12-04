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

/// Puts the step's temporary rails in (in every order: the outcome on the placed targets must not depend on it), places target `c` with
/// look `h`; Some(world) when every placed target and `c` end with their shapes.
fn try_step(
    w: &W,
    tg: &HashMap<P, (String, String)>,
    placed: &[P],
    temps: &[P],
    c: P,
    h: &str,
) -> Option<W> {
    let mut base = w.clone();
    base.retain(|p, _| placed.contains(p) || temps.contains(p));
    let right = |m: &W| {
        placed
            .iter()
            .all(|p| m.get(p).is_some_and(|v| tg.get(p).is_some_and(|t| t == v)))
    };
    let mut out: Option<W> = None;
    let mut order: Vec<P> = temps
        .iter()
        .copied()
        .filter(|p| !base.contains_key(p))
        .collect();
    let n = order.len();
    // every permutation (at most 4! = 24)
    let mut perms: Vec<Vec<P>> = Vec::new();
    permute(&mut order, 0, &mut perms);
    if n == 0 {
        perms.push(Vec::new());
    }
    for (pm, look) in perms.iter().flat_map(|pm| [(pm, "north"), (pm, "east")]) {
        let mut m = base.clone();
        for p in pm {
            place(&mut m, *p, TEMP, look, false);
        }
        if !right(&m) {
            return None;
        }
        let (tn, ts) = &tg[&c];
        let got = place(&mut m, c, tn, h, false);
        if &got != ts || !right(&m) {
            return None;
        }
        if out.is_none() {
            out = Some(m);
        }
    }
    out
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

fn search(
    w: &W,
    tg: &HashMap<P, (String, String)>,
    placed: &mut Vec<P>,
    steps: &mut Vec<Step>,
    free: &dyn Fn(P) -> bool,
    budget: &mut usize,
) -> bool {
    if placed.len() == tg.len() {
        return true;
    }
    let mut todo: Vec<P> = tg.keys().copied().filter(|p| !placed.contains(p)).collect();
    todo.sort();
    for c in todo {
        let cand: Vec<P> = n4(c)
            .into_iter()
            .filter(|p| !placed.contains(p) && (tg.contains_key(p) || free(*p)))
            .collect();
        let mut subsets: Vec<Vec<P>> = (0..(1u32 << cand.len()))
            .map(|b| {
                cand.iter()
                    .enumerate()
                    .filter(|(i, _)| b & (1 << i) != 0)
                    .map(|(_, p)| *p)
                    .collect()
            })
            .collect();
        subsets.sort_by_key(|s: &Vec<P>| s.len());
        for temps in subsets {
            for h in ["north", "east"] {
                if *budget == 0 {
                    return false;
                }
                *budget -= 1;
                let Some(m) = try_step(w, tg, placed, &temps, c, h) else {
                    continue;
                };
                let (np, ns) = (placed.len(), steps.len());
                placed.push(c);
                steps.push(Step {
                    c,
                    temps: temps.clone(),
                });
                // a temporary rail on a target cell that came out with the target's shape stays: that rail is done
                for p in &temps {
                    if tg.get(p).is_some_and(|t| m.get(p) == Some(t)) {
                        placed.push(*p);
                        steps.push(Step {
                            c: *p,
                            temps: Vec::new(),
                        });
                    }
                }
                if search(&m, tg, placed, steps, free, budget) {
                    return true;
                }
                placed.truncate(np);
                steps.truncate(ns);
            }
        }
    }
    false
}

/// The plan for a blueprint's rails: `rails` (cell, name, shape), `free(cell)`: a temporary rail may stand there (a cell the blueprint
/// leaves empty or fills later, with a floor under it). Rails are grouped by touch (horizontal neighbours, one up or down); a group whose
/// rails come out right in any order without temporary rails, or that no plan is found for, gets no plan (None in its place is dropped).
pub fn plan(rails: &[(P, String, String)], free: &dyn Fn(P) -> bool) -> Vec<Group> {
    let all: HashMap<P, (String, String)> = rails
        .iter()
        .map(|(p, n, s)| (*p, (n.clone(), s.clone())))
        .collect();
    // rails that touch (RailState reads a neighbour one up or down too) are one group
    let touch = |p: P| -> Vec<P> {
        let mut v = Vec::new();
        for q in n4(p) {
            for dy in -1..=1 {
                v.push([q[0], q[1] + dy, q[2]]);
            }
        }
        v.push([p[0], p[1] + 1, p[2]]);
        v.push([p[0], p[1] - 1, p[2]]);
        v
    };
    let mut seen: HashSet<P> = HashSet::new();
    let mut keys: Vec<P> = all.keys().copied().collect();
    keys.sort();
    let mut groups: Vec<Vec<P>> = Vec::new();
    for k in keys {
        if !seen.insert(k) {
            continue;
        }
        let mut comp = vec![k];
        let mut i = 0;
        while i < comp.len() {
            let p = comp[i];
            i += 1;
            for r in touch(p) {
                if all.contains_key(&r) && seen.insert(r) {
                    comp.push(r);
                }
            }
        }
        comp.sort();
        groups.push(comp);
    }
    // each group on its own, its temporary rails touching no rail of another group (so groups are built side by side); a group with no
    // plan that way takes in the groups within two cells and tries again
    let try_plan = |comp: &[P]| -> Option<Vec<Step>> {
        let mine: HashSet<P> = comp.iter().copied().collect();
        let alone = |p: P| {
            free(p)
                && !(all.contains_key(&p) && !mine.contains(&p))
                && touch(p)
                    .iter()
                    .all(|q| !all.contains_key(q) || mine.contains(q))
        };
        let tg: HashMap<P, (String, String)> = comp.iter().map(|p| (*p, all[p].clone())).collect();
        let (mut placed, mut steps) = (Vec::new(), Vec::new());
        let mut budget = 100_000usize;
        search(
            &HashMap::new(),
            &tg,
            &mut placed,
            &mut steps,
            &alone,
            &mut budget,
        )
        .then_some(steps)
    };
    let near =
        |a: &P, b: &P| (a[0] - b[0]).abs() + (a[2] - b[2]).abs() <= 2 && (a[1] - b[1]).abs() <= 1;
    let mut plans: Vec<Option<Vec<Step>>> = groups.iter().map(|g| try_plan(g)).collect();
    while let Some(i) = plans.iter().position(|p| p.is_none()) {
        let comp = groups[i].clone();
        let with: Vec<usize> = (0..groups.len())
            .filter(|&j| j != i && groups[j].iter().any(|q| comp.iter().any(|p| near(p, q))))
            .collect();
        if with.is_empty() {
            // no plan and nothing to join: left to the normal order
            plans[i] = Some(Vec::new());
            continue;
        }
        let mut merged = comp;
        for &j in &with {
            merged.extend(groups[j].iter().copied());
        }
        merged.sort();
        let mut keep: Vec<Vec<P>> = Vec::new();
        for (j, g) in groups.drain(..).enumerate() {
            if j != i && !with.contains(&j) {
                keep.push(g);
            }
        }
        keep.push(merged);
        groups = keep;
        plans = groups.iter().map(|g| try_plan(g)).collect();
    }
    // a group that needs no temporary rail is left to the normal order (the click model keeps each rail's own shape)
    plans
        .into_iter()
        .flatten()
        .filter(|steps| steps.iter().any(|s| !s.temps.is_empty()))
        .map(|steps| Group { steps })
        .collect()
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

    /// Plays a plan as the survey does (the first rail not right is the step; only the done rails and the step's temporary rails stand;
    /// temporary rails go in in the given order), then removes every temporary rail; every target must be right.
    fn replay(rails: &[(P, String, String)], g: &[Group], rev: bool) {
        let tg: HashMap<P, (String, String)> = rails
            .iter()
            .map(|(p, n, s)| (*p, (n.clone(), s.clone())))
            .collect();
        let mut m = w();
        let mut finished: Vec<P> = Vec::new();
        for gr in g {
            let mut done: Vec<P> = Vec::new();
            for s in &gr.steps {
                if m.get(&s.c) == tg.get(&s.c) {
                    done.push(s.c);
                    continue;
                }
                m.retain(|p, _| {
                    done.contains(p)
                        || finished.contains(p)
                        || s.temps.contains(p)
                        || !tg.contains_key(p) && !gr.steps.iter().any(|q| q.temps.contains(p))
                });
                let mut ts = s.temps.clone();
                if rev {
                    ts.reverse();
                }
                for t in &ts {
                    if !m.contains_key(t) {
                        place(&mut m, *t, TEMP, if rev { "east" } else { "north" }, false);
                    }
                }
                place(&mut m, s.c, &tg[&s.c].0, "north", false);
                done.push(s.c);
            }
            finished.extend(done.iter().copied());
            m.retain(|p, _| tg.contains_key(p) && finished.contains(p));
        }
        // the rails of no group: in any order (here: sorted), each with the look that gives its own shape
        let mut rest: Vec<&P> = tg
            .keys()
            .filter(|p| !g.iter().any(|gr| gr.steps.iter().any(|s| s.c == **p)))
            .collect();
        rest.sort();
        for p in rest {
            let (n, sh) = &tg[p];
            let h = if sh == "east_west" { "east" } else { "north" };
            place(&mut m, *p, n, h, false);
        }
        for (p, v) in &tg {
            assert_eq!(m.get(p), Some(v), "{p:?}");
        }
    }

    #[test]
    fn the_ci_build_ground_rails_get_a_plan() {
        let rails: Vec<(P, String, String)> = [
            ([3, 1, 4], "rail", "south_east"),
            ([7, 1, 4], "rail", "south_west"),
            ([3, 1, 5], "rail", "south_east"),
            ([7, 1, 5], "rail", "south_east"),
            ([3, 1, 6], "rail", "south_east"),
            ([7, 1, 6], "rail", "south_west"),
            ([3, 1, 8], "rail", "north_south"),
            ([5, 1, 8], "powered_rail", "north_south"),
            ([7, 1, 8], "rail", "south_east"),
            ([8, 1, 8], "rail", "south_west"),
            ([3, 1, 9], "rail", "north_south"),
            ([5, 1, 9], "powered_rail", "north_south"),
            ([7, 1, 9], "powered_rail", "north_south"),
            ([8, 1, 9], "powered_rail", "north_south"),
            ([3, 1, 10], "rail", "north_south"),
            ([5, 1, 10], "powered_rail", "north_south"),
            ([7, 1, 10], "powered_rail", "north_south"),
            ([8, 1, 10], "powered_rail", "north_south"),
            ([3, 1, 11], "rail", "north_south"),
            ([5, 1, 11], "powered_rail", "north_south"),
            ([7, 1, 11], "powered_rail", "north_south"),
            ([8, 1, 11], "powered_rail", "north_south"),
            ([3, 1, 12], "rail", "north_south"),
            ([5, 1, 12], "powered_rail", "north_south"),
            ([7, 1, 12], "rail", "north_east"),
            ([8, 1, 12], "rail", "north_west"),
        ]
        .iter()
        .map(|(p, n, s)| (*p, n.to_string(), s.to_string()))
        .collect();
        let used: HashSet<(i32, i32)> = [
            [1, 0],
            [2, 0],
            [4, 0],
            [6, 0],
            [10, 0],
            [1, 1],
            [2, 1],
            [14, 1],
            [1, 2],
            [5, 2],
            [10, 2],
            [1, 3],
            [7, 3],
            [14, 3],
            [3, 4],
            [5, 4],
            [7, 4],
            [10, 4],
            [1, 5],
            [3, 5],
            [5, 5],
            [7, 5],
            [14, 5],
            [3, 6],
            [5, 6],
            [7, 6],
            [8, 6],
            [10, 6],
            [1, 7],
            [8, 7],
            [9, 7],
            [10, 7],
            [14, 7],
            [1, 8],
            [3, 8],
            [5, 8],
            [7, 8],
            [8, 8],
            [10, 8],
            [3, 9],
            [5, 9],
            [7, 9],
            [8, 9],
            [10, 9],
            [11, 9],
            [12, 9],
            [13, 9],
            [14, 9],
            [1, 10],
            [3, 10],
            [5, 10],
            [7, 10],
            [8, 10],
            [10, 10],
            [14, 10],
            [1, 11],
            [3, 11],
            [5, 11],
            [7, 11],
            [8, 11],
            [10, 11],
            [14, 11],
            [3, 12],
            [5, 12],
            [7, 12],
            [8, 12],
            [10, 12],
            [14, 12],
            [10, 13],
            [14, 13],
            [1, 14],
            [5, 14],
            [7, 14],
            [9, 14],
            [10, 14],
            [11, 14],
            [12, 14],
            [13, 14],
            [14, 14],
        ]
        .iter()
        .map(|a| (a[0], a[1]))
        .collect();
        // the sign at 8,1,5 may make way for a temporary rail
        let free = |p: P| {
            p[1] == 1
                && (0..16).contains(&p[0])
                && (0..16).contains(&p[2])
                && (!used.contains(&(p[0], p[2])) || (p[0], p[2]) == (8, 5))
        };
        let g = plan(&rails, &free);
        for gr in &g {
            eprintln!(
                "group {:?}",
                gr.steps
                    .iter()
                    .map(|s| (s.c, s.temps.clone()))
                    .collect::<Vec<_>>()
            );
        }
        assert!(g.len() >= 2, "{g:?}");
        replay(&rails, &g, false);
        replay(&rails, &g, true);
    }

    #[test]
    fn three_south_east_rails_in_a_column_get_a_plan() {
        let rails: Vec<(P, String, String)> = (4..=6)
            .map(|z| ([3, 1, z], "rail".to_string(), "south_east".to_string()))
            .collect();
        let free = |p: P| p[1] == 1 && (0..16).contains(&p[0]) && (0..16).contains(&p[2]);
        let g = plan(&rails, &free);
        assert_eq!(g.len(), 1);
        replay(&rails, &g, false);
        replay(&rails, &g, true);
    }

    #[test]
    fn a_loop_of_two_columns_gets_a_plan_without_free_cells() {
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
        assert_eq!(g[0].steps.len(), 10);
        assert!(g[0].steps.iter().any(|s| !s.temps.is_empty()));
        replay(&rails, &g, false);
    }
}
