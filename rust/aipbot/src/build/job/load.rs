//! A BuildJob built from the JS job's state as data (scripts/bot/corpus/crew_dump.js `dump(job)`, FORMAT 8 `crew_claim`; docs/proposed/bot-rust/
//! corpus.md section 2.7): the crew L4 starts a Rust job where the recorded JS job stood at a claim. Every field the JS job had is read into
//! its Rust field; the JS fields the port has no field for are listed in [`Loaded::ignored`] (a reader decides whether they matter).
//!
//! The dump's tags: `{"$f": "-0" | "NaN" | "Infinity" | "-Infinity"}`, `{"$m": [[k, v] ...]}` (a Map), `{"$s": [...]}` (a Set), `{"$t": i}`
//! (task object i: one [`TaskRef`] per i, so the same object in several maps is one task here too), `{"$u": 1}` (undefined), `{"$fn": ..}`,
//! `{"$c": ..}` (not data); a task's `portal` is `{"$portal": i}`, its `goal` `{"$goal": i}` (indices into the target's lists).

use super::*;
use crate::build::ledger::{State as LState, Totals};
use crate::build::task::Fix;

/// A loaded job: the job, its task objects by dump number, the JS fields not read.
pub struct Loaded {
    pub job: BuildJob,
    pub tasks: Vec<TaskRef>,
    pub ignored: Vec<String>,
}

/// The JS fields with no Rust job field that job.js never reads: its own unused ones (noPath, lit), the drive's (drive.js keeps its
/// bookkeeping on the job object; the port keeps it in `drive::DriveShared`) and the recorder's claim counter.
const KNOWN_IGNORED: &[&str] = &[
    "noPath",
    "lit",
    "dims",
    "progressAt",
    "supplyTried",
    "supplyReading",
    "packs",
    "anchorTry",
    "anchorBusy",
    "anchorFails",
    "gate",
    "groundAt",
    "guardStops",
    "guardMin",
    "matAt",
    "stockAt",
    "lastTrip",
    "spotRes",
    "outOf",
    "inPit",
    "_machineSeen",
    "bedAt",
    "bedFails",
    "bedLog",
    "spawnSet",
    "claimWhy",
    "claimWhyAt",
    "claimTasks",
    "claimTasksN",
    "depot",
    "clearLog",
    "contentsLog",
    "drops",
    "edgeAt",
    "fullLog",
    "groundLog",
    "handAt",
    "leftLog",
    "noFetchAt",
    "noItem",
    "pocketBack",
    "quarryAt",
    "rechargeAt",
    "repacking",
    "sites",
    "surfAt",
    "told",
    "tossAt",
    "unreg",
    "__crewN",
];

