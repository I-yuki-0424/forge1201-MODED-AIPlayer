//! src/work/jobs/gather.js: "collect N of X". The target (a block or an item name) becomes the blocks that give it, the matching blocks are
//! found in the chunks the bot has loaded, and they are mined nearest first (exposed ones first; a buried one through a short tunnel). Used by
//! the operator's `gather`, a script's `gather` step and the goal layer's `obtain` (src/stack/obtain.js), each with its own way to run an
//! instruction ([`Via`]).
//!
//! Kept as in the JS: the planner's reach (`reachableAsync`, sliced in JS) is one synchronous search here; the dead-ore memory is per bot
//! (`bot.__deadOre`: `PerBot::dead_ore`).

use crate::proto::json::Json;
use crate::skills::runner::{j, js_round, Outcome, Reason};
use crate::skills::world::{find_states, Wv, K};
use crate::work::bot::env::BotEnv;
use aipcore::jsmath::hypot;

/// gather.js REACH, REACH_FROM, MAX_DIG_IN, DEAD_MS
pub const REACH: f64 = 4.5;
pub const REACH_FROM: f64 = 4.2;
pub const MAX_DIG_IN: usize = 4;
pub const DEAD_MS: f64 = 10.0 * 60000.0;

const N6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

fn fluid(k: K) -> bool {
    matches!(k, K::Water | K::Liquid | K::Danger)
}

/// gather.js `bare` (ALIAS, the namespace dropped)
pub fn bare(n: &str) -> String {
    let s = n.strip_prefix("minecraft:").unwrap_or(n);
    match s {
        "redstone_dust" => "redstone".into(),
        "cobble" => "cobblestone".into(),
        o => o.to_string(),
    }
}

/// gather.js `resolve`: the blocks that give the target, and its item.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub blocks: Vec<String>,
    pub item: Option<String>,
}

pub fn resolve(reg: &crate::data::Registry, target: &str) -> Option<Spec> {
    let name = bare(target);
    let mut blocks: Vec<String> = Vec::new();
    let add = |b: &mut Vec<String>, n: &str| {
        if !b.iter().any(|x| x == n) {
            b.push(n.to_string());
        }
    };
    let item = reg.item_by_name(&name);
    if reg.block_by_name(&name).is_some() {
        add(&mut blocks, &name);
        let deep = format!("deepslate_{name}");
        if reg.block_by_name(&deep).is_some() && name.ends_with("_ore") {
            add(&mut blocks, &deep);
        }
    }
    if let Some(it) = item {
        for b in reg.blocks() {
            if b.drops.contains(&{ it.id }) && b.diggable {
                add(&mut blocks, &b.name);
            }
        }
    }
    if blocks.is_empty() {
        return None;
    }
    Some(Spec {
        blocks,
        item: item.map(|i| i.name.clone()),
    })
}

/// A candidate block (gather.js `find`'s rows).
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub c: [i32; 3],
    pub dist: f64,
    pub exposed: bool,
    pub wet: bool,
}

/// gather.js `isDead`
fn is_dead(env: &BotEnv, c: [i32; 3]) -> bool {
    let now = env.now();
    let mut g = env
        .per_bot
        .dead_ore
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match g.get(&c).copied() {
        None => false,
        Some(t) if now - t > DEAD_MS => {
            g.remove(&c);
            false
        }
        Some(_) => true,
    }
}
fn mark_dead(env: &BotEnv, c: [i32; 3]) {
    let now = env.now();
    if let Ok(mut g) = env.per_bot.dead_ore.lock() {
        g.insert(c, now);
    }
}

