//! drive.js's respawn points: `anchor` (the Nether's respawn anchor), `bedSpawn` (the Overworld's bed), `charges`, `lowAnchor`.

use super::bot as B;
use super::hooks::{view_of, DriveHooks};
use super::temps::fixture;
use super::trips::supply_trip;
use super::{lk, Dx, Tok, SPAWN_BED};
use crate::build::ledger::Cell;
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{ClickOpts, GotoOpts, Mover};
use crate::work::js;
use crate::work::ordmap::Counts;

/// `charges(bot, a)`: the anchor's charges, -1 when it is not there.
pub fn charges(dx: &Dx, a: Cell) -> f64 {
    match B::seen(&dx.io.bot(), a) {
        Some(b) if b.name == "respawn_anchor" => js::number_or(b.prop("charges"), 0.0),
        _ => -1.0,
    }
}
/// `lowAnchor(job, bot)`: the crew's anchor stands, is in sight, and holds fewer than two charges.
pub fn low_anchor(dx: &Dx) -> bool {
    let a = dx.crew.job().f.anchor_at;
    let Some(a) = a else { return false };
    let c = charges(dx, a);
    c >= 0.0 && c < 2.0
}

fn reach_goal(q: Cell) -> Box<crate::build::mover::plan::Goal> {
    Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
        js::hypot3(
            f64::from(x) + 0.5 - (f64::from(q.0) + 0.5),
            f64::from(y) + 1.62 - (f64::from(q.1) + 0.5),
            f64::from(z) + 0.5 - (f64::from(q.2) + 0.5),
        ) <= 4.0
            && js::hypot2(f64::from(x - q.0), f64::from(z - q.2)) >= 1.5
    })
}
fn has_avail(dx: &Dx, it: &str) -> bool {
    dx.crew
        .job()
        .available
        .as_ref()
        .is_some_and(|a| a.has(&it.to_string()))
}
fn del_avail(dx: &Dx, it: &str) {
    if let Some(a) = dx.crew.job().available.as_mut() {
        a.delete(&it.to_string());
    }
}
fn counts(v: &[(&str, f64)]) -> Counts {
    v.iter().map(|(k, n)| (k.to_string(), *n)).collect()
}
fn spawn_set_has(dx: &Dx) -> bool {
    dx.crew.ds().spawn_set.contains(&dx.name)
}
fn spawn_set_add(dx: &Dx) {
    let mut ds = dx.crew.ds();
    if !ds.spawn_set.contains(&dx.name) {
        ds.spawn_set.push(dx.name.clone());
    }
}

/// `anchor(job, name, bot, mv, cancel)`: the Nether's respawn point beside the materials chest, charged; this bot's spawn set there.
pub async fn anchor(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) {
    let name = dx.name.clone();
    let site = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z));
    if !B::in_nether(&dx.io.bot()) || !has_avail(dx, "respawn_anchor") || site.is_none() {
        return;
    }
    if spawn_set_has(dx) && !low_anchor(dx) {
        return;
    }
    if dx.crew.job().f.anchor_at.is_none() {
        {
            let mut ds = dx.crew.ds();
            if ds.anchor_busy.is_some() {
                return;
            }
            ds.anchor_busy = Some(name.clone());
        }
        anchor_set(dx, mv, cancel).await;
        dx.crew.ds().anchor_busy = None;
        if dx.crew.job().f.anchor_at.is_none() {
            return;
        }
    }
    let Some(a) = dx.crew.job().f.anchor_at else {
        return;
    };
    let mut g = reach_goal(a);
    let r = mv
        .goto(
            [a.0, a.1, a.2],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 20000.0,
                ..GotoOpts::default()
            },
        )
        .await;
    if !r.ok {
        dx.say(&format!(
            "{name}: no way to the respawn anchor ({})",
            super::work::why_s(&r.why)
        ));
        return;
    }
    if charges(dx, a) < 4.0 && !B::carries(&dx.io.bot(), "glowstone") {
        let t = dx.within(cancel, 120000.0);
        supply_trip(dx, mv, &counts(&[("glowstone", 4.0)]), &t).await;
    }
    let hit = [
        f64::from(a.0) + 0.5,
        f64::from(a.1) + 1.0,
        f64::from(a.2) + 0.5,
    ];
    let mut i = 0;
    while i < 4 && charges(dx, a) < 4.0 && mv.hold("glowstone").await {
        mv.click([a.0, a.1, a.2], "up", hit, ClickOpts::default())
            .await;
        dx.sleep(150.0, "other: drive sleep").await;
        i += 1;
    }
    if charges(dx, a) < 1.0 {
        dx.say(&format!("{name}: the respawn anchor has no charge"));
        return;
    }
    mv.hold_nothing().await;
    mv.click([a.0, a.1, a.2], "up", hit, ClickOpts::default())
        .await;
    spawn_set_add(dx);
    dx.say(&format!(
        "{name}: spawn set at the respawn anchor ({} charges)",
        js::num_str(charges(dx, a))
    ));
}

