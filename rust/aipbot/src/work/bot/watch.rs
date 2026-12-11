//! src/work/bot/reflex.js `attach`: the reflex watcher of one bot (falls: a water bucket or a block under the feet; lava; breath; buried; the
//! fight), on the physics tick, independent of what the bot is doing. Its pure parts are [`super::reflex`].
//!
//! The JS watcher is a `physicsTick` listener: it decides at the tick (after the step, before the tick's position update), sets
//! `bot.__preempt` (here `Rules::preempt`, which the runner reads at each tick: the running command ends `cancelled`) and starts the reflex as an
//! async function whose first synchronous part runs inside the listener. Here the reflex is an explicit state machine ([`Run`]) with the JS's
//! awaits as its [`Wait`]s, so that its driver resumes it at exactly the moments the JS event loop would:
//!
//! - [`Wait::Micro`]: a promise that settles at the next microtask checkpoint (an equip without window clicks, `bot.look` / `lookAt` with
//!   force, `Promise.resolve().then`): after the tick's position update when the reflex was started (or resumed) by the tick's listener,
//!   at once when it was resumed by a timer;
//! - [`Wait::Sleep`]: `await sleep(ms)` (a `setTimeout`): live, when the bot's wall clock has passed it; in the replay, at the recorded timer
//!   (corpus FORMAT 7 `timer` kind `sleep` with `rx`);
//! - [`Wait::Tick`]: src/skills/inputs.js `tick(bot)` (the next physicsTick, or 120 ms);
//! - [`Wait::Dig`]: `await bot.dig(b, true)`: the dig ends.
//!
//! The host (`host::service::brain::SvcBrain`) calls [`Watcher::tick`] from its physicsTick and [`Watcher::after`] after the position update
//! (before the command resumes: the reflex's microtasks were queued first); the corpus replay (`work::bot::l4_reflex`) drives the same calls
//! from the recording. What the reflex does to the bot goes through the same `Bot` methods mineflayer's helpers became (look, controls,
//! select / equip, attack, activateItem, dig, the body's frames).
//!
//! Kept as in the JS (each to change in both runtimes after the switch): a dig that ends counts as dug whether the server confirmed it or the
//! dig was stopped (mineflayer rejects a stopped dig: only the buried reflex's count differs); an equip that needs window clicks writes them
//! at once and settles at the next checkpoint (the native inventory); the fall's block goes in through the body (NATIVE_INPUTS on Fabric
//! 1.21.1), mineflayer's `placeBlock` path is not ported.

use super::ranged;
use super::reflex::{
    air_near, ceiling_above, drop_below, escape_cell, FALL_MIN, LAVA_MS, WATER_AT,
};
use super::Pack;
use crate::act::inputs::{Cell, Frame};
use crate::act::jsmath::atan2;
use crate::act::Key;
use crate::bot::Bot;
use crate::proto::json::Json;
use crate::skills::options::{dim_of, Rules, Temp};
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use std::sync::atomic::Ordering;

/// What a running reflex waits for (the JS await it stands at).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// settles at the next microtask checkpoint
    Micro,
    /// `await sleep(ms)` armed at wall `at`
    Sleep { ms: f64, at: f64 },
    /// inputs.js `tick(bot)` armed at wall `at`: the next physicsTick, or 120 ms
    Tick { at: f64 },
    /// `await bot.dig(b, true)`
    Dig,
    /// the reflex is over (`done`)
    Done,
}

/// Why a reflex is resumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// the microtask checkpoint
    Micro,
    /// its timer fired (a `Sleep`, or a `Tick`'s 120 ms)
    Timer,
    /// a physicsTick came (a `Tick` wait)
    Tick,
    /// the dig ended
    Dig,
}

/// What a reflex reads and acts on at one moment.
pub struct Cx<'a> {
    pub bot: &'a mut Bot,
    pub rules: &'a Rules,
    /// the temporary-block choice (tempblocks.js module state, `bot.__reserve`)
    pub pack: &'a Pack,
    /// `Date.now()`
    pub now: f64,
    /// `onEvent(name, detail)` in order
    pub events: &'a mut Vec<(String, Json)>,
    /// tests: the world read instead of the bot's view of the store
    pub view: Option<TestWorld>,
}

/// A world a test reads through the reflex (instead of the bot's view of the store).
pub type TestWorld = std::rc::Rc<dyn Fn() -> Box<dyn aipcore::world::World>>;

impl Cx<'_> {
    /// world.js `fromBot(bot)` (or the test's world)
    fn wv<'s>(&'s self) -> Wv<'s> {
        let b: &Bot = self.bot;
        match &self.view {
            None => Wv::of(b, self.rules),
            Some(v) => {
                let v = v.clone();
                let st = &b.session.state;
                let mk: std::rc::Rc<dyn Fn() -> Box<dyn aipcore::world::World + 's> + 's> =
                    std::rc::Rc::new(move || -> Box<dyn aipcore::world::World + 's> { v() });
                Wv::over(
                    mk,
                    &b.kit.reg,
                    &b.kit.table,
                    self.rules,
                    &st.username,
                    &dim_of(st.game.dimension.as_deref()),
                    -64,
                    384,
                )
            }
        }
    }
    fn kind(&self, x: i32, y: i32, z: i32) -> K {
        self.wv().kind_at(x, y, z)
    }
    fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.wv().name_at(x, y, z).map(str::to_string)
    }
    fn sid(&self, c: [i32; 3]) -> Option<u32> {
        self.wv().sid(c[0], c[1], c[2])
    }
    fn pos(&self) -> [f64; 3] {
        self.bot.act.body.entity.pos
    }
    fn feet(&self) -> [i32; 3] {
        let p = self.pos();
        [
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        ]
    }
    fn ctl(&mut self, k: Key, v: bool) {
        self.bot.set_control(k, v);
    }
    /// The first stack (inventory order) whose name passes `f`: (slot, name).
    fn item(&self, f: impl Fn(&str, &str) -> bool) -> Option<(usize, String)> {
        self.bot
            .inv
            .inventory
            .items()
            .into_iter()
            .find(|(_, i)| f(&i.name, &i.comp))
            .map(|(s, i)| (s, i.name.to_string()))
    }
    fn has(&self, name: &str) -> bool {
        self.item(|n, _| n == name).is_some()
    }
    fn held_name(&self) -> Option<String> {
        self.bot.inv.held().map(|i| i.name.to_string())
    }
    /// `await bot.equip(item, 'hand')`: Err when mineflayer would throw.
    fn equip(&mut self, slot: usize) -> Result<(), String> {
        self.bot
            .inv_op(|inv, out| inv.equip(slot as i64, "hand", out))
            .map_err(|e| format!("{e:?}"))
    }
    fn event(&mut self, name: &str, d: Json) {
        self.events.push((name.to_string(), d));
    }
    /// world.js `kindAt` as a closure for the pure parts
    fn kinds(&self) -> impl FnMut(i32, i32, i32) -> K + '_ {
        let mut w = self.wv();
        move |x, y, z| w.kind_at(x, y, z)
    }
    fn names(&self) -> impl FnMut(i32, i32, i32) -> Option<String> + '_ {
        let mut w = self.wv();
        move |x, y, z| w.name_at(x, y, z).map(str::to_string)
    }
    /// `bot.blockAt(pos.offset(0, 1.62, 0)).name === 'water'`
    fn head_wet(&self) -> bool {
        let p = self.pos();
        self.name(
            p[0].floor() as i32,
            (p[1] + 1.62).floor() as i32,
            p[2].floor() as i32,
        )
        .as_deref()
            == Some("water")
    }
    /// reflex.js `headBlock()`: a full cube with a collision box in the eye cell, not a fixture or bedrock.
    fn head_block(&self) -> Option<([i32; 3], String)> {
        let p = self.pos();
        let c = [
            p[0].floor() as i32,
            (p[1] + 1.62).floor() as i32,
            p[2].floor() as i32,
        ];
        let s = self.sid(c)?;
        let reg = &self.bot.kit.reg;
        let full = reg
            .shapes(s)
            .is_some_and(|sh| sh.len() == 1 && sh[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let b = reg.block_of_state(s)?;
        let n = b.name.as_str();
        let fixture = matches!(
            n,
            "bedrock" | "barrier" | "chest" | "trapped_chest" | "barrel" | "ender_chest"
        ) || n.ends_with("shulker_box")
            || n.ends_with("_bed");
        (full && b.bounding_box == crate::data::BoundingBox::Block && !fixture)
            .then(|| (c, n.to_string()))
    }
    /// `bot.blockAt(bot.entity.position.floored()).name === 'lava'`
    fn in_lava(&self) -> bool {
        let f = self.feet();
        self.name(f[0], f[1], f[2]).as_deref() == Some("lava")
    }
}

const BLOCKS: [&str; 12] = [
    "cobblestone",
    "cobbled_deepslate",
    "dirt",
    "netherrack",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "deepslate",
    "sandstone",
    "oak_planks",
];

fn hostile(n: &str) -> bool {
    matches!(
        n,
        "zombie"
            | "zombie_villager"
            | "husk"
            | "drowned"
            | "skeleton"
            | "stray"
            | "bogged"
            | "spider"
            | "cave_spider"
            | "creeper"
            | "witch"
            | "pillager"
            | "vindicator"
            | "slime"
            | "silverfish"
            | "endermite"
            | "phantom"
            | "breeze"
            | "parched"
    )
}
fn provoked(n: &str) -> bool {
    matches!(
        n,
        "polar_bear"
            | "wolf"
            | "bee"
            | "llama"
            | "trader_llama"
            | "panda"
            | "goat"
            | "enderman"
            | "piglin"
            | "zombified_piglin"
            | "dolphin"
            | "iron_golem"
    )
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}
fn round1(v: f64) -> f64 {
    crate::skills::runner::js_round(v * 10.0) / 10.0
}
fn round2(v: f64) -> f64 {
    crate::skills::runner::js_round(v * 100.0) / 100.0
}

/// A foe of the fight reflex: (entity id, name, position, height, distance; `away`: a shooter to leave the sight of, unit B2FIGHT).
#[derive(Clone, Debug, PartialEq)]
pub struct Foe {
    pub id: i32,
    pub name: String,
    pub pos: [f64; 3],
    pub height: f64,
    pub d: f64,
    pub away: bool,
}

/// reflex.js `seeLine(a, b)`: no solid or partial cell on the line (three samples per block).
fn see_line(cx: &Cx<'_>, a: [f64; 3], b: [f64; 3]) -> bool {
    let n = (dist(a, b) * 3.0).ceil() as i64;
    let mut kind = cx.kinds();
    for i in 1..n {
        let t = i as f64 / n as f64;
        let k = kind(
            (a[0] + (b[0] - a[0]) * t).floor() as i32,
            (a[1] + (b[1] - a[1]) * t).floor() as i32,
            (a[2] + (b[2] - a[2]) * t).floor() as i32,
        );
        if k == K::Solid || k == K::Partial {
            return false;
        }
    }
    true
}

/// The item in an entity's main hand (`heldItem`), by name.
fn held_of<'a>(
    e: &crate::client::state::Entity,
    reg: &'a crate::data::Registry,
) -> Option<&'a str> {
    let id = e.held_item()?.anon1.as_ref()?.item_id;
    reg.item(u32::try_from(id).ok()?).map(|i| i.name.as_str())
}

