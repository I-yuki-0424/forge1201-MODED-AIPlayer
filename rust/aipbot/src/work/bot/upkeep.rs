//! The janitor's runner (src/work/bot/janitor.js `maintain`), discard.js (`dispose`, `dumpSpot`) and temps.js `uncover`: the inventory
//! upkeep carried out over a [`BotEnv`]. `janitor::plan` decides what goes where; this walks to each container (reach.js), deposits a
//! group in one window (moves.js deposit_many) under one turn of its line (env.visit), tries the next container when one is full (three
//! rounds), throws away what may be thrown away, and remembers containers that answered full or are no container.

use super::env::{out_json, res_json, BotEnv};
use super::janitor::{self, Depot, Op, Policy};
use crate::proto::json::Json;
use crate::skills::runner::{j, Outcome};
use crate::skills::world::K;
use crate::work::sites::Sites;

/// janitor.js `pitPolicy(over)` from its JSON (a script's `env.policy`, the service's `_pitPolicy`): the keys given, defaults for the rest.
pub fn policy_of(v: &Json) -> Policy {
    let mut p = Policy::default();
    let n = |k: &str| v.get(k).num();
    if v.has("freeLow") {
        p.free_low = n("freeLow");
    }
    if v.has("surplusTrip") {
        p.surplus_trip = n("surplusTrip");
    }
    if let Some(x) = n("freeTarget") {
        p.free_target = x;
    }
    if let Some(x) = n("neverToss") {
        p.never_toss = x;
    }
    if v.has("keep") {
        p.keep = v
            .get("keep")
            .obj()
            .iter()
            .map(|(k, m)| {
                (
                    k.clone(),
                    m.get("min").num().unwrap_or(0.0),
                    m.get("max").num().unwrap_or(f64::INFINITY),
                )
            })
            .collect();
    }
    if let Some(b) = v.get("dumpAll").bool() {
        p.dump_all = b;
    }
    if let Some(x) = n("storeMin") {
        p.store_min = x;
    }
    if let Some(b) = v.get("discardWorn").bool() {
        p.discard_worn = b;
    }
    if let Some(x) = n("food") {
        p.food = x;
    }
    p.food_item = v.get("foodItem").str().map(str::to_string);
    let d = v.get("depot");
    p.depot = d.has("x").then(|| Depot {
        kind: d.get("kind").str().unwrap_or("chest").to_string(),
        cell: [
            d.get("x").num().unwrap_or(0.0) as i32,
            d.get("y").num().unwrap_or(0.0) as i32,
            d.get("z").num().unwrap_or(0.0) as i32,
        ],
        item: d.get("item").str().map(str::to_string),
    });
    if v.has("tempReserve") {
        p.temp_reserve = n("tempReserve");
    }
    let pairs = |k: &str| -> Vec<(String, f64)> {
        v.get(k)
            .obj()
            .iter()
            .filter_map(|(a, b)| b.num().map(|x| (a.clone(), x)))
            .collect()
    };
    p.value = pairs("value");
    p.stack = pairs("stack");
    p
}

/// An op as the JS object (`{op, item, count, damage?, why}` in the order planRaw writes them).
pub fn op_json(o: &Op) -> Json {
    let mut kv = vec![
        ("op", j::s(o.op)),
        ("item", j::s(&o.item)),
        ("count", j::n(o.count)),
    ];
    if let Some(d) = o.damage {
        kv.push(("damage", j::i(d)));
    }
    kv.push(("why", j::s(o.why)));
    j::o(kv)
}

fn with(o: &Op, extra: Vec<(&str, Json)>) -> Json {
    j::merge(op_json(o), j::o(extra))
}

