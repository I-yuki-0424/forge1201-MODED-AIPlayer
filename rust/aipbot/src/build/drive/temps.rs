//! drive.js's temporary blocks: `release` (a step's end), `leaving`, `backOntoTall`, `unscaffold`, `toTerrain`, `fixture`,
//! `adoptWorkTemps`.

use super::bot as B;
use super::hooks::{Bw, DriveHooks};
use super::pure;
use super::work::{click, under_crew};
use super::{stat_add, time_add, Dx, Tok, RUBBLE};
use crate::build::facts::{box_dist, eye_of};
use crate::build::ledger::{Cell, Entry, State};
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{bot_world, DigTool, GotoOpts, Mover, LEAN_DEPTH};
use crate::build::place;
use crate::build::state::{self as S, St};
use crate::build::task::{Kind, Task};
use crate::work::js;

/// `P.clickable(P.botWorld(bot), c, me)` now.
fn clickable_now(dx: &Dx, c: Cell, me: Cell) -> bool {
    let bot = dx.io.bot();
    let w = place::BotWorld::new(Bw(bot_world(&bot)), &bot.kit.reg);
    place::clickable(&w, [c.0, c.1, c.2], [me.0, me.1, me.2], place::REACH, None).is_some()
}
fn holds_fluid_now(dx: &Dx, c: Cell) -> bool {
    let bot = dx.io.bot();
    let mut l = B::BotLook::new(&bot);
    pure::holds_fluid(&mut l, c.0, c.1, c.2)
}
fn crew_route(dx: &Dx, c: Cell) -> bool {
    super::work::crew_or_route(dx, c)
}
/// `h = seen(bot, c); if (h) L.check(c, h.name)`
fn check_seen(dx: &Dx, c: Cell) {
    let h = B::seen(&dx.io.bot(), c);
    if let Some(h) = h {
        dx.crew.job().f.ledger.check(c, &h.name);
    }
}
fn entry(dx: &Dx, c: Cell) -> Option<Entry> {
    dx.crew.job().f.ledger.get(c).cloned()
}
fn ledger_fail(dx: &Dx, c: Cell, why: &str) {
    dx.crew.job().f.ledger.fail(c, why);
}
fn reach(dx: &Dx) -> f64 {
    dx.crew.job().o.reach
}
fn eye(dx: &Dx) -> [f64; 3] {
    eye_of(B::pos(&dx.io.bot()), false)
}

/// `ownLife(e)`: seals, fills, scaffolds and fixtures live by their own task, not by the step.
/// A step's temporary blocks stay for the next one when its stance is this near (columns) and level (layers), up to this many.
const KEEP_NEAR: i32 = 6;
const KEEP_DY: i32 = 3;
const KEEP_MAX: usize = 240;
/// At height (feet this many layers over the box's floor) a next stance also at height keeps the access up to this many columns away:
/// a bot that stays up works along the structure from its pillar and bridges; they go when it goes down.
const KEEP_HIGH: i32 = 8;
const KEEP_FAR: i32 = 16;
/// (TASK-097 M4) The AREA of a bot's work: its access (pillars, bridges) stays while the next stance is within this many columns of
/// where it stands, whatever the height, and while nothing is claimable ("other") or it goes to supply. It goes (the old release: back
/// onto the column, dug down, dug from reach) only when the bot leaves the area, and at wrap-up (the sweep). `BUILD_KEEP=0`: the old windows.
const AREA_FLAT: i32 = 24;
/// (M4) The time the sweep of a bot leaving its area keeps to (ms).
const AREA_SWEEP_MS: f64 = 15000.0;

/// `BUILD_KEEP` (default on): M4's rule of the area. Read once.
pub fn keep_area() -> bool {
    crate::build::mover::moves::keep_bits() & 4 != 0
}

/// (M4) Does this step's end keep the bot's access? The next stance (a claim's station) within [`AREA_FLAT`] columns at any height,
/// or a step that has no claim to walk to ("other": waits) or that is a supply trip: the bot comes back to the same access.
fn keeps_area(label: &str, next: Option<Cell>, f0: Cell) -> bool {
    static FLAT: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    let flat = *FLAT.get_or_init(|| {
        std::env::var("BUILD_AREA")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(AREA_FLAT)
    });
    match next {
        Some(n) => (n.0 - f0.0).abs().max((n.2 - f0.2).abs()) <= flat,
        None => matches!(label, "other" | "trip" | "supply" | "supply read"),
    }
}

fn own_life(e: &Entry) -> bool {
    matches!(&*e.how, "seal" | "fill" | "scaffold" | "fixture")
}

