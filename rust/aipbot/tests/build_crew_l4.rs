//! L4 of the build crews' claims on the corpus (FORMAT 8 `crew_claim`, docs/proposed/bot-rust/corpus.md section 2.9, build-crews.md): each
//! recorded claim of the JS job (src/build/job.js claim / claimNext in a live run) made again by the Rust job built from the recorded state
//! (BuildJob::load), with the seams answering what they answered the JS (the bot's world, its feet, the View's rules, place.js's click search,
//! getBack, the pack, the skip rules) and the clock giving the JS's reads in order. Compared: the answer (station, tasks, ways, need, move off),
//! the 21 state lines after the claim, the log lines, the clock reads used, and every seam question the JS was not asked (a miss).
//! Reads AIPBOT_CORPUS (skips when absent; recordings of a newer FORMAT are counted, not read); AIPBOT_L4_RUNS=a,b limits the runs.

mod job_state_common;

use aipbot::build::job::{
    BuildJob, Claim, JobBot, OBlock, Over, Prev, Stance, StanceView, SurveyOut, VKind, Way,
};
use aipbot::build::ledger::Cell;
use aipbot::build::state::St;
use aipbot::build::target::Target;
use aipbot::build::task::{key, Task};
use aipbot::proto::json::{b64_decode, Json};
use aipbot::rec::corpus::{self, Event};
use aipbot::work::jobs::litematic;
use job_state_common::{fnv, state};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn files(root: &Path) -> Vec<PathBuf> {
    let filter: Vec<String> = std::env::var("AIPBOT_L4_RUNS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let mut runs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    runs.sort();
    let mut out = Vec::new();
    for run in runs {
        let name = run
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !run.is_dir() || !name.starts_with("corpus-") {
            continue;
        }
        if !filter.is_empty() && !filter.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        if let Ok((bots, _)) = corpus::run_files(&run) {
            out.extend(bots);
        }
    }
    out
}

/// The tape of one claim: the seams' answers by question, the questions asked that it lacks.
struct Tape {
    m: HashMap<String, Json>,
    misses: Vec<String>,
    /// the questions in the order the Rust asked them (the last 30 printed with the first miss)
    asked: Vec<String>,
}
impl Tape {
    fn get(&mut self, k: &str) -> Option<&Json> {
        self.asked.push(k.to_string());
        if !self.m.contains_key(k) {
            if self.misses.is_empty() {
                let n = self.asked.len();
                eprintln!(
                    "first miss {k} after: {:?}",
                    &self.asked[n.saturating_sub(30)..n]
                );
                let bt = std::backtrace::Backtrace::force_capture().to_string();
                let lines: Vec<&str> = bt
                    .lines()
                    .filter(|l| l.contains("src/build/"))
                    .take(12)
                    .collect();
                eprintln!("  at {lines:?}");
            }
            if self.misses.len() < 6 {
                self.misses.push(k.to_string());
            } else if self.misses.len() == 6 {
                self.misses.push("...".into());
            }
            return None;
        }
        self.m.get(k)
    }
}
type T = Rc<RefCell<Tape>>;

fn st_of(v: &Json) -> St {
    let props = match v.get("props") {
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
fn ck(c: Cell) -> String {
    key(c.0, c.1, c.2)
}
fn over_key(over: &Over) -> String {
    let mut l: Vec<String> = over
        .iter()
        .map(|(c, b)| format!("{}={}", ck(*c), b.name))
        .collect();
    l.sort();
    l.join(";")
}
fn lean(f: &Stance) -> String {
    f.lean
        .map_or(String::new(), |l| format!("{},{}", l[0], l[1]))
}

struct Taped {
    name: String,
    tape: T,
    /// the pool's members (name, has an entity) in its order; None: no pool
    pool: Option<Vec<(String, bool)>>,
}
struct TView {
    tape: T,
}
fn vkind(s: &str) -> VKind {
    match s {
        "free" => VKind::Free,
        "solid" => VKind::Solid,
        "avoid" => VKind::Avoid,
        "water" => VKind::Water,
        _ => VKind::Unknown,
    }
}
impl TView {
    fn ask(&self, m: &str, x: i32, y: i32, z: i32) -> Option<Json> {
        self.tape
            .borrow_mut()
            .get(&format!("v|{m}|{}", key(x, y, z)))
            .cloned()
    }
}
impl StanceView for TView {
    fn kind(&mut self, x: i32, y: i32, z: i32) -> VKind {
        vkind(
            self.ask("kind", x, y, z)
                .as_ref()
                .and_then(|v| v.str())
                .unwrap_or("unknown"),
        )
    }
    fn free(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self
            .tape
            .borrow()
            .m
            .contains_key(&format!("v|free|{}", key(x, y, z)))
        {
            return self
                .ask("free", x, y, z)
                .and_then(|v| v.bool())
                .unwrap_or(false);
        }
        matches!(self.kind(x, y, z), VKind::Free | VKind::Water)
    }
    fn fits(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self
            .tape
            .borrow()
            .m
            .contains_key(&format!("v|fits|{}", key(x, y, z)))
        {
            return self
                .ask("fits", x, y, z)
                .and_then(|v| v.bool())
                .unwrap_or(false);
        }
        self.free(x, y, z) && self.free(x, y + 1, z)
    }
    fn stands(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.ask("stands", x, y, z)
            .and_then(|v| v.bool())
            .unwrap_or(false)
    }
    fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.ask("placeable", x, y, z)
            .and_then(|v| v.bool())
            .unwrap_or(false)
    }
    fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.ask("nearLava", x, y, z)
            .and_then(|v| v.bool())
            .unwrap_or(false)
    }
    fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.ask("diggable", x, y, z)
            .and_then(|v| v.bool())
            .unwrap_or(false)
    }
    fn raw_name(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ask("raw", x, y, z)
            .and_then(|v| v.str().map(str::to_string))
    }
}

