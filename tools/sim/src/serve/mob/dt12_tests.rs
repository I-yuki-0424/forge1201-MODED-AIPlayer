//! Unit DT12's checks against vanilla 1.21.1 (the last differences of the differential test, docs/proposed/fabric-engine/unit-DT12.md).
//! Every name carries dt12.
use super::super::tests::q;
use super::tests::flat;
use super::*;

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s }

/// MagmaCube.jumpFromGround: JUMP_STRENGTH (0.42 as a float) + size x 0.1 in floats; after the jump tick's gravity and drag the motion is
/// (0.52 - 0.08) x 0.98, the real server's 0.431199989700317 (n2_magma_cube). A slime's jump stays 0.42 (0.33319999363422365).
#[test]
fn dt12_magma_cube_jump_power() {
    for (k, want) in [(Kind::MagmaCube, 0.431199989700317), (Kind::Slime, 0.33319999363422365)] {
        let mut s = world();
        let id = spawn::summon(&mut s, k, [20.5, 64.0, 20.5]);
        if let Some(m) = s.ents.get_mut(id) { slime::set_size(m, 1, true); }
        let mut got = None;
        for _ in 0..40 { tick(&mut s); let v = s.ents.get(id).map_or(0.0, |m| m.vel[1]); if v > 0.1 { got = Some(v); break; } }
        let v = got.expect("no jump");
        assert!((v - want).abs() < 1e-12, "{k:?} {v}");
    }
}

/// SlimeMoveControl's first direction: 180 x yRot / PI of the constructor's yRot, which the DT runner fixes to 0 on both sides
/// (LivingEntity.<init>'s Math.random yaw, tools/dt-mod LivingYaw): a summoned slime's first hop goes to yaw 0 until a goal turns it.
#[test]
fn dt12_slime_move_control_starts_at_zero() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Slime, [20.5, 64.0, 20.5]);
    let m = s.ents.get(id).expect("slime");
    assert_eq!(m.cave.as_ref().map_or(0.0, |c| c.mv_yrot), 0.0);
    assert_eq!(m.yaw, 0.0);
}