/// reflex.js `foe()`: the nearest hostile in sight (a neutral one when the bot was hurt a moment ago), `bot.entities` in JS order. A shooter
/// (skeleton, stray, bogged, pillager, a drowned with a trident) is a foe to fight only within a dash, and one to get away from when the bot
/// is low and being shot, or in the water by a trident ([`ranged::answer`]); else none (unit B2FIGHT: the chase across open ground was the
/// death). `away_ok`: false while a flee found no way a moment ago.
fn foe(cx: &Cx<'_>, hurt: bool, away_ok: bool) -> Option<Foe> {
    let p = cx.pos();
    let eye = [p[0], p[1] + 1.62, p[2]];
    let st = &cx.bot.session.state;
    let reg = &cx.bot.kit.reg;
    let hp = st.health.map_or(20.0, f64::from);
    let wet = cx.bot.act.body.entity.in_water;
    let mut best: Option<Foe> = None;
    for e in st.entities() {
        if Some(e.id) == st.me {
            continue;
        }
        let nm = e.name(reg).unwrap_or("");
        if !hostile(nm) && !(hurt && provoked(nm)) {
            continue;
        }
        let d = dist(e.position, p);
        let shot = ranged::shooter(nm, held_of(e, reg));
        let (r, up) = match shot {
            Some(s) => (s.range + ranged::MARGIN, 6.0),
            None if hurt => (12.0, 6.0),
            None if nm == "creeper" => (7.0, 2.5),
            None => (3.5, 2.5),
        };
        if d > r || (e.position[1] - p[1]).abs() > up {
            continue;
        }
        let h = if e.height != 0.0 { e.height } else { 1.8 };
        let aim = [e.position[0], e.position[1] + h * 0.8, e.position[2]];
        if !see_line(cx, eye, aim) {
            continue;
        }
        let look = ranged::Look {
            d,
            sight: true,
            hurt,
            hp,
            in_water: wet,
        };
        let away = match ranged::answer(shot, look) {
            ranged::Answer::Walk => continue,
            ranged::Answer::Away if !away_ok => continue,
            ranged::Answer::Away => true,
            // a shooter within a dash: the sword, at the melee radius when not hurt
            ranged::Answer::Fight => {
                if shot.is_some() && !hurt && d > 3.5 {
                    continue;
                }
                false
            }
        };
        if best.as_ref().is_none_or(|b| d < b.d) {
            best = Some(Foe {
                id: e.id,
                name: nm.to_string(),
                pos: e.position,
                height: e.height,
                d,
                away,
            });
        }
    }
    best
}

/// Unit DT13: can the bot walk 1.6 blocks from `p` along (ux, uz)? Its two cells ahead (0.8 and 1.6 blocks): feet and head free over a floor
/// less than three down, or a one-block step with the room above the bot's head.
fn way_free(kind: &mut dyn FnMut(i32, i32, i32) -> K, p: [f64; 3], ux: f64, uz: f64) -> bool {
    let free = |k: K| matches!(k, K::Air | K::Climb);
    let y0 = (p[1] + 0.01).floor() as i32;
    let mut up = 0;
    for s in [0.8, 1.6] {
        let (x, z) = (
            (p[0] + ux * s).floor() as i32,
            (p[2] + uz * s).floor() as i32,
        );
        let y = y0 + up;
        if free(kind(x, y, z)) && free(kind(x, y + 1, z)) {
            if drop_below(kind, x, y, z, 3).is_none_or(|d| d >= 3) {
                return false;
            }
        } else if up == 0
            && free(kind(x, y + 1, z))
            && free(kind(x, y + 2, z))
            && free(kind(p[0].floor() as i32, y + 2, p[2].floor() as i32))
        {
            up = 1;
        } else {
            return false;
        }
    }
    true
}

/// Unit DT13: the way away from a creeper when straight away is blocked. Of 16 directions the free ones ([`way_free`]) that take the bot at
/// least 0.3 blocks farther from the creeper, the one that keeps it farthest from the nearest of the creeper and `others` (the other hostiles
/// near); None when there is none. Running straight away put move_b's bot into a cave corner, where it jumped against the wall until two
/// creepers blew it up. Returns the yaw (mineflayer's: forward is (-sin, -cos)).
fn flee_yaw(
    kind: &mut dyn FnMut(i32, i32, i32) -> K,
    p: [f64; 3],
    from: [f64; 3],
    others: &[[f64; 3]],
) -> Option<f64> {
    let here = ((p[0] - from[0]).powi(2) + (p[2] - from[2]).powi(2)).sqrt();
    let mut best: Option<(f64, f64)> = None;
    for i in 0..16 {
        let a = f64::from(i) * std::f64::consts::PI / 8.0;
        let (ux, uz) = (a.cos(), a.sin());
        if !way_free(kind, p, ux, uz) {
            continue;
        }
        let d = |o: &[f64; 3]| {
            ((p[0] + ux * 1.6 - o[0]).powi(2) + (p[2] + uz * 1.6 - o[2]).powi(2)).sqrt()
        };
        let g = d(&from);
        let m = others.iter().fold(g, |m, o| m.min(d(o)));
        if g >= here + 0.3 && best.is_none_or(|b| m > b.0) {
            best = Some((m, atan2(-ux, -uz)));
        }
    }
    best.map(|b| b.1)
}

/// The positions of the hostiles within `r` (and 4 up or down) but `except` (unit DT13: the creeper's flee keeps away from them too).
fn hostiles_near(cx: &Cx<'_>, except: i32, r: f64) -> Vec<[f64; 3]> {
    let p = cx.pos();
    let st = &cx.bot.session.state;
    let reg = &cx.bot.kit.reg;
    st.entities()
        .into_iter()
        .filter(|e| Some(e.id) != st.me && e.id != except)
        .filter(|e| hostile(e.name(reg).unwrap_or("")))
        .filter(|e| dist(e.position, p) <= r && (e.position[1] - p[1]).abs() <= 4.0)
        .map(|e| e.position)
        .collect()
}

/// A drop of three or more blocks 0.7 blocks ahead of `p` on the way to `to` (the cell there free down to the floor).
fn ledge_ahead(kind: &mut dyn FnMut(i32, i32, i32) -> K, p: [f64; 3], to: [f64; 3]) -> bool {
    let (dx, dz) = (to[0] - p[0], to[2] - p[2]);
    let n = (dx * dx + dz * dz).sqrt();
    if n < 1e-6 {
        return false;
    }
    let (x, y, z) = (
        (p[0] + dx / n * 0.7).floor() as i32,
        (p[1] + 0.01).floor() as i32,
        (p[2] + dz / n * 0.7).floor() as i32,
    );
    if !matches!(kind(x, y, z), K::Air | K::Climb) {
        return false;
    }
    drop_below(kind, x, y, z, 40).is_some_and(|d| d >= 3)
}

/// One running reflex: which one and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Fall(Fall),
    Lava(Lava),
    Breath(Breath),
    Fight(Fight),
    Suffocate(Suffocate),
}

impl Run {
    pub fn kind(&self) -> &'static str {
        match self {
            Run::Fall(_) => "fall",
            Run::Lava(_) => "lava",
            Run::Breath(_) => "breath",
            Run::Fight(_) => "fight",
            Run::Suffocate(_) => "suffocate",
        }
    }
    /// The first synchronous part (inside the tick's listener).
    fn start(&mut self, cx: &mut Cx<'_>) -> Wait {
        match self {
            Run::Fall(r) => r.step(cx, None),
            Run::Lava(r) => r.step(cx, None),
            Run::Breath(r) => r.step(cx, None),
            Run::Fight(r) => r.step(cx, None),
            Run::Suffocate(r) => r.step(cx, None),
        }
    }
    fn resume(&mut self, cx: &mut Cx<'_>, w: Wake) -> Wait {
        match self {
            Run::Fall(r) => r.step(cx, Some(w)),
            Run::Lava(r) => r.step(cx, Some(w)),
            Run::Breath(r) => r.step(cx, Some(w)),
            Run::Fight(r) => r.step(cx, Some(w)),
            Run::Suffocate(r) => r.step(cx, Some(w)),
        }
    }
    /// What runs at the microtask checkpoint before the continuation (`Promise.resolve().then(() => bot.look(...))` queued earlier).
    fn queued(&mut self, cx: &mut Cx<'_>) {
        if let Run::Breath(b) = self {
            for (yaw, pitch) in std::mem::take(&mut b.looks) {
                let y = yaw.unwrap_or(cx.bot.act.body.entity.yaw);
                cx.bot.look(y, pitch, true);
            }
        }
    }
    fn has_queued(&self) -> bool {
        matches!(self, Run::Breath(b) if !b.looks.is_empty())
    }
}