impl JobBot for Taped {
    type Way = Json;
    type Click = Json;
    fn username(&self) -> String {
        self.name.clone()
    }
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
        let v = self
            .tape
            .borrow_mut()
            .get(&format!("s|{}", key(x, y, z)))
            .cloned()?;
        if v.is_null() {
            None
        } else {
            Some(st_of(&v))
        }
    }
    fn feet(&mut self) -> Cell {
        let v = self
            .tape
            .borrow_mut()
            .get("f")
            .cloned()
            .unwrap_or(Json::Null);
        (
            v.at(0).num().unwrap_or(0.0) as i32,
            v.at(1).num().unwrap_or(0.0) as i32,
            v.at(2).num().unwrap_or(0.0) as i32,
        )
    }
    fn block(&mut self, over: &Over, x: i32, y: i32, z: i32) -> Option<OBlock> {
        if let Some(b) = over.get(&(x, y, z)) {
            return Some(b.clone());
        }
        let v = self
            .tape
            .borrow_mut()
            .get(&format!("b|{}", key(x, y, z)))
            .cloned()?;
        if v.is_null() {
            return None;
        }
        Some(OBlock {
            name: v.get("name").str().unwrap_or("air").to_string(),
            props: st_of(&v).props,
            shapes: v
                .get("shapes")
                .items()
                .iter()
                .map(|s| {
                    let mut a = [0.0; 6];
                    for (i, x) in a.iter_mut().enumerate() {
                        *x = s.at(i).num().unwrap_or(0.0);
                    }
                    a
                })
                .collect(),
        })
    }
    fn way(
        &mut self,
        over: &Over,
        tk: &Task,
        _want: &St,
        item: &str,
        f: Stance,
        no_under: bool,
    ) -> Option<Json> {
        let k = format!(
            "w|{}|{}|{item}|{}|{}|{}|{}",
            tk.k,
            tk.kind.name(),
            key(f.x, f.y, f.z),
            lean(&f),
            u8::from(no_under),
            over_key(over)
        );
        self.tape
            .borrow_mut()
            .get(&k)
            .cloned()
            .filter(|v| !v.is_null())
    }
    fn clickable(&mut self, over: &Over, at: Cell, f: Stance, up_only: bool) -> Option<Json> {
        let k = format!(
            "c|{}|{}|{}|{}|{}",
            ck(at),
            key(f.x, f.y, f.z),
            lean(&f),
            if up_only { "up" } else { "" },
            over_key(over)
        );
        self.tape
            .borrow_mut()
            .get(&k)
            .cloned()
            .filter(|v| !v.is_null())
    }
    fn get_back(&mut self, block: &str, item: &str) -> Result<(), String> {
        let me = self.name.clone();
        let v = self
            .tape
            .borrow_mut()
            .get(&format!("g|{me}|{block}|{item}"))
            .cloned()
            .unwrap_or(Json::Null);
        if v.get("ok").bool() == Some(true) {
            Ok(())
        } else {
            Err(v.get("why").str().unwrap_or("").to_string())
        }
    }
    fn crew_get_back(&mut self, block: &str, item: &str) -> Vec<String> {
        let l = self
            .pool
            .clone()
            .unwrap_or_else(|| vec![(self.name.clone(), true)]);
        l.into_iter()
            .filter(|(n, ent)| {
                *ent && self
                    .tape
                    .borrow_mut()
                    .get(&format!("g|{n}|{block}|{item}"))
                    .is_some_and(|v| v.get("ok").bool() == Some(true))
            })
            .map(|(n, _)| n)
            .collect()
    }
    fn survey(&mut self, _t: &Target) -> SurveyOut {
        self.tape.borrow_mut().get("survey");
        SurveyOut::default()
    }
    fn view<'a>(&'a mut self, _f: &'a aipbot::build::facts::JobFacts) -> Box<dyn StanceView + 'a> {
        Box::new(TView {
            tape: self.tape.clone(),
        })
    }
}

