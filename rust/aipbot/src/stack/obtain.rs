//! src/stack/obtain.js: "have N of X", the goal layer above the instructions. Natural items are gathered (and looked for further away),
//! smelted ones get their input, fuel and a furnace first, crafted ones every ingredient and a table when the recipe needs one. Every
//! instruction goes through the router ([`Goals::command`]); rule-based, the teacher a learned planner is later judged against.

use super::explore::{back, ore_level, prospect, surface, Finder, Goals};
use super::router::Step;
use crate::bot::Bot;
use crate::proto::json::Json;
use crate::skills::runner::{j, Outcome, Reason};
use crate::skills::world::{Wv, K};

/// obtain.js ALIAS
pub fn alias(item: &str) -> &str {
    match item {
        "wood" | "logs" => "log",
        "smelted_stone" => "stone",
        "iron" => "iron_ingot",
        "redstone_dust" => "redstone",
        "cobble" => "cobblestone",
        other => other,
    }
}
/// obtain.js SMELT: output -> input
pub fn smelt_input(item: &str) -> Option<&'static str> {
    Some(match item {
        "stone" => "cobblestone",
        "iron_ingot" => "raw_iron",
        "gold_ingot" => "raw_gold",
        "copper_ingot" => "raw_copper",
        "glass" => "sand",
        "charcoal" => "log",
        "smooth_stone" => "stone",
        "brick" => "clay_ball",
        _ => return None,
    })
}
/// obtain.js FUEL_VALUE (ticks)
pub fn fuel_value(name: &str) -> f64 {
    match name {
        "coal" | "charcoal" => 1600.0,
        "coal_block" => 16000.0,
        "oak_planks" | "spruce_planks" | "birch_planks" | "jungle_planks" | "acacia_planks"
        | "dark_oak_planks" | "mangrove_planks" | "cherry_planks" => 300.0,
        _ => 0.0,
    }
}
/// obtain.js LOG
pub fn is_log(n: &str) -> bool {
    n.strip_suffix("_log").is_some_and(|w| {
        matches!(
            w,
            "oak" | "spruce" | "birch" | "jungle" | "acacia" | "dark_oak" | "mangrove" | "cherry"
        )
    })
}
pub const MAX_DEPTH: u32 = 6;
pub const BATCH: i64 = 64;

fn count_by(bot: &Bot, pred: impl Fn(&str) -> bool) -> i64 {
    bot.inv
        .inventory
        .items()
        .iter()
        .filter(|(_, i)| pred(&i.name))
        .map(|(_, i)| i64::from(i.count))
        .sum()
}
/// obtain.js `have`: `log` and `planks` are any wood / any planks.
pub fn have(bot: &Bot, item: &str) -> i64 {
    match item {
        "log" => count_by(bot, is_log),
        "planks" => count_by(bot, |n| n.ends_with("_planks")),
        _ => count_by(bot, |n| n == item),
    }
}

fn fail(reason: Reason, detail: Json) -> Outcome {
    Outcome::failed(reason, detail)
}
fn ok(detail: Json) -> Outcome {
    Outcome {
        ok: true,
        reason: None,
        detail,
        ticks: 0,
        ms: 0.0,
        phases: Vec::new(),
        trace: Vec::new(),
    }
}
fn steps_json(steps: &[String]) -> Json {
    j::a(steps.iter().map(|s| j::s(s)).collect())
}
fn with_steps(d: &Json, steps: &[String]) -> Json {
    j::merge(d.clone(), j::o(vec![("steps", steps_json(steps))]))
}

