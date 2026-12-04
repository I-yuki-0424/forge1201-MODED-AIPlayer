//! Port of src/build/survey.js (docs/proposed/bot-rust/build-crews.md): the difference between the box and its target, read from a bot's view
//! of the world, as work: what has to be sealed (a fluid outside the box next to it), filled (a fluid inside that must go), cleared (a block
//! that must go), placed, clicked (a note, a delay: the block is right, a click-set property is not), poured or lit. Pure apart from the reads.
//!
//! Runtime difference (not of the function): the JS survey yields to the event loop every 8 000 cells of its first pass, so a world change
//! can land between two slices of that pass; this one reads a [`Seen`] synchronously (the caller decides what view it hands in).

use super::pistons as P;
use super::state::{self as S, St};
use super::target::Target;
use super::task::{key, Fix, Kind, Seen, Task};
use crate::work::js;
use std::collections::{HashMap, HashSet};

/// `CLICKS`: the period of the click-set counters (`note`, `delay`).
pub const CLICKS_NOTE: f64 = 25.0;
pub const CLICKS_DELAY: f64 = 4.0;

/// `REPLACEABLE`: blocks a placement replaces by itself (vanilla canBeReplaced), apart from fluids.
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

/// `WATERY`: a plant that holds water (breaking it leaves a source): treated as water.
pub fn watery(n: &str) -> bool {
    matches!(
        n,
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column"
    )
}

/// `FLUID(s)`: water, lava or a bubble column (its waterlogged clause is `&& false` in JS: never true).
pub fn fluid(s: Option<&St>) -> bool {
    s.is_some_and(|s| s.name == "water" || s.name == "lava" || s.name == "bubble_column")
}

fn iron(n: &str) -> bool {
    n.starts_with("iron_")
}
fn openable(n: &str) -> bool {
    // /(_trapdoor|_door|_fence_gate)$/
    n.ends_with("_trapdoor") || n.ends_with("_door") || n.ends_with("_fence_gate")
}

/// `clicksFor(want, have)`: how many clicks turn `have` into `want` when the block is the same and only properties that a click sets
/// differ; None when a click cannot do it (or no click is needed).
pub fn clicks_for(want: &St, have: &St) -> Option<Fix> {
    let n = S::bare(&want.name);
    if n != S::bare(&have.name) {
        return None;
    }
    let wp = S::decided_props(n, &want.props);
    let hp = &have.props;
    let mut clicks = 0.0f64;
    let mut look: Option<Option<String>> = None;
    for (k, v) in &wp {
        let h = match js::get(hp, k) {
            None => continue,
            Some(h) if h == v => continue,
            Some(h) => h,
        };
        if k == "note" {
            clicks += (js::number(v) - js::number(h) + 25.0) % 25.0;
        } else if k == "delay" {
            clicks += (js::number(v) - js::number(h) + 4.0) % 4.0;
        } else if k == "mode" && n == "comparator" {
            clicks += 1.0;
        } else if k == "open" && !iron(n) && openable(n) {
            clicks += 1.0;
            if n.ends_with("_fence_gate") {
                look = Some(js::get(&wp, "facing").map(str::to_string));
            }
        } else if (k == "powered" && n == "lever") || (k == "inverted" && n == "daylight_detector")
        {
            clicks += 1.0;
        } else {
            return None;
        }
    }
    // `clicks ? {...} : null`: 0 and NaN are falsy
    if clicks == 0.0 || clicks.is_nan() {
        return None;
    }
    Some(Fix {
        clicks,
        look_h: look,
    })
}

/// What `survey` returns.
#[derive(Clone, Debug, PartialEq)]
pub struct Survey {
    pub tasks: Vec<Task>,
    pub unknown: usize,
    pub right: usize,
    pub dynamic: usize,
    /// per cell of the box: the state the bot sees (None: not loaded)
    pub have: Vec<Option<St>>,
    /// pistons the world holds in the other phase (built as that phase leaves the cells in front)
    pub phased: usize,
    /// fluids where the blueprint has one (`kind: fill`): kept only when no block is left to place (job.js)
    pub kept: Vec<Task>,
}

/// A cell's wanted state for this survey (`over`): the piston's other phase, or `MOVING` (a cell in motion: neither right nor work).
enum Over {
    Moving,
    State(St),
}

