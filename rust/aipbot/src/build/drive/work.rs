//! drive.js `work` (one claim done from its stance), `holds`, `click`, `setContents`, `pour`, `unblockDig`, `noteClear`.

use super::bot as B;
use super::hooks::{on_route_of_other, DriveHooks};
use super::jobbot::DBot;
use super::pure::{self, HoldKind};
use super::{key, lk, stat_add, stat_bump, time_add, Dx, Tok};
use crate::bot::Bot;
use crate::build::job::{BuildJob, Claimed, Done, Over, ReachOf, Stance, Way};
use crate::build::ledger::Cell;
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{ClickOpts, DigTool, GotoOpts, Mover};
use crate::build::place;
use crate::build::state::{self as S, St};
use crate::build::task::{Kind, Task};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::js;
use std::collections::HashMap;

/// A claimed task with its way (place.js's answers).
pub type Cl = Claimed<place::Way, place::Clickable>;
/// The job's way of a task.
pub type W = Way<place::Way, place::Clickable>;

/// `String(r.why)` of an optional reason.
pub fn why_s(w: &Option<String>) -> String {
    w.clone().unwrap_or_else(|| "undefined".into())
}
fn skipped(tk: &Task) -> Done {
    Done {
        tk: tk.clone(),
        ok: false,
        why: Some("skipped".into()),
    }
}
fn res(tk: &Task, h: (bool, Option<String>)) -> Done {
    Done {
        tk: tk.clone(),
        ok: h.0,
        why: h.1,
    }
}

/// `job.t.wantOf(tk)`: None outside the box (JS: undefined).
pub fn want_of(job: &BuildJob, tk: &Task) -> Option<St> {
    if tk.want.is_none() && tk.i < 0 {
        return None;
    }
    Some(job.want(tk))
}

/// `holds(job, bot, tk)`: is task tk's cell right now?
pub fn holds(job: &BuildJob, bot: &Bot, tk: &Task) -> (bool, Option<String>) {
    let h = B::seen(bot, (tk.x, tk.y, tk.z));
    let (kind, portal) = match tk.kind {
        Kind::Seal | Kind::Fill => (HoldKind::SealFill, None),
        Kind::Clear | Kind::Untemp => (HoldKind::ClearUntemp, None),
        Kind::Scaffold => (HoldKind::Scaffold, None),
        Kind::Ignite if tk.portal.is_some() => {
            let at = tk
                .portal
                .and_then(|p| job.t.portals.get(p))
                .map_or([0, 0, 0], |p| p.at);
            let c = (at[0], at[1], at[2]);
            (HoldKind::Portal(c), B::seen(bot, c))
        }
        _ => (HoldKind::Want, None),
    };
    let want = if kind == HoldKind::Want {
        job.want(tk)
    } else {
        St::new("air", Vec::new())
    };
    pure::holds(kind, h.as_ref(), portal.as_ref(), &want)
}

/// `click(mv, way)`: a click with the held item (a lean when the way leans).
pub async fn click(mv: &mut Mover<DriveHooks>, way: &place::Way) {
    if let Some(l) = way.lean {
        mv.lean(l[0], l[1]).await;
    }
    mv.click(
        way.n,
        way.face,
        way.hit,
        ClickOpts {
            sneak: way.sneak,
            keep_sneak: way.lean.is_some(),
            aim: way.aim.map(|a| (a.yaw, a.pitch)),
        },
    )
    .await;
    if way.lean.is_some() {
        mv.unlean().await;
    }
}

/// The job's DBot over the bot the caller holds (members and pool order copied first).
pub fn dbot<'a>(
    dx: &'a Dx,
    bot: &'a Bot,
    job: &BuildJob,
    pool_names: Option<Vec<String>>,
    mf: &'a crate::build::facts::MoverFacts,
    mine: &'a std::collections::HashSet<Cell>,
) -> DBot<'a> {
    DBot {
        bot,
        name: &dx.name,
        crew: &dx.crew,
        members: job.bots.keys().cloned().collect(),
        pool_names,
        mover: mf,
        mine,
        errors: Vec::new(),
    }
}
/// The pool's members in join order (None: no pool).
pub fn pool_names(dx: &Dx) -> Option<Vec<String>> {
    dx.crew
        .pool
        .as_ref()
        .map(|p| lk(p).bots.keys().cloned().collect())
}

/// `job._way(P.botWorld(bot), tk, f)` now.
pub fn way_now(dx: &Dx, mv: &Mover<DriveHooks>, tk: &Task, f: Cell) -> Option<W> {
    let pn = pool_names(dx);
    let mine: std::collections::HashSet<Cell> = mv.mine.keys().copied().collect();
    let bot = dx.io.bot();
    let job = dx.crew.job();
    let mut b = dbot(dx, &bot, &job, pn, &mv.facts, &mine);
    job.way(&mut b, &Over::new(), tk, Stance::at(f), false)
}

/// The pump's pool crew for the drive's own pool calls.
pub struct PoolCx {
    pub cj: super::hooks::CrewJob,
    pub cb: super::hooks::CrewBots,
}
impl PoolCx {
    pub fn new(dx: &Dx) -> PoolCx {
        PoolCx {
            cj: super::hooks::CrewJob {
                crew: dx.crew.clone(),
            },
            cb: super::hooks::CrewBots {
                crew: dx.crew.clone(),
                me: dx.name.clone(),
                io: Some(dx.io.clone()),
            },
        }
    }
    pub fn crew<'a>(&'a self, dx: &'a Dx) -> crate::build::pool::Crew<'a> {
        crate::build::pool::Crew {
            job: &self.cj,
            bots: &self.cb,
            watch: Some(&dx.crew.watch),
        }
    }
}

/// `VEC` of vanilla.js in its key order.
pub const VEC: [(&str, [i32; 3]); 6] = [
    ("down", [0, -1, 0]),
    ("up", [0, 1, 0]),
    ("north", [0, 0, -1]),
    ("south", [0, 0, 1]),
    ("west", [-1, 0, 0]),
    ("east", [1, 0, 0]),
];
fn vec_of(f: Option<&str>) -> [i32; 3] {
    VEC.iter()
        .find(|e| Some(e.0) == f)
        .map_or([0, 0, 0], |e| e.1)
}