// ---- fall ------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Fall {
    pub drop: i32,
    pc: u8,
    bucket: bool,
    held: bool,
    quick: Option<u8>,
    t0: f64,
    /// the bucket pick-up's try (0..3), the empty bucket's slot
    i: u8,
    empty: Option<usize>,
    err: bool,
    /// the block path: placed, the cell, the reference, the face, the cell's state before, the placement's clock
    placed: u32,
    cell: [i32; 3],
    rf: [i32; 3],
    face: [i32; 3],
    before: Option<u32>,
    tp: f64,
    mat: Option<String>,
    body: i64,
}

impl Fall {
    pub fn new(drop: i32) -> Fall {
        Fall {
            drop,
            pc: 0,
            bucket: false,
            held: false,
            quick: None,
            t0: 0.0,
            i: 0,
            empty: None,
            err: false,
            placed: 0,
            cell: [0; 3],
            rf: [0; 3],
            face: [0; 3],
            before: None,
            tp: 0.0,
            mat: None,
            body: 0,
        }
    }

    fn finish(&mut self, cx: &mut Cx<'_>) -> Wait {
        if self.held {
            if let Some(q) = self.quick {
                cx.bot.select(i64::from(q));
            }
        }
        self.pc = 99;
        cx.event(
            "reflex_end",
            j::o(vec![
                ("name", j::s("fall")),
                ("drop", j::i(i64::from(self.drop))),
                ("bucket", j::b(self.bucket)),
            ]),
        );
        Wait::Done
    }

    fn step(&mut self, cx: &mut Cx<'_>, _w: Option<Wake>) -> Wait {
        loop {
            match self.pc {
                0 => {
                    let bucket = cx.item(|n, _| n == "water_bucket");
                    self.bucket = bucket.is_some();
                    self.held = cx.bot.inv.held().is_some();
                    self.quick = cx.bot.inv.quick_bar;
                    let p = cx.pos();
                    // B2 (unit b2mbfall, FALL_TRACE=1 only): the cells near the feet that became air lately, with their age in ms
                    let gone = if crate::bot::fall_trace() {
                        let g = {
                            let f = cx.feet();
                            let wall = cx.bot.act.at.wall;
                            j::a(
                                cx.bot
                                    .act
                                    .gone
                                    .iter()
                                    .filter(|(c, _, _)| {
                                        (c[0] - f[0]).abs() <= 2
                                            && (c[2] - f[2]).abs() <= 2
                                            && c[1] <= f[1] + 4
                                            && c[1] >= f[1] - 4
                                    })
                                    .map(|(c, t, p)| {
                                        j::a(vec![
                                            j::i(i64::from(c[0])),
                                            j::i(i64::from(c[1])),
                                            j::i(i64::from(c[2])),
                                            j::n((wall - t).round()),
                                            j::b(*p),
                                        ])
                                    })
                                    .collect(),
                            )
                        };
                        j::o(vec![("gone", g)])
                    } else {
                        j::o(vec![])
                    };
                    cx.event(
                        "reflex",
                        j::merge(
                            j::o(vec![
                                ("kind", j::s("fall")),
                                ("drop", j::i(i64::from(self.drop))),
                                ("bucket", j::b(self.bucket)),
                                ("at", j::a(p.iter().map(|v| j::n(round2(*v))).collect())),
                                (
                                    "dug",
                                    cx.bot.act.digger.last_dug.map_or(Json::Null, |c| {
                                        j::a(c.iter().map(|v| j::i(i64::from(*v))).collect())
                                    }),
                                ),
                            ]),
                            gone,
                        ),
                    );
                    if let Some((s, _)) = bucket {
                        let _ = cx.equip(s);
                        self.pc = 1;
                        return Wait::Micro;
                    }
                    // no bucket: a block into the cell under the feet
                    let tb = cx.pack.choose(&*cx.bot, 1.0, false);
                    let mat = tb
                        .and_then(|t| cx.item(|n, _| n == t).map(|x| x.1))
                        .or_else(|| {
                            BLOCKS
                                .iter()
                                .find_map(|b| cx.item(|n, _| n == *b))
                                .map(|x| x.1)
                        });
                    self.t0 = cx.now;
                    let Some(m) = mat else {
                        return self.finish(cx);
                    };
                    if let Some((s, _)) = cx.item(|n, _| n == m) {
                        let _ = cx.equip(s);
                    }
                    self.mat = Some(m);
                    self.pc = 20;
                    return Wait::Micro;
                }
                // ---- the bucket
                1 => {
                    let yaw = cx.bot.act.body.entity.yaw;
                    cx.bot.look(yaw, -std::f64::consts::FRAC_PI_2, true);
                    self.pc = 2;
                    return Wait::Micro;
                }
                2 => {
                    self.t0 = cx.now;
                    self.pc = 3;
                }
                3 => {
                    let e = cx.bot.act.body.entity;
                    if e.on_ground || cx.now - self.t0 >= 6000.0 {
                        self.pc = 5;
                        return Wait::Sleep {
                            ms: 500.0,
                            at: cx.now,
                        };
                    }
                    let d = drop_below(
                        &mut cx.kinds(),
                        e.pos[0].floor() as i32,
                        e.pos[1].floor() as i32,
                        e.pos[2].floor() as i32,
                        40,
                    );
                    if d.is_some_and(|d| f64::from(d) <= WATER_AT)
                        && cx.held_name().as_deref() == Some("water_bucket")
                    {
                        cx.bot.activate_item();
                        self.pc = 4;
                        return Wait::Sleep {
                            ms: 150.0,
                            at: cx.now,
                        };
                    }
                    return Wait::Sleep {
                        ms: 25.0,
                        at: cx.now,
                    };
                }
                4 => {
                    self.pc = 5;
                    return Wait::Sleep {
                        ms: 500.0,
                        at: cx.now,
                    };
                }
                5 => {
                    self.empty = cx.item(|n, _| n == "bucket").map(|x| x.0);
                    if self.empty.is_none() {
                        return self.finish(cx);
                    }
                    self.i = 0;
                    self.pc = 6;
                }
                6 => {
                    let s = self.empty.unwrap_or(0);
                    self.err = cx.equip(s).is_err();
                    self.pc = 7;
                    return Wait::Micro;
                }
                7 => {
                    if !self.err {
                        let yaw = cx.bot.act.body.entity.yaw;
                        cx.bot.look(yaw, -std::f64::consts::FRAC_PI_2, true);
                        self.pc = 8;
                        return Wait::Micro;
                    }
                    self.pc = 9;
                    return Wait::Sleep {
                        ms: 700.0,
                        at: cx.now,
                    };
                }
                8 => {
                    cx.bot.activate_item();
                    self.pc = 9;
                    return Wait::Sleep {
                        ms: 700.0,
                        at: cx.now,
                    };
                }
                9 => {
                    if cx.has("water_bucket") {
                        return self.finish(cx);
                    }
                    self.i += 1;
                    if self.i >= 3 {
                        return self.finish(cx);
                    }
                    self.pc = 6;
                }
                // ---- a block under the feet
                20 => {
                    let e = cx.bot.act.body.entity;
                    if e.on_ground || cx.now - self.t0 >= 3000.0 || self.placed > 0 {
                        return self.finish(cx);
                    }
                    let f = cx.feet();
                    let vy = e.vel[1].abs();
                    let c = [f[0], f[1] - 4.min(2 + (vy * 3.0).floor() as i32), f[2]];
                    if cx.kind(c[0], c[1], c[2]) == K::Air {
                        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            if cx.kind(c[0] + dx, c[1], c[2] + dz) != K::Solid {
                                continue;
                            }
                            let rf = [f[0] + dx, c[1], f[2] + dz];
                            if cx.sid(rf).is_none() {
                                continue;
                            }
                            if cx.rules.temps {
                                let dim = dim_of(cx.bot.session.state.game.dimension.as_deref());
                                cx.rules.site.add_temp(Temp {
                                    dim,
                                    cell: c,
                                    item: self.mat.clone().unwrap_or_default(),
                                    kind: "reflex".into(),
                                    by: cx.bot.session.state.username.clone(),
                                });
                            }
                            // inputs.js placeAgainst(bot, ref, {-dx, 0, -dz}, 250): the body's use button on that face
                            self.cell = c;
                            self.rf = rf;
                            self.face = [-dx, 0, -dz];
                            self.before = cx.sid(c);
                            self.body += 1;
                            let face = match (-dx, -dz) {
                                (0, -1) => 2,
                                (0, 1) => 3,
                                (-1, 0) => 4,
                                (1, 0) => 5,
                                _ => 1,
                            };
                            let fr = Frame {
                                use_: true,
                                cell: Some(Cell {
                                    x: rf[0],
                                    y: rf[1],
                                    z: rf[2],
                                    face: Some(face),
                                    cursor: None,
                                }),
                                ..Frame::default()
                            };
                            cx.bot.frame(reflex_body(self.body), &fr);
                            self.pc = 21;
                            return Wait::Tick { at: cx.now };
                        }
                    }
                    return Wait::Sleep {
                        ms: 20.0,
                        at: cx.now,
                    };
                }
                21 => {
                    // useOnce: `body.apply({})` after the tick, then placeAgainst's wait for the server's block
                    cx.bot.frame(reflex_body(self.body), &Frame::default());
                    self.tp = cx.now;
                    self.pc = 22;
                }
                22 => {
                    if cx.now - self.tp < 250.0 {
                        let s = cx.sid(self.cell);
                        if s.is_some() && s != self.before {
                            self.placed += 1;
                            let c = self.cell;
                            cx.event(
                                "reflex_placed",
                                j::o(vec![
                                    ("x", j::i(i64::from(c[0]))),
                                    ("y", j::i(i64::from(c[1]))),
                                    ("z", j::i(i64::from(c[2]))),
                                ]),
                            );
                            self.pc = 20;
                            return Wait::Sleep {
                                ms: 20.0,
                                at: cx.now,
                            };
                        }
                        return Wait::Sleep {
                            ms: 10.0,
                            at: cx.now,
                        };
                    }
                    self.pc = 20;
                    return Wait::Sleep {
                        ms: 20.0,
                        at: cx.now,
                    };
                }
                _ => return Wait::Done,
            }
        }
    }
}

