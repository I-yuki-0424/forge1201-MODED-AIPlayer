//! Port of src/work/bot/tempblocks.js: which blocks a bot may use as TEMPORARY blocks (pillars, bridges, seals, the block under a falling bot)
//! and what it keeps back for them. JS keeps the operator's names in module state (`TEMP_BLOCK` at start, the console's `tempBlock` setting
//! later); here that state is a `TempBlocks` value held once per host (`work::shared::WorkShared`), read by every bot.

use super::pat::az_;
use crate::data::BoundingBox;
use crate::data::Registry;

pub const RESERVE: f64 = 64.0;
pub const LOW_MAX: f64 = 8.0;
pub const HARDNESS_MAX: f64 = 4.0;
const LOW_FIXED: [&str; 39] = [
    "dirt",
    "coarse_dirt",
    "rooted_dirt",
    "grass_block",
    "podzol",
    "mycelium",
    "mud",
    "packed_mud",
    "cobblestone",
    "mossy_cobblestone",
    "cobbled_deepslate",
    "stone",
    "deepslate",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "calcite",
    "dripstone_block",
    "smooth_basalt",
    "basalt",
    "netherrack",
    "blackstone",
    "end_stone",
    "sandstone",
    "red_sandstone",
    "terracotta",
    "clay",
    "moss_block",
    "limestone",
    "scoria",
    "scorchia",
    "ochrum",
    "crimsite",
    "veridium",
    "asurine",
    "weathered_limestone",
    "gabbro",
    "dolomite",
];
pub const BASE_FIXED: [&str; 10] = [
    "cobblestone",
    "cobbled_deepslate",
    "dirt",
    "netherrack",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "deepslate",
];
pub const HAND: [&str; 3] = ["dirt", "coarse_dirt", "grass_block"];

/// `GRAVITY`: /(^|_)(sand|gravel)$|concrete_powder|(^|_)anvil$|dragon_egg|scaffolding|^suspicious_/
pub fn gravity(n: &str) -> bool {
    n == "sand"
        || n == "gravel"
        || n.ends_with("_sand")
        || n.ends_with("_gravel")
        || n.contains("concrete_powder")
        || n == "anvil"
        || n.ends_with("_anvil")
        || n.contains("dragon_egg")
        || n.contains("scaffolding")
        || n.starts_with("suspicious_")
}
/// `SHAPE`: /(_slab|...|glass)$|^snow$|^glass$/
pub fn shape(n: &str) -> bool {
    [
        "_slab",
        "_stairs",
        "_wall",
        "_fence",
        "_fence_gate",
        "_button",
        "_pressure_plate",
        "_trapdoor",
        "_door",
        "_sign",
        "_carpet",
        "_pane",
        "_bars",
        "_layer",
        "_head",
        "_skull",
        "_banner",
        "_bed",
        "candle",
        "lantern",
        "chain",
        "torch",
        "rail",
        "ladder",
        "vine",
        "snow",
        "sapling",
        "flower",
        "leaves",
        "glass",
    ]
    .iter()
    .any(|s| n.ends_with(s))
}
fn strip(n: &str) -> &str {
    n.strip_prefix("minecraft:").unwrap_or(n)
}

/// The operator's temporary blocks and whether they are the only ones (the test worlds).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TempBlocks {
    pub extra: Vec<String>,
    /// `ONLY`: fixed at start from `TEMP_BLOCK` (later `setExtra` calls change the names, not this)
    pub only_mode: bool,
}

