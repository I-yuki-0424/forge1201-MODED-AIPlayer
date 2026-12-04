//! Port of src/build/place.js (docs/proposed/bot-rust/build-crews.md): where a survival player stands and what it clicks to put a block
//! state into a cell: a face of a neighbouring block that its eye sees FIRST along the look ray (what the crosshair of a vanilla client
//! would pick), within reach, such that vanilla's rules (vanilla.rs) give exactly the wanted state. Pure: the world is an accessor.
//!
//! src/build/fastblock.js (a shared prismarine Block per state id) is a registry lookup here: [`block_of_state`].

use super::rules::vec_of;
use super::state::{self as S, St};
use super::vanilla::{self as V, Click};
use crate::act::jsmath::atan2;
use crate::data::{Box6, Registry};
use crate::work::js::{self, hypot, hypot3, Props};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// The client picks up to 4.5 from the eye.
pub const REACH: f64 = 4.4;
pub const EYE: f64 = 1.62;
pub const EYE_SNEAK: f64 = 1.27;

/// `PLACED`: the properties a placement decides (the rest is set by clicks afterwards or is the block's default).
pub fn placed(k: &str) -> bool {
    matches!(
        k,
        "facing"
            | "half"
            | "type"
            | "axis"
            | "face"
            | "shape"
            | "part"
            | "hinge"
            | "hanging"
            | "attachment"
            | "rotation"
            | "orientation"
            | "vertical_direction"
    )
}

/// A block as the click search reads it: its name, string properties and outline boxes (cell-local). An empty `shapes` is JS's
/// `shapes` undefined or `[]` (every reader treats both alike).
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub name: String,
    pub props: Props,
    pub shapes: Vec<Box6>,
}
/// A shared block (JS shares one frozen object per state).
pub type Blk = Arc<Block>;

impl Block {
    pub fn new(name: &str, props: Props, shapes: Vec<Box6>) -> Blk {
        Arc::new(Block {
            name: name.to_string(),
            props,
            shapes,
        })
    }
    fn st(&self) -> St {
        St {
            name: self.name.clone(),
            props: self.props.clone(),
        }
    }
}

/// `AIR`: `{name: 'air', props: {}, shapes: []}`.
pub fn air() -> Blk {
    static A: OnceLock<Blk> = OnceLock::new();
    A.get_or_init(|| Block::new("air", Vec::new(), Vec::new()))
        .clone()
}

/// A world accessor: the block at a cell, None when its chunk is not loaded.
pub trait PlaceWorld {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<Blk>;
}

/// fastblock.js `entry(bot, id)` as `botWorld` returns it: `AIR` for air, cave air and void air, else the state's name, properties
/// (strings, in prismarine-block's `getProperties` order: the block's property list REVERSED, the order JS iterates them in) and
/// collision boxes (`[]` when unknown).
pub fn block_of_state(reg: &Registry, id: u32) -> Blk {
    let st = super::facts::seen_of(reg, id);
    if S::is_air(&st.name) {
        return air();
    }
    let mut props = st.props;
    props.reverse();
    Arc::new(Block {
        name: st.name,
        props,
        shapes: reg.shapes(id).map(<[Box6]>::to_vec).unwrap_or_default(),
    })
}

/// `botWorld(bot, over)`: a world accessor over a bot's view (state ids through the registry) with `over`, the cells the caller has just
/// changed: (x, y, z) -> Some(block), or None, which reads as JS's `null` there: an unloaded cell (callers put `AIR` for air).
pub struct BotWorld<'a, W: aipcore::world::World> {
    world: RefCell<W>,
    reg: &'a Registry,
    cache: RefCell<HashMap<u32, Blk>>,
    pub over: HashMap<(i32, i32, i32), Option<Blk>>,
}

impl<'a, W: aipcore::world::World> BotWorld<'a, W> {
    pub fn new(world: W, reg: &'a Registry) -> BotWorld<'a, W> {
        BotWorld {
            world: RefCell::new(world),
            reg,
            cache: RefCell::new(HashMap::new()),
            over: HashMap::new(),
        }
    }
    pub fn with_over(
        world: W,
        reg: &'a Registry,
        over: HashMap<(i32, i32, i32), Option<Blk>>,
    ) -> BotWorld<'a, W> {
        BotWorld {
            over,
            ..BotWorld::new(world, reg)
        }
    }
}

