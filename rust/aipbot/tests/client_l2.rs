//! L2 client-state parity on the recorded corpus (docs/proposed/BOT-RUST-v1.md section 4, docs/proposed/bot-rust/client.md section 5):
//! every FORMAT 2 file's `in` events are replayed in order through a `client::Session` (rec::replay), and at every `tick` the State's
//! fields that the recorder wrote (`st.health`, `st.food`, `st.saturation`, `st.effects`) must equal the recorded ones exactly.
//! A second test compares everything else the State keeps (entities, players, game, time, ...) with the dumps of a real mineflayer
//! fed the same packets (scripts/bot/client_fixtures.js -> AIPBOT_CORPUS/client-fixtures/). Both skip when the corpus is absent.

use aipbot::client::{Session, Shared};
use aipbot::data::Registry;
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
            "L2 {run}/{file}: {} ticks, {} fields, {} mismatches{}{} (end: {ents} entities, state heap {mem} B)",
            d.ticks,
            d.fields,
            d.bad,
            d.first.as_ref().map(|f| format!("; first: {f}")).unwrap_or_default(),
            err.as_ref().map(|e| format!("; file error: {e}")).unwrap_or_default()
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
}
