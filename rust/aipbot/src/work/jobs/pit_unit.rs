//! src/work/jobs/pit.js, the behaviour of one unit: `runUnit` (the cell rule `handle` with the water rule, the lake and floor fills, the
//! tree pass, bamboo roots, budding amethyst, the reach ladder: blind, NAV, lift, bridge, descend), `goToStation` (rejoin, the learned walk,
//! gap bridges, lift, NAV, pillar, descend, stairs, the corridor), `stairDown`, `sweepDrops`, and pit_expert.js `runExpert` over the
//! same cell rule. Everything goes through [`PitEnv`]; the results are the JS objects (JSON with the JS key order: `r` is filled in the
//! order the JS assigns its fields).

use super::pit::{
    bare, exposed, is_fluid, is_solid, line_cells, not_air, passable, seal_list, seal_plan,
    unbreakable, unit_cells, Cells, Method, PitState, PitWorld, Plan, Region, TreeMark, C3,
    SEAL_BRIDGE, SEAL_ITEMS, STATION_TICKS,
};
use super::pit_env::{
    c3, cut, detail_with, failed, fatal, ok_of, or_undef, reason_of, tmpl, undef, wv, xyz, ExecOpt,
    Obj, PitEnv,
};
use super::pit_expert::{self as PE, Pick};
use super::pit_lake::{
    fill_lake, in_pit_box, placed_of, seal_item, seal_item_at, truthy, LakeOpts, Slab, StationGo,
};
use super::pit_trees::{self as trees, is_tree, TreeOpts, Trees};
use crate::experts::pit::model as M;
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use aipcore::jsmath::hypot;
use std::collections::HashSet;

pub const NAV_TRIPS: f64 = 3.0;
pub const NAV_TRIP_MS: f64 = 60000.0;
pub const NAV_UNIT_MS: f64 = 120000.0;
pub const CELL_MS: f64 = 60000.0;
pub const CANOPY_MS: f64 = 30000.0;
pub const UNIT_MS: f64 = 6.0 * 60000.0;
pub const TREE_PASSES: u32 = 3;
pub const STAIR_STEPS: u32 = 260;
pub const STAIR_MS: f64 = 15.0 * 60000.0;
/// skills/commands/block.js BLIND_REACH
pub const BLIND: f64 = crate::skills::commands::block::BLIND_REACH;
const RETRY: [&str; 6] = [
    "not_visible",
    "not_confirmed",
    "stuck",
    "unreachable",
    "target_lost",
    "timeout",
];
/// pit.js CELL_FAILS: failures that belong to one cell
pub fn cell_fail(r: &str) -> bool {
    RETRY.contains(&r) || r == "invalid_target"
}
const STAIR_DIRS: [(&str, i32, i32); 4] = [
    ("north", 0, -1),
    ("east", 1, 0),
    ("south", 0, 1),
    ("west", -1, 0),
];

/// How a NAV trip to a station ended.
enum Nav {
    Fatal(Json),
    Ok,
    Failed,
}

/// What a cell's handling ends in: open (null in the JS), deferred (no block to seal with yet), or the failure.
#[derive(Clone, Debug, PartialEq)]
pub enum CellRes {
    Ok,
    Defer,
    Fail(Json),
}

fn reach_fail(m: &Json) -> bool {
    reason_of(m) == Some("unreachable")
        || m.get("detail")
            .get("unmet")
            .items()
            .iter()
            .any(|u| u.get("need").str() == Some("in_reach"))
}
fn key(c: C3) -> String {
    format!("{},{},{}", c[0], c[1], c[2])
}
fn blind_args(c: C3) -> Json {
    j::o(vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
        ("collect", j::b(false)),
        ("blind", j::b(true)),
    ])
}
fn is_tree_at(w: &dyn PitWorld, c: C3) -> bool {
    is_tree(w.name(c[0], c[1], c[2]).as_deref())
}
fn is_bamboo(w: &dyn PitWorld, c: C3) -> bool {
    trees::is_bamboo(w.name(c[0], c[1], c[2]).as_deref())
}
/// pit.js `bambooRoot(w, c)`
pub fn bamboo_root(w: &dyn PitWorld, c: C3) -> Option<C3> {
    let mut y = c[1];
    while y > c[1] - 24 && is_bamboo(w, [c[0], y - 1, c[2]]) {
        y -= 1;
    }
    (y < c[1]).then_some([c[0], y, c[2]])
}
/// pit.js `standsOnFloater(env, c)`
pub fn stands_on_floater(env: &dyn PitEnv, c: C3) -> bool {
    let h = env.here();
    h[0] == c[0]
        && h[2] == c[2]
        && h[1] == c[1] + 1
        && ![1, 2, 3]
            .iter()
            .any(|d| is_solid(wv(env), c[0], c[1] - d, c[2]))
}
fn eye_dist(env: &dyn PitEnv, c: C3) -> f64 {
    let h = env.here();
    hypot([
        f64::from(h[0]) + 0.5 - (f64::from(c[0]) + 0.5),
        f64::from(h[1]) + 1.62 - (f64::from(c[1]) + 0.5),
        f64::from(h[2]) + 0.5 - (f64::from(c[2]) + 0.5),
    ])
}
fn is_high(env: &dyn PitEnv, h: C3) -> bool {
    crate::work::bot::force::is_high(&mut |x, y, z| env.kind(x, y, z), h, 2, 40)
}
fn levels_of(r: &Json) -> f64 {
    let v = r.get("detail").get("levels").num().unwrap_or(0.0);
    if v == 0.0 || v.is_nan() {
        0.0
    } else {
        v
    }
}
fn why_of(r: &Json, n: usize) -> String {
    let d = r.get("detail");
    let w = if truthy(d.get("why")) {
        d.get("why")
    } else {
        d.get("goal")
    };
    cut(&tmpl(w), n)
}
/// `${reason}${detail && detail.why ? ` (${String(why).slice(0, n)})` : ''}`
fn reason_why(r: &Json, n: usize, goal_too: bool) -> String {
    let d = r.get("detail");
    let has = truthy(d.get("why")) || (goal_too && truthy(d.get("goal")));
    let base = trees::reason_text(r);
    if has {
        let w = if goal_too {
            why_of(r, n)
        } else {
            cut(&tmpl(d.get("why")), n)
        };
        format!("{base} ({w})")
    } else {
        base
    }
}

/// One unit's run: the JS closures of runUnit as fields and methods.
pub struct UnitRun<'p> {
    pub plan: &'p Plan,
    pub st: &'p Shared,
    clear_plants: bool,
    pub region: &'p Region,
    pub cells: Cells,
    pub u: i64,
    pub r: Obj,
    me: Option<String>,
    expert: bool,
    sweep: bool,
    lifted_for: HashSet<String>,
    bridged_for: HashSet<C3>,
    dropped_for: HashSet<C3>,
    nav_for: HashSet<C3>,
    unit_t0: f64,
    lake_seen: HashSet<C3>,
    layered: bool,
    floor_busy: bool,
    steps: Obj,
    fill_dim: String,
}

impl StationGo for UnitRun<'_> {
    fn go<'a>(&'a mut self, env: &'a mut dyn PitEnv, s: C3) -> Step<'a, Option<Json>> {
        self.go_to_station(env, s)
    }
}

/// The plan's state, shared by the bots of a job (the JS `plan` object's fields): locked only between awaits.
pub type Shared = std::sync::Arc<std::sync::Mutex<PitState>>;
pub fn lk(s: &Shared) -> std::sync::MutexGuard<'_, PitState> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// pit.js `runUnit(plan, region, u, env)` (with the plan's shared state).
pub async fn run_unit(
    plan: &Plan,
    st: &Shared,
    region: &Region,
    u: i64,
    env: &mut dyn PitEnv,
) -> Json {
    let cells = unit_cells(plan, region, u);
    let expert = region.meta.method == Method::Expert;
    let sweep = region.meta.method == Method::Sweep || expert;
    let layered = env.flag("PIT_LAKE_MODE").as_deref() != Some("body");
    let fill_dim = if env.me().is_some() {
        env.dim()
    } else {
        "overworld".to_string()
    };
    let mut ur = UnitRun {
        plan,
        st,
        clear_plants: lk(st).clear_plants,
        region,
        cells,
        u,
        r: Obj::new(vec![
            ("mined", j::i(0)),
            ("sealed", j::i(0)),
            ("skipped", j::i(0)),
        ]),
        me: env.me(),
        expert,
        sweep,
        lifted_for: HashSet::new(),
        bridged_for: HashSet::new(),
        dropped_for: HashSet::new(),
        nav_for: HashSet::new(),
        unit_t0: 0.0,
        lake_seen: HashSet::new(),
        layered,
        floor_busy: false,
        steps: Obj::default(),
        fill_dim,
    };
    let res = ur.run(env).await;
    live_objects(res, &ur.r)
}

/// The JS spreads `r` into a result's detail (`{...r}`) when it fails: a shallow copy, so the objects inside it (`r.lake`, `r.expert`,
/// `r.walkFails`) are the same objects the unit goes on filling. The result therefore shows their values at the unit's end.
fn live_objects(res: Json, r: &Obj) -> Json {
    let Json::Obj(mut top) = res else {
        return res;
    };
    for (k, d) in top.iter_mut() {
        if k != "detail" {
            continue;
        }
        if let Json::Obj(fields) = d {
            for (fk, fv) in fields.iter_mut() {
                if matches!(fk.as_str(), "lake" | "expert" | "walkFails") {
                    if let Some(v) = r.get(fk) {
                        *fv = v.clone();
                    }
                }
            }
        }
    }
    Json::Obj(top)
}

