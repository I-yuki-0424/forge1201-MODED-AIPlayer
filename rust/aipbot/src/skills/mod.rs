//! Port of src/skills (docs/implemented/BOT-RUST-v1.md stage 3; docs/proposed/bot-rust/skills.md): the action layer. Every command is a
//! sequence of per-tick input frames for the body (`act::inputs::Frame`) plus waits, run on the bot's clock, ending with `ok` or a reason
//! from the closed taxonomy ([`Reason`]); success is what the server sends back. The JS is the oracle (the corpus' L4, generated L3).
//!
//! ```ignore
//! let rules = Arc::new(Rules::work(site));                      // what only the caller knows (options.rs)
//! let mut task = skills::start(&bot, rules, "mine", &args, ExecOpts { atomic: true, ..ExecOpts::default() });
//! task.resume(&mut bot);                                         // runs the command's first synchronous part
//! // each physics tick: bot.step(at); task.physics_tick(&bot); bot.update(at); task.run_turns(&mut bot, 64);
//! if let Some(outcome) = task.take() { /* outcome.ok, reason, detail, ticks, ms, phases, trace */ }
//! ```
//! Inside other async code (the router, the jobs): `skills::execute(io, rules, name, &args, opts).await`.

pub mod commands;
pub mod exec;
pub mod geometry;
pub mod l4;
pub mod motion;
pub mod options;
pub mod planner;
pub mod preconditions;
pub mod runner;
pub mod world;

pub use exec::{Io, Task, Wait};
pub use options::{Rules, Site};
pub use runner::{Cancel, Ctx, Fail, Outcome, Reason};

use crate::bot::Bot;
use crate::proto::json::Json;
use runner::j;
use std::sync::Arc;

/// The number of the bot's skills body (`bot.__skillBody`: one body for all commands of a bot).
pub const SKILL_BODY: i64 = 1;

/// `execute`'s options (index.js / runner.js `{maxTicks, cancel, atomic}`; `body`: the skills body's number).
#[derive(Clone)]
pub struct ExecOpts {
    pub atomic: bool,
    pub max_ticks: Option<u64>,
    pub cancel: Cancel,
    pub body: i64,
    /// replays only: the runner tick at which the caller's cancel (or a reflex's preempt) is seen (a recorded `cancelled`)
    pub cancel_at: Option<u64>,
}

impl Default for ExecOpts {
    fn default() -> Self {
        ExecOpts {
            atomic: false,
            max_ticks: None,
            cancel: Cancel::default(),
            body: SKILL_BODY,
            cancel_at: None,
        }
    }
}

/// index.js COMMANDS: the names.
pub const COMMANDS: [&str; 17] = [
    "move_to",
    "look_at",
    "mine",
    "tunnel",
    "place",
    "pour",
    "activate",
    "pickup",
    "attack",
    "equip",
    "eat",
    "toss",
    "craft",
    "smelt",
    "deposit",
    "withdraw",
    "set_contents",
];

/// A command's argument schema: the fields (name, type, optional), the `oneOf` groups, the `allOrNone` group.
type Schema = (
    Vec<(&'static str, &'static str, bool)>,
    Vec<Vec<&'static str>>,
    Vec<&'static str>,
);

