//! Unit SV2: Brain.serializeStart and the Brain codec (Brain.codec, ExpirableValue.codec, MemoryModuleType's codecs): a mob's `Brain`
//! tag holds `memories`, every registered memory whose type has a codec and whose value is present, as {value, ttl (only when it can
//! expire)}; loading sets them back through setMemoryInternal (registered types only; an empty collection erases). The villagers' home,
//! job_site, potential_job_site and meeting_point survive a save, so the POI tickets the saved PoiManager keeps taken stay theirs (released
//! when the memory goes, AcquirePoi not run again for a memory present), as in vanilla.
use super::mob::brain::{Brain, Exp, GPos, Mem, MemVal};
use crate::nbt::{comp, N};

/// The codec of a memory type (MemoryModuleType.register(name, codec)).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cdc { GlobalPos, Bool, Long, Int, Unit, Uuid, GlobalPosList, BlockPos }

/// Every memory type registered with a codec in 1.21.1 (MemoryModuleType), the rest are never saved.
pub const CODECS: &[(Mem, Cdc)] = &[
    (Mem::Home, Cdc::GlobalPos), (Mem::JobSite, Cdc::GlobalPos), (Mem::PotentialJobSite, Cdc::GlobalPos), (Mem::MeetingPoint, Cdc::GlobalPos),
    (Mem::GolemDetectedRecently, Cdc::Bool), (Mem::DangerDetectedRecently, Cdc::Bool), (Mem::LastSlept, Cdc::Long), (Mem::LastWoken, Cdc::Long),
    (Mem::LastWorkedAtPoi, Cdc::Long), (Mem::PlayDeadTicks, Cdc::Int), (Mem::TemptationCooldownTicks, Cdc::Int), (Mem::GazeCooldownTicks, Cdc::Int),
    (Mem::IsTempted, Cdc::Bool), (Mem::LongJumpCooldownTicks, Cdc::Int), (Mem::HasHuntingCooldown, Cdc::Bool), (Mem::RamCooldownTicks, Cdc::Int),
    (Mem::IsInWater, Cdc::Unit), (Mem::IsPregnant, Cdc::Unit), (Mem::IsPanicking, Cdc::Bool), (Mem::AngryAt, Cdc::Uuid), (Mem::UniversalAnger, Cdc::Bool),
    (Mem::AdmiringItem, Cdc::Bool), (Mem::AdmiringDisabled, Cdc::Bool), (Mem::HuntedRecently, Cdc::Bool), (Mem::RecentProjectile, Cdc::Unit),
    (Mem::IsSniffing, Cdc::Unit), (Mem::IsEmerging, Cdc::Unit), (Mem::RoarSoundDelay, Cdc::Unit), (Mem::DigCooldown, Cdc::Unit), (Mem::RoarSoundCooldown, Cdc::Unit),
    (Mem::SniffCooldown, Cdc::Unit), (Mem::TouchCooldown, Cdc::Unit), (Mem::VibrationCooldown, Cdc::Unit), (Mem::SonicBoomCooldown, Cdc::Unit),
    (Mem::SonicBoomSoundCooldown, Cdc::Unit), (Mem::SonicBoomSoundDelay, Cdc::Unit), (Mem::LikedPlayer, Cdc::Uuid), (Mem::LikedNoteblockPosition, Cdc::GlobalPos),
    (Mem::LikedNoteblockCooldownTicks, Cdc::Int), (Mem::ItemPickupCooldownTicks, Cdc::Int), (Mem::SnifferExploredPositions, Cdc::GlobalPosList),
    (Mem::BreezeJumpCooldown, Cdc::Unit), (Mem::BreezeShoot, Cdc::Unit), (Mem::BreezeShootCharging, Cdc::Unit), (Mem::BreezeShootRecovering, Cdc::Unit),
    (Mem::BreezeShootCooldown, Cdc::Unit), (Mem::BreezeJumpInhaling, Cdc::Unit), (Mem::BreezeJumpTarget, Cdc::BlockPos), (Mem::BreezeLeavingWater, Cdc::Unit),
];
const DIMS: [&str; 3] = ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"];

