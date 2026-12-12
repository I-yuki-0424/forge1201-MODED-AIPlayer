//! src/work/jobs/pit_trees.js: the pit's tree pass. Low tree blocks are mined from the ground; aerial ones from a column beside them: walk
//! there (NAV once per target when the walk fails), rise on a pillar in stages, mine everything of the tree within reach blind, descend the
//! same column. The same walk serves the job's end for leftover seal and lake blocks (`find` / `done`: [`Look`]).

use super::pit::{bare, PitBox, PitWorld, C3};
use super::pit_env::{ok_of, reason_of, ExecOpt, Obj, PitEnv};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use aipcore::jsmath::hypot;
use std::collections::HashSet;

pub const LOW: f64 = 3.0;
pub const STAGE: i32 = 2;
pub const REACH: f64 = 4.1;
pub const RADIUS: f64 = 3.6;
pub const SCAN_DOWN: i32 = 48;
pub const MAX_CELLS: f64 = 1200.0;
pub const MAX_MS: f64 = 420_000.0;
pub const TRIES: usize = 4;
pub const NAV_MS: f64 = 60_000.0;
pub const NAV_FAILS: u32 = 3;

/// pit_trees.js `TREE` (each alternative anchored at the end; `^` ones are whole names).
pub fn tree_name(n: &str) -> bool {
    const ENDS: [&str; 8] = [
        "_leaves",
        "_log",
        "_wood",
        "_stem",
        "_hyphae",
        "_vine",
        "_vines",
        "_mushroom_block",
    ];
    ENDS.iter().any(|e| n.ends_with(e))
        || matches!(
            n,
            "vine"
                | "bamboo"
                | "mangrove_roots"
                | "nether_wart_block"
                | "warped_wart_block"
                | "shroomlight"
        )
}
/// `isTree(name)` (prefix stripped; null is not a tree)
pub fn is_tree(n: Option<&str>) -> bool {
    tree_name(bare(n.unwrap_or("")))
}
/// `BAMBOO`
pub fn is_bamboo(n: Option<&str>) -> bool {
    matches!(bare(n.unwrap_or("")), "bamboo" | "bamboo_sapling")
}
fn solidish(k: K) -> bool {
    k == K::Solid || k == K::Partial
}

/// A target: a cell and the ground under it (`gy`, -Infinity when none is loaded).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tgt {
    pub c: C3,
    pub gy: f64,
}

/// pit_trees.js `scan(w, box, {skip})`.
pub fn scan(w: &dyn PitWorld, b: &PitBox, skip: Option<&HashSet<C3>>) -> Vec<Tgt> {
    let mut out = Vec::new();
    let skipped = |c: C3| skip.is_some_and(|s| s.contains(&c));
    for x in b.x0..=b.x1 {
        for z in b.z0..=b.z1 {
            let mut gy: Option<i32> = None;
            let mut found: Vec<i32> = Vec::new();
            let mut y = b.top;
            while y >= b.top - SCAN_DOWN && y >= -64 {
                let k = w.kind(x, y, z);
                if k == K::Unknown {
                    break;
                }
                if k == K::Air {
                    y -= 1;
                    continue;
                }
                if is_tree(w.name(x, y, z).as_deref()) {
                    found.push(y);
                    y -= 1;
                    continue;
                }
                if solidish(k) || k == K::Water {
                    gy = Some(y);
                    break;
                }
                y -= 1;
            }
            let bam = |y: i32| is_bamboo(w.name(x, y, z).as_deref());
            for &y in &found {
                if skipped([x, y, z]) {
                    continue;
                }
                if bam(y) && found.contains(&(y - 1)) && bam(y - 1) && !skipped([x, y - 1, z]) {
                    continue;
                }
                out.push(Tgt {
                    c: [x, y, z],
                    gy: gy.map_or(f64::NEG_INFINITY, f64::from),
                });
            }
        }
    }
    out
}

/// pit_trees.js `groundOf(w, x, z, fromY)`: the y of a walkable standing cell's floor.
pub fn ground_of(w: &dyn PitWorld, x: i32, z: i32, from_y: i32) -> Option<i32> {
    ground_within(w, x, z, from_y, 64)
}

