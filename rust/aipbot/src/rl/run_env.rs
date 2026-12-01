//! src/rl/run_env.js: the control-level environment process. One bot, episodes served to a policy over the DPOD file API (two JSON-lines
//! files, docs/implemented/RL-INTERFACE-v1.md): `hello` (env version, action spec, obs spec), `hello_ack` (accepted, the spec hash), then per
//! episode `obs` / `act` until terminated or truncated, `bye` at the end.
//!
//! `aipbot rl env --run-id r1 --root /exchange --spec min --ticks 4 --episodes 3 --goal '{"v":1,"type":"reach","offset":[5,0]}'`
//! Environment: MC_HOST MC_PORT RCON_HOST RCON_PORT RCON_PASSWORD (optional: RL_GROUND_Y, RL_BOT_NAME, RL_ORIGIN_X, RL_ORIGIN_Z).

use super::goal::{Goal, ITEMS};
use super::js::{self, Json, Mulberry32};
use super::spec;

pub const ENV_VERSION: &str = "2026-10-30";

/// Where the episodes' goals come from (`--goal` or `--sample`).
#[derive(Clone, Debug, PartialEq)]
pub enum GoalSource {
    /// `--goal <json>`: one goal or a list (episode i uses goals[i % n])
    Fixed(Json),
    /// `--sample reach|collect`
    Sample(String),
}

/// run_env.js `parseArgs`'s options.
#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    pub root: String,
    pub run_id: String,
    pub spec: String,
    pub ticks: f64,
    pub episodes: f64,
    pub goal: GoalSource,
    pub seed: f64,
    pub act_timeout: f64,
    pub settle_ms: f64,
    pub gap_ms: f64,
}

/// JS `Number(string)` (decimal and the forms the arguments use; anything else NaN; empty or blank is 0).
pub fn js_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).map_or(f64::NAN, |v| v as f64);
    }
    if t.bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'+' | b'e' | b'E'))
        && !t.contains("inf")
    {
        return t.parse::<f64>().unwrap_or(f64::NAN);
    }
    f64::NAN
}

/// run_env.js `parseArgs(argv)` (its error texts).
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut root = "/exchange".to_string();
    let (mut run_id, mut spec_name) = (None, "min".to_string());
    let (mut ticks, mut episodes, mut seed, mut act_timeout, mut settle_ms, mut gap_ms) =
        (4.0, 1.0, 0.0, 120.0, 25.0, 0.0);
    let (mut goal, mut sample): (Option<Json>, Option<String>) = (None, None);
    let mut i = 0;
    while i < argv.len() {
        let k = argv[i].as_str();
        let Some(v) = argv.get(i + 1) else {
            return Err(format!("bad argument {k}"));
        };
        match k {
            "--root" => root = v.clone(),
            "--run-id" => run_id = Some(v.clone()),
            "--spec" => spec_name = v.clone(),
            "--ticks" => ticks = js_number(v),
            "--episodes" => episodes = js_number(v),
            "--goal" => goal = Some(Json::parse(v).map_err(|e| format!("--goal: {}", e.0))?),
            "--sample" => sample = Some(v.clone()),
            "--seed" => seed = js_number(v),
            "--act-timeout" => act_timeout = js_number(v),
            "--settle-ms" => settle_ms = js_number(v),
            "--gap-ms" => gap_ms = js_number(v),
            _ => return Err(format!("bad argument {k}")),
        }
        i += 2;
    }
    // `!o.runId`: an empty id counts as missing
    let run_id = run_id
        .filter(|r| !r.is_empty())
        .ok_or("--run-id is required")?;
    if spec::by_name(&spec_name, 4).is_none() {
        return Err(format!(
            "--spec must be one of {}",
            spec::SPEC_NAMES.join(",")
        ));
    }
    let truthy_goal = goal.as_ref().is_some_and(truthy);
    let truthy_sample = sample.as_ref().is_some_and(|s| !s.is_empty());
    if truthy_goal == truthy_sample {
        return Err("give exactly one of --goal <json> and --sample reach|collect".into());
    }
    Ok(Args {
        root,
        run_id,
        spec: spec_name,
        ticks,
        episodes,
        goal: if truthy_goal {
            GoalSource::Fixed(goal.unwrap_or_default())
        } else {
            GoalSource::Sample(sample.unwrap_or_default())
        },
        seed,
        act_timeout,
        settle_ms,
        gap_ms,
    })
}

