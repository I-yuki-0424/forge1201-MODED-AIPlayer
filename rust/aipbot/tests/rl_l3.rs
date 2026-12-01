//! L3 of the RL environment (docs/proposed/bot-rust/rl.md): src/rl's JS against its Rust port, exactly (every number bit for bit, every
//! key in its order, every string as JSON.stringify writes it).
//!
//! - `pure`: tests/fixtures/rl_pure.jsonl.gz (scripts/bot/rl_fixtures.js --pure): action specs and hashes, action validation and key
//!   schedules, goals, reward v6, the tables, categories of every state, the declared specs, vocabulary, localeCompare, numbers, log1p,
//!   mulberry32 and run_env's goal sampling.
//! - `corpus`: AIPBOT_CORPUS/rl-fixtures/*.rl.jsonl.gz (scripts/bot/rl_fixtures.js --corpus): the corpus file drives one Bot through
//!   rec::follow; at every sampled tick observation.js `observe` and SkillSpace `observe` (with its candidates, the reach flood and
//!   mineflayer's crosshair) must equal the JS bot's at the same tick, and again on a generated state (another reachable cell, a random look,
//!   items put into the pack) of a fork. AIPBOT_RL_RUNS=a,b limits the fixtures (substrings).

use aipbot::data::Registry;
use aipbot::host::{At, Kit};
use aipbot::net::Incoming;
use aipbot::proto::json::Json;
use aipbot::proto::v767::{play_c, types, Packet};
use aipbot::rec::corpus::{self, Event};
use aipbot::rec::follow::Follow;
use aipbot::rl::damage::DamageLog;
use aipbot::rl::drive::Ev;
use aipbot::rl::goal::{assess, Goal, Snap};
use aipbot::rl::js;
use aipbot::rl::observation::{block_at_cursor, category_of, obs_spec, observe, EpView};
use aipbot::rl::progress::{adv_table, ProgressTracker};
use aipbot::rl::reward::{CrafterReward, PEvent, Table};
use aipbot::rl::run_skill_env::{count_logs, ground_cell};
use aipbot::rl::space::{self, Clock, Last, SkillSpace};
use aipbot::rl::spec;
use aipbot::skills::options::Rules;
use aipbot::skills::world::Wv;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn gz_lines(p: &Path) -> Vec<Json> {
    let raw = std::fs::read(p).expect("fixture");
    let text = aipbot::zlib::gunzip(&raw).expect("gunzip");
    String::from_utf8(text)
        .expect("utf8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| untag(&Json::parse(l).expect("json")))
        .collect()
}

/// record.js's tags back to numbers ({"$f": "-0" | "NaN" | "Infinity"}).
fn untag(j: &Json) -> Json {
    if let Some(v) = j.float() {
        if !matches!(j, Json::Num(_)) {
            return Json::Num(v);
        }
    }
    match j {
        Json::Arr(a) => Json::Arr(a.iter().map(untag).collect()),
        Json::Obj(m) => Json::Obj(m.iter().map(|(k, v)| (k.clone(), untag(v))).collect()),
        _ => j.clone(),
    }
}

/// Exact comparison: keys in the same order, numbers bit for bit (NaN = NaN).
fn diff(a: &Json, b: &Json, path: &str) -> Option<String> {
    match (a, b) {
        (Json::Obj(x), Json::Obj(y)) => {
            let kx: Vec<&str> = x.iter().map(|e| e.0.as_str()).collect();
            let ky: Vec<&str> = y.iter().map(|e| e.0.as_str()).collect();
            if kx != ky {
                return Some(format!("{path}: keys {kx:?} != {ky:?}"));
            }
            x.iter()
                .zip(y)
                .find_map(|((k, v), (_, w))| diff(v, w, &format!("{path}.{k}")))
        }
        (Json::Arr(x), Json::Arr(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: length {} != {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (v, w))| diff(v, w, &format!("{path}[{i}]")))
        }
        (Json::Num(x), Json::Num(y)) => {
            if x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()) {
                None
            } else {
                Some(format!("{path}: {x:?} != {y:?}"))
            }
        }
        _ if a == b => None,
        _ => Some(format!(
            "{path}: {} != {}",
            js::stringify_lossy(a),
            js::stringify_lossy(b)
        )),
    }
}

