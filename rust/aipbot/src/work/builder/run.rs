//! src/work/builder/run.js `runUnit`: one unit of a build over the work env ([`BotEnv`]): the bot fetches what the cells need in one trip
//! ([`super::trips`]), picks a STATION ([`super::stations`]), walks there with NAV (`env.travel`), places every cell the station serves blind
//! with the recipe that gives the blueprint's state (orient), and reads the state back. Around it: the stranded bot's escape (`unstrand`),
//! the units a walk dug reopened (`reopenDamaged`), getting out of the plan's cells afterwards (`clearOfPlan`).
//!
//! Results are the JS objects as JSON (`{ok, reason, detail, partial, holdMs}`): the worker and the ledger read them by name. A cell in a
//! detail is `{x, y, z, block, props}` (the JS puts the whole cell object there; the ledger's failure signature reads x, y, z).
//!
//! The job's shared state ([`super::job::Core`]: the plan, `job` of the JS as [`Crew`], the supply memory) is locked only between awaits;
//! the crew ledger is never locked while the crew is (the ledger's gate hook takes them in that order).

use super::cells::{self, cset, Cell, Kind};
use super::gate::{self, Strand};
use super::job::{lk, Core, Shared};
use super::order::sturdy;
use super::plan::needs_of;
use super::posts;
use super::stations::{self, body_fits, reach_to, Choose, Diag, SView, REACH};
use super::trips::{self, RestockOpts};
use super::{at, Dir, Key, View, P3};
use crate::nav::go::{GoOpts, Target};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use crate::work::bot::env::BotEnv;
use crate::work::jobs::orient;
use crate::work::jobs::pit_env::Obj;
use crate::work::pat::bare;
use std::collections::HashSet;
use std::sync::Arc;

/// run.js UNIT_BUDGET_MS: more than this on one unit is a sink, not progress.
pub const UNIT_BUDGET_MS: f64 = 150000.0;

fn fatal(r: &str) -> bool {
    matches!(r, "died" | "disconnected" | "cancelled" | "wrong_dimension")
}
fn positional(r: &str) -> bool {
    matches!(
        r,
        "unreachable" | "not_visible" | "stuck" | "precondition_failed" | "timeout"
    )
}

/// A read of the bot's world (never held across an await).
pub fn view<R>(env: &BotEnv, f: impl for<'x> FnOnce(&mut Wv<'x>) -> R) -> R {
    let b = env.io.bot();
    let mut w = Wv::of(&b, &env.rules);
    f(&mut w)
}

pub fn ok_of(r: &Json) -> bool {
    r.get("ok").bool() == Some(true)
}
pub fn reason_of(r: &Json) -> &str {
    r.get("reason").str().unwrap_or("")
}
fn ok_j() -> Json {
    j::o(vec![("ok", j::b(true))])
}
/// `bad(reason, detail, stage)`
fn bad(reason: &str, detail: Json, stage: &str) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s(reason)),
        ("detail", detail),
        ("stage", j::s(stage)),
    ])
}
/// `{...p, stage}`
fn staged(p: Json, stage: &str) -> Json {
    j::merge(p, j::o(vec![("stage", j::s(stage))]))
}
/// `res.detail || {}`
fn detail_of(r: &Json) -> Json {
    match r.get("detail") {
        Json::Obj(_) => r.get("detail").clone(),
        _ => j::o(vec![]),
    }
}
/// A plan cell as a result's detail shows it.
pub fn cell_json(c: &Cell) -> Json {
    j::o(vec![
        ("x", j::i(c.p[0].into())),
        ("y", j::i(c.p[1].into())),
        ("z", j::i(c.p[2].into())),
        ("block", j::s(&c.block)),
        (
            "props",
            Json::Obj(c.props.iter().map(|(k, v)| (k.clone(), j::s(v))).collect()),
        ),
    ])
}
fn key_of(p: P3) -> String {
    format!("{},{},{}", p[0], p[1], p[2])
}

/// `env.travel(t, {near, nearY, maxSegments, stuckAfter, footNodes, maxNodes?, digStructure?})`
#[allow(clippy::too_many_arguments)]
pub async fn travel(
    env: &mut BotEnv,
    c: P3,
    near: f64,
    max_segments: u32,
    stuck_after: u32,
    foot_nodes: f64,
    max_nodes: Option<f64>,
    dig: bool,
) -> Json {
    let o = GoOpts {
        near: Some(near),
        near_y: Some(near),
        max_segments: Some(max_segments),
        stuck_after: Some(stuck_after),
        foot_nodes: Some(foot_nodes),
        max_nodes,
        dig_structure: dig,
        ..GoOpts::default()
    };
    env.travel(Target::cell(c), o).await
}

/// `env.exec(name, args, {raw: true, maxTicks})`
pub async fn exec(env: &mut BotEnv, name: &str, args: Json, ticks: u64) -> Json {
    env.exec_o(name, args, true, Some(ticks), None)
        .await
        .to_json()
}

fn mine_args(c: P3, blind: bool, collect: Option<bool>) -> Json {
    let mut v = vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
    ];
    if blind {
        v.push(("blind", j::b(true)));
    }
    if let Some(cl) = collect {
        v.push(("collect", j::b(cl)));
    }
    j::o(v)
}

/// `{x, y, z, collect: false, blind: true}` then, failing, without `blind` (the order of the JS keys kept)
async fn mine_twice(env: &mut BotEnv, c: P3, ticks: u64, collect_second: bool) -> Json {
    let a = j::o(vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
        ("collect", j::b(false)),
        ("blind", j::b(true)),
    ]);
    let m = exec(env, "mine", a, ticks).await;
    if ok_of(&m) {
        return m;
    }
    let b = mine_args(c, false, collect_second.then_some(false));
    exec(env, "mine", b, ticks).await
}

/// `env.others()`: where the other bots stand (a replay answers with the recorded calls, [`Core::others`]); one call per JS call.
fn others_pos(core: &Core, env: &BotEnv) -> Vec<[f64; 3]> {
    match &core.others {
        Some(f) => f(),
        None => env.others().into_iter().map(|s| s.pos).collect(),
    }
}

/// `inPlan(x, y, z)` of clearOfPlan: a cell of the plan that does not hold its block yet (a cell outside `byKey`, a flow, counts as one).
fn in_plan(core: &Core, w: &mut dyn View, p: P3) -> bool {
    if !core.plan.cell_set.contains(&p) {
        return false;
    }
    match core.plan.key_cell(&Key::pos(p)) {
        Some(c) => !gate::placed_name(c, w),
        None => true,
    }
}