/// `release(job, name, bot, mv, cancel, next, label)`: the bot's step is over; its own temporary blocks go first. Returns the blocks dug.
pub async fn release(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    cancel: &Tok,
    next: Option<Cell>,
    label: &str,
) -> usize {
    let name = dx.name.clone();
    // (TASK-097 M4) the bot leaves its area for a claim: its access (kept, released to the crew) goes in one sweep, then the old release
    if keep_area() && label == "claim" && !keeps_area(label, next, B::feet(&dx.io.bot())) {
        let n = sweep(dx, mv, cancel, AREA_SWEEP_MS, true).await;
        stat_add(&mut dx.crew.job(), "areaSweep", n as f64);
    }
    {
        let mut job = dx.crew.job();
        if !job
            .f
            .ledger
            .of(&name)
            .iter()
            .any(|e| e.released.is_none() && e.orphan.is_none())
        {
            job.f.ledger.begin(&name, label);
            return 0;
        }
    }
    let f0 = B::feet(&dx.io.bot());
    // Work at height: the next stance is near and level with this one: the access (pillar, bridges) stays for it.
    // It goes when a step leads away (or down), at a supply trip and at the end, as before.
    let floor = dx.crew.job().t.bx[1];
    let high = |y: i32| y - floor >= KEEP_HIGH;
    let area = keep_area() && keeps_area(label, next, f0);
    // (TASK-090) at height, a step with nothing claimable next ("other": waits, cooling) keeps the access as if the next stance were here:
    // the next claim is usually beside it, and a released 13-high pillar was rebuilt one cell over (c5, Bd0b at 37,-22,12)
    let next = next.or_else(|| (label == "other" && high(f0.1)).then_some(f0));
    if area
        || next.is_some_and(|n| {
            let flat = (n.0 - f0.0).abs().max((n.2 - f0.2).abs());
            (flat <= KEEP_NEAR && (n.1 - f0.1).abs() <= KEEP_DY)
                || (flat <= KEEP_FAR && high(f0.1) && high(n.1))
        })
    {
        let mut job = dx.crew.job();
        let n = job
            .f
            .ledger
            .of(&name)
            .iter()
            .filter(|e| e.released.is_none() && e.orphan.is_none())
            .count();
        if n <= KEEP_MAX {
            let why = format!("{label} begins (kept: the next stance is near)");
            if area {
                stat_add(&mut job, "keptArea", 1.0);
            }
            job.f.ledger.release(&name, Some(&|_: &Entry| true), &why);
            job.f.ledger.begin(&name, label);
            stat_add(&mut job, "keptAccess", 1.0);
            return 0;
        }
    }
    let on_own = entry(dx, (f0.0, f0.1 - 1, f0.2)).is_some_and(|e| *e.by == *name);
    let mut same_col = next.is_some_and(|n| n.0 == f0.0 && n.2 == f0.2) && on_own;
    if same_col && mv.onto_column(&mut |_, _| true).await {
        same_col = false;
        stat_add(&mut dx.crew.job(), "ontoColumnRelease", 1.0);
    }
    let tr = dx.now();
    let mut wb: Option<usize> = None;
    let mut up: Option<usize> = None;
    if !same_col {
        wb = Some(mv.walk_back(&cancel.c).await);
        let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
        up = Some(mv.unpillar(None, &mut never, &cancel.c, false).await);
    }
    if !same_col && wb == Some(0) && up == Some(0) && !dx.is(cancel) {
        if let Some(r) = back_onto_tall(dx, mv, cancel).await {
            up = Some(r);
        }
    }
    let me = B::feet(&dx.io.bot());
    let eye = eye(dx);
    let column = |e: &Entry| same_col && e.c.0 == me.0 && e.c.2 == me.2 && e.c.1 < me.1;
    let mut n = 0;
    let cells: Vec<Cell> = {
        let job = dx.crew.job();
        let mut l: Vec<(Cell, i32)> = job
            .f
            .ledger
            .of(&name)
            .iter()
            .map(|e| (e.c, e.c.1))
            .collect();
        l.sort_by(|a, b| b.1.cmp(&a.1));
        l.into_iter().map(|x| x.0).collect()
    };
    let rch = reach(dx);
    for c in cells {
        if dx.is(cancel) {
            break;
        }
        let Some(e) = entry(dx, c) else {
            continue;
        };
        if e.released.is_some() || e.orphan.is_some() || own_life(&e) || column(&e) {
            continue;
        }
        check_seen(dx, c);
        let e = match entry(dx, c) {
            Some(e) if e.state != State::Pending => e,
            _ => continue,
        };
        if e.c.0 == me.0 && e.c.2 == me.2 && e.c.1 == me.1 - 1 {
            ledger_fail(dx, c, "under its placer (no way down)");
            continue;
        }
        if &*e.how == "pillar" {
            let mut b0 = e.c.1;
            {
                let job = dx.crew.job();
                while job
                    .f
                    .ledger
                    .get((e.c.0, b0 - 1, e.c.2))
                    .is_some_and(|q| *q.by == *name)
                {
                    b0 -= 1;
                }
            }
            if b0 < me.1 - 1 - 4 {
                ledger_fail(dx, c, "a tall column: from its top");
                continue;
            }
        }
        if box_dist(eye, c) > rch {
            continue;
        }
        if crew_route(dx, c) {
            ledger_fail(dx, c, "a crew member on it");
            continue;
        }
        if holds_fluid_now(dx, c) {
            ledger_fail(dx, c, "holds a fluid back");
            continue;
        }
        if !clickable_now(dx, c, me) {
            ledger_fail(dx, c, "no face in sight");
            continue;
        }
        if mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
            let mut job = dx.crew.job();
            job.drop_temp(c);
            job.inc("untemp");
            n += 1;
        } else {
            ledger_fail(dx, c, &format!("the dig failed ({})", mv.dig_why));
        }
    }
    let why = format!("{label} begins");
    let left = {
        let mut job = dx.crew.job();
        let stay = |e: &Entry| own_life(e) || column(e);
        job.f.ledger.release(&name, Some(&stay), &why)
    };
    {
        let now = dx.now();
        // (insertion order: the first entry of a column keys it)
        let mut cols: Vec<((i32, i32), i32, usize, String, f64)> = Vec::new();
        for e in &left {
            if &*e.how != "pillar" {
                continue;
            }
            let ck = (e.c.0, e.c.2);
            match cols.iter_mut().find(|q| q.0 == ck) {
                Some(c0) if e.c.1 > c0.1 => {
                    let n0 = c0.2;
                    *c0 = (
                        ck,
                        e.c.1,
                        n0 + 1,
                        e.step.to_string(),
                        aipcore::jsmath::round((now - e.at) / 1000.0),
                    );
                }
                Some(c0) => c0.2 += 1,
                None => cols.push((
                    ck,
                    e.c.1,
                    1,
                    e.step.to_string(),
                    aipcore::jsmath::round((now - e.at) / 1000.0),
                )),
            }
        }
        let wk = if wb.is_none() && up.is_none() {
            "the next stance on the column it stands on: this one beside it left".to_string()
        } else {
            mv.unpillar_why.clone().unwrap_or_else(|| {
                if wb.unwrap_or(0) > 0 {
                    "walked back, not all dug".into()
                } else {
                    "not beside or on it".into()
                }
            })
        };
        for c in &cols {
            if c.2 >= 2 {
                super::stat_bump(&mut dx.crew.job(), "columnsLeft", &wk, c.2 as f64);
            }
        }
        for c in &cols {
            if c.2 < 2 {
                continue;
            }
            let k = {
                let mut ds = dx.crew.ds();
                ds.left_log += 1.0;
                ds.left_log
            };
            if k > 120.0 {
                continue;
            }
            let tr4: Vec<String> = mv.trace.iter().rev().take(4).rev().cloned().collect();
            let opt = |v: Option<usize>| v.map_or("null".to_string(), |x| x.to_string());
            dx.say(&format!(
                "[temps] {name} leaves a column of {} at {},{} (top {}, placed in step {} {} s ago) as {label} begins, standing at {},{},{}; walkBack {}{} unpillar {}{}; last moves {}",
                c.2,
                c.0 .0,
                c.0 .1,
                c.1,
                c.3,
                js::num_str(c.4),
                me.0,
                me.1,
                me.2,
                opt(wb),
                mv.walk_back_why.as_ref().map_or(String::new(), |w| format!(" ({w})")),
                opt(up),
                mv.unpillar_why.as_ref().map_or(String::new(), |w| format!(" ({w})")),
                tr4.join(" | ")
            ));
        }
    }
    let t2 = dx.now();
    let mut job = dx.crew.job();
    if !left.is_empty() {
        let now = job.ms();
        job.offer_temps(now, true);
    }
    job.f.ledger.begin(&name, label);
    // its own key: walking to remove temporary blocks, apart from walking to work (TASK-092: where bot time goes)
    time_add(&mut job, "untemp", t2 - tr);
    n
}

