//! src/stack/router.js: the router of the command stack (docs/implemented/COMMAND-STACK-v1.md), the only place that knows what to do when
//! an instruction's precondition does not hold. It reads the instruction's answer AND the state (enclosed? how far? what is in the hand?)
//! and writes the chain (travel, unstick, move, equip, obtain); after every step the state is read again. Rule-based on purpose.
//!
//! What the router needs from the layers above and beside it (the walkers, the experts, the goal layer, the caller's clock) is [`Deps`].

use crate::bot::Bot;
use crate::proto::json::Json;
use crate::skills::geometry::{ENTITY_REACH, EYE};
use crate::skills::motion::{feet_cell, AIM_REACH};
use crate::skills::planner::{self, ReachSet};
use crate::skills::runner::{j, Outcome, Reason};
use crate::skills::world::Wv;
use crate::skills::{exec::Io, ExecOpts, Rules};
use aipcore::stack::{stand_cells, AimTable, Query, Target as STarget};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MAX_STEPS: usize = 8;
/// across: farther than this the target is walked to in legs (travel), not planned in one go
pub const FAR: f64 = 28.0;
/// fewer reachable cells than this around the bot (planner reach, radius 32): a pocket or a shaft
pub const CLOSED: usize = 300;
/// router.js ROUTED
pub const ROUTED: [&str; 7] = [
    "mine",
    "place",
    "activate",
    "attack",
    "pickup",
    "tunnel",
    "set_contents",
];

pub type Step<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A travel target (env.travel's): x, z, and y / level when given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    pub x: i32,
    pub y: Option<i32>,
    pub z: i32,
    pub level: Option<i32>,
    pub near: f64,
    pub near_y: Option<f64>,
    pub deadline: Option<f64>,
}

/// The router's dependencies (router.js `deps`). `travel` is the walkers' (env.travel: NAV legs, the movement expert); the rest have the
/// answers JS gives when the dependency is absent.
pub trait Deps: Send {
    fn io(&self) -> &Arc<Io>;
    fn rules(&self) -> &Arc<Rules>;
    /// `deps.here()`: the bot's feet cell
    fn here(&self) -> [i32; 3] {
        feet_cell(self.io().bot().act.body.entity.pos)
    }
    /// `deps.exec(name, args, opts)`: the action layer
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, atomic: bool) -> Step<'a, Outcome> {
        let (io, rules) = (self.io().clone(), self.rules().clone());
        Box::pin(async move {
            crate::skills::execute(
                io,
                rules,
                name,
                &args,
                ExecOpts {
                    atomic,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    /// `deps.travel(target, opts)`
    fn travel<'a>(&'a mut self, to: Travel) -> Step<'a, Outcome>;
    /// `deps.escape(target)`: the stuck-escape expert (None: not in this environment)
    fn escape<'a>(&'a mut self, _target: Option<[i32; 3]>) -> Option<Step<'a, Outcome>> {
        None
    }
    /// `deps.obtain(item, count)`: the goal layer (None: not in this environment)
    fn obtain<'a>(&'a mut self, _item: &'a str, _count: i64) -> Option<Step<'a, Outcome>> {
        None
    }
    /// `deps.night()`: dig in at night under the open sky; Some((waited, ok)) when it waited
    fn night<'a>(&'a mut self) -> Option<Step<'a, Option<(f64, bool)>>> {
        None
    }
    fn cancelled(&self) -> bool {
        false
    }
    /// the caller's deadline on its clock (`deps.deadline`)
    fn deadline(&self) -> Option<f64> {
        None
    }
    /// the caller's clock (`deps.now || Date.now`): the bot's wall clock (ms)
    fn clock(&self) -> f64 {
        self.io().bot().act.at.wall
    }
    /// `deps.unmet`: an override of the preconditions (None: preconditions.rs)
    fn unmet(&mut self, _name: &str, _args: &Json) -> Option<Vec<Json>> {
        None
    }
}

/// What a goal works on (router.js `targetOf`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub block: bool,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// an entity's position
    pub pos: Option<[f64; 3]>,
}