impl TempBlocks {
    /// From the process environment's `TEMP_BLOCK` ("pumpkin[,...]"). The names are matched literally (JS builds a regex of them).
    pub fn from_env(v: Option<&str>) -> TempBlocks {
        let extra: Vec<String> = v
            .unwrap_or("")
            .split(',')
            .map(|x| strip(x.trim()).to_string())
            .filter(|x| !x.is_empty())
            .collect();
        let only_mode = !extra.is_empty();
        TempBlocks { extra, only_mode }
    }
    /// `setExtra(names)`: the console setting `tempBlock`.
    pub fn set_extra(&mut self, names: &[String]) -> Result<Vec<String>, String> {
        let list: Vec<String> = names
            .iter()
            .map(|x| strip(super::js::trim(x)).to_string())
            .filter(|x| !x.is_empty())
            .collect();
        for n in &list {
            let ok = (1..=40).contains(&n.len())
                && n.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
            if !ok {
                let q = crate::work::jobs::blueprint::json_str(n);
                return Err(format!(
                    "temporary block: an item name (a-z, 0-9, _), not {}",
                    crate::build::ledger::utf16_head(&q, 30)
                ));
            }
        }
        if list.len() > 5 {
            return Err("temporary blocks: at most 5 names".into());
        }
        let mut uniq: Vec<String> = Vec::new();
        for n in list {
            if !uniq.contains(&n) {
                uniq.push(n);
            }
        }
        self.extra = uniq.clone();
        Ok(uniq)
    }
    /// `setExtra("a,b")`.
    pub fn set_extra_str(&mut self, s: &str) -> Result<Vec<String>, String> {
        let v: Vec<String> = s.split(',').map(str::to_string).collect();
        self.set_extra(&v)
    }
    /// `preferred()`: the item a builder fetches.
    pub fn preferred(&self) -> &str {
        self.extra
            .first()
            .map(|s| s.as_str())
            .unwrap_or("cobblestone")
    }
    /// `only()`.
    pub fn only(&self) -> Vec<String> {
        if self.only_mode {
            self.extra.clone()
        } else {
            Vec::new()
        }
    }
    /// `BASE`: the operator's names, then the fixed preference.
    pub fn base(&self) -> Vec<&str> {
        self.extra
            .iter()
            .map(|s| s.as_str())
            .chain(BASE_FIXED.iter().copied())
            .collect()
    }
    /// `LOW_NAME`: /^(?:minecraft:|create:)?(?:EXTRA|LOW_FIXED)$/
    pub fn low_name(&self, n: &str) -> bool {
        let t = n
            .strip_prefix("minecraft:")
            .or_else(|| n.strip_prefix("create:"));
        let is = |s: &str| self.extra.iter().any(|e| e == s) || LOW_FIXED.contains(&s);
        is(n) || t.is_some_and(is)
    }

    /// `isTemp(name, registry, valueOf)`.
    pub fn is_temp(
        &self,
        name: &str,
        registry: Option<&Registry>,
        value_of: Option<&dyn Fn(&str) -> f64>,
    ) -> bool {
        let n = strip(name);
        if n.is_empty() || gravity(n) || shape(n) {
            return false;
        }
        if self.only_mode && !self.extra.is_empty() && !self.extra.iter().any(|e| e == n) {
            return false;
        }
        let mut low = self.low_name(n);
        if !low {
            if let (Some(_), Some(v)) = (registry, value_of) {
                low = v(n) <= LOW_MAX;
            }
        }
        if !low {
            return false;
        }
        let Some(reg) = registry else { return true };
        // blocksByName[n] || blocksByName[name] (the Registry's own lookup accepts minecraft: too: the same block)
        let Some(b) = reg.block_by_name(n).or_else(|| reg.block_by_name(name)) else {
            return false;
        };
        if b.bounding_box != BoundingBox::Block || !b.diggable {
            return false;
        }
        !(b.hardness < 0.0 || b.hardness > HARDNESS_MAX)
    }

