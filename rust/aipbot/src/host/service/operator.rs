//! The operator commands of commands.js `_exec` that were answered 501 on the Rust host and are short sequences of what the host already
//! has (unit a3d): `say` (bot.chat), `teleport` (RCON `tp`), `come` (RCON `list` + `data get entity`, then the action layer's move_to),
//! `expert_walk` / `expert_escape` (env.expertMove / expertEscape), `bridge` (bridge.js `workOver`: bridge to the cell beside the block,
//! mine / place / nothing there, walk back). They run as [`super::brain::Kind::Op`] over the bot's work env ([`run`], from brain.rs
//! `run_op`); their arguments are checked by [`check_args`] before the order is given (commands.js `_checkArgs`).
//!
//! Still 501, each with its reason ([`not_ported`]): `trades` / `trade` (bot/trade.js: the villager's merchant window, offers and the
//! trade state machine are not ported to the Rust client) and `break_bedrock` (bot/bedrock.js: the exploit's frame, setting
//! `bedrockExploit`, off by default).

use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::bot::abyss;
use crate::work::bot::env::{out_json, res_json, BotEnv};
use crate::work::world::dimensions;

/// The operator commands this module carries out.
pub const OPS: [&str; 6] = [
    "say",
    "teleport",
    "come",
    "expert_walk",
    "expert_escape",
    "bridge",
];

/// The catalog's commands that stay unported, with why.
pub const STAYS: [(&str, &str); 3] = [
    (
        "trades",
        "bot/trade.js: the villager's merchant window and its offers are not ported to the Rust client",
    ),
    (
        "trade",
        "bot/trade.js: the villager's merchant window and the trade state machine are not ported to the Rust client",
    ),
    (
        "break_bedrock",
        "bot/bedrock.js: the bedrock exploit's frame is not ported (setting bedrockExploit, off by default)",
    ),
];

/// The 501 message of a catalog command that stays unported (None: not one of them).
pub fn not_ported(command: &str) -> Option<String> {
    STAYS.iter().find(|(n, _)| *n == command).map(|(n, why)| {
        format!("command {n} is not ported to BOT_RUNTIME=rust ({why}; docs/proposed/bot-rust/unit-a3d.md)")
    })
}

/// common.js COORD
const COORD: f64 = 29_999_000.0;

/// inventory.js NAME: a player's name.
pub fn player_ok(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// commands.js: `/^([a-z0-9_.-]{1,32}:)?[a-z0-9_/]{1,64}$/`
pub fn item_ok(s: &str) -> bool {
    let (ns, path) = match s.split_once(':') {
        Some((a, b)) => (Some(a), b),
        None => (None, s),
    };
    ns.is_none_or(|n| {
        (1..=32).contains(&n.len())
            && n.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
    }) && (1..=64).contains(&path.len())
        && path
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_/".contains(&b))
}

/// common.js `int(v, what)`
fn int(args: &Json, k: &str) -> Result<i32, String> {
    match args.get(k).num() {
        Some(v) if v.fract() == 0.0 && v.abs() <= COORD => Ok(v as i32),
        _ => Err(format!("{k} must be an integer")),
    }
}

/// The keys of x, y, z given.
fn given(args: &Json) -> Vec<&'static str> {
    ["x", "y", "z"]
        .into_iter()
        .filter(|k| !args.get(k).absent())
        .collect()
}

fn xyz(args: &Json) -> Option<[i32; 3]> {
    Some([
        int(args, "x").ok()?,
        int(args, "y").ok()?,
        int(args, "z").ok()?,
    ])
}

