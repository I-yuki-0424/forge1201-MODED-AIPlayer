//! Port of src/work/jobs/orient.js: placement orientation as a search. `model` is vanilla's getStateForPlacement per block family (the state a
//! click gives for a clicked face, click height and look), `recipes` enumerates the contexts and keeps those that give the wanted state.

use crate::work::js::{self, Props};
use crate::work::pat::{bare, no_lt};

pub const HORIZ: [&str; 4] = ["north", "east", "south", "west"];

/// `DIR`.
pub fn dir(d: &str) -> Option<[i32; 3]> {
    Some(match d {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => return None,
    })
}
/// `OPP`.
pub fn opp(d: &str) -> &'static str {
    match d {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        "east" => "west",
        "up" => "down",
        "down" => "up",
        _ => "",
    }
}
fn yrot_of(d: &str) -> f64 {
    match d {
        "south" => 0.0,
        "west" => 90.0,
        "north" => 180.0,
        _ => 270.0,
    }
}
fn horizontal(d: &str) -> bool {
    d != "up" && d != "down"
}
/// `dirOfYRot(y)`.
pub fn dir_of_yrot(y: f64) -> &'static str {
    let k = ((((y / 90.0 + 0.5).floor() % 4.0) + 4.0) % 4.0) as usize;
    ["south", "west", "north", "east"][k.min(3)]
}

/// `lookOf(r)`: mineflayer yaw/pitch of a recipe's look.
pub fn look_of(yrot: f64, pitch: Pitch) -> (f64, f64) {
    let yaw = ((180.0 - yrot) * std::f64::consts::PI) / 180.0;
    let p = match pitch {
        Pitch::Up => std::f64::consts::PI / 2.0,
        Pitch::Down => -std::f64::consts::PI / 2.0,
        Pitch::Level => 0.0,
    };
    (yaw, p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pitch {
    Level,
    Down,
    Up,
}
impl Pitch {
    pub fn name(self) -> &'static str {
        match self {
            Pitch::Level => "level",
            Pitch::Down => "down",
            Pitch::Up => "up",
        }
    }
}

/// The block families of `FAMILY` (in its order of tests).
pub fn family(name: &str) -> &'static str {
    let n = bare(name);
    if n.ends_with("_wall_sign") {
        return "wall_sign";
    }
    if n == "stairs" || n.ends_with("_stairs") {
        return "stairs";
    }
    if n.ends_with("_slab") {
        return "slab";
    }
    if n.ends_with("_trapdoor") {
        return "trapdoor";
    }
    match n {
        "repeater" | "comparator" => return "diode",
        "hopper" => return "hopper",
        "note_block" => return "note",
        "chest" | "trapped_chest" => return "chest",
        "piston" | "sticky_piston" | "dispenser" | "dropper" | "barrel" => return "nearest",
        "observer" => return "observer",
        "furnace" | "blast_furnace" | "smoker" | "loom" | "stonecutter" | "lectern" | "anvil"
        | "chipped_anvil" | "damaged_anvil" | "grindstone_floor" | "carved_pumpkin"
        | "jack_o_lantern" | "ender_chest" | "bell_floor" => return "facing_opposite",
        _ => {}
    }
    if n.ends_with("_fence_gate") {
        return "gate";
    }
    if n.ends_with("_bed") {
        return "bed";
    }
    if n.ends_with("_door") {
        return "door";
    }
    match n {
        "torch" | "soul_torch" | "redstone_torch" => return "torch",
        "wall_torch" | "soul_wall_torch" | "redstone_wall_torch" => return "wall_torch",
        _ => {}
    }
    if n.ends_with("_sign") {
        return "sign";
    }
    // (/_wall_sign$/ was tested first)
    if n == "redstone_wire" {
        return "wire";
    }
    if n == "ladder" {
        return "ladder";
    }
    // /(_log|_wood|_stem|_hyphae|basalt|bone_block|hay_block|chain|_pillar|purpur_pillar|quartz_pillar)$/
    for s in [
        "_log",
        "_wood",
        "_stem",
        "_hyphae",
        "basalt",
        "bone_block",
        "hay_block",
        "chain",
        "_pillar",
    ] {
        if n.ends_with(s) {
            return "pillar";
        }
    }
    "plain"
}

/// `derivedCell(name, props)`: the other half of a bed or door, a piston arm, the upper half of a double plant.
pub fn derived_cell(name: &str, props: &[(String, String)]) -> bool {
    let n = bare(name);
    let g = |k| js::get(props, k);
    if n.ends_with("_bed") {
        return g("part") == Some("head");
    }
    if n.ends_with("_door") {
        return g("half") == Some("upper");
    }
    if n == "piston_head" || n == "moving_piston" {
        return true;
    }
    if matches!(
        n,
        "tall_grass"
            | "large_fern"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "tall_seagrass"
    ) {
        return g("half") == Some("upper");
    }
    false
}

