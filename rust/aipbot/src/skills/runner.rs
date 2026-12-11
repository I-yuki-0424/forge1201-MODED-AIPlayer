//! src/skills/runner.js: one command on the bot's clock, recorded tick by tick. A command is an async fn over a [`Ctx`]; it advances the game
//! only through [`Ctx::tick`] and ends by returning (success) or with a [`Fail`] whose reason is from the closed list [`Reason`]. The runner
//! turns budget overruns, death, disconnects and cancellation into reasons too, so every outcome is named.

use super::exec::{Io, NextTick, Turn};
use super::options::Rules;
use super::world::Wv;
use crate::act::inputs::{Drop, Frame};
use crate::bot::Bot;
use crate::proto::json::Json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard};

/// The closed failure taxonomy (runner.js REASONS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    InvalidArgs,
    InvalidTarget,
    MissingItem,
    MissingTool,
    MissingMaterials,
    NoStation,
    Unreachable,
    Stuck,
    PreconditionFailed,
    Protected,
    NotVisible,
    NotConfirmed,
    TargetLost,
    Timeout,
    Died,
    Disconnected,
    Cancelled,
    Internal,
}

pub const REASONS: [(Reason, &str, &str); 18] = [
    (Reason::InvalidArgs, "invalid_args", "arguments fail the command schema"),
    (Reason::InvalidTarget, "invalid_target", "the target does not exist or is not of the required kind or state"),
    (Reason::MissingItem, "missing_item", "a required item is not in the inventory"),
    (Reason::MissingTool, "missing_tool", "no tool in the inventory can harvest the block"),
    (Reason::MissingMaterials, "missing_materials", "the inventory lacks the ingredients or fuel"),
    (Reason::NoStation, "no_station", "no crafting table / furnace / container within range"),
    (Reason::Unreachable, "unreachable", "no walking path to a position from which the target can be reached"),
    (Reason::Stuck, "stuck", "a path exists but the bot stopped making progress along it"),
    (Reason::PreconditionFailed, "precondition_failed", "a precondition of the command does not hold (detail.unmet lists each one with the measured value; atomic mode only): nothing was done, the caller (the router) decides what to do first"),
    (Reason::Protected, "protected", "the block is a fixture the owner placed (a chest, ender chest or shulker box the bot did not place, or a tagged block): it is never broken"),
    (Reason::NotVisible, "not_visible", "no unobstructed line from the eye to the target"),
    (Reason::NotConfirmed, "not_confirmed", "the input was sent but the server did not confirm the expected change"),
    (Reason::TargetLost, "target_lost", "the target entity disappeared without being killed or picked up"),
    (Reason::Timeout, "timeout", "the tick budget of the command ran out"),
    (Reason::Died, "died", "the bot died during the command"),
    (Reason::Disconnected, "disconnected", "the connection ended during the command"),
    (Reason::Cancelled, "cancelled", "the caller cancelled the command"),
    (Reason::Internal, "internal", "an unexpected exception (a bug: the trace holds the stack)"),
];

impl Reason {
    pub fn as_str(self) -> &'static str {
        REASONS
            .iter()
            .find(|r| r.0 == self)
            .map_or("internal", |r| r.1)
    }
    pub fn parse(s: &str) -> Option<Reason> {
        REASONS.iter().find(|r| r.1 == s).map(|r| r.0)
    }
}

/// A SkillError: a reason and its detail.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub reason: Reason,
    pub detail: Json,
}

pub type R<T> = Result<T, Fail>;

pub fn fail<T>(reason: Reason, detail: Json) -> R<T> {
    Err(Fail { reason, detail })
}
pub fn err(reason: Reason, detail: Json) -> Fail {
    Fail { reason, detail }
}

// ---- JSON values as the JS writes them (key order kept)