fn num(v: &Json) -> Option<f64> {
    match v {
        Json::Num(x) => Some(*x),
        Json::Obj(_) => match v.get("$f").str() {
            Some("-0") => Some(-0.0),
            Some("NaN") => Some(f64::NAN),
            Some("Infinity") => Some(f64::INFINITY),
            Some("-Infinity") => Some(f64::NEG_INFINITY),
            _ => None,
        },
        _ => None,
    }
}
fn numd(v: &Json, d: f64) -> f64 {
    num(v).unwrap_or(d)
}
fn undef(v: &Json) -> bool {
    v.is_null() || !v.get("$u").is_null()
}
fn truthy(v: &Json) -> bool {
    match v {
        Json::Bool(b) => *b,
        Json::Null => false,
        Json::Num(x) => *x != 0.0 && !x.is_nan(),
        Json::Str(s) => !s.is_empty(),
        Json::Obj(_) => v.get("$u").is_null(),
        Json::Arr(_) => true,
    }
}
fn ostr(v: &Json) -> Option<String> {
    v.str().map(str::to_string)
}
/// The entries of a `{"$m": ...}` (none for anything else).
fn entries(v: &Json) -> Vec<(&Json, &Json)> {
    v.get("$m")
        .items()
        .iter()
        .map(|e| (e.at(0), e.at(1)))
        .collect()
}
/// The members of a `{"$s": ...}`.
fn members(v: &Json) -> &[Json] {
    v.get("$s").items()
}
fn cell(v: &Json) -> Option<Cell> {
    Some((
        num(v.get("x"))? as i32,
        num(v.get("y"))? as i32,
        num(v.get("z"))? as i32,
    ))
}
fn counts(v: &Json) -> Counts {
    let mut c = Counts::new();
    if let Json::Obj(o) = v {
        for (k, x) in o {
            if let Some(n) = num(x) {
                c.push((k.clone(), n));
            }
        }
    }
    c
}
/// The dump's tags taken out of a value the job keeps as JSON (stats): numbers back, Maps / Sets as arrays.
fn plain(v: &Json) -> Json {
    match v {
        Json::Obj(o) => {
            if let Some(n) = num(v) {
                return Json::Num(n);
            }
            if !v.get("$m").is_null() {
                return Json::Arr(
                    entries(v)
                        .into_iter()
                        .map(|(k, x)| Json::Arr(vec![plain(k), plain(x)]))
                        .collect(),
                );
            }
            if !v.get("$s").is_null() {
                return Json::Arr(members(v).iter().map(plain).collect());
            }
            // (a key whose value is undefined: JSON.stringify leaves it out, as the JS's state line does)
            Json::Obj(
                o.iter()
                    .filter(|(_, x)| !(matches!(x, Json::Obj(_)) && !x.get("$u").is_null()))
                    .map(|(k, x)| (k.clone(), plain(x)))
                    .collect(),
            )
        }
        Json::Arr(a) => Json::Arr(a.iter().map(plain).collect()),
        _ => v.clone(),
    }
}
fn stage_of(s: &str) -> Option<Stage> {
    Some(match s {
        "survey" => Stage::Survey,
        "prepare" => Stage::Prepare,
        "place" => Stage::Place,
        "late" => Stage::Late,
        "cleanup" => Stage::Cleanup,
        "settle" => Stage::Settle,
        _ => return None,
    })
}
fn st_of(v: &Json) -> St {
    let props: js::Props = match v.get("props") {
        Json::Obj(o) => o
            .iter()
            .map(|(k, x)| {
                (
                    k.clone(),
                    x.str().map_or_else(|| x.to_string(), str::to_string),
                )
            })
            .collect(),
        _ => Vec::new(),
    };
    St::new(v.get("name").str().unwrap_or("air"), props)
}

/// One task object of the dump.
fn task_of(v: &Json, t: &Target) -> Result<Task, String> {
    let kind = v
        .get("kind")
        .str()
        .and_then(Kind::parse)
        .ok_or_else(|| format!("task kind {}", v.get("kind")))?;
    let k = v.get("k").str().ok_or("task without k")?.to_string();
    let mut tk = Task::new(
        k.clone(),
        kind,
        numd(v.get("i"), -1.0) as i64,
        [
            numd(v.get("x"), 0.0) as i32,
            numd(v.get("y"), 0.0) as i32,
            numd(v.get("z"), 0.0) as i32,
        ],
    );
    if truthy(v.get("want")) {
        tk.want = Some(st_of(v.get("want")));
    }
    tk.wrong = truthy(v.get("wrong"));
    if kind == Kind::Fix {
        let look = v.get("look");
        tk.fix = Some(Fix {
            clicks: num(v.get("clicks")).unwrap_or(f64::NAN),
            look_h: if undef(look) {
                None
            } else if undef(look.get("h")) {
                Some(None)
            } else {
                Some(ostr(look.get("h")))
            },
        });
    }
    if let Some(p) = num(v.get("portal").get("$portal")) {
        tk.portal = (p >= 0.0).then_some(p as usize);
    }
    if kind == Kind::Contents {
        tk.goal = t.contents.iter().position(|g| g.k == k);
    }
    tk.waterlogged = truthy(v.get("waterlogged"));
    tk.convert = truthy(v.get("convert"));
    tk.stage_as = v.get("stageAs").str().and_then(stage_of);
    tk.after = v.get("after").str().and_then(Kind::parse);
    tk.wait_for = ostr(v.get("waitFor"));
    tk.unblock = ostr(v.get("unblock"));
    if !v.get("digBy").get("$s").is_null() {
        tk.dig_by = Some(members(v.get("digBy")).iter().filter_map(ostr).collect());
    }
    tk.loses = ostr(v.get("loses"));
    tk.for_ = ostr(v.get("for"));
    tk.cycle = num(v.get("cycle")).map(|c| c as usize);
    tk.low_since = num(v.get("lowSince"));
    Ok(tk)
}

