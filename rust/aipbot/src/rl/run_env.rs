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