/// `clearOfPlan(plan, env)`: a bot standing in a cell of the plan not placed yet steps to the nearest cell outside the plan with a floor.
async fn clear_of_plan(core: &Core, env: &mut BotEnv) {
    let f = env.feet();
    let best = view(env, |w| {
        if !in_plan(core, w, f) && !in_plan(core, w, [f[0], f[1] + 1, f[2]]) {
            return None;
        }
        let cs = &core.plan.cell_set;
        let mut v = SView::new(w, cs);
        let mut best: Option<(P3, i32)> = None;
        for dx in -4..=4 {
            for dz in -4..=4 {
                for dy in -2..=2 {
                    let c = [f[0] + dx, f[1] + dy, f[2] + dz];
                    if !v.solid([c[0], c[1] - 1, c[2]])
                        || !v.free(c)
                        || !v.free([c[0], c[1] + 1, c[2]])
                        || cs.contains(&c)
                        || cs.contains(&[c[0], c[1] + 1, c[2]])
                    {
                        continue;
                    }
                    // (JS: `env.others()` once per candidate that got this far)
                    if others_pos(core, env).iter().any(|o| {
                        (o[0] - (f64::from(c[0]) + 0.5)).abs() < 1.2
                            && (o[2] - (f64::from(c[2]) + 0.5)).abs() < 1.2
                    }) {
                        continue;
                    }
                    let d = dx.abs() + dz.abs() + 2 * dy.abs();
                    if best.is_none_or(|b| d < b.1) {
                        best = Some((c, d));
                    }
                }
            }
        }
        best
    });
    if let Some((b, _)) = best {
        travel(env, b, 0.0, 8, 2, 2000.0, None, false).await;
    }
}

/// `reopenDamaged(plan, job, env)`: units done whose cells no longer hold their block go back to pending. Returns how many.
pub fn reopen_damaged(sh: &Shared, env: &BotEnv) -> usize {
    let now = env.now();
    let plan = &sh.core.plan;
    let mut l = lk(&sh.ledger);
    let done: Vec<usize> = match l.regions.get(&"b0".to_string()) {
        Some(r) => (0..plan.units.len())
            .filter(|&u| r.state.get(u) == Some(&2))
            .collect(),
        None => return 0,
    };
    let damaged: Vec<usize> = view(env, |w| {
        done.into_iter()
            .filter(|&u| plan.unit_cells(u).any(|c| !gate::right(c, w)))
            .collect()
    });
    let mut n = 0;
    for u in damaged {
        if l.requeue_unit("b0", u, now, 0.0) {
            n += 1;
        }
    }
    drop(l);
    if n > 0 {
        sh.core.trace(
            env,
            &format!("{n} unit(s) reopened: a walk dug cells of the structure"),
        );
    }
    n
}

/// `unstrand(plan, job, me, env)`: after a unit that placed nothing and could not walk, at the same place again, one rung of the escape.
async fn unstrand(sh: &Shared, me: &str, env: &mut BotEnv) {
    let core = &sh.core;
    let plan = &core.plan;
    let f = env.feet();
    let n = {
        let mut c = lk(&core.crew);
        let Some(s) = c.strand.get_mut(me) else {
            return;
        };
        if s.at != f {
            c.strand.remove(me);
            return;
        }
        s.n += 1;
        if s.n < 2 {
            return;
        }
        s.n
    };
    core.trace(
        env,
        &format!("{me} stranded at {},{},{} ({n}): escape", f[0], f[1], f[2]),
    );
    let now = env.now();
    let hist_len = {
        let mut c = lk(&core.crew);
        let h = c.strand_hist.entry(me.to_string()).or_default();
        h.retain(|t| now - t < 240000.0);
        h.push(now);
        h.len()
    };
    let o = plan.origin;
    if hist_len >= 3 && f[1] > o[1] && !plan.cell_set.contains(&[f[0], f[1] - 1, f[2]]) {
        lk(&core.crew)
            .strand_hist
            .insert(me.to_string(), Vec::new());
        let d = env
            .run_o(
                "descend",
                j::o(vec![("levels", j::i(i64::from((f[1] - o[1]).min(40))))]),
            )
            .await
            .to_json();
        let lv = d.get("detail").get("levels");
        if ok_of(&d) || crate::rl::run_env::truthy(lv) {
            return;
        }
    }
    if n >= 4 && f[1] > o[1] + 1 {
        // the nearest free cell of the ground outside the structure
        let g = view(env, |w| {
            let mut v = SView::new(w, &plan.cell_set);
            for d in 2i32..=24 {
                for dx in -d..=d {
                    for dz in -d..=d {
                        if dx.abs().max(dz.abs()) != d {
                            continue;
                        }
                        let (x, z) = (f[0] + dx, f[2] + dz);
                        if v.solid([x, o[1] - 1, z])
                            && v.free([x, o[1], z])
                            && v.free([x, o[1] + 1, z])
                            && !plan.cell_set.contains(&[x, o[1], z])
                            && !plan.cell_set.contains(&[x, o[1] + 1, z])
                        {
                            return Some([x, o[1], z]);
                        }
                    }
                }
            }
            None
        });
        let t = travel(
            env,
            g.unwrap_or([f[0], o[1], f[2]]),
            1.0,
            24,
            3,
            3000.0,
            Some(60000.0),
            true,
        )
        .await;
        core.trace(
            env,
            &format!(
                "{me} dig out: {}",
                if ok_of(&t) { "ok" } else { reason_of(&t) }
            ),
        );
        reopen_damaged(sh, env);
        if ok_of(&t) {
            return;
        }
        // the cells the bot's footprint rests on (and the feet cell, the one under it): a partial or solid block there is mined
        let pp = env.io.bot().act.body.entity.pos;
        let mut under = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                let y0 = (pp[1] - 0.001).floor() as i32;
                for yy in [y0, y0 - 1, pp[1].floor() as i32] {
                    let cx = pp[0].floor() as i32 + dx;
                    let cz = pp[2].floor() as i32 + dz;
                    let (fx, fz) = (f64::from(cx), f64::from(cz));
                    if pp[0] + 0.31 > fx
                        && pp[0] - 0.31 < fx + 1.0
                        && pp[2] + 0.31 > fz
                        && pp[2] - 0.31 < fz + 1.0
                    {
                        under.push([cx, yy, cz]);
                    }
                }
            }
        }
        under.push(f);
        under.push([f[0], f[1] - 1, f[2]]);
        for c in under {
            let k = env.kind(c);
            if k != K::Partial && k != K::Solid {
                continue;
            }
            let a = j::o(vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
                ("blind", j::b(true)),
            ]);
            let m = exec(env, "mine", a, 300).await;
            reopen_damaged(sh, env);
            if ok_of(&m) {
                return;
            }
        }
    }
    if n == 2 || n == 4 {
        let o = env.step_off(if n >= 4 { 8 } else { 3 }).await;
        core.trace(
            env,
            &format!(
                "{me} step off: {}",
                if ok_of(&o) { "moved" } else { "no edge" }
            ),
        );
        if ok_of(&o) {
            return;
        }
    }
    env.recover((n as i32 + 1).min(6), Some("unreachable"))
        .await;
}