/// The body number of a reflex's `useOnce` (a new Body per call in JS; far from the action layer's).
fn reflex_body(n: i64) -> i64 {
    1_000_000_000 + n
}

// ---- lava ------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Lava {
    pc: u8,
    potion: bool,
    t0: f64,
}

impl Lava {
    fn step(&mut self, cx: &mut Cx<'_>, _w: Option<Wake>) -> Wait {
        loop {
            match self.pc {
                0 => {
                    cx.event("reflex", j::o(vec![("kind", j::s("lava"))]));
                    let p = cx.item(|n, c| n == "potion" && c.contains("fire_resistance"));
                    self.potion = p.is_some();
                    if let Some((s, _)) = p {
                        if cx.equip(s).is_ok() {
                            self.pc = 1;
                        } else {
                            self.pc = 2;
                        }
                        return Wait::Micro;
                    }
                    self.pc = 2;
                }
                1 => {
                    cx.bot.activate_item();
                    self.pc = 2;
                    return Wait::Sleep {
                        ms: 1800.0,
                        at: cx.now,
                    };
                }
                2 => {
                    self.t0 = cx.now;
                    self.pc = 3;
                }
                3 => {
                    if cx.now - self.t0 < LAVA_MS {
                        let f = cx.feet();
                        if cx.kind(f[0], f[1], f[2]) != K::Danger
                            && cx.kind(f[0], f[1] + 1, f[2]) != K::Danger
                        {
                            self.pc = 5;
                            continue;
                        }
                        let Some((c, _)) = escape_cell(&mut cx.kinds(), f, 5) else {
                            self.pc = 5;
                            continue;
                        };
                        let p = cx.pos();
                        let yaw = atan2(
                            -(f64::from(c[0]) + 0.5 - p[0]),
                            -(f64::from(c[2]) + 0.5 - p[2]),
                        );
                        cx.bot.look(yaw, 0.0, true);
                        self.pc = 4;
                        return Wait::Micro;
                    }
                    self.pc = 5;
                }
                4 => {
                    cx.ctl(Key::Forward, true);
                    cx.ctl(Key::Jump, true);
                    self.pc = 3;
                    return Wait::Sleep {
                        ms: 100.0,
                        at: cx.now,
                    };
                }
                5 => {
                    cx.ctl(Key::Forward, false);
                    cx.ctl(Key::Jump, false);
                    self.pc = 99;
                    cx.event(
                        "reflex_end",
                        j::o(vec![("name", j::s("lava")), ("potion", j::b(self.potion))]),
                    );
                    return Wait::Done;
                }
                _ => return Wait::Done,
            }
        }
    }
}

// ---- breath ----------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Breath {
    pc: u8,
    t0: f64,
    dug: bool,
    /// the last aim: the air cell and the swim's steps (airNear's answer)
    aim: Option<([i32; 3], u32)>,
    aim_at: f64,
    /// looks queued as `Promise.resolve().then(() => bot.look(..))`: (yaw or None = `bot.entity.yaw` when it runs, pitch)
    looks: Vec<(Option<f64>, f64)>,
}

impl Breath {
    fn step(&mut self, cx: &mut Cx<'_>, _w: Option<Wake>) -> Wait {
        loop {
            match self.pc {
                0 => {
                    cx.event("reflex", j::o(vec![("kind", j::s("breath"))]));
                    self.t0 = cx.now;
                    cx.ctl(Key::Sprint, false);
                    self.looks.push((None, std::f64::consts::FRAC_PI_4));
                    cx.ctl(Key::Jump, true);
                    self.pc = 1;
                }
                // the loop's head
                1 => {
                    if !(cx.now - self.t0 < 25000.0 && cx.head_wet()) {
                        self.pc = 4;
                        continue;
                    }
                    self.pc = 2;
                    return Wait::Sleep {
                        ms: 100.0,
                        at: cx.now,
                    };
                }
                2 => {
                    // unit DT13: jump held again at every pass. The command the reflex stopped ends `cancelled` at its next tick and the runner's
                    // end releases the body (runner.rs finish: an empty frame), which let go of the jump set at the start: the bot sank at the
                    // client's own -0.025 a tick and drowned (move_a on the simulated CI since DT11 made the server count the air, as vanilla does)
                    cx.ctl(Key::Jump, true);
                    if cx.now - self.aim_at > 500.0 {
                        self.aim_at = cx.now;
                        let p = cx.pos();
                        self.aim = air_near(&mut cx.names(), p, 600, 10);
                        match self.aim.map(|x| x.0) {
                            Some(a)
                                if a[0] != p[0].floor() as i32 || a[2] != p[2].floor() as i32 =>
                            {
                                let (dx, dz) =
                                    (f64::from(a[0]) + 0.5 - p[0], f64::from(a[2]) + 0.5 - p[2]);
                                self.looks
                                    .push((Some(atan2(-dx, -dz)), std::f64::consts::FRAC_PI_4));
                                cx.ctl(Key::Forward, true);
                            }
                            _ => cx.ctl(Key::Forward, false),
                        }
                    }
                    if !self.dug && cx.now - self.t0 > 8000.0 {
                        self.dug = true;
                        let p = cx.pos();
                        let roof = ceiling_above(&mut cx.names(), p, 4.5);
                        if let Some(roof) = roof {
                            if let Some(n) = cx.name(roof[0], roof[1], roof[2]) {
                                cx.event(
                                    "reflex",
                                    j::o(vec![
                                        ("kind", j::s("breath_roof")),
                                        ("at", j::cell(roof)),
                                        ("block", j::s(&n)),
                                    ]),
                                );
                                self.pc = 3;
                                return match cx.bot.dig(roof, true) {
                                    Ok(_) => Wait::Dig,
                                    Err(_) => Wait::Micro,
                                };
                            }
                        }
                    }
                    self.pc = 1;
                }
                3 => self.pc = 1,
                4 => {
                    cx.ctl(Key::Jump, false);
                    cx.ctl(Key::Forward, false);
                    self.pc = 99;
                    let mut d = vec![("name", j::s("breath"))];
                    if let Some((a, steps)) = self.aim {
                        d.push((
                            "swamTo",
                            j::merge(j::cell(a), j::o(vec![("steps", j::i(i64::from(steps)))])),
                        ));
                    }
                    cx.event("reflex_end", j::o(d));
                    return Wait::Done;
                }
                _ => return Wait::Done,
            }
        }
    }
}

// ---- fight -----------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Fight {
    pc: u8,
    first: Foe,
    t0: f64,
    last_hit: f64,
    hits: u32,
    /// the foe and its distance as read before the loop's await
    cur: Option<Foe>,
    /// the watcher's `hurtAt` (the `health` listener's), as of this step
    hurt_at: f64,
    /// meals started in this fight, and the current one's start and food level (unit SIMDET)
    meals: u32,
    meal: (f64, i64),
    /// away from a shooter with no cover near (unit B2FIGHT): the watcher leaves shooters to the walk for a moment
    cornered: bool,
    /// ran from a shooter in this fight (unit B2FIGHT): out of its sight the bot heals before the walk goes on
    fled: bool,
    /// the cover it runs to (unit B2FIGHT)
    cover: Option<[i32; 3]>,
}

/// The best sword: netherite first, then diamond, else the first one (a stable sort).
fn best_sword(cx: &Cx<'_>) -> Option<(usize, String)> {
    let rank = |n: &str| {
        (
            i32::from(n.starts_with("netherite")),
            i32::from(n.starts_with("diamond")),
        )
    };
    let mut sword: Option<(usize, String)> = None;
    for (s, i) in cx.bot.inv.inventory.items() {
        if !i.name.ends_with("_sword") {
            continue;
        }
        if sword.as_ref().is_none_or(|b| rank(&i.name) > rank(&b.1)) {
            sword = Some((s, i.name.to_string()));
        }
    }
    sword
}

