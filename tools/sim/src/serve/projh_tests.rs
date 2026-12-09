//! Unit h-proj's tests (`cargo test projh`): what a client is sent when a projectile or a dropped item is paired
//! (ServerEntity.addPairing / sendPairingData). The 1.21.1 client takes a spawned entity's motion ONLY from ClientboundSetEntityMotionPacket
//! (Entity.recreateFromPacket ignores the add packet's velocity), so a thrown snowball needs it in the pairing bundle (the owner's report:
//! "for a moment the velocity appeared to be 0 and it fell").
use super::tests::{cmd, q, world};
use crate::json::J;

/// The packets of player A (name, params) over `n` ticks after `first` (the answer of the request that started it).
fn run(s: &mut super::Server, first: J, n: usize) -> Vec<(String, J)> {
    let mut v: Vec<(String, J)> = vec![];
    let mut take = |a: &J, v: &mut Vec<(String, J)>| for p in a.get("out").arr() { if p.at(0).s() == "A" { v.push((p.at(1).s().to_string(), p.at(2).clone())); } };
    take(&first, &mut v);
    for _ in 0..n { let a = q(s, r#"{"op":"tick"}"#); take(&a, &mut v); }
    v
}
fn names(v: &[(String, J)]) -> Vec<&str> { v.iter().map(|p| p.0.as_str()).collect() }
fn at<'a>(v: &'a [(String, J)], name: &str) -> &'a J { &v.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("no {name}: {:?}", names(v))).1 }

/// A thrown snowball (SnowballItem.use: shootFromRotation 1.5, level.addFreshEntity) reaches the thrower as ONE bundle: the add packet, the
/// item stack (data) and the motion packet with the same velocity, in this order; the next motion packet comes only with sendChanges.
#[test]
fn projh_snowball_is_paired_as_a_bundle_with_its_motion() {
    let mut s = world();
    cmd(&mut s, "give A minecraft:snowball 4");
    q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"yaw":0,"pitch":-20,"ground":true}"#);
    let a = q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":1}"#);
    let v = run(&mut s, a, 3);
    let i = v.iter().position(|p| p.0 == "mob_spawn").expect("the snowball is spawned");
    assert_eq!(&names(&v)[i - 1..i + 4], ["bundle_delimiter", "mob_spawn", "entity_metadata", "entity_velocity", "bundle_delimiter"], "{:?}", names(&v));
    let (sp, m, vel) = (&v[i].1, &v[i + 1].1, &v[i + 2].1);
    assert_eq!(sp.get("type").s(), "snowball");
    assert_eq!(m.get("item").get("id").s(), "snowball");
    assert_eq!(m.get("item").get("n").i(), 1, "ThrowableItemProjectile.setItem keeps one");
    assert_eq!(vel.get("entityId").i(), sp.get("entityId").i());
    let (sv, mv) = (sp.get("velocity"), vel.get("velocity"));
    assert!(mv.get("z").i() > 8000, "1.5 blocks a tick ahead: {mv:?}");   // yaw 0 looks along +z
    for k in ["x", "y", "z"] { assert_eq!(sv.get(k).i(), mv.get(k).i()); }
    assert!(mv.get("y").i() > 0, "pitch -20 throws upward");
}

/// An egg and an experience bottle are entity types of their own with their own item (ThrowableItemProjectile.getDefaultItem); a thrown
/// splash potion carries its potion stack, as ThrowablePotionItem.use sets it.
#[test]
fn projh_egg_and_potion_pair_with_their_type_and_stack() {
    let mut s = world();
    cmd(&mut s, "give A minecraft:egg 2");
    cmd(&mut s, "give A minecraft:experience_bottle 2");
    q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"yaw":0,"pitch":0,"ground":true}"#);
    for (held, ty) in [(0, "egg"), (1, "experience_bottle")] {
        q(&mut s, &format!(r#"{{"op":"held","p":"A","slot":{held}}}"#));
        let a = q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":1}"#);
        let v = run(&mut s, a, 2);
        let sp = at(&v, "mob_spawn");
        assert_eq!(sp.get("type").s(), ty, "{:?}", names(&v));
        assert_eq!(at(&v, "entity_metadata").get("item").get("id").s(), ty);
        assert_eq!(at(&v, "entity_velocity").get("entityId").i(), sp.get("entityId").i());
    }
}

/// A dropped item (Q) is paired as a bundle with its stack and its motion (ItemEntity tracks deltas): the tossed stack leaves the player
/// moving, so the motion is not zero.
#[test]
fn projh_dropped_item_is_paired_as_a_bundle_with_its_motion() {
    let mut s = world();
    cmd(&mut s, "give A minecraft:cobblestone 5");
    q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"yaw":0,"pitch":0,"ground":true}"#);
    let a = q(&mut s, r#"{"op":"dig","p":"A","status":3,"x":0,"y":0,"z":0,"face":0}"#);
    let v = run(&mut s, a, 1);
    let i = v.iter().position(|p| p.0 == "spawn_entity").expect("the item is spawned");
    assert_eq!(&names(&v)[i - 1..i + 4], ["bundle_delimiter", "spawn_entity", "entity_metadata", "entity_velocity", "bundle_delimiter"], "{:?}", names(&v));
    assert!(v[i + 2].1.get("velocity").get("z").i() > 0, "{:?}", v[i + 2].1);
}

/// Kinds that do not track deltas (EntityType.trackDeltas: end crystals, evoker fangs, leash knots, paintings, item frames) get no motion packet.
#[test]
fn projh_track_deltas_follows_entity_type() {
    for k in ["snowball", "potion", "arrow", "trident", "tnt", "item", "falling_block", "fireball", "area_effect_cloud", "boat"] { assert!(super::Server::track_deltas(k), "{k}"); }
    for k in ["end_crystal", "evoker_fangs", "leash_knot", "painting", "item_frame", "glow_item_frame"] { assert!(!super::Server::track_deltas(k), "{k}"); }
}