/// [`ground_of`] looking at most `depth` cells down (B2 unit b2mbwater: the end's leftover pass stands on the floor of a pit dug 100+
/// blocks under the cell).
pub fn ground_within(w: &dyn PitWorld, x: i32, z: i32, from_y: i32, depth: i32) -> Option<i32> {
    let mut y = from_y;
    while y >= from_y - depth && y >= -64 {
        let k = w.kind(x, y, z);
        if k == K::Unknown {
            return None;
        }
        if k == K::Air {
            y -= 1;
            continue;
        }
        if !solidish(k) || is_tree(w.name(x, y, z).as_deref()) {
            return None;
        }
        let free = |yy: i32| {
            let q = w.kind(x, yy, z);
            q == K::Air || (q != K::Unknown && is_tree(w.name(x, yy, z).as_deref()))
        };
        return (free(y + 1) && free(y + 2)).then_some(y);
    }
    None
}

/// A standing column {x, z, gy, d}.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col {
    pub x: i32,
    pub z: i32,
    pub gy: i32,
    pub d: f64,
}

/// pit_trees.js `columnsFor(w, t, here)`: nearest first.
pub fn columns_for(w: &dyn PitWorld, t: &Tgt, here: C3) -> Vec<Col> {
    columns_within(w, t, here, 64)
}

/// [`columns_for`] with grounds at most `depth` cells under the target.
pub fn columns_within(w: &dyn PitWorld, t: &Tgt, here: C3, depth: i32) -> Vec<Col> {
    let mut out = Vec::new();
    for dx in -3..=3 {
        for dz in -3..=3 {
            let d = hypot([f64::from(dx), f64::from(dz)]);
            if d > 2.6 {
                continue;
            }
            let (x, z) = (t.c[0] + dx, t.c[2] + dz);
            let Some(gy) = ground_within(w, x, z, t.c[1] - 1, depth) else {
                continue;
            };
            let tg = if t.gy.is_finite() {
                t.gy
            } else {
                f64::from(gy)
            };
            out.push(Col {
                x,
                z,
                gy,
                d: d + (f64::from(gy) - tg).abs() * 0.5
                    + hypot([f64::from(here[0] - x), f64::from(here[2] - z)]) * 0.02,
            });
        }
    }
    out.sort_by(|a, b| super::pit::js_cmp(a.d - b.d));
    out
}

/// What the pass looks for (`find(w, skip)`) and when a target is gone (`done(c)`); the default is the tree scan of the box.
pub trait Look: Send {
    fn find(&mut self, env: &mut dyn PitEnv, skip: &HashSet<C3>) -> Vec<Tgt>;
    fn gone(&self, env: &dyn PitEnv, c: C3) -> bool;
}

/// The tree blocks of a box.
pub struct Trees(pub PitBox);
impl Look for Trees {
    fn find(&mut self, env: &mut dyn PitEnv, skip: &HashSet<C3>) -> Vec<Tgt> {
        scan(super::pit_env::wv(env), &self.0, Some(skip))
    }
    fn gone(&self, env: &dyn PitEnv, c: C3) -> bool {
        env.kind(c[0], c[1], c[2]) == K::Air || !is_tree(env.name(c[0], c[1], c[2]).as_deref())
    }
}

fn dead(r: &Json) -> bool {
    super::pit_env::fatal(r)
}
fn eye(env: &dyn PitEnv) -> [f64; 3] {
    let h = env.here();
    [
        f64::from(h[0]) + 0.5,
        f64::from(h[1]) + 1.62,
        f64::from(h[2]) + 0.5,
    ]
}
fn d3(e: [f64; 3], c: C3) -> f64 {
    hypot([
        e[0] - (f64::from(c[0]) + 0.5),
        e[1] - (f64::from(c[1]) + 0.5),
        e[2] - (f64::from(c[2]) + 0.5),
    ])
}
fn mine_args(c: C3, blind: bool) -> Json {
    let mut v = vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
        ("collect", j::b(false)),
    ];
    if blind {
        v.push(("blind", j::b(true)));
    }
    j::o(v)
}
fn is_log(n: Option<&str>) -> bool {
    let n = bare(n.unwrap_or(""));
    n.contains("_log") || n.contains("_wood") || n.contains("_stem")
}
/// `${r.reason}` (undefined / null as the template writes them)
pub fn reason_text(r: &Json) -> String {
    match r.get("reason") {
        v if v.absent() => "undefined".into(),
        Json::Null => "null".into(),
        v => super::pit_env::tmpl(v),
    }
}