pub mod j {
    use crate::proto::json::Json;
    pub fn o(kv: Vec<(&str, Json)>) -> Json {
        Json::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    pub fn n(v: f64) -> Json {
        Json::Num(v)
    }
    pub fn i(v: i64) -> Json {
        Json::Num(v as f64)
    }
    pub fn s(v: &str) -> Json {
        Json::Str(v.to_string())
    }
    pub fn b(v: bool) -> Json {
        Json::Bool(v)
    }
    pub fn null() -> Json {
        Json::Null
    }
    pub fn a(v: Vec<Json>) -> Json {
        Json::Arr(v)
    }
    /// {x, y, z}
    pub fn cell(c: [i32; 3]) -> Json {
        o(vec![
            ("x", i(c[0].into())),
            ("y", i(c[1].into())),
            ("z", i(c[2].into())),
        ])
    }
    /// [x, y, z]
    pub fn arr3(c: [i32; 3]) -> Json {
        a(vec![i(c[0].into()), i(c[1].into()), i(c[2].into())])
    }
    pub fn opt_s(v: Option<&str>) -> Json {
        v.map_or(Json::Null, s)
    }
    /// `{...a, ...b}` (b's keys win, in a's place; new keys after)
    pub fn merge(a: Json, b: Json) -> Json {
        let mut out: Vec<(String, Json)> = match a {
            Json::Obj(v) => v,
            _ => Vec::new(),
        };
        if let Json::Obj(v) = b {
            for (k, x) in v {
                if let Some(e) = out.iter_mut().find(|e| e.0 == k) {
                    e.1 = x;
                } else {
                    out.push((k, x));
                }
            }
        }
        Json::Obj(out)
    }
}

/// `Math.round` with its signed zeros: -0.5 <= x < 0 (and -0) give -0 (aipcore::jsmath::round gives +0 there; the traces show the sign).
pub fn js_round(x: f64) -> f64 {
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    if x == 0.0 {
        return x;
    }
    aipcore::jsmath::round(x)
}
/// `Math.round(v * 100) / 100`
pub fn r2(v: f64) -> f64 {
    js_round(v * 100.0) / 100.0
}
/// `Math.round(v * 1000) / 1000`
pub fn r3(v: f64) -> f64 {
    js_round(v * 1000.0) / 1000.0
}

/// The caller's cancel token (`opts.cancel`).
#[derive(Clone, Default)]
pub struct Cancel(pub Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The trace cap (5 minutes of ticks).
pub const TRACE_CAP: usize = 6000;

/// runner.js `keyBits`: FBLRJSNAU, then Q (drop) and X (swap).
pub fn key_bits(f: &Frame) -> String {
    let ks = [
        f.forward, f.back, f.left, f.right, f.jump, f.sprint, f.sneak, f.attack, f.use_,
    ];
    let mut s: String = ks
        .iter()
        .zip("FBLRJSNAU".chars())
        .map(|(&on, c)| if on { c } else { '.' })
        .collect();
    if f.drop.is_some() {
        s.push('Q');
    }
    if f.swap {
        s.push('X');
    }
    s
}

/// The bot's own state a command reads between ticks (`bot.entity`, `bot.quickBarSlot`, `bot.food`).
#[derive(Clone, Copy, Debug)]
pub struct Me {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub in_water: bool,
    pub collided_h: bool,
    /// body.js `eye()` (sneaking lowers it)
    pub eye: [f64; 3],
    pub quick_bar: Option<i32>,
    pub food: Option<i32>,
    pub entity_id: Option<i32>,
}

/// runner.js `Ctx`.
pub struct Ctx {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    /// the number of the bot's skills body (`bot.__skillBody`)
    pub body: i64,
    pub atomic: bool,
    pub max_ticks: u64,
    pub cancel: Cancel,
    /// the tick count at which the caller's cancel is seen set (a replay of a recorded cancel; live: None)
    pub cancel_at: Option<u64>,
    pub t: u64,
    pub trace: Vec<Json>,
    pub phases: Vec<Json>,
    pub phase_name: String,
    deaths0: u64,
    ends0: u64,
}

impl Ctx {
    pub fn new(
        io: Arc<Io>,
        rules: Arc<Rules>,
        body: i64,
        atomic: bool,
        max_ticks: u64,
        cancel: Cancel,
    ) -> Ctx {
        let s = io.sig();
        Ctx {
            io,
            rules,
            body,
            atomic,
            max_ticks,
            cancel,
            cancel_at: None,
            t: 0,
            trace: Vec::new(),
            phases: Vec::new(),
            phase_name: "start".into(),
            deaths0: s.deaths,
            ends0: s.ends,
        }
    }

    /// The bot (never across an await).
    pub fn bot(&self) -> MutexGuard<'_, Bot> {
        self.io.bot()
    }

    /// Runs `f` on the bot's world view.
    pub fn world<T>(&self, f: impl FnOnce(&mut Wv) -> T) -> T {
        let bot = self.io.bot();
        let mut w = Wv::of(&bot, &self.rules);
        f(&mut w)
    }

    pub fn me(&self) -> Me {
        let b = self.io.bot();
        me_of(&b)
    }

    /// `ctx.phase(name, data)`.
    pub fn phase(&mut self, name: &str, data: Vec<(&str, Json)>) {
        if crate::bot::fall_trace() && name.starts_with("bridge") {
            eprintln!("[fall-trace] phase {name} {}", j::o(data.clone()));
        }
        self.phase_name = name.to_string();
        let mut kv = vec![("t", j::i(self.t as i64)), ("phase", j::s(name))];
        kv.extend(data);
        self.phases.push(j::o(kv));
    }

    fn dead(&self) -> bool {
        self.io.sig().deaths > self.deaths0
    }
    fn ended(&self) -> bool {
        self.io.sig().ends > self.ends0
    }

    /// `ctx.tick(frame)`: apply the frame now, wait for the physics tick that uses it.
    pub async fn tick(&mut self, frame: Frame) -> R<()> {
        if self.cancel.is_set() || self.rules.preempted() || self.cancel_at == Some(self.t) {
            return fail(Reason::Cancelled, j::o(vec![]));
        }
        if self.ended() {
            return fail(Reason::Disconnected, j::o(vec![]));
        }
        if self.dead() {
            return fail(Reason::Died, j::o(vec![]));
        }
        if self.t >= self.max_ticks {
            return fail(
                Reason::Timeout,
                j::o(vec![
                    ("ticks", j::i(self.t as i64)),
                    ("phase", j::s(&self.phase_name)),
                ]),
            );
        }
        let row = {
            let mut b = self.io.bot();
            b.frame(self.body, &frame);
            let e = &b.act.body.entity;
            j::a(vec![
                j::i(self.t as i64),
                j::s(&self.phase_name),
                j::s(&key_bits(&frame)),
                j::n(r3(e.pos[0])),
                j::n(r3(e.pos[1])),
                j::n(r3(e.pos[2])),
                j::n(r3(e.vel[0])),
                j::n(r3(e.vel[1])),
                j::n(r3(e.vel[2])),
                j::n(r3(e.yaw)),
                j::n(r3(e.pitch)),
                j::i(i64::from(e.on_ground)),
                b.inv.quick_bar.map_or(Json::Null, |q| j::i(q.into())),
            ])
        };
        if self.trace.len() < TRACE_CAP {
            self.trace.push(row);
        }
        self.t += 1;
        let after = self.io.sig().ticks;
        NextTick {
            io: self.io.clone(),
            after,
        }
        .await;
        Ok(())
    }

    /// `ctx.idle(n)`
    pub async fn idle(&mut self, n: u64) -> R<()> {
        for _ in 0..n {
            self.tick(Frame::default()).await?;
        }
        Ok(())
    }

    /// The clock's rate (time_scale.js `scale`).
    pub fn scale(&self) -> f64 {
        self.io.bot().act.clock.scale()
    }

    /// `ctx.until(pred, ticks, reason, frame)`: tick with `frame` until `pred` holds; fails with `reason` after `ticks` (x the clock's rate).
    pub async fn until(
        &mut self,
        mut pred: impl FnMut(&mut Ctx) -> bool + Send,
        ticks: f64,
        reason: Reason,
        mut frame: impl FnMut(&mut Ctx) -> Frame + Send,
    ) -> R<u64> {
        let n = (ticks * self.scale()).ceil() as u64;
        for i in 0..n {
            if pred(self) {
                return Ok(i);
            }
            let f = frame(self);
            self.tick(f).await?;
        }
        if pred(self) {
            return Ok(n);
        }
        fail(
            reason,
            j::o(vec![
                ("waited_ticks", j::i(n as i64)),
                ("phase", j::s(&self.phase_name)),
            ]),
        )
    }

    /// `ctx.until` with one fixed frame.
    pub async fn until_f(
        &mut self,
        pred: impl FnMut(&mut Ctx) -> bool + Send,
        ticks: f64,
        reason: Reason,
        frame: Frame,
    ) -> R<u64> {
        self.until(pred, ticks, reason, move |_| frame).await
    }

    /// `ctx.during(promise, ticks, reason)`: the promise is `settled` (polled at each tick boundary; JS sees a settled promise only after
    /// its then-callback ran, so the first check is always false and at least one empty tick passes).
    pub async fn during<T: Send>(
        &mut self,
        mut settled: impl FnMut(&mut Ctx) -> Option<R<T>> + Send,
        ticks: f64,
        reason: Reason,
    ) -> R<T> {
        let mut first = true;
        let mut got: Option<R<T>> = None;
        let r = self
            .until(
                |cx| {
                    if first {
                        first = false;
                        return false;
                    }
                    if got.is_none() {
                        got = settled(cx);
                    }
                    got.is_some()
                },
                ticks,
                reason,
                |_| Frame::default(),
            )
            .await;
        r?;
        match got {
            Some(Ok(v)) => Ok(v),
            Some(Err(e)) => Err(e),
            None => fail(reason, j::o(vec![])),
        }
    }

    /// Gives the event loop one turn (JS `setImmediate`).
    pub async fn turn(&self) {
        let after = self.io.sig().turns;
        Turn {
            io: self.io.clone(),
            after,
        }
        .await;
    }
}

pub fn me_of(b: &Bot) -> Me {
    let e = &b.act.body.entity;
    let sneak = b.act.body.controls.sneak;
    Me {
        pos: e.pos,
        vel: e.vel,
        yaw: e.yaw,
        pitch: e.pitch,
        on_ground: e.on_ground,
        in_water: e.in_water,
        collided_h: e.collided_h,
        eye: [
            e.pos[0],
            e.pos[1] + if sneak { 1.27 } else { 1.62 },
            e.pos[2],
        ],
        quick_bar: b.inv.quick_bar.map(i32::from),
        food: b.session.state.food,
        entity_id: b.session.state.me,
    }
}

/// A frame with keys and a look (most frames of the commands).
pub fn look(yaw: f64, pitch: f64) -> Frame {
    Frame {
        yaw: Some(yaw),
        pitch: Some(pitch),
        ..Frame::default()
    }
}

/// The trace's drop key.
pub fn drop_of(stack: bool) -> Drop {
    if stack {
        Drop::Stack
    } else {
        Drop::One
    }
}

/// What `run` resolves to ({ok, reason, detail, ticks, ms, phases, trace}).
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub reason: Option<Reason>,
    pub detail: Json,
    pub ticks: u64,
    pub ms: f64,
    pub phases: Vec<Json>,
    pub trace: Vec<Json>,
}

