//! The conflict cases of the primary-tracker rule (world.md "Cases") and the readers' consistency.

use super::*;
use std::sync::Arc;
use std::time::Duration;

const W: Widths = Widths {
    state_bits: 15,
    biome_bits: 7,
};
const OVER: Dim = Dim {
    min_y: -64,
    height: 384,
    widths: W,
};
const NETHER: Dim = Dim {
    min_y: 0,
    height: 256,
    widths: W,
};

fn col(dim: Dim, fill: u32) -> ColumnData {
    let n = (dim.height / 16) as usize;
    ColumnData {
        states: vec![Container::Single(fill); n],
        biomes: vec![Container::Single(0); n],
    }
}

fn world() -> World {
    World::new(OVER)
}

const A: BotId = 1;
const B: BotId = 2;
const C: BotId = 3;

#[test]
fn first_tracker_writes_and_a_second_is_shadowed() {
    let w = world();
    assert_eq!(w.load(A, 0, 0, col(OVER, 1), vec![]), Outcome::Applied);
    // B's copy of the column is older (2 everywhere): not written, B tracks it
    assert_eq!(w.load(B, 0, 0, col(OVER, 2), vec![]), Outcome::Shadowed);
    assert_eq!(w.state(3, 10, 3), Some(1));
    assert_eq!(w.trackers(0, 0), vec![A, B]);
    assert_eq!(w.set(B, 3, 10, 3, 9), Outcome::Shadowed);
    assert_eq!(w.state(3, 10, 3), Some(1));
    assert_eq!(w.set(A, 3, 10, 3, 9), Outcome::Applied);
    assert_eq!(w.state(3, 10, 3), Some(9));
    let c = w.counts();
    assert_eq!(
        (c.chunks, c.chunks_shadowed, c.updates, c.updates_shadowed),
        (1, 1, 1, 1)
    );
}

#[test]
fn untracked_updates_are_ignored() {
    let w = world();
    assert_eq!(w.set(A, 0, 0, 0, 5), Outcome::Untracked);
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    assert_eq!(w.set(B, 0, 0, 0, 5), Outcome::Untracked);
    assert_eq!(w.unload(B, 0, 0), Outcome::Untracked);
    assert_eq!(w.state(0, 0, 0), Some(1));
    assert_eq!(w.state(16, 0, 0), None);
    // above and below the sections: 0, as prismarine
    assert_eq!(w.state(0, -65, 0), Some(0));
    assert_eq!(w.state(0, 320, 0), Some(0));
}

#[test]
fn primary_leaves_and_the_next_replays_what_it_saw_ahead() {
    // B's stream is ahead: it got u (cell := 7) while A, whose server had already forgotten the chunk, never will
    let w = world();
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 0, 0, col(OVER, 1), vec![]);
    assert_eq!(w.set(B, 1, 1, 1, 7), Outcome::Shadowed);
    assert_eq!(w.state(1, 1, 1), Some(1));
    assert_eq!(w.unload(A, 0, 0), Outcome::Applied);
    assert_eq!(w.trackers(0, 0), vec![B]);
    assert_eq!(w.state(1, 1, 1), Some(7));
    assert_eq!(w.set(B, 1, 1, 1, 8), Outcome::Applied);
    assert_eq!(w.state(1, 1, 1), Some(8));
    let c = w.counts();
    assert_eq!((c.promotions, c.replayed), (1, 1)); // its update (its chunk equalled the column: nothing kept)
}

#[test]
fn the_next_primary_newer_chunk_is_replayed() {
    // B's chunk holds changes A never got (B's snapshot came after the server forgot A): the replay takes B's chunk
    let w = world();
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 0, 0, col(OVER, 4), vec![]);
    w.unload(A, 0, 0);
    assert_eq!(w.state(0, 0, 0), Some(4));
}

#[test]
fn a_lagging_next_primary_shows_old_state_until_it_catches_up() {
    // B is behind: A applied u1 and u2 (same cell), B has seen only u1 when A leaves. The store shows u1 until B's u2 arrives.
    let w = world();
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 0, 0, col(OVER, 1), vec![]);
    w.set(A, 2, 2, 2, 10);
    w.set(A, 2, 2, 2, 11);
    w.set(B, 2, 2, 2, 10);
    w.unload(A, 0, 0);
    assert_eq!(w.state(2, 2, 2), Some(10)); // stale for B's lag
    w.set(B, 2, 2, 2, 11);
    assert_eq!(w.state(2, 2, 2), Some(11));
}

#[test]
fn an_expired_handover_log_is_not_replayed() {
    let w = World::with_window(OVER, Duration::ZERO);
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 0, 0, col(OVER, 4), vec![]);
    w.set(B, 0, 0, 0, 6);
    std::thread::sleep(Duration::from_millis(2));
    w.unload(A, 0, 0);
    assert_eq!(w.state(0, 0, 0), Some(1)); // the case world.md lists as stale until the cell changes again
    w.sweep();
    assert!(w.bytes() > 0);
}

