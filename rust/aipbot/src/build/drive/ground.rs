//! drive.js's items: `recoverDrops` (a dead crew member's pack), `recoverGround` (the build's items lying on the site), `materials` and
//! `outOfStock` over the crew's state.

use super::bot as B;
use super::hooks::DriveHooks;
use super::pure::{self, get_count, MatRow, StockIn};
use super::{lk, Dx, Tok};
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{GotoOpts, Mover};
use crate::build::task::Kind;
use crate::work::js;
use crate::work::ordmap::Counts;

/// `recoverDrops(job, name, bot, mv, cancel)`: the first pack not done this bot may go for.
pub async fn recover_drops(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) {
    let name = dx.name.clone();
    let now = dx.now();
    let pick = {
        let mut ds = dx.crew.ds();
        let mut pick = None;
        let mut logs = Vec::new();
        for (i, d) in ds.drops.iter_mut().enumerate() {
            if d.done {
                continue;
            }
            if now - d.at > 270000.0 {
                d.done = true;
                logs.push(format!(
                    "drops: the pack of {} at {},{},{} was not picked up in time ({} items)",
                    d.by,
                    d.x,
                    d.y,
                    d.z,
                    js::num_str(d.n)
                ));
                continue;
            }
            if d.claimed.as_ref().is_some_and(|c| *c != name) {
                continue;
            }
            if d.claimed.is_none() && d.by != name && now - d.at < 20000.0 {
                continue;
            }
            d.claimed = Some(name.clone());
            pick = Some(i);
            break;
        }
        drop(ds);
        for l in logs {
            dx.say(&l);
        }
        pick
    };
    let Some(i) = pick else { return };
    let d = dx.crew.ds().drops[i].clone();
    let before = dx.hands.carried();
    let t0 = dx.now();
    let c = (d.x, d.y, d.z);
    dx.say(&format!(
        "drops: {name} goes for the pack of {} at {},{},{} ({} items)",
        d.by,
        c.0,
        c.1,
        c.2,
        js::num_str(d.n)
    ));
    let w = dx.pz_begin("trip: a dead bot's pack");
    {
        let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
            (x - c.0).abs() <= 1 && (z - c.2).abs() <= 1 && (y - c.1).abs() <= 2
        });
        mv.goto(
            [c.0, c.1, c.2],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 30000.0,
                tries: 3,
                ..GotoOpts::default()
            },
        )
        .await;
        let mut k = 0;
        while k < 24 && !dx.is(cancel) && dx.now() - t0 < 180000.0 {
            let lying = {
                let bot = dx.io.bot();
                let p = B::pos(&bot);
                let ctr = [f64::from(c.0) + 0.5, f64::from(c.1), f64::from(c.2) + 0.5];
                let dist =
                    |a: [f64; 3], b: [f64; 3]| js::hypot3(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
                let mut l: Vec<[f64; 3]> = B::item_entities(&bot)
                    .into_iter()
                    .map(|e| e.1)
                    .filter(|q| dist(*q, ctr) < 6.0)
                    .collect();
                l.sort_by(|a, b| crate::build::job::js_cmp(dist(*a, p) - dist(*b, p)));
                l.first().copied()
            };
            let Some(l) = lying else { break };
            let q = [
                l[0].floor() as i32,
                (l[1] + 0.2).floor() as i32,
                l[2].floor() as i32,
            ];
            let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                x == q[0] && z == q[2] && (y - q[1]).abs() <= 1
            });
            mv.goto(
                q,
                GotoOpts {
                    goal: Some(&mut *g),
                    cancel: cancel.c.clone(),
                    max_nodes: 3000.0,
                    tries: 1,
                    ..GotoOpts::default()
                },
            )
            .await;
            dx.sleep(600.0, "server: the pickup").await;
            k += 1;
        }
    }
    dx.pz_end(w);
    let after = dx.hands.carried();
    let mut got = 0.0;
    for (k, n) in &d.items {
        got += (n.min(get_count(&after, k) - get_count(&before, k))).max(0.0);
    }
    {
        let mut ds = dx.crew.ds();
        if let Some(x) = ds.drops.get_mut(i) {
            x.done = true;
        }
    }
    super::stat_bump(&mut dx.crew.job(), "drops", "recovered", got);
    dx.say(&format!(
        "drops: {name} picked up {} of the {} items {} dropped",
        js::num_str(got),
        js::num_str(d.n),
        d.by
    ));
}