fn way_json(w: &Way<Json, Json>) -> (Json, Json) {
    let cell = |c: &Cell| {
        Json::Obj(vec![
            ("x".into(), Json::Num(c.0 as f64)),
            ("y".into(), Json::Num(c.1 as f64)),
            ("z".into(), Json::Num(c.2 as f64)),
        ])
    };
    match w {
        Way::Descend => (Json::Str("D".into()), Json::Bool(true)),
        Way::Pour => (Json::Null, Json::Bool(true)),
        Way::Ways(v) | Way::Dig(v) => (Json::Null, v.clone()),
        Way::Fix(c) | Way::Contents(c) => {
            (Json::Null, Json::Obj(vec![("click".into(), c.clone())]))
        }
        Way::Light { light, click } => (
            Json::Null,
            Json::Obj(vec![
                ("light".into(), cell(light)),
                ("click".into(), click.clone()),
            ]),
        ),
    }
}
fn claim_json(c: &Option<Claim<Json, Json>>) -> Json {
    match c {
        None => Json::Null,
        Some(Claim::Need(n)) => Json::Obj(vec![(
            "need".into(),
            Json::Arr(
                n.iter()
                    .map(|(k, v)| Json::Arr(vec![Json::Str(k.clone()), Json::Num(*v)]))
                    .collect(),
            ),
        )]),
        Some(Claim::MoveOff) => Json::Obj(vec![("moveOff".into(), Json::Bool(true))]),
        Some(Claim::Work {
            station,
            tasks,
            run,
        }) => Json::Obj(vec![
            (
                "station".into(),
                Json::Arr(vec![
                    Json::Num(station.0 as f64),
                    Json::Num(station.1 as f64),
                    Json::Num(station.2 as f64),
                ]),
            ),
            (
                "run".into(),
                run.map_or(Json::Null, |r| {
                    Json::Arr(vec![Json::Num(r[0] as f64), Json::Num(r[1] as f64)])
                }),
            ),
            (
                "tasks".into(),
                Json::Arr(
                    tasks
                        .iter()
                        .map(|t| {
                            let (d, w) = way_json(&t.way);
                            Json::Arr(vec![
                                Json::Str(t.tk.k.clone()),
                                Json::Str(t.tk.kind.name().into()),
                                d,
                                w,
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    }
}
/// The recorded answer in the replay's shape: the station without its lean (the Rust answer has the cell only).
fn rec_json(r: &Json) -> Json {
    match r.get("station") {
        Json::Arr(s) if s.len() > 3 => {
            let mut o = match r {
                Json::Obj(o) => o.clone(),
                _ => Vec::new(),
            };
            for e in &mut o {
                if e.0 == "station" {
                    e.1 = Json::Arr(s[..3].to_vec());
                }
            }
            Json::Obj(o)
        }
        _ => r.clone(),
    }
}

#[derive(Default)]
struct Kind {
    n: u64,
    exact: u64,
    first: Vec<String>,
}
impl Kind {
    fn add(&mut self, d: Option<String>, what: &str) {
        self.n += 1;
        match d {
            None => self.exact += 1,
            Some(d) => {
                if self.first.len() < 10 {
                    self.first.push(format!("{what}: {d}"));
                }
            }
        }
    }
}

fn target_of(spec: &Json) -> Result<Arc<Target>, String> {
    let buf = b64_decode(spec.get("lit").str().ok_or("no lit")?).map_err(|e| format!("{e:?}"))?;
    let parsed = litematic::parse(&buf).map_err(|e| format!("{e:?}"))?;
    let p = spec.get("placement");
    let pos = p.get("pos");
    let pl = litematic::Placement {
        pos: [
            pos.get("x").num().unwrap_or(0.0) as i32,
            pos.get("y").num().unwrap_or(0.0) as i32,
            pos.get("z").num().unwrap_or(0.0) as i32,
        ],
        rotation: p.get("rotation").str().unwrap_or("NONE").to_string(),
        mirror: p.get("mirror").str().unwrap_or("NONE").to_string(),
        sub_regions: 0,
    };
    let (bp, origin, _) = litematic::place(&parsed, &pl, true).map_err(|e| format!("{e:?}"))?;
    Target::new(&bp, origin).map(Arc::new)
}

/// One recorded claim made again: None when exact, else what differs.
fn replay(t: &Arc<Target>, o: &Json) -> Option<String> {
    let clk: Vec<f64> = o
        .get("clk")
        .items()
        .iter()
        .filter_map(|v| v.num())
        .collect();
    let pos = Arc::new(Mutex::new(0usize));
    let over = Arc::new(Mutex::new(false));
    let (c2, p2, o2) = (clk.clone(), pos.clone(), over.clone());
    let clock: aipbot::build::ledger::Clock = Arc::new(move || {
        let mut i = p2.lock().unwrap_or_else(|e| e.into_inner());
        let v = c2.get(*i).copied();
        *i += 1;
        v.unwrap_or_else(|| {
            *o2.lock().unwrap_or_else(|e| e.into_inner()) = true;
            c2.last().copied().unwrap_or(0.0)
        })
    });
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let lg = logs.clone();
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| {
        lg.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(m.to_string())
    });
    let mut ld = match BuildJob::load(t.clone(), clock, log, o.get("st")) {
        Ok(l) => l,
        Err(e) => return Some(format!("load: {e}")),
    };
    // BuildJob::new read the clock (started, the ledger): those reads are not the JS claim's
    *pos.lock().unwrap_or_else(|e| e.into_inner()) = 0;
    if !ld.ignored.is_empty() {
        return Some(format!("dump fields not loaded {:?}", ld.ignored));
    }
    let a = o.get("args");
    let name = a.get("name").str().unwrap_or("").to_string();
    let tape: T = Rc::new(RefCell::new(Tape {
        m: o.get("tape")
            .items()
            .iter()
            .filter_map(|e| Some((e.at(0).str()?.to_string(), e.at(1).clone())))
            .collect(),
        misses: Vec::new(),
        asked: Vec::new(),
    }));
    let pool = if o.get("pool").is_null() {
        None
    } else {
        Some(
            o.get("pool")
                .items()
                .iter()
                .map(|e| {
                    (
                        e.at(0).str().unwrap_or("").to_string(),
                        e.at(1).bool() == Some(true),
                    )
                })
                .collect(),
        )
    };
    let mut bot = Taped {
        name: name.clone(),
        tape: tape.clone(),
        pool,
    };
    let hasm: HashMap<String, f64> = match o.get("has") {
        Json::Obj(m) => m
            .iter()
            .map(|(k, v)| (k.clone(), v.num().unwrap_or(f64::INFINITY)))
            .collect(),
        _ => HashMap::new(),
    };
    let skm: HashMap<String, bool> = match o.get("skip") {
        Json::Obj(m) => m
            .iter()
            .map(|(k, v)| (k.clone(), v.bool() == Some(true)))
            .collect(),
        _ => HashMap::new(),
    };
    let miss_has: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let has_default = a.get("hasDefault").bool() == Some(true);
    let has = |it: &str| -> f64 {
        if has_default {
            return f64::INFINITY;
        }
        match hasm.get(it) {
            Some(v) => *v,
            None => {
                miss_has.borrow_mut().push(format!("has {it}"));
                f64::INFINITY
            }
        }
    };
    let skip_default = a.get("skipDefault").bool() == Some(true);
    let skip = |it: &str| -> bool {
        if skip_default {
            return false;
        }
        match skm.get(it) {
            Some(v) => *v,
            None => {
                miss_has.borrow_mut().push(format!("skip {it}"));
                false
            }
        }
    };
    // `now`: the argument, or the JS default parameter's Date.now() (the first read)
    let now = match a.get("now").num() {
        Some(v) => v,
        None => {
            let mut i = pos.lock().unwrap_or_else(|e| e.into_inner());
            *i += 1;
            clk.first().copied().unwrap_or(0.0)
        }
    };
    let r = match o.get("m").str() {
        Some("claimNext") => {
            let p = a.get("prev");
            let c3 = |v: &Json| {
                (
                    v.at(0).num().unwrap_or(0.0) as i32,
                    v.at(1).num().unwrap_or(0.0) as i32,
                    v.at(2).num().unwrap_or(0.0) as i32,
                )
            };
            let prev = Prev {
                station: c3(p.get("station")),
                placed: p.get("placed").items().iter().map(c3).collect(),
                dir: if p.get("dir").is_null() {
                    None
                } else {
                    Some([
                        p.get("dir").at(0).num().unwrap_or(0.0) as i32,
                        p.get("dir").at(1).num().unwrap_or(0.0) as i32,
                    ])
                },
            };
            ld.job.claim_next(&mut bot, &name, &prev, &has, now)
        }
        _ => ld.job.claim(&mut bot, &name, now, &has, &skip),
    };
    let mut d = Vec::new();
    let got = claim_json(&r);
    let want = rec_json(o.get("r"));
    if got.to_string() != want.to_string() {
        d.push(format!(
            "answer\n   js   {}\n   rust {}",
            head(&want.to_string()),
            head(&got.to_string())
        ));
    }
    let post = state(&ld.job);
    let wp: Vec<String> = o
        .get("post")
        .items()
        .iter()
        .filter_map(|v| v.str().map(str::to_string))
        .collect();
    for (i, l) in post.iter().enumerate() {
        if wp.get(i).map(String::as_str) != Some(fnv(l).as_str()) {
            d.push(format!("state line {i}: rust {}", head(l)));
            break;
        }
    }
    let got_logs = logs.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let wl: Vec<String> = o
        .get("logs")
        .items()
        .iter()
        .filter_map(|v| v.str().map(str::to_string))
        .collect();
    if got_logs != wl {
        d.push(format!("logs\n   js   {wl:?}\n   rust {got_logs:?}"));
    }
    let used = *pos.lock().unwrap_or_else(|e| e.into_inner());
    if used != clk.len() || *over.lock().unwrap_or_else(|e| e.into_inner()) {
        d.push(format!("clock reads: js {}, rust {used}", clk.len()));
    }
    let misses = tape.borrow().misses.clone();
    if !misses.is_empty() {
        d.push(format!("seam questions the JS was not asked: {misses:?}"));
    }
    let mh = miss_has.into_inner();
    if !mh.is_empty() {
        d.push(format!(
            "pack / skip questions the JS was not asked: {mh:?}"
        ));
    }
    if d.is_empty() {
        None
    } else {
        Some(d.join("; "))
    }
}

fn head(s: &str) -> String {
    s.chars().take(500).collect()
}

#[test]
#[ignore = "retired 2026-12-07: the JS claim loop is the oracle here, and the TASK-090/092 builder changes the claims on purpose (JS frozen, CLAUDE.md)"]
fn crew_claims_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let (mut kc, mut kn, mut newer) = (Kind::default(), Kind::default(), 0u64);
    for f in files(Path::new(&root)) {
        let name = f.display().to_string();
        let Ok(mut rd) = corpus::Reader::open(&f) else {
            continue;
        };
        let mut specs: HashMap<i64, Option<Arc<Target>>> = HashMap::new();
        while let Some(ev) = rd.next() {
            let Ok(ev) = ev else { break };
            let line = rd.line_no;
            if let Event::Hello(h) = &ev {
                if h.format > corpus::FORMAT {
                    newer += 1;
                    break;
                }
                if h.format < 8 {
                    break;
                }
                continue;
            }
            let Event::Other { kind, obj } = &ev else {
                continue;
            };
            match kind.as_str() {
                "crew_job" => {
                    let id = obj.get("job").int().unwrap_or(0);
                    specs.insert(id, target_of(obj.get("spec")).ok());
                }
                "crew_claim" => {
                    let id = obj.get("job").int().unwrap_or(0);
                    let what = format!("{name}:{line} job {id} #{}", obj.get("n"));
                    let k = if obj.get("m").str() == Some("claimNext") {
                        &mut kn
                    } else {
                        &mut kc
                    };
                    match specs.get(&id) {
                        Some(Some(t)) => k.add(replay(t, obj), &what),
                        _ => k.add(
                            Some("no target (crew_job without a usable spec)".into()),
                            &what,
                        ),
                    }
                }
                _ => {}
            }
        }
    }
    eprintln!(
        "crew L4: claim {}/{} exact, claimNext {}/{} exact; {newer} files of a newer FORMAT skipped",
        kc.exact, kc.n, kn.exact, kn.n
    );
    for l in kc.first.iter().chain(kn.first.iter()) {
        eprintln!("  {l}");
    }
    assert_eq!(kc.exact, kc.n, "claims differ");
    assert_eq!(kn.exact, kn.n, "claimNext differs");
}