impl Fight {
    fn step(&mut self, cx: &mut Cx<'_>, _w: Option<Wake>) -> Wait {
        loop {
            match self.pc {
                0 => {
                    cx.event(
                        "reflex",
                        j::o(vec![
                            ("kind", j::s("fight")),
                            ("mob", j::s(&self.first.name)),
                            ("dist", j::n(round1(self.first.d))),
                        ]),
                    );
                    self.t0 = cx.now;
                    if let Some((s, n)) = best_sword(cx) {
                        if cx.held_name().as_deref() != Some(n.as_str()) {
                            let _ = cx.equip(s);
                            self.pc = 1;
                            return Wait::Micro;
                        }
                    }
                    self.pc = 1;
                }
                // the loop's head
                1 => {
                    if cx.now - self.t0 >= if self.fled { 20000.0 } else { 12000.0 } {
                        self.pc = 4;
                        continue;
                    }
                    let Some(f) = foe(cx, cx.now - self.hurt_at < 2500.0, true) else {
                        // out of a shooter's sight after a flee and still low (unit B2FIGHT): the bot stays there (and eats when it can)
                        // while it heals, else the walk took it straight back into the arrows (three skeletons on the simulator: 2 health)
                        let hp = cx.bot.session.state.health.map_or(20.0, f64::from);
                        if self.fled && hp <= ranged::HOLD_HP {
                            for k in [Key::Forward, Key::Sprint, Key::Jump] {
                                cx.ctl(k, false);
                            }
                            let food = cx.bot.session.state.food.map_or(20, i64::from);
                            if self.meals < 3 && food < 20 {
                                if let Some((s, _)) =
                                    cx.item(|n, _| crate::work::values::is_food(n))
                                {
                                    let _ = cx.equip(s);
                                    self.meals += 1;
                                    self.meal = (cx.now, food);
                                    self.pc = 5;
                                    return Wait::Micro;
                                }
                            }
                            return Wait::Sleep {
                                ms: 250.0,
                                at: cx.now,
                            };
                        }
                        self.pc = 4;
                        continue;
                    };
                    // hurt and hungry with no foe at arm's length (archers, a creeper still coming): eat first, the sword back after.
                    // Vanilla heals only on a (nearly) full food bar; before, the fight chased archers until the bot died at 2 health
                    // with its food unused (move_b, unit SIMDET). At most three meals a fight.
                    let hp = cx.bot.session.state.health.map_or(20.0, f64::from);
                    let food = cx.bot.session.state.food.map_or(20, i64::from);
                    // (not in a shooter's sight: the meal stood still for its arrows; the walk feeds the bot behind cover, unit B2FIGHT)
                    if !f.away && self.meals < 3 && f.d > 3.0 && hp <= 10.0 && food < 20 {
                        if let Some((s, _)) = cx.item(|n, _| crate::work::values::is_food(n)) {
                            for k in [Key::Forward, Key::Sprint, Key::Jump] {
                                cx.ctl(k, false);
                            }
                            let _ = cx.equip(s);
                            self.meals += 1;
                            self.meal = (cx.now, food);
                            self.pc = 5;
                            return Wait::Micro;
                        }
                    }
                    let p = cx.pos();
                    // a creeper: straight away; when that is blocked (a wall, a drop), a free way that still gains distance; with none
                    // (cornered) the sword: running against the wall let the creeper come and blow up (unit DT13)
                    let mut run = (f.name == "creeper" && f.d > 2.6) || f.away;
                    let mut yaw = atan2(-(p[0] - f.pos[0]), -(p[2] - f.pos[2]));
                    // a shooter (unit B2FIGHT): to the nearest cover from it (a block between, a step down behind terrain), in the water
                    // straight away (swimming up); with no cover near the reflex lets go and the walk goes on, which takes the bot out of
                    // range soonest: a shooter is never chased, and a flee across open ground only kept the bot in its range
                    if f.away && !cx.bot.act.body.entity.in_water {
                        let h = if f.height != 0.0 { f.height } else { 1.8 };
                        let eye = [f.pos[0], f.pos[1] + h * 0.85, f.pos[2]];
                        if !self
                            .cover
                            .is_some_and(|c| ranged::hidden(&mut cx.kinds(), c, eye))
                        {
                            self.cover = ranged::cover_cell(&mut cx.kinds(), cx.feet(), eye, 8);
                        }
                        match self.cover {
                            // there (and seen all the same, a sample apart): it stays until the shooter is out of its sight or range
                            Some(c) if c == cx.feet() => {
                                for k in [Key::Forward, Key::Sprint, Key::Jump] {
                                    cx.ctl(k, false);
                                }
                                return Wait::Sleep {
                                    ms: 250.0,
                                    at: cx.now,
                                };
                            }
                            Some(c) => {
                                yaw = atan2(
                                    -(f64::from(c[0]) + 0.5 - p[0]),
                                    -(f64::from(c[2]) + 0.5 - p[2]),
                                )
                            }
                            None => {
                                self.cornered = true;
                                self.pc = 4;
                                continue;
                            }
                        }
                    } else if run && !f.away {
                        let (ax, az) = (p[0] - f.pos[0], p[2] - f.pos[2]);
                        let n = (ax * ax + az * az).sqrt();
                        if n > 1e-6 && !way_free(&mut cx.kinds(), p, ax / n, az / n) {
                            let others = hostiles_near(cx, f.id, 10.0);
                            match flee_yaw(&mut cx.kinds(), p, f.pos, &others) {
                                Some(w) => yaw = w,
                                None => run = false,
                            }
                        }
                    }
                    if run {
                        cx.bot.look(yaw, 0.0, true);
                        self.cur = Some(f);
                        self.pc = 2;
                        return Wait::Micro;
                    }
                    let h = if f.height != 0.0 { f.height } else { 1.8 };
                    let aim = [f.pos[0], f.pos[1] + h * 0.85, f.pos[2]];
                    crate::act::digger::look_at(&mut cx.bot.act.body, aim, true);
                    self.cur = Some(f);
                    self.pc = 3;
                    return Wait::Micro;
                }
                // a creeper not yet at arm's length, or a shooter in sight (unit B2FIGHT): away from it
                2 => {
                    let (d, away) = self.cur.as_ref().map_or((0.0, false), |f| (f.d, f.away));
                    let e = cx.bot.act.body.entity;
                    cx.ctl(Key::Forward, true);
                    cx.ctl(Key::Sprint, !e.in_water);
                    cx.ctl(Key::Jump, e.collided_h || (away && e.in_water));
                    self.fled |= away;
                    if !away && d > 8.0 {
                        self.pc = 4;
                        continue;
                    }
                    self.pc = 1;
                    return Wait::Sleep {
                        ms: 80.0,
                        at: cx.now,
                    };
                }
                3 => {
                    let Some(f) = self.cur.clone() else {
                        self.pc = 4;
                        continue;
                    };
                    let d = f.d;
                    let e = cx.bot.act.body.entity;
                    let reach = d <= 3.0;
                    // never off a ledge towards a foe: on a pillar top the chase walked move_b's bot onto the edge of its last block,
                    // 8 blocks over five zombies, and the walk could not take it back (unit B1). It waits for the foe to come instead.
                    let ledge = !reach && ledge_ahead(&mut cx.kinds(), cx.pos(), f.pos);
                    cx.ctl(Key::Forward, !reach && d < 12.0 && !ledge);
                    cx.ctl(Key::Sprint, !reach && d > 5.0 && !e.in_water);
                    cx.ctl(Key::Jump, !reach && e.collided_h);
                    if reach && cx.now - self.last_hit > 620.0 {
                        cx.bot.attack(f.id);
                        self.last_hit = cx.now;
                        self.hits += 1;
                    }
                    self.pc = 1;
                    return Wait::Sleep {
                        ms: 60.0,
                        at: cx.now,
                    };
                }
                // the meal: the use key held until the food bar rises (32 ticks), at most 2.4 s, or until a foe is at arm's length
                5 => {
                    cx.bot.activate_item();
                    self.pc = 6;
                    return Wait::Sleep {
                        ms: 50.0,
                        at: cx.now,
                    };
                }
                6 => {
                    let food = cx.bot.session.state.food.map_or(20, i64::from);
                    let near = foe(cx, true, true).is_some_and(|f| f.d <= 2.5);
                    if food > self.meal.1 || cx.now - self.meal.0 > 2400.0 || near {
                        if food <= self.meal.1 {
                            cx.bot.deactivate_item();
                        }
                        if let Some((s, n)) = best_sword(cx) {
                            if cx.held_name().as_deref() != Some(n.as_str()) {
                                let _ = cx.equip(s);
                            }
                        }
                        self.pc = 1;
                        return Wait::Micro;
                    }
                    return Wait::Sleep {
                        ms: 50.0,
                        at: cx.now,
                    };
                }
                4 => {
                    for k in [Key::Forward, Key::Sprint, Key::Jump] {
                        cx.ctl(k, false);
                    }
                    self.pc = 99;
                    cx.event(
                        "reflex_end",
                        j::o(vec![
                            ("name", j::s("fight")),
                            ("hits", j::i(i64::from(self.hits))),
                        ]),
                    );
                    return Wait::Done;
                }
                _ => return Wait::Done,
            }
        }
    }
}

// ---- suffocate -------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Suffocate {
    pc: u8,
    b: Option<([i32; 3], String)>,
    t0: f64,
    dug: u32,
}

impl Suffocate {
    fn step(&mut self, cx: &mut Cx<'_>, _w: Option<Wake>) -> Wait {
        loop {
            match self.pc {
                0 => {
                    self.b = cx.head_block();
                    cx.event(
                        "reflex",
                        j::o(vec![
                            ("kind", j::s("suffocate")),
                            ("block", self.b.as_ref().map_or(Json::Null, |b| j::s(&b.1))),
                        ]),
                    );
                    self.t0 = cx.now;
                    self.pc = 1;
                }
                1 => {
                    let Some((c, _)) = self.b.clone() else {
                        self.pc = 4;
                        continue;
                    };
                    if cx.now - self.t0 >= 6000.0 {
                        self.pc = 4;
                        continue;
                    }
                    match cx.bot.dig(c, true) {
                        Ok(_) => {
                            self.pc = 2;
                            return Wait::Dig;
                        }
                        Err(_) => {
                            self.pc = 5;
                            return Wait::Micro;
                        }
                    }
                }
                2 => {
                    self.dug += 1;
                    self.pc = 3;
                }
                3 => {
                    self.b = cx.head_block();
                    self.pc = 1;
                }
                5 => {
                    self.pc = 3;
                    return Wait::Sleep {
                        ms: 100.0,
                        at: cx.now,
                    };
                }
                4 => {
                    self.pc = 99;
                    cx.event(
                        "reflex_end",
                        j::o(vec![
                            ("name", j::s("suffocate")),
                            ("dug", j::i(i64::from(self.dug))),
                        ]),
                    );
                    return Wait::Done;
                }
                _ => return Wait::Done,
            }
        }
    }
}

// ---- the watcher -----------------------------------------------------------------------------------------------------------------------

/// reflex.js `attach(bot, {world, enabled, onEvent})`: one per bot.
#[derive(Clone, Debug, Default)]
pub struct Watcher {
    /// the running reflex and what it waits for (`st.active` = Some)
    pub run: Option<(Run, Wait)>,
    /// `st.fired`
    pub fired: u64,
    /// a microtask checkpoint is owed to the running reflex (it was started or resumed inside the tick's listener)
    pub micro_due: bool,
    /// a physicsTick came while it waited for one
    tick_seen: bool,
    wet: u32,
    fight_tick: u64,
    buried: u32,
    hp_last: Option<f64>,
    hurt_at: f64,
    /// `bot.__builderOwns`: a structure builder's bot (its own fall and breath rules)
    pub builder_owns: bool,
    /// `bot.__noReflexUntil` (service/force.js: a forced fall)
    pub no_reflex_until: f64,
    /// `enabled()`: the setting `reflex`
    pub enabled: bool,
    /// the kind of the last reflex that fired
    pub last_fired: Option<&'static str>,
    /// until then no flee from a shooter fires (the last one found no cover, unit B2FIGHT)
    pub quiet_until: f64,
}