fn mark(v: &Json) -> Option<Mark> {
    if !truthy(v) {
        return None;
    }
    Some(Mark {
        at: numd(v.get("at"), 0.0),
        why: Arc::from(v.get("why").str().unwrap_or("")),
    })
}
fn lstate(s: &str) -> LState {
    match s {
        "placed" => LState::Placed,
        "removed" => LState::Removed,
        "never" => LState::Never,
        "replaced" => LState::Replaced,
        _ => LState::Pending,
    }
}
fn entry_of(v: &Json) -> Option<Entry> {
    let a = |k: &str| -> Arc<str> { Arc::from(v.get(k).str().unwrap_or("")) };
    let oa = |k: &str| -> Option<Arc<str>> { v.get(k).str().map(Arc::from) };
    Some(Entry {
        c: cell(v)?,
        item: a("item"),
        how: a("how"),
        by: a("by"),
        step: a("step"),
        state: lstate(v.get("state").str().unwrap_or("pending")),
        at: numd(v.get("at"), 0.0),
        seen_at: numd(v.get("seenAt"), 0.0),
        released: mark(v.get("released")),
        orphan: mark(v.get("orphan")),
        keep: if truthy(v.get("keep")) {
            oa("keep")
        } else {
            None
        },
        fails: counts(v.get("fails")),
        last_fail: if truthy(v.get("lastFail")) {
            oa("lastFail")
        } else {
            None
        },
        refused: truthy(v.get("refused")),
        ended_at: num(v.get("endedAt")),
        into: oa("into"),
        wet_ok: truthy(v.get("wetOk")),
        convert: if truthy(v.get("convert")) {
            oa("convert")
        } else {
            None
        },
    })
}
fn who_map(v: &Json) -> OrdMap<String, f64> {
    let mut m = OrdMap::new();
    for (k, x) in entries(v) {
        if let (Some(k), Some(n)) = (k.str(), num(x)) {
            m.set(k.to_string(), n);
        }
    }
    m
}

/// temps.js's ledger from its dump (`ledger` of `dump(job)`).
fn ledger_into(l: &mut TempLedger, v: &Json) {
    for (k, e) in entries(v.get("map")) {
        if let (Some(_), Some(e)) = (k.str(), entry_of(e)) {
            l.map.set(e.c, e);
        }
    }
    for (k, e) in entries(v.get("hist")) {
        if let (Some(_), Some(e)) = (k.str(), entry_of(e)) {
            l.hist.set(e.c, e);
        }
    }
    for (k, s) in entries(v.get("steps")) {
        if let (Some(k), Some(s)) = (k.str(), s.str()) {
            l.steps.set(k.to_string(), Arc::from(s));
        }
    }
    l.seq = numd(v.get("seq"), 0.0) as u64;
    let n = v.get("n");
    l.n = Totals {
        intended: numd(n.get("intended"), 0.0),
        placed: numd(n.get("placed"), 0.0),
        never: numd(n.get("never"), 0.0),
        removed: numd(n.get("removed"), 0.0),
        replaced: numd(n.get("replaced"), 0.0),
        released: numd(n.get("released"), 0.0),
        orphaned: numd(n.get("orphaned"), 0.0),
        kept: numd(n.get("kept"), 0.0),
        failed: counts(n.get("failed")),
        restored: num(n.get("restored")),
    };
    l.by_how = counts(v.get("byHow"));
    l.peak = who_map(v.get("peak"));
    l.peak_ever = who_map(v.get("peakEver"));
    l.over_events = numd(v.get("over").get("events"), 0.0);
    l.over_how = counts(v.get("over").get("how"));
    l.loose_peak = who_map(v.get("loosePeak"));
    l.loose_ever = who_map(v.get("looseEver"));
    l.loose_over_seconds = numd(v.get("looseOver").get("seconds"), 0.0);
    l.loose_over_how = counts(v.get("looseOver").get("how"));
    l.last_loose = v.get("lastLoose").items().iter().filter_map(ostr).collect();
}