impl<W: aipcore::world::World> PlaceWorld for BotWorld<'_, W> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<Blk> {
        if let Some(o) = self.over.get(&(x, y, z)) {
            return o.clone();
        }
        let id = self.world.borrow_mut().state(x, y, z)?;
        let mut c = self.cache.borrow_mut();
        Some(
            c.entry(id)
                .or_insert_with(|| block_of_state(self.reg, id))
                .clone(),
        )
    }
}

fn is_air(b: Option<&Block>) -> bool {
    b.is_none_or(|b| S::is_air(&b.name))
}
fn is_fluid(b: Option<&Block>) -> bool {
    b.is_some_and(|b| b.name == "water" || b.name == "lava" || b.name == "bubble_column")
}

/// `full(b)`: one box, the whole cell.
pub fn full(b: Option<&Block>) -> bool {
    b.is_some_and(|b| b.shapes.len() == 1 && b.shapes[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}

/// A face of a block's outline: the axis it is normal to, its plane (cell-local), its rectangle on the two other axes (in `others` order).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub axis: usize,
    pub plane: f64,
    pub rect: [[f64; 2]; 2],
    pub others: [usize; 2],
}

fn axis_of(v: [i32; 3]) -> usize {
    if v[0] != 0 {
        0
    } else if v[1] != 0 {
        1
    } else {
        2
    }
}

/// `faceOf` over a list of boxes.
pub fn face_of_shapes(shapes: &[Box6], dir: &str) -> Option<Face> {
    if shapes.is_empty() {
        return None;
    }
    // JS reads VEC[dir] of a name that is no direction as undefined and throws: unreachable (every caller passes a direction)
    let v = vec_of(dir)?;
    let ax = axis_of(v);
    let sign = v[ax];
    let mut best: Option<(f64, &Box6)> = None;
    for s in shapes {
        let (lo, hi) = (s[ax], s[ax + 3]);
        let pl = if sign > 0 { hi } else { lo };
        let better = match best {
            None => true,
            Some((b, _)) => {
                if sign > 0 {
                    pl > b
                } else {
                    pl < b
                }
            }
        };
        if better {
            best = Some((pl, s));
        }
    }
    let (pl, s) = best?;
    let o = match ax {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    Some(Face {
        axis: ax,
        plane: pl,
        rect: [[s[o[0]], s[o[0] + 3]], [s[o[1]], s[o[1] + 3]]],
        others: o,
    })
}

/// `faceOf(b, dir)`: the face of block b that points along `dir`, or None.
pub fn face_of(b: Option<&Block>, dir: &str) -> Option<Face> {
    face_of_shapes(&b?.shapes, dir)
}

/// The cells a ray enters first: `rayFirst`'s result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub cell: [i32; 3],
    pub prev: Option<[i32; 3]>,
    /// the cell is not loaded
    pub unknown: bool,
}

/// The marker of a cell coordinate JS computes as NaN (a ray of length 0 that starts in an empty cell: never asked by the callers).
pub const NAN_CELL: i32 = i32::MIN;

fn js_sign(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        v
    } else if v > 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// `rayFirst(world, a, b)`: walk the ray a -> b cell by cell: the first cell (other than air or fluid) it enters, and the cell before.
pub fn ray_first<Wd: PlaceWorld + ?Sized>(world: &Wd, a: [f64; 3], b: [f64; 3]) -> Option<Ray> {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = hypot3(d[0], d[1], d[2]);
    let dir = d.map(|v| v / len);
    let step = dir.map(js_sign);
    let mut cell = a.map(f64::floor);
    let t_d = dir.map(|v| {
        if v == 0.0 {
            f64::INFINITY
        } else {
            (1.0 / v).abs()
        }
    });
    let mut t_m = [0usize, 1, 2].map(|i| {
        if step[i] == 0.0 {
            f64::INFINITY
        } else {
            (if step[i] > 0.0 {
                cell[i] + 1.0 - a[i]
            } else {
                a[i] - cell[i]
            }) * t_d[i]
        }
    });
    let ic = |c: [f64; 3]| c.map(|v| if v.is_finite() { v as i32 } else { NAN_CELL });
    let mut prev: Option<[i32; 3]> = None;
    for _ in 0..64 {
        let c = ic(cell);
        if !cell.iter().all(|v| v.is_finite()) {
            // JS reads the cell 'x,y,NaN': no chunk there
            return Some(Ray {
                cell: c,
                prev,
                unknown: true,
            });
        }
        let blk = world.block(c[0], c[1], c[2]);
        let Some(blk) = blk else {
            return Some(Ray {
                cell: c,
                prev,
                unknown: true,
            });
        };
        if !is_air(Some(&blk)) && !is_fluid(Some(&blk)) {
            return Some(Ray {
                cell: c,
                prev,
                unknown: false,
            });
        }
        prev = Some(c);
        let k = if t_m[0] < t_m[1] {
            if t_m[0] < t_m[2] {
                0
            } else {
                2
            }
        } else if t_m[1] < t_m[2] {
            1
        } else {
            2
        };
        if t_m[k] > len + 1e-9 {
            return None;
        }
        cell[k] += step[k];
        t_m[k] += t_d[k];
    }
    None
}

/// `sturdy(b, towards)`: is the face of block b toward direction `towards` sturdy (something can hang on it)? A full cube, or a box that
/// covers that face.
pub fn sturdy(b: Option<&Block>, towards: &str) -> bool {
    if is_air(b) || is_fluid(b) {
        return false;
    }
    if full(b) {
        return true;
    }
    let Some(f) = face_of(b, towards) else {
        return false;
    };
    let Some(v) = vec_of(towards) else {
        return false;
    };
    let boundary = if v[f.axis] > 0 { 1.0 } else { 0.0 };
    (f.plane - boundary).abs() < 1e-6 && f.rect.iter().all(|r| r[0] <= 1e-6 && r[1] >= 1.0 - 1e-6)
}

/// A feet cell to click from; `lean` [dx, dz]: the bot sneaks to that edge of its cell and leans over it (the eye 0.6 out).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Station {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub lean: Option<[i32; 2]>,
}

