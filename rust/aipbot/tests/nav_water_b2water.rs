//! Unit B2WATER (docs/proposed/bot-rust/unit-b2water.md): the planner's choice over open water and a body in water. With the walker's
//! `water` option (aipcore `Opts::water`, `NavRun::water`) a lake level with its beach is bridged at the surface (one block per step
//! into the water cell, against the floor's side) instead of swum or walked round; a small pond is still walked round; a body in water
//! never pillars (T26 MvW3: a pillar planned at the bottom of a river was never confirmed, nine segments at one cell); and a placing step
//! that failed names the cell the walker then keeps free of blocks.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::nav::go::{place_cell, steps};
use aipbot::nav::plan::{self, swims, Goal, NavRules, NavRun, PlanOpts, Sliced, M};
use aipbot::skills::options::Rules;
use aipbot::skills::world::Wv;
use aipcore::nav::Start;
use aipcore::world::World;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Air everywhere but the cells set.
#[derive(Clone, Default)]
struct Tw(HashMap<[i32; 3], u32>);
impl World for Tw {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        Some(self.0.get(&[x, y, z]).copied().unwrap_or(0))
    }
}

struct Scene {
    kit: Kit,
    w: Tw,
    stone: u32,
    water: u32,
}

impl Scene {
    fn new() -> Scene {
        let kit = Kit::new(Arc::new(Registry::vanilla())).expect("kit");
        let st = |n: &str| kit.reg.block_by_name(n).expect(n).default_state;
        let (stone, water) = (st("stone"), st("water"));
        Scene {
            kit,
            w: Tw::default(),
            stone,
            water,
        }
    }
    fn fill(&mut self, a: [i32; 3], b: [i32; 3], s: u32) {
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    self.w.0.insert([x, y, z], s);
                }
            }
        }
    }
    /// A plan from `start` to the column (tx, tz), any level, near 1; `water`: the walker's option. Pumpkins: 64 blocks.
    fn plan(&self, start: Start, tx: i32, tz: i32, water: bool) -> Option<plan::Plan> {
        let rules = Rules::default();
        let w = self.w.clone();
        let mut wv = Wv::over(
            Rc::new(move || Box::new(w.clone()) as Box<dyn World>),
            &self.kit.reg,
            &self.kit.table,
            &rules,
            "me",
            "overworld",
            -64,
            384,
        );
        let mut dig = |_: &str| Some(1.0);
        let mut nr = NavRules {
            dig: Some(&mut dig),
            ..plan::no_rules()
        };
        let o = PlanOpts {
            blocks: 64.0,
            score_y0: Some(f64::from(start.y)),
            ..PlanOpts::default()
        };
        let g = Goal::cell(tx, None, tz, 1.0, 8.0);
        let mut run = NavRun::new(Arc::new(self.kit.table.clone()), start, &g, &o).water(water);
        loop {
            if let Sliced::Done(p) = run.slice(&mut wv, &mut nr) {
                return p;
            }
        }
    }
}

fn at(x: i32, y: i32, z: i32, ground: bool) -> Start {
    Start {
        x,
        y,
        z,
        placed: false,
        ground,
    }
}

fn moves(p: &plan::Plan) -> Vec<M> {
    p.path.iter().map(|n| n.mv).collect()
}

/// A stone floor (top at y 63) x -5..60, z -20..20; water y 61..63 at x 5..40 across all of it (a lake level with its beach).
fn lake() -> Scene {
    let mut s = Scene::new();
    let (st, wa) = (s.stone, s.water);
    s.fill([-5, 60, -20], [60, 63, -20 + 40], st);
    s.fill([5, 61, -20], [40, 63, 20], wa);
    s
}