const MOVING_NAME: &str = "moving_piston";

/// The rail plan (rails.rs) as this survey's wanted states: per group, the first step whose rail is not right yet; its temporary rails
/// are wanted (a rail of any shape), the later steps' rails not yet (air, unless a temporary one stands there), and the step's own rail
/// only once its temporary rails stand and no other rail is near (otherwise its shape would come out wrong).
fn rail_steps(t: &Target, have: &[Option<St>], over: &mut HashMap<usize, Over>) {
    let rail_at = |p: [i32; 3]| -> Option<bool> {
        if !t.inside(p[0], p[1], p[2]) {
            return Some(false);
        }
        have[t.idx(p[0], p[1], p[2])]
            .as_ref()
            .map(|h| super::rails::is_rail(S::bare(&h.name)))
    };
    for g in t.rail_groups() {
        let right = |p: [i32; 3]| -> bool {
            match &have[t.idx(p[0], p[1], p[2])] {
                Some(h) => S::matches(t.state_of(t.idx(p[0], p[1], p[2])), h),
                None => false,
            }
        };
        let Some(j) = g.steps.iter().position(|s| !right(s.c)) else {
            continue;
        };
        let st = &g.steps[j];
        let temp = St::new(super::rails::TEMP, Vec::new());
        for p in &st.temps {
            if t.inside(p[0], p[1], p[2]) {
                over.insert(t.idx(p[0], p[1], p[2]), Over::State(temp.clone()));
            }
        }
        for later in &g.steps[j + 1..] {
            if !st.temps.contains(&later.c) {
                over.insert(
                    t.idx(later.c[0], later.c[1], later.c[2]),
                    Over::State(St::new("air", Vec::new())),
                );
            }
        }
        let done: Vec<[i32; 3]> = g.steps[..j].iter().map(|s| s.c).collect();
        let near = |p: [i32; 3]| {
            let [x, y, z] = p;
            [[x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]]
        };
        let mut why: Vec<String> = Vec::new();
        let mut ready = true;
        for p in &st.temps {
            if rail_at(*p) != Some(true) {
                ready = false;
                why.push(format!("temp {p:?} {:?}", rail_at(*p)));
            }
        }
        let mut cells: Vec<[i32; 3]> = vec![st.c];
        for s in &g.steps {
            cells.push(s.c);
            cells.extend(s.temps.iter().copied());
        }
        let mut region: Vec<[i32; 3]> = Vec::new();
        for c in &cells {
            region.push(*c);
            region.extend(near(*c));
        }
        for p in region {
            if p == st.c || done.contains(&p) || st.temps.contains(&p) {
                continue;
            }
            for dy in -1..=1 {
                let q = [p[0], p[1] + dy, p[2]];
                if rail_at(q) != Some(false)
                    && !done.contains(&q)
                    && !st.temps.contains(&q)
                    && q != st.c
                {
                    ready = false;
                    why.push(format!("rail {q:?} {:?}", rail_at(q)));
                }
            }
        }
        {
            use std::sync::Mutex;
            static LAST: Mutex<Vec<String>> = Mutex::new(Vec::new());
            let m = format!(
                "rail step {j}/{} at {:?} temps {:?}: {}",
                g.steps.len(),
                st.c,
                st.temps,
                if ready {
                    "ready".to_string()
                } else {
                    why.join(", ")
                }
            );
            if let Ok(mut l) = LAST.lock() {
                if !l.contains(&m) {
                    eprintln!("[rails] {m}");
                    if l.len() > 64 {
                        l.clear();
                    }
                    l.push(m);
                }
            }
        }
        if !ready {
            over.insert(
                t.idx(st.c[0], st.c[1], st.c[2]),
                Over::State(St::new("air", Vec::new())),
            );
        }
    }
}