/// The anchor set down by this bot (`anchorBusy` held by the caller).
async fn anchor_set(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) {
    let name = dx.name.clone();
    let t = dx.within(cancel, 180000.0);
    supply_trip(
        dx,
        mv,
        &counts(&[("respawn_anchor", 1.0), ("glowstone", 8.0)]),
        &t,
    )
    .await;
    let fail = |dx: &Dx, what: String| {
        let n = {
            let mut ds = dx.crew.ds();
            ds.anchor_fails += 1.0;
            ds.anchor_fails
        };
        dx.say(&what.replace("{n}", &js::num_str(n)));
        if n >= 3.0 {
            del_avail(dx, "respawn_anchor");
        }
    };
    if !B::carries(&dx.io.bot(), "respawn_anchor") {
        fail(
            dx,
            format!("{name}: no respawn anchor from the chest ({{n}})"),
        );
        return;
    }
    let Some(c) = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z)) else {
        return;
    };
    let me = B::feet(&dx.io.bot());
    let (t, sites, depot) = {
        let job = dx.crew.job();
        let sites: Vec<Cell> = dx.crew.ds().sites.iter().map(|s| (s.x, s.y, s.z)).collect();
        let depot: Vec<Cell> = lk(&dx.crew.depot)
            .iter()
            .map(|b| {
                let b = lk(b);
                (b.x, b.y, b.z)
            })
            .collect();
        (job.t.clone(), sites, depot)
    };
    let spots: Vec<Cell> = view_of(mv, |v| {
        let mut spots = Vec::new();
        for r in 2i32..=4 {
            for ddx in -r..=r {
                for ddz in -r..=r {
                    for ddy in [0, 1, -1] {
                        if ddx.abs().max(ddz.abs()) != r {
                            continue;
                        }
                        let q = (c.0 + ddx, c.1 + ddy, c.2 + ddz);
                        if t.inside(q.0, q.1, q.2)
                            || depot.iter().any(|d| {
                                (d.0 - q.0).abs() + (d.1 - q.1).abs() + (d.2 - q.2).abs() <= 1
                            })
                            || sites.iter().any(|s| {
                                (s.0 - q.0).abs() <= 1
                                    && (s.2 - q.2).abs() <= 1
                                    && (s.1 - q.1).abs() <= 1
                            })
                        {
                            continue;
                        }
                        if !v.free(q.0, q.1, q.2)
                            || !v.free(q.0, q.1 + 1, q.2)
                            || !v.stands(q.0, q.1 - 1, q.2)
                            || (q.0 == me.0 && q.2 == me.2)
                        {
                            continue;
                        }
                        spots.push(q);
                    }
                }
            }
        }
        spots
    });
    for q in spots.iter().take(8) {
        let mut g = reach_goal(*q);
        mv.goto(
            [q.0, q.1, q.2],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 6000.0,
                ..GotoOpts::default()
            },
        )
        .await;
        if mv
            .place_item("respawn_anchor", [q.0, q.1, q.2], &[])
            .await
            .is_ok()
        {
            dx.crew.job().f.anchor_at = Some(*q);
            fixture(dx, *q, "respawn_anchor");
            dx.say(&format!(
                "{name}: respawn anchor set down at {} {} {}",
                q.0, q.1, q.2
            ));
            break;
        }
    }
    if dx.crew.job().f.anchor_at.is_none() {
        fail(
            dx,
            format!(
                "{name}: no cell for the respawn anchor took it ({} tried)",
                spots.len()
            ),
        );
    }
}

