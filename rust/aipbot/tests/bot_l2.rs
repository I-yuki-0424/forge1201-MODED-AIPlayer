//! L2 of the assembled bot (`host::Bot`, docs/proposed/bot-rust/bot.md section 3) on the real-server corpus (FORMAT 3 and later): every
//! connection file drives ONE `Bot` (not its parts) through `rec::follow` with the recorded inbound stream and the recorded inputs; every
//! packet it writes (by group and in total order), its body, client state and inventory at every tick, the crosshair, dig times and held
//! items it reads, and the alive mirror must equal the recording. The two known JS fall-throughs of act.md (`follow::KNOWN`) are the only
//! excused spans (movement group only). Negative controls (`Follow::perturb`) must be caught.
//!
//! Reads AIPBOT_CORPUS; skips when absent. AIPBOT_L2_RUNS=a,b limits the runs (substrings), AIPBOT_L2_REPORT=path writes the report there too.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::rec::corpus;
use aipbot::rec::follow::{replay, verdict, Report};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn files(root: &Path, var: &str) -> Vec<PathBuf> {
    let filter: Vec<String> = std::env::var(var)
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
fn bot_replays_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root), "AIPBOT_L2_RUNS");
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let queue = std::sync::Mutex::new(fs.into_iter().collect::<VecDeque<_>>());
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                let Some(file) = next else { break };
                let r = replay(&file, &kit, 0).unwrap_or_else(|e| Report {
                    file: file.display().to_string(),
                    skipped: Some(format!("error: {e}")),
                    ..Report::default()
                });
                if let Ok(mut v) = results.lock() {
                    v.push(r);
                }
            });
        }
    });
    let mut rs = results.into_inner().unwrap_or_default();
    rs.sort_by(|a, b| a.file.cmp(&b.file));
    let mut text = String::new();
    let (mut failing, mut n3, mut ticks, mut pk, mut order_bad) = (0, 0, 0, 0, 0);
    for r in &rs {
        if !(3..=aipbot::rec::corpus::FORMAT).contains(&r.format) {
            continue;
        }
        n3 += 1;
        let groups: Vec<String> = r
            .by_group
            .iter()
            .map(|(g, n)| match r.bad_by_group.get(g) {
                Some(b) => format!("{g} {n} (+{b} unequal)"),
                None => format!("{g} {n}"),
            })
            .collect();
        let _ = writeln!(
            text,
            "{} F{}: ticks {} body-mismatch {}{} client-mismatch {} | packets equal {} ({}) | total order {} | net duties {} (bad {}) | frames {} calls {} equips {} clicks {} crafts {} (read boundaries {}) | crosshair-bad {} dig-time-bad {} held-bad {} alive-drift {} after-quit {}{}",
            r.file, r.format, r.ticks, r.body_bad, r.body_span.map(|s| format!(" (ticks {}..{})", s.0, s.1)).unwrap_or_default(), r.client_bad,
            r.packets, groups.join(", "), if r.total_order_bad.is_none() { "equal" } else { "DIFFERENT" }, r.net_duties, r.net_bad, r.frames, r.calls, r.equips,
            r.clicks, r.crafts, r.read_boundaries, r.crosshair_bad, r.dig_time_bad, r.held_bad, r.alive_drift, r.after_quit,
            r.skipped.as_ref().map(|s| format!(" | SKIPPED {s}")).unwrap_or_default()
        );
        let mut first = r.first.clone();
        first.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, m) in first.iter().take(6) {
            let _ = writeln!(text, "    first {m}");
        }
        if let Some(o) = &r.total_order_bad {
            let _ = writeln!(text, "    first total-order difference {o}");
        }
        ticks += r.ticks;
        pk += r.packets;
        let (mismatch, excused) = verdict(r);
        if mismatch && !excused {
            failing += 1;
        }
        if r.total_order_bad.is_some() && !excused {
            order_bad += 1;
        }
    }
    let _ = writeln!(
        text,
        "L2 bot: {n3} files of FORMAT 3+, {ticks} ticks, {pk} packets equal, {failing} files failing, {order_bad} files with a total-order difference"
    );
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L2_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    assert_eq!(failing, 0, "L2 bot: mismatches (report above)");
    assert_eq!(order_bad, 0, "L2 bot: total order differs (report above)");
    // negative controls on the FORMAT 3+ file (under 20 000 ticks) with the most clicks (Follow::perturb); each must be caught
    if let Some(r) = rs
        .iter()
        .filter(|r| {
            (3..=aipbot::rec::corpus::FORMAT).contains(&r.format)
                && r.ticks < 20_000
                && r.frames > 20
        })
        .max_by_key(|r| r.clicks)
    {
        for k in [1u8, 3, 4, 5] {
            let x = replay(Path::new(&r.file), &kit, k).expect("control replay");
            let (mismatch, _) = verdict(&x);
            eprintln!("negative control {k} on {}: caught {mismatch}", r.file);
            assert!(mismatch, "negative control {k} not caught");
        }
    }
}
