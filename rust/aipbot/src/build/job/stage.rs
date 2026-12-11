//! job.js: the surveys and the stages (resurvey, _finish, _frontier), the temporary blocks' bookkeeping (addTemp, dropTemp, orphanOf, wrapUp,
//! _offerable, _offerTemps, _floodsInto, _breakCycles, _scaffoldServed), the pit phase, parking, stock, sectors, the end of a stage.

use super::*;
use crate::skills::runner::js_round;

impl BuildJob {
    // ---- surveys ------------------------------------------------------------------------------------------------------------------

    /// `resurvey(bot, why)`: survey with `bot`'s view; sets the stage from what is left. (One bot at a time: the job's lock; the JS let a
    /// second bot await the running survey, which is what the lock's caller sees too: it surveys only when the stage is still exhausted.)
    pub fn resurvey<B: JobBot>(&mut self, bot: &mut B, why: &str) {
        let mut sv = bot.survey(&self.t);
        self.inc("surveys");
        self.survey_at = self.ms();
        if sv.unknown > 0 {
            self.say(&format!(
                "survey: {} cells not loaded for {}",
                sv.unknown,
                bot.username()
            ));
        }
        let stage_in =
            |ts: &[Task], st: &[Stage]| ts.iter().any(|tk| st.contains(&tk.kind.stage()));
        let pp = [Stage::Prepare, Stage::Place];
        let ppl = [Stage::Prepare, Stage::Place, Stage::Late];
        if !self.poured_once && stage_in(&sv.tasks, &pp) {
            let kept = std::mem::take(&mut sv.kept);
            sv.tasks.extend(kept);
        }
        self.endgame = !stage_in(&sv.tasks, &ppl);
        if self.wrapping || !stage_in(&sv.tasks, &ppl) {
            let cells: Vec<Cell> = self
                .f
                .ledger
                .list(|q| &*q.how != "seal")
                .iter()
                .map(|e| e.c)
                .collect();
            for c in cells {
                let at = self.ms();
                let into = self.floods_into(c);
                let mut rel = false;
                if let Some(e) = self.f.ledger.map.get_mut(&c) {
                    if e.released.is_none() && e.orphan.is_none() {
                        e.released = Some(Mark {
                            at,
                            why: Arc::from("the build is done"),
                        });
                        rel = true;
                    }
                    e.wet_ok = into.is_none();
                }
                if rel {
                    self.f.ledger.n.released += 1.0;
                }
            }
        }
        let cells: Vec<Cell> = self.f.ledger.list(|_| true).iter().map(|e| e.c).collect();
        for c in cells {
            let h = bot.seen(c.0, c.1, c.2);
            let (wr, eg) = (self.wrapping, self.endgame);
            if let Some(e) = self.f.ledger.map.get_mut(&c) {
                if e.keep.is_some() && (&*e.how != "seal" || wr || eg) {
                    e.keep = None;
                }
            }
            if let Some(h) = &h {
                self.f.ledger.check(c, &h.name);
            }
            let Some(e) = self.f.ledger.get(c) else {
                continue;
            };
            if !self.offerable(e) {
                continue;
            }
            sv.tasks.push(Task::at(Kind::Untemp, -1, [c.0, c.1, c.2]));
        }
        if self.wrapping || !stage_in(&sv.tasks, &ppl) {
            let cells: Vec<Cell> = self
                .f
                .ledger
                .list(|q| &*q.how == "seal" && q.released.is_none())
                .iter()
                .map(|e| e.c)
                .collect();
            for c in cells {
                let into = if wet_around(bot, c) {
                    self.floods_into(c)
                } else {
                    None
                };
                let k = key(c.0, c.1, c.2);
                let present = sv.tasks.iter().any(|tk| tk.k == k);
                match into {
                    Some(into) => {
                        if let Some(e) = self.f.ledger.map.get_mut(&c) {
                            e.convert = Some(Arc::from(
                                format!("seal: the fluid behind it would run into the finished box at {into}")
                                    .as_str(),
                            ));
                        }
                        if !present {
                            let mut t = Task::at(Kind::Untemp, -1, [c.0, c.1, c.2]);
                            t.convert = true;
                            sv.tasks.push(t);
                        }
                    }
                    None => {
                        let at = self.ms();
                        if let Some(e) = self.f.ledger.map.get_mut(&c) {
                            e.released = Some(Mark {
                                at,
                                why: Arc::from("the box is done"),
                            });
                            e.wet_ok = true;
                        }
                        if !present {
                            sv.tasks.push(Task::at(Kind::Untemp, -1, [c.0, c.1, c.2]));
                        }
                    }
                }
            }
        }
        for gi in 0..self.t.contents.len() {
            let g = &self.t.contents[gi];
            let h = sv.have.get(g.i).cloned().flatten();
            if !self.contents_done.contains(&g.k)
                && h.as_ref()
                    .is_some_and(|h| S::matches(self.t.state_of(g.i), h))
            {
                sv.tasks.push(self.contents_task(gi));
            }
        }
        let mut tasks: OrdMap<String, TaskRef> = OrdMap::new();
        for tk in std::mem::take(&mut sv.tasks) {
            if self.parked.has(&tk.k) {
                continue;
            }
            if tk.kind != Kind::Seal
                && tk.kind != Kind::Ignite
                && self.available.is_some()
                && !self.item_ok(&tk)
            {
                let it = self.item_of(&tk).unwrap_or_else(|| "undefined".into());
                if self.out_of_stock.as_ref().is_some_and(|o| o.has(&it)) {
                    let tr = TaskRef::new(tk);
                    self.park(&tr, &format!("out of stock: {it}"));
                } else {
                    self.parked.set(tk.k.clone(), format!("missing_item {it}"));
                }
                continue;
            }
            let k = tk.k.clone();
            tasks.set(k, TaskRef::new(tk));
        }
        if self.wrapping {
            let drop: Vec<String> = tasks
                .iter()
                .filter(|(_, t)| t.get().kind != Kind::Untemp)
                .map(|(k, _)| k.clone())
                .collect();
            for k in drop {
                tasks.delete(&k);
            }
        }
        self.tasks = tasks;
        self.gen += 1;
        self.rebuild_task_mirror();
        let mut un = RefSet::default();
        for t in self.tasks.values() {
            if t.get().kind == Kind::Untemp {
                un.add(t);
            }
        }
        self.untemps = un;
        self.fluid_left = self
            .tasks
            .values()
            .any(|t| matches!(t.get().kind, Kind::Fill | Kind::Seal));
        self.break_cycles(bot);
        let pit_running = self.pit_phase.as_ref().is_some_and(|p| !p.done);
        if self.pit_rounds >= PIT_ROUNDS && !pit_running {
            let (mut n, mut adopted) = (0usize, 0usize);
            let mut ex: Vec<String> = Vec::new();
            let mut by = Counts::new();
            let temp_names = self.temp_only.clone();
            let list: Vec<(String, TaskRef)> = self
                .tasks
                .iter()
                .map(|(k, t)| (k.clone(), t.clone()))
                .collect();
            for (k, tr) in list {
                let tk = tr.snap();
                if !matches!(tk.kind, Kind::Clear | Kind::Fill | Kind::Seal) {
                    continue;
                }
                let h = bot.seen(tk.x, tk.y, tk.z);
                let c = (tk.x, tk.y, tk.z);
                if let Some(h) = &h {
                    if temp_names.iter().any(|t| t == S::bare(&h.name)) && tk.kind == Kind::Clear {
                        self.f.ledger.intend(c, &h.name, "pillar", "pit");
                        self.f.ledger.observe(c, &h.name);
                        let at = self.ms();
                        if let Some(e) = self.f.ledger.map.get_mut(&c) {
                            e.orphan = Some(Mark {
                                at,
                                why: Arc::from("left by the pit"),
                            });
                            if e.released.is_none() {
                                e.released = Some(Mark {
                                    at,
                                    why: Arc::from("left by the pit"),
                                });
                            }
                        }
                        self.del_task(&k);
                        adopted += 1;
                        continue;
                    }
                    if tk.kind == Kind::Clear && own_kind(&self.t, &h.name) {
                        tr.get().stage_as = Some(Stage::Place);
                        self.inc("ownRedo");
                        continue;
                    }
                }
                self.park(&tr, "left by the pit");
                self.del_task(&k);
                n += 1;
                let nm = h
                    .as_ref()
                    .map_or("?".to_string(), |h| S::bare(&h.name).to_string());
                bump(&mut by, &nm, 1.0);
                if ex.len() < 12 {
                    ex.push(format!("{k} {} {nm}", tk.kind.name()));
                }
            }
            if adopted > 0 {
                self.say(&format!(
                    "{adopted} temporary blocks the pit left (in no ledger) are the crew's to take away"
                ));
                // (JS: setTimeout(() => this._offerTemps(Date.now(), true), 0), i.e. right after this survey)
                let now = self.ms();
                self.offer_temps(now, true);
            }
            if n > 0 {
                self.say(&format!(
                    "{n} cells the pit left after {} rounds are parked (the builder does not dig the site): {}; {}",
                    self.pit_rounds,
                    counts_json(&by),
                    ex.join("; ")
                ));
            }
        }
        self.buckets = OrdMap::new();
        let all: Vec<TaskRef> = self.tasks.values().cloned().collect();
        for t in &all {
            self.push_bucket(t);
        }
        self.claims_clear();
        self.relaxed = false;
        self.stall_since = 0.0;
        let mut by = Counts::new();
        for t in self.tasks.values() {
            bump(&mut by, t.get().kind.name(), 1.0);
        }
        let mut stage = Stage::Settle;
        for st in Stage::ORDER {
            if self.tasks.values().any(|t| t.get().stage() == st) {
                stage = st;
                break;
            }
        }
        // unknown cells (not loaded for the surveying bot) hold the job in Survey only while it has no known work: a site wider than the
        // bots' view (the owner's 369 x 369 main storage, 2026-12-12) would otherwise never leave Survey; they still block the finish (Settle)
        if sv.unknown > 0 {
            stage = if self.stage == Stage::Survey && self.tasks.is_empty() {
                Stage::Survey
            } else {
                stage
            };
        }
        let t_now = self.ms();
        self.history.push(Hist {
            t: t_now,
            why: why.to_string(),
            stage,
            right: sv.right,
            dynamic: sv.dynamic,
            unknown: sv.unknown,
            by: by.clone(),
            parked: self.parked.len(),
        });
        self.say(&format!(
            "survey ({why}): {} right, {} dynamic, {} pistons in the other phase, {} unknown, work {}, parked {} -> {}",
            sv.right,
            sv.dynamic,
            sv.phased,
            sv.unknown,
            counts_json(&by),
            self.parked.len(),
            stage.name()
        ));
        if !self.tasks.is_empty() && self.tasks.len() <= 40 {
            let parts: Vec<String> = self
                .tasks
                .values()
                .map(|tr| {
                    let tk = tr.get();
                    let h = if tk.i >= 0 {
                        sv.have.get(tk.i as usize).cloned().flatten()
                    } else {
                        None
                    };
                    let w = if tk.i >= 0 {
                        Some(self.want(&tk))
                    } else {
                        None
                    };
                    let mut s = format!("{} {}", tk.kind.name(), tk.k);
                    if let Some(w) = w {
                        s.push_str(&format!(" want {}", state_str(&w)));
                    }
                    if let Some(h) = h {
                        s.push_str(&format!(" has {}", state_str(&h)));
                    }
                    if let Some(f) = self.fails.get(&tk.k).filter(|f| **f != 0.0) {
                        s.push_str(&format!(" x{}", js::num_str(*f)));
                    }
                    s
                })
                .collect();
            self.say(&format!("survey tail: {}", parts.join(" | ")));
        }
        if stage == Stage::Settle {
            if self.stage == Stage::Settle && sv.unknown == 0 {
                self.finish(&sv);
            }
            // (JS: whatever _finish set, the stage is 'settle' again here and the next survey comes after settleAt)
            self.stage = Stage::Settle;
            self.settle_at = self.ms() + 4000.0;
        } else {
            self.stage = stage;
        }
        if stage == Stage::Late {
            self.poured_once = true;
        }
        if self.parts.as_ref().is_some_and(|p| p.1) && !self.tasks.is_empty() {
            self.parts = None;
            self.tile_sec = None;
        }
        self.frontier_now();
    }

