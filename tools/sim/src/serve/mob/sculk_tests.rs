//! Unit U15's checks of the sculk catalyst and the sculk spreader against vanilla 1.21.1 (docs/proposed/fabric-engine/unit-U15.md).
use super::super::tests::flat;
use super::super::{Kind, Server, Src};
use super::*;

fn put_state(s: &mut Server, p: P, name: &str, props: &[(&str, &str)]) -> u16 {
    let mut st = s.d.bid(name);
    for (k, v) in props { st = crate::redstone::with(&s.d, st, k, v); }
    s.s.set(p[0], p[1], p[2], st);
    st
}
fn zombie(s: &mut Server, x: f64, z: f64) -> i32 { let mut m = s.new_mob(Kind::Zombie, [x, 64.0, z], 0.0); m.ground = true; m.baby = false; m.equip = Default::default(); m.hurt_by_player_time = 100; s.add_mob(m) }
fn kill(s: &mut Server, id: i32) { s.hurt_mob_id(id, 1000.0, Src::env("generic_kill")); }
fn orbs(s: &Server) -> usize { s.ents.thrown.orbs.iter().filter(|o| !o.removed).count() }

/// CatalystListener: a zombie dying 3 blocks away gives its 5 experience to the catalyst as one cursor at the death position + 0.5 up,
/// drops no orbs (skipDropExperience) and the catalyst blooms; the scheduled tick 8 later clears BLOOM.
#[test]
fn u15fam_catalyst_takes_a_death_and_blooms() {
    let mut s = flat(3);
    put_state(&mut s, [3, 63, 0], "sculk_catalyst", &[]);
    let id = zombie(&mut s, 0.5, 0.5);
    kill(&mut s, id);
    assert_eq!(orbs(&s), 0, "the catalyst consumed the experience");
    let sp = s.ents.sculk.spreaders.get(&[3, 63, 0]).expect("cursors");
    assert_eq!(sp.cursors, vec![Cursor::new([0, 64, 0], 5)]);
    let st = s.s.blk(3, 63, 0).unwrap();
    assert_eq!(crate::redstone::pr(&s.d, st, "bloom"), "true");
    catalyst_tick(&mut s.s, [3, 63, 0], st);
    assert_eq!(crate::redstone::pr(&s.d, s.s.blk(3, 63, 0).unwrap(), "bloom"), "false");
}
/// Without a catalyst, and with one 9 blocks away (outside its listener radius 8), the zombie's experience drops as orbs.
#[test]
fn u15fam_no_catalyst_in_range_drops_orbs() {
    let mut s = flat(3);
    let id = zombie(&mut s, 0.5, 0.5);
    kill(&mut s, id);
    assert!(orbs(&s) > 0);
    let mut s = flat(3);
    put_state(&mut s, [9, 64, 0], "sculk_catalyst", &[]);
    let id = zombie(&mut s, 0.5, 0.5);
    kill(&mut s, id);
    assert!(orbs(&s) > 0);
    assert!(s.ents.sculk.spreaders.is_empty());
}
/// shouldDropExperience: a baby cow's death is consumed and blooms the catalyst, but gives no cursor.
#[test]
fn u15fam_a_baby_feeds_no_cursor() {
    let mut s = flat(3);
    put_state(&mut s, [2, 63, 0], "sculk_catalyst", &[]);
    let mut m = s.new_mob(Kind::Cow, [0.5, 64.0, 0.5], 0.0);
    m.baby = true;
    let id = s.add_mob(m);
    kill(&mut s, id);
    assert!(s.ents.sculk.spreaders.is_empty());
    assert_eq!(crate::redstone::pr(&s.d, s.s.blk(2, 63, 0).unwrap(), "bloom"), "true");
}
/// The nearest catalyst takes the death (BY_DISTANCE order); the farther one sees the experience consumed and does nothing.
#[test]
fn u15fam_the_nearest_catalyst_wins() {
    let mut s = flat(3);
    put_state(&mut s, [-4, 63, 0], "sculk_catalyst", &[]);
    put_state(&mut s, [2, 63, 0], "sculk_catalyst", &[]);
    let id = zombie(&mut s, 0.5, 0.5);
    kill(&mut s, id);
    assert!(s.ents.sculk.spreaders.contains_key(&[2, 63, 0]));
    assert!(!s.ents.sculk.spreaders.contains_key(&[-4, 63, 0]));
    assert_eq!(crate::redstone::pr(&s.d, s.s.blk(-4, 63, 0).unwrap(), "bloom"), "false");
}
/// SculkSpreader.addCursors: charges of at most 1000 per cursor; at most 32 cursors. The two spreaders' constants.
#[test]
fn u15fam_cursors_split_and_cap() {
    let mut sp = Spreader::level();
    sp.add_cursors([0, 0, 0], 2500);
    assert_eq!(sp.cursors.iter().map(|c| c.charge).collect::<Vec<_>>(), vec![1000, 1000, 500]);
    for _ in 0..40 { sp.add_cursors([1, 0, 0], 1); }
    assert_eq!(sp.cursors.len(), 32);
    let w = Spreader::world_gen();
    assert_eq!((sp.growth_spawn_cost(), sp.no_growth_radius(), sp.charge_decay_rate(), sp.additional_decay_rate()), (10, 4, 10, 5));
    assert_eq!((w.growth_spawn_cost(), w.no_growth_radius(), w.charge_decay_rate(), w.additional_decay_rate()), (50, 1, 5, 10));
}
/// ChargeCursor.NON_CORNER_NEIGHBOURS in betweenClosedStream order; the tags of 1.21.1.
#[test]
fn u15fam_neighbours_and_tags() {
    let v = non_corner();
    assert_eq!(v.len(), 18);
    assert_eq!(&v[..4], &[[0, -1, -1], [-1, 0, -1], [0, 0, -1], [1, 0, -1]]);
    assert!(sculk_replaceable("stone") && sculk_replaceable("white_terracotta") && !sculk_replaceable("white_glazed_terracotta"));
    assert!(!sculk_replaceable("deepslate_bricks") && sculk_replaceable_world_gen("deepslate_bricks") && !sculk_replaceable("cobblestone"));
}
/// A cursor on air over stone: the same-space spreader puts a vein with its down face there, the vein turns the stone below into sculk
/// (one charge), and the cursor's next cell is a sculk block or vein beside it.
#[test]
fn u15fam_a_cursor_turns_stone_into_sculk() {
    let mut s = flat(3);
    put_state(&mut s, [5, 63, 5], "sculk_catalyst", &[]);
    s.ents.sculk.spreaders.insert([5, 63, 5], Spreader::level());
    s.ents.sculk.spreaders.get_mut(&[5, 63, 5]).unwrap().add_cursors([0, 64, 0], 5);
    s.catalyst_be_tick([5, 63, 5]);
    assert_eq!(s.s.name(0, 63, 0), "sculk");
    let sp = s.ents.sculk.spreaders.get(&[5, 63, 5]).expect("still charged");
    assert_eq!(sp.cursors.len(), 1);
    assert_eq!(sp.cursors[0].charge, 4);
    assert_eq!(sp.cursors[0].update_delay, 1);
    let n = s.s.name(sp.cursors[0].pos[0], sp.cursors[0].pos[1], sp.cursors[0].pos[2]).to_string();
    assert!(n == "sculk" || n == "sculk_vein" || sp.cursors[0].pos == [0, 64, 0], "{n} at {:?}", sp.cursors[0].pos);
    // run it out: every charge ends as sculk or decays; the cursor list empties and the catalyst's entry goes
    for _ in 0..400 { s.catalyst_be_tick([5, 63, 5]); }
    assert!(!s.ents.sculk.spreaders.contains_key(&[5, 63, 5]));
}
/// SculkVeinBlock.onDischarged: a face resting on sculk goes; a vein with no face left becomes air (water when waterlogged).
#[test]
fn u15fam_a_vein_on_sculk_discharges() {
    let mut s = flat(3);
    put_state(&mut s, [0, 63, 0], "sculk", &[]);
    let st = put_state(&mut s, [0, 64, 0], "sculk_vein", &[("down", "true")]);
    vein_discharged(&mut s.s, st, [0, 64, 0]);
    assert_eq!(s.s.name(0, 64, 0), "air");
    put_state(&mut s, [1, 63, 0], "sculk", &[]);
    let st = put_state(&mut s, [1, 64, 0], "sculk_vein", &[("down", "true"), ("waterlogged", "true")]);
    vein_discharged(&mut s.s, st, [1, 64, 0]);
    assert_eq!(s.s.name(1, 64, 0), "water");
    let st = put_state(&mut s, [3, 64, 0], "sculk_vein", &[("down", "true")]);
    vein_discharged(&mut s.s, st, [3, 64, 0]);
    assert_eq!(s.s.name(3, 64, 0), "sculk_vein", "a face on stone stays");
}
/// SculkBlock.canPlaceGrowth: air above and at most two sculk sensors or shriekers in the 9 x 3 x 9 box above; getDecayPenalty.
#[test]
fn u15fam_growth_room_and_decay_penalty() {
    let mut s = flat(3);
    assert!(can_place_growth(&s.s, [0, 63, 0]));
    put_state(&mut s, [2, 64, 2], "sculk_sensor", &[]);
    put_state(&mut s, [-3, 65, 1], "sculk_shrieker", &[]);
    assert!(can_place_growth(&s.s, [0, 63, 0]));
    put_state(&mut s, [4, 66, -4], "sculk_sensor", &[]);
    assert!(can_place_growth(&s.s, [0, 63, 0]), "y 66 is above the box");
    put_state(&mut s, [4, 65, -4], "sculk_sensor", &[]);
    assert!(!can_place_growth(&s.s, [0, 63, 0]));
    put_state(&mut s, [8, 64, 8], "stone", &[]);
    assert!(!can_place_growth(&s.s, [8, 63, 8]), "no air above");
    let sp = Spreader::level();
    assert_eq!(decay_penalty(&sp, [10, 0, 0], [0, 0, 0], 100), 4);
    assert_eq!(decay_penalty(&sp, [5, 0, 0], [0, 0, 0], 10), 1);
    assert_eq!(decay_penalty(&sp, [40, 0, 0], [0, 0, 0], 100), 50);
}
/// Object2IntOpenHashMap's order: every key once; one key alone; a second key whose slot is higher comes first.
#[test]
fn u15fam_level_event_order_follows_the_hash_map() {
    let keys: Vec<(P, i32)> = (0..30).map(|i| ([i, 64, -i], i)).collect();
    let o = hash_order(&keys);
    assert_eq!(o.len(), 30);
    for k in &keys { assert!(o.contains(k)); }
    assert_eq!(hash_order(&keys[..1]), vec![keys[0]]);
    let slot = |p: P| mix(pos_hash(p)) as u32 as usize & 31;
    let (a, b) = (keys[1], keys[2]);
    let first = if slot(a.0) > slot(b.0) { a } else { b };
    if slot(a.0) != slot(b.0) { assert_eq!(hash_order(&[a, b])[0], first); }
    assert_eq!(mix(0), 0);
    assert_eq!(pos_hash([1, 2, 3]), (2 + 3 * 31) * 31 + 1);
}
/// MultifaceSpreader with the vein's config: from a vein on the floor of an air pocket the same-plane spread reaches the floor beside it,
/// never onto sculk (stateCanBeReplaced) and never into a cell that already has that face.
#[test]
fn u15fam_veins_spread_on_the_same_plane() {
    let mut s = flat(3);
    let st = put_state(&mut s, [0, 64, 0], "sculk_vein", &[("down", "true")]);
    let n = spread_all(&mut s.s, &DEFAULT_SPREAD_ORDER, st, [0, 64, 0], false);
    assert_eq!(n, 4, "north, south, west, east on the floor");
    for c in [[1, 64, 0], [-1, 64, 0], [0, 64, 1], [0, 64, -1]] {
        let b = s.s.blk(c[0], c[1], c[2]).unwrap();
        assert!(s.s.name(c[0], c[1], c[2]) == "sculk_vein" && has_face(&s.s, b, 0), "{c:?}");
    }
    assert_eq!(spread_all(&mut s.s, &DEFAULT_SPREAD_ORDER, st, [0, 64, 0], false), 0, "already there");
}
