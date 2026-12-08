//! Unit spawn (TASK-20261208-094): the join and respawn scatter (join_spawn.rs).
use super::tests::{cmd, q, world};
use super::Server;

/// The flat world (stone to y 63) with a scattering server and the shared spawn at (8, 64, 8).
fn scattering() -> Server {
    let mut s = world();
    s.scatter = Some(Default::default());
    s.spawn = [8.5, 64.0, 8.5];
    s
}
fn join(s: &mut Server, name: &str) -> [f64; 3] {
    q(s, &format!(r#"{{"op":"join","p":"{}"}}"#, name));
    pos(s, name)
}
fn pos(s: &Server, name: &str) -> [f64; 3] { s.players.iter().find(|p| p.name == name).map(|p| p.pos).expect("player") }
fn in_square(p: [f64; 3], r: f64) -> bool { (p[0] - 8.5).abs() <= r && (p[2] - 8.5).abs() <= r }

#[test]
fn spawn094_joins_scatter_within_the_radius_and_repeat() {
    let names = ["Mn1", "Mn2", "Mn3", "Mn4", "Mn5", "Mn6"];
    let run = || { let mut s = scattering(); names.map(|n| join(&mut s, n)) };
    let a = run();
    assert_eq!(a, run(), "the same world seed and names give the same cells");
    for p in a { assert!(in_square(p, 10.0), "{p:?}"); assert_eq!((p[1], p[0].rem_euclid(1.0), p[2].rem_euclid(1.0)), (64.0, 0.5, 0.5)); }
    assert!(a.iter().any(|p| *p != a[0]), "players are spread: {a:?}");
    let mut s = scattering();
    s.set_world_seed(-5453055785745549264);
    assert_ne!(a, names.map(|n| join(&mut s, n)), "another world seed, other cells");
    // a server that does not scatter keeps the shared spawn cell
    let mut s = scattering();
    s.scatter = None;
    assert_eq!(join(&mut s, "Mn1"), [8.5, 64.0, 8.5]);
}

#[test]
fn spawn094_search_refuses_water_slabs_and_blocked_cells() {
    let mut s = scattering();
    cmd(&mut s, "gamerule spawnRadius 1");
    // 9 columns: water on all but (9, 9); one of them a bottom slab (no full upper face, but the stone under it counts: its box then
    // collides with the slab), one with a block at head height
    cmd(&mut s, "fill 7 63 7 9 63 9 minecraft:water");
    cmd(&mut s, "setblock 9 63 9 minecraft:stone");
    cmd(&mut s, "setblock 7 63 7 minecraft:stone");
    cmd(&mut s, "setblock 7 65 7 minecraft:stone_slab[type=top]");
    cmd(&mut s, "setblock 8 63 8 minecraft:stone_slab[type=bottom,waterlogged=true]");
    assert_eq!(s.overworld_respawn_pos(7, 8), None, "water over the ground");
    assert_eq!(s.overworld_respawn_pos(8, 8), None, "a waterlogged slab ends the search");
    assert_eq!(s.overworld_respawn_pos(9, 9), Some([9, 64, 9]));
    assert_eq!(s.overworld_respawn_pos(7, 7), Some([7, 66, 7]), "a top slab has a full upper face");
    cmd(&mut s, "setblock 7 65 7 minecraft:air");
    cmd(&mut s, "setblock 7 64 7 minecraft:stone_slab[type=bottom]");
    assert_eq!(s.overworld_respawn_pos(7, 7), Some([7, 64, 7]), "a bottom slab has none; the stone under it does");
    // (7, 7)'s cell is taken by the slab: every player goes to the one cell that is left
    for n in ["a", "b", "c", "d", "e"] { assert_eq!(join(&mut s, n), [9.5, 64.0, 9.5]); }
}

#[test]
fn spawn094_without_a_safe_column_the_shared_spawn_is_moved_out_of_blocks() {
    let mut s = scattering();
    cmd(&mut s, "gamerule spawnRadius 0");
    cmd(&mut s, "setblock 8 63 8 minecraft:water");
    assert_eq!(join(&mut s, "wet"), [8.5, 63.0, 8.5], "down while the box below is free (water has no shape)");
    cmd(&mut s, "setblock 8 63 8 minecraft:stone");
    s.spawn = [8.5, 60.0, 8.5];
    assert_eq!(join(&mut s, "in_stone"), [8.5, 64.0, 8.5], "radius 0: the column's surface, not the stored spawn y");
}

#[test]
fn spawn094_respawn_scatters_again_and_a_bed_point_does_not() {
    let mut s = scattering();
    let first = join(&mut s, "R");
    let pi = s.players.iter().position(|p| p.name == "R").expect("R");
    let mut cells = vec![first];
    for _ in 0..4 {
        s.players[pi].dead = true;
        s.respawn_player(pi);
        let p = pos(&s, "R");
        assert!(in_square(p, 10.0) && p[1] == 64.0, "{p:?}");
        cells.push(p);
    }
    assert!(cells.iter().any(|p| *p != first), "each respawn draws again: {cells:?}");
    // a forced spawn point (the spawnpoint command) is used as it is
    cmd(&mut s, "spawnpoint R 3 64 3");
    s.players[pi].dead = true;
    s.respawn_player(pi);
    assert_eq!(pos(&s, "R"), [3.5, 64.1, 3.5]);
}

#[test]
fn spawn094_a_death_in_the_nether_scatters_in_the_overworld() {
    use super::dims::{NETHER, OVERWORLD};
    let mut s = scattering();
    join(&mut s, "N");
    let pi = s.players.iter().position(|p| p.name == "N").expect("N");
    assert!(s.ensure_level(NETHER));
    assert!(s.change_dimension(pi, NETHER, [8.5, 64.0, 8.5], 0.0, 0.0, false));
    s.with_level(NETHER, |s| { let n = s.players.iter().position(|p| p.name == "N").expect("N in the nether"); s.players[n].dead = true; s.respawn_player(n); });
    assert_eq!(s.dims.dim, OVERWORLD);
    let p = pos(&s, "N");
    assert!(in_square(p, 10.0) && p[1] == 64.0, "{p:?}");
    assert_eq!(s.scatter.as_ref().and_then(|m| m.get("N")), Some(&2), "the join and the respawn, one count for the name");
}
