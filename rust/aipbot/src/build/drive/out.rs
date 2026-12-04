//! drive.js's ways out: `unwedge`, `escape`, `outMover`, `evacuate`, `edgeOf`, and `tell` / `untell` (why a bot is not working, in chat).

use super::bot as B;
use super::hooks::{view_of, Bw, DriveHooks};
use super::pure;
use super::{chat_off, lk, stat_add, Dx, Tok, COST_LAVA};
use crate::bot::Bot;
use crate::build::facts::{container, unbreakable};
use crate::build::job::BotRec;
use crate::build::ledger::Cell;
use crate::build::mover::plan::{GoalCx, PathNode};
use crate::build::mover::{bot_world, kind_name, DigTool, GotoOpts, Mover, MoverHooks, MoverRef};
use crate::build::recover::Back;
use crate::build::state::{self as S, St};
use crate::work::js;
use aipcore::crew::rule;
use aipcore::world::{Rules, World};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// `tell(job, name, bot, state, detail, force)`: why a bot is not working, said in the game's chat (BUILD_CHAT=0: off).
pub fn tell(dx: &Dx, state: &str, detail: &str, force: bool) {
    if chat_off() {
        return;
    }
    let now = dx.now();
    {
        let mut ds = dx.crew.ds();
        let prev = ds.told.get(&dx.name).cloned();
        if !force {
            if let Some((ps, pat)) = &prev {
                if ps == state && now - pat < 120000.0 {
                    return;
                }
                if now - pat < 8000.0 {
                    return;
                }
            }
        }
        ds.told.set(dx.name.clone(), (state.to_string(), now));
    }
    let msg: String = format!("[{state}] {detail}")
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let msg = crate::build::job::head(&msg, 240);
    B::chat(&mut dx.io.bot(), &msg);
}
/// `untell(job, name)`
pub fn untell(dx: &Dx) {
    dx.crew.ds().told.delete(&dx.name);
}

/// `unwedge(job, name, bot, mv)`: the cells round the head dug out, then a jump.
pub async fn unwedge(dx: &Dx, mv: &mut Mover<DriveHooks>) {
    let f = B::feet(&dx.io.bot());
    let mut dug: Vec<String> = Vec::new();
    stat_add(&mut dx.crew.job(), "unwedged", 1.0);
    for d in [
        [0, 1, 0],
        [0, 2, 0],
        [1, 1, 0],
        [-1, 1, 0],
        [0, 1, 1],
        [0, 1, -1],
        [1, 0, 0],
        [-1, 0, 0],
        [0, 0, 1],
        [0, 0, -1],
    ] {
        let c = (f.0 + d[0], f.1 + d[1], f.2 + d[2]);
        let b = {
            let bot = dx.io.bot();
            let b = B::block_at(&bot, c);
            let wet = pure::holds_fluid(&mut B::BotLook::new(&bot), c.0, c.1, c.2);
            match b {
                Some(b) if b.block_box && !unbreakable(&b.name) && !container(&b.name) && !wet => {
                    Some(b)
                }
                _ => None,
            }
        };
        let Some(b) = b else { continue };
        if d[1] == 0 && dug.len() >= 2 {
            break;
        }
        if mv.dig([c.0, c.1, c.2], DigTool::Auto).await {
            dug.push(format!("{}@{},{},{}", b.name, c.0, c.1, c.2));
        }
    }
    dx.io
        .bot()
        .set_control(crate::act::physics::Key::Jump, true);
    dx.sleep(400.0, "other: drive sleep").await;
    dx.io
        .bot()
        .set_control(crate::act::physics::Key::Jump, false);
    dx.sleep(400.0, "other: drive sleep").await;
    let (og, now) = {
        let bot = dx.io.bot();
        (B::on_ground(&bot), B::feet(&bot))
    };
    dx.say(&format!(
        "{}: wedged at {} {} {} (off the ground, no progress): dug {}; now {} at {} {} {}",
        dx.name,
        f.0,
        f.1,
        f.2,
        if dug.is_empty() {
            "nothing".into()
        } else {
            dug.join(" ")
        },
        if og { "on the ground" } else { "still off it" },
        now.0,
        now.1,
        now.2
    ));
    tell(
        dx,
        "stuck",
        &format!(
            "wedged at {} {} {}: dug {} cells round the head",
            f.0,
            f.1,
            f.2,
            dug.len()
        ),
        false,
    );
}