fn schema(name: &str) -> Option<Schema> {
    let xyz = vec![
        ("x", "int", false),
        ("y", "int", false),
        ("z", "int", false),
    ];
    let xyz_opt = vec![("x", "int", true), ("y", "int", true), ("z", "int", true)];
    let cat = |a: &Vec<(&'static str, &'static str, bool)>,
               b: Vec<(&'static str, &'static str, bool)>| {
        let mut v = a.clone();
        v.extend(b);
        v
    };
    let none: Vec<Vec<&'static str>> = Vec::new();
    Some(match name {
        "move_to" => (xyz, none, vec![]),
        "look_at" => (
            cat(&xyz_opt, vec![("entity", "entity", true)]),
            vec![vec!["x", "y", "z"], vec!["entity"]],
            vec![],
        ),
        "mine" => (
            cat(
                &xyz,
                vec![("collect", "bool", true), ("blind", "bool", true)],
            ),
            none,
            vec![],
        ),
        "tunnel" => (
            vec![("dir", "dir", false), ("dy", "dy", false)],
            none,
            vec![],
        ),
        "place" => (
            cat(
                &xyz,
                vec![
                    ("item", "item", false),
                    ("fluid", "bool", true),
                    ("temp", "name", true),
                    ("recipe", "recipe", true),
                    ("block", "item", true),
                    ("blind", "bool", true),
                ],
            ),
            none,
            vec![],
        ),
        "pour" => (
            cat(
                &xyz,
                vec![("item", "item", false), ("waterlog", "bool", true)],
            ),
            none,
            vec![],
        ),
        "activate" => (
            cat(
                &xyz,
                vec![
                    ("item", "item", true),
                    ("sneak", "bool", true),
                    ("blind", "bool", true),
                ],
            ),
            none,
            vec![],
        ),
        "pickup" => (
            vec![("entity", "entity", true), ("item", "name", true)],
            vec![vec!["entity"], vec!["item"]],
            vec![],
        ),
        "attack" => (vec![("entity", "entity", false)], none, vec![]),
        "equip" => (
            vec![("item", "item", false), ("dest", "dest", true)],
            none,
            vec![],
        ),
        "eat" => (vec![("item", "name", true)], none, vec![]),
        "toss" => (
            vec![("item", "name", false), ("count", "count", false)],
            none,
            vec![],
        ),
        "craft" => (
            cat(
                &vec![("item", "name", false), ("count", "count", true)],
                xyz_opt,
            ),
            none,
            vec!["x", "y", "z"],
        ),
        "smelt" => (
            cat(
                &vec![("item", "name", false), ("count", "count", true)],
                xyz_opt,
            ),
            none,
            vec!["x", "y", "z"],
        ),
        "deposit" => (
            cat(
                &vec![("item", "item", false), ("count", "count", false)],
                xyz,
            ),
            none,
            vec![],
        ),
        "withdraw" => (
            cat(
                &vec![
                    ("item", "item", false),
                    ("count", "count", false),
                    ("partial", "bool", true),
                ],
                xyz,
            ),
            none,
            vec![],
        ),
        "set_contents" => (
            cat(
                &xyz,
                vec![
                    ("contents", "contents", true),
                    ("signal", "strength", true),
                    ("item", "item", true),
                    ("exact", "bool", true),
                ],
            ),
            vec![vec!["contents"], vec!["signal", "item"]],
            vec![],
        ),
        _ => return None,
    })
}

fn int_of(v: &Json) -> Option<i64> {
    match v {
        Json::Num(n) if n.fract() == 0.0 && n.is_finite() => Some(*n as i64),
        _ => None,
    }
}

fn re_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn re_item(s: &str) -> bool {
    let body = |t: &str| {
        (1..=64).contains(&t.len())
            && t.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'/')
    };
    if body(s) {
        return true;
    }
    // ([a-z0-9_.-]{1,32}:)? : the namespace ends at the first ':' (the body has none)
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

