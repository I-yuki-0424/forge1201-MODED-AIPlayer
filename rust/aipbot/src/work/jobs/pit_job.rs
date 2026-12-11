//! src/work/jobs/pit.js `createPitJob` and the job's passes: the layer gate (`checkLayer`), the audit, pit_sweep.js (the final look chunk by
//! chunk), the end (`cleanTrees`, temps.js `cleanTemps`, `cleanHanging`, `cleanLakeBlocks`, temps.js `toTerrain`), the wrap-up at a time
//! limit, `unitTidy` after each unit, and the water rescue (bot/water.js). The job is the worker's [`Job`] over a crew ledger that also
//! answers the pit's reads ([`PitLedger`]); several bots share one job through the `Arc`s inside it.

use super::pit::{
    audit, cell_left, cell_state, cells_json, is_fluid, layer_rounds, leftover_targets, plan_pit,
    unit_left, AuditState, Method, PitBox, PitLedger, PitState, Plan, PlanOpts, C3, DONE,
    LAYER_HOLD_MS, SEAL_ITEMS, STUCK,
};
use super::pit_env::{ok_of, reason_of, ExecOpt, PitEnv};
use super::pit_lake::{fill_lake, placed_of, LakeOpts, MoveTo};
use super::pit_trees::{self, clear_trees, scan, Look, Tgt, TreeOpts, Trees};
use super::pit_unit::{lk, run_unit, Shared};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use crate::work::bot::env::BotEnv;
use crate::work::bot::worker::{Check, Job, Ledger, Unit};
use crate::work::shared::{read, write};
use crate::work::temps::{clean_near, holds_back, holds_nothing_back, KINDS};
use aipcore::jsmath::hypot;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const SWEEP_ROUNDS: u32 = 5;
pub const SWEEP_REOPEN_MAX: u32 = 5;
/// B2 (unit b2pittwo): the leftover pass's bounds per unit (a unit's band is 512 cells; what is left after its rounds is a few)
pub const LEFTOVER_MS: f64 = 90_000.0;
pub const LEFTOVER_CELLS: f64 = 64.0;
/// B2 (unit b2mbwater): the end's deep leftover pass (pillar from the pit's floor up to the cell and back down), game ms.
pub const LEFTOVER_DEEP_MS: f64 = 300_000.0;

/// The crew ledger as the pit job needs it: the worker's calls and the pit's reads.
pub trait PitCrew: Ledger + PitLedger {}
impl<T: Ledger + PitLedger> PitCrew for T {}

/// createPitJob's ledger wrapper: once the job is wrapped up nothing is claimed and the ledger reads finished.
pub struct Wrapped<L> {
    pub inner: L,
    pub wrapping: Arc<AtomicBool>,
}
impl<L: PitCrew> Ledger for Wrapped<L> {
    fn join(&mut self, id: &str) {
        self.inner.join(id)
    }
    fn leave(&mut self, id: &str, now: f64) {
        self.inner.leave(id, now)
    }
    fn heartbeat(&mut self, id: &str, now: f64) {
        self.inner.heartbeat(id, now)
    }
    fn lease_ms(&self) -> f64 {
        self.inner.lease_ms()
    }
    fn claim(
        &mut self,
        id: &str,
        pos: [f64; 2],
        now: f64,
        batch: f64,
    ) -> Option<crate::work::bot::worker::Claim> {
        if self.wrapping.load(Ordering::SeqCst) {
            return None;
        }
        self.inner.claim(id, pos, now, batch)
    }
    fn gate(&self) -> bool {
        self.inner.gate()
    }
    fn need_check(&mut self, id: &str, now: f64) -> Option<Check> {
        self.inner.need_check(id, now)
    }
    fn check_done(&mut self, id: &str, region: &Json, layer: i64, now: f64, ok: bool) {
        self.inner.check_done(id, region, layer, now, ok)
    }
    fn finished(&self) -> bool {
        self.wrapping.load(Ordering::SeqCst) || self.inner.finished()
    }
    fn leased(&self) -> usize {
        self.inner.leased()
    }
    fn check_busy(&self, now: f64) -> bool {
        self.inner.check_busy(now)
    }
    fn take_in_way(&mut self, id: &str, now: f64) -> Option<Json> {
        self.inner.take_in_way(id, now)
    }
    fn release(&mut self, id: &str, region: &Json, unit: i64, now: f64, hold_ms: f64) {
        self.inner.release(id, region, unit, now, hold_ms)
    }
    fn done(&mut self, id: &str, region: &Json, unit: i64, now: f64) {
        self.inner.done(id, region, unit, now)
    }
    fn fail(
        &mut self,
        id: &str,
        region: &Json,
        unit: i64,
        reason: &str,
        now: f64,
        detail: &Json,
    ) -> crate::work::bot::worker::FailInfo {
        self.inner.fail(id, region, unit, reason, now, detail)
    }
    fn forfeit(&mut self, id: &str, now: f64) -> bool {
        self.inner.forfeit(id, now)
    }
}
impl<L: PitCrew> PitLedger for Wrapped<L> {
    fn region(&self, id: &str) -> Option<(i64, i64, i64)> {
        self.inner.region(id)
    }
    fn state(&self, id: &str, u: i64) -> u8 {
        self.inner.state(id, u)
    }
    fn requeue_unit(&mut self, id: &str, u: i64, now: f64, hold_ms: f64) -> bool {
        self.inner.requeue_unit(id, u, now, hold_ms)
    }
    fn reopen(&mut self, id: &str, u: i64, now: f64) -> bool {
        self.inner.reopen(id, u, now)
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// service/common.js `PIT_LEDGER`: more attempts per unit than the default, lanes within one layer of each other, the layer gate.
pub fn pit_ledger_opts() -> super::crew::Opts {
    super::crew::Opts {
        gate: true,
        lease_ms: 45000.0,
        max_attempts: 10.0,
        max_lead: f64::INFINITY,
        lanes: true,
        same_limit: 2.0,
        hold_ms: 5000.0,
        // (createPitJob: `new Ledger({lookahead: 2, ...ledgerOpts})`)
        lookahead: 2.0,
        ..super::crew::Opts::default()
    }
}

/// The crew ledger of a pit (`new Ledger(PIT_LEDGER)` with every region of the plan added, in plan order), over `clock`.
pub fn pit_ledger(
    plan: &Plan,
    clock: crate::build::ledger::Clock,
) -> super::crew::Ledger<super::pit::Meta> {
    let mut l = super::crew::Ledger::with_clock(pit_ledger_opts(), clock);
    for r in &plan.regions {
        let sp = super::crew::RegionSpec {
            id: r.id.clone(),
            anchor: super::crew::Pos {
                x: r.anchor[0],
                z: r.anchor[1],
            },
            layers: r.layers.max(0) as usize,
            rows: r.rows.max(0) as usize,
            deps: Vec::new(),
            meta: r.meta.clone(),
            hooks: None,
        };
        // (plan.js makes ids unique and layers / rows >= 1: an add that fails is the JS's throw, which createPitJob passes on)
        let _ = l.add_region(sp);
    }
    l
}

/// The pit job of the work console and of a construct job's pit phase: over the crew ledger.
pub type CrewPit = PitJob<super::crew::Ledger<super::pit::Meta>>;

/// pit_sweep.js `makeSweeper`'s state: the chunks still to look at, the ones a bot is looking at, the looks per chunk.
#[derive(Default)]
pub struct Sweep {
    pub todo: Vec<String>,
    pub busy: HashSet<String>,
    pub seen: Vec<(String, u32)>,
}

/// The job (createPitJob's object), shared by its bots.
pub struct PitJob<L: PitCrew + 'static> {
    pub plan: Arc<Plan>,
    pub st: Shared,
    pub ledger: Arc<Mutex<Wrapped<L>>>,
    pub audit_state: Arc<Mutex<AuditState>>,
    pub sweep: Arc<Mutex<Sweep>>,
    pub wrapping: Arc<AtomicBool>,
    /// unitTidy's one trip per block (`far.tidyTrip`)
    pub tidy_trips: Arc<Mutex<HashSet<C3>>>,
}

impl<L: PitCrew + 'static> Clone for PitJob<L> {
    fn clone(&self) -> Self {
        PitJob {
            plan: self.plan.clone(),
            st: self.st.clone(),
            ledger: self.ledger.clone(),
            audit_state: self.audit_state.clone(),
            sweep: self.sweep.clone(),
            wrapping: self.wrapping.clone(),
            tidy_trips: self.tidy_trips.clone(),
        }
    }
}

