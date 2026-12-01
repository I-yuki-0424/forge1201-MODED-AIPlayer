//! L4 harness on the corpus (docs/proposed/bot-rust/bot.md section 4, `rec::follow::l4`): every top-level action-layer command of every
//! FORMAT 3+ file is replayed on a fork of the recorded bot from the recorded state, with the recorded inbound stream and the command's
//! inputs given back by `follow::Recorded`; the fork's packets must equal the recorded ones until the command's result (today the harness
//! checks itself: no divergence anywhere except commands inside the known JS fall-through spans of act.md). A negative control (an actor
//! that withholds its command's frames, as a port that does nothing would) must be reported as a divergence with its context.
//!
//! Stage 3 plugs its action layer in as another `Actor` (`Use::Own` for the recorded inputs; frames from `Actor::tick`).
//! Reads AIPBOT_CORPUS; skips when absent. AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_REPORT=path writes the report there too.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::proto::json::Json;
use aipbot::rec::corpus;
use aipbot::rec::follow::{l4, Actor, Recorded, Use, KNOWN};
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

/// A port that does nothing: the command's frames are withheld.
struct Idle;
impl Actor for Idle {
    fn input(&mut self, kind: &str, _ev: &Json) -> Use {
        if kind == "frame" {
            Use::Own
        } else {
            Use::Recorded
        }
    }
}

#[test]
fn l4_harness_is_exact_with_the_recorded_frames() {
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
                let r = l4(
                    &file,
                    &kit,
                    &|_c| Some(Box::new(Recorded) as Box<dyn Actor>),
                );
                if let Ok(mut v) = results.lock() {
                    v.push((file, r));
                }
            });
        }
    });
    let mut rs = results.into_inner().unwrap_or_default();
    rs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut text = String::new();
    let (mut bad, mut cmds, mut pk) = (0, 0, 0u64);
    for (f, r) in &rs {
        let r = match r {
            Ok(r) if (3..=aipbot::rec::corpus::FORMAT).contains(&r.format) => r,
            Ok(_) => continue,
            Err(e) => {
                bad += 1;
                let _ = writeln!(text, "{}: ERROR {e}", f.display());
                continue;
            }
        };
        let known = KNOWN.iter().find(|k| r.file.contains(k.0));
        let mut by_name: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        let mut first = None;
        let mut ticks_seen = 0u64;
        for c in &r.commands {
            cmds += 1;
            pk += c.packets;
            let e = by_name.entry(c.name.as_str()).or_default();
            e.0 += 1;
            ticks_seen += c.ticks;
            if c.divergence.is_some() || c.result.is_some() {
                e.1 += 1;
                // a command inside a known JS fall-through span may diverge in movement (act.md section 3.2)
                let excused = known.is_some()
                    && c.divergence
                        .as_deref()
                        .is_some_and(|d| d.contains("[movement]"));
                if !excused {
                    bad += 1;
                    if first.is_none() {
                        first = Some(format!(
                            "cmd {} {} ({}): {:?}",
                            c.id, c.name, c.layer, c.divergence
                        ));
                    }
                }
            }
        }
        let _ = writeln!(
            text,
            "{} F{}: {} commands ({} ticks) {}",
            r.file,
            r.format,
            r.commands.len(),
            ticks_seen,
            by_name
                .iter()
                .map(|(n, (k, d))| if *d > 0 {
                    format!("{n} {k} ({d} diverged)")
                } else {
                    format!("{n} {k}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        );
        if let Some(fm) = first {
            let _ = writeln!(
                text,
                "    first divergence: {}",
                fm.chars().take(3000).collect::<String>()
            );
        }
    }
    let _ = writeln!(text, "L4 (recorded frames): {cmds} commands, {pk} packets equal before any divergence, {bad} commands diverged (not excused)");
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    assert_eq!(
        bad, 0,
        "L4: divergences with the recorded frames (report above)"
    );
    // negative control: withholding the frames of a command that has some must be reported, with context
    if let Some((f, _)) = rs.iter().find(|(f, r)| {
        r.as_ref().is_ok_and(|r| {
            (3..=aipbot::rec::corpus::FORMAT).contains(&r.format)
                && r.reference.frames > 100
                && r.reference.ticks < 20_000
        }) && !KNOWN.iter().any(|k| f.to_string_lossy().contains(k.0))
    }) {
        let r = l4(f, &kit, &|_c| Some(Box::new(Idle) as Box<dyn Actor>)).expect("control");
        let d = r.commands.iter().filter(|c| c.divergence.is_some()).count();
        eprintln!(
            "negative control (frames withheld) on {}: {d} of {} commands diverged; first: {}",
            f.display(),
            r.commands.len(),
            r.commands
                .iter()
                .find_map(|c| c.divergence.as_ref())
                .map(|s| s.chars().take(600).collect::<String>())
                .unwrap_or_default()
        );
        assert!(d > 0, "negative control not caught");
    }
}