impl BuildJob {
    /// The job of a dump (module doc) over target `t`, the clock and the log of the caller. The JS job's `o` (reach, window) is this
    /// port's constants (BuildJob::new); the target is the caller's (the recorded placement).
    pub fn load(
        t: Arc<Target>,
        now: Clock,
        log: Arc<dyn Fn(&str) + Send + Sync>,
        d: &Json,
    ) -> Result<Loaded, String> {
        let mut job = BuildJob::new(t.clone(), now, log);
        let mut table = Vec::new();
        for v in d.get("tasks").items() {
            table.push(TaskRef::new(task_of(v, &t)?));
        }
        let tref = |v: &Json| -> Option<TaskRef> {
            num(v.get("$t")).and_then(|i| table.get(i as usize).cloned())
        };
        let j = d.get("job");
        let mut ignored = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut g = |k: &'static str| -> &Json {
            seen.insert(k);
            j.get(k)
        };
        job.stage = g("stage").str().and_then(stage_of).ok_or("stage")?;
        job.gen = 1;
        for (k, v) in entries(g("tasks")) {
            if let (Some(_), Some(tr)) = (k.str(), tref(v)) {
                job.set_task(&tr);
            }
        }
        for (k, l) in entries(g("buckets")) {
            if let Some(k) = k.str() {
                job.buckets
                    .set(k.to_string(), l.items().iter().filter_map(&tref).collect());
            }
        }
        for (k, v) in entries(g("claims")) {
            if let (Some(k), Some(v)) = (k.str(), v.str()) {
                job.claim_set(k, v);
            }
        }
        let fmap = |v: &Json| -> OrdMap<String, f64> {
            let mut m = OrdMap::new();
            for (k, x) in entries(v) {
                if let (Some(k), Some(x)) = (k.str(), num(x)) {
                    m.set(k.to_string(), x);
                }
            }
            m
        };
        let smap = |v: &Json| -> OrdMap<String, String> {
            let mut m = OrdMap::new();
            for (k, x) in entries(v) {
                if let (Some(k), Some(x)) = (k.str(), x.str()) {
                    m.set(k.to_string(), x.to_string());
                }
            }
            m
        };
        job.fails = fmap(g("fails"));
        job.parked = smap(g("parked"));
        job.cool = fmap(g("cool"));
        for (k, b) in entries(g("bots")) {
            let Some(k) = k.str() else { continue };
            let st = b.get("station");
            let station = match (cell(st.at(0)), cell(st.at(1))) {
                (Some(a), Some(c)) => Some([a, c]),
                _ => None,
            };
            job.bot_set(
                k,
                BotRec {
                    station,
                    pos: cell(b.get("pos")),
                },
            );
        }
        job.skips = fmap(g("skips"));
        job.no_stance = fmap(g("noStance"));
        job.rounds = numd(g("rounds"), 0.0) as u32;
        job.temp_rounds = numd(g("tempRounds"), 0.0) as u32;
        job.history = g("history")
            .items()
            .iter()
            .map(|h| Hist {
                t: numd(h.get("t"), 0.0),
                why: h.get("why").str().unwrap_or("").to_string(),
                stage: h
                    .get("stage")
                    .str()
                    .and_then(stage_of)
                    .unwrap_or(Stage::Survey),
                right: numd(h.get("right"), 0.0) as usize,
                dynamic: numd(h.get("dynamic"), 0.0) as usize,
                unknown: numd(h.get("unknown"), 0.0) as usize,
                by: counts(h.get("by")),
                parked: numd(h.get("parked"), 0.0) as usize,
            })
            .collect();
        job.started = numd(g("started"), job.started);
        job.done = truthy(g("done"));
        let r = g("result");
        if truthy(r) {
            job.result = Some(BuildResult {
                ok: truthy(r.get("ok")),
                right: numd(r.get("right"), 0.0) as usize,
                dynamic: numd(r.get("dynamic"), 0.0) as usize,
                parked: r
                    .get("parked")
                    .items()
                    .iter()
                    .map(|p| {
                        (
                            p.get("k").str().unwrap_or("").to_string(),
                            p.get("why").str().unwrap_or("").to_string(),
                        )
                    })
                    .collect(),
                minutes: numd(r.get("minutes"), 0.0),
                stats: match plain(r.get("stats")) {
                    Json::Obj(o) => {
                        let mut m = OrdMap::new();
                        for (k, v) in o {
                            m.set(k, v);
                        }
                        m
                    }
                    _ => OrdMap::new(),
                },
            });
        }
        let set_of = |v: &Json| -> Option<OrdMap<String, ()>> {
            if v.get("$s").is_null() {
                return None;
            }
            let mut m = OrdMap::new();
            for x in members(v) {
                if let Some(s) = x.str() {
                    m.set(s.to_string(), ());
                }
            }
            Some(m)
        };
        job.available = set_of(g("available"));
        if let Some(s) = g("sealItem").str() {
            job.seal_item = s.to_string();
        }
        for x in members(g("untemps")) {
            if let Some(tr) = tref(x) {
                job.untemps.add(&tr);
            }
        }
        for (k, v) in entries(g("sector")) {
            if let (Some(k), Some(n)) = (k.str(), num(v)) {
                job.sector.set(k.to_string(), n as usize);
            }
        }
        job.temp_item = ostr(g("tempItem"));
        if let Json::Obj(o) = g("time") {
            job.time = OrdMap::new();
            for (k, v) in o {
                job.time.set(k.clone(), numd(v, 0.0));
            }
        }
        if let Json::Obj(o) = plain(g("stats")) {
            job.stats = OrdMap::new();
            for (k, v) in o {
                job.stats.set(k, v);
            }
        }
        job.survey_at = numd(g("surveyAt"), 0.0);
        job.poured_once = truthy(g("pouredOnce"));
        job.endgame = truthy(g("endgame"));
        job.wrapping = truthy(g("wrapping"));
        job.fluid_left = truthy(g("fluidLeft"));
        job.pit_rounds = numd(g("pitRounds"), 0.0) as u32;
        let p = g("pitPhase");
        if truthy(p) {
            let b = p.get("box");
            job.pit_phase = Some(PitPhase {
                box_: PitBox {
                    x0: numd(b.get("x0"), 0.0) as i32,
                    x1: numd(b.get("x1"), 0.0) as i32,
                    z0: numd(b.get("z0"), 0.0) as i32,
                    z1: numd(b.get("z1"), 0.0) as i32,
                    top: numd(b.get("top"), 0.0) as i32,
                    bottom: numd(b.get("bottom"), 0.0) as i32,
                },
                done: truthy(p.get("done")),
                stalled: truthy(p.get("stalled")),
                cells: numd(p.get("cells"), 0.0) as usize,
                at: numd(p.get("at"), 0.0),
                method: p.get("method").str().unwrap_or("sweep").to_string(),
                lanes: numd(p.get("lanes"), 1.0) as usize,
            });
        }
        let pf = g("pitFor");
        if !undef(pf) {
            job.pit_for = Some(if truthy(pf.get("same")) { 1 } else { 0 });
        }
        for x in members(g("contentsDone")) {
            if let Some(s) = x.str() {
                job.contents_done.insert(s.to_string());
            }
        }
        for (k, v) in entries(g("parkedTk")) {
            if let (Some(k), Some(tr)) = (k.str(), tref(v.get("tk"))) {
                job.parked_tk
                    .set(k.to_string(), (tr, numd(v.get("at"), 0.0)));
            }
        }
        for (k, v) in entries(g("revived")) {
            if let (Some(k), Some(n)) = (k.str(), num(v)) {
                job.revived.set(k.to_string(), n as u32);
            }
        }
        job.scaffold_for = smap(g("scaffoldFor"));
        for (k, v) in entries(g("unblocks")) {
            if let Some(k) = k.str() {
                job.unblocks.set(k.to_string(), ostr(v));
            }
        }
        job.lost = fmap(g("lost"));
        let s = g("supply");
        if truthy(s) {
            let mut totals = OrdMap::new();
            if let Json::Obj(o) = s.get("totals") {
                for (k, v) in o {
                    totals.set(k.clone(), numd(v, 0.0));
                }
            }
            job.supply = Some(SupplyTotals { totals });
        }
        job.out_of_stock = set_of(g("outOfStock"));
        let pa = g("_parts");
        if truthy(pa) {
            job.parts = Some((
                pa.get("list")
                    .items()
                    .iter()
                    .map(|q| Part {
                        x0: numd(q.get("x0"), 0.0) as i32,
                        x1: numd(q.get("x1"), 0.0) as i32,
                        z0: numd(q.get("z0"), 0.0) as i32,
                        z1: numd(q.get("z1"), 0.0) as i32,
                        work: numd(q.get("work"), 0.0),
                    })
                    .collect(),
                truthy(pa.get("uniform")),
            ));
        }
        let ts = g("_tileSec");
        if truthy(ts) {
            job.tile_sec = Some((
                numd(ts.get("nx"), 0.0) as i32,
                numd(ts.get("nz"), 0.0) as i32,
                ts.get("at")
                    .items()
                    .iter()
                    .map(|x| numd(x, -1.0) as i32)
                    .collect(),
            ));
        }
        let lo = g("_local");
        if truthy(lo) {
            job.local = Some((
                numd(lo.get("nx"), 0.0) as i32,
                numd(lo.get("nz"), 0.0) as i32,
                lo.get("low")
                    .items()
                    .iter()
                    .map(|x| numd(x, f64::INFINITY))
                    .collect(),
            ));
        }
        job.frontier_max = numd(g("frontierMax"), job.frontier_max);
        job.front_dirty = truthy(g("_frontDirty"));
        job.front_at = numd(g("_frontAt"), 0.0);
        job.frontier = numd(g("frontier"), job.frontier);
        job.clear_top = numd(g("clearTop"), job.clear_top);
        job.win_boost = numd(g("winBoost"), 0.0);
        job.relaxed = truthy(g("relaxed"));
        job.stall_since = numd(g("stallSince"), 0.0);
        job.settle_at = numd(g("settleAt"), 0.0);
        let fw = g("_few");
        if truthy(fw) {
            let n = numd(fw.get("n"), f64::INFINITY);
            job.few = Some((
                numd(fw.get("at"), 0.0),
                if n.is_finite() {
                    n as usize
                } else {
                    usize::MAX
                },
                numd(fw.get("since"), 0.0),
            ));
        }
        for (k, v) in entries(g("used")) {
            if let Some(k) = k.str() {
                job.used.set(k.to_string(), fmap(v));
            }
        }
        for x in members(g("scaffolds")) {
            if let Some(s) = x.str() {
                job.scaffolds.insert(s.to_string());
            }
        }
        job.scaf_next = smap(g("scafNext"));
        for (k, m) in entries(g("known")) {
            let Some(k) = k.str() else { continue };
            let mut o = OrdMap::new();
            for (c, r) in entries(m) {
                if let Some(c) = c.str().and_then(cell_of_key) {
                    o.set(c, (num(r.get("cost")), numd(r.get("until"), 0.0)));
                }
            }
            job.known.set(k.to_string(), o);
        }
        for (k, m) in entries(g("bad")) {
            let Some(k) = k.str() else { continue };
            let mut o = OrdMap::new();
            for (c, t) in entries(m) {
                if let (Some(c), Some(t)) = (c.str().and_then(cell_of_key), num(t)) {
                    o.set(c, t);
                }
            }
            job.bad.set(k.to_string(), o);
        }
        for (k, v) in entries(g("_sn")) {
            if let Some(k) = k.str() {
                job.sn.set(
                    k.to_string(),
                    (numd(v.get("at"), 0.0), counts(v.get("need"))),
                );
            }
        }
        let cn = g("_cn");
        if truthy(cn) {
            job.cn = Some((numd(cn.get("at"), 0.0), counts(cn.get("need"))));
        }
        for (k, v) in entries(g("recs")) {
            if let Some(k) = k.str() {
                let l = |x: &Json| -> Vec<f64> { x.items().iter().filter_map(num).collect() };
                job.recs.set(
                    k.to_string(),
                    Rec {
                        ok: l(v.get("ok")),
                        bad: l(v.get("bad")),
                        empty: l(v.get("empty")),
                    },
                );
            }
        }
        job.ok_at = numd(g("okAt"), job.ok_at);
        job.quiet_logged = truthy(g("_quietLogged"));
        job.nothing_why = ostr(g("nothingWhy"));
        job.last_claim_info = ostr(g("lastClaimInfo"));
        let ps = g("pstat");
        if truthy(ps) {
            job.pstat = Some(PStat {
                n: numd(ps.get("n"), 0.0),
                ready: numd(ps.get("ready"), 0.0),
                doable: numd(ps.get("doable"), 0.0),
                reach: numd(ps.get("reach"), 0.0),
                batch: numd(ps.get("batch"), 0.0),
                no_way: numd(ps.get("noWay"), 0.0),
            });
        }
        for (k, v) in entries(g("probeLog")) {
            if let Some(k) = k.str() {
                job.probe_log
                    .set(k.to_string(), v.items().iter().filter_map(num).collect());
            }
        }
        for (k, v) in entries(g("probes")) {
            if let Some(k) = k.str() {
                job.probes
                    .set(k.to_string(), v.items().iter().filter_map(cell).collect());
            }
        }
        for x in members(g("pocketed")) {
            if let Some(s) = x.str() {
                job.pocketed.set(s.to_string(), ());
            }
        }
        for (k, v) in entries(g("reachOf")) {
            if let Some(k) = k.str() {
                job.reach_of.set(
                    k.to_string(),
                    ReachOf {
                        from: v.get("from").str().unwrap_or("").to_string(),
                        cells: members(v.get("cells"))
                            .iter()
                            .filter_map(|c| c.str().and_then(cell_of_key))
                            .collect(),
                    },
                );
            }
        }
        for (k, v) in entries(g("floods")) {
            if let Some(k) = k.str() {
                let cm = |x: &Json| -> HashMap<Cell, f64> {
                    entries(x)
                        .into_iter()
                        .filter_map(|(c, n)| Some((c.str().and_then(cell_of_key)?, num(n)?)))
                        .collect()
                };
                job.floods.set(
                    k.to_string(),
                    Flood {
                        from: v.get("from").str().unwrap_or("").to_string(),
                        at: numd(v.get("at"), 0.0),
                        cost: cm(v.get("cost")),
                        placed: cm(v.get("placed")),
                        complete: truthy(v.get("complete")),
                    },
                );
            }
        }
        job.temps_of = fmap(g("tempsOf"));
        job.own_block = truthy(g("ownBlock"));
        job.mover_rules = g("moverRules").items().iter().filter_map(ostr).collect();
        let ig = g("_ign");
        if truthy(ig) {
            job.ign = Some((
                if truthy(ig.get("same")) { 1 } else { 0 },
                ig.get("l").items().iter().filter_map(&tref).collect(),
            ));
        }
        job.offer_at = numd(g("_offerAt"), 0.0);
        job.revive_at = numd(g("_reviveAt"), 0.0);
        job.frontier_at = numd(g("_frontierAt"), 0.0);
        job.diag_at = numd(g("diagAt"), 0.0);
        // the drive's facts the crew planner reads (job.columns, routes, depot, sites, anchorAt)
        for (k, v) in entries(g("columns")) {
            let Some(k) = k.str() else { continue };
            let mut it = k.split(',').filter_map(|p| p.parse::<i32>().ok());
            if let (Some(x), Some(z)) = (it.next(), it.next()) {
                job.f.columns.insert(
                    (x, z),
                    (
                        v.get("by").str().unwrap_or("").to_string(),
                        numd(v.get("until"), 0.0),
                    ),
                );
            }
        }
        for (k, v) in entries(g("routes")) {
            if let Some(k) = k.str() {
                let cells: HashSet<Cell> = members(v.get("cells"))
                    .iter()
                    .filter_map(|c| c.str().and_then(cell_of_key))
                    .collect();
                job.f
                    .routes
                    .insert(k.to_string(), (cells, numd(v.get("until"), 0.0)));
            }
        }
        job.f.anchor_at = cell(g("anchorAt"));
        let _ = (g("depot"), g("sites"));
        ledger_into(&mut job.f.ledger, d.get("ledger"));
        // the machines' 5 s answers live on the target (machine.js m.at / m.left): the dump's, the others forgotten
        let mc = g("machineCache");
        let m = machine::machines(&t);
        for mm in &m.machines {
            mm.set_cache(None);
        }
        for e in mc.items() {
            if let (Some(p), Some(at)) = (num(e.at(0)), num(e.at(1))) {
                if let Some(&mi) = m.gate.get(&(p as usize)) {
                    m.machines[mi].set_cache(Some((at, truthy(e.at(2)))));
                }
            }
        }
        if let Json::Obj(o) = j {
            for (k, _) in o {
                if !seen.contains(k.as_str()) && !KNOWN_IGNORED.contains(&k.as_str()) {
                    ignored.push(k.clone());
                }
            }
        }
        Ok(Loaded {
            job,
            tasks: table,
            ignored,
        })
    }
}
