//! L4 of the reflex watcher (docs/proposed/bot-rust/work-bot.md section 8): every FORMAT 5+ connection file of the corpus replayed with
//! the reflexes' inputs produced by the Rust watcher (`work::bot::l4_reflex`): fire ticks, kinds, the moment each reflex lets go, its
//! packets and the bot's state in its window (FORMAT 7: its timers and onEvent records too); false fires.
//!
//! Reads AIPBOT_CORPUS (skips when absent). AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_REPORT=path writes the report,
//! AIPBOT_L4_STRICT=1 fails the test on any reflex that is not exact (untimed FORMAT 5/6 windows aside) or a false fire.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::rec::corpus;
use aipbot::work::bot::l4_reflex::{replay, ReflexReport};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

#[test]
fn reflexes_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root));
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 4);
    let queue = Arc::new(std::sync::Mutex::new(fs));
    let results: Arc<std::sync::Mutex<Vec<Result<ReflexReport, String>>>> = Arc::default();
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (queue, results, kit) = (queue.clone(), results.clone(), kit.clone());
            s.spawn(move || loop {
                let next = queue.lock().ok().and_then(|mut q| q.pop());
                let Some(p) = next else { break };
                let r = replay(&p, &kit);
                if let Ok(mut v) = results.lock() {
                    v.push(r);
                }
            });
        }
    });
    let mut reps: Vec<ReflexReport> = Vec::new();
    let mut rep = String::new();
    for r in results
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
    {
        match r {
            Ok(x) => reps.push(x),
            Err(e) => {
                let _ = writeln!(rep, "ERROR {e}");
            }
        }
    }
    reps.sort_by(|a, b| a.file.cmp(&b.file));
    // per kind: (exact, runs, untimed); false fires
    let mut by: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let (mut false_fires, mut not_exact, mut events, mut events_bad) = (0u64, 0u64, 0u64, 0u64);
    for r in &reps {
        if let Some(s) = &r.skipped {
            let _ = writeln!(rep, "{}: skipped ({s})", r.file);
            continue;
        }
        events += r.events;
        events_bad += r.events_bad;
        let _ = writeln!(
            rep,
            "{} (FORMAT {}): {} reflex windows; follow: {} ticks, {} packets equal, bad groups {:?}, body {}, client {}",
            r.file,
            r.format,
            r.runs.len(),
            r.follow.ticks,
            r.follow.packets,
            r.follow.bad_by_group,
            r.follow.body_bad,
            r.follow.client_bad
        );
        for d in &r.event_diffs {
            let _ = writeln!(rep, "  onEvent differs: {d}");
        }
        for c in &r.runs {
            let kind = c
                .rec_kind
                .clone()
                .or_else(|| c.rust_kind.clone())
                .unwrap_or_else(|| "?".into());
            let e = by.entry(kind.clone()).or_default();
            if c.rec_kind.is_none()
                && c.rust_kind.is_some()
                && c.why
                    .as_deref()
                    .is_some_and(|w| w.starts_with("false fire"))
            {
                false_fires += 1;
            } else {
                e.1 += 1;
                if c.exact {
                    e.0 += 1;
                } else if c.untimed && c.why.is_none() {
                    e.2 += 1;
                } else {
                    not_exact += 1;
                }
            }
            if !c.exact {
                let _ = writeln!(
                    rep,
                    "  k={} rec={:?} rust={:?} inputs={} untimed={} {}",
                    c.k,
                    c.rec_kind,
                    c.rust_kind,
                    c.rec_inputs,
                    c.untimed,
                    c.why.as_deref().unwrap_or("")
                );
            }
        }
    }
    let _ = writeln!(rep, "\nper kind (exact / windows, untimed FORMAT<7 windows with no difference before their first sleep):");
    for (k, (e, n, u)) in &by {
        let _ = writeln!(rep, "  {k}: {e} / {n} (untimed {u})");
    }
    let _ = writeln!(
        rep,
        "false fires: {false_fires}; not exact: {not_exact}; onEvent records {events} ({events_bad} differ)"
    );
    eprintln!("{rep}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &rep);
    }
    if std::env::var("AIPBOT_L4_STRICT").as_deref() == Ok("1") {
        assert_eq!(
            false_fires + not_exact + events_bad,
            0,
            "reflex L4 not exact"
        );
    }
}