/// discard.js `dumpSpot(w, from, {avoid, others, margin 12, apart 8, maxR 80, dyMax 8})`: a cell to dump at, outside every box and away
/// from the other bots. Pure.
pub fn dump_spot(
    kind_at: &mut dyn FnMut(i32, i32, i32) -> K,
    from: [i32; 3],
    avoid: &[[i32; 4]],
    others: &[[f64; 3]],
) -> Option<[i32; 3]> {
    let (margin, apart, max_r, dy_max) = (12, 8.0, 80, 8);
    let pass = |k: K| matches!(k, K::Air | K::Climb);
    let mut r = 4;
    while r <= max_r {
        for k in 0..16 {
            let a = (f64::from(k) / 16.0) * 2.0 * std::f64::consts::PI;
            let x = js_round(f64::from(from[0]) + f64::from(r) * a.cos()) as i32;
            let z = js_round(f64::from(from[2]) + f64::from(r) * a.sin()) as i32;
            let free = !avoid.iter().any(|b| {
                x >= b[0] - margin && x <= b[1] + margin && z >= b[2] - margin && z <= b[3] + margin
            }) && !others
                .iter()
                .any(|o| aipcore::jsmath::hypot2(o[0] - f64::from(x), o[2] - f64::from(z)) < apart);
            if !free {
                continue;
            }
            for d in 0..=dy_max {
                let ys: Vec<i32> = if d == 0 {
                    vec![from[1]]
                } else {
                    vec![from[1] + d, from[1] - d]
                };
                for y in ys {
                    if pass(kind_at(x, y, z))
                        && pass(kind_at(x, y + 1, z))
                        && kind_at(x, y - 1, z) == K::Solid
                    {
                        return Some([x, y, z]);
                    }
                }
            }
        }
        r += 4;
    }
    None
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// discard.js `dispose(env, item, count)`: out of the game (RCON `clear`, when the host has RCON), else a dump spot (a worker's env only), else a
/// plain toss.
pub async fn dispose(env: &mut BotEnv, item: &str, count: f64) -> Json {
    // env.dumpSpot exists only for a worker (its `avoid`): not ported yet
    if let Some(f) = env.discard(item, count as i64, None) {
        let r = f.await;
        if r.get("ok").bool() == Some(true) {
            return r;
        }
    }
    let t = env
        .exec_o(
            "toss",
            j::o(vec![("item", j::s(item)), ("count", j::n(count))]),
            false,
            None,
            None,
        )
        .await;
    j::merge(out_json(&t), j::o(vec![("how", j::s("toss"))]))
}

/// temps.js `uncover(env, box)`: a registered block of ours on top of the container, taken away.
pub async fn uncover(env: &mut BotEnv, c: [i32; 3]) -> bool {
    let Some(ws) = env.work.ws.clone() else {
        return false;
    };
    let dim = super::dim_of(&env.io.bot());
    let above = [c[0], c[1] + 1, c[2]];
    let listed = crate::work::shared::read(&ws.temps).has(&dim, (above[0], above[1], above[2]));
    if !listed || env.kind(above) != K::Solid {
        return false;
    }
    let m = env
        .exec_o(
            "mine",
            j::merge(j::cell(above), j::o(vec![("collect", j::b(false))])),
            false,
            None,
            None,
        )
        .await;
    if m.ok || env.kind(above) != K::Solid {
        crate::work::shared::write(&ws.temps).remove(&dim, (above[0], above[1], above[2]));
        return true;
    }
    false
}

struct Group {
    shulker: bool,
    cell: [i32; 3],
    item: Option<String>,
    ops: Vec<Op>,
    full: Vec<Op>,
}

fn key_of(g: &Group) -> String {
    if g.shulker {
        "shulker".into()
    } else {
        format!("{},{},{}", g.cell[0], g.cell[1], g.cell[2])
    }
}

fn fail_with(reason: &Json, detail: &Json, done: &[Json]) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", reason.clone()),
        ("detail", detail.clone()),
        ("done", j::a(done.to_vec())),
    ])
}

fn o_fail(o: &Outcome, done: &[Json]) -> Json {
    fail_with(
        &o.reason.map_or(Json::Null, |r| j::s(r.as_str())),
        &o.detail,
        done,
    )
}

fn is_full(env: &BotEnv, k: &str, now: f64) -> bool {
    env.upkeep
        .full_boxes
        .iter()
        .any(|(b, t)| b == k && *t > now)
}

fn stores_for(
    sites: Option<&Sites>,
    item: &str,
    from: Option<&crate::work::sites::From>,
    p: &Policy,
) -> Vec<crate::work::sites::Site> {
    sites.map_or_else(Vec::new, |s| s.stores_for(item, from, &p.value))
}

