//! Port of src/build/vanilla.js: vanilla's placement rules as a forward model (a survival player clicks face F of a block, looking along a
//! ray: which state does the block get?), only the properties the builder decides. Pure.

use super::rails;
use super::rules::{ccw, cw, opp, vec_of};
use super::state::{self as S, St};
use crate::work::js::Props;
use crate::work::pat::alt;

pub const DIRS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
fn axis(d: &str) -> Option<&'static str> {
    match d {
        "down" | "up" => Some("y"),
        "north" | "south" => Some("z"),
        "west" | "east" => Some("x"),
        _ => None,
    }
}
fn horiz(d: &str) -> bool {
    matches!(d, "north" | "south" | "west" | "east")
}

/// `Direction.orderedByNearest` for a look vector.
pub fn ordered_by_nearest(dx: f64, dy: f64, dz: f64) -> [&'static str; 6] {
    let h = crate::work::js::hypot3(dx, dy, dz);
    let n = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    let (x, y, z) = (dx / n, dy / n, dz / n);
    let (east, up, south) = (x > 0.0, y > 0.0, z > 0.0);
    let (l, m, nn) = (x.abs(), y.abs(), z.abs());
    let xd = if east { "east" } else { "west" };
    let yd = if up { "up" } else { "down" };
    let zd = if south { "south" } else { "north" };
    let o = |d: &'static str| opp(d).unwrap_or("");
    let arr = |a: &'static str, b: &'static str, c: &'static str| [a, b, c, o(c), o(b), o(a)];
    if l > nn {
        if m > l {
            return arr(yd, xd, zd);
        }
        return if nn > m {
            arr(xd, zd, yd)
        } else {
            arr(xd, yd, zd)
        };
    }
    if m > nn {
        return arr(yd, zd, xd);
    }
    if l > m {
        arr(zd, xd, yd)
    } else {
        arr(zd, yd, xd)
    }
}

/// `RotationSegment.convertToSegment(yaw + 180)` for a look vector (Minecraft yaw: 0 south, 90 west).
pub fn rotation16(look: [f64; 3]) -> i64 {
    let yaw = (-look[0]).atan2(look[2]).to_degrees();
    (((yaw + 180.0) / 22.5 + 0.5).floor() as i64).rem_euclid(16)
}

/// `horizontalOf(dx, dz)`.
pub fn horizontal_of(dx: f64, dz: f64) -> &'static str {
    if dx.abs() > dz.abs() {
        if dx > 0.0 {
            "east"
        } else {
            "west"
        }
    } else if dz > 0.0 {
        "south"
    } else {
        "north"
    }
}

/// `INTERACTIVE`: what a click opens or uses instead of placing (without sneak).
pub fn interactive(n: &str) -> bool {
    alt(
        n,
        &[
            "barrel",
            "hopper",
            "dropper",
            "dispenser",
            "furnace",
            "blast_furnace",
            "smoker",
            "crafting_table",
            "crafter",
            "note_block",
            "repeater",
            "comparator",
            "lever",
            "anvil",
            "chipped_anvil",
            "damaged_anvil",
            "beacon",
            "brewing_stand",
            "daylight_detector",
            "enchanting_table",
            "grindstone",
            "lectern",
            "loom",
            "smithing_table",
            "stonecutter",
            "cartography_table",
            "fletching_table",
            "cake",
            "bell",
            "composter",
            "cauldron",
            "jukebox",
            "respawn_anchor",
            "chiseled_bookshelf",
            "decorated_pot",
            "vault",
            "redstone_wire",
            "flower_pot",
            "command_block",
            "structure_block",
            "jigsaw",
            "dragon_egg",
            "end_portal_frame",
        ],
        &[
            "chest",
            "shulker_box",
            "_trapdoor",
            "_door",
            "_fence_gate",
            "_button",
            "_bed",
            "_cake",
            "_cauldron",
            "_sign",
            "_hanging_sign",
        ],
        &["potted_"],
    )
}

