//! Scaffolding columns raised from their foot (TASK-20261204-090; CONSTRUCT-FAULTS-v1 fault 3: the CI sample's 319-block column was pillared
//! cell by cell and never finished). Vanilla's ScaffoldingBlockItem.updatePlacementContext: scaffolding used on the side face of a scaffolding
//! block (not sneaking) goes UP the column to its first cell that is not scaffolding, with no limit on the height. A player raises a whole
//! column standing on the ground beside its foot, one click per block; so does one bot of the crew here, before the claims reach the column.
//! The raised cells are the target's own; their tasks are dropped as done. Climbing the column is the planner's (aipcore crew `Params.climb`).

use super::bot as B;
use super::hooks::DriveHooks;
use super::pure::get_count;
use super::trips::supply_trip;
use super::{key, progress_now, stat_add, Dx, Tok};
use crate::build::mover::moves::ClickOpts;
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{GotoOpts, Mover};
use crate::build::target::Target;
use crate::work::ordmap::Counts;

/// The shortest run of the target's scaffolding that is raised this way (lower ones are placed by the claims like any block).
pub const MIN_RUN: i32 = 8;

/// A vertical run of supported scaffolding in the target: cells x, y0..=y1, z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub x: i32,
    pub z: i32,
    pub y0: i32,
    pub y1: i32,
    /// an access column of the plan (TASK-092): not the target's; its foot is placed here too, its cells are the crew's temporary blocks
    /// (owner [`ACCESS_BY`], kept until the build wraps up)
    pub temp: bool,
}

/// The ledger owner of the access columns' cells: no bot's step releases them; wrap-up does.
pub const ACCESS_BY: &str = "crew:access";

fn column_cell(t: &Target, x: i32, y: i32, z: i32) -> bool {
    t.at(x, y, z).is_some_and(|s| {
        crate::build::state::bare(&s.name) == "scaffolding"
            && s.props.iter().any(|(k, v)| k == "distance" && v == "0")
    })
}

/// The target's columns: vertical runs of scaffolding with distance 0 at least [`MIN_RUN`] tall, lowest first.
pub fn columns(t: &Target) -> Vec<Column> {
    let mut out = Vec::new();
    for x in t.bx[0]..t.bx[0] + t.size[0] {
        for z in t.bx[2]..t.bx[2] + t.size[2] {
            let mut y = t.bx[1];
            let top = t.bx[1] + t.size[1];
            while y < top {
                if !column_cell(t, x, y, z) {
                    y += 1;
                    continue;
                }
                let y0 = y;
                while y < top && column_cell(t, x, y, z) {
                    y += 1;
                }
                if y - y0 >= MIN_RUN {
                    out.push(Column {
                        x,
                        z,
                        y0,
                        y1: y - 1,
                        temp: false,
                    });
                }
            }
        }
    }
    out.sort_by_key(|c| (c.y0, c.x, c.z));
    out
}

fn scaf_at(dx: &Dx, x: i32, y: i32, z: i32) -> bool {
    B::name_at(&dx.io.bot(), (x, y, z))
        .is_some_and(|n| crate::build::state::bare(&n) == "scaffolding")
}

/// The column's top standing now (contiguous scaffolding from its foot), None when the foot is not placed yet.
pub fn top_now(dx: &Dx, c: &Column) -> Option<i32> {
    if !scaf_at(dx, c.x, c.y0, c.z) {
        return None;
    }
    let mut y = c.y0;
    while y < c.y1 && scaf_at(dx, c.x, y + 1, c.z) {
        y += 1;
    }
    Some(y)
}

