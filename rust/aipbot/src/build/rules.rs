//! Port of src/build/rules.js: how a player gets a block state into a cell (vanilla's placement rules per block family, for a placement
//! "into the air" at the cell itself) and what must stand first. Pure.

use super::state::{self as S, St};
use crate::work::js;
use crate::work::pat::{alt, dot_suffix};

pub fn face_of(d: &str) -> Option<u8> {
    Some(match d {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}
pub fn vec_of(d: &str) -> Option<[i32; 3]> {
    Some(match d {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    })
}
pub fn opp(d: &str) -> Option<&'static str> {
    Some(match d {
        "down" => "up",
        "up" => "down",
        "north" => "south",
        "south" => "north",
        "west" => "east",
        "east" => "west",
        _ => return None,
    })
}
pub fn cw(d: &str) -> Option<&'static str> {
    Some(match d {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        "west" => "north",
        _ => return None,
    })
}
pub fn ccw(d: &str) -> Option<&'static str> {
    Some(match d {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        "east" => "north",
        _ => return None,
    })
}
pub const HORIZ: [&str; 4] = ["north", "south", "west", "east"];

/// `lookAngles(look)`: mineflayer yaw and pitch of a look (h default north).
pub fn look_angles(h: Option<&str>, v: Option<&str>) -> (f64, f64) {
    use std::f64::consts::PI;
    let yaw = match h.unwrap_or("north") {
        "north" => 0.0,
        "west" => PI / 2.0,
        "south" => PI,
        "east" => -PI / 2.0,
        _ => f64::NAN, // YAW[h] undefined
    };
    let pv = (80.0 * PI) / 180.0;
    (
        yaw,
        if v == Some("up") {
            pv
        } else if v == Some("down") {
            -pv
        } else {
            0.0
        },
    )
}

/// A look: a horizontal direction (None: the state's own property was missing), a vertical one, a sign's 16th of a turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub h: Option<String>,
    pub v: Option<&'static str>,
    pub yaw16: Option<f64>,
}
fn lk(h: Option<&str>) -> Look {
    Look {
        h: h.map(str::to_string),
        v: None,
        yaw16: None,
    }
}
fn lkv(h: Option<&str>, v: &'static str) -> Look {
    Look {
        h: h.map(str::to_string),
        v: Some(v),
        yaw16: None,
    }
}
/// `lookAt(d, h)`: a look whose nearest direction is `d`.
fn look_at(d: Option<&str>, h: Option<&str>) -> Look {
    match d {
        Some("up") | Some("down") => Look {
            h: Some(h.unwrap_or("north").to_string()),
            v: if d == Some("up") {
                Some("up")
            } else {
                Some("down")
            },
            yaw16: None,
        },
        _ => lk(d),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Place,
    Pour,
    Ignite,
}

/// A recipe (rules.js): op, item, the clicked face (protocol index), the cursor, the look, sneak, clicks after the placement, the
/// dependencies (relative cells that must hold their target first), and the flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub op: Op,
    pub item: Option<String>,
    pub face: Option<u8>,
    pub cursor: Option<[f64; 3]>,
    pub look: Option<Look>,
    pub sneak: bool,
    pub clicks: f64,
    pub click_look: Option<Look>,
    pub deps: Vec<[i32; 3]>,
    /// the cell an observer watches: a preference
    pub soft: Option<Vec<[i32; 3]>>,
    /// cells that must be empty at the click (None elements: the state's facing was no direction)
    pub room: Option<Vec<Option<[i32; 3]>>>,
    /// a double slab's second click: its face
    pub again: Option<u8>,
    pub repeat: Option<f64>,
    pub late: bool,
    pub portal: bool,
    pub waterlog: bool,
}

fn place(item: &str, face: Option<&str>, look: Look) -> Recipe {
    let cy = match face {
        Some("up") => 0.99,
        Some("down") => 0.01,
        _ => 0.5,
    };
    Recipe {
        op: Op::Place,
        item: Some(item.to_string()),
        face: face.and_then(face_of),
        cursor: Some([0.5, cy, 0.5]),
        look: Some(look),
        sneak: false,
        clicks: 0.0,
        click_look: None,
        deps: Vec::new(),
        soft: None,
        room: None,
        again: None,
        repeat: None,
        late: false,
        portal: false,
        waterlog: false,
    }
}
fn bare_recipe(op: Op, item: Option<String>) -> Recipe {
    Recipe {
        op,
        item,
        face: None,
        cursor: None,
        look: None,
        sneak: false,
        clicks: 0.0,
        click_look: None,
        deps: Vec::new(),
        soft: None,
        room: None,
        again: None,
        repeat: None,
        late: true,
        portal: false,
        waterlog: false,
    }
}