/// `runUnit(plan, job, regionId, u, env)`.
pub async fn run_unit(sh: &Shared, u: usize, env: &mut BotEnv) -> Json {
    let core = &sh.core;
    let me = env.me.clone();
    unstrand(sh, &me, env).await;
    let t0 = env.now();
    let res = run_unit0(sh, u, env).await;
    posts::resting(&mut lk(&core.crew).posts, &me);
    let f = env.feet();
    let d = detail_of(&res);
    let placed = d.get("placed").num().unwrap_or(0.0);
    {
        let mut c = lk(&core.crew);
        if crate::rl::run_env::truthy(d.get("noMove"))
            && placed.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        {
            let same = c.strand.get(&me).is_some_and(|s| s.at == f);
            if !same {
                c.strand.insert(me.clone(), Strand { at: f, n: 0 });
            }
        } else {
            c.strand.remove(&me);
        }
        let progress = if ok_of(&res) {
            !crate::rl::run_env::truthy(res.get("partial")) || placed > 0.0
        } else {
            placed > 0.0
        };
        if progress {
            c.last_progress = env.now();
        }
    }
    clear_of_plan(core, env).await;
    core.trace(
        env,
        &format!(
            "{me} u{u} {} {:.1}s {}",
            if ok_of(&res) {
                if crate::rl::run_env::truthy(res.get("partial")) {
                    "partial".to_string()
                } else {
                    "ok".to_string()
                }
            } else {
                format!("FAILED {}", reason_of(&res))
            },
            (env.now() - t0) / 1000.0,
            crate::work::jobs::pit_env::cut(&d.to_string(), 900)
        ),
    );
    res
}

/// The fields run.js sets on the bot when a unit starts (the reserve, `__keep`, `__avoidFloor`, the plan's own beds and boxes, `__noCollect`).
fn bot_rules(core: &Arc<Core>, env: &mut BotEnv) {
    let plan = &core.plan;
    let left = view(env, |w| trips::remaining(plan, w));
    env.pack.reserve = left.into_iter().collect();
    let c2 = core.clone();
    env.keep = Some(Arc::new(move |p: [i32; 3]| c2.plan.cell_set.contains(&p)));
    if env.rules.avoid_floor {
        let mut r = (*env.rules).clone();
        r.avoid_floor = false;
        env.rules = Arc::new(r);
    }
    // the beds of the plan (foot and head) and its chests / barrels / shulker boxes are the crew's own work: they may be mined again
    let mut owned = lk(&core.beds_own);
    if !owned.contains(&env.me) {
        owned.insert(env.me.clone());
        if let Ok(mut ps) = env.rules.placed.lock() {
            for c in &plan.cells {
                let b = c.block.as_str();
                let boxy = ["chest", "trapped_chest", "barrel", "shulker_box"]
                    .iter()
                    .any(|s| b == *s || b.ends_with(&format!("_{s}")));
                if boxy {
                    ps.insert(c.p);
                }
                if b.ends_with("_bed") {
                    ps.insert(c.p);
                    if let Some(d) = c.prop("facing").and_then(Dir::of) {
                        let v = d.v();
                        ps.insert([c.p[0] + v[0], c.p[1], c.p[2] + v[2]]);
                    }
                }
            }
        }
    }
    env.no_collect = true;
}