/// index.js TYPES
fn type_ok(t: &str, v: &Json) -> bool {
    match t {
        "int" => int_of(v).is_some_and(|i| i.abs() <= 30_000_000),
        "entity" => int_of(v).is_some_and(|i| i >= 0),
        "name" => v.str().is_some_and(re_name),
        "item" => v.str().is_some_and(re_item),
        "bool" => matches!(v, Json::Bool(_)),
        "count" => int_of(v).is_some_and(|i| (1..=2304).contains(&i)),
        "dest" => v
            .str()
            .is_some_and(|s| matches!(s, "hand" | "off_hand" | "head" | "chest" | "legs" | "feet")),
        "dir" => v
            .str()
            .is_some_and(|s| matches!(s, "north" | "south" | "east" | "west")),
        "dy" => int_of(v).is_some_and(|i| (-1..=1).contains(&i)),
        "strength" => int_of(v).is_some_and(|i| (0..=15).contains(&i)),
        "recipe" => {
            let Json::Obj(kv) = v else { return false };
            kv.iter().all(|(k, _)| {
                matches!(
                    k.as_str(),
                    "support" | "face" | "hy" | "yRot" | "pitch" | "sneak"
                )
            }) && v
                .get("support")
                .str()
                .is_some_and(|s| matches!(s, "north" | "south" | "east" | "west" | "up" | "down"))
                && int_of(v.get("face")).is_some_and(|f| (0..=5).contains(&f))
                && (v.get("hy").absent()
                    || v.get("hy").num().is_some_and(|h| (0.0..=1.0).contains(&h)))
                && v.get("yRot")
                    .num()
                    .is_some_and(|y| (0.0..360.0).contains(&y))
                && v.get("pitch")
                    .str()
                    .is_some_and(|s| matches!(s, "level" | "up" | "down"))
                && (v.get("sneak").absent() || matches!(v.get("sneak"), Json::Bool(_)))
        }
        "contents" => {
            let Json::Arr(a) = v else { return false };
            let mut slots = std::collections::HashSet::new();
            (1..=54).contains(&a.len())
                && a.iter().all(|c| {
                    let Json::Obj(kv) = c else { return false };
                    let slot = int_of(c.get("slot"));
                    kv.iter()
                        .all(|(k, _)| matches!(k.as_str(), "slot" | "item" | "count"))
                        && slot.is_some_and(|s| (0..=53).contains(&s) && slots.insert(s))
                        && c.get("item").str().is_some_and(re_item)
                        && int_of(c.get("count")).is_some_and(|n| (1..=99).contains(&n))
                })
        }
        _ => false,
    }
}

fn invalid(why: String) -> runner::Fail {
    runner::err(Reason::InvalidArgs, j::o(vec![("why", j::s(&why))]))
}

/// index.js `validateArgs`: Err(invalid_args) unless `args` matches the command's schema exactly.
pub fn validate_args(name: &str, args: &Json) -> Result<(), runner::Fail> {
    let Some((fields, one_of, all_or_none)) = schema(name) else {
        return Err(runner::err(
            Reason::InvalidArgs,
            j::o(vec![
                ("why", j::s(&format!("unknown command {name}"))),
                ("known", j::a(COMMANDS.iter().map(|c| j::s(c)).collect())),
            ]),
        ));
    };
    let Json::Obj(kv) = args else {
        return Err(invalid("args must be an object".into()));
    };
    for (k, _) in kv {
        if !fields.iter().any(|f| f.0 == k) {
            return Err(invalid(format!("unknown argument {k}")));
        }
    }
    let given = |k: &str| !args.get(k).absent();
    for (k, t, opt) in &fields {
        if !given(k) {
            if !opt {
                return Err(invalid(format!("missing {k}")));
            }
            continue;
        }
        if !type_ok(t, args.get(k)) {
            return Err(invalid(format!("{k}={} is not a valid {t}", args.get(k))));
        }
    }
    if !one_of.is_empty() {
        if one_of.iter().filter(|g| g.iter().all(|k| given(k))).count() != 1 {
            let groups: Vec<String> = one_of.iter().map(|g| g.join("+")).collect();
            return Err(invalid(format!(
                "give exactly one of {}",
                groups.join(" | ")
            )));
        }
        if one_of
            .iter()
            .any(|g| g.iter().any(|k| given(k)) && !g.iter().all(|k| given(k)))
        {
            return Err(invalid("incomplete argument group".into()));
        }
    }
    if !all_or_none.is_empty() {
        let n = all_or_none.iter().filter(|k| given(k)).count();
        if n != 0 && n != all_or_none.len() {
            return Err(invalid(format!(
                "give all or none of {}",
                all_or_none.join(",")
            )));
        }
    }
    Ok(())
}

/// index.js `walkTicks(base)`: a budget that grows with the walk the command may have to do first.
pub fn walk_ticks(base: f64, a: &Json, bot: &Bot) -> u64 {
    let (Some(x), Some(z)) = (int_of(a.get("x")), int_of(a.get("z"))) else {
        return base as u64;
    };
    let p = bot.act.body.entity.pos;
    let dy = int_of(a.get("y")).map_or(0.0, |y| y as f64 - p[1]);
    let d = aipcore::jsmath::hypot([x as f64 + 0.5 - p[0], dy, z as f64 + 0.5 - p[2]]);
    let t = aipcore::jsmath::round(base + 14.0 * aipcore::jsmath::max(0.0, d - 5.0));
    aipcore::jsmath::min(6000.0, aipcore::jsmath::max(base, t)) as u64
}

