//! src/work/bot/janitor.js, the upkeep planner (its data side, VALUES / TOOL / FOOD, is work::values): `plan` (what to throw away or store
//! so that enough slots are free, lowest value first), `restock`, `inventory_of`, and the spots for a station or a carried shulker box. The
//! runner that carries a plan out (`maintain`) is the env's ([`super::env`]).

use crate::work::sites::Sites;
use crate::work::tempblocks::TempBlocks;
use crate::work::values::{is_food, is_tool, value_of};

/// janitor.js CONTAINER: `/(^|_)shulker_box$|^ender_chest$|^chest$|^barrel$|^enderstorage:ender_(chest|tank)$|^enderstorage:ender_pouch$/`
pub fn is_container(n: &str) -> bool {
    n == "shulker_box"
        || n.ends_with("_shulker_box")
        || matches!(
            n,
            "ender_chest"
                | "chest"
                | "barrel"
                | "enderstorage:ender_chest"
                | "enderstorage:ender_tank"
                | "enderstorage:ender_pouch"
        )
}

/// janitor.js STACK_ONE
pub fn stack_one(n: &str) -> bool {
    [
        "_pickaxe",
        "_axe",
        "_shovel",
        "_hoe",
        "_sword",
        "_helmet",
        "_chestplate",
        "_leggings",
        "_boots",
        "bucket",
    ]
    .iter()
    .any(|s| n.contains(s))
        || n.ends_with("shulker_box")
        || n.ends_with("_boat")
        || matches!(
            n,
            "shield"
                | "bow"
                | "crossbow"
                | "ender_chest"
                | "enderstorage:ender_chest"
                | "enderstorage:ender_tank"
                | "enderstorage:ender_pouch"
                | "elytra"
                | "trident"
                | "shears"
                | "fishing_rod"
                | "flint_and_steel"
                | "saddle"
                | "minecart"
        )
}

/// A depot (`{kind: 'chest'|'shulker', x, y, z, item?}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Depot {
    pub kind: String,
    pub cell: [i32; 3],
    pub item: Option<String>,
}

/// janitor.js `pitPolicy(over)` as a value (the fields `plan` and `maintain` read).
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub free_low: Option<f64>,
    pub surplus_trip: Option<f64>,
    pub free_target: f64,
    pub never_toss: f64,
    /// item -> (min, max), in key order
    pub keep: Vec<(String, f64, f64)>,
    pub dump_all: bool,
    pub store_min: f64,
    pub discard_worn: bool,
    pub food: f64,
    pub food_item: Option<String>,
    pub depot: Option<Depot>,
    pub temp_reserve: Option<f64>,
    /// `policy.value`: the operator's values
    pub value: Vec<(String, f64)>,
    /// `policy.stack`: stack sizes
    pub stack: Vec<(String, f64)>,
}

impl Default for Policy {
    /// `pitPolicy()`
    fn default() -> Self {
        Policy {
            free_low: Some(6.0),
            surplus_trip: Some(3.0),
            free_target: 18.0,
            never_toss: 60.0,
            keep: vec![
                ("cobblestone".into(), 16.0, 64.0),
                ("dirt".into(), 0.0, 32.0),
                ("cobbled_deepslate".into(), 16.0, 64.0),
            ],
            dump_all: true,
            store_min: 0.0,
            discard_worn: true,
            food: 8.0,
            food_item: None,
            depot: None,
            temp_reserve: None,
            value: Vec::new(),
            stack: Vec::new(),
        }
    }
}

impl Policy {
    pub fn value_of(&self, n: &str) -> f64 {
        value_of(n, &self.value)
    }
    fn keep_of(&self, n: &str) -> Option<(f64, f64)> {
        self.keep.iter().find(|k| k.0 == n).map(|k| (k.1, k.2))
    }
    /// janitor.js `stackOf(name, policy)`
    pub fn stack_of(&self, n: &str) -> f64 {
        if let Some((_, v)) = self
            .stack
            .iter()
            .find(|s| s.0 == n)
            .filter(|s| s.1 != 0.0 && !s.1.is_nan())
        {
            return *v;
        }
        if stack_one(n) {
            1.0
        } else if [
            "ender_pearl",
            "snowball",
            "egg",
            "sign",
            "bucket",
            "honey_bottle",
        ]
        .iter()
        .any(|p| n.starts_with(p))
        {
            16.0
        } else {
            64.0
        }
    }
    pub fn slots_of(&self, n: &str, count: f64) -> f64 {
        (count / self.stack_of(n)).ceil()
    }
}

