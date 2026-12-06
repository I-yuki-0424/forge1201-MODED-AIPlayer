//! job.js: what may be done now (ready, the window, the machine rule, the stage's tail, the portals' early lighting, why a task waits,
//! the leftovers), the scaffolds and dig-outs a cell gets when no stance reaches it, and the cells a station must not take.

use super::*;

/// survey.js `WATERY`.
fn watery(n: &str) -> bool {
    matches!(
        n,
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column"
    )
}
/// job.js `_unblock`'s kept blocks: /(chest|barrel|shulker_box|hopper|furnace|dropper|dispenser|_bed|piston|piston_head)$/
fn kept_block(n: &str) -> bool {
    [
        "chest",
        "barrel",
        "shulker_box",
        "hopper",
        "furnace",
        "dropper",
        "dispenser",
        "_bed",
        "piston",
        "piston_head",
    ]
    .iter()
    .any(|s| n.ends_with(s))
}

/// A claim's stance candidate (`cands` of claim: {f, standing, dug, reach, score}).
#[derive(Clone, Debug)]
pub struct Cand {
    pub f: Cell,
    pub standing: bool,
    pub dug: bool,
    pub reach: Vec<TaskRef>,
    pub score: f64,
    /// what the stance's pillar costs (0 standing; TASK-092: weighed against its batch when the station is chosen)
    pub tall: f64,
}

/// `standBlocked(name)`'s answer: the cells a station must not take.
pub struct Blocked {
    busy: HashSet<Cell>,
    late: bool,
    t: Arc<Target>,
}
impl Blocked {
    pub fn at(&self, x: i32, y: i32, z: i32) -> bool {
        if self.busy.contains(&(x, y, z)) {
            return true;
        }
        if !self.late || !self.t.inside(x, y, z) {
            return false;
        }
        !self.t.is_air(self.t.idx(x, y, z))
    }
}

/// `leftover(bot)`'s answer.
#[derive(Clone, Debug, Default)]
pub struct Leftover {
    pub n: usize,
    pub by_why: Counts,
    pub cells: Vec<Json>,
}

