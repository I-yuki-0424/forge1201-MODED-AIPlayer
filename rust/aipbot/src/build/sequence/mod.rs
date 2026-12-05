//! The build order planned before anyone moves (docs/proposed/BUILD-ORDER-v1.md, TASK-20261206-092): `plan` rolls an order out with a
//! learned policy, `dry` is the Rust server in memory that judges it (no block may change but the one placed; the end state must be the
//! blueprint), `train` fits the policy's weights to that judgement over a corpus of blueprints. No labels: the simulator decides.
//!
//! aipbot sequence plan <blueprint.litematic> [--weights w.json] [--data data.json] [--out order.jsonl]
//! aipbot sequence eval <file|dir>... [--weights w.json] [--max-cells N] [--threads N]
//! aipbot sequence train <file|dir>... --out DIR [--gens N] [--pop N] [--batch N] [--sigma S] [--lr L] [--threads N]
//!                       [--every N] [--hold name,name] [--max-cells N] [--seed N] [--init w.json]

pub mod dry;
pub mod plan;
pub mod train;

use std::rc::Rc;

fn opt<'a>(args: &'a [String], k: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Positional arguments: everything not a `--key value` pair.
fn positional(args: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2;
        } else {
            v.push(args[i].clone());
            i += 1;
        }
    }
    v
}

fn data_path(args: &[String]) -> String {
    opt(args, "--data")
        .map(str::to_string)
        .or_else(|| std::env::var("SIM_DATA").ok())
        .unwrap_or_else(|| "tools/sim/data/data-1.21.1.json".into())
}

fn num<T: std::str::FromStr>(args: &[String], k: &str, d: T) -> T {
    opt(args, k).and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn threads(args: &[String]) -> usize {
    num(
        args,
        "--threads",
        std::thread::available_parallelism().map_or(2, |n| n.get()),
    )
}

pub fn main(args: &[String]) -> i32 {
    let r = match args.first().map(String::as_str) {
        Some("plan") => run_plan(&args[1..]),
        Some("eval") => run_eval(&args[1..]),
        Some("train") => run_train(&args[1..]),
        _ => Err(
            "usage: aipbot sequence plan|eval|train ... (rust/aipbot/src/build/sequence/mod.rs)"
                .into(),
        ),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("sequence: {e}");
            1
        }
    }
}

fn weights(args: &[String]) -> Result<[f64; plan::N_FEAT], String> {
    match opt(args, "--weights") {
        Some(p) => train::read_weights(p),
        None => Ok(plan::layer_weights()),
    }
}

fn run_plan(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let f = pos.first().ok_or("plan: blueprint")?;
    let buf = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
    let bp = crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{f}: {e:?}"))?;
    let d = Rc::new(forgeaip_sim::data::Data::from_file(&data_path(args))?);
    let w = weights(args)?;
    let t = std::time::Instant::now();
    let (steps, score, faults) = plan::rollout(d, &bp, &w);
    if let Some(out) = opt(args, "--out") {
        let mut s = String::new();
        for (i, st) in steps.iter().enumerate() {
            s.push_str(&format!(
                "{{\"i\":{i},\"cell\":[{},{},{}],\"stance\":[{},{},{}],\"pillar\":{}}}\n",
                st.cell[0],
                st.cell[1],
                st.cell[2],
                st.stance[0],
                st.stance[1],
                st.stance[2],
                st.pillar
            ));
        }
        std::fs::write(out, s).map_err(|e| format!("{out}: {e}"))?;
    }
    let mut kinds = std::collections::BTreeMap::new();
    for (_, _, fk) in &faults {
        *kinds.entry(format!("{fk:?}")).or_insert(0) += 1;
    }
    println!(
        "{}",
        train::score_line(
            f,
            if opt(args, "--weights").is_some() {
                "weights"
            } else {
                "layer"
            },
            &score
        )
    );
    eprintln!(
        "sequence plan: {:.1} s, faults {kinds:?}",
        t.elapsed().as_secs_f64()
    );
    for (step, c, fk) in faults.iter().take(num(args, "--show", 0)) {
        eprintln!("  step {step} {c:?} {fk:?}");
    }
    Ok(())
}