/// One operation of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Op {
    pub op: &'static str,
    pub item: String,
    pub count: f64,
    pub why: &'static str,
    pub damage: Option<i64>,
}

/// A worn tool stack (inventoryOf's `worn`).
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    pub name: String,
    pub damage: i64,
    pub left: f64,
    pub keep: bool,
}

/// What `plan` reads of the pack (inventoryOf).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inv {
    pub items: Vec<(String, f64)>,
    pub slots_free: f64,
    pub worn: Vec<Worn>,
}

fn protected_item(n: &str) -> bool {
    is_tool(n)
        || is_food(n)
        || is_container(n)
        || n == "stick"
        || n.ends_with("_planks")
        || n.ends_with("_log")
}

/// janitor.js `mergeOps`
pub fn merge_ops(ops: Vec<Op>) -> Vec<Op> {
    let mut out: Vec<Op> = Vec::new();
    let mut at: Vec<(String, usize)> = Vec::new();
    for o in ops {
        if !(o.op == "deposit" || o.op == "toss") || o.damage.is_some() {
            out.push(o);
            continue;
        }
        let k = format!("{}|{}", o.op, o.item);
        match at.iter().find(|e| e.0 == k) {
            Some((_, i)) => out[*i].count += o.count,
            None => {
                at.push((k, out.len()));
                out.push(o);
            }
        }
    }
    out
}

/// janitor.js `plan(items, slotsFree, policy, worn)`. `sites`: the policy's sites (`policy.sites`), `tb`: tempblocks.js module state.
pub fn plan(inv: &Inv, p: &Policy, sites: Option<&Sites>, tb: &TempBlocks) -> Vec<Op> {
    merge_ops(plan_raw(inv, p, sites, tb))
}