/// The mover of a way out (`outMover`): canDig through the build only where the crew gets the block back or the supply holds a spare
/// (`strict`), else any block; every built block it digs is counted (stats.digOut, job.lost).
#[derive(Clone)]
pub struct OutHooks {
    pub inner: DriveHooks,
    pub strict: bool,
    /// the cells' blocks as canDig saw them (the dig's report reads the block before it was dug)
    seen: Arc<Mutex<HashMap<Cell, St>>>,
}

struct OutRules<'a> {
    bot: &'a Bot,
    job: &'a crate::build::job::BuildJob,
    crew: &'a super::Crew,
    strict: bool,
    w: Bw<'a>,
    seen: &'a Mutex<HashMap<Cell, St>>,
}
/// `built(x, y, z, blk)`: a cell of the box that holds what the blueprint wants.
fn built(job: &crate::build::job::BuildJob, c: Cell, h: &St) -> bool {
    job.t.inside(c.0, c.1, c.2)
        && !job.t.is_air(job.t.idx(c.0, c.1, c.2))
        && job.t.at(c.0, c.1, c.2).is_some_and(|w| S::matches(w, h))
}
fn item_of(job: &crate::build::job::BuildJob, c: Cell) -> Option<String> {
    if !job.t.inside(c.0, c.1, c.2) {
        return None;
    }
    job.t
        .recipe_at(job.t.idx(c.0, c.1, c.2))
        .and_then(|r| r.item.clone())
}
fn get_back(crew: &super::Crew, bot: &Bot, block: &str, item: &str) -> bool {
    let items: Vec<crate::client::inv::Item> = bot
        .inv
        .inventory
        .items()
        .into_iter()
        .map(|(_, i)| i.clone())
        .collect();
    matches!(
        crew.recover.get_back(&bot.kit.reg, &items, block, item),
        Back::Ok(_)
    )
}
impl Rules for OutRules<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        if k != rule::CAN_DIG {
            return 0.0;
        }
        let Some(s) = self.w.state(x, y, z) else {
            return 0.0;
        };
        let h = crate::build::facts::seen_of(&self.bot.kit.reg, s);
        lk(self.seen).insert((x, y, z), h.clone());
        if unbreakable(&h.name) || container(&h.name) {
            return 0.0;
        }
        let mut l = B::BotLook::new(self.bot);
        if pure::holds_fluid(&mut l, x, y, z) {
            return 0.0;
        }
        // (TASK-090) never out through the target's scaffolding column: everything over the dug cell pops
        if self
            .job
            .f
            .scaffold_cols
            .iter()
            .any(|c| c.x == x && c.z == z && (c.y0..=c.y1).contains(&y))
        {
            return 0.0;
        }
        if !self.strict || !built(self.job, (x, y, z), &h) {
            return 1.0;
        }
        let ok = match item_of(self.job, (x, y, z)) {
            None => true,
            Some(it) => {
                get_back(self.crew, self.bot, &h.name, &it) || self.job.spare_of(&it) >= 1.0
            }
        };
        if ok {
            1.0
        } else {
            0.0
        }
    }
}