#[test]
fn b2water_a_lake_level_with_its_beach_is_bridged_not_swum() {
    let s = lake();
    let p = s.plan(at(0, 64, 0, false), 50, 0, true).expect("a plan");
    assert!(!p.partial, "the far shore is reached");
    let m = moves(&p);
    assert_eq!(
        m.iter().filter(|m| **m == M::Bridge).count(),
        36,
        "one block per water column: {m:?}"
    );
    assert_eq!(swims(&p.path), 0, "no swimming");
    for n in p.path.iter().filter(|n| n.mv == M::Bridge) {
        assert_eq!(n.y, 64, "at the surface");
        assert_eq!(n.place, Some([n.x, 63, n.z]), "into the water cell");
    }
    let st = steps(&p.path);
    assert!(st.iter().any(|s| s.kind == "bridge"));
    // without the option (the JS planner's choice): one block up on the beach, a drop into the lake and a swim across
    let q = s.plan(at(0, 64, 0, false), 50, 0, false).expect("a plan");
    assert!(swims(&q.path) > 30, "{:?}", moves(&q));
    assert!(!moves(&q).contains(&M::Bridge));
}

#[test]
fn b2water_a_swimmer_takes_the_bridge_from_the_nearest_shore() {
    // the bot swims at the surface 3 blocks out from the near beach; the far shore is 33 blocks away
    let s = lake();
    let p = s.plan(at(8, 63, 0, false), 50, 0, true).expect("a plan");
    assert!(!p.partial);
    assert!(
        swims(&p.path) <= 5,
        "back to the beach, then over: {:?}",
        moves(&p)
    );
    assert!(moves(&p).contains(&M::Bridge));
    // without the option it swims all the way
    let q = s.plan(at(8, 63, 0, false), 50, 0, false).expect("a plan");
    assert!(swims(&q.path) > 25, "{:?}", moves(&q));
}

#[test]
fn b2water_a_small_pond_is_walked_round() {
    let mut s = Scene::new();
    let (st, wa) = (s.stone, s.water);
    s.fill([-5, 60, -10], [30, 63, 10], st);
    s.fill([5, 62, -1], [7, 63, 1], wa);
    let p = s.plan(at(0, 64, 0, false), 15, 0, true).expect("a plan");
    assert!(!p.partial);
    let m = moves(&p);
    assert!(!m.contains(&M::Bridge), "walked round: {m:?}");
    assert_eq!(swims(&p.path), 0);
}

#[test]
fn b2water_no_pillar_from_a_body_in_water() {
    // the bot at the bottom of water three deep (feet y 61), a cliff 6 high beside it; the walker's start is a standing one there
    let mut s = Scene::new();
    let (st, wa) = (s.stone, s.water);
    s.fill([-5, 55, -5], [5, 60, 5], st);
    s.fill([-5, 61, -5], [5, 63, 5], wa);
    s.fill([-6, 55, -6], [-6, 69, 6], st);
    s.fill([6, 55, -6], [6, 69, 6], st);
    s.fill([-6, 55, -6], [6, 69, -6], st);
    s.fill([-6, 55, 6], [6, 69, 6], st);
    let start = at(0, 61, 0, true);
    if let Some(p) = s.plan(start, 30, 0, true) {
        assert!(
            !moves(&p).contains(&M::Pillar),
            "a pillar in water: {:?}",
            moves(&p)
        );
    }
    // the JS planner's choice (the option off): a pillar from the bottom, which the server never confirms
    let q = s.plan(start, 30, 0, false).expect("a plan");
    assert!(moves(&q).contains(&M::Pillar), "{:?}", moves(&q));
}

#[test]
fn b2water_a_failed_placing_step_names_its_cell() {
    let s = lake();
    let p = s.plan(at(0, 64, 0, false), 50, 0, true).expect("a plan");
    let st = steps(&p.path);
    let b = st
        .iter()
        .find(|s| s.kind == "bridge")
        .expect("a bridge step");
    let first = b.cells[0].place.expect("a placed cell");
    // the bot still on the beach: the bridge's first block; on its third cell: the fourth one
    assert_eq!(place_cell(b, [4, 64, 0]), Some(first));
    let c3 = &b.cells[2];
    assert_eq!(place_cell(b, [c3.x, c3.y, c3.z]), b.cells[3].place);
    let w = st.iter().find(|s| s.kind == "walk").expect("a walk");
    assert_eq!(place_cell(w, [0, 64, 0]), None);
}
