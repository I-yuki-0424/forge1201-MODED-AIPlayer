//! src/work/bot/script.js: the work layer's scripts (plain JSON, a closed grammar: commands, if/then/else over conditions, take, take_tool,
//! put_away, station, gather, leave_pit, go_back, return, log). [`validate`] refuses a malformed script when it is stored; [`run_script`]
//! runs one on a bot through a [`ScriptEnv`] (the work bot's env implements it; tests use a fake). Nothing in a script can run code.

use super::janitor::Inv;
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::sites::{From, Site, Sites};

pub const MAX_STEPS: usize = 200;
pub const MAX_DEPTH: usize = 8;
/// script.js TIERS / CLASSES
pub const CLASSES: [&str; 5] = ["pickaxe", "axe", "shovel", "sword", "hoe"];
const STEP_KEYS: [&str; 20] = [
    "go_back",
    "cmd",
    "args",
    "at",
    "table",
    "furnace",
    "optional",
    "gather",
    "make_planks",
    "if",
    "then",
    "else",
    "take",
    "take_tool",
    "put_away",
    "station",
    "release_station",
    "leave_pit",
    "return",
    "log",
];
const COND_KEYS: [&str; 13] = [
    "has",
    "tool",
    "usable",
    "harvests",
    "can_craft",
    "site",
    "free_slots",
    "in_pit",
    "planks",
    "logs",
    "all",
    "any",
    "not",
];
/// script.js WORK_MOVES: the work moves a `cmd` step may name
pub const WORK_MOVES: [&str; 2] = ["pillar", "take_usable"];

/// `/^([a-z0-9_.-]{1,32}:)?[a-z0-9_/]{1,64}$/`
pub fn item_ok(s: &str) -> bool {
    let body = |t: &str| {
        (1..=64).contains(&t.len())
            && t.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'/')
    };
    if body(s) {
        return true;
    }
    match s.find(':') {
        Some(i) => {
            let ns = &s[..i];
            (1..=32).contains(&ns.len())
                && ns.bytes().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b == b'_'
                        || b == b'.'
                        || b == b'-'
                })
                && body(&s[i + 1..])
        }
        None => false,
    }
}
/// SITE_REF `/^[a-z0-9][a-z0-9_-]{1,23}$/`
fn site_ref(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=24).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}
/// `/^[a-z]{lo,hi}$/`
fn az(s: &str, lo: usize, hi: usize) -> bool {
    (lo..=hi).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
}
fn int_in(v: &Json, lo: i64, hi: i64) -> bool {
    v.int().is_some_and(|i| (lo..=hi).contains(&i)) && v.num().is_some_and(|n| n.fract() == 0.0)
}
fn is_obj(v: &Json) -> bool {
    matches!(v, Json::Obj(_))
}

/// A script that fails `validate` (script.js ScriptError's message).
pub type Bad = String;

