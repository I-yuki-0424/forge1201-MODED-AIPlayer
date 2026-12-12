//! BENCH of the bot host's per-tick cost (docs/proposed/efficiency/unit-E1.md): the host_sim scenario (bots + the simulated server in
//! lockstep on the cached CI world, tests/host_sim.rs) with N bots for T ticks, its phases timed (`--prof`). Ignored: run with
//! `cargo test --release --test host_bench -- --ignored --nocapture` (needs AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE as host_sim).
//! Prints one line per case: `BENCH host_sim mode=M bots=N ticks=T ms_per_tick=.. bot_us_per_bot_tick=.. poll=.. step=.. brain=.. rest=..
//! exchange=.. srv_tick=.. deliver=.. pump=..` (phases in ms of the whole run; client_us adds the bots' decode, `pump`, to their passes).

use aipbot::host::sim::run_scenario;
use aipbot::proto::json::Json;

fn env() -> Option<(String, String, String)> {
    // the cached CI world: AIPBOT_SIM_WORLD, else under the data root (AIP_DATA); the capture: AIPBOT_SIM_CAPTURE, else the built-in one
    let w = forgeaip_sim::paths::fixture("AIPBOT_SIM_WORLD", "sim/worlds/1082013240725284109");
    let c = std::env::var("AIPBOT_SIM_CAPTURE").unwrap_or_else(|_| "builtin".into());
    let m = Json::parse(&std::fs::read_to_string(format!("{w}/meta.json")).ok()?).ok()?;
    let s = m.get("spawn");
    let spawn = format!("{},{},{}", s.at(0).num()?, s.at(1).num()?, s.at(2).num()?);
    (c == "builtin" || std::path::Path::new(&c).exists()).then(|| (format!("{w}/region"), spawn, c))
}

fn case(mode: &str, bots: usize, ticks: u64) {
    let Some((region, spawn, cap)) = env() else {
        eprintln!("host_bench: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    let a: Vec<String> = [
        "--regions",
        &region,
        "--spawn",
        &spawn,
        "--capture",
        &cap,
        "--addr",
        &format!("bench-{mode}-{bots}:25565"),
        "--bots",
        &bots.to_string(),
        "--ticks",
        &ticks.to_string(),
        "--mode",
        mode,
        "--prof",
        "--hash",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = run_scenario(&a).expect("scenario");
    // unit E5: a digest of every client's downstream hash (the bytes the bots received: equal before and after a change of the front end)
    let digest = format!("{}", r.get("hashes"))
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
        });
    println!("BENCH host_sim_digest mode={mode} digest={digest:016x}");
    let p = r.get("prof");
    let f = |k: &str| p.get(k).num().unwrap_or(0.0);
    let all_ticks = r.get("ticks").int().unwrap_or(1).max(1) as f64;
    let wall_ms = r.get("wallS").num().unwrap_or(0.0) * 1e3;
    let bot_ms = f("pollMs") + f("stepMs") + f("brainMs") + f("restMs");
    let bot_ticks = r.get("botSteps").int().unwrap_or(1).max(1) as f64;
    println!(
        "BENCH host_sim mode={mode} bots={bots} ticks={} ms_per_tick={:.3} bot_us_per_bot_tick={:.2} client_us_per_bot_tick={:.2} poll={:.1} step={:.1} brain={:.1} rest={:.1} exchange={:.1} srv_tick={:.1} deliver={:.1} pump={:.1} rss_kb_per_bot={:.0}",
        all_ticks,
        wall_ms / all_ticks,
        bot_ms * 1e3 / bot_ticks,
        (bot_ms + f("pumpMs")) * 1e3 / bot_ticks,
        f("pollMs"),
        f("stepMs"),
        f("brainMs"),
        f("restMs"),
        f("exchangeMs"),
        f("srvTickMs"),
        f("deliverMs"),
        f("pumpMs"),
        r.get("rssKbPerBot").num().unwrap_or(0.0),
    );
}

#[test]
#[ignore]
fn bench_host_sim() {
    // BENCH_MODE=walk runs one case (a profiler's run)
    let only = std::env::var("BENCH_MODE").ok();
    for (mode, bots, ticks) in [("idle", 50, 400), ("walk", 50, 400), ("cmds", 16, 600)] {
        if only.as_deref().is_some_and(|m| m != mode) {
            continue;
        }
        case(mode, bots, ticks);
    }
}

/// Idle CPU of the live scheduler: worker passes in one second with no bot (each pass is a wake-up of a worker thread).
#[test]
#[ignore]
fn bench_idle_workers() {
    let host = aipbot::host::sched::Host::new(4);
    std::thread::sleep(std::time::Duration::from_secs(1));
    let passes = host
        .metrics
        .passes
        .load(std::sync::atomic::Ordering::Relaxed);
    let t = std::time::Instant::now();
    host.stop();
    println!(
        "BENCH idle_workers workers=4 secs=1 passes={passes} stop_ms={:.2}",
        t.elapsed().as_secs_f64() * 1e3
    );
}