impl BuildJob {
    /// `ready(tk, bot, now, pending, soft)`: is task `tk` ready in `bot`'s view of the world? (`pending`: cells this bot has just sent a
    /// placement for and not read back yet: they count as standing.)
    pub fn ready<B: JobBot>(
        &mut self,
        tr: &TaskRef,
        bot: &mut B,
        now: f64,
        pending: Option<&HashSet<String>>,
        soft: bool,
    ) -> bool {
        let tk = tr.snap();
        if self.parked.has(&tk.k) || self.cool.get(&tk.k).copied().unwrap_or(0.0) > now {
            return false;
        }
        if tk.kind == Kind::Place && self.rail_hold.contains(&tk.k) {
            return false;
        }
        if tk.kind == Kind::Untemp {
            let up = key(tk.x, tk.y + 1, tk.z);
            if self.task(&up).is_some_and(|u| u.get().kind == Kind::Untemp) {
                return false;
            }
            if tk.convert {
                return true;
            }
            let c = tk_cell(&tk);
            let wet_ok = |j: &BuildJob| j.f.ledger.get(c).is_some_and(|e| e.wet_ok);
            if stage::wet_around(bot, c) && !wet_ok(self) && (self.wrapping || self.endgame) {
                tr.get().convert = true;
                return true;
            }
            if stage::wet_around(bot, c) && !wet_ok(self) {
                self.f.ledger.keep(c, "holds a fluid back");
                if self.live(tr) {
                    self.del_task(&tk.k);
                }
                self.untemps.delete(tr);
                return false;
            }
            return true;
        }
        if tk.stage() != self.stage
            && !tk.after.is_some_and(|a| a.stage() == self.stage)
            && !self.lights_early(&tk, bot)
        {
            return false;
        }
        if tk.kind.placing()
            && !self.relaxed
            && !self.few_left(now)
            && self.machine_waits(tr, now).is_some()
        {
            return false;
        }
        if tk.kind == Kind::Place && self.raised_column(tk.x, tk.y, tk.z) {
            return false;
        }
        if self.relaxed {
            return !(tk.kind == Kind::Clear
                && N5W.iter().any(|[dx, dy, dz]| {
                    bot.seen(tk.x + dx, tk.y + dy, tk.z + dz)
                        .is_some_and(|h| wet(&h))
                }));
        }
        if tk.kind == Kind::Scaffold {
            return true;
        }
        if tk.kind == Kind::Clear {
            if self.scaffold_for.has(&tk.k) {
                return false;
            }
            for [dx, dy, dz] in N5W {
                if bot
                    .seen(tk.x + dx, tk.y + dy, tk.z + dz)
                    .is_some_and(|h| wet(&h))
                {
                    return false;
                }
            }
            return true;
        }
        if tk.kind.placing() {
            if tk.kind == Kind::Place && self.closes_unfilled(&tk, bot) {
                return false;
            }
            if let Some(w) = &tk.wait_for {
                if let Some(wt) = self.task(w) {
                    if !self.parked.has(w) && !self.rests_on(&wt.snap(), &tk) {
                        return false;
                    }
                }
            }
            if tk.y as f64 > self.top_at(tk.x, tk.y, tk.z) {
                return false;
            }
            let r = self.recipe(&tk);
            if tk.kind == Kind::Place {
                // TASK-090: a gravity block over a parked support falls (sand under the CI sample's tripwire was lost three times)
                let grav = self
                    .t
                    .at(tk.x, tk.y, tk.z)
                    .is_some_and(|w| crate::build::rules::gravity(S::bare(&w.name)));
                if let Some(r) = r {
                    for d in &r.deps {
                        let (x, y, z) = (tk.x + d[0], tk.y + d[1], tk.z + d[2]);
                        let k = key(x, y, z);
                        if pending.is_some_and(|p| p.contains(&k)) {
                            continue;
                        }
                        if self.parked.has(&k) && !(grav && *d == [0, -1, 0]) {
                            continue;
                        }
                        let want = self.t.at(x, y, z).cloned();
                        let h = bot.seen(x, y, z);
                        let right = matches!((&want, &h), (Some(w), Some(h)) if S::matches(w, h));
                        if !right {
                            // (JS `r.soft.includes(d)`: the same array object; rules.js pushes the watched cell to both)
                            if r.soft.as_ref().is_some_and(|s| s.contains(d)) && !soft {
                                let dt = self.task(&k);
                                let ok = match dt {
                                    None => false,
                                    Some(dt) => self.ready(&dt, bot, now, pending, true),
                                };
                                if !ok {
                                    continue;
                                }
                            }
                            return false;
                        }
                    }
                }
            }
            return true;
        }
        true
    }

    /// `win()`: the window of layers over the frontier that may be placed now.
    pub fn win(&self) -> f64 {
        if self.win_boost > self.ms() {
            (self.o.window + 3) as f64
        } else {
            self.o.window as f64
        }
    }

    /// A cell of a scaffolding column above its foot (raised by clicking the foot, `drive::column`).
    pub fn raised_column(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.col_cells.is_none() {
            let mut s = HashSet::new();
            for c in crate::build::drive::column::columns(&self.t) {
                for y in c.y0 + 1..=c.y1 {
                    s.insert((c.x, y, c.z));
                }
            }
            self.col_cells = Some(s);
        }
        self.col_cells
            .as_ref()
            .is_some_and(|s| s.contains(&(x, y, z)))
    }

    /// `topAt(x, z)`: the highest layer that may be placed now at column (x, z).
    pub fn top_at(&mut self, x: i32, y: i32, z: i32) -> f64 {
        if self.front_dirty && self.ms() - self.front_at > 1500.0 {
            self.frontier_now();
        }
        if let (Some(b), Some((nx, nz, _))) = (self.band_of(y), &self.local) {
            let tx = (x - self.t.bx[0]).div_euclid(TILE);
            let tz = (z - self.t.bx[2]).div_euclid(TILE);
            if tx < 0 || tz < 0 || tx >= *nx || tz >= *nz {
                return f64::INFINITY;
            }
            if let Some(low) = self.band_low.get(b) {
                return low[(tx + tz * nx) as usize] + self.win();
            }
        }
        let Some((nx, nz, low)) = &self.local else {
            return self.frontier + self.win();
        };
        let tx = (x - self.t.bx[0]).div_euclid(TILE);
        let tz = (z - self.t.bx[2]).div_euclid(TILE);
        if tx < 0 || tz < 0 || tx >= *nx || tz >= *nz {
            return f64::INFINITY;
        }
        let v = low[(tx + tz * nx) as usize];
        v + self.win()
    }

