//! What the walkers (nav's `go`, the learned walk, the chunk router, the experts' runner) need from the layer that calls them: go.js's `env`
//! (src/work/bot/env.js `botEnv`). The action layer is the default for every command; the work layer (ported later) supplies its moves
//! (`run`: pillar, bridge, descend), the temporary-block registry with its times, the other bots, the structure being built, the pack's
//! temporary blocks, and its clock. Every method has the answer of a bot without a work layer as its default.

use crate::proto::json::Json;
use crate::skills::exec::{Io, NextTick};
use crate::skills::motion::feet_cell;
use crate::skills::options::MineBox;
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::skills::{ExecOpts, Rules};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type Step<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Another bot's position (`env.spots()`: {name, x, y, z}).
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: String,
    pub pos: [f64; 3],
}

/// One entry of the temporary-block registry (src/work/bot/temps.js) as the walkers read it.
#[derive(Clone, Debug, PartialEq)]
pub struct TempRec {
    pub dim: String,
    pub cell: [i32; 3],
    pub item: Option<String>,
    pub kind: String,
    pub by: Option<String>,
    /// `at`: the registry clock (ms) when it was added
    pub at: f64,
}

/// temps.js `Temps` as the walkers use it (the work layer's registry implements it; the action layer's `Site` writes the same registry).
pub trait TempList: Send + Sync {
    /// `list()`: every entry in the registry's order (oldest first)
    fn list(&self) -> Vec<TempRec>;
    /// `size`
    fn size(&self) -> usize;
    fn get(&self, dim: &str, cell: [i32; 3]) -> Option<TempRec>;
    fn has(&self, dim: &str, cell: [i32; 3]) -> bool {
        self.get(dim, cell).is_some()
    }
    /// `add({dim, x, y, z, item, kind, by})`
    fn add(&self, dim: &str, cell: [i32; 3], item: Option<&str>, kind: &str, by: &str);
    fn remove(&self, dim: &str, cell: [i32; 3]);
}

/// How a walker runs one command (`env.exec(name, args, {raw: true, maxTicks, cancel})`).
#[derive(Clone, Default)]
pub struct ExecO {
    pub max_ticks: Option<u64>,
    /// a walker's own token (go.js's watch); None: the env's
    pub cancel: Option<Cancel>,
}

/// go.js's `env` (module doc).
pub trait Env: Send {
    fn io(&self) -> &Arc<Io>;
    fn rules(&self) -> &Arc<Rules>;
    /// `env.cancel` (the unit's token)
    fn cancel(&self) -> &Cancel;
    /// `env.here()`: the feet cell
    fn here(&self) -> [i32; 3] {
        feet_cell(self.io().bot().act.body.entity.pos)
    }
    /// `env.exec(name, args, {raw: true, ...})`: the action layer with the env's (or the given) cancel
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecO) -> Step<'a, Outcome> {
        let (io, rules) = (self.io().clone(), self.rules().clone());
        let cancel = o.cancel.unwrap_or_else(|| self.cancel().clone());
        Box::pin(async move {
            crate::skills::execute(
                io,
                rules,
                name,
                &args,
                ExecOpts {
                    max_ticks: o.max_ticks,
                    cancel,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    /// `env.run(name, args)`: a move of the work layer (pillar, bridge, descend); None: not in this environment
    fn run<'a>(&'a mut self, _name: &'a str, _args: Json) -> Option<Step<'a, Outcome>> {
        None
    }
    /// `env.spots()`: where the other bots stand
    fn spots(&self) -> Vec<Spot> {
        Vec::new()
    }
    /// `env.wrongDim()`
    fn wrong_dim(&self) -> bool {
        false
    }
    /// `bot.__keep`: the structure being built (None: no rule)
    fn keep(&self, _c: [i32; 3]) -> Option<bool> {
        None
    }
    /// `digStructure`: the walk may dig the structure's cells (`bot.__keep = null` while it runs)
    fn set_dig_structure(&mut self, _on: bool) {}
    /// `bot.__noCollect`
    fn no_collect(&self) -> bool {
        false
    }
    /// `bot.__temps`
    fn temps(&self) -> Option<Arc<dyn TempList>> {
        None
    }
    /// `env.tempItem(min)`: a block to seal or stack with (tempblocks.js choose), or None
    fn temp_item(&mut self, _min: u32) -> Option<String> {
        None
    }
    /// go.js `packBlocks(bot)`: how many temporary blocks the pack holds (tempblocks.js order over freeHeld)
    fn pack_blocks(&self) -> f64 {
        f64::INFINITY
    }
    /// move3/view.js `packCount(bot)` (tempblocks.js order over every held stack)
    fn pack_count(&self) -> f64 {
        0.0
    }
    /// `env.within`: the pit's box
    fn within(&self) -> Option<MineBox> {
        None
    }
    /// `env.profile().minY` (the dimension's floor)
    fn min_y(&self) -> i32 {
        self.io().bot().session.state.game.min_y.unwrap_or(-64)
    }
    /// `env.move3Temperature`
    fn move3_temperature(&self) -> f64 {
        0.0
    }
    /// `Date.now()`
    #[allow(clippy::misnamed_getters)]
    fn now(&self) -> f64 {
        self.io().bot().act.at.wall
    }
    /// `await sleep(ms)` (a `setTimeout`): by default the bot's wall clock, checked at each physics tick
    fn sleep<'a>(&'a mut self, ms: f64) -> Step<'a, ()> {
        Box::pin(sleep_wall(self.io().clone(), ms))
    }
    /// The event-loop turns a sliced search gave back (`await setImmediate` once per slice): by default `n` turns of the driver
    fn plan_turns<'a>(&'a mut self, n: usize) -> Step<'a, ()> {
        let io = self.io().clone();
        Box::pin(async move {
            for _ in 0..n {
                let after = io.sig().turns;
                crate::skills::exec::Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        })
    }
    /// Whether the walker's plans run one slice per event-loop turn, each slice on the world as it is then ([`Env::next_slice`] between
    /// them); false: every slice on one reading, [`Env::plan_turns`] after it. By default the task's choice (`Io::slices`).
    fn sliced(&self) -> bool {
        self.io().slices() == crate::skills::exec::Slices::Live
    }
    /// The wait between two slices of a sliced plan (`await setImmediate`): by default one [`crate::skills::exec::Slice`] (the driver's next
    /// pass, its packets applied, comes in between)
    fn next_slice<'a>(&'a mut self) -> Step<'a, ()> {
        let io = self.io().clone();
        Box::pin(async move { crate::skills::exec::Slice::next(&io).await })
    }
    /// whether the env has its own `env.nav` (sweep walks through it then: the work layer's trace)
    fn has_nav(&self) -> bool {
        false
    }
    /// `env.nav(t, o)`; None: go itself
    fn nav<'a>(
        &'a mut self,
        _t: super::go::Target,
        _o: super::go::GoOpts,
    ) -> Option<Step<'a, Json>> {
        None
    }
    /// the server's difficulty as the service polled it (shelter.js `setDifficulty`); None: unknown
    fn difficulty(&self) -> Option<String> {
        super::shelter::difficulty()
    }
    /// mineflayer's `bot.setControlState` from the walker (go.js: jump while sunk)
    fn set_control(&mut self, k: crate::act::Key, v: bool) {
        self.io().bot().set_control(k, v);
    }
    /// A walker's trace line (`NAV_TRACE`): off by default
    fn say(&self, _m: &str) {}
    /// The cell's chunk is in the bot's world (B2 unit b2nav: the walker waits at the edge of its loaded chunks instead of giving up)
    fn loaded_at(&self, c: [i32; 3]) -> bool {
        let io = self.io().clone();
        let rules = self.rules().clone();
        let b = io.bot();
        let v = crate::skills::world::Wv::of(&b, &rules)
            .sid(c[0], c[1], c[2])
            .is_some();
        v
    }
}