impl Outcome {
    pub fn failed(reason: Reason, detail: Json) -> Outcome {
        Outcome {
            ok: false,
            reason: Some(reason),
            detail,
            ticks: 0,
            ms: 0.0,
            phases: Vec::new(),
            trace: Vec::new(),
        }
    }
    pub fn to_json(&self) -> Json {
        j::o(vec![
            ("ok", j::b(self.ok)),
            (
                "reason",
                self.reason.map_or(Json::Null, |r| j::s(r.as_str())),
            ),
            ("detail", self.detail.clone()),
            ("ticks", j::i(self.ticks as i64)),
            ("ms", j::n(self.ms)),
            ("phases", j::a(self.phases.clone())),
            ("trace", j::a(self.trace.clone())),
        ])
    }
}

/// runner.js `run`'s end: the body released, an open window closed, the result assembled. `t0`: the wall clock at the start.
pub fn finish(cx: Ctx, res: R<Json>, t0: f64) -> Outcome {
    let ms = {
        let mut b = cx.io.bot();
        b.release(cx.body);
        if b.inv.current.is_some() {
            let c = b.inv.close();
            b.out
                .push(crate::proto::v767::play_s::Packet::CloseWindow(c));
        }
        b.act.at.wall.floor() - t0.floor()
    };
    let (ok, reason, detail) = match res {
        Ok(d) => (true, None, if d.is_null() { j::o(vec![]) } else { d }),
        Err(f) => (false, Some(f.reason), f.detail),
    };
    Outcome {
        ok,
        reason,
        detail,
        ticks: cx.t,
        ms,
        phases: cx.phases,
        trace: cx.trace,
    }
}