    /// `_unblock(bot, name, seed, cands)`: a closed-in place task gets a built neighbour dug out (and put back after it). True when one was added.
    pub fn unblock<B: JobBot>(
        &mut self,
        bot: &mut B,
        name: &str,
        seed: &TaskRef,
        cands: &[Cand],
    ) -> bool {
        let sd = seed.snap();
        if sd.kind != Kind::Place
            || std::env::var("BUILD_UNBLOCK").ok().as_deref() == Some("0")
            || cands.is_empty()
        {
            return false;
        }
        if self.unblocks.has(&sd.k) {
            return false;
        }
        self.unblocks.set(sd.k.clone(), None);
        let _ = name;
        let dirs = [
            [0, 1, 0],
            [0, -1, 0],
            [1, 0, 0],
            [-1, 0, 0],
            [0, 0, 1],
            [0, 0, -1],
        ];
        let mut why: Vec<String> = Vec::new();
        for [dx, dy, dz] in dirs {
            let c = (sd.x + dx, sd.y + dy, sd.z + dz);
            let k = key(c.0, c.1, c.2);
            if !self.t.inside(c.0, c.1, c.2)
                || self.has_task(&k)
                || self.parked.has(&k)
                || self.claims.has(&k)
            {
                continue;
            }
            let i = self.t.idx(c.0, c.1, c.2);
            if self.t.is_air(i) {
                continue;
            }
            let want = self.t.at(c.0, c.1, c.2).cloned();
            let h = bot.seen(c.0, c.1, c.2);
            let (Some(want), Some(h)) = (want, h) else {
                continue;
            };
            if !S::matches(&want, &h) {
                continue;
            }
            let hb = S::bare(&h.name).to_string();
            if kept_block(&h.name) {
                why.push(format!("{hb}: kept"));
                continue;
            }
            let rests = dirs.iter().any(|[ex, ey, ez]| {
                let n = (c.0 + ex, c.1 + ey, c.2 + ez);
                if !self.t.inside(n.0, n.1, n.2) {
                    return false;
                }
                let ni = self.t.idx(n.0, n.1, n.2);
                let hn = bot.seen(n.0, n.1, n.2);
                if hn.as_ref().is_some_and(|hn| hn.name == "observer") {
                    return true;
                }
                let Some(r) = self.t.recipe_at(ni) else {
                    return false;
                };
                r.deps
                    .iter()
                    .any(|d| n.0 + d[0] == c.0 && n.1 + d[1] == c.1 && n.2 + d[2] == c.2)
                    && hn.as_ref().is_some_and(|hn| !S::is_air(&hn.name))
            });
            if rests {
                why.push(format!("{hb}: holds or is watched"));
                continue;
            }
            let opens = cands.iter().take(8).any(|cd| {
                let mut w = self.world_over(
                    if cd.standing { None } else { Some(cd.f) },
                    if cd.dug { Some(cd.f) } else { None },
                );
                w.insert(c, OBlock::air());
                self.way(bot, &w, &sd, Stance::at(cd.f), true).is_some()
            });
            if !opens {
                why.push(format!("{hb}: opens no click"));
                continue;
            }
            let Some(item) = self.t.recipe_at(i).and_then(|r| r.item.clone()) else {
                continue;
            };
            let by = bot.crew_get_back(&h.name, &item);
            let spare = self.spare_of(&item);
            if by.is_empty() && spare < 1.0 {
                let gb = match bot.get_back(&h.name, &item) {
                    Ok(()) => "undefined".to_string(),
                    Err(w) => w,
                };
                why.push(format!("{hb}: {gb}, no spare {item}"));
                continue;
            }
            let mut t = Task::new(k.clone(), Kind::Clear, i as i64, [c.0, c.1, c.2]);
            t.after = Some(Kind::Place);
            t.wait_for = Some(sd.k.clone());
            t.unblock = Some(sd.k.clone());
            t.dig_by = if by.is_empty() {
                None
            } else {
                Some(by.clone())
            };
            t.loses = if by.is_empty() {
                Some(item.clone())
            } else {
                None
            };
            let tr = TaskRef::new(t);
            self.set_task(&tr);
            self.push_bucket(&tr);
            self.unblocks.set(sd.k.clone(), Some(k.clone()));
            self.no_stance.delete(&sd.k);
            self.inc("unblocks");
            if by.is_empty() {
                let l = self.lost.get(&item).copied().unwrap_or(0.0);
                self.lost.set(item.clone(), l + 1.0);
            }
            let wn = S::bare(&self.want(&sd).name).to_string();
            self.say(&format!(
                "unblock: {hb} at {k} is dug out for the closed-in {wn} at {} and put back after it ({})",
                sd.k,
                if by.is_empty() {
                    format!("not got back: one of the {} spare {item}", js::num_str(spare))
                } else {
                    format!("got back by {}", by.join(", "))
                }
            ));
            return true;
        }
        if !why.is_empty() {
            let wn = S::bare(&self.want(&sd).name).to_string();
            self.say(&format!(
                "unblock: nothing to dig out for {wn} at {} ({})",
                sd.k,
                why.join("; ")
            ));
        }
        false
    }

