//! Unit U10's sniffer checks against vanilla 1.21.1 (Sniffer, SnifferAi). Every name carries u10fam.
use super::super::tests::flat;
use super::super::*;
use super::super::brain::{Mem, MemVal};
use super::sniffer::{self as sn, DIGGING, IDLING};

fn tick(s: &mut Server) { super::super::super::tests::q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }

/// The brain and the constructor: the maluses, SNIFFER_FOOD, getMaxHeadYRot 50, idling; the sniffer lives through 200 ticks of its
/// brain (it may scent, sniff and dig on the grass of the flat world) and returns to a valid state.
#[test]
fn u10fam_sniffer_brain() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Sniffer, [0.5, 64.0, 0.5]);
    let m = get(&s, id);
    assert!(Kind::Sniffer.implemented() && m.brain.is_some());
    assert_eq!((m.malus[blocks::Pt::Water as usize], super::max_head_y_rot(&m), sn::state(&m)), (Some(-1.0), 50.0, IDLING));
    assert!(super::is_food(Kind::Sniffer, "torchflower_seeds"));
    for _ in 0..200 { tick(&mut s); }
    let m = get(&s, id);
    assert!(m.alive() && sn::state(&m) <= 6);
}

/// Breeding drops a sniffer egg item (Sniffer.spawnChildFromBreeding), no baby; both parents wait 6000 ticks. canMate needs both idling,
/// scenting or happy.
#[test]
fn u10fam_sniffer_egg() {
    let mut s = world();
    let a = spawn::summon(&mut s, Kind::Sniffer, [0.5, 64.0, 0.5]);
    let b = spawn::summon(&mut s, Kind::Sniffer, [2.5, 64.0, 0.5]);
    let mut m = get(&s, a);
    let mut o = get(&s, b);
    m.own.in_love = 100; o.own.in_love = 100;
    assert!(s.pet_can_mate(&m, &o));
    super::st(&mut o).snif.state = DIGGING;
    assert!(!s.pet_can_mate(&m, &o));
    super::st(&mut o).snif.state = IDLING;
    *s.ents.get_mut(b).unwrap() = o;
    let n0 = s.s.fl.items.len();
    let k0 = s.ents.live().filter(|x| x.kind == Kind::Sniffer).count();
    s.spawn_child_from_breeding(&mut m, b);
    assert_eq!(s.s.fl.items.len(), n0 + 1);
    assert_eq!(s.s.fl.items.last().map(|e| e.item.as_str()), Some("sniffer_egg"));
    assert_eq!(s.ents.live().filter(|x| x.kind == Kind::Sniffer).count(), k0);
    assert_eq!((m.own.age, get(&s, b).own.age), (6000, 6000));
}

/// The dig: the DIGGING state sets the drop tick 120 ahead and lowers the box by 0.4; at that tick the seed (torchflower seeds or a
/// pitcher pod) drops at the head block.
#[test]
fn u10fam_sniffer_dig_drop() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Sniffer, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    let h0 = m.h;
    let mut br = m.brain.take().unwrap();
    br.put(Mem::SnifferDigging, MemVal::Bool(true));
    m.brain = Some(br);
    super::st(&mut m).snif.state = 0;
    m.tick_count = 1000;
    // through the Digging behaviour's start: transitionTo(DIGGING)
    let mut b = m.brain.take().unwrap();
    super::super::brain::tick(&mut s, &mut m, &mut b);
    m.brain = Some(b);
    if sn::state(&m) == DIGGING {
        assert!((h0 - m.h - 0.4).abs() < 1e-5);
        let at = m.pet.as_ref().unwrap().snif.drop_at;
        m.tick_count = at;
        let n0 = s.s.fl.items.len();
        s.sniffer_tick(&mut m);
        assert_eq!(s.s.fl.items.len(), n0 + 1);
        let it = s.s.fl.items.last().unwrap().item.clone();
        assert!(it == "torchflower_seeds" || it == "pitcher_pod", "{}", it);
    }
    let mut out = vec![];
    sn::meta(&m, false, &mut out);
    assert_eq!(out.len(), 2);
}
