//! Training the order policy (docs/proposed/BUILD-ORDER-v1.md): an evolution strategy (antithetic Gaussian perturbations, rank-shaped
//! fitness, Adam on the mean) over the policy's weights, the loss being the dry build's score of the rollout (`plan::Score::loss`) averaged
//! over a batch of blueprints. No labels: the simulator decides what is right. Held-out blueprints (`--hold`) are never trained on and
//! are scored with the current mean every `--every` generations, next to the layer baseline.

use super::plan::{self, layer_weights, Score, N_FEAT};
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

/// Run rollouts (weights, blueprint index) on `threads` threads; each thread loads the data once.
pub fn run_all(
    data: &str,
    bps: &[Blueprint],
    jobs: &[([f64; N_FEAT], usize)],
    threads: usize,
) -> Vec<Score> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Score>>> = Mutex::new(vec![None; jobs.len()]);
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
                    let (_, sc, _) = plan::rollout(d.clone(), &bps[*b], w);
                    if let Ok(mut o) = out.lock() {
                        o[i] = Some(sc);
                    }
                }
            });
        }
    });
    out.into_inner()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            s.unwrap_or(Score {
                cells: 1,
                stuck: 1,
                ..Score::default()
            })
        })
        .collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (a, b) = (self.unit(), self.unit());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub struct Cfg {
    pub data: String,
    pub out: String,
    pub gens: usize,
    pub pop: usize,
    pub batch: usize,
    pub sigma: f64,
    pub lr: f64,
    pub threads: usize,
    pub every: usize,
    pub hold: Vec<String>,
    pub seed: u64,
    pub init: Option<[f64; N_FEAT]>,
}

fn weights_json(w: &[f64; N_FEAT]) -> String {
    let kv: Vec<String> = plan::FEATURES
        .iter()
        .zip(w.iter())
        .map(|(k, v)| format!("\"{k}\":{v:.6}"))
        .collect();
    format!("{{{}}}", kv.join(","))
}

fn score_json(s: &Score) -> String {
    format!(
        "{{\"cells\":{},\"placed\":{},\"stuck\":{},\"disturbed\":{},\"spill\":{},\"outside\":{},\"refused\":{},\"final_wrong\":{},\"pillar\":{},\"travel\":{:.0},\"loss\":{:.4}}}",
        s.cells, s.placed, s.stuck, s.disturbed, s.spill, s.outside, s.refused, s.final_wrong, s.pillar, s.travel, s.loss()
    )
}

pub fn score_line(name: &str, policy: &str, s: &Score) -> String {
    format!(
        "{{\"blueprint\":\"{name}\",\"policy\":\"{policy}\",\"score\":{}}}",
        score_json(s)
    )
}

