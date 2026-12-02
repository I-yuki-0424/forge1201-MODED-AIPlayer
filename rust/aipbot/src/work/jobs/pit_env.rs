//! What the pit's unit runner, the expert, the lake fill and the tree pass need from the work env (pit.js's `env`: src/work/bot/env.js `botEnv`
//! plus what the service sets: `within`, the registry, the job's dimension). Every JS `env.x && ...` test is a `has_x` here, so a fake env (the
//! L3 replays of scripts/bot/pit_fixtures.js) and the live [`crate::work::bot::env::BotEnv`] answer the same questions. Results are the JS
//! objects ({ok, reason, detail, ...}) as JSON: the pit reads reasons and detail fields by name, as the JS does.

use super::pit::{PitBox, PitWorld, C3};
use crate::experts::pit::policy::Model;
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use std::sync::Arc;

/// `env.exec(name, args, o)`'s options as the pit passes them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExecOpt {
    /// ms since the epoch (`o.deadline`): the instruction gets the ticks left (at least 40)
    pub deadline: Option<f64>,
    pub max_ticks: Option<u64>,
    pub raw: bool,
}
impl ExecOpt {
    pub fn deadline(d: f64) -> ExecOpt {
        ExecOpt {
            deadline: Some(d),
            ..ExecOpt::default()
        }
    }
    pub fn ticks(t: u64) -> ExecOpt {
        ExecOpt {
            max_ticks: Some(t),
            ..ExecOpt::default()
        }
    }
    pub fn to_json(&self) -> Json {
        let mut v = Vec::new();
        if self.raw {
            v.push(("raw", j::b(true)));
        }
        if let Some(t) = self.max_ticks {
            v.push(("maxTicks", j::i(t as i64)));
        }
        if let Some(d) = self.deadline {
            v.push(("deadline", j::n(d)));
        }
        j::o(v)
    }
}

/// An item entity near a place (`env.items(near, r)`): {id, name}.
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub id: Json,
    pub name: String,
}

/// One registry entry as the pit's end reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Temp {
    pub cell: C3,
    pub kind: String,
}