fn plan_raw(inv: &Inv, p: &Policy, sites: Option<&Sites>, tb: &TempBlocks) -> Vec<Op> {
    let mut ops: Vec<Op> = Vec::new();
    for wn in inv.worn.iter().take(12) {
        if wn.keep {
            ops.push(Op {
                op: "stash",
                item: wn.name.clone(),
                count: 1.0,
                why: "keep_worn",
                damage: Some(wn.damage),
            });
        } else if p.discard_worn {
            ops.push(Op {
                op: "toss",
                item: wn.name.clone(),
                count: 1.0,
                why: "worn_out",
                damage: Some(wn.damage),
            });
        }
    }
    let mut stacks: Vec<(String, f64)> = Vec::new();
    for (n, c) in &inv.items {
        match stacks.iter_mut().find(|e| e.0 == *n) {
            Some(e) => e.1 += c,
            None => stacks.push((n.clone(), *c)),
        }
    }
    let has_sites = sites.is_some_and(|s| !s.list().is_empty());
    let dispose = |ops: &mut Vec<Op>, item: &str, count: f64, why: &'static str| {
        let out = |ops: &mut Vec<Op>, op: &'static str| {
            if count > 0.0 {
                ops.push(Op {
                    op,
                    item: item.to_string(),
                    count,
                    why,
                    damage: None,
                });
            }
        };
        let v = p.value_of(item);
        let stores = sites.map_or(0, |s| s.stores_for(item, None, &p.value).len());
        if p.depot.is_none() && stores == 0 {
            if v < p.never_toss {
                out(ops, "toss");
            }
            return;
        }
        if p.depot.is_some() || has_sites {
            let own = sites.and_then(|s| s.class_site(item, &p.value));
            if p.store_min > 0.0 && v < p.store_min && v < p.never_toss && own.is_none() {
                out(ops, "toss");
            } else {
                out(ops, "deposit");
            }
        } else if v < p.never_toss {
            out(ops, "toss");
        }
    };
    let vf = |n: &str| p.value_of(n);
    let held = tb.reserve(
        &stacks,
        p.temp_reserve.unwrap_or(crate::work::tempblocks::RESERVE),
        None,
        Some(&vf),
    );
    let min_of = |n: &str| {
        let k = p
            .keep_of(n)
            .map_or(0.0, |k| if k.0.is_nan() { 0.0 } else { k.0 });
        let h = held.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
        aipcore::jsmath::max(k, h)
    };
    let mut free = inv.slots_free;
    for st in stacks.iter_mut() {
        let (n, have) = (st.0.clone(), st.1);
        if let Some((_, max)) = p.keep_of(&n) {
            if have > max {
                let extra = have - max;
                let (before, after) = (p.slots_of(&n, have), p.slots_of(&n, max));
                let o = ops.len();
                dispose(&mut ops, &n, extra, "surplus");
                if ops.len() > o {
                    free += before - after;
                    st.1 = max;
                }
            }
        }
    }
    let low = p.free_low.unwrap_or(p.free_target);
    if inv.slots_free >= low {
        let slots: f64 = ops
            .iter()
            .filter(|o| o.op == "deposit" && o.why == "surplus")
            .map(|o| p.slots_of(&o.item, o.count))
            .sum();
        if slots < p.surplus_trip.unwrap_or(1.0) {
            return ops
                .into_iter()
                .filter(|o| !(o.op == "deposit" && o.why == "surplus"))
                .collect();
        }
    }
    let dump_all = p.dump_all && (p.depot.is_some() || has_sites);
    let trip = dump_all && ops.iter().any(|o| o.op == "deposit");
    if free >= low && !trip {
        return ops;
    }
    let mut cand: Vec<(String, f64, f64, f64)> = stacks
        .iter()
        .filter(|(n, _)| !protected_item(n))
        .map(|(n, have)| (n.clone(), *have, p.value_of(n), min_of(n)))
        .filter(|c| c.1 > c.3)
        .collect();
    super::v8sort::sort(&mut cand, |a, b| {
        let d = a.2 - b.2;
        if d != 0.0 {
            d
        } else {
            b.1 - a.1
        }
    });
    for (n, have, v, min) in cand {
        if free >= p.free_target && !dump_all {
            break;
        }
        if p.depot.is_none() && !has_sites && v >= p.never_toss {
            continue;
        }
        let take = have - min;
        let gain = p.slots_of(&n, have) - p.slots_of(&n, min);
        let o = ops.len();
        dispose(&mut ops, &n, take, "make_room");
        if ops.len() > o {
            free += gain;
        }
    }
    ops
}

/// janitor.js `restock(items, policy)`: protected minimums the pack lacks, and food.
pub fn restock(items: &[(String, f64)], p: &Policy) -> Vec<(String, f64)> {
    if p.depot.is_none() {
        return Vec::new();
    }
    let have = |n: &str| items.iter().filter(|i| i.0 == n).map(|i| i.1).sum::<f64>();
    let mut want = Vec::new();
    for (n, min, _) in &p.keep {
        if have(n) < *min {
            want.push((n.clone(), min - have(n)));
        }
    }
    let food: f64 = items.iter().filter(|i| is_food(&i.0)).map(|i| i.1).sum();
    if let Some(f) = &p.food_item {
        if food < p.food {
            want.push((f.clone(), p.food - food));
        }
    }
    want
}

/// janitor.js `inventoryOf(bot)`: the pack by name, the free slots (36 less the stacks), the worn tools (options.isWorn).
pub fn inventory_of(bot: &crate::bot::Bot, rules: &crate::skills::Rules) -> Inv {
    let list = bot.inv.inventory.items();
    let mut items: Vec<(String, f64)> = Vec::new();
    for (_, i) in &list {
        match items.iter_mut().find(|e| *e.0 == *i.name) {
            Some(e) => e.1 += f64::from(i.count),
            None => items.push((i.name.to_string(), f64::from(i.count))),
        }
    }
    let slots_free = 36.0 - list.len() as f64;
    let mut worn = Vec::new();
    for (_, i) in &list {
        let max = bot
            .kit
            .reg
            .item_by_name(&i.name)
            .and_then(|d| d.max_durability);
        if max.is_none_or(|m| m == 0) || !is_tool(&i.name) {
            continue;
        }
        if crate::skills::options::is_worn(&rules.opts, i, max) {
            let damage = crate::skills::options::damage_of(i);
            let keep = match (
                rules.opts.tool_policy.as_ref(),
                crate::skills::options::tier_of(&i.name),
            ) {
                (Some(pol), Some(t)) => pol[t] == Some(crate::skills::options::ToolPolicy::Keep),
                _ => false,
            };
            worn.push(Worn {
                name: i.name.to_string(),
                damage,
                left: f64::from(max.unwrap_or(0)) - damage as f64,
                keep,
            });
        }
    }
    Inv {
        items,
        slots_free,
        worn,
    }
}