/// `leaving(job, name, bot, mv)`: a bot leaves the crew alive: its own blocks go as at a step's end. None: it does not apply.
pub async fn leaving(dx: &Dx, mv: &mut Mover<DriveHooks>) -> Option<usize> {
    let name = dx.name.clone();
    let mine = {
        let bot = dx.io.bot();
        let job = dx.crew.job();
        if !B::has_entity(&bot)
            || B::ended(&bot)
            || !(B::health(&bot) > 0.0)
            || job.f.ledger.size() == 0
        {
            return None;
        }
        job.f.ledger.of(&name).iter().any(|e| e.orphan.is_none())
    };
    // (TASK-092, A2) none of its own: it still sweeps the crew's blocks near it (released, orphaned) on its way out
    if !mine {
        let never = Tok::of(&Default::default());
        let cancel = dx.within(&never, super::LEAVE_MS);
        let n = sweep(dx, mv, &cancel, super::LEAVE_MS, true).await;
        stat_add(&mut dx.crew.job(), "leaveRelease", n as f64);
        return Some(n);
    }
    let never = Tok::of(&Default::default());
    let cancel = dx.within(&never, super::LEAVE_MS);
    let mut n = release(dx, mv, &cancel, None, "leave").await;
    let f = B::feet(&dx.io.bot());
    let under = entry(dx, (f.0, f.1 - 1, f.2));
    if under.is_some_and(|u| *u.by == *name) && !dx.is(&cancel) {
        let cells: std::collections::HashSet<Cell> =
            dx.crew.job().f.ledger.map.keys().copied().collect();
        let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
            !cells.contains(&(x, y - 1, z))
                && js::hypot2(f64::from(x - f.0), f64::from(z - f.2)) <= 6.0
        });
        let r = mv
            .goto(
                [f.0, f.1, f.2],
                GotoOpts {
                    goal: Some(&mut *g),
                    cancel: cancel.c.clone(),
                    max_nodes: 2000.0,
                    tries: 1,
                    ..GotoOpts::default()
                },
            )
            .await;
        if r.ok {
            let me = B::feet(&dx.io.bot());
            let eye = eye(dx);
            let cells: Vec<Cell> = {
                let job = dx.crew.job();
                let mut l: Vec<(Cell, i32)> = job
                    .f
                    .ledger
                    .of(&name)
                    .iter()
                    .filter(|q| {
                        q.orphan.is_none()
                            && q.state != State::Pending
                            && &*q.how != "seal"
                            && &*q.how != "fill"
                    })
                    .map(|e| (e.c, e.c.1))
                    .collect();
                l.sort_by(|a, b| b.1.cmp(&a.1));
                l.into_iter().map(|x| x.0).collect()
            };
            let rch = reach(dx);
            for c in cells {
                if dx.is(&cancel) {
                    break;
                }
                if box_dist(eye, c) > rch
                    || (c.0 == me.0 && c.2 == me.2 && c.1 == me.1 - 1)
                    || under_crew(dx, c)
                    || holds_fluid_now(dx, c)
                    || !clickable_now(dx, c, me)
                {
                    continue;
                }
                if mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
                    let mut job = dx.crew.job();
                    job.drop_temp(c);
                    job.inc("untemp");
                    n += 1;
                } else {
                    ledger_fail(dx, c, &format!("the dig failed ({})", mv.dig_why));
                }
            }
        }
    }
    // (TASK-092, A2) then what is left of its own and the crew's blocks near it, walked to
    if !dx.is(&cancel) {
        n += sweep(dx, mv, &cancel, super::LEAVE_MS, true).await;
    }
    stat_add(&mut dx.crew.job(), "leaveRelease", n as f64);
    Some(n)
}

