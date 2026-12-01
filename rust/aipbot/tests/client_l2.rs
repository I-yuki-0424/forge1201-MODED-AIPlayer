//! L2 client-state parity on the recorded corpus (docs/proposed/BOT-RUST-v1.md section 4, docs/proposed/bot-rust/client.md section 5):
//! every FORMAT 2 file's `in` events are replayed in order through a `client::Session` (rec::replay), and at every `tick` the State's
//! fields that the recorder wrote (`st.health`, `st.food`, `st.saturation`, `st.effects`) must equal the recorded ones exactly.
//! A second test compares everything else the State keeps (entities, players, game, time, ...) with the dumps of a real mineflayer
//! fed the same packets (scripts/bot/client_fixtures.js -> AIPBOT_CORPUS/client-fixtures/). Both skip when the corpus is absent.

use aipbot::client::{Session, Shared};
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::rec::corpus::{Event, Reader, Tick};
use aipbot::rec::replay::{self, Driver};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// FORMAT 2 bot files of every run under the corpus root (control runs hold no bot files).
fn format2_files(root: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let Ok(runs) = std::fs::read_dir(root) else {
        return v;
    };
    for r in runs.flatten() {
        let Ok((bots, _)) = aipbot::rec::corpus::run_files(&r.path()) else {
            continue;
        };
        for b in bots {
            let fmt = Reader::open(&b).ok().and_then(|mut rd| match rd.next() {
                Some(Ok(Event::Hello(h))) => Some(h.format),
                _ => None,
            });
            if fmt == Some(2) {
                v.push(b);
            }
        }
    }
    v.sort();
    v
}

fn corpus_root() -> Option<PathBuf> {
    let r = std::env::var_os("AIPBOT_CORPUS").map(PathBuf::from)?;
    r.is_dir().then_some(r)
}

