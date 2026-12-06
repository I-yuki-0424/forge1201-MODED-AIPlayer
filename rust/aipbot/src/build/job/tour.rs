//! (TASK-092, A1) Per-area tours: the crew's work cut into areas balanced by estimated work, one bot per area for the whole place stage.
//!
//! The measured bottleneck of a tall build (CI-build, docs/proposed/BUILD-ORDER-v1.md 7-8) is travel: walking up and down was about
//! 60 % of all bot time because each claim chose the best batch anywhere, so a bot that had climbed to the machinery took a low cell next
//! and climbed again. An area here is three-dimensional: the blueprint's height bands (`bands_of`, merged until each carries enough work)
//! get bots in proportion to their work (D'Hondt), and each band is cut (k-d, at the weighted median of the longer side) into as many
//! columns of the ground plan as it has bots. A bot keeps its area; it claims there first, fetches what its area needs in one supply trip
//! (`sector_needs`), and helps elsewhere only when its area has nothing ready. When its area is empty it moves to the area with the most
//! work left per bot. A2 (temporary blocks owned and removed per area) builds on `Tours::of`.
//!
//! `TOURS=0` switches it off (the claim loop's horizontal sectors, as before).

use super::BuildJob;
use crate::build::ledger::Cell;
use crate::build::task::{Kind, Stage};
use crate::work::ordmap::OrdMap;

/// Tours on unless `TOURS=0`.
pub fn tours_on() -> bool {
    std::env::var("TOURS").map_or(true, |v| v != "0")
}

/// One area: an inclusive box and the work it held when it was cut.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub x0: i32,
    pub x1: i32,
    pub y0: i32,
    pub y1: i32,
    pub z0: i32,
    pub z1: i32,
    pub work: f64,
}

impl Area {
    pub fn has(&self, x: i32, y: i32, z: i32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1 && z >= self.z0 && z <= self.z1
    }
    /// Does the box [x0, x0 + g) x [y0, y0 + g) x [z0, z0 + g) overlap the area?
    pub fn meets(&self, x0: i32, y0: i32, z0: i32, g: i32) -> bool {
        x0 + g > self.x0
            && x0 <= self.x1
            && y0 + g > self.y0
            && y0 <= self.y1
            && z0 + g > self.z0
            && z0 <= self.z1
    }
}

/// The crew's areas and who works where.
#[derive(Clone, Debug, Default)]
pub struct Tours {
    pub areas: Vec<Area>,
    /// bot -> area index
    pub of: OrdMap<String, usize>,
    /// the crew size the areas were cut for
    pub n: usize,
    /// bot -> when its area was last checked for work left
    pub checked: OrdMap<String, f64>,
    /// bot -> since when its claims have found nothing ready (reset by a work claim)
    pub idle_since: OrdMap<String, f64>,
    /// bot -> when it was last sent for its area's supply (one trip per tour: not again within `TOUR_NEED_MS`)
    pub need_at: OrdMap<String, f64>,
    /// bot -> when its claim last found nothing in its area or at its height: it waits there (no walk to the bench)
    pub waiting: OrdMap<String, f64>,
    /// when the crew's "why not ready" was last said (once a minute)
    pub diag_at: f64,
}

/// A bot helps outside its area only with cells at most this far above or below its feet.
pub const TOUR_HELP_DY: i32 = 6;

/// A bot that found nothing ready this long moves to the area with the most ready cells per bot ...
pub const TOUR_IDLE_MS: f64 = 20000.0;
/// ... when that area has at least this many ready place cells per bot (itself counted).
pub const TOUR_IDLE_READY: f64 = 4.0;

/// A bot is sent for its area's supply at most this often.
pub const TOUR_NEED_MS: f64 = 60000.0;

/// The cells one tour carries for: the area's lowest place tasks first (`TOUR_CELLS`, default 128).
pub fn tour_cells() -> usize {
    std::env::var("TOUR_CELLS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(128)
}

/// The tour's cells out of an area's place cells: the lowest `n` (then x, z), the order the layers are built in.
pub fn tour_take(mut cells: Vec<Cell>, n: usize) -> Vec<Cell> {
    cells.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)).then(a.2.cmp(&b.2)));
    cells.truncate(n);
    cells
}

