//! src/work/builder/costsim.js: the cost model of a build for the order expert: walk a plan with the live station chooser on a virtual
//! world (one simulated bot per area) and add up bot time and temporary blocks. Pure and deterministic. `simulate` also returns the trace of
//! its station choices (the L3 fixtures compare it call by call).

use super::gate::{cell_ready, ready_local, right};
use super::plan::Plan;
use super::stations::{choose_station, Choose, Diag, SKind, SView, Station};
use super::{Key, VWorld, View, P3};
use std::collections::HashSet;

/// What `simulate` returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub time: f64,
    pub span: f64,
    pub temps: f64,
    pub stations: u32,
    pub placed: u32,
    pub failed: u32,
    pub climb: f64,
    pub seeds: usize,
    pub per_zone: Vec<f64>,
}

/// One station choice of the walk: where the bot stood, the cells it asked for, the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub from: P3,
    pub todo: Vec<usize>,
    pub got: Option<Station>,
}

/// `simulate(plan, {zonesOnly, maxPass})`.
pub fn simulate(
    plan: &Plan,
    zones_only: Option<&[usize]>,
    max_pass: usize,
    trace: Option<&mut Vec<Call>>,
) -> Cost {
    let o = plan.origin;
    let mut w = VWorld::new(o[1] - 1, true);
    simulate_on(
        plan,
        &mut w,
        zones_only,
        max_pass,
        [o[0], o[1], o[2] - 4],
        true,
        trace,
    )
}

/// The walk on a given virtual world (costsim's, or test_build_plan_pure.js's with `per_zone` false: every unit in one pass list, one bot).
pub fn simulate_on(
    plan: &Plan,
    w: &mut VWorld,
    zones_only: Option<&[usize]>,
    max_pass: usize,
    start: P3,
    per_zone: bool,
    mut trace: Option<&mut Vec<Call>>,
) -> Cost {
    let mut res = Cost {
        seeds: plan.cells.iter().filter(|c| c.seed).count(),
        ..Cost::default()
    };
    let ranges: Vec<(usize, [usize; 2])> = if per_zone {
        (0..plan.zones_n)
            .filter(|z| zones_only.is_none_or(|zs| zs.contains(z)))
            .map(|z| (z, plan.zone_units[z]))
            .collect()
    } else {
        vec![(0, [0, plan.units.len()])]
    };
    let ok = |w: &mut dyn View, c: &super::cells::Cell, local: &HashSet<Key>| {
        ready_local(plan, c, w, local)
    };
    for (_, [a, b]) in ranges {
        let mut feet = start;
        let mut t = 0.0f64;
        for pass in 0..max_pass {
            let mut progress = 0u32;
            for u in a..b {
                for _round in 0..12 {
                    let unit = &plan.units[u];
                    let ready = unit.iter().any(|&i| {
                        !right(&plan.cells[i], w) && cell_ready(plan, None, &plan.cells[i], w)
                    });
                    if !ready {
                        break;
                    }
                    let todo: Vec<usize> = unit
                        .iter()
                        .copied()
                        .filter(|&i| !right(&plan.cells[i], w))
                        .collect();
                    let s = {
                        let mut view = SView::new(w, &plan.cell_set);
                        let ch = Choose {
                            from: Some(feet),
                            ok: Some(&ok),
                            ..Choose::default()
                        };
                        choose_station(&mut view, plan, &todo, &ch, &mut Diag::default())
                    };
                    if let Some(tr) = trace.as_deref_mut() {
                        tr.push(Call {
                            from: feet,
                            todo: todo.clone(),
                            got: s.clone(),
                        });
                    }
                    let Some(s) = s else {
                        if pass == max_pass - 1 {
                            res.failed += 1;
                        }
                        break;
                    };
                    let flat = ((s.s[0] - feet[0]).abs() + (s.s[2] - feet[2]).abs()) as f64;
                    let dy = (s.s[1] - feet[1]).abs() as f64;
                    let here = flat + dy == 0.0;
                    if !here {
                        if s.kind == SKind::Native {
                            t += 20.0 + 2.5 * flat + 5.0 * dy;
                        } else {
                            let by = s.base.map_or(0, |b| b[1]);
                            let lv = ((s.s[1] - 1 - by) as f64).max(0.0);
                            let climb = 40.0 + 26.0 * lv + flat;
                            let br = s
                                .bridge
                                .map_or(f64::INFINITY, |b| 45.0 + 20.0 * b.g as f64 + flat);
                            if br < climb {
                                t += br;
                                res.temps += s.bridge.map_or(0.0, |b| b.g as f64);
                            } else {
                                t += climb;
                                res.temps += lv + 1.0;
                                res.climb += lv;
                            }
                        }
                    } else if s.kind == SKind::Pillar {
                        res.temps += 1.0;
                    }
                    t += 12.0 * s.serves.len() as f64;
                    res.stations += 1;
                    res.placed += s.serves.len() as u32;
                    progress += s.serves.len() as u32;
                    for sv in &s.serves {
                        if sv.temp.is_some() {
                            res.temps += 1.0;
                            t += 24.0;
                        }
                        let c = &plan.cells[sv.cell];
                        if c.waterlog {
                            w.waterlog(c.p);
                        } else {
                            let pr: Vec<(String, String)> = c
                                .props
                                .iter()
                                .filter(|e| e.0 != "waterlogged")
                                .cloned()
                                .collect();
                            w.set(c.p, &c.block, &pr);
                        }
                    }
                    feet = s.s;
                }
            }
            if progress == 0 {
                break;
            }
        }
        res.per_zone.push(t.round());
        res.time += t;
        res.span = res.span.max(t);
    }
    res
}