/// janitor.js `maintain(env, policy)`. Sites come from the env (`policy.sites` in JS: the script passes `env.sites`).
pub async fn maintain(env: &mut BotEnv, policy: &Policy) -> Json {
    let inv = super::script::ScriptEnv::inv(env);
    let sites = env
        .sites
        .as_ref()
        .filter(|s| !s.list().is_empty())
        .map(clone_sites);
    let ops = janitor::plan(&inv, policy, sites.as_ref(), &env.pack.temp_blocks);
    let mut done: Vec<Json> = Vec::new();
    let mut skipped: Vec<(String, String, Json)> = Vec::new();
    if ops.is_empty() {
        return j::o(vec![("ok", j::b(true)), ("done", j::a(vec![]))]);
    }
    let from = super::script::ScriptEnv::pos(env);
    for o in ops.iter().filter(|x| x.op == "stash") {
        let place = sites
            .as_ref()
            .and_then(|s| s.place_for(&o.item, from.as_ref(), &policy.value));
        let bx = match place {
            Some(s) => Some([s.x, s.y, s.z]),
            None => policy
                .depot
                .as_ref()
                .filter(|d| d.kind == "chest")
                .map(|d| d.cell),
        };
        let Some(bx) = bx else { continue };
        let mut a = vec![("item", j::s(&o.item))];
        if let Some(d) = o.damage {
            a.push(("damage", j::i(d)));
        }
        let a = j::merge(j::o(a), j::cell(bx));
        if env.run_o("stash_worn", a).await.ok {
            done.push(op_json(o));
        }
    }
    for o in ops.iter().filter(|x| x.op == "toss") {
        if o.damage.is_some() {
            // a worn-out tool: out of the game, that exact stack; never a plain toss (it would pick any stack of the name)
            if let Some(f) = env.discard(&o.item, 1, o.damage) {
                if f.await.get("ok").bool() == Some(true) {
                    done.push(op_json(o));
                }
            }
            continue;
        }
        let r = dispose(env, &o.item, o.count).await;
        if r.get("ok").bool() != Some(true) {
            return fail_with(r.get("reason"), r.get("detail"), &done);
        }
        done.push(op_json(o));
    }
    let dep: Vec<&Op> = ops.iter().filter(|x| x.op == "deposit").collect();
    let now = env.now();
    if !dep.is_empty() && env.upkeep.deposit_backoff > 0.0 && now < env.upkeep.deposit_backoff {
        return j::o(vec![
            ("ok", j::b(true)),
            ("done", j::a(done)),
            ("backoff", j::b(true)),
        ]);
    }
    if !dep.is_empty() {
        let mut groups: Vec<Group> = Vec::new();
        for o in &dep {
            let site = stores_for(sites.as_ref(), &o.item, from.as_ref(), policy)
                .into_iter()
                .find(|s| !is_full(env, &format!("{},{},{}", s.x, s.y, s.z), now));
            let (shulker, cell, item) = match (&site, &policy.depot) {
                (Some(s), _) => (false, [s.x, s.y, s.z], None),
                (None, Some(d)) => (d.kind == "shulker", d.cell, d.item.clone()),
                (None, None) => {
                    return fail_with(
                        &j::s("invalid_target"),
                        &j::o(vec![(
                            "why",
                            j::s(&format!("no site or depot for {}", o.item)),
                        )]),
                        &done,
                    )
                }
            };
            if !shulker && is_full(env, &format!("{},{},{}", cell[0], cell[1], cell[2]), now) {
                continue;
            }
            let g = Group {
                shulker,
                cell,
                item,
                ops: Vec::new(),
                full: Vec::new(),
            };
            let k = key_of(&g);
            match groups.iter_mut().find(|x| key_of(x) == k) {
                Some(x) => x.ops.push((*o).clone()),
                None => {
                    let mut g = g;
                    g.ops.push((*o).clone());
                    groups.push(g);
                }
            }
        }
        let mut round = groups;
        let mut pass = 0;
        while !round.is_empty() && pass < 3 {
            let mut next: Vec<Group> = Vec::new();
            for mut g in round {
                let key = key_of(&g);
                if env.upkeep.bad_boxes.contains(&key) {
                    give_up(env, &g, policy, &mut done).await;
                    continue;
                }
                let mut bx = g.cell;
                let mut placed: Option<[i32; 3]> = None;
                if g.shulker {
                    let f = env.feet();
                    let spot = {
                        let b = env.io.bot();
                        let mut w = crate::skills::world::Wv::of(&b, &env.rules);
                        janitor::shulker_spot(&mut |x, y, z| w.kind_at(x, y, z), f)
                    };
                    let Some(spot) = spot else {
                        return fail_with(
                            &j::s("invalid_target"),
                            &j::o(vec![(
                                "why",
                                j::s("no free cell beside the bot for the shulker box"),
                            )]),
                            &done,
                        );
                    };
                    let item = g.item.clone().unwrap_or_else(|| "shulker_box".into());
                    let p = env
                        .exec_o(
                            "place",
                            j::merge(j::cell(spot), j::o(vec![("item", j::s(&item))])),
                            false,
                            None,
                            None,
                        )
                        .await;
                    if !p.ok {
                        return o_fail(&p, &done);
                    }
                    placed = Some(spot);
                    bx = spot;
                }
                let fail =
                    deposit_group(env, &mut g, bx, &key, policy, &mut done, &mut skipped).await;
                if let Some(c) = placed {
                    let mut r = env.exec_o("mine", j::cell(c), false, None, None).await;
                    let mut i = 0;
                    while !r.ok && i < 3 {
                        env.recover(2 + i, r.reason.map(|x| x.as_str())).await;
                        r = env.exec_o("mine", j::cell(c), false, None, None).await;
                        i += 1;
                    }
                    if !r.ok {
                        env.upkeep.left.push(j::merge(
                            j::cell(c),
                            j::o(vec![(
                                "reason",
                                r.reason.map_or(Json::Null, |x| j::s(x.as_str())),
                            )]),
                        ));
                    }
                }
                if let Some(f) = fail {
                    return fail_with(f.get("reason"), f.get("detail"), &done);
                }
                let now = env.now();
                for o in std::mem::take(&mut g.full) {
                    let Some(site) = stores_for(sites.as_ref(), &o.item, from.as_ref(), policy)
                        .into_iter()
                        .find(|x| !is_full(env, &format!("{},{},{}", x.x, x.y, x.z), now))
                    else {
                        continue;
                    };
                    let c = [site.x, site.y, site.z];
                    match next.iter_mut().find(|x| x.cell == c && !x.shulker) {
                        Some(x) => x.ops.push(o),
                        None => next.push(Group {
                            shulker: false,
                            cell: c,
                            item: None,
                            ops: vec![o],
                            full: Vec::new(),
                        }),
                    }
                }
            }
            round = next;
            pass += 1;
        }
    }
    if let Some((item, reason, detail)) = skipped.first().cloned() {
        if done.is_empty() {
            let d = j::merge(
                if detail.is_null() || detail.absent() {
                    j::o(vec![])
                } else {
                    detail
                },
                j::o(vec![
                    ("item", j::s(&item)),
                    ("skipped", j::i(skipped.len() as i64)),
                ]),
            );
            return fail_with(&j::s(&reason), &d, &done);
        }
    }
    let mut out = vec![("ok", j::b(true)), ("done", j::a(done))];
    if !skipped.is_empty() {
        out.push((
            "skipped",
            j::a(
                skipped
                    .iter()
                    .map(|(i, r, d)| {
                        let mut kv = vec![("item", j::s(i)), ("reason", j::s(r))];
                        if !d.absent() {
                            kv.push(("detail", d.clone()));
                        }
                        j::o(kv)
                    })
                    .collect(),
            ),
        ));
    }
    j::o(out)
}

