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
}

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
            let t = dx.crew.job().t.clone();
            ds.columns = Some(columns(&t));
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
        if top_now(dx, &c).is_some_and(|t| t < c.y1) {
            return Some(c);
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
            stat_add(&mut job, "placed", f64::from(now_top - top));
            stat_add(&mut job, "columnRaised", f64::from(now_top - top));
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