/// `backOntoTall(job, name, bot, mv, cancel)`: back onto the top of a column of its own taller than the landing takes back, and down it.
/// None when there is no such column.
pub async fn back_onto_tall(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) -> Option<usize> {
    let name = dx.name.clone();
    let f = B::feet(&dx.io.bot());
    let best = {
        let job = dx.crew.job();
        let l = &job.f.ledger;
        let mut tops: Vec<((i32, i32), Cell)> = Vec::new();
        for e in l.of(&name) {
            if &*e.how != "pillar"
                || e.released.is_some()
                || e.orphan.is_some()
                || e.state == State::Pending
            {
                continue;
            }
            let ck = (e.c.0, e.c.2);
            match tops.iter_mut().find(|t| t.0 == ck) {
                Some(t) if e.c.1 > t.1 .1 => t.1 = e.c,
                Some(_) => {}
                None => tops.push((ck, e.c)),
            }
        }
        let mut best: Option<(Cell, i32, i32)> = None;
        for (_, t) in tops {
            let d = (t.0 - f.0).abs() + (t.2 - f.2).abs();
            if d == 0 || d > 3 || (t.1 + 1 - f.1).abs() > 1 {
                continue;
            }
            let mut h = 0;
            while h < 64 && l.get((t.0, t.1 - h, t.2)).is_some_and(|q| *q.by == *name) {
                h += 1;
            }
            if f64::from(h) > LEAN_DEPTH && best.is_none_or(|b| d < b.1) {
                best = Some((t, d, h));
            }
        }
        best
    };
    let (t, _, h) = best?;
    let to = [t.0, t.1 + 1, t.2];
    let r = mv
        .goto(
            to,
            GotoOpts {
                cancel: cancel.c.clone(),
                tries: 2,
                max_nodes: 3000.0,
                budget_ms: 1000.0,
                ..GotoOpts::default()
            },
        )
        .await;
    super::stat_bump(&mut dx.crew.job(), "tallBack", "tried", 1.0);
    let at = B::feet(&dx.io.bot());
    if !r.ok || at.0 != to[0] || at.2 != to[2] {
        dx.say(&format!(
            "[temps] {name} could not get back onto its column of {h} at {},{} (top {}) from {},{},{}: {}",
            t.0,
            t.2,
            t.1,
            f.0,
            f.1,
            f.2,
            r.why.clone().filter(|w| !w.is_empty()).unwrap_or_else(|| "not there".into())
        ));
        return Some(0);
    }
    super::stat_bump(&mut dx.crew.job(), "tallBack", "on", 1.0);
    let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
    Some(mv.unpillar(None, &mut never, &cancel.c, false).await)
}