impl Station {
    pub fn at(c: [i32; 3]) -> Station {
        Station {
            x: c[0],
            y: c[1],
            z: c[2],
            lean: None,
        }
    }
}

/// The rotation sent with a flexible-placement click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub yaw: f64,
    pub pitch: f64,
}

/// One way to place a state: `ways`' result entries.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub station: Station,
    /// the station's index in the list given
    pub si: usize,
    pub face: &'static str,
    /// the clicked block
    pub n: [i32; 3],
    pub hit: [f64; 3],
    pub look: [f64; 3],
    pub sneak: bool,
    pub lean: Option<[i32; 2]>,
    pub aim: Option<Aim>,
    /// a click on the bottom face of the block the bot stands on (under the feet)
    pub under: bool,
}

/// `ways`' options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaysOpts {
    pub max: usize,
    pub reach: f64,
    pub sneak_always: bool,
    pub no_under: bool,
}
impl Default for WaysOpts {
    fn default() -> WaysOpts {
        WaysOpts {
            max: 1,
            reach: REACH,
            sneak_always: false,
            no_under: false,
        }
    }
}

/// `EXACT`: exact looks for flexible placement: the four cardinals level, and each tilted to almost straight down and up.
pub fn exact() -> &'static [[f64; 3]; 12] {
    static E: OnceLock<[[f64; 3]; 12]> = OnceLock::new();
    E.get_or_init(|| {
        let mut out = [[0.0; 3]; 12];
        let mut n = 0;
        for (x, z) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
            out[n] = [x, 0.0, z];
            out[n + 1] = [x * 0.02, -1.0, z * 0.02];
            out[n + 2] = [x * 0.02, 1.0, z * 0.02];
            n += 3;
        }
        out
    })
}

fn aim_of(lk: [f64; 3]) -> Aim {
    Aim {
        yaw: atan2(-lk[0], -lk[2]),
        pitch: atan2(lk[1], hypot(lk[0], lk[2])),
    }
}