/// pit.js's `env` (module doc). The world reads are the env's own ([`PitWorld`]).
pub trait PitEnv: PitWorld + Send {
    /// `env.here()`: the feet cell
    fn here(&self) -> C3;
    /// `Date.now()` (the bot's wall clock)
    fn now(&self) -> f64;
    /// `env.bot && env.bot.username`
    fn me(&self) -> Option<String>;
    /// `dimOf(env.bot)` ('overworld' without a bot)
    fn dim(&self) -> String;
    /// `env.cancel && env.cancel.cancelled`
    fn cancelled(&self) -> bool;
    /// `env.wrongDim && env.wrongDim()`
    fn wrong_dim(&self) -> bool {
        false
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecOpt) -> Step<'a, Json>;
    fn has_run(&self) -> bool {
        true
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Json>;
    fn has_nav(&self) -> bool {
        true
    }
    /// `env.nav(t, o)` (a throw is the caller's `internal`)
    fn nav<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json>;
    fn has_travel(&self) -> bool {
        true
    }
    fn travel<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json>;
    fn has_lift(&self) -> bool {
        true
    }
    fn lift<'a>(&'a mut self, c: C3, o: Json) -> Step<'a, Json>;
    fn has_rejoin(&self) -> bool {
        true
    }
    fn rejoin<'a>(&'a mut self, c: C3) -> Step<'a, Json>;
    /// `env.bridgeToward`, `env.gapOn`, `env.launchCells` (defined together)
    fn has_bridge(&self) -> bool {
        true
    }
    fn bridge_toward<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json>;
    /// `env.gapOn(S)`: {edge {x, z}, atEdge}
    fn gap_on(&mut self, s: C3) -> Option<([i32; 2], bool)>;
    fn launch_cells(&mut self, s: C3) -> Vec<C3>;
    /// `env.profile()`: (voidBelow, minY); None without `env.profile`
    fn profile(&self) -> Option<(bool, i32)>;
    fn has_items(&self) -> bool {
        true
    }
    /// `env.items(near, r)`: item entities, nearest first
    fn items<'a>(&'a mut self, near: [f64; 3], r: f64) -> Step<'a, Vec<Drop>>;
    fn have(&self, item: &str) -> f64;
    /// `env.reserved ? env.reserved(item) : 0`
    fn reserved(&self, _item: &str) -> f64 {
        0.0
    }
    /// `env.tempItem ? env.tempItem(n) : null`
    fn temp_item(&mut self, n: u32) -> Option<String>;
    /// `require('../bot/tempblocks').only().length > 0` (the operator's temporary blocks are set)
    fn temp_only(&self) -> bool;
    fn has_recover(&self) -> bool {
        true
    }
    /// `env.recover(level, failure)`
    fn recover<'a>(&'a mut self, level: i32, failure: &'a Json) -> Step<'a, ()>;
    fn has_pause(&self) -> bool {
        true
    }
    /// `env.pause(ticks)`
    fn pause<'a>(&'a mut self, ticks: u32) -> Step<'a, ()>;
    /// `env.crowded && env.crowded()`
    fn crowded(&self) -> bool {
        false
    }
    fn has_step_aside(&self) -> bool {
        true
    }
    fn step_aside<'a>(&'a mut self) -> Step<'a, ()>;
    /// `env.within`: the job's box (pillar and harvest stay inside, the corridor too)
    fn within(&self) -> Option<PitBox>;
    /// `env.temp` (this bot's view of the registry): size, has("x,y,z"), set
    fn temp_size(&self) -> usize;
    fn temp_has(&self, c: C3) -> bool;
    fn temp_set(&mut self, c: C3);
    /// `env.temps` (the shared registry): present?
    fn has_temps(&self) -> bool {
        true
    }
    /// `env.temps.get(dim, q).kind` (also `bot.__temps`)
    fn temp_kind(&self, dim: &str, c: C3) -> Option<String>;
    /// `env.temps.list(...)` in the registry's order
    fn temps_list(&self) -> Vec<(String, Temp)>;
    fn temps_remove(&mut self, dim: &str, c: C3);
    /// `env.others()`: the other bots' positions
    fn others(&self) -> Vec<[f64; 3]>;
    /// pit.js `supportsBody(env, c)` (needs the bot's body: false without one)
    fn supports_body(&self, _c: C3) -> bool {
        false
    }
    /// pit.js `stepOffSupport(env, c)`
    fn step_off_support<'a>(&'a mut self, _c: C3) -> Step<'a, bool> {
        Box::pin(async { false })
    }
    /// moves.js `cleanTemp(env)` (what a rise left behind)
    fn clean_temp<'a>(&'a mut self) -> Step<'a, ()>;
    /// pit/policy.js `defaultModel()`
    fn pit_model(&self) -> Option<Arc<Model>>;
    /// process.env of the pit's switches (PIT_LAKE, PIT_LAKE_MODE, PIT_FLOOR, PIT_FLOOR_FIRST, PIT_TREES)
    fn flag(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

/// A JS object built field by field (`r.x = (r.x || 0) + 1`): insertion order kept, a reassigned key keeps its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obj(pub Vec<(String, Json)>);

impl Obj {
    pub fn new(kv: Vec<(&str, Json)>) -> Obj {
        Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    pub fn get(&self, k: &str) -> Option<&Json> {
        self.0.iter().find(|e| e.0 == k).map(|e| &e.1)
    }
    pub fn num(&self, k: &str) -> f64 {
        self.get(k).and_then(Json::num).unwrap_or(0.0)
    }
    pub fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
    pub fn set(&mut self, k: &str, v: Json) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_string(), v)),
        }
    }
    /// `o[k] = (o[k] || 0) + n`
    pub fn add(&mut self, k: &str, n: f64) {
        let v = self.num(k) + n;
        self.set(k, j::n(v));
    }
    pub fn delete(&mut self, k: &str) {
        self.0.retain(|e| e.0 != k);
    }
    /// The object as JSON (fields holding `undefined` left out, as JSON.stringify does).
    pub fn json(&self) -> Json {
        Json::Obj(self.0.iter().filter(|e| !is_undef(&e.1)).cloned().collect())
    }
    /// `{...this}` spread into `o` (o's keys first)
    pub fn spread_into(&self, o: Json) -> Json {
        j::merge(o, self.json())
    }
}