pub fn hor_opp(n: &str) -> bool {
    alt(
        n,
        &[
            "chest",
            "trapped_chest",
            "ender_chest",
            "furnace",
            "blast_furnace",
            "smoker",
            "carved_pumpkin",
            "jack_o_lantern",
            "lectern",
            "loom",
            "stonecutter",
            "beehive",
            "bee_nest",
            "chiseled_bookshelf",
            "decorated_pot",
            "vault",
            "trial_spawner",
            "repeater",
            "comparator",
        ],
        &["_glazed_terracotta"],
        &[],
    )
}
pub fn hor_same(n: &str) -> bool {
    alt(
        n,
        &["campfire", "soul_campfire"],
        &["_stairs", "_bed", "_fence_gate", "_door"],
        &[],
    )
}
pub fn pistonlike(n: &str) -> bool {
    matches!(
        n,
        "piston" | "sticky_piston" | "dispenser" | "dropper" | "barrel" | "crafter"
    )
}
pub fn click_face(n: &str) -> bool {
    alt(
        n,
        &["end_rod", "lightning_rod", "amethyst_cluster"],
        &["shulker_box", "_amethyst_bud"],
        &[],
    )
}
pub fn click_axis(n: &str) -> bool {
    alt(
        n,
        &[
            "basalt",
            "polished_basalt",
            "bone_block",
            "hay_block",
            "purpur_pillar",
            "quartz_pillar",
            "chain",
            "bamboo_block",
            "deepslate",
            "creaking_heart",
        ],
        &[
            "_log",
            "_wood",
            "_stem",
            "_hyphae",
            "_pillar",
            "_chain",
            "_froglight",
        ],
        &["stripped_"],
    )
}
fn torch_wall(n: &str) -> Option<&'static str> {
    Some(match n {
        "torch" => "wall_torch",
        "redstone_torch" => "redstone_wall_torch",
        "soul_torch" => "soul_wall_torch",
        "copper_torch" => "copper_wall_torch",
        _ => return None,
    })
}
fn wall_of(n: &str) -> String {
    if let Some(t) = torch_wall(n) {
        return t.to_string();
    }
    if let Some(p) = n.strip_suffix("_sign") {
        return format!("{p}_wall_sign");
    }
    if let Some(p) = n.strip_suffix("_banner") {
        return format!("{p}_wall_banner");
    }
    String::new()
}

/// The click (`ctx` of `predict`): the clicked face, the hit point's height relative to the target cell, the look vector, sneak, the
/// neighbours' target states and whether a neighbour's face toward the cell is sturdy.
pub struct Click<'a> {
    pub face: &'a str,
    pub hit_y: f64,
    /// the hit point's x and z inside the placed cell (0..1; a door's hinge reads them)
    pub hit_xz: [f64; 2],
    pub look: [f64; 3],
    pub sneak: bool,
    pub at: &'a dyn Fn(i32, i32, i32) -> Option<St>,
    pub solid: &'a dyn Fn(i32, i32, i32) -> bool,
}

