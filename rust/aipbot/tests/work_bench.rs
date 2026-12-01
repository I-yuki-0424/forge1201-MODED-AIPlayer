//! Memory and speed of the work/build data model for the 8-bot iron farm (docs/proposed/bot-rust/work-data.md section 5). Ignored by default:
//!   scripts/bot/test.sh --release --test work_bench -- --ignored --nocapture --test-threads 1
//! JS: node --expose-gc scripts/bot/work_fixtures.js --mem (the same objects built by the JS originals).

use aipbot::build::facts::{BotFacts, CrewRules, JobFacts, MoverFacts};
use aipbot::build::ledger::TempLedger;
use aipbot::build::target::Target;
use aipbot::data::Registry;
use aipbot::work::jobs::litematic as L;
use aipbot::work::temps::{AddSpec, Temps};
use aipcore::crew::rule;
use aipcore::world::{NoRules, Rules, World};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse().ok()))
        })
        .unwrap_or(0)
}

struct Flat(u32);
impl World for Flat {
    fn state(&mut self, _: i32, y: i32, _: i32) -> Option<u32> {
        Some(if y < 64 { self.0 } else { 0 })
    }
}

#[test]
#[ignore]
fn iron_farm_state_memory_and_rule_speed() {
    let buf = std::fs::read(format!(
        "{}/tests/fixtures/litematic/iron-farm-34.litematic",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let reg = Registry::vanilla();
    // the ledger at a busy moment of the 8-bot build: 8 x 30 alive entries, 5000 ended (hist), and the service registry full (4000)
    let r2 = rss_kb();
    let mut l = TempLedger::new(Arc::new(|| 1000.0));
    for b in 0..8 {
        for k in 0..30 {
            let c = (b * 10, 64 + k, 0);
            l.intend(c, "pumpkin", "pillar", &format!("bot{b}"));
            l.observe(c, "pumpkin");
        }
    }
    for k in 0..5000 {
        let c = (1000 + k % 100, 64 + k / 100, 5);
        l.intend(c, "pumpkin", "bridge", "bot0");
        l.observe(c, "pumpkin");
        l.observe(c, "air");
    }
    let mut temps = Temps::new(Arc::new(|| 1000.0));
    for k in 0..4000 {
        temps.add(&AddSpec {
            dim: Some("overworld".into()),
            x: k as f64,
            y: 64.0,
            z: 0.0,
            item: Some("pumpkin".into()),
            kind: Some("pillar".into()),
            by: Some("bot1".into()),
            ..Default::default()
        });
    }
    let r3 = rss_kb();
    println!(
        "sizes: ledger Entry {} B, registry Rec {} B, Target {} B",
        std::mem::size_of::<aipbot::build::ledger::Entry>(),
        std::mem::size_of::<aipbot::work::temps::Rec>(),
        std::mem::size_of::<Target>()
    );
    println!(
        "ledger: {} alive + {} ended, estimate {} kB; service registry {} entries, estimate {} kB; RSS +{} kB for both",
        l.size(),
        l.hist.len(),
        l.bytes() / 1024,
        temps.size(),
        temps.bytes() / 1024,
        r3.saturating_sub(r2)
    );
    let r0 = rss_kb();
    let t0 = Instant::now();
    let parsed = L::parse(&buf).unwrap();
    let (bp, origin, _) = L::place(
        &parsed,
        &L::Placement {
            pos: [100, 64, -200],
            rotation: "NONE".into(),
            mirror: "NONE".into(),
            sub_regions: 0,
        },
        true,
    )
    .unwrap();
    let t = Arc::new(Target::new(&bp, origin).unwrap());
    let built = t0.elapsed();
    let t1 = Instant::now();
    let cycles = t.cycles().len();
    let m = aipbot::build::machine::machines(&t).machines.len();
    let lazy = t1.elapsed();
    drop(parsed);
    drop(bp);
    let r1 = rss_kb();
    println!(
        "target: {} cells, {} palette states, {} distinct recipes, {} cycles, {} machines; built {:.1} ms, cycles+machines {:.1} ms; RSS +{} kB, estimate {} kB",
        t.n,
        t.palette.len(),
        t.recipe_count(),
        cycles,
        m,
        built.as_secs_f64() * 1000.0,
        lazy.as_secs_f64() * 1000.0,
        r1.saturating_sub(r0),
        t.bytes() / 1024
    );
    // the planner's rule answers, now native (JS: one call from wasm into a JS closure each)
    let mut job = JobFacts::new(t.clone(), l);
    for k in 0..200 {
        job.claims
            .insert((100 + k % 30, 64 + k / 30, -200), "bot2".into());
        job.tasks
            .insert((100 + k % 30, 64 + k / 30, -200), "clear".into());
    }
    job.bots.insert("bot2".into(), vec![(110, 64, -195)]);
    let crew = [[105.5, 64.0, -195.5], [120.2, 70.0, -190.7]];
    let items = vec![
        ("pumpkin".to_string(), 64.0),
        ("smooth_stone".to_string(), 30.0),
    ];
    let mine = HashSet::new();
    let mover = MoverFacts::default();
    let stone = reg.block_by_name("stone").unwrap().default_state;
    let mut cr = CrewRules::new(
        &job,
        BotFacts {
            name: "bot1",
            pos: [104.5, 64.0, -196.5],
            crew: &crew,
            items: &items,
            mine: &mine,
            now: 1000.0,
        },
        &mover,
        &reg,
        Flat(stone),
        NoRules,
    );
    let kinds = [
        rule::CAN_DIG,
        rule::OWN_TEMP,
        rule::OCCUPIED,
        rule::OTHERS_MOVE,
        rule::COLUMN_BUSY,
        rule::BUILD_BLOCK,
        rule::TEMP_COST,
        rule::NO_TEMP,
        rule::DOOMED,
        rule::OTHERS_TEMP,
    ];
    let t2 = Instant::now();
    let mut n = 0u64;
    let mut sum = 0.0;
    for k in &kinds {
        for x in 90..130 {
            for y in 60..90 {
                for z in -215..-185 {
                    let v = cr.rule(*k, x, y, z);
                    if v.is_finite() {
                        sum += v;
                    }
                    n += 1;
                }
            }
        }
    }
    let dt = t2.elapsed().as_secs_f64();
    println!(
        "rule answers: {n} in {:.1} ms = {:.1} M/s (checksum {sum})",
        dt * 1000.0,
        n as f64 / dt / 1e6
    );
}