    /// `_finish(sv)`.
    pub fn finish(&mut self, sv: &SurveyOut) {
        if self.wrapping && !self.f.ledger.list(|e| e.keep.is_none()).is_empty() {
            self.parked.clear();
            self.fails.clear();
            self.cool.clear();
            self.parked_tk.clear();
            let now = self.ms();
            self.offer_temps(now, true);
            self.stage = Stage::Survey;
            return;
        }
        let standing = self
            .f
            .ledger
            .list(|e| e.keep.is_none() && e.state != super::super::ledger::State::Pending)
            .len();
        if standing > 0 && self.temp_rounds < TEMP_ROUNDS {
            let tr = self.temp_rounds + 1;
            self.temp_rounds = tr;
            self.endgame = true;
            self.say(&format!(
                "temporary blocks round {tr}: {} still standing, their tasks tried again",
                self.f.ledger.size()
            ));
            let pk: Vec<(String, TaskRef)> = self
                .parked_tk
                .iter()
                .map(|(k, (t, _))| (k.clone(), t.clone()))
                .collect();
            for (k, tk) in pk {
                if tk.get().kind == Kind::Untemp {
                    self.unpark(&k, &tk);
                }
            }
            let cells: Vec<Cell> = self.f.ledger.list(|_| true).iter().map(|e| e.c).collect();
            for c in cells {
                let at = self.ms();
                let mut rel = false;
                if let Some(e) = self.f.ledger.map.get_mut(&c) {
                    if e.released.is_none() && e.orphan.is_none() {
                        e.released = Some(Mark {
                            at,
                            why: Arc::from("the build is done"),
                        });
                        rel = true;
                    }
                }
                if rel {
                    self.f.ledger.n.released += 1.0;
                }
            }
            let now = self.ms();
            self.offer_temps(now, true);
            self.stage = Stage::Survey;
            return;
        }
        if !self.parked.is_empty() && self.rounds < ROUNDS {
            self.rounds += 1;
            self.say(&format!(
                "round {}: {} parked cells are tried again",
                self.rounds + 1,
                self.parked.len()
            ));
            self.revived.clear();
            self.parked.clear();
            self.fails.clear();
            self.cool.clear();
            self.parked_tk.clear();
            self.stage = Stage::Survey;
            return;
        }
        self.done = true;
        let parked: Vec<(String, String)> = self
            .parked
            .iter()
            .map(|(k, w)| (k.clone(), w.clone()))
            .collect();
        let minutes = js_round((self.ms() - self.started) / 6000.0) / 10.0;
        let stats = self.stats.clone();
        self.result = Some(BuildResult {
            ok: parked.is_empty(),
            right: sv.right,
            dynamic: sv.dynamic,
            parked: parked.clone(),
            minutes,
            stats,
        });
        self.say(&format!(
            "build finished: {} after {} min",
            if parked.is_empty() {
                "every cell right".to_string()
            } else {
                format!("{} cells parked", parked.len())
            },
            js::num_str(minutes)
        ));
    }
    /// `_frontier()`: the lowest layer that still has blocks to place (the window starts there), the highest that still has blocks to clear,
    /// each tile's local window.
    /// The blueprint's height bands: runs of layers that hold more than a thin column (over `THIN` cells), split where
    /// `GAP` or more layers in a row hold at most that; each gap is a band of its own. A floating part over an open gap
    /// waits only for its own band's low cells, not for the ground under it (the window is a support order, and nothing
    /// in the gap supports it).
    pub(crate) fn bands_of(t: &crate::build::target::Target) -> Vec<(i32, i32)> {
        const THIN: usize = 2;
        const GAP: i32 = 4;
        let (sx, sy, sz) = (t.size[0], t.size[1], t.size[2]);
        let busy: Vec<bool> = (0..sy)
            .map(|y| {
                let mut n = 0usize;
                for z in 0..sz {
                    for x in 0..sx {
                        if !t.is_air(t.idx(t.bx[0] + x, t.bx[1] + y, t.bx[2] + z)) {
                            n += 1;
                        }
                    }
                }
                n > THIN
            })
            .collect();
        // runs of (busy, from, to); short quiet runs join their neighbours
        let mut runs: Vec<(bool, i32, i32)> = Vec::new();
        for y in 0..sy {
            let b = busy[y as usize];
            match runs.last_mut() {
                Some(r) if r.0 == b => r.2 = y,
                _ => runs.push((b, y, y)),
            }
        }
        let mut out: Vec<(i32, i32)> = Vec::new();
        let mut cur: Option<(i32, i32)> = None;
        for (b, a, z) in runs {
            if b || z - a + 1 < GAP {
                cur = Some(cur.map_or((a, z), |c| (c.0, z)));
            } else {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                out.push((a, z));
            }
        }
        if let Some(c) = cur {
            out.push(c);
        }
        out.iter()
            .map(|&(a, z)| (a + t.bx[1], z + t.bx[1]))
            .collect()
    }