/// createPitJob's options.
#[derive(Clone, Copy, Debug)]
pub struct PitOpts {
    pub lanes: usize,
    pub method: Method,
    pub tile: i32,
    pub road: bool,
    pub plants: bool,
}

/// pit.js `createPitJob(box, ledgerOpts, opts)`: the plan and the job; `ledger(plan)` makes the crew ledger with the plan's regions added.
pub fn create_pit_job<L: PitCrew + 'static>(
    b: &PitBox,
    o: &PitOpts,
    ledger: impl FnOnce(&Plan) -> L,
) -> Result<PitJob<L>, String> {
    let plan = plan_pit(
        b,
        o.method.as_str(),
        &PlanOpts {
            lanes: o.lanes,
            tile: f64::from(o.tile),
            road: o.road,
            ..PlanOpts::default()
        },
    )?;
    let wrapping = Arc::new(AtomicBool::new(false));
    let l = ledger(&plan);
    let sweep = Sweep {
        todo: plan.regions.iter().map(|r| r.id.clone()).collect(),
        ..Sweep::default()
    };
    Ok(PitJob {
        plan: Arc::new(plan),
        st: Arc::new(Mutex::new(PitState {
            clear_plants: o.plants,
            ..PitState::default()
        })),
        ledger: Arc::new(Mutex::new(Wrapped {
            inner: l,
            wrapping: wrapping.clone(),
        })),
        audit_state: Arc::new(Mutex::new(AuditState::default())),
        sweep: Arc::new(Mutex::new(sweep)),
        wrapping,
        tidy_trips: Arc::new(Mutex::new(HashSet::new())),
    })
}