pub fn floor_re(n: &str) -> bool {
    alt(
        n,
        &[
            "redstone_wire",
            "repeater",
            "comparator",
            "rail",
            "powered_rail",
            "detector_rail",
            "activator_rail",
            "moss_carpet",
            "pale_moss_carpet",
            "torch",
            "soul_torch",
            "redstone_torch",
            "copper_torch",
            "snow",
            "sea_pickle",
            "cake",
            "flower_pot",
            "dandelion",
            "poppy",
            "blue_orchid",
            "allium",
            "azure_bluet",
            "oxeye_daisy",
            "cornflower",
            "lily_of_the_valley",
            "wither_rose",
            "torchflower",
            "sunflower",
            "lilac",
            "rose_bush",
            "peony",
            "short_grass",
            "tall_grass",
            "fern",
            "large_fern",
            "dead_bush",
            "sugar_cane",
            "bamboo",
            "cactus",
            "kelp",
            "seagrass",
            "turtle_egg",
            "frogspawn",
            "lily_pad",
            "scaffolding",
            "pointed_dripstone",
            "bell",
            "lantern",
            "soul_lantern",
            "chain",
            "fire",
            "soul_fire",
        ],
        &[
            "_pressure_plate",
            "_carpet",
            "_sign",
            "_banner",
            "candle",
            "_cake",
            "_sapling",
            "_tulip",
            "_mushroom",
            "_coral",
            "_coral_fan",
            "_door",
            "_lantern",
        ],
        &["potted_"],
    )
}
pub fn gravity(n: &str) -> bool {
    alt(
        n,
        &[
            "sand",
            "red_sand",
            "gravel",
            "suspicious_sand",
            "suspicious_gravel",
            "anvil",
            "chipped_anvil",
            "damaged_anvil",
            "dragon_egg",
        ],
        &["_concrete_powder"],
        &[],
    )
}
pub fn pistonlike(n: &str) -> bool {
    matches!(
        n,
        "piston"
            | "sticky_piston"
            | "dispenser"
            | "dropper"
            | "barrel"
            | "crafter"
            | "command_block"
            | "chain_command_block"
            | "repeating_command_block"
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
            "copper_golem_statue",
        ],
        &["_glazed_terracotta", "_shelf"],
        &[],
    )
}
pub fn hor_same(n: &str) -> bool {
    alt(
        n,
        &["campfire", "soul_campfire", "anvil", "cocoa"],
        &["_stairs", "_bed", "_fence_gate", "_door", "_anvil"],
        &[],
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
            "muddy_mangrove_roots",
            "deepslate",
            "infested_deepslate",
            "ochre_froglight",
            "verdant_froglight",
            "pearlescent_froglight",
            "creaking_heart",
            "pale_oak_wood",
        ],
        &["_log", "_wood", "_stem", "_hyphae", "_pillar", "_chain"],
        &["stripped_"],
    )
}
pub fn wall_attach(n: &str) -> bool {
    alt(
        n,
        &[
            "wall_torch",
            "soul_wall_torch",
            "redstone_wall_torch",
            "copper_wall_torch",
            "ladder",
            "tripwire_hook",
        ],
        &["_wall_sign", "_wall_banner", "_wall_hanging_sign"],
        &[],
    )
}
pub fn face_attached(n: &str) -> bool {
    alt(n, &["lever", "grindstone"], &["_button"], &[])
}

fn need_vec(d: Option<&str>) -> Result<[i32; 3], String> {
    d.and_then(vec_of)
        .ok_or_else(|| "Cannot read properties of undefined (reading '0')".to_string())
}

