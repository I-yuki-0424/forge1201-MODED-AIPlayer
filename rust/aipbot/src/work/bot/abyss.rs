//! src/work/bot/abyss.js: where the floor is an abyss (End islands, a lava sea): what is under a cell, the level line between two cells, the
//! bridge plan from a safe cell, the cells beside a work cell. Pure: `kind_at` is the world model.

use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::{kind_name, K};

pub const BELOW_MAX: i32 = 320;

/// What is under a cell (abyss.js `below`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Below {
    Floor(i32),
    Hazard(i32),
    Water(i32),
    Unknown(i32),
    Abyss(i32),
}

impl Below {
    pub fn kind(&self) -> &'static str {
        match self {
            Below::Floor(_) => "floor",
            Below::Hazard(_) => "hazard",
            Below::Water(_) => "water",
            Below::Unknown(_) => "unknown",
            Below::Abyss(_) => "abyss",
        }
    }
}

pub type KindAt<'a> = dyn FnMut(i32, i32, i32) -> K + 'a;

/// abyss.js `below(w, x, y, z, minY)`
pub fn below(w: &mut KindAt, x: i32, y: i32, z: i32, min_y: i32) -> Below {
    let mut yy = y - 1;
    let mut n = 0;
    while yy >= min_y && n < BELOW_MAX {
        match w(x, yy, z) {
            K::Unknown => return Below::Unknown(yy),
            K::Solid | K::Partial => return Below::Floor(yy),
            K::Danger | K::Liquid => return Below::Hazard(yy),
            K::Water => return Below::Water(yy),
            _ => {}
        }
        yy -= 1;
        n += 1;
    }
    Below::Abyss(min_y)
}

/// abyss.js `over(w, c, minY)`
pub fn over(w: &mut KindAt, c: [i32; 3], min_y: i32) -> bool {
    matches!(below(w, c[0], c[1], c[2], min_y), Below::Abyss(_))
}

pub fn free(k: K) -> bool {
    matches!(k, K::Air | K::Climb)
}

fn sign(v: i32) -> i32 {
    v.signum()
}

/// abyss.js `line(from, to)`: x first, then z, on `from`'s level; `from` excluded, `to` included. [x, z] pairs.
pub fn line(from: [i32; 2], to: [i32; 2]) -> Vec<[i32; 2]> {
    let mut out = Vec::new();
    let (mut x, mut z) = (from[0], from[1]);
    while x != to[0] {
        x += sign(to[0] - x);
        out.push([x, z]);
    }
    while z != to[1] {
        z += sign(to[1] - z);
        out.push([x, z]);
    }
    out
}

/// A run of cells in one direction (`segments`).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub dir: [i32; 2],
    pub cells: Vec<[i32; 2]>,
}

/// A bridge plan (abyss.js `plan` / bridge.js `planToward`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub path: Vec<[i32; 2]>,
    pub place: Vec<[i32; 3]>,
    pub segments: Vec<Segment>,
    pub length: usize,
    /// planToward only
    pub landed: bool,
    pub stop: &'static str,
}

/// A failure as `{ok: false, reason, detail}`.
#[derive(Clone, Debug, PartialEq)]
pub struct No {
    pub reason: &'static str,
    pub detail: Json,
}

fn no(reason: &'static str, detail: Json) -> No {
    No { reason, detail }
}

fn push_seg(segments: &mut Vec<Segment>, prev: [i32; 2], p: [i32; 2]) {
    let dir = [p[0] - prev[0], p[1] - prev[1]];
    match segments.last_mut() {
        Some(last) if last.dir == dir => last.cells.push(p),
        _ => segments.push(Segment {
            dir,
            cells: vec![p],
        }),
    }
}

