//! Unit DT14's checks of the hanging entities and the armour stand against vanilla 1.21.1 (the real server's values where a scenario
//! of tools/sim/dt gave them).
use super::*;
use crate::json;
use crate::serve::dt::run_one;

fn run(sc: &str) -> Vec<J> { run_one(crate::serve::tests::d(), &json::parse(sc).unwrap()).get("steps").arr().to_vec() }
fn ents<'a>(st: &'a J, ty: &str) -> Vec<&'a J> { st.get("entities").arr().iter().filter(|e| e.get("type").s() == ty).collect() }
fn f3(e: &J, k: &str) -> Vec<f64> { e.get("nbt").get(k).arr().iter().map(|v| v.f()).collect() }
fn hang(kind: HK, pos: [i32; 3], dir: usize, variant: usize) -> Hang {
    Hang { id: 1, uuid: 0, kind, pos, dir, variant, item: None, rot: 0, drop: 1.0, fixed: false, invisible: false, check: 0, fire: -1, air: 300, removed: false, rng: JRandom::new(0), dirty: false }
}

/// ItemFrame / Painting.calculateBoundingBox: the position is the box's centre; the rotation by setDirection.
#[test]
fn dt14_hanging_boxes_and_rotations() {
    let h = hang(HK::Frame, [1, 1, 1], 3, 0);
    assert_eq!(h.at(), [1.5, 1.5, 1.03125]);
    assert_eq!(h.rot_yx(), (0.0, 0.0));
    let up = hang(HK::Frame, [2, 0, 2], 1, 0);
    assert_eq!(up.at(), [2.5, 0.03125, 2.5]);
    assert_eq!(up.rot_yx(), (0.0, -90.0));
    assert_eq!(hang(HK::Frame, [0, 0, 0], 4, 0).rot_yx(), (90.0, 0.0));
    let bs = VARIANTS.iter().position(|v| v.0 == "burning_skull").unwrap();
    assert_eq!(hang(HK::Painting, [4, 1, 1], 3, bs).at(), [5.0, 2.0, 1.03125]);
    // a 1 x 2 painting facing west: no horizontal offset, half a block up
    let w = VARIANTS.iter().position(|v| v.0 == "wanderer").unwrap();
    assert_eq!(hang(HK::Painting, [3, 1, 3], 4, w).at(), [3.96875, 2.0, 3.5]);
}

/// The variants' registry ids (alphabetical) and Registry.getAny.
#[test]
fn dt14_painting_variant_ids() {
    assert_eq!(VARIANTS.len(), 50);
    assert_eq!(VARIANTS[default_variant()].0, "alban");
    assert_eq!(variant_net_id(default_variant()), 0);
    let z = VARIANTS.iter().position(|v| v.0 == "wither").unwrap();
    assert_eq!(variant_net_id(z), 49);
    assert_eq!((two_d(3), two_d(4), two_d(2), two_d(5)), (0, 1, 2, 3));
    for d in 2..6 { assert_eq!(from_2d(two_d(d)), d); }
}

/// The real server, seed 1 (n2_place_hanging): the frame's place, the painting's variant drawn among the five 4 x 4 ones with its random,
/// the armour stand falling for a tick (Motion -0.0784, not on the ground yet) and landing after.
#[test]
fn dt14_place_hanging_as_the_real_server() {
    let st = run(r#"{"id":"t","box":[0,-1,0,7,4,7],"setup":["fill 0 0 0 7 3 0 minecraft:stone"],"steps":[
        {"use_on":{"item":"minecraft:item_frame","pos":[1,1,0],"face":"south","player":[1.5,0,2.5],"yaw":180}},
        {"use_on":{"item":"minecraft:painting","pos":[4,1,0],"face":"south","player":[4.5,0,2.5],"yaw":180}},
        {"use_on":{"item":"minecraft:armor_stand","pos":[6,-1,4],"face":"up","player":[6.5,0,6.5],"yaw":180}},{"ticks":1},{"ticks":20}]}"#);
    let fr = ents(&st[1], "minecraft:item_frame");
    assert_eq!(fr.len(), 1);
    assert_eq!(f3(fr[0], "Pos"), vec![1.5, 1.5, 1.03125]);
    assert_eq!(fr[0].get("nbt").get("Facing").i(), 3);
    let p = ents(&st[2], "minecraft:painting");
    assert_eq!(p[0].get("nbt").get("variant").s(), "minecraft:burning_skull");
    assert_eq!(f3(p[0], "Pos"), vec![5.0, 2.0, 1.03125]);
    let a = ents(&st[3], "minecraft:armor_stand");
    assert_eq!(f3(a[0], "Pos"), vec![6.5, 0.0, 4.5]);
    assert!(a[0].get("nbt").get("attributes").arr().is_empty());
    assert!(a[0].get("nbt").get("CanPickUpLoot").is_null(), "no Mob keys");
    let a = ents(&st[4], "minecraft:armor_stand");
    assert_eq!(f3(a[0], "Motion")[1], -0.0784000015258789);
    assert_eq!(a[0].get("nbt").get("OnGround").i(), 0);
    assert_eq!(ents(&st[5], "minecraft:armor_stand")[0].get("nbt").get("OnGround").i(), 1);
}