/// The outline (what the crosshair hits) of a block with no collision box, close to vanilla's for the common ones.
pub fn outline_of(name: &str) -> Vec<Box6> {
    let n = S::bare(name);
    if matches!(
        n,
        "torch" | "soul_torch" | "redstone_torch" | "copper_torch"
    ) {
        return vec![[0.375, 0.0, 0.375, 0.625, 0.625, 0.625]];
    }
    // /(^redstone_wire|^tripwire$|_carpet$|^moss_carpet$|_rail$|^rail$|_pressure_plate$|^lily_pad$|^snow$)/ (the first is a prefix)
    if n.starts_with("redstone_wire")
        || n == "tripwire"
        || n.ends_with("_carpet")
        || n.ends_with("_rail")
        || n == "rail"
        || n.ends_with("_pressure_plate")
        || n == "lily_pad"
        || n == "snow"
    {
        return vec![[0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]];
    }
    vec![[0.25, 0.0, 0.25, 0.75, 0.5, 0.75]]
}

fn chest_end(n: &str) -> bool {
    n.ends_with("chest")
}

/// The direction whose vector is (dx, dy, dz) (`Object.keys(VEC).find`).
fn dir_of(d: [i32; 3]) -> Option<&'static str> {
    V::DIRS.iter().copied().find(|k| vec_of(k) == Some(d))
}