fn pure_lines() -> Vec<Json> {
    gz_lines(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rl_pure.jsonl.gz"))
}

fn kit() -> Arc<Kit> {
    Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"))
}

fn pevent(j: &Json) -> PEvent {
    let s = |k: &str| j.get(k).str().unwrap_or("").to_string();
    let n = j.get("n").num().unwrap_or(0.0);
    match j.get("type").str().unwrap_or("") {
        "mined" => PEvent::Mined {
            block: s("block"),
            n,
        },
        "killed" => PEvent::Killed {
            entity: s("entity"),
            n,
        },
        "stat" => PEvent::Stat {
            stat: s("stat"),
            name: s("name"),
            n,
        },
        "dawn" => PEvent::Dawn {
            slept: j.get("slept").bool().unwrap_or(false),
        },
        "death" => PEvent::Death,
        "failed" => PEvent::Failed {
            reason: s("reason"),
        },
        _ => PEvent::Advancement { id: s("id") },
    }
}

fn snap(j: &Json) -> Snap {
    let p = |v: &Json| {
        [
            v.get("x").num().unwrap_or(0.0),
            v.get("y").num().unwrap_or(0.0),
            v.get("z").num().unwrap_or(0.0),
        ]
    };
    Snap {
        pos: p(j.get("pos")),
        origin: p(j.get("origin")),
        inv: js::keys(j.get("inv"))
            .into_iter()
            .map(|k| (k.to_string(), j.get("inv").get(k).int().unwrap_or(0)))
            .collect(),
        dead: j.get("dead").bool().unwrap_or(false),
    }
}

#[test]
fn pure() {
    let kit = kit();
    let reg = &kit.reg;
    let table = Arc::new(Table::load().expect("tables"));
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    let mut bad = Vec::new();
    for l in pure_lines() {
        let t = l.get("t").str().unwrap_or("").to_string();
        *counts
            .entry(match t.as_str() {
                "spec" => "spec",
                "g6" => "g6",
                "act" => "act",
                "goal" => "goal",
                "reward" => "reward",
                "tables" => "tables",
                "cats" => "cats",
                "specs" => "specs",
                "locale" => "locale",
                "nums" => "nums",
                "mulberry" => "mulberry",
                _ => "?",
            })
            .or_default() += 1;
        let mut err = |m: String| bad.push(format!("[{t}] {m}"));
        match t.as_str() {
            "spec" => {
                let name = l.get("name").str().unwrap_or("");
                let ticks = l.get("ticks").int().unwrap_or(0);
                let s = if name == "skills_v1" {
                    space::action_spec()
                } else {
                    spec::by_name(name, ticks).expect("spec")
                };
                if let Some(d) = diff(&s.to_json(), l.get("spec"), name) {
                    err(d);
                }
                if s.hash() != l.get("hash").str().unwrap_or("") {
                    err(format!("{name} {ticks}: hash {}", s.hash()));
                }
                if name != "skills_v1" {
                    let c = spec::check(s).err();
                    if c.as_deref() != l.get("check").str() {
                        err(format!("{name} {ticks}: check {c:?}"));
                    }
                }
            }
            "g6" => {
                let v = l.get("v").num().unwrap_or(f64::NAN);
                if spec::g6(v) != l.get("s").str().unwrap_or("") {
                    err(format!("g6({v}) = {}", spec::g6(v)));
                }
            }
            "act" => {
                let s = spec::by_name(l.get("spec").str().unwrap_or(""), 4).expect("spec");
                let a = l.get("a");
                let e = spec::validate(&s, a).err();
                if e.as_deref() != l.get("err").str() {
                    err(format!(
                        "{}: {e:?} != {:?}",
                        js::stringify_lossy(a),
                        l.get("err").str()
                    ));
                } else if e.is_none() {
                    let sch: Vec<Json> = spec::key_schedule(&s, a)
                        .into_iter()
                        .map(|t| {
                            Json::Obj(t.into_iter().map(|(k, v)| (k, Json::Bool(v))).collect())
                        })
                        .collect();
                    if let Some(d) = diff(&Json::Arr(sch), l.get("sch"), "sch") {
                        err(d);
                    }
                }
            }
            "goal" => {
                let g = Goal::validate(l.get("g"));
                match (&g, l.get("goal")) {
                    (Ok(goal), j) if !j.is_null() => {
                        if let Some(d) = diff(&goal.to_json(), j, "goal") {
                            err(d);
                        }
                        let v3 = |v: &Json| {
                            [
                                v.get("x").num().unwrap_or(0.0),
                                v.get("y").num().unwrap_or(0.0),
                                v.get("z").num().unwrap_or(0.0),
                            ]
                        };
                        let enc = goal.encode(v3(l.get("pos")), v3(l.get("origin")));
                        if let Some(d) = diff(&js::nums(&enc), l.get("enc"), "enc") {
                            err(d);
                        }
                        let mut prev: Option<Snap> = None;
                        for s in l.get("snaps").items() {
                            let sn = snap(s.get("snap"));
                            let r = assess(goal, &sn, prev.as_ref());
                            let rj = js::obj(vec![
                                ("task", js::num(r.task)),
                                ("shaping", js::num(r.shaping)),
                                ("terminated", js::b(r.terminated)),
                                ("outcome", js::s(r.outcome)),
                            ]);
                            if let Some(d) = diff(&rj, s.get("r"), "assess") {
                                err(d);
                            }
                            prev = Some(sn);
                        }
                    }
                    (Err(e), j) if j.is_null() => {
                        if Some(e.0.as_str()) != l.get("err").str() {
                            err(format!(
                                "{}: {} != {:?}",
                                js::stringify_lossy(l.get("g")),
                                e.0,
                                l.get("err").str()
                            ));
                        }
                    }
                    (r, _) => err(format!(
                        "{}: {r:?} vs {}",
                        js::stringify_lossy(l.get("g")),
                        js::stringify_lossy(&l)
                    )),
                }
            }
            "reward" => {
                let mut r = CrafterReward::new(table.clone());
                for s in l.get("steps").items() {
                    let evs: Vec<PEvent> = s.get("evs").items().iter().map(pevent).collect();
                    if s.get("reset").bool() == Some(true) {
                        r.new_episode();
                    }
                    let sc = r.score(&evs);
                    let done = Json::Arr(r.done.iter().map(|d| js::s(d)).collect());
                    if let Some(d) = diff(&done, s.get("done"), "done") {
                        err(d);
                    }
                    let scj = js::obj(vec![
                        ("total", js::num(sc.total)),
                        ("terms", sc.terms_json()),
                    ]);
                    if let Some(d) = diff(&scj, s.get("sc"), "score") {
                        err(d);
                        break;
                    }
                    if let Some(d) = diff(&js::nums(&r.progress()), s.get("progress"), "progress") {
                        err(d);
                    }
                    let kills = Json::Arr(
                        r.kills
                            .iter()
                            .map(|(n, k)| Json::Arr(vec![js::s(n), js::num(*k)]))
                            .collect(),
                    );
                    if let Some(d) = diff(&kills, s.get("kills"), "kills") {
                        err(d);
                    }
                    for (k, v) in [("days", r.days), ("slept", r.slept), ("deaths", r.deaths)] {
                        if s.get(k).num() != Some(v) {
                            err(format!("{k} {v}"));
                        }
                    }
                    for (stage, k) in [("days", "stage"), ("doc", "doc")] {
                        let v = table.stage_reward(&sc.terms, stage).expect("stage");
                        if s.get(k).num().map(f64::to_bits) != Some(v.to_bits()) {
                            err(format!("stage {stage}: {v}"));
                        }
                    }
                }
            }
            "tables" => {
                let t = l.get("table");
                if let Some(d) = diff(&table.stages_json, t.get("stages"), "stages") {
                    err(d);
                }
                let ms: Vec<Json> = table.milestones().into_iter().map(js::s).collect();
                if let Some(d) = diff(&Json::Arr(ms), l.get("milestones"), "milestones") {
                    err(d);
                }
                if l.get("dim").int() != Some(table.progress_dim() as i64) {
                    err("progress dim".into());
                }
                let src =
                    Table::parse(&js::stringify_lossy(t), &js::stringify_lossy(l.get("list")))
                        .expect("js tables");
                if src != *table {
                    err("the Rust copy of reward-v6.json / progress-list.json differs from src/rl's".into());
                }
            }
            "cats" => {
                for (s, c) in l.get("cats").items().iter().enumerate() {
                    let r = category_of(reg, Some(s as u32));
                    if c.int() != Some(r) {
                        err(format!("state {s}: {r} != {}", js::stringify_lossy(c)));
                        break;
                    }
                }
            }
            "specs" => {
                if let Some(d) = diff(&obs_spec(), l.get("obs"), "obs_spec") {
                    err(d);
                }
                let voc = space::vocab(reg, None);
                let vj = js::obj(vec![
                    ("items", js::strs(&voc.items)),
                    ("entities", js::strs(&voc.entities)),
                ]);
                if let Some(d) = diff(&vj, l.get("voc"), "vocab") {
                    err(d);
                }
                let sk = space::obs_spec(voc.entities.len(), table.progress_dim()).expect("spec");
                if let Some(d) = diff(&sk, l.get("skill"), "skill obs_spec") {
                    err(d);
                }
                if let Some(d) = diff(
                    &js::strs(&space::reason_list()),
                    l.get("reasons"),
                    "reasons",
                ) {
                    err(d);
                }
                if let Some(d) = diff(&js::strs(&space::CMDS), l.get("cmds"), "cmds") {
                    err(d);
                }
            }
            "locale" => {
                let mut names: Vec<String> = reg.items().map(|i| i.name.clone()).collect();
                names.sort_by(|a, b| js::locale_cmp(a, b));
                if let Some(d) = diff(&js::strs(&names), l.get("sorted"), "localeCompare") {
                    err(d);
                }
            }
            "nums" => {
                for n in l.get("nums").items() {
                    let x = n.at(0).num().unwrap_or(f64::NAN);
                    if js::stringify_lossy(&Json::Num(x)) != n.at(1).str().unwrap_or("") {
                        err(format!(
                            "JSON {x:?}: {} != {:?}",
                            js::stringify_lossy(&Json::Num(x)),
                            n.at(1).str()
                        ));
                    }
                    let lp = js::log1p(x.abs());
                    if diff(&Json::Num(lp), n.at(2), "").is_some() {
                        err(format!("log1p({}) = {lp:?} != {:?}", x.abs(), n.at(2)));
                    }
                }
            }
            "mulberry" => {
                let a = l.get("a").num().unwrap_or(0.0) as u32;
                let mut m = js::Mulberry32::new(a);
                let d: Vec<f64> = (0..3).map(|_| m.next_f64()).collect();
                if let Some(x) = diff(&js::nums(&d), l.get("draws"), "draws") {
                    err(x);
                }
                let mut m = js::Mulberry32::new(a);
                let g = aipbot::rl::run_env::goal_for(
                    &aipbot::rl::run_env::GoalSource::Sample(
                        l.get("sample").str().unwrap_or("").into(),
                    ),
                    &mut m,
                    0,
                )
                .expect("goal");
                if let Some(x) = diff(&g.to_json(), l.get("goal"), "goalFor") {
                    err(x);
                }
                let heading = (m.next_f64() * 8.0).floor() * 45.0;
                if l.get("heading").num() != Some(heading) {
                    err(format!("heading {heading}"));
                }
            }
            _ => err("unknown line".into()),
        }
    }
    eprintln!("rl pure fixtures: {counts:?}");
    assert!(
        counts.get("act").copied().unwrap_or(0) >= 500
            && counts.get("goal").copied().unwrap_or(0) >= 300,
        "fixture too small: {counts:?}"
    );
    assert!(
        bad.is_empty(),
        "{} differences, first: {:?}",
        bad.len(),
        &bad[..bad.len().min(8)]
    );
}

// ---- the corpus

fn fixtures(root: &Path) -> Vec<PathBuf> {
    let filter: Vec<String> = std::env::var("AIPBOT_RL_RUNS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let mut v: Vec<PathBuf> = std::fs::read_dir(root.join("rl-fixtures"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    v.retain(|p| {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        n.ends_with(".rl.jsonl.gz")
            && (filter.is_empty() || filter.iter().any(|f| n.contains(f.as_str())))
    });
    v.sort();
    v
}

