//! src/experts/space.js: what the v2 experts were trained with beyond SkillSpace (src/rl/skill_space.js, the RL port's): the scan of the
//! one target cell (group `way`), a scan move (a move_to toward the target from the reachable cell nearest to it, feat[7] = 1), the progress
//! of every move / tunnel toward the target and `seen` (the bot stood near the destination in its last 24 commands). The SkillSpace part
//! (base candidates, `feat`, the base observation) comes through [`Base`]; this file holds the additions, exactly as the JS computes them.

use super::features::{Layout, Obs};
use crate::proto::json::Json;
use crate::skills::commands::block::tunnel_cells;
use aipcore::jsmath::{clip, min, round};

pub const R: f64 = 64.0;
pub const SEEN_KEEP: usize = 24;

/// `Math.round(x * 1e4) / 1e4`
pub fn r4(x: f64) -> f64 {
    round(x * 1e4) / 1e4
}
/// `Math.sqrt((a.x - b.x) ** 2 + ...)`
pub fn d3(a: [i32; 3], b: [i32; 3]) -> f64 {
    let (x, y, z) = (
        f64::from(a[0] - b[0]),
        f64::from(a[1] - b[1]),
        f64::from(a[2] - b[2]),
    );
    (x * x + y * y + z * z).sqrt()
}

/// A candidate command of the space: {cmd, args, item, ent, feat}.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub cmd: String,
    pub args: Json,
    pub item: i64,
    pub ent: i64,
    pub feat: Vec<f64>,
}

/// SkillSpace as the experts use it (the RL port implements it).
pub trait Base: Send {
    /// `super.candidates()`: the rows, `wait` last
    fn candidates(&mut self) -> Vec<Cand>;
    /// `this.feat(pos)`: a destination's feature row
    fn feat(&mut self, pos: [f64; 3]) -> Vec<f64>;
    /// `this.lastNodes`: the reachable cells of the last candidate search
    fn last_nodes(&self) -> Vec<[i32; 3]>;
    /// `super.observe(progress, last, killed, clock)`: the base observation; sets the candidates it shows (`this.cands`)
    fn observe(&mut self, last_reason: &str, last_ticks: f64, step: f64) -> Obs;
    /// `this.cands`
    fn cands(&self) -> &[Cand];
    /// `this.bot.entity.position`
    fn position(&self) -> [f64; 3];
    /// K (skill_space.js)
    fn k(&self) -> usize;
}

/// The ExpertSpace state: the target and the cells the bot stood in before its last commands.
#[derive(Clone, Debug, Default)]
pub struct ExpertSpace {
    pub target: Option<[i32; 3]>,
    pub recent: Vec<[i32; 3]>,
}

impl ExpertSpace {
    pub fn set_target(&mut self, t: Option<[i32; 3]>) {
        self.target = t;
    }
    /// `remember(cell)` before each command
    pub fn remember(&mut self, c: [i32; 3]) {
        self.recent.push(c);
        if self.recent.len() > SEEN_KEEP {
            self.recent.remove(0);
        }
    }
    /// `here()`: `Math.floor(p.y + 0.2)`
    pub fn here(p: [f64; 3]) -> [i32; 3] {
        [
            p[0].floor() as i32,
            (p[1] + 0.2).floor() as i32,
            p[2].floor() as i32,
        ]
    }

    /// `candidates()`: the base rows, plus a move toward the target from the reachable cell nearest to it, `wait` last, at most K.
    pub fn candidates(&self, base: &mut dyn Base) -> Vec<Cand> {
        let mut rows = base.candidates();
        let Some(t) = self.target else { return rows };
        let wait = rows.pop();
        let me = ExpertSpace::here(base.position());
        let dd = d3(me, t);
        let now = dd * dd;
        let mut best: Option<(f64, [i32; 3])> = None;
        for n in base.last_nodes() {
            let (dx, dy, dz) = (
                f64::from(t[0] - n[0]),
                f64::from(t[1] - n[1]),
                f64::from(t[2] - n[2]),
            );
            let d = dx * dx + dy * dy + dz * dz;
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, n));
            }
        }
        if let Some((d, q)) = best {
            if d + 1.0 <= now {
                let mut f = base.feat([
                    f64::from(q[0]) + 0.5,
                    f64::from(q[1]),
                    f64::from(q[2]) + 0.5,
                ]);
                if f.len() > 7 {
                    f[7] = 1.0;
                }
                rows.push(Cand {
                    cmd: "move_to".into(),
                    args: crate::skills::runner::j::cell(q),
                    item: 0,
                    ent: 0,
                    feat: f,
                });
            }
        }
        rows.extend(wait);
        rows.truncate(base.k());
        rows
    }

    /// `observe(...)`'s additions over the base observation: scan, cand_scan, cand_seen.
    pub fn observe(&self, l: &Layout, mut o: Obs, me: [i32; 3], cands: &[Cand], k: usize) -> Obs {
        let ng = l.ng();
        let way = l.groups.iter().position(|g| g == "way");
        let mut scan = vec![0f64; ng * l.m * 5];
        if let (Some(t), Some(way)) = (self.target, way) {
            let b = way * l.m * 5;
            scan[b] = r4(clip(f64::from(t[0] - me[0]) / R, -1.0, 1.0));
            scan[b + 1] = r4(clip(f64::from(t[1] - me[1]) / R, -1.0, 1.0));
            scan[b + 2] = r4(clip(f64::from(t[2] - me[2]) / R, -1.0, 1.0));
            scan[b + 3] = r4(min(d3(me, t) / R, 1.0));
            scan[b + 4] = 1.0;
        }
        let dest = |c: &Cand| -> Option<[i32; 3]> {
            match c.cmd.as_str() {
                "move_to" => Some([
                    c.args.get("x").num()? as i32,
                    c.args.get("y").num()? as i32,
                    c.args.get("z").num()? as i32,
                ]),
                "tunnel" => {
                    let dir = c.args.get("dir").str().unwrap_or("");
                    let dy = c.args.get("dy").num().unwrap_or(0.0) as i32;
                    Some(tunnel_cells(me, dir, dy).0)
                }
                _ => None,
            }
        };
        let seen = |q: [i32; 3]| -> f64 {
            self.recent
                .iter()
                .filter(|p| {
                    let (x, y, z) = (
                        f64::from(p[0] - q[0]),
                        f64::from(p[1] - q[1]),
                        f64::from(p[2] - q[2]),
                    );
                    x * x + y * y + z * z <= 2.25
                })
                .count() as f64
                / 4.0
        };
        let mut rows = Vec::with_capacity(k);
        let mut sn = Vec::with_capacity(k);
        for i in 0..k {
            let q = cands.get(i).and_then(dest);
            let mut row = vec![0f64; ng];
            if let (Some(q), Some(t), Some(way)) = (q, self.target, way) {
                row[way] = r4(clip((d3(me, t) - d3(q, t)) / 16.0, -1.0, 1.0));
            }
            rows.push(row);
            sn.push(q.map_or(0.0, |q| r4(min(seen(q), 1.0))));
        }
        o.scan = Some(scan);
        o.cand_scan = Some(rows);
        o.cand_seen = Some(sn);
        o
    }
}