/// ItemFrame.interact: the item in, then the rotation steps (8 wraps to 0); a hit drops the item, the second breaks the frame (frame item);
/// the comparator behind the wall reads rotation + 1.
#[test]
fn dt14_frame_item_rotation_hits_and_comparator() {
    let st = run(r#"{"id":"t","box":[0,-1,0,6,3,6],"setup":["setblock 2 0 2 minecraft:stone","setblock 2 0 3 minecraft:comparator[facing=north]"],"steps":[
        {"use_on":{"item":"minecraft:item_frame","pos":[2,0,2],"face":"north","player":[2.5,0,0.5]}},
        {"interact":{"item":"minecraft:diamond","target":"minecraft:item_frame","player":[2.5,0,0.5]}},
        {"interact":{"target":"minecraft:item_frame","player":[2.5,0,0.5]}},{"ticks":4},
        {"attack":{"target":"minecraft:item_frame","player":[2.5,0,0.5]}},{"ticks":4},
        {"attack":{"target":"minecraft:item_frame","player":[2.5,0,0.5]}}]}"#);
    let fr = ents(&st[2], "minecraft:item_frame");
    assert_eq!(fr[0].get("nbt").get("Item").get("id").s(), "minecraft:diamond");
    assert_eq!(fr[0].get("nbt").get("ItemRotation").i(), 0);
    assert_eq!(ents(&st[3], "minecraft:item_frame")[0].get("nbt").get("ItemRotation").i(), 1);
    assert!(st[4].get("bes").get("2,0,3").get("OutputSignal").i() == 2, "{}", st[4].get("bes").dump());
    assert!(ents(&st[5], "minecraft:item_frame")[0].get("nbt").get("Item").is_null());
    assert_eq!(ents(&st[5], "minecraft:item")[0].get("nbt").get("Item").get("id").s(), "minecraft:diamond");
    assert!(ents(&st[7], "minecraft:item_frame").is_empty());
    assert!(ents(&st[7], "minecraft:item").iter().any(|e| e.get("nbt").get("Item").get("id").s() == "minecraft:item_frame"));
}

/// BlockAttachedEntity.tick: the support is asked on the 101st tick; a fixed frame stays.
#[test]
fn dt14_frame_falls_off_on_the_hundred_and_first_tick() {
    let st = run(r#"{"id":"t","box":[0,-1,0,6,3,6],"setup":["setblock 2 0 2 minecraft:stone","summon minecraft:item_frame 2 0 1 {Facing:2b,Fixed:1b}"],"steps":[
        {"use_on":{"item":"minecraft:item_frame","pos":[2,0,2],"face":"south","player":[2.5,0,4.5]}},{"run":["setblock 2 0 2 minecraft:air"]},
        {"ticks":100},{"ticks":1}]}"#);
    assert_eq!(ents(&st[3], "minecraft:item_frame").len(), 2);
    assert_eq!(ents(&st[4], "minecraft:item_frame").len(), 1, "the fixed one stays");
    assert_eq!(ents(&st[4], "minecraft:item_frame")[0].get("nbt").get("Fixed").i(), 1);
}