/// `survey(target, bot, {lit})`: `lit` holds the portals (indexes into `Target::portals`) an ignite task was already made for; the caller
/// keeps it across surveys as JS does with its Set. Err where JS throws (a piston whose facing is no direction, a recipe error).
pub fn survey(t: &Target, view: &mut dyn Seen, lit: &mut HashSet<usize>) -> Result<Survey, String> {
    let b = (t.bx, t.size);
    let mut tasks = Vec::new();
    let (mut unknown, mut right, mut dynamic) = (0usize, 0usize, 0usize);
    let mut fluid_at = Vec::with_capacity(t.n);
    let mut have: Vec<Option<St>> = Vec::with_capacity(t.n);
    for i in 0..t.n {
        let c = t.cell(i);
        let h = view.seen(c[0], c[1], c[2]);
        if h.is_none() {
            unknown += 1;
        }
        fluid_at.push(
            h.as_ref()
                .is_some_and(|h| h.name == "water" || h.name == "lava" || watery(&h.name)),
        );
        have.push(h);
    }
    let mut portal_cells: HashMap<usize, usize> = HashMap::new();
    for (pi, p) in t.portals.iter().enumerate() {
        for &i in &p.cells {
            portal_cells.insert(i, pi);
        }
    }
    let mut over: HashMap<usize, Over> = HashMap::new();
    let mut kept = Vec::new();
    let mut phased = 0usize;
    let hv = |have: &[Option<St>], x: i32, y: i32, z: i32| -> Option<St> {
        if t.inside(x, y, z) {
            have[t.idx(x, y, z)].clone()
        } else {
            None
        }
    };
    // the row in front of a piston as the world holds it is the blueprint's row moved by the machine: a cell holds a block of that row
    // that the blueprint does not put there
    let moved_row = |have: &[Option<St>], cells: &[[i32; 3]]| -> bool {
        let mut row: HashSet<&str> = HashSet::new();
        for c in cells {
            if let Some(b) = t.at(c[0], c[1], c[2]) {
                let n = S::bare(&b.name);
                if !S::is_air(n) && n != "piston_head" {
                    row.insert(n);
                }
            }
        }
        cells.iter().any(|c| {
            if !t.inside(c[0], c[1], c[2]) {
                return false;
            }
            let Some(w) = &have[t.idx(c[0], c[1], c[2])] else {
                return false;
            };
            let b = t.at(c[0], c[1], c[2]);
            let n = S::bare(&w.name);
            !S::is_air(n)
                && n != "piston_head"
                && n != MOVING_NAME
                && !b.is_some_and(|b| S::bare(&b.name) == n)
                && row.contains(n)
        })
    };
    for p in &t.pistons {
        let Some(h) = &have[p.i] else { continue };
        if S::bare(&h.name) != S::bare(&t.state_of(p.i).name) {
            continue;
        }
        // in the blueprint's own phase too: a block of the row standing one cell on is the machine's, not a missing block to place again
        if (h.prop("extended") == Some("true")) == p.extended {
            let f =
                p.f.ok_or("Cannot read properties of undefined (reading '0')")?;
            let line: Vec<[i32; 3]> = (1..=3)
                .map(|k| [p.at[0] + f[0] * k, p.at[1] + f[1] * k, p.at[2] + f[2] * k])
                .collect();
            if moved_row(&have, &line) {
                for c in &line {
                    if t.inside(c[0], c[1], c[2]) {
                        over.insert(t.idx(c[0], c[1], c[2]), Over::Moving);
                    }
                }
            }
            continue;
        }
        let Some(cells) = P::other_phase(t, p)? else {
            continue;
        };
        let pos: Vec<[i32; 3]> = cells.iter().map(|c| [c.x, c.y, c.z]).collect();
        // a cell in motion leaves the piston's cells alone this survey
        if cells
            .iter()
            .any(|c| hv(&have, c.x, c.y, c.z).is_some_and(|w| S::bare(&w.name) == MOVING_NAME))
        {
            for c in &cells {
                if t.inside(c.x, c.y, c.z) {
                    over.insert(t.idx(c.x, c.y, c.z), Over::Moving);
                }
            }
            continue;
        }
        // a cell contradicts the other phase when it holds a block that phase does not put there (a missing block: no contradiction)
        let fits = cells.iter().all(|c| {
            let Some(w) = hv(&have, c.x, c.y, c.z) else {
                return true;
            };
            let n = S::bare(&w.name);
            if S::is_air(n) {
                return true;
            }
            let Some(cs) = &c.state else { return false };
            if S::bare(&cs.name) == "piston_head" {
                return n == "piston_head";
            }
            S::matches(cs, &w)
        });
        if !fits {
            if moved_row(&have, &pos) {
                for c in &cells {
                    if t.inside(c.x, c.y, c.z) {
                        over.insert(t.idx(c.x, c.y, c.z), Over::Moving);
                    }
                }
            }
            continue;
        }
        phased += 1;
        for c in &cells {
            if t.inside(c.x, c.y, c.z) {
                let st = c
                    .state
                    .clone()
                    .unwrap_or_else(|| St::new("air", Vec::new()));
                over.insert(t.idx(c.x, c.y, c.z), Over::State(st));
            }
        }
    }
    rail_steps(t, &have, &mut over);
    let air = St::new("air", Vec::new());
    for (i, hcell) in have.iter().enumerate() {
        let Some(h) = hcell else { continue };
        let c = t.cell(i);
        let (want, own, moving): (&St, bool, bool) = match over.get(&i) {
            Some(Over::Moving) => (&air, true, true),
            Some(Over::State(s)) => (s, true, false),
            None => (t.state_of(i), false, false),
        };
        let wn = if moving {
            MOVING_NAME
        } else {
            S::bare(&want.name)
        };
        if fluid_at[i] && S::is_fluid(wn) && wn == h.name {
            kept.push(Task::at(Kind::Fill, i as i64, c));
        }
        if moving {
            dynamic += 1;
            continue;
        }
        if S::matches(want, h) {
            right += 1;
            continue;
        }
        if S::dynamic_pair(want, h) {
            dynamic += 1;
            continue;
        }
        let base = |kind: Kind| {
            let mut tk = Task::at(kind, i as i64, c);
            if own {
                tk.want = Some(want.clone());
            }
            tk
        };
        let recipe = || t.recipe_of(i, own.then_some((want, c)));
        if let Some(&pi) = portal_cells.get(&i) {
            if S::is_air(&h.name) || h.name == "fire" {
                if lit.insert(pi) {
                    let l = t.portals[pi].light;
                    let mut tk = base(Kind::Ignite);
                    tk.k = format!("portal@{},{},{}", l[0], l[1], l[2]);
                    tk.x = l[0];
                    tk.y = l[1];
                    tk.z = l[2];
                    tk.portal = Some(pi);
                    tasks.push(tk);
                }
                continue;
            }
            tasks.push(base(if fluid_at[i] { Kind::Fill } else { Kind::Clear }));
            continue;
        }
        if fluid_at[i] && !(S::is_fluid(wn) && wn == h.name) {
            // a fluid where something else belongs: into a block that holds no water the block itself goes straight in; otherwise the
            // fluid is filled first
            let r = recipe()?;
            if r.is_some_and(|r| r.op == super::rules::Op::Place)
                && js::get(&want.props, "waterlogged").is_none()
                && h.name != "bubble_column"
                && !watery(&h.name)
            {
                tasks.push(base(Kind::Place));
            } else {
                tasks.push(base(Kind::Fill));
            }
            continue;
        }
        if S::is_air(wn) {
            tasks.push(base(Kind::Clear));
            continue;
        }
        let Some(r) = recipe()? else {
            // nothing to place here (a piston's head): only make room
            if !S::is_air(&h.name) && !replaceable(&h.name) {
                tasks.push(base(Kind::Clear));
            }
            continue;
        };
        if let Some(fx) = clicks_for(want, h) {
            let mut tk = base(Kind::Fix);
            tk.fix = Some(fx);
            tasks.push(tk);
            continue;
        }
        let empty = S::is_air(&h.name) || replaceable(&h.name);
        match r.op {
            super::rules::Op::Pour | super::rules::Op::Ignite => {
                let kind = if !empty {
                    Kind::Clear
                } else if r.op == super::rules::Op::Pour {
                    Kind::Pour
                } else {
                    Kind::Ignite
                };
                tasks.push(base(kind));
            }
            super::rules::Op::Place => {
                let mut tk = base(Kind::Place);
                tk.wrong = !empty;
                tasks.push(tk);
            }
        }
    }
    // fluids outside the box next to it: they would run in once the box is opened
    let mut seal: HashSet<(i32, i32, i32)> = HashSet::new();
    let mut outside = |x: i32, y: i32, z: i32, tasks: &mut Vec<Task>| {
        if t.inside(x, y, z) || seal.contains(&(x, y, z)) {
            return;
        }
        let Some(h) = view.seen(x, y, z) else { return };
        let wl = h.prop("waterlogged") == Some("true");
        if h.name == "water" || h.name == "lava" || watery(&h.name) || wl {
            seal.insert((x, y, z));
            let mut tk = Task::new(key(x, y, z), Kind::Seal, -1, [x, y, z]);
            tk.waterlogged = wl && h.name != "water";
            tasks.push(tk);
        }
    };
    let ([bx, by, bz], [sx, sy, sz]) = b;
    for y in by..by + sy {
        for z in bz..bz + sz {
            outside(bx - 1, y, z, &mut tasks);
            outside(bx + sx, y, z, &mut tasks);
        }
    }
    for y in by..by + sy {
        for x in bx..bx + sx {
            outside(x, y, bz - 1, &mut tasks);
            outside(x, y, bz + sz, &mut tasks);
        }
    }
    for z in bz..bz + sz {
        for x in bx..bx + sx {
            outside(x, by + sy, z, &mut tasks);
            outside(x, by - 1, z, &mut tasks);
        }
    }
    Ok(Survey {
        tasks,
        unknown,
        right,
        dynamic,
        have,
        phased,
        kept,
    })
}