#[test]
fn every_tracker_leaves_and_a_reload_is_fresh() {
    let w = world();
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 0, 0, col(OVER, 1), vec![]);
    w.set(A, 0, 0, 0, 3);
    let v0 = w.version(0, 4, 0);
    w.unload(B, 0, 0);
    w.unload(A, 0, 0);
    assert_eq!(w.columns(), 0);
    assert_eq!(w.state(0, 0, 0), None);
    assert_eq!(w.version(0, 4, 0), None);
    assert_eq!(w.load(C, 0, 0, col(OVER, 2), vec![]), Outcome::Applied);
    assert_eq!(w.state(0, 0, 0), Some(2));
    assert_eq!(w.trackers(0, 0), vec![C]);
    assert!(w.version(0, 4, 0) > v0); // versions are never reused
}

#[test]
fn a_reload_of_the_same_states_keeps_sections_and_versions() {
    let w = world();
    let mut d = col(OVER, 1);
    d.states[3].set(5, 9, 15);
    w.load(A, 0, 0, d.clone(), vec![]);
    let v = w.version(0, 3, 0);
    d.states[7] = Container::Single(2);
    assert_eq!(w.load(A, 0, 0, d, vec![]), Outcome::Applied);
    assert_eq!(w.version(0, 3, 0), v);
    assert_ne!(w.version(0, 7, 0), None);
    assert_eq!(w.state(0, 7 * 16 - 64, 0), Some(2));
    assert_eq!(w.counts().sections_shared, 23);
}

#[test]
fn dimension_change_of_one_bot() {
    let ws = Worlds::new();
    let o = ws.enter(A, "s1", "minecraft:overworld", OVER).unwrap();
    let o2 = ws.enter(B, "s1", "minecraft:overworld", OVER).unwrap();
    assert!(Arc::ptr_eq(&o, &o2));
    o.load(A, 0, 0, col(OVER, 1), vec![]);
    o.load(B, 0, 0, col(OVER, 1), vec![]);
    o.load(A, 1, 0, col(OVER, 1), vec![]);
    // A goes to the nether: it releases everything in the overworld; B becomes primary of (0,0); (1,0) is freed
    let n = ws.enter(A, "s1", "minecraft:the_nether", NETHER).unwrap();
    assert_eq!(o.trackers(0, 0), vec![B]);
    assert_eq!(o.state(16, 0, 0), None);
    // the same coordinates in the nether are another column
    n.load(A, 0, 0, col(NETHER, 7), vec![]);
    assert_eq!(n.state(0, 0, 0), Some(7));
    assert_eq!(o.state(0, 0, 0), Some(1));
    assert_eq!(o.set(B, 0, 0, 0, 5), Outcome::Applied);
    assert_eq!(n.state(0, 0, 0), Some(7));
    // entering the world it is in changes nothing; a world keeps its shape
    assert!(Arc::ptr_eq(
        &ws.enter(A, "s1", "minecraft:the_nether", NETHER).unwrap(),
        &n
    ));
    assert_eq!(n.state(0, 0, 0), Some(7));
    assert!(ws.enter(C, "s1", "minecraft:the_nether", OVER).is_err());
    // another server is another world
    let other = ws.enter(C, "s2", "minecraft:overworld", OVER).unwrap();
    assert!(!Arc::ptr_eq(&other, &o));
    assert_eq!(ws.count(), 3);
    // B leaves: the overworld of s1 has no bot left and is dropped
    ws.leave(B);
    assert_eq!(o.columns(), 0);
    assert!(ws.get("s1", "minecraft:overworld").is_none());
    assert_eq!(ws.count(), 2);
    // reset: the bot's columns go, the world stays
    ws.reset(A);
    assert_eq!(n.columns(), 0);
    assert!(Arc::ptr_eq(&ws.of(A).unwrap(), &n));
}

#[test]
fn block_entities_and_biomes_follow_the_primary() {
    let w = world();
    let be = |x, y, z, kind, nbt: Option<&[u8]>| BlockEntity {
        x,
        y,
        z,
        kind,
        nbt: nbt.map(Box::from),
    };
    w.load(A, 0, 0, col(OVER, 1), vec![be(1, 5, 2, 7, Some(&[10, 0]))]);
    w.load(B, 0, 0, col(OVER, 1), vec![be(3, 5, 3, 7, Some(&[10, 0]))]);
    assert!(w.block_entity(1, 5, 2).is_some());
    assert!(w.block_entity(3, 5, 3).is_none());
    // tile_entity_data: position (1, 5, 2), type 7, TAG_End = remove
    let pos = ((1i64 & 0x3ff_ffff) << 38) | ((2i64 & 0x3ff_ffff) << 12) | 5;
    let mut body = pos.to_be_bytes().to_vec();
    body.extend([7, 0]);
    assert_eq!(w.block_entity_data(B, &body), Ok(Outcome::Shadowed));
    assert!(w.block_entity(1, 5, 2).is_some());
    assert_eq!(w.block_entity_data(A, &body), Ok(Outcome::Applied));
    assert!(w.block_entity(1, 5, 2).is_none());
    // a reload keeps block entities the packet does not name (prismarine loads into the same column object)
    w.load(A, 0, 0, col(OVER, 1), vec![be(4, 0, 4, 1, Some(&[10, 0]))]);
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    assert!(w.block_entity(4, 0, 4).is_some());
    // chunk_biomes: one column (x 0, z 0), 24 single-value containers of biome 3
    let mut data = Vec::new();
    for _ in 0..24 {
        data.extend([0, 3, 0]);
    }
    let mut body = vec![1];
    body.extend(0i32.to_be_bytes());
    body.extend(0i32.to_be_bytes());
    body.push(data.len() as u8);
    body.extend(&data);
    assert_eq!(w.chunk_biomes(B, &body), Ok(Outcome::Shadowed));
    assert_eq!(w.biome(0, 0, 0), Some(0));
    assert_eq!(w.chunk_biomes(A, &body), Ok(Outcome::Applied));
    assert_eq!(w.biome(15, 300, 15), Some(3));
    assert!(w.chunk_biomes(A, &body[..body.len() - 1]).is_err());
}