impl<L: PitCrew + 'static> PitJob<L> {
    /// `wrapUp()`: nothing is claimed any more, the job's end runs as for a finished pit.
    pub fn wrap_up(&self) {
        self.wrapping.store(true, Ordering::SeqCst);
        lk(&self.st).wrapping = true;
    }
    fn wrapping(&self) -> bool {
        self.wrapping.load(Ordering::SeqCst)
    }
    fn region(&self, id: &str) -> Option<&super::pit::Region> {
        self.plan.regions.iter().find(|r| r.id == id)
    }

    /// pit.js `checkLayer(plan, ledger, byId, state, env, ck, now)`.
    pub async fn check_layer_at(
        &self,
        env: &mut dyn PitEnv,
        region_id: &str,
        layer: i64,
        now: f64,
    ) -> Json {
        let Some(region) = self.region(region_id).cloned() else {
            return j::o(vec![("region", j::s(region_id)), ("reopened", j::i(0))]);
        };
        let m = &region.meta;
        // B2 (unit b2pittwo): an expert unit is a band of `band` layers: its top (the note said y 42 for w4's band at y -9 / -10)
        let y = if m.method == Method::Expert {
            i64::from(m.top) - i64::from(m.band) * layer
        } else {
            i64::from(m.top) - layer
        };
        let mut res = super::pit_env::Obj::new(vec![
            ("region", j::s(region_id)),
            ("layer", j::i(layer)),
            ("y", j::i(y)),
            ("checked", j::i(0)),
            ("reopened", j::i(0)),
            ("leftover", j::i(0)),
            ("unknown", j::i(0)),
        ]);
        let (cx, cz) = ((m.r.x0 + m.r.x1) >> 1, (m.r.z0 + m.r.z1) >> 1);
        if env.kind(cx, y as i32, cz) == K::Unknown && env.has_travel() {
            let t = env
                .travel(
                    j::o(vec![("x", j::i(cx.into())), ("z", j::i(cz.into()))]),
                    j::o(vec![("near", j::i(20))]),
                )
                .await;
            res.set(
                "travelled",
                if ok_of(&t) {
                    t.get("legs").clone()
                } else {
                    t.get("reason").clone()
                },
            );
        }
        let rows = lock(&self.ledger).region(region_id).map_or(1, |r| r.0);
        let mut first: Option<Json> = None;
        for i in 0..rows {
            let u = layer * rows + i;
            let s = lock(&self.ledger).state(region_id, u);
            if s != DONE && s != STUCK {
                continue;
            }
            res.add("checked", 1.0);
            let (wrong, unknown) = {
                let st = lk(&self.st);
                cell_state(&self.plan, &st, &region, u, super::pit_env::wv(env))
            };
            res.add("unknown", unknown as f64);
            // B2 (unit b2pittwo): a finished unit's cells left on purpose (floaters, supports) count here too: the floor under them is
            // still there now, never again once the next layer is dug
            let hang = if s == DONE {
                self.hanging(env, &region, u)
            } else {
                Vec::new()
            };
            if wrong.is_empty() && hang.is_empty() {
                continue;
            }
            let key = format!("{region_id}:{u}");
            let n = lock(&self.audit_state)
                .layer
                .get(&key)
                .copied()
                .unwrap_or(0);
            // B2 (unit b2pittwo): out of rounds (or only cells left on purpose), a finished unit gets the leftover pass once, from any
            // stance the pass finds (the tree pass's columns), before its cells are given up: the given-up units were the dirty layers of
            // T26 mine_b w4 / w5 (2026-12-07: y -10 of w4's layer 51, y 39 and 35 of w5's layers 12 and 14)
            if s == DONE && (wrong.is_empty() || n >= layer_rounds(s)) {
                let cleared = self.leftover_once(env, &region, u, &wrong, "left").await;
                res.add("cleared", cleared);
                let still = {
                    let st = lk(&self.st);
                    cell_state(&self.plan, &st, &region, u, super::pit_env::wv(env)).0
                };
                if still.is_empty() {
                    continue;
                }
            }
            if wrong.is_empty() {
                continue;
            }
            // B2 (unit b2pit): a parked (STUCK) unit goes back once here; after that it waits for the repair pass, which requeues it when
            // the rest of the range is done (its neighbours open, a way in from beside): three rounds of the same failure in front of the
            // next layer held a box with a pond 80 minutes on its first five layers (T26 mine_b w5, 2026-12-07)
            if n >= layer_rounds(s) {
                res.add("leftover", 1.0);
                if first.is_none() {
                    first = Some(j::o(vec![
                        ("unit", j::i(u)),
                        ("cells", cells_json(&wrong)),
                        ("leftover", j::b(true)),
                    ]));
                }
                continue;
            }
            let hold = if s == STUCK {
                LAYER_HOLD_MS * f64::from(n + 1)
            } else {
                0.0
            };
            if lock(&self.ledger).requeue_unit(region_id, u, now, hold) {
                lock(&self.audit_state).layer.insert(key, n + 1);
                res.add("reopened", 1.0);
                if first.is_none() {
                    first = Some(j::o(vec![
                        ("unit", j::i(u)),
                        ("cells", cells_json(&wrong)),
                        ("round", j::i((n + 1).into())),
                    ]));
                }
            }
        }
        if let Some(f) = first {
            res.set("first", f);
        }
        res.json()
    }

    /// pit_sweep.js `sweep(env, now)`: the nearest chunk nobody is looking at, read from the top layer down; units with a block go back.
    pub async fn sweep_at(&self, env: &mut dyn PitEnv, now: f64) -> Json {
        let from = env.here();
        let region = {
            let s = lock(&self.sweep);
            let mut c: Vec<&super::pit::Region> = s
                .todo
                .iter()
                .filter(|id| !s.busy.contains(*id))
                .filter_map(|id| self.region(id))
                .collect();
            let d = |r: &super::pit::Region| {
                hypot([
                    r.anchor[0] - f64::from(from[0]),
                    r.anchor[1] - f64::from(from[2]),
                ])
            };
            c.sort_by(|a, b| super::pit::js_cmp(d(a) - d(b)));
            c.first().map(|r| (*r).clone())
        };
        let Some(region) = region else {
            let busy = !lock(&self.sweep).busy.is_empty();
            return j::o(vec![
                ("region", Json::Null),
                ("busy", j::b(busy)),
                ("checked", j::i(0)),
                ("reopened", j::i(0)),
                ("gaveUp", j::i(0)),
                ("unknown", j::i(0)),
            ]);
        };
        {
            let mut s = lock(&self.sweep);
            s.todo.retain(|id| *id != region.id);
            s.busy.insert(region.id.clone());
        }
        let res = self.look(env, &region, now).await;
        let n = {
            let mut s = lock(&self.sweep);
            s.busy.remove(&region.id);
            let n = match s.seen.iter_mut().find(|e| e.0 == region.id) {
                Some(e) => {
                    e.1 += 1;
                    e.1
                }
                None => {
                    s.seen.push((region.id.clone(), 1));
                    1
                }
            };
            if (res.num("reopened") > 0.0 || res.num("unknown") > 0.0) && n < SWEEP_ROUNDS {
                s.todo.push(region.id.clone());
            }
            n
        };
        let mut r = res;
        r.set("busy", j::b(!lock(&self.sweep).busy.is_empty()));
        r.set("round", j::i(n.into()));
        r.json()
    }

    async fn look(
        &self,
        env: &mut dyn PitEnv,
        region: &super::pit::Region,
        now: f64,
    ) -> super::pit_env::Obj {
        let mut res = super::pit_env::Obj::new(vec![
            ("region", j::s(&region.id)),
            ("checked", j::i(0)),
            ("reopened", j::i(0)),
            ("gaveUp", j::i(0)),
            ("unknown", j::i(0)),
        ]);
        let Some((_, n, done_n)) = lock(&self.ledger).region(&region.id) else {
            return res;
        };
        if done_n == 0 {
            return res;
        }
        let m = &region.meta;
        let (cx, cz) = ((m.r.x0 + m.r.x1) >> 1, (m.r.z0 + m.r.z1) >> 1);
        let loaded = |env: &dyn PitEnv| {
            env.kind(cx, m.top, cz) != K::Unknown && env.kind(cx, m.bottom, cz) != K::Unknown
        };
        if !loaded(env) && env.has_travel() {
            let t = env
                .travel(
                    j::o(vec![("x", j::i(cx.into())), ("z", j::i(cz.into()))]),
                    j::o(vec![("near", j::i(20))]),
                )
                .await;
            res.set(
                "travelled",
                if ok_of(&t) {
                    t.get("legs").clone()
                } else {
                    t.get("reason").clone()
                },
            );
        }
        let mut first: Option<Json> = None;
        for u in 0..n {
            if lock(&self.ledger).state(&region.id, u) != DONE {
                continue;
            }
            res.add("checked", 1.0);
            let (wrong, unknown) = {
                let st = lk(&self.st);
                cell_state(&self.plan, &st, region, u, super::pit_env::wv(env))
            };
            res.add("unknown", unknown as f64);
            // B2 (unit b2pittwo): the cells left on purpose, and a unit about to be given up, get the leftover pass once more at the end
            let key = format!("{}:{u}", region.id);
            let c = lock(&self.audit_state)
                .counts
                .get(&key)
                .copied()
                .unwrap_or(0);
            if wrong.is_empty() || c == SWEEP_REOPEN_MAX {
                let hang = self.hanging(env, region, u);
                if !hang.is_empty() || !wrong.is_empty() {
                    let cleared = self.leftover_once(env, region, u, &wrong, "end").await;
                    res.add("cleared", cleared);
                }
                if !wrong.is_empty() {
                    let still = {
                        let st = lk(&self.st);
                        cell_state(&self.plan, &st, region, u, super::pit_env::wv(env)).0
                    };
                    if still.is_empty() {
                        continue;
                    }
                }
            }
            if wrong.is_empty() {
                continue;
            }
            if c >= SWEEP_REOPEN_MAX {
                if c == SWEEP_REOPEN_MAX {
                    lock(&self.audit_state).counts.insert(key, c + 1);
                    res.add("gaveUp", 1.0);
                    if first.is_none() {
                        first = Some(j::o(vec![
                            ("unit", j::i(u)),
                            ("cells", cells_json(&wrong)),
                            ("gaveUp", j::b(true)),
                        ]));
                    }
                }
                continue;
            }
            if lock(&self.ledger).reopen(&region.id, u, now) {
                lock(&self.audit_state).counts.insert(key, c + 1);
                res.add("reopened", 1.0);
                if first.is_none() {
                    first = Some(j::o(vec![("unit", j::i(u)), ("cells", cells_json(&wrong))]));
                }
            }
        }
        if let Some(f) = first {
            res.set("first", f);
        }
        res
    }

    /// B2 (unit b2pittwo): the cells of a unit left on purpose (`accepted`) that the grader still counts.
    fn hanging(&self, env: &dyn PitEnv, region: &super::pit::Region, u: i64) -> Vec<C3> {
        let left = unit_left(&self.plan, region, u, super::pit_env::wv(env));
        let st = lk(&self.st);
        left.into_iter()
            .filter(|c| st.accepted.contains(c))
            .collect()
    }

    /// B2 (unit b2pittwo): the leftover pass of a unit, once per unit and `tag` (the layer gate's, the end's): the cells the checks see and
    /// the ones left on purpose, mined from wherever [`leftover_at`] finds a stance; mined cells leave `accepted`. The count mined.
    async fn leftover_once(
        &self,
        env: &mut dyn PitEnv,
        region: &super::pit::Region,
        u: i64,
        wrong: &[C3],
        tag: &str,
    ) -> f64 {
        let key = format!("{}:{u}:{tag}", region.id);
        {
            let mut a = lock(&self.audit_state);
            if a.layer.contains_key(&key) {
                return 0.0;
            }
            a.layer.insert(key, 1);
        }
        let cells = {
            let w = super::pit_env::wv(env);
            let left = unit_left(&self.plan, region, u, w);
            leftover_targets(&lk(&self.st), wrong, &left, w)
        };
        if cells.is_empty() {
            return 0.0;
        }
        let r = leftover_at(env, &self.plan.box_, &cells, false).await;
        let mut st = lk(&self.st);
        for c in &cells {
            if !cell_left(super::pit_env::wv(env), *c) {
                st.accepted.remove(c);
            }
        }
        r.get("mined").num().unwrap_or(0.0)
    }

    /// The end of a finished (or wrapped) pit (createPitJob's `cleanup`).
    pub async fn end(&self, env: &mut BotEnv) -> Option<Json> {
        let b = self.plan.box_;
        let movement: Vec<&str> = KINDS.iter().copied().filter(|k| !holds_back(k)).collect();
        if self.wrapping() {
            let wrap = clean_temps(
                env,
                &CleanOpts {
                    box_: Some(b),
                    reach: true,
                    max: 120,
                    max_ms: 240000.0,
                    kinds: movement.clone(),
                },
            )
            .await;
            let terrain = to_terrain(env, &b, 120000.0).await;
            let mut st = lk(&self.st);
            st.end_report = j::merge(
                st.end_report.clone(),
                j::o(vec![("wrap", wrap.clone()), ("terrain", terrain)]),
            );
            return Some(wrap);
        }
        if !lock(&self.ledger).finished() {
            return None;
        }
        let trees = clean_trees(&self.plan, env).await;
        let t = clean_temps(
            env,
            &CleanOpts {
                box_: Some(b),
                reach: true,
                max: 60,
                max_ms: 300000.0,
                kinds: movement,
            },
        )
        .await;
        let hanging = clean_hanging(&self.plan, &self.st, env).await;
        clean_lake_blocks(&self.plan, &self.st, env).await;
        let seals = clean_temps(
            env,
            &CleanOpts {
                box_: Some(b),
                reach: true,
                max: 400,
                max_ms: 900000.0,
                kinds: vec!["seal", "rescue", "lake"],
            },
        )
        .await;
        // B2 (unit b2mineb): a seal broken above can still let water in a few seconds later (sweep b2mineb-2: q6's ring seal 16,6,0 let
        // water down the box wall from y 6 to -9 after the box scan). The cells broken that hold fluid now are filled again, then the flow drains.
        let resealed = reseal(&self.plan, &self.st, env, &seals).await;
        let left0 = box_left(&self.plan, super::pit_env::wv(env), 256);
        let movement2: Vec<&str> = KINDS.iter().copied().filter(|k| !holds_back(k)).collect();
        let (leftover, after) = if left0.is_empty() {
            (Json::Null, Json::Null)
        } else {
            let l = leftover_at(env, &b, &left0, true).await;
            // B2 (unit b2mineb): the leftover pass pillars and bridges with movement blocks; they go before the box is graded
            let a = clean_temps(
                env,
                &CleanOpts {
                    box_: Some(b),
                    reach: true,
                    max: 60,
                    max_ms: 300000.0,
                    kinds: movement2,
                },
            )
            .await;
            (l, a)
        };
        let box_n = box_left(&self.plan, super::pit_env::wv(env), 256).len();
        let terrain = to_terrain(env, &b, 120000.0).await;
        let mut st = lk(&self.st);
        st.end_report = j::o(vec![
            ("trees", trees),
            ("temps", t.clone()),
            ("hanging", hanging),
            ("seals", seals),
            ("resealed", resealed),
            ("leftover", leftover),
            ("afterLeftover", after),
            ("boxLeft", j::i(box_n as i64)),
            ("terrain", terrain),
        ]);
        if pit_trace() {
            eprintln!(
                "[pit-trace] t={:.0} end report {}",
                env.now(),
                st.end_report
            );
        }
        Some(t)
    }

    /// pit.js `unitTidy(env)`: the bot's own movement blocks within reach go after each unit; standing on one, it steps off first; one left
    /// out of reach (within 24 blocks) is walked to once.
    pub async fn unit_tidy(&self, env: &mut BotEnv) {
        if env.work.ws.is_none() || env.unit.is_set() {
            return;
        }
        let mut td = crate::nav::go::tidy(env, 4.2).await;
        let h = env.feet();
        if td
            .left
            .iter()
            .any(|r| r.cell[0] == h[0] && r.cell[2] == h[2] && r.cell[1] == h[1] - 1)
        {
            let dim = env.dimension();
            'dirs: for (dx, dz) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                for dy in [0, 1, -1] {
                    let c = [h[0] + dx, h[1] + dy, h[2] + dz];
                    let stand = {
                        let bb = env.io.bot();
                        let mut w = crate::skills::world::Wv::of(&bb, &env.rules);
                        crate::nav::plan::node_kind_of(&mut w, c[0], c[1], c[2], false)
                            == Some(aipcore::nav::NK::Stand)
                    };
                    let reg = env
                        .work
                        .ws
                        .as_ref()
                        .is_some_and(|ws| read(&ws.temps).has(&dim, (c[0], c[1] - 1, c[2])));
                    if !stand || reg {
                        continue;
                    }
                    let m = env
                        .exec_o("move_to", j::cell(c), false, Some(120), None)
                        .await;
                    if m.ok {
                        td = crate::nav::go::tidy(env, 4.2).await;
                        break 'dirs;
                    }
                }
            }
        }
        if env.unit.is_set() {
            return;
        }
        let h2 = env.feet();
        let dim = env.dimension();
        let d2 = |c: C3| hypot([f64::from(c[0] - h2[0]), f64::from(c[2] - h2[2])]);
        let trips = lock(&self.tidy_trips).clone();
        let mut far: Vec<C3> = td
            .left
            .iter()
            .map(|r| r.cell)
            .filter(|&c| {
                !(c[0] == h2[0] && c[2] == h2[2] && c[1] == h2[1] - 1)
                    && !trips.contains(&c)
                    && env
                        .work
                        .ws
                        .as_ref()
                        .is_some_and(|ws| read(&ws.temps).has(&dim, (c[0], c[1], c[2])))
                    && d2(c) <= 24.0
                    && (c[1] - h2[1]).abs() <= 40
            })
            .collect();
        far.sort_by(|a, b| super::pit::js_cmp(d2(*a) - d2(*b)));
        if let Some(c) = far.first().copied() {
            lock(&self.tidy_trips).insert(c);
            let o = j::o(vec![
                ("near", j::i(2)),
                ("nearY", j::i(2)),
                ("why", j::s("pit: to its own temporary block")),
                ("deadline", j::n(env.now() + 30000.0)),
            ]);
            let g = PitEnv::nav(env, j::cell(c), o).await;
            if ok_of(&g) {
                let _ = crate::nav::go::tidy(env, 4.2).await;
            }
        }
    }
}