    /// `spareOf(item)`: the supply's items beyond the blueprint's need, less those lost by dig-outs.
    pub fn spare_of(&self, item: &str) -> f64 {
        let tot = self
            .supply
            .as_ref()
            .and_then(|s| s.totals.get(&item.to_string()).copied())
            .filter(|v| *v != 0.0 && !v.is_nan())
            .unwrap_or(0.0);
        let need = self
            .t
            .item_count(item)
            .filter(|v| *v != 0.0 && !v.is_nan())
            .unwrap_or(0.0);
        let lost = self
            .lost
            .get(&item.to_string())
            .copied()
            .filter(|v| *v != 0.0)
            .unwrap_or(0.0);
        tot - need - lost
    }

    /// `_restsOn(a, b)`: does the block of place task a need the cell of b?
    pub fn rests_on(&self, a: &Task, b: &Task) -> bool {
        let r = if a.i >= 0 { self.recipe(a) } else { None };
        r.is_some_and(|r| {
            r.deps
                .iter()
                .any(|d| a.x + d[0] == b.x && a.y + d[1] == b.y && a.z + d[2] == b.z)
        })
    }

    /// `_scaffoldFor(tk)`: a scaffold task beside tk in a cell that ends up empty (or a wait for the block over it).
    pub fn scaffold_for_task(&mut self, tr: &TaskRef) -> bool {
        let tk = tr.snap();
        let sup: Option<Vec<[i32; 3]>> = if tk.i >= 0 {
            self.t.supports_of(tk.i as usize).map(|s| s.to_vec())
        } else {
            None
        };
        if let Some(sup) = &sup {
            // (TASK-090) under the feet only when a body can stand on the block over it: the cell over that one ends empty
            let stand_over = !self.t.inside(tk.x, tk.y + 2, tk.z)
                || self.t.is_air(self.t.idx(tk.x, tk.y + 2, tk.z));
            if stand_over
                && sup
                    .iter()
                    .any(|[x, y, z]| *x == tk.x && *y == tk.y + 1 && *z == tk.z)
            {
                let ak = key(tk.x, tk.y + 1, tk.z);
                if let Some(at) = self.task(&ak) {
                    let a = at.snap();
                    if a.kind == Kind::Place && !self.parked.has(&ak) && !self.rests_on(&a, &tk) {
                        tr.get().wait_for = Some(ak.clone());
                        let (wn, an) = (
                            S::bare(&self.want(&tk).name).to_string(),
                            S::bare(&self.want(&a).name).to_string(),
                        );
                        self.say(&format!("{wn} at {} waits for the block over it ({an}), then goes in under the feet", tk.k));
                        return true;
                    }
                }
            }
        }
        let dirs: Vec<[i32; 3]> = match &sup {
            Some(sup) => {
                let mut d: Vec<[i32; 3]> = sup
                    .iter()
                    .map(|[x, y, z]| [x - tk.x, y - tk.y, z - tk.z])
                    .collect();
                let rank = |v: &[i32; 3]| {
                    if v[1] < 0 {
                        0
                    } else if v[1] > 0 {
                        1
                    } else {
                        2
                    }
                };
                d.sort_by_key(rank);
                d
            }
            None => vec![
                [0, -1, 0],
                [1, 0, 0],
                [-1, 0, 0],
                [0, 0, 1],
                [0, 0, -1],
                [0, 1, 0],
            ],
        };
        for [dx, dy, dz] in dirs {
            let c = (tk.x + dx, tk.y + dy, tk.z + dz);
            let k = key(c.0, c.1, c.2);
            if self.parked.has(&k) {
                continue;
            }
            if let Some(q) = self.task(&k) {
                if q.get().kind == Kind::Scaffold {
                    return false;
                }
                continue;
            }
            if self.t.inside(c.0, c.1, c.2) && !self.t.is_air(self.t.idx(c.0, c.1, c.2)) {
                continue;
            }
            let t = self.t.clone();
            let mut planned = |a: i32, b: i32, cc: i32| {
                if t.inside(a, b, cc) {
                    Some(S::bare(&t.state_of(t.idx(a, b, cc)).name).to_string())
                } else {
                    None
                }
            };
            if facts::touches_shape(&mut planned, c.0, c.1, c.2).is_some() {
                continue;
            }
            let mut s = Task::new(k.clone(), Kind::Scaffold, -1, [c.0, c.1, c.2]);
            s.for_ = Some(tk.k.clone());
            let sr = TaskRef::new(s);
            self.set_task(&sr);
            self.scaffold_for.set(k.clone(), tk.k.clone());
            self.push_bucket(&sr);
            let wn = S::bare(&self.want(&tk).name).to_string();
            self.say(&format!(
                "scaffold at {k} for {} {} ({wn})",
                tk.kind.name(),
                tk.k
            ));
            return true;
        }
        false
    }

