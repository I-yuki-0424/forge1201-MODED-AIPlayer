//! What only the caller knows: src/skills/options.js (the per-bot switches of the work layer), src/skills/fixtures.js (owner rules on boxes
//! and beds), and the `bot.__*` fields the JS work layer hangs on a bot for the action layer (`__mineBox`, `__temps`, `__placed`,
//! `__avoidFloor`, `__noVines`, `__maxDrop`, `__preempt`). In JS the planners asked for these through callbacks (`host_rule`); here they are
//! one plain value, [`Rules`], that the caller (the work layer, ported later) fills and hands to every command. Facts the work layer's data
//! model owns (sites and their fixtures, the temporary-block registry, the shared set of the bots' own boxes) come through the [`Site`]
//! trait, implemented by that layer; the default ([`NoSite`]) is what an RL bot or a bare bot has in JS (nothing protected, no temps).

use crate::client::inv::Item;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Tool tiers (options.js TIERS).
pub const TIERS: [&str; 6] = ["wooden", "stone", "iron", "golden", "diamond", "netherite"];

/// A tier's tool policy (options.js `toolPolicy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolPolicy {
    /// used until it breaks (never counts as worn)
    UseUp,
    /// stops being used just before it breaks
    Keep,
}

/// options.js DEFAULTS (per bot; the work layer configures them).
#[derive(Clone, Debug)]
pub struct Opts {
    pub retire_worn: bool,
    pub worn_reserve: f64,
    pub worn_min: f64,
    /// per tier (TIERS order); None = no policy for it
    pub tool_policy: Option<[Option<ToolPolicy>; 6]>,
    /// the most cells one path search may expand
    pub plan_nodes: f64,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            retire_worn: false,
            worn_reserve: 0.06,
            worn_min: 8.0,
            tool_policy: None,
            plan_nodes: 20000.0,
        }
    }
}

/// `bot.__mineBox`: the pit a worker mines in (block.js `refusal`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MineBox {
    pub x0: i32,
    pub x1: i32,
    pub z0: i32,
    pub z1: i32,
    pub top: i32,
    pub bottom: i32,
}

/// One entry of the shared temporary-block registry (src/work/bot/temps.js).
#[derive(Clone, Debug, PartialEq)]
pub struct Temp {
    pub dim: String,
    pub cell: [i32; 3],
    pub item: String,
    pub kind: String,
    pub by: String,
}

/// The work layer's world facts (its data model: sites, fixtures, temps, the bots' own boxes). Every method has the answer of a bot
/// without a work layer as its default.
pub trait Site: Send + Sync {
    /// options.js `fixture(name, x, y, z)`: a block the owner placed that must never be broken (the work service's `isFixture`).
    fn fixture(&self, _name: &str, _cell: [i32; 3]) -> bool {
        false
    }
    /// `bot.__temps.get(dim, cell)`
    fn temp(&self, _dim: &str, _cell: [i32; 3]) -> Option<Temp> {
        None
    }
    /// `bot.__temps.add(entry)`
    fn add_temp(&self, _t: Temp) {}
    /// `bot.__temps.remove(dim, cell)`
    fn remove_temp(&self, _dim: &str, _cell: [i32; 3]) {}
    /// `bot.__avoidFloor(x, y, z)` for the bot `me` in `dim` (bots.js: another bot's temporary block of a kind in CLEAN_NEAR)
    fn avoid_floor(&self, _me: &str, _dim: &str, _cell: [i32; 3]) -> bool {
        false
    }
}

/// No work layer (an RL bot, a bare bot).
pub struct NoSite;
impl Site for NoSite {}

