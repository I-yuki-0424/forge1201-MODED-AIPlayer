//! unit lat (TASK-20261208-094, docs/proposed/sim-real/unit-lat.md): packet latency and thinking time in game ticks.

use super::sim_lat::{think_ticks, Delay, Think, TICK_NS};
use forgeaip_sim::serve::chunk_send::SimProfile;

#[test]
fn lat094_latency_delays_delivery_by_exactly_n_ticks() {
    for n in [0u64, 1, 3, 20] {
        let mut d = Delay::default();
        d.push(10, n, vec![1]);
        for t in 0..10 + n {
            assert!(d.due(t).is_empty(), "n {n}: nothing before tick {}", 10 + n);
        }
        assert_eq!(
            d.due(10 + n),
            vec![vec![1]],
            "n {n}: exactly {n} ticks after its stamp"
        );
        assert!(d.is_empty());
    }
    // a stream: a frame never overtakes an earlier one (a thinking client's frames hold the later ones back)
    let mut d = Delay::default();
    d.push(5, 4, vec![1]);
    d.push(6, 0, vec![2]);
    d.push(7, 1, vec![3]);
    assert!(d.due(8).is_empty());
    assert_eq!(d.due(9), vec![vec![1], vec![2], vec![3]]);
}

#[test]
fn lat094_compute_cost_turns_into_the_expected_delay() {
    // 2000 ns a node: 25 000 nodes = 50 ms = one tick
    assert_eq!(
        think_ticks(24_999, 2000.0),
        0,
        "less than a tick fits in the tick"
    );
    assert_eq!(think_ticks(25_000, 2000.0), 1);
    assert_eq!(think_ticks(49_999, 2000.0), 1);
    assert_eq!(think_ticks(75_000, 2000.0), 3);
    assert_eq!(TICK_NS, 50_000_000.0);
    // a pass at tick 100 that thinks 2 ticks: its packets are held 2 ticks, no pass at 101 and 102, back at 103
    let mut k = Think::default();
    assert!(k.ready(100));
    assert_eq!(k.after_pass(100, 50_000, 2000.0), 2);
    assert!(!k.ready(101) && !k.ready(102));
    assert!(k.ready(103) && k.resumed);
    // the work of one tick's passes adds up (reaction rounds); a new tick starts from nothing
    let mut k = Think::default();
    assert_eq!(k.after_pass(7, 15_000, 2000.0), 0);
    assert_eq!(
        k.after_pass(7, 15_000, 2000.0),
        1,
        "two passes of 0.6 tick in one tick: one tick"
    );
    assert_eq!(k.resume, 9);
    let mut k = Think::default();
    assert_eq!(k.after_pass(7, 15_000, 2000.0), 0);
    assert_eq!(
        k.after_pass(8, 15_000, 2000.0),
        0,
        "0.6 tick in each of two ticks fits in each"
    );
    assert!(k.ready(9) && !k.resumed);
}

#[test]
fn lat094_zero_profile_is_todays_behaviour() {
    let mut p = SimProfile::quiet();
    (p.s2c_ticks, p.c2s_ticks, p.node_ns) = (0, 0, 0.0);
    assert!(
        p.no_latency(),
        "all zero: the lockstep takes its old path (no queue, no work count)"
    );
    let z = SimProfile::parse("base = quiet\ns2c_ticks = 0\nc2s_ticks = 0\nnode_ns = 0")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(z.no_latency());
    // with zeros nothing is ever held or delayed
    let mut d = Delay::default();
    d.push(4, 0, vec![9]);
    assert_eq!(d.due(4), vec![vec![9]]);
    let mut k = Think::default();
    for t in 0..100 {
        assert_eq!(k.after_pass(t, 10_000_000, 0.0), 0);
        assert!(k.ready(t + 1));
    }
    // and any one of them on turns the model on
    for text in ["s2c_ticks = 1", "c2s_ticks = 2", "node_ns = 1500"] {
        let mut p = SimProfile::parse(&format!("base = quiet\nnode_ns = 0\n{text}"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!p.no_latency(), "{text}");
        p.name.clear();
    }
}

#[test]
fn lat094_profile_keys_and_values() {
    let p = SimProfile::parse("base = loaded\ns2c_ticks = 2\nc2s_ticks = 1\nnode_ns = 1234.5")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((p.s2c_ticks, p.c2s_ticks, p.node_ns), (2, 1, 1234.5));
    assert!(p
        .describe()
        .contains("latency s2c 2 c2s 1 ticks, 1234.5 ns/node"));
    for bad in [
        "s2c_ticks = -1",
        "c2s_ticks = x",
        "node_ns = -3",
        "node_ns = nan",
    ] {
        assert!(SimProfile::parse(bad).is_err(), "{bad}");
    }
    // the named profiles carry the calibrated constants (unit page): quiet has no packet latency, loaded at least quiet's cost
    let (q, l) = (SimProfile::quiet(), SimProfile::loaded());
    assert_eq!((q.s2c_ticks, q.c2s_ticks), (0, 0));
    assert!(l.node_ns >= q.node_ns);
}

#[test]
fn lat094_same_work_gives_the_same_ticks() {
    // determinism: the model reads no clock; the same passes give the same holds and resumes, another cost other ones
    let run = |ns: f64| {
        let mut k = Think::default();
        let mut d = Delay::default();
        let mut out = vec![];
        for t in 0..400u64 {
            if !k.ready(t) {
                continue;
            }
            let nodes = (t * 7919) % 40_000;
            let h = k.after_pass(t, nodes, ns);
            d.push(t, 1 + h, t.to_le_bytes().to_vec());
            out.push((t, h, d.due(t).len()));
        }
        out
    };
    assert_eq!(run(2500.0), run(2500.0));
    assert_ne!(run(2500.0), run(6000.0));
}