/// router.js `targetOf`
pub fn target_of(bot: &Bot, name: &str, a: &Json) -> Option<Target> {
    let int = |k: &str| a.get(k).int().map(|v| v as i32);
    if matches!(name, "mine" | "place" | "activate" | "set_contents") {
        return Some(Target {
            block: true,
            x: int("x")?,
            y: int("y")?,
            z: int("z")?,
            pos: None,
        });
    }
    if name == "attack" || name == "pickup" {
        let st = &bot.session.state;
        let mut p: Option<[f64; 3]> = a
            .get("entity")
            .int()
            .and_then(|id| st.entity(id as i32))
            .map(|e| e.position);
        if p.is_none() {
            if let Some(item) = a.get("item").str() {
                let me = bot.act.body.entity.pos;
                let mut ds: Vec<_> = crate::skills::commands::entity::dropped_items(bot)
                    .into_iter()
                    .filter(|d| &*d.item.name == item)
                    .collect();
                ds.sort_by(|x, y| {
                    crate::skills::commands::entity::dist3(x.pos, me)
                        .partial_cmp(&crate::skills::commands::entity::dist3(y.pos, me))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                p = ds.first().map(|d| d.pos);
            }
        }
        let p = p?;
        return Some(Target {
            block: false,
            x: p[0].floor() as i32,
            y: p[1].floor() as i32,
            z: p[2].floor() as i32,
            pos: Some(p),
        });
    }
    None
}

thread_local! {
    static AIMS: std::cell::RefCell<Vec<(usize, std::rc::Rc<AimTable>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// src/core/stack.js `aimRows`: what a ray can hit per state (world.js `shapesOf`) and whether it has the outline of a target.
pub fn aim_table(reg: &crate::data::Registry) -> AimTable {
    let n = reg.state_count();
    let mut ints = Vec::with_capacity(n as usize * 3);
    let mut boxes = Vec::new();
    for s in 0..n {
        let named = reg.block_of_state(s).is_some();
        let sh = if named {
            crate::act::inputs::shapes_of(reg, s)
        } else {
            Vec::new()
        };
        ints.push((boxes.len() / 6) as u32);
        ints.push(sh.len() as u32);
        for q in &sh {
            boxes.extend_from_slice(q);
        }
        let name = reg.state_name(s);
        let fluidish = named
            && matches!(
                name,
                "air" | "cave_air" | "void_air" | "water" | "lava" | "bubble_column"
            );
        ints.push(u32::from(!fluidish));
    }
    AimTable::load(&ints, &boxes).unwrap_or_default()
}

fn aim_rc(bot: &Bot) -> std::rc::Rc<AimTable> {
    let k = Arc::as_ptr(&bot.kit) as usize;
    AIMS.with(|t| {
        let mut t = t.borrow_mut();
        if let Some((_, r)) = t.iter().find(|(kk, _)| *kk == k) {
            return r.clone();
        }
        let r = std::rc::Rc::new(aim_table(&bot.kit.reg));
        t.push((k, r.clone()));
        r
    })
}

struct Avoid<'w, 'a>(&'w mut Wv<'a>);
impl aipcore::world::Rules for Avoid<'_, '_> {
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64 {
        if kind == aipcore::route::RULE_AVOID_FLOOR {
            f64::from(u8::from(self.0.avoid_floor(x, y, z)))
        } else {
            0.0
        }
    }
}

/// router.js `standCells` (the Rust version the JS runs on Fabric 1.21.1: aipcore::stack): standing cells from which the target is within
/// reach (and in view), nearest to `here` first.
pub fn stand_cells_of(
    bot: &Bot,
    rules: &Rules,
    name: &str,
    t: &Target,
    here: [i32; 3],
    radius: i32,
    limit: usize,
) -> Vec<[i32; 3]> {
    let aim = aim_rc(bot);
    let mut w = Wv::of(bot, rules);
    stand_cells_in(&mut w, &bot.kit.table, &aim, name, t, here, radius, limit)
}

/// Whether every aim point of the block at `cell` seen from the standing cell `c` is behind an entity (another player digging the same
/// tree, a mob): the instruction refuses such a stance (`line_of_sight`, motion.rs `clear_of_entities`), so the router must not send the
/// bot there again (unit b2minea: two bots left at one spawn by a failed spreadplayers sent each other to the same cell until `stuck`).
/// A stance with no aim point in reach at all is left to the instruction (false).
pub fn view_blocked(
    w: &mut Wv,
    ents: &[crate::skills::motion::Ent],
    c: [i32; 3],
    cell: [i32; 3],
) -> bool {
    let eye = [
        f64::from(c[0]) + 0.5,
        f64::from(c[1]) + EYE,
        f64::from(c[2]) + 0.5,
    ];
    let pts = crate::skills::geometry::aim_points(eye, cell, w, AIM_REACH, None, 4);
    !pts.is_empty()
        && pts.iter().all(|p| {
            let d = [
                (p.point[0] - eye[0]) / p.dist,
                (p.point[1] - eye[1]) / p.dist,
                (p.point[2] - eye[2]) / p.dist,
            ];
            crate::skills::motion::entity_on_ray(ents, eye, d, p.dist).is_some()
        })
}

/// Two bots in one place make the same choices on the same tick (the same targets, the same stance) and block each other's aim for ever
/// (unit b2minea, mine_a-s009: two bots left at one spawn). The tie is broken by the entity id: a bot gives up a stance within a body of a
/// player whose id is lower than its own; that player keeps it.
pub fn yields_to(ents: &[crate::skills::motion::Ent], me: i32, c: [i32; 3]) -> bool {
    ents.iter().any(|e| {
        e.name == "player"
            && e.id < me
            && aipcore::jsmath::hypot2(
                f64::from(c[0]) + 0.5 - e.pos[0],
                f64::from(c[2]) + 0.5 - e.pos[2],
            ) < 1.2
            && (f64::from(c[1]) - e.pos[1]).abs() < 1.5
    })
}

/// [`stand_cells_of`] over any world view (the L3 fixtures).
#[allow(clippy::too_many_arguments)]
pub fn stand_cells_in(
    w: &mut Wv,
    table: &aipcore::table::Table,
    aim: &AimTable,
    name: &str,
    t: &Target,
    here: [i32; 3],
    radius: i32,
    limit: usize,
) -> Vec<[i32; 3]> {
    let Some(view) = w.view() else {
        return Vec::new();
    };
    let use_rules = w.has_avoid();
    let mut cells = aipcore::route::Cells::new(planner::Dyn(view), table, Avoid(w), use_rules);
    let target = if !t.block {
        let p = t.pos.unwrap_or([0.0; 3]);
        STarget::Entity(p[0], p[2])
    } else if name == "place" {
        STarget::Place
    } else {
        STarget::Block
    };
    let q = Query {
        target,
        t: (t.x, t.y, t.z),
        here: (f64::from(here[0]), f64::from(here[1]), f64::from(here[2])),
        radius,
        limit,
        reach: AIM_REACH - 0.5,
        entity_reach: ENTITY_REACH - 0.8,
        eye: EYE,
    };
    stand_cells(&mut cells, aim, &q)
        .into_iter()
        .map(|c| [c.0, c.1, c.2])
        .collect()
}

/// router.js `isClosed`
pub fn is_closed(reach: &ReachSet) -> bool {
    reach.cells.len() < CLOSED
}

/// One step of a chain (router.js `{do, ...}`).
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Travel {
        to: [i32; 3],
        exact: bool,
        why: Option<String>,
    },
    Unstick {
        region: usize,
        target: [i32; 3],
    },
    Move {
        to: [i32; 3],
    },
    Equip {
        item: String,
    },
    Obtain {
        item: String,
        count: i64,
    },
}

impl Do {
    pub fn name(&self) -> &'static str {
        match self {
            Do::Travel { .. } => "travel",
            Do::Unstick { .. } => "unstick",
            Do::Move { .. } => "move",
            Do::Equip { .. } => "equip",
            Do::Obtain { .. } => "obtain",
        }
    }
}

/// The router's memory across attempts (router.js `st`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct St {
    pub travelled: usize,
    pub escaped: usize,
}

/// `decide`'s answer: the steps, or a failure (reason, detail).
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Steps(Vec<Do>),
    Fail(Reason, Json),
}

