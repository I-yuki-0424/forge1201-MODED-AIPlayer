//! The plan file (`aipbot sequence static --out`), version 1: per area an ordered queue of steps, each with its click face and the other
//! areas' queue positions it waits for. Text, one step per line, so a 300k-cell plan is a few MB and diffs read well.
//!
//! ```text
//! AIPORDER 1
//! size <sx> <sy> <sz>                   blueprint box; cells are blueprint coordinates (x, y, z), y 0 = the layer on the ground
//! summary cells=<N> areas=<A> steps=<S> temps=<T> unordered=<U> seam=<K>
//! temp_block <name>                     what a temporary block (T/U) is made of; temporary rails (R/Q) are minecraft:rail
//! area <a> <n> <x0> <z0> <x1> <z1>      then the area's n steps in order (its footprint box, inclusive)
//! <K> <x> <y> <z> <face> [<b>:<i>,...]  K: P place (a waterlogged block without its water), B bucket (a fluid source, or the water of
//!                                       a waterlogged block), F fill (the blueprint's items into the container), T temporary block,
//!                                       U remove it, R temporary rail, Q remove it.
//!                                       face: the FACES index (0 down 1 up 2 north 3 south 4 west 5 east) from the cell toward the
//!                                       block it is clicked on (0 on the bottom layer = the ground), '-' none (fill, removals,
//!                                       a cell placed without a click: `unordered`).
//!                                       b:i: this step waits until area b has done its steps 0..=i (cross-area dependencies only;
//!                                       inside an area the queue order is the order).
//! end
//! ```
//! Lines starting with '#' are comments. A reader must reject another version.

use super::areas::Areas;
use super::edges::{Cell, Graph, Model, Step};
use super::static_order::{Click, Order};
use std::fmt::Write as _;

pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct FStep {
    pub kind: char,
    pub c: Cell,
    pub face: Option<u8>,
    pub deps: Vec<(u16, u32)>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanFile {
    pub size: [i32; 3],
    pub temp_block: String,
    pub summary: String,
    pub areas: Vec<Vec<FStep>>,
}

pub fn steps_of(m: &Model, g: &Graph, o: &Order, a: &Areas) -> Vec<Vec<FStep>> {
    a.queues
        .iter()
        .map(|q| {
            q.iter()
                .map(|&s| {
                    let (kind, c) = match g.nodes[s as usize] {
                        Step::Place(i) => ('P', m.cells[i as usize]),
                        Step::Bucket(i) => ('B', m.cells[i as usize]),
                        Step::Fill(i) => ('F', m.cells[i as usize]),
                        Step::Temp(c, rail) => (if rail { 'R' } else { 'T' }, c),
                        Step::Untemp(c, rail) => (if rail { 'Q' } else { 'U' }, c),
                        Step::Gate => ('G', [0, 0, 0]),
                    };
                    let face = match o.click.get(s as usize) {
                        Some(Click::Face(f)) => Some(*f),
                        _ => None,
                    };
                    FStep {
                        kind,
                        c,
                        face,
                        deps: a.deps[s as usize].clone(),
                    }
                })
                .collect()
        })
        .collect()
}

pub fn write(p: &PlanFile) -> String {
    let mut s = String::with_capacity(p.areas.iter().map(Vec::len).sum::<usize>() * 20 + 256);
    let _ = writeln!(s, "AIPORDER {VERSION}");
    let _ = writeln!(s, "size {} {} {}", p.size[0], p.size[1], p.size[2]);
    let _ = writeln!(s, "summary {}", p.summary);
    let _ = writeln!(s, "temp_block {}", p.temp_block);
    for (k, q) in p.areas.iter().enumerate() {
        let (mut x0, mut z0, mut x1, mut z1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for st in q {
            x0 = x0.min(st.c[0]);
            z0 = z0.min(st.c[2]);
            x1 = x1.max(st.c[0]);
            z1 = z1.max(st.c[2]);
        }
        let _ = writeln!(s, "area {k} {} {x0} {z0} {x1} {z1}", q.len());
        for st in q {
            let f = st.face.map_or("-".to_string(), |f| f.to_string());
            let _ = write!(s, "{} {} {} {} {f}", st.kind, st.c[0], st.c[1], st.c[2]);
            if !st.deps.is_empty() {
                let d: Vec<String> = st.deps.iter().map(|(b, i)| format!("{b}:{i}")).collect();
                let _ = write!(s, " {}", d.join(","));
            }
            s.push('\n');
        }
    }
    s.push_str("end\n");
    s
}

pub fn read(text: &str) -> Result<PlanFile, String> {
    let mut p = PlanFile::default();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    match lines.next() {
        Some(l) if l == format!("AIPORDER {VERSION}") => {}
        other => return Err(format!("not an AIPORDER {VERSION} file: {other:?}")),
    }
    let mut ended = false;
    for l in lines {
        let w: Vec<&str> = l.split_whitespace().collect();
        let num = |k: usize| -> Result<i32, String> {
            w.get(k)
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("bad line: {l}"))
        };
        match w.first().copied() {
            Some("size") => p.size = [num(1)?, num(2)?, num(3)?],
            Some("summary") => p.summary = w[1..].join(" "),
            Some("temp_block") => p.temp_block = w.get(1).unwrap_or(&"dirt").to_string(),
            Some("area") => p.areas.push(Vec::new()),
            Some("end") => ended = true,
            Some(k) if k.len() == 1 => {
                let kind = k.chars().next().unwrap_or('?');
                let face = match w.get(4) {
                    Some(&"-") | None => None,
                    Some(f) => Some(f.parse::<u8>().map_err(|_| format!("bad face: {l}"))?),
                };
                let mut deps = Vec::new();
                if let Some(d) = w.get(5) {
                    for x in d.split(',') {
                        let (b, i) = x.split_once(':').ok_or_else(|| format!("bad dep: {l}"))?;
                        deps.push((
                            b.parse().map_err(|_| format!("bad dep: {l}"))?,
                            i.parse().map_err(|_| format!("bad dep: {l}"))?,
                        ));
                    }
                }
                let q = p.areas.last_mut().ok_or("a step before any area")?;
                q.push(FStep {
                    kind,
                    c: [num(1)?, num(2)?, num(3)?],
                    face,
                    deps,
                });
            }
            _ => return Err(format!("bad line: {l}")),
        }
    }
    if !ended {
        return Err("plan file cut off (no `end`)".into());
    }
    Ok(p)
}