fn validate_cond(c: &Json, depth: usize) -> Result<(), Bad> {
    if depth > MAX_DEPTH {
        return Err("conditions nested too deep".into());
    }
    if !is_obj(c) {
        return Err("a condition is an object".into());
    }
    let ks = c.obj();
    if ks.len() != 1 || !COND_KEYS.contains(&ks[0].0.as_str()) {
        return Err(format!(
            "a condition has exactly one of: {}",
            COND_KEYS.join(", ")
        ));
    }
    let (k, v) = (&ks[0].0, &ks[0].1);
    match k.as_str() {
        "has" => {
            let item = match v {
                Json::Str(s) => Some(s.as_str()),
                _ => v.get("item").str(),
            };
            if !item.is_some_and(item_ok) {
                return Err("has: an item name".into());
            }
            if is_obj(v) && !v.get("min").absent() && !int_in(v.get("min"), 0, 2304) {
                return Err("has.min is an integer 0..2304".into());
            }
        }
        "tool" => {
            if !v.str().is_some_and(|s| CLASSES.contains(&s)) {
                return Err(format!("tool: one of {}", CLASSES.join(", ")));
            }
        }
        "can_craft" => {
            if !v.str().is_some_and(item_ok) {
                return Err("can_craft: an item name".into());
            }
        }
        "site" => {
            if !v.str().is_some_and(|s| az(s, 2, 12)) {
                return Err("site: a tag".into());
            }
        }
        "free_slots" => {
            if !int_in(v, 0, 36) {
                return Err("free_slots: 0..36".into());
            }
        }
        "in_pit" => {
            if v.bool() != Some(true) {
                return Err("in_pit: true".into());
            }
        }
        "harvests" => {
            if !v.str().is_some_and(item_ok) {
                return Err("harvests: an item name".into());
            }
        }
        "usable" => {
            if !is_obj(v)
                || !v.get("class").str().is_some_and(|s| CLASSES.contains(&s))
                || !int_in(v.get("min"), 1, 9)
            {
                return Err("usable: {class, min: 1..9}".into());
            }
        }
        "planks" | "logs" => {
            if !int_in(v, 1, 64) {
                return Err(format!("{k}: 1..64"));
            }
        }
        "not" => validate_cond(v, depth + 1)?,
        _ => {
            let a = v.items();
            if !matches!(v, Json::Arr(_)) || a.is_empty() || a.len() > 8 {
                return Err(format!("{k}: a list of 1..8 conditions"));
            }
            for x in a {
                validate_cond(x, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// `String(x).slice(0, n)` of a key (UTF-16 units; the keys are what JSON gave)
fn head(s: &str, n: usize) -> String {
    crate::build::ledger::utf16_head(s, n)
}

fn validate_steps(list: &Json, depth: usize, n: &mut usize, commands: &[&str]) -> Result<(), Bad> {
    if depth > MAX_DEPTH {
        return Err("steps nested too deep".into());
    }
    if !matches!(list, Json::Arr(_)) {
        return Err("steps is a list".into());
    }
    for s in list.items() {
        *n += 1;
        if *n > MAX_STEPS {
            return Err(format!("more than {MAX_STEPS} steps"));
        }
        if !is_obj(s) {
            return Err("a step is an object".into());
        }
        for (k, _) in s.obj() {
            if !STEP_KEYS.contains(&k.as_str()) {
                return Err(format!("unknown key {} in a step", head(k, 20)));
            }
        }
        let has = |k: &str| !s.get(k).absent();
        let truthy = |k: &str| {
            let v = s.get(k);
            !(v.absent()
                || v.is_null()
                || v.bool() == Some(false)
                || v.num() == Some(0.0)
                || v.num().is_some_and(f64::is_nan)
                || v.str() == Some(""))
        };
        let empty = Json::Arr(Vec::new());
        let or_empty = |k: &str| {
            if has(k) {
                s.get(k).clone()
            } else {
                empty.clone()
            }
        };
        if has("if") {
            validate_cond(s.get("if"), 1)?;
            validate_steps(&or_empty("then"), depth + 1, n, commands)?;
            validate_steps(&or_empty("else"), depth + 1, n, commands)?;
        } else if has("cmd") {
            let c = s.get("cmd");
            let name = match c {
                Json::Str(x) => x.clone(),
                other => other.to_string(),
            };
            if !(commands.contains(&name.as_str()) || WORK_MOVES.contains(&name.as_str()))
                || !matches!(c, Json::Str(_))
            {
                return Err(format!("unknown command {}", head(&name, 20)));
            }
            if has("args") && !is_obj(s.get("args")) {
                return Err("args is an object".into());
            }
            if has("at") && !s.get("at").str().is_some_and(site_ref) {
                return Err("at: a tagged block (its name) or a purpose".into());
            }
        } else if has("take") {
            let t = s.get("take");
            let ok = t.get("item").str().is_some_and(item_ok)
                && site_ref(t.get("from").str().unwrap_or(""))
                && (t.get("count").absent() || int_in(t.get("count"), 1, 2304));
            if !ok {
                return Err("take: {item, count?, from: tag}".into());
            }
        } else if has("take_tool") {
            let t = s.get("take_tool");
            let ok = t.get("class").str().is_some_and(|c| CLASSES.contains(&c))
                && az(t.get("from").str().unwrap_or(""), 2, 12)
                && (t.get("until").absent() || int_in(t.get("until"), 1, 6));
            if !ok {
                return Err("take_tool: {class, from: tag, until?: 1..6}".into());
            }
        } else if has("gather") {
            let g = s.get("gather");
            let ok = g.get("target").str().is_some_and(item_ok)
                && (g.get("count").absent() || int_in(g.get("count"), 1, 64))
                && (g.get("radius").absent() || int_in(g.get("radius"), 4, 64));
            if !ok {
                return Err("gather: {target, count?: 1..64, radius?: 4..64}".into());
            }
        } else if has("make_planks") {
            if !int_in(s.get("make_planks"), 1, 16) {
                return Err("make_planks: 1..16 (planks to make from the logs in the pack)".into());
            }
        } else if has("station") {
            if !s
                .get("station")
                .str()
                .is_some_and(|x| x == "crafting_table" || x == "furnace")
            {
                return Err("station: crafting_table or furnace".into());
            }
        } else if has("return") {
            if !s
                .get("return")
                .str()
                .is_some_and(|x| x == "ok" || x == "fail")
            {
                return Err("return: ok or fail".into());
            }
        } else if !(truthy("put_away")
            || truthy("release_station")
            || truthy("leave_pit")
            || truthy("go_back")
            || matches!(s.get("log"), Json::Str(_)))
        {
            return Err("a step does something: cmd, if, take, take_tool, gather, make_planks, put_away, station, release_station, leave_pit, go_back, return or log".into());
        }
    }
    Ok(())
}

/// script.js `validate(script)`: Err(the ScriptError's message) unless the script is well formed; Ok({name, steps}) otherwise.
pub fn validate(script: &Json) -> Result<Json, Bad> {
    if !is_obj(script) {
        return Err("a script is an object".into());
    }
    let name_ok = script.get("name").str().is_some_and(|n| {
        let b = n.as_bytes();
        (1..=32).contains(&b.len())
            && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
            && b[1..]
                .iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
    });
    if !name_ok {
        return Err("script name: a-z 0-9 _ - (max 32)".into());
    }
    let mut n = 0;
    validate_steps(script.get("steps"), 1, &mut n, &crate::skills::COMMANDS)?;
    Ok(j::o(vec![
        ("name", script.get("name").clone()),
        ("steps", script.get("steps").clone()),
    ]))
}

// ------------------------------------------------------------------------------------------------------------------------ run

/// A command's or a step's result as scripts read it (`{ok, reason, detail}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Res {
    pub ok: bool,
    pub reason: Option<String>,
    pub detail: Json,
}

impl Res {
    pub fn ok() -> Res {
        Res {
            ok: true,
            reason: None,
            detail: Json::Null,
        }
    }
    pub fn fail(reason: &str, detail: Json) -> Res {
        Res {
            ok: false,
            reason: Some(reason.to_string()),
            detail,
        }
    }
    pub fn of(j: &Json) -> Res {
        Res {
            ok: j.get("ok").bool() == Some(true),
            reason: j.get("reason").str().map(str::to_string),
            detail: j.get("detail").clone(),
        }
    }
    /// `${r.reason}` (JS prints undefined)
    pub fn reason_text(&self) -> String {
        self.reason.clone().unwrap_or_else(|| "undefined".into())
    }
    fn ends(&self) -> bool {
        matches!(
            self.reason.as_deref(),
            Some("died" | "disconnected" | "cancelled")
        )
    }
}

/// What a script asks of the bot's environment (script.js `env`: exec, run, have, usableTool, usableCount, canCraft, inv, here, pos, w,
/// sites, policy, box, cancel, the approach to a container (reach.js), the upkeep (janitor.maintain), gather, leavePit, lift, back).
pub trait ScriptEnv: Send {
    fn exec<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Res>;
    /// a work move (pillar, take_usable); None: no work moves here
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Option<Step<'a, Res>>;
    fn have(&self, item: &str) -> f64;
    /// `env.usableCount(cls)` (None: the env has none: usableTool decides)
    fn usable_count(&self, cls: &str) -> Option<f64>;
    fn usable_tool(&self, cls: &str) -> bool;
    fn can_craft(&self, item: &str) -> bool;
    fn can_harvest(&self, item: &str) -> bool;
    fn inv(&self) -> Inv;
    fn here(&self) -> [i32; 3];
    fn pos(&self) -> Option<From>;
    fn sites(&self) -> Option<&Sites>;
    fn in_pit(&self) -> bool;
    fn name_at(&self, c: [i32; 3]) -> Option<String>;
    /// reach.js `approach(env, chest, {why})`: None when the bot may go on, else the failure
    fn approach<'a>(&'a mut self, chest: &'a Site, why: &'a str) -> Step<'a, Option<Res>>;
    /// `env.lastNav` (the failed walk of the last approach)
    fn last_nav(&self) -> Option<Json>;
    /// script.js `stockMiss` (shared by the service) has / add
    fn missed(&self, key: &str) -> bool;
    fn mark_miss(&mut self, key: &str);
    /// `put_away`: janitor.maintain with the env's policy (Res ok when the env has no policy)
    fn put_away<'a>(&'a mut self) -> Step<'a, Res>;
    fn gather<'a>(&'a mut self, target: &'a str, count: i64, radius: i64) -> Option<Step<'a, Res>>;
    fn leave_pit<'a>(&'a mut self) -> Option<Step<'a, Res>>;
    fn lift_out<'a>(&'a mut self) -> Option<Step<'a, Res>>;
    fn back<'a>(&'a mut self, to: [i32; 3]) -> Option<Step<'a, Res>>;
    /// placeStation's spots (janitor shulkerSpot, freeSpots, attachSpots) around the feet
    fn station_spots(&self) -> Vec<[i32; 3]>;
    /// `env.stations[kind]` (remembered stations of the bot)
    fn station(&self, kind: &str) -> Option<[i32; 3]>;
    fn set_station(&mut self, kind: &str, at: Option<[i32; 3]>);
    fn cancelled(&self) -> bool;
}

