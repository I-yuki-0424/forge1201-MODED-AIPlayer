// Grid worlds for the crew search; the exact agreement with move.js is tests/test_core_crew_pure.js.
use super::*;
use crate::table::Table;
use crate::world::Grid;

const AIR: u32 = 0;
const STONE: u32 = 1;
const WATER: u32 = 2;
const LAVA: u32 = 3;
const SLAB: u32 = 4;

fn table() -> Arc<Table> {
    let cube = vec![[0., 0., 0., 1., 1., 1.]];
    Arc::new(Table::from_rows(&[
        (
            crate::flags::AIR | EMPTY_BOX | CREW_PLACEABLE,
            vec![],
            vec![],
        ),
        (
            BLOCK_BOX | FULL_CUBE | CREW_STANDS,
            vec![(N_CREW0, -1.0)],
            cube,
        ),
        (
            crate::flags::WATER | EMPTY_BOX | CREW_PLACEABLE,
            vec![(N_CREW0, -1.0)],
            vec![],
        ),
        (
            crate::flags::LAVA | EMPTY_BOX | CREW_AVOID_IN,
            vec![(N_CREW0, -1.0)],
            vec![],
        ),
        (
            BLOCK_BOX,
            vec![(N_CREW0, 0.5)],
            vec![[0., 0., 0., 1., 0.5, 1.]],
        ),
    ]))
}

/// The goal cell, diggable stone, lava regions from the grid itself.
struct Test {
    goal: [i32; 3],
    grid: Grid,
    calls: usize,
}
impl Rules for Test {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        self.calls += 1;
        match k {
            rule::GOAL => ([x, y, z] == self.goal) as u8 as f64,
            rule::CAN_DIG => 1.0,
            rule::DIG_TICKS => 10.0,
            rule::LAVA_REGION => {
                let hot = self.grid.cells.iter().any(|(&c, &s)| {
                    let (a, b, d) = crate::fx::uncell(c);
                    s == LAVA
                        && a.div_euclid(8) == x
                        && b.div_euclid(8) == y
                        && d.div_euclid(8) == z
                });
                hot as u8 as f64
            }
            _ => 0.0,
        }
    }
}

const MASK: u32 =
    (1 << rule::GOAL) | (1 << rule::CAN_DIG) | (1 << rule::DIG_TICKS) | (1 << rule::LAVA_REGION);

fn floor(g: &mut Grid, x0: i32, x1: i32, z0: i32, z1: i32, y: i32) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            g.set(x, y, z, STONE);
        }
    }
}

fn search(
    g: &Grid,
    start: [i32; 3],
    goal: [i32; 3],
    temps: f64,
) -> (Option<Vec<(i32, i32, i32, Move)>>, Search<Grid, Test>) {
    let rules = Test {
        goal,
        grid: g.clone(),
        calls: 0,
    };
    let v = View::new(table(), g.clone(), rules, MASK, FxMap::default());
    let p = Params {
        start,
        h: goal,
        max_nodes: 5000.0,
        temps,
        bx: None,
        lava_cost: 0.0,
        max_drop: 4.0,
        flood: false,
        lean_depth: LEAN_DEPTH,
        climb: false,
    };
    let mut s = Search::new(v, p);
    match s.run(0.0, &mut || 0.0) {
        Status::Found(i) => {
            let p = s.path(i).iter().map(|n| (n.x, n.y, n.z, n.mv)).collect();
            (Some(p), s)
        }
        _ => (None, s),
    }
}

#[test]
fn walks_a_straight_floor() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, -5, 5, -5, 5, 63);
    let (p, _) = search(&g, [0, 64, 0], [4, 64, 0], 0.0);
    let p = p.unwrap();
    assert_eq!(p.len(), 5);
    assert!(p[1..].iter().all(|q| q.3 == Move::Walk && q.1 == 64));
}

#[test]
fn bridges_a_gap_only_with_blocks() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, 0, 2, 0, 0, 63);
    floor(&mut g, 5, 7, 0, 0, 63);
    // nothing to land on under the gap: no way without temporary blocks
    assert!(search(&g, [0, 64, 0], [6, 64, 0], 0.0).0.is_none());
    let p = search(&g, [0, 64, 0], [6, 64, 0], 8.0).0.unwrap();
    assert_eq!(p.iter().filter(|q| q.3 == Move::Bridge).count(), 2);
}

#[test]
fn pillars_up_a_wall() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, -3, 3, -3, 3, 63);
    let p = search(&g, [0, 64, 0], [0, 67, 0], 8.0).0.unwrap();
    assert_eq!(p.iter().filter(|q| q.3 == Move::Pillar).count(), 3);
}

#[test]
fn never_over_lava_that_can_run() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, -6, 6, -1, 1, 63);
    g.set(0, 63, 0, LAVA);
    g.set(0, 63, 1, WATER);
    // the lava runs into the water beside it (not sealed): no cell over it; around it the way goes
    let p = search(&g, [-4, 64, 0], [4, 64, 0], 0.0).0.unwrap();
    assert!(p.iter().all(|q| q.0 != 0 || q.2 != 0));
    assert!(p.iter().any(|q| q.0 == 0));
}

