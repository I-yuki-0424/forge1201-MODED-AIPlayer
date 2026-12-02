//! The station builder's unit-level L4 on the corpus (FORMAT 8 `work` commands `builder_unit`, docs/proposed/bot-rust/corpus.md section 2.7):
//! every recorded unit runs as the Rust unit runner on the fork of the recorded bot at its line (rec::follow), with the job's recorded state
//! at the unit's start, the walks applied as recorded and the other bots' places as recorded; its children, its packets and its result are
//! compared. Reads AIPBOT_CORPUS (skips when absent; FORMAT 8 runs only); AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_UNITS=n caps the
//! units per file.

use aipbot::bot::Kit;
use aipbot::data::Registry;
use aipbot::rec::follow::{l4, Actor};
use aipbot::skills::options::NoSite;
use aipbot::skills::Rules;
use aipbot::work::builder::l4_unit::{is_unit, plan_of, prescan, UnitActor};
use std::collections::VecDeque;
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
        if let Ok((bots, _)) = aipbot::rec::corpus::run_files(&run) {
            out.extend(bots);
        }
    }
    out
}

#[test]
fn builder_units_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let cap: usize = std::env::var("AIPBOT_L4_UNITS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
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
                    if p.format < 8 || p.units.is_empty() {
                        return Ok(None);
                    }
                    let base = Rules::work(Arc::new(NoSite));
                    let seen = std::sync::Mutex::new(0usize);
                    let r = l4(&file, &kit, &|c| {
                        if !is_unit(c) {
                            return None;
                        }
                        let mut n = seen.lock().ok()?;
                        if *n >= cap {
                            return None;
                        }
                        *n += 1;
                        let k = p.units.get(&c.id).cloned().unwrap_or_default();
                        let plan = c
                            .args
                            .get("plan")
                            .int()
                            .and_then(|id| p.plans.get(&id))
                            .and_then(plan_of);
                        Some(Box::new(UnitActor::new(base.clone(), k, plan)) as Box<dyn Actor>)
                    })?;
                    Ok(Some(r))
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
    let (mut total, mut exact, mut result_eq) = (0u64, 0u64, 0u64);
    let mut all: Vec<String> = Vec::new();
    for (f, r) in &rs {
        let r = match r {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                let _ = writeln!(text, "{}: ERROR {e}", f.display());
                continue;
            }
        };
        let (mut n, mut x) = (0, 0);
        for c in &r.commands {
            total += 1;
            n += 1;
            if c.result.is_none() {
                result_eq += 1;
            }
            if c.divergence.is_none() && c.result.is_none() {
                exact += 1;
                x += 1;
                continue;
            }
            if all.len() < 200 {
                all.push(format!(
                    "{} cmd {} ({} ticks, {} packets equal): {} | {}",
                    f.display(),
                    c.id,
                    c.ticks,
                    c.packets,
                    c.result
                        .as_deref()
                        .unwrap_or("result equal")
                        .chars()
                        .take(900)
                        .collect::<String>(),
                    c.divergence
                        .as_deref()
                        .unwrap_or("packets equal")
                        .chars()
                        .take(900)
                        .collect::<String>()
                ));
            }
        }
        let _ = writeln!(text, "{}: units {x}/{n} exact", f.display());
    }
    let _ = writeln!(text, "\nevery difference (at most 200):");
    for a in &all {
        let _ = writeln!(text, "  {a}");
    }
    let _ = writeln!(
        text,
        "L4 builder units: {exact} of {total} exact (result equal {result_eq})"
    );
    eprintln!("{text}");
}