/// The column this bot should raise now, if any: the crew's columns (computed once), not being raised by another bot, its foot placed,
/// unfinished.
pub fn due(dx: &Dx) -> Option<Column> {
    let cols = {
        let mut ds = dx.crew.ds();
        if ds.column_by.as_ref().is_some_and(|n| *n != dx.name) {
            return None;
        }
        if ds.columns.is_none() {
            let job = dx.crew.job();
            let mut v = columns(&job.t);
            // the plan's access columns after the target's own, their foot on the box's floor layer
            if let Some(p) = job.plan.as_ref() {
                v.extend(p.columns.iter().map(|&(x, z, top)| Column {
                    x,
                    z,
                    y0: job.t.bx[1],
                    y1: top,
                    temp: true,
                }));
            }
            ds.columns = Some(v);
        }
        ds.columns.clone().unwrap_or_default()
    };
    let now = dx.now();
    for c in cols {
        if dx
            .crew
            .ds()
            .column_fail
            .get(&format!("{} {}", key(c.x, c.y0, c.z), dx.name))
            .copied()
            .unwrap_or(0.0)
            > now
        {
            continue;
        }
        match top_now(dx, &c) {
            Some(t) if t < c.y1 => return Some(c),
            None if c.temp => return Some(c),
            _ => {}
        }
    }
    None
}

/// Raise column `c` from its foot to its top: fetch scaffolding, stand beside the foot, click the foot's side face until the column is done
/// or a click no longer raises it. Returns the blocks added.
pub async fn raise(dx: &Dx, mv: &mut Mover<DriveHooks>, c: Column, cancel: &Tok) -> usize {
    dx.crew.ds().column_by = Some(dx.name.clone());
    let n = raise_in(dx, mv, c, cancel).await;
    dx.crew.ds().column_by = None;
    if n == 0 {
        // (per bot: another one may carry the scaffolding this one could not get)
        let until = dx.now() + 120000.0;
        dx.crew
            .ds()
            .column_fail
            .set(format!("{} {}", key(c.x, c.y0, c.z), dx.name), until);
    }
    n
}

async fn raise_in(dx: &Dx, mv: &mut Mover<DriveHooks>, c: Column, cancel: &Tok) -> usize {
    let name = dx.name.clone();
    if c.temp && top_now(dx, &c).is_none() && !place_foot(dx, mv, c, cancel).await {
        return 0;
    }
    let Some(mut top) = top_now(dx, &c) else {
        return 0;
    };
    let start = top;
    let mut misses = 0;
    while top < c.y1 && !dx.is(cancel) {
        let have = get_count(&dx.hands.carried(), "scaffolding");
        if have < 1.0 {
            let mut need = Counts::new();
            crate::work::ordmap::bump(&mut need, "scaffolding", f64::from((c.y1 - top).min(128)));
            let t = dx.within(cancel, 180000.0);
            if !supply_trip(dx, mv, &need, &t).await {
                dx.say(&format!(
                    "{name}: column {},{}: no scaffolding to raise it",
                    c.x, c.z
                ));
                break;
            }
            continue;
        }
        // a stance beside the foot: level with it (or one up or down), next to the column, not in it
        let f = B::feet(&dx.io.bot());
        let near = (f.0 - c.x).abs() + (f.2 - c.z).abs() == 1 && (f.1 - c.y0).abs() <= 1;
        if !near {
            let (cx, y0, cz) = (c.x, c.y0, c.z);
            let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                (x - cx).abs() + (z - cz).abs() == 1 && (y - y0).abs() <= 1
            });
            let r = mv
                .goto(
                    [c.x + 1, c.y0, c.z],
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
                    "{name}: column {},{}: no way to its foot ({})",
                    c.x,
                    c.z,
                    super::work::why_s(&r.why)
                ));
                break;
            }
            continue;
        }
        if !mv.hold("scaffolding").await {
            break;
        }
        // the foot's face toward the bot, clicked at its centre
        let (face, off): (&str, [f64; 3]) = match (f.0 - c.x, f.2 - c.z) {
            (1, _) => ("east", [1.0 - 1e-4, 0.5, 0.5]),
            (-1, _) => ("west", [1e-4, 0.5, 0.5]),
            (_, 1) => ("south", [0.5, 0.5, 1.0 - 1e-4]),
            _ => ("north", [0.5, 0.5, 1e-4]),
        };
        let n = [c.x, c.y0, c.z];
        let hit = [
            f64::from(n[0]) + off[0],
            f64::from(n[1]) + off[1],
            f64::from(n[2]) + off[2],
        ];
        if c.temp {
            access_intend(dx, (c.x, top + 1, c.z));
        }
        mv.click(
            n,
            face,
            hit,
            ClickOpts {
                sneak: false,
                keep_sneak: false,
                aim: None,
            },
        )
        .await;
        let mut now_top = top;
        for _ in 0..6 {
            if let Some(t) = top_now(dx, &c) {
                now_top = t;
            }
            if now_top > top {
                break;
            }
            dx.sleep(50.0, "work: column").await;
        }
        if now_top > top {
            misses = 0;
            let mut job = dx.crew.job();
            for y in top + 1..=now_top {
                let k = key(c.x, y, c.z);
                if let Some(tr) = job.task(&k) {
                    let tk = tr.snap();
                    job.del_task(&k);
                    job.lowered(&tk);
                }
            }
            // the target's cells count as placed; an access column's are temporaries (TASK-092)
            let k = if c.temp { "accessRaised" } else { "placed" };
            stat_add(&mut job, k, f64::from(now_top - top));
            if !c.temp {
                stat_add(&mut job, "columnRaised", f64::from(now_top - top));
            }
            drop(job);
            top = now_top;
            progress_now(dx);
        } else {
            misses += 1;
            if misses >= 3 {
                dx.say(&format!(
                    "{name}: column {},{}: three clicks did not raise it past {top}",
                    c.x, c.z
                ));
                break;
            }
        }
    }
    let added = (top - start).max(0) as usize;
    if added > 0 {
        dx.say(&format!(
            "{name}: column {},{} raised {added} blocks to {top} (top {})",
            c.x, c.z, c.y1
        ));
    }
    added
}

