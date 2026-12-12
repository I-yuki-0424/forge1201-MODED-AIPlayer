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
            let pick = (0..n).map(|k| (rr + k) % n).find(|a| cand.contains(a)).unwrap_or(cand[0]);
            rr = (pick + 1) % n;
            pick
        } else {
            let wsum: u64 = cand.iter().map(|&a| if Some(a as u16) == skew { 2 } else { 1 }).sum();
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
            Some("redstone_torch" | "redstone_wall_torch" | "redstone_block" | "lever" | "observer") => 6,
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
    let derived: HashSet<Cell> = m.derived.keys().filter(|c| want.contains_key(*c)).copied().collect();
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
        if *f == Fault::Final && judge.is_some() && areas.get(c) != judge.as_ref() {
            continue;
        }
        *rep.faults.entry(format!("{f:?}")).or_default() += 1;
        *rep.per_area.entry(a).or_default() += 1;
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
) -> Result<Report, String> {
    let n = p.areas.len();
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
                    let a = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if a >= n {
                        break;
                    }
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
                    out.lock().unwrap_or_else(|e| e.into_inner()).absorb(&r);
                }
            });
        }
    });
    if let Some(e) = err.into_inner().unwrap_or(None) {
        return Err(e);
    }
    let mut r = out.into_inner().unwrap_or_default();
    r.steps = seq.len();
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