/// PIT_TRACE=1 (diagnostics, unit b2mbwater): the end's passes print each block they break with the kinds of its six neighbours to stderr
/// (where water came back into a finished box). Off by default; nothing is decided from it.
fn pit_trace() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("PIT_TRACE").is_ok_and(|v| v == "1"))
}

fn trace_break(env: &dyn PitEnv, what: &str, c: C3) {
    if !pit_trace() {
        return;
    }
    let nb: Vec<String> = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ]
    .iter()
    .map(|d: &[i32; 3]| super::pit_env::kind_name(env.kind(c[0] + d[0], c[1] + d[1], c[2] + d[2])))
    .collect();
    eprintln!(
        "[pit-trace] t={:.0} {what} {},{},{} nb {}",
        env.now(),
        c[0],
        c[1],
        c[2],
        nb.join(",")
    );
}

fn hnb(env: &BotEnv, c: C3) -> bool {
    holds_nothing_back(
        &|x, y, z| super::pit_env::kind_name(env.kind([x, y, z])),
        (c[0], c[1], c[2]),
    )
}

/// temps.js `cleanTemps`'s options.
pub struct CleanOpts {
    pub box_: Option<PitBox>,
    pub reach: bool,
    pub max: u32,
    pub max_ms: f64,
    pub kinds: Vec<&'static str>,
}