fn holds(c: &Json, env: &dyn ScriptEnv) -> bool {
    let Some((k, v)) = c.obj().first() else {
        return false;
    };
    let sum = |re: fn(&str) -> bool| -> f64 {
        env.inv()
            .items
            .iter()
            .filter(|i| re(&i.0))
            .map(|i| i.1)
            .sum()
    };
    match k.as_str() {
        "has" => {
            let item = v
                .str()
                .map_or_else(|| v.get("item").str().unwrap_or(""), |s| s);
            let min = if is_obj(v) && !v.get("min").absent() {
                v.get("min").num().unwrap_or(0.0)
            } else {
                1.0
            };
            env.have(item) >= min
        }
        "tool" => env.usable_tool(v.str().unwrap_or("")),
        "can_craft" => env.can_craft(v.str().unwrap_or("")),
        "site" => env
            .sites()
            .is_some_and(|s| s.find(v.str().unwrap_or(""), env.pos().as_ref()).is_some()),
        "free_slots" => env.inv().slots_free >= v.num().unwrap_or(0.0),
        "usable" => {
            let cls = v.get("class").str().unwrap_or("");
            env.usable_count(cls)
                .unwrap_or(if env.usable_tool(cls) { 1.0 } else { 0.0 })
                >= v.get("min").num().unwrap_or(1.0)
        }
        "harvests" => env.can_harvest(v.str().unwrap_or("")),
        "in_pit" => env.in_pit(),
        "planks" => sum(|n| n.ends_with("_planks")) >= v.num().unwrap_or(0.0),
        "logs" => {
            sum(|n| n.ends_with("_log") || n.ends_with("_stem") || n.ends_with("_hyphae"))
                >= v.num().unwrap_or(0.0)
        }
        "not" => !holds(v, env),
        "all" => v.items().iter().all(|x| holds(x, env)),
        _ => v.items().iter().any(|x| holds(x, env)),
    }
}

