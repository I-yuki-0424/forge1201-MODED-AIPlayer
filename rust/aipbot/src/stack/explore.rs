//! src/stack/explore.js: finding things that are not within reach yet. `surface` walks out on rings around where the search began and looks
//! again after each stop; `prospect` digs a staircase down to the depth where an ore is common and drives a tunnel, looking again every few
//! steps; `back` returns by the way the bot came. Instructions go through the router ([`Goals::command`]).

use super::router::{Deps, Step, Travel};
use crate::act::jsmath::{cos, sin};
use crate::proto::json::Json;
use crate::skills::runner::{j, js_round, Outcome, Reason};
use crate::skills::world::{passable, Wv, K};

/// explore.js ORE_LEVEL
pub fn ore_level(item: &str) -> Option<i32> {
    Some(match item {
        "raw_iron" => 16,
        "coal" => 48,
        "raw_copper" => 40,
        "raw_gold" => -16,
        "diamond" => -58,
        "redstone" => -58,
        "lapis_lazuli" => 0,
        "emerald" => 100,
        _ => return None,
    })
}
pub const DIRS: [&str; 4] = ["north", "east", "south", "west"];
fn vec_of(d: &str) -> (i32, i32) {
    match d {
        "north" => (0, -1),
        "east" => (1, 0),
        "south" => (0, 1),
        _ => (-1, 0),
    }
}
pub const RINGS: [f64; 6] = [80.0, 160.0, 240.0, 320.0, 480.0, 640.0];
pub const ANGLES: usize = 8;
const FATAL: [Reason; 3] = [Reason::Died, Reason::Disconnected, Reason::Cancelled];

/// What the goal layer needs besides the router's dependencies (obtain.js / explore.js `deps`).
pub trait Goals: Deps {
    /// `deps.command(name, args)`: an instruction through the router
    fn command<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Outcome>;
    /// `deps.gather({target, count, radius})` (None: not in this environment)
    fn gather<'a>(
        &'a mut self,
        _target: &'a str,
        _count: i64,
        _radius: i64,
    ) -> Option<Step<'a, Outcome>> {
        None
    }
    /// `deps.survey(target, radius).total` (None: no survey here)
    fn survey(&mut self, _target: &str, _radius: i64) -> Option<i64> {
        None
    }
    /// `deps.workable(target, radius)` (None: no such dependency)
    fn workable<'a>(&'a mut self, _target: &'a str, _radius: i64) -> Step<'a, Option<i64>> {
        Box::pin(async { None })
    }
    /// `deps.nearestOre(item, radius)` (None: no such dependency; Some(None): nothing near)
    fn nearest_ore<'a>(
        &'a mut self,
        _item: &'a str,
        _radius: i64,
    ) -> Option<Step<'a, Option<[i32; 3]>>> {
        None
    }
    fn say(&mut self, _msg: &str) {}
    /// whether `deps.travel` / `deps.survey` / `deps.exec` exist (the exploring parts are skipped without them)
    fn can_travel(&self) -> bool {
        true
    }
    fn can_survey(&self) -> bool {
        false
    }
}

/// What a search looks for (explore.js `found()` and `deps.nearest()`).
pub trait Finder: Send {
    fn found<'a>(&'a mut self, deps: &'a mut dyn Goals) -> Step<'a, bool>;
    fn nearest<'a>(&'a mut self, _deps: &'a mut dyn Goals) -> Option<Step<'a, Option<[i32; 3]>>> {
        None
    }
}

/// `surface`'s result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub found: bool,
    pub stops: Vec<(f64, [i32; 2], bool)>,
    pub why: Option<String>,
}