const DIR: [(&str, i32, i32); 4] = [
    ("east", 1, 0),
    ("west", -1, 0),
    ("south", 0, 1),
    ("north", 0, -1),
];

/// `bedSpawn(job, name, bot, mv, cancel)`: the Overworld's respawn point: a bed beside the chest; this bot's spawn set there (counted
/// when the server says so).
pub async fn bed_spawn(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) {
    let name = dx.name.clone();
    let site = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z));
    if B::in_nether(&dx.io.bot()) || !has_avail(dx, SPAWN_BED) || site.is_none() {
        return;
    }
    if dx.crew.ds().bed_at.is_none() {
        {
            let mut ds = dx.crew.ds();
            if ds.anchor_busy.is_some() {
                return;
            }
            ds.anchor_busy = Some(name.clone());
        }
        let done = bed_set(dx, mv, cancel).await;
        dx.crew.ds().anchor_busy = None;
        if !done {
            return;
        }
    }
    let Some(a) = dx.crew.ds().bed_at else { return };
    let mut g = reach_goal(a);
    let r = mv
        .goto(
            [a.0, a.1, a.2],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 20000.0,
                ..GotoOpts::default()
            },
        )
        .await;
    if !r.ok {
        dx.say(&format!(
            "{name}: no way to the spawn bed ({})",
            super::work::why_s(&r.why)
        ));
        return;
    }
    let b = B::seen(&dx.io.bot(), a);
    if !b.is_some_and(|b| b.name.ends_with("_bed")) {
        dx.say(&format!(
            "{name}: the spawn bed at {} {} {} is gone",
            a.0, a.1, a.2
        ));
        dx.crew.ds().bed_at = None;
        return;
    }
    mv.hold_nothing().await;
    let said0 = lk(&dx.fs).spawn_said;
    let said = |dx: &Dx| lk(&dx.fs).spawn_said > said0;
    let hit = [
        f64::from(a.0) + 0.5,
        f64::from(a.1) + 0.5625,
        f64::from(a.2) + 0.5,
    ];
    let mut k = 0;
    while k < 3 && !said(dx) {
        mv.click([a.0, a.1, a.2], "up", hit, ClickOpts::default())
            .await;
        let mut i = 0;
        while i < 15 && !said(dx) {
            dx.sleep(100.0, "other: drive sleep").await;
            i += 1;
        }
        k += 1;
    }
    if !said(dx) {
        dx.say(&format!(
            "{name}: the bed was clicked, but the server did not say the spawn is set"
        ));
        return;
    }
    spawn_set_add(dx);
    dx.say(&format!("{name}: spawn set at the bed"));
}