impl<'p> UnitRun<'p> {
    fn st(&self) -> std::sync::MutexGuard<'_, PitState> {
        lk(self.st)
    }
    fn open(&self, env: &dyn PitEnv, c: C3) -> bool {
        super::pit::open_cell(self.clear_plants, wv(env), c)
    }
    fn leave(&mut self, c: C3) {
        self.st().accepted.insert(c);
    }
    fn tree_busy(&self) -> bool {
        self.st()
            .trees
            .get(&self.region.id)
            .is_some_and(|t| t.busy && t.by != self.me)
    }
    fn plant_at(&self, env: &dyn PitEnv, c: C3) -> bool {
        self.clear_plants && passable(env.kind(c[0], c[1], c[2])) && not_air(wv(env), c)
    }
    fn mine_args(&self, env: &dyn PitEnv, c: C3) -> Json {
        if self.expert || self.plant_at(env, c) {
            blind_args(c)
        } else if self.sweep {
            j::o(vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
            ])
        } else {
            j::cell(c)
        }
    }
    fn fail(&self, env: &dyn PitEnv, res: &Json, c: C3, stage: &str) -> Json {
        let d = detail_with(
            res,
            vec![
                ("cell", xyz(c)),
                ("block", j::opt_s(env.name(c[0], c[1], c[2]).as_deref())),
                ("stage", j::s(stage)),
            ],
        );
        let mut o = vec![("ok", j::b(false))];
        o.push(("reason", res.get("reason").clone()));
        if res.get("reason").absent() {
            o.pop();
        }
        o.push(("detail", self.r.spread_into(d)));
        j::o(o)
    }
    fn is_fill(&self, env: &dyn PitEnv, q: C3) -> bool {
        let reg = env.has_temps()
            && env
                .temp_kind(&self.fill_dim, q)
                .is_some_and(|k| matches!(k.as_str(), "lake" | "seal" | "rescue"));
        reg || self.st().lake_has(q)
    }
    fn lake_stats(&mut self, f: impl FnOnce(&mut Obj)) {
        let mut l = match self.r.get("lake") {
            Some(Json::Obj(v)) => Obj(v.clone()),
            _ => Obj::new(vec![
                ("calls", j::i(0)),
                ("filled", j::i(0)),
                ("stations", j::i(0)),
                ("ms", j::i(0)),
                ("left", j::i(0)),
                ("floors", j::i(0)),
            ]),
        };
        f(&mut l);
        self.r.set("lake", l.json());
    }
    fn lake_own(&mut self, placed: &[C3]) {
        for q in placed {
            self.st().lake_add(*q);
        }
    }
    fn timed<T>(&mut self, env: &dyn PitEnv, k: &str, t0: f64, v: T) -> T {
        let dt = env.now() - t0;
        self.steps.add(k, dt);
        v
    }

    async fn run(&mut self, env: &mut dyn PitEnv) -> Json {
        let cells = self.cells.cells.clone();
        let unloaded = |env: &dyn PitEnv| {
            cells
                .iter()
                .filter(|c| env.kind(c[0], c[1], c[2]) == K::Unknown)
                .count()
        };
        if unloaded(env) > 0 {
            if env.has_travel() {
                let mid = cells[cells.len() / 2];
                let t = j::o(vec![("x", j::i(mid[0].into())), ("z", j::i(mid[2].into()))]);
                let _ = env.travel(t, j::o(vec![("near", j::i(12))])).await;
            }
            let n = unloaded(env);
            if n > 0 {
                return failed(
                    "unreachable",
                    j::o(vec![
                        (
                            "why",
                            j::s(&format!(
                                "{n} cells of the unit are not loaded (the bot is away from the box)"
                            )),
                        ),
                        ("botSide", j::b(true)),
                        ("stage", j::s("unloaded")),
                        ("unloaded", j::i(n as i64)),
                    ]),
                );
            }
        }
        self.unit_t0 = env.now();
        // the tree pass, once per region (again only when a fatal end dropped its mark)
        if env.flag("PIT_TREES").as_deref() != Some("0") && env.has_run() {
            let id = self.region.id.clone();
            let prev = self.st().trees.get(&id).cloned();
            let go = match &prev {
                None => true,
                Some(p) => p.done && p.again && p.n.max(1) < TREE_PASSES,
            };
            if go {
                let n = prev.as_ref().map_or(0, |p| p.n) + 1;
                self.st().trees.insert(
                    id.clone(),
                    TreeMark {
                        busy: true,
                        by: self.me.clone(),
                        n,
                        ..TreeMark::default()
                    },
                );
                let m = &self.region.meta;
                let b = super::pit::PitBox {
                    x0: m.r.x0,
                    x1: m.r.x1,
                    z0: m.r.z0,
                    z1: m.r.z1,
                    top: m.top,
                    bottom: m.bottom,
                };
                let tr = trees::clear_trees(env, &b, &mut Trees(b), &TreeOpts::default()).await;
                for f in tr.get("failed").items() {
                    self.st().tree_failed.insert(c3(f));
                }
                self.st().trees.insert(
                    id.clone(),
                    TreeMark {
                        done: true,
                        n,
                        ..TreeMark::default()
                    },
                );
                self.r.set(
                    "trees",
                    j::o(vec![
                        ("mined", tr.get("mined").clone()),
                        ("risen", tr.get("risen").clone()),
                        ("columns", tr.get("columns").clone()),
                        ("left", tr.get("left").clone()),
                        ("failed", j::i(tr.get("failed").items().len() as i64)),
                        ("ms", tr.get("ms").clone()),
                    ]),
                );
                if !ok_of(&tr) && fatal(&tr) {
                    self.st().trees.remove(&id);
                    return failed(
                        reason_of(&tr).unwrap_or(""),
                        self.r.spread_into(j::o(vec![("stage", j::s("trees"))])),
                    );
                }
            }
        }
        // nothing to dig here: done, no walk
        let busy = self.tree_busy();
        if cells.iter().all(|&c| {
            self.open(env, c)
                || unbreakable(env.name(c[0], c[1], c[2]).as_deref())
                || (is_solid(wv(env), c[0], c[1], c[2]) && busy && is_tree_at(wv(env), c))
        }) {
            self.r.add("skipped", cells.len() as f64);
            self.r.set("idle", j::b(true));
            return self.ok();
        }
        if self.expert {
            return self.run_expert(env).await;
        }
        if self.sweep {
            if let Some(s) = self.cells.station {
                if let Some(g) = self.go_to_station(env, s).await {
                    return g;
                }
            }
        }
        let mut failures: Vec<Json> = Vec::new();
        let mut deferred: Vec<C3> = Vec::new();
        for &c in &cells {
            if unbreakable(env.name(c[0], c[1], c[2]).as_deref()) {
                self.r.add("skipped", 1.0);
                continue;
            }
            match self.handle(env, c, false).await {
                CellRes::Defer => {
                    deferred.push(c);
                    self.r.add("deferred", 1.0);
                    continue;
                }
                CellRes::Fail(res) => {
                    if !reason_of(&res).is_some_and(cell_fail) || !failures.is_empty() {
                        return failures.first().cloned().unwrap_or(res);
                    }
                    failures.push(res);
                    self.r.set("failedCells", j::i(failures.len() as i64));
                    continue;
                }
                CellRes::Ok => {}
            }
            if self.sweep {
                if let Some(s) = self.cells.station {
                    if c[0] == s[0] && c[2] == s[2] && self.open(env, c) {
                        let min_y = env.profile().map_or(-64, |p| p.1);
                        if crate::work::bot::abyss::over(&mut |x, y, z| env.kind(x, y, z), c, min_y)
                        {
                            self.r.add("abyss", 1.0);
                            continue;
                        }
                        let h = env.here();
                        if h != c {
                            let _ = env.exec("move_to", j::cell(c), ExecOpt::default()).await;
                            self.r.add("stepped", 1.0);
                        }
                    }
                }
            }
        }
        for c in deferred {
            match self.handle(env, c, true).await {
                CellRes::Ok => {}
                CellRes::Defer => {
                    if let Some(f) = failures.first() {
                        return f.clone();
                    }
                    return j::s("defer");
                }
                CellRes::Fail(res) => {
                    if let Some(f) = failures.first() {
                        return f.clone();
                    }
                    return res;
                }
            }
        }
        if let Some(f0) = failures.first() {
            let d = detail_with(
                f0,
                vec![
                    ("failedCells", j::i(failures.len() as i64)),
                    ("mined", j::n(self.r.num("mined"))),
                ],
            );
            return j::merge(f0.clone(), j::o(vec![("detail", d)]));
        }
        if self.sweep && env.has_items() && self.r.num("mined") > 0.0 {
            let s = self.cells.station.or_else(|| cells.first().copied());
            if let Some(s) = s {
                let sd = sweep_drops(env, s).await;
                self.r.set("picked", sd.get("picked").clone());
                self.r.set("seen", sd.get("seen").clone());
                if sd.has("fail") {
                    self.r.set("pickFail", sd.get("fail").clone());
                }
            }
        }
        self.ok()
    }

    fn ok(&self) -> Json {
        j::o(vec![
            ("ok", j::b(true)),
            ("reason", Json::Null),
            ("detail", self.r.json()),
        ])
    }

    /// pit.js `handle(c, last)`: one cell with the water rule, then the floor under it.
    pub fn handle<'a>(
        &'a mut self,
        env: &'a mut dyn PitEnv,
        c: C3,
        last: bool,
    ) -> Step<'a, CellRes> {
        Box::pin(async move {
            if env.now() - self.unit_t0 > UNIT_MS && !self.open(env, c) {
                let d = self.r.spread_into(j::o(vec![
                    (
                        "why",
                        j::s(&format!(
                            "the unit's cells took more than {} min",
                            UNIT_MS / 60000.0
                        )),
                    ),
                    ("stage", j::s("unit")),
                    ("cell", xyz(c)),
                ]));
                return CellRes::Fail(failed("timeout", d));
            }
            let t0 = env.now();
            let b0 = env.name(c[0], c[1], c[2]);
            self.steps = Obj::default();
            let res = self.handle_cell(env, c, last, false).await;
            if res == CellRes::Ok
                && bare(b0.as_deref().unwrap_or("")).starts_with("bamboo")
                && c[1] == self.plan.box_.bottom
            {
                self.take_root(env, c).await;
            }
            if res == CellRes::Ok && self.open(env, c) {
                self.take_budding(env, c).await;
            }
            if res == CellRes::Ok && self.open(env, c) {
                let t = env.now();
                self.floor_fill(env, c).await;
                self.timed(env, "floor", t, ());
            }
            self.note_cell(env, c, t0, b0.as_deref(), &res);
            res
        })
    }

    fn note_cell(&mut self, env: &dyn PitEnv, c: C3, t0: f64, block: Option<&str>, res: &CellRes) {
        let ms = env.now() - t0;
        self.r.add("cellMs", ms);
        let slow = self
            .r
            .get("slowCell")
            .map(|s| s.get("ms").num().unwrap_or(0.0));
        if slow.is_none_or(|s| ms > s) {
            let end = match res {
                CellRes::Ok => j::s("ok"),
                CellRes::Defer => j::s("defer"),
                CellRes::Fail(f) => match f.get("reason") {
                    Json::Str(s) if !s.is_empty() => j::s(s),
                    _ => Json::Null,
                },
            };
            let steps = j::o(
                self.steps
                    .0
                    .iter()
                    .filter(|(_, v)| v.num().unwrap_or(0.0) >= 500.0)
                    .map(|(k, v)| {
                        (
                            k.as_str(),
                            j::n(crate::skills::runner::js_round(
                                v.num().unwrap_or(0.0) / 1000.0,
                            )),
                        )
                    })
                    .collect(),
            );
            self.r.set(
                "slowCell",
                j::o(vec![
                    ("x", j::i(c[0].into())),
                    ("y", j::i(c[1].into())),
                    ("z", j::i(c[2].into())),
                    ("block", j::opt_s(block)),
                    ("ms", j::n(ms)),
                    ("end", end),
                    ("steps", steps),
                ]),
            );
        }
    }

    fn handle_cell<'a>(
        &'a mut self,
        env: &'a mut dyn PitEnv,
        c: C3,
        last: bool,
        above: bool,
    ) -> Step<'a, CellRes> {
        Box::pin(async move {
            if self.tree_busy() && is_tree_at(wv(env), c) {
                self.r.add("skipped", 1.0);
                self.r.add("treeWait", 1.0);
                return CellRes::Ok;
            }
            let t = env.now();
            self.lake_fill(env, c).await;
            self.timed(env, "lake", t, ());
            let t = env.now();
            let s = self.seal(env, c, true).await;
            let s = self.timed(env, "seal", t, s);
            if !ok_of(&s) {
                return if reason_of(&s) == Some("missing_item") && !last {
                    CellRes::Defer
                } else {
                    CellRes::Fail(self.fail(env, &s, c, "seal"))
                };
            }
            if self.open(env, c) {
                self.r.add("skipped", 1.0);
                return CellRes::Ok;
            }
            if stands_on_floater(env, c) {
                self.r.add("skipped", 1.0);
                self.r.add("floating", 1.0);
                self.leave(c);
                return CellRes::Ok;
            }
            if !above {
                let up = [c[0], c[1] + 1, c[2]];
                if up[1] <= self.plan.box_.top && !self.open(env, up) && self.is_fill(env, up) {
                    let fr = self.handle_cell(env, up, last, true).await;
                    if !self.open(env, up) {
                        self.r.add("fillAbove", 1.0);
                        return match fr {
                            CellRes::Fail(f) => CellRes::Fail(f),
                            _ => {
                                let res = failed(
                                    "not_confirmed",
                                    j::o(vec![
                                        (
                                            "why",
                                            j::s("the fill block over the cell is still there"),
                                        ),
                                        ("fill", xyz(up)),
                                    ]),
                                );
                                CellRes::Fail(self.fail(env, &res, c, "fill_above"))
                            }
                        };
                    }
                    self.r.add("fillsFirst", 1.0);
                }
            }
            let mut off_support = false;
            if env.supports_body(c) {
                let off = env.step_off_support(c).await;
                if !off {
                    self.r.add("skipped", 1.0);
                    self.r.add("floating", 1.0);
                    self.r.add("support", 1.0);
                    self.leave(c);
                    return CellRes::Ok;
                }
                self.r.add("steppedOff", 1.0);
                off_support = true;
            }
            let t = env.now();
            self.floor_first(env, c).await;
            self.timed(env, "floor", t, ());
            let c0 = env.now();
            let late = |env: &dyn PitEnv| env.now() - c0 > CELL_MS;
            let cell_end = |env: &dyn PitEnv| (c0 + CELL_MS).max(env.now() + 15000.0);
            if is_bamboo(wv(env), c) {
                if let Some(root) = bamboo_root(wv(env), c) {
                    if eye_dist(env, root) <= BLIND {
                        let b = env.exec("mine", blind_args(root), ExecOpt::default()).await;
                        if ok_of(&b) {
                            self.r.add("bambooRoots", 1.0);
                        }
                        if self.open(env, c) {
                            self.r.add("mined", 1.0);
                            return CellRes::Ok;
                        }
                    }
                }
            }
            let mut m = if (off_support || is_tree_at(wv(env), c)) && eye_dist(env, c) <= BLIND {
                let t = env.now();
                let m = env.exec("mine", blind_args(c), ExecOpt::default()).await;
                self.timed(env, "blindTree", t, m)
            } else {
                failed("not_tried", Json::Null)
            };
            if ok_of(&m) || self.open(env, c) {
                self.r.add("blindTree", 1.0);
            } else {
                let t = env.now();
                let a = self.mine_args(env, c);
                let m2 = env.exec("mine", a, ExecOpt::deadline(c0 + CELL_MS)).await;
                m = self.timed(env, "mine", t, m2);
            }
            if !ok_of(&m)
                && reason_of(&m) == Some("precondition_failed")
                && m.get("detail")
                    .get("unmet")
                    .items()
                    .iter()
                    .any(|u| u.get("need").str() == Some("no_player_on_it"))
            {
                self.r.add("playerOn", 1.0);
                return CellRes::Fail(self.fail(env, &m, c, "player_on_it"));
            }
            if !ok_of(&m) && !self.open(env, c) && reach_fail(&m) {
                let t = env.now();
                let m2 = self.nav_reach(env, c, m).await;
                m = self.timed(env, "navReach", t, m2);
            }
            let mut tries = 0;
            loop {
                let cap = if reason_of(&m) == Some("unreachable") || reach_fail(&m) {
                    1
                } else {
                    6
                };
                if ok_of(&m)
                    || self.open(env, c)
                    || tries >= cap
                    || !reason_of(&m).is_some_and(|r| RETRY.contains(&r))
                    || env.now() - c0 >= CELL_MS
                {
                    break;
                }
                if env.has_recover() {
                    let t = env.now();
                    env.recover((tries + 2).min(4), &m).await;
                    self.timed(env, "recover", t, ());
                }
                let t = env.now();
                if env.has_pause() {
                    env.pause(10 + 10 * tries as u32).await;
                }
                self.timed(env, "pause", t, ());
                let t = env.now();
                let a = self.mine_args(env, c);
                let d = (c0 + CELL_MS).max(env.now() + 15000.0);
                let m2 = env.exec("mine", a, ExecOpt::deadline(d)).await;
                m = self.timed(env, "retry", t, m2);
                tries += 1;
            }
            if !ok_of(&m) && !self.open(env, c) && reason_of(&m) == Some("unreachable") {
                let h = env.here();
                let d = hypot([
                    f64::from(h[0] - c[0]),
                    f64::from(h[1]) + 1.62 - (f64::from(c[1]) + 0.5),
                    f64::from(h[2] - c[2]),
                ]);
                if d <= BLIND {
                    self.r.add("blind", 1.0);
                    let a = j::merge(self.mine_args(env, c), j::o(vec![("blind", j::b(true))]));
                    m = env.exec("mine", a, ExecOpt::default()).await;
                }
            }
            if !ok_of(&m)
                && !self.open(env, c)
                && reason_of(&m) == Some("unreachable")
                && env.has_lift()
                && !self.lifted_for.contains(&key(c))
                && !late(env)
            {
                self.lifted_for.insert(key(c));
                let l = env.lift(c, j::o(vec![("skipSame", j::b(true))])).await;
                if ok_of(&l) {
                    self.r.add("lifted", 1.0);
                    let t = env.now();
                    let m2 = if self.held_ok(env, c).await {
                        let a = self.mine_args(env, c);
                        env.exec("mine", a, ExecOpt::deadline(cell_end(env))).await
                    } else {
                        j::o(vec![
                            ("ok", j::b(false)),
                            ("reason", j::s("unreachable")),
                            (
                                "detail",
                                j::o(vec![("why", j::s("the cell holds the bot up"))]),
                            ),
                        ])
                    };
                    m = self.timed(env, "lift", t, m2);
                }
            }
            if !ok_of(&m)
                && !self.open(env, c)
                && reason_of(&m) == Some("unreachable")
                && env.has_bridge()
                && !self.bridged_for.contains(&c)
                && !late(env)
            {
                let h = env.here();
                let dist = hypot([f64::from(h[0] - c[0]), f64::from(h[2] - c[2])]);
                let dy = c[1] - h[1];
                if dist > 3.0 && dist <= 14.0 && (-2..=2).contains(&dy) {
                    self.bridged_for.insert(c);
                    let t = env.now();
                    let tg = j::o(vec![("x", j::i(c[0].into())), ("z", j::i(c[2].into()))]);
                    let br = env.bridge_toward(tg, j::o(vec![])).await;
                    let br = self.timed(env, "bridge", t, br);
                    if ok_of(&br) {
                        self.r
                            .add("bridged", br.get("placed").num().unwrap_or(f64::NAN));
                        let t = env.now();
                        let m2 = if self.held_ok(env, c).await {
                            let a = self.mine_args(env, c);
                            env.exec("mine", a, ExecOpt::deadline(cell_end(env))).await
                        } else {
                            j::o(vec![
                                ("ok", j::b(false)),
                                ("reason", j::s("unreachable")),
                                (
                                    "detail",
                                    j::o(vec![("why", j::s("the cell holds the bot up"))]),
                                ),
                            ])
                        };
                        m = self.timed(env, "bridge", t, m2);
                    }
                }
            }
            if !ok_of(&m)
                && !self.open(env, c)
                && reason_of(&m) == Some("unreachable")
                && env.has_run()
                && !self.dropped_for.contains(&c)
                && !late(env)
            {
                let h = env.here();
                let dy = c[1] - h[1];
                if dy <= -3
                    && hypot([f64::from(h[0] - c[0]), f64::from(h[2] - c[2])]) <= 6.0
                    && is_high(env, h)
                {
                    self.dropped_for.insert(c);
                    let t = env.now();
                    let lv = 80.min(h[1] - c[1]);
                    let d = env
                        .run("descend", j::o(vec![("levels", j::i(lv.into()))]))
                        .await;
                    let d = self.timed(env, "descend", t, d);
                    let got = levels_of(&d);
                    if got != 0.0 {
                        self.r.add("descended", got);
                        let t = env.now();
                        let m2 = if self.held_ok(env, c).await {
                            let a = self.mine_args(env, c);
                            env.exec("mine", a, ExecOpt::deadline(cell_end(env))).await
                        } else {
                            j::o(vec![
                                ("ok", j::b(false)),
                                ("reason", j::s("unreachable")),
                                (
                                    "detail",
                                    j::o(vec![("why", j::s("the cell holds the bot up"))]),
                                ),
                            ])
                        };
                        m = self.timed(env, "descend", t, m2);
                    }
                }
            }
            if !ok_of(&m) && !self.open(env, c) && !fatal(&m) && reason_of(&m) != Some("protected")
            {
                let t = env.now();
                let m2 = self.nav_reach(env, c, m).await;
                m = self.timed(env, "navLast", t, m2);
            }
            if !ok_of(&m) && reason_of(&m) == Some("protected") {
                self.r.add("skipped", 1.0);
                self.r.add("protected", 1.0);
                self.leave(c);
                return CellRes::Ok;
            }
            if !ok_of(&m) && !self.open(env, c) {
                return CellRes::Fail(self.fail(env, &m, c, "mine"));
            }
            self.r.add("mined", 1.0);
            for _round in 0..3 {
                let s = self.seal(env, c, false).await;
                if !ok_of(&s) {
                    return if reason_of(&s) == Some("missing_item") && !last {
                        CellRes::Defer
                    } else {
                        CellRes::Fail(self.fail(env, &s, c, "seal_after"))
                    };
                }
                if s.get("n").num().unwrap_or(0.0) == 0.0 && self.open(env, c) {
                    break;
                }
                if !self.open(env, c) && env.kind(c[0], c[1], c[2]) == K::Solid {
                    let t = env.now();
                    let a = self.mine_args(env, c);
                    let m2 = env.exec("mine", a, ExecOpt::deadline(cell_end(env))).await;
                    let m2 = self.timed(env, "unplug", t, m2);
                    if !ok_of(&m2) && !self.open(env, c) {
                        return CellRes::Fail(self.fail(env, &m2, c, "unplug"));
                    }
                }
            }
            if !self.open(env, c) {
                let res = failed(
                    "not_confirmed",
                    j::o(vec![("why", j::s("cell keeps filling"))]),
                );
                return CellRes::Fail(self.fail(env, &res, c, "seal_after"));
            }
            CellRes::Ok
        })
    }

    /// pit.js `seal(c, before)`: {ok, n} or the failure.
    fn seal<'a>(&'a mut self, env: &'a mut dyn PitEnv, c: C3, before: bool) -> Step<'a, Json> {
        Box::pin(async move {
            let sp = seal_plan(wv(env), &[c]);
            let mut list: Vec<C3> = if before {
                sp.fill
                    .iter()
                    .copied()
                    .filter(|&f| f == c || exposed(wv(env), f, c))
                    .collect()
            } else {
                sp.fill.clone()
            };
            let hidden: Vec<C3> = if before {
                sp.unsupported
                    .iter()
                    .copied()
                    .filter(|&f| exposed(wv(env), f, c))
                    .collect()
            } else {
                sp.unsupported.clone()
            };
            if !hidden.is_empty() {
                // B2 (unit b2pit): a fluid cell with no solid face is reached by a chain of fills from the nearest one (pit::seal_bridge),
                // not parked; only a cell no chain reaches is a failure. Never into the dug cell or where the bot stands.
                let h = env.here();
                let avoid = [c, h, [h[0], h[1] + 1, h[2]]];
                let part = super::pit::Fill {
                    fill: Vec::new(),
                    unsupported: hidden,
                };
                match seal_list(wv(env), &part, &avoid, SEAL_BRIDGE) {
                    Ok(chains) => {
                        self.r.add("bridged", chains.len() as f64);
                        for q in chains {
                            if !list.contains(&q) {
                                list.push(q);
                            }
                        }
                    }
                    Err(lost) => {
                        return failed(
                            "invalid_target",
                            j::o(vec![
                                ("why", j::s("fluid with nothing to seal it against")),
                                (
                                    "cells",
                                    j::a(lost.iter().take(4).map(|&q| xyz(q)).collect()),
                                ),
                            ]),
                        );
                    }
                }
            }
            // B2 (unit b2pittwo): a seal outside the box stays, so it is a dug block where one can be had (pit_lake::seal_choice)
            let mut harvest_failed = false;
            for &f in &list {
                let inb = in_pit_box(&self.plan.box_, f);
                let mut item = seal_item_at(env, 1.0, inb, harvest_failed);
                if item.is_none() && env.has_run() && env.within().is_some() {
                    let items = j::a(SEAL_ITEMS.iter().map(|s| j::s(s)).collect());
                    let hv = env.run("harvest", j::o(vec![("items", items)])).await;
                    if ok_of(&hv) && truthy(hv.get("detail").get("got")) {
                        self.r.add("harvested", 1.0);
                    } else {
                        harvest_failed = true;
                    }
                    item = seal_item_at(env, 1.0, inb, true);
                } else if item.is_none() {
                    item = seal_item_at(env, 1.0, inb, true);
                }
                let Some(item) = item else {
                    return failed(
                        "missing_item",
                        j::o(vec![
                            ("why", j::s("no block to seal water with")),
                            ("tried", j::a(SEAL_ITEMS.iter().map(|s| j::s(s)).collect())),
                        ]),
                    );
                };
                let p = self.place_at(env, f, &item).await;
                if !ok_of(&p) {
                    return p;
                }
                self.r.add("sealed", 1.0);
            }
            j::o(vec![("ok", j::b(true)), ("n", j::i(list.len() as i64))])
        })
    }

    async fn place_at(&mut self, env: &mut dyn PitEnv, f: C3, item: &str) -> Json {
        let args = |blind: bool| {
            let mut v = vec![
                ("x", j::i(f[0].into())),
                ("y", j::i(f[1].into())),
                ("z", j::i(f[2].into())),
                ("item", j::s(item)),
                ("fluid", j::b(true)),
                ("temp", j::s("seal")),
            ];
            if blind {
                v.push(("blind", j::b(true)));
            }
            j::o(v)
        };
        let mut p = env.exec("place", args(false), ExecOpt::default()).await;
        // B2 (unit b2pittwo): `not_confirmed` too: three aimed clicks at a face beside lava the server did not take parked two units at the
        // seal (T26 mine_b w6, 2026-12-07); the blind click names the support's cell and face itself (no crosshair, no entity on the ray)
        if !ok_of(&p)
            && matches!(
                reason_of(&p),
                Some(
                    "unreachable"
                        | "not_visible"
                        | "stuck"
                        | "precondition_failed"
                        | "not_confirmed"
                )
            )
        {
            let b = env.exec("place", args(true), ExecOpt::default()).await;
            if ok_of(&b) {
                self.r.add("sealBlind", 1.0);
                p = b;
            }
        }
        let k = format!("p{},{},{}", f[0], f[1], f[2]);
        if !ok_of(&p)
            && matches!(reason_of(&p), Some("unreachable" | "stuck"))
            && env.has_lift()
            && !self.lifted_for.contains(&k)
        {
            self.lifted_for.insert(k);
            let o = j::o(vec![
                ("radius", j::i(4)),
                ("up", j::i(2)),
                ("down", j::i(1)),
                ("skipSame", j::b(true)),
            ]);
            let l = env.lift(f, o).await;
            if ok_of(&l) {
                self.r.add("lifted", 1.0);
                p = env.exec("place", args(false), ExecOpt::default()).await;
            }
        }
        p
    }

    /// pit.js `navReach(c, m)`: blind from here when in reach, else one NAV trip within reach (bounded per unit), then the mine.
    /// B2 (unit b2mbfall): a lift, bridge, descent or NAV trip can end with the bot standing on `c` itself (real-mnb-t6: the bridge
    /// toward an unreachable band cell over a cave ended on it, the cell was mined and the bot fell 34 blocks). Before a cell is mined after
    /// such a move, the support test of the first try is asked again: the bot steps off first, or the cell is not mined from here.
    async fn held_ok(&mut self, env: &mut dyn PitEnv, c: C3) -> bool {
        if !env.supports_body(c) {
            return true;
        }
        if env.step_off_support(c).await {
            self.r.add("steppedOff", 1.0);
            return true;
        }
        self.r.add("support", 1.0);
        false
    }

    fn nav_reach<'a>(&'a mut self, env: &'a mut dyn PitEnv, c: C3, m: Json) -> Step<'a, Json> {
        Box::pin(async move {
            if self.open(env, c) {
                return m;
            }
            if eye_dist(env, c) <= BLIND {
                self.r.add("blindReach", 1.0);
                let b = env.exec("mine", blind_args(c), ExecOpt::default()).await;
                if ok_of(&b) || self.open(env, c) {
                    return b;
                }
            }
            if !env.has_nav()
                || self.nav_for.contains(&c)
                || self.r.num("navReach") >= NAV_TRIPS
                || self.r.num("navMs") >= NAV_UNIT_MS
            {
                return m;
            }
            self.nav_for.insert(c);
            self.r.add("navReach", 1.0);
            let t0 = env.now();
            let o = j::o(vec![
                ("near", j::i(2)),
                ("nearY", j::i(2)),
                ("why", j::s("pit: within reach of a cell")),
                ("deadline", j::n(env.now() + NAV_TRIP_MS)),
            ]);
            let g = env.nav(xyz(c), o).await;
            self.r.add("navMs", env.now() - t0);
            let ni = g.get("detail").get("nav");
            if truthy(ni) {
                let n = |k: &str| {
                    ni.get(k)
                        .num()
                        .filter(|v| *v != 0.0 && !v.is_nan())
                        .unwrap_or(0.0)
                };
                self.r.add("navPlanCpu", n("planCpuMs"));
                self.r.add("navPlan", n("planMs"));
                self.r.add("navMove", n("moveMs"));
                self.r.add("navSweep", n("sweepMs"));
                self.r.add("navWait", n("waitMs"));
            }
            if fatal(&g) {
                return g;
            }
            let got = if self.open(env, c) {
                j::o(vec![("ok", j::b(true))])
            } else if !self.held_ok(env, c).await {
                j::o(vec![
                    ("ok", j::b(false)),
                    ("reason", j::s("unreachable")),
                    (
                        "detail",
                        j::o(vec![("why", j::s("the cell holds the bot up"))]),
                    ),
                ])
            } else {
                let a = if eye_dist(env, c) <= BLIND {
                    blind_args(c)
                } else {
                    self.mine_args(env, c)
                };
                env.exec("mine", a, ExecOpt::default()).await
            };
            if ok_of(&got) || self.open(env, c) {
                self.canopy(env).await;
            }
            got
        })
    }

    /// pit.js `canopy()`: every tree block of the box within reach goes too, blind, from the top, 48 at most, CANOPY_MS at most.
    async fn canopy(&mut self, env: &mut dyn PitEnv) {
        let h = env.here();
        let b = self.plan.box_;
        let oth: Vec<C3> = env
            .others()
            .iter()
            .map(|o| {
                [
                    o[0].floor() as i32,
                    o[1].floor() as i32,
                    o[2].floor() as i32,
                ]
            })
            .collect();
        let mut cand: Vec<C3> = Vec::new();
        for dx in -4..=4 {
            for dy in -3..=5 {
                for dz in -4..=4 {
                    let t = [h[0] + dx, h[1] + dy, h[2] + dz];
                    if t[0] < b.x0
                        || t[0] > b.x1
                        || t[2] < b.z0
                        || t[2] > b.z1
                        || t[1] > b.top
                        || t[1] < b.bottom
                    {
                        continue;
                    }
                    if !is_tree_at(wv(env), t) || eye_dist(env, t) > BLIND {
                        continue;
                    }
                    if dx == 0 && dz == 0 && dy < 0 {
                        continue;
                    }
                    if oth
                        .iter()
                        .any(|o| o[0] == t[0] && o[2] == t[2] && o[1] - 1 == t[1])
                    {
                        continue;
                    }
                    cand.push(t);
                }
            }
        }
        cand.sort_by(|p, q| q[1].cmp(&p[1]));
        let end = env.now() + CANOPY_MS;
        for t in cand.into_iter().take(48) {
            if env.now() > end {
                self.r.add("canopyCut", 1.0);
                break;
            }
            if !is_tree_at(wv(env), t) {
                continue;
            }
            let m = env
                .exec("mine", blind_args(t), ExecOpt::deadline(end))
                .await;
            if fatal(&m) {
                return;
            }
            if ok_of(&m) {
                self.r.add("canopy", 1.0);
            }
        }
    }

    async fn take_root(&mut self, env: &mut dyn PitEnv, c: C3) {
        let Some(root) = bamboo_root(wv(env), c) else {
            return;
        };
        if root[1] >= self.plan.box_.bottom {
            return;
        }
        let b = if eye_dist(env, root) <= BLIND {
            env.exec("mine", blind_args(root), ExecOpt::default()).await
        } else {
            self.nav_reach(env, root, failed("unreachable", Json::Null))
                .await
        };
        if ok_of(&b) || self.open(env, root) {
            self.r.add("bambooRoots", 1.0);
        }
    }

    async fn take_budding(&mut self, env: &mut dyn PitEnv, c: C3) {
        let b = self.plan.box_;
        for d in [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 0, 1],
            [0, 0, -1],
            [0, -1, 0],
            [0, 1, 0],
        ] {
            let q = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
            if q[0] >= b.x0
                && q[0] <= b.x1
                && q[2] >= b.z0
                && q[2] <= b.z1
                && q[1] >= b.bottom
                && q[1] <= b.top
            {
                continue;
            }
            if bare(env.name(q[0], q[1], q[2]).as_deref().unwrap_or("")) != "budding_amethyst" {
                continue;
            }
            let m = if eye_dist(env, q) <= BLIND {
                env.exec("mine", blind_args(q), ExecOpt::default()).await
            } else {
                self.nav_reach(env, q, failed("unreachable", Json::Null))
                    .await
            };
            if ok_of(&m) || self.open(env, q) {
                self.r.add("budding", 1.0);
            }
        }
    }

    fn lake_on(&self, env: &dyn PitEnv) -> bool {
        env.flag("PIT_LAKE").as_deref() != Some("0")
    }

    /// pit.js `lakeFill(c)`: the body of water met by the dig, the level being dug and the floor under it.
    async fn lake_fill(&mut self, env: &mut dyn PitEnv, c: C3) {
        if !self.lake_on(env) {
            return;
        }
        let sp = seal_plan(wv(env), &[c]);
        let seeds: Vec<C3> = sp
            .fill
            .iter()
            .chain(sp.unsupported.iter())
            .copied()
            .filter(|f| !self.lake_seen.contains(f))
            .collect();
        if seeds.is_empty() {
            return;
        }
        for f in &seeds {
            self.lake_seen.insert(*f);
        }
        let t0 = env.now();
        let mut o = LakeOpts::of(self.plan.box_);
        o.slab = self.layered.then_some(Slab {
            lo: c[1] - 1,
            hi: c[1],
        });
        let res = fill_lake(env, self, &o, &seeds).await;
        let dt = env.now() - t0;
        self.lake_stats(|l| {
            l.add("calls", 1.0);
            l.add("filled", res.get("filled").num().unwrap_or(0.0));
            l.add("stations", res.get("stations").num().unwrap_or(0.0));
            l.add("ms", dt);
            l.set("left", res.get("left").clone());
            if !ok_of(&res) {
                l.set("reason", res.get("reason").clone());
            }
        });
        self.lake_own(&placed_of(&res));
    }

    /// pit.js `floorFill(c)`: water under a cell just opened gets its floor block (pending ones nearby again).
    async fn floor_fill(&mut self, env: &mut dyn PitEnv, c: C3) {
        if self.floor_busy
            || !self.lake_on(env)
            || !self.layered
            || env.flag("PIT_FLOOR").as_deref() == Some("0")
        {
            return;
        }
        let y = c[1] - 1;
        if y < self.plan.box_.bottom {
            return;
        }
        let mut seeds: Vec<C3> = Vec::new();
        let below = [c[0], y, c[2]];
        if is_fluid(wv(env), below[0], below[1], below[2]) {
            seeds.push(below);
        } else {
            self.st().floor_pending.retain(|q| *q != below);
        }
        let pending = self.st().floor_pending.clone();
        for q in pending {
            if seeds.len() >= 12 {
                break;
            }
            if !is_fluid(wv(env), q[0], q[1], q[2]) {
                if env.kind(q[0], q[1], q[2]) != K::Unknown {
                    self.st().floor_pending.retain(|p| *p != q);
                }
                continue;
            }
            if q[1] == y
                && hypot([f64::from(q[0] - c[0]), f64::from(q[2] - c[2])]) <= 6.0
                && !seeds.iter().any(|s| s[0] == q[0] && s[2] == q[2])
            {
                seeds.push(q);
            }
        }
        if seeds.is_empty() {
            return;
        }
        self.floor_busy = true;
        let t0 = env.now();
        let mut o = LakeOpts::of(self.plan.box_);
        o.exact = true;
        o.slab = Some(Slab { lo: y, hi: y });
        o.rounds = 10;
        let res = fill_lake(env, self, &o, &seeds).await;
        let dt = env.now() - t0;
        self.lake_stats(|l| {
            let f = res.get("filled").num().unwrap_or(0.0);
            l.add("floors", f);
            l.add("filled", f);
            l.add("stations", res.get("stations").num().unwrap_or(0.0));
            l.add("ms", dt);
            if !ok_of(&res) && truthy(res.get("reason")) {
                l.set("floorReason", res.get("reason").clone());
            }
        });
        self.lake_own(&placed_of(&res));
        for q in &seeds {
            if is_fluid(wv(env), q[0], q[1], q[2]) {
                let mut st = self.st();
                if st.floor_pending.len() < 600 && !st.floor_pending.contains(q) {
                    st.floor_pending.push(*q);
                }
            } else {
                self.st().floor_pending.retain(|p| p != q);
            }
        }
        let left = seeds
            .iter()
            .filter(|q| is_fluid(wv(env), q[0], q[1], q[2]))
            .count();
        self.r.set("floorLeft", j::i(left as i64));
        self.floor_busy = false;
    }

    /// pit.js `floorFirst(c)`: fluid right under a still solid cell is closed against the cell's bottom face, blind.
    async fn floor_first(&mut self, env: &mut dyn PitEnv, c: C3) {
        if !self.lake_on(env)
            || env.flag("PIT_FLOOR").as_deref() == Some("0")
            || env.flag("PIT_FLOOR_FIRST").as_deref() == Some("0")
        {
            return;
        }
        let q = [c[0], c[1] - 1, c[2]];
        if q[1] < self.plan.box_.bottom
            || !is_fluid(wv(env), q[0], q[1], q[2])
            || !is_solid(wv(env), c[0], c[1], c[2])
        {
            return;
        }
        let Some(item) = seal_item(env, 1.0) else {
            return;
        };
        let a = j::o(vec![
            ("x", j::i(q[0].into())),
            ("y", j::i(q[1].into())),
            ("z", j::i(q[2].into())),
            ("item", j::s(&item)),
            ("fluid", j::b(true)),
            ("temp", j::s("lake")),
            ("blind", j::b(true)),
        ]);
        let p = env.exec("place", a, ExecOpt::default()).await;
        let okp = ok_of(&p);
        self.lake_stats(|l| {
            if okp {
                l.add("floorsFirst", 1.0);
                l.add("filled", 1.0);
            } else {
                l.add("floorFirstFailed", 1.0);
            }
        });
        if okp {
            self.lake_own(&[q]);
        }
    }

    fn rd(&self, extra: Vec<(&str, Json)>) -> Json {
        self.r.spread_into(j::o(extra))
    }
    fn side(&self, r: &Json, extra: Vec<(&str, Json)>) -> Json {
        self.r.spread_into(detail_with(r, extra))
    }

    /// pit.js `goToStation(S, handle, env, open, r)`: None when the bot stands there or cannot be brought closer, else the failure.
    pub fn go_to_station<'a>(
        &'a mut self,
        env: &'a mut dyn PitEnv,
        s: C3,
    ) -> Step<'a, Option<Json>> {
        Box::pin(async move {
            let (
                mut rejoins,
                mut routed,
                mut launches,
                mut edges,
                mut bridges,
                mut descents,
                mut lifts,
                mut walks,
                mut stairs,
                mut navs,
            ) = (0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
            let hd = |a: C3| hypot([f64::from(a[0] - s[0]), f64::from(a[2] - s[2])]);
            for _t in 0..10 {
                if self.r.num("rose") > 0.0 && env.temp_size() > 0 {
                    env.clean_temp().await;
                }
                let here = env.here();
                if here == s {
                    return None;
                }
                if env.wrong_dim() {
                    return Some(failed(
                        "wrong_dimension",
                        self.rd(vec![
                            ("why", j::s("the bot is not in the dimension of the job")),
                            ("botSide", j::b(true)),
                            ("stage", j::s("dimension")),
                            ("cell", xyz(s)),
                        ]),
                    ));
                }
                let far = hd(here) > 64.0 || env.kind(s[0], s[1], s[2]) == K::Unknown;
                if far && env.has_rejoin() {
                    if rejoins >= 2 {
                        return Some(failed(
                            "unreachable",
                            self.rd(vec![
                                (
                                    "why",
                                    j::s("still far from the station after being sent back"),
                                ),
                                ("botSide", j::b(true)),
                                ("stage", j::s("rejoin")),
                                ("cell", xyz(s)),
                            ]),
                        ));
                    }
                    rejoins += 1;
                    let mut jr = env.rejoin(s).await;
                    if !ok_of(&jr) && reason_of(&jr) == Some("refused") && env.has_travel() {
                        let t = env
                            .travel(
                                j::o(vec![("x", j::i(s[0].into())), ("z", j::i(s[2].into()))]),
                                j::o(vec![("near", j::i(12))]),
                            )
                            .await;
                        jr = if ok_of(&t) {
                            j::o(vec![("ok", j::b(true))])
                        } else {
                            let w = if truthy(t.get("detail").get("why")) {
                                tmpl(t.get("detail").get("why"))
                            } else {
                                trees::reason_text(&t)
                            };
                            j::o(vec![
                                ("ok", j::b(false)),
                                ("reason", t.get("reason").clone()),
                                (
                                    "detail",
                                    detail_with(
                                        &t,
                                        vec![(
                                            "why",
                                            j::s(&format!("walking back to the job failed: {w}")),
                                        )],
                                    ),
                                ),
                            ])
                        };
                    }
                    if !ok_of(&jr) {
                        let reason = match reason_of(&jr) {
                            Some(r) if !r.is_empty() => r.to_string(),
                            _ => "unreachable".into(),
                        };
                        let d = self.side(
                            &jr,
                            vec![
                                ("botSide", j::b(true)),
                                ("stage", j::s("rejoin")),
                                ("cell", xyz(s)),
                            ],
                        );
                        return Some(failed(&reason, d));
                    }
                    self.r.add("rejoined", 1.0);
                    continue;
                }
                let prof = env.profile();
                let void_below = prof.is_some_and(|p| p.0);
                if env.has_travel()
                    && walks < 2
                    && void_below
                    && hd(here) + f64::from((here[1] - s[1]).abs()) > 0.0
                {
                    walks += 1;
                    let q = env
                        .travel(xyz(s), j::o(vec![("near", j::i(0)), ("nearY", j::i(0))]))
                        .await;
                    if ok_of(&q) {
                        self.r.add("walked3", 1.0);
                        continue;
                    }
                    if matches!(
                        reason_of(&q),
                        Some("died" | "disconnected" | "cancelled" | "wrong_dimension")
                    ) {
                        let d = self.side(
                            &q,
                            vec![
                                ("botSide", j::b(true)),
                                ("stage", j::s("walk")),
                                ("cell", xyz(s)),
                            ],
                        );
                        return Some(failed(reason_of(&q).unwrap_or(""), d));
                    }
                    self.r.set("walkFail", or_undef(q.get("reason")));
                    let mut wf = self
                        .r
                        .get("walkFails")
                        .cloned()
                        .unwrap_or_else(|| j::a(vec![]));
                    if wf.items().len() < 6 {
                        let pack: f64 = [
                            "cobblestone",
                            "end_stone",
                            "cobbled_deepslate",
                            "dirt",
                            "netherrack",
                            "stone",
                        ]
                        .iter()
                        .map(|b| env.have(b))
                        .sum();
                        let qd = q.get("detail");
                        let w = if truthy(qd.get("why")) {
                            qd.get("why")
                        } else {
                            qd.get("goal")
                        };
                        let wtxt = if truthy(w) {
                            cut(&tmpl(w), 80)
                        } else {
                            String::new()
                        };
                        let mut e = vec![
                            ("reason", q.get("reason").clone()),
                            ("from", xyz(here)),
                            ("to", xyz(s)),
                            ("at", xyz(env.here())),
                            ("pack", j::n(pack)),
                            ("why", j::s(&wtxt)),
                        ];
                        if truthy(qd.get("move3")) {
                            e.push(("m3", qd.get("move3").clone()));
                        }
                        if truthy(qd.get("voidnav")) {
                            e.push(("vn", qd.get("voidnav").clone()));
                        }
                        if let Json::Arr(v) = &mut wf {
                            v.push(j::o(e));
                        }
                    }
                    self.r.set("walkFails", wf);
                }
                let gap = if env.has_bridge() && bridges + edges < 4 && hd(here) > 3.0 {
                    env.gap_on(s)
                } else {
                    None
                };
                if gap.is_none()
                    && env.has_bridge()
                    && launches < 1
                    && void_below
                    && hd(here) > 24.0
                {
                    launches += 1;
                    let lcs = env.launch_cells(s);
                    let tried = if lcs.is_empty() {
                        "none".to_string()
                    } else {
                        lcs.iter()
                            .map(|c| format!("{} {} {}", c[0], c[1], c[2]))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    self.r.set("launchTried", j::s(&tried));
                    let mut went = false;
                    for lc in lcs {
                        let m = env
                            .exec("move_to", xyz(lc), ExecOpt::ticks(STATION_TICKS))
                            .await;
                        if ok_of(&m) {
                            went = true;
                            self.r.add("launched", 1.0);
                            break;
                        }
                    }
                    if went {
                        continue;
                    }
                }
                if let Some((edge, at_edge)) = gap {
                    if !at_edge && edges < 2 {
                        edges += 1;
                        let m = env
                            .exec(
                                "move_to",
                                xyz([edge[0], here[1], edge[1]]),
                                ExecOpt::ticks(STATION_TICKS),
                            )
                            .await;
                        if ok_of(&m) {
                            continue;
                        }
                        let reason = reason_of(&m)
                            .filter(|r| !r.is_empty())
                            .unwrap_or("unreachable")
                            .to_string();
                        let d = self.side(
                            &m,
                            vec![
                                ("botSide", j::b(true)),
                                ("stage", j::s("gap_edge")),
                                ("cell", xyz(s)),
                            ],
                        );
                        return Some(failed(&reason, d));
                    }
                    if at_edge && bridges < 3 {
                        bridges += 1;
                        let b = env
                            .bridge_toward(xyz(s), j::o(vec![("road", j::b(true))]))
                            .await;
                        if ok_of(&b) {
                            self.r
                                .add("bridged", b.get("placed").num().unwrap_or(f64::NAN));
                            continue;
                        }
                        let reason = reason_of(&b)
                            .filter(|r| !r.is_empty())
                            .unwrap_or("unreachable")
                            .to_string();
                        let d = self.side(
                            &b,
                            vec![
                                ("botSide", j::b(true)),
                                ("stage", j::s("gap")),
                                ("cell", xyz(s)),
                            ],
                        );
                        return Some(failed(&reason, d));
                    }
                }
                let above = s[1] - here[1];
                let floor = [1, 2, 3]
                    .iter()
                    .any(|d| is_solid(wv(env), s[0], s[1] - d, s[2]));
                if self.open(env, s) && !floor && above < 3 {
                    return None;
                }
                if env.has_lift() && lifts < 2 && (above.abs() >= 3 || hd(here) > 24.0) {
                    lifts += 1;
                    let l = env.lift(s, j::o(vec![("skipSame", j::b(true))])).await;
                    if ok_of(&l) {
                        self.r.add("lifted", 1.0);
                        continue;
                    }
                    self.r.set("liftFail", or_undef(l.get("reason")));
                }
                if self.open(env, s) && floor {
                    let m = env
                        .exec("move_to", xyz(s), ExecOpt::ticks(STATION_TICKS))
                        .await;
                    if ok_of(&m) {
                        return None;
                    }
                    self.r.set("moveFail", j::s(&reason_why(&m, 60, true)));
                    if env.has_nav() && navs < 1 && !fatal(&m) {
                        navs += 1;
                        match self.station_nav(env, s, "pit: to the station").await {
                            Nav::Fatal(g) => return Some(g),
                            Nav::Ok => continue,
                            Nav::Failed => {}
                        }
                    }
                }
                if !self.open(env, s) && env.has_nav() && navs < 1 && hd(here) > 2.0 {
                    navs += 1;
                    match self.station_nav(env, s, "pit: to a closed station").await {
                        Nav::Fatal(g) => return Some(g),
                        Nav::Ok => continue,
                        Nav::Failed => {}
                    }
                }
                if env.has_run() && above >= 3 && hd(here) <= 24.0 {
                    if env.crowded() {
                        if env.has_step_aside() {
                            env.step_aside().await;
                        } else if env.has_recover() {
                            env.recover(3, &Json::Null).await;
                        }
                    }
                    let lv = s[1] - env.here()[1];
                    if lv < 1 {
                        continue;
                    }
                    let mut p = env
                        .run("pillar", j::o(vec![("levels", j::i(320.min(lv).into()))]))
                        .await;
                    if !ok_of(&p)
                        && (reason_of(&p) == Some("not_confirmed")
                            || truthy(p.get("detail").get("crowded")))
                        && (env.has_step_aside() || env.has_recover())
                    {
                        if env.has_step_aside() {
                            env.step_aside().await;
                        } else {
                            env.recover(3, &Json::Null).await;
                        }
                        let lv2 = 1.max(s[1] - env.here()[1]);
                        p = env
                            .run("pillar", j::o(vec![("levels", j::i(lv2.into()))]))
                            .await;
                    }
                    let last = p.get("detail").get("last");
                    if truthy(last) {
                        env.temp_set(c3(last));
                    }
                    self.r.add("rose", levels_of(&p));
                    if !ok_of(&p) {
                        let reason = p.get("reason").clone();
                        let d = self.side(&p, vec![("cell", xyz(s)), ("stage", j::s("rise"))]);
                        return Some(j::o(vec![
                            ("ok", j::b(false)),
                            ("reason", reason),
                            ("detail", d),
                        ]));
                    }
                    continue;
                }
                if env.has_run()
                    && above <= -3
                    && descents < 2
                    && hd(here) <= 24.0
                    && is_high(env, here)
                {
                    descents += 1;
                    let lv = 80.min(here[1] - s[1]);
                    let d = env
                        .run("descend", j::o(vec![("levels", j::i(lv.into()))]))
                        .await;
                    let got = levels_of(&d);
                    self.r.add("descended", got);
                    if got != 0.0 {
                        continue;
                    }
                    self.r.set("descendFail", or_undef(d.get("reason")));
                }
                if above <= -4 && stairs < 2 {
                    stairs += 1;
                    let (ok, steps, reason) = self.stair_down(env, s).await;
                    self.r.add("stairSteps", f64::from(steps));
                    if ok && steps > 0 {
                        continue;
                    }
                    if !ok && matches!(reason.as_str(), "died" | "disconnected" | "cancelled") {
                        return Some(failed(
                            &reason,
                            self.rd(vec![
                                ("botSide", j::b(true)),
                                ("stage", j::s("stairs")),
                                ("cell", xyz(s)),
                            ]),
                        ));
                    }
                    self.r
                        .set("stairFail", if ok { undef() } else { j::s(&reason) });
                }
                if env.has_rejoin() && (hd(here) > 24.0 || above.abs() > 24) {
                    if env.has_travel() && routed < 2 {
                        routed += 1;
                        let t = if routed == 1 {
                            env.travel(xyz(s), j::o(vec![("near", j::i(2))])).await
                        } else {
                            env.travel(
                                j::o(vec![
                                    ("x", j::i(s[0].into())),
                                    ("z", j::i(s[2].into())),
                                    ("level", j::i(s[1].into())),
                                ]),
                                j::o(vec![("near", j::i(8)), ("nearY", j::i(6))]),
                            )
                            .await
                        };
                        if ok_of(&t) {
                            self.r.add("routed", 1.0);
                            continue;
                        }
                        let prev = match self.r.get("routeFail") {
                            Some(v) if truthy(v) => format!("{},", tmpl(v)),
                            _ => String::new(),
                        };
                        self.r.set(
                            "routeFail",
                            j::s(&format!("{prev}{}", reason_why(&t, 70, false))),
                        );
                    }
                    let lt = match self.r.get("launchTried") {
                        Some(v) if truthy(v) => format!(" (launch cell: {})", tmpl(v)),
                        _ => String::new(),
                    };
                    return Some(failed(
                        "unreachable",
                        self.rd(vec![
                            (
                                "why",
                                j::s(&format!(
                                    "too far from the station to dig a corridor toward it{lt}"
                                )),
                            ),
                            ("botSide", j::b(true)),
                            ("stage", j::s("station")),
                            ("cell", xyz(s)),
                            ("at", xyz(here)),
                        ]),
                    ));
                }
                let next = line_cells(here, s, s[1]).into_iter().find(|&c| {
                    !self.open(env, c) && !unbreakable(env.name(c[0], c[1], c[2]).as_deref())
                });
                let next = next?;
                if let Some(bx) = env.within() {
                    if !(next[0] >= bx.x0
                        && next[0] <= bx.x1
                        && next[2] >= bx.z0
                        && next[2] <= bx.z1
                        && next[1] <= bx.top
                        && next[1] >= bx.bottom)
                    {
                        self.r.add("outside", 1.0);
                        return None;
                    }
                }
                match self.handle(env, next, true).await {
                    CellRes::Fail(f) => return Some(f),
                    CellRes::Ok | CellRes::Defer => {}
                }
                self.r.add("corridor", 1.0);
            }
            None
        })
    }

    /// The NAV trip of goToStation (both places): Some(failure) for a fatal end; `navOk` marks a success (the caller goes round again).
    async fn station_nav(&mut self, env: &mut dyn PitEnv, s: C3, why: &str) -> Nav {
        let t0 = env.now();
        let o = j::o(vec![
            ("near", j::i(0)),
            ("nearY", j::i(0)),
            ("why", j::s(why)),
            ("deadline", j::n(env.now() + NAV_TRIP_MS)),
        ]);
        let g = env.nav(xyz(s), o).await;
        self.r.add("navMs", env.now() - t0);
        self.r.add("navStation", 1.0);
        if fatal(&g) {
            let reason = reason_of(&g).unwrap_or("").to_string();
            let d = self.side(
                &g,
                vec![
                    ("botSide", j::b(true)),
                    ("stage", j::s("station_nav")),
                    ("cell", xyz(s)),
                ],
            );
            return Nav::Fatal(failed(&reason, d));
        }
        if ok_of(&g) {
            return Nav::Ok;
        }
        self.r.set("navFail", j::s(&reason_why(&g, 60, false)));
        Nav::Failed
    }

    /// pit.js `stairDown(S, handle, env, r)`: (ok, steps, reason).
    fn stair_down<'a>(
        &'a mut self,
        env: &'a mut dyn PitEnv,
        s: C3,
    ) -> Step<'a, (bool, u32, String)> {
        Box::pin(async move {
            let bx = env.within();
            let in_box = |x: i32, z: i32| {
                bx.is_none_or(|b| x >= b.x0 && x <= b.x1 && z >= b.z0 && z <= b.z1)
            };
            let c0 = env.here();
            if !in_box(c0[0], c0[2]) && env.has_travel() {
                let _ = env
                    .travel(
                        j::o(vec![("x", j::i(s[0].into())), ("z", j::i(s[2].into()))]),
                        j::o(vec![("near", j::i(1))]),
                    )
                    .await;
            }
            let mut h = env.here();
            if !in_box(h[0], h[2]) {
                return (false, 0, "outside".into());
            }
            let t0 = env.now();
            let (mut steps, mut fails, mut handled_at, mut dir) =
                (0u32, 0u32, String::new(), -1i32);
            while steps < STAIR_STEPS && env.now() - t0 < STAIR_MS {
                if env.cancelled() {
                    return (false, steps, "cancelled".into());
                }
                h = env.here();
                if s[1] - h[1] > -3 {
                    return (true, steps, String::new());
                }
                if env.has_run() && is_high(env, h) {
                    let lv = 80.min(h[1] - s[1]);
                    let d = env
                        .run("descend", j::o(vec![("levels", j::i(lv.into()))]))
                        .await;
                    if levels_of(&d) != 0.0 {
                        steps += 1;
                        fails = 0;
                        continue;
                    }
                }
                let ok = |i: i32| {
                    in_box(
                        h[0] + STAIR_DIRS[i as usize].1,
                        h[2] + STAIR_DIRS[i as usize].2,
                    )
                };
                if dir < 0 {
                    let (dx, dz) = (s[0] - h[0], s[2] - h[2]);
                    dir = if dx == 0 && dz == 0 {
                        0
                    } else if dx.abs() >= dz.abs() {
                        if dx > 0 {
                            1
                        } else {
                            3
                        }
                    } else if dz > 0 {
                        2
                    } else {
                        0
                    };
                }
                let mut k = 0;
                while k < 4 && !ok(dir) {
                    dir = (dir + 1) % 4;
                    k += 1;
                }
                let (name, dx, dz) = STAIR_DIRS[dir as usize];
                let t = env
                    .exec(
                        "tunnel",
                        j::o(vec![("dir", j::s(name)), ("dy", j::i(-1))]),
                        ExecOpt::default(),
                    )
                    .await;
                if ok_of(&t) {
                    steps += 1;
                    fails = 0;
                    continue;
                }
                if fatal(&t) {
                    return (false, steps, reason_of(&t).unwrap_or("").to_string());
                }
                let w = t.get("detail").get("why");
                let sw = if truthy(w) {
                    format!(" ({})", cut(&tmpl(w), 40))
                } else {
                    String::new()
                };
                self.r
                    .set("stairWhy", j::s(&format!("{}{sw}", trees::reason_text(&t))));
                fails += 1;
                let here_k = key(h);
                if fails >= 4 && handled_at != here_k {
                    handled_at = here_k;
                    for c in [
                        [h[0] + dx, h[1] + 1, h[2] + dz],
                        [h[0] + dx, h[1], h[2] + dz],
                        [h[0] + dx, h[1] - 1, h[2] + dz],
                    ] {
                        if env.kind(c[0], c[1], c[2]) == K::Air {
                            continue;
                        }
                        if let CellRes::Fail(f) = self.handle(env, c, true).await {
                            if fatal(&f) {
                                return (false, steps, reason_of(&f).unwrap_or("").to_string());
                            }
                        }
                    }
                    continue;
                }
                if fails >= 10 {
                    let r = reason_of(&t)
                        .filter(|r| !r.is_empty())
                        .unwrap_or("stuck")
                        .to_string();
                    return (false, steps, r);
                }
                dir = (dir + 1) % 4;
            }
            (false, steps, "timeout".into())
        })
    }

    // ---- the expert method -------------------------------------------------------------------------------------------------------

    fn left_cells(&self, env: &dyn PitEnv) -> Vec<C3> {
        let busy = self.tree_busy();
        self.cells
            .cells
            .iter()
            .copied()
            .filter(|&c| {
                !self.open(env, c)
                    && !unbreakable(env.name(c[0], c[1], c[2]).as_deref())
                    && !(busy && is_tree_at(wv(env), c))
            })
            .collect()
    }

    /// pit_expert.js `runExpert(c)`.
    async fn run_expert(&mut self, env: &mut dyn PitEnv) -> Json {
        let meta = self.region.meta.clone();
        let layer = self.unit_layer();
        let band = meta.band;
        let (ox, oz) = (meta.r.x0, meta.r.z0);
        let yb = meta.top - band * layer - (band - 1);
        let model = env.pit_model();
        let stats0 = Obj::new(vec![
            ("stations", j::i(0)),
            ("cells", j::i(0)),
            ("planMs", j::i(0)),
            ("fails", j::i(0)),
            (
                "model",
                j::s(&model.as_ref().map_or("greedy".to_string(), |m| {
                    m.name.clone().unwrap_or_else(|| "net".into())
                })),
            ),
        ]);
        self.r.set("expert", stats0.json());
        let mut failed_cols: HashSet<(i32, i32)> = HashSet::new();
        let mut failures: Vec<Json> = Vec::new();
        let mut supports: HashSet<C3> = HashSet::new();
        let (mut last_n, mut fails_row) = (0usize, 0u32);
        let mut first: Option<Json> = None;
        let t_unit = env.now();
        let mut last_tried = false;
        let mut t = 0f64;
        while t < M::MAX_STATIONS {
            let tt = t;
            t += 1.0;
            if env.cancelled() {
                return failed("cancelled", self.r.json());
            }
            if env.now() - t_unit > PE::UNIT_MS {
                return first.unwrap_or_else(|| {
                    failed(
                        "timeout",
                        self.rd(vec![
                            (
                                "why",
                                j::s(&format!(
                                    "the unit's stations took more than {} min",
                                    PE::UNIT_MS / 60000.0
                                )),
                            ),
                            ("stage", j::s("expert")),
                        ]),
                    )
                });
            }
            if env.wrong_dim() {
                return failed(
                    "wrong_dimension",
                    self.rd(vec![
                        ("why", j::s("the bot is not in the dimension of the job")),
                        ("botSide", j::b(true)),
                        ("stage", j::s("dimension")),
                    ]),
                );
            }
            let t0 = env.now();
            let here = env.here();
            let m = self.model_now(env, ox, oz, yb);
            if M::band_left(&m) == 0 {
                break;
            }
            let bot = [
                (here[0] - ox).clamp(0, M::N as i32 - 1) as usize,
                (here[2] - oz).clamp(0, M::N as i32 - 1) as usize,
            ];
            let Some(obs) = M::observe(&M::Input {
                m: &m,
                bot,
                t: tt,
                last_n: last_n as f64,
            }) else {
                break;
            };
            let (feet, _) = M::columns(&m);
            let mut floor_ok = [[false; M::N]; M::N];
            for (x, row) in floor_ok.iter_mut().enumerate() {
                for (z, v) in row.iter_mut().enumerate() {
                    let k = env.kind(ox + x as i32, yb + i32::from(feet[x][z]) - 1, oz + z as i32);
                    *v = k == K::Solid || k == K::Partial;
                }
            }
            let floored = |x: usize, z: usize| floor_ok[x][z];
            let mut ban: Vec<usize> = Vec::new();
            for (k, q) in obs.cand.iter().enumerate() {
                if failed_cols.contains(&(q.x as i32, q.z as i32)) || !floored(q.x, q.z) {
                    ban.push(k);
                }
            }
            let k = crate::experts::pit::policy::choose(model.as_deref(), &obs, &ban);
            let mut q: Option<Pick> = (k >= 0).then(|| {
                let c = obs.cand[k as usize];
                Pick {
                    x: c.x,
                    z: c.z,
                    depth: c.depth,
                    n: c.n,
                    score: 0.0,
                    fy: None,
                }
            });
            if q.is_none() {
                q = PE::hop_station(&m, bot, &|x, z| {
                    failed_cols.contains(&(x as i32, z as i32)) || !floored(x, z)
                });
                if q.is_some() {
                    self.expert_add("hops", 1.0);
                }
            }
            if q.is_none() {
                q = PE::footing_station(&m, wv(env), ox, oz, yb, &|x, z| {
                    failed_cols.contains(&(x as i32, z as i32))
                });
                if q.is_some() {
                    self.expert_add("footings", 1.0);
                }
            }
            self.expert_add("planMs", env.now() - t0);
            let Some(q) = q else {
                let left = M::band_left(&m);
                if first.is_none() && left > 0 {
                    let mut rest: Vec<C3> = Vec::new();
                    for (x, mx) in m.iter().enumerate() {
                        for (z, col) in mx.iter().enumerate() {
                            for (y, &v) in col.iter().enumerate() {
                                if v == M::SOLID {
                                    rest.push([ox + x as i32, yb + y as i32, oz + z as i32]);
                                }
                            }
                        }
                    }
                    let bare_c = |c: C3| {
                        ![1, 2, 3].iter().any(|d| {
                            let k = env.kind(c[0], c[1] - d, c[2]);
                            k == K::Solid || k == K::Partial
                        })
                    };
                    let stations = self
                        .r
                        .get("expert")
                        .map_or(0.0, |e| e.get("stations").num().unwrap_or(0.0));
                    if !rest.is_empty()
                        && rest.iter().all(|&c| bare_c(c) && supports.contains(&c))
                        && stations > 0.0
                    {
                        for &c in &rest {
                            self.st().accepted.insert(c);
                        }
                        self.r.add("skipped", rest.len() as f64);
                        self.r.add("floating", rest.len() as f64);
                        self.r.set("supports", j::i(rest.len() as i64));
                        break;
                    }
                }
                if let Some(lr) = self.last_resort(env, &mut last_tried).await {
                    return lr;
                }
                return first.unwrap_or_else(|| {
                    failed(
                        "unreachable",
                        self.rd(vec![
                            ("why", j::s(&format!("{left} cells of the band are left and no station can reach them"))),
                            ("stage", j::s("expert")),
                            ("left", j::i(left as i64)),
                        ]),
                    )
                });
            };
            let fz =
                q.fy.unwrap_or_else(|| i32::from(M::columns(&m).0[q.x][q.z]));
            let s = [ox + q.x as i32, yb + fz, oz + q.z as i32];
            self.expert_add("stations", 1.0);
            let mut g = if here == s {
                None
            } else {
                self.go_to_station(env, s).await
            };
            if g.is_none() {
                let at = env.here();
                if at != s {
                    g = Some(failed(
                        "unreachable",
                        self.rd(vec![
                            ("why", j::s("could not stand at the station")),
                            ("stage", j::s("expert_station")),
                            ("cell", xyz(s)),
                            ("at", xyz(at)),
                        ]),
                    ));
                }
            }
            if let Some(g) = g {
                if first.is_none() {
                    first = Some(g.clone());
                }
                self.expert_add("fails", 1.0);
                for dx in -3..=3 {
                    for dz in -3..=3 {
                        failed_cols.insert((q.x as i32 + dx, q.z as i32 + dz));
                    }
                }
                if matches!(
                    reason_of(&g),
                    Some("died" | "disconnected" | "cancelled" | "wrong_dimension")
                ) {
                    return g;
                }
                fails_row += 1;
                if fails_row >= PE::MAX_FAILS_ROW {
                    let lr = self.last_resort(env, &mut last_tried).await;
                    return lr.unwrap_or(g);
                }
                continue;
            }
            fails_row = 0;
            supports.insert([s[0], s[1] - 1, s[2]]);
            let eye = [
                f64::from(s[0]) + 0.5,
                f64::from(s[1]) + 1.62,
                f64::from(s[2]) + 0.5,
            ];
            let mut set: Vec<C3> = M::dig_set(&m, q.x, q.z, fz, q.depth as i32)
                .into_iter()
                .map(|[cx, cz, y]| [ox + cx as i32, yb + y as i32, oz + cz as i32])
                .collect();
            let hz = |a: C3| {
                hypot([
                    f64::from(a[0]) + 0.5 - eye[0],
                    f64::from(a[2]) + 0.5 - eye[2],
                ])
            };
            set.sort_by(|a, b| {
                (b[1] - a[1])
                    .cmp(&0)
                    .then_with(|| super::pit::js_cmp(hz(*a) - hz(*b)))
            });
            let mut dug = 0usize;
            for cell in set {
                if self.open(env, cell) {
                    continue;
                }
                {
                    let at = env.here();
                    if at != s {
                        let _ = self.go_to_station(env, s).await;
                        if env.here() != s {
                            self.r.add("movedAway", 1.0);
                            break;
                        }
                    }
                }
                let mut res = self.handle(env, cell, false).await;
                if matches!(res, CellRes::Fail(_)) {
                    let at2 = env.here();
                    if at2 != s {
                        let _ = self.go_to_station(env, s).await;
                        if env.here() == s {
                            res = self.handle(env, cell, false).await;
                        }
                    }
                }
                match res {
                    CellRes::Defer => {
                        self.r.add("deferred", 1.0);
                        continue;
                    }
                    CellRes::Fail(f) => {
                        if !reason_of(&f).is_some_and(cell_fail) || !failures.is_empty() {
                            return failures.first().cloned().unwrap_or(f);
                        }
                        failures.push(f);
                        self.r.set("failedCells", j::i(failures.len() as i64));
                        failed_cols.insert((q.x as i32, q.z as i32));
                        continue;
                    }
                    CellRes::Ok => {}
                }
                if self.open(env, cell) {
                    dug += 1;
                }
            }
            last_n = dug;
            self.expert_add("cells", dug as f64);
            if self.r.num("mined") > 0.0 && env.has_items() {
                let sd = sweep_drops(env, s).await;
                self.r.add("picked", sd.get("picked").num().unwrap_or(0.0));
                self.r.add("seen", sd.get("seen").num().unwrap_or(0.0));
                if sd.has("fail") {
                    self.r.set("pickFail", sd.get("fail").clone());
                }
            }
            if dug == 0 {
                failed_cols.insert((q.x as i32, q.z as i32));
            }
        }
        if let Some(f0) = failures.first() {
            let d = detail_with(
                f0,
                vec![
                    ("failedCells", j::i(failures.len() as i64)),
                    ("mined", j::n(self.r.num("mined"))),
                ],
            );
            return j::merge(f0.clone(), j::o(vec![("detail", d)]));
        }
        let left = self.left_cells(env).len();
        let stations = self
            .r
            .get("expert")
            .map_or(0.0, |e| e.get("stations").num().unwrap_or(0.0));
        if left > 0 && stations >= M::MAX_STATIONS {
            return failed(
                "timeout",
                self.rd(vec![
                    (
                        "why",
                        j::s(&format!(
                            "{left} cells left after {} stations",
                            M::MAX_STATIONS
                        )),
                    ),
                    ("stage", j::s("expert")),
                    ("left", j::i(left as i64)),
                ]),
            );
        }
        let cells_n = self
            .r
            .get("expert")
            .map_or(0.0, |e| e.get("cells").num().unwrap_or(0.0));
        let bps = if stations > 0.0 {
            crate::skills::runner::js_round((cells_n / stations) * 10.0) / 10.0
        } else {
            0.0
        };
        self.r.set("blocksPerStation", j::n(bps));
        self.ok()
    }

    fn unit_layer(&self) -> i32 {
        (self.u / self.region.rows.max(1)) as i32
    }

    fn expert_add(&mut self, k: &str, n: f64) {
        let mut e = match self.r.get("expert") {
            Some(Json::Obj(v)) => Obj(v.clone()),
            _ => Obj::default(),
        };
        e.add(k, n);
        self.r.set("expert", e.json());
    }

    fn model_now(&self, env: &dyn PitEnv, ox: i32, oz: i32, yb: i32) -> M::Grid {
        let busy = self.tree_busy();
        let dim = env.me().map(|_| env.dim());
        let open = |c: C3| self.open(env, c);
        let own = |c: C3| {
            env.temp_has(c)
                || dim
                    .as_ref()
                    .is_some_and(|d| env.temp_kind(d, c).is_some_and(|k| k != "lake"))
                || (busy && is_tree_at(wv(env), c))
        };
        let st = self.st();
        PE::build_model(
            wv(env),
            self.plan,
            &st,
            self.region,
            ox,
            oz,
            yb,
            &open,
            &own,
        )
    }

    /// pit_expert.js `lastResort()`: a few cells no station reaches go through the cell rule, once per unit.
    async fn last_resort(&mut self, env: &mut dyn PitEnv, tried: &mut bool) -> Option<Json> {
        let rest = self.left_cells(env);
        if *tried || rest.is_empty() || rest.len() > PE::LAST_CELLS {
            return None;
        }
        *tried = true;
        self.expert_add("lastResort", rest.len() as f64);
        for &cell in &rest {
            if let CellRes::Fail(f) = self.handle(env, cell, true).await {
                if matches!(
                    reason_of(&f),
                    Some("died" | "disconnected" | "cancelled" | "wrong_dimension")
                ) {
                    return Some(f);
                }
            }
        }
        if self.left_cells(env).is_empty() {
            Some(j::o(vec![
                ("ok", j::b(true)),
                ("reason", Json::Null),
                (
                    "detail",
                    self.rd(vec![("lastResort", j::i(rest.len() as i64))]),
                ),
            ]))
        } else {
            None
        }
    }
}