/// A cell of an access column into the ledger before its click: the crew's, kept until wrap-up (`job::stage` lifts the keep).
fn access_intend(dx: &Dx, c: (i32, i32, i32)) {
    let mut job = dx.crew.job();
    job.f.ledger.intend(c, "scaffolding", "access", ACCESS_BY);
    job.f.ledger.keep(c, "access column");
}

/// An access column's foot: scaffolding on the top face of the block under it, from a stance beside it. False when it could not.
async fn place_foot(dx: &Dx, mv: &mut Mover<DriveHooks>, c: Column, cancel: &Tok) -> bool {
    let name = dx.name.clone();
    if get_count(&dx.hands.carried(), "scaffolding") < 1.0 {
        let mut need = Counts::new();
        crate::work::ordmap::bump(
            &mut need,
            "scaffolding",
            f64::from((c.y1 - c.y0 + 1).min(128)),
        );
        let t = dx.within(cancel, 180000.0);
        if !supply_trip(dx, mv, &need, &t).await {
            dx.say(&format!(
                "{name}: access column {},{}: no scaffolding",
                c.x, c.z
            ));
            return false;
        }
    }
    let (cx, y0, cz) = (c.x, c.y0, c.z);
    let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
        (x - cx).abs() + (z - cz).abs() == 1 && (y - y0).abs() <= 1
    });
    let r = mv
        .goto(
            [c.x + 1, c.y0, c.z],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 20000.0,
                ..GotoOpts::default()
            },
        )
        .await;
    if !r.ok || !mv.hold("scaffolding").await {
        dx.say(&format!(
            "{name}: access column {},{}: no way to its foot",
            c.x, c.z
        ));
        return false;
    }
    access_intend(dx, (c.x, c.y0, c.z));
    let under = [c.x, c.y0 - 1, c.z];
    let hit = [f64::from(c.x) + 0.5, f64::from(c.y0), f64::from(c.z) + 0.5];
    mv.click(
        under,
        "up",
        hit,
        ClickOpts {
            sneak: false,
            keep_sneak: false,
            aim: None,
        },
    )
    .await;
    for _ in 0..6 {
        if top_now(dx, &c).is_some() {
            stat_add(&mut dx.crew.job(), "accessColumns", 1.0);
            return true;
        }
        dx.sleep(50.0, "work: column").await;
    }
    dx.say(&format!(
        "{name}: access column {},{}: the foot did not take",
        c.x, c.z
    ));
    false
}