const UNDEF: &str = "\u{1}undefined";
/// A field assigned `undefined` (it keeps its place in the object, JSON leaves it out).
pub fn undef() -> Json {
    Json::Str(UNDEF.into())
}
pub fn is_undef(v: &Json) -> bool {
    matches!(v, Json::Str(s) if s == UNDEF)
}
/// `o.k` as an assignment would copy it: absent = undefined.
pub fn or_undef(v: &Json) -> Json {
    if v.absent() {
        undef()
    } else {
        v.clone()
    }
}
/// `{x, y, z}` or `[x, y, z]` as a cell.
pub fn c3(v: &Json) -> C3 {
    if let Json::Arr(a) = v {
        let n = |i: usize| a.get(i).and_then(Json::num).unwrap_or(0.0) as i32;
        return [n(0), n(1), n(2)];
    }
    let n = |k: &str| v.get(k).num().unwrap_or(0.0) as i32;
    [n("x"), n("y"), n("z")]
}

/// `{ok: false, reason, detail}`
pub fn failed(reason: &str, detail: Json) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s(reason)),
        ("detail", detail),
    ])
}
pub fn ok_of(r: &Json) -> bool {
    r.get("ok").bool() == Some(true)
}
pub fn reason_of(r: &Json) -> Option<&str> {
    r.get("reason").str()
}
/// died, disconnected, cancelled (pit.js FATAL_MINE)
pub fn fatal(r: &Json) -> bool {
    matches!(reason_of(r), Some("died" | "disconnected" | "cancelled"))
}
/// `{x, y, z}`
pub fn xyz(c: C3) -> Json {
    j::cell(c)
}
/// `{...(o.detail || {}), ...rest}`
pub fn detail_with(r: &Json, rest: Vec<(&str, Json)>) -> Json {
    let d = r.get("detail");
    let base = if matches!(d, Json::Obj(_)) {
        d.clone()
    } else {
        j::o(vec![])
    };
    j::merge(base, j::o(rest))
}
/// `String(x).slice(0, n)` of a JS string
pub fn cut(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    if u.len() <= n {
        return s.to_string();
    }
    String::from_utf16_lossy(&u[..n])
}
/// `String(v)` of a reason / why value as the JS template literal writes it (`${x}`)
pub fn tmpl(v: &Json) -> String {
    match v {
        Json::Null => "null".into(),
        Json::Str(s) => s.clone(),
        Json::Num(x) => crate::work::js::num_str(*x),
        Json::Bool(b) => b.to_string(),
        Json::Arr(_) | Json::Obj(_) => v.to_string(),
    }
}

/// The env as the world it reads.
pub fn wv(env: &dyn PitEnv) -> &dyn PitWorld {
    env
}

/// A kind as the JS writes it (`w.kindAt`'s string).
pub fn kind_name(k: crate::skills::world::K) -> String {
    use crate::skills::world::K;
    match k {
        K::Unknown => "unknown",
        K::Air => "air",
        K::Solid => "solid",
        K::Water => "water",
        K::Climb => "climb",
        K::Liquid => "liquid",
        K::Danger => "danger",
        K::Partial => "partial",
    }
    .to_string()
}