fn run_eval(args: &[String]) -> Result<(), String> {
    let c = train::corpus(&positional(args), num(args, "--max-cells", 20000));
    let mut pols = vec![("layer", plan::layer_weights())];
    if opt(args, "--weights").is_some() {
        pols.push(("weights", weights(args)?));
    }
    let jobs: Vec<([f64; plan::N_FEAT], usize)> = pols
        .iter()
        .flat_map(|(_, w)| (0..c.bps.len()).map(move |b| (*w, b)))
        .collect();
    let sc = train::run_all(&data_path(args), &c.bps, &jobs, threads(args));
    for (i, s) in sc.iter().enumerate() {
        let (p, b) = (i / c.bps.len(), i % c.bps.len());
        println!("{}", train::score_line(&c.names[b], pols[p].0, s));
    }
    Ok(())
}

fn run_train(args: &[String]) -> Result<(), String> {
    let c = train::corpus(&positional(args), num(args, "--max-cells", 12000));
    let cfg = train::Cfg {
        data: data_path(args),
        out: opt(args, "--out").ok_or("train: --out DIR")?.to_string(),
        gens: num(args, "--gens", 200),
        pop: num(args, "--pop", 16),
        batch: num(args, "--batch", 6),
        sigma: num(args, "--sigma", 0.5),
        lr: num(args, "--lr", 0.1),
        threads: threads(args),
        every: num(args, "--every", 10),
        hold: opt(args, "--hold")
            .map(|h| h.split(',').map(str::to_string).collect())
            .unwrap_or_default(),
        seed: num(args, "--seed", 1),
        init: match opt(args, "--init") {
            Some(p) => Some(train::read_weights(p)?),
            None => None,
        },
    };
    train::train(&c, &cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::jobs::blueprint::{Blueprint, BpBlock, PState};

    fn data() -> Rc<forgeaip_sim::data::Data> {
        Rc::new(
            forgeaip_sim::data::Data::from_file(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tools/sim/data/data-1.21.1.json"
            ))
            .unwrap(),
        )
    }

    type Cell<'a> = ([i32; 3], &'a str, &'a [(&'a str, &'a str)]);

    fn bp(cells: &[Cell]) -> Blueprint {
        let mut palette = vec![PState {
            name: "minecraft:air".into(),
            props: vec![],
        }];
        let mut blocks = vec![];
        for (at, n, p) in cells {
            palette.push(PState {
                name: format!("minecraft:{n}"),
                props: p
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            });
            blocks.push(BpBlock {
                x: at[0],
                y: at[1],
                z: at[2],
                s: (palette.len() - 1) as u32,
                nbt: None,
            });
        }
        Blueprint {
            size: [8, 8, 8],
            palette,
            blocks,
            entities: vec![],
            data_version: 3955,
            offset: None,
        }
    }

    #[test]
    fn a_wall_of_stone_builds_without_faults() {
        let cells: Vec<Cell> = (0..4)
            .flat_map(|x| (0..3).map(move |y| ([x, y, 2], "stone", &[][..])))
            .collect();
        let (steps, s, f) = plan::rollout(data(), &bp(&cells), &plan::layer_weights());
        assert_eq!(steps.len(), 12, "{s:?} {f:?}");
        assert_eq!(
            (s.stuck, s.disturbed, s.final_wrong),
            (0, 0, 0),
            "{s:?} {f:?}"
        );
    }

    #[test]
    fn a_state_holds_whatever_order_its_properties_come_in() {
        let b = bp(&[(
            [2, 0, 2],
            "iron_trapdoor",
            &[
                ("waterlogged", "false"),
                ("half", "bottom"),
                ("powered", "false"),
                ("open", "false"),
                ("facing", "south"),
            ],
        )]);
        let mut dry = dry::Dry::new(data(), &b);
        dry.place([2, 0, 2]);
        assert!(dry.faults.is_empty(), "{:?}", dry.faults);
        assert_eq!(dry.finish(), 0);
    }

    #[test]
    fn a_power_source_beside_a_built_piston_is_a_fault_the_judge_sees() {
        // a redstone block placed next to a piston that is already built: the piston fires (its head goes into the next cell)
        let b = bp(&[
            (
                [2, 0, 2],
                "sticky_piston",
                &[("facing", "east"), ("extended", "false")],
            ),
            ([1, 0, 2], "redstone_block", &[]),
        ]);
        let d = data();
        let mut dry = dry::Dry::new(d, &b);
        dry.place([2, 0, 2]);
        dry.place([1, 0, 2]);
        assert!(
            dry.faults
                .iter()
                .any(|(_, _, f)| matches!(f, dry::Fault::Disturbed | dry::Fault::Outside)),
            "{:?}",
            dry.faults
        );
    }
}