/// JS truthiness of a parsed JSON value.
pub fn truthy(j: &Json) -> bool {
    match j {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(x) => *x != 0.0 && !x.is_nan(),
        Json::Str(s) => !s.is_empty(),
        _ => true,
    }
}

/// run_env.js `goalFor(o, rng, episode)`: goals are fed directly; `sample` draws a fresh goal per episode from the seeded generator.
pub fn goal_for(src: &GoalSource, rng: &mut Mulberry32, episode: u64) -> Result<Goal, String> {
    match src {
        GoalSource::Fixed(g) => {
            let g = match g {
                Json::Arr(a) if !a.is_empty() => &a[(episode % a.len() as u64) as usize],
                // [][i % 0] is undefined: validateGoal refuses it
                Json::Arr(_) => &Json::Null,
                _ => g,
            };
            Goal::validate(g).map_err(|e| e.0)
        }
        GoalSource::Sample(s) if s == "reach" => {
            let d = 3.0 + (rng.next_f64() * 6.0).floor();
            let ang = rng.next_f64() * 2.0 * std::f64::consts::PI;
            use crate::act::jsmath::{cos, sin};
            let off = [
                js::js_round(d * cos(ang) * 2.0) / 2.0,
                js::js_round(d * sin(ang) * 2.0) / 2.0,
            ];
            let g = js::obj(vec![
                ("v", js::int(1)),
                ("type", js::s("reach")),
                ("offset", js::nums(&off)),
            ]);
            Goal::validate(&g).map_err(|e| e.0)
        }
        GoalSource::Sample(s) if s == "collect" => {
            let g = js::obj(vec![
                ("v", js::int(1)),
                ("type", js::s("collect")),
                ("item", js::s(ITEMS[0])),
                ("count", js::int(1)),
            ]);
            Goal::validate(&g).map_err(|e| e.0)
        }
        GoalSource::Sample(s) => Err(format!("unknown --sample {s}")),
    }
}

/// The env's process environment (MC_HOST, MC_PORT, RCON_HOST, RCON_PORT, RCON_PASSWORD, RCON_TIMEOUT_MS) with run_env.js's defaults.
pub struct Endpoints {
    pub mc: String,
    pub rcon_host: String,
    pub rcon_port: u16,
    pub rcon_password: String,
    pub rcon_timeout_ms: u64,
}

impl Endpoints {
    pub fn from_env() -> Endpoints {
        let v = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
        let mc_host = v("MC_HOST").unwrap_or_else(|| "localhost".into());
        let mc_port = v("MC_PORT")
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(25565);
        Endpoints {
            mc: format!("{mc_host}:{mc_port}"),
            rcon_host: v("RCON_HOST").unwrap_or_else(|| "localhost".into()),
            rcon_port: v("RCON_PORT").and_then(|p| p.parse().ok()).unwrap_or(25575),
            rcon_password: v("RCON_PASSWORD").unwrap_or_default(),
            rcon_timeout_ms: v("RCON_TIMEOUT_MS")
                .and_then(|p| p.parse().ok())
                .unwrap_or(5000),
        }
    }
}

/// `Math.round(Date.now()) / 1000`
pub fn wall_t() -> f64 {
    super::events::now_ms() / 1000.0
}

/// The envelope of every message (`{v, type, run_id, env_id, seq, t, ...fields}`).
pub fn envelope(
    ty: &str,
    run_id: &str,
    env_id: i64,
    seq: i64,
    fields: Vec<(String, Json)>,
) -> Json {
    let mut kv: Vec<(String, Json)> = vec![
        ("v".into(), js::int(1)),
        ("type".into(), js::s(ty)),
        ("run_id".into(), js::s(run_id)),
        ("env_id".into(), js::int(env_id)),
        ("seq".into(), js::int(seq)),
        ("t".into(), js::num(wall_t())),
    ];
    for (k, v) in fields {
        match kv.iter_mut().find(|(x, _)| *x == k) {
            Some(e) => e.1 = v,
            None => kv.push((k, v)),
        }
    }
    Json::Obj(kv)
}

