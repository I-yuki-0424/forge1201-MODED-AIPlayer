//! Unit fid tests (FILTER fid094, TASK-20261208-094, docs/proposed/sim-real/unit-fid.md): spreadplayers as vanilla's SpreadPlayersCommand
//! (no liquid, "could not spread", the mobs as targets), the entity selector over mobs, a new world's day time.
use crate::nbt::{comp, N};
use crate::serve::tests::{cmd, world};
use crate::serve::Server;

/// Water at y 63 over x, z in [x0, x1] (the stone of `world()` is under 64).
fn sea(s: &mut Server, x0: i32, x1: i32) { cmd(s, &format!("fill {x0} 63 {x0} {x1} 63 {x1} minecraft:water")); }
fn pos(s: &Server) -> [f64; 3] { s.players[0].pos }

#[test]
fn fid094_spread_refuses_the_sea() {
    let mut s = world();
    sea(&mut s, 2, 14);
    let before = pos(&s);
    let o = cmd(&mut s, "spreadplayers 8 8 0 3 false A");
    assert_eq!(o, "Could not spread 1 entity/entities around 8.5, 8.5 (too many entities for space - try using spread of at most 0.00)");
    assert_eq!(pos(&s), before, "a failed spread moves nobody");
}

#[test]
fn fid094_spread_finds_the_one_dry_cell() {
    let mut s = world();
    sea(&mut s, 2, 14);
    cmd(&mut s, "setblock 8 63 8 minecraft:stone");
    // centre 8.5 (centerCorrect), range 1: x and z in [7.5, 9.5], cells 7, 8, 9; only 8, 8 is not water
    let o = cmd(&mut s, "spreadplayers 8 8 0 1 false A");
    assert_eq!(o, "Spread 1 player(s) around 8.5, 8.5 with an average distance of 0.00 blocks apart");
    assert_eq!(pos(&s), [8.5, 64.0, 8.5]);
}

#[test]
fn fid094_spread_moves_a_mob_and_counts_targets() {
    let mut s = world();
    sea(&mut s, 2, 14);
    cmd(&mut s, "setblock 8 63 8 minecraft:stone");
    cmd(&mut s, "setblock 8 64 8 minecraft:oak_slab");
    cmd(&mut s, "summon minecraft:armor_stand 1.5 64 1.5");
    assert_eq!(cmd(&mut s, "spreadplayers 8 8 0 1 false @e[type=minecraft:armor_stand]"), "Spread 1 player(s) around 8.5, 8.5 with an average distance of 0.00 blocks apart");
    let m = s.ents.live().find(|m| m.kind.name() == "armor_stand").map(|m| m.pos);
    assert_eq!(m, Some([8.5, 65.0, 8.5]), "on the slab (getSpawnY: the first non-air block under two air blocks)");
    assert_eq!(cmd(&mut s, "spreadplayers 8 8 0 1 false @e[type=minecraft:zombie]"), "No entity was found");
    assert_eq!(cmd(&mut s, "spreadplayers 8 8 0 0.5 false A"), "Float must not be less than 1.0, found 0.5");
    assert_eq!(cmd(&mut s, "spreadplayers 8 8 0 1 under -100 false A"), "Invalid maxHeight -100; expected higher than world minimum -64");
}

#[test]
fn fid094_selector_sees_mobs() {
    let mut s = world();
    cmd(&mut s, "summon minecraft:zombie 4.5 64 4.5");
    cmd(&mut s, "summon minecraft:zombie 12.5 64 12.5");
    cmd(&mut s, "summon minecraft:cow 6.5 64 6.5");
    assert_eq!(cmd(&mut s, "execute if entity @e[type=minecraft:zombie]"), "Test passed, count: 2");
    assert_eq!(cmd(&mut s, "execute if entity @e[type=!minecraft:player]"), "Test passed, count: 3");
    assert_eq!(cmd(&mut s, "execute if entity @e"), "Test passed, count: 4");
    assert_eq!(cmd(&mut s, "execute positioned 4 64 4 if entity @e[type=zombie,distance=..3]"), "Test passed, count: 1");
    assert_eq!(cmd(&mut s, "execute if entity @e[type=zombie,x=12,y=64,z=12,distance=2..]"), "Test passed, count: 1");
    assert_eq!(cmd(&mut s, "execute unless entity @e[type=minecraft:skeleton]"), "Test passed");
    assert_eq!(cmd(&mut s, "execute positioned 13 64 13 run kill @e[type=zombie,limit=1,sort=nearest]"), "Killed Zombie");
    let left: Vec<[f64; 3]> = s.ents.live().filter(|m| m.kind.name() == "zombie" && !m.dead).map(|m| m.pos).collect();
    assert_eq!(left, vec![[4.5, 64.0, 4.5]]);
    assert_eq!(cmd(&mut s, "kill @e[type=minecraft:cow]"), "Killed Cow");
    assert_eq!(cmd(&mut s, "kill @e[type=minecraft:cow]"), "No entity was found");
}

#[test]
fn fid094_execute_at_forks_over_mobs() {
    let mut s = world();
    cmd(&mut s, "summon minecraft:armor_stand 2.5 64 2.5");
    cmd(&mut s, "summon minecraft:armor_stand 6.5 64 3.5");
    cmd(&mut s, "execute at @e[type=minecraft:armor_stand] run setblock ~ ~ ~ minecraft:gold_block");
    assert_eq!(s.name_at([2, 64, 2]), "gold_block");
    assert_eq!(s.name_at([6, 64, 3]), "gold_block");
    // execute as a mob: @s is the mob
    assert_eq!(cmd(&mut s, "execute as @e[type=armor_stand,x=6,y=64,z=3,distance=..1] if entity @s[type=armor_stand]"), "Test passed, count: 1");
}

#[test]
fn fid094_new_world_day_time() {
    let dir = std::env::temp_dir().join(format!("fid094-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let root = dir.display().to_string();
    assert_eq!(crate::serve::world_day_time(&root), 0, "no level.dat: a new world");
    let lvl = comp(vec![("Data", comp(vec![("LevelName", N::Str("f".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&lvl))).expect("level.dat");
    assert_eq!(crate::serve::world_day_time(&root), 0, "level.dat without DayTime");
    let lvl = comp(vec![("Data", comp(vec![("DayTime", N::Long(7562)), ("Time", N::Long(7562))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&lvl))).expect("level.dat");
    assert_eq!(crate::serve::world_day_time(&root), 7562, "a saved world keeps its time");
    let _ = std::fs::remove_dir_all(&dir);
}
