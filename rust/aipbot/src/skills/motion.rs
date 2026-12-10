//! src/skills/motion.js: walking and aiming built from frames (steer with yaw, hold forward, jump onto a step, sprint on straight runs),
//! shared by every command that has to get somewhere or look at something.
//!
//! JS keeps `const pos = bot.entity.position` across awaits; the physics replaces that object every tick (prismarine-physics `apply`), so
//! such a binding holds the values of the moment it was made. The port copies them at the same places.

use super::geometry::{
    aim_points, angle_diff, look_angles, Aim, BLOCK_REACH, ENTITY_REACH, EYE, V3,
};
use super::planner::{self, kind_name, move_name, node_kind, Node, PlanGoal};
use super::runner::{err, fail, j, r2, Ctx, Me, Reason, R};
use super::world::{standable, Wv, K};
use crate::act::inputs::{Frame, Hit, Inputs};
use crate::act::jsmath::atan2;
use crate::proto::json::Json;
use aipcore::jsmath::{hypot, hypot2};
use aipcore::walk::{Mv, NK};

pub const STUCK_TICKS: i64 = 30;
pub const MAX_REPLANS: u32 = 5;
pub const LOOKAHEAD: usize = 8;
/// Aim only at points this far inside the reach (motion.js AIM_REACH).
pub const AIM_REACH: f64 = BLOCK_REACH - 0.3;

/// motion.js `feetCell`: +0.2 so that near-full ground (mud) puts the feet in the cell above it.
pub fn feet_cell(p: V3) -> [i32; 3] {
    [
        p[0].floor() as i32,
        (p[1] + 0.2).floor() as i32,
        p[2].floor() as i32,
    ]
}
pub fn centre(c: [i32; 3]) -> V3 {
    [
        f64::from(c[0]) + 0.5,
        f64::from(c[1]),
        f64::from(c[2]) + 0.5,
    ]
}
pub fn hdist(a: V3, b: V3) -> f64 {
    hypot2(a[0] - b[0], a[2] - b[2])
}
pub fn eye_of(c: [i32; 3]) -> V3 {
    [
        f64::from(c[0]) + 0.5,
        f64::from(c[1]) + EYE,
        f64::from(c[2]) + 0.5,
    ]
}
/// The yaw that looks from `p` toward `t` (`Math.atan2(-(t.x - p.x), -(t.z - p.z))`).
pub fn yaw_to(p: V3, t: V3) -> f64 {
    atan2(-(t[0] - p[0]), -(t[2] - p[2]))
}

/// motion.js `clearLine`: a body (half-width 0.3) walking straight from p to q at height y stays on standable cells.
pub fn clear_line(w: &mut Wv, p: V3, q: V3, y: i32) -> bool {
    let n = (hdist(p, q) / 0.25).ceil();
    let mut i = 0.0;
    while i <= n {
        let x = p[0] + ((q[0] - p[0]) * i) / n;
        let z = p[2] + ((q[2] - p[2]) * i) / n;
        for (ox, oz) in [(-0.3, -0.3), (0.3, -0.3), (-0.3, 0.3), (0.3, 0.3)] {
            if !standable(w, js_floor(x + ox), y, js_floor(z + oz)) {
                return false;
            }
        }
        i += 1.0;
    }
    true
}

/// `Math.floor` into a cell coordinate as the JS chunk reads use it (NaN reads as 0: `NaN >> 4` and `NaN & 15` are 0).
pub fn js_floor(v: f64) -> i32 {
    v.floor() as i32
}

