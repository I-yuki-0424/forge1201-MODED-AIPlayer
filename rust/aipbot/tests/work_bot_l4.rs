//! L4 of the work bot's moves (docs/proposed/bot-rust/work-bot.md): every recorded `run` of a work move (pillar, bridge, descend, takeMany,
//! depositMany, takeUsable ...) in every FORMAT 5+ file runs as the Rust move (`work::bot::l4::MoveActor`) on a fork of the recorded bot: its
//! packets are compared with the recorded ones in total order until the move's result, and its result (ok, reason, ticks; then detail,
//! phases, trace) with the recorded one.
//!
//! Reads AIPBOT_CORPUS (skips when absent). AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_CMDS=pillar,bridge the JS function names,
//! AIPBOT_L4_REPORT=path writes the report, AIPBOT_L4_STRICT=1 fails the test on any divergence.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::rec::corpus;
use aipbot::rec::follow::{l4, Actor};
use aipbot::skills::options::{NoSite, Rules};
use aipbot::work::bot::l4::{is_move, prescan, MoveActor};
use aipbot::work::bot::l4_work::{self, is_work, WorkActor};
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

/// The work layer's planNodes on the recorded bots (as skills_l4.rs).
fn plan_nodes(file: &str) -> f64 {
    if ["mine_b", "build_t", "ironfarm", "container_b"]
        .iter()
        .any(|r| file.contains(r))
    {
        6000.0
    } else {
        20000.0
    }
}

#[test]
fn work_moves_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let only: Vec<String> = std::env::var("AIPBOT_L4_CMDS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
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
                    let pw = l4_work::prescan(&file)?;
                    if !(5..=aipbot::rec::corpus::FORMAT).contains(&p.format)
                        || (p.moves.is_empty() && pw.cmds.is_empty())
                    {
                        return Ok(None);
                    }
                    let mut base = Rules::work(Arc::new(NoSite));
                    base.opts.plan_nodes = plan_nodes(&file.display().to_string());
                    let only = only.clone();
                    let r = l4(&file, &kit, &|c| {
                        if !only.is_empty() && !only.contains(&c.name) {
                            return None;
                        }
                        if is_work(c) {
                            let k = pw.cmds.get(&c.id).cloned().unwrap_or_default();
                            return Some(
                                Box::new(WorkActor::new(base.clone(), k)) as Box<dyn Actor>
                            );
                        }
                        if !is_move(c) {
                            return None;
                        }
                        let k = p.moves.get(&c.id).cloned().unwrap_or_default();
                        Some(Box::new(MoveActor::new(base.clone(), k)) as Box<dyn Actor>)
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
    let mut by_name: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let (mut total, mut exact) = (0u64, 0u64);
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
        let mut line: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for c in &r.commands {
            total += 1;
            let e = by_name.entry(c.name.clone()).or_default();
            e.0 += 1;
            e.2 += c.packets;
            let l = line.entry(c.name.as_str()).or_default();
            l.0 += 1;
            if c.divergence.is_none() && c.result.is_none() {
                exact += 1;
                e.1 += 1;
                l.1 += 1;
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
                        .take(700)
                        .collect::<String>(),
                    c.divergence
                        .as_deref()
                        .unwrap_or("packets equal")
                        .chars()
                        .take(1200)
                        .collect::<String>()
                ));
            }
        }
        let _ = writeln!(
            text,
            "{}: {}",
            f.display(),
            line.iter()
                .map(|(n, (k, x))| format!("{n} {x}/{k}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = writeln!(
        text,
        "\nby move (exact / run, packets equal before the first divergence):"
    );
    for (n, (k, x, p)) in &by_name {
        let _ = writeln!(text, "  {n}: {x}/{k} exact, {p} packets");
    }
    let _ = writeln!(text, "\nevery divergence (at most 300):");
    for a in &all {
        let _ = writeln!(text, "  {a}");
    }
    let _ = writeln!(
        text,
        "L4 work moves and work commands: {exact} of {total} exact"
    );
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    if std::env::var("AIPBOT_L4_STRICT").is_ok_and(|v| v == "1") {
        assert_eq!(exact, total, "L4 work moves: divergences (report above)");
    }
}