/// `recoverGround(job, name, bot, mv, cancel)`: the nearest of the build's stacks lying about, walked onto. True when it went for one.
pub async fn recover_ground(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) -> bool {
    let name = dx.name.clone();
    if !B::has_entity(&dx.io.bot()) || dx.hands.free_slots() < 2.0 {
        return false;
    }
    let now = dx.now();
    let best = {
        let bot = dx.io.bot();
        let p = B::pos(&bot);
        let ents = B::item_entities(&bot);
        let w = lk(&dx.crew.watch);
        let ds = dx.crew.ds();
        let mut best: Option<(String, [f64; 3], f64, String, f64, String)> = None;
        for r in w.recs.values() {
            let Some(item) = &r.item else { continue };
            if r.fate.is_some()
                || !dx.crew.builds_with(item)
                || now - r.at < 15000.0
                || now - r.at > 270000.0
                || ds.ground_tries.get(&r.id).copied().unwrap_or(0.0) >= 3.0
            {
                continue;
            }
            if let Some(c) = ds.ground_claims.get(&r.id) {
                if c.0 != name && now - c.1 < 60000.0 {
                    continue;
                }
            }
            let id: Option<i32> = r.id.parse().ok();
            let pos = ents
                .iter()
                .find(|e| Some(e.0) == id)
                .map(|e| e.1)
                .or_else(|| r.ent.as_ref().map(|e| e.pos));
            let Some(pos) = pos else { continue };
            let d = js::hypot3(pos[0] - p[0], pos[1] - p[1], pos[2] - p[2]);
            if d > 48.0 {
                continue;
            }
            if best.as_ref().is_none_or(|b| d < b.2) {
                let cause = format!(
                    "{}{}",
                    r.cause.cause,
                    r.cause
                        .by
                        .as_ref()
                        .map_or(String::new(), |b| format!(" by {b}"))
                );
                best = Some((r.id.clone(), pos, d, item.clone(), r.count, cause));
            }
        }
        best
    };
    let Some((id, pos, _, item, count, cause)) = best else {
        return false;
    };
    let q = [
        pos[0].floor() as i32,
        (pos[1] + 0.2).floor() as i32,
        pos[2].floor() as i32,
    ];
    let n0 = get_count(&dx.hands.carried(), &item);
    {
        let mut ds = dx.crew.ds();
        ds.ground_claims.set(id.clone(), (name.clone(), now));
        let t = ds.ground_tries.get(&id).copied().unwrap_or(0.0) + 1.0;
        ds.ground_tries.set(id.clone(), t);
    }
    super::stat_bump(&mut dx.crew.job(), "ground", "tried", 1.0);
    let fate = |dx: &Dx| {
        lk(&dx.crew.watch)
            .recs
            .get(&id)
            .and_then(|r| r.fate.map(|f| (f, r.fate_by.clone())))
    };
    let w = dx.pz_begin("trip: items on the ground");
    {
        let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
            x == q[0] && z == q[2] && (y - q[1]).abs() <= 1
        });
        mv.goto(
            q,
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 8000.0,
                tries: 1,
                ..GotoOpts::default()
            },
        )
        .await;
        let mut i = 0;
        while i < 8 && fate(dx).is_none() {
            dx.sleep(150.0, "server: the pickup").await;
            i += 1;
        }
    }
    dx.pz_end(w);
    let got = get_count(&dx.hands.carried(), &item) - n0;
    if got > 0.0 {
        super::stat_bump(&mut dx.crew.job(), "ground", "picked", got);
    }
    let n = {
        let mut ds = dx.crew.ds();
        ds.ground_log += 1.0;
        ds.ground_log
    };
    if n <= 60.0 {
        let f = fate(dx);
        dx.say(&format!(
            "{name}: {} {item} lying at {},{},{} ({cause}): {}",
            js::num_str(count),
            q[0],
            q[1],
            q[2],
            if got > 0.0 {
                format!("picked up {}", js::num_str(got))
            } else if let Some((_, by)) = f {
                format!("taken by {}", by.unwrap_or_else(|| "?".into()))
            } else {
                "not reached".into()
            }
        ));
    }
    true
}

/// The crew's stock as `materials` / `outOfStock` read it, given to `f`.
fn with_stock<T>(dx: &Dx, f: impl FnOnce(&StockIn<'_>) -> T) -> T {
    let job = dx.crew.job();
    let mut left_items: Vec<String> = Vec::new();
    for t in job.tasks.values() {
        let tk = t.get();
        if tk.kind != Kind::Place {
            continue;
        }
        if let Some(it) = job.item_of(&tk) {
            left_items.push(it);
        }
    }
    for (t, _) in job.parked_tk.values() {
        let tk = t.get();
        if tk.kind != Kind::Place {
            continue;
        }
        if let Some(it) = job.item_of(&tk) {
            left_items.push(it);
        }
    }
    let ds = dx.crew.ds();
    let packs: Vec<Counts> = ds.packs.values().cloned().collect();
    let site_holds: Vec<Option<Counts>> = ds.sites.iter().map(|s| s.holds_all.clone()).collect();
    let depot_holds: Vec<Counts> = lk(&dx.crew.depot)
        .iter()
        .filter_map(|b| lk(b).holds.clone())
        .collect();
    let (ground, gone, summary) = {
        let w = lk(&dx.crew.watch);
        let s: Vec<(String, Counts)> = w
            .summary(None)
            .into_iter()
            .map(|(k, v)| (k, v.stats.spawned))
            .collect();
        (w.ground(), w.despawned(), s)
    };
    let i = StockIn {
        sup: job.supply.as_ref().map(|s| &s.totals),
        left_items: &left_items,
        packs: &packs,
        site_holds: &site_holds,
        depot_holds: &depot_holds,
        ground: &ground,
        gone: &gone,
        summary: &summary,
        items: &job.t.items,
        lost: &job.lost,
    };
    f(&i)
}

/// What the stock index holds now: every item in some chest or depot box (None: no chest, or one not read yet). An item of the build
/// that is not in it is out of stock ([`pure::stocked`]); the claim, the trips and the quarry ask this, never a timer.
pub fn stocked(dx: &Dx) -> Option<std::collections::HashSet<String>> {
    let sites: Vec<Option<Counts>> = dx
        .crew
        .ds()
        .sites
        .iter()
        .map(|s| s.holds_all.clone())
        .collect();
    let depot: Vec<Counts> = lk(&dx.crew.depot)
        .iter()
        .filter_map(|b| lk(b).holds.clone())
        .collect();
    pure::stocked(&sites, &depot)
}

/// `materials(job)`
pub fn materials(dx: &Dx) -> Vec<MatRow> {
    with_stock(dx, pure::materials)
}
/// `outOfStock(job)`
pub fn out_of_stock(dx: &Dx) -> Vec<String> {
    with_stock(dx, pure::out_of_stock)
}