/// The bed set down by this bot (`anchorBusy` held by the caller). True when the crew has a bed now.
async fn bed_set(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) -> bool {
    let name = dx.name.clone();
    if !B::carries(&dx.io.bot(), SPAWN_BED) {
        let t = dx.within(cancel, 180000.0);
        supply_trip(dx, mv, &counts(&[(SPAWN_BED, 1.0)]), &t).await;
    }
    if !B::carries(&dx.io.bot(), SPAWN_BED) {
        let n = {
            let mut ds = dx.crew.ds();
            ds.bed_fails += 1.0;
            ds.bed_fails
        };
        dx.say(&format!(
            "{name}: no spawn bed from the chest ({})",
            js::num_str(n)
        ));
        if n >= 6.0 {
            del_avail(dx, SPAWN_BED);
        }
        return false;
    }
    let Some(c) = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z)) else {
        return false;
    };
    let t = dx.crew.job().t.clone();
    // (facing, the cell, the cell behind the foot)
    let spots: Vec<(&'static str, Cell, Cell)> = view_of(mv, |v| {
        let mut ok = |x: i32, y: i32, z: i32| {
            v.free(x, y, z) && v.free(x, y + 1, z) && v.stands(x, y - 1, z) && !t.inside(x, y, z)
        };
        let mut spots = Vec::new();
        for r in 2i32..=8 {
            for ddx in -r..=r {
                for ddz in -r..=r {
                    for ddy in [0, 1, -1, 2, -2] {
                        if ddx.abs().max(ddz.abs()) != r {
                            continue;
                        }
                        let q = (c.0 + ddx, c.1 + ddy, c.2 + ddz);
                        if !ok(q.0, q.1, q.2) {
                            continue;
                        }
                        for (facing, fx, fz) in DIR {
                            if ok(q.0 + fx, q.1, q.2 + fz) && ok(q.0 - fx, q.1, q.2 - fz) {
                                spots.push((facing, q, (q.0 - fx, q.1, q.2 - fz)));
                            }
                        }
                    }
                }
            }
        }
        spots
    });
    let mut why: Vec<String> = Vec::new();
    for (facing, q, back) in spots.iter().take(10) {
        let g = mv
            .goto(
                [back.0, back.1, back.2],
                GotoOpts {
                    cancel: cancel.c.clone(),
                    max_nodes: 6000.0,
                    tries: 2,
                    ..GotoOpts::default()
                },
            )
            .await;
        if !g.ok {
            why.push(format!("no way behind {},{},{}", q.0, q.1, q.2));
            continue;
        }
        let props = vec![("facing".to_string(), facing.to_string())];
        let mut pr = mv.place_item(SPAWN_BED, [q.0, q.1, q.2], &props).await;
        if pr.as_ref().is_err_and(|e| e.contains("no face in sight")) {
            pr = mv.place_item(SPAWN_BED, [q.0, q.1, q.2], &[]).await;
        }
        if pr.is_ok() {
            dx.crew.ds().bed_at = Some(*q);
            fixture(dx, *q, SPAWN_BED);
            dx.say(&format!(
                "{name}: spawn bed set down at {} {} {} facing {facing}",
                q.0, q.1, q.2
            ));
            break;
        }
        let at = {
            let bot = dx.io.bot();
            let mut at = None;
            'o: for ddx in -3..=3 {
                for ddy in -1..=1 {
                    for ddz in -3..=3 {
                        let p = (q.0 + ddx, q.1 + ddy, q.2 + ddz);
                        if B::name_at(&bot, p).as_deref() == Some(SPAWN_BED) {
                            at = Some(p);
                            break 'o;
                        }
                    }
                }
            }
            at
        };
        if let Some(at) = at {
            dx.crew.ds().bed_at = Some(at);
            fixture(dx, at, SPAWN_BED);
            dx.say(&format!(
                "{name}: spawn bed set down at {} {} {} (a cell off {},{},{})",
                at.0, at.1, at.2, q.0, q.1, q.2
            ));
            break;
        }
        why.push(format!(
            "{},{},{}: {}",
            q.0,
            q.1,
            q.2,
            match &pr {
                Ok(()) => "true".to_string(),
                Err(e) => e.clone(),
            }
        ));
    }
    if dx.crew.ds().bed_at.is_none() && !why.is_empty() {
        dx.say(&format!(
            "{name}: spawn bed not set down: {}",
            why.iter().take(4).cloned().collect::<Vec<_>>().join("; ")
        ));
    }
    if dx.crew.ds().bed_at.is_none() {
        let n = {
            let mut ds = dx.crew.ds();
            ds.bed_fails += 1.0;
            ds.bed_fails
        };
        dx.say(&format!(
            "{name}: no cell took the spawn bed ({} tried)",
            spots.len()
        ));
        if n >= 3.0 {
            del_avail(dx, SPAWN_BED);
        }
        return false;
    }
    true
}