/// obtain.js `freeCells`: cells next to the bot where a block can be put, nearest first.
pub fn free_cells(w: &mut Wv, me: [i32; 3], near: i32) -> Vec<[i32; 3]> {
    let mut out: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -near..=near {
        for dz in -near..=near {
            if dx == 0 && dz == 0 {
                continue;
            }
            for dy in [0, 1, -1, -2] {
                let c = [me[0] + dx, me[1] + dy, me[2] + dz];
                if w.kind_at(c[0], c[1], c[2]) == K::Air
                    && w.kind_at(c[0], c[1] + 1, c[2]) == K::Air
                    && w.kind_at(c[0], c[1] - 1, c[2]) == K::Solid
                {
                    out.push((
                        c,
                        f64::from(dx.abs() + dz.abs()) + f64::from(dy.abs()) * 0.5,
                    ));
                    break;
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|o| o.0).collect()
}

/// mineflayer's `findBlock({matching, maxDistance})`: the sections in an octahedron around the point's section (layer by layer, a layer
/// finished once begun), every cell of a section in x, y, z order, then the nearest by `distanceTo` (stable).
pub fn find_block(
    w: &mut Wv,
    point: [f64; 3],
    max_distance: f64,
    pred: &dyn Fn(&str) -> bool,
) -> Option<[i32; 3]> {
    let p = [point[0].floor(), point[1].floor(), point[2].floor()];
    let start = [
        (p[0] / 16.0).floor() as i32,
        (p[1] / 16.0).floor() as i32,
        (p[2] / 16.0).floor() as i32,
    ];
    let max_apothem = ((max_distance + 8.0) / 16.0).ceil() as i32;
    let (min_y, total) = (w.min_y, w.height >> 4);
    let mut visited = std::collections::HashSet::new();
    let mut blocks: Vec<[i32; 3]> = Vec::new();
    // OctahedronIterator
    let (mut apothem, mut x, mut y, mut z) = (1, -1, -1, -1);
    let (mut l, mut r) = (apothem, apothem + 1);
    let mut started = 0;
    let mut next = Some(start);
    while let Some(n) = next {
        let sy = n[1] + (min_y >> 4).abs();
        if sy >= 0
            && sy < total
            && w.sid(n[0] * 16, min_y, n[2] * 16).is_some()
            && visited.insert(n)
        {
            let b = [n[0] * 16, sy * 16 + min_y, n[2] * 16];
            for cx in b[0]..b[0] + 16 {
                for cy in b[1]..b[1] + 16 {
                    for cz in b[2]..b[2] + 16 {
                        let ok = w.name_at(cx, cy, cz).is_some_and(pred);
                        let d = ((f64::from(cx) - p[0]).powi(2)
                            + (f64::from(cy) - p[1]).powi(2)
                            + (f64::from(cz) - p[2]).powi(2))
                        .sqrt();
                        if ok && d <= max_distance {
                            blocks.push([cx, cy, cz]);
                        }
                    }
                }
            }
        }
        if started != apothem && !blocks.is_empty() {
            break;
        }
        started = apothem;
        // it.next()
        next = if apothem > max_apothem {
            None
        } else {
            r -= 1;
            if r < 0 {
                l -= 1;
                if l < 0 {
                    z += 2;
                    if z > 1 {
                        y += 2;
                        if y > 1 {
                            x += 2;
                            if x > 1 {
                                apothem += 1;
                                x = -1;
                            }
                            y = -1;
                        }
                        z = -1;
                    }
                    l = apothem;
                }
                r = l;
            }
            if apothem > max_apothem {
                None
            } else {
                let xx = x * r;
                let yy = y * (apothem - l);
                let zz = z * (apothem - (xx.abs() + yy.abs()));
                Some([start[0] + xx, start[1] + yy, start[2] + zz])
            }
        };
    }
    let dist = |c: &[i32; 3]| {
        ((f64::from(c[0]) - p[0]).powi(2)
            + (f64::from(c[1]) - p[1]).powi(2)
            + (f64::from(c[2]) - p[2]).powi(2))
        .sqrt()
    };
    blocks.sort_by(|a, b| {
        dist(a)
            .partial_cmp(&dist(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    blocks.first().copied()
}

/// obtain.js `stationNear`: a station of this kind within 5 blocks of the bot.
pub fn station_near(deps: &dyn Goals, name: &str) -> Option<[i32; 3]> {
    let io = deps.io().clone();
    let rules = deps.rules().clone();
    let b = io.bot();
    let pos = b.act.body.entity.pos;
    let mut w = Wv::of(&b, &rules);
    find_block(&mut w, pos, 5.0, &|n| n == name)
}

/// obtain.js `station`: reuse one near the bot, or make the item and place it.
fn station<'a>(
    deps: &'a mut dyn Goals,
    name: &'a str,
    depth: u32,
) -> Step<'a, (Outcome, Option<[i32; 3]>, bool)> {
    Box::pin(async move {
        if let Some(s) = station_near(deps, name) {
            return (ok(j::o(vec![])), Some(s), false);
        }
        let made = obtain(deps, name, 1, depth + 1).await;
        if !made.ok {
            return (made, None, false);
        }
        let cells = {
            let io = deps.io().clone();
            let rules = deps.rules().clone();
            let here = deps.here();
            let b = io.bot();
            let mut w = Wv::of(&b, &rules);
            free_cells(&mut w, here, 3)
        };
        if cells.is_empty() {
            return (
                fail(
                    Reason::InvalidTarget,
                    j::o(vec![(
                        "why",
                        j::s(&format!(
                            "no free cell next to the bot to put the {name} in"
                        )),
                    )]),
                ),
                None,
                false,
            );
        }
        let mut tried: Vec<String> = Vec::new();
        for c in cells.iter().take(8) {
            let r = deps
                .command(
                    "place",
                    j::merge(j::cell(*c), j::o(vec![("item", j::s(name))])),
                )
                .await;
            if r.ok {
                return (ok(j::o(vec![])), Some(*c), true);
            }
            let why = r
                .detail
                .get("why")
                .str()
                .map(|w| format!(" {}", w.chars().take(60).collect::<String>()))
                .unwrap_or_default();
            tried.push(format!(
                "{},{},{}: {}{why}",
                c[0],
                c[1],
                c[2],
                r.reason.map_or("", |x| x.as_str())
            ));
            if matches!(
                r.reason,
                Some(Reason::Died | Reason::Disconnected | Reason::Cancelled)
            ) {
                break;
            }
        }
        let msg: String = tried.join(" | ").chars().take(400).collect();
        deps.say(&format!("{name} could not be placed: {msg}"));
        (
            fail(
                Reason::InvalidTarget,
                j::o(vec![
                    (
                        "why",
                        j::s(&format!("the {name} could not be placed next to the bot")),
                    ),
                    ("tried", j::a(tried.iter().map(|t| j::s(t)).collect())),
                ]),
            ),
            None,
            false,
        )
    })
}

/// obtain.js `fuelFor`: one kind of fuel that covers `smelts` items.
async fn fuel_for(deps: &mut dyn Goals, smelts: i64, depth: u32) -> Outcome {
    let single = |deps: &dyn Goals| {
        let b = deps.io().bot();
        b.inv.inventory.items().iter().any(|(_, i)| {
            let v = fuel_value(&i.name);
            v > 0.0 && count_by(&b, |n| n == &*i.name) as f64 * v / 200.0 >= smelts as f64
        })
    };
    if single(deps) {
        return ok(j::o(vec![]));
    }
    let coal = obtain(
        deps,
        "coal",
        (smelts as f64 * 200.0 / fuel_value("coal")).ceil() as i64,
        depth + 1,
    )
    .await;
    if coal.ok && single(deps) {
        return ok(j::o(vec![]));
    }
    let p = obtain(
        deps,
        "planks",
        (smelts as f64 * 200.0 / fuel_value("oak_planks")).ceil() as i64,
        depth + 1,
    )
    .await;
    if p.ok && single(deps) {
        return ok(j::o(vec![]));
    }
    let (c, pl) = {
        let b = deps.io().bot();
        (have(&b, "coal"), have(&b, "planks"))
    };
    fail(
        Reason::MissingMaterials,
        j::o(vec![
            ("why", j::s("no one kind of fuel covers the batch")),
            ("smelts", j::i(smelts)),
            ("coal", j::i(c)),
            ("planks", j::i(pl)),
        ]),
    )
}

fn craftable(bot: &Bot, item: &str) -> bool {
    bot.inv
        .items
        .id(item)
        .is_some_and(|id| !bot.inv.recipes_all(id, true).is_empty())
}
fn first_log(bot: &Bot) -> String {
    bot.inv
        .inventory
        .items()
        .iter()
        .find(|(_, i)| is_log(&i.name))
        .map_or("oak_log".to_string(), |(_, i)| i.name.to_string())
}

/// obtain.js `bestLogTargets`: the log kinds worth mining, the one with most blocks near the bot first.
fn best_log_targets(deps: &mut dyn Goals) -> Vec<String> {
    if !deps.can_survey() {
        return [
            "oak_log",
            "birch_log",
            "spruce_log",
            "jungle_log",
            "acacia_log",
            "dark_oak_log",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
    }
    let names: Vec<String> = deps
        .io()
        .bot()
        .kit
        .reg
        .blocks()
        .map(|b| b.name.clone())
        .filter(|n| is_log(n))
        .collect();
    let mut v: Vec<(String, i64)> = names
        .into_iter()
        .map(|t| {
            let n = deps.survey(&t, 64).unwrap_or(0);
            (t, n)
        })
        .filter(|x| x.1 > 0)
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.into_iter().map(|x| x.0).collect()
}

/// A finder of the items `targets` within 24 blocks (obtain.js `nearby` and `nearest`).
struct Near {
    item: String,
    targets: bool,
}
impl Finder for Near {
    fn found<'a>(&'a mut self, deps: &'a mut dyn Goals) -> Step<'a, bool> {
        Box::pin(async move {
            let ts = if self.item == "log" {
                best_log_targets(deps)
            } else {
                vec![self.item.clone()]
            };
            for t in &ts {
                match deps.workable(t, 24).await {
                    Some(n) => {
                        if n > 0 {
                            return true;
                        }
                    }
                    None => {
                        if deps.survey(t, 24).unwrap_or(0) > 0 {
                            return true;
                        }
                    }
                }
            }
            false
        })
    }
    fn nearest<'a>(&'a mut self, deps: &'a mut dyn Goals) -> Option<Step<'a, Option<[i32; 3]>>> {
        if !self.targets || ore_level(&self.item).is_none() {
            return None;
        }
        deps.nearest_ore(&self.item, 24)
    }
}

/// obtain.js `obtain(deps, item, n, depth)`: at least `n` of `item` in the pack.
pub fn obtain<'a>(deps: &'a mut dyn Goals, item: &'a str, n: i64, depth: u32) -> Step<'a, Outcome> {
    Box::pin(async move {
        let item = alias(item).to_string();
        let mut steps: Vec<String> = Vec::new();
        macro_rules! log {
            ($s:expr) => {{
                let s: String = $s;
                let msg = format!(
                    "{item} x{n}{}: {s}",
                    if depth > 0 {
                        format!(" (step {depth})")
                    } else {
                        String::new()
                    }
                );
                deps.say(&msg);
                steps.push(s);
            }};
        }
        if depth > MAX_DEPTH {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![(
                    "why",
                    j::s(&format!("{item}: the recipe chain is too deep (a loop?)")),
                )]),
            );
        }
        let known = deps.io().bot().kit.reg.item_by_name(&item).is_some();
        if !known && item != "log" && item != "planks" {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![(
                    "why",
                    j::s(&format!("{item} is not an item of this world")),
                )]),
            );
        }
        let missing = |deps: &dyn Goals| n - have(&deps.io().bot(), &item);
        if missing(deps) <= 0 {
            let h = have(&deps.io().bot(), &item);
            return ok(j::o(vec![(
                "steps",
                j::a(vec![j::s(&format!("{item}: already {h}"))]),
            )]));
        }
        if deps.cancelled() {
            return fail(Reason::Cancelled, j::o(vec![]));
        }
        if item == "planks" {
            let m = missing(deps);
            let logs = obtain(deps, "log", (m as f64 / 4.0).ceil() as i64, depth + 1).await;
            log!(format!(
                "log: {}",
                if logs.ok {
                    "ok"
                } else {
                    logs.reason.map_or("", |r| r.as_str())
                }
            ));
            if !logs.ok {
                return fail(
                    logs.reason.unwrap_or(Reason::Internal),
                    with_steps(&logs.detail, &steps),
                );
            }
            let wood = first_log(&deps.io().bot())
                .trim_end_matches("_log")
                .to_string();
            let m = missing(deps);
            let r = deps
                .exec(
                    "craft",
                    j::o(vec![
                        ("item", j::s(&format!("{wood}_planks"))),
                        ("count", j::i(m)),
                    ]),
                    false,
                )
                .await;
            log!(format!(
                "craft {wood}_planks: {}",
                if r.ok {
                    "ok"
                } else {
                    r.reason.map_or("", |x| x.as_str())
                }
            ));
            return if missing(deps) <= 0 {
                ok(j::o(vec![("steps", steps_json(&steps))]))
            } else {
                fail(
                    r.reason.unwrap_or(Reason::MissingMaterials),
                    with_steps(&r.detail, &steps),
                )
            };
        }
        let natural = item == "log"
            || (smelt_input(&item).is_none() && !craftable(&deps.io().bot(), &item))
            || matches!(
                item.as_str(),
                "cobblestone" | "raw_iron" | "coal" | "sand" | "clay_ball"
            )
            || ore_level(&item).is_some();
        if natural {
            // mineAll: the item's blocks (any log kind for `log`), until the count is met or a fatal end
            async fn mine_all(
                deps: &mut dyn Goals,
                item: &str,
                n: i64,
                steps: &mut Vec<String>,
                depth: u32,
            ) -> Option<Reason> {
                let targets = if item == "log" {
                    best_log_targets(deps)
                } else {
                    vec![item.to_string()]
                };
                for t in targets {
                    let m = n - have(&deps.io().bot(), item);
                    let Some(f) = deps.gather(&t, m, 64) else {
                        continue;
                    };
                    let g = f.await;
                    let mut s = format!(
                        "gather {t}: {}",
                        if g.ok {
                            "ok"
                        } else {
                            g.reason.map_or("", |x| x.as_str())
                        }
                    );
                    if let (Some(got), want) = (g.detail.get("got").num(), g.detail.get("want")) {
                        s.push_str(&format!(" ({got}/{want})"));
                    }
                    if !g.ok {
                        if let Some(w) = g.detail.get("why").str() {
                            s.push_str(&format!(" - {}", w.chars().take(160).collect::<String>()));
                        }
                        let lf = g.detail.get("lastFail").str().unwrap_or("");
                        let ld = g.detail.get("lastDetail").str();
                        if !lf.is_empty() || ld.is_some() {
                            s.push_str(&format!(
                                " [last: {lf}{}]",
                                ld.map_or(String::new(), |d| format!(" {d}"))
                            ));
                        }
                    }
                    let msg = format!(
                        "{item} x{n}{}: {s}",
                        if depth > 0 {
                            format!(" (step {depth})")
                        } else {
                            String::new()
                        }
                    );
                    deps.say(&msg);
                    steps.push(s);
                    if n - have(&deps.io().bot(), item) <= 0 {
                        return None;
                    }
                    if matches!(
                        g.reason,
                        Some(Reason::Cancelled | Reason::Died | Reason::Disconnected)
                    ) {
                        return g.reason;
                    }
                }
                None
            }
            let mut stop = mine_all(deps, &item, n, &mut steps, depth).await;
            let mine_box = deps.rules().mine_box;
            if let (Some(bx), true, None, true) =
                (mine_box, missing(deps) > 0, stop, deps.can_travel())
            {
                let h = deps.here();
                let (cx, cz) = ((bx.x0 + bx.x1) >> 1, (bx.z0 + bx.z1) >> 1);
                if aipcore::jsmath::hypot2(f64::from(h[0] - cx), f64::from(h[2] - cz)) > 12.0 {
                    let t = deps
                        .travel(super::router::Travel {
                            x: cx,
                            y: None,
                            z: cz,
                            level: None,
                            near: 8.0,
                            near_y: None,
                            deadline: None,
                        })
                        .await;
                    log!(format!(
                        "back to the work area: {}",
                        if t.ok {
                            "ok"
                        } else {
                            t.reason.map_or("failed", |r| r.as_str())
                        }
                    ));
                    stop = mine_all(deps, &item, n, &mut steps, depth).await;
                }
            }
            let mut round = 0;
            while round < 12
                && missing(deps) > 0
                && stop.is_none()
                && mine_box.is_none()
                && deps.can_travel()
                && deps.can_survey()
            {
                let mut near = Near {
                    item: item.clone(),
                    targets: true,
                };
                if let Some(level) = ore_level(&item) {
                    let mut p = prospect(deps, &mut near, level, 120, 160).await;
                    let fs: Vec<String> = {
                        let mut v: Vec<String> = Vec::new();
                        for f in &p.fails {
                            let s = f.split_once(": ").map_or(f.as_str(), |x| x.1).to_string();
                            if !v.contains(&s) {
                                v.push(s);
                            }
                        }
                        v
                    };
                    log!(format!(
                        "prospect {item}: {} ({} stairs, {} tunnel{})",
                        if p.found {
                            "found".to_string()
                        } else {
                            p.why.clone().unwrap_or("nothing".into())
                        },
                        p.stairs,
                        p.tunnel,
                        if p.fails.is_empty() {
                            String::new()
                        } else {
                            format!(
                                ", {} refusals: {}",
                                p.fails.len(),
                                fs.iter()
                                    .take(4)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" | ")
                                    .chars()
                                    .take(260)
                                    .collect::<String>()
                            )
                        }
                    ));
                    let entry = p.entry;
                    let mut trail = p.trail.clone();
                    stop = mine_all(deps, &item, n, &mut steps, depth).await;
                    let mut k = 0;
                    while k < 60 && missing(deps) > 0 && stop.is_none() && p.found {
                        let m0 = missing(deps);
                        p = prospect(deps, &mut near, level, 120, 160).await;
                        trail.extend(p.trail.iter().copied());
                        log!(format!(
                            "prospect on {item}: {} ({} tunnel)",
                            if p.found {
                                "found".to_string()
                            } else {
                                p.why.clone().unwrap_or("nothing".into())
                            },
                            p.tunnel
                        ));
                        if !p.found {
                            break;
                        }
                        stop = mine_all(deps, &item, n, &mut steps, depth).await;
                        if missing(deps) >= m0 && p.stairs + p.tunnel == 0 {
                            break;
                        }
                        k += 1;
                    }
                    if stop.is_none() {
                        let b = back(deps, entry, &trail).await;
                        log!(format!(
                            "back to the surface: {}",
                            if b.ok {
                                "ok"
                            } else {
                                b.reason.map_or("", |r| r.as_str())
                            }
                        ));
                        // a failed way back is no end of the step (unit b2minea: "back to the surface: stuck" ended 4-7 mine_a trials a sweep
                        // with ore still below): the bot is at the ore level, so the next round prospects from where it is
                        if !b.ok
                            && missing(deps) > 0
                            && b.reason.is_some_and(|r| {
                                matches!(r, Reason::Cancelled | Reason::Died | Reason::Disconnected)
                            })
                        {
                            break;
                        }
                    }
                    if !p.found
                        && matches!(
                            p.why.as_deref(),
                            Some("died" | "disconnected" | "cancelled")
                        )
                    {
                        break;
                    }
                    if !p.found && missing(deps) > 0 {
                        let h = deps.here();
                        let t = super::router::Travel {
                            x: h[0] + if round % 2 == 1 { 30 } else { -30 },
                            y: None,
                            z: h[2] + if round % 4 < 2 { 30 } else { -30 },
                            level: None,
                            near: 4.0,
                            near_y: None,
                            deadline: None,
                        };
                        deps.travel(t).await;
                        log!(format!("another site for the shaft (round {})", round + 1));
                    }
                } else {
                    let s = surface(deps, &mut near, 640.0).await;
                    log!(format!(
                        "explore for {item}: {} ({} stops)",
                        if s.found {
                            "found".to_string()
                        } else {
                            s.why.clone().unwrap_or_default()
                        },
                        s.stops.len()
                    ));
                    if !s.found {
                        break;
                    }
                    stop = mine_all(deps, &item, n, &mut steps, depth).await;
                }
                round += 1;
            }
            if let Some(s) = stop {
                return fail(s, j::o(vec![("steps", steps_json(&steps))]));
            }
            let m = missing(deps);
            return if m <= 0 {
                ok(j::o(vec![("steps", steps_json(&steps))]))
            } else {
                fail(
                    Reason::Unreachable,
                    j::o(vec![
                        (
                            "why",
                            j::s(&format!(
                                "{m} of {item} still missing after gathering and looking further"
                            )),
                        ),
                        ("steps", steps_json(&steps)),
                    ]),
                )
            };
        }
        if let Some(input) = smelt_input(&item) {
            while missing(deps) > 0 {
                let k = BATCH.min(missing(deps));
                let extra = if input == "cobblestone"
                    && item != "furnace"
                    && station_near(deps, "furnace").is_none()
                {
                    8
                } else {
                    0
                };
                let a = obtain(deps, input, k + extra, depth + 1).await;
                log!(format!(
                    "{input}: {}",
                    if a.ok {
                        "ok"
                    } else {
                        a.reason.map_or("", |r| r.as_str())
                    }
                ));
                if !a.ok {
                    return fail(
                        a.reason.unwrap_or(Reason::Internal),
                        with_steps(&a.detail, &steps),
                    );
                }
                let f = fuel_for(deps, k, depth).await;
                log!(format!(
                    "fuel: {}",
                    if f.ok {
                        "ok"
                    } else {
                        f.reason.map_or("", |r| r.as_str())
                    }
                ));
                if !f.ok {
                    return fail(
                        f.reason.unwrap_or(Reason::Internal),
                        with_steps(&f.detail, &steps),
                    );
                }
                let (s, cell, placed) = station(deps, "furnace", depth).await;
                log!(format!(
                    "furnace: {}",
                    if s.ok {
                        if placed {
                            "placed"
                        } else {
                            "found"
                        }
                    } else {
                        s.reason.map_or("", |r| r.as_str())
                    }
                ));
                let Some(cell) = cell.filter(|_| s.ok) else {
                    return fail(
                        s.reason.unwrap_or(Reason::Internal),
                        with_steps(&s.detail, &steps),
                    );
                };
                if have(&deps.io().bot(), input) < k {
                    let a2 = obtain(deps, input, k, depth + 1).await;
                    log!(format!(
                        "{input} again (the furnace took some): {}",
                        if a2.ok {
                            "ok"
                        } else {
                            a2.reason.map_or("", |r| r.as_str())
                        }
                    ));
                    if !a2.ok {
                        return fail(
                            a2.reason.unwrap_or(Reason::Internal),
                            with_steps(&a2.detail, &steps),
                        );
                    }
                }
                let before = have(&deps.io().bot(), &item);
                let what = if input == "log" {
                    first_log(&deps.io().bot())
                } else {
                    input.to_string()
                };
                let r = deps
                    .exec(
                        "smelt",
                        j::merge(
                            j::o(vec![("item", j::s(&what)), ("count", j::i(k))]),
                            j::cell(cell),
                        ),
                        false,
                    )
                    .await;
                log!(format!(
                    "smelt {k} {input}: {}",
                    if r.ok {
                        "ok"
                    } else {
                        r.reason.map_or("", |x| x.as_str())
                    }
                ));
                if !r.ok {
                    return fail(
                        r.reason.unwrap_or(Reason::Internal),
                        with_steps(&r.detail, &steps),
                    );
                }
                if have(&deps.io().bot(), &item) <= before {
                    return fail(
                        Reason::NotConfirmed,
                        j::o(vec![
                            ("why", j::s(&format!("nothing of {item} came out"))),
                            ("steps", steps_json(&steps)),
                        ]),
                    );
                }
            }
            return ok(j::o(vec![("steps", steps_json(&steps))]));
        }
        // crafted: the registry's recipe (one that needs no table first)
        let (recipe, names) = {
            let b = deps.io().bot();
            let Some(id) = b.inv.items.id(&item) else {
                return fail(Reason::InvalidArgs, j::o(vec![]));
            };
            let recipes = b.inv.recipes_all(id, true);
            let Some(r) = recipes
                .iter()
                .find(|r| !r.requires_table)
                .or(recipes.first())
                .cloned()
            else {
                return fail(
                    Reason::InvalidArgs,
                    j::o(vec![(
                        "why",
                        j::s(&format!("no recipe and no natural source for {item}")),
                    )]),
                );
            };
            let names: Vec<(i32, String)> = r
                .delta
                .iter()
                .map(|d| (d.0, b.inv.items.name(d.0).to_string()))
                .collect();
            (r, names)
        };
        let per = recipe.result.1;
        let times = (missing(deps) as f64 / per as f64).ceil() as i64;
        let mut need: Vec<(i32, i64)> = Vec::new();
        for d in &recipe.delta {
            if d.1 < 0 {
                match need.iter_mut().find(|e| e.0 == d.0) {
                    Some(e) => e.1 -= d.1 * times,
                    None => need.push((d.0, -d.1 * times)),
                }
            }
        }
        for (id, c) in need {
            let raw = names
                .iter()
                .find(|x| x.0 == id)
                .map_or(String::new(), |x| x.1.clone());
            let name = if raw.ends_with("_planks") {
                "planks".to_string()
            } else {
                raw
            };
            let a = obtain(deps, &name, c, depth + 1).await;
            log!(format!(
                "{name} x{c}: {}",
                if a.ok {
                    "ok"
                } else {
                    a.reason.map_or("", |r| r.as_str())
                }
            ));
            if !a.ok && have(&deps.io().bot(), &name) < c {
                return fail(
                    a.reason.unwrap_or(Reason::Internal),
                    with_steps(&a.detail, &steps),
                );
            }
        }
        let mut at = j::o(vec![]);
        if recipe.requires_table {
            let (s, cell, placed) = station(deps, "crafting_table", depth).await;
            log!(format!(
                "crafting_table: {}",
                if s.ok {
                    if placed {
                        "placed"
                    } else {
                        "found"
                    }
                } else {
                    s.reason.map_or("", |r| r.as_str())
                }
            ));
            match cell.filter(|_| s.ok) {
                Some(c) => at = j::cell(c),
                None => {
                    return fail(
                        s.reason.unwrap_or(Reason::Internal),
                        with_steps(&s.detail, &steps),
                    )
                }
            }
        }
        let m = missing(deps);
        let r = deps
            .exec(
                "craft",
                j::merge(j::o(vec![("item", j::s(&item)), ("count", j::i(m))]), at),
                false,
            )
            .await;
        log!(format!(
            "craft {item}: {}",
            if r.ok {
                "ok"
            } else {
                r.reason.map_or("", |x| x.as_str())
            }
        ));
        if r.ok || missing(deps) <= 0 {
            ok(j::o(vec![("steps", steps_json(&steps))]))
        } else {
            fail(
                r.reason.unwrap_or(Reason::Internal),
                with_steps(&r.detail, &steps),
            )
        }
    })
}
