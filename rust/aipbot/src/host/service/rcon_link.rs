//! The host's RCON (docs/implemented/BOT-RUST-v1.md section 8, "one RCON client": `rl::rcon`): the server moves and the item clear the work env
//! makes (env.js `lift`, `rejoin`, `goBack`, `back`; discard.js `makeClear`), as the JS service makes them with its RCON.
//!
//! One thread owns the connection (connected on first use, again after an error); a command is handed over with a channel and its reply
//! comes back on one, so a bot's task waits for it tick by tick without blocking the worker that drives the other bots. Only the command
//! forms the work env writes are sent (closed validation: `tp <bot> <x> <y> <z>`, the `execute in <dim> if block ... run tp ...` of rejoin,
//! the `execute in <dim> run tp ...` of the server jump, `clear <bot> <item>[{Damage:N}] <n>`); anything else is refused before it reaches the server. The password comes from the environment
//! (`AIPBOT_RCON_PASSWORD`), never from the command line.

use crate::rl::rcon::Rcon;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

/// The reply of one command.
pub type Reply = Result<String, String>;

/// The RCON thread's mailbox.
pub struct RconLink {
    tx: Mutex<Sender<(String, Sender<Reply>)>>,
}

/// discard.js BOT
pub fn bot_name(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn int(s: &str) -> bool {
    let d = s.strip_prefix('-').unwrap_or(s);
    (1..=8).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit())
}
/// A coordinate as the env writes it: an integer or an integer plus 0.5 (`c.x + 0.5`).
fn coord(s: &str) -> bool {
    int(s) || s.strip_suffix(".5").is_some_and(|i| int(i) || i == "-0")
}
/// discard.js NAME, namespaced (`gameId`).
fn item_id(s: &str) -> bool {
    let Some((ns, n)) = s.split_once(':') else {
        return false;
    };
    (1..=32).contains(&ns.len())
        && ns
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
        && (1..=64).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_/".contains(&b))
}
/// discard.js NAME: an item name, bare or namespaced.
pub fn bare_or_item_id(s: &str) -> bool {
    match s.split_once(':') {
        Some(_) => item_id(s),
        None => item_id(&format!("minecraft:{s}")),
    }
}
fn dim_id(s: &str) -> bool {
    item_id(s)
}

/// Whether `cmd` is one of the forms the work env writes (module doc).
pub fn allowed(cmd: &str) -> bool {
    if cmd.len() > 400 || cmd.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let w: Vec<&str> = cmd.split(' ').collect();
    match w.as_slice() {
        // operator.js `_pollDifficulty`: the query, no argument (the walkers' night rule)
        ["difficulty"] => true,
        ["tp", b, x, y, z] => bot_name(b) && coord(x) && int(y) && coord(z),
        ["execute", "in", d, "if", "block", x1, y1, z1, "minecraft:air", "if", "block", x2, y2, z2, "minecraft:air", "run", "tp", b, x, y, z] => {
            dim_id(d)
                && [x1, y1, z1, x2, y2, z2].iter().all(|v| int(v))
                && bot_name(b)
                && coord(x)
                && int(y)
                && coord(z)
        }
        // commands.js `_serverJump`: `<x>.5` as the JS writes it
        ["execute", "in", d, "run", "tp", b, x, y, z] => {
            dim_id(d) && bot_name(b) && coord(x) && int(y) && coord(z)
        }
        // bed.js `spawnOf`
        ["data", "get", "entity", b, k] => {
            bot_name(b) && matches!(*k, "SpawnX" | "SpawnY" | "SpawnZ")
        }
        ["clear", b, it, n] => {
            let it_ok = match it.split_once('{') {
                Some((i, rest)) => {
                    item_id(i)
                        && rest
                            .strip_prefix("Damage:")
                            .and_then(|r| r.strip_suffix('}'))
                            .is_some_and(|d| int(d) && !d.starts_with('-'))
                }
                None => item_id(it),
            };
            bot_name(b) && it_ok && int(n) && !n.starts_with('-')
        }
        _ => false,
    }
}