/// Runs `f` over the files on all CPUs; results in file order.
fn par<T: Send>(files: &[PathBuf], f: impl Fn(&Path) -> T + Sync) -> Vec<T> {
    let n = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(16);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: std::sync::Mutex<Vec<(usize, T)>> = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..n {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(p) = files.get(i) else { break };
                let r = f(p);
                out.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

pub fn session_for(vanilla: &Arc<Registry>, file: &Path) -> Session {
    let shared = Arc::new(Shared::with_vanilla(vanilla.clone()));
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('.').next())
        .unwrap_or("bot")
        .to_string();
    Session::offline(shared, 1, "corpus", &name, 1.0)
}

#[derive(Default)]
struct St {
    ticks: u64,
    fields: u64,
    bad: u64,
    first: Option<String>,
    last_in: String,
    /// negative control: at this tick the food level is changed by one before the comparison
    perturb: Option<u64>,
    /// the largest State heap and entity count seen (sampled every 100 ticks)
    peak: (usize, usize),
}

impl St {
    fn cmp(&mut self, k: u64, field: &str, want: String, got: String) {
        self.fields += 1;
        if want != got {
            self.bad += 1;
            if self.first.is_none() {
                self.first = Some(format!(
                    "tick {k}: {field}: recorded {want}, rust {got} (last packet in: {})",
                    self.last_in
                ));
            }
        }
    }
}

impl Driver for St {
    fn event(&mut self, _s: &mut Session, _line: u64, e: &Event) {
        if let Event::In(p) = e {
            self.last_in.clear();
            self.last_in.push_str(&p.name);
        }
    }
    fn tick(&mut self, s: &mut Session, t: &Tick) {
        self.ticks += 1;
        if self.perturb == Some(self.ticks) {
            s.state.food = Some(s.state.food.unwrap_or(0) + 1);
        }
        let st = &s.state;
        let f = |x: Option<f64>| format!("{x:?}");
        self.cmp(t.k, "health", f(t.st.health), f(st.health.map(f64::from)));
        self.cmp(t.k, "food", f(t.st.food), f(st.food.map(f64::from)));
        self.cmp(
            t.k,
            "saturation",
            f(t.st.saturation),
            f(st.food_saturation.map(f64::from)),
        );
        let eff: Vec<(i64, i64, i64)> = st
            .me()
            .map(|e| {
                e.effects()
                    .iter()
                    .map(|x| (x.id as i64, x.amplifier as i64, x.duration as i64))
                    .collect()
            })
            .unwrap_or_default();
        self.cmp(
            t.k,
            "effects",
            format!("{:?}", t.st.effects),
            format!("{eff:?}"),
        );
        if self.ticks.is_multiple_of(100) {
            self.peak = self
                .peak
                .max((s.state.heap_bytes(), s.state.entity_count()));
        }
        // the per-tick queues are drained as the host would (they must not grow)
        s.state.take_events();
        s.state.take_duties();
    }
}

#[test]
fn corpus_l2_state_fields() {
    let Some(root) = corpus_root() else {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    };
    let files = format2_files(&root);
    if files.is_empty() {
        eprintln!("SKIP: corpus {} has no FORMAT 2 files", root.display());
        return;
    }
    let vanilla = Arc::new(Registry::vanilla());
    let t0 = std::time::Instant::now();
    let res = par(&files, |p| {
        let mut s = session_for(&vanilla, p);
        let mut d = St::default();
        let rd = match Reader::open(p) {
            Ok(r) => r,
            Err(e) => return (p.to_path_buf(), d, Some(e), 0usize, 0usize),
        };
        let stats = replay::run(rd, &mut s, &mut d);
        let mem = s.state.heap_bytes();
        let ents = s.state.entity_count();
        let c = s.counts;
        // the world packets went through the store (one bot per store here: every one is applied), none refused
        if c.world_errors != 0 || c.world_orphans != 0 || stats.undecodable != 0 {
            d.bad += 1;
            d.first.get_or_insert_with(|| {
                format!(
                    "session: {} world packets refused, {} before a world, {} undecodable",
                    c.world_errors, c.world_orphans, stats.undecodable
                )
            });
        }
        (p.to_path_buf(), d, stats.error, mem, ents)
    });
    let (mut ticks, mut fields, mut bad) = (0, 0, 0);
    for (p, d, err, mem, ents) in &res {
        let run = p
            .parent()
            .and_then(|x| x.file_name())
            .and_then(|x| x.to_str())
            .unwrap_or("");
        let file = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
        eprintln!(
            "L2 {run}/{file}: {} ticks, {} fields, {} mismatches{}{} (end: {ents} entities, state heap {mem} B; peak {} B with {} entities)",
            d.ticks,
            d.fields,
            d.bad,
            d.first.as_ref().map(|f| format!("; first: {f}")).unwrap_or_default(),
            err.as_ref().map(|e| format!("; file error: {e}")).unwrap_or_default(),
            d.peak.0,
            d.peak.1
        );
        ticks += d.ticks;
        fields += d.fields;
        bad += d.bad;
    }
    eprintln!(
        "corpus L2: {} files, {ticks} ticks, {fields} fields compared, {bad} mismatches, {:.1} s",
        res.len(),
        t0.elapsed().as_secs_f64()
    );
    assert_eq!(bad, 0, "client state differs from the recording");
    // negative control: the smallest file with the food level off by one at its 10th tick must fail at that tick
    if let Some(p) = files
        .iter()
        .min_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()))
    {
        let mut s = session_for(&vanilla, p);
        let mut d = St {
            perturb: Some(10),
            ..St::default()
        };
        if let Ok(rd) = Reader::open(p) {
            replay::run(rd, &mut s, &mut d);
        }
        eprintln!(
            "L2 negative control {}: {} mismatches, first: {}",
            p.display(),
            d.bad,
            d.first.as_deref().unwrap_or("-")
        );
        assert!(d.bad > 0, "the negative control was not caught");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The fixture comparison: mineflayer's dumps (scripts/bot/client_fixtures.js) against client::view::mineflayer_view of the replay.

/// The corpus tags as values: {"$f": "-0" | "NaN" | ...} -> the number, {"$i": "n"} -> the string "n".
fn norm(j: &Json) -> Json {
    if let Some(f) = j.float() {
        return Json::Num(f);
    }
    if let Some(i) = j.bigint() {
        return Json::Str(i.to_string());
    }
    match j {
        Json::Obj(m) => Json::Obj(m.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        Json::Arr(a) => Json::Arr(a.iter().map(norm).collect()),
        x => x.clone(),
    }
}

/// The first difference between two normalised values (numbers bit for bit, -0 != 0; an absent field equals null; key order free).
fn exact(a: &Json, b: &Json, path: &str) -> Option<String> {
    match (a, b) {
        (Json::Num(x), Json::Num(y)) => (x.to_bits() != y.to_bits() && !(x.is_nan() && y.is_nan()))
            .then(|| format!("{path}: {x:?} != {y:?}")),
        (Json::Obj(m), Json::Obj(n)) => m
            .iter()
            .chain(n.iter())
            .find_map(|(k, _)| exact(a.get(k), b.get(k), &format!("{path}.{k}"))),
        (Json::Arr(x), Json::Arr(y)) => {
            if x.len() != y.len() {
                let mut m = format!("{path}: length {} != {}: {a} vs {b}", x.len(), y.len());
                m.truncate(600);
                return Some(m);
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (p, q))| exact(p, q, &format!("{path}[{i}]")))
        }
        _ => (a != b).then(|| {
            let mut s = format!("{path}: {a} != {b}");
            s.truncate(400);
            s
        }),
    }
}

/// Entity arrays are compared per entity so that a difference names the entity.
fn exact_dump(want: &Json, got: &Json) -> Option<String> {
    for (k, v) in want.obj() {
        if k == "entities" {
            let (w, g) = (v.items(), got.get("entities").items());
            for (i, e) in w.iter().enumerate() {
                let Some(r) = g.iter().find(|x| x.get("id") == e.get("id")) else {
                    return Some(format!("entity {} (#{i}) missing in rust", e.get("id")));
                };
                if let Some(d) = exact(e, r, &format!("entities[id {}]", e.get("id"))) {
                    return Some(d);
                }
            }
            let ids = |a: &[Json]| a.iter().map(|x| x.get("id").clone()).collect::<Vec<_>>();
            if ids(w) != ids(g) {
                return Some(format!(
                    "entity order/set differs: mineflayer {} entities, rust {}",
                    w.len(),
                    g.len()
                ));
            }
        } else if !matches!(k.as_str(), "e" | "k" | "line") {
            if let Some(d) = exact(v, got.get(k), k) {
                return Some(d);
            }
        }
    }
    None
}

struct Fx {
    every: u64,
    dumps: std::collections::VecDeque<Json>,
    ticks: u64,
    events: Vec<String>,
    counts: std::collections::BTreeMap<String, u64>,
    compared: u64,
    entities: u64,
    bad: u64,
    first: Option<String>,
    /// negative control: one entity of the first dump compared is moved by 1e-9 in x
    perturb: bool,
}

impl Fx {
    fn collect(&mut self, s: &mut Session) {
        for e in s.state.take_events() {
            if let Some((counted, tag)) = aipbot::client::view::event_tag(&e) {
                if counted {
                    *self.counts.entry(tag).or_insert(0) += 1;
                } else {
                    self.events.push(tag);
                }
            }
        }
        s.state.take_duties();
    }
    fn compare(&mut self, s: &mut Session, k: i64) {
        self.collect(s);
        let Some(want) = self.dumps.pop_front() else {
            self.bad += 1;
            self.first
                .get_or_insert_with(|| format!("tick {k}: no fixture dump left"));
            return;
        };
        let want = norm(&want);
        let mut got = aipbot::client::view::mineflayer_view(&s.state, s.registry());
        let mut evs = std::mem::take(&mut self.events);
        for (k, n) in std::mem::take(&mut self.counts) {
            evs.push(format!("{k}x{n}"));
        }
        if let Json::Obj(o) = &mut got {
            o.push((
                "events".into(),
                Json::Arr(evs.into_iter().map(Json::Str).collect()),
            ));
            if self.perturb && self.compared == 0 {
                // the last entity with a position: x moved by one unit in the last place
                if let Some((_, Json::Arr(es))) = o.iter_mut().find(|(k, _)| k == "entities") {
                    if let Some(Json::Obj(e)) = es.iter_mut().rev().find(|e| e.has("position")) {
                        if let Some((_, Json::Arr(p))) = e.iter_mut().find(|(k, _)| k == "position")
                        {
                            if let Some(Json::Num(x)) = p.first_mut() {
                                *x = f64::from_bits(x.to_bits() ^ 1);
                            }
                        }
                    }
                }
            }
        }
        self.compared += 1;
        self.entities += want.get("entities").items().len() as u64;
        let wk = want.get("k").int().unwrap_or(0);
        let d = if wk != k {
            Some(format!("fixture dump is for tick {wk}"))
        } else {
            exact_dump(&want, &norm(&got))
        };
        if let Some(d) = d {
            self.bad += 1;
            self.first
                .get_or_insert_with(|| format!("tick {k} (line {}): {d}", want.get("line")));
        }
    }
}

impl Driver for Fx {
    fn event(&mut self, s: &mut Session, _line: u64, e: &Event) {
        if let Event::Hello(h) = e {
            s.state.time_scale = h.raw.get("speed").num().unwrap_or(1.0);
        }
    }
    fn tick(&mut self, s: &mut Session, t: &Tick) {
        self.ticks += 1;
        self.collect(s);
        if self.ticks.is_multiple_of(self.every) {
            self.compare(s, t.k as i64);
        }
    }
}

type FxResult = (PathBuf, Result<(Fx, Option<String>), String>);

fn run_fixture(root: &Path, vanilla: &Arc<Registry>, f: &Path, perturb: bool) -> FxResult {
    let mut head = None;
    let mut dumps = std::collections::VecDeque::new();
    let mut summary = Json::Null;
    let rd = match Reader::open(f) {
        Ok(r) => r,
        Err(e) => return (f.to_path_buf(), Err(e)),
    };
    for ev in rd {
        match ev {
            Ok(Event::Other { kind, obj }) if kind == "fixture" => head = Some(obj),
            Ok(Event::Other { kind, obj }) if kind == "dump" => dumps.push_back(obj),
            Ok(Event::Other { kind, obj }) if kind == "summary" => summary = obj,
            Ok(_) => {}
            Err(e) => return (f.to_path_buf(), Err(e)),
        }
    }
    let Some(head) = head else {
        return (f.to_path_buf(), Err("no fixture header".into()));
    };
    let src = root.join(head.get("source").str().unwrap_or(""));
    let mut s = session_for(vanilla, &src);
    let mut d = Fx {
        every: head.get("every").int().unwrap_or(250).max(1) as u64,
        dumps,
        ticks: 0,
        events: Vec::new(),
        counts: Default::default(),
        compared: 0,
        entities: 0,
        bad: 0,
        first: None,
        perturb,
    };
    let rd = match Reader::open(&src) {
        Ok(r) => r,
        Err(e) => return (f.to_path_buf(), Err(e)),
    };
    let st = replay::run(rd, &mut s, &mut d);
    d.compare(&mut s, -1);
    if !d.dumps.is_empty() {
        d.bad += 1;
        let n = d.dumps.len();
        d.first
            .get_or_insert_with(|| format!("{n} fixture dumps left over"));
    }
    let errs = summary.get("errors").int().unwrap_or(0);
    if errs != 0 {
        eprintln!(
            "  note {}: mineflayer threw {errs}x: {}",
            f.display(),
            summary.get("firstError")
        );
    }
    (f.to_path_buf(), Ok((d, st.error)))
}

#[test]
fn corpus_l2_mineflayer_fixtures() {
    let Some(root) = corpus_root() else {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    };
    let dir = root.join("client-fixtures");
    let mut fx: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.to_str().is_some_and(|s| s.ends_with(".l2.jsonl.gz")))
                .collect()
        })
        .unwrap_or_default();
    fx.sort();
    if fx.is_empty() {
        eprintln!(
            "SKIP: no client fixtures in {} (scripts/bot/client_fixtures.js)",
            dir.display()
        );
        return;
    }
    let vanilla = Arc::new(Registry::vanilla());
    let t0 = std::time::Instant::now();
    let res = par(&fx, |f| run_fixture(&root, &vanilla, f, false));
    let (mut dumps, mut ents, mut bad) = (0u64, 0u64, 0u64);
    for (f, r) in &res {
        let name = f.file_name().and_then(|x| x.to_str()).unwrap_or("");
        match r {
            Ok((d, err)) => {
                eprintln!(
                    "L2 fixtures {name}: {} dumps ({} ticks, every {}), {} entity records, {} differ{}{}",
                    d.compared,
                    d.ticks,
                    d.every,
                    d.entities,
                    d.bad,
                    d.first
                        .as_ref()
                        .map(|x| format!("; first: {x}"))
                        .unwrap_or_default(),
                    err.as_ref()
                        .map(|e| format!("; corpus file error: {e}"))
                        .unwrap_or_default()
                );
                dumps += d.compared;
                ents += d.entities;
                bad += d.bad;
            }
            Err(e) => {
                eprintln!("L2 fixtures {name}: ERROR {e}");
                bad += 1;
            }
        }
    }
    eprintln!(
        "corpus L2 fixtures: {} files, {dumps} dumps, {ents} entity records compared, {bad} differing, {:.1} s",
        res.len(),
        t0.elapsed().as_secs_f64()
    );
    assert_eq!(bad, 0, "client state differs from mineflayer's");
    // negative control: the smallest fixture with one entity coordinate off in its last bit must fail
    if let Some(f) = fx
        .iter()
        .min_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()))
    {
        let (_, r) = run_fixture(&root, &vanilla, f, true);
        let (n, first) = match &r {
            Ok((d, _)) => (d.bad, d.first.clone().unwrap_or_default()),
            Err(e) => (0, e.clone()),
        };
        eprintln!(
            "L2 fixtures negative control {}: {n} differing, first: {first}",
            f.display()
        );
        assert!(n > 0, "the negative control was not caught");
    }
}
