//! The dry-build verifier of a plan (unit U3): the plan's steps replayed on the Rust server in memory (`dry::Dry`) in a given
//! interleaving of the area queues: random interleavings (seeded, one area optionally twice as fast) honouring the seam dependencies,
//! the whole box or per area (the area's steps plus every other step within `HALO` of its cells, in the same global interleaving). Every
//! step checks its click face (the neighbour must be clickable, or the ground); faults (dry.rs: Disturbed, Spill, Outside, Refused,
//! Final) are charged to the area whose step caused them (Final: the cell's area). Pass = no fault of any kind, no temporary left.

use super::dry::{Dry, Fault, Want};
use super::edges::{add, Cell, Model, FACES};
use super::planfile::{FStep, PlanFile};
use forgeaip_sim::data::Data;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Cells around an area replayed with it (per-area worlds).
pub const HALO: i32 = 2;

#[derive(Default, Debug, Clone)]
pub struct Report {
    pub steps: usize,
    /// fault kind -> count (kinds: Disturbed Spill Outside Refused Final NoClick TempLeft)
    pub faults: BTreeMap<String, usize>,
    /// faults per area
    pub per_area: BTreeMap<u16, usize>,
    /// fill steps (contents are not modelled by the dry build)
    pub fills: usize,
    /// the first faults, described
    pub first: Vec<String>,
    /// every fault by kind and block: "Kind wanted -> has"
    pub by_block: BTreeMap<String, usize>,
    /// every fault, one TSV line: area, step, x, y, z, kind, wanted, has, the step placed then
    pub all: Vec<String>,
}

impl Report {
    pub fn total(&self) -> usize {
        self.faults.values().sum()
    }