    fn have(held: &[(String, f64)]) -> Vec<(String, f64)> {
        let mut have: Vec<(String, f64)> = Vec::new();
        for (name, count) in held {
            let n = strip(name);
            match have.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 += count,
                None => have.push((n.to_string(), *count)),
            }
        }
        have
    }

    /// `order(held, registry, {hand, valueOf})`: the qualifying kinds, best first.
    pub fn order(
        &self,
        held: &[(String, f64)],
        registry: Option<&Registry>,
        hand: bool,
        value_of: Option<&dyn Fn(&str) -> f64>,
    ) -> Vec<String> {
        let base = self.base();
        let rank = |n: &str| base.iter().position(|b| *b == n).unwrap_or(base.len());
        let h = |n: &str| if hand && !HAND.contains(&n) { 1 } else { 0 };
        let mut ok: Vec<(String, f64)> = Self::have(held)
            .into_iter()
            .filter(|(n, c)| *c >= 1.0 && self.is_temp(n, registry, value_of))
            .collect();
        ok.sort_by(|a, b| {
            h(&a.0)
                .cmp(&h(&b.0))
                .then(rank(&a.0).cmp(&rank(&b.0)))
                .then(b.1.total_cmp(&a.1))
                .then_with(|| {
                    if a.0.encode_utf16().lt(b.0.encode_utf16()) {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    }
                })
        });
        ok.into_iter().map(|x| x.0).collect()
    }

    /// `choose(held, registry, {min, hand, valueOf})`: the first qualifying kind with at least `min`.
    pub fn choose(
        &self,
        held: &[(String, f64)],
        registry: Option<&Registry>,
        min: f64,
        hand: bool,
        value_of: Option<&dyn Fn(&str) -> f64>,
    ) -> Option<String> {
        let min = if min == 0.0 || min.is_nan() { 1.0 } else { min };
        let have = Self::have(held);
        self.order(held, registry, hand, value_of)
            .into_iter()
            .find(|n| have.iter().find(|e| e.0 == *n).map_or(0.0, |e| e.1) >= min)
    }

    /// `reserve(stacks, n, registry, valueOf)`: what to keep back when storing, over as few kinds as possible.
    pub fn reserve(
        &self,
        stacks: &[(String, f64)],
        n: f64,
        registry: Option<&Registry>,
        value_of: Option<&dyn Fn(&str) -> f64>,
    ) -> Vec<(String, f64)> {
        let get = |k: &str| {
            let v = |key: &str| {
                stacks
                    .iter()
                    .find(|e| e.0 == key)
                    .map(|e| e.1)
                    .filter(|c| *c != 0.0 && !c.is_nan())
            };
            v(k).or_else(|| v(&format!("minecraft:{k}"))).unwrap_or(0.0)
        };
        let base = self.base();
        let idx = |k: &str| base.iter().position(|b| *b == k).map_or(-1, |p| p as i64);
        let mut kinds: Vec<(String, f64)> = self
            .order(stacks, registry, false, value_of)
            .into_iter()
            .map(|k| (k.clone(), get(&k)))
            .collect();
        kinds.sort_by(|a, b| b.1.total_cmp(&a.1).then(idx(&a.0).cmp(&idx(&b.0))));
        let mut out: Vec<(String, f64)> = Vec::new();
        let mut left = n;
        for (k, c) in kinds {
            if left <= 0.0 {
                break;
            }
            let take = c.min(left);
            set(&mut out, &k, take);
            left -= take;
        }
        if self.only_mode {
            for e in &self.extra {
                let c = get(e);
                if c > out.iter().find(|x| x.0 == *e).map_or(0.0, |x| x.1) {
                    set(&mut out, e, c);
                }
            }
        }
        out
    }

    /// `scanBox(bot, box, names, before)`: the cells of the box that hold one of `names` (default: `only()`), unloaded cells counted.
    pub fn scan_box(
        &self,
        name_at: &dyn Fn(i32, i32, i32) -> Option<String>,
        b: [i32; 6],
        names: Option<&[String]>,
        before: Option<&std::collections::HashSet<(i32, i32, i32)>>,
    ) -> (Vec<(i32, i32, i32, String)>, usize) {
        let want: Vec<String> = names.map(|n| n.to_vec()).unwrap_or_else(|| self.only());
        let mut cells = Vec::new();
        let mut unloaded = 0;
        if want.is_empty() {
            return (cells, unloaded);
        }
        let [x0, x1, y0, y1, z0, z1] = b;
        for x in x0..=x1 {
            for z in z0..=z1 {
                for y in y0..=y1 {
                    match name_at(x, y, z) {
                        None => unloaded += 1,
                        Some(n) => {
                            if want.contains(&n) && !before.is_some_and(|s| s.contains(&(x, y, z)))
                            {
                                cells.push((x, y, z, n));
                            }
                        }
                    }
                }
            }
        }
        (cells, unloaded)
    }
}

fn set(o: &mut Vec<(String, f64)>, k: &str, v: f64) {
    match o.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => o.push((k.to_string(), v)),
    }
}

/// `reservedOf(bot, name)`: how many of `name` a job holds back on this bot (`bot.__reserve`).
pub fn reserved_of(reserve: &[(String, f64)], name: &str) -> f64 {
    let n = strip(name);
    reserve
        .iter()
        .find(|e| e.0 == n)
        .map_or(0.0, |e| if e.1.is_nan() { 0.0 } else { e.1 })
}

/// `freeHeld(bot)`: the pack less what a job holds back.
pub fn free_held(items: &[(String, f64)], reserve: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut have: Vec<(String, f64)> = Vec::new();
    for (name, count) in items {
        let n = strip(name);
        match have.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 += count,
            None => have.push((n.to_string(), *count)),
        }
    }
    have.into_iter()
        .map(|(n, c)| (n.clone(), c - reserved_of(reserve, &n)))
        .filter(|e| e.1 > 0.0)
        .collect()
}

/// `[a-z_]` (used by callers that validate names the same way).
pub fn lower_name(s: &str) -> bool {
    az_(s, true)
}