/// How a script ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub ended: &'static str,
    pub steps: usize,
    pub reason: Option<String>,
    pub detail: Option<Json>,
    pub log: Vec<String>,
}

impl Outcome {
    pub fn to_json(&self) -> Json {
        let mut kv = vec![
            ("ok", j::b(self.ok)),
            ("ended", j::s(self.ended)),
            ("steps", j::i(self.steps as i64)),
            ("log", j::a(self.log.iter().map(|s| j::s(s)).collect())),
        ];
        if let Some(r) = &self.reason {
            kv.push(("reason", j::s(r)));
        }
        if let Some(d) = &self.detail {
            kv.push(("detail", d.clone()));
        }
        j::o(kv)
    }
}

struct St {
    steps: usize,
    log: Vec<String>,
    table: Option<[i32; 3]>,
    furnace: Option<[i32; 3]>,
    miss: Vec<String>,
    origin: Option<[i32; 3]>,
    max_steps: usize,
}

impl St {
    fn note(&mut self, m: &str) {
        if self.log.len() < 60 {
            self.log.push(head(m, 160));
        }
    }
}

/// How a block of steps ended.
enum End {
    Word(&'static str),
    Fail(Res),
}

fn xyz(a: Json, c: [i32; 3]) -> Json {
    j::merge(
        a,
        j::o(vec![
            ("x", j::i(c[0].into())),
            ("y", j::i(c[1].into())),
            ("z", j::i(c[2].into())),
        ]),
    )
}

fn json_str(v: &Json) -> String {
    v.to_string()
}

/// Where a step's command runs: `table` / `furnace` (the placed stations' x y z), `at` (a site by name or purpose), or a given site.
#[derive(Clone, Copy, Default)]
struct Where<'a> {
    table: bool,
    furnace: bool,
    at: Option<&'a str>,
    at_site: Option<&'a Site>,
}

async fn command(env: &mut dyn ScriptEnv, st: &St, name: &str, args: &Json, w: Where<'_>) -> Res {
    let Where {
        table,
        furnace,
        at,
        at_site,
    } = w;
    let mut a = if is_obj(args) {
        args.clone()
    } else {
        j::o(vec![])
    };
    if let Some(s) = at_site {
        a = xyz(a, [s.x, s.y, s.z]);
    } else if let Some(tag) = at {
        let s = env.sites().and_then(|x| x.pick(tag, env.pos().as_ref()));
        let Some(s) = s else {
            return Res::fail(
                "invalid_target",
                j::o(vec![(
                    "why",
                    j::s(&format!("no site tagged {tag} within {}", reach_text(env))),
                )]),
            );
        };
        a = xyz(a, [s.x, s.y, s.z]);
    }
    if table {
        let Some(t) = st.table else {
            return Res::fail(
                "no_station",
                j::o(vec![(
                    "why",
                    j::s("no crafting table placed (use station first)"),
                )]),
            );
        };
        a = xyz(a, t);
    }
    if furnace {
        let Some(t) = st.furnace else {
            return Res::fail(
                "no_station",
                j::o(vec![("why", j::s("no furnace placed (use station first)"))]),
            );
        };
        a = xyz(a, t);
    }
    if name == "withdraw" || name == "take_usable" {
        if let Some(s) = env.sites() {
            let c = (|| {
                Some((
                    a.get("x").int()? as i32,
                    a.get("y").int()? as i32,
                    a.get("z").int()? as i32,
                ))
            })();
            if !s.withdrawable_at(None, c) {
                return Res::fail(
                    "invalid_target",
                    j::o(vec![(
                        "why",
                        j::s("a site tagged any is insert-only: nothing is taken out of it"),
                    )]),
                );
            }
        }
    }
    if WORK_MOVES.contains(&name) {
        return match env.run(name, a) {
            Some(s) => s.await,
            None => Res::fail(
                "invalid_args",
                j::o(vec![("why", j::s("no work moves here"))]),
            ),
        };
    }
    if let Err(f) = crate::skills::validate_args(name, &a) {
        return Res::fail(f.reason.as_str(), f.detail);
    }
    env.exec(name, a).await
}

fn reach_text(env: &dyn ScriptEnv) -> String {
    let r = env.sites().map_or(160.0, |s| {
        if s.reach == 0.0 || s.reach.is_nan() {
            160.0
        } else {
            s.reach
        }
    });
    format!(
        "{} chunks",
        crate::work::js::num_str(crate::skills::runner::js_round(r / 16.0))
    )
}