async fn run_unit0(sh: &Shared, u: usize, env: &mut BotEnv) -> Json {
    let core = &sh.core;
    let plan = &core.plan;
    lk(&core.crew).world_of = Some(env.me.clone());
    let mut r = Obj::new(vec![
        ("placed", j::i(0)),
        ("skipped", j::i(0)),
        ("fixed", j::i(0)),
        ("poured", j::i(0)),
        ("stations", j::i(0)),
        ("trips", j::i(0)),
    ]);
    bot_rules(core, env);
    let cells: Vec<usize> = plan.units.get(u).cloned().unwrap_or_default();
    let mut tried: HashSet<P3> = HashSet::new();
    let me = env.me.clone();
    let wanted = !lk(&core.sup).wanted.is_empty();
    if wanted {
        let need = view(env, |w| {
            let todo: Vec<&Cell> = cells
                .iter()
                .map(|&i| &plan.cells[i])
                .filter(|c| !gate::right(c, w))
                .collect();
            needs_of(todo.into_iter(), Some(w))
        });
        let g = trips::give_back(core, env, &need).await;
        if g > 0.0 {
            core.trace(env, &format!("{me} gave back {g} items the crew waits for"));
        }
    }
    posts::working(plan, &mut lk(&core.crew).posts, &me, u);
    let (mut idle, mut down) = (0u32, 0u32);
    let mut last: Option<Json> = None;
    let t_start = env.now();
    for round in 0..18 {
        if env.cancel.is_set() {
            return fail("cancelled", r.json());
        }
        if round > 0 && env.now() - t_start > UNIT_BUDGET_MS {
            let n = {
                let mut c = lk(&core.crew);
                let e = c.budget.entry(u).or_insert(0);
                *e += 1;
                *e
            };
            let todo0 = view(env, |w| {
                cells
                    .iter()
                    .filter(|&&i| !gate::right(&plan.cells[i], w))
                    .count()
            });
            if n <= 3 {
                return partial(
                    20000.0,
                    r.json().merged(vec![
                        ("waiting", j::i(todo0 as i64)),
                        ("why", j::s("unit time budget used")),
                    ]),
                );
            }
            let d = j::merge(
                j::merge(
                    j::o(vec![("why", j::s("unit time budget used three times"))]),
                    last.clone().unwrap_or_else(|| j::o(vec![])),
                ),
                r.json(),
            );
            return fail("timeout", d);
        }
        let (todo, ready, late_ok) = {
            let late_ok = lk(&core.crew).late_ok;
            view(env, |w| {
                let todo: Vec<usize> = cells
                    .iter()
                    .copied()
                    .filter(|&i| !gate::right(&plan.cells[i], w))
                    .collect();
                let ready: Vec<usize> = todo
                    .iter()
                    .copied()
                    .filter(|&i| gate::cell_ready(plan, late_ok, &plan.cells[i], w))
                    .collect();
                (todo, ready, late_ok)
            })
        };
        if todo.is_empty() {
            {
                let mut c = lk(&core.crew);
                c.waits.remove(&u);
                c.no_station.remove(&u);
            }
            // polish: right-click what stands in the wrong open / delay state (a few tries per unit, never a failure)
            let mut tries = 0;
            for &i in &cells {
                if tries >= 4 || env.cancel.is_set() {
                    break;
                }
                let c = &plan.cells[i];
                let mis = view(env, |w| {
                    let s = w.sid(c.p[0], c.p[1], c.p[2]);
                    s.is_some()
                        && !c.waterlog
                        && cells::state_matches(w, s, c)
                        && cells::use_mismatch(w, s, c).is_some()
                });
                if mis {
                    tries += 1;
                    near_for(core, c.p, env).await;
                    fix_use(c, env, &mut r).await;
                }
            }
            return j::o(vec![
                ("ok", j::b(true)),
                ("reason", Json::Null),
                ("detail", r.json()),
            ]);
        }
        if ready.is_empty() {
            return partial(
                6000.0,
                r.json().merged(vec![("waiting", j::i(todo.len() as i64))]),
            );
        }
        // one trip fetches the materials for the whole run of units of this bot's area that fit in its pack (only when this unit lacks something)
        let unit_need = view(env, |w| {
            needs_of(todo.iter().map(|&i| &plan.cells[i]), Some(w))
        });
        let tw = trips::temp_wish(core, env);
        let mut want_need = unit_need.clone();
        if let Some((it, n)) = &tw {
            let have = cells::cget(&want_need, it);
            cset(&mut want_need, it, have + n);
        }
        let need = trips::batch_for(core, env, u, &want_need);
        let rs = trips::restock(
            core,
            env,
            &need,
            RestockOpts {
                trigger: Some(want_need.clone()),
                soft: tw.iter().map(|t| t.0.clone()).collect(),
                topup: false,
                reserve: 3.0,
                ..RestockOpts::default()
            },
        )
        .await;
        let trips_n = rs.get("trips").num().unwrap_or(0.0);
        if trips_n != 0.0 && !trips_n.is_nan() {
            r.add("trips", trips_n);
        }
        if crate::rl::run_env::truthy(rs.get("dug")) {
            reopen_damaged(sh, env);
        }
        if !ok_of(&rs) {
            let rd = detail_of(&rs);
            let mut d = j::merge(
                rd.clone(),
                j::o(vec![
                    ("cell", cell_json(&plan.cells[ready[0]])),
                    ("stage", j::s("stock")),
                ]),
            );
            d = j::merge(d, r.json());
            if crate::rl::run_env::truthy(rd.get("lastTravel")) {
                d = j::merge(d, j::o(vec![("noMove", j::b(true))]));
            }
            return j::o(vec![
                ("ok", j::b(false)),
                ("reason", rs.get("reason").clone()),
                ("detail", d),
            ]);
        }
        let here = env.feet();
        let o = plan.origin;
        let walk = if here[1] > o[1] + 1 {
            Some(env.reach_set(9000.0, 40))
        } else {
            None
        };
        let avoid = others_pos(core, env);
        let (st, dg) = {
            let reach = |q: P3| walk.as_ref().is_some_and(|rs| rs.has(q));
            let ok =
                |w: &mut dyn View, c: &Cell, l: &HashSet<Key>| gate::ready_local(plan, c, w, l);
            let first = |w: &mut dyn View, c: &Cell| gate::cell_ready(plan, late_ok, c, w);
            view(env, |w| {
                let mut dg = Diag::default();
                let mut v = SView::new(w, &plan.cell_set);
                let ch = Choose {
                    from: Some(here),
                    avoid: avoid.clone(),
                    skip: tried.clone(),
                    ok: Some(&ok),
                    first: Some(&first),
                    reach: if walk.is_some() { Some(&reach) } else { None },
                    diag: true,
                    ..Choose::default()
                };
                let st = stations::choose_station(&mut v, plan, &todo, &ch, &mut dg);
                (st, dg)
            })
        };
        let mut st_use = st.clone();
        if st_use.is_none() && !others_pos(core, env).is_empty() {
            // the only places are taken by other bots: wait twice (they move on), then use them anyway
            let free = {
                let reach = |q: P3| walk.as_ref().is_some_and(|rs| rs.has(q));
                let ok =
                    |w: &mut dyn View, c: &Cell, l: &HashSet<Key>| gate::ready_local(plan, c, w, l);
                let first = |w: &mut dyn View, c: &Cell| gate::cell_ready(plan, late_ok, c, w);
                view(env, |w| {
                    let mut dg = Diag::default();
                    let mut v = SView::new(w, &plan.cell_set);
                    let ch = Choose {
                        from: Some(here),
                        avoid: Vec::new(),
                        skip: tried.clone(),
                        ok: Some(&ok),
                        first: Some(&first),
                        reach: if walk.is_some() { Some(&reach) } else { None },
                        ..Choose::default()
                    };
                    stations::choose_station(&mut v, plan, &todo, &ch, &mut dg)
                })
            };
            if let Some(free) = free {
                let k = {
                    let mut c = lk(&core.crew);
                    let e = c.waits.entry(u).or_insert(0);
                    *e += 1;
                    *e
                };
                if k <= 2 {
                    return partial(
                        4000.0,
                        r.json().merged(vec![
                            ("waiting", j::i(todo.len() as i64)),
                            (
                                "why",
                                j::s("the only standing places are taken by other bots"),
                            ),
                        ]),
                    );
                }
                st_use = Some(free);
            }
        }
        // nowhere to stand that this bot can walk, bridge or climb to from where it is: back to the ground by NAV, then again
        if st.is_none() && walk.is_some() && env.feet()[1] > o[1] + 1 && {
            down += 1;
            down <= 2
        } {
            let c0 = plan.cells[todo[0]].p;
            let g = view(env, |w| {
                let mut v = SView::new(w, &plan.cell_set);
                for d in 3i32..=9 {
                    for dx in -d..=d {
                        for dz in -d..=d {
                            if dx.abs().max(dz.abs()) != d {
                                continue;
                            }
                            let (x, z) = (c0[0] + dx, c0[2] + dz);
                            if v.solid([x, o[1] - 1, z])
                                && v.free([x, o[1], z])
                                && v.free([x, o[1] + 1, z])
                                && !plan.cell_set.contains(&[x, o[1], z])
                            {
                                return Some([x, o[1], z]);
                            }
                        }
                    }
                }
                None
            });
            if let Some(g) = g {
                let mut t = travel(env, g, 1.0, 16, 3, 3000.0, Some(60000.0), false).await;
                if !ok_of(&t) && matches!(reason_of(&t), "unreachable" | "stuck") && down >= 2 {
                    t = travel(env, g, 1.0, 24, 3, 3000.0, Some(60000.0), true).await;
                    reopen_damaged(sh, env);
                }
                if !ok_of(&t) {
                    r.set("noMove", j::b(true));
                }
                if ok_of(&t) || matches!(reason_of(&t), "stuck" | "unreachable") {
                    continue;
                }
            }
        }
        let Some(st_use) = st_use else {
            let n = {
                let mut c = lk(&core.crew);
                let e = c.no_station.entry(u).or_insert(0);
                *e += 1;
                *e
            };
            if n <= 6 {
                return partial(
                    6000.0,
                    r.json().merged(vec![
                        ("noMove", j::b(true)),
                        ("waiting", j::i(todo.len() as i64)),
                        ("why", j::s("no standing place from where this bot is")),
                        ("diag", super::l4::diag_json(&dg)),
                    ]),
                );
            }
            let c0 = &plan.cells[todo[0]];
            let d = j::merge(
                j::o(vec![
                    (
                        "why",
                        j::s("no standing place within reach of the next cells"),
                    ),
                    ("diag", super::l4::diag_json(&dg)),
                    (
                        "c0",
                        j::o(vec![
                            ("x", j::i(c0.p[0].into())),
                            ("y", j::i(c0.p[1].into())),
                            ("z", j::i(c0.p[2].into())),
                            ("block", j::s(&c0.block)),
                        ]),
                    ),
                    ("from", j::cell(env.feet())),
                    ("cell", cell_json(&plan.cells[ready[0]])),
                    ("stage", j::s("station")),
                    ("tried", j::i(tried.len() as i64)),
                ]),
                r.json(),
            );
            return fail("unreachable", d);
        };
        let s = st_use.s;
        let sk = key_of(s);
        r.add("stations", 1.0);
        core.trace(
            env,
            &format!(
                "{me} u{u} round {round}: station {} {sk} serves {}/{}",
                st_use.kind.name(),
                st_use.serves.len(),
                todo.len()
            ),
        );
        let f = env.feet();
        if f != s {
            // a station deep inside the structure and far above the bot: straight up outside the footprint first, then across
            {
                let b = plan.bx;
                let (x0, x1, z0, z1) = (b[0], b[1], b[2], b[3]);
                let m = 4;
                if s[1] > f[1] + 8
                    && s[0] > x0 + m
                    && s[0] < x1 - m
                    && s[2] > z0 + m
                    && s[2] < z1 - m
                {
                    let mut c = [
                        (x0 - 2, s[2], s[0] - x0),
                        (x1 + 2, s[2], x1 - s[0]),
                        (s[0], z0 - 2, s[2] - z0),
                        (s[0], z1 + 2, z1 - s[2]),
                    ];
                    c.sort_by_key(|e| e.2);
                    let t1 = travel(
                        env,
                        [c[0].0, s[1], c[0].1],
                        1.0,
                        24,
                        3,
                        3000.0,
                        Some(60000.0),
                        false,
                    )
                    .await;
                    core.trace(
                        env,
                        &format!(
                            "{me} exterior leg to {},{},{} for station {sk}: {}",
                            c[0].0,
                            s[1],
                            c[0].1,
                            if ok_of(&t1) { "ok" } else { reason_of(&t1) }
                        ),
                    );
                }
            }
            let mut t = travel(env, s, 0.0, 16, 3, 3000.0, Some(60000.0), false).await;
            if !ok_of(&t) && matches!(reason_of(&t), "stuck" | "unreachable") {
                let n = {
                    let mut c = lk(&core.crew);
                    let e = c.dig_walk.entry(s).or_insert(0);
                    *e += 1;
                    *e
                };
                if n >= 2 {
                    t = travel(env, s, 0.0, 24, 3, 3000.0, Some(60000.0), true).await;
                    reopen_damaged(sh, env);
                    core.trace(
                        env,
                        &format!(
                            "{me} walk to {sk} through the structure: {}",
                            if ok_of(&t) { "ok" } else { reason_of(&t) }
                        ),
                    );
                }
            }
            let g = env.feet();
            if !ok_of(&t) || g != s {
                let tr = reason_of(&t).to_string();
                if !tr.is_empty() && fatal(&tr) {
                    return fail(&tr, r.json());
                }
                r.set("noMove", j::b(true));
                tried.insert(s);
                let td = t.get("detail");
                let why = match td.get("why") {
                    Json::Str(w) if !w.is_empty() => w.clone(),
                    _ if crate::rl::run_env::truthy(td.get("nav")) => "nav".to_string(),
                    _ => String::new(),
                };
                let mut lv = vec![
                    (
                        "reason",
                        j::s(if tr.is_empty() { "unreachable" } else { &tr }),
                    ),
                    (
                        "why",
                        j::s(&format!(
                            "walk to the station {sk} ({}): {why}",
                            st_use.kind.name()
                        )),
                    ),
                    ("station", j::s(&sk)),
                ];
                if !td.get("nav").absent() {
                    lv.push(("nav", td.get("nav").clone()));
                }
                let l = j::o(lv);
                last = Some(l.clone());
                idle += 1;
                if idle >= 5 {
                    let d = j::merge(
                        j::merge(
                            l.clone(),
                            j::o(vec![
                                ("cell", cell_json(&plan.cells[ready[0]])),
                                ("stage", j::s("station")),
                            ]),
                        ),
                        r.json(),
                    );
                    return fail(l.get("reason").str().unwrap_or("unreachable"), d);
                }
                continue;
            }
        }
        let sum = |r: &Obj| r.num("placed") + r.num("skipped") + r.num("fixed") + r.num("poured");
        let before = sum(&r);
        for sv in &st_use.serves {
            let res = match sv.temp {
                Some(tp) => build_with_temp(core, tp, sv.cell, sv.sup, env, &mut r).await,
                None => build_cell(core, sv.cell, sv.sup, env, &mut r, sv.jump).await,
            };
            if ok_of(&res) {
                continue;
            }
            let rr = reason_of(&res).to_string();
            if fatal(&rr) {
                return fail(&rr, j::merge(detail_of(&res), r.json()));
            }
            let mut lv = j::o(vec![("reason", j::s(&rr))]);
            lv = j::merge(lv, detail_of(&res));
            let mut tail = Vec::new();
            if !res.get("stage").absent() {
                tail.push(("stage", res.get("stage").clone()));
            }
            tail.push(("cell", cell_json(&plan.cells[sv.cell])));
            tail.push(("station", j::s(&sk)));
            lv = j::merge(lv, j::o(tail));
            last = Some(lv.clone());
            if rr == "blocked" {
                return partial(
                    3000.0,
                    r.json().merged(vec![
                        ("waiting", j::i(todo.len() as i64)),
                        ("why", res.get("detail").get("why").clone()),
                    ]),
                );
            }
            if rr == "missing_item" {
                break;
            }
            if positional(&rr) {
                tried.insert(s);
                break;
            }
            if r.num("placed") + r.num("poured") + r.num("fixed") > 0.0 {
                return partial(
                    4000.0,
                    r.json().merged(vec![
                        ("waiting", j::i(todo.len() as i64)),
                        (
                            "why",
                            j::s(&format!("a cell failed ({rr}) after others were placed")),
                        ),
                        ("failure", lv.clone()),
                    ]),
                );
            }
            return fail(&rr, j::merge(lv, r.json()));
        }
        if sum(&r) == before {
            idle += 1;
            if idle >= 4 {
                let l = last.clone().unwrap_or_else(|| j::o(vec![]));
                let reason = l.get("reason").str().unwrap_or("stuck").to_string();
                let why = match l.get("why") {
                    Json::Null => j::s("no progress at the station"),
                    v if v.absent() => j::s("no progress at the station"),
                    v => v.clone(),
                };
                let stage = if crate::rl::run_env::truthy(l.get("stage")) {
                    l.get("stage").clone()
                } else {
                    j::s("place")
                };
                let d = j::merge(
                    j::merge(l, j::o(vec![("why", why), ("stage", stage)])),
                    r.json(),
                );
                return fail(&reason, d);
            }
        } else {
            idle = 0;
        }
    }
    let d = j::merge(
        j::merge(
            j::o(vec![("why", j::s("more than 18 rounds in one unit"))]),
            last.unwrap_or_else(|| j::o(vec![])),
        ),
        r.json(),
    );
    fail("timeout", d)
}