/// `unscaffold(job, bot, mv)`: scaffolds whose block stands (or was parked) dug from here when their face is in sight.
pub async fn unscaffold(dx: &Dx, mv: &mut Mover<DriveHooks>) -> usize {
    let me = B::feet(&dx.io.bot());
    let eye = eye(dx);
    let rch = reach(dx);
    let mut n = 0;
    let list: Vec<Cell> = dx
        .crew
        .job()
        .f
        .ledger
        .list(|q| &*q.how == "scaffold" && q.released.is_some())
        .iter()
        .map(|e| e.c)
        .collect();
    for c in list {
        check_seen(dx, c);
        let Some(e) = entry(dx, c) else { continue };
        if e.state == State::Pending || box_dist(eye, c) > rch {
            continue;
        }
        if me.0 == c.0 && me.2 == c.2 && me.1 == c.1 + 1 {
            continue;
        }
        if crew_route(dx, c) {
            ledger_fail(dx, c, "scaffold: a crew member on it");
            continue;
        }
        if holds_fluid_now(dx, c) {
            ledger_fail(dx, c, "holds a fluid back");
            continue;
        }
        if !clickable_now(dx, c, me) {
            continue;
        }
        if mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
            let mut job = dx.crew.job();
            job.drop_temp(c);
            let k = e.k();
            job.scaffolds.remove(&k);
            if let Some(t) = job.task(&k) {
                let (after, kind) = {
                    let g = t.get();
                    (g.after, g.kind)
                };
                if let Some(a) = after {
                    job.set_kind(&t, a);
                    t.get().after = None;
                } else if matches!(kind, Kind::Clear | Kind::Untemp) {
                    job.del_task(&k);
                }
            }
            job.inc("untemp");
            n += 1;
        } else {
            ledger_fail(dx, c, &format!("scaffold: dig failed ({})", mv.dig_why));
        }
    }
    n
}

/// `toTerrain(job, name, bot, mv, tk)`: a temporary block that holds a fluid back at the end becomes the box's own rubble.
pub async fn to_terrain(dx: &Dx, mv: &mut Mover<DriveHooks>, tk: &Task) -> (bool, Option<String>) {
    let only = dx.crew.temp_only.clone();
    let item = {
        let bot = dx.io.bot();
        RUBBLE
            .iter()
            .find(|n| {
                !only.iter().any(|o| o == *n) && !dx.crew.builds_with(n) && B::carries(&bot, n)
            })
            .map(|s| s.to_string())
    };
    let Some(item) = item else {
        return (false, Some("to terrain: no rubble in the pack".into()));
    };
    let c = (tk.x, tk.y, tk.z);
    let h = B::seen(&dx.io.bot(), c);
    let converted = |dx: &Dx| {
        let mut job = dx.crew.job();
        job.drop_temp(c);
        stat_add(&mut job, "converted", 1.0);
        drop(job);
        dx.crew.ds().ledger_converted += 1.0;
    };
    match &h {
        None => {
            dx.crew.job().drop_temp(c);
            return (true, None);
        }
        Some(h) if S::is_air(&h.name) => {
            dx.crew.job().drop_temp(c);
            return (true, None);
        }
        _ => {}
    }
    if under_crew(dx, c) {
        return (false, Some("skipped".into()));
    }
    if h.as_ref().is_some_and(|h| h.name == item) {
        converted(dx);
        return (true, None);
    }
    let me = B::feet(&dx.io.bot());
    let want = St::new(&item, Vec::new());
    let way0 = |dx: &Dx| {
        let bot = dx.io.bot();
        let mut over = std::collections::HashMap::new();
        over.insert(c, Some(place::air()));
        let w = place::BotWorld::with_over(Bw(bot_world(&bot)), &bot.kit.reg, over);
        place::ways(
            &w,
            [c.0, c.1, c.2],
            &want,
            &item,
            &[place::Station::at([me.0, me.1, me.2])],
            &place::WaysOpts::default(),
        )
        .into_iter()
        .next()
    };
    if way0(dx).is_none() {
        return (
            false,
            Some("to terrain: no face to put the rubble against".into()),
        );
    }
    if !mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
        return (false, Some("to terrain: the dig failed".into()));
    }
    let way = {
        let bot = dx.io.bot();
        let w = place::BotWorld::new(Bw(bot_world(&bot)), &bot.kit.reg);
        place::ways(
            &w,
            [c.0, c.1, c.2],
            &want,
            &item,
            &[place::Station::at([me.0, me.1, me.2])],
            &place::WaysOpts::default(),
        )
        .into_iter()
        .next()
    }
    .or_else(|| way0(dx));
    if !mv.hold(&item).await {
        return (false, Some("to terrain: could not hold the rubble".into()));
    }
    if let Some(w) = &way {
        click(mv, w).await;
    }
    for _ in 0..10 {
        if B::seen(&dx.io.bot(), c).is_some_and(|q| q.name == item) {
            break;
        }
        dx.sleep(50.0, "other: drive sleep").await;
    }
    let q = B::seen(&dx.io.bot(), c);
    if !q.as_ref().is_some_and(|q| q.name == item) {
        return (
            false,
            Some(format!(
                "to terrain: the rubble did not go in ({})",
                q.map_or("?".into(), |q| q.name)
            )),
        );
    }
    converted(dx);
    (true, None)
}

