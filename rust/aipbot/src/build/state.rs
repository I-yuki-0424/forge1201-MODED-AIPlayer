//! Port of src/build/state.js: block states for the builder (bare names, properties as strings), which properties the builder decides,
//! what a cell must become (the blueprint normalised), whether a cell matches, and which item places a block. Pure.

use crate::proto::nbt::Nbt;
use crate::work::js::{self, Props};
use crate::work::nbtfile::{entries, js_string};
use crate::work::pat::dot_suffix;

/// A state as the builder compares it: a bare name and string properties in their order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct St {
    pub name: String,
    pub props: Props,
}
impl St {
    pub fn new(name: &str, props: Props) -> St {
        St {
            name: name.to_string(),
            props,
        }
    }
    pub fn prop(&self, k: &str) -> Option<&str> {
        js::get(&self.props, k)
    }
}

pub fn is_air(n: &str) -> bool {
    matches!(n, "air" | "cave_air" | "void_air")
}
pub fn is_fluid(n: &str) -> bool {
    n == "water" || n == "lava"
}

/// `bare('minecraft:stone')`.
pub fn bare(n: &str) -> &str {
    crate::work::pat::bare(n)
}

/// `str(name, props)`: the command syntax `minecraft:name[a=b,c=d]` (properties in their order).
pub fn str_of(name: &str, p: &[(String, String)]) -> String {
    let mut s = format!("minecraft:{}", bare(name));
    if !p.is_empty() {
        s.push('[');
        s.push_str(
            &p.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(","),
        );
        s.push(']');
    }
    s
}

fn derived_always(k: &str) -> bool {
    matches!(
        k,
        "power"
            | "powered"
            | "triggered"
            | "enabled"
            | "extended"
            | "in_wall"
            | "occupied"
            | "instrument"
            | "short"
            | "distance"
            | "snowy"
            | "locked"
            | "attached"
            | "disarmed"
            | "has_record"
            | "has_book"
            | "bloom"
            | "shrieking"
            | "can_summon"
            | "sculk_sensor_phase"
            | "tip"
            | "thickness"
            | "berries"
            | "unstable"
    )
}
/// `CONNECTS` of state.js: /^(.*_fence|.*_pane|glass_pane|iron_bars|.*_wall|redstone_wire|tripwire|chorus_plant|.*_mushroom_block|mushroom_stem|fire|vine|glow_lichen|sculk_vein|resin_clump)$/
pub fn connects(n: &str) -> bool {
    dot_suffix(n, "_fence")
        || dot_suffix(n, "_pane")
        || dot_suffix(n, "_wall")
        || dot_suffix(n, "_mushroom_block")
        || matches!(
            n,
            "glass_pane"
                | "iron_bars"
                | "redstone_wire"
                | "tripwire"
                | "chorus_plant"
                | "mushroom_stem"
                | "fire"
                | "vine"
                | "glow_lichen"
                | "sculk_vein"
                | "resin_clump"
        )
}
/// `FACE_DECIDED`: /^(vine|glow_lichen|sculk_vein|resin_clump|.*_mushroom_block|mushroom_stem)$/
pub fn face_decided(n: &str) -> bool {
    matches!(
        n,
        "vine" | "glow_lichen" | "sculk_vein" | "resin_clump" | "mushroom_stem"
    ) || dot_suffix(n, "_mushroom_block")
}
fn dirs6(k: &str) -> bool {
    matches!(k, "north" | "south" | "east" | "west" | "up" | "down")
}