fn st(n: &str, p: Props) -> Option<St> {
    Some(St {
        name: n.to_string(),
        props: p,
    })
}
fn pr(kv: &[(&str, &str)]) -> Props {
    kv.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// `predict(item, ctx)`: the block an item places with this click, or None when the placement fails.
pub fn predict(item: &str, c: &Click) -> Option<St> {
    let f = c.face;
    let horizontal = horizontal_of(c.look[0], c.look[2]);
    let dirs = ordered_by_nearest(c.look[0], c.look[1], c.look[2]);
    let nearest = dirs[0];
    let of = opp(f).unwrap_or("");
    let mut ld: Vec<&str> = vec![of];
    ld.extend(dirs.iter().copied().filter(|d| *d != of));
    let solid = |d: &str| match vec_of(d) {
        Some(v) => (c.solid)(v[0], v[1], v[2]),
        None => false,
    };
    // the block an item places when its name differs (BlockItem / ItemNameBlockItem in Items)
    let n = match item {
        "redstone" => "redstone_wire",
        "string" => "tripwire",
        "wheat_seeds" => "wheat",
        "carrot" => "carrots",
        "potato" => "potatoes",
        "beetroot_seeds" => "beetroots",
        "melon_seeds" => "melon_stem",
        "pumpkin_seeds" => "pumpkin_stem",
        "cocoa_beans" => "cocoa",
        "sweet_berries" => "sweet_berry_bush",
        "glow_berries" => "cave_vines",
        "torchflower_seeds" => "torchflower_crop",
        "pitcher_pod" => "pitcher_crop",
        _ => item,
    };
    if torch_wall(n).is_some() || n.ends_with("_sign") || n.ends_with("_banner") {
        for d in &ld {
            if *d == "up" {
                continue;
            }
            if *d == "down" {
                if solid("down") {
                    if torch_wall(n).is_some() {
                        return st(n, Props::new());
                    }
                    // StandingSignBlock / BannerBlock: RotationSegment.convertToSegment(player yaw + 180)
                    return st(n, pr(&[("rotation", &rotation16(c.look).to_string())]));
                }
                continue;
            }
            if solid(d) {
                return st(&wall_of(n), pr(&[("facing", opp(d).unwrap_or(""))]));
            }
        }
        return None;
    }
    if n == "lever" || n.ends_with("_button") {
        for d in &ld {
            if *d == "up" || *d == "down" {
                if solid(d) {
                    return st(
                        n,
                        pr(&[
                            ("face", if *d == "up" { "ceiling" } else { "floor" }),
                            ("facing", horizontal),
                        ]),
                    );
                }
                continue;
            }
            if solid(d) {
                return st(n, pr(&[("face", "wall"), ("facing", opp(d).unwrap_or(""))]));
            }
        }
        return None;
    }
    if n == "ladder" {
        for d in &ld {
            if horiz(d) && solid(d) {
                return st(n, pr(&[("facing", opp(d).unwrap_or(""))]));
            }
        }
        return None;
    }
    if (n == "lantern" || n.ends_with("_lantern")) && n != "jack_o_lantern" {
        for d in &ld {
            if (*d == "up" || *d == "down") && solid(d) {
                return st(
                    n,
                    pr(&[("hanging", if *d == "up" { "true" } else { "false" })]),
                );
            }
        }
        return None;
    }
    if n == "hopper" {
        return st(
            n,
            pr(&[("facing", if axis(of) == Some("y") { "down" } else { of })]),
        );
    }
    if n == "observer" {
        return st(n, pr(&[("facing", nearest)]));
    }
    if n == "crafter" {
        // CrafterBlock.getStateForPlacement: the front faces the player (opposite of the nearest looking direction); the top is up for a
        // horizontal front, else the horizontal look (front up) or its opposite (front down)
        let front = opp(nearest).unwrap_or("");
        let top = match front {
            "down" => opp(horizontal).unwrap_or(""),
            "up" => horizontal,
            _ => "up",
        };
        return st(n, pr(&[("orientation", &format!("{front}_{top}"))]));
    }
    if pistonlike(n) {
        return st(n, pr(&[("facing", opp(nearest).unwrap_or(""))]));
    }
    if n == "pointed_dripstone" {
        // PointedDripstoneBlock: the tip points opposite to the look's vertical half (looking up hangs it down); a side that cannot hold it
        // (calculateTipDirection: the block behind the tip's base must be sturdy toward it) flips it, neither side fails the placement
        let want = if c.look[1] > 0.0 { "down" } else { "up" };
        let holds = |d: &str| solid(opp(d).unwrap_or(""));
        let other = if want == "down" { "up" } else { "down" };
        let d = if holds(want) {
            want
        } else if holds(other) {
            other
        } else {
            return None;
        };
        return st(n, pr(&[("vertical_direction", d)]));
    }
    if n.ends_with("_trapdoor") {
        return if horiz(f) {
            st(
                n,
                pr(&[
                    ("facing", f),
                    ("half", if c.hit_y > 0.5 { "top" } else { "bottom" }),
                    ("open", "false"),
                ]),
            )
        } else {
            st(
                n,
                pr(&[
                    ("facing", opp(horizontal).unwrap_or("")),
                    ("half", if f == "up" { "bottom" } else { "top" }),
                    ("open", "false"),
                ]),
            )
        };
    }
    if n.ends_with("_door") {
        // DoorBlock.getStateForPlacement: the player's facing, the lower half, the hinge from the full blocks and doors beside it, else
        // from the hit point; a sturdy top below (canSurvive)
        if !solid("down") {
            return None;
        }
        let dir = horizontal;
        let (l, r) = (ccw(dir).unwrap_or(""), cw(dir).unwrap_or(""));
        let full = |d: &str, dy: i32| match vec_of(d) {
            Some(v) => (c.solid)(v[0], dy, v[2]),
            None => false,
        };
        let door = |d: &str| match vec_of(d) {
            Some(v) => (c.at)(v[0], 0, v[2]).is_some_and(|s| {
                S::bare(&s.name).ends_with("_door") && s.prop("half") == Some("lower")
            }),
            None => false,
        };
        let i =
            -(full(l, 0) as i32) - (full(l, 1) as i32) + (full(r, 0) as i32) + (full(r, 1) as i32);
        let (bl, bl2) = (door(l), door(r));
        let hinge = if (!bl || bl2) && i <= 0 {
            if (!bl2 || bl) && i >= 0 {
                let v = vec_of(dir).unwrap_or([0, 0, 0]);
                let (j, k) = (v[0], v[2]);
                let (d, e) = (c.hit_xz[0], c.hit_xz[1]);
                if (j >= 0 || e >= 0.5)
                    && (j <= 0 || e <= 0.5)
                    && (k >= 0 || d <= 0.5)
                    && (k <= 0 || d >= 0.5)
                {
                    "left"
                } else {
                    "right"
                }
            } else {
                "left"
            }
        } else {
            "right"
        };
        return st(
            n,
            pr(&[
                ("facing", dir),
                ("half", "lower"),
                ("hinge", hinge),
                ("open", "false"),
            ]),
        );
    }
    let half = if f != "down" && (f == "up" || c.hit_y.is_nan() || c.hit_y <= 0.5) {
        "bottom"
    } else {
        "top"
    };
    if n.ends_with("_slab") {
        return st(n, pr(&[("type", half)]));
    }
    if n.ends_with("_stairs") {
        return st(n, pr(&[("facing", horizontal), ("half", half)]));
    }
    if n == "chest" || n == "trapped_chest" {
        let mut facing = opp(horizontal).unwrap_or("").to_string();
        let mut ty = "single";
        let single = |d: &str| -> Option<String> {
            let v = vec_of(d)?;
            let s = (c.at)(v[0], v[1], v[2])?;
            let t = s.prop("type").filter(|t| !t.is_empty()).unwrap_or("single");
            (S::bare(&s.name) == n && t == "single")
                .then(|| s.prop("facing").map(str::to_string))
                .flatten()
        };
        if !c.sneak && horiz(f) {
            if let Some(pf) = single(of).filter(|pf| !pf.is_empty()) {
                if axis(&pf) != axis(f) {
                    ty = if ccw(&pf) == Some(of) {
                        "right"
                    } else {
                        "left"
                    };
                    facing = pf;
                }
            }
        }
        if ty == "single" && !c.sneak {
            let fc = facing.clone();
            if cw(&fc).and_then(single).as_deref() == Some(fc.as_str()) && !fc.is_empty() {
                ty = "left";
            } else if ccw(&fc).and_then(single).as_deref() == Some(fc.as_str()) && !fc.is_empty() {
                ty = "right";
            }
        }
        return st(
            n,
            pr(&[("facing", &facing), ("type", ty), ("waterlogged", "false")]),
        );
    }
    if hor_opp(n) {
        return st(n, pr(&[("facing", opp(horizontal).unwrap_or(""))]));
    }
    if n.ends_with("_bed") {
        return st(n, pr(&[("facing", horizontal), ("part", "foot")]));
    }
    // AnvilBlock.getStateForPlacement: the look turned clockwise (anvil is in HOR_SAME too: this must come first)
    if n.ends_with("anvil") {
        return st(n, pr(&[("facing", cw(horizontal).unwrap_or(""))]));
    }
    if hor_same(n) {
        return if n.ends_with("_fence_gate") {
            st(n, pr(&[("facing", horizontal), ("open", "false")]))
        } else {
            st(n, pr(&[("facing", horizontal)]))
        };
    }
    if click_face(n) {
        return st(n, pr(&[("facing", f)]));
    }
    if click_axis(n) {
        return st(n, pr(&[("axis", axis(f).unwrap_or(""))]));
    }
    if matches!(
        n,
        "rail" | "powered_rail" | "detector_rail" | "activator_rail"
    ) {
        // BaseRailBlock: the player's facing gives the first shape, RailState.place bends it to the connectable rails around (unpowered)
        if !solid("down") {
            return None;
        }
        let base = |p: [i32; 3]| {
            (c.at)(p[0], p[1], p[2]).and_then(|s| {
                let b = S::bare(&s.name).to_string();
                rails::is_rail(&b)
                    .then(|| (b, s.prop("shape").unwrap_or("north_south").to_string()))
            })
        };
        let mut m = rails::Overlay {
            base: &base,
            ch: Default::default(),
        };
        let sh = rails::place(&mut m, [0, 0, 0], n, horizontal, false);
        return st(n, pr(&[("shape", &sh)]));
    }
    st(n, Props::new())
}