/// How long a flee from a shooter that found no cover keeps the reflex out of the walk's way (unit B2FIGHT).
const QUIET_MS: f64 = 3000.0;

impl Watcher {
    /// `attach` before the bot is logged in (bots.js addBot: `hpLast` undefined).
    pub fn new() -> Watcher {
        Watcher {
            run: None,
            fired: 0,
            micro_due: false,
            tick_seen: false,
            wet: 0,
            fight_tick: 0,
            buried: 0,
            hp_last: None,
            hurt_at: 0.0,
            builder_owns: false,
            no_reflex_until: 0.0,
            enabled: true,
            last_fired: None,
            quiet_until: 0.0,
        }
    }

    /// `attach`: `bot.__preempt = false`, `hpLast = bot.health`.
    pub fn attach(bot: &Bot, rules: &Rules) -> Watcher {
        rules.preempt.store(false, Ordering::SeqCst);
        Watcher {
            run: None,
            fired: 0,
            micro_due: false,
            tick_seen: false,
            wet: 0,
            fight_tick: 0,
            buried: 0,
            hp_last: bot.session.state.health.map(f64::from),
            hurt_at: 0.0,
            builder_owns: false,
            no_reflex_until: 0.0,
            enabled: true,
            last_fired: None,
            quiet_until: 0.0,
        }
    }

    /// Lets go of a running reflex without finishing it (a replay that cannot time it further).
    pub fn abandon(&mut self) {
        self.run = None;
        self.micro_due = false;
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }
    pub fn kind(&self) -> Option<&'static str> {
        self.run.as_ref().map(|r| r.0.kind())
    }
    pub fn wait(&self) -> Option<Wait> {
        self.run.as_ref().map(|r| r.1)
    }

    /// The `health` listener: an update_health came (`now` = Date.now() when it was handled).
    pub fn health(&mut self, bot: &Bot, now: f64) {
        let h = bot.session.state.health.map(f64::from);
        if let (Some(last), Some(cur)) = (self.hp_last, h) {
            if last.is_finite() && cur < last {
                self.hurt_at = now;
            }
        }
        self.hp_last = h;
    }

    fn fire(&mut self, cx: &mut Cx<'_>, mut run: Run) {
        cx.rules.preempt.store(true, Ordering::SeqCst);
        self.fired += 1;
        self.last_fired = Some(run.kind());
        let w = run.start(cx);
        self.settle(cx, run, w, true);
    }

    /// After a step: done lets go of the body; a microtask owed is noted.
    fn settle(&mut self, cx: &mut Cx<'_>, run: Run, w: Wait, in_tick: bool) {
        if w == Wait::Done {
            if matches!(&run, Run::Fight(f) if f.cornered) {
                self.quiet_until = cx.now + QUIET_MS;
            }
            self.run = None;
            self.micro_due = false;
            cx.rules.preempt.store(false, Ordering::SeqCst);
            return;
        }
        self.micro_due = in_tick && (w == Wait::Micro || run.has_queued());
        self.tick_seen = false;
        self.run = Some((run, w));
    }

    /// The physicsTick listener (after the step, before the position update). True when a reflex fired at this tick.
    pub fn tick(&mut self, cx: &mut Cx<'_>) -> bool {
        if self.run.is_some() {
            if matches!(self.run.as_ref().map(|r| r.1), Some(Wait::Tick { .. })) {
                self.tick_seen = true;
                self.micro_due = true;
            }
            return false;
        }
        if !self.enabled {
            return false;
        }
        if cx.bot.session.state.game.game_mode.as_deref() == Some("creative") {
            return false;
        }
        if cx.now < self.no_reflex_until {
            return false;
        }
        let e = cx.bot.act.body.entity;
        if !e.in_water {
            self.wet = 0;
        }
        let own = self.builder_owns;
        if !own && !e.on_ground && e.vel[1] < -0.55 && !e.in_water {
            let f = cx.feet();
            let d = drop_below(&mut cx.kinds(), f[0], f[1], f[2], 40);
            if let Some(d) = d.filter(|d| *d >= FALL_MIN) {
                self.fire(cx, Run::Fall(Fall::new(d)));
                return true;
            }
            return false;
        }
        if !own && e.in_water && cx.head_wet() && {
            self.wet += 1;
            self.wet >= 160
        } {
            self.wet = 0;
            self.fire(
                cx,
                Run::Breath(Breath {
                    pc: 0,
                    t0: 0.0,
                    dug: false,
                    aim: None,
                    aim_at: 0.0,
                    looks: Vec::new(),
                }),
            );
            return true;
        }
        self.buried = if cx.head_block().is_some() {
            self.buried + 1
        } else {
            0
        };
        if self.buried >= 3 {
            self.buried = 0;
            self.fire(
                cx,
                Run::Suffocate(Suffocate {
                    pc: 0,
                    b: None,
                    t0: 0.0,
                    dug: 0,
                }),
            );
            return true;
        }
        if cx.in_lava() {
            self.fire(
                cx,
                Run::Lava(Lava {
                    pc: 0,
                    potion: false,
                    t0: 0.0,
                }),
            );
            return true;
        }
        if cx.bot.session.state.health.is_some_and(|h| h > 0.0) && {
            self.fight_tick += 1;
            self.fight_tick.is_multiple_of(4)
        } {
            let hurt = cx.now - self.hurt_at < 2500.0;
            if let Some(f) = foe(cx, hurt, cx.now >= self.quiet_until) {
                self.fire(
                    cx,
                    Run::Fight(Fight {
                        pc: 0,
                        first: f,
                        t0: 0.0,
                        last_hit: 0.0,
                        hits: 0,
                        cur: None,
                        hurt_at: self.hurt_at,
                        meals: 0,
                        meal: (0.0, 20),
                        cornered: false,
                        fled: false,
                        cover: None,
                    }),
                );
                return true;
            }
        }
        false
    }

    /// Resumes the running reflex once with `w` (and runs what it queued for the checkpoint first when `w` is the checkpoint).
    pub fn resume(&mut self, cx: &mut Cx<'_>, w: Wake) {
        let Some((mut run, _)) = self.run.take() else {
            return;
        };
        if let Run::Fight(f) = &mut run {
            f.hurt_at = self.hurt_at;
        }
        if w == Wake::Micro {
            run.queued(cx);
        }
        self.micro_due = false;
        let mut wait = run.resume(cx, w);
        // a timer's or a checkpoint's continuation: the microtasks it queues run at once (no position update between), the queued
        // callbacks before the awaits' continuations (registered first)
        loop {
            run.queued(cx);
            if wait != Wait::Micro {
                break;
            }
            wait = run.resume(cx, Wake::Micro);
        }
        self.settle(cx, run, wait, false);
    }

    /// The microtask checkpoint after the tick's position update: what the listener queued runs, then the continuation until its next real wait.
    pub fn checkpoint(&mut self, cx: &mut Cx<'_>) {
        if !self.micro_due {
            return;
        }
        self.micro_due = false;
        match self.wait() {
            Some(Wait::Micro) => self.resume(cx, Wake::Micro),
            Some(Wait::Tick { .. }) if self.tick_seen => self.resume(cx, Wake::Tick),
            Some(_) => {
                if let Some((run, _)) = self.run.as_mut() {
                    run.queued(cx);
                }
            }
            None => {}
        }
    }

    /// Live: after the pass's position update, the checkpoint, then whatever came due (timers by the bot's wall clock, a dig that ended).
    pub fn after(&mut self, cx: &mut Cx<'_>) {
        self.checkpoint(cx);
        for _ in 0..64 {
            let wake = match self.wait() {
                Some(Wait::Sleep { ms, at }) if cx.now - at >= ms => Wake::Timer,
                Some(Wait::Tick { at }) if cx.now - at >= 120.0 => Wake::Timer,
                Some(Wait::Dig) if cx.bot.act.digger.target().is_none() => Wake::Dig,
                Some(Wait::Micro) => Wake::Micro,
                _ => return,
            };
            self.resume(cx, wake);
        }
    }

    /// The reflex's view for the console (`rec.reflex`): kind while one runs.
    pub fn view(&self) -> Option<&'static str> {
        self.kind()
    }
}