fn sources(env: &dyn ScriptEnv, prefer: &str) -> Vec<Site> {
    env.sites()
        .map_or(Vec::new(), |s| s.sources(env.pos().as_ref(), Some(prefer)))
}

fn why_of(name: &str, a: &Res) -> String {
    let w = a.detail.get("why");
    let tail = match w {
        Json::Null => String::new(),
        _ if w.absent() => String::new(),
        Json::Str(s) if s.is_empty() => String::new(),
        Json::Str(s) => format!(" ({})", head(s, 90)),
        other => format!(" ({})", head(&other.to_string(), 90)),
    };
    format!("{name}: {}{tail}", a.reason_text())
}

/// script.js `runScript(script, env, {cancel, maxSteps})`.
pub async fn run_script(
    script: &Json,
    env: &mut dyn ScriptEnv,
    max_steps: Option<usize>,
) -> Outcome {
    let mut st = St {
        steps: 0,
        log: Vec::new(),
        table: None,
        furnace: None,
        miss: Vec::new(),
        origin: None,
        max_steps: max_steps.unwrap_or(MAX_STEPS * 4),
    };
    let r = block(script.get("steps").items().to_vec(), env, &mut st).await;
    let result =
        |st: St, ended: &'static str, reason: Option<String>, detail: Option<Json>| Outcome {
            ok: ended == "ok" || ended == "end",
            ended,
            steps: st.steps,
            reason,
            detail,
            log: st.log,
        };
    match r {
        Some(End::Fail(f)) => {
            let reason = f.reason.clone();
            result(st, "fail", reason, Some(f.detail))
        }
        Some(End::Word("ok")) => result(st, "ok", None, None),
        Some(End::Word("fail")) => result(st, "fail", None, None),
        Some(End::Word(w @ ("cancelled" | "died" | "disconnected"))) => {
            result(st, "cancelled", Some(w.to_string()), None)
        }
        Some(End::Word("error")) => result(st, "error", Some("too_many_steps".into()), None),
        _ => result(st, "end", None, None),
    }
}

