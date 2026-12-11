//! Rust bots against the in-process simulator (docs/proposed/bot-rust/sim.md), on a cached world of the CI plan (scripts/sim/regions.sh) and
//! the captured 1.21.1 login (scripts/sim/capture.js), both mounted by scripts/bot/test.sh when present (AIPBOT_SIM_WORLD = the seed's
//! directory with region/ and meta.json, AIPBOT_SIM_CAPTURE = the capture file); skipped without them.
//!
//! - the service_e2e trials (4 bots: move_to 8 blocks out, mine the floor two further, through the router) pass, graded from serve;
//! - the same run twice gives byte-identical outbound packet streams of every bot (determinism);
//! - the same run at a capped pace (x200) gives the same streams as at full speed (nothing reads the wall clock).

use aipbot::host::sim::run_scenario;
use aipbot::proto::json::Json;

fn env() -> Option<(String, String, String)> {
    // the cached CI world: AIPBOT_SIM_WORLD, else under the data root (AIP_DATA); the capture: AIPBOT_SIM_CAPTURE, else the built-in one
    let w = forgeaip_sim::paths::fixture("AIPBOT_SIM_WORLD", "sim/worlds/1082013240725284109");
    let c = std::env::var("AIPBOT_SIM_CAPTURE").unwrap_or_else(|_| "builtin".into());
    let meta = std::fs::read_to_string(format!("{w}/meta.json")).ok()?;
    let m = Json::parse(&meta).ok()?;
    let s = m.get("spawn");
    let spawn = format!("{},{},{}", s.at(0).num()?, s.at(1).num()?, s.at(2).num()?);
    if !(c == "builtin" || std::path::Path::new(&c).exists()) {
        return None;
    }
    Some((format!("{w}/region"), spawn, c))
}

/// One scenario run. Runs are sequential on one address: the handshake carries it, so it is part of the bots' packets.
fn run(addr: &str, extra: &[&str]) -> Json {
    let (region, spawn, cap) = env().expect("world");
    let mut a: Vec<String> = [
        "--regions",
        &region,
        "--spawn",
        &spawn,
        "--capture",
        &cap,
        "--addr",
        addr,
        "--bots",
        "4",
        "--ticks",
        "600",
        "--mode",
        "cmds",
        "--hash",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.extend(extra.iter().map(|s| s.to_string()));
    run_scenario(&a).expect("scenario")
}

#[test]
fn trials_pass_and_runs_are_byte_identical() {
    if env().is_none() {
        eprintln!("host_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    }
    let a = run("sim-test:25565", &[]);
    assert_eq!(a.get("joined").int(), Some(4));
    assert_eq!(a.get("bad").int(), Some(0));
    for t in a.get("trials").items() {
        assert_eq!(t.get("moveOk").bool(), Some(true), "{t}");
        assert_eq!(t.get("mineOk").bool(), Some(true), "{t}");
        assert_eq!(t.get("air").bool(), Some(true), "{t}");
    }
    assert_eq!(a.get("trials").items().len(), 4);
    let b = run("sim-test:25565", &[]);
    assert_eq!(a.get("hashes"), b.get("hashes"));
    assert_eq!(a.get("ticks"), b.get("ticks"));
    let c = run("sim-test:25565", &["--speed", "200"]);
    assert_eq!(a.get("hashes"), c.get("hashes"));
    assert!(a
        .get("hashes")
        .items()
        .iter()
        .all(|h| h.get("packets").int().unwrap_or(0) > 20));
}

/// A wither summoned next to a bot: its boss bar (ClientboundBossEventPacket, the title as an NBT component) and everything the fight sends
/// (skulls, explosions, entity data, sounds) reach the bot as 1.21.1 packets, none refused by the codec.
#[test]
fn u15fam_wither_boss_bar_reaches_a_bot_without_bad_packets() {
    let Some((region, spawn, cap)) = env() else {
        eprintln!("host_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    let s: Vec<f64> = spawn.split(',').filter_map(|v| v.parse().ok()).collect();
    let cmd = format!(
        "summon minecraft:wither {} {} {}",
        s[0] + 3.0,
        s[1] + 4.0,
        s[2]
    );
    let a: Vec<String> = [
        "--regions",
        &region,
        "--spawn",
        &spawn,
        "--capture",
        &cap,
        "--addr",
        "sim-u15:25565",
        "--bots",
        "1",
        "--ticks",
        "200",
        "--mode",
        "idle",
        "--cmd",
        &cmd,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = run_scenario(&a).expect("scenario");
    assert_eq!(r.get("joined").int(), Some(1));
    assert_eq!(r.get("bad").int(), Some(0), "{r}");
    assert!(
        r.get("sent").get("boss_bar").int().unwrap_or(0) >= 1,
        "{}",
        r.get("sent")
    );
}
