//! The bot host binary (stage 4 of docs/implemented/BOT-RUST-v1.md). Until then: the version, `probe` (docs/proposed/bot-rust/proto-net.md) and the
//! live checks of the assembled bot (docs/proposed/bot-rust/bot.md).
//!
//! `aipbot probe <host:port> <name> <seconds> [connections]`: connects (offline mode), stays online for the given time draining every
//! connection once per 50 ms tick like a host would, prints packet counts and bytes by name, process RSS and CPU, and disconnects.
//! `aipbot live <host:port> <name> <seconds> <rcon host:port>`: one bot through the scripted scenario, verified over RCON (password in
//! AIPBOT_RCON_PASSWORD). `aipbot swarm <host:port> <prefix> <n> <seconds> walk|idle [workers] [rcon host:port]`: n bots in this process.
//! `aipbot rl env ...` / `aipbot rl skills ...`: the RL environment processes of src/rl (docs/proposed/bot-rust/rl.md).
//! `aipbot sim serve ...` / `aipbot sim run ...`: the host and a scripted scenario against the in-process simulated server (docs/proposed/bot-rust/sim.md).

use aipbot::net::{Channels, Config, Conn, Incoming, NotUnderstood, Stats};
use aipbot::proto::v767::V767;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("probe") => std::process::exit(probe(&args[2..])),
        Some("live") => std::process::exit(live(&args[2..])),
        Some("swarm") => std::process::exit(swarm(&args[2..])),
        Some("serve") => std::process::exit(aipbot::host::service::serve(&args[2..])),
        // circuit classes from teacher samples (docs/proposed/CIRCUIT-CLASSES-v1.md)
        Some("circuits") => std::process::exit(aipbot::circuits::main(&args[2..])),
        Some("sequence") => std::process::exit(aipbot::build::sequence::main(&args[2..])),
        // Rust bots against the in-process simulated server (docs/proposed/bot-rust/sim.md)
        Some("sim") => std::process::exit(match args.get(2).map(String::as_str) {
            Some("serve") => aipbot::host::sim::serve_sim(&args[3..]),
            Some("run") => aipbot::host::sim::run(&args[3..]),
            _ => {
                eprintln!("usage: aipbot sim serve <world options> --socket P --data D [--speed K|max] [--rcon 127.0.0.1:PORT] [serve options] | aipbot sim run <world options> --bots N --ticks T --mode idle|walk|cmds [--speed K] [--hash]");
                2
            }
        }),
        // the RL environment processes (docs/proposed/bot-rust/rl.md): the arguments of src/rl/run_env.js / run_skill_env.js
        Some("rl") => std::process::exit(match args.get(2).map(String::as_str) {
            Some("env") => aipbot::rl::run_env::main(&args[3..]),
            Some("skills") => aipbot::rl::run_skill_env::main(&args[3..]),
            _ => {
                eprintln!("usage: aipbot rl env <run_env.js arguments> | aipbot rl skills <run_skill_env.js arguments>");
                2
            }
        }),
        _ => {}
    }
    println!("aipbot {}", env!("CARGO_PKG_VERSION"));
}

fn live(a: &[String]) -> i32 {
    let (Some(addr), Some(name), Some(secs), Some(rcon)) = (
        a.first(),
        a.get(1),
        a.get(2).and_then(|s| s.parse().ok()),
        a.get(3),
    ) else {
        eprintln!("usage: aipbot live <host:port> <name> <seconds> <rcon host:port>   (AIPBOT_RCON_PASSWORD)");
        return 2;
    };
    let pw = std::env::var("AIPBOT_RCON_PASSWORD").unwrap_or_default();
    aipbot::host::live::live(addr, name, secs, rcon, &pw)
}

fn swarm(a: &[String]) -> i32 {
    let (Some(addr), Some(prefix), Some(n), Some(secs), Some(mode)) = (
        a.first(),
        a.get(1),
        a.get(2).and_then(|s| s.parse().ok()),
        a.get(3).and_then(|s| s.parse().ok()),
        a.get(4),
    ) else {
        eprintln!("usage: aipbot swarm <host:port> <prefix> <n> <seconds> walk|idle [workers] [rcon host:port]");
        return 2;
    };
    let workers = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);
    let pw = std::env::var("AIPBOT_RCON_PASSWORD").unwrap_or_default();
    let rcon = a.get(6).map(|r| (r.as_str(), pw.as_str()));
    aipbot::host::live::swarm(addr, prefix, n, secs, mode == "walk", workers, rcon)
}

/// (RSS kB, CPU seconds user+system) of this process from /proc.
fn usage() -> (u64, f64) {
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0);
    let cpu = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            let rest = s.rsplit_once(')')?.1;
            let f: Vec<&str> = rest.split_whitespace().collect();
            Some((f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?) / 100.0)
        })
        .unwrap_or(0.0);
    (rss, cpu)
}