fn v3(j: &Json) -> [f64; 3] {
    if j.has("x") {
        [
            j.get("x").num().unwrap_or(f64::NAN),
            j.get("y").num().unwrap_or(f64::NAN),
            j.get("z").num().unwrap_or(f64::NAN),
        ]
    } else {
        [
            j.at(0).num().unwrap_or(f64::NAN),
            j.at(1).num().unwrap_or(f64::NAN),
            j.at(2).num().unwrap_or(f64::NAN),
        ]
    }
}

/// (rust observe ms, rust skill observe ms, js observe ms, js skill observe ms, rust samples, js samples) over all fixtures
static TOTAL: std::sync::Mutex<(f64, f64, f64, f64, u64, u64)> =
    std::sync::Mutex::new((0.0, 0.0, 0.0, 0.0, 0, 0));

thread_local! {
    /// negative controls caught / run on this thread
    static CONTROL: std::cell::RefCell<(u64, u64)> = const { std::cell::RefCell::new((0, 0)) };
}

thread_local! {
    /// (observe ms, SkillSpace.observe ms, samples) of this thread
    static BENCH: std::cell::RefCell<(f64, f64, u64)> = const { std::cell::RefCell::new((0.0, 0.0, 0)) };
}

/// Observes `bot` with a sample's inputs and compares every part; the differences.
fn check(bot: &aipbot::host::Bot, sp: &mut SkillSpace, s: &Json, what: &str) -> Vec<String> {
    let mut out = Vec::new();
    let ep = s.get("ep");
    let goal = Goal::validate(ep.get("goal")).expect("goal");
    let view = EpView {
        goal: &goal,
        origin: v3(ep.get("origin")),
        step: ep.get("step").int().unwrap_or(0),
    };
    let t0 = std::time::Instant::now();
    let obs = observe(bot, &view);
    BENCH.with(|b| b.borrow_mut().0 += t0.elapsed().as_secs_f64() * 1000.0);
    if let Some(d) = diff(&obs, s.get("obs"), &format!("{what}.obs")) {
        out.push(d);
    }
    let p = s.get("sp");
    let progress: Vec<f64> = p
        .get("progress")
        .items()
        .iter()
        .map(|v| v.num().unwrap_or(f64::NAN))
        .collect();
    let last = Last {
        reason: p.get("last").get("reason").str().unwrap_or("").into(),
        ticks: p.get("last").get("ticks").num().unwrap_or(f64::NAN),
    };
    let killed: Vec<(String, f64)> = p
        .get("killed")
        .items()
        .iter()
        .map(|e| {
            (
                e.at(0).str().unwrap_or("").into(),
                e.at(1).num().unwrap_or(0.0),
            )
        })
        .collect();
    let c = p.get("clock");
    let clock = Clock {
        frac: c.get("frac").num().unwrap_or(0.0),
        step: c.get("step").num().unwrap_or(0.0),
        tod: c.get("tod").num().unwrap_or(0.0),
    };
    let rules = Rules::default();
    let t0 = std::time::Instant::now();
    let sk = sp.observe(bot, &rules, &progress, &last, &killed, clock);
    BENCH.with(|b| {
        let mut b = b.borrow_mut();
        b.1 += t0.elapsed().as_secs_f64() * 1000.0;
        b.2 += 1;
    });
    let cands = Json::Arr(
        sp.cands
            .iter()
            .map(|c| {
                Json::Arr(vec![
                    js::s(c.cmd),
                    c.args.clone(),
                    js::int(c.item),
                    js::int(c.ent),
                    js::nums(&c.feat),
                ])
            })
            .collect(),
    );
    if let Some(d) = diff(&cands, s.get("cands"), &format!("{what}.cands")) {
        out.push(d);
    }
    if let Some(d) = diff(&sk, s.get("sk"), &format!("{what}.sk")) {
        out.push(d);
    }
    if s.get("nodes").int() != Some(sp.last_nodes.len() as i64) {
        out.push(format!(
            "{what}.nodes: {} != {}",
            sp.last_nodes.len(),
            js::stringify_lossy(s.get("nodes"))
        ));
    }
    let first = Json::Arr(
        sp.last_nodes
            .iter()
            .take(50)
            .map(|n| js::ints(&[n[0], n[1], n[2]]))
            .collect(),
    );
    if let Some(d) = diff(&first, s.get("nodesFirst"), &format!("{what}.nodesFirst")) {
        out.push(d);
    }
    let mut w = Wv::of(bot, &rules);
    let cur = block_at_cursor(bot, &mut w, 5.0).map_or(Json::Null, |c| {
        js::nums(&[
            f64::from(c.cell[0]),
            f64::from(c.cell[1]),
            f64::from(c.cell[2]),
            f64::from(c.face),
            c.intersect[0],
            c.intersect[1],
            c.intersect[2],
        ])
    });
    if let Some(d) = diff(&cur, s.get("cursor"), &format!("{what}.cursor")) {
        out.push(d);
    }
    out
}