/// What a place task's click saw round it (`tk._near`) and of a bed (`tk._bed`).
struct Near {
    nb: Vec<(Cell, String)>,
    way: String,
}
struct BedInfo {
    head: String,
    way: String,
    yaw: String,
    bodies: String,
    at: Cell,
}

/// `work(job, name, bot, mv, cl, cancel)`: do one claim from its stance. Returns the results for `job.report`.
pub async fn work(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    station: Cell,
    tasks: &[Cl],
    cancel: &Tok,
) -> Vec<Done> {
    let name = dx.name.clone();
    let mut results: Vec<Done> = Vec::new();
    let tw = dx.now();
    let y0 = B::pos(&dx.io.bot())[1];
    let tail = {
        let job = dx.crew.job();
        job.tasks.len() < 400
            || tasks.iter().any(|c| {
                c.tk.kind == Kind::Contents || job.fails.get(&c.tk.k).copied().unwrap_or(0.0) > 0.0
            })
    };
    let r = mv
        .goto(
            [station.0, station.1, station.2],
            GotoOpts {
                cancel: cancel.c.clone(),
                max_nodes: if tail { 80000.0 } else { 30000.0 },
                budget_ms: if tail { 6000.0 } else { 1500.0 },
                ..GotoOpts::default()
            },
        )
        .await;
    let t1 = dx.now();
    // where walking goes (TASK-092): level, climbing (ending more than a block higher) or coming down
    let dy = B::pos(&dx.io.bot())[1] - y0;
    let walk_kind = if dy > 1.5 {
        "walk_up"
    } else if dy < -1.5 {
        "walk_down"
    } else {
        "walk"
    };
    time_add(&mut dx.crew.job(), walk_kind, t1 - tw);
    {
        // (TASK-092) a walk to a station in an access column: did it get there?
        let mut job = dx.crew.job();
        if job
            .f
            .scaffold_cols
            .iter()
            .any(|c| c.temp && c.x == station.0 && c.z == station.2)
        {
            stat_add(
                &mut job,
                if r.ok {
                    "walkAccessOk"
                } else {
                    "walkAccessFail"
                },
                1.0,
            );
        }
    }
    if walk_kind == "walk_up" {
        // (TASK-092) did the climb end in an access column or on something else (a pillar, a bridge)? Per bot and in all.
        let f = B::feet(&dx.io.bot());
        let mut job = dx.crew.job();
        let on_col = job
            .f
            .scaffold_cols
            .iter()
            .any(|c| c.temp && c.x == f.0 && c.z == f.2);
        let k = if on_col { "climbAccess" } else { "climbOther" };
        stat_add(&mut job, k, 1.0);
        stat_add(&mut job, &format!("{k}:{name}"), 1.0);
    }
    if super::trace_on() {
        let p = B::pos(&dx.io.bot());
        dx.say(&format!(
            "[walk] {name} to {},{},{} {} ms, ok {}, now at {:.1},{:.1},{:.1}, {} tasks{}",
            station.0,
            station.1,
            station.2,
            js::num_str((t1 - tw).round()),
            r.ok,
            p[0],
            p[1],
            p[2],
            tasks.len(),
            if t1 - tw > 8000.0 {
                let tr: Vec<String> = mv.trace.iter().rev().take(14).rev().cloned().collect();
                format!("; moves {}", tr.join(" | "))
            } else {
                String::new()
            }
        ));
    }
    if !r.ok {
        let why = why_s(&r.why);
        for c in tasks {
            results.push(Done {
                tk: c.tk.clone(),
                ok: false,
                why: Some(format!(
                    "no way to the stance {},{},{} ({why})",
                    station.0, station.1, station.2
                )),
            });
        }
        let n = {
            let mut ds = dx.crew.ds();
            let n = ds.no_path.get(&name).copied().unwrap_or(0.0) + 1.0;
            ds.no_path.set(name.clone(), n);
            n
        };
        dx.say(&format!(
            "{name}: no way to {} {} {} ({why}, {} in a row)",
            station.0,
            station.1,
            station.2,
            js::num_str(n)
        ));
        {
            let mut job = dx.crew.job();
            job.avoid(&name, station);
            if no_plan_nodes_time(&why) {
                for ddx in -2..=2 {
                    for ddy in -1..=1 {
                        for ddz in -2..=2 {
                            job.avoid(&name, (station.0 + ddx, station.1 + ddy, station.2 + ddz));
                        }
                    }
                }
            }
            if let (Some(region), Some(from)) = (&r.region, r.from) {
                job.reach_of.set(
                    name.clone(),
                    ReachOf {
                        from: key(from[0], from[1], from[2]),
                        cells: region.iter().map(|c| (c[0], c[1], c[2])).collect(),
                    },
                );
            }
        }
        if n >= 2.0 {
            super::out::tell(
                dx,
                "stuck",
                &format!(
                    "no way to {} {} {} ({}), {} in a row",
                    station.0,
                    station.1,
                    station.2,
                    head(&why, 90),
                    js::num_str(n)
                ),
                false,
            );
        }
        if r.nodes.is_some_and(|n| n < 80.0) {
            dx.crew.ds().no_path.set(name.clone(), 0.0);
            super::out::escape(dx, mv, cancel, None).await;
        }
        let (og, iw) = {
            let b = dx.io.bot();
            (B::on_ground(&b), B::in_water(&b))
        };
        if why.contains("no progress") && B::has_entity(&dx.io.bot()) && !og && !iw {
            super::out::unwedge(dx, mv).await;
        }
        return results;
    }
    dx.crew.ds().no_path.set(name.clone(), 0.0);
    if !tasks.is_empty() {
        let crew = dx.crew.clone();
        let io = dx.io.clone();
        let dx2 = dx.clone();
        let mf = mv.facts.clone();
        let mine: std::collections::HashSet<Cell> = mv.mine.keys().copied().collect();
        let pn = pool_names(dx);
        let tks: Vec<Task> = tasks.iter().map(|c| c.tk.clone()).collect();
        let mut from = move |t: [i32; 3], b: [i32; 3]| {
            let bot = io.bot();
            let job = crew.job();
            let mut db = dbot(&dx2, &bot, &job, pn.clone(), &mf, &mine);
            tks.iter().all(|tk| {
                if [tk.x, tk.y, tk.z] == b
                    || (tk.x == t[0] && tk.z == t[2] && tk.y >= t[1] - 1 && tk.y <= t[1] + 1)
                {
                    return false;
                }
                match job.way(
                    &mut db,
                    &Over::new(),
                    tk,
                    Stance::at((t[0], t[1], t[2])),
                    false,
                ) {
                    None => false,
                    Some(Way::Ways(w)) => w.n != b,
                    Some(_) => true,
                }
            })
        };
        if mv.onto_column(&mut from).await {
            stat_add(&mut dx.crew.job(), "ontoColumn", 1.0);
        }
    }
    let here = B::feet(&dx.io.bot());
    let mut done: Vec<Task> = Vec::new();
    let mut nears: HashMap<String, Near> = HashMap::new();
    let mut beds: HashMap<String, BedInfo> = HashMap::new();
    let pcx = PoolCx::new(dx);
    for (ti, cl) in tasks.iter().enumerate() {
        let tk = &cl.tk;
        if dx.is(cancel) {
            results.push(skipped(tk));
            continue;
        }
        if let Some(pool) = &dx.crew.pool {
            crate::build::pool::serve(pool, &name, &dx.hands, Some(&mut *mv), &pcx.crew(dx)).await;
        }
        let mut way: Option<W> = Some(cl.way.clone());
        if here != station {
            way = way_now(dx, mv, tk, here);
        }
        let h = B::seen(&dx.io.bot(), (tk.x, tk.y, tk.z));
        let (Some(h), Some(way)) = (h, way) else {
            results.push(skipped(tk));
            continue;
        };
        let (lean, sneak) = match &way {
            Way::Ways(w) => (w.lean, w.sneak),
            _ => (None, false),
        };
        mv.note(&format!(
            "task {} {}{}{}",
            tk.kind.name(),
            tk.k,
            lean.map_or(String::new(), |l| format!(" lean {},{}", l[0], l[1])),
            if sneak { " sneak" } else { "" }
        ));
        let descend = cl.descend();
        let digs = matches!(tk.kind, Kind::Clear | Kind::Untemp);
        {
            let bot = dx.io.bot();
            let me = B::feet(&bot);
            if !descend && digs && tk.x == me.0 && tk.z == me.2 && tk.y < me.1 {
                let n = (me.1 - 1 - tk.y).max(0);
                let open = (0..n).all(|i| {
                    B::block_at(&bot, (tk.x, tk.y + 1 + i, tk.z)).is_none_or(|q| !q.block_box)
                });
                if open {
                    results.push(skipped(tk));
                    continue;
                }
            }
            if !descend
                && digs
                && pure::under_body(
                    B::has_entity(&bot).then(|| B::pos(&bot)),
                    (tk.x, tk.y, tk.z),
                )
            {
                results.push(skipped(tk));
                continue;
            }
        }
        if tk.kind == Kind::Untemp && tk.convert {
            let r = super::temps::to_terrain(dx, mv, tk).await;
            results.push(Done {
                tk: tk.clone(),
                ok: r.0,
                why: r.1,
            });
            continue;
        }
        if tk.kind == Kind::Untemp {
            let wet_ok = dx
                .crew
                .job()
                .f
                .ledger
                .get((tk.x, tk.y, tk.z))
                .is_some_and(|e| e.wet_ok);
            if !wet_ok {
                let bot = dx.io.bot();
                let wet = [
                    [1, 0, 0],
                    [-1, 0, 0],
                    [0, 0, 1],
                    [0, 0, -1],
                    [0, 1, 0],
                    [0, -1, 0],
                ]
                .iter()
                .any(|d| {
                    pure::fluid(B::seen(&bot, (tk.x + d[0], tk.y + d[1], tk.z + d[2])).as_ref())
                });
                if wet {
                    results.push(skipped(tk));
                    continue;
                }
            }
            let over = {
                let job = dx.crew.job();
                let bot = dx.io.bot();
                let mut ps = B::crew_at(&bot, &|n| job.bots.has(&n.to_string()));
                if !descend {
                    ps.push(B::pos(&bot));
                }
                ps.iter().any(|q| {
                    q[0].floor() as i32 == tk.x
                        && q[2].floor() as i32 == tk.z
                        && q[1] > f64::from(tk.y)
                        && q[1] < f64::from(tk.y) + 90.0
                })
            };
            if over {
                results.push(skipped(tk));
                continue;
            }
        }
        if digs {
            let lava = {
                let bot = dx.io.bot();
                let mut l = B::BotLook::new(&bot);
                let f = B::feet(&bot);
                pure::lava_within(&mut l, (tk.x, tk.y, tk.z), 2) || pure::lava_within(&mut l, f, 2)
            };
            if lava {
                for rest in &tasks[ti..] {
                    results.push(skipped(&rest.tk));
                }
                let f0 = B::feet(&dx.io.bot());
                dx.say(&format!(
                    "{name}: lava near {},{},{}: the claim is dropped",
                    tk.x, tk.y, tk.z
                ));
                let mut sl = B::SnapLook::new(&dx.io.bot());
                let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                    js::hypot2(f64::from(x - f0.0), f64::from(z - f0.2)) >= 3.0
                        && !pure::lava_within(&mut sl, (x, y, z), 3)
                });
                mv.goto(
                    [f0.0, f0.1, f0.2],
                    GotoOpts {
                        goal: Some(&mut *g),
                        cancel: cancel.c.clone(),
                        max_nodes: 4000.0,
                        tries: 1,
                        ..GotoOpts::default()
                    },
                )
                .await;
                break;
            }
        }
        if tk.kind == Kind::Untemp && descend {
            let n0 = dx.crew.job().stat("untemp");
            let mut never = |_: &mut GoalCx<'_>, _: i32, _: i32, _: i32| false;
            mv.unpillar(None, &mut never, &cancel.c, true).await;
            let hr = {
                let bot = dx.io.bot();
                let job = dx.crew.job();
                holds(&job, &bot, tk)
            };
            results.push(res(tk, hr));
            let n1 = dx.crew.job().stat("untemp");
            dx.say(&format!(
                "{name}: dug the column at {},{} down from its top ({} blocks)",
                tk.x,
                tk.z,
                js::num_str(n1 - n0)
            ));
            continue;
        }
        if tk.kind == Kind::Clear && tk.unblock.is_some() && !S::is_air(&h.name) {
            if crew_or_route(dx, (tk.x, tk.y, tk.z)) {
                results.push(skipped(tk));
                continue;
            }
            let td = dx.now();
            unblock_dig(dx, mv, tk, &h).await;
            let t2 = dx.now();
            time_add(&mut dx.crew.job(), "dig", t2 - td);
            done.push(tk.clone());
            continue;
        }
        if digs && !S::is_air(&h.name) {
            let own = {
                let job = dx.crew.job();
                job.f
                    .ledger
                    .get((tk.x, tk.y, tk.z))
                    .is_some_and(|e| *e.by == *name && &*e.how == "pillar" && e.released.is_none())
            };
            let f = B::feet(&dx.io.bot());
            if own && !(f.0 == tk.x && f.2 == tk.z) {
                results.push(skipped(tk));
                continue;
            }
        }
        if digs {
            if S::is_air(&h.name) {
                results.push(Done {
                    tk: tk.clone(),
                    ok: true,
                    why: None,
                });
                continue;
            }
            if crew_or_route(dx, (tk.x, tk.y, tk.z)) {
                results.push(skipped(tk));
                continue;
            }
            if tk.kind == Kind::Clear {
                note_clear(dx, tk, &h);
            }
            let td = dx.now();
            mv.dig(tk.cell(), DigTool::Auto).await;
            let t2 = dx.now();
            time_add(&mut dx.crew.job(), "dig", t2 - td);
            done.push(tk.clone());
            continue;
        }
        if tk.kind == Kind::Scaffold {
            let over = |dx: &Dx| {
                let f = B::feet(&dx.io.bot());
                dx.crew.job().f.ledger.loose(&dx.name, Some(f)).n >= 2
            };
            if over(dx) {
                let served: Vec<String> = {
                    let bot = dx.io.bot();
                    let job = dx.crew.job();
                    done.iter()
                        .filter(|d| d.kind == Kind::Place && holds(&job, &bot, d).0)
                        .map(|d| d.k.clone())
                        .collect()
                };
                for k in served {
                    dx.crew.job().scaffold_served(&k, "its block stands");
                }
                super::temps::unscaffold(dx, mv).await;
            }
            if over(dx) {
                stat_add(&mut dx.crew.job(), "scaffoldWaits", 1.0);
                results.push(skipped(tk));
                continue;
            }
        }
        if matches!(tk.kind, Kind::Seal | Kind::Fill | Kind::Scaffold) {
            let it = {
                let bot = dx.io.bot();
                let job = dx.crew.job();
                mv.hooks
                    .temp_of(&bot, &job)
                    .or_else(|| job.temp_item.clone())
            };
            let held = match &it {
                Some(i) => mv.hold(i).await,
                None => false,
            };
            if !held {
                results.push(skipped(tk));
                continue;
            }
            dx.crew
                .job()
                .add_temp((tk.x, tk.y, tk.z), tk.kind.name(), &name, it.as_deref());
            if let Way::Ways(w) = &way {
                click(mv, w).await;
            }
            done.push(tk.clone());
            continue;
        }
        if tk.kind == Kind::Fix {
            mv.hold_nothing().await;
            if let Way::Fix(c) = &way {
                mv.click(tk.cell(), c.face, c.hit, ClickOpts::default())
                    .await;
                let clicks = tk.fix.as_ref().map_or(f64::NAN, |f| f.clicks);
                let mut k = 1.0;
                while k < clicks {
                    mv.click(tk.cell(), c.face, c.hit, ClickOpts::default())
                        .await;
                    k += 1.0;
                }
            }
            done.push(tk.clone());
            continue;
        }
        if tk.kind == Kind::Ignite {
            if !mv.hold("flint_and_steel").await {
                results.push(skipped(tk));
                continue;
            }
            if let Way::Light { light, click } = &way {
                mv.click(
                    [light.0, light.1, light.2],
                    "up",
                    click.hit,
                    ClickOpts::default(),
                )
                .await;
            }
            dx.sleep(300.0, "other: drive sleep").await;
            done.push(tk.clone());
            continue;
        }
        if tk.kind == Kind::Contents {
            results.push(set_contents(dx, mv, tk).await);
            continue;
        }
        if tk.kind == Kind::Pour {
            let ok = pour(dx, mv, tk).await;
            let r = if ok {
                let bot = dx.io.bot();
                let job = dx.crew.job();
                holds(&job, &bot, tk)
            } else {
                (false, Some("no ray into the cell".into()))
            };
            results.push(res(tk, r));
            continue;
        }
        if tk.kind == Kind::Place {
            let (rr, want) = {
                let job = dx.crew.job();
                (job.recipe(tk), job.want(tk))
            };
            if S::matches(&want, &h) {
                results.push(Done {
                    tk: tk.clone(),
                    ok: true,
                    why: None,
                });
                continue;
            }
            let Way::Ways(way) = way else {
                results.push(skipped(tk));
                continue;
            };
            {
                let job = dx.crew.job();
                let mine_p = |y: i32| {
                    job.f.ledger.get((tk.x, y, tk.z)).is_some_and(|e| {
                        *e.by == *name && &*e.how == "pillar" && e.released.is_none()
                    })
                };
                let f = B::feet(&dx.io.bot());
                if mine_p(tk.y)
                    || ((mine_p(tk.y - 1) || mine_p(tk.y - 2)) && !(f.0 == tk.x && f.2 == tk.z))
                {
                    results.push(skipped(tk));
                    continue;
                }
            }
            if !(S::is_air(&h.name)
                || crate::build::survey::replaceable(&h.name)
                || h.name == "water"
                || h.name == "lava")
            {
                mv.dig(tk.cell(), DigTool::Auto).await;
            }
            let Some(rr) = rr else {
                // (JS: `rr.item` of a missing recipe threw out of the drive)
                results.push(skipped(tk));
                continue;
            };
            let item = rr.item.clone().unwrap_or_default();
            if !mv.hold(&item).await {
                results.push(skipped(tk));
                continue;
            }
            let closes = dx.pz_sync("closes-in flood", || {
                let t0 = dx.now();
                let r = closes_in(dx, (tk.x, tk.y, tk.z));
                let t1 = dx.now();
                let mut job = dx.crew.job();
                stat_bump(&mut job, "closeFloods", "n", 1.0);
                stat_bump(&mut job, "closeFloods", "ms", t1 - t0);
                r
            });
            if closes {
                stat_add(&mut dx.crew.job(), "closeWaits", 1.0);
                results.push(skipped(tk));
                continue;
            }
            let shut = {
                let job = dx.crew.job();
                let bot = dx.io.bot();
                let mut l = B::BotLook::new(&bot);
                let f = B::feet(&bot);
                let c = (tk.x, tk.y, tk.z);
                pure::shuts_in_at(&mut l, f, c)
                    || B::crew_at(&bot, &|n| job.bots.has(&n.to_string()))
                        .iter()
                        .any(|q| {
                            pure::shuts_in_at(
                                &mut l,
                                (
                                    q[0].floor() as i32,
                                    (q[1] + 0.16).floor() as i32,
                                    q[2].floor() as i32,
                                ),
                                c,
                            )
                        })
            };
            if shut {
                results.push(skipped(tk));
                continue;
            }
            let wn = S::bare(&want.name).to_string();
            let shape_want = wn == "redstone_wire" || pure::connects(&wn);
            if shape_want && temp_shape_near(dx, tk, &wn) > 0 {
                results.push(skipped(tk));
                continue;
            }
            if item.ends_with("_bed") {
                let bot = dx.io.bot();
                let f = want.prop("facing").map(str::to_string);
                let v = vec_of(f.as_deref());
                let hc = B::seen(&bot, (tk.x + v[0], tk.y, tk.z + v[2]));
                let bodies = B::players_in(&bot, tk.x, tk.z, tk.y).join("+");
                beds.insert(
                    tk.k.clone(),
                    BedInfo {
                        head: hc.map_or("?".into(), |h| h.name),
                        way: format!(
                            "{} on {} look {}{}",
                            way.face,
                            way.n
                                .iter()
                                .map(|v| v.to_string())
                                .collect::<Vec<_>>()
                                .join(","),
                            way.look
                                .iter()
                                .map(|q| pure::fx2(*q))
                                .collect::<Vec<_>>()
                                .join(","),
                            way.aim.map_or(String::new(), |a| format!(
                                " aim yaw {}",
                                pure::fx2(a.yaw)
                            ))
                        ),
                        yaw: pure::fx2(bot.act.body.entity.yaw),
                        bodies: if bodies.is_empty() {
                            "none".into()
                        } else {
                            bodies
                        },
                        at: B::feet(&bot),
                    },
                );
            }
            if let Some(room) = &rr.room {
                let bodies = B::bodies(&dx.io.bot());
                if room
                    .iter()
                    .flatten()
                    .any(|d| pure::body_in(&bodies, (tk.x + d[0], tk.y + d[1], tk.z + d[2])))
                {
                    stat_add(&mut dx.crew.job(), "roomBody", 1.0);
                    results.push(skipped(tk));
                    continue;
                }
            }
            {
                let [nx, ny, nz] = way.n;
                let nk = key(nx, ny, nz);
                let ot = dx.crew.job().task(&nk).map(|t| t.get().kind);
                let is_gone = |dx: &Dx| {
                    B::block_at(&dx.io.bot(), (nx, ny, nz)).is_none_or(|q| {
                        S::is_air(&q.name)
                            || q.name == "water"
                            || q.name == "lava"
                            || crate::build::survey::replaceable(&q.name)
                    })
                };
                let own_before = done.iter().any(|d| d.k == nk);
                let mut gone = is_gone(dx);
                let mut i = 0;
                while gone && i < 8 && own_before {
                    dx.sleep(50.0, "server: the clicked block").await;
                    gone = is_gone(dx);
                    i += 1;
                }
                if gone {
                    let w = if own_before {
                        "own"
                    } else {
                        ot.map_or("other", |k| k.name())
                    };
                    stat_bump(&mut dx.crew.job(), "clickGoneWhy", w, 1.0);
                }
                let leaving = {
                    let job = dx.crew.job();
                    ot.is_some_and(|k| matches!(k, Kind::Untemp | Kind::Clear | Kind::Scaffold))
                        && job.claims.get(&nk).is_some_and(|n| *n != name)
                };
                if gone || leaving {
                    stat_add(&mut dx.crew.job(), "clickGone", 1.0);
                    results.push(skipped(tk));
                    continue;
                }
            }
            {
                let bot = dx.io.bot();
                let mut nb = Vec::new();
                for ddx in -1..=1 {
                    for ddy in -1..=1 {
                        for ddz in -1..=1 {
                            if ddx == 0 && ddy == 0 && ddz == 0 {
                                continue;
                            }
                            let c = (tk.x + ddx, tk.y + ddy, tk.z + ddz);
                            nb.push((c, B::name_at(&bot, c).unwrap_or_else(|| "?".into())));
                        }
                    }
                }
                let f = B::feet(&bot);
                nears.insert(
                    tk.k.clone(),
                    Near {
                        nb,
                        way: format!(
                            "{} on {} hit {}{} from {},{},{}",
                            way.face,
                            way.n
                                .iter()
                                .map(|v| v.to_string())
                                .collect::<Vec<_>>()
                                .join(","),
                            way.hit
                                .iter()
                                .map(|v| pure::fx2(*v))
                                .collect::<Vec<_>>()
                                .join(","),
                            if way.under { " under the feet" } else { "" },
                            f.0,
                            f.1,
                            f.2
                        ),
                    },
                );
            }
            let tp = dx.now();
            click(mv, &way).await;
            let t2 = dx.now();
            time_add(&mut dx.crew.job(), "place", t2 - tp);
            if shape_want {
                let n = temp_shape_near(dx, tk, &wn);
                if n > 0 {
                    let kk = if wn == "redstone_wire" {
                        "wire"
                    } else {
                        "pane"
                    };
                    crate::work::ordmap::bump(&mut dx.crew.ds().ledger_shapes_late, kk, n as f64);
                }
            }
            dx.sleep(120.0, "server: block update after a click").await;
            let fx = {
                let bot = dx.io.bot();
                B::seen(&bot, (tk.x, tk.y, tk.z))
                    .and_then(|now| crate::build::survey::clicks_for(&want, &now))
            };
            if let Some(fx) = fx {
                let c = {
                    let bot = dx.io.bot();
                    let ff = B::feet(&bot);
                    let w = place::BotWorld::new(
                        super::hooks::Bw(crate::build::mover::bot_world(&bot)),
                        &bot.kit.reg,
                    );
                    place::clickable(&w, tk.cell(), [ff.0, ff.1, ff.2], place::REACH, None)
                        .map(|c| (c.face, c.hit))
                        .or_else(|| {
                            (way.under && ff.0 == tk.x && ff.2 == tk.z && ff.1 == tk.y + 2).then(
                                || {
                                    (
                                        "up",
                                        [
                                            f64::from(tk.x) + 0.5,
                                            f64::from(tk.y) + 0.99,
                                            f64::from(tk.z) + 0.5,
                                        ],
                                    )
                                },
                            )
                        })
                };
                if let Some((face, hit)) = c {
                    mv.hold_nothing().await;
                    let mut k = 0.0;
                    while k < fx.clicks {
                        mv.click(tk.cell(), face, hit, ClickOpts::default()).await;
                        k += 1.0;
                    }
                }
            }
            done.push(tk.clone());
        }
    }
    dx.sleep(250.0, "server: read back").await;
    for tk in &done {
        let hr = {
            let bot = dx.io.bot();
            let job = dx.crew.job();
            holds(&job, &bot, tk)
        };
        results.push(res(tk, hr.clone()));
        if !hr.0 {
            if let Some(near) = nears.get(&tk.k) {
                let (wn, moved) = {
                    let bot = dx.io.bot();
                    let job = dx.crew.job();
                    let wn = S::bare(&job.want(tk).name).to_string();
                    let mut moved = Vec::new();
                    for (c, was) in &near.nb {
                        let q = B::name_at(&bot, *c);
                        let Some(q) = q else { continue };
                        if q != *was
                            && S::bare(&q) == wn
                            && !(job.t.inside(c.0, c.1, c.2)
                                && S::bare(&job.t.state_of(job.t.idx(c.0, c.1, c.2)).name) == wn)
                        {
                            moved.push(format!("{} (was {was})", key(c.0, c.1, c.2)));
                        }
                    }
                    (wn, moved)
                };
                if !moved.is_empty() {
                    let mut job = dx.crew.job();
                    stat_add(&mut job, "misplaced", 1.0);
                    if job.stat("misplaced") <= 40.0 {
                        job.say(&format!(
                            "[misplaced] {name}: {wn} for {} went into {}; the click {}",
                            tk.k,
                            moved.join(", "),
                            near.way
                        ));
                    }
                }
            }
        }
        if let Some(d) = beds.get(&tk.k) {
            if !hr.0 {
                let n = {
                    let mut ds = dx.crew.ds();
                    ds.bed_log += 1.0;
                    ds.bed_log
                };
                if n <= 60.0 {
                    let (f, hc, yaw) = {
                        let bot = dx.io.bot();
                        let job = dx.crew.job();
                        let f = job.want(tk).prop("facing").map(str::to_string);
                        let v = vec_of(f.as_deref());
                        let hc = B::seen(&bot, (tk.x + v[0], tk.y, tk.z + v[2]));
                        (f, hc, pure::fx2(bot.act.body.entity.yaw))
                    };
                    dx.say(&format!(
                        "[bed] {name} {} facing {}: {}; head cell had {}, has {}; {}; yaw before {}, after {yaw}; bodies in the cell {}; from {},{},{}",
                        tk.k,
                        f.unwrap_or_else(|| "undefined".into()),
                        why_s(&hr.1),
                        d.head,
                        hc.map_or("?".into(), |h| h.name),
                        d.way,
                        d.yaw,
                        d.bodies,
                        d.at.0,
                        d.at.1,
                        d.at.2
                    ));
                }
            }
        }
    }
    let snapshot: Vec<Done> = results.clone();
    for r in snapshot {
        if !r.ok || r.tk.kind != Kind::Place || dx.is(cancel) {
            continue;
        }
        let goals = dx.crew.job().closed_goals(&r.tk);
        for g in goals {
            let ct = dx.crew.job().contents_task(g);
            let c = set_contents(dx, mv, &ct).await;
            if c.ok {
                results.push(c);
                stat_add(&mut dx.crew.job(), "contentsAtPlace", 1.0);
            }
        }
    }
    // (TASK-092, A2) the scaffolds this batch's blocks stood on are released now, while the bot is still at the stance that reached
    // them: released only when the job took the results, they were left to a crew that often had no stance for them (45,-26,12 for a
    // dispenser, parked to the end)
    {
        let served: Vec<String> = {
            let bot = dx.io.bot();
            let job = dx.crew.job();
            results
                .iter()
                .filter(|r| r.ok && r.tk.kind == Kind::Place && holds(&job, &bot, &r.tk).0)
                .map(|r| r.tk.k.clone())
                .collect()
        };
        for k in served {
            dx.crew.job().scaffold_served(&k, "its block stands");
        }
    }
    super::temps::unscaffold(dx, mv).await;
    results
}

