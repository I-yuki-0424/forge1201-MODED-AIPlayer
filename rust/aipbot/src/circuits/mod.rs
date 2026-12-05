//! Circuit classes from teacher samples (docs/proposed/CIRCUIT-CLASSES-v1.md, TASK-20261205-091): the owner builds each class's minimal
//! units in a void superflat world of its own, one per chunk, with stand-ins for "any block of this kind"; `sample` reads such a world,
//! `wild` is the stand-ins, `matcher` finds a sample in a blueprint under the 8 horizontal symmetries (the exact baseline classifier).

pub mod cells;
pub mod matcher;
pub mod sample;
pub mod wild;

use crate::proto::json::Json;
use std::collections::BTreeMap;
use std::path::Path;

/// `aipbot circuits extract <world dir> [--label L]`: one JSON line per sample on stdout.
/// `aipbot circuits match <samples.jsonl> <blueprint.litematic>`: per label, the hits and the cells they cover, as one JSON object.
pub fn main(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("extract") if args.len() >= 2 => {
            let label = args
                .iter()
                .position(|a| a == "--label")
                .and_then(|i| args.get(i + 1))
                .map(String::as_str);
            match sample::read_world(Path::new(&args[1]), label) {
                Ok(v) => {
                    for s in &v {
                        println!("{}", sample::to_json(s));
                    }
                    eprintln!("circuits: {} samples from {}", v.len(), args[1]);
                    0
                }
                Err(e) => {
                    eprintln!("circuits extract: {e}");
                    1
                }
            }
        }
        Some("cells") if args.len() >= 2 => match run_cells(&args[1]) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("circuits cells: {e}");
                1
            }
        },
        Some("near") if args.len() >= 3 => match run_near(&args[1], &args[2]) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("circuits near: {e}");
                1
            }
        },
        Some("match") if args.len() >= 3 => match run_match(&args[1], &args[2]) {
            Ok(j) => {
                println!("{j}");
                0
            }
            Err(e) => {
                eprintln!("circuits match: {e}");
                1
            }
        },
        _ => {
            eprintln!("usage: aipbot circuits extract <world dir> [--label L] > samples.jsonl | aipbot circuits cells <samples.jsonl|blueprint.litematic> | aipbot circuits match <samples.jsonl> <blueprint.litematic>");
            2
        }
    }
}

/// `aipbot circuits cells <samples.jsonl | blueprint.litematic>`: the classifier's input, one JSON line per sample (or one for the blueprint).
fn run_cells(src: &str) -> Result<(), String> {
    if src.ends_with(".jsonl") {
        for s in read_samples(src)? {
            println!("{}", cells::sample_line(&s));
        }
        return Ok(());
    }
    let buf = std::fs::read(src).map_err(|e| format!("{src}: {e}"))?;
    let bp =
        crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{src}: {e:?}"))?;
    println!(
        "{}",
        Json::Obj(vec![
            ("label".into(), Json::Str(String::new())),
            ("cells".into(), cells::cells(&bp)),
        ])
    );
    Ok(())
}

fn read_samples(samples: &str) -> Result<Vec<sample::Sample>, String> {
    let text = std::fs::read_to_string(samples).map_err(|e| format!("{samples}: {e}"))?;
    let mut list = Vec::new();
    for (i, l) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let j = Json::parse(l).map_err(|e| format!("{samples}:{}: {e:?}", i + 1))?;
        list.push(sample::from_json(&j)?);
    }
    Ok(list)
}

/// `aipbot circuits near <samples.jsonl> <blueprint.litematic>`: per sample its three best partial placements and the cells that differ.
fn run_near(samples: &str, target: &str) -> Result<(), String> {
    let list = read_samples(samples)?;
    let buf = std::fs::read(target).map_err(|e| format!("{target}: {e}"))?;
    let bp =
        crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{target}: {e:?}"))?;
    let ix = matcher::Index::new(&bp);
    for (i, s) in list.iter().enumerate() {
        println!(
            "sample {} ({} chunk {},{}):",
            i + 1,
            s.label,
            s.chunk.0,
            s.chunk.1
        );
        for n in matcher::near(s, &ix, 3) {
            println!(
                "  {}/{} at {:?} turns {} mirrored {}",
                n.fit, n.of, n.at, n.turns, n.mirrored
            );
            for (at, want, has) in n.misses.iter().take(12) {
                println!("    {at:?} wants {want}, has {has}");
            }
        }
    }
    Ok(())
}

fn run_match(samples: &str, target: &str) -> Result<Json, String> {
    let text = std::fs::read_to_string(samples).map_err(|e| format!("{samples}: {e}"))?;
    let mut list = Vec::new();
    for (i, l) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let j = Json::parse(l).map_err(|e| format!("{samples}:{}: {e:?}", i + 1))?;
        list.push(sample::from_json(&j)?);
    }
    let buf = std::fs::read(target).map_err(|e| format!("{target}: {e}"))?;
    let bp =
        crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{target}: {e:?}"))?;
    let ix = matcher::Index::new(&bp);
    let mut by: BTreeMap<String, (f64, std::collections::HashSet<[i32; 3]>)> = BTreeMap::new();
    for s in &list {
        let hits = matcher::find(s, &ix);
        let e = by.entry(s.label.clone()).or_default();
        e.0 += hits.len() as f64;
        for h in hits {
            e.1.extend(h.cells);
        }
    }
    let n = |v: f64| Json::Num(v);
    Ok(Json::Obj(vec![
        ("target".into(), Json::Str(target.to_string())),
        ("blocks".into(), n(bp.blocks.len() as f64)),
        ("samples".into(), n(list.len() as f64)),
        (
            "labels".into(),
            Json::Obj(
                by.into_iter()
                    .map(|(k, (h, c))| {
                        (
                            k,
                            Json::Obj(vec![
                                ("hits".into(), n(h)),
                                ("cells".into(), n(c.len() as f64)),
                            ]),
                        )
                    })
                    .collect(),
            ),
        ),
    ]))
}