/// Waits (passing the bot) for the first queued message matching `pred`, at most `ms`; the others stay queued.
fn next_msg(
    env: &mut super::env::McEnv,
    inp: &mut super::channel::LineReader,
    queue: &mut Vec<Json>,
    pred: &dyn Fn(&Json) -> bool,
    ms: f64,
) -> Result<Option<Json>, super::env::EnvError> {
    let t0 = super::events::now_ms();
    loop {
        queue.extend(inp.poll());
        if let Some(i) = queue.iter().position(pred) {
            return Ok(Some(queue.remove(i)));
        }
        if super::events::now_ms() - t0 > ms {
            return Ok(None);
        }
        env.sleep(3.0)?;
    }
}

/// run_env.js `main()`: the process exit code (0 done, 1 fatal, 3 hello refused, 4 kicked, 5 connection ended, 6 stopped).
pub fn main(argv: &[String]) -> i32 {
    use super::channel::{LineReader, LineWriter};
    use super::env::{EnvError, McEnv};
    use super::events::EventLog;
    let o = match parse_args(argv) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("[rl-env] fatal: {e}");
            return 1;
        }
    };
    let dir = std::path::Path::new(&o.root).join(&o.run_id);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("[rl-env] fatal: {e}");
        return 1;
    }
    let bot_name = std::env::var("RL_BOT_NAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "RLBot0".into());
    let (mut out, mut events) = match (
        LineWriter::open(&dir.join("env_to_policy.jsonl")),
        EventLog::open(
            &dir.join("events.jsonl"),
            &o.run_id,
            js::s(&bot_name),
            "rl_env",
        ),
    ) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("[rl-env] fatal: {e}");
            return 1;
        }
    };
    let mut inp = LineReader::new(
        &dir.join("policy_to_env.jsonl"),
        &o.run_id,
        &["hello_ack", "act"],
    );
    let mut seq = 0i64;
    let run_id = o.run_id.clone();
    let mut send = |ty: &str, fields: Vec<(String, Json)>| -> Result<(), String> {
        let m = envelope(ty, &run_id, 0, seq, fields);
        seq += 1;
        out.send(&m)
    };
    let spec = match spec::by_name(&o.spec, o.ticks as i64)
        .ok_or_else(|| "spec".to_string())
        .and_then(spec::check)
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[rl-env] fatal: {e}");
            return 1;
        }
    };
    let goal_source = match &o.goal {
        GoalSource::Fixed(_) => "fixed".to_string(),
        GoalSource::Sample(s) => format!("sample:{s}"),
    };
    events.emit(
        "run_start",
        js::obj(vec![
            ("env_version", js::s(ENV_VERSION)),
            ("spec", js::s(&spec.name)),
            ("ticks_per_step", js::int(spec.ticks_per_step)),
            ("spec_hash", js::s(&spec.hash())),
            ("episodes", js::num(o.episodes)),
            ("seed", js::num(o.seed)),
            ("goal_source", js::s(&goal_source)),
        ]),
        "info",
    );
    let ep = Endpoints::from_env();
    let mut run = || -> Result<Option<String>, EnvError> {
        let mut rcon = super::rcon::Rcon::connect(
            &ep.rcon_host,
            ep.rcon_port,
            &ep.rcon_password,
            ep.rcon_timeout_ms,
        )
        .map_err(EnvError::Other)?;
        for rule in [
            "doDaylightCycle false",
            "doMobSpawning false",
            "doWeatherCycle false",
            "doImmediateRespawn true",
            "announceAdvancements false",
            "sendCommandFeedback false",
            "logAdminCommands false",
            "randomTickSpeed 0",
            "doTileDrops true",
        ] {
            rcon.command(&format!("gamerule {rule}"))
                .map_err(EnvError::Other)?;
        }
        rcon.command("time set day").map_err(EnvError::Other)?;
        let kit = std::sync::Arc::new(
            crate::bot::Kit::new(std::sync::Arc::new(crate::data::Registry::vanilla()))
                .map_err(EnvError::Other)?,
        );
        let drive = super::drive::Drive::connect(kit, &ep.mc, &bot_name, None, true)
            .map_err(|e| EnvError::Other(e.to_string()))?;
        let num_env = |k: &str, d: f64| std::env::var(k).ok().map_or(d, |v| js_number(&v));
        let mut env = McEnv::new(
            drive,
            rcon,
            spec.clone(),
            num_env("RL_GROUND_Y", -61.0),
            o.settle_ms,
            num_env("RL_ORIGIN_X", 0.5),
            num_env("RL_ORIGIN_Z", 0.5),
        );
        // connectBot: spawn within 60 s, then the chunk under the bot
        let mut spawned = false;
        let t0 = super::events::now_ms();
        while !spawned {
            let McEnv { drive, hooks, .. } = &mut env;
            drive.pass(
                &mut |b, e| {
                    hooks.on(b, e);
                    if matches!(
                        e,
                        super::drive::Ev::State(crate::client::state::Event::Spawn)
                    ) {
                        spawned = true;
                    }
                },
                &mut |_, _, _| {},
            );
            if let Some(l) = env.hooks.lost.take() {
                return Err(l);
            }
            if super::events::now_ms() - t0 > 60000.0 {
                return Err(EnvError::Other("no spawn within 60 s".into()));
            }
            env.drive.wait();
        }
        let t0 = super::events::now_ms();
        loop {
            let b = &env.drive.bot;
            let p = b.act.body.entity.pos;
            let rules = crate::skills::options::Rules::default();
            let loaded = crate::skills::world::Wv::of(b, &rules)
                .sid(
                    p[0].floor() as i32,
                    p[1].floor() as i32,
                    p[2].floor() as i32,
                )
                .is_some();
            if loaded {
                break;
            }
            if super::events::now_ms() - t0 > 30000.0 {
                return Err(EnvError::Other("chunks did not load".into()));
            }
            env.sleep(50.0)?;
        }
        events.emit(
            "connected",
            js::obj(vec![
                ("username", js::s(&bot_name)),
                ("version", js::s("1.21.1")),
                ("origin", js::nums(&[env.origin_x, env.origin_z])),
            ]),
            "info",
        );
        env.preflight(&mut events)?;
        send(
            "hello",
            vec![
                ("env_version".into(), js::s(ENV_VERSION)),
                ("action_spec".into(), spec.to_json()),
                ("obs_spec".into(), super::observation::obs_spec()),
            ],
        )
        .map_err(EnvError::Other)?;
        let mut queue: Vec<Json> = Vec::new();
        let ack = next_msg(
            &mut env,
            &mut inp,
            &mut queue,
            &|m| m.get("type").str() == Some("hello_ack"),
            60000.0,
        )?;
        let accepted = ack.as_ref().is_some_and(|a| truthy(a.get("accepted")));
        if !accepted {
            let reason = ack
                .as_ref()
                .map_or(js::s("no hello_ack in 60 s"), |a| a.get("reason").clone());
            events.emit("hello_refused", js::obj(vec![("reason", reason)]), "error");
            let _ = send("bye", vec![]);
            return Ok(Some("refused".into()));
        }
        let theirs = ack
            .as_ref()
            .map(|a| a.get("action_spec_hash").clone())
            .unwrap_or_default();
        if theirs.str() != Some(spec.hash().as_str()) {
            events.emit(
                "spec_hash_mismatch",
                js::obj(vec![("ours", js::s(&spec.hash())), ("theirs", theirs)]),
                "error",
            );
            let _ = send("bye", vec![]);
            return Ok(Some("refused".into()));
        }
        let mut stopped: Option<String> = None;
        let mut episode = 0u64;
        while (episode as f64) < o.episodes && stopped.is_none() {
            let mut rng = Mulberry32::new(episode_seed(o.seed, episode));
            let goal = goal_for(&o.goal, &mut rng, episode).map_err(EnvError::Other)?;
            let mut msg = env.reset(&goal.to_json(), &mut rng, episode as i64, &mut events)?;
            let mut step = 0i64;
            loop {
                let term = msg.iter().any(|(k, v)| {
                    (k == "terminated" || k == "truncated") && v.bool() == Some(true)
                });
                let mut fields = vec![
                    ("episode".to_string(), js::int(episode as i64)),
                    ("step".to_string(), js::int(step)),
                ];
                fields.extend(msg.clone());
                send("obs", fields).map_err(EnvError::Other)?;
                if term {
                    env.sleep(o.gap_ms)?;
                    break;
                }
                let t0 = super::events::now_ms();
                let (e, s) = (episode as f64, step as f64);
                let act = next_msg(
                    &mut env,
                    &mut inp,
                    &mut queue,
                    &|m| {
                        m.get("type").str() == Some("act")
                            && m.get("episode").num() == Some(e)
                            && m.get("step").num() == Some(s)
                    },
                    o.act_timeout * 1000.0,
                )?;
                let Some(act) = act else {
                    stopped = Some("no act within timeout".into());
                    break;
                };
                if let Err(reason) = spec::validate(&spec, act.get("action")) {
                    events.emit(
                        "invalid_act",
                        js::obj(vec![
                            ("episode", js::int(episode as i64)),
                            ("step", js::int(step)),
                            ("reason", js::s(&reason)),
                        ]),
                        "error",
                    );
                    stopped = Some("invalid act".into());
                    break;
                }
                let policy_wait_ms = super::events::now_ms() - t0;
                msg = env.step(act.get("action"), &mut events)?;
                events.emit(
                    "step_timing",
                    js::obj(vec![
                        ("episode", js::int(episode as i64)),
                        ("step", js::int(step + 1)),
                        ("policy_wait_ms", js::num(policy_wait_ms)),
                    ]),
                    "info",
                );
                step += 1;
            }
            episode += 1;
        }
        let level = if stopped.is_some() { "warn" } else { "info" };
        events.emit(
            "run_end",
            js::obj(vec![(
                "reason",
                js::s(stopped.as_deref().unwrap_or("episodes done")),
            )]),
            level,
        );
        let _ = send("bye", vec![]);
        let (c, b) = (&mut env.hooks.controls, &mut env.drive.bot);
        c.release(b);
        b.close();
        Ok(stopped)
    };
    match run() {
        Ok(None) => 0,
        Ok(Some(r)) if r == "refused" => 3,
        Ok(Some(_)) => 6,
        Err(EnvError::Kicked(r)) => {
            events.emit(
                "kicked",
                js::obj(vec![(
                    "reason",
                    js::s(&r.chars().take(200).collect::<String>()),
                )]),
                "error",
            );
            4
        }
        Err(EnvError::Ended(r)) => {
            events.emit("bot_end", js::obj(vec![("reason", js::s(&r))]), "error");
            5
        }
        Err(e) => {
            eprintln!("[rl-env] fatal: {e}");
            1
        }
    }
}