/// `/no plan \((nodes|time)/`
fn no_plan_nodes_time(w: &str) -> bool {
    w.contains("no plan (nodes") || w.contains("no plan (time")
}

/// `String(s).slice(0, n)` (UTF-16 units as JS; the texts here are ASCII).
pub fn head(s: &str, n: usize) -> String {
    crate::build::job::head(s, n)
}

/// `underCrew(...) || onRouteOfOther(...)` for cell c now.
pub fn crew_or_route(dx: &Dx, c: Cell) -> bool {
    let bot = dx.io.bot();
    let job = dx.crew.job();
    let crew = B::crew_at(&bot, &|n| job.bots.has(&n.to_string()));
    pure::under_crew(&crew, c.0, c.1, c.2) || on_route_of_other(&job, &dx.name, c, bot.act.at.wall)
}
/// `underCrew(job, bot, ...)` now.
pub fn under_crew(dx: &Dx, c: Cell) -> bool {
    let bot = dx.io.bot();
    let job = dx.crew.job();
    let crew = B::crew_at(&bot, &|n| job.bots.has(&n.to_string()));
    pure::under_crew(&crew, c.0, c.1, c.2)
}

/// `closesIn(job, bot, c)` now.
pub fn closes_in(dx: &Dx, c: Cell) -> bool {
    let bot = dx.io.bot();
    let job = dx.crew.job();
    let crew = B::crew_at(&bot, &|n| job.bots.has(&n.to_string()));
    let b = pure::Bx {
        x: job.t.bx[0],
        y: job.t.bx[1],
        z: job.t.bx[2],
        sx: job.t.size[0],
        sy: job.t.size[1],
        sz: job.t.size[2],
    };
    let me = B::feet(&bot);
    drop(job);
    let mut l = B::BotLook::new(&bot);
    pure::closes_in(&mut l, b, me, &crew, c)
}