/// abyss.js `plan(w, from, to, {maxLen})`. `to_y`: `to.y` when it is an integer.
pub fn plan(
    w: &mut KindAt,
    from: [i32; 3],
    to: [i32; 2],
    to_y: Option<i32>,
    max_len: usize,
) -> Result<Plan, No> {
    if let Some(ty) = to_y {
        if ty != from[1] {
            return Err(no(
                "invalid_target",
                j::o(vec![(
                    "why",
                    j::s(&format!(
                        "a bridge is level: the start is at y {}, the end at y {ty}",
                        from[1]
                    )),
                )]),
            ));
        }
    }
    if w(from[0], from[1] - 1, from[2]) != K::Solid {
        return Err(no(
            "invalid_target",
            j::o(vec![
                (
                    "why",
                    j::s("the start of a bridge needs a solid floor (a safe cell)"),
                ),
                ("cell", j::cell([from[0], from[1] - 1, from[2]])),
            ]),
        ));
    }
    let path = line([from[0], from[2]], to);
    let (mut place, mut segments) = (Vec::new(), Vec::new());
    let mut prev = [from[0], from[2]];
    for &p in &path {
        let (floor, feet, head) = (
            w(p[0], from[1] - 1, p[1]),
            w(p[0], from[1], p[1]),
            w(p[0], from[1] + 1, p[1]),
        );
        if floor == K::Unknown || feet == K::Unknown || head == K::Unknown {
            return Err(no(
                "unreachable",
                j::o(vec![
                    ("why", j::s("the way is not loaded")),
                    ("cell", j::cell([p[0], from[1], p[1]])),
                ]),
            ));
        }
        if !free(feet) || !free(head) {
            let k = if feet == K::Air { head } else { feet };
            return Err(no(
                "invalid_target",
                j::o(vec![
                    (
                        "why",
                        j::s(&format!("{} in the way at the walking level", kind_name(k))),
                    ),
                    ("cell", j::cell([p[0], from[1], p[1]])),
                ]),
            ));
        }
        if floor == K::Air {
            place.push([p[0], from[1] - 1, p[1]]);
        } else if floor != K::Solid {
            return Err(no(
                "invalid_target",
                j::o(vec![
                    (
                        "why",
                        j::s(&format!("{} where the bridge must lie", kind_name(floor))),
                    ),
                    ("cell", j::cell([p[0], from[1] - 1, p[1]])),
                ]),
            ));
        }
        push_seg(&mut segments, prev, p);
        prev = p;
    }
    if place.len() > max_len {
        return Err(no(
            "unreachable",
            j::o(vec![(
                "why",
                j::s(&format!(
                    "{} blocks is more than a bridge of {max_len}",
                    place.len()
                )),
            )]),
        ));
    }
    let length = path.len();
    Ok(Plan {
        path,
        place,
        segments,
        length,
        landed: false,
        stop: "",
    })
}

/// abyss.js `standCells(w, work, from, {reach})`: the free feet cells beside the work cell's column on `from`'s level, nearest first.
pub fn stand_cells(w: &mut KindAt, work: [i32; 3], from: [i32; 3], reach: i32) -> Vec<[i32; 3]> {
    let mut out: Vec<([i32; 3], i32)> = Vec::new();
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let c = [work[0] + dx, from[1], work[2] + dz];
        if (work[1] - c[1]).abs() > reach {
            continue;
        }
        if !free(w(c[0], c[1], c[2])) || !free(w(c[0], c[1] + 1, c[2])) {
            continue;
        }
        out.push((c, (c[0] - from[0]).abs() + (c[2] - from[2]).abs()));
    }
    out.sort_by_key(|e| e.1);
    out.into_iter().map(|e| e.0).collect()
}

/// bridge.js `planToward(w, from, to, {maxLen})`.
pub fn plan_toward(
    w: &mut KindAt,
    from: [i32; 3],
    to: [i32; 2],
    max_len: usize,
) -> Result<Plan, No> {
    if w(from[0], from[1] - 1, from[2]) != K::Solid {
        return Err(no(
            "invalid_target",
            j::o(vec![
                (
                    "why",
                    j::s("the start of a bridge needs a solid floor (a safe cell)"),
                ),
                ("cell", j::cell([from[0], from[1] - 1, from[2]])),
            ]),
        ));
    }
    let (mut path, mut place, mut segments) = (Vec::new(), Vec::new(), Vec::new());
    let mut prev = [from[0], from[2]];
    let (mut stop, mut landed) = ("target", false);
    for p in line([from[0], from[2]], to) {
        let (floor, feet, head) = (
            w(p[0], from[1] - 1, p[1]),
            w(p[0], from[1], p[1]),
            w(p[0], from[1] + 1, p[1]),
        );
        if floor == K::Unknown || feet == K::Unknown || head == K::Unknown {
            stop = "not_loaded";
            break;
        }
        if !free(feet) || !free(head) {
            stop = "wall";
            break;
        }
        if floor == K::Air {
            if place.len() >= max_len {
                stop = "length";
                break;
            }
            place.push([p[0], from[1] - 1, p[1]]);
        } else if floor != K::Solid {
            stop = "hazard";
            break;
        }
        path.push(p);
        push_seg(&mut segments, prev, p);
        prev = p;
        if floor == K::Solid {
            stop = "land";
            landed = true;
            break;
        }
    }
    if place.is_empty() {
        let why = match stop {
            "wall" => "a wall",
            "not_loaded" => "not loaded",
            "hazard" => "a fluid under the way",
            _ => "ground already",
        };
        return Err(no(
            "invalid_target",
            j::o(vec![
                (
                    "why",
                    j::s(&format!(
                        "nothing to bridge toward {} {} ({why})",
                        to[0], to[1]
                    )),
                ),
                ("stop", j::s(stop)),
            ]),
        ));
    }
    let length = path.len();
    Ok(Plan {
        path,
        place,
        segments,
        length,
        landed,
        stop,
    })
}