/// pit.js `sweepDrops(env, S)`: item entities near the station, nearest first; cheap stone and dirt are left once the pack has enough.
pub async fn sweep_drops(env: &mut dyn PitEnv, s: C3) -> Json {
    let keep = crate::work::bot::janitor::Policy::default().keep;
    let near = [
        f64::from(s[0]) + 0.5,
        f64::from(s[1]),
        f64::from(s[2]) + 0.5,
    ];
    let list: Vec<super::pit_env::Drop> = env.items(near, 7.0).await.into_iter().take(40).collect();
    let seen = list.len();
    let (mut n, mut fail): (usize, Option<Json>) = (0, None);
    for it in &list {
        let max = keep.iter().find(|k| k.0 == it.name).map_or(16.0, |k| k.2);
        if crate::work::values::value_of(&it.name, &[]) <= 5.0 && env.have(&it.name) >= max {
            continue;
        }
        let p = env
            .exec(
                "pickup",
                j::o(vec![("entity", it.id.clone())]),
                ExecOpt::default(),
            )
            .await;
        if ok_of(&p) {
            n += 1;
        } else {
            if fail.as_ref().is_none_or(|f| !truthy(f)) {
                fail = Some(p.get("reason").clone());
            }
            if fatal(&p) {
                break;
            }
        }
    }
    let mut o = vec![("picked", j::i(n as i64)), ("seen", j::i(seen as i64))];
    if let Some(f) = fail.filter(truthy) {
        o.push(("fail", f));
    }
    j::o(o)
}
