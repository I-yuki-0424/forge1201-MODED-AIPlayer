//! job.js: claims (claim, claimNext, _widen, _way, _world, _bridgeFrom, _stall) and reports.
//!
//! The JS claim reads one `View` for the whole claim; here a `StanceView` is opened per seed (and per step of claimNext) because the click
//! search between two seeds needs the bot mutably. The answers are the same: the world reading is the claim's one snapshot (the JobBot's),
//! the view's caches only hold answers that nothing inside the claim changes, and the job's facts a view reads live (doomed, noTemp) are
//! read live by a new view too.

use super::work::Cand;
use super::*;

/// A report's line (`{tk, ok, why}`).
#[derive(Clone, Debug)]
pub struct Done {
    pub tk: Task,
    pub ok: bool,
    pub why: Option<String>,
}

/// The run before (claimNext's `prev`: `{station, placed, dir}`).
#[derive(Clone, Debug)]
pub struct Prev {
    pub station: Cell,
    pub placed: Vec<Cell>,
    pub dir: Option<[i32; 2]>,
}

/// `{f, batch, reach, noWay}` of a seed.
struct Best<W, C> {
    f: Cell,
    batch: Vec<Claimed<W, C>>,
    reach: usize,
    no_way: i64,
    /// the batch weighed against the stance's pillar (TASK-092): batch length - tall / 4
    worth: f64,
}

/// Stances whose batches are built and compared per seed (the first with a way to the seed was taken before).
const EVAL: usize = 4;

/// `w.replace(/ \d.*$/, '')`.
/// BUILD_CLIMB (default on): scaffolding is climbed (mover/plan.rs PlanOpts.climb reads the same switch).
fn climb_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BUILD_CLIMB").map_or(true, |v| v != "0"))
}

impl BuildJob {
    /// (TASK-090) A bot's part of a bill: the ready work's items split over the crew (half again over the even part, at least 4 or all
    /// when fewer). One bot fetching for every ready task emptied the chest of hoppers, observers and repeaters while the rest of the
    /// crew had ready work and nothing to place (c9L60: 65 ready, 19 doable).
    fn share(&self, need: Counts) -> Counts {
        let n = self.bots.len().max(1) as f64;
        need.into_iter()
            .map(|(it, c)| {
                let part = (c / n * 1.5).ceil().max(4.0);
                (it, c.min(part))
            })
            .collect()
    }
}

fn cut_space_digit(s: &str) -> String {
    let b = s.as_bytes();
    for i in 0..b.len().saturating_sub(1) {
        if b[i] == b' ' && b[i + 1].is_ascii_digit() && crate::work::pat::no_lt(&s[i..]) {
            return s[..i].to_string();
        }
    }
    s.to_string()
}
/// `.replace(/waits for .*/, rep)`.
fn waits_for(s: &str, rep: &str) -> String {
    match s.find("waits for ") {
        Some(i) if crate::work::pat::no_lt(&s[i..]) => format!("{}{rep}", &s[..i]),
        _ => s.to_string(),
    }
}

/// `_bridgeFrom(view, f)`: how far a stance in the air is from ground at its own height (up to eight lower) a bridge can start from.
pub fn bridge_from(view: &mut dyn StanceView, f: Cell) -> Option<i32> {
    for k in 1..=48 {
        for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let (x, z) = (f.0 + dx * k, f.2 + dz * k);
            let mut line = true;
            let mut j = 1;
            while j < k && line {
                let (xx, zz) = (f.0 + dx * j, f.2 + dz * j);
                if !view.fits(xx, f.1, zz) || view.kind(xx, f.1 - 1, zz) != VKind::Free {
                    line = false;
                }
                j += 1;
            }
            if !line {
                break;
            }
            for dy in 0..=8 {
                if !view.fits(x, f.1 - dy, z) {
                    break;
                }
                if view.stands(x, f.1 - 1 - dy, z) {
                    return Some(k + dy * 2);
                }
            }
        }
    }
    None
}

/// The claim's `bridgeMap(L, f)`: per level, the distance (bridge cells) from anything a bot can stand on to each free cell (one BFS per level
/// and claim, 40 around the first stance asked).
#[allow(clippy::map_entry)]
fn bridge_map(
    bms: &mut HashMap<i32, HashMap<(i32, i32), i32>>,
    view: &mut dyn StanceView,
    l: i32,
    f: Cell,
) -> Option<i32> {
    if !bms.contains_key(&l) {
        let mut m: HashMap<(i32, i32), i32> = HashMap::new();
        let mut q: Vec<(i32, i32)> = Vec::new();
        let (r, cx, cz) = (40, f.0, f.2);
        for dx in -r..=r {
            for dz in -r..=r {
                let (x, z) = (cx + dx, cz + dz);
                if view.stands(x, l, z) && view.fits(x, l + 1, z) {
                    m.insert((x, z), 0);
                    q.push((x, z));
                }
            }
        }
        let mut i = 0;
        while i < q.len() && i < 20000 {
            let (x, z) = q[i];
            let d = m.get(&(x, z)).copied().unwrap_or(0);
            i += 1;
            if d >= 40 {
                continue;
            }
            for [ax, az] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let (xx, zz) = (x + ax, z + az);
                if m.contains_key(&(xx, zz)) || (xx - cx).abs() > r || (zz - cz).abs() > r {
                    continue;
                }
                if !view.placeable(xx, l, zz) || !view.fits(xx, l + 1, zz) {
                    continue;
                }
                m.insert((xx, zz), d + 1);
                q.push((xx, zz));
            }
        }
        bms.insert(l, m);
    }
    match bms.get(&l).and_then(|m| m.get(&(f.0, f.2))).copied() {
        Some(d) if d != 0 => Some(d),
        _ => None,
    }
}

fn stat_key(k: Kind) -> &'static str {
    match k {
        Kind::Seal => "sealed",
        Kind::Fill => "filled",
        Kind::Clear => "cleared",
        Kind::Scaffold => "scaffolds",
        Kind::Place => "placed",
        Kind::Fix => "fixed",
        Kind::Pour => "poured",
        Kind::Ignite => "lit",
        Kind::Contents => "contents",
        Kind::Untemp => "untemp",
    }
}

fn kind_ix(t: &TaskRef) -> Kind {
    t.get().kind
}

impl BuildJob {
    /// `_world(bot, pillarAt, bodyAt)`'s `over`: a pillar's top under a stance that stands on nothing yet, a body's cells dug.
    pub fn world_over(&self, pillar_at: Option<Cell>, body_at: Option<Cell>) -> Over {
        let mut over = Over::new();
        if let Some(b) = body_at {
            over.insert(b, OBlock::air());
            over.insert((b.0, b.1 + 1, b.2), OBlock::air());
        }
        if let Some(p) = pillar_at {
            let n = self.temp_item.clone().unwrap_or_else(|| "dirt".into());
            over.insert((p.0, p.1 - 1, p.2), OBlock::cube(&n));
        }
        over
    }

    /// `_way(world, tk, f, {noUnder})`: how a task is done from stance f, None: not from here.
    pub fn way<B: JobBot>(
        &self,
        bot: &mut B,
        over: &Over,
        tk: &Task,
        f: Stance,
        no_under: bool,
    ) -> Option<Way<B::Way, B::Click>> {
        match tk.kind {
            Kind::Clear | Kind::Untemp => bot.clickable(over, tk_c(tk), f, false).map(Way::Dig),
            Kind::Fix => bot.clickable(over, tk_c(tk), f, false).map(Way::Fix),
            Kind::Seal | Kind::Fill => {
                let it = self.temp_item.clone()?;
                let want = St::new(&it, Vec::new());
                bot.way(over, tk, &want, &it, f, false).map(Way::Ways)
            }
            Kind::Place | Kind::Scaffold => {
                let (want, item) = if tk.kind == Kind::Scaffold {
                    let it = self.temp_item.clone()?;
                    (St::new(&it, Vec::new()), it)
                } else {
                    let r = self.recipe(tk)?;
                    let item = r.item.clone()?;
                    let want = self.want(tk);
                    if let Some(room) = &r.room {
                        // (a room entry without a direction: the JS reads d[0] of null and throws; here the cell gives no way)
                        let blocked = room.iter().any(|d| match d {
                            None => true,
                            Some(d) => match bot.block(over, tk.x + d[0], tk.y + d[1], tk.z + d[2])
                            {
                                None => true,
                                Some(b) => {
                                    let n = S::bare(&b.name);
                                    !(S::is_air(n) || replaceable(n))
                                }
                            },
                        });
                        if blocked {
                            return None;
                        }
                        let fc = f.cell();
                        let bodies = room.iter().flatten().any(|d| {
                            let c = (tk.x + d[0], tk.y + d[1], tk.z + d[2]);
                            if body_covers(fc, c) {
                                return true;
                            }
                            self.bots
                                .values()
                                .any(|o| o.station.as_ref().is_some_and(|st| body_covers(st[0], c)))
                        });
                        if bodies {
                            return None;
                        }
                    }
                    (want, item)
                };
                if let Some(w) = bot.way(over, tk, &want, &item, f, no_under) {
                    return Some(Way::Ways(w));
                }
                let (dx, dz) = (tk.x - f.x, tk.z - f.z);
                if tk.y == f.y - 1 && dx.abs() + dz.abs() == 1 {
                    let lean = Stance {
                        lean: Some([dx, dz]),
                        ..f
                    };
                    return bot.way(over, tk, &want, &item, lean, false).map(Way::Ways);
                }
                None
            }
            Kind::Ignite => {
                let at = match tk.portal.and_then(|p| self.t.portals.get(p)) {
                    Some(p) => c3(p.light),
                    None => (tk.x, tk.y - 1, tk.z),
                };
                bot.clickable(over, at, f, true)
                    .map(|click| Way::Light { light: at, click })
            }
            Kind::Pour => Some(Way::Pour),
            Kind::Contents => {
                let eye = eye_of([f.x as f64 + 0.5, f.y as f64, f.z as f64 + 0.5], false);
                if box_dist(eye, tk_c(tk)) > 4.2 {
                    return None;
                }
                bot.clickable(over, tk_c(tk), f, false).map(Way::Contents)
            }
        }
    }