/// The generated state of a sample on a fork: the body moved and turned, items put into the pack through set_slot.
fn generated(bot: &aipbot::host::Bot, g: &Json, at: At) -> aipbot::host::Bot {
    let mut f = bot.fork();
    f.act.body.entity.pos = v3(g.get("pos"));
    f.act.body.entity.yaw = g.get("yaw").num().unwrap_or(0.0);
    f.act.body.entity.pitch = g.get("pitch").num().unwrap_or(0.0);
    for s in g.get("slots").items() {
        let name = s.at(1).str().unwrap_or("");
        let id = f.kit.reg.item_id(name).expect("item") as i32;
        let p = play_c::SetSlot {
            window_id: 0,
            state_id: 0,
            slot: s.at(0).int().unwrap_or(0) as i16,
            item: types::Slot {
                item_count: s.at(2).int().unwrap_or(1) as i32,
                anon1: Some(types::SlotAnon {
                    item_id: id,
                    ..Default::default()
                }),
            },
        };
        f.feed(
            Incoming::Packet(Packet::PlayC(play_c::Packet::SetSlot(p))),
            at,
        );
    }
    f
}

#[test]
fn corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let root = PathBuf::from(root);
    let fx = fixtures(&root);
    if fx.is_empty() {
        eprintln!("SKIP: no rl-fixtures under {}", root.display());
        return;
    }
    let kit = kit();
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let queue = std::sync::Mutex::new(fx.into_iter().collect::<std::collections::VecDeque<_>>());
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                let Some(fixture) = next else { break };
                let r = one(&root, &fixture, &kit);
                if let Ok(mut v) = results.lock() {
                    v.push(r);
                }
            });
        }
    });
    let mut rs = results.into_inner().unwrap_or_default();
    rs.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut n, mut cands, mut skipped, mut bad) = (0usize, 0usize, 0usize, Vec::new());
    for (name, samples, c, sk, diffs) in &rs {
        eprintln!("{name}: {samples} samples x2, {c} candidates, {sk} skipped (bot predictions pending), {} differences", diffs.len());
        n += samples;
        cands += c;
        skipped += sk;
        bad.extend(diffs.iter().map(|d| format!("{name}: {d}")));
    }
    eprintln!("rl corpus L3: {} files, {n} sampled ticks (each recorded + generated), {cands} candidates, {skipped} skipped, {} differences", rs.len(), bad.len());
    if let Ok(t) = TOTAL.lock() {
        eprintln!(
            "time per observation (same states; rust {} build, 8 threads; js node 20, 4 processes, while writing the fixtures): observation.js rust {:.3} ms js {:.3} ms; SkillSpace.observe rust {:.3} ms js {:.3} ms ({} / {} calls)",
            if cfg!(debug_assertions) { "debug" } else { "release" },
            t.0 / t.4.max(1) as f64,
            t.2 / t.5.max(1) as f64,
            t.1 / t.4.max(1) as f64,
            t.3 / t.5.max(1) as f64,
            t.4,
            t.5
        );
    }
    assert!(
        bad.is_empty(),
        "{} differences, first: {:?}",
        bad.len(),
        &bad[..bad.len().min(6)]
    );
    assert!(n > 0, "no samples");
}