/// temps.js `cleanTemps(env, o)`: break the registered blocks that are safe to break (the pit's end: o.reach, with a NAV trip and the cluster
/// within reach). {broken, forgotten, kept, tried, ...}.
pub async fn clean_temps(env: &mut BotEnv, o: &CleanOpts) -> Json {
    let mut out = super::pit_env::Obj::new(vec![
        ("broken", j::i(0)),
        ("forgotten", j::i(0)),
        ("kept", j::i(0)),
        ("tried", j::i(0)),
    ]);
    let Some(ws) = env.work.ws.clone() else {
        return out.json();
    };
    let dim = env.dimension();
    let me = env.me.clone();
    let t0 = env.now();
    let f0 = env.feet();
    let in_box = |c: C3, kind: &str, by: Option<&str>| {
        let own = o.reach && by == Some(me.as_str()) && clean_near(kind);
        match o.box_ {
            None => true,
            Some(b) => {
                (c[0] >= b.x0 - 2
                    && c[0] <= b.x1 + 2
                    && c[2] >= b.z0 - 2
                    && c[2] <= b.z1 + 2
                    && c[1] <= b.top + 3
                    && c[1] >= b.bottom - 3)
                    || own
            }
        }
    };
    let mut todo: Vec<(C3, String, Option<String>, f64)> = read(&ws.temps)
        .list(|r| {
            *r.dim == *dim
                && o.kinds.contains(&&*r.kind)
                && in_box([r.x, r.y, r.z], &r.kind, r.by.as_deref())
                && (o.box_.is_some()
                    || hypot([f64::from(f0[0] - r.x), f64::from(f0[2] - r.z)]) <= 12.0)
        })
        .into_iter()
        .map(|r| {
            (
                [r.x, r.y, r.z],
                r.kind.to_string(),
                r.item.as_deref().map(str::to_string),
                r.at,
            )
        })
        .collect();
    let d0 = |c: C3| hypot([f64::from(c[0] - f0[0]), f64::from(c[2] - f0[2])]);
    todo.sort_by(|a, b| super::pit::js_cmp(d0(a.0) - d0(b.0)));
    let mut retried: Vec<(C3, u32)> = Vec::new();
    // B2 (unit b2mineb, diagnostics): the seals and fills broken here (where water came back into a finished box)
    let mut held_broken: Vec<Json> = Vec::new();
    let mut i = 0usize;
    let solid = |env: &BotEnv, c: C3| env.kind(c) == K::Solid;
    while i < todo.len() {
        let (c, kind, item, at) = todo[i].clone();
        i += 1;
        if out.num("tried") >= f64::from(o.max) || env.now() - t0 > o.max_ms || env.cancel.is_set()
        {
            break;
        }
        if !read(&ws.temps).has(&dim, (c[0], c[1], c[2])) {
            continue;
        }
        let k = env.kind(c);
        if k == K::Unknown {
            continue;
        }
        if k != K::Solid {
            let late = { read(&ws.temps).now() - at >= crate::work::temps::LATE_MS };
            if late {
                write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
                out.add("forgotten", 1.0);
            }
            continue;
        }
        if !holds_back(&kind) {
            let t = read(&ws.temps);
            let may = t
                .get(&dim, (c[0], c[1], c[2]))
                .is_some_and(|r| t.may_clean(&me, r));
            if !may {
                continue;
            }
        }
        if let Some(it) = &item {
            let nm = env.name(c).unwrap_or_default();
            if !nm.ends_with(it.strip_prefix("minecraft:").unwrap_or(it)) {
                write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
                out.add("forgotten", 1.0);
                continue;
            }
        }
        let f = env.feet();
        if f[0] == c[0] && f[2] == c[2] && f[1] == c[1] + 1 {
            continue;
        }
        if holds_back(&kind) && !hnb(env, c) {
            out.add("kept", 1.0);
            continue;
        }
        if !write(&ws.temps).claim(&dim, (c[0], c[1], c[2]), &me, 30000.0) {
            continue;
        }
        out.add("tried", 1.0);
        let args = |blind: bool| {
            let mut v = vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
            ];
            if blind {
                v.push(("blind", j::b(true)));
            }
            j::o(v)
        };
        let mut m = PitEnv::exec(env, "mine", args(false), ExecOpt::default()).await;
        if !ok_of(&m)
            && o.reach
            && solid(env, c)
            && !matches!(
                reason_of(&m),
                Some("died" | "disconnected" | "cancelled" | "protected")
            )
            && env.now() - t0 < o.max_ms - 15000.0
        {
            out.add("navTried", 1.0);
            let dl = env.now() + 120000f64.min(o.max_ms - (env.now() - t0) - 10000.0);
            let g = PitEnv::nav(
                env,
                j::cell(c),
                j::o(vec![
                    ("near", j::i(2)),
                    ("nearY", j::i(2)),
                    ("why", j::s("end: within reach of a temporary block")),
                    ("deadline", j::n(dl)),
                ]),
            )
            .await;
            if matches!(reason_of(&g), Some("died" | "disconnected" | "cancelled")) {
                m = g;
            } else if solid(env, c) {
                let h = env.feet();
                let d = hypot([
                    f64::from(h[0]) + 0.5 - (f64::from(c[0]) + 0.5),
                    f64::from(h[1]) + 1.62 - (f64::from(c[1]) + 0.5),
                    f64::from(h[2]) + 0.5 - (f64::from(c[2]) + 0.5),
                ]);
                if !(h[0] == c[0] && h[2] == c[2] && h[1] == c[1] + 1) {
                    m = PitEnv::exec(env, "mine", args(d <= 4.5), ExecOpt::default()).await;
                }
            }
            if ok_of(&m) || !solid(env, c) {
                out.add("navBroken", 1.0);
            }
            if !matches!(reason_of(&m), Some("died" | "disconnected" | "cancelled")) {
                let h = env.feet();
                let eye = [
                    f64::from(h[0]) + 0.5,
                    f64::from(h[1]) + 1.62,
                    f64::from(h[2]) + 0.5,
                ];
                let mut near: Vec<(C3, String)> = todo
                    .iter()
                    .filter(|q| q.0 != c)
                    .filter(|q| {
                        let qc = q.0;
                        solid(env, qc)
                            && hypot([
                                f64::from(qc[0]) + 0.5 - eye[0],
                                f64::from(qc[1]) + 0.5 - eye[1],
                                f64::from(qc[2]) + 0.5 - eye[2],
                            ]) <= 4.4
                            && !(qc[0] == h[0] && qc[2] == h[2] && qc[1] == h[1] - 1)
                            && (!holds_back(&q.1) || hnb(env, qc))
                            && (holds_back(&q.1) || {
                                let t = read(&ws.temps);
                                t.get(&dim, (qc[0], qc[1], qc[2]))
                                    .is_some_and(|r| t.may_clean(&me, r))
                            })
                    })
                    .map(|q| (q.0, q.1.clone()))
                    .collect();
                near.sort_by(|a, b| b.0[1].cmp(&a.0[1]));
                for (q, qk) in near {
                    if env.now() - t0 > o.max_ms {
                        break;
                    }
                    let a = j::o(vec![
                        ("x", j::i(q[0].into())),
                        ("y", j::i(q[1].into())),
                        ("z", j::i(q[2].into())),
                        ("collect", j::b(false)),
                        ("blind", j::b(true)),
                    ]);
                    let mm = PitEnv::exec(env, "mine", a, ExecOpt::default()).await;
                    if matches!(reason_of(&mm), Some("died" | "disconnected" | "cancelled")) {
                        break;
                    }
                    if !solid(env, q) {
                        trace_break(env, &format!("end cluster {qk}"), q);
                        write(&ws.temps).remove(&dim, (q[0], q[1], q[2]));
                        out.add("broken", 1.0);
                        out.add("cluster", 1.0);
                        if holds_back(&qk) {
                            held_broken.push(j::arr3(q));
                        }
                    }
                }
            }
        }
        if ok_of(&m) || !solid(env, c) {
            trace_break(env, &format!("end temp {kind}"), c);
            write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
            out.add("broken", 1.0);
            if holds_back(&kind) {
                held_broken.push(j::arr3(c));
            }
            continue;
        }
        let rn = retried.iter().find(|e| e.0 == c).map_or(0, |e| e.1);
        if reason_of(&m) == Some("cancelled") && !env.cancel.is_set() && rn < 3 {
            match retried.iter_mut().find(|e| e.0 == c) {
                Some(e) => e.1 += 1,
                None => retried.push((c, 1)),
            }
            out.add("retried", 1.0);
            out.add("tried", -1.0);
            env.sleep_ms(1500.0).await;
            i -= 1;
            continue;
        }
        if let Some(r) = reason_of(&m).filter(|r| !r.is_empty()) {
            let mut fails = match out.get("fails") {
                Some(Json::Obj(v)) => super::pit_env::Obj(v.clone()),
                _ => super::pit_env::Obj::default(),
            };
            fails.add(r, 1.0);
            out.set("fails", fails.json());
            if !out.has("firstFail") {
                let d = m.get("detail");
                let ds = if d.absent() || d.is_null() {
                    "{}".to_string()
                } else {
                    d.to_string()
                };
                out.set(
                    "firstFail",
                    j::o(vec![
                        ("cell", j::arr3(c)),
                        ("reason", j::s(r)),
                        ("at", j::arr3(f)),
                        ("detail", j::s(&super::pit_env::cut(&ds, 240))),
                    ]),
                );
            }
        }
        if matches!(reason_of(&m), Some("died" | "disconnected" | "cancelled")) {
            break;
        }
        if reason_of(&m) == Some("protected") {
            write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
        }
    }
    if !held_broken.is_empty() {
        out.set("heldBroken", Json::Arr(held_broken));
    }
    out.json()
}

/// temps.js `toTerrain(env, {box, rubble, maxMs})`: the water blocks still registered become terrain; the operator's temporary block is
/// replaced by rubble first. {converted, replaced, left, fails}.
pub async fn to_terrain(env: &mut BotEnv, b: &PitBox, max_ms: f64) -> Json {
    let mut out = super::pit_env::Obj::new(vec![
        ("converted", j::i(0)),
        ("replaced", j::i(0)),
        ("left", j::i(0)),
        ("fails", j::o(vec![])),
    ]);
    let Some(ws) = env.work.ws.clone() else {
        return out.json();
    };
    let dim = env.dimension();
    let t0 = env.now();
    let only: Vec<String> = env.pack.temp_blocks.only();
    let bare = |n: &str| n.strip_prefix("minecraft:").unwrap_or(n).to_string();
    let list: Vec<(C3, Option<String>)> = read(&ws.temps)
        .list(|r| {
            *r.dim == *dim
                && holds_back(&r.kind)
                && r.x >= b.x0 - 2
                && r.x <= b.x1 + 2
                && r.z >= b.z0 - 2
                && r.z <= b.z1 + 2
                && r.y <= b.top + 3
                && r.y >= b.bottom - 3
        })
        .into_iter()
        .map(|r| ([r.x, r.y, r.z], r.item.as_deref().map(str::to_string)))
        .collect();
    let fail = |out: &mut super::pit_env::Obj, why: &str| {
        let mut f = match out.get("fails") {
            Some(Json::Obj(v)) => super::pit_env::Obj(v.clone()),
            _ => super::pit_env::Obj::default(),
        };
        f.add(why, 1.0);
        out.set("fails", f.json());
        out.add("left", 1.0);
    };
    for (c, item) in list {
        let name = bare(&env.name(c).unwrap_or_default());
        let kind = env.kind(c);
        if kind == K::Unknown {
            fail(&mut out, "not loaded");
            continue;
        }
        if kind != K::Solid {
            write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
            continue;
        }
        let ib = item.as_deref().map(bare).unwrap_or_default();
        if !only.contains(&name) && !only.contains(&ib) {
            let mut t = write(&ws.temps);
            t.remove(&dim, (c[0], c[1], c[2]));
            t.converted += 1.0;
            out.add("converted", 1.0);
            continue;
        }
        if env.now() - t0 > max_ms {
            fail(&mut out, "time");
            continue;
        }
        let Some(rub) = SEAL_ITEMS
            .iter()
            .find(|n| !only.iter().any(|o| o == *n) && env.have_n(n) > 0.0)
        else {
            fail(&mut out, "no rubble");
            continue;
        };
        let h = env.feet();
        if hypot([
            f64::from(h[0]) + 0.5 - (f64::from(c[0]) + 0.5),
            f64::from(h[1]) + 1.62 - (f64::from(c[1]) + 0.5),
            f64::from(h[2]) + 0.5 - (f64::from(c[2]) + 0.5),
        ]) > 4.4
        {
            let dl = env.now() + 60000f64.min(max_ms);
            let _ = PitEnv::nav(
                env,
                j::cell(c),
                j::o(vec![
                    ("near", j::i(2)),
                    ("nearY", j::i(2)),
                    ("why", j::s("end: a water block to terrain")),
                    ("deadline", j::n(dl)),
                ]),
            )
            .await;
        }
        let a = j::o(vec![
            ("x", j::i(c[0].into())),
            ("y", j::i(c[1].into())),
            ("z", j::i(c[2].into())),
            ("collect", j::b(false)),
            ("blind", j::b(true)),
        ]);
        let m = PitEnv::exec(env, "mine", a, ExecOpt::default()).await;
        if !ok_of(&m) && env.kind(c) == K::Solid {
            fail(
                &mut out,
                &format!("mine: {}", super::pit_trees::reason_text(&m)),
            );
            continue;
        }
        let a = j::o(vec![
            ("x", j::i(c[0].into())),
            ("y", j::i(c[1].into())),
            ("z", j::i(c[2].into())),
            ("item", j::s(rub)),
            ("fluid", j::b(true)),
            ("blind", j::b(true)),
        ]);
        let p = PitEnv::exec(env, "place", a, ExecOpt::default()).await;
        if !ok_of(&p) && env.kind(c) != K::Solid {
            write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
            fail(
                &mut out,
                &format!("place: {}", super::pit_trees::reason_text(&p)),
            );
            continue;
        }
        let mut t = write(&ws.temps);
        t.remove(&dim, (c[0], c[1], c[2]));
        t.converted += 1.0;
        out.add("replaced", 1.0);
        out.add("converted", 1.0);
    }
    out.json()
}