/// `ways(world, T, want, item, stations, opts)`: ways to put `want` (normalised) into cell T with `item`, from the feet cells `stations`
/// (nearest first), at most `max`. Empty when no station sees a face that gives the state.
pub fn ways<Wd: PlaceWorld + ?Sized>(
    world: &Wd,
    t: [i32; 3],
    want: &St,
    item: &str,
    stations: &[Station],
    o: &WaysOpts,
) -> Vec<Way> {
    let mut out = Vec::new();
    let want_d = S::decided_props(&want.name, &want.props);
    let at_b = |dx: i32, dy: i32, dz: i32| world.block(t[0] + dx, t[1] + dy, t[2] + dz);
    let at = |dx: i32, dy: i32, dz: i32| at_b(dx, dy, dz).map(|b| b.st());
    let solid = |dx: i32, dy: i32, dz: i32| {
        let b = at_b(dx, dy, dz);
        match dir_of([-dx, -dy, -dz]) {
            Some(towards) => sturdy(b.as_deref(), towards),
            // JS: sturdy(b, undefined) is true for a full block and throws otherwise; predict asks only for the six neighbours
            None => !is_air(b.as_deref()) && !is_fluid(b.as_deref()) && full(b.as_deref()),
        }
    };
    let want_bare = S::bare(&want.name);
    let ok_props = |gp: &Props, chest_right: bool| {
        for (k, val) in &want_d {
            if !placed(k) {
                continue;
            }
            match js::get(gp, k) {
                None => return false,
                Some(g) if g == val => {}
                Some(g) => {
                    if !(chest_right
                        && k == "type"
                        && chest_end(&want.name)
                        && val == "right"
                        && g == "single")
                    {
                        return false;
                    }
                }
            }
        }
        true
    };
    for f in V::DIRS {
        let Some(v) = vec_of(f) else { continue };
        let n = [t[0] - v[0], t[1] - v[1], t[2] - v[2]];
        let nb = world.block(n[0], n[1], n[2]);
        let Some(nb) = nb else { continue };
        if is_air(Some(&*nb)) || is_fluid(Some(&*nb)) {
            continue;
        }
        let shapes: Vec<Box6> = if nb.shapes.is_empty() {
            outline_of(&nb.name)
        } else if nb.shapes.iter().any(|q| q[4] > 1.0) {
            nb.shapes
                .iter()
                .map(|q| [q[0], q[1], q[2], q[3], q[4].min(1.0), q[5]])
                .collect()
        } else {
            nb.shapes.clone()
        };
        let Some(face) = face_of_shapes(&shapes, f) else {
            continue;
        };
        let sneak0 = o.sneak_always
            || V::interactive(&nb.name)
            || (chest_end(want_bare)
                && js::get(&want.props, "type")
                    .filter(|s| !s.is_empty())
                    .unwrap_or("single")
                    != "left");
        for (si, s) in stations.iter().enumerate() {
            if s.x == t[0] && s.z == t[2] && (s.y == t[1] || s.y + 1 == t[1]) {
                continue;
            }
            // under the feet: standing on the block over the cell, its bottom face is clicked and the block goes into the cell below
            if !o.no_under
                && f == "down"
                && s.x == t[0]
                && s.z == t[2]
                && s.y == t[1] + 2
                && s.lean.is_none()
            {
                let p = [n[0] as f64 + 0.5, n[1] as f64 + 1e-4, n[2] as f64 + 0.5];
                for lk in exact().iter().filter(|l| l[1] < 0.0) {
                    let got = V::predict(
                        item,
                        &Click {
                            face: f,
                            hit_y: p[1] - t[1] as f64,
                            hit_xz: [p[0] - t[0] as f64, p[2] - t[2] as f64],
                            look: *lk,
                            sneak: sneak0,
                            at: &at,
                            solid: &solid,
                        },
                    );
                    let Some(got) = got else { continue };
                    if S::bare(&got.name) != want_bare {
                        continue;
                    }
                    if !ok_props(&got.props, false) {
                        continue;
                    }
                    out.push(Way {
                        station: *s,
                        si,
                        face: f,
                        n,
                        hit: p,
                        look: *lk,
                        sneak: sneak0,
                        lean: None,
                        aim: Some(aim_of(*lk)),
                        under: true,
                    });
                    if out.len() >= o.max {
                        return out;
                    }
                    break;
                }
                continue;
            }
            let sneak = sneak0 || s.lean.is_some();
            let (lx, lz) = match s.lean {
                Some(l) => (l[0] as f64 * 0.6, l[1] as f64 * 0.6),
                None => (0.0, 0.0),
            };
            let eye = [
                s.x as f64 + 0.5 + lx,
                s.y as f64 + if sneak { EYE_SNEAK } else { EYE },
                s.z as f64 + 0.5 + lz,
            ];
            let vf = v.map(|x| x as f64);
            for (u, w) in [
                (0.5, 0.5),
                (0.2, 0.5),
                (0.8, 0.5),
                (0.5, 0.2),
                (0.5, 0.8),
                (0.2, 0.2),
                (0.8, 0.8),
                (0.2, 0.8),
                (0.8, 0.2),
            ] {
                let [ra, rb] = face.rect;
                let mut p = [0.0f64; 3];
                p[face.axis] = n[face.axis] as f64 + face.plane - vf[face.axis] * 1e-4;
                p[face.others[0]] = n[face.others[0]] as f64 + ra[0] + (ra[1] - ra[0]) * u;
                p[face.others[1]] = n[face.others[1]] as f64 + rb[0] + (rb[1] - rb[0]) * w;
                let look = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
                if look[0] * vf[0] + look[1] * vf[1] + look[2] * vf[2] >= 0.0 {
                    continue;
                }
                if hypot3(look[0], look[1], look[2]) > o.reach {
                    continue;
                }
                let Some(hit) = ray_first(world, eye, p) else {
                    continue;
                };
                if hit.unknown || hit.cell != n {
                    continue;
                }
                if hit.prev != Some(t) {
                    continue;
                }
                // the look sent with the click: the eye's own ray to the hit point, else one of the exact looks (Tweakeroo's flexible
                // placement: the server takes the facing from the player's rotation and checks only the face and the hit point)
                let mut good: Option<([f64; 3], Option<Aim>)> = None;
                for (li, lk) in std::iter::once(&look).chain(exact().iter()).enumerate() {
                    let got = V::predict(
                        item,
                        &Click {
                            face: f,
                            hit_y: p[1] - t[1] as f64,
                            hit_xz: [p[0] - t[0] as f64, p[2] - t[2] as f64],
                            look: *lk,
                            sneak,
                            at: &at,
                            solid: &solid,
                        },
                    );
                    let Some(got) = got else { continue };
                    if S::bare(&got.name) != want_bare {
                        continue;
                    }
                    if ok_props(&got.props, true) {
                        good = Some((*lk, (li != 0).then(|| aim_of(*lk))));
                        break;
                    }
                }
                let Some((lk, aim)) = good else { continue };
                out.push(Way {
                    station: *s,
                    si,
                    face: f,
                    n,
                    hit: p,
                    look: lk,
                    sneak,
                    lean: s.lean,
                    aim,
                    under: false,
                });
                if out.len() >= o.max {
                    return out;
                }
                break;
            }
        }
    }
    out
}

/// What `clickable` returns: the face of the cell's own block, the hit point and the look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clickable {
    pub face: &'static str,
    pub hit: [f64; 3],
    pub look: [f64; 3],
}