/// explore.js `surface`: rings around the start until `found()`.
pub async fn surface(deps: &mut dyn Goals, f: &mut dyn Finder, max_ring: f64) -> Surface {
    let a = deps.here();
    let mut out = Surface::default();
    for &r in RINGS.iter() {
        if r > max_ring {
            break;
        }
        for k in 0..ANGLES {
            if deps.cancelled() {
                out.why = Some("cancelled".into());
                return out;
            }
            let th = (k as f64 / ANGLES as f64) * 2.0 * std::f64::consts::PI;
            let t = [
                js_round(f64::from(a[0]) + r * cos(th)) as i32,
                js_round(f64::from(a[2]) + r * sin(th)) as i32,
            ];
            let w = deps
                .travel(Travel {
                    x: t[0],
                    y: None,
                    z: t[1],
                    level: None,
                    near: 8.0,
                    near_y: None,
                    deadline: None,
                })
                .await;
            out.stops.push((r, t, w.ok));
            if let Some(rs) = w.reason.filter(|r| FATAL.contains(r)) {
                out.why = Some(rs.as_str().into());
                return out;
            }
            if f.found(deps).await {
                out.found = true;
                return out;
            }
        }
    }
    out.why = Some("nothing found within the rings".into());
    out
}

/// `prospect`'s result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prospect {
    pub found: bool,
    pub stairs: u32,
    pub tunnel: u32,
    pub fails: Vec<String>,
    pub trail: Vec<[i32; 3]>,
    pub entry: [i32; 3],
    pub why: Option<String>,
}

/// Waits `ms` of the bot's wall clock (JS `setTimeout`), the clock ticking.
pub async fn sleep_wall(io: std::sync::Arc<crate::skills::Io>, ms: f64) {
    let until = io.bot().act.at.wall + ms;
    while io.bot().act.at.wall < until {
        let after = io.sig().ticks;
        crate::skills::exec::NextTick {
            io: io.clone(),
            after,
        }
        .await;
    }
}

fn kinds(deps: &dyn Deps, x: i32, y: i32, z: i32) -> (K, K, K) {
    let io = deps.io().clone();
    let rules = deps.rules().clone();
    let b = io.bot();
    let mut w = Wv::of(&b, &rules);
    (
        w.kind_at(x, y, z),
        w.kind_at(x, y + 1, z),
        w.kind_at(x, y - 1, z),
    )
}

/// One step of the staircase / tunnel (explore.js `step`): true when the bot moved, Err(reason) for a fatal one.
async fn step(
    deps: &mut dyn Goals,
    p: &mut Prospect,
    dir: &mut usize,
    fails: &mut u32,
    dy: i32,
) -> Result<bool, Reason> {
    let mut settle = 0;
    let mut k = 0;
    while k < 4 {
        let r = deps
            .command(
                "tunnel",
                j::o(vec![("dir", j::s(DIRS[*dir])), ("dy", j::i(dy.into()))]),
            )
            .await;
        let why = r.detail.get("why").str().unwrap_or("").to_string();
        if !r.ok && why.contains("not standing on ground") && settle < 4 {
            settle += 1;
            sleep_wall(deps.io().clone(), 600.0).await;
            continue;
        }
        if r.ok {
            *fails = 0;
            p.trail.push(deps.here());
            return Ok(true);
        }
        if let Some(rs) = r.reason.filter(|r| FATAL.contains(r)) {
            return Err(rs);
        }
        if why.contains("nothing to dig") || why.contains("no floor to stand on") {
            let h = deps.here();
            let (vx, vz) = vec_of(DIRS[*dir]);
            let (x, z) = (h[0] + vx, h[2] + vz);
            let ys: Vec<i32> = if why.contains("nothing to dig") {
                vec![h[1] + dy]
            } else {
                vec![h[1] + dy, h[1] + dy - 1, h[1] + dy - 2, h[1] + dy - 3]
            };
            for y in ys {
                let (a, b, c) = kinds(deps, x, y, z);
                if !(passable(a) && passable(b) && c == K::Solid) {
                    continue;
                }
                let w = deps.exec("move_to", j::cell([x, y, z]), false).await;
                if w.ok {
                    *fails = 0;
                    p.trail.push(deps.here());
                    return Ok(true);
                }
                break;
            }
        }
        p.fails.push(format!(
            "{}{}: {}",
            DIRS[*dir],
            if dy != 0 {
                format!(" {dy}")
            } else {
                String::new()
            },
            if why.is_empty() {
                r.reason.map_or("", |r| r.as_str()).to_string()
            } else {
                why
            }
        ));
        *fails += 1;
        *dir = (*dir + 1) % 4;
        k += 1;
    }
    Ok(false)
}