/// pit.js `cleanTrees(plan, env)`: what hangs in the box when everything else is dug, region by region, nearest first, five minutes at most.
pub async fn clean_trees(plan: &Plan, env: &mut dyn PitEnv) -> Json {
    if env.flag("PIT_TREES").as_deref() == Some("0") {
        return Json::Null;
    }
    let t0 = env.now();
    let mut sum = super::pit_env::Obj::new(vec![
        ("regions", j::i(0)),
        ("mined", j::i(0)),
        ("risen", j::i(0)),
        ("left", j::i(0)),
        ("failed", j::i(0)),
    ]);
    let here = env.here();
    let mut regions: Vec<&super::pit::Region> = plan.regions.iter().collect();
    let d = |r: &super::pit::Region| {
        hypot([
            r.anchor[0] - f64::from(here[0]),
            r.anchor[1] - f64::from(here[2]),
        ])
    };
    regions.sort_by(|a, b| super::pit::js_cmp(d(a) - d(b)));
    for region in regions {
        if env.now() - t0 > 300000.0 || env.cancelled() {
            return sum.json();
        }
        let m = &region.meta;
        let b = PitBox {
            x0: m.r.x0,
            x1: m.r.x1,
            z0: m.r.z0,
            z1: m.r.z1,
            top: m.top,
            bottom: m.bottom,
        };
        if scan(super::pit_env::wv(env), &b, None).is_empty() {
            continue;
        }
        let o = TreeOpts {
            max_ms: 30000f64.max(300000.0 - (env.now() - t0)),
            ..TreeOpts::default()
        };
        let tr = clear_trees(env, &b, &mut Trees(b), &o).await;
        sum.add("regions", 1.0);
        sum.add("mined", tr.get("mined").num().unwrap_or(0.0));
        sum.add("risen", tr.get("risen").num().unwrap_or(0.0));
        sum.add("left", tr.get("left").num().unwrap_or(0.0));
        sum.add("failed", tr.get("failed").items().len() as f64);
    }
    sum.json()
}

/// cleanHanging's targets: the registered seal / movement blocks and the lake's own blocks in the box that hold nothing back, with the
/// ground under each (`find(w, skip)`), and gone = no longer solid.
struct Hanging<'a> {
    b: PitBox,
    st: &'a Shared,
    dim: String,
}
impl Hanging<'_> {
    fn cells(&self, env: &dyn PitEnv) -> Vec<(C3, bool)> {
        let b = self.b;
        let in_box = |c: C3| {
            c[0] >= b.x0
                && c[0] <= b.x1
                && c[2] >= b.z0
                && c[2] <= b.z1
                && c[1] <= b.top
                && c[1] >= b.bottom
        };
        let mut out: Vec<(C3, bool)> = Vec::new();
        if env.has_temps() {
            for (d, t) in env.temps_list() {
                if d == self.dim
                    && matches!(
                        t.kind.as_str(),
                        "seal" | "rescue" | "lake" | "pillar" | "bridge" | "scaffold" | "reflex"
                    )
                    && in_box(t.cell)
                    && !out.iter().any(|e| e.0 == t.cell)
                {
                    out.push((t.cell, true));
                }
            }
        }
        let lake = lk(self.st).lake_filled.clone();
        for c in lake {
            if in_box(c) {
                match out.iter_mut().find(|e| e.0 == c) {
                    Some(e) => e.1 = false,
                    None => out.push((c, false)),
                }
            }
        }
        out
    }
}
impl Look for Hanging<'_> {
    fn find(&mut self, env: &mut dyn PitEnv, skip: &HashSet<C3>) -> Vec<Tgt> {
        let all = self.cells(env);
        let mut out = Vec::new();
        for &(c, reg) in &all {
            let k = env.kind(c[0], c[1], c[2]);
            if k == K::Unknown {
                continue;
            }
            if k != K::Solid {
                if reg {
                    env.temps_remove(&self.dim, c);
                }
                lk(self.st).lake_delete(c);
                continue;
            }
            let kind_at = |x: i32, y: i32, z: i32| super::pit_env::kind_name(env.kind(x, y, z));
            if skip.contains(&c) || !holds_nothing_back(&kind_at, (c[0], c[1], c[2])) {
                continue;
            }
            let mut gy = c[1] - 1;
            while gy >= self.b.bottom - 2
                && (env.kind(c[0], gy, c[2]) == K::Air
                    || all.iter().any(|e| e.0 == [c[0], gy, c[2]]))
            {
                gy -= 1;
            }
            out.push(Tgt {
                c,
                gy: f64::from(gy),
            });
        }
        out
    }
    fn gone(&self, env: &dyn PitEnv, c: C3) -> bool {
        env.kind(c[0], c[1], c[2]) != K::Solid
    }
}

/// B2 (unit b2pittwo): the leftover pass's targets: the given cells while the grader still counts them (no fluid), with the ground under
/// each; never the block the bot stands on.
pub struct Leftover {
    pub cells: Vec<C3>,
}
impl Look for Leftover {
    fn find(&mut self, env: &mut dyn PitEnv, skip: &HashSet<C3>) -> Vec<Tgt> {
        let h = env.here();
        let mut out = Vec::new();
        for &c in &self.cells {
            let w = super::pit_env::wv(env);
            if skip.contains(&c)
                || !cell_left(w, c)
                || is_fluid(w, c[0], c[1], c[2])
                || c == [h[0], h[1] - 1, h[2]]
            {
                continue;
            }
            let mut gy = c[1] - 1;
            let ground = loop {
                if gy < c[1] - 64 {
                    break None;
                }
                match env.kind(c[0], gy, c[2]) {
                    K::Solid | K::Partial => break Some(gy),
                    K::Unknown => break None,
                    _ if self.cells.contains(&[c[0], gy, c[2]]) => break Some(gy),
                    _ => gy -= 1,
                }
            };
            out.push(Tgt {
                c,
                gy: ground.map_or(f64::NEG_INFINITY, f64::from),
            });
        }
        out
    }
    fn gone(&self, env: &dyn PitEnv, c: C3) -> bool {
        let w = super::pit_env::wv(env);
        !cell_left(w, c) || is_fluid(w, c[0], c[1], c[2])
    }
}

