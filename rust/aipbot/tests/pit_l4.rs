//! L4 of the pit's units (docs/proposed/bot-rust/pit-jobs.md section 5): every recorded `pit_unit` (corpus FORMAT 8) in every file runs as
//! the Rust unit (`work::jobs::pit_l4::UnitActor`) on a fork of the recorded bot: its packets are compared with the recorded ones in total
//! order until the unit's result, its children (action-layer commands, work moves, walks) with the recorded ones in order, and its result
//! with the recorded one. The pit's expert reads models/experts/pit.json: run it with the repository mounted (scripts/bot/pit_l4.sh).
//!
//! Reads AIPBOT_CORPUS (skips when absent). AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_REPORT=path writes the report,
//! AIPBOT_L4_STRICT=1 fails the test on any divergence.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::rec::corpus;
use aipbot::rec::follow::{l4, Actor};
use aipbot::skills::options::{NoSite, Rules};
use aipbot::work::jobs::pit_l4::{is_pit_unit, prescan, UnitActor, TIMING_ONLY};
use std::collections::{BTreeMap, VecDeque};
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
fn pit_units_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root));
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
                let r = prescan(&file).and_then(|p| {
                    if !(8..=corpus::FORMAT).contains(&p.format) || p.units.is_empty() {
                        return Ok(None);
                    }
                    // (the service's planNodes for a pit worker: env.configure's 6000)
                    let mut base = Rules::work(Arc::new(NoSite));
                    base.opts.plan_nodes = 6000.0;
                    let r = l4(&file, &kit, &|c| {
                        if !is_pit_unit(c) {
                            return None;
                        }
                        let k = p.units.get(&c.id).cloned().unwrap_or_default();
                        Some(Box::new(UnitActor::new(base.clone(), k)) as Box<dyn Actor>)
                    })?;
                    Ok(Some((r, p)))
                });
                if let Ok(mut v) = results.lock() {
                    v.push((file, r));
                }
            });
        }
    });
    let mut rs = results.into_inner().unwrap_or_default();
    rs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut text = String::new();
    // per method (rows / sweep / expert) and per check: (units, exact, packets equal, result equal, children equal, exact but for the clock)
    let mut by: BTreeMap<String, [u64; 6]> = BTreeMap::new();
    let (mut total, mut exact, mut timing) = (0u64, 0u64, 0u64);
    let mut all: Vec<String> = Vec::new();
    for (f, r) in &rs {
        let (r, p) = match r {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                let _ = writeln!(text, "{}: ERROR {e}", f.display());
                continue;
            }
        };
        let (mut k, mut x) = (0u64, 0u64);
        for c in &r.commands {
            let method = p
                .units
                .get(&c.id)
                .and_then(|u| u.plan.as_ref())
                .map_or("?".to_string(), |s| s.method.clone());
            total += 1;
            k += 1;
            let e = by.entry(method).or_default();
            e[0] += 1;
            if c.divergence.is_none() {
                e[2] += 1;
            }
            let res = c.result.as_deref().unwrap_or("");
            if c.result.is_none() || res.starts_with("result equal") {
                e[3] += 1;
            }
            if c.divergence.is_none() && res.starts_with(TIMING_ONLY) {
                timing += 1;
                e[5] += 1;
            }
            if c.result.is_none() || !res.contains("misses [\"") {
                e[4] += 1;
            }
            if c.divergence.is_none() && c.result.is_none() {
                exact += 1;
                x += 1;
                e[1] += 1;
                continue;
            }
            if all.len() < 300 {
                all.push(format!(
                    "{} cmd {} {} ({} ticks, {} packets equal): {} | {}",
                    f.display(),
                    c.id,
                    c.name,
                    c.ticks,
                    c.packets,
                    c.result
                        .as_deref()
                        .unwrap_or("result equal")
                        .chars()
                        .take(1500)
                        .collect::<String>(),
                    c.divergence
                        .as_deref()
                        .unwrap_or("packets equal")
                        .chars()
                        .take(1500)
                        .collect::<String>()
                ));
            }
        }
        let _ = writeln!(text, "{}: pit_unit {x}/{k}", f.display());
    }
    let _ = writeln!(
        text,
        "\nby method: units, exact, exact but for wall-clock measurements, packets equal to the result, result equal, children equal"
    );
    for (m, v) in &by {
        let _ = writeln!(
            text,
            "  {m}: {} units, {} exact, {} timing only, {} packets, {} results, {} children",
            v[0], v[1], v[5], v[2], v[3], v[4]
        );
    }
    let _ = writeln!(text, "\nevery divergence (at most 300):");
    for a in &all {
        let _ = writeln!(text, "  {a}");
    }
    let _ = writeln!(
        text,
        "L4 pit units: {exact} of {total} exact, {timing} more equal but for wall-clock measurements"
    );
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    if std::env::var("AIPBOT_L4_STRICT").is_ok_and(|v| v == "1") {
        assert_eq!(exact, total, "L4 pit units: divergences (report above)");
    }
}