/// `decided(name, k)`: does the builder decide property `k` (it must match) or the world (ignored)?
pub fn decided(name: &str, k: &str) -> bool {
    let n = bare(name);
    if derived_always(k) {
        return false;
    }
    if k == "lit" {
        return n.contains("candle") || n.contains("campfire");
    }
    if k == "waterlogged" {
        return true;
    }
    if k == "shape" && n.ends_with("_stairs") {
        return false;
    }
    if k == "type" && n.ends_with("chest") {
        return true;
    }
    if dirs6(k) && connects(n) && !face_decided(n) {
        return false;
    }
    if k == "open" && (n == "iron_door" || n == "iron_trapdoor") {
        return false;
    }
    if k == "level" && (n == "water" || n == "lava") {
        return true;
    }
    if k == "axis" && n == "nether_portal" {
        return true;
    }
    if matches!(
        k,
        "age" | "stage" | "moisture" | "hatch" | "charges" | "honey_level" | "dusted"
    ) {
        return false;
    }
    true
}

/// `decidedProps(name, p)`.
pub fn decided_props(name: &str, p: &[(String, String)]) -> Props {
    p.iter()
        .filter(|(k, _)| decided(name, k))
        .cloned()
        .collect()
}

fn level(p: &[(String, String)]) -> f64 {
    js::number_or(js::get(p, "level"), 0.0)
}

/// `matches(want, have)`.
pub fn matches(want: &St, have: &St) -> bool {
    let (wn, hn) = (bare(&want.name), bare(&have.name));
    if is_air(wn) {
        return is_air(hn);
    }
    if is_fluid(wn) {
        if wn != hn {
            return false;
        }
        let (wl, hl) = (level(&want.props), level(&have.props));
        return if wl == 0.0 { hl == 0.0 } else { true };
    }
    if wn != hn {
        return false;
    }
    for (k, v) in decided_props(wn, &want.props) {
        let h = js::get(&have.props, &k);
        if h.is_none() || h == Some(v.as_str()) {
            continue;
        }
        if k == "type" && wn.ends_with("chest") && v == "right" && h == Some("single") {
            continue;
        }
        return false;
    }
    true
}

/// `dynamicPair(want, have)`: a difference the circuit makes (a piston head, a block in motion, a flow).
pub fn dynamic_pair(want: &St, have: &St) -> bool {
    let (wn, hn) = (bare(&want.name), bare(&have.name));
    let moving = |n: &str| n == "piston_head" || n == "moving_piston";
    if moving(hn) && (is_air(wn) || moving(wn)) {
        return true;
    }
    if moving(wn) && is_air(hn) {
        return true;
    }
    if is_fluid(wn) && level(&want.props) > 0.0 && (is_air(hn) || hn == wn) {
        return true;
    }
    false
}

/// The value of a simplified block-entity field as `normalise` reads it: `nbt.simplify(te).blockState`.
fn block_state_of(te: &Nbt) -> Option<&Nbt> {
    te.get("blockState")
}

/// `normalise(name, p, nbt)`: the blueprint cell as the builder must leave it (a moving_piston becomes the block it carries, a bed nobody
/// sleeps in, every air `air`). `te`: the block entity (typed NBT) or None.
pub fn normalise(name: &str, p: &[(String, String)], te: Option<&Nbt>) -> St {
    let mut n = bare(name).to_string();
    let mut q: Props = p.to_vec();
    if n == "moving_piston" {
        match te.and_then(block_state_of) {
            Some(bs @ Nbt::Compound(_)) if bs.get("Name").is_some_and(truthy) => {
                n = bare(&bs.get("Name").map(js_string).unwrap_or_default()).to_string();
                q = simple_props(bs.get("Properties"));
            }
            Some(Nbt::String(s)) => {
                n = bare(s).to_string();
                q = Props::new();
            }
            Some(bs @ Nbt::Compound(_)) if bs.get("id").is_some_and(truthy) => {
                n = bare(&bs.get("id").map(js_string).unwrap_or_default()).to_string();
                q = simple_props(bs.get("properties"));
            }
            _ => {
                n = "air".into();
                q = Props::new();
            }
        }
    }
    if n.ends_with("_bed") && js::get(&q, "occupied") == Some("true") {
        js::set(&mut q, "occupied", "false");
    }
    if is_air(&n) {
        n = "air".into();
        q = Props::new();
    }
    St { name: n, props: q }
}
/// A simplified tag's truthiness (a non-empty string, a non-zero number, any object).
fn truthy(v: &Nbt) -> bool {
    match v {
        Nbt::String(s) => !s.is_empty(),
        Nbt::Byte(x) => *x != 0,
        Nbt::Short(x) => *x != 0,
        Nbt::Int(x) => *x != 0,
        Nbt::Float(x) => *x != 0.0 && !x.is_nan(),
        Nbt::Double(x) => *x != 0.0 && !x.is_nan(),
        Nbt::End => false,
        _ => true,
    }
}
/// `props(simplified compound)`: `String(v)` of each value.
fn simple_props(c: Option<&Nbt>) -> Props {
    let mut out = Props::new();
    if let Some(c) = c {
        for (k, v) in entries(c) {
            js::set(&mut out, k, &js_string(v));
        }
    }
    out
}

