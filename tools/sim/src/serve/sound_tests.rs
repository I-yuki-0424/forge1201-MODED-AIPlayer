//! Unit h-sound (TASK-20261208-094): the sound registry order and the sounds a container makes (sound.rs, components.rs openers).
use super::tests::{cmd, q, world};
use super::Server;
use crate::json::J;

fn sounds(a: &J) -> Vec<J> { a.get("out").arr().iter().filter(|p| p.at(1).s() == "sound_effect").map(|p| p.at(2).clone()).collect() }
fn use_on(s: &mut Server, x: i32, seq: i32) -> J {
    q(s, &format!(r#"{{"op":"use_on","p":"A","hand":0,"x":{},"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":{}}}"#, x, seq))
}
fn close(s: &mut Server) -> J {
    let id = s.players[0].open.as_ref().map_or(0, |o| o.id);
    q(s, &format!(r#"{{"op":"close","p":"A","win":{}}}"#, id))
}

/// The indices vanilla 1.21.1's own registry has (data report registries.json, minecraft:sound_event, 1611 entries): the client resolves a
/// ClientboundSoundPacket / ClientboundExplodePacket holder by them, so one shifted index plays another file (the creeper's "sparkling" boom).
#[test]
fn soundh_registry_ids_match_vanilla() {
    use crate::sounds::{sound_id, SOUNDS};
    assert_eq!(SOUNDS.len(), 1611);
    for (name, id) in [("entity.allay.ambient_with_item", 0), ("block.barrel.close", 128), ("block.barrel.open", 129), ("block.chest.close", 300), ("block.chest.open", 302),
        ("entity.creeper.primed", 374), ("block.ender_chest.open", 467), ("entity.generic.explode", 576), ("entity.player.levelup", 1114), ("event.raid.horn", 1152),
        ("block.shulker_box.open", 1241)] {
        assert_eq!(sound_id(name), Some(id), "{name}");
        assert_eq!(sound_id(&format!("minecraft:{name}")), Some(id));
        assert_eq!(SOUNDS[id as usize], name);
    }
    assert_eq!(sound_id("no.such.sound"), None);
    let mut seen = std::collections::HashSet::new();
    assert!(SOUNDS.iter().all(|n| seen.insert(*n)), "a name twice");
}

/// ChestBlockEntity.playSound: a single chest opened and closed plays chest.open / chest.close for everyone near it (BLOCKS, volume 0.5) at its
/// centre, the pitch the next `level.random.nextFloat() * 0.1F + 0.9F`; a double chest plays once, from the RIGHT half, at the middle.
#[test]
fn soundh_chest_open_and_close_play_sounds() {
    let mut s = world();
    cmd(&mut s, "setblock 1 64 0 minecraft:chest[facing=south]");
    let mut r = s.s.rt.random.clone();
    let want = r.next_float() * 0.1f32 + 0.9f32;
    let a = use_on(&mut s, 1, 3);
    let v = sounds(&a);
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].get("sound").s(), "block.chest.open");
    assert_eq!((v[0].get("x").f(), v[0].get("y").f(), v[0].get("z").f()), (1.5, 64.5, 0.5));
    assert_eq!((v[0].get("soundCategory").i(), v[0].get("volume").f()), (4, 0.5));
    assert_eq!(v[0].get("pitch").f() as f32, want);
    let a = close(&mut s);
    let v = sounds(&a);
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].get("sound").s(), "block.chest.close");
    // a double chest (facing south: the right half is at the lower x): one sound, half way between the halves
    cmd(&mut s, "setblock 3 64 0 minecraft:chest[facing=south,type=right]");
    cmd(&mut s, "setblock 4 64 0 minecraft:chest[facing=south,type=left]");
    let a = use_on(&mut s, 4, 4);
    let v = sounds(&a);
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].get("sound").s(), "block.chest.open");
    assert_eq!((v[0].get("x").f(), v[0].get("z").f()), (4.0, 0.5));
}

/// BarrelBlockEntity.playSound: half a block out of the facing side; and a player beyond 16 blocks hears nothing (PlayerList.broadcast).
#[test]
fn soundh_barrel_sound_is_offset_and_ranged() {
    let mut s = world();
    cmd(&mut s, "setblock 1 64 0 minecraft:barrel[facing=up]");
    let a = use_on(&mut s, 1, 3);
    let v = sounds(&a);
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].get("sound").s(), "block.barrel.open");
    assert_eq!((v[0].get("x").f(), v[0].get("y").f(), v[0].get("z").f()), (1.5, 65.0, 0.5));
    // a sound 20 blocks away reaches nobody; at 15 it does
    s.play_sound(None, [20.5, 64.5, 0.5], "block.chest.open", 4, 0.5, 1.0);
    assert!(s.out.iter().all(|p| p.at(1).s() != "sound_effect" || p.at(2).get("x").f() != 20.5));
    s.out.clear();
    s.play_sound(None, [15.5, 64.5, 0.5], "block.chest.open", 4, 0.5, 1.0);
    assert_eq!(s.out.iter().filter(|p| p.at(1).s() == "sound_effect").count(), 1);
    s.out.clear();
    s.play_sound(Some(0), [1.5, 64.5, 0.5], "block.chest.open", 4, 0.5, 1.0);
    assert!(s.out.is_empty(), "the excluded player hears it from the client side");
}