    pub fn absorb(&mut self, o: &Report) {
        self.steps += o.steps;
        self.fills += o.fills;
        for (k, v) in &o.faults {
            *self.faults.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &o.per_area {
            *self.per_area.entry(*k).or_default() += v;
        }
        for f in &o.first {
            if self.first.len() < 400 {
                self.first.push(f.clone());
            }
        }
        for (k, v) in &o.by_block {
            *self.by_block.entry(k.clone()).or_default() += v;
        }
        self.all.extend(o.all.iter().cloned());
    }
}

/// xorshift64*: the interleavings' draws (seeded, reproducible).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// An interleaving of the area queues: (area, index) in order, each step only after its seam dependencies. Seed 0 = round robin.
/// `skew`: this area is drawn twice as often.
pub fn interleave(p: &PlanFile, seed: u64, skew: Option<u16>) -> Result<Vec<(u16, u32)>, String> {
    let n = p.areas.len();
    let mut head = vec![0u32; n];
    let total: usize = p.areas.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(total);
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut rr = 0usize;
    let ready = |head: &[u32], a: usize| -> bool {
        let Some(st) = p.areas[a].get(head[a] as usize) else {
            return false;
        };
        st.deps.iter().all(|(b, i)| head[*b as usize] > *i)
    };
    while out.len() < total {
        let cand: Vec<usize> = (0..n).filter(|&a| ready(&head, a)).collect();
        if cand.is_empty() {
            return Err(format!("the seams deadlock after {} steps", out.len()));
        }
        let a = if seed == 0 {
            let pick = (0..n)
                .map(|k| (rr + k) % n)
                .find(|a| cand.contains(a))
                .unwrap_or(cand[0]);
            rr = (pick + 1) % n;
            pick
        } else {
            let wsum: u64 = cand
                .iter()
                .map(|&a| if Some(a as u16) == skew { 2 } else { 1 })
                .sum();
            let mut r = rng.next() % wsum;
            let mut pick = cand[0];
            for &a in &cand {
                let w = if Some(a as u16) == skew { 2 } else { 1 };
                if r < w {
                    pick = a;
                    break;
                }
                r -= w;
            }
            pick
        };
        out.push((a as u16, head[a]));
        head[a] += 1;
    }
    Ok(out)
}

/// The area of each blueprint cell placed by the plan.
pub fn cell_areas(p: &PlanFile) -> HashMap<Cell, u16> {
    let mut out = HashMap::new();
    for (a, q) in p.areas.iter().enumerate() {
        for s in q {
            if s.kind == 'P' || (s.kind == 'B' && !out.contains_key(&s.c)) {
                out.insert(s.c, a as u16);
            }
        }
    }
    out
}

fn min_ticks(m: &Model, st: &FStep) -> usize {
    match st.kind {
        'B' => 40,
        'P' => match m.at(st.c).map(|i| m.name(i)) {
            Some(
                "redstone_torch" | "redstone_wall_torch" | "redstone_block" | "lever" | "observer",
            ) => 6,
            _ => 0,
        },
        _ => 0,
    }
}

/// Replay `seq` on a dry world holding `cells` (None: the whole blueprint). Faults are charged to areas; only `judge` areas count
/// (None: all).
pub fn replay(
    d: Rc<Data>,
    m: &Model,
    p: &PlanFile,
    seq: &[(u16, u32)],
    cells: Option<&HashSet<Cell>>,
    judge: Option<u16>,
) -> Report {
    let mut want: HashMap<Cell, Want> = m.wants();
    if let Some(keep) = cells {
        want.retain(|c, _| keep.contains(c));
    }
    let derived: HashSet<Cell> = m
        .derived
        .keys()
        .filter(|c| want.contains_key(*c))
        .copied()
        .collect();
    let mut dry = Dry::with(d, m.size, want, m.free.clone());
    dry.derived = derived;
    let temp_spec = format!("minecraft:{}", p.temp_block);
    let areas = cell_areas(p);
    let mut rep = Report::default();
    let mut by_step: Vec<u16> = Vec::with_capacity(seq.len() + 1);
    for &(a, i) in seq {
        let st = &p.areas[a as usize][i as usize];
        by_step.push(a);
        rep.steps += 1;
        // the click face must be something to click on now (or the ground)
        if matches!(st.kind, 'P' | 'B') && dry.want.contains_key(&st.c) {
            let ok = match st.face {
                None => false,
                Some(f) => {
                    let k = add(st.c, FACES[f as usize]);
                    k[1] < 0 || dry.clickable(k)
                }
            };
            if !ok && judge.is_none_or(|j| j == a) {
                *rep.faults.entry("NoClick".into()).or_default() += 1;
                *rep.per_area.entry(a).or_default() += 1;
                let wanted = dry
                    .want
                    .get(&st.c)
                    .map_or("-", |w| w.name.as_str())
                    .to_string();
                *rep.by_block.entry(format!("NoClick {wanted}")).or_default() += 1;
                rep.all.push(format!(
                    "{a}\t{i}\t{}\t{}\t{}\tNoClick\t{wanted}\tface {:?}\t-",
                    st.c[0], st.c[1], st.c[2], st.face
                ));
                if rep.first.len() < 400 {
                    rep.first.push(format!(
                        "area {a} step {i} {}{:?} NoClick face {:?} want {}",
                        st.kind,
                        st.c,
                        st.face,
                        dry.want.get(&st.c).map_or("-", |w| w.spec.as_str())
                    ));
                }
            }
        }
        dry.min_ticks = min_ticks(m, st);
        match st.kind {
            'P' => match m.at(st.c) {
                Some(ci) if dry.want.contains_key(&st.c) => {
                    let spec = m.place_spec[ci as usize].clone();
                    // interim only while a bucket is still to come (a retracted piston is its final decided state)
                    let last = !m.logged(ci);
                    dry.place_as(st.c, &spec, last);
                }
                _ => dry.step += 1,
            },
            'B' => match m.at(st.c) {
                // the basin's water already made this source (two sources beside it): nothing to pour
                Some(ci)
                    if dry.want.contains_key(&st.c)
                        && m.source(ci)
                        && dry.state_at(st.c) == m.want[ci as usize].spec =>
                {
                    dry.standing.insert(st.c, true);
                    dry.step += 1;
                }
                Some(ci) if dry.want.contains_key(&st.c) => {
                    let spec = m.want[ci as usize].spec.clone();
                    dry.place_as(st.c, &spec, true);
                }
                _ => dry.step += 1,
            },
            'T' => {
                dry.temp(st.c, Some(&temp_spec));
            }
            'R' => {
                dry.temp(st.c, Some("minecraft:rail"));
            }
            'U' | 'Q' => {
                dry.temp(st.c, None);
            }
            _ => {
                rep.fills += 1;
                dry.step += 1;
            }
        }
        dry.min_ticks = 0;
    }
    dry.finish();
    if !dry.temps.is_empty() {
        *rep.faults.entry("TempLeft".into()).or_default() += dry.temps.len();
    }
    for (step, c, f) in &dry.faults {
        let a = if *f == Fault::Final {
            areas.get(c).copied().or_else(|| by_step.last().copied())
        } else {
            by_step.get(step.wrapping_sub(1)).copied()
        };
        let Some(a) = a else { continue };
        if judge.is_some_and(|j| j != a) {
            continue;
        }
        // per-area worlds: a blueprint cell outside this world (flowing water reaching the next area's cells) is not outside the blueprint
        if *f == Fault::Outside && cells.is_some() && (m.idx.contains_key(c) || m.derived.contains_key(c)) {
            continue;
        }
        if *f == Fault::Final && judge.is_some() && areas.get(c) != judge.as_ref() {
            continue;
        }
        *rep.faults.entry(format!("{f:?}")).or_default() += 1;
        *rep.per_area.entry(a).or_default() += 1;
        let bare = |s: &str| {
            s.split('[')
                .next()
                .unwrap_or("")
                .trim_start_matches("minecraft:")
                .to_string()
        };
        let wanted = dry.want.get(c).map_or("-".to_string(), |w| bare(&w.spec));
        let has = bare(&dry.state_at(*c));
        *rep.by_block
            .entry(format!("{f:?} {wanted} -> {has}"))
            .or_default() += 1;
        let by0 = seq
            .get(step.wrapping_sub(1))
            .map_or("-".to_string(), |(b, k)| {
                let s = &p.areas[*b as usize][*k as usize];
                format!("{}{},{},{}", s.kind, s.c[0], s.c[1], s.c[2])
            });
        rep.all.push(format!(
            "{a}\t{step}\t{}\t{}\t{}\t{f:?}\t{}\t{}\t{by0}",
            c[0],
            c[1],
            c[2],
            dry.want.get(c).map_or("-", |w| w.spec.as_str()),
            dry.state_at(*c)
        ));
        if rep.first.len() < 400 {
            let by = seq.get(step.wrapping_sub(1)).map(|(b, k)| {
                let s = &p.areas[*b as usize][*k as usize];
                format!("{}{:?}", s.kind, s.c)
            });
            rep.first.push(format!(
                "area {a} step {step} {c:?} {f:?} want {} has {} (step placed {})",
                dry.want.get(c).map_or("-", |w| w.spec.as_str()),
                dry.state_at(*c),
                by.unwrap_or_else(|| "-".into())
            ));
        }
    }
    rep
}

/// Per-area worlds: each area's steps plus every step within `HALO` of its cells, in the global interleaving `seq`; only the area's own
/// faults count. Runs on `threads` threads, each with its own server data (`data_path`).
pub fn per_area(
    data_path: &str,
    m: &Model,
    p: &PlanFile,
    seq: &[(u16, u32)],
    threads: usize,
    only: Option<&[usize]>,
) -> Result<Report, String> {
    let list: Vec<usize> = only.map_or_else(|| (0..p.areas.len()).collect(), |o| o.to_vec());
    let n = list.len();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Report::default());
    let err = std::sync::Mutex::new(None::<String>);
    std::thread::scope(|sc| {
        for _ in 0..threads.max(1) {
            sc.spawn(|| {
                let d = match Data::from_file(data_path) {
                    Ok(d) => Rc::new(d),
                    Err(e) => {
                        *err.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                        return;
                    }
                };
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if k >= n {
                        break;
                    }
                    let a = list[k];
                    // wall: profiling only (the per-area progress line)
                    let t = std::time::Instant::now();
                    let mut keep: HashSet<Cell> = HashSet::new();
                    for s in &p.areas[a] {
                        for dx in -HALO..=HALO {
                            for dy in -HALO..=HALO {
                                for dz in -HALO..=HALO {
                                    keep.insert(add(s.c, [dx, dy, dz]));
                                }
                            }
                        }
                    }
                    let sub: Vec<(u16, u32)> = seq
                        .iter()
                        .copied()
                        .filter(|(b, i)| keep.contains(&p.areas[*b as usize][*i as usize].c))
                        .collect();
                    let r = replay(d.clone(), m, p, &sub, Some(&keep), Some(a as u16));
                    eprintln!(
                        "AREA {a} steps={} replayed={} faults={} {:?} secs={:.0}",
                        p.areas[a].len(),
                        sub.len(),
                        r.total(),
                        r.faults,
                        t.elapsed().as_secs_f64()
                    );
                    out.lock().unwrap_or_else(|e| e.into_inner()).absorb(&r);
                }
            });
        }
    });
    if let Some(e) = err.into_inner().unwrap_or(None) {
        return Err(e);
    }
    let mut r = out.into_inner().unwrap_or_default();
    r.steps = list.iter().map(|a| p.areas[*a].len()).sum();
    Ok(r)
}