/// motion.js `supportCell`: the standable cell among the columns under the body's box at its feet level, nearest its centre.
pub fn support_cell(w: &mut Wv, pos: V3) -> Option<[i32; 3]> {
    let y = (pos[1] + 0.2).floor() as i32;
    let mut out: Vec<[i32; 3]> = Vec::new();
    for cx in [
        (pos[0] - 0.3 + 1e-4).floor() as i32,
        (pos[0] + 0.3 - 1e-4).floor() as i32,
    ] {
        for cz in [
            (pos[2] - 0.3 + 1e-4).floor() as i32,
            (pos[2] + 0.3 - 1e-4).floor() as i32,
        ] {
            if !out.iter().any(|c| c[0] == cx && c[2] == cz) && standable(w, cx, y, cz) {
                out.push([cx, y, cz]);
            }
        }
    }
    out.sort_by(|a, b| {
        hdist(pos, centre(*a))
            .partial_cmp(&hdist(pos, centre(*b)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.first().copied()
}

/// motion.js `stepOffCell`.
pub fn step_off_cell(w: &mut Wv, c: [i32; 3]) -> Option<[i32; 3]> {
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        for dy in [0, -1, 1] {
            let (x, y, z) = (c[0] + dx, c[1] + dy, c[2] + dz);
            if w.kind_at(x, y, z) == K::Air
                && w.kind_at(x, y + 1, z) == K::Air
                && w.kind_at(x, y - 1, z) == K::Solid
            {
                return Some([x, y, z]);
            }
        }
    }
    None
}

/// The bot stands on the ground at the level of `last` but its feet cell is another one, within a step of `last`'s centre: it is on
/// the edge of `last`'s floor (unit B1).
pub fn onto_goal_node(pos: V3, cell: [i32; 3], last: [i32; 3], on_ground: bool) -> bool {
    on_ground && cell != last && cell[1] == last[1] && hdist(pos, centre(last)) < 1.0
}

fn on_node(n: &Node, c: [i32; 3]) -> bool {
    n.cell() == c || (n.kind == NK::Swim && n.x == c[0] && n.z == c[2] && (n.y - c[1]).abs() <= 1)
}

/// motion.js `cellGoal`.
pub struct CellGoal {
    pub t: [i32; 3],
    pub swim: bool,
}
impl PlanGoal for CellGoal {
    fn is_goal(&mut self, _: &mut Wv, c: [i32; 3]) -> bool {
        let t = self.t;
        c == t || (self.swim && c[0] == t[0] && c[2] == t[2] && (c[1] - t[1]).abs() <= 1)
    }
    fn h(&mut self, _: &mut Wv, c: [i32; 3]) -> f64 {
        hypot2(f64::from(c[0] - self.t[0]), f64::from(c[2] - self.t[2]))
            + 0.5 * f64::from((c[1] - self.t[1]).abs())
    }
    fn native(&self) -> Option<([i32; 3], bool)> {
        Some((self.t, self.swim))
    }
}

/// motion.js `reachGoal`: a standing cell from which some point of the block at `cell` is visible within `reach`; `ok` can veto cells.
pub struct ReachGoal {
    pub cell: [i32; 3],
    pub reach: f64,
    pub face: Option<i32>,
    pub ok: Box<dyn Fn([i32; 3]) -> bool + Send>,
}
impl ReachGoal {
    fn dist(&self, c: [i32; 3]) -> f64 {
        let t = [
            f64::from(self.cell[0]) + 0.5,
            f64::from(self.cell[1]) + 0.5,
            f64::from(self.cell[2]) + 0.5,
        ];
        hypot([
            f64::from(c[0]) + 0.5 - t[0],
            f64::from(c[1]) + EYE - t[1],
            f64::from(c[2]) + 0.5 - t[2],
        ])
    }
}
impl PlanGoal for ReachGoal {
    fn is_goal(&mut self, w: &mut Wv, c: [i32; 3]) -> bool {
        self.dist(c) <= self.reach + 0.9
            && (self.ok)(c)
            && !aim_points(eye_of(c), self.cell, w, self.reach, self.face, 1).is_empty()
    }
    fn h(&mut self, _: &mut Wv, c: [i32; 3]) -> f64 {
        aipcore::jsmath::max(0.0, self.dist(c) - self.reach)
    }
}

/// A goal predicate over the world view.
pub type IsGoal = Box<dyn FnMut(&mut Wv, [i32; 3]) -> bool + Send>;
/// A goal estimate over the world view.
pub type Estimate = Box<dyn FnMut(&mut Wv, [i32; 3]) -> f64 + Send>;
/// `goal.abort()`
pub type Abort = Box<dyn FnMut(&mut Ctx) -> bool + Send>;

/// A goal from two closures (pickup's item goal, attack's chase, place's support goals).
pub struct FnGoal {
    pub is_goal: IsGoal,
    pub h: Estimate,
}
impl PlanGoal for FnGoal {
    fn is_goal(&mut self, w: &mut Wv, c: [i32; 3]) -> bool {
        (self.is_goal)(w, c)
    }
    fn h(&mut self, w: &mut Wv, c: [i32; 3]) -> f64 {
        (self.h)(w, c)
    }
}

/// motion.js `follow`'s goal: {isGoal, h, label, settle, maxNodes, abort}.
pub struct Goal {
    pub pg: Box<dyn PlanGoal + Send>,
    pub label: String,
    pub settle: bool,
    pub max_nodes: Option<f64>,
    pub abort: Option<Abort>,
}

impl Goal {
    pub fn new(pg: impl PlanGoal + Send + 'static, label: &str) -> Goal {
        Goal {
            pg: Box::new(pg),
            label: label.to_string(),
            settle: false,
            max_nodes: None,
            abort: None,
        }
    }
    fn is_goal(&mut self, cx: &Ctx, c: [i32; 3]) -> bool {
        let pg = &mut self.pg;
        cx.world(|w| pg.is_goal(w, c))
    }
}

/// motion.js `cellGoal(t, label, {swim})` with `settle: true`.
pub fn cell_goal(t: [i32; 3], label: &str, swim: bool) -> Goal {
    Goal {
        settle: true,
        ..Goal::new(CellGoal { t, swim }, label)
    }
}

fn node_json(n: &Node) -> Json {
    j::o(vec![
        ("x", j::i(n.x.into())),
        ("y", j::i(n.y.into())),
        ("z", j::i(n.z.into())),
        ("kind", j::s(kind_name(n.kind))),
        ("move", j::s(move_name(n.mv))),
    ])
}

/// motion.js `openDrops`: the columns of the path's planned drops deeper than the fall guard's limit, opened on top of what is open.
pub fn open_drops(cx: &Ctx, path: &[Node]) -> usize {
    let mut b = cx.bot();
    let Some(g) = b.act.body.guard.as_mut() else {
        return 0;
    };
    let mut m: Vec<((i32, i32), f64)> = g.allow.clone().unwrap_or_default();
    let mut n = 0;
    for i in 1..path.len() {
        let d = f64::from(path[i - 1].y - path[i].y);
        if path[i].mv == Mv::Drop && d > g.max_fall {
            let k = (path[i].x, path[i].z);
            match m.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1 = aipcore::jsmath::max(e.1, d + 0.5),
                None => m.push((k, aipcore::jsmath::max(0.0, d + 0.5))),
            }
            n += 1;
        }
    }
    if n > 0 {
        g.allow = Some(m);
    }
    n
}

/// motion.js `follow`: walk until the feet cell is a goal cell. Returns the arrival cell, or None when `abort` turned true first.
pub async fn follow(cx: &mut Ctx, goal: &mut Goal) -> R<Option<[i32; 3]>> {
    let t0 = cx.t;
    let base = cx.bot().act.body.guard.as_ref().map(|g| g.allow.clone());
    let end = walk(cx, goal, true).await;
    if let Some(base) = base {
        if let Some(g) = cx.bot().act.body.guard.as_mut() {
            g.allow = base;
        }
    }
    let end = end?;
    if cx.t == t0 {
        cx.tick(Frame::default()).await?;
    }
    Ok(end)
}

/// One `plan(from)` of the walk: the search, then the event-loop turns the JS search gave.
async fn plan_from(cx: &mut Ctx, goal: &mut Goal, from: [i32; 3]) -> Option<planner::PlanOut> {
    let max = aipcore::jsmath::min(
        goal.max_nodes.filter(|&v| v != 0.0).unwrap_or(20000.0),
        if cx.rules.opts.plan_nodes != 0.0 {
            cx.rules.opts.plan_nodes
        } else {
            20000.0
        },
    );
    let live = cx.io.slices() != crate::skills::exec::Slices::Whole;
    let r = if live {
        // one slice per event-loop turn, each on the world as it is then (the JS planAsync); the walk goes on right after the last
        let mut run = planner::PlanRun::new(planner::table_rc(&cx.bot()), from, max);
        loop {
            let w = {
                let b = cx.bot();
                run.slice(&b, &cx.rules, &mut *goal.pg)
            };
            match w {
                planner::Walked::Done(r) => break r,
                planner::Walked::Yield => crate::skills::exec::Slice::next(&cx.io).await,
            }
        }
    } else {
        let b = cx.bot();
        planner::plan(&b, &cx.rules, from, &mut *goal.pg, max)
    };
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *DEBUG.get_or_init(|| std::env::var("AIPBOT_L4_DEBUG_PLANS").is_ok()) {
        eprintln!(
            "plan from {from:?} goal {}: {:?}",
            goal.label,
            r.as_ref()
                .map(|p| (p.expanded, p.yields, p.partial, p.path.len()))
        );
    }
    // the JS search gives the event loop back between slices: the walk goes on at a later turn (the corpus shows where; the number of
    // turns is invisible to it and to the game, one wait stands for all; `Slices::Whole`: they were not given between the slices)
    if !live && r.as_ref().is_some_and(|p| p.yields > 0) {
        cx.turn().await;
    }
    r
}

async fn walk(cx: &mut Ctx, goal: &mut Goal, sprint: bool) -> R<Option<[i32; 3]>> {
    let mut path: Option<Vec<Node>> = None;
    let mut idx = 0usize;
    let mut replans = 0u32;
    let mut best = f64::NEG_INFINITY;
    let mut last_gain = cx.t as i64;
    let (mut airborne, mut sunk, mut step_offs, mut rest_y) = (0u32, 0u32, 0u32, 0u32);
    let mut edge_steps = 0u32;
    let mut last_y = f64::NAN;
    let label = goal.label.clone();
    macro_rules! replan {
        ($why:expr) => {{
            if path.is_some() {
                replans += 1;
                if replans > MAX_REPLANS {
                    return fail(
                        Reason::Stuck,
                        j::o(vec![
                            ("goal", j::s(&label)),
                            ("why", j::s($why)),
                            ("replans", j::i(i64::from(replans) - 1)),
                        ]),
                    );
                }
            }
            path = None;
            cx.phase(
                "replan",
                vec![("why", j::s($why)), ("n", j::i(replans.into()))],
            );
        }};
    }
    loop {
        let me = cx.me();
        let mut pos = me.pos;
        let cell = feet_cell(pos);
        if let Some(a) = goal.abort.as_mut() {
            if a(cx) {
                return Ok(None);
            }
        }
        let on_climb = cx.world(|w| w.kind_at(cell[0], cell[1], cell[2])) == K::Climb;
        if !me.on_ground && !me.in_water && !on_climb && (pos[1] - last_y).abs() < 1e-3 {
            rest_y += 1;
        } else {
            rest_y = 0;
        }
        last_y = pos[1];
        if rest_y == 12 {
            cx.tick(Frame {
                back: true,
                ..Frame::default()
            })
            .await?;
            cx.tick(Frame {
                back: true,
                ..Frame::default()
            })
            .await?;
            cx.tick(Frame::default()).await?;
        }
        if rest_y == 20 {
            let c = centre(cell);
            {
                let mut b = cx.bot();
                let e = &mut b.act.body.entity;
                let sx = js_sign(c[0] - pos[0]) * aipcore::jsmath::min(0.08, (c[0] - pos[0]).abs());
                let sz = js_sign(c[2] - pos[2]) * aipcore::jsmath::min(0.08, (c[2] - pos[2]).abs());
                e.pos[0] += sx;
                e.pos[2] += sz;
                e.vel[0] = 0.0;
                e.vel[2] = 0.0;
                // `pos` is the same object here (no tick since it was read)
                pos = e.pos;
            }
            rest_y = 0;
            cx.phase(
                "unwedge",
                vec![("at", j::a(vec![j::n(pos[0]), j::n(pos[1]), j::n(pos[2])]))],
            );
        }
        let me = cx.me();
        if !me.on_ground && !me.in_water && !on_climb && rest_y < 10 {
            airborne += 1;
            if airborne > 80 {
                return fail(
                    Reason::Stuck,
                    j::o(vec![
                        ("goal", j::s(&label)),
                        ("why", j::s("airborne for 4 s")),
                    ]),
                );
            }
            let f = match &path {
                Some(p) => {
                    let tgt = p[(idx + 1).min(p.len() - 1)];
                    Frame {
                        forward: hdist(pos, centre(tgt.cell())) > 0.2,
                        jump: tgt.mv == Mv::Climb,
                        yaw: Some(atan2(
                            -(f64::from(tgt.x) + 0.5 - pos[0]),
                            -(f64::from(tgt.z) + 0.5 - pos[2]),
                        )),
                        ..Frame::default()
                    }
                }
                None => Frame::default(),
            };
            cx.tick(f).await?;
            continue;
        }
        airborne = 0;
        if me.in_water
            && path.is_none()
            && cx
                .world(|w| node_kind(w, cell[0], cell[1], cell[2]))
                .is_none()
        {
            sunk += 1;
            if sunk > 60 {
                return fail(
                    Reason::Stuck,
                    j::o(vec![
                        ("goal", j::s(&label)),
                        ("why", j::s("under water for 3 s")),
                    ]),
                );
            }
            cx.tick(Frame {
                jump: true,
                ..Frame::default()
            })
            .await?;
            continue;
        }
        sunk = 0;
        if goal.is_goal(cx, cell) {
            let c = centre(cell);
            let d = hdist(pos, c);
            if !goal.settle || d < 0.25 {
                // on ice the body slides for more than ten ticks: up to 40, then the cell decides
                let r = cx
                    .until_f(
                        |cx| {
                            let v = cx.me().vel;
                            hypot2(v[0], v[2]) < 0.03
                        },
                        40.0,
                        Reason::Stuck,
                        Frame::default(),
                    )
                    .await;
                if let Err(e) = r {
                    if e.reason != Reason::Stuck {
                        return Err(e);
                    }
                }
                let f = feet_cell(cx.me().pos);
                if goal.is_goal(cx, f) {
                    return Ok(Some(f));
                }
                continue;
            }
            cx.tick(Frame {
                forward: d > 0.12,
                yaw: Some(yaw_to(pos, c)),
                ..Frame::default()
            })
            .await?;
            continue;
        }
        if path.is_none() {
            cx.phase(
                "plan",
                vec![("from", j::cell(cell)), ("goal", j::s(&label))],
            );
            let mut r = plan_from(cx, goal, cell).await;
            let sup = if r.is_none() && cx.me().on_ground {
                cx.world(|w| support_cell(w, pos))
            } else {
                None
            };
            if let Some(s) = sup {
                r = plan_from(cx, goal, s).await;
            }
            let Some(r) = r else {
                let c = centre(cell);
                if hdist(pos, c) > 0.15 {
                    cx.tick(Frame {
                        forward: true,
                        yaw: Some(yaw_to(pos, c)),
                        ..Frame::default()
                    })
                    .await?;
                    replans += 1;
                    if replans > MAX_REPLANS {
                        return fail(
                            Reason::Unreachable,
                            j::o(vec![
                                ("goal", j::s(&label)),
                                ("why", j::s("start cell not standable")),
                            ]),
                        );
                    }
                    continue;
                }
                let off = cx.world(|w| step_off_cell(w, cell));
                if let Some(off) = off {
                    let ok = step_offs < 3;
                    step_offs += 1;
                    if ok {
                        let t = centre(off);
                        let _ = cx
                            .until(
                                move |cx| {
                                    let m = cx.me();
                                    let f = feet_cell(m.pos);
                                    f[0] == off[0] && f[2] == off[2] && m.on_ground
                                },
                                16.0,
                                Reason::Stuck,
                                move |cx| Frame {
                                    forward: true,
                                    yaw: Some(yaw_to(cx.me().pos, t)),
                                    ..Frame::default()
                                },
                            )
                            .await;
                        continue;
                    }
                }
                return fail(
                    Reason::Unreachable,
                    j::o(vec![
                        ("goal", j::s(&label)),
                        ("why", j::s("start cell not standable")),
                        ("cell", j::cell(cell)),
                    ]),
                );
            };
            if r.partial && r.path.len() == 1 {
                return fail(
                    Reason::Unreachable,
                    j::o(vec![
                        ("goal", j::s(&label)),
                        ("expanded", j::i(r.expanded as i64)),
                    ]),
                );
            }
            idx = 0;
            best = f64::NEG_INFINITY;
            last_gain = cx.t as i64;
            open_drops(cx, &r.path);
            let last = r.path[r.path.len() - 1];
            cx.phase(
                "walk",
                vec![
                    ("nodes", j::i(r.path.len() as i64)),
                    ("partial", j::b(r.partial)),
                    ("to", node_json(&last)),
                    (
                        "cells",
                        j::a(r.path.iter().map(|n| j::arr3(n.cell())).collect()),
                    ),
                ],
            );
            path = Some(r.path);
        }
        let p = path.clone().unwrap_or_default();
        if p.is_empty() {
            replan!("off path");
            continue;
        }
        // where are we on the path? the current node or any of the next few
        let mut k: Option<usize> = None;
        for (jj, n) in p.iter().enumerate().take((idx + 4).min(p.len())).skip(idx) {
            if on_node(n, cell) {
                k = Some(jj);
            }
        }
        if let Some(k) = k {
            idx = k;
        } else if !p[idx..(idx + 3).min(p.len())].iter().any(|n| {
            (n.x - cell[0]).abs() <= 1 && (n.z - cell[2]).abs() <= 1 && (n.y - cell[1]).abs() <= 1
        }) {
            // swept by a current: push on toward the next node
            if !(me.in_water && hdist(pos, centre(p[(idx + 1).min(p.len() - 1)].cell())) < 5.0) {
                replan!("off path");
                continue;
            }
        }
        if idx == p.len() - 1 && !goal.is_goal(cx, cell) {
            // on the edge of the last node's floor with the feet cell over air (a fight walked the bot off a pillar's centre): the
            // node is the goal, so sneak onto its centre. Before, the walk planned again from the support cell, got the same one-node
            // path and gave up as stuck, and move_b's walker asked for the same step for 95 s (unit B1).
            let last = p[idx].cell();
            if edge_steps < 20
                && goal.is_goal(cx, last)
                && onto_goal_node(pos, cell, last, me.on_ground)
            {
                edge_steps += 1;
                cx.tick(Frame {
                    forward: true,
                    sneak: true,
                    yaw: Some(yaw_to(pos, centre(last))),
                    ..Frame::default()
                })
                .await?;
                continue;
            }
            replan!("end of partial path");
            continue;
        }
        let here = p[idx];
        let next = p[(idx + 1).min(p.len() - 1)];
        let mut jx = (idx + 1).min(p.len() - 1);
        while jx + 1 < p.len()
            && jx - idx < LOOKAHEAD
            && p[jx + 1].mv == Mv::Walk
            && p[jx].mv != Mv::Up
            && p[jx + 1].y == cell[1]
            && cx.world(|w| clear_line(w, pos, centre(p[jx + 1].cell()), cell[1]))
        {
            jx += 1;
        }
        let tgt = centre(p[jx].cell());
        let d = hdist(pos, tgt);
        let progress = idx as f64 + 1.0 / (1.0 + hdist(pos, centre(next.cell())));
        if progress > best + 0.02 {
            best = progress;
            last_gain = cx.t as i64;
        }
        if cx.t as i64 - last_gain > STUCK_TICKS {
            replan!("no progress");
            continue;
        }
        let yaw = yaw_to(pos, tgt);
        let up = next.mv == Mv::Up && next.y > cell[1];
        let wet = me.in_water || here.kind == NK::Swim || next.kind == NK::Swim;
        if next.mv == Mv::Climb
            || next.mv == Mv::Descend
            || (next.mv == Mv::Swim && next.x == cell[0] && next.z == cell[2])
        {
            let c = centre(cell);
            let off = hdist(pos, c);
            let rise = next.mv == Mv::Climb || (next.mv == Mv::Swim && next.y > cell[1]);
            cx.tick(Frame {
                forward: off > 0.15,
                jump: rise,
                yaw: Some(if off > 0.15 { yaw_to(pos, c) } else { me.yaw }),
                ..Frame::default()
            })
            .await?;
            continue;
        }
        let jump = wet
            || (on_climb && up)
            || (up
                && (hdist(pos, centre(next.cell())) < 1.3 || me.collided_h)
                && angle_diff(yaw, me.yaw).abs() < 0.6);
        let straight = jx - idx >= 4
            && !p[(idx + 1).min(p.len())..(jx + 3).min(p.len())]
                .iter()
                .any(|n| n.mv != Mv::Walk);
        let last = jx == p.len() - 1;
        let head_under = me.in_water
            && cx.world(|w| {
                w.kind_at(
                    pos[0].floor() as i32,
                    (pos[1] + EYE).floor() as i32,
                    pos[2].floor() as i32,
                )
            }) == K::Water;
        let fed = me.food.is_some_and(|f| f > 6);
        cx.tick(Frame {
            forward: !(last && d < 0.3),
            jump,
            sprint: (sprint && straight && !last && !wet && fed)
                || (me.in_water && !head_under && fed),
            yaw: Some(yaw),
            pitch: if me.in_water { Some(0.0) } else { None },
            ..Frame::default()
        })
        .await?;
    }
}

/// `Math.sign` (0 and NaN as they are).
pub fn js_sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// Builds the goal of one approach attempt: (reach, ok2) -> goal.
pub type MakeGoal<'a> =
    dyn FnMut(&mut Ctx, f64, Box<dyn Fn([i32; 3]) -> bool + Send>) -> Goal + Send + 'a;

/// motion.js `approachUntil`: walk to a goal until `visible()` gives something from where the bot stands; one re-approach with a tighter
/// reach from another cell. Atomic: no walking, an unmet `line_of_sight` instead.
pub async fn approach_until<T: Send>(
    cx: &mut Ctx,
    make_goal: &mut MakeGoal<'_>,
    visible: &mut (dyn FnMut(&mut Ctx) -> Option<T> + Send),
    label: Json,
) -> R<T> {
    if cx.atomic {
        if let Some(v) = visible(cx) {
            return Ok(v);
        }
        return fail(
            Reason::PreconditionFailed,
            j::o(vec![(
                "unmet",
                j::a(vec![j::o(vec![
                    ("need", j::s("line_of_sight")),
                    ("target", label),
                ])]),
            )]),
        );
    }
    for attempt in 0..2 {
        let here = feet_cell(cx.me().pos);
        let ok2: Box<dyn Fn([i32; 3]) -> bool + Send> = if attempt > 0 {
            Box::new(move |c| c != here)
        } else {
            Box::new(|_| true)
        };
        let mut g = make_goal(cx, BLOCK_REACH - 0.4 - 0.8 * f64::from(attempt), ok2);
        if attempt > 0 || !(cx.me().on_ground && g.is_goal(cx, here)) {
            cx.phase(
                if attempt > 0 {
                    "reapproach"
                } else {
                    "approach"
                },
                vec![("target", label.clone())],
            );
            g.settle = true;
            follow(cx, &mut g).await?;
        }
        if let Some(v) = visible(cx) {
            return Ok(v);
        }
    }
    fail(
        Reason::NotVisible,
        j::o(vec![
            ("target", label),
            ("from", j::cell(feet_cell(cx.me().pos))),
        ]),
    )
}

/// Another entity as the crosshair sees it (body.js `entityOnRay`'s view of `bot.entities`).
#[derive(Clone, Debug)]
pub struct Ent {
    pub id: i32,
    pub name: String,
    pub pos: V3,
    pub width: f64,
    pub height: f64,
}

/// body.js UNHITTABLE
pub const UNHITTABLE: [&str; 16] = [
    "item",
    "experience_orb",
    "arrow",
    "spectral_arrow",
    "trident",
    "snowball",
    "egg",
    "ender_pearl",
    "fishing_bobber",
    "area_effect_cloud",
    "marker",
    "falling_block",
    "item_display",
    "block_display",
    "text_display",
    "interaction",
];

/// The bot's entities in `Object.values(bot.entities)` order, without the bot itself.
pub fn entities(cx: &Ctx) -> Vec<Ent> {
    entities_of(&cx.bot())
}

/// [`entities`] of a bot outside a command (the router's view).
pub fn entities_of(b: &crate::bot::Bot) -> Vec<Ent> {
    let st = &b.session.state;
    let reg = &b.kit.reg;
    st.entities()
        .into_iter()
        .filter(|e| Some(e.id) != st.me)
        .map(|e| Ent {
            id: e.id,
            name: e.name(reg).unwrap_or("").to_string(),
            pos: e.position,
            width: e.width,
            height: e.height,
        })
        .collect()
}

/// body.js `entityOnRay`: the nearest hittable entity whose box the ray enters within `max`.
pub fn entity_on_ray(ents: &[Ent], eye: V3, d: V3, max: f64) -> Option<(i32, f64)> {
    let mut best: Option<(i32, f64)> = None;
    for e in ents {
        if UNHITTABLE.contains(&e.name.as_str()) {
            continue;
        }
        let w = if e.width != 0.0 && !e.width.is_nan() {
            e.width
        } else {
            0.6
        };
        let h = if e.height != 0.0 && !e.height.is_nan() {
            e.height
        } else {
            1.8
        };
        if let Some((t, _)) =
            super::geometry::ray_box(eye, d, super::geometry::entity_box(e.pos, w, h))
        {
            if t <= max && best.is_none_or(|b| t < b.1) {
                best = Some((e.id, t));
            }
        }
    }
    best
}

/// motion.js `clearOfEntities`: aim points whose ray from the eye no entity crosses first.
pub fn clear_of_entities(cx: &Ctx, pts: Vec<Aim>) -> Vec<Aim> {
    let eye = cx.me().eye;
    let ents = entities(cx);
    pts.into_iter()
        .filter(|p| {
            let d = [
                (p.point[0] - eye[0]) / p.dist,
                (p.point[1] - eye[1]) / p.dist,
                (p.point[2] - eye[2]) / p.dist,
            ];
            entity_on_ray(&ents, eye, d, p.dist).is_none()
        })
        .collect()
}

/// motion.js `approachBlock`: within reach of the block at `cell` (no movement if already there); the aim points from where it stands.
pub async fn approach_block(
    cx: &mut Ctx,
    cell: [i32; 3],
    face: Option<i32>,
    ok: Option<std::sync::Arc<dyn Fn([i32; 3]) -> bool + Send + Sync>>,
) -> R<Vec<Aim>> {
    let ok1 = ok.clone();
    let mut make = move |_: &mut Ctx, reach: f64, ok2: Box<dyn Fn([i32; 3]) -> bool + Send>| {
        let ok1 = ok1.clone();
        Goal::new(
            ReachGoal {
                cell,
                reach,
                face,
                ok: Box::new(move |c| ok1.as_ref().is_none_or(|f| f(c)) && ok2(c)),
            },
            "reach block",
        )
    };
    let mut visible = move |cx: &mut Ctx| {
        let eye = cx.me().eye;
        let raw = cx.world(|w| aim_points(eye, cell, w, AIM_REACH, face, 4));
        let n = raw.len();
        let pts = clear_of_entities(cx, raw);
        if pts.is_empty() && n > 0 {
            cx.phase("entity_in_the_way", vec![("aim_points", j::i(n as i64))]);
        }
        if pts.is_empty() {
            None
        } else {
            Some(pts)
        }
    };
    approach_until(cx, &mut make, &mut visible, j::cell(cell)).await
}

/// The crosshair (body.js `crosshair()`) as the commands read it.
#[derive(Clone, Debug)]
pub enum Cross {
    Block {
        cell: [i32; 3],
        name: String,
        state: Option<u32>,
        face: i32,
        dist: f64,
    },
    Entity {
        id: i32,
        name: String,
        dist: f64,
    },
}

pub fn crosshair(cx: &Ctx) -> Option<Cross> {
    let mut b = cx.bot();
    let hit = b
        .with_ctx(|body, ctx| Inputs::crosshair(body, ctx))
        .flatten()?;
    Some(match hit {
        Hit::Block {
            cell,
            state,
            face,
            dist,
            ..
        } => Cross::Block {
            cell,
            name: state
                .map_or("unknown", |s| super::world::state_name(&b.kit.reg, s))
                .to_string(),
            state,
            face,
            dist,
        },
        Hit::Entity { id, dist } => Cross::Entity {
            id,
            name: b
                .session
                .state
                .entity(id)
                .and_then(|e| e.name(&b.kit.reg))
                .unwrap_or("")
                .to_string(),
            dist,
        },
    })
}

/// motion.js `aimAtBlock`: turn so the crosshair rests on the block (optionally on `face`), trying the visible aim points in turn.
pub async fn aim_at_block(
    cx: &mut Ctx,
    cell: [i32; 3],
    face: Option<i32>,
    frame: Frame,
) -> R<Cross> {
    let eye = cx.me().eye;
    let pts = cx.world(|w| aim_points(eye, cell, w, AIM_REACH, face, 5));
    let mut seen = Vec::new();
    for p in &pts {
        let (yaw, pitch) = look_angles(cx.me().eye, p.point);
        let f = Frame {
            yaw: Some(yaw),
            pitch: Some(pitch),
            ..frame
        };
        cx.tick(f).await?;
        let mut hit = crosshair(cx);
        let mut i = 0;
        while i < 10 && matches!(hit, Some(Cross::Entity { .. })) {
            cx.tick(f).await?;
            hit = crosshair(cx);
            i += 1;
        }
        if let Some(
            h @ Cross::Block {
                cell: c, face: hf, ..
            },
        ) = hit.clone()
        {
            if c == cell && face.is_none_or(|ff| ff == hf) {
                return Ok(h);
            }
        }
        seen.push(match &hit {
            None => j::o(vec![("hit", Json::Null), ("aim_dist", j::n(r2(p.dist)))]),
            Some(Cross::Entity { id, name, dist }) => j::o(vec![
                ("hit", j::s("entity")),
                ("name", j::s(name)),
                ("id", j::i((*id).into())),
                ("dist", j::n(r2(*dist))),
            ]),
            Some(Cross::Block {
                cell: c,
                name,
                face: hf,
                dist,
                ..
            }) => j::o(vec![
                ("hit", j::s("block")),
                ("name", j::s(name)),
                ("at", j::arr3(*c)),
                ("face", j::i((*hf).into())),
                ("dist", j::n(r2(*dist))),
                ("aim_dist", j::n(r2(p.dist))),
            ]),
        });
    }
    Err(err(
        Reason::NotVisible,
        j::o(vec![
            ("target", j::cell(cell)),
            ("tried", j::i(pts.len() as i64)),
            ("seen", j::a(seen)),
        ]),
    ))
}

/// The crosshair's entity reach (for the commands).
pub const ENTITY_REACH_: f64 = ENTITY_REACH;

/// `me` for the callers that only need the bot's state.
pub fn me(cx: &Ctx) -> Me {
    cx.me()
}

#[cfg(test)]
mod b1_tests {
    use super::onto_goal_node;

    #[test]
    fn b1_the_edge_of_a_pillar_top_counts_as_the_node_to_step_onto() {
        // move_b: the bot at -8.0, -5, -16.8 (feet cell -9,-5,-17... over air) on the pumpkin under -8,-5,-18
        assert!(onto_goal_node(
            [-8.0, -5.0, -16.8],
            [-9, -5, -17],
            [-8, -5, -18],
            true
        ));
        assert!(!onto_goal_node(
            [-8.0, -5.0, -16.8],
            [-9, -5, -17],
            [-8, -5, -18],
            false
        ));
        assert!(!onto_goal_node(
            [-7.5, -5.0, -17.5],
            [-8, -5, -18],
            [-8, -5, -18],
            true
        ));
        assert!(!onto_goal_node(
            [-9.6, -5.0, -16.0],
            [-10, -5, -17],
            [-8, -5, -18],
            true
        ));
        assert!(!onto_goal_node(
            [-8.0, -4.0, -16.8],
            [-9, -4, -17],
            [-8, -5, -18],
            true
        ));
    }
}