/// commands.js `_checkArgs` for [`OPS`]: Err(the message) when the arguments are wrong.
pub fn check_args(command: &str, args: &Json) -> Result<(), String> {
    if !matches!(args, Json::Obj(_) | Json::Null) {
        return Err("args must be an object".into());
    }
    match command {
        "say" => {
            let t = args.get("text").str().unwrap_or("");
            if t.trim().is_empty() || t.chars().count() > 100 {
                return Err("text: 1-100 characters".into());
            }
            if t.trim().starts_with('/') {
                return Err("text must not start with /".into());
            }
            if t.chars().any(char::is_control) {
                return Err("text: no control characters".into());
            }
        }
        "teleport" => {
            let p = args.get("player");
            if !p.absent() && !p.str().is_some_and(player_ok) {
                return Err("player name".into());
            }
            let g = given(args);
            if p.absent() && g.len() != 3 {
                return Err("give a player or all of x, y, z".into());
            }
            for k in &g {
                int(args, k)?;
            }
            let dim = args.get("dim");
            if !dim.absent() {
                if !dimensions::is_dim(dim.str()) || g.len() != 3 || !p.absent() {
                    return Err("dim goes with x, y, z (not with a player)".into());
                }
                dimensions::check_point(
                    &dimensions::Point {
                        dim: dimensions::canon(dim.str()),
                        x: args.get("x").num().unwrap_or(0.0),
                        y: args.get("y").num(),
                        z: args.get("z").num().unwrap_or(0.0),
                    },
                    None,
                )?;
            }
        }
        "expert_walk" | "expert_escape" => {
            let g = given(args);
            if command == "expert_escape" && !g.is_empty() && g.len() != 3 {
                return Err("give all of x, y, z or none".into());
            }
            if command == "expert_walk" && g.len() != 3 {
                return Err("x, y and z are required".into());
            }
            for k in &g {
                int(args, k)?;
            }
        }
        "bridge" => {
            for k in ["x", "y", "z"] {
                int(args, k)?;
            }
            let job = args.get("job");
            if !job.absent() && !matches!(job.str(), Some("mine" | "place" | "none")) {
                return Err("job: mine, place or none".into());
            }
            if job.str() == Some("place") && !args.get("item").str().is_some_and(item_ok) {
                return Err("item: the block to place there".into());
            }
        }
        "come" => {
            let p = args.get("player");
            if !p.absent() && !p.str().is_some_and(player_ok) {
                return Err("player name".into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// The text of an RCON reply without its colour codes (`/\x1b\[[0-9;]*m/g`).
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            it.next();
            while let Some(&d) = it.peek() {
                it.next();
                if !(d.is_ascii_digit() || d == ';') {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// operator.js `players()`: the names of RCON `list` (`... online: a, b`).
pub fn list_names(reply: &str) -> Vec<String> {
    let t = plain(reply);
    let t = t.trim();
    let Some(i) = t.find(':') else {
        return Vec::new();
    };
    t[i + 1..]
        .split(',')
        .map(str::trim)
        .filter(|s| player_ok(s))
        .map(str::to_string)
        .collect()
}

/// operator.js: `/\[(-?[\d.]+)d, (-?[\d.]+)d, (-?[\d.]+)d\]/` over `data get entity NAME Pos`, floored.
pub fn pos_of(reply: &str) -> Option<[i32; 3]> {
    let t = plain(reply);
    let a = t.find('[')?;
    let b = a + t[a..].find(']')?;
    let parts: Vec<f64> = t[a + 1..b]
        .split(',')
        .map(|p| {
            p.trim()
                .strip_suffix('d')
                .and_then(|n| n.parse::<f64>().ok())
        })
        .collect::<Option<Vec<f64>>>()?;
    if parts.len() != 3 || parts.iter().any(|v| !v.is_finite() || v.abs() > COORD) {
        return None;
    }
    Some([
        parts[0].floor() as i32,
        parts[1].floor() as i32,
        parts[2].floor() as i32,
    ])
}

/// The RCON `tp` command of `teleport` (commands.js), from checked arguments.
pub fn tp_command(bot: &str, args: &Json) -> Result<String, String> {
    let dest = match args.get("player").str() {
        Some(p) => p.to_string(),
        None => format!(
            "{} {} {}",
            int(args, "x")?,
            int(args, "y")?,
            int(args, "z")?
        ),
    };
    let into = match args.get("dim").str() {
        Some(d) => format!("execute in {} run ", dimensions::rcon_id(d)?),
        None => String::new(),
    };
    Ok(format!("{into}tp {bot} {dest}"))
}

fn refused(why: &str) -> Json {
    res_json(false, Some("refused"), j::o(vec![("why", j::s(why))]))
}

/// commands.js `_exec` for [`OPS`].
pub async fn run(env: &mut BotEnv, name: &str, args: &Json) -> Json {
    if let Err(e) = check_args(name, args) {
        return res_json(false, Some("invalid_args"), j::o(vec![("why", j::s(&e))]));
    }
    match name {
        "say" => {
            let text = args.get("text").str().unwrap_or("").to_string();
            {
                let mut b = env.io.bot();
                crate::build::drive::bot::chat(&mut b, &text);
            }
            j::o(vec![("ok", j::b(true))])
        }
        "teleport" => {
            if env.work.settings.teleport == "off" {
                return refused("teleportation is off (Automation page, \"Server moves\"): walk the bot, or switch it on there first");
            }
            let me = env.io.bot().session.state.username.clone();
            let cmd = match tp_command(&me, args) {
                Ok(c) => c,
                Err(e) => {
                    return res_json(false, Some("invalid_args"), j::o(vec![("why", j::s(&e))]))
                }
            };
            match env.rcon_cmd(&cmd).await {
                Ok(r) => {
                    let r = plain(&r);
                    let r = r.trim();
                    if r.to_ascii_lowercase().starts_with("teleported") {
                        j::o(vec![("ok", j::b(true))])
                    } else {
                        res_json(
                            false,
                            Some("refused"),
                            j::o(vec![(
                                "server",
                                j::s(&r.chars().take(120).collect::<String>()),
                            )]),
                        )
                    }
                }
                Err(e) => refused(&format!("teleport needs RCON: {e}")),
            }
        }
        "come" => come(env, args).await,
        "expert_walk" => match xyz(args) {
            Some(t) => env.expert_move(t).await,
            None => res_json(false, Some("invalid_args"), Json::Null),
        },
        "expert_escape" => {
            let t = xyz(args);
            env.expert_escape(t).await
        }
        "bridge" => work_over(env, args).await,
        other => refused(&format!(
            "{other} is not an operator command of this module"
        )),
    }
}

/// commands.js `come {player?}`: the named player, else the first player on the server who is not a bot, with a position; then the
/// action layer's move_to to its cell.
async fn come(env: &mut BotEnv, args: &Json) -> Json {
    let no_pos = || {
        res_json(
            false,
            Some("invalid_target"),
            j::o(vec![(
                "why",
                j::s("no operator position (is the player online?)"),
            )]),
        )
    };
    let list = match env.rcon_cmd("list").await {
        Ok(r) => r,
        Err(e) => return refused(&format!("come needs RCON (the players' positions): {e}")),
    };
    let me = env.io.bot().session.state.username.clone();
    let bots: Vec<String> = env
        .work
        .others
        .as_ref()
        .map(|f| f(&me).into_iter().map(|s| s.name).collect())
        .unwrap_or_default();
    let want = args.get("player").str();
    let mut target = None;
    for n in list_names(&list) {
        let pick = match want {
            Some(w) => n == w,
            None => n != me && !bots.contains(&n),
        };
        if !pick {
            continue;
        }
        let pos = match env.rcon_cmd(&format!("data get entity {n} Pos")).await {
            Ok(r) => pos_of(&r),
            Err(_) => None,
        };
        if pos.is_some() || want.is_some() {
            target = pos;
            break;
        }
    }
    let Some(p) = target else {
        return no_pos();
    };
    let a = j::o(vec![
        ("x", j::i(p[0].into())),
        ("y", j::i(p[1].into())),
        ("z", j::i(p[2].into())),
    ]);
    let c = env.cancel.clone();
    out_json(&env.execute("move_to", &a, c, None).await)
}

fn xz(c: [i32; 2]) -> Json {
    j::o(vec![("x", j::i(c[0].into())), ("z", j::i(c[1].into()))])
}

/// bridge.js `workOver(env, work, {job, item})`: the bridge to a free cell beside the work cell on the level of the feet, the job there,
/// the way back over the bridge (or env.goBack when off it). The bridge stays.
async fn work_over(env: &mut BotEnv, args: &Json) -> Json {
    let Some(work) = xyz(args) else {
        return res_json(false, Some("invalid_args"), Json::Null);
    };
    let job = args.get("job").str().filter(|j| *j != "none");
    let from = env.feet();
    let mut info: Vec<(&str, Json)> = vec![("from", j::cell(from))];
    let mut placed: Vec<Json> = Vec::new();
    let with_info = |info: &[(&str, Json)], placed: &[Json], returned: bool| {
        let mut kv: Vec<(&str, Json)> = info.to_vec();
        kv.push(("placed", j::a(placed.to_vec())));
        kv.push(("returned", j::b(returned)));
        j::o(kv)
    };
    let stands: Vec<[i32; 3]> = {
        let mut k = |x, y, z| env.kind([x, y, z]);
        abyss::stand_cells(&mut k, work, from, 3)
            .into_iter()
            .filter(|c| c[1] == from[1])
            .collect()
    };
    if stands.is_empty() {
        return res_json(
            false,
            Some("invalid_target"),
            j::o(vec![
                (
                    "why",
                    j::s("no free cell beside the work cell at the level of the bridge"),
                ),
                ("work", j::cell(work)),
                ("bridge", with_info(&info, &placed, false)),
            ]),
        );
    }
    let mut plan = None;
    let mut tried: Vec<(Json, &'static str, Json)> = Vec::new();
    for s in &stands {
        let p = {
            let mut k = |x, y, z| env.kind([x, y, z]);
            abyss::plan(&mut k, from, [s[0], s[2]], Some(s[1]), 40)
        };
        match p {
            Ok(p) => {
                info.push(("stand", j::cell(*s)));
                plan = Some(p);
                break;
            }
            Err(no) => tried.push((j::cell(*s), no.reason, no.detail.get("why").clone())),
        }
    }
    let Some(plan) = plan else {
        let (reason, why) = tried
            .first()
            .map_or(("invalid_target", Json::Null), |t| (t.1, t.2.clone()));
        let tried_j = j::a(
            tried
                .iter()
                .map(|t| {
                    j::o(vec![
                        ("stand", t.0.clone()),
                        ("reason", j::s(t.1)),
                        ("why", t.2.clone()),
                    ])
                })
                .collect(),
        );
        return res_json(
            false,
            Some(reason),
            j::o(vec![
                ("why", why),
                ("tried", tried_j),
                ("work", j::cell(work)),
                ("bridge", with_info(&info, &placed, false)),
            ]),
        );
    };
    info.push(("length", j::i(plan.length as i64)));
    info.push(("toPlace", j::i(plan.place.len() as i64)));
    // (ok, reason, detail) of the work
    let mut result: Option<(bool, Option<String>, Json)> = None;
    for seg in &plan.segments {
        if env.cancel.is_set() {
            result = Some((false, Some("cancelled".into()), j::o(vec![])));
            break;
        }
        let a = j::o(vec![
            ("y", j::i(from[1].into())),
            ("cells", j::a(seg.cells.iter().map(|c| xz(*c)).collect())),
            ("keep", j::b(true)),
        ]);
        let r = env.run_o("bridge", a).await;
        placed.extend(r.detail.get("placed").items().iter().cloned());
        if !r.ok {
            let d = j::merge(
                if matches!(r.detail, Json::Obj(_)) {
                    r.detail.clone()
                } else {
                    j::o(vec![])
                },
                j::o(vec![("stage", j::s("bridge"))]),
            );
            result = Some((false, r.reason.map(|x| x.as_str().to_string()), d));
            break;
        }
    }
    let result = match result {
        Some(r) => r,
        None => {
            let o = match job {
                Some("mine") => Some(
                    env.exec_o(
                        "mine",
                        j::merge(j::cell(work), j::o(vec![("collect", j::b(true))])),
                        false,
                        None,
                        None,
                    )
                    .await,
                ),
                Some("place") => Some(
                    env.exec_o(
                        "place",
                        j::merge(
                            j::cell(work),
                            j::o(vec![("item", args.get("item").clone())]),
                        ),
                        false,
                        None,
                        None,
                    )
                    .await,
                ),
                _ => None,
            };
            match o {
                Some(o) => (o.ok, o.reason.map(|x| x.as_str().to_string()), o.detail),
                None => (true, None, j::o(vec![])),
            }
        }
    };
    // the way back is the way out, cell by cell, from wherever on it the bot stands; off the route only the server can put it back
    let mut route: Vec<[i32; 2]> = vec![[from[0], from[2]]];
    route.extend(plan.path.iter().copied());
    let h0 = env.feet();
    let at = route.iter().position(|c| c[0] == h0[0] && c[1] == h0[2]);
    let mut returned = at == Some(0);
    if let Some(i) = at.filter(|i| *i > 0) {
        let cells: Vec<Json> = route[..i].iter().rev().map(|c| xz(*c)).collect();
        let a = j::o(vec![
            ("y", j::i(from[1].into())),
            ("cells", j::a(cells)),
            ("unlay", j::b(true)),
        ]);
        let r = env.run_o("sneak_walk", a).await;
        let h = env.feet();
        returned = r.ok && h[0] == from[0] && h[2] == from[2];
    }
    if !returned {
        let g = env.go_back("back from a bridge").await;
        returned = g.get("ok").bool() == Some(true);
        info.push(("goBack", j::b(true)));
    }
    let (ok, reason, detail) = result;
    let base = if matches!(detail, Json::Obj(_)) {
        detail
    } else {
        j::o(vec![])
    };
    let detail = j::merge(
        base,
        j::o(vec![("bridge", with_info(&info, &placed, returned))]),
    );
    if ok && !returned {
        return res_json(
            false,
            Some("stuck"),
            j::merge(
                detail,
                j::o(vec![(
                    "why",
                    j::s("the work is done but the bot could not walk back to the safe cell"),
                )]),
            ),
        );
    }
    if ok {
        j::o(vec![("ok", j::b(true)), ("detail", detail)])
    } else {
        res_json(false, Some(reason.as_deref().unwrap_or("error")), detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Json {
        Json::parse(s).unwrap_or(Json::Null)
    }

    #[test]
    fn a3d_op_args_like_commands_js() {
        let ok = [
            ("say", r#"{"text":"hello"}"#),
            ("teleport", r#"{"player":"Steve"}"#),
            ("teleport", r#"{"x":1,"y":64,"z":-3}"#),
            ("teleport", r#"{"x":1,"y":64,"z":-3,"dim":"nether"}"#),
            ("expert_walk", r#"{"x":1,"y":64,"z":-3}"#),
            ("expert_escape", r#"{}"#),
            ("expert_escape", r#"{"x":1,"y":64,"z":-3}"#),
            ("bridge", r#"{"x":1,"y":64,"z":-3}"#),
            (
                "bridge",
                r#"{"x":1,"y":64,"z":-3,"job":"place","item":"cobblestone"}"#,
            ),
            ("come", r#"{}"#),
            ("come", r#"{"player":"Alex_2"}"#),
        ];
        for (c, s) in ok {
            assert_eq!(check_args(c, &a(s)), Ok(()), "{c} {s}");
        }
        let bad = [
            ("say", r#"{"text":""}"#),
            ("say", r#"{"text":"/op me"}"#),
            ("say", r#"{"text":"a\nb"}"#),
            ("teleport", r#"{}"#),
            ("teleport", r#"{"player":"x; stop"}"#),
            ("teleport", r#"{"player":"Steve; stop","x":1,"y":2,"z":3}"#),
            ("teleport", r#"{"x":1,"y":64}"#),
            ("teleport", r#"{"x":1.5,"y":64,"z":3}"#),
            ("teleport", r#"{"player":"Steve","dim":"nether"}"#),
            ("teleport", r#"{"x":1,"y":900,"z":3,"dim":"nether"}"#),
            ("expert_walk", r#"{"x":1}"#),
            ("expert_escape", r#"{"x":1,"y":2}"#),
            ("bridge", r#"{"x":1,"y":2}"#),
            ("bridge", r#"{"x":1,"y":2,"z":3,"job":"dig"}"#),
            (
                "bridge",
                r#"{"x":1,"y":2,"z":3,"job":"place","item":"A B"}"#,
            ),
            ("come", r#"{"player":"a b"}"#),
        ];
        for (c, s) in bad {
            assert!(check_args(c, &a(s)).is_err(), "{c} {s}");
        }
    }

    #[test]
    fn a3d_tp_command_and_rcon_replies() {
        assert_eq!(
            tp_command("Bot_1", &a(r#"{"x":1,"y":64,"z":-3}"#)),
            Ok("tp Bot_1 1 64 -3".into())
        );
        assert_eq!(
            tp_command("Bot_1", &a(r#"{"player":"Steve"}"#)),
            Ok("tp Bot_1 Steve".into())
        );
        assert_eq!(
            tp_command("Bot_1", &a(r#"{"x":1,"y":64,"z":-3,"dim":"nether"}"#)),
            Ok("execute in minecraft:the_nether run tp Bot_1 1 64 -3".into())
        );
        assert_eq!(
            list_names(
                "There are 3 of a max of 20 players online: Steve, Bot_1, \x1b[1mAlex\x1b[0m"
            ),
            vec!["Steve", "Bot_1", "Alex"]
        );
        assert!(list_names("There are 0 of a max of 20 players online:").is_empty());
        assert_eq!(
            pos_of("Steve has the following entity data: [12.5d, -3.2d, -0.5d]"),
            Some([12, -4, -1])
        );
        assert_eq!(pos_of("No entity was found"), None);
        assert_eq!(pos_of("x: [1d, 2d]"), None);
        assert_eq!(plain("\x1b[31mTeleported\x1b[0m"), "Teleported");
    }

    #[test]
    fn a3d_names_and_the_501_list() {
        assert!(player_ok("Steve_99") && !player_ok("") && !player_ok("seventeen_chars_x"));
        assert!(item_ok("cobblestone") && item_ok("create:andesite_alloy") && !item_ok("Stone"));
        for (c, _) in STAYS {
            assert!(not_ported(c).is_some_and(|m| m.contains(c)));
            assert!(!OPS.contains(&c));
        }
        assert_eq!(not_ported("say"), None);
    }
}
