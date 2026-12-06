//! A corpus of blueprints and the solver run over it on many threads (`aipbot sequence eval`). The evolution strategy that tuned a linear
//! policy here (2026-12-06 morning) is gone: after 110 generations it scored the held-out CI-build worse than the untrained layer order
//! (loss 4.83 vs 3.37); the order is solved per blueprint instead (`solve`), learning at most orders tie-breaks.

use super::plan::{self, Score, N_FEAT};
use crate::work::jobs::blueprint::Blueprint;
use forgeaip_sim::data::Data;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub struct Corpus {
    pub names: Vec<String>,
    pub bps: Vec<Blueprint>,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("litematic") {
            out.push(p);
        }
    }
}

/// Every readable litematic under the paths with 1..=max_cells non-air cells.
pub fn corpus(paths: &[String], max_cells: usize) -> Corpus {
    let mut files = Vec::new();
    for p in paths {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            walk(&pb, &mut files);
        } else {
            files.push(pb);
        }
    }
    let mut c = Corpus {
        names: Vec::new(),
        bps: Vec::new(),
    };
    for f in files {
        let Ok(buf) = std::fs::read(&f) else { continue };
        let Ok(bp) = crate::work::jobs::litematic::read(&buf, false) else {
            eprintln!("sequence: skip unreadable {}", f.display());
            continue;
        };
        let n = bp.blocks.len();
        if n == 0 || n > max_cells {
            eprintln!("sequence: skip {} ({n} cells)", f.display());
            continue;
        }
        c.names.push(
            f.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
        );
        c.bps.push(bp);
    }
    c
}

/// Solve (tie-break weights, blueprint index) jobs on `threads` threads, each thread loading the data once: (score, rounds, unresolved).
pub fn run_all(
    data: &str,
    bps: &[Blueprint],
    jobs: &[([f64; N_FEAT], usize)],
    threads: usize,
    rounds: usize,
) -> Vec<(Score, usize, usize)> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<(Score, usize, usize)>>> = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(jobs.len().max(1)) {
            s.spawn(|| {
                let Ok(d) = Data::from_file(data) else {
                    eprintln!("sequence: cannot read {data}");
                    return;
                };
                let d = Rc::new(d);
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= jobs.len() {
                        break;
                    }
                    let (w, b) = &jobs[i];
                    let s = super::solve::solve(d.clone(), &bps[*b], w, rounds);
                    if let Ok(mut o) = out.lock() {
                        o[i] = Some((s.score, s.rounds, s.unresolved.len()));
                    }
                }
            });
        }
    });
    out.into_inner()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            s.unwrap_or((
                Score {
                    cells: 1,
                    stuck: 1,
                    ..Score::default()
                },
                0,
                0,
            ))
        })
        .collect()
}

pub fn score_json(s: &Score) -> String {
    format!(
        "{{\"cells\":{},\"placed\":{},\"stuck\":{},\"disturbed\":{},\"spill\":{},\"outside\":{},\"refused\":{},\"final_wrong\":{},\"pillar\":{},\"travel\":{:.0},\"stuck_pred\":{},\"stuck_stance\":{},\"cycle_breaks\":{}}}",
        s.cells, s.placed, s.stuck, s.disturbed, s.spill, s.outside, s.refused, s.final_wrong, s.pillar, s.travel, s.stuck_pred, s.stuck_stance, s.cycle_breaks
    )
}

pub fn score_line(name: &str, policy: &str, s: &Score) -> String {
    format!(
        "{{\"blueprint\":\"{name}\",\"policy\":\"{policy}\",\"score\":{}}}",
        score_json(s)
    )
}

/// Weights from a `weights.json` (feature name -> value; missing ones 0).
pub fn read_weights(path: &str) -> Result<[f64; N_FEAT], String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let j = crate::proto::json::Json::parse(&t).map_err(|e| format!("{path}: {e:?}"))?;
    let mut w = [0.0; N_FEAT];
    for (k, name) in plan::FEATURES.iter().enumerate() {
        w[k] = j.get(name).num().unwrap_or(0.0);
    }
    Ok(w)
}