pub fn train(c: &Corpus, cfg: &Cfg) -> Result<(), String> {
    std::fs::create_dir_all(&cfg.out).map_err(|e| format!("{}: {e}", cfg.out))?;
    let held: Vec<usize> = (0..c.names.len())
        .filter(|&i| cfg.hold.iter().any(|h| c.names[i].contains(h.as_str())))
        .collect();
    let pool: Vec<usize> = (0..c.names.len()).filter(|i| !held.contains(i)).collect();
    if pool.is_empty() {
        return Err("no training blueprints".into());
    }
    eprintln!(
        "sequence train: {} training blueprints, held out: {:?}",
        pool.len(),
        held.iter()
            .map(|&i| c.names[i].as_str())
            .collect::<Vec<_>>()
    );
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{}/log.jsonl", cfg.out))
        .map_err(|e| e.to_string())?;
    use std::io::Write;
    let mut rng = Rng(cfg.seed | 1);
    let mut m = cfg.init.unwrap_or_else(layer_weights);
    let (mut am, mut av) = ([0.0; N_FEAT], [0.0; N_FEAT]);
    let held_eval = |w: &[f64; N_FEAT], tag: &str, log: &mut std::fs::File, gen: usize| {
        if held.is_empty() {
            return;
        }
        let jobs: Vec<([f64; N_FEAT], usize)> = held.iter().map(|&b| (*w, b)).collect();
        let sc = run_all(&cfg.data, &c.bps, &jobs, cfg.threads);
        for (s, &b) in sc.iter().zip(&held) {
            let _ = writeln!(
                log,
                "{{\"gen\":{gen},\"held\":{}}}",
                score_line(&c.names[b], tag, s)
            );
            eprintln!("gen {gen} held {} {tag}: {}", c.names[b], score_json(s));
        }
    };
    held_eval(&layer_weights(), "layer", &mut log, 0);
    for gen in 1..=cfg.gens {
        let half = (cfg.pop / 2).max(1);
        let eps: Vec<[f64; N_FEAT]> = (0..half)
            .map(|_| {
                let mut e = [0.0; N_FEAT];
                for x in &mut e {
                    *x = rng.gauss();
                }
                e
            })
            .collect();
        let batch: Vec<usize> = (0..cfg.batch.min(pool.len()))
            .map(|_| pool[rng.below(pool.len())])
            .collect();
        let mut cands: Vec<[f64; N_FEAT]> = Vec::new();
        for e in &eps {
            for sgn in [1.0, -1.0] {
                let mut w = m;
                for k in 0..N_FEAT {
                    w[k] += sgn * cfg.sigma * e[k];
                }
                cands.push(w);
            }
        }
        cands.push(m);
        let jobs: Vec<([f64; N_FEAT], usize)> = cands
            .iter()
            .flat_map(|w| batch.iter().map(move |&b| (*w, b)))
            .collect();
        let sc = run_all(&cfg.data, &c.bps, &jobs, cfg.threads);
        let losses: Vec<f64> = (0..cands.len())
            .map(|i| {
                sc[i * batch.len()..(i + 1) * batch.len()]
                    .iter()
                    .map(|s| s.loss())
                    .sum::<f64>()
                    / batch.len() as f64
            })
            .collect();
        // rank shaping over the perturbed candidates (the mean is the last, reported only)
        let n = cands.len() - 1;
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| {
            losses[a]
                .partial_cmp(&losses[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut util = vec![0.0; n];
        for (r, &i) in order.iter().enumerate() {
            util[i] = 0.5 - r as f64 / (n - 1).max(1) as f64; // best +0.5 .. worst -0.5
        }
        let mut g = [0.0; N_FEAT];
        for (j, e) in eps.iter().enumerate() {
            let u = util[2 * j] - util[2 * j + 1];
            for k in 0..N_FEAT {
                g[k] += u * e[k] / (half as f64 * cfg.sigma);
            }
        }
        for k in 0..N_FEAT {
            am[k] = 0.9 * am[k] + 0.1 * g[k];
            av[k] = 0.999 * av[k] + 0.001 * g[k] * g[k];
            let (mh, vh) = (
                am[k] / (1.0 - 0.9f64.powi(gen as i32)),
                av[k] / (1.0 - 0.999f64.powi(gen as i32)),
            );
            m[k] += cfg.lr * mh / (vh.sqrt() + 1e-8);
        }
        let best = order[0];
        let line = format!(
            "{{\"gen\":{gen},\"batch\":[{}],\"mean_loss\":{:.4},\"best_loss\":{:.4},\"pop_avg\":{:.4},\"weights\":{}}}",
            batch.iter().map(|&b| format!("\"{}\"", c.names[b])).collect::<Vec<_>>().join(","),
            losses[n],
            losses[best],
            losses[..n].iter().sum::<f64>() / n as f64,
            weights_json(&m)
        );
        let _ = writeln!(log, "{line}");
        eprintln!("gen {gen}: mean {:.4} best {:.4}", losses[n], losses[best]);
        std::fs::write(format!("{}/weights.json", cfg.out), weights_json(&m))
            .map_err(|e| e.to_string())?;
        if gen % cfg.every.max(1) == 0 || gen == cfg.gens {
            held_eval(&m, "trained", &mut log, gen);
        }
    }
    Ok(())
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