/// `giveUp(g, why)`: what is worth little is thrown away, the rest stays.
async fn give_up(env: &mut BotEnv, g: &Group, policy: &Policy, done: &mut Vec<Json>) {
    for o in &g.ops {
        if policy.value_of(&o.item) < policy.never_toss {
            let r = dispose(env, &o.item, o.count).await;
            if r.get("ok").bool() == Some(true) {
                done.push(with(
                    &Op {
                        op: "toss",
                        ..o.clone()
                    },
                    vec![("why", j::s("bad_depot"))],
                ));
            }
        }
    }
}

/// One group at its container: approach, then `run` under one visit. Some(failure) ends the upkeep.
async fn deposit_group(
    env: &mut BotEnv,
    g: &mut Group,
    bx: [i32; 3],
    key: &str,
    policy: &Policy,
    done: &mut Vec<Json>,
    skipped: &mut Vec<(String, String, Json)>,
) -> Option<Json> {
    if !g.shulker {
        if env.work.ws.is_some() {
            uncover(env, bx).await;
        }
        if let Some(a) = super::reach::approach(env, bx, "to deposit", false).await {
            return Some(a);
        }
    }
    let visit = if g.shulker {
        false
    } else {
        match env.visit_begin(bx).await {
            Ok(v) => v,
            Err(f) => return Some(res_json(false, f.reason.map(|r| r.as_str()), f.detail)),
        }
    };
    let r = run_group(env, g, bx, key, policy, done, skipped).await;
    if visit {
        env.visit_end(bx);
    }
    r
}