/// gather.js `find(bot, spec, radius, skip)`: candidates, exposed first, then nearest (from the eyes at 1.6).
pub fn find(env: &BotEnv, spec: &Spec, radius: i64, skip: &[[i32; 3]]) -> Vec<Cand> {
    let me = env.io.bot().act.body.entity.pos;
    let hits = {
        let b = env.io.bot();
        let mut w = Wv::of(&b, &env.rules);
        let want = &spec.blocks;
        let mut pred = |reg: &crate::data::Registry, s: u32| {
            let n = crate::skills::world::state_name(reg, s);
            want.iter().any(|x| x == n)
        };
        find_states(&mut w, me, radius as i32, &mut pred, 256, radius as i32)
    };
    let mut out = Vec::new();
    for p in hits {
        let c = [p.x, p.y, p.z];
        if skip.contains(&c) || is_dead(env, c) {
            continue;
        }
        let refused = {
            let b = env.io.bot();
            let name = {
                let mut w = Wv::of(&b, &env.rules);
                w.name_at(c[0], c[1], c[2]).unwrap_or("").to_string()
            };
            let n = name.strip_prefix("minecraft:").unwrap_or(&name).to_string();
            crate::skills::commands::block::refusal(&b, &env.rules, c, &n).is_some()
        };
        if refused {
            continue;
        }
        let kinds: Vec<K> = N6
            .iter()
            .map(|d| env.kind([c[0] + d[0], c[1] + d[1], c[2] + d[2]]))
            .collect();
        let wet = kinds.iter().any(|k| fluid(*k));
        let exposed = kinds.iter().any(|k| *k != K::Solid) && !wet;
        let dist = hypot([
            f64::from(c[0]) + 0.5 - me[0],
            f64::from(c[1]) + 0.5 - (me[1] + 1.6),
            f64::from(c[2]) + 0.5 - me[2],
        ]);
        out.push(Cand {
            c,
            dist,
            exposed,
            wet,
        });
    }
    out.sort_by(|a, b| {
        (u8::from(b.exposed).cmp(&u8::from(a.exposed))).then(
            a.dist
                .partial_cmp(&b.dist)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    out
}

/// gather.js `digPath(w, target, max)`: the cells to dig, outermost first, to reach a buried block sideways or upwards (never down from one
/// cell to the next), at most `max` long; None when there is none or a cell touches a fluid.
pub fn dig_path(
    kind: &mut dyn FnMut([i32; 3]) -> K,
    target: [i32; 3],
    max: usize,
) -> Option<Vec<[i32; 3]>> {
    let wet = |c: [i32; 3], kind: &mut dyn FnMut([i32; 3]) -> K| {
        N6.iter()
            .any(|d| fluid(kind([c[0] + d[0], c[1] + d[1], c[2] + d[2]])))
    };
    if wet(target, kind) {
        return None;
    }
    let mut seen: Vec<([i32; 3], Option<[i32; 3]>)> = vec![(target, None)];
    let parent = |seen: &Vec<([i32; 3], Option<[i32; 3]>)>, c: [i32; 3]| {
        seen.iter().find(|s| s.0 == c).and_then(|s| s.1)
    };
    let mut frontier = vec![target];
    let mut depth = 0;
    while depth < max && !frontier.is_empty() {
        let mut next = Vec::new();
        for c in &frontier {
            for d in N6 {
                if d[1] == 1 {
                    continue;
                }
                let n = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
                if seen.iter().any(|s| s.0 == n) {
                    continue;
                }
                if kind(n) != K::Solid || wet(n, kind) {
                    continue;
                }
                seen.push((n, Some(*c)));
                let open = N6.iter().any(|e| {
                    e[1] <= 0
                        && matches!(
                            kind([n[0] + e[0], n[1] + e[1], n[2] + e[2]]),
                            K::Air | K::Climb
                        )
                });
                if open {
                    let mut path = Vec::new();
                    let mut q = Some(n);
                    while let Some(x) = q {
                        if x == target {
                            break;
                        }
                        path.push(x);
                        q = parent(&seen, x);
                    }
                    return Some(path);
                }
                next.push(n);
            }
        }
        frontier = next;
        depth += 1;
    }
    None
}

/// gather.js `withHeadroom(w, path, target)`: each path cell and the cell above it, then the cell above the target; the open ones left
/// out; None when one touches a fluid.
pub fn with_headroom(
    kind: &mut dyn FnMut([i32; 3]) -> K,
    path: &[[i32; 3]],
    target: [i32; 3],
) -> Option<Vec<[i32; 3]>> {
    let mut out = Vec::new();
    let mut add = |c: [i32; 3], out: &mut Vec<[i32; 3]>| -> bool {
        if kind(c) == K::Solid {
            if N6
                .iter()
                .any(|d| fluid(kind([c[0] + d[0], c[1] + d[1], c[2] + d[2]])))
            {
                return false;
            }
            out.push(c);
        }
        true
    };
    for q in path {
        if !add(*q, &mut out) || !add([q[0], q[1] + 1, q[2]], &mut out) {
            return None;
        }
    }
    add([target[0], target[1] + 1, target[2]], &mut out).then_some(out)
}

/// gather.js `nearReach(reach, c, r)`: a walkable cell whose eyes are within `r` of the block's centre.
pub fn near_reach(reach: &crate::skills::planner::ReachSet, c: [i32; 3], r: f64) -> bool {
    reach.cells.iter().any(|q| {
        hypot([
            f64::from(q.0 - c[0]),
            f64::from(q.1) + 1.62 - (f64::from(c[1]) + 0.5),
            f64::from(q.2 - c[2]),
        ]) <= r
    })
}

/// env.js `reachOf()`: what the planner can walk to from where the bot stands (3000 nodes, radius 36).
pub fn reach_of(env: &BotEnv) -> crate::skills::planner::ReachSet {
    let b = env.io.bot();
    let f = crate::skills::motion::feet_cell(b.act.body.entity.pos);
    crate::skills::planner::reachable(&b, &env.rules, f, 3000.0, 36)
}

/// gather.js `workable(bot, all, reach)`: the candidates the bot can actually work, nearest first (12 at most, 60 tested).
pub fn workable(
    env: &BotEnv,
    all: &[Cand],
    reach: Option<&crate::skills::planner::ReachSet>,
) -> Vec<Cand> {
    let Some(reach) = reach else {
        return all.iter().filter(|c| !c.wet).cloned().collect();
    };
    let me = env.io.bot().act.body.entity.pos;
    let here = [
        me[0].floor() as i32,
        me[1].floor() as i32,
        me[2].floor() as i32,
    ];
    let stand_ok = |cell: [i32; 3]| {
        let b = env.io.bot();
        let t = crate::stack::router::Target {
            block: true,
            x: cell[0],
            y: cell[1],
            z: cell[2],
            pos: None,
        };
        crate::stack::router::stand_cells_of(&b, &env.rules, "mine", &t, here, 5, 14)
            .into_iter()
            .any(|q| reach.has(q))
    };
    let mut kind = |c: [i32; 3]| env.kind(c);
    let mut cheap: Vec<Cand> = all
        .iter()
        .filter(|c| {
            if c.wet {
                return false;
            }
            if c.exposed {
                return near_reach(reach, c.c, REACH_FROM - 0.4);
            }
            let core = dig_path(&mut kind, c.c, MAX_DIG_IN);
            let path = core
                .as_ref()
                .and_then(|core| with_headroom(&mut kind, core, c.c));
            path.is_some()
                && near_reach(
                    reach,
                    core.as_ref()
                        .and_then(|v| v.first().copied())
                        .unwrap_or(c.c),
                    REACH_FROM - 0.4,
                )
        })
        .cloned()
        .collect();
    cheap.sort_by(|a, b| {
        a.dist
            .partial_cmp(&b.dist)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = Vec::new();
    for (tested, c) in cheap.into_iter().enumerate() {
        if out.len() >= 12 || tested >= 60 {
            break;
        }
        let cell = if c.exposed {
            c.c
        } else {
            dig_path(&mut kind, c.c, MAX_DIG_IN)
                .and_then(|p| p.first().copied())
                .unwrap_or(c.c)
        };
        if stand_ok(cell) {
            out.push(c);
        }
    }
    out
}

/// gather.js `survey(bot, target, radius)`.
pub fn survey(env: &BotEnv, target: &str, radius: i64) -> Json {
    let spec = {
        let b = env.io.bot();
        resolve(&b.kit.reg, target)
    };
    let Some(spec) = spec else {
        return j::o(vec![
            ("ok", j::b(false)),
            (
                "why",
                j::s(&format!(
                    "{} is neither a block nor an item of this world",
                    bare(target)
                )),
            ),
        ]);
    };
    let all = find(env, &spec, radius, &[]);
    j::o(vec![
        ("ok", j::b(true)),
        (
            "blocks",
            j::a(spec.blocks.iter().map(|b| j::s(b)).collect()),
        ),
        ("item", spec.item.as_deref().map_or(Json::Null, j::s)),
        ("total", j::i(all.len() as i64)),
        ("wet", j::i(all.iter().filter(|c| c.wet).count() as i64)),
        (
            "exposed",
            j::i(all.iter().filter(|c| c.exposed).count() as i64),
        ),
        (
            "inReach",
            j::i(all.iter().filter(|c| c.exposed && c.dist <= REACH).count() as i64),
        ),
        (
            "nearest",
            j::a(
                all.iter()
                    .take(8)
                    .map(|c| {
                        j::o(vec![
                            ("x", j::i(i64::from(c.c[0]))),
                            ("y", j::i(i64::from(c.c[1]))),
                            ("z", j::i(i64::from(c.c[2]))),
                            ("dist", j::n(js_round(c.dist * 10.0) / 10.0)),
                            ("exposed", j::b(c.exposed)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// How `gather` runs an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// the operator's `gather` (commands.js `_command`) and a script's (setting stackJobs): the router for its commands, the rest straight
    Command,
    /// a script's with the setting stackJobs off: every instruction straight
    Raw,
    /// the goal layer's (env.js `obtain`'s gather): the same, each answer resumed after a reflex (env.js `resumable`), with the planner's reach
    Obtain,
}

async fn run(env: &mut BotEnv, via: Via, name: &str, args: Json) -> Outcome {
    let routed = crate::stack::router::ROUTED.contains(&name);
    match via {
        Via::Command => {
            if routed {
                env.command(name, args).await
            } else {
                let c = env.cancel.clone();
                env.execute(name, &args, c, None).await
            }
        }
        Via::Raw => {
            let c = env.cancel.clone();
            env.execute(name, &args, c, None).await
        }
        Via::Obtain => env.resumable(name, args, routed).await,
    }
}

fn detail_of(o: &Outcome) -> Json {
    if o.detail.obj().is_empty() {
        j::o(vec![])
    } else {
        o.detail.clone()
    }
}

/// gather.js `gather(bot, {target, count, radius}, {cancel, execute, onProgress, reach})`: `{ok, reason, detail}`.
pub async fn gather(env: &mut BotEnv, target: &str, count: i64, radius: i64, via: Via) -> Json {
    let spec = {
        let b = env.io.bot();
        resolve(&b.kit.reg, target)
    };
    let Some(spec) = spec else {
        return j::o(vec![
            ("ok", j::b(false)),
            ("reason", j::s("invalid_args")),
            (
                "detail",
                j::o(vec![(
                    "why",
                    j::s(&format!(
                        "{} is neither a block nor an item of this world",
                        bare(target)
                    )),
                )]),
            ),
        ]);
    };
    let item = spec.item.clone();
    let base = item.as_deref().map_or(0.0, |i| env.have_n(i));
    let (mut mined, mut tunnelled, mut tries, mut unreached) = (0i64, 0i64, 0i64, 0i64);
    let mut last_fail: Option<String> = None;
    let mut last_detail: Option<Json> = None;
    let mut skip: Vec<[i32; 3]> = Vec::new();
    let t0 = env.now();
    let got = |env: &BotEnv, mined: i64| -> i64 {
        match item.as_deref() {
            Some(i) => (env.have_n(i) - base) as i64,
            None => mined,
        }
    };
    let res = |ok: bool, reason: Option<&str>, detail: Json| {
        j::o(vec![
            ("ok", j::b(ok)),
            ("reason", reason.map_or(Json::Null, j::s)),
            ("detail", detail),
        ])
    };
    let cut = |d: &Option<Json>, n: usize| -> Json {
        d.as_ref().map_or(Json::Null, |d| {
            j::s(&d.to_string().chars().take(n).collect::<String>())
        })
    };
    while got(env, mined) < count {
        let g = got(env, mined);
        if env.cancel.is_set() {
            return res(
                false,
                Some("cancelled"),
                j::o(vec![
                    ("got", j::i(g)),
                    ("want", j::i(count)),
                    ("mined", j::i(mined)),
                ]),
            );
        }
        tries += 1;
        if tries > count * 4 + 20 {
            return res(
                g > 0,
                if g > 0 { None } else { Some("stuck") },
                j::o(vec![
                    ("got", j::i(g)),
                    ("want", j::i(count)),
                    ("mined", j::i(mined)),
                    ("why", j::s("too many attempts")),
                ]),
            );
        }
        let every = find(env, &spec, radius, &skip);
        let reach = (via == Via::Obtain).then(|| reach_of(env));
        let all: Vec<Cand> = match &reach {
            Some(r) => {
                let ok: Vec<[i32; 3]> =
                    workable(env, &every, Some(r)).iter().map(|c| c.c).collect();
                every.into_iter().filter(|c| ok.contains(&c.c)).collect()
            }
            None => every,
        };
        let mut pick = all.iter().find(|c| c.exposed).cloned();
        if pick.is_none() {
            let mut by_dist = all.clone();
            by_dist.sort_by(|a, b| {
                a.dist
                    .partial_cmp(&b.dist)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for c in by_dist.into_iter().take(12) {
                let path = {
                    let mut kind = |x: [i32; 3]| env.kind(x);
                    dig_path(&mut kind, c.c, MAX_DIG_IN)
                        .and_then(|core| with_headroom(&mut kind, &core, c.c))
                };
                let Some(path) = path else {
                    skip.push(c.c);
                    continue;
                };
                let mut dug = true;
                for q in path {
                    let r = run(env, via, "mine", j::cell(q)).await;
                    if !r.ok {
                        dug = false;
                        last_fail = r.reason.map(|x| x.as_str().to_string());
                        last_detail = (!r.detail.obj().is_empty()).then(|| r.detail.clone());
                        if matches!(
                            r.reason,
                            Some(
                                Reason::MissingTool
                                    | Reason::Cancelled
                                    | Reason::Died
                                    | Reason::Disconnected
                            )
                        ) {
                            let g = got(env, mined);
                            return res(
                                false,
                                r.reason.map(|x| x.as_str()),
                                j::merge(
                                    detail_of(&r),
                                    j::o(vec![
                                        ("got", j::i(g)),
                                        ("want", j::i(count)),
                                        ("mined", j::i(mined)),
                                        ("tunnelled", j::i(tunnelled)),
                                    ]),
                                ),
                            );
                        }
                        break;
                    }
                    tunnelled += 1;
                }
                if dug {
                    pick = Some(c);
                    break;
                }
                skip.push(c.c);
            }
        }
        let Some(p) = pick else {
            let g = got(env, mined);
            let why = if all.is_empty() {
                format!("none within {radius} blocks in the chunks this bot has loaded")
            } else {
                format!(
                    "{} found but none of them can be reached from here: they are deeper than {MAX_DIG_IN} blocks into rock, below the bot (it cannot dig straight down), or next to water or lava. Walk the bot to a cave or a wall face near them, or tunnel first",
                    all.len()
                )
            };
            return res(
                g > 0,
                if g > 0 { None } else { Some("invalid_target") },
                j::o(vec![
                    ("got", j::i(g)),
                    ("want", j::i(count)),
                    ("mined", j::i(mined)),
                    ("lastDetail", cut(&last_detail, 400)),
                    ("why", j::s(&why)),
                    ("lastFail", last_fail.as_deref().map_or(Json::Null, j::s)),
                ]),
            );
        };
        let r = run(env, via, "mine", j::cell(p.c)).await;
        if r.ok {
            let drop = r.detail.get("drop");
            if r.detail.get("drop_missed").bool() == Some(true) && !drop.is_null() && !drop.absent()
            {
                let _ = run(env, via, "pickup", j::o(vec![("item", drop.clone())])).await;
            }
            mined += 1;
            unreached = 0;
            continue;
        }
        last_fail = r.reason.map(|x| x.as_str().to_string());
        last_detail = (!r.detail.obj().is_empty()).then(|| r.detail.clone());
        if matches!(
            r.reason,
            Some(Reason::MissingTool | Reason::Died | Reason::Disconnected | Reason::Cancelled)
        ) {
            let g = got(env, mined);
            return res(
                false,
                r.reason.map(|x| x.as_str()),
                j::merge(
                    detail_of(&r),
                    j::o(vec![
                        ("got", j::i(g)),
                        ("want", j::i(count)),
                        ("mined", j::i(mined)),
                    ]),
                ),
            );
        }
        skip.push(p.c);
        mark_dead(env, p.c);
        for c in &all {
            if (c.c[0] - p.c[0]).abs() <= 5
                && (c.c[1] - p.c[1]).abs() <= 5
                && (c.c[2] - p.c[2]).abs() <= 5
            {
                skip.push(c.c);
            }
        }
        unreached += 1;
        if unreached >= 3 {
            let g = got(env, mined);
            return res(
                g > 0,
                if g > 0 { None } else { Some("unreachable") },
                j::o(vec![
                    ("got", j::i(g)),
                    ("want", j::i(count)),
                    ("mined", j::i(mined)),
                    ("lastDetail", cut(&last_detail, 500)),
                    (
                        "why",
                        j::s(&format!(
                            "{unreached} picks in a row could not be reached from here (last: {})",
                            last_fail.as_deref().unwrap_or("null")
                        )),
                    ),
                ]),
            );
        }
    }
    let g = got(env, mined);
    res(
        true,
        None,
        j::o(vec![
            ("got", j::i(g)),
            ("want", j::i(count)),
            ("mined", j::i(mined)),
            ("tunnelled", j::i(tunnelled)),
            ("seconds", j::n(js_round((env.now() - t0) / 1000.0))),
        ]),
    )
}

/// commands.js `_checkArgs` for gather and obtain.
pub fn check_args(command: &str, args: &Json) -> Result<(), String> {
    let name_ok = |v: &Json| {
        v.str()
            .is_some_and(crate::host::service::rcon_link::bare_or_item_id)
    };
    let int_in = |k: &str, lo: i64, hi: i64| {
        args.get(k)
            .num()
            .is_some_and(|v| v.fract() == 0.0 && v >= lo as f64 && v <= hi as f64)
    };
    match command {
        "obtain" => {
            if !name_ok(args.get("item")) {
                return Err(
                    "item: an item name such as oak_log, stone, iron_ingot, iron_block".into(),
                );
            }
            if !int_in("count", 1, 2304) {
                return Err("count: 1..2304".into());
            }
        }
        "gather" => {
            if !name_ok(args.get("target")) {
                return Err(
                    "target: a block or item name such as iron_ore, raw_iron, oak_log".into(),
                );
            }
            if !args.get("count").absent() && !int_in("count", 1, 2304) {
                return Err("count: 1..2304".into());
            }
            if !args.get("radius").absent() && !int_in("radius", 4, 64) {
                return Err("radius: 4..64".into());
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // the pure parts against hand-made worlds (gather.js's digPath / withHeadroom rules)
    fn world<'a>(solid: &'a [[i32; 3]], water: &'a [[i32; 3]]) -> impl FnMut([i32; 3]) -> K + 'a {
        move |c| {
            if water.contains(&c) {
                K::Water
            } else if solid.contains(&c) {
                K::Solid
            } else {
                K::Air
            }
        }
    }

    #[test]
    fn dig_path_tunnels_sideways_or_up_never_down() {
        // a block buried two deep in a wall: solid everywhere in x 0..=3, air at x 4 (the cave)
        let mut solid = Vec::new();
        for x in -8..=3 {
            for y in -3..=3 {
                for z in -3..=3 {
                    solid.push([x, y, z]);
                }
            }
        }
        let mut k = world(&solid, &[]);
        let p = dig_path(&mut k, [1, 0, 0], MAX_DIG_IN).expect("a way in");
        assert_eq!(p, vec![[3, 0, 0], [2, 0, 0]], "outermost first");
        let h = with_headroom(&mut k, &p, [1, 0, 0]).expect("head room");
        assert_eq!(
            h,
            vec![[3, 0, 0], [3, 1, 0], [2, 0, 0], [2, 1, 0], [1, 1, 0]]
        );
        // water beside the target: no path
        let mut k = world(&solid, &[[1, 0, 1]]);
        assert_eq!(dig_path(&mut k, [1, 0, 0], MAX_DIG_IN), None);
        // too deep
        let mut k = world(&solid, &[]);
        assert_eq!(dig_path(&mut k, [-4, 0, 0], 2), None);
    }

    #[test]
    fn check_args_like_commands_js() {
        let a = |s: &str| crate::proto::json::Json::parse(s).unwrap_or(Json::Null);
        assert!(check_args("obtain", &a(r#"{"item":"iron_ingot","count":3}"#)).is_ok());
        assert!(check_args("obtain", &a(r#"{"item":"Iron","count":3}"#)).is_err());
        assert!(check_args("obtain", &a(r#"{"item":"iron_ingot","count":0}"#)).is_err());
        assert!(check_args("gather", &a(r#"{"target":"oak_log"}"#)).is_ok());
        assert!(check_args("gather", &a(r#"{"target":"oak_log","radius":3}"#)).is_err());
        assert!(check_args(
            "gather",
            &a(r#"{"target":"minecraft:oak_log","count":2304,"radius":64}"#)
        )
        .is_ok());
    }
}