type KindAt<'a> = dyn FnMut(i32, i32, i32) -> crate::skills::world::K + 'a;
use crate::skills::world::K;

/// janitor.js `shulkerSpot(w, f)`: a cell beside the feet with air above and solid below.
pub fn shulker_spot(w: &mut KindAt, f: [i32; 3]) -> Option<[i32; 3]> {
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let (x, z) = (f[0] + dx, f[2] + dz);
        if w(x, f[1], z) == K::Air && w(x, f[1] + 1, z) == K::Air && w(x, f[1] - 1, z) == K::Solid {
            return Some([x, f[1], z]);
        }
    }
    None
}

/// janitor.js `freeSpots(w, f, radius)`: free floor cells for a station near the feet, nearest first.
pub fn free_spots(w: &mut KindAt, f: [i32; 3], radius: i32) -> Vec<[i32; 3]> {
    let mut out: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            if dx == 0 && dz == 0 {
                continue;
            }
            for dy in [0, 1, -1] {
                let (x, y, z) = (f[0] + dx, f[1] + dy, f[2] + dz);
                if w(x, y, z) == K::Air && w(x, y + 1, z) == K::Air && w(x, y - 1, z) == K::Solid {
                    out.push((
                        [x, y, z],
                        aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz)) + f64::from(dy.abs()),
                    ));
                    break;
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out.into_iter().map(|e| e.0).collect()
}

/// janitor.js `attachSpots(w, f, radius)`: air cells next to a solid block near the feet (not the bot's own two cells), nearest first.
pub fn attach_spots(w: &mut KindAt, f: [i32; 3], radius: i32) -> Vec<[i32; 3]> {
    let n6 = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ];
    let mut out: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 && (dy == 0 || dy == 1) {
                    continue;
                }
                let (x, y, z) = (f[0] + dx, f[1] + dy, f[2] + dz);
                if w(x, y, z) != K::Air {
                    continue;
                }
                if n6
                    .iter()
                    .any(|d| w(x + d[0], y + d[1], z + d[2]) == K::Solid)
                {
                    out.push((
                        [x, y, z],
                        aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz)) + f64::from(dy.abs()),
                    ));
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out.into_iter().map(|e| e.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inv(items: &[(&str, f64)], free: f64) -> Inv {
        Inv {
            items: items.iter().map(|(n, c)| (n.to_string(), *c)).collect(),
            slots_free: free,
            worn: Vec::new(),
        }
    }

    #[test]
    fn no_sites_no_depot_tosses_junk_only() {
        let tb = TempBlocks::from_env(Some("pumpkin"));
        let p = Policy::default();
        let ops = plan(
            &inv(
                &[
                    ("cobblestone", 200.0),
                    ("gravel", 64.0),
                    ("raw_iron", 30.0),
                    ("pumpkin", 64.0),
                ],
                2.0,
            ),
            &p,
            None,
            &tb,
        );
        let v: Vec<(&str, &str, f64)> = ops
            .iter()
            .map(|o| (o.op, o.item.as_str(), o.count))
            .collect();
        // surplus cobblestone over 64, then the lowest value first: gravel (0), cobblestone (5) down to its keep minimum
        assert_eq!(
            v,
            vec![("toss", "cobblestone", 184.0), ("toss", "gravel", 64.0)]
        );
    }

    #[test]
    fn stack_sizes() {
        let p = Policy::default();
        assert_eq!(p.stack_of("diamond_pickaxe"), 1.0);
        assert_eq!(p.stack_of("ender_pearl"), 16.0);
        assert_eq!(p.stack_of("stone"), 64.0);
        assert_eq!(p.slots_of("ender_pearl", 17.0), 2.0);
    }
}