/// The seed of an episode's generator: `(seed * 1000003 + episode) >>> 0`.
pub fn episode_seed(seed: f64, episode: u64) -> u32 {
    js::to_u32(seed * 1000003.0 + episode as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// tests/test_rl_env_pure.js 'run_env arguments and goal sampling are deterministic per seed'
    #[test]
    fn arguments_and_goal_sampling() {
        let o =
            parse_args(&a(&["--run-id", "r", "--sample", "reach", "--seed", "5"])).expect("args");
        let g = || {
            goal_for(
                &o.goal,
                &mut Mulberry32::new(js::to_u32(5.0 * 1000003.0)),
                0,
            )
            .expect("goal")
        };
        assert_eq!(g(), g());
        assert!(parse_args(&a(&["--run-id", "r"]))
            .unwrap_err()
            .contains("exactly one"));
        assert!(parse_args(&a(&[
            "--run-id", "r", "--spec", "nope", "--sample", "reach"
        ]))
        .unwrap_err()
        .contains("--spec must be"));
        let list = parse_args(&a(&[
            "--run-id",
            "r",
            "--goal",
            r#"[{"v":1,"type":"reach","offset":[1,1]},{"v":1,"type":"collect","item":"oak_log","count":1}]"#,
        ]))
        .expect("args");
        let mut m = Mulberry32::new(0);
        let kinds: Vec<&str> = (0..3)
            .map(|e| goal_for(&list.goal, &mut m, e).expect("g").kind())
            .collect();
        assert_eq!(kinds, ["reach", "collect", "reach"]);
    }
}