fn block<'a>(list: Vec<Json>, env: &'a mut dyn ScriptEnv, st: &'a mut St) -> Step<'a, Option<End>> {
    Box::pin(async move {
        for s in list {
            if env.cancelled() {
                return Some(End::Word("cancelled"));
            }
            st.steps += 1;
            if st.steps > st.max_steps {
                return Some(End::Word("error"));
            }
            let has = |k: &str| !s.get(k).absent();
            let truthy = |k: &str| {
                let v = s.get(k);
                !(v.absent()
                    || v.is_null()
                    || v.bool() == Some(false)
                    || v.num() == Some(0.0)
                    || v.str() == Some(""))
            };
            if has("if") {
                let branch = if holds(s.get("if"), env) {
                    "then"
                } else {
                    "else"
                };
                if let Some(r) = block(s.get(branch).items().to_vec(), env, st).await {
                    return Some(r);
                }
                continue;
            }
            if has("return") {
                return Some(End::Word(if s.get("return").str() == Some("ok") {
                    "ok"
                } else {
                    "fail"
                }));
            }
            if let Json::Str(m) = s.get("log") {
                st.note(m);
                continue;
            }
            let mut res = Res::ok();
            if has("cmd") {
                let name = s.get("cmd").str().unwrap_or("").to_string();
                let w = Where {
                    table: truthy("table"),
                    furnace: truthy("furnace"),
                    at: s.get("at").str(),
                    at_site: None,
                };
                res = command(env, st, &name, s.get("args"), w).await;
                let m = format!(
                    "{name} {}",
                    if res.ok {
                        "ok".into()
                    } else {
                        res.reason_text()
                    }
                );
                st.note(&m);
            } else if has("take") {
                let t = s.get("take");
                let item = t.get("item").str().unwrap_or("").to_string();
                let from = t.get("from").str().unwrap_or("").to_string();
                let want = t.get("count").int().filter(|n| *n != 0).unwrap_or(1);
                let srcs: Vec<Site> = sources(env, &from).into_iter().take(6).collect();
                let mut why: Vec<String> = Vec::new();
                res = if srcs.is_empty() {
                    Res::fail(
                        "invalid_target",
                        j::o(vec![(
                            "why",
                            j::s(&format!(
                                "no container within {} (tagged {from})",
                                reach_text(env)
                            )),
                        )]),
                    )
                } else {
                    Res::fail(
                        "missing_item",
                        j::o(vec![
                            ("why", j::s(&format!("no container has {item}"))),
                            ("tried", j::a(vec![])),
                        ]),
                    )
                };
                for chest in &srcs {
                    let k = format!("{item}@{},{},{}", chest.x, chest.y, chest.z);
                    if st.miss.contains(&k) || env.missed(&k) {
                        continue;
                    }
                    let w = format!("to take {item}");
                    if let Some(a) = env.approach(chest, &w).await {
                        why.push(why_of(&chest.name, &a));
                        if a.ends() {
                            res = a;
                            break;
                        }
                        continue;
                    }
                    let args = j::o(vec![
                        ("item", j::s(&item)),
                        ("count", j::i(want)),
                        ("partial", j::b(true)),
                    ]);
                    let r = command(
                        env,
                        st,
                        "withdraw",
                        &args,
                        Where {
                            at_site: Some(chest),
                            ..Where::default()
                        },
                    )
                    .await;
                    if r.ok {
                        res = r;
                        st.note(&format!("took {item} from {}", chest.name));
                        break;
                    }
                    if r.reason.as_deref() == Some("missing_item") {
                        st.miss.push(k.clone());
                        env.mark_miss(&k);
                    }
                    let d = if r.detail.is_null() || r.detail.absent() {
                        String::new()
                    } else {
                        format!(" {}", head(&json_str(&r.detail), 160))
                    };
                    why.push(format!("{}: {}{d}", chest.name, r.reason_text()));
                    if r.ends() {
                        res = r;
                        break;
                    }
                }
                if !res.ok
                    && res.reason.as_deref() == Some("missing_item")
                    && res.detail.get("tried").items().is_empty()
                    && !why.is_empty()
                {
                    // `tried: why` is the same array in JS: it holds the reasons pushed after the result was made
                    res.detail = j::merge(
                        res.detail.clone(),
                        j::o(vec![("tried", j::a(why.iter().map(|w| j::s(w)).collect()))]),
                    );
                }
                let tail = if !res.ok && !why.is_empty() {
                    let nav = env.last_nav().map_or(String::new(), |n| {
                        format!(" | nav: {}", head(&json_str(&n), 300))
                    });
                    format!(" [{}{nav}]", head(&why.join("; "), 520))
                } else {
                    String::new()
                };
                st.note(&format!(
                    "take {item} ({from}): {}{tail}",
                    if res.ok {
                        "ok".into()
                    } else {
                        res.reason_text()
                    }
                ));
            } else if has("take_tool") {
                let t = s.get("take_tool");
                let cls = t.get("class").str().unwrap_or("").to_string();
                let from = t.get("from").str().unwrap_or("").to_string();
                let until = t.get("until").int().unwrap_or(1) as f64;
                let usable = |env: &dyn ScriptEnv| {
                    env.usable_count(&cls)
                        .unwrap_or(if env.usable_tool(&cls) { 1.0 } else { 0.0 })
                };
                let chests: Vec<Site> = sources(env, &from).into_iter().take(4).collect();
                res = if usable(env) >= until {
                    Res::ok()
                } else {
                    Res::fail("", Json::Null)
                };
                if !res.ok && chests.is_empty() {
                    let w = format!("no container within {} (tagged {from})", reach_text(env));
                    res = Res::fail("invalid_target", j::o(vec![("why", j::s(&w))]));
                    st.note(&w);
                } else if !res.ok {
                    res.reason = None;
                    let mut why: Vec<String> = Vec::new();
                    for chest in &chests {
                        if usable(env) >= until {
                            break;
                        }
                        let k = format!("{cls}@{},{},{}", chest.x, chest.y, chest.z);
                        if st.miss.contains(&k) || env.missed(&k) {
                            continue;
                        }
                        let w = format!("to take a {cls}");
                        if let Some(a) = env.approach(chest, &w).await {
                            why.push(why_of(&chest.name, &a));
                            if a.ends() {
                                res = a;
                                break;
                            }
                            continue;
                        }
                        let mut n = 0;
                        while n < 6 && usable(env) < until {
                            let args = j::o(vec![("class", j::s(&cls))]);
                            let w = Where {
                                at_site: Some(chest),
                                ..Where::default()
                            };
                            let r = command(env, st, "take_usable", &args, w).await;
                            n += 1;
                            if r.ok {
                                let extra = match r.detail.get("item").str() {
                                    Some(it) if !it.is_empty() => format!(
                                        " ({it}, {} uses left)",
                                        left_text(r.detail.get("left"))
                                    ),
                                    _ => String::new(),
                                };
                                st.note(&format!("took a {cls}{extra} from {}", chest.name));
                                continue;
                            }
                            if r.ends() {
                                res = r;
                                break;
                            }
                            if r.reason.as_deref() == Some("missing_item") {
                                st.miss.push(k.clone());
                                env.mark_miss(&k);
                            }
                            let worn = r
                                .detail
                                .get("worn")
                                .num()
                                .filter(|w| *w != 0.0 && !w.is_nan());
                            why.push(format!(
                                "{}: {}",
                                chest.name,
                                if r.reason.as_deref() == Some("missing_item") {
                                    format!(
                                        "no usable {cls}{}",
                                        worn.map_or(String::new(), |w| format!(
                                            " ({} worn out)",
                                            crate::work::js::num_str(w)
                                        ))
                                    )
                                } else {
                                    r.reason_text()
                                }
                            ));
                            break;
                        }
                        if res.ends() {
                            break;
                        }
                    }
                    if usable(env) != 0.0 {
                        res = Res::ok();
                    } else if res.reason.is_none() {
                        let w = format!(
                            "no usable {cls} from the containers: {}",
                            if why.is_empty() {
                                "none reachable".to_string()
                            } else {
                                why.join("; ")
                            }
                        );
                        res = Res::fail("missing_item", j::o(vec![("why", j::s(&w))]));
                        st.note(&w);
                    }
                }
            } else if has("gather") {
                let g = s.get("gather");
                let target = g.get("target").str().unwrap_or("").to_string();
                let (count, radius) = (
                    g.get("count").int().unwrap_or(4),
                    g.get("radius").int().unwrap_or(24),
                );
                res = match env.gather(&target, count, radius) {
                    Some(f) => f.await,
                    None => Res::fail(
                        "invalid_args",
                        j::o(vec![("why", j::s("no gathering here"))]),
                    ),
                };
                st.note(&format!(
                    "gather {target}: {}",
                    if res.ok {
                        "ok".into()
                    } else {
                        res.reason_text()
                    }
                ));
            } else if has("make_planks") {
                let log = env
                    .inv()
                    .items
                    .iter()
                    .find(|i| {
                        (i.0.ends_with("_log")
                            || i.0.ends_with("_stem")
                            || i.0.ends_with("_hyphae"))
                            && i.1 > 0.0
                    })
                    .map(|i| i.0.clone());
                res = match &log {
                    Some(l) => {
                        let planks =
                            format!("{}_planks", l.rsplit_once('_').map_or(l.as_str(), |x| x.0));
                        let mp = s.get("make_planks").num().unwrap_or(4.0);
                        let n = f64::max(4.0, f64::min(mp, 4.0 * env.have(l)));
                        env.exec(
                            "craft",
                            j::o(vec![("item", j::s(&planks)), ("count", j::n(n))]),
                        )
                        .await
                    }
                    None => Res::fail(
                        "missing_item",
                        j::o(vec![("why", j::s("no log to make planks from"))]),
                    ),
                };
                st.note(&format!(
                    "planks from {}: {}",
                    log.as_deref().unwrap_or("nothing"),
                    if res.ok {
                        "ok".into()
                    } else {
                        res.reason_text()
                    }
                ));
            } else if truthy("put_away") {
                res = env.put_away().await;
            } else if has("station") {
                let kind = s
                    .get("station")
                    .str()
                    .unwrap_or("crafting_table")
                    .to_string();
                res = place_station(env, st, &kind).await;
                st.note(&format!(
                    "{} {}",
                    kind.replacen('_', " ", 1),
                    if res.ok {
                        "placed".into()
                    } else {
                        res.reason_text()
                    }
                ));
            } else if truthy("release_station") {
                for (k, kind) in [("table", "crafting_table"), ("furnace", "furnace")] {
                    let at = if k == "table" { st.table } else { st.furnace };
                    let Some(c) = at else { continue };
                    let r = env.exec("mine", j::cell(c)).await;
                    if r.ok {
                        env.set_station(kind, None);
                        if k == "table" {
                            st.table = None;
                        } else {
                            st.furnace = None;
                        }
                        st.note(&format!("{} taken back", kind.replacen('_', " ", 1)));
                    } else {
                        st.note(&format!(
                            "{} stays: {}",
                            kind.replacen('_', " ", 1),
                            r.reason_text()
                        ));
                        if k == "table" {
                            res = r;
                        }
                    }
                }
            } else if truthy("leave_pit") {
                if st.origin.is_none() {
                    st.origin = Some(env.here());
                }
                res = match env.leave_pit() {
                    Some(f) => f.await,
                    None => Res::fail(
                        "invalid_target",
                        j::o(vec![("why", j::s("not in a pit job"))]),
                    ),
                };
                if !res.ok && res.reason.as_deref() == Some("unreachable") {
                    if let Some(l) = env.lift_out() {
                        let l = l.await;
                        if l.ok {
                            res = Res {
                                ok: true,
                                reason: None,
                                detail: j::o(vec![("how", j::s("lifted out of a pocket"))]),
                            };
                        }
                    }
                }
                let how = res.detail.get("how").str().map(str::to_string);
                let levels = res.detail.get("levels").num().filter(|v| *v != 0.0);
                let why = if !res.ok {
                    res.detail
                        .get("why")
                        .str()
                        .filter(|w| !w.is_empty())
                        .map_or(String::new(), |w| format!(" [{}]", head(w, 70)))
                } else {
                    String::new()
                };
                st.note(&format!(
                    "leave pit: {}{}{why} now y {}",
                    if res.ok {
                        how.unwrap_or_else(|| "undefined".into())
                    } else {
                        res.reason_text()
                    },
                    levels.map_or(String::new(), |l| format!(
                        " ({} levels)",
                        crate::work::js::num_str(l)
                    )),
                    env.here()[1]
                ));
            } else if truthy("go_back") {
                res = match (st.origin, st.origin.and_then(|o| env.back(o))) {
                    (Some(_), Some(f)) => f.await,
                    _ => Res::ok(),
                };
                st.note(&format!(
                    "back to {}: {}",
                    st.origin.map_or("nowhere".to_string(), |o| format!(
                        "{} {} {}",
                        o[0], o[1], o[2]
                    )),
                    if res.ok {
                        "ok".into()
                    } else {
                        res.reason_text()
                    }
                ));
            }
            let optional = !(s.get("optional").absent()
                || s.get("optional").is_null()
                || s.get("optional").bool() == Some(false));
            if !res.ok && !optional {
                return Some(match res.reason.as_deref() {
                    Some("died") => End::Word("died"),
                    Some("disconnected") => End::Word("disconnected"),
                    Some("cancelled") => End::Word("cancelled"),
                    _ => End::Fail(res),
                });
            }
        }
        None
    })
}