    /// `_already(tk, bot)`: is the cell already what the task would make it?
    pub fn already<B: JobBot>(&self, tk: &Task, bot: &mut B) -> bool {
        let Some(h) = bot.seen(tk.x, tk.y, tk.z) else {
            return false;
        };
        match tk.kind {
            Kind::Clear | Kind::Untemp => S::is_air(&h.name) && tk.after.is_none(),
            Kind::Seal | Kind::Fill => {
                h.name != "water"
                    && h.name != "lava"
                    && h.prop("waterlogged") != Some("true")
                    && !watery(&h.name)
            }
            Kind::Place if tk.i >= 0 => S::matches(&self.want(tk), &h),
            _ => false,
        }
    }

    /// `_fewLeft(now)`: the place stage's tail (under FEW_LEFT place tasks for FEW_MS); counted at most every 10 s.
    pub fn few_left(&mut self, now: f64) -> bool {
        if self.stage != Stage::Place {
            return false;
        }
        let (mut at, mut n, mut since) = self.few.unwrap_or((0.0, usize::MAX, 0.0));
        if now - at > 10000.0 {
            at = now;
            let mut c = 0;
            for t in self.tasks.values() {
                if t.get().kind == Kind::Place {
                    c += 1;
                    if c >= FEW_LEFT {
                        break;
                    }
                }
            }
            n = c;
            if n >= FEW_LEFT {
                since = 0.0;
            } else if since == 0.0 {
                since = now;
            }
        }
        self.few = Some((at, n, since));
        n < FEW_LEFT && since != 0.0 && now - since >= FEW_MS
    }