    /// `_widen(bot, world, f, batch, has, now)`: every block in reach whose supports stand or are in the claim before it.
    pub fn widen<B: JobBot>(
        &mut self,
        bot: &mut B,
        over: &mut Over,
        f: Cell,
        batch: &mut Vec<Claimed<B::Way, B::Click>>,
        has: &dyn Fn(&str) -> f64,
        now: f64,
    ) -> usize {
        let mut in_b: HashSet<String> = batch.iter().map(|t| t.tk.k.clone()).collect();
        let eye = eye_of([f.0 as f64 + 0.5, f.1 as f64, f.2 as f64 + 0.5], false);
        let cube = |job: &BuildJob, over: &mut Over, tk: &Task| {
            let w = job.want(tk);
            let n = S::bare(&w.name);
            if facts::full(n) {
                over.insert(tk_c(tk), OBlock::cube(n));
            }
        };
        for t in batch.iter() {
            if t.tk.kind == Kind::Place {
                cube(self, over, &t.tk);
            }
        }
        let mut cand: Vec<TaskRef> = Vec::new();
        for dy in -5..=4 {
            for dx in -5..=5 {
                for dz in -5..=5 {
                    let (x, y, z) = (f.0 + dx, f.1 + dy, f.2 + dz);
                    let k = key(x, y, z);
                    let Some(tr) = self.task(&k) else { continue };
                    let tk = tr.snap();
                    if tk.kind != Kind::Place {
                        continue;
                    }
                    if !self.relaxed && tk.y as f64 > self.top_at(x, y, z) {
                        continue;
                    }
                    if in_b.contains(&k)
                        || self.claims.has(&k)
                        || self.parked.has(&k)
                        || self.cool.get(&k).copied().unwrap_or(0.0) > now
                    {
                        continue;
                    }
                    if body_covers(f, tk_c(&tk)) || box_dist(eye, tk_c(&tk)) > self.o.reach {
                        continue;
                    }
                    if !self.carries(&tk, has) {
                        continue;
                    }
                    cand.push(tr);
                }
            }
        }
        let fx = f;
        cand.sort_by(|a, b| {
            let (a, b) = (a.get().clone(), b.get().clone());
            let d = (a.y - b.y) as f64;
            if d != 0.0 {
                return js_cmp(d);
            }
            js_cmp(
                js::hypot((a.x - fx.0) as f64, (a.z - fx.2) as f64)
                    - js::hypot((b.x - fx.0) as f64, (b.z - fx.2) as f64),
            )
        });
        let mut added = 0;
        // (each pass may open faces for the next: a floating run grows from its one support cell)
        for _pass in 0..8 {
            let before = added;
            for tr in &cand {
                if batch.len() >= BATCH {
                    break;
                }
                let tk = tr.snap();
                if in_b.contains(&tk.k) {
                    continue;
                }
                match bot.seen(tk.x, tk.y, tk.z) {
                    Some(h) if S::is_air(&h.name) || replaceable(&h.name) => {}
                    _ => continue,
                }
                if !self.ready(tr, bot, now, Some(&in_b), false) {
                    continue;
                }
                let tk = tr.snap();
                let Some(w) = self.way(bot, over, &tk, Stance::at(f), false) else {
                    continue;
                };
                in_b.insert(tk.k.clone());
                cube(self, over, &tk);
                batch.push(Claimed { tk, way: w });
                added += 1;
            }
            if added == before {
                break;
            }
        }
        added
    }

    /// `_stall(bot, now)`: nothing ready for anybody for STALL_MS while work is left: the order rules are relaxed until the next survey.
    pub fn stall<B: JobBot>(&mut self, bot: &mut B, now: f64) {
        let active: HashSet<&String> = self.claims.values().collect();
        if active.len() <= 1 && !self.tasks.is_empty() && !self.relaxed {
            if self.stall_since == 0.0 {
                self.stall_since = now;
            } else if now - self.stall_since > STALL_MS {
                self.relaxed = true;
                let mut why = Counts::new();
                let mut ex: Vec<String> = Vec::new();
                let list: Vec<TaskRef> = self.tasks.values().cloned().collect();
                for tr in list {
                    let w = self.why_not(&tr, bot, now);
                    let k = waits_for(&cut_space_digit(&w), "waits");
                    bump(&mut why, &k, 1.0);
                    if ex.len() < 6 && w.contains("waits") {
                        let tk = tr.snap();
                        let nm = if tk.i >= 0 {
                            S::bare(&self.want(&tk).name).to_string()
                        } else {
                            tk.kind.name().into()
                        };
                        ex.push(format!("{} {nm} {w}", tk.k));
                    }
                }
                self.say(&format!(
                    "stall in {} ({} tasks, none ready for {} s): order rules relaxed until the next survey; why {}; e.g. {}",
                    self.stage.name(),
                    self.tasks.len(),
                    js::num_str(crate::skills::runner::js_round((now - self.stall_since) / 1000.0)),
                    counts_json(&why),
                    ex.join(" | ")
                ));
            }
        }
    }