/// The placed temporary blocks within one cell of tk whose removal would change the shape of `wn` there (the wire / pane checks).
fn temp_shape_near(dx: &Dx, tk: &Task, wn: &str) -> usize {
    let bot = dx.io.bot();
    let job = dx.crew.job();
    let mut l = B::BotLook::new(&bot);
    let mut at = |x: i32, y: i32, z: i32| {
        if (x, y, z) == (tk.x, tk.y, tk.z) {
            return Some(wn.to_string());
        }
        l.blk(x, y, z).map(|b| b.name)
    };
    let mut n = 0;
    for ddx in -1..=1 {
        for ddy in -1..=1 {
            for ddz in -1..=1 {
                if let Some(e) = job.f.ledger.get((tk.x + ddx, tk.y + ddy, tk.z + ddz)) {
                    if e.state == crate::build::ledger::State::Placed
                        && crate::build::facts::touches_shape(&mut at, e.c.0, e.c.1, e.c.2)
                            .is_some()
                    {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

/// `setContents(job, name, bot, mv, tk)`: a container's goal set from where the bot stands (the action layer's set_contents).
pub async fn set_contents(dx: &Dx, mv: &mut Mover<DriveHooks>, tk: &Task) -> Done {
    mv.hold_nothing().await;
    let g = {
        let job = dx.crew.job();
        tk.goal.and_then(|i| job.t.contents.get(i).cloned())
    };
    let (slots, count, item) = match &g {
        Some(g) => (g.slots.clone(), g.count, g.item.clone()),
        None => (Vec::new(), 0.0, String::new()),
    };
    let args = j::o(vec![
        ("x", j::i(i64::from(tk.x))),
        ("y", j::i(i64::from(tk.y))),
        ("z", j::i(i64::from(tk.z))),
        (
            "contents",
            j::a(
                slots
                    .iter()
                    .map(|s| {
                        j::o(vec![
                            ("slot", j::n(s.slot)),
                            ("item", j::s(&s.item)),
                            ("count", j::n(s.count)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    let r = crate::skills::execute(
        dx.io.clone(),
        dx.rules.clone(),
        "set_contents",
        &args,
        crate::skills::ExecOpts {
            atomic: true,
            ..crate::skills::ExecOpts::default()
        },
    )
    .await;
    let reason = r.reason.map_or("undefined", |x| x.as_str());
    if !r.ok {
        let n = {
            let mut ds = dx.crew.ds();
            ds.contents_log += 1.0;
            ds.contents_log
        };
        if n <= 40.0 {
            let d = if r.detail.is_null() {
                Json::Obj(Vec::new())
            } else {
                r.detail.clone()
            };
            dx.say(&format!(
                "{}: contents of {},{},{} ({} {}): {reason} {}",
                dx.name,
                tk.x,
                tk.y,
                tk.z,
                js::num_str(count),
                item,
                head(&d.to_string(), 200)
            ));
        }
    }
    if r.ok {
        Done {
            tk: tk.clone(),
            ok: true,
            why: None,
        }
    } else {
        Done {
            tk: tk.clone(),
            ok: false,
            why: Some(format!("set_contents: {reason}")),
        }
    }
}

/// `pour(job, bot, mv, L)`: the bucket's ray through cell L onto a full neighbour's face.
pub async fn pour(dx: &Dx, mv: &mut Mover<DriveHooks>, l: &Task) -> bool {
    let item = dx.crew.job().recipe(l).and_then(|r| r.item);
    let Some(item) = item else { return false };
    if !mv.hold(&item).await {
        return false;
    }
    let target = {
        let bot = dx.io.bot();
        let w = place::BotWorld::new(
            super::hooks::Bw(crate::build::mover::bot_world(&bot)),
            &bot.kit.reg,
        );
        let b = B::pos(&bot);
        let eye = [b[0], b[1] + 1.62, b[2]];
        let mut out = None;
        for (_, v) in VEC {
            let n = [l.x + v[0], l.y + v[1], l.z + v[2]];
            let nb = place::PlaceWorld::block(&w, n[0], n[1], n[2]);
            if !place::full(nb.as_deref()) {
                continue;
            }
            let hit = [
                f64::from(n[0]) + 0.5 - f64::from(v[0]) * 0.499,
                f64::from(n[1]) + 0.5 - f64::from(v[1]) * 0.499,
                f64::from(n[2]) + 0.5 - f64::from(v[2]) * 0.499,
            ];
            if js::hypot3(hit[0] - eye[0], hit[1] - eye[1], hit[2] - eye[2]) > 4.4 {
                continue;
            }
            let ray = place::ray_first(&w, eye, hit);
            let Some(ray) = ray else { continue };
            if ray.unknown || ray.cell != n || ray.prev != Some([l.x, l.y, l.z]) {
                continue;
            }
            out = Some(hit);
            break;
        }
        out
    };
    let Some(hit) = target else { return false };
    mv.look_at_point(hit).await;
    dx.io.bot().activate_item();
    dx.sleep(80.0, "other: drive sleep").await;
    dx.io.bot().deactivate_item();
    dx.sleep(400.0, "other: drive sleep").await;
    true
}

/// `noteClear(job, name, bot, tk, h)`: a clear task digs a block of the build's own kind.
pub fn note_clear(dx: &Dx, tk: &Task, h: &St) {
    let hn = S::bare(&h.name).to_string();
    if !dx.crew.builds_with(&hn) {
        return;
    }
    let back = {
        let bot = dx.io.bot();
        let items: Vec<crate::client::inv::Item> = bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i.clone())
            .collect();
        matches!(
            dx.crew.recover.get_back(&bot.kit.reg, &items, &hn, &hn),
            crate::build::recover::Back::Ok(_)
        )
    };
    let mut job = dx.crew.job();
    let wn = want_of(&job, tk).map_or("outside".to_string(), |w| S::bare(&w.name).to_string());
    stat_bump(&mut job, "clears", &format!("{hn}>{wn}"), 1.0);
    if !back {
        let v = job.lost.get(&hn).copied().unwrap_or(0.0);
        job.lost.set(hn.clone(), v + 1.0);
    }
    drop(job);
    let n = {
        let mut ds = dx.crew.ds();
        ds.clear_log += 1.0;
        ds.clear_log
    };
    if n <= 40.0 {
        dx.say(&format!(
            "{}: clears {hn} from {} (wants {wn}){}{}",
            dx.name,
            tk.k,
            if back { "" } else { ", not got back" },
            tk.stage_as
                .map_or(String::new(), |s| format!(" [{}]", s.name()))
        ));
    }
}

/// `unblockDig(job, name, bot, mv, tk, h)`: a built block dug out with the tool that gives it back, then its drop picked up.
pub async fn unblock_dig(dx: &Dx, mv: &mut Mover<DriveHooks>, tk: &Task, h: &St) -> bool {
    let item = dx.crew.job().recipe(tk).and_then(|r| r.item);
    let (rc_ok, tool, rc_why): (bool, DigTool, String) = match &item {
        None => (false, DigTool::Auto, "no item".into()),
        Some(it) => {
            let bot = dx.io.bot();
            let pairs: Vec<(usize, crate::client::inv::Item)> = bot
                .inv
                .inventory
                .items()
                .into_iter()
                .map(|(s, i)| (s, i.clone()))
                .collect();
            let items: Vec<crate::client::inv::Item> = pairs.iter().map(|p| p.1.clone()).collect();
            match dx.crew.recover.get_back(&bot.kit.reg, &items, &h.name, it) {
                crate::build::recover::Back::Ok(Some(t)) => {
                    let i = items.iter().position(|x| std::ptr::eq(x, t)).unwrap_or(0);
                    (true, DigTool::Slot(pairs[i].0 as i64), String::new())
                }
                crate::build::recover::Back::Ok(None) => (true, DigTool::Hand, String::new()),
                crate::build::recover::Back::No(w) => (false, DigTool::Auto, w),
            }
        }
    };
    let tool_name = match tool {
        DigTool::Slot(s) => {
            let bot = dx.io.bot();
            bot.inv
                .inventory
                .items()
                .into_iter()
                .find(|(sl, _)| *sl as i64 == s)
                .map_or("?".into(), |(_, i)| i.name.to_string())
        }
        _ => "the hand".into(),
    };
    let before = item
        .as_ref()
        .map_or(0.0, |it| pure::get_count(&dx.hands.carried(), it));
    let ok = mv
        .dig(tk.cell(), if rc_ok { tool } else { DigTool::Auto })
        .await;
    let Some(item) = item else { return ok };
    if !ok {
        return ok;
    }
    let has = |dx: &Dx| pure::get_count(&dx.hands.carried(), &item) > before;
    let mut i = 0;
    while i < 12 && !has(dx) {
        dx.sleep(150.0, "other: drive sleep").await;
        i += 1;
    }
    let mut k = 0;
    while k < 2 && !has(dx) {
        let drop = {
            let bot = dx.io.bot();
            let p = B::pos(&bot);
            let mut l: Vec<[f64; 3]> = B::item_entities(&bot)
                .into_iter()
                .map(|e| e.1)
                .filter(|q| {
                    js::hypot3(
                        q[0] - (f64::from(tk.x) + 0.5),
                        q[1] - f64::from(tk.y),
                        q[2] - (f64::from(tk.z) + 0.5),
                    ) < 4.0
                })
                .collect();
            l.sort_by(|a, b| {
                crate::build::job::js_cmp(
                    js::hypot3(a[0] - p[0], a[1] - p[1], a[2] - p[2])
                        - js::hypot3(b[0] - p[0], b[1] - p[1], b[2] - p[2]),
                )
            });
            l.first().copied()
        };
        let Some(d) = drop else { break };
        let c = [
            d[0].floor() as i32,
            (d[1] + 0.2).floor() as i32,
            d[2].floor() as i32,
        ];
        let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
            (x - c[0]).abs() <= 1 && (z - c[2]).abs() <= 1 && y >= c[1] - 1 && y <= c[1]
        });
        mv.goto(
            c,
            GotoOpts {
                goal: Some(&mut *g),
                max_nodes: 2000.0,
                tries: 1,
                ..GotoOpts::default()
            },
        )
        .await;
        let mut i = 0;
        while i < 10 && !has(dx) {
            dx.sleep(150.0, "other: drive sleep").await;
            i += 1;
        }
        k += 1;
    }
    let back = has(dx);
    let lost_now = {
        let mut job = dx.crew.job();
        let v = job.lost.get(&item).copied().unwrap_or(0.0);
        if !back && tk.loses.is_none() {
            job.lost.set(item.clone(), v + 1.0);
        } else if back && tk.loses.is_some() {
            job.lost.set(item.clone(), (v - 1.0).max(0.0));
        }
        job.lost.get(&item).copied().unwrap_or(0.0)
    };
    dx.say(&format!(
        "{}: unblock dug {} at {} with {}: {}",
        dx.name,
        S::bare(&h.name),
        tk.k,
        if rc_ok {
            tool_name
        } else {
            format!("the best tool ({rc_why})")
        },
        if back {
            "got it back".to_string()
        } else {
            format!("not got back ({item} lost {})", js::num_str(lost_now))
        }
    ));
    ok
}