    /// The band (index into `bands`) of layer y, None with one band or none.
    pub fn band_of(&self, y: i32) -> Option<usize> {
        if self.bands.len() < 2 {
            return None;
        }
        self.bands.iter().position(|b| y >= b.0 && y <= b.1)
    }

    pub fn frontier_now(&mut self) {
        if self.bands.is_empty() {
            self.bands = Self::bands_of(&self.t);
            if self.bands.len() > 1 {
                let l: Vec<String> = self
                    .bands
                    .iter()
                    .map(|b| format!("{}..{}", b.0, b.1))
                    .collect();
                self.say(&format!("height bands (own windows): {}", l.join(" ")));
            }
        }
        let nb = self.bands.len().max(1);
        let (mut f, mut f_all, mut c) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        let now = self.ms();
        let b = &self.t;
        let (bx, bz) = (b.bx[0], b.bx[2]);
        let nx = (b.size[0] as f64 / TILE as f64).ceil() as i32;
        let nz = (b.size[2] as f64 / TILE as f64).ceil() as i32;
        let n = (nx * nz).max(0) as usize;
        let mut own = vec![f64::INFINITY; n * nb];
        let mut low_tk: Vec<Option<TaskRef>> = vec![None; n * nb];
        let mut work = vec![false; n * nb];
        for tr in self.tasks.values() {
            let tk = tr.get();
            // (a planned rail waiting for its step is built by its group's order, not by the layers: job/rails.rs)
            if self.parked.has(&tk.k) || self.rail_hold.contains(&tk.k) {
                continue;
            }
            let placing = tk.kind.placing();
            let inside = self.t.inside(tk.x, tk.y, tk.z);
            let bi = if nb > 1 {
                self.bands
                    .iter()
                    .position(|b| tk.y >= b.0 && tk.y <= b.1)
                    .unwrap_or(0)
            } else {
                0
            };
            let ti = || {
                ((tk.x - bx).div_euclid(TILE) + (tk.z - bz).div_euclid(TILE) * nx) as usize + bi * n
            };
            if placing && inside {
                work[ti()] = true;
            }
            let y = tk.y as f64;
            if placing && y < f_all {
                f_all = y;
            }
            if let Some(ns) = self.no_stance.get(&tk.k) {
                if *ns != 0.0 && now - ns > 15000.0 && placing {
                    continue;
                }
            }
            if placing && y < f {
                f = y;
            }
            let old = tk.low_since.is_some_and(|l| l != 0.0 && now - l > 180000.0);
            if placing && inside && !old {
                let i = ti();
                if y < own[i] {
                    own[i] = y;
                    low_tk[i] = Some(tr.clone());
                }
            }
            if tk.kind == Kind::Clear && y > c {
                c = y;
            }
        }
        for t in low_tk.iter().flatten() {
            let mut g = t.get();
            if g.low_since.is_none_or(|l| l == 0.0) {
                g.low_since = Some(now);
            }
        }
        let mut lows: Vec<Vec<f64>> = Vec::with_capacity(nb);
        let mut hi = f64::NEG_INFINITY;
        for b in 0..nb {
            let o = b * n;
            let mut low = vec![f64::INFINITY; n];
            for tz in 0..nz {
                for tx in 0..nx {
                    let mut m = f64::INFINITY;
                    for az in (tz - 1).max(0)..=(tz + 1).min(nz - 1) {
                        for ax in (tx - 1).max(0)..=(tx + 1).min(nx - 1) {
                            m = m.min(own[o + (ax + az * nx) as usize]);
                        }
                    }
                    let i = (tx + tz * nx) as usize;
                    low[i] = m;
                    if work[o + i] && m > hi {
                        hi = m;
                    }
                }
            }
            lows.push(low);
        }
        let low = lows[0].clone();
        self.band_low = if nb > 1 { lows } else { Vec::new() };
        self.local = Some((nx, nz, low));
        self.frontier_max = if hi == f64::NEG_INFINITY {
            f64::INFINITY
        } else {
            hi
        };
        self.front_dirty = false;
        self.front_at = self.ms();
        self.frontier = if f.is_finite() { f } else { f_all };
        self.clear_top = c;
    }

    // ---- temporary blocks (temps.js: the ledger) ------------------------------------------------------------------------------------