#[test]
fn a_slab_start_has_no_pillar() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    g.set(0, 63, 0, SLAB);
    // up one from a slab: off its side first (a bridge), never a pillar on it
    let p = search(&g, [0, 64, 0], [0, 65, 0], 8.0).0.unwrap();
    assert_eq!(p[1].3, Move::Bridge);
    let mut v = View::new(
        table(),
        g.clone(),
        Test {
            goal: [0; 3],
            grid: g,
            calls: 0,
        },
        MASK,
        FxMap::default(),
    );
    assert_eq!(v.partial_top(0, 63, 0), Some(0.5));
    assert!(!v.stands(0, 63, 0));
}

#[test]
fn the_heap_breaks_ties_as_js() {
    // JS: push f 3,1,2,1,1 then pop all; the order of the equal 1s is the sift's, by node index
    let g = Grid::default();
    let v = View::new(
        table(),
        g.clone(),
        Test {
            goal: [0; 3],
            grid: g,
            calls: 0,
        },
        MASK,
        FxMap::default(),
    );
    let p = Params {
        start: [0, 0, 0],
        h: [0, 0, 0],
        max_nodes: 1.0,
        temps: 0.0,
        bx: None,
        lava_cost: 0.0,
        max_drop: 4.0,
        flood: true,
        lean_depth: 4.0,
        climb: false,
    };
    let mut s = Search::new(v, p);
    s.pop();
    for (i, f) in [3.0, 1.0, 2.0, 1.0, 1.0].into_iter().enumerate() {
        s.arena.push(Node {
            f,
            p: NONE,
            ..s.arena[0].clone()
        });
        s.push(i as u32 + 1);
    }
    let order: Vec<u32> = (0..5).map(|_| s.pop()).collect();
    // computed by hand from move.js Heap: [2,4,5,1,3] -> pops 2, 5, 4, 3, 1
    assert_eq!(order, vec![2, 5, 4, 3, 1]);
}

#[test]
fn leave_column_rules() {
    assert_eq!(leave_column(0, Move::Up, false, false, 4.0), Some(false));
    assert_eq!(leave_column(4, Move::Walk, true, true, 4.0), Some(false));
    assert_eq!(leave_column(5, Move::Bridge, true, true, 4.0), Some(true));
    assert_eq!(leave_column(2, Move::Walk, false, true, 4.0), None);
    assert_eq!(leave_column(2, Move::Drop, true, false, 4.0), Some(false));
    assert_eq!(leave_column(3, Move::Swim, true, false, 4.0), None);
    assert_eq!(leave_column(1, Move::Pillar, true, true, 4.0), None);
}

#[test]
fn yields_on_the_clock_and_resumes() {
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, -40, 40, -40, 40, 63);
    let rules = Test {
        goal: [99, 99, 99],
        grid: g.clone(),
        calls: 0,
    };
    let v = View::new(table(), g, rules, MASK, FxMap::default());
    let p = Params {
        start: [0, 64, 0],
        h: [30, 64, 30],
        max_nodes: 3000.0,
        temps: 0.0,
        bx: None,
        lava_cost: 0.0,
        max_drop: 4.0,
        flood: false,
        lean_depth: 4.0,
        climb: false,
    };
    let mut s = Search::new(v, p);
    let mut t = 0.0;
    let mut yields = 0;
    loop {
        match s.run(0.0, &mut || {
            t += 1.0;
            t
        }) {
            Status::Yield => yields += 1,
            Status::Done => break,
            Status::Found(_) => panic!("no goal"),
        }
    }
    assert!(yields > 0);
    assert_eq!(s.n, 3001);
}

#[test]
fn parked_between_slices_it_gives_the_same_search() {
    fn send<T: Send + 'static>(_: &T) {}
    let mut g = Grid {
        fill: AIR,
        ..Default::default()
    };
    floor(&mut g, -40, 40, -40, 40, 63);
    let mk = |g: &Grid| {
        let rules = Test {
            goal: [99, 99, 99],
            grid: g.clone(),
            calls: 0,
        };
        let v = View::new(table(), g.clone(), rules, MASK, FxMap::default());
        Search::new(
            v,
            Params {
                start: [0, 64, 0],
                h: [30, 64, 30],
                max_nodes: 3000.0,
                temps: 0.0,
                bx: None,
                lava_cost: 0.0,
                max_drop: 4.0,
                flood: false,
                lean_depth: 4.0,
                climb: false,
            },
        )
    };
    let mut a = mk(&g);
    while a.run(0.0, &mut || 0.0) != Status::Done {}
    let mut s = mk(&g);
    let mut t = 0.0;
    let mut yields = 0;
    loop {
        match s.run(0.0, &mut || {
            t += 1.0;
            t
        }) {
            Status::Yield => {
                yields += 1;
                let (q, w, r) = s.park();
                send(&q);
                s = q.resume(w, r);
            }
            Status::Done => break,
            Status::Found(_) => panic!("no goal"),
        }
    }
    assert!(yields > 0);
    assert_eq!(s.n, a.n);
    assert_eq!(s.nodes_order, a.nodes_order);
}
