//! L3 parity of rust/aipbot/src/build/{supply,pool,items,pauses}.rs with src/build/{supply,pool,items,pauses}.js: the fixtures of
//! scripts/bot/build_supply_fixtures.js (packs and containers, tempFrom, room, near, the Pool's bookkeeping over generated crews, ItemWatch
//! event sequences, pause sequences with the table) compared exactly (order-sensitive JSON text); every difference is reported. Then the
//! Rust counterparts of tests/test_build_items_pure.js, test_build_pauses_pure.js, test_build_ground_pure.js (room) and
//! test_build_stock_pure.js (supplyBoxes).

mod work_common;

use aipbot::build::items::{Death, ItemWatch, SiteBox};
use aipbot::build::pauses::{pause_json, table_json, Pauses};
use aipbot::build::pool::{
    counts_json, near, room, BotSnap, Pool, PoolBots, PoolJob, ReqRef, ReqState,
};
use aipbot::build::supply::{
    box_holds_of, carried, container_totals, empty_box, free_slots, stack_of, supply_boxes,
    temp_from, Stack, View, WalkView,
};
use aipbot::build::task::{Kind, Task};
use aipbot::proto::json::Json;
use aipbot::skills::runner::j;
use aipbot::work::ordmap::{Counts, OrdMap};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use work_common::{fixture, report};

fn num(v: &Json) -> f64 {
    v.num().unwrap_or(f64::NAN)
}
fn st(v: &Json) -> Option<String> {
    v.str().map(str::to_string)
}
fn counts_of(v: &Json) -> Counts {
    v.items()
        .iter()
        .map(|e| (st(e.at(0)).unwrap_or_default(), num(e.at(1))))
        .collect()
}
fn counts_arr(c: &Counts) -> Json {
    j::a(
        c.iter()
            .map(|(k, v)| j::a(vec![j::s(k), j::n(*v)]))
            .collect(),
    )
}
fn strs(v: &Json) -> Vec<String> {
    v.items().iter().filter_map(st).collect()
}
fn p3(v: &Json) -> [f64; 3] {
    [num(v.get("x")), num(v.get("y")), num(v.get("z"))]
}
fn i3(v: &Json) -> [i64; 3] {
    let p = p3(v);
    [p[0] as i64, p[1] as i64, p[2] as i64]
}
fn opt_s(v: &Json) -> Option<String> {
    if v.is_null() || v.absent() {
        None
    } else {
        st(v)
    }
}