/// bridge.js `gapOn(w, here, S, minY)`: the edge before the first cell with no floor down to minY on the line toward S, or None.
pub fn gap_on(w: &mut KindAt, here: [i32; 3], s: [i32; 2], min_y: i32) -> Option<([i32; 2], bool)> {
    if w(here[0], here[1] - 1, here[2]) != K::Solid {
        return None;
    }
    let mut prev = [here[0], here[2]];
    for p in line([here[0], here[2]], s) {
        let (floor, feet, head) = (
            w(p[0], here[1] - 1, p[1]),
            w(p[0], here[1], p[1]),
            w(p[0], here[1] + 1, p[1]),
        );
        if floor == K::Unknown
            || feet == K::Unknown
            || head == K::Unknown
            || !free(feet)
            || !free(head)
        {
            return None;
        }
        if floor == K::Air {
            return if over(w, [p[0], here[1], p[1]], min_y) {
                Some((prev, prev[0] == here[0] && prev[1] == here[2]))
            } else {
                None
            };
        }
        if floor != K::Solid {
            return None;
        }
        prev = p;
    }
    None
}

/// bridge.js `launchCells(w, here, S, minY, {radius, n})`: standable cells near `here` from which a gap toward S can be bridged.
pub fn launch_cells(
    w: &mut KindAt,
    here: [i32; 3],
    s: [i32; 2],
    min_y: i32,
    radius: i32,
    n: usize,
) -> Vec<[i32; 3]> {
    let mut found: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            for dy in [0, 1, 2, 3, -1, -2, -3] {
                if dx == 0 && dz == 0 && dy == 0 {
                    continue;
                }
                let c = [here[0] + dx, here[1] + dy, here[2] + dz];
                if w(c[0], c[1], c[2]) != K::Air
                    || w(c[0], c[1] + 1, c[2]) != K::Air
                    || w(c[0], c[1] - 1, c[2]) != K::Solid
                {
                    continue;
                }
                if gap_on(w, c, s, min_y).is_some() {
                    let d =
                        aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz)) + f64::from(dy.abs());
                    found.push((c, d));
                }
            }
        }
    }
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out: Vec<[i32; 3]> = Vec::new();
    for (c, _) in found {
        if out.len() >= n {
            break;
        }
        if out.iter().all(|o| {
            aipcore::jsmath::hypot2(f64::from(o[0] - c[0]), f64::from(o[2] - c[2]))
                + f64::from((o[1] - c[1]).abs())
                > 3.0
        }) {
            out.push(c);
        }
    }
    out
}

/// bridge.js `gapAhead`
pub fn gap_ahead(w: &mut KindAt, here: [i32; 3], s: [i32; 2], min_y: i32) -> bool {
    gap_on(w, here, s, min_y).is_some_and(|g| g.1)
}

impl Plan {
    /// The JSON of a plan as the JS returns it (`{ok: true, path, place, segments, length[, landed, stop]}`).
    pub fn to_json(&self, toward: bool) -> Json {
        let xz = |p: &[i32; 2]| j::o(vec![("x", j::i(p[0].into())), ("z", j::i(p[1].into()))]);
        let mut kv = vec![
            ("ok", j::b(true)),
            ("path", j::a(self.path.iter().map(xz).collect())),
            (
                "place",
                j::a(self.place.iter().map(|c| j::cell(*c)).collect()),
            ),
            (
                "segments",
                j::a(
                    self.segments
                        .iter()
                        .map(|s| {
                            j::o(vec![
                                (
                                    "dir",
                                    j::a(vec![j::i(s.dir[0].into()), j::i(s.dir[1].into())]),
                                ),
                                ("cells", j::a(s.cells.iter().map(xz).collect())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("length", j::i(self.length as i64)),
        ];
        if toward {
            kv.push(("landed", j::b(self.landed)));
            kv.push(("stop", j::s(self.stop)));
        }
        j::o(kv)
    }
}