fn static_keys(fam: &str) -> &'static [&'static str] {
    match fam {
        "stairs" | "trapdoor" => &["facing", "half"],
        "slab" => &["type"],
        "diode" | "hopper" | "chest" | "nearest" | "observer" | "facing_opposite" | "gate"
        | "bed" | "door" | "wall_torch" | "wall_sign" | "ladder" => &["facing"],
        "sign" => &["rotation"],
        "pillar" => &["axis"],
        _ => &[],
    }
}
fn use_keys(fam: &str) -> &'static [&'static str] {
    match fam {
        "trapdoor" | "gate" | "door" => &["open"],
        "diode" => &["delay", "mode"],
        "note" => &["note"],
        _ => &[],
    }
}
fn pick(keys: &[&str], props: &[(String, String)]) -> Props {
    keys.iter()
        .filter_map(|k| js::get(props, k).map(|v| (k.to_string(), v.to_string())))
        .collect()
}
/// `staticProps(name, props)`: the properties placement decides.
pub fn static_props(name: &str, props: &[(String, String)]) -> Props {
    pick(static_keys(family(name)), props)
}
/// `useProps(name, props)`: the properties set afterwards by right-clicks.
pub fn use_props(name: &str, props: &[(String, String)]) -> Props {
    pick(use_keys(family(name)), props)
}

/// A placement context: the clicked face, the click height on it, the vanilla yaw (degrees), the pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    pub clicked: &'static str,
    pub hy: f64,
    pub yrot: f64,
    pub pitch: Pitch,
}

/// The state a placement gives: (name, props), only what placement decides.
pub type Placed = (String, Props);

fn p1(k: &str, v: &str) -> Props {
    vec![(k.to_string(), v.to_string())]
}
fn p2(k: &str, v: &str, k2: &str, v2: &str) -> Props {
    vec![
        (k.to_string(), v.to_string()),
        (k2.to_string(), v2.to_string()),
    ]
}

/// `model(name, ctx, solid)`.
pub fn model(name: &str, ctx: &Ctx, solid: &dyn Fn(&str) -> bool) -> Option<Placed> {
    let fam = family(name);
    let n = bare(name).to_string();
    let Ctx {
        clicked, hy, pitch, ..
    } = *ctx;
    let facing = dir_of_yrot(ctx.yrot);
    let look = match pitch {
        Pitch::Up => "up",
        Pitch::Down => "down",
        Pitch::Level => facing,
    };
    let top = clicked == "down" || (horizontal(clicked) && hy > 0.5);
    let r = |p: Props| Some((n.clone(), p));
    match fam {
        "plain" | "note" => r(Props::new()),
        "stairs" => r(p2(
            "facing",
            facing,
            "half",
            if top { "top" } else { "bottom" },
        )),
        "slab" => r(p1(
            "type",
            if clicked == "up" {
                "bottom"
            } else if clicked == "down" || top {
                "top"
            } else {
                "bottom"
            },
        )),
        "trapdoor" => {
            if horizontal(clicked) {
                r(p2(
                    "facing",
                    clicked,
                    "half",
                    if hy > 0.5 { "top" } else { "bottom" },
                ))
            } else {
                r(p2(
                    "facing",
                    opp(facing),
                    "half",
                    if clicked == "up" { "bottom" } else { "top" },
                ))
            }
        }
        "diode" => {
            (clicked == "up" && solid("down")).then(|| (n.clone(), p1("facing", opp(facing))))
        }
        "hopper" => r(p1(
            "facing",
            if horizontal(clicked) {
                opp(clicked)
            } else {
                "down"
            },
        )),
        "chest" | "facing_opposite" => r(p1("facing", opp(facing))),
        "nearest" => r(p1("facing", opp(look))),
        "observer" => r(p1("facing", look)),
        "gate" | "bed" => r(p1("facing", facing)),
        "door" => (clicked != "down").then(|| (n.clone(), p1("facing", facing))),
        "pillar" => r(p1(
            "axis",
            if clicked == "up" || clicked == "down" {
                "y"
            } else if clicked == "east" || clicked == "west" {
                "x"
            } else {
                "z"
            },
        )),
        "ladder" => horizontal(clicked).then(|| (n.clone(), p1("facing", clicked))),
        "wire" => (clicked == "up" && solid("down")).then(|| (n.clone(), Props::new())),
        "torch" | "sign" => {
            let wall = if fam == "torch" {
                format!("{}wall_torch", n.strip_suffix("torch").unwrap_or(&n))
            } else {
                let w = match n.strip_suffix("_sign") {
                    Some(p) => format!("{p}_wall_sign"),
                    None => n.clone(),
                };
                // .replace(/^(.*)_hanging_wall_sign$/, '$1_wall_hanging_sign')
                match w.strip_suffix("_hanging_wall_sign") {
                    Some(p) if no_lt(p) => format!("{p}_wall_hanging_sign"),
                    _ => w,
                }
            };
            if clicked == "down" {
                return None;
            }
            if clicked == "up" {
                if pitch == Pitch::Down && solid("down") {
                    let props = if fam == "sign" {
                        p1(
                            "rotation",
                            &(((((180.0 + ctx.yrot) * 16.0) / 360.0 + 0.5).floor() as i64) & 15)
                                .to_string(),
                        )
                    } else {
                        Props::new()
                    };
                    return Some((n, props));
                }
                return None;
            }
            (pitch == Pitch::Level && facing == opp(clicked) && solid(opp(clicked)))
                .then(|| (wall, p1("facing", clicked)))
        }
        _ => None,
    }
}

