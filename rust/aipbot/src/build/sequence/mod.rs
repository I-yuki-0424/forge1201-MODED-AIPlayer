//! The build order planned before anyone moves (docs/proposed/BUILD-ORDER-v1.md, TASK-20261206-092): `graph` gives the hard edges from
//! block semantics, `plan` orders topologically with a tie-break (stances, temporaries, travel), `dry` is the Rust server in memory that
//! judges an order (no block may change but the one placed; the end state must be the blueprint), `solve` repairs the order from the dry
//! build's faults until none is left. No labels and no training set: the simulator decides, per blueprint.
//!
//! aipbot sequence plan <blueprint.litematic> [--data data.json] [--out order.jsonl] [--rounds N] [--show N]
//! aipbot sequence eval <file|dir>... [--max-cells N] [--threads N] [--rounds N]
//!
//! The static order (docs/proposed/build-order/unit-plan.md; units U1-U3 of the main-storage order design): `edges` + `basins` +
//! `machine_edges` give the hard edges, `areas` the split, `static_order` the linear-time order, `planfile` the file, `verify` the dry
//! build of the plan per area and in random interleavings of the areas.
//! aipbot sequence static <blueprint.litematic> [--areas N] [--bots N] [--out plan.txt] [--temp-block NAME]
//! aipbot sequence verify <blueprint.litematic> <plan.txt> [--interleave K] [--skew] [--per-area] [--whole] [--threads N] [--show N]
//!     [--top N] [--faults-out PREFIX] [--only a,b,...]  (every fault as TSV: PREFIX.<label>.tsv; --only: these areas per area)