/// `clickable(world, T, s, {reach, faces})`: a face of cell T's own block the eye at station s (standing, not sneaking) sees first, for
/// clicks on a placed block (notes, delays, opening, digging), or None.
pub fn clickable<Wd: PlaceWorld + ?Sized>(
    world: &Wd,
    t: [i32; 3],
    s: [i32; 3],
    reach: f64,
    faces: Option<&[&'static str]>,
) -> Option<Clickable> {
    let blk = world.block(t[0], t[1], t[2])?;
    if is_air(Some(&*blk)) || is_fluid(Some(&*blk)) {
        return None;
    }
    let outline;
    let shapes: &[Box6] = if blk.shapes.is_empty() {
        outline = outline_of(&blk.name);
        &outline
    } else {
        &blk.shapes
    };
    let eye = [s[0] as f64 + 0.5, s[1] as f64 + EYE, s[2] as f64 + 0.5];
    for &f in faces.unwrap_or(&V::DIRS[..]) {
        let Some(face) = face_of_shapes(shapes, f) else {
            continue;
        };
        let Some(v) = vec_of(f) else { continue };
        let vf = v.map(|x| x as f64);
        let tf = t.map(|x| x as f64);
        let mut p = [0.0f64; 3];
        p[face.axis] = tf[face.axis] + face.plane - vf[face.axis] * 1e-4;
        p[face.others[0]] = tf[face.others[0]] + (face.rect[0][0] + face.rect[0][1]) / 2.0;
        p[face.others[1]] = tf[face.others[1]] + (face.rect[1][0] + face.rect[1][1]) / 2.0;
        let look = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        if look[0] * vf[0] + look[1] * vf[1] + look[2] * vf[2] >= 0.0
            || hypot3(look[0], look[1], look[2]) > reach
        {
            continue;
        }
        if let Some(hit) = ray_first(world, eye, p) {
            if !hit.unknown && hit.cell == t {
                return Some(Clickable {
                    face: f,
                    hit: p,
                    look,
                });
            }
        }
    }
    None
}

/// The click-search cases of tests/test_build2_pure.js and the block reads of tests/test_build_fastblock_pure.js.
#[cfg(test)]
mod tests {
    use super::*;

    const CUBE: Box6 = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    /// A world as a map of cells, AIR elsewhere.
    struct MapWorld(HashMap<(i32, i32, i32), Blk>);
    impl PlaceWorld for MapWorld {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<Blk> {
            Some(self.0.get(&(x, y, z)).cloned().unwrap_or_else(air))
        }
    }
    fn stone() -> Blk {
        Block::new("stone", Vec::new(), vec![CUBE])
    }
    fn st(n: &str, p: &[(&str, &str)]) -> St {
        St::new(
            n,
            p.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }
    fn floor(y: i32, r: i32) -> HashMap<(i32, i32, i32), Blk> {
        let mut m = HashMap::new();
        for x in -r..=r {
            for z in -r..=r {
                m.insert((x, y, z), stone());
            }
        }
        m
    }

    #[test]
    fn the_click_search() {
        let mut m = MapWorld(floor(-1, 3));
        let mut stations = Vec::new();
        for x in -3..=3 {
            for z in -3..=3 {
                stations.push(Station::at([x, 0, z]));
            }
        }
        stations.sort_by(|a, b| {
            hypot(a.x as f64, a.z as f64)
                .partial_cmp(&hypot(b.x as f64, b.z as f64))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let o = WaysOpts::default();
        let rep = st("repeater", &[("facing", "north"), ("delay", "3")]);
        let w = ways(&m, [0, 0, 0], &rep, "repeater", &stations, &o);
        let w = w.first().expect("a way");
        assert!(w.face == "up" && (w.station.z < 0 || w.aim.is_some()));
        if let Some(a) = w.aim {
            assert!((a.yaw.cos() + 1.0).abs() < 1e-6 || (a.yaw.cos() - 1.0).abs() < 1e-6);
        }
        assert!(
            ways(&m, [0, 2, 0], &st("stone", &[]), "stone", &stations, &o).is_empty(),
            "nothing to click on in the air"
        );
        // a wall between the eye and the face: not that station
        m.0.insert((0, 0, -1), stone());
        m.0.insert((0, 1, -1), stone());
        let rep2 = st("repeater", &[("facing", "north")]);
        assert!(ways(
            &m,
            [0, 0, 0],
            &rep2,
            "repeater",
            &[Station::at([0, 0, -2])],
            &o
        )
        .is_empty());
    }

    #[test]
    fn flexible_placement_sends_the_exact_look() {
        let m = MapWorld(floor(0, 4));
        let want = st(
            "comparator",
            &[
                ("facing", "east"),
                ("mode", "compare"),
                ("powered", "false"),
            ],
        );
        let w = ways(
            &m,
            [0, 1, 0],
            &want,
            "comparator",
            &[Station::at([0, 1, -2])],
            &WaysOpts::default(),
        );
        let w = w.first().expect("a way");
        let a = w.aim.expect("the exact look is sent");
        let lk = [-a.yaw.sin(), 0.0, -a.yaw.cos()];
        let got = V::predict(
            "comparator",
            &Click {
                face: w.face,
                hit_y: w.hit[1] - 1.0,
                hit_xz: [w.hit[0], w.hit[2]],
                look: lk,
                sneak: false,
                at: &|_, _, _| None,
                solid: &|_, _, _| true,
            },
        )
        .expect("a state");
        assert_eq!(got.prop("facing"), Some("east"));
        assert!((atan2(-lk[0], -lk[2]) - a.yaw).abs() < 1e-9);
    }

    #[test]
    fn a_wall_on_a_wall_clicks_the_outline_top() {
        let mut m = floor(-1, 3);
        m.insert(
            (0, 0, 0),
            Block::new(
                "stone_brick_wall",
                Vec::new(),
                vec![[0.25, 0.0, 0.25, 0.75, 1.5, 0.75]],
            ),
        );
        let w = ways(
            &MapWorld(m),
            [0, 1, 0],
            &st("stone_brick_wall", &[]),
            "stone_brick_wall",
            &[Station::at([1, 0, 1]), Station::at([2, 0, 0])],
            &WaysOpts::default(),
        );
        let w = w.first().expect("a way");
        assert!(w.face == "up" && (w.hit[1] - 1.0).abs() < 1e-3, "{w:?}");
    }

    struct Ids(HashMap<(i32, i32, i32), u32>);
    impl aipcore::world::World for &Ids {
        fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
            if x >= 16 || z >= 16 {
                return None;
            }
            Some(self.0.get(&(x, y, z)).copied().unwrap_or(0))
        }
    }

    #[test]
    fn bot_world_reads_states_through_the_registry() {
        let reg = Registry::vanilla();
        let names = [
            "stone",
            "hopper",
            "smooth_stone_slab",
            "oak_stairs",
            "redstone_wire",
            "water",
            "glass",
            "white_bed",
            "air",
            "spruce_trapdoor",
            "comparator",
            "sticky_piston",
        ];
        let mut ids = HashMap::new();
        let mut k = 0;
        for n in names {
            let b = reg.block_by_name(n).expect("block");
            let mut s = b.min_state;
            while s <= b.max_state.min(b.min_state + 40) {
                ids.insert((k % 16, 64 + k / 256, (k / 16) % 16), s);
                k += 1;
                s += 7;
            }
        }
        let w = Ids(ids);
        let bw = BotWorld::new(&w, &reg);
        for (&(x, y, z), &s) in &w.0 {
            let b = bw.block(x, y, z).expect("loaded");
            let seen = super::super::facts::seen_of(&reg, s);
            if S::is_air(&seen.name) {
                assert_eq!(b.name, "air");
                continue;
            }
            assert_eq!(b.name, seen.name);
            let mut p = seen.props;
            p.reverse();
            assert_eq!(b.props, p);
            assert_eq!(
                b.shapes,
                reg.shapes(s).map(<[Box6]>::to_vec).unwrap_or_default()
            );
        }
        assert!(bw.block(40, 64, 40).is_none(), "no chunk: None");
        // over: a cell the caller changed wins; None reads as not loaded
        let mut bw = bw;
        bw.over.insert((0, 64, 0), Some(air()));
        bw.over.insert((1, 64, 0), None);
        assert_eq!(
            bw.block(0, 64, 0).map(|b| b.name.clone()),
            Some("air".into())
        );
        assert!(bw.block(1, 64, 0).is_none());
        // negative control: the next state id is another block state
        let h = reg.block_by_name("hopper").expect("hopper").min_state;
        assert_ne!(block_of_state(&reg, h), block_of_state(&reg, h + 1));
    }
}