/// clearTrees's options.
pub struct TreeOpts {
    pub max_ms: f64,
    pub max_cells: f64,
    /// how far under a target a standing column's ground may be (64)
    pub depth: i32,
    /// pillar stages (of [`STAGE`] levels) per column (40)
    pub stages: u32,
}
impl Default for TreeOpts {
    fn default() -> Self {
        TreeOpts {
            max_ms: MAX_MS,
            max_cells: MAX_CELLS,
            depth: 64,
            stages: 40,
        }
    }
}

struct Pass<'a> {
    t0: f64,
    res: Obj,
    failed: Vec<(C3, String)>,
    o: &'a TreeOpts,
}
impl Pass<'_> {
    fn stop(&self, env: &dyn PitEnv) -> bool {
        env.cancelled()
            || env.now() - self.t0 > self.o.max_ms
            || self.res.num("mined") >= self.o.max_cells
    }
    fn skip(&self) -> HashSet<C3> {
        self.failed.iter().map(|f| f.0).collect()
    }
    fn give(&mut self, c: C3, why: &str) {
        match self.failed.iter_mut().find(|f| f.0 == c) {
            Some(f) => f.1 = why.to_string(),
            None => self.failed.push((c, why.to_string())),
        }
    }
    fn finish(mut self, env: &mut dyn PitEnv, look: &mut dyn Look) -> Json {
        let failed = j::a(
            self.failed
                .iter()
                .map(|(c, why)| {
                    j::o(vec![
                        ("x", j::i(c[0].into())),
                        ("y", j::i(c[1].into())),
                        ("z", j::i(c[2].into())),
                        ("why", j::s(why)),
                    ])
                })
                .collect(),
        );
        self.res.set("failed", failed);
        self.res.set("ms", j::n(env.now() - self.t0));
        let left = look.find(env, &HashSet::new()).len();
        self.res.set("left", j::i(left as i64));
        if left > 0 {
            self.res.set("ok", j::b(false));
        }
        if self.stop(env) {
            self.res.set("capped", j::b(true));
        } else {
            // `res.capped = stop() || undefined`: the key exists (undefined: left out of JSON)
            self.res.delete("capped");
        }
        self.res.json()
    }
}

fn holds(env: &dyn PitEnv, c: C3) -> bool {
    let h = env.here();
    (c[0] == h[0] && c[2] == h[2] && c[1] == h[1] - 1) || env.supports_body(c)
}