/// One fixture: (name, samples, candidates compared, skipped, differences).
fn one(root: &Path, fixture: &Path, kit: &Arc<Kit>) -> (String, usize, usize, usize, Vec<String>) {
    let name = fixture
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let lines = gz_lines(fixture);
    let src = lines
        .first()
        .map(|h| h.get("source").str().unwrap_or("").to_string())
        .unwrap_or_default();
    let mut samples: std::collections::VecDeque<&Json> = lines
        .iter()
        .filter(|l| l.get("e").str() == Some("sample"))
        .collect();
    let path = root.join(&src);
    let mut fl = Follow::new(kit, &path.display().to_string(), 0);
    let mut rd = match corpus::Reader::open(&path) {
        Ok(r) => r,
        Err(e) => return (name, 0, 0, 0, vec![format!("open {src}: {e}")]),
    };
    let voc = space::vocab(&kit.reg, None);
    let mut sp = SkillSpace::new(voc.clone());
    let mut sp_gen = SkillSpace::new(voc);
    let (mut done, mut cands, mut skipped, mut diffs) = (0, 0, 0, Vec::new());
    // damage_log.js and progress.js on the same stream (no statistics: the recorded bots never asked)
    let mut dmg = DamageLog::new(&fl.bot);
    let mut tracker = ProgressTracker::new(adv_table().expect("advancements"));
    let mut dmg_rows = 0usize;
    while let Some(ev) = rd.next() {
        let ev = match ev {
            Ok(e) => e,
            Err(e) => {
                diffs.push(e);
                break;
            }
        };
        if let Event::Hello(h) = &ev {
            match fl.hello(h, &path, kit) {
                Ok(true) => continue,
                _ => return (name, 0, 0, 0, vec!["not a FORMAT 3+ file".into()]),
            }
        }
        fl.event(rd.line_no, &ev);
        if let Event::In(p) = &ev {
            if p.state == "play" {
                if let Ok(pk) = play_c::Packet::decode(p.id, &p.body) {
                    match &pk {
                        play_c::Packet::DamageEvent(d) => dmg.on_damage(&fl.bot, d),
                        play_c::Packet::DeathCombatEvent(d) => dmg.on_death_combat(d),
                        play_c::Packet::Login(_) => dmg.on_login(),
                        _ => {}
                    }
                    tracker.on(&fl.bot, &Ev::Packet(Box::new(pk)), 0.0);
                }
            }
        }
        for e in fl.bot.session.state.take_events() {
            if e == aipbot::client::state::Event::Health {
                dmg.on_health(&fl.bot);
            }
            tracker.on(&fl.bot, &Ev::State(e), 0.0);
        }
        let Event::Tick(t) = &ev else { continue };
        dmg.on_tick();
        let Some(s) = samples.front() else { break };
        if s.get("k").int() != Some(t.k as i64) {
            continue;
        }
        let s = samples.pop_front().expect("front");
        let rows = Json::Arr(dmg.take().iter().map(|r| r.to_json()).collect());
        dmg_rows += rows.items().len();
        if let Some(d) = diff(&rows, s.get("dmg"), &format!("k{}.dmg", t.k)) {
            diffs.push(d);
        }
        let prog = Json::Arr(
            std::mem::take(&mut tracker.pending)
                .iter()
                .map(PEvent::to_json)
                .collect(),
        );
        if let Some(d) = diff(&prog, s.get("prog"), &format!("k{}.prog", t.k)) {
            diffs.push(d);
        }
        if !fl.bot.act.overlay.is_empty() {
            skipped += 1;
            continue;
        }
        let at = fl.bot.act.at;
        let rec = s.get("rec");
        let mut d = check(&fl.bot, &mut sp, rec, &format!("k{}", t.k));
        cands += rec.get("cands").items().len();
        // negative control: the recorded state with the body 1 cm east must not compare equal (not timed)
        {
            let mut nc = fl.bot.fork();
            nc.act.body.entity.pos[0] += 0.01;
            let mut sp_nc = SkillSpace::new(sp.voc.clone());
            let saved = BENCH.with(|b| *b.borrow());
            if !check(&nc, &mut sp_nc, rec, "nc").is_empty() {
                CONTROL.with(|c| c.borrow_mut().0 += 1);
            }
            CONTROL.with(|c| c.borrow_mut().1 += 1);
            BENCH.with(|b| *b.borrow_mut() = saved);
        }
        let g = s.get("gen");
        let f = generated(&fl.bot, g, at);
        d.extend(check(&f, &mut sp_gen, g, &format!("k{}.gen", t.k)));
        // run_skill_env.js countLogs / groundCell at the recorded cell, describe() of the generated state's candidates
        let site = s.get("site");
        let p = fl.bot.act.body.entity.pos;
        let fc = [
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        ];
        let rules = Rules::default();
        let (logs, cell) = {
            let mut w = Wv::of(&fl.bot, &rules);
            (
                count_logs(&mut w, fc[0], fc[1], fc[2], 16),
                ground_cell(&mut w, fc[0], fc[1], fc[2], 8),
            )
        };
        let labels: Vec<String> = sp_gen
            .cands
            .iter()
            .map(|c| space::describe(&f, c))
            .collect();
        let mine = js::obj(vec![
            ("logs", js::int(logs)),
            ("cell", cell.map_or(Json::Null, |c| js::ints(&c))),
            ("labels", js::strs(&labels)),
        ]);
        if let Some(x) = diff(&mine, site, &format!("k{}.site", t.k)) {
            d.push(x);
        }
        cands += g.get("cands").items().len();
        diffs.extend(d);
        done += 1;
    }
    if !samples.is_empty() {
        diffs.push(format!("{} samples not reached", samples.len()));
    }
    if dmg_rows > 0 {
        eprintln!("{name}: {dmg_rows} damage rows compared");
    }
    let (caught, runs) = CONTROL.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if caught != runs {
        diffs.push(format!("negative control caught {caught} of {runs}"));
    }
    let (ro, rs, rn) = BENCH.with(|b| std::mem::take(&mut *b.borrow_mut()));
    let jb = lines
        .last()
        .map(|l| l.get("bench").clone())
        .unwrap_or_default();
    if let Ok(mut t) = TOTAL.lock() {
        t.0 += ro;
        t.1 += rs;
        t.2 += jb.get("obs").num().unwrap_or(0.0);
        t.3 += jb.get("sk").num().unwrap_or(0.0);
        t.4 += rn;
        t.5 += jb.get("n").num().unwrap_or(0.0) as u64;
    }
    (name, done, cands, skipped, diffs)
}