fn probe(a: &[String]) -> i32 {
    let (Some(addr), Some(name), Some(secs)) = (
        a.first(),
        a.get(1),
        a.get(2).and_then(|s| s.parse::<u64>().ok()),
    ) else {
        eprintln!("usage: aipbot probe <host:port> <name> <seconds> [connections]");
        return 2;
    };
    let n: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let (rss0, cpu0) = usage();
    // wall: `aipbot probe` against a live server (connections, reports)
    let t0 = Instant::now();
    let mut conns = Vec::new();
    for i in 0..n {
        let nm = if n == 1 {
            name.clone()
        } else {
            format!("{name}{i}")
        };
        let mut cfg = Config::offline(addr, &nm);
        cfg.echo_teleport = true;
        match Conn::<V767>::connect(cfg, Box::new(NotUnderstood), Channels::default()) {
            Ok(c) => conns.push((nm, c, None::<String>, false)),
            Err(e) => {
                eprintln!("{nm}: connect failed: {e}");
                return 1;
            }
        }
        // wall: `aipbot probe` against a live server (connections, reports)
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "probe: {n} connection(s) to {addr} in {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    let end = t0 + Duration::from_secs(secs);
    // wall: `aipbot probe` against a live server (connections, reports)
    let mut next_report = Instant::now() + Duration::from_secs(30);
    let (mut cpu_online, mut t_online) = (None, None);
    // wall: `aipbot probe` against a live server (connections, reports)
    while Instant::now() < end {
        for (nm, c, closed, play) in conns.iter_mut() {
            while let Ok(m) = c.rx.try_recv() {
                match m {
                    Incoming::Bad {
                        state, id, error, ..
                    } => eprintln!("{nm}: undecodable {state:?} packet {id:#x}: {error}"),
                    Incoming::Closed(r) => {
                        eprintln!("{nm}: closed: {r}");
                        *closed = Some(r);
                    }
                    Incoming::State(aipbot::proto::State::Play) => *play = true,
                    _ => {}
                }
            }
        }
        let online = conns.iter().filter(|c| c.3 && c.2.is_none()).count();
        if cpu_online.is_none() && online == n {
            cpu_online = Some(usage().1);
            // wall: `aipbot probe` against a live server (connections, reports)
            t_online = Some(Instant::now());
            println!(
                "probe: all {n} in play after {:.1} s",
                t0.elapsed().as_secs_f64()
            );
        }
        // wall: `aipbot probe` against a live server (connections, reports)
        if Instant::now() >= next_report {
            let (rss, cpu) = usage();
            println!(
                "probe: t={:.0}s online={online}/{n} rss={rss} kB cpu={cpu:.2} s",
                t0.elapsed().as_secs_f64()
            );
            next_report += Duration::from_secs(30);
        }
        // wall: `aipbot probe` against a live server (connections, reports)
        std::thread::sleep(Duration::from_millis(50));
    }
    let (rss1, cpu1) = usage();
    let online = conns.iter().filter(|c| c.3 && c.2.is_none()).count();
    let mut total = Stats::default();
    for (_, c, _, _) in &conns {
        let s = c.stats();
        total.frames_in += s.frames_in;
        total.bad += s.bad;
        total.bytes_in += s.bytes_in;
        total.bytes_out += s.bytes_out;
        for (k, v) in s.inbound {
            let e = total.inbound.entry(k).or_default();
            *e = (e.0 + v.0, e.1 + v.1, e.2 + v.2);
        }
        for (k, v) in s.outbound {
            let e = total.outbound.entry(k).or_default();
            *e = (e.0 + v.0, e.1 + v.1, e.2 + v.2);
        }
    }
    for (title, m) in [("in", &total.inbound), ("out", &total.outbound)] {
        let sorted: BTreeMap<_, _> = m.iter().collect();
        println!(
            "{title}: {:<36} {:>9} {:>12} {:>12}",
            "packet", "count", "wire bytes", "body bytes"
        );
        for (k, v) in sorted {
            println!("{title}: {k:<36} {:>9} {:>12} {:>12}", v.0, v.1, v.2);
        }
    }
    let steady = match (cpu_online, t_online) {
        (Some(c), Some(t)) => format!(
            "{:.3} cpu-s/s over {:.0} s in play",
            (cpu1 - c) / t.elapsed().as_secs_f64().max(1e-9),
            t.elapsed().as_secs_f64()
        ),
        _ => "never all in play".into(),
    };
    println!(
        "probe: done after {:.1} s: {online}/{n} online at the end, frames in {} (undecodable {}), bytes in {} out {}, rss {rss0} -> {rss1} kB ({:.0} kB/conn), cpu {:.2} s total, steady {steady}",
        t0.elapsed().as_secs_f64(),
        total.frames_in,
        total.bad,
        total.bytes_in,
        total.bytes_out,
        (rss1 as f64 - rss0 as f64) / n as f64,
        cpu1 - cpu0
    );
    for (_, c, _, _) in conns.iter_mut() {
        c.close();
    }
    println!("probe: disconnected");
    if online == n {
        0
    } else {
        1
    }
}