/// `itemFamilyOf(blockName)`.
pub fn item_family_of(name: &str) -> &'static str {
    match family(name) {
        "wall_torch" => "torch",
        "wall_sign" => "sign",
        f => f,
    }
}

/// `itemOf(blockName)`: the item a torch or sign block comes from (orient's own rule, not state.js `itemOf`).
pub fn item_of(name: &str) -> String {
    let n = bare(name);
    let a = crate::work::jobs::litematic::unwall(n);
    // .replace(/^(.*)_wall_torch$/, '$1_torch').replace(/^wall_torch$/, 'torch').replace('redstone_wire', 'redstone')
    let b = match a.strip_suffix("_wall_torch") {
        Some(p) if no_lt(p) => format!("{p}_torch"),
        _ => a,
    };
    let c = if b == "wall_torch" {
        "torch".to_string()
    } else {
        b
    };
    c.replacen("redstone_wire", "redstone", 1)
}

/// One way to place the wanted state.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub ctx: Ctx,
    /// direction FROM the target cell TO the clicked block
    pub support: &'static str,
    /// protocol face index of the clicked face
    pub face: u8,
    pub name: String,
    pub props: Props,
}

const CLICKED: [&str; 6] = ["up", "north", "south", "east", "west", "down"];
fn face_index(d: &str) -> u8 {
    match d {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        _ => 5,
    }
}

/// `recipes(name, props, solid)`: every context that places the wanted state, best first.
pub fn recipes(
    name: &str,
    props: &[(String, String)],
    solid: &dyn Fn(&str) -> bool,
) -> Vec<Recipe> {
    let want = static_props(name, props);
    let fam = item_family_of(name);
    let standing_sign =
        fam == "sign" && js::get(props, "rotation").is_some() && !bare(name).contains("wall");
    let yrots: Vec<f64> = if standing_sign {
        (0..16)
            .map(|k| ((k as f64 * 22.5 - 180.0) % 360.0 + 360.0) % 360.0)
            .collect()
    } else {
        HORIZ.iter().map(|d| yrot_of(d)).collect()
    };
    let target = bare(name);
    let model_name = if fam == "torch" || fam == "sign" {
        item_of(name)
    } else {
        name.to_string()
    };
    let mut out = Vec::new();
    for clicked in CLICKED {
        for hy in [0.25, 0.75] {
            for pitch in [Pitch::Level, Pitch::Down, Pitch::Up] {
                for &yrot in &yrots {
                    if !horizontal(clicked) && hy != 0.25 {
                        continue;
                    }
                    if (fam == "plain" || fam == "note")
                        && (hy != 0.25 || pitch != Pitch::Level || yrot != 0.0)
                    {
                        continue;
                    }
                    let ctx = Ctx {
                        clicked,
                        hy,
                        yrot,
                        pitch,
                    };
                    let Some((rn, rp)) = model(&model_name, &ctx, solid) else {
                        continue;
                    };
                    // String(have[k]) === String(v): a missing property reads "undefined"
                    if rn != target
                        || !want
                            .iter()
                            .all(|(k, v)| js::get(&rp, k).unwrap_or("undefined") == v)
                    {
                        continue;
                    }
                    out.push(Recipe {
                        ctx,
                        support: opp(clicked),
                        face: face_index(clicked),
                        name: rn,
                        props: rp,
                    });
                }
            }
        }
    }
    let rank = |r: &Recipe| -> f64 {
        (match r.ctx.clicked {
            "up" => 0.0,
            "down" => 2.0,
            _ => 1.0,
        }) * 10.0
            + if r.ctx.pitch == Pitch::Level {
                0.0
            } else {
                1.0
            }
            + if r.ctx.hy > 0.5 { 0.5 } else { 0.0 }
    };
    out.sort_by(|a, b| rank(a).total_cmp(&rank(b)));
    out
}