trait Merged {
    fn merged(self, kv: Vec<(&str, Json)>) -> Json;
}
impl Merged for Json {
    fn merged(self, kv: Vec<(&str, Json)>) -> Json {
        j::merge(self, j::o(kv))
    }
}

fn fail(reason: &str, detail: Json) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s(reason)),
        ("detail", detail),
    ])
}
fn partial(hold_ms: f64, detail: Json) -> Json {
    j::o(vec![
        ("ok", j::b(true)),
        ("partial", j::b(true)),
        ("holdMs", j::n(hold_ms)),
        ("detail", detail),
    ])
}

/// `buildWithTemp(plan, sv, env, r)`: a temporary block beside the cell first, the cell, then the block mined again (blind, not collected).
async fn build_with_temp(
    core: &Core,
    t: P3,
    ci: usize,
    sup: Option<Dir>,
    env: &mut BotEnv,
    r: &mut Obj,
) -> Json {
    use crate::nav::env::Env;
    let Some(item) = env.temp_item(1) else {
        return bad(
            "missing_item",
            j::o(vec![
                ("item", j::s("cobblestone")),
                ("why", j::s("no block for a temporary support")),
            ]),
            "support",
        );
    };
    let bitem = bare(&item).to_string();
    let n0 = env.name(t).unwrap_or_default();
    let n0 = bare(&n0).to_string();
    if !cells::replaceable(&n0) && n0 == bitem {
        let a = j::o(vec![
            ("x", j::i(t[0].into())),
            ("y", j::i(t[1].into())),
            ("z", j::i(t[2].into())),
            ("collect", j::b(false)),
            ("blind", j::b(true)),
        ]);
        exec(env, "mine", a, 200).await;
    }
    let args = j::o(vec![
        ("x", j::i(t[0].into())),
        ("y", j::i(t[1].into())),
        ("z", j::i(t[2].into())),
        ("item", j::s(&item)),
        ("temp", j::s("scaffold")),
    ]);
    let mut p = exec(env, "place", args.clone(), 220).await;
    if !ok_of(&p)
        && matches!(
            reason_of(&p),
            "unreachable" | "not_visible" | "stuck" | "precondition_failed"
        )
    {
        p = env.command("place", args).await.to_json();
    }
    if !ok_of(&p) {
        return staged(p, "support");
    }
    let res = build_cell(core, ci, sup, env, r, false).await;
    let k = env.kind(t);
    let n1 = env.name(t).unwrap_or_default();
    if k == K::Solid && bare(&n1) == bitem {
        let a = j::o(vec![
            ("x", j::i(t[0].into())),
            ("y", j::i(t[1].into())),
            ("z", j::i(t[2].into())),
            ("collect", j::b(false)),
            ("blind", j::b(true)),
        ]);
        exec(env, "mine", a, 200).await;
    }
    res
}