/// `fixture(job, name, c, item)`: the crew's spawn bed or respawn anchor, a temporary block whose step is the whole build.
pub fn fixture(dx: &Dx, c: Cell, item: &str) {
    let mut job = dx.crew.job();
    job.add_temp(c, "fixture", &dx.name, Some(item));
    job.f.ledger.observe(c, item);
}

/// `adoptWorkTemps(job, name, bot, box)`: the work layer's blocks of this bot around the pit's box become released entries of the build's
/// ledger. `reg`: (cell, kind) of the work layer's list for this bot in its dimension within the margin; `remove` takes one out of it.
pub fn adopt_work_temps(dx: &Dx, reg: Vec<(Cell, String)>, remove: &mut dyn FnMut(Cell)) -> usize {
    let mut n = 0;
    for (c, kind) in reg {
        let h = B::seen(&dx.io.bot(), c);
        remove(c);
        let Some(h) = h else { continue };
        if S::is_air(&h.name) || pure::fluid(Some(&h)) {
            continue;
        }
        let mut job = dx.crew.job();
        let how = if kind == "bridge" { "bridge" } else { "pillar" };
        job.f.ledger.intend(c, &h.name, how, &dx.name);
        job.f.ledger.observe(c, &h.name);
        let now = job.f.ledger.now();
        let mut rel = false;
        if let Some(e) = job.f.ledger.map.get_mut(&c) {
            if e.released.is_none() {
                e.released = Some(crate::build::ledger::Mark {
                    at: now,
                    why: "left by the pit".into(),
                });
                rel = true;
            }
        }
        if rel {
            job.f.ledger.n.released += 1.0;
        }
        n += 1;
    }
    if n > 0 {
        dx.say(&format!(
            "{}: {n} blocks of the pit's movement still standing are the build's to take away now",
            dx.name
        ));
        let mut job = dx.crew.job();
        let now = job.ms();
        job.offer_temps(now, true);
    }
    n
}

/// (TASK-092, A2) How far a sweep looks for the crew's temporary blocks (columns and height apart, blocks).
const SWEEP_FAR: i32 = 24;
/// (A2) And how far up or down: a scaffold released high up while the crew works below is still the sweep's (the crew climbs to it).
const SWEEP_FAR_Y: i32 = 64;
/// (A2) Gotos one sweep tries before it gives up (each one a target out of reach).
const SWEEP_GOTOS: usize = 12;
/// (A2) The time a sweep keeps to take down the column it stands on after its own time is out (ms).
const SWEEP_LAST_MS: f64 = 8000.0;

/// (TASK-092, A2) May the sweep of `me` take `e` away: a placed block nothing keeps that is not a fill, its own (when `own`: the bot is
/// wrapping up or leaving) or the crew's (released, or orphaned by a bot that left: the bot that placed it is no longer there to take it),
/// and not a cell of the blueprint that a place task turns into its own block.
pub fn sweepable(job: &crate::build::job::BuildJob, e: &Entry, me: &str, own: bool) -> bool {
    if e.state != State::Placed {
        return false;
    }
    if own && *e.by == *me && e.released.is_none() && e.orphan.is_none() {
        let mut q = e.clone();
        q.released = Some(crate::build::ledger::Mark {
            at: 0.0,
            why: std::sync::Arc::from("sweep"),
        });
        return job.offerable(&q);
    }
    job.offerable(e)
}