/// The caller's facts for one bot (module doc).
#[derive(Clone)]
pub struct Rules {
    pub opts: Opts,
    /// `bot.__noVines`: vines are air for this bot (the work bots set it)
    pub no_vines: bool,
    /// `bot.__maxDrop` (0 = the planner's default of 3)
    pub max_drop: f64,
    /// whether `bot.__avoidFloor` is set (the planner then asks [`Site::avoid_floor`])
    pub avoid_floor: bool,
    /// `bot.__mineBox`
    pub mine_box: Option<MineBox>,
    /// `bot.__placed`: the boxes and beds the bots placed themselves ("x,y,z"; shared by the work service's bots, not per dimension, as in JS)
    pub placed: Arc<Mutex<HashSet<[i32; 3]>>>,
    /// `bot.__temps` is set (a work bot): temporary blocks are registered and forgotten through the site
    pub temps: bool,
    pub site: Arc<dyn Site>,
    /// `bot.__preempt`: a reflex has taken the body; the running command ends `cancelled` at its next tick
    pub preempt: Arc<AtomicBool>,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            opts: Opts::default(),
            no_vines: false,
            max_drop: 0.0,
            avoid_floor: false,
            mine_box: None,
            placed: Arc::new(Mutex::new(HashSet::new())),
            temps: false,
            site: Arc::new(NoSite),
            preempt: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Rules {
    /// The rules of a work bot (bots.js: no vines, an avoid-floor rule, temps and the shared placed set).
    pub fn work(site: Arc<dyn Site>) -> Rules {
        Rules {
            no_vines: true,
            avoid_floor: true,
            temps: true,
            site,
            ..Rules::default()
        }
    }
    pub fn preempted(&self) -> bool {
        self.preempt.load(Ordering::SeqCst)
    }
    /// fixtures.js `isOwn`
    pub fn is_own(&self, c: [i32; 3]) -> bool {
        self.placed.lock().map(|s| s.contains(&c)).unwrap_or(false)
    }
    /// fixtures.js `markPlaced`: a box or a bed the bot placed is remembered.
    pub fn mark_placed(&self, name: &str, c: [i32; 3]) {
        if is_box(name) || is_bed(name) {
            if let Ok(mut s) = self.placed.lock() {
                s.insert(c);
            }
        }
    }
    /// fixtures.js `unmark`
    pub fn unmark(&self, c: [i32; 3]) {
        if let Ok(mut s) = self.placed.lock() {
            s.remove(&c);
        }
    }
}

/// options.js `usesLeft`: uses left of a damageable stack (None: it does not wear out).
pub fn uses_left(max_durability: Option<u32>, damage: i64) -> Option<f64> {
    match max_durability {
        Some(m) if m > 0 => Some(f64::from(m) - damage as f64),
        _ => None,
    }
}

/// options.js `tierOf`
pub fn tier_of(name: &str) -> Option<usize> {
    let t = name.split('_').next().unwrap_or("");
    TIERS.iter().position(|x| *x == t)
}

/// The damage of a stack (prismarine-item `durabilityUsed`: the `damage` component, type 3, a varint, on 1.20.5+; the codec names the
/// varint shape after its first user, `MaxStackSize`).
pub fn damage_of(it: &Item) -> i64 {
    use crate::proto::v767::types::SlotComponentData as D;
    for c in &it.wire.components {
        if c.type_.0 == 3 {
            if let D::MaxStackSize(d) = &c.data {
                return i64::from(*d);
            }
        }
    }
    0
}

/// options.js `isWorn`.
pub fn is_worn(opts: &Opts, it: &Item, max_durability: Option<u32>) -> bool {
    if !opts.retire_worn {
        return false;
    }
    if let (Some(p), Some(t)) = (opts.tool_policy.as_ref(), tier_of(&it.name)) {
        if p[t] == Some(ToolPolicy::UseUp) {
            return false;
        }
    }
    match uses_left(max_durability, damage_of(it)) {
        Some(left) => {
            let m = f64::from(max_durability.unwrap_or(0));
            left <= aipcore::jsmath::max(opts.worn_min, (m * opts.worn_reserve).ceil())
        }
        None => false,
    }
}

// ---- fixtures.js

/// fixtures.js BOX
pub fn is_box(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    let plain = !name.contains(':') || name.starts_with("minecraft:");
    (plain && (matches!(n, "chest" | "trapped_chest" | "barrel" | "ender_chest") || shulker(n)))
        || name == "enderstorage:ender_chest"
        || name == "enderstorage:ender_tank"
}

/// `(?:[a-z]+_)?shulker_box`
fn shulker(n: &str) -> bool {
    n == "shulker_box"
        || n.strip_suffix("_shulker_box")
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()))
}

/// fixtures.js BED: `(^|:)[a-z_]*_bed$`
pub fn is_bed(name: &str) -> bool {
    let n = name.rsplit(':').next().unwrap_or(name);
    // the regex anchors at the start or after any ':'; the part after the last ':' is the longest candidate
    let tail = |s: &str| {
        s.strip_suffix("_bed")
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
    };
    tail(name) || name.match_indices(':').any(|(i, _)| tail(&name[i + 1..])) || tail(n)
}

/// fixtures.js CONTAINER_TOP: `(^|:)(chest|trapped_chest|ender_chest|(?:[a-z]+_)?shulker_box)$`
pub fn container_top(name: &str) -> bool {
    let ok = |s: &str| matches!(s, "chest" | "trapped_chest" | "ender_chest") || shulker(s);
    ok(name) || name.match_indices(':').any(|(i, _)| ok(&name[i + 1..]))
}

/// fixtures.js `dimOf`: overworld, nether, end, or the full id without the namespace.
pub fn dim_of(dimension: Option<&str>) -> String {
    let d = dimension.unwrap_or("overworld");
    let d = d.strip_prefix("minecraft:").unwrap_or(d);
    match d {
        "the_nether" => "nether".into(),
        "the_end" => "end".into(),
        d => d.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_names() {
        for n in [
            "chest",
            "minecraft:barrel",
            "red_shulker_box",
            "shulker_box",
            "enderstorage:ender_chest",
        ] {
            assert!(is_box(n), "{n}");
        }
        for n in ["red_bed2", "x:chest", "shulker_box_x", "_shulker_box"] {
            assert!(!is_box(n), "{n}");
        }
        assert!(is_bed("red_bed") && is_bed("minecraft:white_bed") && !is_bed("bed"));
        assert!(
            container_top("chest")
                && container_top("mod:red_shulker_box")
                && !container_top("barrel")
        );
        assert_eq!(dim_of(Some("minecraft:the_nether")), "nether");
        assert_eq!(dim_of(None), "overworld");
    }
}
