//! The build order planned before anyone moves (docs/proposed/BUILD-ORDER-v1.md, TASK-20261206-092): `graph` gives the hard edges from
//! block semantics, `plan` orders topologically with a tie-break (stances, temporaries, travel), `dry` is the Rust server in memory that
//! judges an order (no block may change but the one placed; the end state must be the blueprint), `solve` repairs the order from the dry
//! build's faults until none is left. No labels and no training set: the simulator decides, per blueprint.
//!
//! aipbot sequence plan <blueprint.litematic> [--data data.json] [--out order.jsonl] [--rounds N] [--show N]
//! aipbot sequence eval <file|dir>... [--max-cells N] [--threads N] [--rounds N]

pub mod access;
pub mod dry;
pub mod graph;
pub mod plan;
pub mod solve;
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
        _ => Err(
            "usage: aipbot sequence plan|eval ... (rust/aipbot/src/build/sequence/mod.rs)".into(),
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
        None => Ok(plan::tie_weights()),
    }
}

fn run_plan(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let f = pos.first().ok_or("plan: blueprint")?;
    let buf = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
    let bp = crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{f}: {e:?}"))?;
    let d = Rc::new(forgeaip_sim::data::Data::from_file(&data_path(args))?);
    let w = weights(args)?;
    // wall: profiling only (the plan command's elapsed time)
    let t = std::time::Instant::now();
    let r = solve::solve(d, &bp, &w, num(args, "--rounds", 12));
    if let Some(out) = opt(args, "--out") {
        // per step: the cell, the stance, the pillar, and the cells that must stand before it (the partial order the builder follows)
        let mut after: std::collections::HashMap<graph::Cell, Vec<graph::Cell>> =
            std::collections::HashMap::new();
        for (a, b, _) in &r.edges {
            after.entry(*b).or_default().push(*a);
        }
        let mut s = String::new();
        for (i, st) in r.steps.iter().enumerate() {
            let pre: Vec<String> = after
                .get(&st.cell)
                .map(|v| {
                    v.iter()
                        .map(|c| format!("[{},{},{}]", c[0], c[1], c[2]))
                        .collect()
                })
                .unwrap_or_default();
            s.push_str(&format!(
                "{{\"i\":{i},\"cell\":[{},{},{}],\"stance\":[{},{},{}],\"pillar\":{},\"after\":[{}]}}\n",
                st.cell[0], st.cell[1], st.cell[2], st.stance[0], st.stance[1], st.stance[2], st.pillar, pre.join(",")
            ));
        }
        // the access columns (climbed instead of pillared) and the cells no temporary block may take
        let dry = dry::Dry::new(
            Rc::new(forgeaip_sim::data::Data::from_file(&data_path(args))?),
            &bp,
        );
        let nt = graph::no_temp(&dry.want);
        let cells: std::collections::HashSet<graph::Cell> = dry.want.keys().copied().collect();
        let raised: std::collections::HashSet<graph::Cell> = dry
            .want
            .iter()
            .filter(|(_, w)| w.name == "scaffolding")
            .map(|(c, _)| *c)
            .collect();
        let cols = access::columns(&cells, bp.size, &nt, &raised);
        let blocks: i32 = cols.iter().map(|a| a.top + 1).sum();
        eprintln!("sequence plan: access columns take about {blocks} scaffolding");
        for a in &cols {
            s.push_str(&format!("{{\"column\":[{},{},{}]}}\n", a.x, a.z, a.top));
        }
        let mut ntv: Vec<&graph::Cell> = nt.iter().collect();
        ntv.sort();
        let ntl: Vec<String> = ntv
            .iter()
            .map(|c| format!("[{},{},{}]", c[0], c[1], c[2]))
            .collect();
        s.push_str(&format!("{{\"no_temp\":[{}]}}\n", ntl.join(",")));
        eprintln!(
            "sequence plan: {} access columns, {} no-temp cells",
            cols.len(),
            nt.len()
        );
        std::fs::write(out, s).map_err(|e| format!("{out}: {e}"))?;
    }
    let mut kinds = std::collections::BTreeMap::new();
    for (_, _, fk) in &r.faults {
        *kinds.entry(format!("{fk:?}")).or_insert(0) += 1;
    }
    let learned = r.edges.iter().filter(|e| e.2.starts_with("fault")).count();
    println!(
        "{{\"blueprint\":\"{f}\",\"score\":{},\"rounds\":{},\"edges\":{},\"learned_edges\":{learned},\"unresolved\":{},\"history\":{:?}}}",
        train::score_json(&r.score),
        r.rounds,
        r.edges.len(),
        r.unresolved.len(),
        r.history
    );
    eprintln!(
        "sequence plan: {:.1} s, faults {kinds:?}",
        t.elapsed().as_secs_f64()
    );
    for (step, c, fk) in r.faults.iter().take(num(args, "--show", 0)) {
        let by = step
            .checked_sub(1)
            .and_then(|i| r.steps.get(i))
            .map(|s| s.cell);
        eprintln!("  step {step} {c:?} {fk:?} (placed then: {by:?})");
    }
    for (a, b, k) in r.unresolved.iter().take(num(args, "--show", 0)) {
        eprintln!("  unresolved: {k} of {b:?} by {a:?}");
    }
    Ok(())
}

fn run_eval(args: &[String]) -> Result<(), String> {
    let c = train::corpus(&positional(args), num(args, "--max-cells", 20000));
    let w = weights(args)?;
    let jobs: Vec<([f64; plan::N_FEAT], usize)> = (0..c.bps.len()).map(|b| (w, b)).collect();
    let sc = train::run_all(
        &data_path(args),
        &c.bps,
        &jobs,
        threads(args),
        num(args, "--rounds", 12),
    );
    for (b, (s, rounds, unres)) in sc.iter().enumerate() {
        println!(
            "{{\"blueprint\":\"{}\",\"score\":{},\"rounds\":{rounds},\"unresolved\":{unres}}}",
            c.names[b],
            train::score_json(s)
        );
    }
    Ok(())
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
        let b = bp(&cells);
        let (steps, s, f) = plan::rollout(data(), &b, &plan::tie_weights(), &graph::Preds::new());
        assert_eq!(steps.len(), 12, "{s:?} {f:?}");
        assert_eq!(
            (s.stuck, s.disturbed, s.final_wrong),
            (0, 0, 0),
            "{s:?} {f:?}"
        );
    }

    #[test]
    fn a_torch_waits_for_its_wall_and_the_solver_needs_one_round() {
        let b = bp(&[
            ([2, 0, 2], "stone", &[]),
            ([2, 1, 2], "stone", &[]),
            ([3, 1, 2], "wall_torch", &[("facing", "east")]),
        ]);
        let r = solve::solve(data(), &b, &plan::tie_weights(), 5);
        let at = |c: [i32; 3]| r.steps.iter().position(|s| s.cell == c).unwrap();
        assert!(at([2, 1, 2]) < at([3, 1, 2]), "the wall first");
        assert_eq!(
            (r.rounds, r.score.stuck, r.score.final_wrong),
            (1, 0, 0),
            "{:?}",
            r.faults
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