#[test]
fn snapshots_are_consistent_and_know_when_they_are_stale() {
    let w = world();
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    w.load(B, 1, 0, col(OVER, 1), vec![]);
    let mut s = w.snapshot();
    assert_eq!(s.state(0, 0, 0), Some(1));
    assert_eq!(s.state(40, 0, 0), None);
    let v = s.version(0, 4, 0);
    assert!(s.is_current());
    w.set(A, 0, 0, 0, 2);
    assert_eq!(s.state(0, 0, 0), Some(1)); // the snapshot keeps what it read
    assert!(!s.is_current());
    assert_eq!(s.version(0, 4, 0), v);
    assert_ne!(w.version(0, 4, 0), v);
    assert_eq!(w.snapshot().state(0, 0, 0), Some(2));
    // a column loaded after the snapshot read it as absent stays absent for the snapshot
    w.load(A, 2, 0, col(OVER, 5), vec![]);
    assert_eq!(s.state(40, 0, 0), None);
    s.refresh();
    assert_eq!(s.state(40, 0, 0), Some(5));
    // a bot's own view: only what it tracks
    let mut sa = w.snapshot_for(A);
    assert_eq!(sa.state(0, 0, 0), Some(2));
    assert_eq!(sa.state(16, 0, 0), None);
    assert_eq!(w.snapshot_for(B).state(16, 0, 0), Some(1));
    // through aipcore's trait
    let mut dynw: &mut dyn aipcore::world::World = &mut sa;
    assert_eq!(dynw.state(0, 0, 0), Some(2));
    let mut direct: &World = &w;
    dynw = &mut direct;
    assert_eq!(dynw.state(32, 0, 0), Some(5));
}

#[test]
fn readers_never_see_a_half_applied_batch() {
    // one writer sets all 4096 cells of a section to the same value per batch; readers' snapshots must see one value per section
    let w = Arc::new(world());
    w.load(A, 0, 0, col(OVER, 1), vec![]);
    let cells: Vec<(i32, i32, i32)> = (0..4096)
        .map(|i| (i & 15, (i >> 8) - 64, (i >> 4) & 15))
        .collect();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let (w, stop, cells) = (w.clone(), stop.clone(), cells.clone());
            std::thread::spawn(move || {
                let mut n = 0u32;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut s = w.snapshot();
                    let first = s.state(0, -64, 0);
                    for &(x, y, z) in &cells {
                        assert_eq!(s.state(x, y, z), first);
                    }
                    n += 1;
                }
                n
            })
        })
        .collect();
    for v in 2..300u32 {
        let recs: Vec<_> = cells.iter().map(|&(x, y, z)| (x, y, z, v)).collect();
        w.set_many(A, &recs);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for r in readers {
        assert!(r.join().is_ok());
    }
    assert_eq!(w.state(5, -60, 5), Some(299));
}

/// unit clock (TASK-20261208-094): the handover window runs on the host's clocks, so under a simulated run's game clock only game time
/// expires a log (a frozen clock keeps it however much wall time passes; a clock moved past the window drops it).
#[test]
fn clock094_handover_window_reads_the_host_clock() {
    use crate::host::sched::Clocks;
    use std::sync::atomic::{AtomicU64, Ordering};
    let cell: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(1000f64.to_bits())));
    let run = |advance: f64| {
        cell.store(1000f64.to_bits(), Ordering::SeqCst);
        let w = World::with_window(OVER, Duration::from_millis(50))
            .clocked(Some(Clocks::virtual_in(cell)));
        w.load(A, 0, 0, col(OVER, 1), vec![]);
        w.load(B, 0, 0, col(OVER, 4), vec![]);
        w.set(B, 0, 0, 0, 6);
        std::thread::sleep(Duration::from_millis(60)); // wall time past the window: must not count
        cell.store((1000.0 + advance).to_bits(), Ordering::SeqCst);
        w.unload(A, 0, 0);
        w.state(0, 0, 0)
    };
    assert_eq!(run(0.0), Some(6), "frozen game clock: B's log is replayed");
    assert_eq!(run(50.0), Some(6), "at the window's end: still in it");
    assert_eq!(run(51.0), Some(1), "game time past the window: expired");
}