fn left_text(v: &Json) -> String {
    match v {
        Json::Num(n) => crate::work::js::num_str(*n),
        Json::Null => "null".into(),
        _ if v.absent() => "undefined".into(),
        other => other.to_string(),
    }
}

/// script.js `recallStation(env, kind)`: the remembered station when it is still there and within a short walk (one that is gone is forgotten).
fn recall_station(env: &mut dyn ScriptEnv, kind: &str) -> Option<[i32; 3]> {
    let m = env.station(kind)?;
    if env.name_at(m).as_deref() != Some(kind) {
        env.set_station(kind, None);
        return None;
    }
    let h = env.here();
    ((h[0] - m[0]).abs() <= 12 && (h[2] - m[2]).abs() <= 12 && (h[1] - m[1]).abs() <= 4)
        .then_some(m)
}

/// script.js `placeStation(env, st, kind)`: a crafting table or furnace beside the bot (made first when there is none).
fn place_station<'a>(env: &'a mut dyn ScriptEnv, st: &'a mut St, kind: &'a str) -> Step<'a, Res> {
    Box::pin(async move {
        let placed = if kind == "furnace" {
            st.furnace
        } else {
            st.table
        };
        let known = if placed.is_none() {
            recall_station(env, kind)
        } else {
            None
        };
        if let Some(k) = known {
            if kind == "furnace" {
                st.furnace = Some(k);
            } else {
                st.table = Some(k);
            }
            return Res {
                ok: true,
                reason: None,
                detail: j::o(vec![("reused", j::b(true)), ("remembered", j::b(true))]),
            };
        }
        if let Some(p) = placed {
            let h = env.here();
            if (h[0] - p[0]).abs() <= 3 && (h[1] - p[1]).abs() <= 3 && (h[2] - p[2]).abs() <= 3 {
                return Res {
                    ok: true,
                    reason: None,
                    detail: j::o(vec![("reused", j::b(true))]),
                };
            }
        }
        if env.have(kind) < 1.0 {
            if !env.can_craft(kind) {
                return Res::fail(
                    "missing_materials",
                    j::o(vec![(
                        "why",
                        j::s(if kind == "furnace" {
                            "no furnace and no 8 cobblestone to make one"
                        } else {
                            "no crafting table and no planks to make one"
                        }),
                    )]),
                );
            }
            let mut at = j::o(vec![]);
            if kind == "furnace" {
                if st.table.is_none() {
                    let t = place_station(env, st, "crafting_table").await;
                    if !t.ok {
                        return t;
                    }
                }
                if let Some(t) = st.table {
                    at = j::cell(t);
                }
            }
            let c = env
                .exec(
                    "craft",
                    j::merge(j::o(vec![("item", j::s(kind)), ("count", j::i(1))]), at),
                )
                .await;
            if !c.ok {
                return c;
            }
        }
        let spots = env.station_spots();
        if spots.is_empty() {
            return Res::fail(
                "invalid_target",
                j::o(vec![(
                    "why",
                    j::s(&format!(
                        "no free cell near the bot for a {}",
                        kind.replacen('_', " ", 1)
                    )),
                )]),
            );
        }
        let mut p = Res::fail("invalid_target", Json::Null);
        let mut spot = None;
        for c in spots.into_iter().take(6) {
            spot = Some(c);
            p = env
                .exec(
                    "place",
                    j::merge(j::cell(c), j::o(vec![("item", j::s(kind))])),
                )
                .await;
            if p.ok || p.ends() {
                break;
            }
        }
        if p.ok {
            if let Some(c) = spot {
                if kind == "furnace" {
                    st.furnace = Some(c);
                } else {
                    st.table = Some(c);
                }
                env.set_station(kind, Some(c));
            }
        }
        p
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_like_the_js() {
        let ok = Json::parse(r#"{"name":"ci-supply","steps":[{"take_tool":{"class":"pickaxe","from":"tools"}},{"take":{"item":"torch","count":16,"from":"free"}},{"return":"ok"}]}"#).unwrap_or(Json::Null);
        assert!(validate(&ok).is_ok());
        let bad = Json::parse(r#"{"name":"x","steps":[{"cmd":"fly"}]}"#).unwrap_or(Json::Null);
        assert_eq!(validate(&bad), Err("unknown command fly".into()));
        let bad2 =
            Json::parse(r#"{"name":"x","steps":[{"if":{"tool":"spoon"}}]}"#).unwrap_or(Json::Null);
        assert_eq!(
            validate(&bad2),
            Err("tool: one of pickaxe, axe, shovel, sword, hoe".into())
        );
        let bad3 = Json::parse(r#"{"name":"x","steps":[{}]}"#).unwrap_or(Json::Null);
        assert!(validate(&bad3).is_err_and(|e| e.starts_with("a step does something")));
        let bad4 = Json::parse(r#"{"name":"X","steps":[]}"#).unwrap_or(Json::Null);
        assert_eq!(
            validate(&bad4),
            Err("script name: a-z 0-9 _ - (max 32)".into())
        );
    }
}