/// `buildCell(plan, c, sup, env, r, jump)`.
async fn build_cell(
    core: &Core,
    ci: usize,
    sup: Option<Dir>,
    env: &mut BotEnv,
    r: &mut Obj,
    jump: bool,
) -> Json {
    let c = &core.plan.cells[ci];
    if c.waterlog || cells::kind_of_cell(c) == Kind::Fluid {
        return pour_cell(c, env, r).await;
    }
    // a portal forms only in an empty frame: whatever is inside is taken out first
    if c.ignite {
        for &q in &c.body_cells {
            let n = env.name(q).map(|s| bare(&s).to_string());
            let Some(n) = n.filter(|s| !s.is_empty()) else {
                continue;
            };
            if matches!(
                n.as_str(),
                "air" | "cave_air" | "void_air" | "nether_portal"
            ) || (q == c.p && n == "fire")
            {
                continue;
            }
            near_for(core, q, env).await;
            let m = mine_twice(env, q, 300, true).await;
            if !ok_of(&m) && !matches!(n.as_str(), "fire" | "soul_fire") {
                return staged(m, "clear-portal");
            }
        }
    }
    let item = cells::item_for(&c.block);
    let (matches, mis, cur_name, wet_nonsolid) = view(env, |w| {
        let s = w.sid(c.p[0], c.p[1], c.p[2]);
        let m = cells::state_matches(w, s, c);
        let mis = m && cells::use_mismatch(w, s, c).is_some();
        let name = w.name(c.p[0], c.p[1], c.p[2]).to_string();
        let k = w.kind(c.p[0], c.p[1], c.p[2]);
        (m, mis, name, k != K::Solid)
    });
    if matches {
        if !mis {
            r.add("skipped", 1.0);
            return ok_j();
        }
        return fix_use(c, env, r).await;
    }
    if !cur_name.is_empty()
        && !cells::replaceable(&cur_name)
        && !(matches!(cur_name.as_str(), "water" | "lava") && wet_nonsolid)
    {
        // from the station of the cell the block is in reach: a blind dig needs no standing place with a line of sight
        let a = j::o(vec![
            ("x", j::i(c.p[0].into())),
            ("y", j::i(c.p[1].into())),
            ("z", j::i(c.p[2].into())),
            ("blind", j::b(true)),
            ("collect", j::b(false)),
        ]);
        let mut m = exec(env, "mine", a, 400).await;
        if !ok_of(&m) {
            m = exec(env, "mine", mine_args(c.p, false, None), 400).await;
        }
        if !ok_of(&m) {
            return staged(m, "clear");
        }
    }
    if env.have_n(&item) < 1.0 {
        return bad("missing_item", j::o(vec![("item", j::s(&item))]), "stock");
    }
    place_oriented(core, c, &item, sup, env, r, jump).await
}