/// The state `decide` reads besides the unmet conditions: computed from the bot (or given by a test).
pub struct View<'v> {
    pub target: Option<Target>,
    pub here: [i32; 3],
    /// the planner's reach from `here` (maxNodes 2500, radius 32), computed when needed
    pub reach: &'v mut dyn FnMut() -> ReachSet,
    /// `standCells(t, here)`
    pub cands: &'v mut dyn FnMut(&Target) -> Vec<[i32; 3]>,
}

fn hdist_i(a: [i32; 3], t: &Target) -> f64 {
    aipcore::jsmath::hypot2(f64::from(a[0] - t.x), f64::from(a[2] - t.z))
}

/// router.js `decide`: (unmet conditions, state) -> the steps to take now, or a failure.
pub fn decide(v: &mut View<'_>, unmet: &[Json], st: St) -> Decision {
    let mut needs: Vec<String> = Vec::new();
    for u in unmet {
        let n = u.get("need").str().unwrap_or("").to_string();
        if !needs.contains(&n) {
            needs.push(n);
        }
    }
    let has = |n: &str| needs.iter().any(|x| x == n);
    let mut steps: Vec<Do> = Vec::new();
    let here = v.here;
    let positional =
        has("chunk_loaded") || has("in_reach") || has("line_of_sight") || has("cell_free");
    if positional {
        let Some(t) = v.target else {
            return Decision::Fail(
                Reason::InvalidTarget,
                j::o(vec![("why", j::s("the target is gone"))]),
            );
        };
        let across = hdist_i(here, &t);
        if has("chunk_loaded") || across > FAR {
            if st.travelled > 0 {
                let why = if has("chunk_loaded") {
                    "the target chunk is still not loaded after a long walk toward it"
                } else {
                    "still far after a long walk toward it"
                };
                return Decision::Fail(
                    Reason::Unreachable,
                    j::o(vec![
                        ("why", j::s(why)),
                        ("across", j::n(crate::skills::runner::js_round(across))),
                    ]),
                );
            }
            steps.push(Do::Travel {
                to: [t.x, t.y, t.z],
                exact: false,
                why: None,
            });
        } else {
            let reach = (v.reach)();
            let cands = (v.cands)(&t);
            let open: Vec<[i32; 3]> = cands.iter().copied().filter(|c| reach.has(*c)).collect();
            if let Some(o) = open.first() {
                steps.push(Do::Move { to: *o });
            } else if cands.is_empty() {
                return Decision::Fail(
                    Reason::Unreachable,
                    j::o(vec![
                        ("why", j::s("no standing cell within reach of the target exists (it is inside rock)")),
                        ("region", j::i(reach.cells.len() as i64)),
                    ]),
                );
            } else if is_closed(&reach) {
                if st.escaped >= 2 {
                    return Decision::Fail(
                        Reason::Stuck,
                        j::o(vec![
                            ("why", j::s("enclosed, and two escapes did not open a way")),
                            ("region", j::i(reach.cells.len() as i64)),
                        ]),
                    );
                }
                steps.push(Do::Unstick {
                    region: reach.cells.len(),
                    target: [t.x, t.y, t.z],
                });
            } else if st.travelled < cands.len() && st.travelled < 3 {
                steps.push(Do::Travel {
                    to: cands[st.travelled],
                    exact: true,
                    why: Some(format!(
                        "no standing cell near the target is reachable on foot (candidates {}, region {})",
                        cands.len(),
                        reach.cells.len()
                    )),
                });
            } else if st.travelled == 0 {
                steps.push(Do::Travel {
                    to: [t.x, t.y, t.z],
                    exact: false,
                    why: Some(format!(
                        "no standing cell near the target is reachable by the planner (candidates {}, reachable {}, region {}, start {})",
                        cands.len(),
                        open.len(),
                        reach.cells.len(),
                        if reach.cells.is_empty() { "NOT a planner cell" } else { "in the planner" }
                    )),
                });
            } else {
                return Decision::Fail(
                    Reason::Unreachable,
                    j::o(vec![
                        (
                            "why",
                            j::s("no standing cell within reach of the target can be walked to"),
                        ),
                        ("candidates", j::i(cands.len() as i64)),
                    ]),
                );
            }
        }
    }
    for u in unmet {
        let need = u.get("need").str().unwrap_or("");
        if need == "tool_held" || need == "item_held" {
            let item = u.get("item").str().unwrap_or("").to_string();
            if !steps
                .iter()
                .any(|s| matches!(s, Do::Equip { item: i } if *i == item))
            {
                steps.push(Do::Equip { item });
            }
        }
    }
    for u in unmet {
        if u.get("need").str() == Some("item_in_pack") {
            let count = u.get("count").int().filter(|&c| c != 0).unwrap_or(1);
            steps.insert(
                0,
                Do::Obtain {
                    item: u.get("item").str().unwrap_or("").to_string(),
                    count,
                },
            );
        }
    }
    if steps.is_empty() && has("no_player_on_it") {
        return Decision::Fail(
            Reason::PreconditionFailed,
            j::o(vec![("why", j::s("another player stands on it"))]),
        );
    }
    if steps.is_empty() {
        return Decision::Fail(
            Reason::InvalidArgs,
            j::o(vec![(
                "why",
                j::s(&format!("no rule for {}", needs.join(", "))),
            )]),
        );
    }
    Decision::Steps(steps)
}