/// (TASK-092, A2) The crew's temporary blocks near this bot go: the column under it first (whoever placed it: the bot stands on it, so
/// nobody else can take it: "under its placer"), then the nearest block `sweepable` takes, walked to when it is out of reach. Called by a
/// bot that has nothing to claim while the build wraps up (or in its end game), and by a bot leaving the crew alive: before A2 a block
/// released by its step and not yet dug, or orphaned by a bot that left, stayed when the whole crew left at the end. The blocks dug.
pub async fn sweep(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    cancel: &Tok,
    max_ms: f64,
    own: bool,
) -> usize {
    let name = dx.name.clone();
    let t0 = dx.now();
    let mut n = 0usize;
    let mut tried: Vec<Cell> = Vec::new();
    let mut gotos = 0usize;
    if own {
        adopt_strays(dx);
    }
    while !dx.is(cancel) && dx.now() - t0 < max_ms {
        let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
        n += mv.unpillar(None, &mut never, &cancel.c, true).await;
        let me = B::feet(&dx.io.bot());
        let pick = {
            let job = dx.crew.job();
            let mut l: Vec<(i64, Cell)> = job
                .f
                .ledger
                .map
                .values()
                .filter(|e| !tried.contains(&e.c) && sweepable(&job, e, &name, own))
                .filter_map(|e| sweep_rank(me, e.c).map(|d| (d, e.c)))
                .collect();
            l.sort();
            l.into_iter().map(|x| x.1).collect::<Vec<Cell>>()
        };
        let taken: Vec<Cell> = {
            let ds = dx.crew.ds();
            ds.sweeping
                .iter()
                .filter(|(k, _)| **k != name)
                .map(|(_, c)| *c)
                .collect()
        };
        let Some(c) = pick
            .into_iter()
            .find(|&c| !taken.contains(&c) && !under_crew(dx, c))
        else {
            break;
        };
        dx.crew.ds().sweeping.set(name.clone(), c);
        tried.push(c);
        check_seen(dx, c);
        if entry(dx, c).is_none_or(|e| e.state != State::Placed) {
            continue;
        }
        if holds_fluid_now(dx, c) {
            ledger_fail(dx, c, "sweep: holds a fluid back");
            continue;
        }
        let rch = reach(dx);
        let ok_from = |dx: &Dx| {
            let me = B::feet(&dx.io.bot());
            box_dist(eye(dx), c) <= rch && clickable_now(dx, c, me)
        };
        if !ok_from(dx) {
            if gotos >= SWEEP_GOTOS {
                break;
            }
            gotos += 1;
            let r2 = rch - 0.5;
            // (a block on solid ground may be dug from on top of it: the bot drops one block; 43,-59,15, a pillar's foot with no
            // stance beside it, stood to the end)
            let on_top =
                B::block_at(&dx.io.bot(), (c.0, c.1 - 1, c.2)).is_some_and(|b| b.block_box);
            let mut memo = crate::build::mover::plan::ViewMemo::default();
            let mut g = Box::new(move |cx: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                if x == c.0 && z == c.2 && y > c.1 && !(on_top && y == c.1 + 1) {
                    return false;
                }
                let e = eye_of(
                    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                    false,
                );
                if box_dist(e, c) > r2 {
                    return false;
                }
                // (a face open to the air on the eye's side: a stance in reach whose faces are all hidden ended the walk at once)
                let mut v = cx.view(&mut memo);
                open_face(c, e, &mut |a, b, d| {
                    v.name(a, b, d).is_none_or(|n| S::is_air(S::bare(&n)))
                        || (on_top && a == c.0 && d == c.2 && b == c.1 + 1)
                })
            });
            mv.goto(
                [c.0, c.1 + 1, c.2],
                GotoOpts {
                    goal: Some(&mut *g),
                    cancel: cancel.c.clone(),
                    max_nodes: 20000.0,
                    tries: 2,
                    budget_ms: 4000.0,
                    ..GotoOpts::default()
                },
            )
            .await;
            if dx.is(cancel) {
                break;
            }
            if !ok_from(dx) {
                ledger_fail(dx, c, "sweep: no stance reaches it");
                // (the walk may have raised a column toward it: down again, so the sweep leaves no new block)
                let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
                n += mv.unpillar(None, &mut never, &cancel.c, true).await;
                continue;
            }
        }
        if crew_route(dx, c) {
            ledger_fail(dx, c, "sweep: a crew member on it");
            continue;
        }
        if mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
            let mut job = dx.crew.job();
            job.drop_temp(c);
            job.inc("untemp");
            stat_add(&mut job, "sweepDug", 1.0);
            n += 1;
        } else {
            ledger_fail(dx, c, &format!("sweep: dig failed ({})", mv.dig_why));
        }
    }
    dx.crew.ds().sweeping.delete(&name);
    // the column it stands on goes last, also when the sweep's time is out (a short time of its own)
    let never_t = Tok::of(&Default::default());
    let fin = dx.within(&never_t, SWEEP_LAST_MS);
    let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
    n += mv.unpillar(None, &mut never, &fin.c, true).await;
    let t2 = dx.now();
    let mut job = dx.crew.job();
    time_add(&mut job, "untemp", t2 - t0);
    n
}