/// Waits `ms` of the bot's wall clock (JS `setTimeout`), resumed at each physics tick.
pub async fn sleep_wall(io: Arc<Io>, ms: f64) {
    let until = io.bot().act.at.wall + ms;
    while io.bot().act.at.wall < until {
        let after = io.sig().ticks;
        NextTick {
            io: io.clone(),
            after,
        }
        .await;
    }
}

/// An outcome of a move the environment does not have (`{ok: false, reason: 'refused'}` in JS: outside the closed reasons, so the
/// walkers see it as Json).
pub fn refused(why: &str) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s("refused")),
        ("detail", j::o(vec![("why", j::s(why))])),
    ])
}

/// A command's result as the walkers read it (`r.ok`, `r.reason`, `r.detail`, `r.ticks`).
#[derive(Clone, Debug, PartialEq)]
pub struct R {
    pub ok: bool,
    pub reason: Option<String>,
    pub detail: Json,
    pub ticks: Option<f64>,
}

impl R {
    pub fn of(o: &Outcome) -> R {
        R {
            ok: o.ok,
            reason: o.reason.map(|r| r.as_str().to_string()),
            detail: o.detail.clone(),
            ticks: Some(o.ticks as f64),
        }
    }
    pub fn of_json(j: &Json) -> R {
        R {
            ok: j.get("ok").bool().unwrap_or(false),
            reason: j.get("reason").str().map(str::to_string),
            detail: j.get("detail").clone(),
            ticks: j.get("ticks").num(),
        }
    }
    pub fn ok() -> R {
        R {
            ok: true,
            reason: None,
            detail: Json::Null,
            ticks: None,
        }
    }
    pub fn fail(reason: &str, detail: Json) -> R {
        R {
            ok: false,
            reason: Some(reason.to_string()),
            detail,
            ticks: None,
        }
    }
    pub fn reason(&self) -> &str {
        self.reason.as_deref().unwrap_or("")
    }
    pub fn is(&self, r: Reason) -> bool {
        self.reason.as_deref() == Some(r.as_str())
    }
}

/// The moves of the environment, as an [`R`].
pub async fn run_move(env: &mut dyn Env, name: &str, args: Json) -> R {
    match env.run(name, args) {
        Some(s) => R::of(&s.await),
        None => R::of_json(&refused("no move in this environment")),
    }
}

/// `env.exec` as an [`R`].
pub async fn exec(env: &mut dyn Env, name: &str, args: Json, o: ExecO) -> R {
    R::of(&env.exec(name, args, o).await)
}