fn uuid_ints(u: u128) -> N { N::Ints((0..4).map(|i| (u >> (96 - 32 * i)) as u32 as i32).collect()) }
fn gpos_tag(g: &GPos) -> N { comp(vec![("dimension", N::Str(DIMS[(g.dim as usize).min(2)].into())), ("pos", N::Ints(g.pos.to_vec()))]) }
fn ints3(n: &N) -> Option<[i32; 3]> { match n { N::Ints(v) if v.len() == 3 => Some([v[0], v[1], v[2]]), _ => None } }
fn gpos_read(n: &N) -> Option<GPos> {
    let name = n.get("dimension")?.str();
    let dim = DIMS.iter().position(|d| *d == name)? as u8;
    Some(GPos { dim, pos: ints3(n.get("pos")?)? })
}

/// The codec's encoding of a value (None: the value is of a kind the codec cannot write, which a ported memory never holds).
fn encode(c: Cdc, v: &MemVal) -> Option<N> {
    Some(match (c, v) {
        (Cdc::GlobalPos, MemVal::Global(g)) => gpos_tag(g),
        (Cdc::Bool, MemVal::Bool(b)) => N::Byte(*b as i8),
        (Cdc::Bool, MemVal::Unit) => N::Byte(1),
        (Cdc::Long, MemVal::Long(x)) => N::Long(*x),
        (Cdc::Int, MemVal::Int(x)) => N::Int(*x),
        (Cdc::Unit, _) => N::Comp(vec![]),                                          // Unit.CODEC: an empty map
        (Cdc::Uuid, MemVal::Uuid(u)) => uuid_ints(*u),
        (Cdc::GlobalPosList, MemVal::Globals(v)) => N::List(v.iter().map(gpos_tag).collect()),
        (Cdc::BlockPos, MemVal::Pos(p)) => N::Ints(p.to_vec()),
        _ => return None,
    })
}
fn decode(c: Cdc, n: &N) -> Option<MemVal> {
    Some(match c {
        Cdc::GlobalPos => MemVal::Global(gpos_read(n)?),
        Cdc::Bool => MemVal::Bool(n.int() != 0),
        Cdc::Long => MemVal::Long(n.int()),
        Cdc::Int => MemVal::Int(n.int() as i32),
        Cdc::Unit => MemVal::Unit,
        Cdc::Uuid => match n { N::Ints(v) if v.len() == 4 => MemVal::Uuid(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => return None },
        Cdc::GlobalPosList => MemVal::Globals(n.list().iter().filter_map(gpos_read).collect()),
        Cdc::BlockPos => MemVal::Pos(ints3(n)?),
    })
}

/// LivingEntity.addAdditionalSaveData's `Brain` (Brain.serializeStart); a mob without a brain saves the empty one.
pub fn brain_tag(br: Option<&Brain>) -> N {
    let mut mems = vec![];
    if let Some(br) = br {
        for &(m, c) in CODECS {
            let Some(Some(Exp { v, ttl })) = &br.mem[m as usize] else { continue };
            let Some(val) = encode(c, v) else { continue };
            let mut e = vec![("value", val)];
            if *ttl != i64::MAX { e.push(("ttl", N::Long(*ttl))); }
            mems.push((format!("minecraft:{}", m.name()), comp(e)));
        }
    }
    comp(vec![("memories", N::Comp(mems))])
}

/// LivingEntity.readAdditionalSaveData's makeBrain(Dynamic of `Brain`): each saved memory with a codec back (a missing ttl never expires).
pub fn brain_read(br: &mut Brain, t: &N) {
    let Some(N::Comp(mems)) = t.get("memories") else { return };
    for (k, e) in mems {
        let name = k.strip_prefix("minecraft:").unwrap_or(k);
        let Some(&(m, c)) = CODECS.iter().find(|x| x.0.name() == name) else { continue };
        let Some(v) = e.get("value").and_then(|n| decode(c, n)) else { continue };
        let ttl = e.get("ttl").map_or(i64::MAX, |x| x.int());
        br.put_expiry(m, v, ttl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::mob::brain::{Act, Schedule};
    fn empty(mems: &[Mem]) -> Brain {
        let mut b = Brain { mem: vec![None; Mem::N], sensors: vec![], prios: vec![], schedule: Schedule::empty(), requirements: vec![], erase_on_stop: vec![],
            core: vec![], active: vec![], default: Act::Idle, last_schedule_update: -9999, after_tick: None, wants_item: None };
        for &m in mems { b.mem[m as usize] = Some(None); }
        b
    }
    /// The codecs' forms (GlobalPos {dimension, pos}, BOOL a byte, LONG, UUID four ints, Unit an empty map) and a round trip through a
    /// brain with the memories registered; ttl only on an expiring value.
    #[test]
    fn sv2_brain_memories_round_trip() {
        let mut d = empty(&[Mem::Home, Mem::JobSite, Mem::GolemDetectedRecently, Mem::LastSlept, Mem::AngryAt, Mem::IsPregnant, Mem::WalkTarget]);
        d.put(Mem::Home, MemVal::Global(GPos { dim: 0, pos: [6, 0, 4] }));
        d.put(Mem::JobSite, MemVal::Global(GPos { dim: 1, pos: [2, 0, 4] }));
        d.put_expiry(Mem::GolemDetectedRecently, MemVal::Bool(true), 599);
        d.put(Mem::LastSlept, MemVal::Long(13000));
        d.put(Mem::AngryAt, MemVal::Uuid(0x0000_0001_0000_0002_0000_0003_0000_0004));
        d.put(Mem::IsPregnant, MemVal::Unit);
        d.put(Mem::WalkTarget, MemVal::Pos([1, 2, 3]));                         // no codec: never saved
        let t = brain_tag(Some(&d));
        let m = t.get("memories").expect("memories");
        let home = m.get("minecraft:home").expect("home");
        assert_eq!(home.get("value").and_then(|v| v.get("dimension")).map(|x| x.str()), Some("minecraft:overworld"));
        assert!(matches!(home.get("value").and_then(|v| v.get("pos")), Some(N::Ints(v)) if v == &vec![6, 0, 4]));
        assert!(home.get("ttl").is_none());
        let g = m.get("minecraft:golem_detected_recently").expect("golem");
        assert!(matches!(g.get("value"), Some(N::Byte(1))) && matches!(g.get("ttl"), Some(N::Long(599))));
        assert!(matches!(m.get("minecraft:angry_at").and_then(|v| v.get("value")), Some(N::Ints(v)) if v == &vec![1, 2, 3, 4]));
        assert!(matches!(m.get("minecraft:is_pregnant").and_then(|v| v.get("value")), Some(N::Comp(v)) if v.is_empty()));
        assert!(m.get("minecraft:walk_target").is_none());
        let mut e = empty(&[Mem::Home, Mem::JobSite, Mem::GolemDetectedRecently, Mem::LastSlept, Mem::AngryAt, Mem::IsPregnant]);
        brain_read(&mut e, &t);
        assert!(matches!(e.get(Mem::JobSite), Some(MemVal::Global(GPos { dim: 1, pos: [2, 0, 4] }))));
        assert_eq!(e.ttl(Mem::GolemDetectedRecently), 599);
        assert_eq!(e.ttl(Mem::Home), i64::MAX);
        assert!(matches!(e.get(Mem::AngryAt), Some(MemVal::Uuid(0x0000_0001_0000_0002_0000_0003_0000_0004))));
        // an unregistered memory is not set (setMemoryInternal)
        let mut f = empty(&[Mem::Home]);
        brain_read(&mut f, &t);
        assert!(f.get(Mem::JobSite).is_none() && f.get(Mem::Home).is_some());
    }
}