/// Strict equality (the JSON text: key order and number spelling count).
fn eq(bad: &mut Vec<String>, n: &mut usize, label: &str, got: &Json, want: &Json) {
    *n += 1;
    let (g, w) = (got.to_string(), want.to_string());
    if g != w {
        let at = g
            .bytes()
            .zip(w.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(g.len().min(w.len()));
        let lo = at.saturating_sub(100);
        bad.push(format!(
            "{label}:\n   js   ...{}\n   rust ...{}",
            &w[lo.min(w.len())..(at + 160).min(w.len())],
            &g[lo.min(g.len())..(at + 160).min(g.len())]
        ));
    }
}

struct Reg {
    names: HashMap<i64, String>,
    stack: HashMap<String, u32>,
}
impl Reg {
    fn of(v: &Json) -> Reg {
        let mut names = HashMap::new();
        let mut stack = HashMap::new();
        for e in v.items() {
            let n = st(e.at(1)).unwrap_or_default();
            names.insert(num(e.at(0)) as i64, n.clone());
            stack.insert(n, num(e.at(2)) as u32);
        }
        Reg { names, stack }
    }
    fn stack_size(&self, n: &str) -> Option<u32> {
        self.stack.get(n).copied()
    }
}
fn stack_of_json(r: &Reg, v: &Json) -> Stack {
    let entries: Vec<(Option<i64>, f64)> = v
        .get("entries")
        .items()
        .iter()
        .map(|e| {
            let id = e.at(0).num().map(|x| x as i64);
            (id, e.at(1).num().unwrap_or(0.0))
        })
        .collect();
    Stack {
        slot: num(v.get("slot")) as usize,
        name: st(v.get("name")).unwrap_or_default(),
        count: num(v.get("count")),
        type_: num(v.get("type")) as i32,
        holds: box_holds_of(&entries, &|id| r.names.get(&id).cloned()),
    }
}
fn pack_of(r: &Reg, v: &Json) -> Vec<Stack> {
    v.items().iter().map(|s| stack_of_json(r, s)).collect()
}

#[test]
fn supply_packs() {
    let d = fixture("build_supply.json.gz");
    let r = Reg::of(d.get("registry"));
    let (mut bad, mut n) = (Vec::new(), 0usize);
    for (ci, c) in d.get("supply").items().iter().enumerate() {
        let pack = pack_of(&r, c.get("pack"));
        let build: Option<HashSet<String>> = if c.get("build").is_null() {
            None
        } else {
            Some(strs(c.get("build")).into_iter().collect())
        };
        let l = |w: &str| format!("supply {ci} {w}");
        eq(
            &mut bad,
            &mut n,
            &l("holds"),
            &j::a(pack.iter().map(|s| counts_arr(&s.holds)).collect()),
            c.get("holds"),
        );
        eq(
            &mut bad,
            &mut n,
            &l("carried"),
            &counts_arr(&carried(&pack)),
            c.get("carried"),
        );
        eq(
            &mut bad,
            &mut n,
            &l("free"),
            &j::n(free_slots(&pack)),
            c.get("free"),
        );
        eq(
            &mut bad,
            &mut n,
            &l("empty"),
            &j::a(pack.iter().map(|s| j::b(empty_box(s))).collect()),
            c.get("empty"),
        );
        eq(
            &mut bad,
            &mut n,
            &l("boxes"),
            &j::a(
                supply_boxes(&pack, build.as_ref())
                    .iter()
                    .map(|s| j::i(s.slot as i64))
                    .collect(),
            ),
            c.get("boxes"),
        );
        eq(
            &mut bad,
            &mut n,
            &l("stackOf"),
            &j::a(
                c.get("stackOf")
                    .items()
                    .iter()
                    .map(|e| {
                        let k = st(e.at(0)).unwrap_or_default();
                        j::a(vec![j::s(&k), j::n(stack_of(r.stack_size(&k)))])
                    })
                    .collect(),
            ),
            c.get("stackOf"),
        );
        let mut tot = Counts::new();
        container_totals(&pack, &mut tot);
        eq(
            &mut bad,
            &mut n,
            &l("totals"),
            &counts_arr(&tot),
            c.get("totals"),
        );
    }
    for (ci, c) in d.get("temps").items().iter().enumerate() {
        let used: HashSet<String> = strs(c.get("used")).into_iter().collect();
        let got = temp_from(&strs(c.get("only")), &counts_of(c.get("totals")), &used);
        eq(
            &mut bad,
            &mut n,
            &format!("tempFrom {ci}"),
            &j::opt_s(got.as_deref()),
            c.get("r"),
        );
    }
    for (ci, c) in d.get("room").items().iter().enumerate() {
        let pack = pack_of(&r, c.get("pack"));
        let got = room(&pack, &counts_of(c.get("items")), &|n| r.stack_size(n));
        eq(
            &mut bad,
            &mut n,
            &format!("room {ci}"),
            &counts_arr(&got),
            c.get("r"),
        );
    }
    eprintln!("supply: {n} checks, {} differences", bad.len());
    report("supply", &bad);
}

struct Grid {
    x0: i32,
    y0: i32,
    z0: i32,
    w: i32,
    h: i32,
    free: Vec<u8>,
    stands: Vec<u8>,
}
impl Grid {
    fn at(&self, a: &[u8], x: i32, y: i32, z: i32) -> bool {
        let (i, jj, k) = (x - self.x0, y - self.y0, z - self.z0);
        if i < 0 || jj < 0 || k < 0 || i >= self.w || jj >= self.h || k >= self.w {
            return false;
        }
        a[((jj * self.w + k) * self.w + i) as usize] == b'1'
    }
}
impl WalkView for Grid {
    fn free(&self, x: i32, y: i32, z: i32) -> bool {
        self.at(&self.free, x, y, z)
    }
    fn stands(&self, x: i32, y: i32, z: i32) -> bool {
        self.at(&self.stands, x, y, z)
    }
}

#[test]
fn pool_near() {
    let d = fixture("build_supply.json.gz");
    let (mut bad, mut n) = (Vec::new(), 0usize);
    for (ci, c) in d.get("near").items().iter().enumerate() {
        let gf = i3(c.get("gf"));
        let gf = [gf[0] as i32, gf[1] as i32, gf[2] as i32];
        let g = Grid {
            x0: num(c.get("x0")) as i32,
            y0: num(c.get("y0")) as i32,
            z0: num(c.get("z0")) as i32,
            w: num(c.get("w")) as i32,
            h: num(c.get("h")) as i32,
            free: st(c.get("free")).unwrap_or_default().into_bytes(),
            stands: st(c.get("stands")).unwrap_or_default().into_bytes(),
        };
        let mode = num(c.get("mode")) as i32;
        let view: Option<View> = if mode == 0 { None } else { Some(Arc::new(g)) };
        let goal = near(gf, view, mode != 2);
        let mut bits = String::new();
        for y in gf[1] - 2..=gf[1] + 2 {
            for z in gf[2] - 4..=gf[2] + 4 {
                for x in gf[0] - 4..=gf[0] + 4 {
                    bits.push(if goal(x, y, z) { '1' } else { '0' });
                }
            }
        }
        eq(
            &mut bad,
            &mut n,
            &format!("near {ci}"),
            &j::s(&bits),
            c.get("bits"),
        );
    }
    eprintln!("near: {n} checks, {} differences", bad.len());
    report("near", &bad);
}

// ---- the Pool over generated crews

struct BotState {
    pos: [f64; 3],
    water: bool,
    alive: bool,
    pack: Vec<Stack>,
}
struct Crew {
    bots: HashMap<String, BotState>,
}
impl PoolBots for Crew {
    fn snap(&self, name: &str) -> Option<BotSnap> {
        let b = self.bots.get(name)?;
        if !b.alive {
            return None;
        }
        Some(BotSnap {
            pos: b.pos,
            in_water: b.water,
            feet: [
                b.pos[0].floor() as i32,
                (b.pos[1] + 0.16).floor() as i32,
                b.pos[2].floor() as i32,
            ],
            pack: b.pack.clone(),
        })
    }
}
struct TJob {
    clock: Arc<Mutex<f64>>,
    tasks: OrdMap<String, (Task, Counts)>,
    parked: HashSet<String>,
    no_stance: HashMap<String, f64>,
    claims: HashMap<String, String>,
    recs: RefCell<HashMap<String, Vec<f64>>>,
    items: HashSet<String>,
    gate: Option<HashSet<String>>,
    logs: RefCell<Vec<String>>,
}
impl TJob {
    /// job.js `record(name)`: old entries off the front
    fn record(&self, name: &str) {
        let t = *self.clock.lock().unwrap_or_else(|e| e.into_inner()) - 600000.0;
        let mut r = self.recs.borrow_mut();
        let a = r.entry(name.to_string()).or_default();
        while a.first().is_some_and(|x| *x < t) {
            a.remove(0);
        }
    }
}
impl PoolJob for TJob {
    fn each_task(&self, f: &mut dyn FnMut(&Task)) {
        for (_, (t, _)) in self.tasks.iter() {
            f(t);
        }
    }
    fn parked(&self, k: &str) -> bool {
        self.parked.contains(k)
    }
    fn no_stance(&self, k: &str) -> Option<f64> {
        self.no_stance.get(k).copied()
    }
    fn claimed_by(&self, k: &str, name: &str) -> bool {
        self.claims.get(k).is_some_and(|c| c == name)
    }
    fn add_needs(&self, need: &mut Counts, tk: &Task) {
        if let Some((_, ns)) = self.tasks.get(&tk.k) {
            for (it, n) in ns {
                aipbot::work::ordmap::bump(need, it, *n);
            }
        }
    }
    fn last_ok(&self, name: &str) -> Option<f64> {
        self.record(name);
        self.recs.borrow().get(name).and_then(|a| a.last().copied())
    }
    fn builds_with(&self, it: &str) -> bool {
        self.items.contains(it)
    }
    fn in_gate(&self, name: &str) -> bool {
        self.gate.as_ref().is_some_and(|g| g.contains(name))
    }
    fn log(&self, m: &str) {
        self.logs.borrow_mut().push(m.to_string());
    }
}
fn task_of(v: &Json) -> (Task, Counts) {
    let kind = Kind::parse(v.get("kind").str().unwrap_or("place")).unwrap_or(Kind::Place);
    let t = Task::new(
        st(v.get("k")).unwrap_or_default(),
        kind,
        -1,
        [
            num(v.get("x")) as i32,
            num(v.get("y")) as i32,
            num(v.get("z")) as i32,
        ],
    );
    (t, counts_of(v.get("needs")))
}
fn bot_of(r: &Reg, v: &Json) -> BotState {
    BotState {
        pos: p3(v.get("pos")),
        water: v.get("water").bool().unwrap_or(false),
        alive: v.get("alive").bool().unwrap_or(false),
        pack: pack_of(r, v.get("pack")),
    }
}
fn status_json(p: &Pool) -> Json {
    let (s, open) = p.status();
    let mut kv = vec![
        ("asked", j::n(s.asked)),
        ("served", j::n(s.served)),
        ("items", j::n(s.items)),
        ("failed", j::n(s.failed)),
        ("ms", j::n(s.ms)),
    ];
    if let Some(d) = &s.declined {
        kv.push(("declined", counts_json(d)));
    }
    if let Some(t) = s.taken_back {
        kv.push(("takenBack", j::n(t)));
    }
    kv.push(("open", j::i(open as i64)));
    j::o(kv)
}

#[test]
fn pool_bookkeeping() {
    let d = fixture("build_supply.json.gz");
    let reg = Reg::of(d.get("registry"));
    let (mut bad, mut n) = (Vec::new(), 0usize);
    for (ci, c) in d.get("pool").items().iter().enumerate() {
        let init = c.get("init");
        let clock = Arc::new(Mutex::new(num(init.get("clock"))));
        let ck = clock.clone();
        let mut pool = Pool::new(Arc::new(move || {
            *ck.lock().unwrap_or_else(|e| e.into_inner())
        }));
        let mut crew = Crew {
            bots: HashMap::new(),
        };
        for (k, v) in init.get("bots").obj() {
            crew.bots.insert(k.clone(), bot_of(&reg, v));
        }
        let mut job = TJob {
            clock: clock.clone(),
            tasks: OrdMap::new(),
            parked: HashSet::new(),
            no_stance: HashMap::new(),
            claims: HashMap::new(),
            recs: RefCell::new(HashMap::new()),
            items: strs(init.get("buildItems")).into_iter().collect(),
            gate: if init.get("gate").is_null() {
                None
            } else {
                Some(HashSet::new())
            },
            logs: RefCell::new(Vec::new()),
        };
        for t in init.get("tasks").items() {
            let (t, ns) = task_of(t);
            job.tasks.set(t.k.clone(), (t, ns));
        }
        for nm in strs(init.get("joined")) {
            pool.join(&nm);
        }
        let mut reqs: Vec<ReqRef> = Vec::new();
        for (oi, o) in c.get("ops").items().iter().enumerate() {
            let op = o.get("op").str().unwrap_or("");
            let name = st(o.get("name")).unwrap_or_default();
            let l = format!("crew {ci} op {oi} {op}");
            let set_clock = |v: f64| *clock.lock().unwrap_or_else(|e| e.into_inner()) = v;
            let now = *clock.lock().unwrap_or_else(|e| e.into_inner());
            match op {
                "tick" => set_clock(now + num(o.get("ms"))),
                "move" => {
                    if let Some(b) = crew.bots.get_mut(&name) {
                        b.pos = p3(o.get("pos"));
                        b.water = o.get("water").bool().unwrap_or(false);
                        b.alive = o.get("alive").bool().unwrap_or(false);
                    }
                }
                "pack" => {
                    if let Some(b) = crew.bots.get_mut(&name) {
                        b.pack = pack_of(&reg, o.get("pack"));
                    }
                }
                "task" => {
                    let (t, ns) = task_of(o.get("task"));
                    job.tasks.set(t.k.clone(), (t, ns));
                }
                "claim" => {
                    let k = st(o.get("k")).unwrap_or_default();
                    match opt_s(o.get("name")) {
                        Some(nm) => {
                            job.claims.insert(k, nm);
                        }
                        None => {
                            job.claims.remove(&k);
                        }
                    }
                }
                "park" => {
                    let k = st(o.get("k")).unwrap_or_default();
                    if o.get("on").bool().unwrap_or(false) {
                        job.parked.insert(k);
                    } else {
                        job.parked.remove(&k);
                    }
                }
                "nostance" => {
                    let k = st(o.get("k")).unwrap_or_default();
                    match o.get("at").num() {
                        Some(at) => {
                            job.no_stance.insert(k, at);
                        }
                        None => {
                            job.no_stance.remove(&k);
                        }
                    }
                }
                "ok" => {
                    job.record(&name);
                    job.recs
                        .borrow_mut()
                        .entry(name.clone())
                        .or_default()
                        .push(num(o.get("at")));
                }
                "gate" => {
                    if let Some(g) = job.gate.as_mut() {
                        if o.get("on").bool().unwrap_or(false) {
                            g.insert(name.clone());
                        } else {
                            g.remove(&name);
                        }
                    }
                }
                "keeps" => {
                    let r = pool.keeps(&name, &job, &crew);
                    eq(&mut bad, &mut n, &l, &counts_arr(&r), o.get("r"));
                }
                "spare" => {
                    let it = st(o.get("it")).unwrap_or_default();
                    let r = pool.spare(&name, &it, &job, &crew);
                    eq(&mut bad, &mut n, &l, &j::n(r), o.get("r"));
                }
                "canSpare" => {
                    let it = st(o.get("it")).unwrap_or_default();
                    let r = pool.can_spare(&name, &it, &job, &crew);
                    eq(&mut bad, &mut n, &l, &j::b(r), o.get("r"));
                }
                "busy" => {
                    let r = pool.busy(&name).map_or(Json::Null, |q| {
                        j::i(q.lock().unwrap_or_else(|e| e.into_inner()).id as i64)
                    });
                    eq(&mut bad, &mut n, &l, &r, o.get("r"));
                }
                "offers" => {
                    let need = counts_of(o.get("need"));
                    let r = pool.offers(&name, &need, &job, &crew);
                    let got = j::a(
                        r.iter()
                            .map(|x| {
                                j::o(vec![
                                    ("to", j::s(&x.to)),
                                    ("items", counts_arr(&x.items)),
                                    ("amount", j::n(x.amount)),
                                    ("dist", j::n(x.dist)),
                                    ("score", j::n(x.score)),
                                ])
                            })
                            .collect(),
                    );
                    eq(&mut bad, &mut n, &l, &got, o.get("r"));
                }
                "open" => {
                    let from = st(o.get("from")).unwrap_or_default();
                    let to = st(o.get("to")).unwrap_or_default();
                    let q = pool.open(&from, &to, counts_of(o.get("items")));
                    let id = q.lock().unwrap_or_else(|e| e.into_inner()).id;
                    reqs.push(q);
                    eq(&mut bad, &mut n, &l, &j::i(id as i64), o.get("r"));
                }
                "close" => {
                    let id = num(o.get("id")) as u64;
                    let Some(q) = reqs
                        .iter()
                        .find(|q| q.lock().unwrap_or_else(|e| e.into_inner()).id == id)
                        .cloned()
                    else {
                        bad.push(format!("{l}: no request {id}"));
                        continue;
                    };
                    {
                        let mut x = q.lock().unwrap_or_else(|e| e.into_inner());
                        if matches!(x.state, ReqState::Coming | ReqState::Tossed) {
                            x.got = counts_of(o.get("got"));
                            if !o.get("declined").is_null() {
                                x.declined = Some(counts_of(o.get("declined")));
                            }
                        }
                    }
                    let state = if o.get("state").str() == Some("done") {
                        ReqState::Done
                    } else {
                        ReqState::Failed
                    };
                    pool.close(&q, state, o.get("why").str().unwrap_or(""), &job);
                }
                "toss" => {
                    let id = num(o.get("id")) as u64;
                    if let Some(q) = reqs
                        .iter()
                        .find(|q| q.lock().unwrap_or_else(|e| e.into_inner()).id == id)
                    {
                        let mut x = q.lock().unwrap_or_else(|e| e.into_inner());
                        if x.state == ReqState::Coming {
                            x.state = ReqState::Tossed;
                        }
                    }
                }
                "forGiver" => {
                    let r = pool.for_giver(&name, &job).map_or(Json::Null, |q| {
                        j::i(q.lock().unwrap_or_else(|e| e.into_inner()).id as i64)
                    });
                    eq(&mut bad, &mut n, &l, &r, o.get("r"));
                }
                "leave" => pool.leave(&name, &job),
                "join" => pool.join(&name),
                "status" => eq(&mut bad, &mut n, &l, &status_json(&pool), o.get("r")),
                _ => bad.push(format!("{l}: unknown op")),
            }
            let logs: Vec<Json> = job.logs.borrow_mut().drain(..).map(|s| j::s(&s)).collect();
            eq(
                &mut bad,
                &mut n,
                &format!("{l} log"),
                &j::a(logs),
                o.get("log"),
            );
        }
        eq(
            &mut bad,
            &mut n,
            &format!("crew {ci} status"),
            &status_json(&pool),
            c.get("status"),
        );
    }
    eprintln!("pool: {n} checks, {} differences", bad.len());
    report("pool", &bad);
}

// ---- ItemWatch sequences

fn item_of(v: &Json) -> Option<(String, f64)> {
    if v.is_null() || v.absent() {
        return None;
    }
    Some((st(v.get("name")).unwrap_or_default(), num(v.get("count"))))
}
fn cause_json(c: &aipbot::build::items::Cause) -> Json {
    let mut kv = vec![("cause", j::s(c.cause))];
    if let Some(b) = &c.by {
        kv.push(("by", j::s(b)));
    }
    if let Some(d) = &c.detail {
        kv.push(("detail", j::s(d)));
    }
    j::o(kv)
}

#[test]
fn item_watch() {
    let d = fixture("build_supply.json.gz");
    let (mut bad, mut n) = (Vec::new(), 0usize);
    for (ci, c) in d.get("items").items().iter().enumerate() {
        let ops = c.get("ops").items();
        // the clock at the start: the end clock less every tick
        let ticks: f64 = ops
            .iter()
            .filter(|o| o.get("op").str() == Some("tick"))
            .map(|o| num(o.get("ms")))
            .sum();
        let clock = Arc::new(Mutex::new(num(c.get("clock0")) - ticks));
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let bx = c.get("box");
        let box_ = if bx.is_null() {
            None
        } else {
            Some(SiteBox {
                x: num(bx.get("x")),
                y: num(bx.get("y")),
                z: num(bx.get("z")),
                sx: num(bx.get("sx")),
                sy: num(bx.get("sy")),
                sz: num(bx.get("sz")),
            })
        };
        let (ck, lg) = (clock.clone(), logs.clone());
        let mut w = ItemWatch::new(
            box_,
            strs(c.get("items")).into_iter().collect(),
            Arc::new(move || *ck.lock().unwrap_or_else(|e| e.into_inner())),
            Arc::new(move |m: &str| {
                lg.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(m.to_string())
            }),
        );
        let mut drops: Vec<Death> = Vec::new();
        for (oi, o) in ops.iter().enumerate() {
            let op = o.get("op").str().unwrap_or("");
            let l = format!("items {ci} op {oi} {op}");
            let name = st(o.get("name")).unwrap_or_default();
            let id = num(o.get("id")) as i64;
            match op {
                "tick" => *clock.lock().unwrap_or_else(|e| e.into_inner()) += num(o.get("ms")),
                "toss" => w.tossed(
                    o.get("by").str().unwrap_or(""),
                    p3(o.get("pos")),
                    o.get("why").str().unwrap_or(""),
                ),
                "dig" => w.dug(
                    o.get("by").str().unwrap_or(""),
                    i3(o.get("c")),
                    num(o.get("free")),
                ),
                "block" => w.block(i3(o.get("c")), o.get("old").str(), o.get("new").str()),
                "death" => {
                    let dd = o.get("d");
                    drops.push(Death {
                        x: num(dd.get("x")),
                        y: num(dd.get("y")),
                        z: num(dd.get("z")),
                        at: num(dd.get("at")),
                        by: st(dd.get("by")).unwrap_or_default(),
                    });
                }
                "spawn" => w.spawn(&name, id, p3(o.get("pos")), item_of(o.get("item")), &drops),
                "meta" => {
                    if o.get("skip").bool() != Some(true) {
                        w.seen(&name, id, p3(o.get("pos")), item_of(o.get("item")));
                    }
                }
                "lost" => w.lost(&name, id),
                "collect" => {
                    let crew: Vec<String> = strs(o.get("crewSet"));
                    let who = o.get("who").str();
                    w.collected(id, who, &|n: &str| crew.iter().any(|c| c == n));
                }
                "refresh" => w.refresh(),
                "cause" => {
                    let r = w.cause(p3(o.get("p")), None, &drops);
                    eq(&mut bad, &mut n, &l, &cause_json(&r), o.get("r"));
                }
                "query" => {
                    eq(
                        &mut bad,
                        &mut n,
                        &format!("{l} ground"),
                        &counts_arr(&w.ground()),
                        o.get("ground"),
                    );
                    eq(
                        &mut bad,
                        &mut n,
                        &format!("{l} despawned"),
                        &counts_arr(&w.despawned()),
                        o.get("despawned"),
                    );
                    let only: Option<Vec<String>> = if o.get("only").is_null() {
                        None
                    } else {
                        Some(strs(o.get("only")))
                    };
                    let f = |it: &str| only.as_ref().is_some_and(|o| o.iter().any(|x| x == it));
                    let s = w.summary(if only.is_some() { Some(&f) } else { None });
                    let got = j::a(
                        s.iter()
                            .map(|(k, v)| {
                                j::a(vec![
                                    j::s(k),
                                    j::o(vec![
                                        ("spawned", counts_arr(&v.stats.spawned)),
                                        ("crew", j::n(v.stats.picked_crew)),
                                        ("other", j::n(v.stats.picked_other)),
                                        ("despawned", j::n(v.stats.despawned)),
                                        ("early", j::n(v.stats.early)),
                                        ("ground", j::n(v.ground)),
                                    ]),
                                ])
                            })
                            .collect(),
                    );
                    eq(
                        &mut bad,
                        &mut n,
                        &format!("{l} summary"),
                        &got,
                        o.get("summary"),
                    );
                }
                _ => bad.push(format!("{l}: unknown op")),
            }
            let lg: Vec<Json> = logs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .drain(..)
                .map(|s| j::s(&s))
                .collect();
            if !o.get("log").absent() {
                eq(
                    &mut bad,
                    &mut n,
                    &format!("{l} log"),
                    &j::a(lg),
                    o.get("log"),
                );
            }
        }
        let recs = j::a(
            w.recs
                .values()
                .map(|r| {
                    j::o(vec![
                        ("id", j::s(&r.id)),
                        ("at", j::n(r.at)),
                        (
                            "pos",
                            j::o(vec![
                                ("x", j::i(r.pos[0])),
                                ("y", j::i(r.pos[1])),
                                ("z", j::i(r.pos[2])),
                            ]),
                        ),
                        ("item", j::opt_s(r.item.as_deref())),
                        ("count", j::n(r.count)),
                        ("cause", j::s(r.cause.cause)),
                        ("by", j::opt_s(r.cause.by.as_deref())),
                        ("detail", j::opt_s(r.cause.detail.as_deref())),
                        ("seers", j::a(r.seers.iter().map(|s| j::s(s)).collect())),
                        ("fate", j::opt_s(r.fate)),
                        ("fateBy", j::opt_s(r.fate_by.as_deref())),
                    ])
                })
                .collect(),
        );
        eq(
            &mut bad,
            &mut n,
            &format!("items {ci} recs"),
            &recs,
            c.get("recs"),
        );
        eq(
            &mut bad,
            &mut n,
            &format!("items {ci} logged"),
            &j::n(f64::from(w.logged)),
            c.get("logged"),
        );
    }
    eprintln!("items: {n} checks, {} differences", bad.len());
    report("items", &bad);
}

// ---- pause sequences

struct PzRun {
    pz: Pauses,
    us: Arc<Mutex<f64>>,
    date: Arc<Mutex<f64>>,
    attached: HashSet<String>,
    res: Vec<Json>,
}
impl PzRun {
    fn run(&mut self, ops: &[Json]) {
        for o in ops {
            let op = o.get("op").str().unwrap_or("");
            let bot = st(o.get("bot")).unwrap_or_default();
            let store = st(o.get("store"));
            let label = o.get("label").str().unwrap_or("").to_string();
            match op {
                "adv" => {
                    *self.us.lock().unwrap_or_else(|e| e.into_inner()) += num(o.get("us"));
                    *self.date.lock().unwrap_or_else(|e| e.into_inner()) += num(o.get("ms"));
                }
                "attach" => {
                    if self.pz.attach(&bot) {
                        self.attached.insert(bot);
                    }
                }
                "detach" => {
                    if self.attached.remove(&bot) {
                        self.pz.detach(&bot);
                    }
                }
                "packet" => self.pz.packet(
                    &bot,
                    o.get("name").str().unwrap_or(""),
                    o.get("status").num(),
                ),
                "tick" => {
                    let p = if o.get("pos").is_null() {
                        None
                    } else {
                        Some(p3(o.get("pos")))
                    };
                    self.pz.tick(&bot, p);
                }
                "within" => {
                    let w = self.pz.within_begin(store.as_deref(), &label);
                    self.run(o.get("body").items());
                    self.pz.within_end(w);
                }
                "sync" => {
                    let s = self.pz.sync_begin(store.as_deref(), &label);
                    self.run(o.get("body").items());
                    self.pz.sync_end(s);
                }
                "slice" => {
                    let t0 = self.pz.now() - num(o.get("back")) / 1000.0;
                    self.pz.slice(store.as_deref(), &label, t0);
                }
                "setSub" => self.pz.set_sub(store.as_deref(), o.get("label").str()),
                "failed" => self.pz.failed(store.as_deref(), o.get("why").str()),
                "open" => {
                    let r = self.pz.open(&bot, None).map_or(Json::Null, |x| {
                        j::o(vec![
                            ("ms", j::n(x.ms)),
                            ("stack", j::a(x.stack.iter().map(|s| j::s(s)).collect())),
                            ("sub", j::opt_s(x.sub.as_deref())),
                            ("fail", j::opt_s(x.fail.as_deref())),
                        ])
                    });
                    self.res.push(r);
                }
                "table" => {
                    let t = self.pz.table(num(o.get("since")));
                    self.res.push(table_json(&t));
                }
                _ => {}
            }
        }
    }
}

#[test]
fn pauses() {
    let d = fixture("build_supply.json.gz");
    let (mut bad, mut n) = (Vec::new(), 0usize);
    for (ci, c) in d.get("pauses").items().iter().enumerate() {
        let us = Arc::new(Mutex::new(num(c.get("us0"))));
        let date = Arc::new(Mutex::new(num(c.get("date0"))));
        let (u2, d2) = (us.clone(), date.clone());
        let pz = Pauses::new(
            Arc::new(move || *u2.lock().unwrap_or_else(|e| e.into_inner()) / 1000.0),
            Arc::new(move || *d2.lock().unwrap_or_else(|e| e.into_inner())),
        );
        let mut r = PzRun {
            pz,
            us,
            date,
            attached: HashSet::new(),
            res: Vec::new(),
        };
        r.run(c.get("ops").items());
        eq(
            &mut bad,
            &mut n,
            &format!("pauses {ci} results"),
            &j::a(r.res.clone()),
            c.get("res"),
        );
        eq(
            &mut bad,
            &mut n,
            &format!("pauses {ci} list"),
            &j::a(r.pz.list.iter().map(pause_json).collect()),
            c.get("list"),
        );
        eq(
            &mut bad,
            &mut n,
            &format!("pauses {ci} table"),
            &table_json(&r.pz.table(0.0)),
            c.get("table"),
        );
    }
    eprintln!("pauses: {n} checks, {} differences", bad.len());
    report("pauses", &bad);
}

// ---- the JS unit tests' cases in Rust

/// tests/test_build_items_pure.js
#[test]
fn js_items_pure() {
    let now = Arc::new(Mutex::new(1_000_000.0f64));
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let (ck, lg) = (now.clone(), logs.clone());
    let adv = |ms: f64| *now.lock().unwrap_or_else(|e| e.into_inner()) += ms;
    let items: HashSet<String> = ["repeater", "smooth_stone"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut w = ItemWatch::new(
        Some(SiteBox {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            sx: 10.0,
            sy: 10.0,
            sz: 10.0,
        }),
        items,
        Arc::new(move || *ck.lock().unwrap_or_else(|e| e.into_inner())),
        Arc::new(move |m: &str| {
            lg.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(m.to_string())
        }),
    );
    let mut drops: Vec<Death> = Vec::new();
    let has_log = |re: &dyn Fn(&str) -> bool| {
        logs.lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|l| re(l))
    };
    // 1. popped: the support went, then the repeater turned into air without a dig
    w.block([5, 64, 5], Some("smooth_stone"), Some("air"));
    adv(50.0);
    w.block([5, 65, 5], Some("repeater"), Some("air"));
    adv(50.0);
    w.spawn("A", 1, [5.5, 65.1, 5.5], None, &drops);
    w.refresh();
    assert!(
        w.ground().is_empty(),
        "the kind is not known before the metadata"
    );
    w.seen("A", 1, [5.5, 65.1, 5.5], Some(("repeater".into(), 1.0)));
    w.refresh();
    let r1 = w.recs.get(&"1".to_string()).cloned().expect("rec 1");
    assert_eq!(r1.cause.cause, "popped");
    assert!(r1
        .cause
        .detail
        .as_deref()
        .unwrap_or("")
        .contains("smooth_stone->air at 5,64,5"));
    assert_eq!(w.ground(), vec![("repeater".to_string(), 1.0)]);
    assert!(has_log(
        &|l| l.starts_with("[items] popped 1 repeater at 5,65,5")
    ));
    // 2. dig with a full pack (negative control for popped)
    adv(5000.0);
    w.dug("A", [2, 66, 2], 0.0);
    adv(400.0);
    w.block([2, 66, 2], Some("smooth_stone"), Some("air"));
    w.spawn(
        "A",
        2,
        [2.5, 66.2, 2.5],
        Some(("smooth_stone".into(), 1.0)),
        &drops,
    );
    w.refresh();
    let r2 = w.recs.get(&"2".to_string()).cloned().expect("rec 2");
    assert_eq!((r2.cause.cause, r2.cause.by.as_deref()), ("dig", Some("A")));
    assert!(r2
        .cause
        .detail
        .as_deref()
        .unwrap_or("")
        .contains("0 slots free"));
    // 3. a toss: hand-over; one 10 s before is not the cause (negative control)
    adv(5000.0);
    w.tossed("A", [3.5, 66.3, 3.5], "hand-over");
    adv(300.0);
    w.spawn(
        "A",
        3,
        [3.6, 66.0, 4.4],
        Some(("repeater".into(), 3.0)),
        &drops,
    );
    w.refresh();
    let r3 = w.recs.get(&"3".to_string()).cloned().expect("rec 3");
    assert_eq!(
        (r3.cause.cause, r3.cause.detail.as_deref()),
        ("toss", Some("hand-over"))
    );
    adv(10000.0);
    w.spawn(
        "A",
        4,
        [3.6, 66.0, 4.4],
        Some(("repeater".into(), 2.0)),
        &drops,
    );
    w.refresh();
    assert_eq!(
        w.recs.get(&"4".to_string()).map(|r| r.cause.cause),
        Some("unknown")
    );
    // 4. death; far from the site not counted (negative control)
    adv(1000.0);
    drops.push(Death {
        x: 7.0,
        y: 64.0,
        z: 7.0,
        at: *now.lock().unwrap_or_else(|e| e.into_inner()),
        by: "B".into(),
    });
    w.spawn(
        "A",
        5,
        [7.2, 64.5, 7.8],
        Some(("smooth_stone".into(), 20.0)),
        &drops,
    );
    w.refresh();
    assert_eq!(
        w.recs.get(&"5".to_string()).map(|r| r.cause.cause),
        Some("death")
    );
    w.spawn(
        "A",
        6,
        [500.0, 64.0, 500.0],
        Some(("repeater".into(), 1.0)),
        &drops,
    );
    assert!(!w.recs.has(&"6".to_string()));
    // 5. ends: picked, early, despawned; a stack another bot still sees stays
    w.collect(3, "B", true);
    assert_eq!(
        w.by_item
            .get(&"repeater".to_string())
            .map(|s| s.picked_crew),
        Some(3.0)
    );
    w.lost("A", 2);
    assert_eq!(
        w.by_item.get(&"smooth_stone".to_string()).map(|s| s.early),
        Some(1.0)
    );
    adv(aipbot::build::items::DESPAWN_MS + 1000.0);
    w.lost("A", 1);
    assert_eq!(w.despawned(), vec![("repeater".to_string(), 1.0)]);
    assert!(has_log(
        &|l| l.starts_with("[items] despawned 1 repeater at 5,65,5 (popped)")
    ));
    assert_eq!(
        w.ground().iter().find(|e| e.0 == "repeater").map(|e| e.1),
        Some(2.0)
    );
    w.spawn(
        "B",
        4,
        [3.6, 66.0, 4.4],
        Some(("repeater".into(), 2.0)),
        &drops,
    );
    w.lost("A", 4);
    assert!(
        w.recs
            .get(&"4".to_string())
            .is_some_and(|r| r.fate.is_none()),
        "B still sees it"
    );
    let s = w.summary(Some(&|it: &str| it == "repeater"));
    assert_eq!(
        s[0].1.stats.spawned,
        vec![
            ("popped".to_string(), 1.0),
            ("toss".to_string(), 3.0),
            ("unknown".to_string(), 2.0)
        ]
    );
}

/// tests/test_build_pauses_pure.js (a fake clock for the sleeps and the busy loop)
#[test]
fn js_pauses_pure() {
    let t = Arc::new(Mutex::new(5000.0f64));
    let date = Arc::new(Mutex::new(1.7e12f64));
    let (t2, d2) = (t.clone(), date.clone());
    let mut pz = Pauses::new(
        Arc::new(move || *t2.lock().unwrap_or_else(|e| e.into_inner())),
        Arc::new(move || *d2.lock().unwrap_or_else(|e| e.into_inner())),
    );
    let adv = |ms: f64| {
        *t.lock().unwrap_or_else(|e| e.into_inner()) += ms;
        *date.lock().unwrap_or_else(|e| e.into_inner()) += ms;
    };
    assert!(pz.attach("pzA") && pz.attach("pzB"));
    let click = |pz: &mut Pauses, b: &str| pz.packet(b, "block_place", None);
    let sleep = |pz: &mut Pauses, b: &str, ms: f64, label: &str| {
        let w = pz.within_begin(Some(b), label);
        adv(ms);
        pz.within_end(w);
    };
    click(&mut pz, "pzA");
    sleep(&mut pz, "pzA", 650.0, "wait: hand-over");
    click(&mut pz, "pzA");
    sleep(&mut pz, "pzA", 100.0, "server: click");
    click(&mut pz, "pzA");
    pz.packet("pzA", "block_dig", Some(0.0));
    adv(700.0);
    pz.packet("pzA", "block_dig", Some(2.0));
    click(&mut pz, "pzA");
    pz.failed(Some("pzA"), Some("no way"));
    sleep(&mut pz, "pzA", 600.0, "cpu: plan");
    click(&mut pz, "pzA");
    let mine: Vec<_> = pz.list.iter().filter(|p| p.bot == "pzA").cloned().collect();
    assert_eq!(mine.len(), 2, "{mine:?}");
    assert_eq!(
        (mine[0].cls, mine[0].top.as_str()),
        ("bot", "wait: hand-over")
    );
    assert_eq!(
        (mine[1].cls, mine[1].fail.as_deref()),
        ("retry", Some("no way"))
    );
    // an open pause seen live; an action closes it
    click(&mut pz, "pzA");
    let w = pz.within_begin(Some("pzA"), "walk");
    adv(120.0);
    let o = pz.open("pzA", None).expect("open");
    assert!(o.ms >= 100.0 && o.stack == vec!["walk".to_string()]);
    pz.within_end(w);
    click(&mut pz, "pzA");
    assert!(pz.open("pzA", None).is_some_and(|o| o.ms < 50.0));
    assert!(pz.open("nobody", None).is_none());
    // another bot's synchronous claim is a cpu pause of the other
    click(&mut pz, "pzB");
    let wb = pz.within_begin(Some("pzB"), "other: idle");
    adv(50.0);
    let s = pz.sync_begin(Some("pzA"), "claim");
    adv(600.0);
    pz.sync_end(s);
    adv(150.0);
    pz.within_end(wb);
    click(&mut pz, "pzB");
    let pb: Vec<_> = pz
        .list
        .iter()
        .filter(|p| p.bot == "pzB" && p.top != "other: unlabelled")
        .cloned()
        .collect();
    assert_eq!(pb.len(), 1, "{pb:?}");
    assert_eq!(pb[0].cls, "cpu");
    assert!(pb[0].top.contains("cpu other: claim"));
    // negative control: moving ticks are actions
    let n1 = pz.list.len();
    click(&mut pz, "pzB");
    for i in 0..14 {
        pz.tick("pzB", Some([0.2 * f64::from(i), 64.0, 0.0]));
        adv(50.0);
    }
    click(&mut pz, "pzB");
    assert_eq!(
        pz.list[n1..].iter().filter(|p| p.bot == "pzB").count(),
        0,
        "walking is no pause"
    );
    let tb = pz.table(0.0);
    for c in ["bot", "retry", "cpu"] {
        assert!(tb.by_class.iter().any(|e| e.0 == c), "{c}");
    }
    // supply's open: the race's sleep label stays until its timer is up
    click(&mut pz, "pzA");
    let w = pz.within_begin(Some("pzA"), "server: container");
    let at = pz.now() + 5000.0;
    pz.within_end_at(w, at);
    assert_eq!(
        pz.open("pzA", None).map(|o| o.stack),
        Some(vec!["server: container".to_string()])
    );
    adv(5001.0);
    assert_eq!(
        pz.open("pzA", None).map(|o| o.stack),
        Some(Vec::<String>::new())
    );
}

/// tests/test_build_ground_pure.js, part 1 (pool.room)
#[test]
fn js_ground_room() {
    let reg = |n: &str| match n {
        "smooth_stone" | "glass" => Some(64),
        "white_bed" => Some(1),
        _ => None,
    };
    let inv = |stacks: Vec<(&str, f64)>| -> Vec<Stack> {
        stacks
            .into_iter()
            .enumerate()
            .map(|(i, (n, c))| Stack {
                slot: 9 + i,
                name: n.into(),
                count: c,
                type_: 0,
                holds: Counts::new(),
            })
            .collect()
    };
    let mut full: Vec<(&str, f64)> = (0..33).map(|_| ("dirt", 64.0)).collect();
    full.push(("smooth_stone", 60.0));
    let items: Counts = vec![("smooth_stone".into(), 100.0), ("glass".into(), 30.0)];
    assert_eq!(
        room(&inv(full), &items, &reg),
        vec![("smooth_stone".to_string(), 68.0)]
    );
    let all: Vec<(&str, f64)> = (0..36).map(|_| ("dirt", 64.0)).collect();
    assert!(
        room(&inv(all), &vec![("glass".into(), 10.0)], &reg).is_empty(),
        "a full pack takes nothing"
    );
    let want: Counts = vec![("white_bed".into(), 3.0), ("glass".into(), 100.0)];
    assert_eq!(room(&inv(vec![]), &want, &reg), want);
}

/// tests/test_build_stock_pure.js, part 3 (supply.supplyBoxes told by name when the contents are not shown)
#[test]
fn js_stock_supply_boxes() {
    let names = |id: i64| {
        if id == 1 {
            Some("smooth_stone".to_string())
        } else {
            None
        }
    };
    let bx = |slot: usize, contents: Option<Vec<(Option<i64>, f64)>>| Stack {
        slot,
        name: "white_shulker_box".into(),
        count: 1.0,
        type_: 0,
        holds: contents.map_or(Counts::new(), |c| box_holds_of(&c, &names)),
    };
    let pack = vec![
        bx(10, None),
        bx(11, Some(vec![(Some(1), 64.0)])),
        Stack {
            slot: 12,
            name: "glass".into(),
            count: 64.0,
            type_: 0,
            holds: Counts::new(),
        },
    ];
    let glass: HashSet<String> = ["glass".to_string()].into_iter().collect();
    let boxes: HashSet<String> = ["white_shulker_box".to_string()].into_iter().collect();
    let slots = |b: &HashSet<String>| {
        supply_boxes(&pack, Some(b))
            .iter()
            .map(|s| s.slot)
            .collect::<Vec<_>>()
    };
    assert_eq!(slots(&glass), vec![10, 11]);
    assert_eq!(
        slots(&boxes),
        vec![11],
        "the blueprint builds with that box: only the one with contents"
    );
}