async fn run_group(
    env: &mut BotEnv,
    g: &mut Group,
    bx: [i32; 3],
    key: &str,
    policy: &Policy,
    done: &mut Vec<Json>,
    skipped: &mut Vec<(String, String, Json)>,
) -> Option<Json> {
    let to = format!("{},{},{}", bx[0], bx[1], bx[2]);
    if !g.shulker {
        let items = j::a(
            g.ops
                .iter()
                .map(|o| {
                    j::o(vec![
                        ("item", j::s(&o.item)),
                        ("count", j::n(o.count.min(2304.0))),
                    ])
                })
                .collect(),
        );
        let r = env
            .run_o(
                "deposit_many",
                j::merge(j::o(vec![("items", items)]), j::cell(bx)),
            )
            .await;
        if !r.ok {
            let reason = r.reason.map_or("", |x| x.as_str());
            if reason == "invalid_target" || reason == "no_station" {
                env.upkeep.bad_boxes.push(key.to_string());
                give_up(env, g, policy, done).await;
                return None;
            }
            if reason == "not_confirmed" {
                env.upkeep.deposit_backoff = env.now() + 90000.0;
            }
            return Some(res_json(false, Some(reason), r.detail));
        }
        let res = &r.detail;
        let moved: Vec<&str> = res
            .get("done")
            .items()
            .iter()
            .filter_map(|d| d.get("item").str())
            .collect();
        for o in &g.ops {
            if moved.contains(&o.item.as_str()) {
                done.push(with(o, vec![("to", j::s(&to))]));
            }
        }
        for f in res.get("failed").items() {
            let fr = f.get("reason").str().unwrap_or("");
            let fi = f.get("item").str().unwrap_or("");
            if fr == "container_full" {
                let until = env.now() + 120000.0;
                env.upkeep.full_boxes.retain(|b| b.0 != key);
                env.upkeep.full_boxes.push((key.to_string(), until));
                let more: Vec<Op> = g.ops.iter().filter(|o| o.item == fi).cloned().collect();
                g.full.extend(more);
                continue;
            }
            if fr == "invalid_args" || fr == "missing_item" {
                skipped.push((fi.to_string(), fr.to_string(), Json::Null));
            } else {
                if fr == "not_confirmed" {
                    env.upkeep.deposit_backoff = env.now() + 90000.0;
                }
                if done.is_empty() {
                    return Some(res_json(false, Some(fr), j::o(vec![("item", j::s(fi))])));
                }
            }
        }
        return None;
    }
    for o in g.ops.clone() {
        let r = env
            .exec_o(
                "deposit",
                j::merge(
                    j::o(vec![
                        ("item", j::s(&o.item)),
                        ("count", j::n(o.count.min(2304.0))),
                    ]),
                    j::cell(bx),
                ),
                false,
                None,
                None,
            )
            .await;
        let reason = r.reason.map_or("", |x| x.as_str());
        if !r.ok && (reason == "invalid_args" || reason == "missing_item") {
            skipped.push((o.item.clone(), reason.to_string(), r.detail.clone()));
            continue;
        }
        if !r.ok {
            if reason == "not_confirmed" {
                env.upkeep.deposit_backoff = env.now() + 90000.0;
            }
            return Some(res_json(false, Some(reason), r.detail));
        }
        done.push(with(&o, vec![("to", j::s("carried"))]));
    }
    None
}

fn clone_sites(s: &Sites) -> Sites {
    Sites {
        map: s.map.clone(),
        migrated: s.migrated.clone(),
        reach: s.reach,
    }
}
