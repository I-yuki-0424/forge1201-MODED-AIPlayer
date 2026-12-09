//! Unit h-place: the families whose placement walks BlockPlaceContext.getNearestLookingDirections instead of taking the clicked face
//! (StandingAndWallBlockItem with WallTorchBlock / WallSignBlock / WallBannerBlock, LadderBlock), and the scripted packet tests of what a
//! client with Tweakeroo's flexible placement sends to a vanilla server (PlacementTweaks.handleFlexibleBlockPlacement: a look packet with a
//! cardinal yaw, the use packet on the replaceable target cell itself with a rotated face and a hit point moved by whole blocks, the look back).
use super::place::{horiz, nearest_looking, opp};

type St = (String, Vec<(String, String)>);
fn p(v: &[(&str, &str)]) -> Vec<(String, String)> { v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }

/// Torches, signs, banners (StandingAndWallBlockItem.getPlacementState, attachment DOWN) and ladders (LadderBlock.getStateForPlacement).
/// None when `name` is of another family; Some(None) when the game places nothing. `solid(d)` / `sturdy(d, centre)`: the neighbour in d
/// (isSolid / isFaceSturdy towards the cell); `behind_ladder`: the clicked block is a ladder facing the clicked face. `yaw` is yRot
/// (getRotation of the standing sign), `head` yHeadRot (the looking order).
#[allow(clippy::too_many_arguments)]
pub fn placement_wall(name: &str, clicked: &str, replacing: bool, yaw: f64, head: f64, pitch: f64, solid: &dyn Fn(&str) -> bool, sturdy: &dyn Fn(&str, bool) -> bool, behind_ladder: bool) -> Option<Option<St>> {
    let looking = nearest_looking(head, pitch, clicked, replacing);
    if name == "ladder" {
        // LadderBlock: not against a ladder facing the clicked face (no stacking out of a wall); else the first horizontal looking direction
        // whose block carries it (canAttachTo: isFaceSturdy), facing away from it
        if !replacing && behind_ladder { return Some(None); }
        return Some(looking.iter().find(|d| horiz(d) && sturdy(d, false)).map(|d| (name.to_string(), p(&[("facing", opp(d))]))));
    }
    let torch = matches!(name, "torch" | "soul_torch" | "redstone_torch");
    let sign = (name.ends_with("_sign") && !name.ends_with("hanging_sign")) || (name.ends_with("_banner") && !name.ends_with("wall_banner"));
    if !torch && !sign { return None; }
    let wall_name = if torch { if name == "torch" { "wall_torch".to_string() } else { name.replace("_torch", "_wall_torch") } } else { name.replacen("_sign", "_wall_sign", 1).replacen("_banner", "_wall_banner", 1) };
    // the wall block's getStateForPlacement, computed once before the loop: the first horizontal looking direction it survives against
    // (WallTorchBlock.canSurvive: isFaceSturdy; WallSignBlock / WallBannerBlock: isSolid), facing away from it
    let wall = looking.iter().find(|d| horiz(d) && if torch { sturdy(d, false) } else { solid(d) }).map(|d| (wall_name.clone(), p(&[("facing", opp(d))])));
    for d in looking {
        if d == "up" { continue; }
        if d == "down" {
            // the standing block: TorchBlock.canSurvive (canSupportCenter below), SignBlock / BannerBlock (isSolid below); a standing sign or
            // banner turns to the player (RotationSegment.convertToSegment(getRotation() + 180))
            if torch && sturdy("down", true) { return Some(Some((name.to_string(), vec![]))); }
            if sign && solid("down") { let r = ((((yaw + 180.0) * 16.0 / 360.0) + 0.5).floor() as i64).rem_euclid(16).to_string(); return Some(Some((name.to_string(), vec![("rotation".to_string(), r)]))); }
        } else if wall.is_some() { return Some(wall); }
    }
    Some(None)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::super::Server;
    use crate::json::J;
    fn names(a: &J) -> Vec<String> { a.get("out").arr().iter().map(|p| p.at(1).s().to_string()).collect() }
    fn state(s: &Server, c: [i32; 3]) -> String {
        let b = s.s.blk(c[0], c[1], c[2]).unwrap_or(0);
        let mut v = s.d.props_of_state(b); v.sort();
        format!("{}{:?}", s.name_at(c), v.iter().map(|(k, x)| format!("{}={}", k, x)).collect::<Vec<_>>())
    }
    fn look(s: &mut Server, yaw: f64, pitch: f64) { q(s, &format!(r#"{{"op":"move","p":"A","yaw":{},"pitch":{},"ground":true}}"#, yaw, pitch)); }
    fn hold(s: &mut Server, item: &str) { cmd(s, "clear A"); cmd(s, &format!("give A minecraft:{} 8", item)); }
    /// ServerboundUseItemOnPacket: cell, face (DIRS index), cursor.
    fn use_on(s: &mut Server, c: [i32; 3], face: usize, cur: [f64; 3]) -> J {
        q(s, &format!(r#"{{"op":"use_on","p":"A","hand":0,"x":{},"y":{},"z":{},"face":{},"cx":{},"cy":{},"cz":{},"seq":1}}"#, c[0], c[1], c[2], face, cur[0], cur[1], cur[2]))
    }
    /// A at (0.5, 64, 0.5) on stone, looking (yaw, pitch) since the last tick (yHeadRot = yaw).
    fn ticked(yaw: f64, pitch: f64) -> Server {
        let mut s = world();
        look(&mut s, yaw, pitch);
        q(&mut s, r#"{"op":"tick"}"#);
        s
    }
    /// Tweakeroo's rotation mode (PlacementTweaks.tryPlaceBlock + handleFlexibleBlockPlacement): look packet with the cardinal yaw, the use
    /// packet on the air cell in front of the clicked top face with the face turned to a side, then the look back, all within one tick.
    /// The same-tick look counts for what reads yRot (stairs, logs by the face, repeaters, chests, hoppers by the face) but not for the
    /// looking order (pistons, observers): that reads yHeadRot, which only the player's next tick copies.
    #[test]
    fn placeh_tweakeroo_rotation_in_one_tick() {
        let cell = [1, 64, 0];
        let cur = [0.5, 0.0, 0.5]; // the hit point on the stone's top face, relative to the cell above it
        for (item, want) in [("oak_stairs", "facing=west"), ("oak_log", "axis=z"), ("repeater", "facing=east"), ("chest", "facing=east"), ("hopper", "facing=south"), ("oak_slab", "type=bottom")] {
            let mut s = ticked(0.0, 0.0);
            hold(&mut s, item);
            look(&mut s, 90.0, 0.0);
            let a = use_on(&mut s, cell, 2, cur);
            look(&mut s, 0.0, 0.0);
            assert_eq!(names(&a), ["block_change", "block_change"]);
            let st = state(&s, cell);
            assert!(st.contains(want) && st.contains(item.trim_start_matches("oak_")), "{}: {}", item, st);
        }
        for (item, same_tick, next_tick) in [("piston", "facing=north", "facing=east"), ("observer", "facing=south", "facing=west"), ("dispenser", "facing=north", "facing=east")] {
            let mut s = ticked(0.0, 0.0);
            hold(&mut s, item);
            look(&mut s, 90.0, 0.0);
            use_on(&mut s, cell, 2, cur);
            assert!(state(&s, cell).contains(same_tick), "{} placed in the tick of the look: {}", item, state(&s, cell));
            // the look kept through a tick: yHeadRot follows
            cmd(&mut s, "setblock 1 64 0 minecraft:air");
            q(&mut s, r#"{"op":"tick"}"#);
            hold(&mut s, item);
            use_on(&mut s, cell, 2, cur);
            assert!(state(&s, cell).contains(next_tick), "{} placed a tick after the look: {}", item, state(&s, cell));
        }
        // the pitch is read as it is now (getViewXRot = xRot): a same-tick look down turns a piston up
        let mut s = ticked(0.0, 0.0);
        hold(&mut s, "piston");
        look(&mut s, 0.0, 80.0);
        use_on(&mut s, cell, 2, cur);
        assert!(state(&s, cell).contains("facing=up"), "{}", state(&s, cell));
    }
    /// Tweakeroo's offset ("diagonal") and adjacent modes: the use packet names the target air cell, nothing next to it, and the hit point
    /// moved by the same whole blocks; BlockPlaceContext replaces the clicked air cell (replaceClicked), so the block is placed in the air.
    #[test]
    fn placeh_offset_into_the_air() {
        let mut s = ticked(0.0, 0.0);
        hold(&mut s, "cobblestone");
        let a = use_on(&mut s, [2, 66, 2], 1, [0.5, 0.0, 0.5]);
        assert_eq!(s.name_at([2, 66, 2]), "cobblestone");
        assert_eq!(names(&a), ["block_change", "block_change"]);
        // a slab by the hit height of a side face, an upper-half stair, an axis from a turned face, all in the air
        for (item, face, cy, want) in [("oak_slab", 2, 0.7, "type=top"), ("oak_slab", 1, 0.0, "type=bottom"), ("oak_stairs", 4, 0.75, "half=top"), ("oak_log", 5, 0.5, "axis=x"), ("hopper", 1, 0.0, "facing=down")] {
            cmd(&mut s, "setblock 2 66 2 minecraft:air");
            hold(&mut s, item);
            use_on(&mut s, [2, 66, 2], face, [0.5, cy, 0.5]);
            assert!(state(&s, [2, 66, 2]).contains(want), "{} face {}: {}", item, face, state(&s, [2, 66, 2]));
        }
        // a repeater needs a rigid block below (DiodeBlock.canSurvive): not in the air
        cmd(&mut s, "setblock 2 66 2 minecraft:air");
        hold(&mut s, "repeater");
        use_on(&mut s, [2, 66, 2], 1, [0.5, 0.0, 0.5]);
        assert_eq!(s.name_at([2, 66, 2]), "air");
    }
    /// handleUseItemOn: Player.canInteractWithBlock(pos, 1.0) (the eye within 4.5 + 1 of the cell's box) and the hit point within 1.0000001 of
    /// the cell's centre on every axis; otherwise nothing is used and nothing is sent.
    #[test]
    fn placeh_reach_and_hit_vector() {
        let mut s = ticked(0.0, 0.0);
        hold(&mut s, "cobblestone");
        // the cursor may lie one block beyond the cell's faces (|1.5 - 0.5| = 1 < 1.0000001) but not further
        assert!(names(&use_on(&mut s, [1, 64, 0], 1, [1.5, 0.0, 0.5])).len() == 2 && s.name_at([1, 64, 0]) == "cobblestone");
        assert!(names(&use_on(&mut s, [-1, 64, 0], 1, [1.6, 0.0, 0.5])).is_empty() && s.name_at([-1, 64, 0]) == "air");
        assert!(names(&use_on(&mut s, [-1, 64, 0], 1, [0.5, -0.6, 0.5])).is_empty());
        // eye (0.5, 65.62, 0.5): a cell 6 blocks east is 5.5 from the eye's x (not < 5.5), one 5 blocks east is in reach
        assert!(names(&use_on(&mut s, [6, 65, 0], 1, [0.5, 0.0, 0.5])).is_empty() && s.name_at([6, 65, 0]) == "air");
        use_on(&mut s, [5, 65, 0], 1, [0.5, 0.0, 0.5]);
        assert_eq!(s.name_at([5, 65, 0]), "cobblestone");
    }
    /// StandingAndWallBlockItem and LadderBlock walk the looking order: a torch clicked under a block stands on the floor, a ladder clicked
    /// on a floor goes on the wall the player looks at, a sign clicked under a block hangs on a wall; with a replaced cell the clicked face
    /// is not moved to the front.
    #[test]
    fn placeh_wall_families_follow_the_look() {
        // the bottom face of a stone at y 65: the torch goes into (1, 64, 0), on the stone floor below
        let mut s = ticked(0.0, 0.0);
        cmd(&mut s, "setblock 1 65 0 minecraft:stone");
        hold(&mut s, "torch");
        use_on(&mut s, [1, 65, 0], 0, [0.5, 0.0, 0.5]);
        assert_eq!(state(&s, [1, 64, 0]), "torch[]");
        // with a wall south of the cell and the player looking south, the torch goes on that wall instead
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        cmd(&mut s, "setblock 1 64 1 minecraft:stone");
        hold(&mut s, "torch");
        use_on(&mut s, [1, 65, 0], 0, [0.5, 0.0, 0.5]);
        assert!(state(&s, [1, 64, 0]).starts_with("wall_torch") && state(&s, [1, 64, 0]).contains("facing=north"), "{}", state(&s, [1, 64, 0]));
        // a ladder clicked on the floor's top face: on the wall the player looks at (south), facing north
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        hold(&mut s, "ladder");
        use_on(&mut s, [1, 63, 0], 1, [0.5, 1.0, 0.5]);
        assert!(state(&s, [1, 64, 0]).starts_with("ladder") && state(&s, [1, 64, 0]).contains("facing=north"), "{}", state(&s, [1, 64, 0]));
        // a sign clicked under a block: the wall sign on the south wall
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        hold(&mut s, "oak_sign");
        use_on(&mut s, [1, 65, 0], 0, [0.5, 0.0, 0.5]);
        assert!(state(&s, [1, 64, 0]).starts_with("oak_wall_sign") && state(&s, [1, 64, 0]).contains("facing=north"), "{}", state(&s, [1, 64, 0]));
        // Tweakeroo's replaced air cell with a turned face (north), looking down: no face moved to the front, the floor comes first
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        look(&mut s, 0.0, 60.0);
        hold(&mut s, "torch");
        use_on(&mut s, [1, 64, 0], 2, [0.5, 0.0, 0.5]);
        assert_eq!(state(&s, [1, 64, 0]), "torch[]");
        // a door into a replaced cell clicked on its bottom face stands on the floor
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        cmd(&mut s, "setblock 1 64 1 minecraft:air");
        hold(&mut s, "oak_door");
        use_on(&mut s, [2, 64, 2], 0, [0.5, 0.0, 0.5]);
        assert!(state(&s, [2, 64, 2]).starts_with("oak_door") && s.name_at([2, 65, 2]) == "oak_door", "{}", state(&s, [2, 64, 2]));
    }
}