pub mod access;
pub mod areas;
pub mod basins;
pub mod dry;
pub mod edges;
pub mod graph;
pub mod machine_edges;
pub mod plan;
pub mod planfile;
pub mod solve;
pub mod static_order;
pub mod train;
pub mod verify;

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
        Some("static") => run_static(&args[1..]),
        Some("verify") => run_verify(&args[1..]),
        _ => Err(
            "usage: aipbot sequence plan|eval|static|verify ... (rust/aipbot/src/build/sequence/mod.rs)"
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

/// A plan made: the model, the graph, the order, the areas, the file, and the counts for the PLAN line.
pub struct Made {
    pub model: edges::Model,
    pub graph: edges::Graph,
    pub order: static_order::Order,
    pub areas: areas::Areas,
    pub file: planfile::PlanFile,
    pub machines: machine_edges::MachineStats,
    pub basins: usize,
    pub secs: f64,
}

/// Plan a blueprint into `n_areas` areas (CPU time only; nothing reads the clock but the report).
pub fn make(
    bp: &crate::work::jobs::blueprint::Blueprint,
    n_areas: usize,
    temp_block: &str,
) -> Made {
    // wall: profiling only (the secs= of the PLAN line)
    let t = std::time::Instant::now();
    let dbg = std::env::var("SEQ_DEBUG").is_ok();
    let lap = |what: &str| {
        if dbg {
            eprintln!("  {what}: {:.2} s", t.elapsed().as_secs_f64());
        }
    };
    let model = edges::Model::new(bp);
    let mut graph = edges::base(&model);
    lap("model + base edges");
    let b = basins::add_edges(&model, &mut graph);
    let mut machines = machine_edges::MachineStats::default();
    machine_edges::add_rails(&model, &mut graph, &mut machines);
    lap("basins + rails");
    let rails = (machines.rail_groups, machines.rail_temps);
    // the cut first (from the cell-to-cell edges): the machines' gates are per area
    let area = areas::cut(&model, &graph, n_areas);
    lap("areas");
    machines = machine_edges::add_machines(&model, &mut graph, &area);
    (machines.rail_groups, machines.rail_temps) = rails;
    lap("machines");
    let order = static_order::order(&model, &mut graph, &area);
    lap("order");
    let ar = areas::queues(&graph, &order, &area, n_areas);
    let steps = planfile::steps_of(&model, &graph, &order, &ar);
    let secs = t.elapsed().as_secs_f64();
    let nsteps: usize = steps.iter().map(Vec::len).sum();
    let summary = format!(
        "cells={} areas={} steps={} temps={} unordered={} seam={} secs={secs:.1}",
        model.cells.len(),
        ar.queues.iter().filter(|q| !q.is_empty()).count(),
        nsteps,
        order.temps + machines.rail_temps,
        order.unordered.len() + order.cycles.len(),
        ar.seam
    );
    Made {
        file: planfile::PlanFile {
            size: model.size,
            temp_block: temp_block.to_string(),
            summary,
            areas: steps,
        },
        model,
        graph,
        order,
        areas: ar,
        machines,
        basins: b.basins,
        secs,
    }
}

fn read_bp(f: &str) -> Result<crate::work::jobs::blueprint::Blueprint, String> {
    let buf = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
    crate::work::jobs::litematic::read(&buf, false).map_err(|e| format!("{f}: {e:?}"))
}

fn run_static(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let f = pos.first().ok_or("static: blueprint")?;
    let bp = read_bp(f)?;
    let mk = make(
        &bp,
        num(args, "--areas", 64),
        opt(args, "--temp-block").unwrap_or("dirt"),
    );
    println!("PLAN {}", mk.file.summary);
    println!(
        "{}",
        static_order::profile(&mk.graph, &mk.order).line(num(args, "--bots", 50))
    );
    let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
    for ps in &mk.graph.preds {
        for (_, w) in ps {
            *kinds.entry(edges::why::NAMES[*w as usize]).or_default() += 1;
        }
    }
    let sizes: Vec<usize> = mk.areas.queues.iter().map(Vec::len).collect();
    println!(
        "STATS derived={} free={} basins={} machines={:?} edges={kinds:?} cycles={} unordered={} seam_chain={} area_steps min={} max={}",
        mk.model.derived.len(),
        mk.model.free.len(),
        mk.basins,
        mk.machines,
        mk.order.cycles.len(),
        mk.order.unordered.len(),
        mk.areas.chain,
        sizes.iter().min().unwrap_or(&0),
        sizes.iter().max().unwrap_or(&0)
    );
    // seam steps by the reason of their cross-area predecessors (a gate counts by the reason of the edge into it)
    let mut seams: std::collections::BTreeMap<&str, usize> = Default::default();
    for (n, d) in mk.areas.deps.iter().enumerate() {
        if d.is_empty() {
            continue;
        }
        let me = mk.areas.pos[n].0;
        let mut why: Vec<&str> = mk.graph.preds[n]
            .iter()
            .filter(|(p, _)| mk.areas.pos[*p as usize].0 != me)
            .map(|(_, w)| edges::why::NAMES[*w as usize])
            .collect();
        why.sort();
        why.dedup();
        *seams
            .entry(why.first().copied().unwrap_or("?"))
            .or_default() += 1;
    }
    println!("SEAMS {seams:?}");
    // --probe x,y,z: the blueprint around a cell (debugging the dry build's faults)
    if let Some(pr) = opt(args, "--probe") {
        let v: Vec<i32> = pr.split(',').filter_map(|x| x.parse().ok()).collect();
        if let [x, y, z] = v[..] {
            for d in [
                [0, 0, 0],
                [0, -1, 0],
                [0, 1, 0],
                [0, 0, -1],
                [0, 0, 1],
                [-1, 0, 0],
                [1, 0, 0],
            ] {
                let c = edges::add([x, y, z], d);
                let w = mk
                    .model
                    .at(c)
                    .map(|i| mk.model.want[i as usize].spec.clone());
                eprintln!("  probe {c:?} {w:?} free={}", mk.model.free.contains(&c));
            }
        }
    }
    let bad = static_order::honours(&mk.graph, &mk.order);
    if !bad.is_empty() {
        return Err(format!("the order breaks {} edges", bad.len()));
    }
    for (k, open) in mk.order.cycles.iter().take(num(args, "--show", 0)) {
        let c = mk.graph.cell_of(*k).map(|i| mk.model.cells[i as usize]);
        let why: Vec<String> = open
            .iter()
            .map(|p| {
                let w = mk.graph.preds[*k as usize]
                    .iter()
                    .find(|x| x.0 == *p)
                    .map_or(0, |x| x.1);
                let pc = mk.graph.cell_of(*p).map(|i| {
                    (
                        mk.model.cells[i as usize],
                        mk.model.want[i as usize].spec.clone(),
                    )
                });
                format!(
                    "{}<-{:?}{pc:?}",
                    edges::why::NAMES[w as usize],
                    mk.graph.nodes[*p as usize]
                )
            })
            .collect();
        eprintln!(
            "  cycle broken at {:?} {c:?} {} without {why:?}",
            mk.graph.nodes[*k as usize],
            c.and_then(|c| mk.model.at(c))
                .map_or("", |i| mk.model.want[i as usize].spec.as_str())
        );
    }
    let mut at = vec![usize::MAX; mk.graph.nodes.len()];
    for (k, n) in mk.order.seq.iter().enumerate() {
        at[*n as usize] = k;
    }
    for k in mk.order.unordered.iter().take(num(args, "--show", 0)) {
        let Some(i) = mk.graph.cell_of(*k) else {
            continue;
        };
        let c = mk.model.cells[i as usize];
        let around: Vec<String> = edges::FACES
            .iter()
            .enumerate()
            .map(|(f, d)| {
                let n = edges::add(c, *d);
                let ok = edges::click_mask(&mk.model, i) & (1 << f) != 0;
                let what = match mk.model.at(n) {
                    Some(j) => format!(
                        "{}{}",
                        mk.model.name(j),
                        if at[mk.graph.place[j as usize] as usize] < at[*k as usize] {
                            "(before)"
                        } else {
                            "(after)"
                        }
                    ),
                    None if mk.graph.no_temp.contains(&n) => "no_temp".into(),
                    None if mk.graph.soft_no_temp.contains(&n) => "soft".into(),
                    None => "air".into(),
                };
                format!("{f}{}{what}", if ok { "+" } else { "-" })
            })
            .collect();
        eprintln!(
            "  unordered (no click face, no temporary): {c:?} {} {around:?}",
            mk.model.name(i)
        );
    }
    if let Some(out) = opt(args, "--out") {
        std::fs::write(out, planfile::write(&mk.file)).map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(())
}

fn run_verify(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let (Some(f), Some(pf)) = (pos.first(), pos.get(1)) else {
        return Err("verify: blueprint plan".into());
    };
    let bp = read_bp(f)?;
    let text = std::fs::read_to_string(pf).map_err(|e| format!("{pf}: {e}"))?;
    let plan = planfile::read(&text)?;
    let model = edges::Model::new(&bp);
    let k = num(args, "--interleave", 0u64);
    let skew = args.iter().any(|a| a == "--skew");
    let mut fail = false;
    let show = num(args, "--show", 0usize);
    let faults_out = opt(args, "--faults-out").map(str::to_string);
    let mut report = |label: &str, r: &verify::Report, secs: f64| {
        println!("{}", verify::line(label, r, secs));
        let mut top: Vec<(&String, &usize)> = r.by_block.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        for (k, v) in top.iter().take(num(args, "--top", 25)) {
            println!("  FAULTS {v} {k}");
        }
        for l in r.first.iter().take(show) {
            eprintln!("  {l}");
        }
        if let Some(fo) = &faults_out {
            let mut t = String::from("area\tstep\tx\ty\tz\tkind\twanted\thas\tplaced_then\n");
            for l in &r.all {
                t.push_str(l);
                t.push('\n');
            }
            let _ = std::fs::write(format!("{fo}.{}.tsv", label.replace([' ', '='], "_")), t);
        }
        fail |= r.total() > 0;
    };
    let seq0 = verify::interleave(&plan, 0, None)?;
    if args.iter().any(|a| a == "--per-area") {
        // wall: profiling only
        let t = std::time::Instant::now();
        let only: Option<Vec<usize>> =
            opt(args, "--only").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect());
        let r = verify::per_area(
            &data_path(args),
            &model,
            &plan,
            &seq0,
            threads(args),
            only.as_deref(),
        )?;
        report("per-area", &r, t.elapsed().as_secs_f64());
    }
    if args.iter().any(|a| a == "--whole") || k > 0 {
        let d = Rc::new(forgeaip_sim::data::Data::from_file(&data_path(args))?);
        for s in 0..k.max(1) {
            let seq = if k == 0 {
                seq0.clone()
            } else {
                verify::interleave(
                    &plan,
                    s + 1,
                    skew.then_some((s % plan.areas.len().max(1) as u64) as u16),
                )?
            };
            // wall: profiling only
            let t = std::time::Instant::now();
            let r = verify::replay(d.clone(), &model, &plan, &seq, None, None);
            report(
                &format!("whole seed={}", if k == 0 { 0 } else { s + 1 }),
                &r,
                t.elapsed().as_secs_f64(),
            );
        }
    }
    if fail {
        return Err("faults".into());
    }
    Ok(())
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