/// pit_trees.js `clearTrees(env, box, {maxMs, maxCells, find, done})`: {ok, mined, direct, risen, columns, failed, left, ms, ...}.
pub async fn clear_trees(
    env: &mut dyn PitEnv,
    b: &PitBox,
    look: &mut dyn Look,
    o: &TreeOpts,
) -> Json {
    let mut p = Pass {
        t0: env.now(),
        res: Obj::new(vec![
            ("ok", j::b(true)),
            ("mined", j::i(0)),
            ("direct", j::i(0)),
            ("risen", j::i(0)),
            ("columns", j::i(0)),
            ("failed", j::a(vec![])),
            ("left", j::i(0)),
        ]),
        failed: Vec::new(),
        o,
    };
    let mut low_tried: HashSet<C3> = HashSet::new();
    let mut nav_fails = 0u32;
    let (cx, cz) = ((b.x0 + b.x1) >> 1, (b.z0 + b.z1) >> 1);
    if env.has_travel() && env.kind(cx, b.top, cz) == K::Unknown {
        let t = j::o(vec![("x", j::i(cx.into())), ("z", j::i(cz.into()))]);
        let _ = env.travel(t, j::o(vec![("near", j::i(20))])).await;
    }
    let mut round = 0;
    while round < 400 && !p.stop(env) {
        round += 1;
        let here = env.here();
        let mut all = look.find(env, &p.skip());
        if all.is_empty() {
            break;
        }
        let hd = |c: C3| hypot([f64::from(c[0] - here[0]), f64::from(c[2] - here[2])]);
        let mut low: Vec<Tgt> = all
            .iter()
            .copied()
            .filter(|t| {
                f64::from(t.c[1]) - t.gy <= LOW && !low_tried.contains(&t.c) && !holds(env, t.c)
            })
            .collect();
        low.sort_by(|a, b| {
            let la = i32::from(is_log(env.name(a.c[0], a.c[1], a.c[2]).as_deref()));
            let lb = i32::from(is_log(env.name(b.c[0], b.c[1], b.c[2]).as_deref()));
            (lb - la)
                .cmp(&0)
                .then_with(|| super::pit::js_cmp(hd(a.c) - hd(b.c)))
        });
        if let Some(t) = low.first().copied() {
            let c = t.c;
            let in_reach = d3(eye(env), c) <= REACH;
            let mut m = if in_reach {
                env.exec("mine", mine_args(c, true), ExecOpt::default())
                    .await
            } else {
                super::pit_env::failed("not_tried", Json::Null)
            };
            if !ok_of(&m) && !look.gone(env, c) && !dead(&m) {
                m = env
                    .exec("mine", mine_args(c, false), ExecOpt::default())
                    .await;
            } else if ok_of(&m) {
                p.res.add("lowBlind", 1.0);
            }
            if dead(&m) {
                p.res.set("ok", j::b(false));
                p.res.set("reason", m.get("reason").clone());
                break;
            }
            if ok_of(&m) || look.gone(env, c) {
                p.res.add("mined", 1.0);
                p.res.add("direct", 1.0);
            } else {
                low_tried.insert(c);
                p.res.add("lowAerial", 1.0);
            }
            continue;
        }
        all.sort_by(|a, b| {
            (a.c[1] - b.c[1])
                .cmp(&0)
                .then_with(|| super::pit::js_cmp(hd(a.c) - hd(b.c)))
        });
        let t = all[0];
        let cols: Vec<Col> = columns_within(super::pit_env::wv(env), &t, here, o.depth)
            .into_iter()
            .take(TRIES)
            .collect();
        let mut done = false;
        let mut navs = 0;
        for col in &cols {
            if p.stop(env) {
                break;
            }
            let start = [col.x, col.gy + 1, col.z];
            if hypot([f64::from(here[0] - start[0]), f64::from(here[2] - start[2])]) > 0.6
                || f64::from((here[1] - start[1]).abs()) > 0.6
            {
                let mut mv = env
                    .exec("move_to", j::cell(start), ExecOpt::default())
                    .await;
                if dead(&mv) {
                    p.res.set("ok", j::b(false));
                    p.res.set("reason", mv.get("reason").clone());
                    return p.finish(env, look);
                }
                if !ok_of(&mv) && env.has_nav() && navs < 1 {
                    navs += 1;
                    p.res.add("navTrips", 1.0);
                    let o = j::o(vec![
                        ("near", j::i(0)),
                        ("nearY", j::i(0)),
                        ("why", j::s("tree pass: to a column")),
                        ("deadline", j::n(env.now() + NAV_MS)),
                    ]);
                    mv = env.nav(j::cell(start), o).await;
                    if dead(&mv) {
                        p.res.set("ok", j::b(false));
                        p.res.set("reason", mv.get("reason").clone());
                        return p.finish(env, look);
                    }
                    let h = env.here();
                    if ok_of(&mv) && h != start {
                        mv = super::pit_env::failed("not_there", Json::Null);
                        if let Json::Obj(v) = &mut mv {
                            v.retain(|e| e.0 != "detail");
                        }
                    }
                    nav_fails = if ok_of(&mv) { 0 } else { nav_fails + 1 };
                    if nav_fails >= NAV_FAILS {
                        p.res.set("navGaveUp", j::b(true));
                        return p.finish(env, look);
                    }
                }
                if !ok_of(&mv) {
                    continue;
                }
            }
            p.res.add("columns", 1.0);
            let mut progress = false;
            let mut stage = 0;
            while stage < o.stages && !p.stop(env) {
                stage += 1;
                let colc = [f64::from(col.x) + 0.5, f64::from(col.z) + 0.5];
                let rad = |c: C3| {
                    hypot([
                        f64::from(c[0]) + 0.5 - colc[0],
                        f64::from(c[2]) + 0.5 - colc[1],
                    ])
                };
                loop {
                    let e = eye(env);
                    let skip = p.skip();
                    let mut near: Vec<Tgt> = look
                        .find(env, &skip)
                        .into_iter()
                        .filter(|t| rad(t.c) <= RADIUS && d3(e, t.c) <= REACH && !holds(env, t.c))
                        .collect();
                    if near.is_empty() || p.stop(env) {
                        break;
                    }
                    near.sort_by(|a, b| super::pit::js_cmp(d3(e, a.c) - d3(e, b.c)));
                    let c = near[0].c;
                    let m = env
                        .exec("mine", mine_args(c, true), ExecOpt::default())
                        .await;
                    if dead(&m) {
                        p.res.set("ok", j::b(false));
                        p.res.set("reason", m.get("reason").clone());
                        down(env, &mut p, col).await;
                        return p.finish(env, look);
                    }
                    if ok_of(&m) || look.gone(env, c) {
                        p.res.add("mined", 1.0);
                        progress = true;
                    } else {
                        let why = match reason_of(&m) {
                            Some(r) if !r.is_empty() => r.to_string(),
                            _ => "mine".to_string(),
                        };
                        p.give(c, &why);
                    }
                }
                let e = eye(env);
                let skip = p.skip();
                let mut up: Vec<Tgt> = look
                    .find(env, &skip)
                    .into_iter()
                    .filter(|t| rad(t.c) <= RADIUS && f64::from(t.c[1]) + 0.5 > e[1] - 0.5)
                    .collect();
                if up.is_empty() || p.stop(env) {
                    break;
                }
                let want = up.iter().map(|t| t.c[1]).min().unwrap_or(0) - 1 - env.here()[1];
                let n = 1.max(STAGE.min(want));
                let pr = env
                    .run("pillar", j::o(vec![("levels", j::i(n.into()))]))
                    .await;
                let got = pr.get("detail").get("levels").num().unwrap_or(0.0);
                p.res.add("risen", got);
                if dead(&pr) {
                    p.res.set("ok", j::b(false));
                    p.res.set("reason", pr.get("reason").clone());
                    down(env, &mut p, col).await;
                    return p.finish(env, look);
                }
                if !ok_of(&pr) && got == 0.0 {
                    up.sort_by(|a, b| a.c[1].cmp(&b.c[1]));
                    p.give(up[0].c, &format!("pillar:{}", reason_text(&pr)));
                    break;
                }
            }
            down(env, &mut p, col).await;
            if progress {
                done = true;
                break;
            }
        }
        if !done && !p.stop(env) {
            let why = if cols.is_empty() {
                "no standing column"
            } else {
                "no progress from the columns"
            };
            p.give(t.c, why);
        }
    }
    p.finish(env, look)
}

/// Back down the same column: descend takes the pillar's blocks away again.
async fn down(env: &mut dyn PitEnv, p: &mut Pass<'_>, col: &Col) {
    let h = env.here();
    let lv = h[1] - (col.gy + 1);
    if lv > 0 {
        let d = env
            .run("descend", j::o(vec![("levels", j::i(lv.into()))]))
            .await;
        if !ok_of(&d) {
            p.res.add("stuckUp", 1.0);
        }
    }
}
