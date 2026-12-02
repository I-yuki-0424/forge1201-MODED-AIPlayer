//! L4 of the action layer (docs/proposed/bot-rust/skills.md): every recorded top-level `execute` of every FORMAT 4 file runs as the Rust
//! command (`skills::l4::SkillActor`) on a fork of the recorded bot: its packets are compared with the recorded ones in total order until
//! the command's result, and its result (ok, reason, ticks; then detail, phases, trace) with the recorded one. Commands of the work layer
//! (`run` with a work function: bridge, pillar, depositMany ...) are not the action layer's and are skipped.
//!
//! Reads AIPBOT_CORPUS (skips when absent). AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_CMDS=mine,place the command names,
//! AIPBOT_L4_REPORT=path writes the report, AIPBOT_PLAN_NODES sets the work layer's planNodes (default: per run, see `plan_nodes`),
//! AIPBOT_L4_STRICT=1 fails the test on any divergence.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::proto::json::Json;
use aipbot::rec::corpus::{self, Event};
use aipbot::rec::follow::{l4, Actor};
use aipbot::skills::l4::{Known, SkillActor};
use aipbot::skills::options::{NoSite, Rules};
use std::collections::{BTreeMap, HashMap, VecDeque};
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

/// Per top-level command id: its skills body and its recorded result (format, map).
fn prescan(path: &Path) -> Result<(i64, HashMap<u64, Known>), String> {
    let rd = corpus::Reader::open(path)?;
    let mut format = 0;
    // the open commands (id, layer); a command belongs to the outermost open `execute` (the one L4 forks on)
    let mut open: Vec<(u64, String)> = Vec::new();
    let mut top: HashMap<u64, u64> = HashMap::new();
    let mut known: HashMap<u64, Known> = HashMap::new();
    // the layer of every command, and whether a walk plan's slice boundaries are recorded (a `turn` marker of a non-nav command)
    let mut layer: HashMap<u64, String> = HashMap::new();
    let mut marks = false;
    for ev in rd {
        match ev? {
            Event::Hello(h) => {
                format = h.format;
                if !(4..=aipbot::rec::corpus::FORMAT).contains(&format) {
                    return Ok((format, known));
                }
            }
            Event::Cmd(c) if c.layer != "svc" => {
                layer.insert(c.id, c.layer.clone());
                let t = open.iter().find(|o| o.1 == "execute").map_or(c.id, |o| o.0);
                top.insert(c.id, t);
                open.push((c.id, c.layer.clone()));
            }
            Event::Res(r) => {
                if let Some(i) = open.iter().position(|x| x.0 == r.id) {
                    open.remove(i);
                }
                if top.get(&r.id) == Some(&r.id) {
                    known.entry(r.id).or_default().result = r.result.clone();
                }
            }
            Event::Other { kind, obj }
                if kind == "timer" && obj.get("kind").str() == Some("turn") =>
            {
                let c = obj.get("c").int().and_then(|v| u64::try_from(v).ok());
                if c.and_then(|c| layer.get(&c)).is_some_and(|l| l != "nav") {
                    marks = true;
                }
            }
            Event::Other { kind, obj } if kind == "frame" => {
                if let Some(c) = obj.get("c").int().and_then(|v| u64::try_from(v).ok()) {
                    if let Some(&t) = top.get(&c) {
                        let k = known.entry(t).or_default();
                        if k.body.is_none() {
                            k.body = obj.get("b").int();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for k in known.values_mut() {
        k.marks = marks;
    }
    Ok((format, known))
}

/// The work layer's planNodes on the recorded bots (workers.js / construct.js configure 6000 for the jobs; the plain commands keep 20000).
fn plan_nodes(file: &str) -> f64 {
    if let Ok(v) = std::env::var("AIPBOT_PLAN_NODES") {
        if let Ok(n) = v.parse() {
            return n;
        }
    }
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
fn skills_l4_on_the_corpus() {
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
                let r = prescan(&file).and_then(|(format, known)| {
                    if !(4..=aipbot::rec::corpus::FORMAT).contains(&format) {
                        return Ok(None);
                    }
                    let mut rules = Rules::work(Arc::new(NoSite));
                    rules.opts.plan_nodes = plan_nodes(&file.display().to_string());
                    let rules = Arc::new(rules);
                    let only = only.clone();
                    let r = l4(&file, &kit, &|c| {
                        if c.layer != "execute" || (!only.is_empty() && !only.contains(&c.name)) {
                            return None;
                        }
                        let k = known.get(&c.id).cloned().unwrap_or_default();
                        Some(Box::new(SkillActor::new(rules.clone(), k)) as Box<dyn Actor>)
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
    let mut by_name: BTreeMap<String, (u64, u64, u64, Option<String>)> = BTreeMap::new();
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
            } else {
                if all.len() < 200 {
                    all.push(format!(
                        "{} cmd {} {} ({} ticks): {} | {}",
                        f.display(),
                        c.id,
                        c.name,
                        c.ticks,
                        c.result
                            .as_deref()
                            .unwrap_or("result equal")
                            .chars()
                            .take(600)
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
            if (c.divergence.is_some() || c.result.is_some()) && e.3.is_none() {
                e.3 = Some(format!(
                    "{} cmd {} ({} ticks): {} | {}",
                    f.display(),
                    c.id,
                    c.ticks,
                    c.result.as_deref().unwrap_or("result equal"),
                    c.divergence.as_deref().unwrap_or("packets equal")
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
        "\nby command (exact / run, packets equal before the first divergence):"
    );
    for (n, (k, x, p, first)) in &by_name {
        let _ = writeln!(text, "  {n}: {x}/{k} exact, {p} packets");
        if let Some(f) = first {
            let _ = writeln!(
                text,
                "    first: {}",
                f.chars().take(4000).collect::<String>()
            );
        }
    }
    let _ = writeln!(text, "\nevery divergence (at most 200):");
    for a in &all {
        let _ = writeln!(text, "  {a}");
    }
    let _ = writeln!(text, "L4 skills: {exact} of {total} commands exact");
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    if std::env::var("AIPBOT_L4_STRICT").is_ok_and(|v| v == "1") {
        assert_eq!(exact, total, "L4 skills: divergences (report above)");
    }
    let _ = Json::Null;
}
