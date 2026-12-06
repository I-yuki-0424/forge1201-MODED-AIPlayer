//! Moving blocks push entities (unit DT9, docs/proposed/fabric-engine/unit-DT9.md): PistonMovingBlockEntity.moveCollidedEntities each tick
//! before the progress moves on (the collision-related state's boxes at the block's place, PistonMath.getMovementArea of the step, each
//! entity met moved min(movement, step) + 0.01 through Entity.move(MoverType.PISTON): limitPistonMovement's 0.51 per axis and game tick,
//! the pushing block not colliding (NOCLIP in the movement direction)); MovingPistonBlock.getCollisionShape for everything else that collides
//! (the moved state's shape at its progress).
//! Modelled for item entities (the entities the simulator holds). Not modelled: mobs and players pushed (the server's), slime blocks
//! launching entities, moveStuckEntities (honey and slime carrying), fixEntityWithinPistonBase, a retracting piston base's own shape.
use crate::redstone::Mover;
use crate::sim::{Sim, FACES};

type P = [i32; 3];

/// The movement direction (getMovementDirection: the facing when extending, else its opposite).
fn movement(m: &Mover) -> usize { if m.extending { m.dir } else { m.dir ^ 1 } }
/// moveByPositionAndProgress: a box of the moved state put at the cell, shifted by getExtendedProgress along the facing.
fn placed(m: &Mover, b: &[f64; 6]) -> [f64; 6] {
    let f = if m.extending { m.progress - 1.0 } else { 1.0 - m.progress } as f64;
    let o = [m.pos[0] as f64 + f * FACES[m.dir][0] as f64, m.pos[1] as f64 + f * FACES[m.dir][1] as f64, m.pos[2] as f64 + f * FACES[m.dir][2] as f64];
    [b[0] + o[0], b[1] + o[1], b[2] + o[2], b[3] + o[0], b[4] + o[1], b[5] + o[2]]
}
/// PistonMath.getMovementArea.
fn area(b: &[f64; 6], dir: usize, d: f64) -> [f64; 6] {
    let e = d * (FACES[dir][0] + FACES[dir][1] + FACES[dir][2]) as f64;
    let (f, g) = (e.min(0.0), e.max(0.0));
    match dir {
        4 => [b[0] + f, b[1], b[2], b[0] + g, b[4], b[5]], 5 => [b[3] + f, b[1], b[2], b[3] + g, b[4], b[5]],
        0 => [b[0], b[1] + f, b[2], b[3], b[1] + g, b[5]], 2 => [b[0], b[1], b[2] + f, b[3], b[4], b[2] + g],
        3 => [b[0], b[1], b[5] + f, b[3], b[4], b[5] + g], _ => [b[0], b[4] + f, b[2], b[3], b[4] + g, b[5]],
    }
}
/// getMovement: how far the step's box reaches into the entity's box.
fn reach(a: &[f64; 6], dir: usize, e: &[f64; 6]) -> f64 {
    match dir { 5 => a[3] - e[0], 4 => e[3] - a[0], 0 => e[4] - a[1], 3 => a[5] - e[2], 2 => e[5] - a[2], _ => a[4] - e[1] }
}
/// MovingPistonBlock.getCollisionShape of the cell's moving block (absolute boxes); none while NOCLIP is its movement direction.
pub fn moving_shape(s: &Sim, p: P) -> Vec<[f64; 6]> {
    let Some(m) = s.rs.movers.get(&p) else { return vec![] };
    if m.progress < 1.0 && s.rs.noclip == Some(movement(m)) { return vec![]; }
    crate::fluid::coll(&s.d, m.moved).iter().map(|b| { let a = placed(m, b); [a[0] - p[0] as f64, a[1] - p[1] as f64, a[2] - p[2] as f64, a[3] - p[0] as f64, a[4] - p[1] as f64, a[5] - p[2] as f64] }).collect()
}
/// PistonMovingBlockEntity.moveCollidedEntities(level, pos, f) for the item entities.
pub fn move_collided(s: &mut Sim, p: P, f: f32) {
    let Some(m) = s.rs.movers.get(&p) else { return };
    let (dir, d) = (movement(m), (f - m.progress) as f64);
    let boxes: Vec<[f64; 6]> = crate::fluid::coll(&s.d, m.moved).iter().map(|b| placed(m, b)).collect();
    if boxes.is_empty() { return; }
    let mut all = boxes[0];
    for b in &boxes[1..] { for k in 0..3 { all[k] = all[k].min(b[k]); all[k + 3] = all[k + 3].max(b[k + 3]); } }
    let a = area(&all, dir, d);
    let reachable = [a[0].min(all[0]), a[1].min(all[1]), a[2].min(all[2]), a[3].max(all[3]), a[4].max(all[4]), a[5].max(all[5])];
    let ids: Vec<u32> = s.fl.items.iter().filter(|e| e.n > 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), &reachable)).map(|e| e.id).collect();
    for id in ids {
        let Some(e) = s.fl.items.iter().find(|e| e.id == id) else { continue };
        let eb = crate::fluid::bbox(e.pos);
        let mut i: f64 = 0.0;
        for b in &boxes { let a3 = area(b, dir, d); if crate::fluid::meets(&a3, &eb) { i = i.max(reach(&a3, dir, &eb)); if i >= d { break; } } }
        if i <= 0.0 { continue; }
        let i = i.min(d) + 0.01;
        // moveEntityByPiston: NOCLIP set to the direction for the move
        s.rs.noclip = Some(dir);
        let v = [i * FACES[dir][0] as f64, i * FACES[dir][1] as f64, i * FACES[dir][2] as f64];
        crate::fluid::piston_move(s, id, v);
        s.rs.noclip = None;
    }
}