impl MoverHooks for OutHooks {
    fn rules(&self, bot: &Bot, _me: &MoverRef<'_>, f: &mut dyn FnMut(&mut dyn Rules)) {
        let job = self.inner.crew.job();
        let mut r = OutRules {
            bot,
            job: &job,
            crew: &self.inner.crew,
            strict: self.strict,
            w: Bw(bot_world(bot)),
            seen: &self.seen,
        };
        f(&mut r);
    }
    fn mask(&self) -> u32 {
        1 << rule::CAN_DIG
    }
    fn temp(&self, bot: &Bot) -> Option<String> {
        self.inner.temp(bot)
    }
    fn own_temp(&self, _bot: &Bot, _c: Cell) -> Option<bool> {
        None
    }
    fn own_pillar(&self, _bot: &Bot, _c: Cell) -> Option<bool> {
        None
    }
    fn is_temp(&self, _bot: &Bot, _c: Cell) -> Option<bool> {
        None
    }
    fn may_dig(&self, _bot: &Bot, _c: Cell) -> Option<bool> {
        None
    }
    fn build_block(&self, _bot: &Bot, _c: Cell) -> Option<String> {
        None
    }
    fn on_temp(&mut self, bot: &Bot, c: Cell, how: &str, item: &str) {
        self.inner.on_temp(bot, c, how, item);
    }
    fn on_untemp(&mut self, bot: &Bot, c: Cell) {
        self.inner.on_untemp(bot, c);
    }
    fn on_dug(&mut self, bot: &Bot, c: Cell, name: &str) {
        let h = lk(&self.seen)
            .get(&c)
            .cloned()
            .unwrap_or_else(|| St::new(name, Vec::new()));
        let (is_built, it) = {
            let job = self.inner.crew.job();
            let b = built(&job, c, &h);
            (b, if b { item_of(&job, c) } else { None })
        };
        let back = match (&it, is_built) {
            (Some(it), true) => get_back(&self.inner.crew, bot, name, it),
            _ => true,
        };
        if is_built {
            let n = S::bare(name).to_string();
            let mut job = self.inner.crew.job();
            super::stat_bump(&mut job, "digOut", "dug", 1.0);
            let mut names = match job.stats.get(&"digOutNames".to_string()) {
                Some(crate::proto::json::Json::Obj(v)) => v.clone(),
                _ => Vec::new(),
            };
            match names.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 = crate::proto::json::Json::Num(e.1.num().unwrap_or(0.0) + 1.0),
                None => names.push((n.clone(), crate::proto::json::Json::Num(1.0))),
            }
            job.stats
                .set("digOutNames".into(), crate::proto::json::Json::Obj(names));
            if back {
                super::stat_bump(&mut job, "digOut", "back", 1.0);
            } else {
                super::stat_bump(&mut job, "digOut", "lost", 1.0);
                if let Some(it) = &it {
                    let v = job.lost.get(it).copied().unwrap_or(0.0);
                    job.lost.set(it.clone(), v + 1.0);
                }
            }
            let spare = it.as_ref().map_or(f64::NAN, |i| job.spare_of(i));
            let line = format!(
                "{}: dug the built {n} at {},{},{} on the way out ({})",
                self.inner.name,
                c.0,
                c.1,
                c.2,
                if back {
                    "got back".to_string()
                } else {
                    format!(
                        "not got back: one of the {} spare {}",
                        js::num_str(spare + 1.0),
                        it.clone().unwrap_or_else(|| "undefined".into())
                    )
                }
            );
            job.say(&line);
        }
        self.inner.on_dug(bot, c, name);
    }
    fn on_temp_fail(&mut self, _bot: &Bot, _c: Cell, _why: &str) {}
    fn on_route(&mut self, _bot: &Bot, _route: &[PathNode]) {}
    fn on_route_done(&mut self, _bot: &Bot) {}
    fn on_pillar(&mut self, _bot: &Bot, _s: &PathNode) {}
    fn ways(
        &self,
        bot: &Bot,
        item: &str,
        c: [i32; 3],
        props: &[(String, String)],
        me: [i32; 3],
        sneak_always: bool,
    ) -> Option<crate::build::mover::Way> {
        self.inner.ways(bot, item, c, props, me, sneak_always)
    }
    fn log(&mut self, line: &str) {
        self.inner.log(line);
    }
}

/// `outMover(job, name, bot, mv, strict)`: its `mine` is the drive mover's (copied in here, back by [`out_goto`]).
pub fn out_mover(mv: &Mover<DriveHooks>, strict: bool) -> Mover<OutHooks> {
    let mut m = Mover::new(
        mv.io.clone(),
        OutHooks {
            inner: mv.hooks.clone(),
            strict,
            seen: Arc::new(Mutex::new(HashMap::new())),
        },
    );
    m.set_mine(mv.mine.clone());
    m
}

/// A walk of an out mover with the goal, its `mine` handed back to the drive's mover after it.
async fn out_goto(
    mv: &mut Mover<DriveHooks>,
    strict: bool,
    to: Cell,
    goal: &mut crate::build::mover::plan::Goal,
    cancel: &Tok,
    max_nodes: f64,
) -> crate::build::mover::GotoResult {
    let mut m = out_mover(mv, strict);
    let r = m
        .goto(
            [to.0, to.1, to.2],
            GotoOpts {
                goal: Some(goal),
                cancel: cancel.c.clone(),
                max_nodes,
                lava_cost: COST_LAVA,
                ..GotoOpts::default()
            },
        )
        .await;
    mv.set_mine(m.mine.clone());
    r
}

/// `escape(job, name, bot, mv, cancel, pocket)`: closed in, the bot breaks its way out sideways (or out of the pocket).
pub async fn escape(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    cancel: &Tok,
    pocket: Option<HashSet<Cell>>,
) -> bool {
    let f = B::feet(&dx.io.bot());
    dx.crew.job().inc("escapes");
    let mut goal: Box<crate::build::mover::plan::Goal> = match pocket {
        Some(p) => Box::new(move |_: &mut GoalCx<'_>, x, y, z| !p.contains(&(x, y, z))),
        None => Box::new(move |_: &mut GoalCx<'_>, x, y, z| {
            js::hypot2(f64::from(x - f.0), f64::from(z - f.2)) >= 3.0 && (y - f.1).abs() <= 2
        }),
    };
    let mut r = out_goto(mv, true, f, &mut *goal, cancel, 20000.0).await;
    if !r.ok && !dx.is(cancel) {
        r = out_goto(mv, false, f, &mut *goal, cancel, 20000.0).await;
    }
    let why = super::work::why_s(&r.why);
    dx.say(&format!(
        "{}: closed in at {} {} {}: {}",
        dx.name,
        f.0,
        f.1,
        f.2,
        if r.ok {
            "out".to_string()
        } else {
            format!("no way out ({why})")
        }
    ));
    if !r.ok {
        tell(
            dx,
            "stuck",
            &format!(
                "closed in at {} {} {}, no way out ({})",
                f.0,
                f.1,
                f.2,
                crate::build::job::head(&why, 80)
            ),
            false,
        );
    }
    r.ok
}