/// The state view of a live bot for [`decide`]: the reach search and the standing cells read the bot's world.
async fn decide_live(
    deps: &mut dyn Deps,
    goal: &(String, Json),
    unmet: &[Json],
    st: St,
) -> Decision {
    let io = deps.io().clone();
    let rules = deps.rules().clone();
    let here = deps.here();
    let target = target_of(&io.bot(), &goal.0, &goal.1);
    let mut yields = 0;
    let mut reach = || {
        let r = planner::reachable(&io.bot(), &rules, here, 2500.0, 32);
        yields += r.yields;
        r
    };
    let name = goal.0.clone();
    let mut cands = |t: &Target| {
        let b = io.bot();
        let cs = stand_cells_of(&b, &rules, &name, t, here, 5, 14);
        if !t.block || name == "place" {
            return cs;
        }
        let ents = crate::skills::motion::entities_of(&b);
        if ents.is_empty() {
            return cs;
        }
        let me = b.session.state.me.unwrap_or(i32::MAX);
        let mut w = Wv::of(&b, &rules);
        let clear: Vec<[i32; 3]> = cs
            .iter()
            .copied()
            .filter(|&c| {
                !view_blocked(&mut w, &ents, c, [t.x, t.y, t.z]) && !yields_to(&ents, me, c)
            })
            .collect();
        // every stance taken by entities now (a mob passing): the plain cells, as before, rather than `unreachable`
        if clear.is_empty() {
            cs
        } else {
            clear
        }
    };
    let d = decide(
        &mut View {
            target,
            here,
            reach: &mut reach,
            cands: &mut cands,
        },
        unmet,
        st,
    );
    // the JS reach search is sliced (reachableAsync): the event loop gets a turn at every slice boundary before the decision is used. Live
    // and replays with the slice markers: one slice wait per boundary (the driver's passes, or the recorded `turn` markers, come between
    // them, so a boundary that spans a physics tick delays the step as in the JS: the pit's L4, pit-jobs.md section 5); `Slices::Whole`:
    // one turn stands for all, as before. (The reach itself is still read on the world of the first slice.)
    if io.slices() != crate::skills::exec::Slices::Whole {
        for _ in 0..yields {
            crate::skills::exec::Slice::next(&io).await;
        }
    } else if yields > 0 {
        let after = io.sig().turns;
        crate::skills::exec::Turn {
            io: io.clone(),
            after,
        }
        .await;
    }
    d
}