/// B2 (unit b2pittwo): mine `cells` with the tree pass's machinery (a cell low over its ground directly, else from a column beside it,
/// pillaring up), bounded by [`LEFTOVER_MS`] / [`LEFTOVER_CELLS`]: the tree pass's result.
///
/// `deep` (the job's end, B2 unit b2mbwater): a cell left high on the wall of the finished pit (mine_b q4: 76 blocks over the floor, s011:
/// 118) has no ground within 64 cells, so no column was ever tried ("no standing column"); the end pillars from the floor of the box
/// instead, with time for the climb and the way down.
///
/// With `deep` such a far cell with fluid beside or over it is a wall that holds water back (a seal or rescue block of the dig, or rock): the fluid
/// outside the box is filled first (the lake fill, as [`clean_hanging`] does), and a cell that still has fluid beside it stays. Mining it
/// let the water down the finished box (mine_b s015).
pub async fn leftover_at(env: &mut dyn PitEnv, b: &PitBox, cells: &[C3], deep: bool) -> Json {
    let mut cells = cells.to_vec();
    let mut held = 0usize;
    let mut filled = Json::Null;
    if deep {
        // only the cells the old rule could not reach (no ground within 64 cells): the rest keep the old pass
        let here = env.here();
        let far = |env: &dyn PitEnv, c: C3| {
            let t = Tgt {
                c,
                gy: f64::NEG_INFINITY,
            };
            pit_trees::columns_for(super::pit_env::wv(env), &t, here).is_empty()
        };
        let up5 = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]];
        let mut seeds: Vec<C3> = Vec::new();
        for c in &cells {
            if !far(env, *c) {
                continue;
            }
            for d in up5 {
                let q = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
                let outside = q[0] < b.x0 || q[0] > b.x1 || q[2] < b.z0 || q[2] > b.z1;
                if outside
                    && is_fluid(super::pit_env::wv(env), q[0], q[1], q[2])
                    && !seeds.contains(&q)
                {
                    seeds.push(q);
                }
            }
        }
        if !seeds.is_empty() {
            // exactly these ring cells (the component would grow into the box's own fluid: q6 filled 537 cells and ran out of time)
            let lo = LakeOpts {
                exact: true,
                ..LakeOpts::of(*b)
            };
            let r = fill_lake(env, &mut MoveTo, &lo, &seeds).await;
            filled = r.get("filled").clone();
        }
        let n0 = cells.len();
        let mut keep: Vec<C3> = Vec::new();
        for c in &cells {
            if !far(env, *c)
                || holds_nothing_back(
                    &|x, y, z| super::pit_env::kind_name(env.kind(x, y, z)),
                    (c[0], c[1], c[2]),
                )
            {
                keep.push(*c);
            }
        }
        cells = keep;
        held = n0 - cells.len();
    }
    let mut look = Leftover {
        cells: cells.clone(),
    };
    let o = if deep {
        TreeOpts {
            max_ms: LEFTOVER_DEEP_MS,
            max_cells: LEFTOVER_CELLS,
            depth: (b.top - b.bottom + 2).max(64),
            stages: ((b.top - b.bottom + 2) / pit_trees::STAGE + 4).max(40) as u32,
        }
    } else {
        TreeOpts {
            max_ms: LEFTOVER_MS,
            max_cells: LEFTOVER_CELLS,
            ..TreeOpts::default()
        }
    };
    let mut res = clear_trees(env, b, &mut look, &o).await;
    if deep {
        if let Json::Obj(v) = &mut res {
            v.push(("held".to_string(), j::i(held as i64)));
            if !filled.is_null() {
                v.push(("ringFilled".to_string(), filled));
            }
        }
    }
    res
}

/// B2 (unit b2pittwo): the box's own scan, the grader's rule (every block not air, the cells left on purpose included): the cells left, at
/// most `max`. The job's end reports it (`boxLeft`).
pub fn box_left(plan: &Plan, w: &dyn super::pit::PitWorld, max: usize) -> Vec<C3> {
    let mut out = Vec::new();
    for region in &plan.regions {
        let n = region.rows.max(1) * region.layers;
        for u in 0..n {
            for c in unit_left(plan, region, u, w) {
                if out.len() >= max {
                    return out;
                }
                out.push(c);
            }
        }
    }
    out
}

/// B2 (unit b2mineb): after the end's seal pass, wait for the water to show where a broken seal held it back, fill those cells again
/// (the lake fill's material rule: a dug block outside the box first) and wait for the flow in the box to drain. Null when nothing leaked.
async fn reseal(plan: &Plan, st: &Shared, env: &mut BotEnv, seals: &Json) -> Json {
    let held: Vec<C3> = seals
        .get("heldBroken")
        .items()
        .iter()
        .filter_map(|v| {
            let a = v.items();
            Some([
                a.first()?.int()? as i32,
                a.get(1)?.int()? as i32,
                a.get(2)?.int()? as i32,
            ])
        })
        .collect();
    if held.is_empty() {
        return Json::Null;
    }
    env.sleep_ms(RESEAL_WAIT_MS).await;
    let leak: Vec<C3> = held
        .into_iter()
        .filter(|c| is_fluid(super::pit_env::wv(env), c[0], c[1], c[2]))
        .collect();
    if leak.is_empty() {
        return Json::Null;
    }
    let r = fill_lake(env, &mut MoveTo, &LakeOpts::of(plan.box_), &leak).await;
    for q in placed_of(&r) {
        lk(st).lake_add(q);
    }
    env.sleep_ms(RESEAL_WAIT_MS).await;
    j::o(vec![
        ("leaks", j::i(leak.len() as i64)),
        ("filled", r.get("filled").clone()),
        ("left", r.get("left").clone()),
    ])
}

/// B2 (unit b2mineb): how long the end waits for a leak to show, and for the flow to drain after the fill (game ms).
const RESEAL_WAIT_MS: f64 = 6000.0;

/// pit.js `cleanHanging(plan, env)`.
pub async fn clean_hanging(plan: &Plan, st: &Shared, env: &mut dyn PitEnv) -> Json {
    let b = plan.box_;
    let dim = if env.me().is_some() {
        env.dim()
    } else {
        String::new()
    };
    let mut look = Hanging {
        b,
        st,
        dim: dim.clone(),
    };
    let mut sealed: Vec<C3> = Vec::new();
    for (c, _) in look.cells(env) {
        let kind_at = |x: i32, y: i32, z: i32| super::pit_env::kind_name(env.kind(x, y, z));
        if env.kind(c[0], c[1], c[2]) != K::Solid
            || holds_nothing_back(&kind_at, (c[0], c[1], c[2]))
        {
            continue;
        }
        for d in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]] {
            let q = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
            if is_fluid(super::pit_env::wv(env), q[0], q[1], q[2]) {
                sealed.push(q);
            }
        }
    }
    let mut lake_res: Option<Json> = None;
    if !sealed.is_empty() {
        let r = fill_lake(env, &mut MoveTo, &LakeOpts::of(b), &sealed).await;
        for q in placed_of(&r) {
            lk(st).lake_add(q);
        }
        lake_res = Some(r);
    }
    let lake_j = |r: &Option<Json>| {
        r.as_ref().map(|r| {
            j::o(vec![
                ("filled", r.get("filled").clone()),
                ("left", r.get("left").clone()),
                ("reason", r.get("reason").clone()),
            ])
        })
    };
    if look.find(env, &HashSet::new()).is_empty() {
        let mut v = vec![("left", j::i(0))];
        if let Some(l) = lake_j(&lake_res) {
            v.push(("lake", l));
        }
        return j::o(v);
    }
    let mut descended = 0.0;
    {
        let h = env.here();
        let under = look
            .find(env, &HashSet::new())
            .into_iter()
            .find(|t| t.c[0] == h[0] && t.c[2] == h[2] && t.c[1] == h[1] - 1);
        if let Some(u) = under {
            let lv = h[1] - (u.gy as i32 + 1);
            if lv > 0 {
                let d = env
                    .run("descend", j::o(vec![("levels", j::i(80.min(lv).into()))]))
                    .await;
                descended = d.get("detail").get("levels").num().unwrap_or(0.0);
            }
        }
        if descended > 0.0 && look.find(env, &HashSet::new()).is_empty() {
            forget_gone(&look, env);
            return j::o(vec![("left", j::i(0)), ("descended", j::n(descended))]);
        }
    }
    let o = TreeOpts {
        max_ms: 240000.0,
        ..TreeOpts::default()
    };
    let res = clear_trees(env, &b, &mut look, &o).await;
    forget_gone(&look, env);
    let mut v = vec![
        ("mined", res.get("mined").clone()),
        ("risen", res.get("risen").clone()),
        ("left", res.get("left").clone()),
        (
            "failed",
            j::a(res.get("failed").items().iter().take(4).cloned().collect()),
        ),
        ("ms", res.get("ms").clone()),
    ];
    if descended > 0.0 {
        v.push(("descended", j::n(descended)));
    }
    if let Some(l) = lake_j(&lake_res) {
        v.push(("lake", l));
    }
    j::o(v)
}

fn forget_gone(look: &Hanging<'_>, env: &mut dyn PitEnv) {
    for (c, reg) in look.cells(env) {
        if env.kind(c[0], c[1], c[2]) != K::Solid {
            if reg {
                env.temps_remove(&look.dim, c);
            }
            lk(look.st).lake_delete(c);
        }
    }
}

