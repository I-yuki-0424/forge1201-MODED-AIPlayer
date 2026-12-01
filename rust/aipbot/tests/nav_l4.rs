//! L4 of nav (docs/proposed/bot-rust/nav-experts.md): every recorded top-level walker command (layer nav: go, sweep) of every FORMAT 5 file
//! runs as the Rust walker (nav::l4::NavActor) on a fork of the recorded bot: its action-layer commands are the Rust ones, the work layer's
//! moves are applied as recorded; packets are compared in total order until the result, then the result (without the wall-clock fields).
//! Also the recorded decisions of the learned policies (layer expert: pit, move3) against the Rust inference on their recorded inputs (L3).
//!
//! Reads AIPBOT_CORPUS (skips when absent). AIPBOT_L4_RUNS=a,b limits the runs, AIPBOT_L4_REPORT=path writes the report,
//! AIPBOT_L4_STRICT=1 fails the test on any divergence.

use aipbot::data::Registry;
use aipbot::experts::move3::{policy as m3p, spec};
use aipbot::experts::pit::{model as pm, policy as pp};
use aipbot::experts::Models;
use aipbot::host::Kit;
use aipbot::nav::l4::{prescan, NavActor};
use aipbot::proto::json::{b64_decode, Json};
use aipbot::rec::corpus;
use aipbot::rec::follow::{l4, Actor};
use aipbot::skills::options::Rules;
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
        if let Ok((bots, proc_)) = corpus::run_files(&run) {
            out.extend(bots);
            out.extend(proc_);
        }
    }
    out
}

/// The work layer's planNodes on the recorded bots (as tests/skills_l4.rs).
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

fn f32s(j: &Json) -> Vec<f32> {
    j.get("$b")
        .str()
        .and_then(|s| b64_decode(s).ok())
        .map(|b| {
            b.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect()
        })
        .unwrap_or_default()
}

/// Per kind: (recorded, equal, first difference).
type Tally = BTreeMap<String, (u64, u64, Option<String>)>;

/// The recorded expert decisions of one file: (kind, total, equal, first difference).
fn experts(path: &Path, models: &Models) -> Result<Tally, String> {
    let mut out: BTreeMap<String, (u64, u64, Option<String>)> = BTreeMap::new();
    let mut rd = corpus::Reader::open(path)?;
    let mut pending: Option<(String, Json, i64)> = None;
    while let Some(line) = rd.next_line() {
        let line = line?;
        if !line.contains("expert") && pending.is_none() {
            continue;
        }
        let Ok(o) = Json::parse(&line) else { continue };
        let (name, a, res, id) = match o.get("e").str() {
            Some("cmd") if o.get("layer").str() == Some("expert") => {
                let name = o.get("name").str().unwrap_or("").to_string();
                if o.has("r") {
                    (
                        name,
                        o.get("args").clone(),
                        o.get("r").clone(),
                        o.get("id").int().unwrap_or(0),
                    )
                } else {
                    pending = Some((name, o.get("args").clone(), o.get("id").int().unwrap_or(0)));
                    continue;
                }
            }
            Some("res")
                if pending
                    .as_ref()
                    .is_some_and(|p| Some(p.2) == o.get("id").int()) =>
            {
                let Some((name, a, id)) = pending.take() else {
                    continue;
                };
                (name, a, o.get("r").clone(), id)
            }
            _ => continue,
        };
        let mine: Option<i64> = match name.as_str() {
            "pit" => {
                let mut mask = [false; pm::K];
                for (k, v) in a.get("mask").items().iter().enumerate().take(pm::K) {
                    mask[k] = v.num().is_some_and(|n| n != 0.0) || v.bool() == Some(true);
                }
                let ban: Vec<usize> = a
                    .get("ban")
                    .items()
                    .iter()
                    .filter_map(|v| v.num().map(|n| n as usize))
                    .collect();
                let net = if a.get("model").is_null() {
                    None
                } else {
                    models.pit()
                };
                if !a.get("model").is_null() && net.is_none() {
                    continue;
                }
                Some(i64::from(pp::choose_raw(
                    net.as_deref(),
                    &f32s(a.get("feats")),
                    &f32s(a.get("glob")),
                    &mask,
                    &ban,
                )))
            }
            "move3" => {
                let Some(m) = models.move3() else { continue };
                if a.get("temperature").num().unwrap_or(0.0) > 0.0 {
                    continue;
                }
                let mut mask = [false; spec::NA];
                for (k, v) in a.get("mask").items().iter().enumerate().take(spec::NA) {
                    mask[k] = v.bool() == Some(true);
                }
                let mut ban = [false; spec::NA];
                for v in a.get("ban").items() {
                    if let Some(n) = v.num() {
                        if (n as usize) < spec::NA {
                            ban[n as usize] = true;
                        }
                    }
                }
                let mut d = aipbot::experts::jsx::Draws(VecDeque::new());
                Some(i64::from(
                    m3p::act(&m, &f32s(a.get("x")), &mask, &ban, 0.0, &mut d).0,
                ))
            }
            _ => None,
        };
        let Some(mine) = mine else { continue };
        let rec = if name == "move3" {
            res.get("action").int()
        } else {
            res.int()
        };
        let e = out.entry(name.clone()).or_default();
        e.0 += 1;
        if rec == Some(mine) {
            e.1 += 1;
        } else if e.2.is_none() {
            e.2 = Some(format!(
                "{} cmd {id}: recorded {rec:?} | rust {mine}",
                path.display()
            ));
        }
    }
    Ok(out)
}