fn ok_of(o: &Outcome) -> Json {
    j::b(o.ok)
}

/// router.js `perform`: one step through the action layer or the walkers.
pub async fn perform(deps: &mut dyn Deps, s: &Do) -> Outcome {
    match s {
        Do::Move { to } => deps.exec("move_to", j::cell(*to), true).await,
        Do::Travel { to, exact, .. } => {
            let deadline = deps.deadline();
            let t = if *exact {
                Travel {
                    x: to[0],
                    y: Some(to[1]),
                    z: to[2],
                    level: None,
                    near: 0.0,
                    near_y: Some(0.0),
                    deadline,
                }
            } else {
                Travel {
                    x: to[0],
                    y: Some(to[1]),
                    z: to[2],
                    level: Some(to[1]),
                    near: 3.0,
                    near_y: Some(3.0),
                    deadline,
                }
            };
            deps.travel(t).await
        }
        Do::Unstick { target, .. } => match deps.escape(Some(*target)) {
            Some(f) => f.await,
            None => Outcome::failed(
                Reason::Stuck,
                j::o(vec![(
                    "why",
                    j::s("no stuck-escape expert in this environment"),
                )]),
            ),
        },
        Do::Equip { item } => {
            deps.exec("equip", j::o(vec![("item", j::s(item))]), true)
                .await
        }
        Do::Obtain { item, count } => match deps.obtain(item, *count) {
            Some(f) => f.await,
            None => Outcome::failed(
                Reason::MissingItem,
                j::o(vec![
                    ("item", j::s(item)),
                    ("why", j::s("this environment cannot get items")),
                ]),
            ),
        },
    }
}

