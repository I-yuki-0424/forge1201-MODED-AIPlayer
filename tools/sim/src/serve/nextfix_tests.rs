//! The merge of main and the player-physics line (FILTER nextfix): rt_ice_snow and rt_sapling differed only when run after the
//! n3_dt13_* scenarios in one real server. Their pools (fill 2 -11 2 4 -1 4 water) reach below the real side's old reset floor (stone
//! y -8..-1, tools/dt-mod DtMod.next), and LevelChunkSection.setBlockState counts every non-empty fluid into tickingFluidCount, so the
//! water left at y -11..-9 kept section -16..-1 of chunk 0,0 randomly ticking: its random-tick positions came first and every later
//! one shifted by 16 (the real trace's `P x y z` lines). The Rust side builds a fresh world per scenario and was right; the reset now
//! refills stone y -16..-1.
use super::dt::world;
use super::tests::d;
use crate::json;

/// DtMod.next's reset volume: x/z -16..31, stone y -16..-1 (RESET_FLOOR), air y 0..31.
const RESET: [i32; 6] = [-16, -16, -16, 31, 31, 31];

#[test]
fn nextfix_scenarios_inside_the_reset() {
    let dir = format!("{}/dt", env!("CARGO_MANIFEST_DIR"));
    let mut n = 0;
    for e in std::fs::read_dir(&dir).expect("dt dir") {
        let p = e.expect("entry").path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") { continue; }
        let sc = json::parse(&std::fs::read_to_string(&p).expect("scenario")).expect("json");
        let b: Vec<i32> = sc.get("box").arr().iter().map(|x| x.i() as i32).collect();
        assert_eq!(b.len(), 6, "{:?}", p);
        // unit unload: a `wide` scenario's box reaches the unforced chunks 3 and 4; it may only summon entities (the reset discards them all)
        if !sc.get("wide").is_null() {
            let ok = sc.get("setup").arr().is_empty() && sc.get("steps").arr().iter().all(|st| !st.get("ticks").is_null() || st.get("run").arr().iter().all(|c| c.s().starts_with("summon ")));
            assert!(ok, "{:?}: a wide scenario changes more than entities", p);
            n += 1; continue;
        }
        assert!(b[0] >= RESET[0] && b[1] >= RESET[1] && b[2] >= RESET[2] && b[3] <= RESET[3] && b[4] <= RESET[4] && b[5] <= RESET[5],
            "{:?}: box {:?} leaves the real side's reset volume {:?}: what it changes there leaks into the next scenario", p, b, RESET);
        n += 1;
    }
    assert!(n > 300, "{} scenarios", n);
}

/// The leak itself on the Rust side's counters: a dt13 pool, then the reset; the next chunk loop draws the same random-tick positions as a
/// fresh world only when the reset's stone reaches below the pool.
#[test]
fn nextfix_water_under_the_old_reset_floor_keeps_the_section_ticking() {
    let run = |pool_then_floor: Option<i32>| {
        let mut srv = world(d());
        let s = &mut srv.s;
        let (water, stone) = (s.d.bid("water"), s.d.bid("stone"));
        crate::ticking::chunks_begin(s);                                        // the section counters exist before the sets
        if let Some(floor) = pool_then_floor {
            for x in 2..=4 { for z in 2..=4 { for y in -11..=-1 { s.set(x, y, z, water); } } }
            for x in 2..=4 { for z in 2..=4 { for y in floor..=-1 { s.set(x, y, z, stone); } } }
        }
        s.rt.players = vec![[4.5, 0.0, 4.5]];
        crate::ticking::tick_chunks(s);
        (s.rt.rand_value, s.rt.random.state())
    };
    let fresh = run(None);
    let old = run(Some(-8));
    assert_ne!(old.0, fresh.0, "the old floor leaves water at y -11..-9: section -16..-1 ticks");
    assert_eq!(old.1, fresh.1, "the section's positions use randValue only");
    assert_eq!(run(Some(RESET[1])), fresh);
}