    /// `addTemp(c, how, by, item)`.
    pub fn add_temp(&mut self, c: Cell, how: &str, by: &str, item: Option<&str>) {
        let it = item
            .map(str::to_string)
            .or_else(|| self.temp_item.clone())
            .unwrap_or_else(|| "unknown".into());
        self.f.ledger.intend(c, &it, how, by);
    }
    /// `dropTemp(c)`.
    pub fn drop_temp(&mut self, c: Cell) {
        let k = key(c.0, c.1, c.2);
        self.f.ledger.removed(c);
        if let Some(tk) = self.task(&k) {
            if tk.get().kind == Kind::Untemp {
                self.del_task(&k);
                self.untemps.delete(&tk);
            }
        }
    }
    /// `orphanOf(name, why)`.
    pub fn orphan_of(&mut self, name: &str, why: &str) -> usize {
        let l = self.f.ledger.orphan(name, why);
        if !l.is_empty() {
            self.say(&format!(
                "{name} {why}: its {} temporary blocks are the crew's to take away",
                l.len()
            ));
            let now = self.ms();
            self.offer_temps(now, true);
        }
        l.len()
    }
    /// `wrapUp()`.
    pub fn wrap_up(&mut self) {
        if self.wrapping {
            return;
        }
        self.wrapping = true;
        // the crew's access columns (TASK-092) go now: their keep lifted, their owner gone
        let by = crate::build::drive::column::ACCESS_BY;
        if self.f.ledger.unkeep(|e| &*e.by == by) > 0 {
            self.f.ledger.orphan(by, "wrap-up: access columns");
        }
        self.f.scaffold_cols.retain(|c| !c.temp);
        if self.pit_phase.as_ref().is_some_and(|p| !p.done) {
            if let Some(p) = self.pit_impl.as_mut() {
                p.wrap_up();
            }
        }
        self.say(&format!(
            "wrapping up: {} temporary blocks to take away, nothing else",
            self.f.ledger.size()
        ));
        self.stage = Stage::Survey;
    }