/// The work a task stands for when areas are cut (as `plan_sectors`).
pub fn work_of(k: Kind) -> f64 {
    match k {
        Kind::Place | Kind::Fix => 1.0,
        Kind::Clear => 0.25,
        _ => 0.0,
    }
}

/// Bands (absolute y, ascending) with their work merged until at most `n` remain and none holds less than half of an even share:
/// the smallest joins its lighter neighbour.
pub fn tour_merge_bands(bands: &[(i32, i32)], work: &[f64], n: usize) -> Vec<((i32, i32), f64)> {
    let mut v: Vec<((i32, i32), f64)> = bands.iter().copied().zip(work.iter().copied()).collect();
    let total: f64 = work.iter().sum();
    let n = n.max(1);
    let floor = total / (2.0 * n as f64);
    while v.len() > 1 {
        let (i, w) = v
            .iter()
            .enumerate()
            .map(|(i, e)| (i, e.1))
            .fold((0, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        if v.len() <= n && w >= floor {
            break;
        }
        let j = if i == 0 {
            1
        } else if i + 1 == v.len() || v[i - 1].1 <= v[i + 1].1 {
            i - 1
        } else {
            i + 1
        };
        let (a, b) = (i.min(j), i.max(j));
        let m = (
            (v[a].0 .0.min(v[b].0 .0), v[a].0 .1.max(v[b].0 .1)),
            v[a].1 + v[b].1,
        );
        v[a] = m;
        v.remove(b);
    }
    v
}

/// Bots per band: one each, the rest by the largest work per bot (D'Hondt); fewer bots than bands gives the heaviest bands one each.
pub fn tour_allot(work: &[f64], n: usize) -> Vec<usize> {
    let mut k = vec![0usize; work.len()];
    if work.is_empty() {
        return k;
    }
    let mut order: Vec<usize> = (0..work.len()).collect();
    order.sort_by(|&a, &b| work[b].total_cmp(&work[a]).then(a.cmp(&b)));
    for &i in order.iter().take(n) {
        k[i] = 1;
    }
    let mut left = n.saturating_sub(work.len());
    while left > 0 {
        let mut best = 0;
        for i in 1..work.len() {
            if work[i] / k[i].max(1) as f64 > work[best] / k[best].max(1) as f64 {
                best = i;
            }
        }
        k[best] += 1;
        left -= 1;
    }
    k
}

/// Cut the ground plan of one band into `k` areas of about equal work: k-d, the longer side at the weighted median.
/// `cells` = (x, z, work).
#[allow(clippy::too_many_arguments)]
pub fn tour_cut(
    cells: &mut [(i32, i32, f64)],
    k: usize,
    x0: i32,
    x1: i32,
    z0: i32,
    z1: i32,
    y: (i32, i32),
    out: &mut Vec<Area>,
) {
    let total: f64 = cells.iter().map(|c| c.2).sum();
    let one = |out: &mut Vec<Area>| {
        out.push(Area {
            x0,
            x1,
            y0: y.0,
            y1: y.1,
            z0,
            z1,
            work: total,
        })
    };
    if k <= 1 || cells.len() <= 1 {
        one(out);
        return;
    }
    let k1 = k / 2;
    let target = total * k1 as f64 / k as f64;
    let along_x = x1 - x0 >= z1 - z0;
    for axis_x in [along_x, !along_x] {
        let at = |c: &(i32, i32, f64)| if axis_x { c.0 } else { c.1 };
        cells.sort_by(|a, b| at(a).cmp(&at(b)).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
        let mut acc = 0.0;
        let mut s = at(&cells[0]);
        for c in cells.iter() {
            acc += c.2;
            s = at(c);
            if acc >= target {
                break;
            }
        }
        // the cut lies after coordinate s; nothing beyond it means this axis cannot split
        let hi = if axis_x { x1 } else { z1 };
        let n_left = cells.iter().filter(|c| at(c) <= s).count();
        if n_left == 0 || n_left == cells.len() || s >= hi {
            continue;
        }
        let (l, r) = cells.split_at_mut(n_left);
        if axis_x {
            tour_cut(l, k1, x0, s, z0, z1, y, out);
            tour_cut(r, k - k1, s + 1, x1, z0, z1, y, out);
        } else {
            tour_cut(l, k1, x0, x1, z0, s, y, out);
            tour_cut(r, k - k1, x0, x1, s + 1, z1, y, out);
        }
        return;
    }
    one(out);
}

/// The areas of a box (x, z inclusive ranges) for `n` bots from the work cells and the blueprint's height bands.
pub fn tour_split(
    cells: &[(Cell, f64)],
    bands: &[(i32, i32)],
    xr: (i32, i32),
    zr: (i32, i32),
    n: usize,
) -> Vec<Area> {
    let n = n.max(1);
    let bands: Vec<(i32, i32)> = if bands.is_empty() {
        let lo = cells.iter().map(|c| c.0 .1).min().unwrap_or(0);
        let hi = cells.iter().map(|c| c.0 .1).max().unwrap_or(0);
        vec![(lo, hi)]
    } else {
        bands.to_vec()
    };
    let band_of = |y: i32| -> usize {
        bands
            .iter()
            .position(|b| y >= b.0 && y <= b.1)
            .unwrap_or_else(|| if y < bands[0].0 { 0 } else { bands.len() - 1 })
    };
    let mut work = vec![0.0; bands.len()];
    for (c, w) in cells {
        work[band_of(c.1)] += w;
    }
    let merged = tour_merge_bands(&bands, &work, n);
    // the first band reaches down and the last up without limit: cells below or above the bands still belong to an area
    let last = merged.len().saturating_sub(1);
    let ranges: Vec<(i32, i32)> = merged
        .iter()
        .enumerate()
        .map(|(i, m)| {
            (
                if i == 0 { i32::MIN } else { m.0 .0 },
                if i == last { i32::MAX } else { m.0 .1 },
            )
        })
        .collect();
    let k = tour_allot(&merged.iter().map(|m| m.1).collect::<Vec<f64>>(), n);
    let mut out = Vec::new();
    for (i, r) in ranges.iter().enumerate() {
        if k[i] == 0 {
            continue;
        }
        let mut cs: Vec<(i32, i32, f64)> = cells
            .iter()
            .filter(|(c, _)| c.1 >= r.0 && c.1 <= r.1)
            .map(|(c, w)| (c.0, c.2, *w))
            .collect();
        tour_cut(&mut cs, k[i], xr.0, xr.1, zr.0, zr.1, *r, &mut out);
    }
    out
}

/// The area a new bot takes: one nobody works in (the first), else the most work left per bot.
pub fn tour_pick(left: &[f64], bots_in: &[usize]) -> usize {
    if let Some(i) = (0..left.len()).find(|&i| bots_in[i] == 0 && left[i] > 0.0) {
        return i;
    }
    let mut best = 0;
    for i in 1..left.len() {
        if left[i] / (bots_in[i] + 1) as f64 > left[best] / (bots_in[best] + 1) as f64 {
            best = i;
        }
    }
    best
}

impl BuildJob {
    /// The work cells of the job (place, fix, clear inside the box) with their weights.
    /// (A scaffolding column of the target is raised from its foot in one go, `drive::column`: its cells are no area's work.)
    fn tour_cells(&mut self) -> Vec<(Cell, f64)> {
        let list: Vec<(Cell, f64)> = self
            .tasks
            .values()
            .filter_map(|t| {
                let tk = t.get();
                let w = work_of(tk.kind);
                (w > 0.0 && self.t.inside(tk.x, tk.y, tk.z)).then_some(((tk.x, tk.y, tk.z), w))
            })
            .collect();
        list.into_iter()
            .filter(|(c, _)| !self.raised_column(c.0, c.1, c.2))
            .collect()
    }

    fn tour_plan(&mut self, n: usize) {
        let cells = self.tour_cells();
        let bands = Self::bands_of(&self.t);
        let b = &self.t;
        let xr = (b.bx[0], b.bx[0] + b.size[0] - 1);
        let zr = (b.bx[2], b.bx[2] + b.size[2] - 1);
        let areas = tour_split(&cells, &bands, xr, zr, n);
        let line: Vec<String> = areas
            .iter()
            .map(|a| {
                format!(
                    "{}..{}/{}..{}/{}..{} ({})",
                    a.x0,
                    a.x1,
                    if a.y0 == i32::MIN {
                        "-".into()
                    } else {
                        a.y0.to_string()
                    },
                    if a.y1 == i32::MAX {
                        "-".into()
                    } else {
                        a.y1.to_string()
                    },
                    a.z0,
                    a.z1,
                    a.work
                )
            })
            .collect();
        self.say(&format!("tour areas for {n} bots: {}", line.join(", ")));
        self.tour = Tours {
            areas,
            of: OrdMap::new(),
            n,
            checked: OrdMap::new(),
            idle_since: OrdMap::new(),
            need_at: OrdMap::new(),
            waiting: OrdMap::new(),
            diag_at: 0.0,
        };
    }

    /// Work left per area now.
    fn tour_left(&self) -> Vec<f64> {
        let mut left = vec![0.0; self.tour.areas.len()];
        for t in self.tasks.values() {
            let tk = t.get();
            let w = work_of(tk.kind);
            if w <= 0.0 || self.parked.has(&tk.k) {
                continue;
            }
            if let Some(i) = self.tour.areas.iter().position(|a| a.has(tk.x, tk.y, tk.z)) {
                left[i] += w;
            }
        }
        left
    }

    /// The bot's tour area in the place stage (None when tours are off, in another stage, or nothing is left anywhere).
    pub fn tour_area(&mut self, name: &str) -> Option<Area> {
        if !tours_on() || self.stage != Stage::Place || self.wrapping {
            return None;
        }
        // (one bot has nothing to divide: its claims stay those of the JS port, build_job_l3)
        let n = self.bots.len();
        if n < 2 {
            return None;
        }
        if self.tour.areas.is_empty() || n > self.tour.n {
            self.tour_plan(n);
        }
        if self.tour.areas.is_empty() {
            return None;
        }
        let now = self.ms();
        let mine = self.tour.of.get(&name.to_string()).copied();
        let due = self
            .tour
            .checked
            .get(&name.to_string())
            .is_none_or(|t| now - t > 5000.0);
        if mine.is_none() || due {
            self.tour.checked.set(name.to_string(), now);
            let left = self.tour_left();
            if mine.is_some_and(|i| left.get(i).copied().unwrap_or(0.0) > 0.0) {
                // keeps its area
            } else {
                if left.iter().all(|w| *w <= 0.0) {
                    self.tour.of.delete(&name.to_string());
                    return None;
                }
                let mut bots_in = vec![0usize; self.tour.areas.len()];
                for (b, i) in self.tour.of.iter() {
                    if b != name {
                        if let Some(c) = bots_in.get_mut(*i) {
                            *c += 1;
                        }
                    }
                }
                let pick = tour_pick(&left, &bots_in);
                if mine.is_some() {
                    self.inc("tourMoved");
                }
                self.tour.of.set(name.to_string(), pick);
            }
        }
        let i = self.tour.of.get(&name.to_string()).copied()?;
        self.tour.areas.get(i).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_bands_merge_light_ones() {
        // CI-build's shape: ground, a thin band, the machinery, a long thin column, its cap
        let bands = [(0, 13), (14, 25), (26, 55), (56, 317), (318, 319)];
        let work = [460.0, 85.0, 1150.0, 260.0, 16.0];
        let m = tour_merge_bands(&bands, &work, 8);
        let r: Vec<(i32, i32)> = m.iter().map(|e| e.0).collect();
        assert_eq!(r, vec![(0, 25), (26, 55), (56, 319)]);
        assert_eq!(m.iter().map(|e| e.1).sum::<f64>(), work.iter().sum::<f64>());
        // more bands than bots: merged down to the bots
        let m = tour_merge_bands(&bands, &[100.0; 5], 2);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn tour_allot_by_work() {
        assert_eq!(tour_allot(&[545.0, 1150.0, 276.0], 8), vec![2, 5, 1]);
        assert_eq!(tour_allot(&[10.0, 30.0, 20.0], 2), vec![0, 1, 1]);
        assert_eq!(tour_allot(&[1.0], 3), vec![3]);
        assert_eq!(tour_allot(&[], 3), Vec::<usize>::new());
    }

    #[test]
    fn tour_cut_balances_work() {
        // 16 x 16 plan, all the work in the west half: four areas, each about a quarter
        let mut cells: Vec<(i32, i32, f64)> = Vec::new();
        for x in 0..8 {
            for z in 0..16 {
                cells.push((x, z, 1.0));
            }
        }
        let mut out = Vec::new();
        tour_cut(&mut cells, 4, 0, 15, 0, 15, (0, 9), &mut out);
        assert_eq!(out.len(), 4);
        for a in &out {
            assert_eq!(a.work, 32.0, "{a:?}");
        }
        // the areas tile the plan without overlap
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(out.iter().filter(|a| a.has(x, 5, z)).count(), 1, "{x},{z}");
            }
        }
    }

    #[test]
    fn tour_cut_one_column_cannot_split() {
        let mut cells: Vec<(i32, i32, f64)> = (0..10).map(|_| (3, 3, 1.0)).collect();
        let mut out = Vec::new();
        tour_cut(&mut cells, 3, 0, 15, 0, 15, (0, 9), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].work, 10.0);
    }

    #[test]
    fn tour_split_covers_every_cell_once() {
        let mut cells: Vec<(Cell, f64)> = Vec::new();
        for y in 0..10 {
            for x in 0..16 {
                for z in 0..2 {
                    cells.push(((x, y, z), 1.0));
                }
            }
        }
        for y in 30..50 {
            for x in 0..16 {
                for z in 0..4 {
                    cells.push(((x, y, z), 1.0));
                }
            }
        }
        let a = tour_split(&cells, &[(0, 9), (30, 49)], (0, 15), (0, 15), 4);
        assert_eq!(a.len(), 4);
        for (c, _) in &cells {
            assert_eq!(
                a.iter().filter(|r| r.has(c.0, c.1, c.2)).count(),
                1,
                "{c:?}"
            );
        }
        // the heavy upper band (1280) gets three bots, the ground (320) one
        assert_eq!(a.iter().filter(|r| r.y1 == i32::MAX).count(), 3);
        // a cell below every band belongs to the lowest area
        assert!(a.iter().any(|r| r.has(0, -5, 0)));
    }

    #[test]
    fn tour_take_lowest_first() {
        let c = vec![(1, 5, 0), (0, 2, 0), (3, 2, 1), (0, 9, 0)];
        assert_eq!(tour_take(c, 2), vec![(0, 2, 0), (3, 2, 1)]);
    }

    #[test]
    fn tour_pick_fills_empty_areas_first() {
        assert_eq!(tour_pick(&[10.0, 50.0, 5.0], &[1, 1, 0]), 2);
        assert_eq!(tour_pick(&[10.0, 50.0, 0.0], &[1, 1, 0]), 1);
        assert_eq!(tour_pick(&[40.0, 50.0], &[0, 0]), 0);
    }

    #[test]
    fn tour_area_meets_buckets() {
        let a = Area {
            x0: 32,
            x1: 39,
            y0: -34,
            y1: -5,
            z0: 0,
            z1: 7,
            work: 1.0,
        };
        assert!(a.meets(32, -40, 0, 8));
        assert!(!a.meets(40, -40, 0, 8));
        assert!(!a.meets(32, -48, 0, 8));
    }
}