    /// `_lightsEarly(tk, bot)`: a portal whose frame stands is lit in the place stage.
    pub fn lights_early<B: JobBot>(&self, tk: &Task, bot: &mut B) -> bool {
        if tk.kind != Kind::Ignite || self.stage != Stage::Place {
            return false;
        }
        let Some(p) = tk.portal.and_then(|p| self.t.portals.get(p)) else {
            return false;
        };
        let t = &self.t;
        let own: HashSet<usize> = p.cells.iter().copied().collect();
        let along_x = p.axis.as_deref() == Some("x");
        for &j in &p.cells {
            let c = t.cell(j);
            for [dx, dy, dz] in N6 {
                if if along_x { dz != 0 } else { dx != 0 } {
                    continue;
                }
                let (x, y, z) = (c[0] + dx, c[1] + dy, c[2] + dz);
                if !t.inside(x, y, z) || own.contains(&t.idx(x, y, z)) {
                    continue;
                }
                let want = t.at(x, y, z);
                let h = bot.seen(x, y, z);
                match (want, h) {
                    (Some(w), Some(h)) if S::matches(w, &h) => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// `_busySectors(name)`: area index -> bots at work in it (holding a claim), `name` left out.
    pub fn busy_sectors(&self, name: &str) -> HashMap<i32, usize> {
        let active: HashSet<&String> = self.claims.values().collect();
        let mut busy = HashMap::new();
        for (n, b) in self.bots.iter() {
            let Some(st) = &b.station else { continue };
            if n == name || !active.contains(n) {
                continue;
            }
            let si = self.sector_at(st[0].0, st[0].2);
            if si >= 0 {
                *busy.entry(si).or_insert(0) += 1;
            }
        }
        busy
    }

    /// `_machineWaits(tk, now)`: why tk waits for its machine, or None.
    pub fn machine_waits(&self, tr: &TaskRef, now: f64) -> Option<&'static str> {
        let i = tr.get().i;
        let open = |j: usize| {
            let c = self.t.cell(j);
            let k = key(c[0], c[1], c[2]);
            match self.tasks.get(&k) {
                Some(q) => !q.ptr_eq(tr) && q.get().kind.placing() && !self.parked.has(&k),
                None => false,
            }
        };
        machine::waits(
            &self.t,
            if i >= 0 { Some(i as usize) } else { None },
            &open,
            now,
        )
    }

    /// `whyNot(tk, bot, now)`: the first rule that holds a task (for the stall log).
    pub fn why_not<B: JobBot>(&mut self, tr: &TaskRef, bot: &mut B, now: f64) -> String {
        let tk = tr.snap();
        if self.parked.has(&tk.k) {
            return "parked".into();
        }
        if tk.kind.placing() {
            if let Some(mw) = self.machine_waits(tr, now) {
                return mw.into();
            }
        }
        if self.cool.get(&tk.k).copied().unwrap_or(0.0) > now {
            return "cooling".into();
        }
        if tk.stage() != self.stage
            && !tk.after.is_some_and(|a| a.stage() == self.stage)
            && !self.lights_early(&tk, bot)
        {
            return if self.stage == Stage::Prepare {
                "the site is being cleared (the pit)".into()
            } else {
                format!("stage {}", tk.kind.stage().name())
            };
        }
        if tk.kind.placing() && tk.y as f64 > self.top_at(tk.x, tk.y, tk.z) {
            let t = self.top_at(tk.x, tk.y, tk.z);
            return format!("above the window (local top {})", js::num_str(t));
        }
        let r = if tk.i >= 0 { self.recipe(&tk) } else { None };
        if tk.kind == Kind::Place {
            if let Some(r) = r {
                for d in &r.deps {
                    let (x, y, z) = (tk.x + d[0], tk.y + d[1], tk.z + d[2]);
                    let want = self.t.at(x, y, z).cloned();
                    let h = bot.seen(x, y, z);
                    let right = matches!((&want, &h), (Some(w), Some(h)) if S::matches(w, h));
                    if !right {
                        let ws = want.as_ref().map_or("?".into(), |w| {
                            S::str_of(&w.name, &S::decided_props(&w.name, &w.props))
                        });
                        let hs = h.as_ref().map_or("?".into(), |h| {
                            S::str_of(&h.name, &S::decided_props(&h.name, &h.props))
                        });
                        return format!(
                            "waits for {x},{y},{z} {ws} (has {hs}{})",
                            if self.parked.has(&key(x, y, z)) {
                                ", parked"
                            } else {
                                ""
                            }
                        );
                    }
                }
            }
        }
        if tk.kind == Kind::Clear {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if self
                        .task(&key(tk.x + dx, tk.y + 1, tk.z + dz))
                        .is_some_and(|u| u.get().kind == Kind::Clear)
                    {
                        return "under a cell to clear".into();
                    }
                }
            }
            for [dx, dy, dz] in N5W {
                if let Some(h) = bot.seen(tk.x + dx, tk.y + dy, tk.z + dz) {
                    if wet(&h) {
                        return format!(
                            "next to {} at {},{},{}",
                            h.name,
                            tk.x + dx,
                            tk.y + dy,
                            tk.z + dz
                        );
                    }
                }
            }
        }
        "ready".into()
    }

    /// `leftover(bot)`: every task left with why it is left.
    pub fn leftover<B: JobBot>(&mut self, bot: Option<&mut B>) -> Leftover {
        let now = self.ms();
        let mut cells: Vec<Json> = Vec::new();
        let mut by_why = Counts::new();
        let list: Vec<TaskRef> = self.tasks.values().cloned().collect();
        let mut bot = bot;
        for tr in list {
            let tk = tr.snap();
            if tk.kind == Kind::Untemp {
                continue;
            }
            let mut why = if let Some(p) = self.parked.get(&tk.k) {
                format!("parked: {p}")
            } else {
                match bot.as_deref_mut() {
                    Some(b) => self.why_not(&tr, b, now),
                    None => "?".into(),
                }
            };
            if why == "ready" && self.no_stance.has(&tk.k) {
                why = "ready, no stance".into();
            }
            if self.claims.has(&tk.k) {
                why.push_str(" (claimed)");
            }
            let block = if tk.i >= 0 {
                S::bare(&self.want(&tk).name).to_string()
            } else {
                tk.kind.name().to_string()
            };
            let mut short = hash_digits(&why);
            if let Some(p) = short.find(" (has ") {
                short.truncate(p);
            }
            let k = format!("{} {block}: {}", tk.kind.name(), head(&short, 70));
            bump(&mut by_why, &k, 1.0);
            if cells.len() < 400 {
                let mut o = vec![
                    ("k".to_string(), Json::Str(tk.k.clone())),
                    ("kind".to_string(), Json::Str(tk.kind.name().into())),
                    ("block".to_string(), Json::Str(block)),
                    ("why".to_string(), Json::Str(head(&why, 160))),
                    (
                        "fails".to_string(),
                        Json::Num(self.fails.get(&tk.k).copied().unwrap_or(0.0)),
                    ),
                ];
                if let Some(u) = self.unblocks.get(&tk.k) {
                    o.push(("unblock".into(), u.clone().map_or(Json::Null, Json::Str)));
                }
                cells.push(Json::Obj(o));
            }
        }
        for (k, why) in self.parked.iter() {
            if self.tasks.has(k) {
                continue;
            }
            let kk = format!("parked: {}", head(&hash_digits(why), 70));
            bump(&mut by_why, &kk, 1.0);
            if cells.len() < 400 {
                cells.push(Json::Obj(vec![
                    ("k".into(), Json::Str(k.clone())),
                    ("why".into(), Json::Str(format!("parked: {why}"))),
                ]));
            }
        }
        by_why.sort_by(|a, b| js_cmp(b.1 - a.1));
        Leftover {
            n: cells.len(),
            by_why,
            cells,
        }
    }

    /// `standBlocked(name)`: the bodies of the other bots, the cells of tasks other bots hold, and in the late stage the cells that will hold a block.
    pub fn stand_blocked(&self, name: &str) -> Blocked {
        let mut busy = HashSet::new();
        for (n, b) in self.bots.iter() {
            if n == name {
                continue;
            }
            if let Some(st) = &b.station {
                for c in st {
                    busy.insert(*c);
                }
            }
        }
        for (k, n) in self.claims.iter() {
            if n != name {
                if let Some(c) = cell_of_key(k) {
                    busy.insert(c);
                }
            }
        }
        Blocked {
            busy,
            late: self.stage == Stage::Late,
            t: self.t.clone(),
        }
    }

    /// `avoided(name, f)` (an expired mark is dropped).
    pub fn avoided(&mut self, name: &str, f: Cell) -> bool {
        // (the clock is read only when there is a mark, as the JS reads Date.now(): the crew L4 replays the JS's reads in order)
        let Some(t) = self
            .bad
            .get(&name.to_string())
            .and_then(|s| s.get(&f).copied())
        else {
            return false;
        };
        let now = self.ms();
        let Some(s) = self.bad.get_mut(&name.to_string()) else {
            return false;
        };
        if t < now {
            s.delete(&f);
            return false;
        }
        true
    }
}

fn tk_cell(t: &Task) -> Cell {
    (t.x, t.y, t.z)
}