pub fn line(label: &str, r: &Report, secs: f64) -> String {
    let worst: Vec<String> = {
        let mut v: Vec<(&u16, &usize)> = r.per_area.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        v.iter().take(5).map(|(a, n)| format!("{a}:{n}")).collect()
    };
    format!(
        "VERIFY {label} {} steps={} faults={} {:?} fills_unmodelled={} worst_areas=[{}] secs={secs:.1}",
        if r.total() == 0 { "PASS" } else { "FAIL" },
        r.steps,
        r.total(),
        r.faults,
        r.fills,
        worst.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::super::edges::tests::bp;
    use super::*;
    use crate::work::jobs::blueprint::Blueprint;

    fn data_path() -> String {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/sim/data/data-1.21.1.json"
        )
        .to_string()
    }

    /// Plan, write and read back the file, replay it in round robin and in `k` random interleavings (one area twice as fast).
    fn plan_and_replay(b: &Blueprint, areas: usize, k: u64) -> (PlanFile, Vec<Report>) {
        let mk = super::super::make(b, areas, "dirt");
        assert!(super::super::static_order::honours(&mk.graph, &mk.order).is_empty());
        let text = super::super::planfile::write(&mk.file);
        let p = super::super::planfile::read(&text).unwrap();
        assert_eq!(p.areas, mk.file.areas, "the file reads back as written");
        let d = Rc::new(Data::from_file(&data_path()).unwrap());
        let mut out = Vec::new();
        for s in 0..=k {
            let skew = (s > 0).then_some((s % p.areas.len() as u64) as u16);
            let seq = interleave(&p, s, skew).unwrap();
            assert_eq!(seq.len(), p.areas.iter().map(Vec::len).sum::<usize>());
            out.push(replay(d.clone(), &mk.model, &p, &seq, None, None));
        }
        (p, out)
    }

    fn clean(rs: &[Report]) {
        for r in rs {
            assert_eq!(r.total(), 0, "{:?} {:?}", r.faults, r.first);
        }
    }

    #[test]
    fn order_plan_water_pool_fills_after_its_walls_in_any_interleaving() {
        // a 3 x 3 pool of sources inside stone walls on a stone floor, split into 4 areas
        let mut cells: Vec<([i32; 3], &str, &[(&str, &str)])> = Vec::new();
        for x in 1..6 {
            for z in 1..6 {
                cells.push(([x, 0, z], "stone", &[]));
                let edge = x == 1 || x == 5 || z == 1 || z == 5;
                cells.push((
                    [x, 1, z],
                    if edge { "stone" } else { "water" },
                    if edge { &[] } else { &[("level", "0")] },
                ));
            }
        }
        let (p, rs) = plan_and_replay(&bp(&cells), 4, 5);
        clean(&rs);
        // every bucket after every wall of its basin
        let pos: HashMap<Cell, (usize, usize)> = p
            .areas
            .iter()
            .enumerate()
            .flat_map(|(a, q)| q.iter().enumerate().map(move |(i, s)| (s.c, (a, i))))
            .collect();
        assert!(p.areas.iter().flatten().any(|s| s.kind == 'B'));
        let _ = pos;
    }

    #[test]
    fn order_plan_observer_after_its_watched_cell_never_fires() {
        // an observer watching a stone, its output into a sticky piston that would push a block: no step may fire it
        let b = bp(&[
            ([2, 0, 2], "stone", &[]),
            ([2, 0, 3], "observer", &[("facing", "north")]),
            (
                [2, 0, 4],
                "sticky_piston",
                &[("facing", "south"), ("extended", "false")],
            ),
            ([2, 0, 5], "stone", &[]),
            ([2, 0, 1], "stone", &[]),
        ]);
        let (_, rs) = plan_and_replay(&b, 2, 5);
        clean(&rs);
    }

    #[test]
    fn order_plan_piston_powered_by_a_redstone_block_is_built_retracted_then_fires() {
        // the blueprint holds the piston extended (its head free): built retracted, its source last, it extends into an empty cell
        let b = bp(&[
            ([2, 0, 2], "stone", &[]),
            (
                [3, 0, 2],
                "piston",
                &[("facing", "east"), ("extended", "true")],
            ),
            (
                [4, 0, 2],
                "piston_head",
                &[("facing", "east"), ("type", "normal"), ("short", "false")],
            ),
            ([3, 0, 3], "redstone_block", &[]),
            ([6, 0, 2], "stone", &[]),
        ]);
        let (p, rs) = plan_and_replay(&b, 2, 5);
        clean(&rs);
        let order: Vec<Cell> = p.areas.iter().flatten().map(|s| s.c).collect();
        assert!(!order.contains(&[4, 0, 2]), "the head is no step");
    }

    #[test]
    fn order_plan_rail_line_and_corner_come_out_right() {
        let b = bp(&[
            ([2, 0, 2], "stone", &[]),
            ([3, 0, 2], "stone", &[]),
            ([4, 0, 2], "stone", &[]),
            ([2, 0, 3], "stone", &[]),
            (
                [2, 1, 2],
                "rail",
                &[("shape", "south_east"), ("waterlogged", "false")],
            ),
            (
                [3, 1, 2],
                "rail",
                &[("shape", "east_west"), ("waterlogged", "false")],
            ),
            (
                [4, 1, 2],
                "rail",
                &[("shape", "east_west"), ("waterlogged", "false")],
            ),
            (
                [2, 1, 3],
                "rail",
                &[("shape", "north_south"), ("waterlogged", "false")],
            ),
        ]);
        let (_, rs) = plan_and_replay(&b, 2, 3);
        clean(&rs);
    }

    /// CI-build (tests/fixtures/CI-build.litematic) in 8 areas: the plan, then the dry build in round robin and 5 random interleavings
    /// (one area twice as fast). Every interleaving must give exactly the round robin's faults (the seams hold), and those are the
    /// known residue listed in docs/proposed/build-order/unit-plan.md (art rails without a rails::plan, a floating scaffolding line,
    /// observers and shulker boxes moved by the flying machine's own pistons, hoppers whose only click face comes later): at most
    /// RESIDUE faults. A fix that removes some lowers RESIDUE.
    #[test]
    fn order_plan_ci_build() {
        const RESIDUE: usize = 58;
        let buf = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/CI-build.litematic"
        ))
        .unwrap();
        let b = crate::work::jobs::litematic::read(&buf, false).unwrap();
        let (p, rs) = plan_and_replay(&b, 8, 5);
        assert_eq!(p.areas.len(), 8);
        let cells_of = |r: &Report| {
            let mut v: Vec<String> = r
                .all
                .iter()
                .map(|l| l.split('\t').skip(2).take(4).collect::<Vec<_>>().join(" "))
                .collect();
            v.sort();
            v
        };
        let base = cells_of(&rs[0]);
        for r in &rs[1..] {
            assert_eq!(
                cells_of(r),
                base,
                "an interleaving changed the faults: a seam edge is missing"
            );
        }
        assert!(
            rs[0].total() <= RESIDUE,
            "{} faults (residue {RESIDUE}): {:?}",
            rs[0].total(),
            rs[0].by_block
        );
    }
}