/// `evacuate(job, name, bot, mv, cancel, why)`: off the site, through the build if need be, then a rest.
pub async fn evacuate(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok, why: &str) -> bool {
    let f = B::feet(&dx.io.bot());
    let b = {
        let mut job = dx.crew.job();
        job.leave(&dx.name);
        job.bot_set(
            &dx.name,
            BotRec {
                station: None,
                pos: Some(f),
            },
        );
        stat_add(&mut job, "evacuations", 1.0);
        (job.t.bx, job.t.size)
    };
    dx.say(&format!(
        "{}: evacuated from {} {} {}: {why}",
        dx.name, f.0, f.1, f.2
    ));
    tell(
        dx,
        "evacuate",
        &format!("{why}; leaving the site from {} {} {}", f.0, f.1, f.2),
        true,
    );
    let (bx, sz) = b;
    let out = move |x: i32, z: i32| {
        x < bx[0] - 1 || x > bx[0] + sz[0] || z < bx[2] - 1 || z > bx[2] + sz[2]
    };
    let nearest = (
        f.0.max(bx[0] - 3).min(bx[0] + sz[0] + 2),
        f.1,
        f.2.max(bx[2] - 3).min(bx[2] + sz[2] + 2),
    );
    let mut goal: Box<crate::build::mover::plan::Goal> =
        Box::new(move |_: &mut GoalCx<'_>, x, _y, z| out(x, z));
    let mut r = out_goto(mv, true, nearest, &mut *goal, cancel, 30000.0).await;
    if !r.ok && !dx.is(cancel) {
        r = out_goto(mv, false, nearest, &mut *goal, cancel, 30000.0).await;
    }
    dx.say(&format!(
        "{}: evacuation {}",
        dx.name,
        if r.ok {
            "done".to_string()
        } else {
            format!("failed ({})", super::work::why_s(&r.why))
        }
    ));
    dx.sleep(15000.0, "other: after an evacuation").await;
    r.ok
}

/// `edgeOf(mv, cells)`: what bounds a region, by kind (the log).
pub fn edge_of(mv: &mut Mover<DriveHooks>, cells: &HashSet<Cell>) -> String {
    let mut sorted: Vec<&Cell> = cells.iter().collect();
    sorted.sort();
    view_of(mv, |v| {
        let mut by: Vec<(String, f64)> = Vec::new();
        let mut n = 0;
        for &&(x, y, z) in &sorted {
            if n > 4000 {
                break;
            }
            for d in [
                [1, 0, 0],
                [-1, 0, 0],
                [0, 0, 1],
                [0, 0, -1],
                [0, 1, 0],
                [0, -1, 0],
            ] {
                let q = (x + d[0], y + d[1], z + d[2]);
                if cells.contains(&q) {
                    continue;
                }
                n += 1;
                let kd = v.kind(q.0, q.1, q.2);
                let nm = v.name_or(q.0, q.1, q.2);
                let keep = kd == aipcore::crew::Kind::Solid && !v.diggable(q.0, q.1, q.2);
                let lava = v.near_lava(q.0, q.1, q.2);
                let w = format!(
                    "{}:{nm}{}{}",
                    kind_name(kd),
                    if keep { "(keep)" } else { "" },
                    if lava { "(lava)" } else { "" }
                );
                crate::work::ordmap::bump(&mut by, &w, 1.0);
            }
        }
        by.sort_by(|a, b| crate::build::job::js_cmp(b.1 - a.1));
        by.truncate(10);
        let arr: Vec<crate::proto::json::Json> = by
            .into_iter()
            .map(|(k, n)| {
                crate::proto::json::Json::Arr(vec![
                    crate::proto::json::Json::Str(k),
                    crate::proto::json::Json::Num(n),
                ])
            })
            .collect();
        crate::proto::json::Json::Arr(arr).to_string()
    })
}