const FATAL: [Reason; 3] = [Reason::Died, Reason::Disconnected, Reason::Cancelled];

fn with_chain(mut r: Outcome, chain: &[Json]) -> Outcome {
    if !chain.is_empty() {
        r.detail = j::merge(r.detail, j::o(vec![("router", j::a(chain.to_vec()))]));
    }
    r
}

/// router.js `run(deps, goal)`: carry out the goal (an instruction and its arguments, as the top sends them); `detail.router` lists the steps.
pub async fn run(deps: &mut dyn Deps, name: &str, args: &Json) -> Outcome {
    let goal = (name.to_string(), args.clone());
    let mut chain: Vec<Json> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut st = St::default();
    let mut last: Option<Outcome> = None;
    if let Some(f) = deps.night() {
        if let Some((waited, ok)) = f.await {
            chain.push(j::o(vec![
                ("do", j::s("shelter")),
                ("waited", j::n(waited)),
                ("ok", j::b(ok)),
            ]));
        }
    }
    let late = |deps: &dyn Deps| deps.deadline().is_some_and(|d| deps.clock() > d);
    let last_reason = |last: &Option<Outcome>| {
        last.as_ref()
            .and_then(|l| l.reason)
            .filter(|r| !FATAL.contains(r))
            .unwrap_or(Reason::Stuck)
    };
    for i in 0..MAX_STEPS {
        if deps.cancelled() {
            return with_chain(Outcome::failed(Reason::Cancelled, j::o(vec![])), &chain);
        }
        if i > 0 && late(deps) {
            return with_chain(
                Outcome::failed(
                    Reason::Timeout,
                    j::o(vec![
                        ("why", j::s("the caller's deadline passed")),
                        (
                            "last",
                            last.as_ref().map_or(Json::Null, |l| l.detail.clone()),
                        ),
                    ]),
                ),
                &chain,
            );
        }
        let mut unmet: Vec<Json> = if i == 0 {
            match deps.unmet(name, args) {
                Some(u) => u,
                None => {
                    let io = deps.io().clone();
                    let rules = deps.rules().clone();
                    let mut b = io.bot();
                    crate::skills::preconditions::unmet(&mut b, &rules, name, args)
                }
            }
        } else {
            Vec::new()
        };
        if unmet.is_empty() {
            let r = deps.exec(name, args.clone(), true).await;
            if r.ok || r.reason != Some(Reason::PreconditionFailed) {
                return with_chain(r, &chain);
            }
            unmet = r.detail.get("unmet").items().to_vec();
        }
        let here = deps.here();
        let key = format!(
            "{:?}|{},{},{}",
            unmet
                .iter()
                .map(|u| format!(
                    "{}:{}",
                    u.get("need").str().unwrap_or(""),
                    u.get("item").str().unwrap_or("")
                ))
                .collect::<Vec<_>>(),
            here[0],
            here[1],
            here[2]
        );
        let n = seen.entry(key).or_insert(0);
        *n += 1;
        if *n > 2 {
            return with_chain(
                Outcome::failed(
                    last_reason(&last),
                    j::o(vec![
                        ("why", j::s("the same unmet precondition at the same place after two attempts to fix it")),
                        ("unmet", j::a(unmet.clone())),
                        ("last", last.as_ref().map_or(Json::Null, |l| l.detail.clone())),
                    ]),
                ),
                &chain,
            );
        }
        let steps = match decide_live(deps, &goal, &unmet, st).await {
            Decision::Fail(reason, detail) => {
                return with_chain(
                    Outcome::failed(
                        reason,
                        j::merge(detail, j::o(vec![("unmet", j::a(unmet.clone()))])),
                    ),
                    &chain,
                )
            }
            Decision::Steps(s) => s,
        };
        for s in &steps {
            if late(deps) {
                return with_chain(
                    Outcome::failed(
                        Reason::Timeout,
                        j::o(vec![
                            ("why", j::s("the caller's deadline passed")),
                            ("unmet", j::a(unmet.clone())),
                        ]),
                    ),
                    &chain,
                );
            }
            let sr = perform(deps, s).await;
            match s {
                Do::Travel { .. } => st.travelled += 1,
                Do::Unstick { .. } => st.escaped += 1,
                _ => {}
            }
            let fail_reason = if sr.ok {
                vec![]
            } else {
                vec![("reason", sr.reason.map_or(Json::Null, |r| j::s(r.as_str())))]
            };
            if let Do::Obtain { item, count } = s {
                let mut kv = vec![
                    ("do", j::s("obtain")),
                    ("item", j::s(item)),
                    ("count", j::i(*count)),
                    ("ok", ok_of(&sr)),
                ];
                kv.extend(fail_reason.clone());
                kv.push(("steps", sr.detail.get("steps").clone()));
                chain.push(j::o(kv));
            } else {
                let mut kv = vec![
                    ("do", j::s(s.name())),
                    (
                        "need",
                        j::a(unmet.iter().map(|u| u.get("need").clone()).collect()),
                    ),
                ];
                match s {
                    Do::Travel { to, why, .. } => {
                        if let Some(w) = why {
                            kv.push(("why", j::s(w)));
                        }
                        kv.push(("to", j::arr3(*to)));
                    }
                    Do::Move { to } => kv.push(("to", j::arr3(*to))),
                    Do::Equip { item } => kv.push(("item", j::s(item))),
                    Do::Unstick { region, .. } => kv.push(("region", j::i(*region as i64))),
                    Do::Obtain { .. } => {}
                }
                kv.push(("ok", ok_of(&sr)));
                kv.extend(fail_reason);
                chain.push(j::o(kv));
            }
            if !sr.ok && matches!(s, Do::Obtain { .. }) && sr.reason == Some(Reason::MissingTool) {
                return with_chain(sr, &chain);
            }
            if !sr.ok {
                let fatal = sr.reason.is_some_and(|r| FATAL.contains(&r));
                last = Some(sr.clone());
                if fatal {
                    return with_chain(sr, &chain);
                }
                break;
            }
        }
    }
    with_chain(
        Outcome::failed(
            last_reason(&last),
            j::o(vec![
                (
                    "why",
                    j::s(&format!("the router gave up after {MAX_STEPS} attempts")),
                ),
                (
                    "last",
                    last.as_ref().map_or(Json::Null, |l| l.detail.clone()),
                ),
            ]),
        ),
        &chain,
    )
}