/// explore.js `prospect`: down to `level`, then a tunnel until `found()` or the steps run out.
pub async fn prospect(
    deps: &mut dyn Goals,
    f: &mut dyn Finder,
    level: i32,
    max_stairs: u32,
    max_tunnel: u32,
) -> Prospect {
    let mut p = Prospect {
        entry: deps.here(),
        ..Prospect::default()
    };
    let (mut dir, mut fails) = (0usize, 0u32);
    let r: Result<(), Reason> = async {
        while deps.here()[1] > level && p.stairs < max_stairs {
            if !step(deps, &mut p, &mut dir, &mut fails, -1).await? {
                break;
            }
            p.stairs += 1;
            if p.stairs.is_multiple_of(6) && f.found(deps).await {
                p.found = true;
                return Ok(());
            }
        }
        if f.found(deps).await {
            p.found = true;
            return Ok(());
        }
        while p.tunnel < max_tunnel {
            if deps.cancelled() {
                break;
            }
            let mut dy = 0;
            let tgt = match f.nearest(deps) {
                Some(s) => s.await,
                None => None,
            };
            if let Some(t) = tgt {
                let h = deps.here();
                let (ddx, ddz, ddy) = (t[0] - h[0], t[2] - h[2], t[1] - h[1]);
                if ddx.abs() + ddz.abs() > 0 || ddy != 0 {
                    let d = if ddx.abs() >= ddz.abs() {
                        if ddx > 0 {
                            "east"
                        } else {
                            "west"
                        }
                    } else if ddz > 0 {
                        "south"
                    } else {
                        "north"
                    };
                    dir = DIRS.iter().position(|x| *x == d).unwrap_or(0);
                }
                if ddy.abs() >= 2 && ddx.abs() + ddz.abs() >= 1 {
                    dy = ddy.signum();
                }
            }
            if !step(deps, &mut p, &mut dir, &mut fails, dy).await? {
                dir = (dir + 1) % 4;
                fails += 1;
                if fails > 6 {
                    break;
                }
                continue;
            }
            p.tunnel += 1;
            if p.tunnel.is_multiple_of(3) && f.found(deps).await {
                p.found = true;
                return Ok(());
            }
            if p.tunnel.is_multiple_of(40) {
                dir = (dir + 1) % 4;
            }
        }
        p.found = f.found(deps).await;
        p.why = Some("the tunnel ended".into());
        Ok(())
    }
    .await;
    if let Err(rs) = r {
        p.found = false;
        p.why = Some(rs.as_str().into());
    }
    p
}

/// explore.js `back`: by the trail, newest first, four at a time; then the surface walk to the entry's column.
pub async fn back(deps: &mut dyn Goals, entry: [i32; 3], trail: &[[i32; 3]]) -> Outcome {
    if !trail.is_empty() {
        let mut i = trail.len() as i64 - 1;
        while i >= 0 {
            if deps.cancelled() {
                break;
            }
            let c = trail[i as usize];
            let r = deps.exec("move_to", j::cell(c), false).await;
            if !r.ok && r.reason.is_some_and(|x| FATAL.contains(&x)) {
                return r;
            }
            i -= 4;
        }
    }
    deps.travel(Travel {
        x: entry[0],
        y: None,
        z: entry[2],
        level: None,
        near: 3.0,
        near_y: None,
        deadline: None,
    })
    .await
}
