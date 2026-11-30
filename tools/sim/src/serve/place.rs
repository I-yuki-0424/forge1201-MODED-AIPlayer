//! Placement states: Block.getStateForPlacement per family (the rules src/work/jobs/orient.js models).
pub const DIRS: [(&str, [i32; 3]); 6] = [("down", [0, -1, 0]), ("up", [0, 1, 0]), ("north", [0, 0, -1]), ("south", [0, 0, 1]), ("west", [-1, 0, 0]), ("east", [1, 0, 0])];
pub fn opp(d: &str) -> &'static str { match d { "north" => "south", "south" => "north", "west" => "east", "east" => "west", "up" => "down", _ => "up" } }
pub fn horiz(d: &str) -> bool { d != "up" && d != "down" }
/// orient.js dirOfYRot: the horizontal direction of a game yaw (0 south, 90 west, 180 north, 270 east).
pub fn dir_of_yrot(y: f64) -> &'static str { ["south", "west", "north", "east"][(((y / 90.0 + 0.5).floor() as i64 % 4 + 4) % 4) as usize] }
/// The block an item places (orient.js itemOf, reversed for the items whose block has another name).
pub fn block_of_item(item: &str) -> String { match item { "redstone" => "redstone_wire".into(), "string" => "tripwire".into(), "wheat_seeds" => "wheat".into(), i => i.to_string() } }

/// Block.getStateForPlacement per family (orient.js model): (block name, properties) or None when the game refuses.
pub fn placement(name: &str, clicked: &str, hy: f64, yaw: f64, pitch: f64, solid: &dyn Fn(&str) -> bool) -> Option<(String, Vec<(String, String)>)> {
    let facing = dir_of_yrot(yaw);
    let look = if pitch < -45.0 { "up" } else if pitch > 45.0 { "down" } else { facing };
    let top = clicked == "down" || (horiz(clicked) && hy > 0.5);
    let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    let n = name.to_string();
    let fam = if name.ends_with("stairs") { "stairs" } else if name.ends_with("_slab") { "slab" } else if name.ends_with("_trapdoor") { "trapdoor" }
        else if matches!(name, "repeater" | "comparator") { "diode" } else if name == "hopper" { "hopper" } else if matches!(name, "chest" | "trapped_chest") { "chest" }
        else if matches!(name, "piston" | "sticky_piston" | "dispenser" | "dropper" | "barrel") { "nearest" } else if name == "observer" { "observer" }
        else if matches!(name, "furnace" | "blast_furnace" | "smoker" | "loom" | "stonecutter" | "lectern" | "anvil" | "chipped_anvil" | "damaged_anvil" | "carved_pumpkin" | "jack_o_lantern" | "ender_chest") { "facing_opposite" }
        else if name.ends_with("_fence_gate") { "gate" } else if name.ends_with("_bed") { "bed" } else if name.ends_with("_door") { "door" }
        else if matches!(name, "torch" | "soul_torch" | "redstone_torch") { "torch" } else if name == "redstone_wire" { "wire" } else if name == "ladder" { "ladder" }
        else if name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae") || matches!(name, "basalt" | "polished_basalt" | "bone_block" | "hay_block" | "chain" | "purpur_pillar" | "quartz_pillar") { "pillar" }
        else { "plain" };
    Some(match fam {
        "plain" => (n, vec![]),
        "stairs" => (n, p(&[("facing", facing), ("half", if top { "top" } else { "bottom" })])),
        "slab" => (n, p(&[("type", if clicked == "up" { "bottom" } else if clicked == "down" { "top" } else if top { "top" } else { "bottom" })])),
        "trapdoor" => if horiz(clicked) { (n, p(&[("facing", clicked), ("half", if hy > 0.5 { "top" } else { "bottom" })])) } else { (n, p(&[("facing", opp(facing)), ("half", if clicked == "up" { "bottom" } else { "top" })])) },
        "diode" => if clicked == "up" && solid("down") { (n, p(&[("facing", opp(facing))])) } else { return None },
        "hopper" => (n, p(&[("facing", if horiz(clicked) { opp(clicked) } else { "down" })])),
        "chest" | "facing_opposite" => (n, p(&[("facing", opp(facing))])),
        "nearest" => (n, p(&[("facing", opp(look))])),
        "observer" => (n, p(&[("facing", look)])),
        "gate" => (n, p(&[("facing", facing)])),
        "bed" => (n, p(&[("facing", facing), ("part", "foot")])),
        "door" => if clicked == "down" { return None } else { (n, p(&[("facing", facing)])) },
        "pillar" => (n, p(&[("axis", if clicked == "up" || clicked == "down" { "y" } else if clicked == "east" || clicked == "west" { "x" } else { "z" })])),
        "ladder" => if horiz(clicked) { (n, p(&[("facing", clicked)])) } else { return None },
        "wire" => if clicked == "up" && solid("down") { (n, vec![]) } else { return None },
        "torch" => {
            if clicked == "down" { return None; }
            if clicked == "up" { if solid("down") { (n, vec![]) } else { return None } }
            else { let wall = if name == "torch" { "wall_torch".to_string() } else { name.replace("_torch", "_wall_torch") }; if solid(opp(clicked)) { (wall, p(&[("facing", clicked)])) } else { return None } }
        }
        _ => (n, vec![]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Placement as the game gives it (orient.js model): stairs face the way the player looks, a log follows the clicked face, a torch on a side
    /// face is a wall torch facing away from the wall.
    #[test]
    fn placement_follows_the_click_and_the_look() {
        let solid = |_: &str| true;
        assert_eq!(placement("oak_stairs", "up", 0.25, 180.0, 0.0, &solid).unwrap().1, vec![("facing".to_string(), "north".to_string()), ("half".to_string(), "bottom".to_string())]);
        assert_eq!(placement("oak_log", "east", 0.5, 0.0, 0.0, &solid).unwrap().1, vec![("axis".to_string(), "x".to_string())]);
        let (n, p) = placement("torch", "south", 0.5, 0.0, 0.0, &solid).unwrap();
        assert_eq!((n.as_str(), p), ("wall_torch", vec![("facing".to_string(), "south".to_string())]));
        assert!(placement("repeater", "up", 0.5, 0.0, 0.0, &|_| false).is_none());
    }
}