    /// `planPit(bot)`: the site's terrain as an open-pit job over the columns of the cells to dig; None when nothing is to be dug.
    pub fn plan_pit(&mut self) -> Option<&PitPhase> {
        if self.pit_phase.as_ref().is_some_and(|p| !p.done) {
            return self.pit_phase.as_ref();
        }
        if self.pit_for == Some(self.gen) {
            return None;
        }
        self.pit_for = Some(self.gen);
        if self.pit_rounds >= PIT_ROUNDS {
            return None;
        }
        if self.pit_phase.as_ref().is_some_and(|p| p.stalled) || self.stat("placed") > 0.0 {
            if self
                .tasks
                .values()
                .any(|t| matches!(t.get().kind, Kind::Clear | Kind::Fill | Kind::Seal))
            {
                self.stage = Stage::Survey;
            }
            self.pit_rounds = PIT_ROUNDS;
            return None;
        }
        let (mut top, mut bottom, mut n) = (i32::MIN, i32::MAX, 0usize);
        let (mut x0, mut x1, mut z0, mut z1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for t in self.tasks.values() {
            let tk = t.get();
            if !(matches!(tk.kind, Kind::Clear | Kind::Fill)
                || (tk.kind == Kind::Place && tk.wrong))
            {
                continue;
            }
            if !self.t.inside(tk.x, tk.y, tk.z) {
                continue;
            }
            n += 1;
            top = top.max(tk.y);
            bottom = bottom.min(tk.y);
            x0 = x0.min(tk.x);
            x1 = x1.max(tk.x);
            z0 = z0.min(tk.z);
            z1 = z1.max(tk.z);
        }
        if n == 0 {
            return None;
        }
        self.pit_rounds += 1;
        let bx = PitBox {
            x0,
            x1,
            z0,
            z1,
            top,
            bottom,
        };
        let cols = ((x1 - x0 + 1) as f64 * (z1 - z0 + 1) as f64 / 25.0).floor() as usize;
        let lanes = 1usize.max((self.bots.len().max(1)).min(cols));
        let method = if std::env::var("BUILD_PIT_METHOD").ok().as_deref() == Some("rows") {
            "rows"
        } else {
            "sweep"
        };
        let imp = self.pit_factory.as_ref().map(|f| f(bx, lanes, method));
        let regions = imp.as_ref().map_or(0, |p| p.regions());
        self.pit_impl = imp;
        let at = self.ms();
        self.pit_phase = Some(PitPhase {
            box_: bx,
            done: false,
            stalled: false,
            cells: n,
            at,
            method: method.to_string(),
            lanes,
        });
        self.say(&format!(
            "clearing by the pit (round {}): {n} cells to dig in {x0}..{x1} x {z0}..{z1}, y {bottom}..{top} ({regions} regions, method {method})",
            self.pit_rounds
        ));
        self.pit_phase.as_ref()
    }
    /// `pitDone(why)`.
    pub fn pit_done(&mut self, why: &str) {
        let Some(p) = self.pit_phase.as_mut() else {
            return;
        };
        if p.done {
            return;
        }
        p.done = true;
        let at = p.at;
        self.stage = Stage::Survey;
        let pr = self
            .pit_impl
            .as_ref()
            .map_or("{}".to_string(), |p| p.progress());
        let s = js_round((self.ms() - at) / 1000.0);
        self.say(&format!(
            "clearing by the pit done ({why}) after {} s: {}",
            js::num_str(s),
            head(&pr, 300)
        ));
    }

    /// `_breakCycles(bot)`: support cycles of the blueprint get a scaffold in `via` first.
    pub fn break_cycles<B: JobBot>(&mut self, bot: &mut B) {
        let cycles: Vec<super::super::target::Cycle> = self.t.cycles().to_vec();
        for cy in cycles {
            let a = self.t.cell(cy.cell);
            let b = self.t.cell(cy.via);
            let (ka, kb) = (key(a[0], a[1], a[2]), key(b[0], b[1], b[2]));
            let (Some(ta), Some(tb)) = (self.task(&ka), self.task(&kb)) else {
                continue;
            };
            if ta.get().kind != Kind::Place || tb.get().kind != Kind::Place {
                continue;
            }
            let h = bot.seen(b[0], b[1], b[2]);
            if let Some(h) = h {
                if !S::is_air(&h.name) {
                    if self.f.ledger.has(c3(b)) {
                        self.del_task(&kb);
                        self.scaffold_for.set(kb.clone(), ka.clone());
                    }
                    continue;
                }
            }
            let mut s = Task::new(kb.clone(), Kind::Scaffold, -1, b);
            s.for_ = Some(ka.clone());
            s.cycle = Some(cy.via);
            self.set_task(&TaskRef::new(s));
            self.scaffold_for.set(kb.clone(), ka.clone());
            ta.get().wait_for = Some(kb.clone());
            self.inc("cycles");
            let an = S::bare(&self.t.state_of(cy.cell).name).to_string();
            let bn = S::bare(&self.t.state_of(cy.via).name).to_string();
            self.say(&format!("support cycle: {an} at {ka} goes against a temporary block in {kb} ({bn}'s cell), then {kb} gets its own block"));
        }
    }

    /// `_scaffoldServed(k, why)`: a scaffold's block stands (or it was parked).
    pub fn scaffold_served(&mut self, k: &str, why: &str) {
        let list: Vec<(String, String)> = self
            .scaffold_for
            .iter()
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
        for (sk, fk) in list {
            if fk != k || !self.scaffold_for.has(&sk) {
                continue;
            }
            self.scaffold_for.delete(&sk);
            if let Some(st) = self.task(&sk) {
                if st.get().kind == Kind::Scaffold && !self.claims.has(&sk) {
                    self.del_task(&sk);
                }
            }
            let Some((x, y, z)) = cell_of_key(&sk) else {
                continue;
            };
            if self.t.inside(x, y, z) && !self.t.is_air(self.t.idx(x, y, z)) && !self.has_task(&sk)
            {
                let nt = TaskRef::new(Task::new(
                    sk.clone(),
                    Kind::Place,
                    self.t.idx(x, y, z) as i64,
                    [x, y, z],
                ));
                self.set_task(&nt);
                self.push_bucket(&nt);
                self.say(&format!(
                    "support cycle: {sk} gets its own block now ({why})"
                ));
            }
            let at = self.ms();
            let mut rel = false;
            if let Some(e) = self.f.ledger.map.get_mut(&(x, y, z)) {
                if e.released.is_none() {
                    e.released = Some(Mark {
                        at,
                        why: Arc::from(why),
                    });
                    rel = true;
                }
            }
            if rel {
                self.f.ledger.n.released += 1.0;
            }
        }
    }

    /// `_floodsInto(e)`: the first box cell beside e that is not a full block of the blueprint, or None.
    pub fn floods_into(&self, e: Cell) -> Option<String> {
        for [dx, dy, dz] in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, -1, 0]] {
            let (x, y, z) = (e.0 + dx, e.1 + dy, e.2 + dz);
            if !self.t.inside(x, y, z) {
                continue;
            }
            let w = self.t.state_of(self.t.idx(x, y, z));
            if !facts::full(S::bare(&w.name)) {
                return Some(key(x, y, z));
            }
        }
        None
    }

    /// `_offerable(e)`.
    pub fn offerable(&self, e: &Entry) -> bool {
        if !TempLedger::due(e) || &*e.how == "fill" {
            return false;
        }
        let (x, y, z) = e.c;
        if self.t.inside(x, y, z) && !self.t.is_air(self.t.idx(x, y, z)) {
            let n = self
                .t
                .at(x, y, z)
                .map(|s| S::bare(&s.name).to_string())
                .unwrap_or_default();
            if !matches!(
                n.as_str(),
                "piston_head" | "moving_piston" | "nether_portal" | "end_portal" | "end_gateway"
            ) {
                return false;
            }
        }
        true
    }

    /// `_offerTemps(now, force)`.
    pub fn offer_temps(&mut self, now: f64, force: bool) {
        if !force && now - self.offer_at < 1000.0 {
            return;
        }
        self.offer_at = now;
        let es: Vec<(Cell, bool)> = self
            .f
            .ledger
            .list(|_| true)
            .iter()
            .map(|e| (e.c, self.offerable(e)))
            .collect();
        for (c, ok) in es {
            let k = key(c.0, c.1, c.2);
            if self.has_task(&k) || self.parked.has(&k) || !ok {
                continue;
            }
            let tk = TaskRef::new(Task::at(Kind::Untemp, -1, [c.0, c.1, c.2]));
            self.set_task(&tk);
            self.untemps.add(&tk);
        }
    }

    /// `reopen(c, name)`: a built block was dug: its cell is a place task again.
    pub fn reopen(&mut self, c: Cell, name: &str) -> bool {
        if !self.t.inside(c.0, c.1, c.2) {
            return false;
        }
        let i = self.t.idx(c.0, c.1, c.2);
        if self.t.is_air(i) {
            return false;
        }
        let k = key(c.0, c.1, c.2);
        if self.has_task(&k) || S::bare(&self.t.state_of(i).name) != S::bare(name) {
            return false;
        }
        self.parked.delete(&k);
        let tk = TaskRef::new(Task::new(k.clone(), Kind::Place, i as i64, [c.0, c.1, c.2]));
        self.set_task(&tk);
        self.push_bucket(&tk);
        let t = tk.snap();
        self.lowered(&t);
        self.inc("reopened");
        self.say(&format!(
            "a built {} at {k} was dug: a place task again",
            S::bare(name)
        ));
        true
    }

    /// (TASK-092, A2) A block update the crew saw: a cell of the blueprint that held its block and now holds air or a fluid (a fall, a
    /// burn, a push, a dig by someone else) is a place task again at once, not at the next survey; the place task waits for its support
    /// and its order like any other. Cells a machine moves (near a piston, slime or honey of the blueprint) are left to the survey.
    /// True when a task was made.
    pub fn repair(&mut self, c: Cell, old: &str, new: &str) -> bool {
        if self.wrapping || !self.t.inside(c.0, c.1, c.2) || self.f.ledger.has(c) {
            return false;
        }
        let want = S::bare(&self.t.state_of(self.t.idx(c.0, c.1, c.2)).name).to_string();
        if !repair_wanted(S::bare(old), S::bare(new), &want) {
            return false;
        }
        for dx in -REPAIR_NEAR..=REPAIR_NEAR {
            for dy in -REPAIR_NEAR..=REPAIR_NEAR {
                for dz in -REPAIR_NEAR..=REPAIR_NEAR {
                    let (x, y, z) = (c.0 + dx, c.1 + dy, c.2 + dz);
                    if self.t.inside(x, y, z)
                        && moves_blocks(S::bare(&self.t.state_of(self.t.idx(x, y, z)).name))
                    {
                        return false;
                    }
                }
            }
        }
        if self.reopen(c, old) {
            self.inc("repaired");
            return true;
        }
        false
    }

    /// `parkItems(items)`.
    pub fn park_items(&mut self, items: &[String]) {
        let mut n = 0;
        let list: Vec<TaskRef> = self.tasks.values().cloned().collect();
        for tr in list {
            let tk = tr.snap();
            let it = self.item_of(&tk);
            if tk.kind == Kind::Place
                && it.as_ref().is_some_and(|i| items.contains(i))
                && !self.claims.has(&tk.k)
            {
                self.parked.set(
                    tk.k.clone(),
                    format!("missing_item {}", it.unwrap_or_default()),
                );
                self.del_task(&tk.k);
                n += 1;
            }
        }
        if n > 0 {
            self.say(&format!(
                "parked {n} cells: the supply is out of {}",
                items.join(", ")
            ));
            self.frontier_now();
        }
    }

    /// `_afterFill(tk)`.
    pub fn after_fill(&mut self, tk: &Task) {
        if tk.i < 0 {
            return;
        }
        let wn = S::bare(&self.want(tk).name).to_string();
        let kind = if S::is_air(&wn) || S::is_fluid(&wn) {
            Kind::Clear
        } else {
            Kind::Place
        };
        let nt = TaskRef::new(Task::new(tk.k.clone(), kind, tk.i, tk.cell()));
        self.set_task(&nt);
        self.push_bucket(&nt);
    }
    /// `_park(tk, why)`.
    pub fn park(&mut self, tr: &TaskRef, why: &str) {
        let (k, kind) = {
            let t = tr.get();
            (t.k.clone(), t.kind)
        };
        if kind == Kind::Place {
            self.scaffold_served(&k, "its block was parked");
        }
        self.parked.set(k.clone(), why.to_string());
        let at = self.ms();
        self.parked_tk.set(k, (tr.clone(), at));
    }
    /// `_revive(now)`.
    pub fn revive(&mut self, now: f64) -> usize {
        if self.parked_tk.is_empty() || now - self.revive_at < 30000.0 {
            return 0;
        }
        self.revive_at = now;
        let mut n = 0;
        let list: Vec<(String, TaskRef, f64)> = self
            .parked_tk
            .iter()
            .map(|(k, (t, at))| (k.clone(), t.clone(), *at))
            .collect();
        for (k, tk, at) in list {
            if now - at < REVIVE_MS || self.has_task(&k) {
                continue;
            }
            if self
                .parked
                .get(&k)
                .is_some_and(|w| w.starts_with("out of stock: "))
            {
                continue;
            }
            let nr = self.revived.get(&k).copied().unwrap_or(0) + 1;
            if nr > REVIVE_MAX {
                continue;
            }
            self.revived.set(k.clone(), nr);
            self.unpark(&k, &tk);
            n += 1;
        }
        if n > 0 {
            self.say(&format!(
                "{n} parked cells are tried again (the crew had nothing ready)"
            ));
            self.frontier_now();
        }
        n
    }
    /// `_unpark(k, tk)`.
    pub fn unpark(&mut self, k: &str, tk: &TaskRef) {
        let ks = k.to_string();
        self.parked_tk.delete(&ks);
        self.parked.delete(&ks);
        self.fails.delete(&ks);
        self.no_stance.delete(&ks);
        self.cool.delete(&ks);
        self.skips.delete(&ks);
        // (JS: tasks.set(k, tk), whatever key the task object has)
        if let Some(c) = cell_of_key(k) {
            self.f.tasks.insert(c, tk.get().kind.name().to_string());
        }
        self.tasks.set(ks, tk.clone());
        self.push_bucket(tk);
        if tk.get().kind == Kind::Untemp {
            self.untemps.add(tk);
        }
    }

    /// `stock(out)`: items nobody has any more park their cells; items back bring them back. (parked, back)
    pub fn stock(&mut self, out: &OrdMap<String, ()>) -> (usize, usize) {
        if self.available.is_none() {
            return (0, 0);
        }
        let mut oos = self.out_of_stock.take().unwrap_or_default();
        if let Some(av) = self.available.as_mut() {
            for (it, _) in out.iter() {
                if av.has(it) {
                    av.delete(it);
                    oos.set(it.clone(), ());
                }
            }
            let back: Vec<String> = oos.keys().filter(|it| !out.has(it)).cloned().collect();
            for it in back {
                oos.delete(&it);
                av.set(it, ());
            }
        }
        self.out_of_stock = Some(oos);
        let (mut parked, mut back) = (0, 0);
        let list: Vec<(String, TaskRef)> = self
            .tasks
            .iter()
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        for (k, tr) in list {
            let tk = tr.snap();
            if tk.kind != Kind::Place || self.parked.has(&k) || self.claims.has(&k) {
                continue;
            }
            let Some(it) = self.item_of(&tk) else {
                continue;
            };
            if !self.out_of_stock.as_ref().is_some_and(|o| o.has(&it)) {
                continue;
            }
            self.park(&tr, &format!("out of stock: {it}"));
            self.del_task(&k);
            parked += 1;
        }
        let list: Vec<(String, TaskRef)> = self
            .parked_tk
            .iter()
            .map(|(k, (t, _))| (k.clone(), t.clone()))
            .collect();
        for (k, tr) in list {
            let why = self.parked.get(&k).cloned().unwrap_or_default();
            if !(why.starts_with("out of stock: ") || why.starts_with("missing_item "))
                || self.has_task(&k)
            {
                continue;
            }
            let Some(it) = self.item_of(&tr.snap()) else {
                continue;
            };
            if self.out_of_stock.as_ref().is_some_and(|o| o.has(&it))
                || !self.available.as_ref().is_some_and(|a| a.has(&it))
            {
                continue;
            }
            self.unpark(&k, &tr);
            back += 1;
        }
        if parked > 0 || back > 0 {
            self.frontier_now();
        }
        (parked, back)
    }

    /// `record(name)`: the bot's record over the last ten minutes.
    pub fn record(&mut self, name: &str) -> &mut Rec {
        let t = self.ms() - 600000.0;
        if !self.recs.has(&name.to_string()) {
            self.recs.set(name.to_string(), Rec::default());
        }
        let r = self.recs.get_mut(&name.to_string()).expect("set above");
        for a in [&mut r.ok, &mut r.bad, &mut r.empty] {
            while a.first().is_some_and(|v| *v < t) {
                a.remove(0);
            }
        }
        r
    }
    /// `merit(name)`.
    pub fn merit(&mut self, name: &str) -> f64 {
        let r = self.record(name);
        r.ok.len() as f64 - 2.0 * r.bad.len() as f64 - 20.0 * r.empty.len() as f64
    }
    /// `crewNeeds()`: {item: count of place tasks}, at most every 30 s.
    pub fn crew_needs(&mut self) -> Counts {
        let now = self.ms();
        if let Some((at, need)) = &self.cn {
            if now - at < 30000.0 {
                return need.clone();
            }
        }
        let mut need = Counts::new();
        for t in self.tasks.values() {
            let tk = t.get();
            if tk.kind != Kind::Place {
                continue;
            }
            if let Some(it) = self.item_of(&tk) {
                bump(&mut need, &it, 1.0);
            }
        }
        self.cn = Some((self.ms(), need.clone()));
        need
    }
    /// `release(name, tasks)`.
    pub fn release(&mut self, name: &str, tasks: &[Task]) {
        for tk in tasks {
            if self.claims.get(&tk.k).is_some_and(|n| n == name) {
                self.claim_del(&tk.k);
            }
        }
    }
    /// `leave(name)`.
    pub fn leave(&mut self, name: &str) {
        let ks: Vec<String> = self
            .claims
            .iter()
            .filter(|(_, n)| *n == name)
            .map(|(k, _)| k.clone())
            .collect();
        for k in ks {
            self.claim_del(&k);
        }
        self.bot_del(name);
    }
    /// `_lowered(tk)`.
    pub fn lowered(&mut self, tk: &Task) {
        if tk.kind.placing() {
            self.front_dirty = true;
        }
        let y = tk.y as f64;
        if y == self.frontier || y == self.clear_top {
            self.frontier_now();
        }
    }

    /// `exhausted()`: nothing left in the current stage: time for a survey.
    pub fn exhausted(&mut self) -> bool {
        if self.stage == Stage::Survey {
            return true;
        }
        if self.stage == Stage::Settle {
            return self.ms() >= self.settle_at;
        }
        if !self.claims.is_empty() {
            return false;
        }
        let now = self.ms();
        let np = noprogress_ms();
        let quiet = now - self.ok_at.max(self.survey_at).max(self.started) > np;
        let mut open: Vec<TaskRef> = Vec::new();
        for tr in self.tasks.values() {
            let tk = tr.get();
            if tk.stage() != self.stage || self.parked.has(&tk.k) {
                continue;
            }
            if tk.kind == Kind::Scaffold && tk.for_.as_ref().is_some_and(|f| !self.has_task(f)) {
                continue;
            }
            if !quiet {
                return false;
            }
            open.push(tr.clone());
        }
        if !open.is_empty() {
            if !self.quiet_logged {
                self.quiet_logged = true;
                self.say(&format!(
                    "no progress for {} s with {} tasks left in {} and none claimed: surveyed again",
                    js::num_str(js_round(np / 1000.0)),
                    self.tasks.len(),
                    self.stage.name()
                ));
            }
            let pit_running = self.pit_phase.as_ref().is_some_and(|p| !p.done);
            if open.len() <= QUIET_TAIL && self.stage != Stage::Prepare && !pit_running {
                self.quiet_tail(&open, now);
            }
        }
        true
    }

    /// `_quietTail(open, now)`.
    fn quiet_tail(&mut self, open: &[TaskRef], now: f64) {
        if !self.parked.is_empty() && self.rounds < ROUNDS {
            self.rounds += 1;
            self.say(&format!(
                "round {} (the crew quiet with {} cells left waiting): {} parked cells are tried again",
                self.rounds + 1,
                open.len(),
                self.parked.len()
            ));
            self.revived.clear();
            let list: Vec<(String, TaskRef)> = self
                .parked_tk
                .iter()
                .map(|(k, (t, _))| (k.clone(), t.clone()))
                .collect();
            for (k, tk) in list {
                if !self
                    .parked
                    .get(&k)
                    .is_some_and(|w| w.starts_with("out of stock: "))
                {
                    self.unpark(&k, &tk);
                }
            }
            let ks: Vec<String> = self.parked.keys().cloned().collect();
            for k in ks {
                if !self
                    .parked
                    .get(&k)
                    .is_some_and(|w| w.starts_with("out of stock: "))
                {
                    self.parked.delete(&k);
                }
            }
            self.fails.clear();
            self.cool.clear();
        } else {
            for tr in open {
                let k = tr.get().k.clone();
                self.park(
                    tr,
                    &format!("waited with the crew quiet (round {})", self.rounds + 1),
                );
                self.del_task(&k);
            }
            self.say(&format!(
                "the crew quiet, the end rounds used: {} waiting cells parked, the stage can end",
                open.len()
            ));
        }
        self.ok_at = now;
        self.quiet_logged = false;
        self.frontier_now();
    }

    // ---- sectors ------------------------------------------------------------------------------------------------------------------

    /// `sectorNeeds(name)`: what the bot's area needs ({item: count}), at most every 30 s per bot.
    pub fn sector_needs(&mut self, name: &str) -> Counts {
        let now = self.ms();
        if let Some((at, need)) = self.sn.get(&name.to_string()) {
            if now - at < 30000.0 {
                return need.clone();
            }
        }
        let sec = self.sector_of(name);
        // (TASK-092, A1) with tours the bill of one tour in the bot's area: its lowest cells, as many as a tour carries
        if let Some(a) = self.tour_area(name) {
            let mut need = Counts::new();
            let cells: Vec<Cell> = self
                .tasks
                .values()
                .filter_map(|t| {
                    let tk = t.get();
                    (tk.kind == Kind::Place && a.has(tk.x, tk.y, tk.z))
                        .then_some((tk.x, tk.y, tk.z))
                })
                .collect();
            for c in super::tour::tour_take(cells, super::tour::tour_cells()) {
                if let Some(tr) = self.task(&key(c.0, c.1, c.2)) {
                    let tk = tr.snap();
                    self.add_needs(&mut need, &tk, &|_| false);
                }
            }
            self.sn.set(name.to_string(), (now, need.clone()));
            return need;
        }
        let mut need = Counts::new();
        let list: Vec<Task> = self.tasks.values().map(|t| t.snap()).collect();
        for tk in list {
            if tk.kind != Kind::Place
                || tk.x < sec.x0
                || tk.x > sec.x1
                || tk.z < sec.z0
                || tk.z > sec.z1
            {
                continue;
            }
            self.add_needs(&mut need, &tk, &|_| false);
        }
        self.sn.set(name.to_string(), (now, need.clone()));
        need
    }

    /// `reachKnown(name, f)`: Some(None) = false, Some(Some(cost)), None = not known.
    pub fn reach_known(&self, name: &str, f: Cell) -> Option<Option<f64>> {
        let m = self.known.get(&name.to_string())?;
        let (cost, until) = m.get(&f)?;
        if *until < self.ms() {
            return None;
        }
        Some(*cost)
    }
    /// `setReach(name, f, cost)`.
    pub fn set_reach(&mut self, name: &str, f: Cell, cost: Option<f64>) {
        let until = self.ms() + 60000.0;
        if !self.known.has(&name.to_string()) {
            self.known.set(name.to_string(), OrdMap::new());
        }
        if let Some(s) = self.known.get_mut(&name.to_string()) {
            if s.len() > 4000 {
                s.clear();
            }
            s.set(f, (cost, until));
        }
    }
    /// `avoid(name, f)`: not offered to it again for three minutes.
    pub fn avoid(&mut self, name: &str, f: Cell) {
        let until = self.ms() + 180000.0;
        if !self.bad.has(&name.to_string()) {
            self.bad.set(name.to_string(), OrdMap::new());
        }
        if let Some(s) = self.bad.get_mut(&name.to_string()) {
            s.set(f, until);
        }
    }

    /// `sectorOf(name)`: the bot's area.
    pub fn sector_of(&mut self, name: &str) -> Part {
        let n = self
            .bots
            .len()
            .max(
                self.sector.len()
                    + if self.sector.has(&name.to_string()) {
                        0
                    } else {
                        1
                    },
            )
            .max(1);
        if self.parts.as_ref().is_none_or(|p| p.0.len() < n) {
            self.plan_sectors(n);
        }
        let nparts = self.parts.as_ref().map_or(0, |p| p.0.len());
        if !self.sector.has(&name.to_string()) {
            let used: HashSet<usize> = self.sector.values().copied().collect();
            let pick = (0..nparts)
                .find(|i| !used.contains(i))
                .unwrap_or(if nparts > 0 {
                    self.sector.len() % nparts
                } else {
                    0
                });
            self.sector.set(name.to_string(), pick);
        }
        let i = self.sector.get(&name.to_string()).copied().unwrap_or(0);
        self.parts
            .as_ref()
            .and_then(|p| p.0.get(i).cloned())
            .unwrap_or(Part {
                x0: 0,
                x1: -1,
                z0: 0,
                z1: -1,
                work: 0.0,
            })
    }
    /// `sectorAt(x, z)`: the area of a column, -1 outside the box.
    pub fn sector_at(&self, x: i32, z: i32) -> i32 {
        let Some((nx, nz, at)) = &self.tile_sec else {
            return -1;
        };
        let tx = (x - self.t.bx[0]).div_euclid(TILE);
        let tz = (z - self.t.bx[2]).div_euclid(TILE);
        if tx < 0 || tz < 0 || tx >= *nx || tz >= *nz {
            -1
        } else {
            at[(tx + tz * nx) as usize]
        }
    }
    /// `_planSectors(n)`: the ground plan cut (k-d) into n areas of about equal work.
    pub fn plan_sectors(&mut self, n: usize) {
        let (bx, bz, sx, sz) = (self.t.bx[0], self.t.bx[2], self.t.size[0], self.t.size[2]);
        let nx = (sx as f64 / TILE as f64).ceil() as i32;
        let nz = (sz as f64 / TILE as f64).ceil() as i32;
        let mut w = vec![0f64; (nx * nz).max(0) as usize];
        for t in self.tasks.values() {
            let tk = t.get();
            if !self.t.inside(tk.x, tk.y, tk.z) {
                continue;
            }
            let i = ((tk.x - bx).div_euclid(TILE) + (tk.z - bz).div_euclid(TILE) * nx) as usize;
            w[i] += match tk.kind {
                Kind::Place | Kind::Fix => 1.0,
                Kind::Clear => 0.25,
                _ => 0.0,
            };
        }
        let uniform = !w.iter().any(|v| *v > 0.0);
        if uniform {
            w.iter_mut().for_each(|v| *v = 1.0);
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut at = vec![-1i32; w.len()];
        let ctx = Cut {
            w: &w,
            nx,
            bx,
            bz,
            sx,
            sz,
        };
        ctx.cut(0, nx - 1, 0, nz - 1, n, &mut parts, &mut at);
        let line: Vec<String> = parts
            .iter()
            .map(|p| {
                format!(
                    "{}..{}/{}..{} ({})",
                    p.x0,
                    p.x1,
                    p.z0,
                    p.z1,
                    js::num_str(js_round(p.work))
                )
            })
            .collect();
        self.parts = Some((parts, uniform));
        self.tile_sec = Some((nx, nz, at));
        self.say(&format!("areas for {n} bots: {}", line.join(", ")));
    }
}