/// `botIn(env, c)`: another bot's body in the cell.
fn bot_in(core: &Core, env: &BotEnv, c: P3) -> bool {
    others_pos(core, env).iter().any(|o| {
        o[0].floor() as i32 == c[0]
            && o[2].floor() as i32 == c[2]
            && (o[1].floor() as i32 == c[1] || o[1].floor() as i32 + 1 == c[1])
    })
}

fn recipe_json(q: &orient::Recipe) -> Json {
    j::o(vec![
        ("support", j::s(q.support)),
        ("face", j::i(q.face.into())),
        ("hy", j::n(q.ctx.hy)),
        ("yRot", j::n(q.ctx.yrot)),
        ("pitch", j::s(q.ctx.pitch.name())),
    ])
}

/// `placeOriented(c, item, sup, env, r, jump)`.
async fn place_oriented(
    core: &Core,
    c: &Cell,
    item: &str,
    sup: Option<Dir>,
    env: &mut BotEnv,
    r: &mut Obj,
    jump: bool,
) -> Json {
    let mut last_nc = Json::Null;
    let mut last_got = Json::Null;
    {
        let f = env.feet();
        if f[0] == c.p[0]
            && f[2] == c.p[2]
            && (c.p[1] == f[1] || c.p[1] == f[1] + 1)
            && !(jump && c.p[1] == f[1])
        {
            env.step_aside().await;
        }
    }
    let blocked = || {
        bad(
            "blocked",
            j::o(vec![
                ("why", j::s("another bot stands in the cell")),
                ("block", j::s(&c.block)),
            ]),
            "entity",
        )
    };
    if bot_in(core, env, c.p) {
        return blocked();
    }
    let all: Vec<orient::Recipe> = view(env, |w| {
        let bb = bare(&c.block).to_string();
        let solid = std::cell::RefCell::new(w);
        let f = |d: &str| {
            let Some(dd) = Dir::of(d) else { return false };
            let q = at(c.p, dd);
            let mut w = solid.borrow_mut();
            gate::present_at(&mut **w, q) && sturdy(w.name(q[0], q[1], q[2]), dd, &bb)
        };
        orient::recipes(&c.block, &c.props, &f)
    });
    if all.is_empty() {
        return bad(
            "invalid_target",
            j::o(vec![
                ("why", j::s("no placement recipe for this state")),
                ("block", j::s(&c.block)),
                (
                    "props",
                    Json::Obj(c.props.iter().map(|(k, v)| (k.clone(), j::s(v))).collect()),
                ),
            ]),
            "recipe",
        );
    }
    let mut tried: HashSet<usize> = HashSet::new();
    let block_arg = c.block != item;
    let sup_name = sup.map(|d| d.name());
    for _attempt in 0..4 {
        let feet = env.feet();
        let mut usable: Vec<(usize, i32, i32)> = view(env, |w| {
            all.iter()
                .enumerate()
                .filter_map(|(i, x)| {
                    let d = Dir::of(x.support)?;
                    let q = at(c.p, d);
                    if tried.contains(&i)
                        || !gate::present_at(w, q)
                        || reach_to(feet, q) > REACH + 0.3
                    {
                        return None;
                    }
                    let a = i32::from(Some(x.support) != sup_name);
                    let b = i32::from(crate::skills::world::is_interactive(
                        w.name(q[0], q[1], q[2]),
                    ));
                    Some((i, a, b))
                })
                .collect()
        });
        usable.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));
        let Some(&(qi, _, _)) = usable.first() else {
            let present: Vec<Json> = view(env, |w| {
                let mut seen: Vec<String> = Vec::new();
                for x in &all {
                    let Some(d) = Dir::of(x.support) else {
                        continue;
                    };
                    let q = at(c.p, d);
                    let s = format!(
                        "{}:{}:{:.1}",
                        x.support,
                        if gate::present_at(w, q) { "y" } else { "n" },
                        reach_to(feet, q)
                    );
                    if !seen.contains(&s) {
                        seen.push(s);
                    }
                }
                seen.iter().map(|s| j::s(s)).collect()
            });
            let mut sups: Vec<&str> = Vec::new();
            for x in &all {
                if !sups.contains(&x.support) {
                    sups.push(x.support);
                }
            }
            return bad(
                "unreachable",
                j::o(vec![
                    (
                        "why",
                        j::s("no recipe whose support is present and within reach from here"),
                    ),
                    ("block", j::s(&c.block)),
                    ("lastNotConfirmed", last_nc),
                    ("feet", j::cell(feet)),
                    ("present", j::a(present)),
                    ("supports", j::a(sups.iter().map(|s| j::s(s)).collect())),
                ]),
                "reach",
            );
        };
        let q = &all[qi];
        // a cell that water has flowed into: the block goes in over the water
        let wet = {
            let n = env.name(c.p).unwrap_or_default();
            matches!(bare(&n), "water" | "lava")
        };
        let mut a = vec![
            ("x", j::i(c.p[0].into())),
            ("y", j::i(c.p[1].into())),
            ("z", j::i(c.p[2].into())),
            ("item", j::s(item)),
        ];
        if block_arg {
            a.push(("block", j::s(&c.block)));
        }
        if wet {
            a.push(("fluid", j::b(true)));
        }
        a.push(("recipe", recipe_json(q)));
        let args = j::o(a);
        let mut p = exec(env, "place", args.clone(), 220).await;
        // a precondition the station did not foresee: the router's remedy, once
        if !ok_of(&p)
            && matches!(
                reason_of(&p),
                "unreachable" | "not_visible" | "stuck" | "precondition_failed"
            )
        {
            p = env.command("place", args).await.to_json();
        }
        let right_now = |env: &BotEnv| {
            view(env, |w| {
                let s = w.sid(c.p[0], c.p[1], c.p[2]);
                cells::state_matches(w, s, c)
            })
        };
        if !ok_of(&p) && reason_of(&p) == "not_confirmed" {
            // the block may have gone in and the confirmation be late: look again for up to 2 s
            let mut k = 0;
            while k < 8 && !right_now(env) {
                env.sleep_ms(250.0).await;
                k += 1;
            }
            if right_now(env) {
                r.add("late", 1.0);
                p = ok_j();
            }
        }
        if !ok_of(&p) {
            if reason_of(&p) == "not_confirmed" {
                if bot_in(core, env, c.p) {
                    return blocked();
                }
                tried.insert(qi);
                last_nc = p.get("detail").clone();
                continue;
            }
            return staged(p, "place");
        }
        let (present, now_ok, now_mis, got) = view(env, |w| {
            let s = w.sid(c.p[0], c.p[1], c.p[2]);
            let got = s.map(|s| {
                let name = w.name_of(s).to_string();
                (name, s)
            });
            (
                s.is_some(),
                cells::state_matches(w, s, c),
                cells::use_mismatch(w, s, c).is_some(),
                got,
            )
        });
        if present && !now_ok {
            r.add("fixed", 1.0);
            tried.insert(qi);
            let (name, sid) = got.unwrap_or_default();
            let props = view(env, |w| props_json(w, sid));
            last_got = j::o(vec![
                ("name", j::s(&name)),
                ("props", props),
                ("recipe", recipe_json(q)),
            ]);
            let a = j::o(vec![
                ("x", j::i(c.p[0].into())),
                ("y", j::i(c.p[1].into())),
                ("z", j::i(c.p[2].into())),
                ("blind", j::b(true)),
                ("collect", j::b(false)),
            ]);
            let mut m = exec(env, "mine", a, 300).await;
            if !ok_of(&m) {
                m = exec(env, "mine", mine_args(c.p, false, None), 300).await;
            }
            if !ok_of(&m) {
                return staged(m, "redo");
            }
            continue;
        }
        r.add("placed", 1.0);
        if present && now_mis {
            return fix_use(c, env, r).await;
        }
        return ok_j();
    }
    bad(
        "not_confirmed",
        j::o(vec![
            ("why", j::s("no placement recipe gave the wanted state")),
            ("block", j::s(&c.block)),
            (
                "props",
                Json::Obj(c.props.iter().map(|(k, v)| (k.clone(), j::s(v))).collect()),
            ),
            ("tried", j::i(tried.len() as i64)),
            ("lastGot", last_got),
        ]),
        "state",
    )
}