#[cfg(test)]
mod tests {
    //! tests/test_work_reflex_pure.js, the watcher's cases (the JS mocks become a test world read through the reflex and a bot whose
    //! clock, body and inventory the test moves).
    use super::*;
    use crate::bot::{Kit, Options};
    use crate::client::inv::item::Item;
    use crate::client::Shared;
    use crate::data::Registry;
    use crate::skills::options::Site;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    struct Tw(Rc<dyn Fn(i32, i32, i32) -> Option<u32>>);
    impl aipcore::world::World for Tw {
        fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
            (self.0)(x, y, z)
        }
    }
    #[derive(Default)]
    struct Regs(Mutex<Vec<i32>>);
    impl Site for Regs {
        fn add_temp(&self, t: Temp) {
            if let Ok(mut v) = self.0.lock() {
                v.push(t.cell[1]);
            }
        }
    }

    fn kit() -> Arc<Kit> {
        Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"))
    }
    fn sid(k: &Kit, n: &str) -> u32 {
        k.reg.block_by_name(n).map_or(0, |b| b.default_state)
    }
    fn bot(k: &Arc<Kit>, items: &[(usize, &str)]) -> Bot {
        let mut b = Bot::offline(
            Arc::new(Shared::with_vanilla(k.reg.clone())),
            k.clone(),
            1,
            "p",
            Options::default(),
            0.0,
        );
        for (slot, n) in items {
            let id = b.inv.items.id(n).unwrap_or(-1);
            let it = Item::new(id, 1, &b.inv.items);
            b.inv.inventory.slots[*slot] = Some(it);
        }
        b.inv.quick_bar = Some(0);
        b.session.state.health = Some(20.0);
        let e = &mut b.act.body.entity;
        e.pos = [0.5, 20.0, 0.5];
        e.on_ground = false;
        e.vel = [0.0, -0.8, 0.0];
        b
    }
    fn world(f: impl Fn(i32, i32, i32) -> Option<u32> + 'static) -> TestWorld {
        let f: Rc<dyn Fn(i32, i32, i32) -> Option<u32>> = Rc::new(f);
        Rc::new(move || Box::new(Tw(f.clone())) as Box<dyn aipcore::world::World>)
    }
    /// One moment of the watcher: `tick` (a physicsTick: the listener, then the checkpoint after the update) or not (a pass: what came due).
    fn step(
        w: &mut Watcher,
        b: &mut Bot,
        r: &Rules,
        v: &TestWorld,
        now: f64,
        tick: bool,
        ev: &mut Vec<(String, Json)>,
    ) {
        let pack = Pack::default();
        let mut cx = Cx {
            bot: b,
            rules: r,
            pack: &pack,
            now,
            events: ev,
            view: Some(v.clone()),
        };
        if tick {
            w.tick(&mut cx);
            w.checkpoint(&mut cx);
        }
        w.after(&mut cx);
    }

    #[test]
    fn b1_the_chase_stops_at_a_ledge() {
        // a pillar top at (0, 9, 0) (the bot's feet at y 10), the ground at y 0 around it
        let mut k = |x: i32, y: i32, z: i32| {
            if (x == 0 && z == 0 && y <= 9) || y <= 0 {
                K::Solid
            } else {
                K::Air
            }
        };
        assert!(super::ledge_ahead(
            &mut k,
            [0.5, 10.0, 0.5],
            [6.0, 2.0, 0.5]
        ));
        assert!(!super::ledge_ahead(
            &mut k,
            [0.5, 1.0, 3.5],
            [6.0, 1.0, 3.5]
        ));
        assert!(!super::ledge_ahead(
            &mut k,
            [0.5, 10.0, 0.5],
            [0.5, 2.0, 0.5]
        ));
        // a step down of two is walked
        let mut k2 = |_x: i32, y: i32, _z: i32| if y <= 7 { K::Solid } else { K::Air };
        assert!(!super::ledge_ahead(
            &mut k2,
            [0.5, 10.0, 0.5],
            [6.0, 8.0, 0.5]
        ));
    }

    #[test]
    fn a_fall_fires_once_stops_the_task_and_lets_go() {
        let k = kit();
        let (stone, air) = (sid(&k, "stone"), sid(&k, "air"));
        let floor = |f: i32| world(move |_, y, _| Some(if y <= f { stone } else { air }));
        let r = Rules::default();
        let mut b = bot(&k, &[(36, "water_bucket")]);
        let mut w = Watcher::new();
        let mut ev = Vec::new();
        let v = floor(0);
        step(&mut w, &mut b, &r, &v, 1000.0, true, &mut ev);
        assert!(r.preempted(), "the task is stopped");
        assert_eq!(w.fired, 1);
        step(&mut w, &mut b, &r, &v, 1050.0, true, &mut ev);
        assert_eq!(w.fired, 1, "once");
        // down to 3 blocks over the floor: the water goes down (use_item), once
        b.act.body.entity.pos[1] = 3.0;
        b.out.clear();
        let mut t = 1050.0;
        for _ in 0..4 {
            t += 25.0;
            step(&mut w, &mut b, &r, &v, t, false, &mut ev);
        }
        let used = b
            .out
            .iter()
            .filter(|p| matches!(p, crate::proto::v767::play_s::Packet::UseItem(_)))
            .count();
        assert_eq!(used, 1, "water put down near the ground");
        b.act.body.entity.on_ground = true;
        for _ in 0..60 {
            t += 25.0;
            step(&mut w, &mut b, &r, &v, t, false, &mut ev);
        }
        assert!(!r.preempted() && !w.active(), "let go");
        let names: Vec<&str> = ev.iter().map(|e| e.0.as_str()).collect();
        assert_eq!(names, ["reflex", "reflex_end"]);
        // negative controls
        let cases: [(&str, i32, bool, bool, f64); 4] = [
            ("a fall of 2 blocks is not worth it", 18, false, true, -0.8),
            ("water breaks the fall", 0, true, true, -0.8),
            ("switched off", 0, false, false, -0.8),
            ("a jump or a step down is not a fall", 0, false, true, -0.1),
        ];
        for (why, f, water, on, vy) in cases {
            let r = Rules::default();
            let mut b = bot(&k, &[(36, "water_bucket")]);
            b.act.body.entity.in_water = water;
            b.act.body.entity.vel[1] = vy;
            let mut w = Watcher::new();
            w.enabled = on;
            step(&mut w, &mut b, &r, &floor(f), 1000.0, true, &mut Vec::new());
            assert_eq!(w.fired, 0, "{why}");
        }
    }

    #[test]
    fn a_fall_without_a_bucket_puts_one_block_the_server_confirms() {
        let k = kit();
        let (stone, air) = (sid(&k, "stone"), sid(&k, "air"));
        let run = |confirm: bool| -> Vec<i32> {
            let solid: Rc<RefCell<Vec<i32>>> = Rc::default();
            let s2 = solid.clone();
            let kind = move |x: i32, y: i32, z: i32| {
                x != 0 || z != 0 || y <= -40 || s2.borrow().contains(&y)
            };
            let k2 = kind.clone();
            let v = world(move |x, y, z| Some(if k2(x, y, z) { stone } else { air }));
            let regs = Arc::new(Regs::default());
            let r = Rules {
                temps: true,
                site: regs.clone(),
                ..Rules::default()
            };
            let mut b = bot(&k, &[(36, "cobblestone")]);
            b.act.body.entity.vel[1] = -1.5;
            let mut w = Watcher::new();
            let mut ev = Vec::new();
            let mut t = 1000.0;
            let mut placed = 0;
            for i in 0..75 {
                // the body falls half a block every 20 ms onto the first solid cell under it; a tick every 60 ms
                let e = &mut b.act.body.entity;
                if !e.on_ground {
                    let below = e.pos[1].floor() as i32 - 1;
                    if kind(0, below, 0) && e.pos[1] - f64::from(below + 1) < 0.5 {
                        e.pos[1] = f64::from(below + 1);
                        e.on_ground = true;
                    } else {
                        e.pos[1] -= 0.5;
                    }
                }
                step(&mut w, &mut b, &r, &v, t, i % 3 == 0, &mut ev);
                // the server: a use against a wall puts the block into the cell asked for (the last one registered)
                let got: Vec<i32> = regs.0.lock().map(|v| v.clone()).unwrap_or_default();
                if confirm && got.len() > placed {
                    placed = got.len();
                    if let Some(y) = got.last() {
                        solid.borrow_mut().push(*y);
                    }
                }
                t += 20.0;
            }
            let got: Vec<i32> = regs.0.lock().map(|v| v.clone()).unwrap_or_default();
            got
        };
        let a = run(true);
        assert_eq!(a.len(), 1, "one block for the catch ({a:?})");
        let n = run(false);
        assert!(
            n.len() > 1,
            "negative control: without an answer it tries again lower ({n:?})"
        );
    }

    #[test]
    fn buried_fires_after_three_ticks_never_for_air_a_fixture_or_a_slab() {
        let k = kit();
        let (stone, air) = (sid(&k, "stone"), sid(&k, "air"));
        for (head, fires) in [
            ("gravel", true),
            ("air", false),
            ("chest", false),
            ("oak_slab", false),
        ] {
            let h = sid(&k, head);
            let v = world(move |_, y, _| {
                Some(if y <= 19 {
                    stone
                } else if y == 21 {
                    h
                } else {
                    air
                })
            });
            let r = Rules::default();
            let mut b = bot(&k, &[]);
            let e = &mut b.act.body.entity;
            e.on_ground = true;
            e.vel = [0.0; 3];
            let mut w = Watcher::new();
            let mut ev = Vec::new();
            for i in 0..5 {
                let t = 1000.0 + 50.0 * f64::from(i);
                step(&mut w, &mut b, &r, &v, t, true, &mut ev);
                if i < 2 {
                    assert_eq!(w.fired, 0, "{head}: not on the first ticks");
                }
            }
            assert_eq!(w.fired > 0, fires, "{head}");
            if fires {
                assert_eq!(w.kind(), Some("suffocate"));
            }
        }
    }

    /// Unit DT13: the breath reflex holds the jump even after the stopped command's end released the body (the runner's empty frame), so a bot
    /// deep in water swims up instead of sinking at the client's -0.025 a tick until it drowns.
    #[test]
    fn dt13_breath_holds_the_jump_after_the_stopped_command_lets_go() {
        let k = kit();
        let water = sid(&k, "water");
        let v = world(move |_, y, _| Some(if y <= 30 { water } else { 0 }));
        let r = Rules::default();
        let mut b = bot(&k, &[]);
        b.act.body.entity.in_water = true;
        b.act.body.entity.vel = [0.0, -0.025, 0.0];
        let mut w = Watcher::new();
        let mut ev = Vec::new();
        let mut t = 1000.0;
        for _ in 0..160 {
            t += 50.0;
            step(&mut w, &mut b, &r, &v, t, true, &mut ev);
        }
        assert_eq!(w.kind(), Some("breath"));
        assert!(b.act.body.controls.get(Key::Jump));
        // the stopped command's end: runner.rs finish -> release (every key up)
        b.set_control(Key::Jump, false);
        for _ in 0..4 {
            t += 50.0;
            step(&mut w, &mut b, &r, &v, t, false, &mut ev);
        }
        assert!(b.act.body.controls.get(Key::Jump), "the jump is held again");
        assert!(r.preempted() && w.active());
    }

    /// Unit DT13: away from a creeper by a free way: along a wall when straight away is the wall; none in a corner.
    #[test]
    fn dt13_flee_from_a_creeper_by_a_free_way() {
        let mut wall = |x: i32, y: i32, _z: i32| if y <= 0 || x <= -1 { K::Solid } else { K::Air };
        let yaw = super::flee_yaw(&mut wall, [0.5, 1.0, 0.5], [2.5, 1.0, 0.5], &[])
            .expect("a way along the wall");
        let (fx, fz) = (-yaw.sin(), -yaw.cos());
        assert!(
            fx.abs() < 1e-9 && (fz.abs() - 1.0).abs() < 1e-9,
            "along the wall: {fx} {fz}"
        );
        let mut corner = |x: i32, y: i32, z: i32| {
            if y <= 0 || x <= -1 || z >= 1 {
                K::Solid
            } else {
                K::Air
            }
        };
        assert_eq!(
            super::flee_yaw(&mut corner, [0.5, 1.0, 0.5], [2.5, 1.0, -1.5], &[]),
            None
        );
        // a zombie on the +z side: the way along the wall towards -z
        let yaw = super::flee_yaw(
            &mut wall,
            [0.5, 1.0, 0.5],
            [2.5, 1.0, 0.5],
            &[[0.5, 1.0, 4.5]],
        )
        .expect("a way");
        assert!(
            (-yaw.cos() + 1.0).abs() < 1e-9,
            "away from the zombie: {}",
            -yaw.cos()
        );
        // open ground: straight away; a drop of three is no way
        let mut open = |_x: i32, y: i32, _z: i32| if y <= 0 { K::Solid } else { K::Air };
        let yaw = super::flee_yaw(&mut open, [0.5, 1.0, 0.5], [2.5, 1.0, 0.5], &[]).expect("open");
        assert!((-yaw.sin() + 1.0).abs() < 1e-9);
        let mut pit = |x: i32, y: i32, _z: i32| {
            if (y <= 0 && x >= 0) || y <= -3 {
                K::Solid
            } else {
                K::Air
            }
        };
        let yaw = super::flee_yaw(&mut pit, [0.5, 1.0, 0.5], [2.5, 1.0, 0.5], &[])
            .expect("not into the pit");
        assert!(-yaw.sin() > -1e-9, "no step towards -x: {}", -yaw.sin());
    }

    /// Unit B2FIGHT: a mob spawned into the bot's view (`held`: its main hand).
    fn spawn(b: &mut Bot, id: i32, name: &str, at: [f64; 3], held: Option<&str>) {
        use crate::proto::v767::play_c::{self, Packet};
        use crate::proto::v767::types;
        let reg = b.kit.reg.clone();
        let ty = reg
            .entity_by_name(name)
            .map_or(-1, |e| e.internal_id as i32);
        b.session.state.apply(
            &Packet::SpawnEntity(play_c::SpawnEntity {
                entity_id: id,
                object_uuid: 1000 + id as u128,
                type_: ty,
                x: at[0],
                y: at[1],
                z: at[2],
                ..Default::default()
            }),
            &reg,
        );
        if let Some(h) = held {
            let item_id = reg.item_id(h).map_or(-1, |i| i as i32);
            b.session.state.apply(
                &Packet::EntityEquipment(play_c::EntityEquipment {
                    entity_id: id,
                    equipments: vec![play_c::EntityEquipmentEquipments {
                        slot: 0,
                        item: types::Slot {
                            item_count: 1,
                            anon1: Some(types::SlotAnon {
                                item_id,
                                ..Default::default()
                            }),
                        },
                    }],
                }),
                &reg,
            );
        }
    }

    /// Unit B2FIGHT: a bot standing on flat ground at (0.5, 1, 0.5) (`wet`: in a sea three deep), health 20 then `hp` (hurt at 10000 when
    /// lower), `mobs` in view; the watcher's ticks from 10000 for `n` ticks. (watcher, bot)
    fn b2_run(
        hp: f32,
        wet: bool,
        mobs: &[(&str, [f64; 3], Option<&str>)],
        wall: Option<([i32; 2], [i32; 2])>,
        n: u32,
    ) -> (Watcher, Bot) {
        let k = kit();
        let (stone, air, water) = (sid(&k, "stone"), sid(&k, "air"), sid(&k, "water"));
        let v = world(move |x, y, z| {
            let in_wall = wall.is_some_and(|(wx, wz)| {
                (wx[0]..=wx[1]).contains(&x) && (wz[0]..=wz[1]).contains(&z) && y <= 3
            });
            Some(if y <= 0 || in_wall {
                stone
            } else if wet && y <= 3 {
                water
            } else {
                air
            })
        });
        let r = Rules::default();
        let mut b = bot(&k, &[(36, "iron_sword"), (37, "bread")]);
        b.session.state.food = Some(20);
        let e = &mut b.act.body.entity;
        e.pos = [0.5, 1.0, 0.5];
        e.on_ground = !wet;
        e.in_water = wet;
        e.vel = [0.0, 0.0, 0.0];
        for (i, (name, at, held)) in mobs.iter().enumerate() {
            spawn(&mut b, 50 + i as i32, name, *at, *held);
        }
        let mut w = Watcher::attach(&b, &r);
        if hp < 20.0 {
            b.session.state.health = Some(hp);
            w.health(&b, 10000.0);
        }
        let mut ev = Vec::new();
        for t in 0..n {
            step(
                &mut w,
                &mut b,
                &r,
                &v,
                10000.0 + 50.0 * f64::from(t),
                true,
                &mut ev,
            );
        }
        (w, b)
    }

    /// The bot's forward direction (mineflayer's yaw: forward is (-sin, -cos)).
    fn b2_ahead(b: &Bot) -> [f64; 2] {
        let y = b.act.body.entity.yaw;
        [-y.sin(), -y.cos()]
    }

    /// Unit B2FIGHT: hit by a skeleton 12 blocks off on open ground at fair health, the reflex does not chase it (the walk goes on); a zombie
    /// that hit it from the same distance is still fought; a skeleton within a dash is fought.
    #[test]
    fn b2fight_no_chase_of_an_archer_across_open_ground() {
        let (w, b) = b2_run(
            17.0,
            false,
            &[("skeleton", [12.5, 1.0, 0.5], Some("bow"))],
            None,
            8,
        );
        assert!(!w.active(), "no reflex for the archer");
        assert!(!b.act.body.controls.get(Key::Forward));
        let (w, _) = b2_run(17.0, false, &[("zombie", [8.5, 1.0, 0.5], None)], None, 8);
        assert_eq!(w.kind(), Some("fight"), "a zombie is fought as before");
        let (w, b) = b2_run(
            17.0,
            false,
            &[("skeleton", [3.5, 1.0, 0.5], Some("bow"))],
            None,
            8,
        );
        assert_eq!(w.kind(), Some("fight"), "an archer within a dash");
        assert!(b2_ahead(&b)[0] > 0.9, "towards it: {:?}", b2_ahead(&b));
    }

    /// Unit B2FIGHT: low and being shot, the bot runs to cover from the archer (a wall piece beside it); on open ground there is none and the
    /// walk goes on (no flee in the open, no chase); behind a wall it walks on.
    #[test]
    fn b2fight_low_and_shot_runs_out_of_sight() {
        let (w, b) = b2_run(
            8.0,
            false,
            &[("skeleton", [12.5, 1.0, 0.5], Some("bow"))],
            Some(([3, 3], [3, 5])),
            8,
        );
        assert_eq!(w.kind(), Some("fight"));
        assert!(b.act.body.controls.get(Key::Forward));
        let a = b2_ahead(&b);
        assert!(
            a[1] > 0.5 && a[0] < 0.8,
            "to the cover behind the wall piece: {a:?}"
        );
        assert!(
            b.inv.held().is_none_or(|i| &*i.name != "bread"),
            "no meal in its sight"
        );
        let (w, b) = b2_run(
            8.0,
            false,
            &[("skeleton", [12.5, 1.0, 0.5], Some("bow"))],
            None,
            8,
        );
        assert!(!w.active(), "open ground: no cover, the walk goes on");
        assert!(!b.act.body.controls.get(Key::Forward));
        let (w, _) = b2_run(
            8.0,
            false,
            &[("skeleton", [12.5, 1.0, 0.5], Some("bow"))],
            Some(([6, 6], [-100, 100])),
            8,
        );
        assert!(!w.active(), "a wall between: nothing to run from");
    }

    /// Unit B2FIGHT: swimming within a trident drowned's range the bot swims away from it (jump held), unhurt; a drowned without a trident at
    /// the same distance is left to the walk as any melee mob out of reach.
    #[test]
    fn b2fight_out_of_the_water_away_from_a_trident() {
        let (w, b) = b2_run(
            20.0,
            true,
            &[("drowned", [8.5, 1.0, 0.5], Some("trident"))],
            None,
            8,
        );
        assert_eq!(w.kind(), Some("fight"));
        let c = &b.act.body.controls;
        assert!(c.get(Key::Forward) && c.get(Key::Jump));
        assert!(b2_ahead(&b)[0] < -0.9, "away from it: {:?}", b2_ahead(&b));
        let (w, b) = b2_run(20.0, true, &[("drowned", [8.5, 1.0, 0.5], None)], None, 8);
        assert!(!w.active(), "{:?} {:?}", w.kind(), b.act.body.entity);
        let (w, _) = b2_run(
            20.0,
            false,
            &[("drowned", [8.5, 1.0, 0.5], Some("trident"))],
            None,
            8,
        );
        assert!(!w.active(), "on land at full health: the walk goes on");
    }

    #[test]
    fn the_runner_sees_the_preempt_on_every_copy_of_the_rules() {
        // the runner's check (skills/runner.rs `tick`) reads this flag
        let r = Rules::default();
        let k = kit();
        let b = bot(&k, &[]);
        r.preempt.store(true, Ordering::SeqCst);
        let _w = Watcher::attach(&b, &r);
        assert!(!r.preempted(), "attach lets go");
        r.preempt.store(true, Ordering::SeqCst);
        assert!(r.clone().preempted(), "every copy of the rules sees it");
    }
}