    /// `claim(bot, name, now, has, skip)`: a station and the tasks the bot can do from it, or what to fetch, or a step off, or None.
    pub fn claim<B: JobBot>(
        &mut self,
        bot: &mut B,
        name: &str,
        now: f64,
        has: &dyn Fn(&str) -> f64,
        skip: &dyn Fn(&str) -> bool,
    ) -> Option<Claim<B::Way, B::Click>> {
        let me = bot.feet();
        let others: Vec<Cell> = self
            .bots
            .iter()
            .filter(|(n, b)| *n != name && b.station.is_some())
            .filter_map(|(_, b)| b.station.map(|s| s[0]))
            .collect();
        let mut ready: Vec<TaskRef> = Vec::new();
        let g = 8;
        let mut scanned = 0usize;
        self.offer_temps(now, false);
        self.rail_sync(bot);
        let sec = self.sector_of(name);
        let in_sec = |x: i32, z: i32| x >= sec.x0 && x <= sec.x1 && z >= sec.z0 && z <= sec.z1;
        let busy = self.busy_sectors(name);
        // (TASK-092, A1) the bot's tour area: claims there first, its supply for it, the rest only when it has nothing (job/tour.rs)
        let tour = self.tour_area(name);
        if tour.is_some() && now - self.tour.diag_at > 60000.0 {
            // (A1) what the place tasks wait for, once a minute: with less travel the crew waits for ready work
            self.tour.diag_at = now;
            let list: Vec<TaskRef> = self
                .tasks
                .values()
                .filter(|t| t.get().kind == Kind::Place)
                .cloned()
                .collect();
            let mut why = Counts::new();
            for tr in list.iter().take(3000) {
                let k = tr.get().k.clone();
                if self.claims.has(&k) {
                    bump(&mut why, "claimed", 1.0);
                    continue;
                }
                let w = self.why_not(tr, bot, now);
                bump(&mut why, &head(&cut_space_digit(&w), 40), 1.0);
            }
            why.sort_by(|a, b| js_cmp(b.1 - a.1));
            why.truncate(14);
            self.say(&format!(
                "[tours] place tasks wait for: {}",
                counts_json(&why)
            ));
        }
        let mut keys: Vec<(String, f64)> = self
            .buckets
            .keys()
            .map(|k| {
                let c = cell_of_key(k).unwrap_or((0, 0, 0));
                let (x, y, z) = c;
                let mine = match &tour {
                    Some(a) => a.meets(x * g, y * g, z * g, g),
                    None => {
                        x * g + g > sec.x0
                            && x * g <= sec.x1
                            && z * g + g > sec.z0
                            && z * g <= sec.z1
                    }
                };
                let gf = g as f64;
                let d = js::hypot3(
                    x as f64 * gf + gf / 2.0 - me.0 as f64,
                    (y as f64 * gf + gf / 2.0 - me.1 as f64) * 1.5,
                    z as f64 * gf + gf / 2.0 - me.2 as f64,
                ) + if mine { 0.0 } else { 1000.0 };
                (k.clone(), d)
            })
            .collect();
        keys.sort_by(|a, b| js_cmp(a.1 - b.1));
        for tr in self.untemps.list() {
            if !self.live(&tr) {
                self.untemps.delete(&tr);
                continue;
            }
            let tk = tr.snap();
            let far =
                if self.wrapping || self.f.ledger.get(tk_c(&tk)).is_some_and(|e| &*e.by == name) {
                    200.0
                } else {
                    24.0
                };
            if self.claims.has(&tk.k)
                || js::hypot3(
                    (tk.x - me.0) as f64,
                    (tk.y - me.1) as f64,
                    (tk.z - me.2) as f64,
                ) > far
            {
                continue;
            }
            if self.already(&tk, bot) {
                self.del_task(&tk.k);
                self.untemps.delete(&tr);
                self.f.ledger.check(tk_c(&tk), "air");
                continue;
            }
            if self.ready(&tr, bot, now, None, false) {
                ready.push(tr);
            }
        }
        if self.stage == Stage::Place && !self.wrapping {
            if self.ign.as_ref().is_none_or(|i| i.0 != self.gen) {
                let l: Vec<TaskRef> = self
                    .tasks
                    .values()
                    .filter(|t| kind_ix(t) == Kind::Ignite)
                    .cloned()
                    .collect();
                self.ign = Some((self.gen, l));
            }
            let l = self.ign.as_ref().map(|i| i.1.clone()).unwrap_or_default();
            for tr in l {
                let k = tr.get().k.clone();
                if self.live(&tr) && !self.claims.has(&k) && self.ready(&tr, bot, now, None, false)
                {
                    ready.push(tr);
                }
            }
        }
        let (lo, hi) = if self.stage == Stage::Place {
            (self.frontier, self.frontier_max + self.win())
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        };
        let t_scan = self.ms();
        for (k, _) in &keys {
            if self.wrapping {
                break;
            }
            if self.ms() - t_scan > 60.0 {
                break;
            }
            let by = cell_of_key(k).map_or(0, |c| c.1);
            if (by * g) as f64 > hi || ((by * g + g - 1) as f64) < lo {
                continue;
            }
            let live: Vec<TaskRef> = self
                .buckets
                .get(k)
                .map(|v| v.iter().filter(|t| self.live(t)).cloned().collect())
                .unwrap_or_default();
            if live.is_empty() {
                self.buckets.delete(k);
                continue;
            }
            self.buckets.set(k.clone(), live.clone());
            for tr in &live {
                let tk = tr.snap();
                if self.claims.has(&tk.k) || tk.kind == Kind::Untemp {
                    continue;
                }
                if !in_sec(tk.x, tk.z) {
                    let si = self.sector_at(tk.x, tk.z);
                    if si >= 0 && busy.get(&si).copied().unwrap_or(0) >= PER_SECTOR {
                        continue;
                    }
                }
                scanned += 1;
                if !self.plan_allows(&tk, &HashSet::new()) {
                    continue;
                }
                if tk.kind.placing() && !self.relaxed && tk.y as f64 > self.top_at(tk.x, tk.y, tk.z)
                {
                    continue;
                }
                if let Some(after) = tk.after {
                    if bot
                        .seen(tk.x, tk.y, tk.z)
                        .is_some_and(|h| S::is_air(&h.name))
                    {
                        self.set_kind(tr, after);
                        tr.get().after = None;
                    }
                }
                let tk = tr.snap();
                if self.already(&tk, bot) {
                    self.del_task(&tk.k);
                    self.lowered(&tk);
                    continue;
                }
                if tk.kind == Kind::Place {
                    if let Some(h) = bot.seen(tk.x, tk.y, tk.z) {
                        if !S::is_air(&h.name) && !fluid_seen(Some(&h)) {
                            self.set_kind(tr, Kind::Clear);
                            tr.get().after = Some(Kind::Place);
                        }
                    }
                }
                if self.ready(tr, bot, now, None, false) {
                    ready.push(tr.clone());
                }
            }
            if ready.len() >= 300 || scanned >= 60000 {
                break;
            }
        }
        if ready.len() < self.bots.len() && !self.relaxed && self.win_boost < now {
            self.win_boost = now + 20000.0;
        }
        if let Some(a) = &tour {
            // (A1) help outside its tour area only at about its own height: a climb of 30 blocks for one cell of another area,
            // and the descent after it, cost more than the cell (run f9d14f67: 81 claims outside the area); nor fetch for such cells
            let n0 = ready.len();
            // ready place cells per area, before the bot's own filter (for the move below)
            let mut per_area = vec![0usize; self.tour.areas.len()];
            for t in ready.iter() {
                let tk = t.get();
                if tk.kind == Kind::Place {
                    if let Some(i) = self.tour.areas.iter().position(|q| q.has(tk.x, tk.y, tk.z)) {
                        per_area[i] += 1;
                    }
                }
            }
            ready.retain(|t| {
                let tk = t.get();
                tk.kind == Kind::Untemp
                    || a.has(tk.x, tk.y, tk.z)
                    || (tk.y - me.1).abs() <= super::tour::TOUR_HELP_DY
            });
            if ready.is_empty() && n0 > 0 {
                self.inc("tourWait");
                self.tour.waiting.set(name.to_string(), now);
                // (A1) a bot that has found nothing ready for `TOUR_IDLE_MS` moves to the area with the most ready cells per bot
                // (run 08acc104: 1 076 bot-seconds idle while about 100 to 200 place cells were ready in other areas)
                let since = *self.tour.idle_since.get(&name.to_string()).unwrap_or(&now);
                self.tour.idle_since.set(name.to_string(), since);
                if now - since >= super::tour::TOUR_IDLE_MS {
                    let mine = self.tour.of.get(&name.to_string()).copied();
                    let mut bots_in = vec![0usize; self.tour.areas.len()];
                    for (b, i) in self.tour.of.iter() {
                        if b != name {
                            if let Some(c) = bots_in.get_mut(*i) {
                                *c += 1;
                            }
                        }
                    }
                    let best = (0..per_area.len())
                        .filter(|&i| Some(i) != mine)
                        .max_by(|&i, &j| {
                            let fi = per_area[i] as f64 / (bots_in[i] + 1) as f64;
                            let fj = per_area[j] as f64 / (bots_in[j] + 1) as f64;
                            fi.total_cmp(&fj).then(j.cmp(&i))
                        });
                    if let Some(b) = best.filter(|&b| {
                        per_area[b] as f64 / (bots_in[b] + 1) as f64 >= super::tour::TOUR_IDLE_READY
                    }) {
                        self.inc("tourIdleMove");
                        self.tour.of.set(name.to_string(), b);
                        self.tour.checked.set(name.to_string(), now);
                        self.tour.idle_since.delete(&name.to_string());
                    }
                }
                self.nothing_why = Some(format!(
                    "nothing ready in its tour area or at its height ({n0} elsewhere)"
                ));
                return None;
            }
        }
        if ready.is_empty() && self.revive(now) > 0 {
            return None;
        }
        if ready.is_empty() {
            self.nothing_why = Some(format!(
                "nothing ready in stage {} ({} tasks, {} claimed by others, frontier {}, parked {})",
                self.stage.name(),
                self.tasks.len(),
                self.claims.len(),
                if self.frontier.is_finite() { js::num_str(self.frontier) } else { "-".into() },
                self.parked.len()
            ));
            self.stall(bot, now);
            return None;
        }
        let mut floors: HashSet<String> = HashSet::new();
        for b in self.bots.values() {
            if let Some(p) = b.pos {
                floors.insert(key(p.0, p.1 - 1, p.2));
            }
        }
        for b in self.bots.values() {
            if let Some(st) = b.station {
                floors.insert(key(st[0].0, st[0].1 - 1, st[0].2));
            }
        }
        floors.insert(key(me.0, me.1 - 1, me.2));
        let mut doable: Vec<TaskRef> = Vec::new();
        for tr in &ready {
            let tk = tr.snap();
            if matches!(tk.kind, Kind::Clear | Kind::Untemp) && floors.contains(&tk.k) {
                continue;
            }
            if tk
                .dig_by
                .as_ref()
                .is_some_and(|d| !d.iter().any(|n| n == name))
            {
                continue;
            }
            if matches!(tk.kind, Kind::Clear | Kind::Fix | Kind::Untemp) || self.carries(&tk, has) {
                doable.push(tr.clone());
            }
        }
        let in_doable = |d: &[TaskRef], t: &TaskRef| d.iter().any(|q| q.ptr_eq(t));
        let in_tour = |t: &TaskRef| {
            let tk = t.get();
            tour.as_ref().is_none_or(|a| a.has(tk.x, tk.y, tk.z))
        };
        let need_due = self
            .tour
            .need_at
            .get(&name.to_string())
            .is_none_or(|t| now - t >= super::tour::TOUR_NEED_MS);
        if tour.is_some() && need_due && !doable.iter().any(in_tour) {
            // (A1) nothing in its area can be done with what it carries: one supply trip for the area's ready work (the trip adds the
            // area's whole bill, `sector_needs`) before it helps elsewhere
            let mut need = Counts::new();
            for t in ready
                .iter()
                .filter(|t| kind_ix(t) == Kind::Place && in_tour(t))
                .take(200)
            {
                self.add_needs(&mut need, &t.snap(), skip);
            }
            if !need.is_empty() {
                self.inc("tourNeed");
                self.tour.need_at.set(name.to_string(), now);
                return Some(Claim::Need(need));
            }
        }
        {
            let dp = doable.iter().filter(|t| kind_ix(t) == Kind::Place).count();
            let wait: Vec<&TaskRef> = ready
                .iter()
                .filter(|t| kind_ix(t) == Kind::Place && !in_doable(&doable, t))
                .collect();
            if wait.len() >= 30 && dp < 10 {
                let mut need = Counts::new();
                for t in wait.iter().take(200) {
                    self.add_needs(&mut need, &t.snap(), skip);
                }
                if !need.is_empty() {
                    return Some(Claim::Need(self.share(need)));
                }
            }
        }
        if !doable.is_empty() && doable.iter().all(|t| kind_ix(t) == Kind::Untemp) {
            let mut need = Counts::new();
            for t in ready.iter().take(200) {
                if kind_ix(t) != Kind::Place || in_doable(&doable, t) {
                    continue;
                }
                self.add_needs(&mut need, &t.snap(), skip);
            }
            if !need.is_empty() {
                return Some(Claim::Need(self.share(need)));
            }
        }
        if doable.is_empty() {
            let under = key(me.0, me.1 - 1, me.2);
            if ready.iter().any(|t| {
                let tk = t.get();
                matches!(tk.kind, Kind::Clear | Kind::Untemp) && tk.k == under
            }) {
                return Some(Claim::MoveOff);
            }
            if ready
                .iter()
                .all(|t| matches!(kind_ix(t), Kind::Clear | Kind::Untemp))
            {
                self.nothing_why = Some(format!(
                    "only cells under bots' feet are ready ({})",
                    ready.len()
                ));
                self.stall(bot, now);
                return None;
            }
            let mut need = Counts::new();
            for t in ready.iter().take(200) {
                if matches!(kind_ix(t), Kind::Fix | Kind::Clear) {
                    continue;
                }
                self.add_needs(&mut need, &t.snap(), skip);
            }
            if need.is_empty() {
                let mut items: Vec<String> = Vec::new();
                for t in ready.iter().take(50) {
                    if let Some(it) = self.item_of(&t.snap()) {
                        if !it.is_empty() && !items.contains(&it) {
                            items.push(it);
                        }
                    }
                }
                items.truncate(4);
                self.nothing_why = Some(format!(
                    "the ready work needs items other bots carry ({})",
                    items.join(", ")
                ));
                return None;
            }
            return Some(Claim::Need(self.share(need)));
        }
        let down = self.stage == Stage::Prepare;
        let crowd = |tk: &Task| -> f64 {
            others
                .iter()
                .map(|o| {
                    if js::hypot3(
                        (o.0 - tk.x) as f64,
                        (o.2 - tk.z) as f64,
                        (o.1 - tk.y) as f64 / 2.0,
                    ) < 6.0
                    {
                        1.0
                    } else {
                        0.0
                    }
                })
                .sum()
        };
        let mut scored: Vec<(TaskRef, f64)> = doable
            .iter()
            .map(|tr| {
                let tk = tr.snap();
                let d = js::hypot3(
                    (tk.x - me.0) as f64,
                    (tk.y - me.1) as f64,
                    (tk.z - me.2) as f64,
                );
                let s = if tk.kind == Kind::Untemp {
                    let own = self.f.ledger.get(tk_c(&tk)).is_some_and(|e| &*e.by == name);
                    let dv0 = js::hypot3(
                        (tk.x - me.0) as f64,
                        ((tk.y - me.1) * 2) as f64,
                        (tk.z - me.2) as f64,
                    );
                    2000.0 + tk.y as f64 + dv0 * 2.0 + crowd(&tk) * 30.0
                        - if own { 300.0 } else { 0.0 }
                } else {
                    let dv = js::hypot3(
                        (tk.x - me.0) as f64,
                        ((tk.y - me.1) * 2) as f64,
                        (tk.z - me.2) as f64,
                    );
                    let base = if tk.kind.placing() {
                        2000.0 + tk.y as f64 + dv * 2.0 - d * 0.6
                    } else {
                        (if down { -tk.y } else { tk.y }) as f64 * 2.0
                    };
                    base + d * 0.6
                        + crowd(&tk) * 30.0
                        + match &tour {
                            Some(a) if a.has(tk.x, tk.y, tk.z) => 0.0,
                            Some(_) => 3000.0,
                            None if in_sec(tk.x, tk.z) => 0.0,
                            None => 400.0,
                        }
                        + if matches!(tk.kind, Kind::Seal | Kind::Fill) {
                            -1000.0
                        } else {
                            0.0
                        }
                        + if self.no_stance.has(&tk.k) {
                            5000.0
                        } else {
                            0.0
                        }
                };
                (tr.clone(), s)
            })
            .collect();
        scored.sort_by(|a, b| js_cmp(a.1 - b.1));
        let mut doable: Vec<TaskRef> = scored.into_iter().map(|e| e.0).collect();
        {
            let own: Vec<TaskRef> = doable
                .iter()
                .filter(|t| {
                    let tk = t.get();
                    tk.kind == Kind::Untemp
                        && self.f.ledger.get(tk_c(&tk)).is_some_and(|e| &*e.by == name)
                        && (tk.x - me.0).abs().max((tk.z - me.2).abs()) <= 8
                        && (tk.y - me.1).abs() <= 8
                })
                .cloned()
                .collect();
            if !own.is_empty() {
                let rest: Vec<TaskRef> = doable
                    .iter()
                    .filter(|t| !in_doable(&own, t))
                    .cloned()
                    .collect();
                doable = own.into_iter().chain(rest).collect();
            }
        }
        {
            let sk = self.scaf_next.get(&name.to_string()).cloned();
            let t = sk
                .as_ref()
                .and_then(|sk| doable.iter().position(|tk| &tk.get().k == sk));
            if let Some(i) = t {
                let x = doable.remove(i);
                doable.insert(0, x);
            } else if let Some(sk) = sk {
                if !self.has_task(&sk) {
                    self.scaf_next.delete(&name.to_string());
                }
            }
        }
        let has_mr = self.mover_rules.contains(name);
        let blocked = self.stand_blocked(name);
        let mek = key(me.0, me.1, me.2);
        let in_reach_set: Option<HashSet<Cell>> = self
            .reach_of
            .get(&name.to_string())
            .filter(|r| r.from == mek)
            .map(|r| r.cells.clone());
        let fl: Option<Flood> = self
            .floods
            .get(&name.to_string())
            .filter(|f| f.from == mek && now - f.at < 40000.0)
            .cloned();
        let gq = |v: i32| v.div_euclid(4);
        let mut grid: OrdMap<(i32, i32, i32), Vec<TaskRef>> = OrdMap::new();
        for tr in &doable {
            let tk = tr.get();
            let kk = (gq(tk.x), gq(tk.y), gq(tk.z));
            match grid.get_mut(&kk) {
                Some(v) => v.push(tr.clone()),
                None => grid.set(kk, vec![tr.clone()]),
            }
        }
        let reach_r = self.o.reach;
        let near = |eye: [f64; 3]| -> Vec<TaskRef> {
            let mut out = Vec::new();
            let gf = |v: f64| (v / 4.0).floor() as i32;
            for gx in gf(eye[0] - 5.0)..=gf(eye[0] + 5.0) {
                for gy in gf(eye[1] - 5.0)..=gf(eye[1] + 5.0) {
                    for gz in gf(eye[2] - 5.0)..=gf(eye[2] + 5.0) {
                        if let Some(l) = grid.get(&(gx, gy, gz)) {
                            for tr in l {
                                if box_dist(eye, tk_c(&tr.get())) <= reach_r {
                                    out.push(tr.clone());
                                }
                            }
                        }
                    }
                }
            }
            out
        };
        let t0 = self.ms();
        let mut out_of_reach = 0usize;
        let mut probe: Option<Vec<Cell>> = None;
        let on_own_col = self
            .f
            .ledger
            .get((me.0, me.1 - 1, me.2))
            .is_some_and(|e| &*e.by == name && &*e.how == "pillar");
        let mut bms: HashMap<i32, HashMap<(i32, i32), i32>> = HashMap::new();
        let seeds: Vec<TaskRef> = if tour.is_some() {
            // (A1) the area's first, and up to two elsewhere in case no stance reaches the area's
            let outs = doable.iter().filter(|t| !in_tour(t)).count().min(2);
            let mut v: Vec<TaskRef> = doable
                .iter()
                .filter(|t| in_tour(t))
                .take(12 - outs)
                .cloned()
                .collect();
            v.extend(
                doable
                    .iter()
                    .filter(|t| !in_tour(t))
                    .take(12 - v.len())
                    .cloned(),
            );
            v
        } else {
            doable.iter().take(12).cloned().collect()
        };
        for seed_r in seeds {
            if self.ms() - t0 > 250.0 {
                break;
            }
            let seed = seed_r.snap();
            let mut best: Option<Best<B::Way, B::Click>> = None;
            let mut cands: Vec<Cand> = Vec::new();
            let mut rej = Counts::new();
            // (TASK-092) what became of the access columns' cells as stances: accepted, or the reason they were not
            let mut col_rej: Vec<String> = Vec::new();
            for k in [
                "blocked",
                "lava",
                "solid",
                "unsupported",
                "far",
                "way",
                "nothingToClick",
            ] {
                rej.push((k.into(), 0.0));
            }
            let airy = |h: Option<St>| {
                h.is_none_or(|h| S::is_air(&h.name) || h.name == "water" || h.name == "lava")
            };
            let lonely = matches!(seed.kind, Kind::Place | Kind::Scaffold)
                && [
                    [0, 1, 0],
                    [0, -1, 0],
                    [1, 0, 0],
                    [-1, 0, 0],
                    [0, 0, 1],
                    [0, 0, -1],
                ]
                .iter()
                .all(|[dx, dy, dz]| airy(bot.seen(seed.x + dx, seed.y + dy, seed.z + dz)))
                // TASK-090: or every cell a click can give its state against is empty (a column of z-axis logs: blocks above and
                // below, yet only a north or south face gives the axis)
                || (seed.kind == Kind::Place
                    && seed.i >= 0
                    && self.t.supports_of(seed.i as usize).is_some_and(|sup| {
                        !sup.is_empty() && sup.iter().all(|&[x, y, z]| airy(bot.seen(x, y, z)))
                    }));
            let in_reach = |c: Cell| in_reach_set.as_ref().is_none_or(|s| s.contains(&c));
            let above = (seed.x, seed.y + 1, seed.z);
            {
                let mut view = bot.view(&self.f);
                let view: &mut dyn StanceView = &mut *view;
                if seed.kind == Kind::Untemp && !self.f.ledger.has(above) {
                    let mut d = 0;
                    while d < 64 && self.f.ledger.has((seed.x, seed.y - 1 - d, seed.z)) {
                        d += 1;
                    }
                    let fc2 = fl.as_ref().and_then(|fl| fl.cost.get(&above).copied());
                    let placed = fl
                        .as_ref()
                        .and_then(|fl| fl.placed.get(&above).copied())
                        .unwrap_or(0.0);
                    // (`view.fits` where the JS's && reaches it: the JS asks the view only then)
                    if d >= 4
                        && view.fits(above.0, above.1, above.2)
                        && !blocked.at(above.0, above.1, above.2)
                        && in_reach(above)
                        && fl.is_some()
                        && fc2.is_some()
                        && placed <= 0.0
                    {
                        best = Some(Best {
                            f: above,
                            batch: vec![Claimed {
                                tk: seed.clone(),
                                way: Way::Descend,
                            }],
                            reach: 0,
                            no_way: 0,
                            worth: 1.0,
                        });
                    }
                }
                // (TASK-092) the access columns' cells within reach first: standing in one costs no pillar, and nearer stances
                // (pillars) filled the 40 candidates before a column three columns away was looked at
                let c0 = tk_c(&seed);
                let col_cells: Vec<Cell> = self
                    .f
                    .scaffold_cols
                    .iter()
                    .filter(|col| col.temp)
                    .flat_map(|col| {
                        (c0.1 - 2..=c0.1 + 1)
                            .filter(move |&y| y >= col.y0 && y <= col.y1)
                            .map(move |y| (col.x, y, col.z))
                    })
                    .filter(|f| js::hypot((f.0 - c0.0) as f64, (f.2 - c0.2) as f64) <= self.o.reach)
                    .collect();
                // (off unless ACCESS_FIRST=1: alone it gave 1023 wrong on build_ci vs 910 without; kept for the diagnostics)
                let first = std::env::var("ACCESS_FIRST").is_ok_and(|v| v == "1");
                let stations = if best.is_some() {
                    Vec::new()
                } else {
                    let mut v = if first { col_cells.clone() } else { Vec::new() };
                    v.extend(stations_around(c0, self.o.reach, down));
                    v
                };
                let mut prev: Option<(bool, Counts, usize)> = None;
                let judge = |prev: Option<(bool, Counts, usize)>,
                             rej: &Counts,
                             n: usize,
                             out: &mut Vec<String>| {
                    let Some((true, snap, n0)) = prev else { return };
                    if n > n0 {
                        out.push("colAccepted".into());
                        return;
                    }
                    let grew = rej
                        .iter()
                        .find(|(k, v)| snap.iter().find(|(a, _)| a == k).map_or(0.0, |e| e.1) < *v);
                    out.push(format!("colRej:{}", grew.map_or("other", |e| e.0.as_str())));
                };
                for f in stations {
                    judge(prev.take(), &rej, cands.len(), &mut col_rej);
                    prev = Some((col_cells.contains(&f), rej.clone(), cands.len()));
                    if cands.len() >= 40 || self.ms() - t0 > 400.0 {
                        break;
                    }
                    // (`this.avoided(name, f)` last, as the JS's `||` reaches it: it reads the clock and drops an expired mark only then)
                    if blocked.at(f.0, f.1, f.2)
                        || blocked.at(f.0, f.1 + 1, f.2)
                        || body_covers(f, tk_c(&seed))
                        || {
                            // (the fields only: the view borrows the facts)
                            match self
                                .bad
                                .get(&name.to_string())
                                .and_then(|s| s.get(&f).copied())
                            {
                                None => false,
                                Some(t) => {
                                    let now2 = (self.now)();
                                    if t < now2 {
                                        if let Some(s) = self.bad.get_mut(&name.to_string()) {
                                            s.delete(&f);
                                        }
                                        false
                                    } else {
                                        true
                                    }
                                }
                            }
                        }
                    {
                        bump(&mut rej, "blocked", 1.0);
                        continue;
                    }
                    if !in_reach(f) {
                        bump(&mut rej, "unreachable", 1.0);
                        out_of_reach += 1;
                        continue;
                    }
                    let fc = fl.as_ref().and_then(|fl| fl.cost.get(&f).copied());
                    if fl.as_ref().is_some_and(|fl| fl.complete) && fc.is_none() {
                        bump(&mut rej, "unreachable", 1.0);
                        out_of_reach += 1;
                        continue;
                    }
                    if view.near_lava(f.0, f.1, f.2) {
                        bump(&mut rej, "lava", 1.0);
                        continue;
                    }
                    // (TASK-090) with climbing on, a body may stand inside a scaffolding column (feet in it, head in it or free): the cap
                    // around the CI sample's 319-high column is clicked from there
                    let scaf = |y: i32, view: &mut dyn StanceView| {
                        view.raw_name(f.0, y, f.2)
                            .is_some_and(|n| S::bare(&n) == "scaffolding")
                    };
                    let in_scaf = climb_on()
                        && scaf(f.1, view)
                        && (scaf(f.1 + 1, view) || view.free(f.0, f.1 + 1, f.2));
                    let dug = !in_scaf && !view.fits(f.0, f.1, f.2);
                    if dug {
                        let diggable_at = |y: i32, view: &mut dyn StanceView| -> bool {
                            if view.free(f.0, y, f.2) {
                                return true;
                            }
                            if has_mr && !view.diggable(f.0, y, f.2) {
                                return false;
                            }
                            if self
                                .task(&key(f.0, y, f.2))
                                .is_some_and(|t| kind_ix(&t) == Kind::Clear)
                            {
                                return true;
                            }
                            if self.t.inside(f.0, y, f.2) {
                                return false;
                            }
                            view.raw_name(f.0, y, f.2).is_some_and(|n| terrain(&n))
                        };
                        let ok = diggable_at(f.1, view)
                            && diggable_at(f.1 + 1, view)
                            && (view.stands(f.0, f.1 - 1, f.2)
                                || view.kind(f.0, f.1 - 1, f.2) == VKind::Solid);
                        if !ok {
                            bump(&mut rej, "solid", 1.0);
                            continue;
                        }
                    }
                    let wet_f = view.kind(f.0, f.1, f.2) == VKind::Water;
                    let standing = wet_f || dug || in_scaf || view.stands(f.0, f.1 - 1, f.2);
                    let mut h: i32 = 0;
                    let mut own_col = false;
                    if !standing && self.own_block {
                        let mut j = 1;
                        while j <= 12
                            && view.free(f.0, f.1 - j, f.2)
                            && facts::own_block_item(&self.t, f.0, f.1 - j, f.2).is_some()
                        {
                            j += 1;
                        }
                        own_col = j > 1 && view.stands(f.0, f.1 - j, f.2);
                    }
                    if !standing
                        && !own_col
                        && self.temps_of.get(&name.to_string()).copied().unwrap_or(0.0) <= 0.0
                    {
                        bump(&mut rej, "unsupported", 1.0);
                        continue;
                    }
                    // known: undefined (None), false (Some(None)), a cost (Some(Some(c)))
                    let known: Option<Option<f64>> = if standing {
                        None
                    } else if own_col {
                        Some(Some(1.0))
                    } else if let Some(fc) = fc {
                        Some(Some(fc))
                    } else {
                        self.reach_known(name, f)
                    };
                    if known == Some(None) {
                        bump(&mut rej, "unsupported", 1.0);
                        continue;
                    }
                    if let Some(Some(kc)) = known {
                        h = 20f64.min((kc / 3.0).ceil()) as i32;
                    } else if !standing {
                        h = 1;
                        while h <= 65
                            && view.free(f.0, f.1 - 1 - h, f.2)
                            && !view.stands(f.0, f.1 - 1 - h, f.2)
                        {
                            h += 1;
                        }
                        if h > 64 || !view.stands(f.0, f.1 - 1 - h, f.2) {
                            let br = bridge_from(view, f)
                                .or_else(|| bridge_map(&mut bms, view, f.1 - 1, f));
                            let Some(br) = br else {
                                bump(&mut rej, "unsupported", 1.0);
                                probe.get_or_insert_with(Vec::new).push(f);
                                continue;
                            };
                            h = 4 + br;
                        } else {
                            let mut okp = true;
                            let mut j = 1;
                            while j <= h && okp {
                                if !view.placeable(f.0, f.1 - j, f.2) {
                                    okp = false;
                                }
                                j += 1;
                            }
                            if !okp {
                                bump(&mut rej, "unsupported", 1.0);
                                probe.get_or_insert_with(Vec::new).push(f);
                                continue;
                            }
                        }
                    }
                    let may_build_up = self.wrapping
                        || self.endgame
                        || self
                            .f
                            .ledger
                            .get(tk_c(&seed))
                            .is_some_and(|e| &*e.by == name);
                    let placed_f = fl
                        .as_ref()
                        .and_then(|fl| fl.placed.get(&f).copied())
                        .unwrap_or(0.0);
                    if seed.kind == Kind::Untemp
                        && !may_build_up
                        && (!standing || (fl.is_some() && placed_f > 0.0))
                    {
                        bump(&mut rej, "unsupported", 1.0);
                        continue;
                    }
                    if lonely
                        && (standing
                            || dug
                            || wet_f
                            || (f.0 - seed.x).abs()
                                + (f.1 - 1 - seed.y).abs()
                                + (f.2 - seed.z).abs()
                                != 1)
                    {
                        bump(&mut rej, "nothingToClick", 1.0);
                        continue;
                    }
                    let eye = eye_of([f.0 as f64 + 0.5, f.1 as f64, f.2 as f64 + 0.5], false);
                    if box_dist(eye, tk_c(&seed)) > self.o.reach {
                        bump(&mut rej, "far", 1.0);
                        continue;
                    }
                    let reach: Vec<TaskRef> = near(eye)
                        .into_iter()
                        .filter(|t| !body_covers(f, tk_c(&t.get())))
                        .collect();
                    let guess = js::hypot3(
                        (f.0 - me.0) as f64,
                        (f.1 - me.1) as f64,
                        (f.2 - me.2) as f64,
                    ) * 0.08
                        + if standing || own_col {
                            0.0
                        } else {
                            10.0 + 3.0 * h as f64
                        }
                        + if dug { 20.0 } else { 0.0 };
                    let tall = if !standing && !own_col && h > 1 {
                        15.0 + 4.0 * h as f64
                    } else {
                        0.0
                    };
                    let same_col = if on_own_col && f.0 == me.0 && f.2 == me.2 {
                        8.0
                    } else {
                        0.0
                    };
                    let score = reach.len() as f64 - tall + same_col
                        - match fc {
                            Some(fc) => fc * 0.1,
                            None => guess + if fl.is_some() { 10.0 } else { 0.0 },
                        };
                    cands.push(Cand {
                        f,
                        standing,
                        dug,
                        reach,
                        score,
                        tall,
                    });
                }
                judge(prev.take(), &rej, cands.len(), &mut col_rej);
            }
            for k in col_rej {
                self.inc(&k);
            }
            cands.sort_by(|a, b| js_cmp(b.score - a.score));
            if best.is_none() {
                // the stance whose batch (what can really be clicked from it, chains included) is largest among the first
                // EVAL that reach the seed at all: a stance at height costs a pillar, so it should serve as many cells as it can
                let mut tried = 0;
                let t_eval = self.ms();
                for c in cands.iter().take(12) {
                    if tried >= EVAL || (tried > 0 && self.ms() - t_eval > 120.0) {
                        break;
                    }
                    let mut over = self.world_over(
                        if c.standing { None } else { Some(c.f) },
                        if c.dug { Some(c.f) } else { None },
                    );
                    let Some(way) = self.way(bot, &over, &seed, Stance::at(c.f), false) else {
                        bump(&mut rej, "way", 1.0);
                        continue;
                    };
                    let mut batch = vec![Claimed {
                        tk: seed.clone(),
                        way,
                    }];
                    for tr in &c.reach {
                        if tr.ptr_eq(&seed_r) || batch.len() >= BATCH {
                            continue;
                        }
                        let tk = tr.snap();
                        if let Some(w) = self.way(bot, &over, &tk, Stance::at(c.f), false) {
                            batch.push(Claimed { tk, way: w });
                        }
                    }
                    if seed.kind == Kind::Place {
                        self.widen(bot, &mut over, c.f, &mut batch, has, now);
                    }
                    let nw = c.reach.len() as i64 + 1 - batch.len() as i64;
                    tried += 1;
                    // (TASK-092: weighing the pillar here, batch - tall / 4, made build_ci worse in both arms: 1202 / 1043 vs 910 / 961)
                    let worth = batch.len() as f64;
                    if best.as_ref().is_none_or(|b| worth > b.worth) {
                        best = Some(Best {
                            f: c.f,
                            batch,
                            reach: c.reach.len(),
                            no_way: nw,
                            worth,
                        });
                    }
                    if c.reach.len() < 2 {
                        break;
                    }
                }
            }
            if best.is_none()
                && seed.kind == Kind::Untemp
                && bot.view(&self.f).fits(above.0, above.1, above.2)
                && !blocked.at(above.0, above.1, above.2)
                && in_reach(above)
            {
                let fc2 = fl.as_ref().and_then(|fl| fl.cost.get(&above).copied());
                let placed = fl
                    .as_ref()
                    .and_then(|fl| fl.placed.get(&above).copied())
                    .unwrap_or(0.0);
                if fl.is_some() && fc2.is_some() && placed <= 0.0 {
                    best = Some(Best {
                        f: above,
                        batch: vec![Claimed {
                            tk: seed.clone(),
                            way: Way::Descend,
                        }],
                        reach: 0,
                        no_way: 0,
                        worth: 1.0,
                    });
                }
            }
            let Some(best) = best else {
                let pl: Vec<f64> = self
                    .probe_log
                    .get(&name.to_string())
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| now - t < 60000.0)
                    .collect();
                self.probe_log.set(name.to_string(), pl.clone());
                if probe.as_ref().is_some_and(|p| !p.is_empty()) && pl.len() < 6 {
                    let mut pl = pl;
                    let mut l = self
                        .probes
                        .get(&name.to_string())
                        .cloned()
                        .unwrap_or_default();
                    for f in probe.take().unwrap_or_default().into_iter().take(3) {
                        if l.len() < 3 && self.reach_known(name, f).is_none() {
                            l.push(f);
                            pl.push(now);
                        }
                    }
                    self.probe_log.set(name.to_string(), pl);
                    let nl = l.len();
                    self.probes.set(name.to_string(), l);
                    if nl > 0 {
                        continue;
                    }
                }
                let unreachable = rej
                    .iter()
                    .find(|e| e.0 == "unreachable")
                    .map_or(0.0, |e| e.1);
                if unreachable != 0.0 && cands.is_empty() {
                    continue;
                }
                self.cool.set(seed.k.clone(), now + 6000.0);
                // (TASK-090) or stances were there and no click from any of them gives the state: a support beside makes one
                let no_click = rej.iter().any(|e| e.0 == "way" && e.1 > 0.0);
                if (lonely || no_click)
                    && seed.kind == Kind::Place
                    && self.scaffold_for_task(&seed_r)
                {
                    self.no_stance.delete(&seed.k);
                    continue;
                }
                if matches!(seed.kind, Kind::Fill | Kind::Seal) {
                    self.cool.set(seed.k.clone(), now + 30000.0);
                    continue;
                }
                let ns = self
                    .no_stance
                    .get(&seed.k)
                    .copied()
                    .filter(|v| *v != 0.0)
                    .unwrap_or(now);
                self.no_stance.set(seed.k.clone(), ns);
                if now - ns > 20000.0 && self.unblock(bot, name, &seed_r, &cands) {
                    continue;
                }
                if now - ns > 60000.0 {
                    self.park(&seed_r, &format!("no stance ({} in range)", cands.len()));
                    self.del_task(&seed.k);
                    let wn = if seed.i >= 0 {
                        S::bare(&self.want(&seed).name).to_string()
                    } else {
                        "outside".into()
                    };
                    let holds = bot
                        .seen(seed.x, seed.y, seed.z)
                        .map_or("undefined".into(), |h| h.name);
                    let nb: Vec<String> = ["up", "down", "north", "south", "west", "east"]
                        .iter()
                        .zip([
                            [0, 1, 0],
                            [0, -1, 0],
                            [0, 0, -1],
                            [0, 0, 1],
                            [-1, 0, 0],
                            [1, 0, 0],
                        ])
                        .map(|(d, o)| {
                            let h = bot.seen(seed.x + o[0], seed.y + o[1], seed.z + o[2]);
                            format!(
                                "{d}:{}",
                                h.map_or("?".into(), |h| S::bare(&h.name).to_string())
                            )
                        })
                        .collect();
                    self.say(&format!(
                        "parked {} {} ({wn}): no stance reaches it ({} stances in range; rejected {}; the cell holds {holds}; neighbours {})",
                        seed.kind.name(),
                        seed.k,
                        cands.len(),
                        counts_json(&rej),
                        nb.join(" ")
                    ));
                    self.frontier_now();
                }
                continue;
            };
            let si = doable
                .iter()
                .position(|t| t.ptr_eq(&seed_r))
                .map_or(0, |i| i + 1);
            self.last_claim_info = Some(format!(
                "scanned {scanned}, ready {}, doable {}, seeds to here {si}, batch {}, {} ms in seeds",
                ready.len(),
                doable.len(),
                best.batch.len(),
                js::num_str(self.ms() - t0)
            ));
            if seed.kind == Kind::Place {
                let q = self.pstat.get_or_insert_with(PStat::default);
                q.n += 1.0;
                q.ready += ready.len() as f64;
                q.doable += doable.len() as f64;
                q.batch += best.batch.len() as f64;
                q.reach += best.reach as f64;
                q.no_way += best.no_way.max(0) as f64;
            }
            let bf = best.f;
            let mut tasks: Vec<Claimed<B::Way, B::Click>> = best
                .batch
                .into_iter()
                .filter(|t| {
                    t.descend()
                        || !(matches!(t.tk.kind, Kind::Clear | Kind::Untemp)
                            && t.tk.x == bf.0
                            && t.tk.z == bf.2
                            && t.tk.y == bf.1 - 1)
                })
                .collect();
            tasks.sort_by(|a, b| {
                let (a, b) = (&a.tk, &b.tk);
                let ac = a.kind == Kind::Clear;
                let bc = b.kind == Kind::Clear;
                let first = if ac != bc {
                    if ac {
                        -1.0
                    } else {
                        1.0
                    }
                } else {
                    0.0
                };
                if first != 0.0 {
                    return js_cmp(first);
                }
                let second = if ac {
                    (b.y - a.y) as f64
                } else {
                    (a.y - b.y) as f64
                };
                if second != 0.0 {
                    return js_cmp(second);
                }
                let third = (a.x - b.x) as f64;
                if third != 0.0 {
                    return js_cmp(third);
                }
                js_cmp((a.z - b.z) as f64)
            });
            if tasks.is_empty() {
                self.cool.set(seed.k.clone(), now + 3000.0);
                continue;
            }
            self.stall_since = 0.0;
            for t in &tasks {
                self.claim_set(&t.tk.k, name);
            }
            self.bot_set(
                name,
                BotRec {
                    station: Some([bf, (bf.0, bf.1 + 1, bf.2)]),
                    pos: Some(me),
                },
            );
            // (TASK-092) a station in an access column
            if self
                .f
                .scaffold_cols
                .iter()
                .any(|c| c.temp && c.x == bf.0 && c.z == bf.2)
            {
                self.inc("stationAccess");
            }
            if let Some(a) = &tour {
                self.tour.idle_since.delete(&name.to_string());
                self.inc(if a.has(seed.x, seed.y, seed.z) {
                    "tourIn"
                } else {
                    "tourOut"
                });
            }
            return Some(Claim::Work {
                station: bf,
                tasks,
                run: None,
            });
        }
        if now - self.frontier_at > 5000.0 {
            self.frontier_at = now;
            self.frontier_now();
        }
        self.stall(bot, now);
        if in_reach_set.is_some() && out_of_reach > 0 {
            self.pocketed.set(name.to_string(), ());
        } else if let Some(fl) = fl.as_ref().filter(|fl| fl.complete && out_of_reach > 0) {
            self.pocketed.set(name.to_string(), ());
            self.reach_of.set(
                name.to_string(),
                ReachOf {
                    from: fl.from.clone(),
                    cells: fl.cost.keys().copied().collect(),
                },
            );
        }
        self.last_claim_info = Some(format!(
            "no stance: scanned {scanned}, ready {}, doable {}, {} ms in seeds",
            ready.len(),
            doable.len(),
            js::num_str(self.ms() - t0)
        ));
        {
            let mut need = Counts::new();
            for t in &ready {
                if in_doable(&doable, t) {
                    continue;
                }
                self.add_needs(&mut need, &t.snap(), skip);
            }
            if !need.is_empty() {
                return Some(Claim::Need(self.share(need)));
            }
        }
        if now - self.diag_at > 30000.0 {
            self.diag_at = now;
            let mut why: Counts = vec![
                ("claimed".into(), 0.0),
                ("under a cell to clear".into(), 0.0),
                ("above the window".into(), 0.0),
            ];
            let mut n = 0usize;
            let list: Vec<TaskRef> = self.tasks.values().cloned().collect();
            for tr in &list {
                let tk = tr.snap();
                if self.claims.has(&tk.k) {
                    bump(&mut why, "claimed", 1.0);
                    continue;
                }
                if tk.kind.placing()
                    && self.stage == Stage::Place
                    && tk.y as f64 > self.top_at(tk.x, tk.y, tk.z)
                {
                    bump(&mut why, "above the window", 1.0);
                    continue;
                }
                n += 1;
                if n - 1 > 4000 {
                    bump(&mut why, "not looked at", 1.0);
                    continue;
                }
                let w = self.why_not(tr, bot, now);
                let w = cut_space_digit(&w);
                let w = waits_for(&w, "waits for a dependency");
                let w = match w.find("next to ") {
                    Some(i) => format!("{}next to a fluid", &w[..i]),
                    None => w,
                };
                bump(&mut why, &w, 1.0);
            }
            {
                let mut low: Vec<TaskRef> = list
                    .iter()
                    .filter(|t| {
                        let tk = t.get();
                        tk.kind == Kind::Place && !self.parked.has(&tk.k)
                    })
                    .cloned()
                    .collect();
                low.sort_by(|a, b| js_cmp((a.get().y - b.get().y) as f64));
                low.truncate(5);
                let parts: Vec<String> = low
                    .iter()
                    .map(|t| {
                        let tk = t.snap();
                        let wn = if tk.i >= 0 {
                            S::bare(&self.want(&tk).name).to_string()
                        } else {
                            String::new()
                        };
                        let w = head(&self.why_not(t, bot, now), 60);
                        format!(
                            "{} {wn} ({w}{}{}{})",
                            tk.k,
                            if self.claims.has(&tk.k) {
                                ", claimed"
                            } else {
                                ""
                            },
                            if self.no_stance.has(&tk.k) {
                                ", no stance"
                            } else {
                                ""
                            },
                            match self.fails.get(&tk.k) {
                                Some(f) if *f != 0.0 => format!(", x{}", js::num_str(*f)),
                                _ => String::new(),
                            }
                        )
                    })
                    .collect();
                self.say(&format!("lowest cells left: {}", parts.join(" | ")));
            }
            let first: Vec<String> = doable
                .iter()
                .take(3)
                .map(|t| {
                    let tk = t.get();
                    format!("{} {}", tk.kind.name(), tk.k)
                })
                .collect();
            self.say(&format!(
                "claim by {name}: {} ready, {} doable with what it carries, no stance for the first {} ({}); the others: {}; frontier {}",
                ready.len(),
                doable.len(),
                12.min(doable.len()),
                first.join(", "),
                counts_json(&why),
                js::num_str(self.frontier)
            ));
        }
        None
    }

    /// `claimNext(bot, name, prev, has, now)`: the next stance along the line of the last batch, or None.
    pub fn claim_next<B: JobBot>(
        &mut self,
        bot: &mut B,
        name: &str,
        prev: &Prev,
        has: &dyn Fn(&str) -> f64,
        now: f64,
    ) -> Option<Claim<B::Way, B::Click>> {
        if self.wrapping
            || self.relaxed
            || matches!(self.stage, Stage::Survey | Stage::Settle)
            || prev.placed.is_empty()
        {
            return None;
        }
        let f0 = prev.station;
        let xs: Vec<i32> = prev.placed.iter().map(|c| c.0).collect();
        let zs: Vec<i32> = prev.placed.iter().map(|c| c.2).collect();
        let span =
            |v: &[i32]| v.iter().max().copied().unwrap_or(0) - v.iter().min().copied().unwrap_or(0);
        let ax = if span(&xs) >= span(&zs) {
            [1, 0]
        } else {
            [0, 1]
        };
        let dirs = match prev.dir {
            Some(d) => [d, [-d[0], -d[1]]],
            None => [ax, [-ax[0], -ax[1]]],
        };
        let blocked = self.stand_blocked(name);
        let floors: HashSet<String> = self
            .bots
            .iter()
            .filter(|(n, _)| *n != name)
            .filter_map(|(_, b)| b.pos.map(|p| key(p.0, p.1 - 1, p.2)))
            .collect();
        let eye0 = eye_of([f0.0 as f64 + 0.5, f0.1 as f64, f0.2 as f64 + 0.5], false);
        let mut best: Option<(Cell, Vec<TaskRef>, usize, [i32; 2])> = None;
        for d in dirs {
            for s in 1..=3 {
                let f = (f0.0 + d[0] * s, f0.1, f0.2 + d[1] * s);
                let stop = {
                    let mut view = bot.view(&self.f);
                    !view.fits(f.0, f.1, f.2) || !view.stands(f.0, f.1 - 1, f.2)
                };
                if stop
                    || blocked.at(f.0, f.1, f.2)
                    || blocked.at(f.0, f.1 + 1, f.2)
                    || self.f.ledger.has((f.0, f.1 - 1, f.2))
                {
                    break;
                }
                let eye = eye_of([f.0 as f64 + 0.5, f.1 as f64, f.2 as f64 + 0.5], false);
                let mut cand: Vec<TaskRef> = Vec::new();
                for dy in -2..=3 {
                    for dx in -5..=5 {
                        for dz in -5..=5 {
                            let Some(tr) = self.task(&key(f.0 + dx, f.1 + dy, f.2 + dz)) else {
                                continue;
                            };
                            let tk = tr.snap();
                            if tk.kind != Kind::Place
                                || self.claims.has(&tk.k)
                                || self.parked.has(&tk.k)
                                || floors.contains(&tk.k)
                                || body_covers(f, tk_c(&tk))
                                || box_dist(eye, tk_c(&tk)) > self.o.reach
                            {
                                continue;
                            }
                            if !self.carries(&tk, has) {
                                continue;
                            }
                            if !self.ready(&tr, bot, now, None, false) {
                                continue;
                            }
                            cand.push(tr);
                        }
                    }
                }
                let fresh = cand
                    .iter()
                    .filter(|t| box_dist(eye0, tk_c(&t.get())) > self.o.reach)
                    .count();
                if fresh == 0 {
                    continue;
                }
                if best.as_ref().is_none_or(|b| fresh > b.2) {
                    best = Some((f, cand, fresh, d));
                }
                if fresh >= 3 {
                    break;
                }
            }
            if best.is_some() {
                break;
            }
        }
        let (bf, mut cand, _, bd) = best?;
        let mut over = self.world_over(None, None);
        let mut batch: Vec<Claimed<B::Way, B::Click>> = Vec::new();
        cand.sort_by(|a, b| js_cmp((a.get().y - b.get().y) as f64));
        for tr in &cand {
            if batch.len() >= BATCH {
                break;
            }
            let tk = tr.snap();
            if let Some(w) = self.way(bot, &over, &tk, Stance::at(bf), false) {
                batch.push(Claimed { tk, way: w });
            }
        }
        if batch.is_empty() {
            return None;
        }
        self.widen(bot, &mut over, bf, &mut batch, has, now);
        batch.sort_by(|a, b| {
            let (a, b) = (&a.tk, &b.tk);
            js_cmp(if a.y != b.y {
                (a.y - b.y) as f64
            } else if a.x != b.x {
                (a.x - b.x) as f64
            } else {
                (a.z - b.z) as f64
            })
        });
        // under a plan: a task stays in the batch only when its predecessors stand or go earlier in it (the rest waits for a later claim)
        if self.plan.is_some() {
            let mut earlier: HashSet<Cell> = HashSet::new();
            let mut kept = Vec::new();
            for c in batch {
                if self.plan_allows(&c.tk, &earlier) {
                    earlier.insert((c.tk.x, c.tk.y, c.tk.z));
                    kept.push(c);
                }
            }
            batch = kept;
            if batch.is_empty() {
                return None;
            }
        }
        for t in &batch {
            self.claim_set(&t.tk.k, name);
        }
        let me = bot.feet();
        self.bot_set(
            name,
            BotRec {
                station: Some([bf, (bf.0, bf.1 + 1, bf.2)]),
                pos: Some(me),
            },
        );
        self.inc("runSteps");
        self.stall_since = 0.0;
        // (TASK-092) a station in an access column
        if self
            .f
            .scaffold_cols
            .iter()
            .any(|c| c.temp && c.x == bf.0 && c.z == bf.2)
        {
            self.inc("stationAccess");
        }
        Some(Claim::Work {
            station: bf,
            tasks: batch,
            run: Some(bd),
        })
    }

    /// `report(name, results, now)`: what held, what did not.
    pub fn report(&mut self, name: &str, results: &[Done], now: f64) {
        {
            let rec = self.record(name);
            for r in results {
                if r.ok {
                    rec.ok.push(now);
                } else if r.why.as_deref() != Some("skipped") {
                    rec.bad.push(now);
                }
            }
        }
        if results.iter().any(|r| r.ok) {
            self.ok_at = now;
            self.quiet_logged = false;
        }
        for r in results {
            if r.ok && r.tk.kind == Kind::Place {
                self.scaffold_served(&r.tk.k, "its block stands");
            }
        }
        for r in results {
            let tk = &r.tk;
            self.claim_del(&tk.k);
            if r.ok {
                if let Some(after) = tk.after {
                    if let Some(o) = self.task(&tk.k) {
                        self.set_kind(&o, after);
                        o.get().after = None;
                        self.cool.set(tk.k.clone(), now + 500.0);
                    }
                    self.inc("cleared");
                    continue;
                }
            }
            if r.ok && tk.kind == Kind::Place {
                if let Some(it) = self.item_of(tk) {
                    if !self.used.has(&name.to_string()) {
                        self.used.set(name.to_string(), OrdMap::new());
                    }
                    if let Some(u) = self.used.get_mut(&name.to_string()) {
                        u.set(it, now);
                    }
                }
            }
            if r.ok {
                self.del_task(&tk.k);
                self.inc(stat_key(tk.kind));
                if tk.kind == Kind::Contents {
                    self.contents_done.insert(tk.k.clone());
                }
                if tk.kind == Kind::Untemp {
                    self.f.ledger.check(tk_c(tk), "air");
                }
                if tk.kind == Kind::Scaffold {
                    self.scaffolds.insert(tk.k.clone());
                    if let Some(fr) = &tk.for_ {
                        self.scaf_next.set(name.to_string(), fr.clone());
                    }
                }
                if tk.kind == Kind::Place {
                    self.scaffold_served(&tk.k, "its block stands");
                    self.contents_after(tk);
                }
                if tk.kind == Kind::Fill {
                    self.after_fill(tk);
                }
                if matches!(tk.kind, Kind::Fill | Kind::Seal) {
                    self.fluid_left = self
                        .tasks
                        .values()
                        .any(|q| matches!(kind_ix(q), Kind::Fill | Kind::Seal));
                }
                if matches!(tk.kind, Kind::Place | Kind::Fix | Kind::Clear) {
                    self.lowered(tk);
                }
                continue;
            }
            if r.why.as_deref() == Some("skipped") {
                let sk = self.skips.get(&tk.k).copied().unwrap_or(0.0) + 1.0;
                self.skips.set(tk.k.clone(), sk);
                self.cool.set(tk.k.clone(), now + 1500.0);
                if sk % 20.0 != 0.0 {
                    continue;
                }
            }
            let why = r.why.clone().unwrap_or_else(|| "undefined".into());
            if tk.kind.stage() == Stage::Late {
                self.say(&format!(
                    "{name}: {} {} failed: {why}",
                    tk.kind.name(),
                    tk.k
                ));
            }
            let n = self.fails.get(&tk.k).copied().unwrap_or(0.0) + 1.0;
            self.fails.set(tk.k.clone(), n);
            self.inc("failed");
            self.cool.set(tk.k.clone(), now + 2000.0 * n.min(5.0));
            if n >= MAX_FAILS && matches!(tk.kind, Kind::Fill | Kind::Seal) {
                self.fails.set(tk.k.clone(), 0.0);
                self.cool.set(tk.k.clone(), now + 60000.0);
                continue;
            }
            if n >= MAX_FAILS {
                let w = match &r.why {
                    Some(w) if !w.is_empty() => w.clone(),
                    _ => "failed".into(),
                };
                let tr = TaskRef::new(tk.clone());
                self.park(&tr, &w);
                self.del_task(&tk.k);
                self.say(&format!(
                    "parked {} {} after {} tries: {why}",
                    tk.kind.name(),
                    tk.k,
                    js::num_str(n)
                ));
                self.frontier_now();
            }
        }
    }
}

fn tk_c(t: &Task) -> Cell {
    (t.x, t.y, t.z)
}