/// pit.js `cleanLakeBlocks(plan, env)`: the lake fill's blocks still standing in the box, nearest first, 300 at most, five minutes.
pub async fn clean_lake_blocks(plan: &Plan, st: &Shared, env: &mut dyn PitEnv) {
    if lk(st).lake_filled.is_empty() {
        return;
    }
    let t0 = env.now();
    let mut n = 0;
    let b = plan.box_;
    loop {
        let h = env.here();
        let mut left: Vec<C3> = Vec::new();
        let lake = lk(st).lake_filled.clone();
        for c in lake {
            if !(c[0] >= b.x0 && c[0] <= b.x1 && c[2] >= b.z0 && c[2] <= b.z1) {
                lk(st).lake_delete(c);
                continue;
            }
            match env.kind(c[0], c[1], c[2]) {
                K::Solid | K::Partial => left.push(c),
                K::Unknown => {}
                _ => lk(st).lake_delete(c),
            }
        }
        if left.is_empty() || n >= 300 || env.now() - t0 > 300000.0 || env.cancelled() {
            return;
        }
        let d = |c: C3| {
            hypot([
                f64::from(c[0] - h[0]),
                f64::from(c[1] - h[1]),
                f64::from(c[2] - h[2]),
            ])
        };
        left.sort_by(|a, c| super::pit::js_cmp(d(*a) - d(*c)));
        let c = left[0];
        n += 1;
        let a = j::o(vec![
            ("x", j::i(c[0].into())),
            ("y", j::i(c[1].into())),
            ("z", j::i(c[2].into())),
            ("collect", j::b(false)),
        ]);
        let m = env.exec("mine", a, ExecOpt::default()).await;
        if ok_of(&m) {
            trace_break(env, "end lake block", c);
        }
        if !ok_of(&m) {
            lk(st).lake_delete(c);
        }
    }
}

impl<L: PitCrew + Send + 'static> Job for PitJob<L> {
    fn ledger(&self) -> Arc<Mutex<dyn Ledger>> {
        self.ledger.clone()
    }
    fn run_unit<'a>(
        &'a mut self,
        region: &'a Json,
        u: &'a Unit,
        env: &'a mut BotEnv,
    ) -> Step<'a, Json> {
        Box::pin(async move {
            let id = region.str().unwrap_or("").to_string();
            let Some(reg) = self.region(&id).cloned() else {
                return super::pit_env::failed(
                    "invalid_args",
                    j::o(vec![("why", j::s(&format!("no region {id}")))]),
                );
            };
            let plan = self.plan.clone();
            let res = run_unit(&plan, &self.st, &reg, u.unit, env).await;
            self.unit_tidy(env).await;
            res
        })
    }
    fn cleanup<'a>(&'a mut self, env: &'a mut BotEnv) -> Option<Step<'a, ()>> {
        Some(Box::pin(async move {
            let _ = self.end(env).await;
        }))
    }
    fn audit(&mut self, env: &mut BotEnv, now: f64, full: bool) -> Option<Result<Json, String>> {
        if self.wrapping() {
            return Some(Ok(j::o(vec![
                ("checked", j::i(0)),
                ("reopened", j::a(vec![])),
                ("gaveUp", j::a(vec![])),
            ])));
        }
        let st = lk(&self.st).clone();
        let mut l = lock(&self.ledger);
        let mut a = lock(&self.audit_state);
        Some(Ok(audit(
            &self.plan,
            &st,
            &mut *l,
            super::pit_env::wv(env),
            now,
            &mut a,
            super::pit::AUDIT_BUDGET,
            full,
            super::pit::AUDIT_REOPEN_MAX,
        )))
    }
    fn has_check_layer(&self) -> bool {
        true
    }
    fn check_layer<'a>(
        &'a mut self,
        env: &'a mut BotEnv,
        ck: &'a Check,
        now: f64,
    ) -> Step<'a, Json> {
        Box::pin(async move {
            let id = ck.region.str().unwrap_or("").to_string();
            self.check_layer_at(env, &id, ck.layer, now).await
        })
    }
    fn sweep<'a>(&'a mut self, env: &'a mut BotEnv, now: f64) -> Option<Step<'a, Json>> {
        Some(Box::pin(async move {
            if self.wrapping() {
                return j::o(vec![]);
            }
            self.sweep_at(env, now).await
        }))
    }
    fn rescue<'a>(&'a mut self, env: &'a mut BotEnv, reason: &'a str) -> Option<Step<'a, Json>> {
        let b = self.plan.box_;
        Some(Box::pin(async move {
            crate::work::bot::water::rescue(env, &b, Some(reason), 48).await
        }))
    }
}

/// The JS `{x0, z0, x1, z1, top, bottom}` of a job's box for `env.within`.
pub fn within_json(b: &PitBox) -> Json {
    b.to_json()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// B2 (unit b2pittwo): the end's own scan of the box finds what the grader would, in every band, and nothing outside the box.
    #[test]
    fn b2pittwo_box_scan_finds_every_block_left() {
        struct W(Vec<(C3, &'static str)>);
        impl super::super::pit::PitWorld for W {
            fn kind(&self, x: i32, y: i32, z: i32) -> K {
                match self.0.iter().find(|e| e.0 == [x, y, z]) {
                    Some((_, "pumpkin" | "stone")) => K::Solid,
                    Some((_, "water")) => K::Water,
                    _ => K::Air,
                }
            }
            fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
                Some(
                    self.0
                        .iter()
                        .find(|e| e.0 == [x, y, z])
                        .map_or("air", |e| e.1)
                        .to_string(),
                )
            }
        }
        let b = PitBox {
            x0: 0,
            z0: 0,
            x1: 7,
            z1: 7,
            top: 70,
            bottom: 61,
        };
        let o = PlanOpts {
            road: false,
            ..PlanOpts::default()
        };
        let plan = plan_pit(&b, "expert", &o).expect("plan");
        assert!(box_left(&plan, &W(vec![]), 16).is_empty());
        let w = W(vec![
            ([3, 70, 3], "stone"),
            ([0, 61, 7], "pumpkin"),
            ([4, 65, 2], "water"),
            ([-1, 62, 3], "pumpkin"),
            ([3, 60, 3], "stone"),
        ]);
        let mut left = box_left(&plan, &w, 16);
        left.sort();
        assert_eq!(left, vec![[0, 61, 7], [3, 70, 3], [4, 65, 2]]);
        assert_eq!(box_left(&plan, &w, 2).len(), 2);
    }

    /// The pit over the real crew ledger: the plan's regions in order with their meta; the worker's claim hands the meta out; the pit's
    /// reads (rows, n, doneN, state) and writes (reopen, requeueUnit) move the same ledger.
    #[test]
    fn the_pit_runs_over_the_crew_ledger() {
        let b = PitBox {
            x0: 0,
            z0: 0,
            x1: 15,
            z1: 15,
            top: 70,
            bottom: 63,
        };
        let o = PitOpts {
            lanes: 2,
            method: Method::Sweep,
            tile: 3,
            road: false,
            plants: true,
        };
        let job: CrewPit = match create_pit_job(&b, &o, |p| pit_ledger(p, Arc::new(|| 0.0))) {
            Ok(j) => j,
            Err(e) => panic!("plan: {e}"),
        };
        let mut l = lock(&job.ledger);
        for r in &job.plan.regions {
            assert_eq!(l.region(&r.id), Some((r.rows, r.rows * r.layers, 0)));
        }
        let r0 = job.plan.regions[0].clone();
        let Some(c) = Ledger::claim(&mut *l, "A", r0.anchor, 0.0, 1.0) else {
            panic!("no claim")
        };
        let rid = c.region.str().unwrap_or("").to_string();
        let Some(reg) = job.plan.regions.iter().find(|r| r.id == rid) else {
            panic!("claimed {rid}: not a region of the plan")
        };
        assert_eq!(c.meta, super::super::pit::meta_json(&reg.meta));
        let u = c.units[0].unit;
        Ledger::done(&mut *l, "A", &c.region, u, 1.0);
        assert_eq!(l.state(&rid, u), DONE);
        assert_eq!(l.region(&rid).map(|r| r.2), Some(1));
        assert!(PitLedger::reopen(&mut *l, &rid, u, 2.0));
        assert_eq!(l.region(&rid).map(|r| r.2), Some(0));
        assert!(
            !PitLedger::reopen(&mut *l, &rid, u, 2.0),
            "a pending unit is not reopened"
        );
        assert!(
            !PitLedger::requeue_unit(&mut *l, &rid, u, 2.0, 0.0),
            "nor requeued"
        );
        assert!(!PitLedger::requeue_unit(&mut *l, &rid, -1, 2.0, 0.0));
        drop(l);
        job.wrap_up();
        assert!(Ledger::finished(&*lock(&job.ledger)), "wrapped: finished");
    }
}