/// The clients see a frame as ClientboundAddEntityPacket at its block with data = the facing, its item and rotation as entity data.
#[test]
fn dt14_frame_packets() {
    let mut s = crate::serve::dt::world(crate::serve::tests::d());
    let q = crate::serve::tests::q;
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    q(&mut s, "{\"op\":\"cmd\",\"line\":\"setblock 9 0 9 minecraft:stone\"}");
    q(&mut s, "{\"op\":\"cmd\",\"line\":\"summon minecraft:item_frame 9 0 8 {Facing:2b,Item:{id:\\\"minecraft:apple\\\",count:1},ItemRotation:3b}\"}");
    let a = q(&mut s, r#"{"op":"tick"}"#);
    let out = a.get("out").arr();
    let sp = out.iter().find(|p| p.at(1).s() == "mob_spawn" && p.at(2).get("type").s() == "item_frame").expect("spawn");
    let b = sp.at(2);
    assert_eq!((b.get("x").f(), b.get("y").f(), b.get("z").f(), b.get("data").i()), (9.0, 0.0, 8.0, 2));
    assert_eq!(b.get("yaw").i(), (180.0f32 * 256.0 / 360.0) as i64 as i8 as i64);
    assert!(out.iter().any(|p| p.at(1).s() == "entity_metadata" && p.at(2).get("item").get("id").s() == "apple"));
    assert!(out.iter().any(|p| p.at(1).s() == "mob_meta" && p.at(2).get("metadata").arr().iter().any(|m| m.at(0).i() == 9 && m.at(2).i() == 3)));
    q(&mut s, "{\"op\":\"cmd\",\"line\":\"setblock 9 0 9 minecraft:air\"}");
    let mut gone = false;
    for _ in 0..102 { let a = q(&mut s, r#"{"op":"tick"}"#); gone |= a.get("out").arr().iter().any(|p| p.at(1).s() == "entity_destroy"); }
    assert!(gone, "the frame that fell off leaves the client");
}

/// The painting's entity data: the variant as the codec names it (width, height, assetId).
#[test]
fn dt14_painting_variant_packet() {
    let bs = VARIANTS.iter().position(|v| v.0 == "burning_skull").unwrap();
    let m = hang_meta(&hang(HK::Painting, [0, 0, 0], 3, bs), true);
    let (n, j) = &m[0];
    assert_eq!(*n, "mob_meta");
    let e = &j.get("metadata").arr()[0];
    assert_eq!((e.at(0).i(), e.at(1).s()), (8, "painting_variant"));
    assert_eq!((e.at(2).get("width").i(), e.at(2).get("height").i(), e.at(2).get("assetId").s()), (4, 4, "minecraft:burning_skull"));
    assert!(hang_meta(&hang(HK::Painting, [0, 0, 0], 3, default_variant()), true).is_empty());
}

/// ArmorStand.hurt: the first hit wobbles it, a second within 5 ticks breaks it (the item, then the armour at the block above).
#[test]
fn dt14_stand_hits_and_equipment() {
    let st = run(r#"{"id":"t","box":[0,-1,0,6,4,6],"setup":["summon minecraft:armor_stand 2 0 2 {ShowArms:1b}"],"steps":[
        {"interact":{"item":"minecraft:iron_helmet","target":"minecraft:armor_stand","player":[2.5,0,4.0],"at":[0,1.8,0]}},
        {"interact":{"item":"minecraft:stick","target":"minecraft:armor_stand","player":[2.5,0,4.0],"at":[0,1.0,0]}},
        {"attack":{"target":"minecraft:armor_stand","player":[2.5,0,4.0]}},{"ticks":10},
        {"attack":{"target":"minecraft:armor_stand","player":[2.5,0,4.0]}},
        {"attack":{"target":"minecraft:armor_stand","player":[2.5,0,4.0]}}]}"#);
    let a = ents(&st[1], "minecraft:armor_stand");
    assert_eq!(a[0].get("nbt").get("ArmorItems").arr()[3].get("id").s(), "minecraft:iron_helmet");
    assert_eq!(ents(&st[2], "minecraft:armor_stand")[0].get("nbt").get("HandItems").arr()[0].get("id").s(), "minecraft:stick");
    assert_eq!(ents(&st[3], "minecraft:armor_stand").len(), 1);
    assert_eq!(ents(&st[5], "minecraft:armor_stand").len(), 1, "10 ticks later: a wobble again");
    assert!(ents(&st[6], "minecraft:armor_stand").is_empty());
    let items: Vec<&str> = ents(&st[6], "minecraft:item").iter().map(|e| e.get("nbt").get("Item").get("id").s()).collect();
    assert_eq!(items, vec!["minecraft:armor_stand", "minecraft:stick", "minecraft:iron_helmet"]);
}