/// (TASK-092, A2) Has `c` a face open to the air (`air(x, y, z)`) on the side of the eye `e`.
pub fn open_face(c: Cell, e: [f64; 3], air: &mut dyn FnMut(i32, i32, i32) -> bool) -> bool {
    let (x, y, z) = (f64::from(c.0), f64::from(c.1), f64::from(c.2));
    [
        (e[0] > x + 1.0, (1, 0, 0)),
        (e[0] < x, (-1, 0, 0)),
        (e[1] > y + 1.0, (0, 1, 0)),
        (e[1] < y, (0, -1, 0)),
        (e[2] > z + 1.0, (0, 0, 1)),
        (e[2] < z, (0, 0, -1)),
    ]
    .iter()
    .any(|(side, d)| *side && air(c.0 + d.0, c.1 + d.1, c.2 + d.2))
}

/// (TASK-092, A2) The sweep's order: the squared distance from the bot's feet, None beyond `SWEEP_FAR` (`SWEEP_FAR_Y` up or down).
pub fn sweep_rank(me: Cell, c: Cell) -> Option<i64> {
    let d = [c.0 - me.0, c.1 - me.1, c.2 - me.2];
    if d[0].abs().max(d[2].abs()) > SWEEP_FAR || d[1].abs() > SWEEP_FAR_Y {
        return None;
    }
    Some(d.iter().map(|v| i64::from(*v) * i64::from(*v)).sum())
}

/// (TASK-092, A2) Blocks of a temporary kind in the box that the blueprint does not want and the ledger does not hold (one the world
/// showed again while no bot watched: a dig the server undid as its bot fell and died) join the ledger as released strays of this bot,
/// so the sweep takes them. Once per sweep of the wrap-up or of a bot leaving. The count.
pub fn adopt_strays(dx: &Dx) -> usize {
    let kinds = dx.crew.temp_kinds();
    let found: Vec<(Cell, String)> = {
        let bot = dx.io.bot();
        let job = dx.crew.job();
        let mut l = B::BotLook::new(&bot);
        let (b, sz) = (job.t.bx, job.t.size);
        let mut out = Vec::new();
        for y in b[1]..b[1] + sz[1] {
            for z in b[2]..b[2] + sz[2] {
                for x in b[0]..b[0] + sz[0] {
                    let Some(h) = l.blk(x, y, z) else { continue };
                    let n = S::bare(&h.name);
                    if !kinds.iter().any(|k| S::bare(k) == n) || job.f.ledger.has((x, y, z)) {
                        continue;
                    }
                    if S::bare(&job.t.state_of(job.t.idx(x, y, z)).name) == n {
                        continue;
                    }
                    out.push(((x, y, z), n.to_string()));
                }
            }
        }
        out
    };
    if found.is_empty() {
        return 0;
    }
    let mut job = dx.crew.job();
    let at = job.ms();
    for (c, n) in &found {
        job.f.ledger.intend(*c, n, "stray", &dx.name);
        job.f.ledger.observe(*c, n);
        if let Some(e) = job.f.ledger.map.get_mut(c) {
            e.released = Some(crate::build::ledger::Mark {
                at,
                why: std::sync::Arc::from("stray: found standing in the box"),
            });
        }
    }
    job.offer_temps(at, true);
    stat_add(&mut job, "straysFound", found.len() as f64);
    found.len()
}

#[cfg(test)]
mod a2_tests {
    use super::sweep_rank;

    #[test]
    fn temps_sweep_nearest_first_within_reach_of_a_walk() {
        let me = (0, 0, 0);
        assert_eq!(sweep_rank(me, (0, -1, 0)), Some(1));
        assert!(sweep_rank(me, (2, 0, 0)) < sweep_rank(me, (0, 3, 0)));
        assert_eq!(sweep_rank(me, (25, 0, 0)), None);
        assert_eq!(sweep_rank(me, (0, -65, 0)), None);
        assert!(sweep_rank(me, (0, 30, 0)).is_some());
    }

    #[test]
    fn temps_open_face_on_the_eyes_side() {
        let c = (0, 0, 0);
        // only the top is open: seen from above, not from the side
        let mut top = |_: i32, y: i32, _: i32| y == 1;
        assert!(super::open_face(c, [0.5, 2.6, 0.5], &mut top));
        assert!(!super::open_face(c, [2.5, 0.6, 0.5], &mut top));
    }
}

#[cfg(test)]
mod m4_tests {
    use super::keeps_area;

    #[test]
    fn temps_keep_area_stays_while_the_next_stance_is_in_it_at_any_height() {
        let f = (0, 5, 0);
        // a claim's station within the area keeps the access, high or low, near or 24 columns away
        assert!(keeps_area("claim", Some((20, 30, -24)), f));
        assert!(keeps_area("claim", Some((1, -20, 0)), f));
        // beyond it, the bot leaves the area: the old release
        assert!(!keeps_area("claim", Some((25, 5, 0)), f));
        // nothing to claim, a supply trip: the access stays; evacuating and finishing do not
        assert!(
            keeps_area("other", None, f)
                && keeps_area("trip", None, f)
                && keeps_area("supply", None, f)
        );
        assert!(
            !keeps_area("done", None, f)
                && !keeps_area("evacuate", None, f)
                && !keeps_area("column", None, f)
        );
    }
}