impl RconLink {
    /// The link to `host:port` with `password`; the thread connects on the first command.
    pub fn new(host: String, port: u16, password: String) -> RconLink {
        let (tx, rx) = channel::<(String, Sender<Reply>)>();
        std::thread::spawn(move || {
            let mut conn: Option<Rcon> = None;
            while let Ok((cmd, back)) = rx.recv() {
                let mut r = Err(String::from("rcon: not connected"));
                for _ in 0..2 {
                    if conn.is_none() {
                        match Rcon::connect(&host, port, &password, 8000) {
                            Ok(c) => conn = Some(c),
                            Err(e) => {
                                r = Err(e);
                                break;
                            }
                        }
                    }
                    let Some(c) = conn.as_mut() else { break };
                    r = c.command(&cmd);
                    if r.is_ok() {
                        break;
                    }
                    // a broken connection: once more on a new one
                    conn = None;
                }
                let _ = back.send(r);
            }
        });
        RconLink { tx: Mutex::new(tx) }
    }

    /// The link without a thread or TCP: every command goes to `tx`, whose owner answers it (`aipbot sim serve`: the simulation thread,
    /// between two ticks, so the reply's tick does not depend on wall time; unit SIMDET).
    pub fn direct(tx: Sender<(String, Sender<Reply>)>) -> RconLink {
        RconLink { tx: Mutex::new(tx) }
    }

    /// Sends `cmd` (refused at once when it is not one of the allowed forms); the reply comes on the receiver.
    pub fn command(&self, cmd: &str) -> Receiver<Reply> {
        let (tx, rx) = channel();
        if !allowed(cmd) {
            let _ = tx.send(Err(format!(
                "rcon: command refused by the host ({})",
                cmd.split(' ').next().unwrap_or("")
            )));
            return rx;
        }
        let sent = self
            .tx
            .lock()
            .map(|s| s.send((cmd.to_string(), tx.clone())).is_ok())
            .unwrap_or(false);
        if !sent {
            let _ = tx.send(Err("rcon: the link is gone".into()));
        }
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_work_envs_forms_pass() {
        for ok in [
            "tp Pit1 10.5 64 -3.5",
            "tp Bot_2 -0.5 -12 7",
            "execute in minecraft:the_nether if block 1 70 2 minecraft:air if block 1 71 2 minecraft:air run tp Bd9a 1.5 70 2.5",
            "clear Pit1 minecraft:stone_pickaxe{Damage:130} 1",
            "clear Pit1 minecraft:cobblestone 64",
            "execute in twilightforest:twilight_forest run tp Pit1 -3.5 70 12.5",
            "data get entity Pit1 SpawnY",
        ] {
            assert!(allowed(ok), "{ok}");
        }
        for bad in [
            "op Pit1",
            "tp @a 0 0 0",
            "tp Pit1 0 0 0 0",
            "tp Pit1 1.25 0 0",
            "tp Pit1 0 0.5 0",
            "clear Pit1 minecraft:stone -1",
            "clear @a minecraft:stone 1",
            "clear Pit1 minecraft:stone{Count:1} 1",
            "clear Pit1 stone 1",
            "execute in minecraft:overworld run op Pit1",
            "tp Pit1 0 0 0\nop Pit1",
            "say hi",
            "data get entity Pit1 Inventory",
            "",
        ] {
            assert!(!allowed(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_host_takes_rcon_as_host_and_port_only() {
        let a = |x: &[&str]| {
            let mut v: Vec<String> = ["--socket", "/s", "--data", "/d", "--server", "mc:25565"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            v.extend(x.iter().map(|s| s.to_string()));
            crate::host::service::Config::from_args(&v)
        };
        assert_eq!(a(&[]).map(|c| c.rcon), Ok(None));
        assert_eq!(
            a(&["--rcon", "mc:25575"]).map(|c| c.rcon),
            Ok(Some(("mc".to_string(), 25575)))
        );
        assert!(a(&["--rcon", "mc"]).is_err());
        assert!(a(&["--rcon", "m c:25575"]).is_err());
        assert!(a(&["--rcon", "mc:0"]).is_err());
    }

    #[test]
    fn a_refused_command_never_reaches_the_server() {
        // port 1 on loopback: nothing listens; a refused form answers at once without a connection attempt
        let l = RconLink::new("127.0.0.1".into(), 1, "x".into());
        let r = l.command("op Pit1").recv().unwrap_or(Ok(String::new()));
        assert!(r.is_err_and(|e| e.contains("refused by the host")));
        let r = l
            .command("tp Pit1 0 0 0")
            .recv()
            .unwrap_or(Ok(String::new()));
        assert!(r.is_err(), "no server: an error, not a hang");
    }
}