#[test]
fn nav_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root));
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let models = Models::shared();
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
                    if p.format < 5 {
                        return Ok(None);
                    }
                    let ex = experts(&file, models)?;
                    if p.navs.is_empty() {
                        return Ok(Some((None, ex)));
                    }
                    let mut base = Rules::default();
                    base.opts.plan_nodes = plan_nodes(&file.display().to_string());
                    let r = l4(&file, &kit, &|c| {
                        // top-level walks only: the prescan lists them (FORMAT 6: a walk inside a work script has depth 1 and is one)
                        if c.layer != "nav" {
                            return None;
                        }
                        let k = p.navs.get(&c.id)?.clone();
                        Some(Box::new(NavActor::new(k, p.keep.clone(), base.clone()))
                            as Box<dyn Actor>)
                    })?;
                    Ok(Some((Some(r), ex)))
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
    let mut ex_all: BTreeMap<String, (u64, u64, Option<String>)> = BTreeMap::new();
    let (mut total, mut exact) = (0u64, 0u64);
    let mut all: Vec<String> = Vec::new();
    for (f, r) in &rs {
        let (r, ex) = match r {
            Ok(Some(x)) => x,
            Ok(None) => continue,
            Err(e) => {
                let _ = writeln!(text, "{}: ERROR {e}", f.display());
                continue;
            }
        };
        for (k, (n, eq, first)) in ex {
            let e = ex_all.entry(k.clone()).or_default();
            e.0 += n;
            e.1 += eq;
            if e.2.is_none() {
                e.2 = first.clone();
            }
        }
        let Some(r) = r else { continue };
        let mut line: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for c in &r.commands {
            if c.layer != "nav" {
                continue;
            }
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
                let s = format!(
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
                        .take(800)
                        .collect::<String>(),
                    c.divergence
                        .as_deref()
                        .unwrap_or("packets equal")
                        .chars()
                        .take(1200)
                        .collect::<String>()
                );
                if all.len() < 200 {
                    all.push(s.clone());
                }
                if e.3.is_none() {
                    e.3 = Some(s);
                }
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
        "\nby walker command (exact / run, packets equal before the first divergence):"
    );
    for (n, (k, x, p, first)) in &by_name {
        let _ = writeln!(text, "  {n}: {x}/{k} exact, {p} packets");
        if let Some(fi) = first {
            let _ = writeln!(
                text,
                "    first: {}",
                fi.chars().take(3000).collect::<String>()
            );
        }
    }
    let _ = writeln!(
        text,
        "\nexpert decisions on their recorded inputs (equal / recorded):"
    );
    for (n, (k, x, first)) in &ex_all {
        let _ = writeln!(
            text,
            "  {n}: {x}/{k}{}",
            first
                .as_deref()
                .map(|s| format!(" first: {s}"))
                .unwrap_or_default()
        );
    }
    let _ = writeln!(text, "\nevery divergence (at most 200):");
    for a in &all {
        let _ = writeln!(text, "  {a}");
    }
    let _ = writeln!(text, "L4 nav: {exact} of {total} walker commands exact");
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L4_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    if std::env::var("AIPBOT_L4_STRICT").is_ok_and(|v| v == "1") {
        assert_eq!(exact, total, "L4 nav: divergences (report above)");
        assert!(
            ex_all.values().all(|(k, x, _)| k == x),
            "expert decisions differ"
        );
    }
}