struct Cut<'a> {
    w: &'a [f64],
    nx: i32,
    bx: i32,
    bz: i32,
    sx: i32,
    sz: i32,
}
impl Cut<'_> {
    fn sum(&self, x0: i32, x1: i32, z0: i32, z1: i32) -> f64 {
        let mut t = 0.0;
        for z in z0..=z1 {
            for x in x0..=x1 {
                t += self.w[(x + z * self.nx) as usize];
            }
        }
        t
    }
    #[allow(clippy::too_many_arguments)]
    fn leaf(
        &self,
        x0: i32,
        x1: i32,
        z0: i32,
        z1: i32,
        xe: i32,
        ze: i32,
        work: f64,
        parts: &mut Vec<Part>,
        at: &mut [i32],
    ) {
        for z in z0..=z1 {
            for x in x0..=x1 {
                at[(x + z * self.nx) as usize] = parts.len() as i32;
            }
        }
        parts.push(Part {
            x0: self.bx + x0 * TILE,
            x1: xe,
            z0: self.bz + z0 * TILE,
            z1: ze,
            work,
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn cut(
        &self,
        x0: i32,
        x1: i32,
        z0: i32,
        z1: i32,
        k: usize,
        parts: &mut Vec<Part>,
        at: &mut [i32],
    ) {
        if k <= 1 || (x0 == x1 && z0 == z1) {
            let xe = (self.bx + self.sx - 1).min(self.bx + (x1 + 1) * TILE - 1);
            let ze = (self.bz + self.sz - 1).min(self.bz + (z1 + 1) * TILE - 1);
            let work = self.sum(x0, x1, z0, z1);
            self.leaf(x0, x1, z0, z1, xe, ze, work, parts, at);
            return;
        }
        let kl = k / 2;
        let s = self.sum(x0, x1, z0, z1);
        let total = if s == 0.0 { 1.0 } else { s };
        let frac = kl as f64 / k as f64;
        let mut best: Option<(bool, i32, f64)> = None;
        let axes: [bool; 2] = if x1 - x0 >= z1 - z0 {
            [true, false]
        } else {
            [false, true]
        };
        for ax in axes {
            let (lo, hi) = if ax { (x0, x1) } else { (z0, z1) };
            if hi == lo {
                continue;
            }
            let mut left = 0.0;
            for i in lo..hi {
                left += if ax {
                    self.sum(i, i, z0, z1)
                } else {
                    self.sum(x0, x1, i, i)
                };
                let mut across = 0.0;
                if ax {
                    for z in z0..=z1 {
                        across += self.w[(i + z * self.nx) as usize]
                            .min(self.w[(i + 1 + z * self.nx) as usize]);
                    }
                } else {
                    for x in x0..=x1 {
                        across += self.w[(x + i * self.nx) as usize]
                            .min(self.w[(x + (i + 1) * self.nx) as usize]);
                    }
                }
                let score = (left / total - frac).abs() * 4.0 + across / total;
                if best.is_none_or(|b| score < b.2) {
                    best = Some((ax, i, score));
                }
            }
            if best.is_some() {
                break;
            }
        }
        let Some((ax, i, _)) = best else {
            self.leaf(
                x0,
                x1,
                z0,
                z1,
                self.bx + self.sx - 1,
                self.bz + self.sz - 1,
                total,
                parts,
                at,
            );
            return;
        };
        if ax {
            self.cut(x0, i, z0, z1, kl, parts, at);
            self.cut(i + 1, x1, z0, z1, k - kl, parts, at);
        } else {
            self.cut(x0, x1, z0, i, kl, parts, at);
            self.cut(x0, x1, i + 1, z1, k - kl, parts, at);
        }
    }
}

/// job.js `wetAround(bot, c)`: a fluid in one of the six cells around c.
pub fn wet_around<B: JobBot>(bot: &mut B, c: Cell) -> bool {
    for [dx, dy, dz] in [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 0, 1],
        [0, 0, -1],
        [0, 1, 0],
        [0, -1, 0],
    ] {
        if bot
            .seen(c.0 + dx, c.1 + dy, c.2 + dz)
            .is_some_and(|h| wet(&h))
        {
            return true;
        }
    }
    false
}

/// (TASK-092, A2) Cells this near a block that moves others are not repaired on a block update.
const REPAIR_NEAR: i32 = 2;

/// (A2) A block that moves its neighbours (pistons and what they drag).
pub fn moves_blocks(n: &str) -> bool {
    matches!(
        n,
        "piston"
            | "sticky_piston"
            | "piston_head"
            | "moving_piston"
            | "slime_block"
            | "honey_block"
    )
}

/// (A2) Does the update `old` -> `new` of a cell whose blueprint block is `want` call for a repair: it held its block and lost it to
/// air or a fluid.
pub fn repair_wanted(old: &str, new: &str, want: &str) -> bool {
    !S::is_air(want)
        && old == want
        && old != new
        && !moves_blocks(want)
        && (S::is_air(new) || matches!(new, "water" | "lava"))
}

#[cfg(test)]
mod a2_tests {
    use super::{moves_blocks, repair_wanted};

    #[test]
    fn repair_only_a_lost_block() {
        assert!(repair_wanted("sand", "air", "sand"));
        assert!(repair_wanted("observer", "water", "observer"));
        assert!(!repair_wanted("sand", "air", "air"));
        assert!(!repair_wanted("dirt", "air", "sand"));
        assert!(!repair_wanted("sand", "sand", "sand"));
        assert!(!repair_wanted("sand", "stone", "sand"));
        assert!(!repair_wanted("slime_block", "air", "slime_block"));
        assert!(moves_blocks("sticky_piston") && !moves_blocks("observer"));
    }
}
