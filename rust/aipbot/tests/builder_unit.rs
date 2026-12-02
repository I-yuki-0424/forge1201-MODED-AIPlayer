//! The Rust counterparts of tests/test_build_plan_pure.js and tests/test_work_posts_pure.js's builder parts: the plan of the owner's iron golem
//! trap (read here with the Rust litematic reader), a simulated builder that places every cell from some station, the areas, the supply batch,
//! the layer gate and the late cells.

use aipbot::work::builder::cells::Abs;
use aipbot::work::builder::costsim;
use aipbot::work::builder::gate::{self, Crew};
use aipbot::work::builder::order::Mode;
use aipbot::work::builder::plan::{self, Plan};
use aipbot::work::builder::posts::Units;
use aipbot::work::builder::VWorld;
use aipbot::work::jobs::{blueprint, litematic};

fn iron_farm() -> (Vec<Abs>, [i32; 3]) {
    let p = format!(
        "{}/tests/fixtures/litematic/easy-ironfarm-fixd.litematic",
        env!("CARGO_MANIFEST_DIR")
    );
    let buf = std::fs::read(&p).expect("the iron farm litematic");
    let parsed = litematic::parse(&buf).expect("parse");
    let pl = litematic::Placement {
        pos: [22, 201, 20],
        rotation: "NONE".into(),
        mirror: "NONE".into(),
        sub_regions: 0,
    };
    let (bp, origin, _) = litematic::place(&parsed, &pl, false).expect("place");
    let cells = blueprint::cells(&bp)
        .into_iter()
        .map(|c| Abs {
            p: [c.x, c.y, c.z],
            block: c.block,
            props: c.props,
        })
        .collect();
    (cells, origin)
}

fn plan_with(zones: f64, mode: Mode) -> Plan {
    let (cells, origin) = iron_farm();
    plan::plan_build(
        &cells,
        origin,
        &plan::Opts {
            zones,
            mode,
            ..plan::Opts::default()
        },
    )
    .expect("plan")
}

struct AllPending(usize);
impl Units for AllPending {
    fn state(&self, _u: usize) -> u8 {
        0
    }
    fn attempts(&self, _u: usize) -> u32 {
        0
    }
    fn bot(&self, _id: &str) -> Option<(bool, f64)> {
        None
    }
}

#[test]
fn the_iron_farm_plan() {
    let p = plan_with(1.0, Mode::Area);
    assert_eq!(p.count, 1288, "every buildable cell is in the plan");
    assert!(p.unbuildable.is_empty());
    let mut keys: Vec<_> = p.cells.iter().map(|c| c.k).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), p.count, "every cell once");
    assert_eq!(p.units.iter().map(Vec::len).sum::<usize>(), p.count);
    for (i, d) in p.deps.iter().enumerate() {
        assert!(
            d.iter().all(|&x| x < i),
            "a unit waits only for earlier units"
        );
    }
    assert!(p.cells.iter().filter(|c| c.seed).count() <= 20);
    let mat = |it: &str| p.materials.iter().find(|e| e.0 == it).map_or(0.0, |e| e.1);
    assert_eq!(mat("water_bucket"), 36.0);
    assert_eq!(mat("lava_bucket"), 1.0);
    let lava = p.cells.iter().find(|c| c.block == "lava").expect("lava");
    assert!(
        lava.pre.len() >= 9,
        "the lava waits for its floor and walls"
    );
    for k in &lava.pre {
        assert!(p.key_cell(k).expect("pre").seq < lava.seq);
    }
    // late cells (power sources, lightings) come after every plain cell and are never seeds
    let last_plain = p
        .cells
        .iter()
        .filter(|c| !c.late && !c.ignite)
        .map(|c| c.seq)
        .max()
        .unwrap_or(0);
    for c in p.cells.iter().filter(|c| c.late || c.ignite) {
        assert!(!c.seed && c.seq > last_plain);
    }
}

#[test]
fn a_simulated_builder_places_every_cell() {
    let p = plan_with(1.0, Mode::Area);
    let o = p.origin;
    let mut w = VWorld::new(o[1] - 1, false);
    let r = costsim::simulate_on(&p, &mut w, None, 8, [o[0], o[1], o[2] - 4], false, None);
    assert_eq!(r.failed, 0, "every unit finds a station");
    assert_eq!(
        r.placed as usize, p.count,
        "every cell is placed from some station"
    );
}

#[test]
fn three_areas_and_the_layer_gate() {
    let p3 = plan_with(3.0, Mode::Area);
    assert_eq!(p3.zones_n, 3);
    let sizes: Vec<usize> = p3
        .zone_units
        .iter()
        .map(|&[a, b]| p3.units[a..b].iter().map(Vec::len).sum())
        .collect();
    assert!(
        sizes.iter().all(|&s| (s as f64) <= 1.35 * (1288.0 / 3.0)),
        "areas of about the same size {sizes:?}"
    );
    for (z, &[a, b]) in p3.zone_units.iter().enumerate() {
        for u in a..b {
            assert!(p3.units[u].iter().all(|&i| p3.cells[i].zone == z));
        }
    }
    let pl = plan_with(3.0, Mode::Layer);
    for (i, u) in pl.units.iter().enumerate() {
        assert!(
            u.iter().all(|&c| pl.cells[c].layer == pl.unit_layer[i]),
            "a unit holds one level"
        );
    }
    // nothing above the lowest levels is open at the start
    let mut crew = Crew {
        late_ok: Some(false),
        last_progress: 1.0,
        ..Crew::default()
    };
    let lowest = *pl.unit_layer.iter().min().unwrap_or(&0);
    let led = AllPending(pl.units.len());
    let open: Vec<usize> = (0..pl.units.len())
        .filter(|&u| gate::gate_of(&pl, &mut crew, &led, u, None, None, None, 2.0))
        .collect();
    assert!(!open.is_empty());
    assert!(open.iter().all(|&u| pl.unit_layer[u] <= lowest + 3));
    let _ = led.0;
}