/// The properties of a state as `getProperties()` gives them (as strings).
fn props_json(w: &mut Wv, sid: u32) -> Json {
    let v = w.reg.state_properties(sid).unwrap_or_default();
    Json::Obj(
        v.into_iter()
            .map(|(k, v)| {
                let t = match v {
                    crate::data::PropValue::Bool(true) => "true".to_string(),
                    crate::data::PropValue::Bool(false) => "false".to_string(),
                    crate::data::PropValue::Str(t) => t.to_string(),
                };
                (k.to_string(), j::s(&t))
            })
            .collect(),
    )
}

/// `nearFor(plan, c, env)`: within reach (4.4) of a block to right-click, else the nearest cell with a floor and room within 4 of it.
async fn near_for(core: &Core, c: P3, env: &mut BotEnv) {
    let f = env.feet();
    if reach_to(f, c) <= 4.4 {
        return;
    }
    let plan = &core.plan;
    let best = view(env, |w| {
        let mut v = SView::new(w, &plan.cell_set);
        let mut best: Option<(P3, i32)> = None;
        for dx in -4..=4 {
            for dz in -4..=4 {
                for dy in -4..=2 {
                    let q = [c[0] + dx, c[1] + dy, c[2] + dz];
                    // (JS: `env.others()` once per candidate with a floor)
                    if !v.solid([q[0], q[1] - 1, q[2]])
                        || !body_fits(&mut v, q, &others_pos(core, env))
                        || plan.cell_set.contains(&q)
                        || plan.cell_set.contains(&[q[0], q[1] + 1, q[2]])
                        || reach_to(q, c) > 4.3
                    {
                        continue;
                    }
                    let d = (q[0] - f[0]).abs() + (q[2] - f[2]).abs() + 2 * (q[1] - f[1]).abs();
                    if best.is_none_or(|b| d < b.1) {
                        best = Some((q, d));
                    }
                }
            }
        }
        best
    });
    if let Some((b, _)) = best {
        travel(env, b, 0.0, 16, 3, 3000.0, Some(60000.0), false).await;
    }
}

/// `fixUse(c, env, r)`: right-click until the state is the wanted one (a trapdoor toggles once, a repeater steps its delay).
async fn fix_use(c: &Cell, env: &mut BotEnv, r: &mut Obj) -> Json {
    for k in 0..27 {
        let um = view(env, |w| {
            let s = w.sid(c.p[0], c.p[1], c.p[2]);
            cells::use_mismatch(w, s, c)
        });
        let Some(um) = um else {
            r.add("fixed", 1.0);
            return ok_j();
        };
        if k >= 5 && um.0 != "note" {
            break;
        }
        let a = j::o(vec![
            ("x", j::i(c.p[0].into())),
            ("y", j::i(c.p[1].into())),
            ("z", j::i(c.p[2].into())),
            ("blind", j::b(true)),
        ]);
        let mut act = exec(env, "activate", a, 160).await;
        if !ok_of(&act) {
            act = exec(env, "activate", mine_args(c.p, false, None), 160).await;
        }
        if !ok_of(&act) {
            r.add("useFailed", 1.0);
            return ok_j();
        }
    }
    r.add("useFailed", 1.0);
    ok_j()
}

/// `pourCell(c, env, r)`: a water or lava source, or the water of a waterlogged block.
async fn pour_cell(c: &Cell, env: &mut BotEnv, r: &mut Obj) -> Json {
    let item = if c.waterlog {
        "water_bucket".to_string()
    } else {
        cells::item_for(&c.block)
    };
    let right = |env: &BotEnv| view(env, |w| gate::right(c, w));
    if right(env) {
        r.add("skipped", 1.0);
        return ok_j();
    }
    if c.waterlog {
        let n = env.name(c.p).unwrap_or_default();
        let of = c.of.clone().unwrap_or_default();
        if bare(&n) != bare(&of) {
            return bad(
                "precondition_failed",
                j::o(vec![
                    ("why", j::s("the block to waterlog is not there")),
                    ("block", j::s(&of)),
                ]),
                "pour",
            );
        }
    }
    if env.have_n(&item) < 1.0 {
        return bad("missing_item", j::o(vec![("item", j::s(&item))]), "stock");
    }
    let mut a = vec![
        ("x", j::i(c.p[0].into())),
        ("y", j::i(c.p[1].into())),
        ("z", j::i(c.p[2].into())),
        ("item", j::s(&item)),
    ];
    if c.waterlog {
        a.push(("waterlog", j::b(true)));
    }
    let p = exec(env, "pour", j::o(a), 300).await;
    if !ok_of(&p) {
        return staged(p, "pour");
    }
    let mut k = 0;
    while k < 6 && !right(env) {
        env.sleep_ms(200.0).await;
        k += 1;
    }
    if !right(env) {
        let now = view(env, |w| {
            w.sid(c.p[0], c.p[1], c.p[2]).map(|s| {
                let n = w.name_of(s).to_string();
                format!("{n}{}", props_json(w, s))
            })
        });
        return bad(
            "not_confirmed",
            j::o(vec![
                (
                    "why",
                    j::s("the pour did not make the cell what the blueprint wants"),
                ),
                ("block", j::s(&c.block)),
                ("now", now.map_or(Json::Null, |s| j::s(&s))),
            ]),
            "pour",
        );
    }
    r.add("poured", 1.0);
    ok_j()
}