/// The tick budget of a command (index.js COMMANDS[name].ticks).
pub fn budget(name: &str, a: &Json, bot: &Bot) -> u64 {
    match name {
        "move_to" | "mine" | "place" | "pour" => walk_ticks(1200.0, a, bot),
        "activate" | "set_contents" => walk_ticks(600.0, a, bot),
        "look_at" => 40,
        "tunnel" | "attack" => 2400,
        "pickup" | "craft" => 1200,
        "equip" => 100,
        "eat" => 200,
        "toss" => 400,
        "smelt" => 1200 + 200 * int_of(a.get("count")).unwrap_or(1).max(0) as u64,
        "deposit" | "withdraw" => 800,
        _ => 1200,
    }
}

async fn dispatch(cx: &mut Ctx, name: &str, a: &Json) -> runner::R<Json> {
    use commands::*;
    match name {
        "move_to" => block::move_to(cx, a).await,
        "look_at" => block::look_at(cx, a).await,
        "mine" => block::mine(cx, a).await,
        "tunnel" => block::tunnel(cx, a).await,
        "place" => block::place(cx, a).await,
        "pour" => block::pour(cx, a).await,
        "activate" => block::activate(cx, a).await,
        "pickup" => entity::pickup(cx, a).await,
        "attack" => entity::attack(cx, a).await,
        "equip" => item::equip(cx, a).await,
        "eat" => item::eat(cx, a).await,
        "toss" => item::toss(cx, a).await,
        "craft" => gui::craft(cx, a).await,
        "smelt" => gui::smelt(cx, a).await,
        "deposit" => gui::deposit(cx, a).await,
        "withdraw" => gui::withdraw(cx, a).await,
        "set_contents" => container::set_contents(cx, a).await,
        _ => runner::fail(Reason::InvalidArgs, j::o(vec![])),
    }
}

/// runner.js `run(bot, command, args, opts)` of a named command: never fails, always an [`Outcome`].
pub async fn run(
    io: Arc<Io>,
    rules: Arc<Rules>,
    name: &str,
    args: &Json,
    max_ticks: u64,
    opts: &ExecOpts,
) -> Outcome {
    let t0 = io.bot().act.at.wall;
    let mut cx = Ctx::new(
        io,
        rules,
        opts.body,
        opts.atomic,
        max_ticks,
        opts.cancel.clone(),
    );
    cx.cancel_at = opts.cancel_at;
    let r = dispatch(&mut cx, name, args).await;
    runner::finish(cx, r, t0)
}

/// index.js `execute(bot, name, args, opts)`: validates, checks the preconditions in atomic mode, runs the command.
pub async fn execute(
    io: Arc<Io>,
    rules: Arc<Rules>,
    name: &str,
    args: &Json,
    opts: ExecOpts,
) -> Outcome {
    if let Err(f) = validate_args(name, args) {
        return Outcome::failed(f.reason, f.detail);
    }
    let max_ticks = {
        let mut b = io.bot();
        if opts.atomic {
            let u = preconditions::unmet(&mut b, &rules, name, args);
            if !u.is_empty() {
                return Outcome::failed(Reason::PreconditionFailed, j::o(vec![("unmet", j::a(u))]));
            }
        }
        opts.max_ticks.unwrap_or_else(|| budget(name, args, &b))
    };
    run(io, rules, name, args, max_ticks, &opts).await
}

/// A top-level command as a task over `bot` (not polled yet: [`Task::resume`] runs its first synchronous part).
pub fn start(
    bot: &Bot,
    rules: Arc<Rules>,
    name: &str,
    args: &Json,
    opts: ExecOpts,
) -> Task<Outcome> {
    let (name, args) = (name.to_string(), args.clone());
    Task::new(bot, move |io| {
        Box::pin(async move { execute(io, rules, &name, &args, opts).await })
    })
}