fn item_of_table(n: &str) -> Option<&'static str> {
    Some(match n {
        "redstone_wire" => "redstone",
        "wall_torch" => "torch",
        "redstone_wall_torch" => "redstone_torch",
        "soul_wall_torch" => "soul_torch",
        "tripwire" => "string",
        "water" => "water_bucket",
        "lava" => "lava_bucket",
        "powder_snow" => "powder_snow_bucket",
        "nether_portal" | "fire" | "soul_fire" => "flint_and_steel",
        "bubble_column" => "water_bucket",
        "cocoa" => "cocoa_beans",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroots" => "beetroot_seeds",
        "wheat" => "wheat_seeds",
        "melon_stem" => "melon_seeds",
        "pumpkin_stem" => "pumpkin_seeds",
        "sweet_berry_bush" => "sweet_berries",
        "cave_vines" | "cave_vines_plant" => "glow_berries",
        "kelp_plant" => "kelp",
        "twisting_vines_plant" => "twisting_vines",
        "weeping_vines_plant" => "weeping_vines",
        "big_dripleaf_stem" => "big_dripleaf",
        "redstone_ore" => "redstone_ore",
        "copper_wall_torch" => "copper_torch",
        _ => return None,
    })
}

/// `itemOf(name, p)`: the item for a target state, or None when no item places it.
pub fn item_of(name: &str, p: &[(String, String)]) -> Option<String> {
    let n = bare(name);
    if is_air(n)
        || n == "piston_head"
        || n == "moving_piston"
        || n == "end_portal"
        || n == "end_gateway"
    {
        return None;
    }
    if n.ends_with("_bed") && js::get(p, "part") == Some("head") {
        return None;
    }
    let tall = matches!(
        n,
        "tall_grass"
            | "large_fern"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "pitcher_plant"
            | "tall_seagrass"
            | "small_dripleaf"
    );
    if (n.ends_with("_door") || tall) && js::get(p, "half") == Some("upper") {
        return None;
    }
    if is_fluid(n) && level(p) > 0.0 {
        return None;
    }
    // String.replace(string, string) replaces the FIRST occurrence (a name holding the pattern twice keeps the second)
    let first = |from: &str, to: &str| n.replacen(from, to, 1);
    if n.ends_with("_wall_sign") {
        return Some(first("_wall_sign", "_sign"));
    }
    if n.ends_with("_wall_hanging_sign") {
        return Some(first("_wall_hanging_sign", "_hanging_sign"));
    }
    if n.ends_with("_wall_banner") {
        return Some(first("_wall_banner", "_banner"));
    }
    if n.ends_with("_wall_head") || n.ends_with("_wall_skull") {
        return Some(first("_wall_", "_"));
    }
    if n.ends_with("_wall_fan") {
        return Some(first("_wall_fan", "_fan"));
    }
    if n.starts_with("potted_") {
        return Some("flower_pot".into());
    }
    if n.ends_with("_cauldron") {
        return Some("cauldron".into());
    }
    Some(
        item_of_table(n)
            .map(str::to_string)
            .unwrap_or_else(|| n.to_string()),
    )
}