/// `recipe(t, at)`: the recipe for a normalised target state, None for a cell nothing is placed in. `at(dx, dy, dz)`: the target state of a
/// neighbour (None outside the blueprint). Err where JS throws (a state whose `facing` is no direction where the rule needs one).
pub fn recipe(t: &St, at: &dyn Fn(i32, i32, i32) -> Option<St>) -> Result<Option<Recipe>, String> {
    let n = S::bare(&t.name);
    let p = &t.props;
    let g = |k: &str| js::get(p, k);
    let item = S::item_of(n, p);
    if S::is_air(n) || n == "piston_head" || n == "moving_piston" {
        return Ok(None);
    }
    if n == "water" || n == "lava" {
        return Ok(if js::number_or(g("level"), 0.0) > 0.0 {
            None
        } else {
            Some(bare_recipe(Op::Pour, item))
        });
    }
    if n == "nether_portal" {
        let mut r = bare_recipe(Op::Ignite, Some("flint_and_steel".into()));
        r.portal = true;
        return Ok(Some(r));
    }
    if n == "fire" || n == "soul_fire" {
        let mut r = bare_recipe(Op::Ignite, Some("flint_and_steel".into()));
        r.deps = vec![[0, -1, 0]];
        return Ok(Some(r));
    }
    let Some(item) = item else { return Ok(None) };
    let f = g("facing");
    let mut r: Recipe;
    if n.ends_with("_bed") {
        r = place(&item, Some("up"), lk(f));
        r.room = Some(vec![f.and_then(vec_of)]);
    } else if n == "chest" || n == "trapped_chest" {
        let ty = g("type").filter(|s| !s.is_empty()).unwrap_or("single");
        r = place(&item, Some("up"), lk(f.and_then(opp)));
        r.sneak = ty != "left";
        if ty == "left" {
            r.deps.push(need_vec(f.and_then(cw))?);
        }
    } else if n == "hopper" {
        r = place(
            &item,
            if f == Some("down") {
                Some("up")
            } else {
                f.and_then(opp)
            },
            lk(Some("north")),
        );
    } else if n == "observer" {
        r = place(&item, Some("up"), look_at(f, None));
        if let Some(v) = f.and_then(vec_of) {
            if let Some(w) = at(v[0], v[1], v[2]) {
                if !S::is_air(S::bare(&w.name)) {
                    r.deps.push(v);
                    r.soft = Some(vec![v]);
                }
            }
        }
    } else if pistonlike(n) {
        r = place(&item, Some("up"), look_at(f.and_then(opp), None));
    } else if n == "repeater" || n == "comparator" {
        r = place(&item, Some("up"), lk(f.and_then(opp)));
        r.deps = vec![[0, -1, 0]];
        if n == "repeater" {
            r.clicks = (js::number_or(g("delay"), 1.0) - 1.0) % 4.0;
        } else {
            r.clicks = if g("mode") == Some("subtract") {
                1.0
            } else {
                0.0
            };
        }
    } else if n.ends_with("_trapdoor") {
        r = place(
            &item,
            Some(if g("half") == Some("top") {
                "down"
            } else {
                "up"
            }),
            lk(f.and_then(opp)),
        );
        if g("open") == Some("true") && !n.starts_with("iron_") {
            r.clicks = 1.0;
        }
    } else if n.ends_with("_fence_gate") {
        r = place(&item, Some("up"), lk(f));
        if g("open") == Some("true") {
            r.clicks = 1.0;
            r.click_look = Some(lk(f));
        }
    } else if n.ends_with("_stairs") {
        r = place(
            &item,
            Some(if g("half") == Some("top") {
                "down"
            } else {
                "up"
            }),
            lk(f),
        );
    } else if n.ends_with("_slab") {
        if g("type") == Some("double") {
            r = place(&item, Some("up"), lk(Some("north")));
            r.again = face_of("up");
        } else {
            r = place(
                &item,
                Some(if g("type") == Some("top") {
                    "down"
                } else {
                    "up"
                }),
                lk(Some("north")),
            );
        }
    } else if n.ends_with("_door") {
        r = place(&item, Some("up"), lk(f));
        r.deps = vec![[0, -1, 0]];
        r.room = Some(vec![Some([0, 1, 0])]);
        let side = if g("hinge") == Some("right") {
            f.and_then(cw)
        } else {
            f.and_then(ccw)
        };
        let v = need_vec(side)?;
        r.cursor = Some([0.5 + v[0] as f64 * 0.3, 0.5, 0.5 + v[2] as f64 * 0.3]);
        if g("open") == Some("true") && !n.starts_with("iron_") {
            r.clicks = 1.0;
        }
    } else if click_face(n) {
        r = place(
            &item,
            Some(f.filter(|s| !s.is_empty()).unwrap_or("up")),
            lk(Some("north")),
        );
    } else if wall_attach(n) {
        r = place(&item, Some("up"), lk(f.and_then(opp)));
        r.deps = vec![need_vec(f.and_then(opp))?];
    } else if matches!(
        n,
        "torch" | "soul_torch" | "redstone_torch" | "copper_torch"
    ) {
        r = place(&item, Some("up"), lkv(Some("north"), "down"));
        r.deps = vec![[0, -1, 0]];
    } else if face_attached(n) {
        let face = g("face").filter(|s| !s.is_empty()).unwrap_or("wall");
        if face == "floor" {
            r = place(&item, Some("up"), lkv(f, "down"));
            r.deps = vec![[0, -1, 0]];
        } else if face == "ceiling" {
            r = place(&item, Some("up"), lkv(f, "up"));
            r.deps = vec![[0, 1, 0]];
        } else {
            r = place(&item, Some("up"), lk(f.and_then(opp)));
            r.deps = vec![need_vec(f.and_then(opp))?];
        }
        if n == "lever" && g("powered") == Some("true") {
            r.clicks = 1.0;
        }
    } else if (matches!(n, "lantern" | "soul_lantern") || dot_suffix(n, "_lantern"))
        && n != "jack_o_lantern"
    {
        if g("hanging") == Some("true") {
            r = place(&item, Some("up"), lkv(Some("north"), "up"));
            r.deps = vec![[0, 1, 0]];
        } else {
            r = place(&item, Some("up"), lkv(Some("north"), "down"));
            r.deps = vec![[0, -1, 0]];
        }
    } else if matches!(
        n,
        "rail" | "powered_rail" | "detector_rail" | "activator_rail"
    ) {
        let sh = g("shape")
            .filter(|s| !s.is_empty())
            .unwrap_or("north_south");
        let ew = (sh.contains("east") || sh.contains("west"))
            && !(sh.contains("north") || sh.contains("south"));
        r = place(
            &item,
            Some("up"),
            lk(Some(if ew { "east" } else { "north" })),
        );
        r.deps = vec![[0, -1, 0]];
    } else if hor_opp(n) {
        r = place(
            &item,
            Some("up"),
            lk(Some(f.and_then(opp).unwrap_or("north"))),
        );
    } else if hor_same(n) {
        let h = if n.contains("anvil") {
            f.and_then(ccw)
        } else {
            Some(f.filter(|s| !s.is_empty()).unwrap_or("north"))
        };
        r = place(&item, Some("up"), lk(h));
    } else if click_axis(n) && g("axis").is_some_and(|a| !a.is_empty()) {
        let a = g("axis").unwrap_or("");
        r = place(
            &item,
            Some(if a == "y" {
                "up"
            } else if a == "x" {
                "east"
            } else {
                "south"
            }),
            lk(Some("north")),
        );
    } else if n == "note_block" {
        r = place(&item, Some("up"), lk(Some("north")));
        r.deps = vec![[0, -1, 0]];
        r.clicks = js::number_or(g("note"), 0.0) % 25.0;
    } else if n == "daylight_detector" {
        r = place(&item, Some("up"), lk(Some("north")));
        if g("inverted") == Some("true") {
            r.clicks = 1.0;
        }
    } else if n == "candle" || n.ends_with("_candle") {
        r = place(&item, Some("up"), lk(Some("north")));
        r.deps = vec![[0, -1, 0]];
        r.repeat = Some(js::number_or(g("candles"), 1.0) - 1.0);
    } else if n == "sea_pickle" {
        r = place(&item, Some("up"), lk(Some("north")));
        r.deps = vec![[0, -1, 0]];
        r.repeat = Some(js::number_or(g("pickles"), 1.0) - 1.0);
    } else if n == "snow" {
        r = place(&item, Some("up"), lk(Some("north")));
        r.deps = vec![[0, -1, 0]];
        r.repeat = Some(js::number_or(g("layers"), 1.0) - 1.0);
    } else if (n.ends_with("_sign") || n.ends_with("_banner")) && g("rotation").is_some() {
        r = place(
            &item,
            Some("up"),
            Look {
                h: Some("north".into()),
                v: None,
                yaw16: Some(js::number(g("rotation").unwrap_or(""))),
            },
        );
        r.deps = vec![[0, -1, 0]];
    } else {
        r = place(&item, Some("up"), lk(Some("north")));
    }
    let face = g("face");
    // a pointed dripstone tip down hangs from the block above (PointedDripstoneBlock.canSurvive): that block first, nothing below
    let hangs = n == "pointed_dripstone" && g("vertical_direction") == Some("down");
    if hangs {
        r.deps = vec![[0, 1, 0]];
    }
    if floor_re(n)
        && !hangs
        && !r.deps.contains(&[0, -1, 0])
        && !(face == Some("wall") || face == Some("ceiling") || g("hanging") == Some("true"))
    {
        r.deps.push([0, -1, 0]);
    }
    if gravity(n) {
        r.deps.push([0, -1, 0]);
    }
    if n == "note_block" && r.deps.is_empty() {
        r.deps.push([0, -1, 0]);
    }
    r.deps.retain(|d| match at(d[0], d[1], d[2]) {
        Some(w) => {
            let b = S::bare(&w.name);
            !S::is_air(b) && b != "piston_head"
        }
        None => false,
    });
    if g("waterlogged") == Some("true") {
        r.waterlog = true;
    }
    Ok(Some(r))
}