/// The survey cases of tests/test_build2_pure.js.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::jobs::blueprint::{Blueprint, BpBlock, PState};

    fn st(n: &str, p: &[(&str, &str)]) -> St {
        St::new(
            n,
            p.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }
    /// A world as a map of cells, air elsewhere (the JS fakeBot: everything loaded).
    struct MapWorld(HashMap<(i32, i32, i32), St>);
    impl Seen for MapWorld {
        fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
            Some(
                self.0
                    .get(&(x, y, z))
                    .cloned()
                    .unwrap_or_else(|| st("air", &[])),
            )
        }
    }
    fn bp(size: [i32; 3], palette: Vec<St>, blocks: Vec<([i32; 3], u32)>) -> Blueprint {
        Blueprint {
            size,
            palette: palette
                .into_iter()
                .map(|s| PState {
                    name: format!("minecraft:{}", s.name),
                    props: s.props,
                })
                .collect(),
            blocks: blocks
                .into_iter()
                .map(|(c, s)| BpBlock {
                    x: c[0],
                    y: c[1],
                    z: c[2],
                    s,
                    nbt: None,
                })
                .collect(),
            entities: Vec::new(),
            data_version: 0,
            offset: None,
        }
    }
    /// A 3x3x3 box, stone floor, a repeater on it, glass on top.
    fn tiny() -> Target {
        let palette = vec![
            st("air", &[]),
            st("stone", &[]),
            st(
                "repeater",
                &[
                    ("facing", "north"),
                    ("delay", "2"),
                    ("powered", "false"),
                    ("locked", "false"),
                ],
            ),
            st("glass", &[]),
        ];
        let mut blocks = Vec::new();
        for x in 0..3 {
            for z in 0..3 {
                blocks.push(([x, 0, z], 1));
                blocks.push(([x, 2, z], 3));
                blocks.push(([x, 1, z], if x == 1 && z == 1 { 2 } else { 0 }));
            }
        }
        Target::new(&bp([3, 3, 3], palette, blocks), [10, 64, 10]).expect("target")
    }
    fn find<'a>(sv: &'a Survey, k: &str) -> Option<&'a Task> {
        sv.tasks.iter().find(|q| q.k == k)
    }

    #[test]
    fn what_to_clear_place_fix_seal() {
        let t = tiny();
        let mut w = HashMap::new();
        w.insert((10, 64, 10), st("dirt", &[]));
        w.insert((11, 65, 10), st("stone", &[]));
        w.insert((11, 64, 11), st("stone", &[]));
        w.insert(
            (11, 65, 11),
            st(
                "repeater",
                &[("facing", "north"), ("delay", "1"), ("powered", "false")],
            ),
        );
        w.insert((9, 65, 10), st("water", &[("level", "0")]));
        let sv = survey(&t, &mut MapWorld(w), &mut HashSet::new()).expect("survey");
        let a = find(&sv, "10,64,10").expect("a task");
        assert_eq!((a.kind, a.wrong), (Kind::Place, true));
        assert_eq!(find(&sv, "11,65,10").map(|q| q.kind), Some(Kind::Clear));
        let fx = find(&sv, "11,65,11").expect("a fix");
        assert_eq!(fx.kind, Kind::Fix);
        assert_eq!(fx.fix.as_ref().map(|f| f.clicks), Some(1.0));
        assert_eq!(find(&sv, "9,65,10").map(|q| q.kind), Some(Kind::Seal));
        assert_eq!(sv.unknown, 0);
    }

    #[test]
    fn clicks_for_cases() {
        assert_eq!(
            clicks_for(
                &st("note_block", &[("note", "3")]),
                &st("note_block", &[("note", "20")])
            ),
            Some(Fix {
                clicks: 8.0,
                look_h: None
            })
        );
        assert_eq!(
            clicks_for(
                &st("hopper", &[("facing", "north")]),
                &st("hopper", &[("facing", "south")])
            ),
            None
        );
        assert_eq!(
            clicks_for(
                &st("birch_fence_gate", &[("facing", "west"), ("open", "true")]),
                &st("birch_fence_gate", &[("facing", "west"), ("open", "false")])
            ),
            Some(Fix {
                clicks: 1.0,
                look_h: Some(Some("west".into()))
            })
        );
    }

    #[test]
    fn pistons_other_phase_in_the_survey() {
        let head = || {
            st(
                "piston_head",
                &[("facing", "up"), ("type", "sticky"), ("short", "false")],
            )
        };
        let palette = vec![
            st("air", &[]),
            st("sticky_piston", &[("facing", "up"), ("extended", "false")]),
            st("smooth_stone", &[]),
            st("sticky_piston", &[("facing", "up"), ("extended", "true")]),
            head(),
        ];
        let mut blocks = vec![
            ([0, 0, 0], 1),
            ([0, 1, 0], 2),
            ([2, 0, 0], 3),
            ([2, 1, 0], 4),
            ([2, 2, 0], 2),
        ];
        for x in 0..3 {
            for y in 0..4 {
                if !blocks.iter().any(|b| b.0[0] == x && b.0[1] == y) {
                    blocks.push(([x, y, 0], 0));
                }
            }
        }
        let t = Target::new(&bp([3, 4, 1], palette, blocks), [0, 64, 0]).expect("target");
        assert_eq!(t.pistons.len(), 2);
        let run = |cells: Vec<((i32, i32, i32), St)>| {
            let mut w = MapWorld(cells.into_iter().collect());
            survey(&t, &mut w, &mut HashSet::new()).expect("survey")
        };
        let ext = |e: &str| st("sticky_piston", &[("facing", "up"), ("extended", e)]);
        // the other phase when the world holds the piston that way; the head is left alone
        let sv = run(vec![((0, 64, 0), ext("true")), ((0, 65, 0), head())]);
        assert_eq!(sv.phased, 1);
        let tk = find(&sv, "0,66,0").expect("the stone");
        assert_eq!(tk.kind, Kind::Place);
        assert_eq!(
            tk.want.as_ref().map(|w| w.name.as_str()),
            Some("smooth_stone")
        );
        assert!(find(&sv, "0,65,0").is_none(), "the head is not touched");
        // the world contradicts the other phase: the blueprint's own cells stand
        let sv2 = run(vec![
            ((2, 64, 0), ext("false")),
            ((2, 66, 0), st("smooth_stone", &[])),
        ]);
        assert!(find(&sv2, "2,66,0").is_none() && find(&sv2, "2,65,0").is_none());
        // in motion: no task in front of the piston
        let sv3 = run(vec![
            ((2, 64, 0), ext("false")),
            ((2, 65, 0), st("moving_piston", &[])),
        ]);
        assert!(find(&sv3, "2,66,0").is_none() && find(&sv3, "2,65,0").is_none());
        // the blueprint's own phase with the row one cell on: no second block
        let sv4 = run(vec![
            ((0, 64, 0), ext("false")),
            ((0, 66, 0), st("smooth_stone", &[])),
        ]);
        let placed_at =
            |sv: &Survey, k: &str| sv.tasks.iter().any(|q| q.k == k && q.kind == Kind::Place);
        assert!(!placed_at(&sv4, "0,65,0"));
        // negative control: a stone not there at all is placed
        let sv5 = run(vec![((0, 64, 0), ext("false"))]);
        assert!(placed_at(&sv5, "0,65,0"));
    }
}
