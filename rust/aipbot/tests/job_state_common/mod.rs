#![allow(dead_code)]
//! The build job's state as the L3 and the crew L4 compare it: 21 lines (job_fixtures.js `state(job)`), each as FNV-1a 32 of its UTF-8.

use aipbot::build::job::BuildJob;
use aipbot::build::ledger::Cell as C3;
use aipbot::build::task::key;
use aipbot::proto::json::Json;
use aipbot::work::js;

pub fn fnv(line: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in line.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

pub fn num(v: f64) -> String {
    js::num_str(v)
}
pub fn opt_num(v: Option<f64>) -> String {
    v.map_or("0".into(), num)
}
pub fn b01(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

pub fn state(j: &BuildJob) -> Vec<String> {
    let mut l = Vec::new();
    l.push(
        [
            "stage".to_string(),
            j.stage.name().into(),
            num(j.frontier),
            num(j.frontier_max),
            num(j.clear_top),
            b01(j.relaxed).into(),
            num(j.stall_since),
            num(j.win_boost),
            b01(j.done).into(),
            j.rounds.to_string(),
            j.temp_rounds.to_string(),
            b01(j.endgame).into(),
            b01(j.wrapping).into(),
            b01(j.poured_once).into(),
            b01(j.fluid_left).into(),
            j.pit_rounds.to_string(),
            j.nothing_why.clone().unwrap_or_default(),
            num(j.settle_at),
            num(j.ok_at),
        ]
        .join("|"),
    );
    let tl: Vec<String> = j
        .tasks
        .values()
        .map(|t| {
            let t = t.get();
            [
                t.k.clone(),
                t.kind.name().into(),
                t.i.to_string(),
                t.after.map_or(String::new(), |a| a.name().into()),
                t.wait_for.clone().unwrap_or_default(),
                t.stage_as.map_or(String::new(), |a| a.name().into()),
                b01(t.convert).into(),
                opt_num(t.low_since),
                t.dig_by.as_ref().map_or(String::new(), |d| d.join("+")),
                t.loses.clone().unwrap_or_default(),
                t.for_.clone().unwrap_or_default(),
                t.unblock.clone().unwrap_or_default(),
            ]
            .join(":")
        })
        .collect();
    l.push(format!("tasks {}", tl.join(" ")));
    let kv = |m: Vec<(String, String)>| {
        m.into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    l.push(format!(
        "claims {}",
        kv(j.claims
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    ));
    l.push(format!(
        "parked {}",
        kv(j.parked
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    ));
    l.push(format!(
        "cool {}",
        kv(j.cool.iter().map(|(k, v)| (k.clone(), num(*v))).collect())
    ));
    l.push(format!(
        "fails {}",
        kv(j.fails.iter().map(|(k, v)| (k.clone(), num(*v))).collect())
    ));
    l.push(format!(
        "noStance {}",
        kv(j.no_stance
            .iter()
            .map(|(k, v)| (k.clone(), num(*v)))
            .collect())
    ));
    l.push(format!(
        "skips {}",
        kv(j.skips.iter().map(|(k, v)| (k.clone(), num(*v))).collect())
    ));
    l.push(format!(
        "scaffoldFor {}",
        kv(j.scaffold_for
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    ));
    l.push(format!(
        "untemps {}",
        j.untemps
            .list()
            .iter()
            .map(|t| t.get().k.clone())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    l.push(format!(
        "buckets {}",
        j.buckets
            .iter()
            .map(|(k, v)| format!("{k}:{}", v.len()))
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let ck = |c: &C3| key(c.0, c.1, c.2);
    l.push(format!(
        "bots {}",
        j.bots
            .iter()
            .map(|(n, b)| format!(
                "{n}={}/{}",
                b.station.as_ref().map_or("-".into(), |s| ck(&s[0])),
                b.pos.as_ref().map_or("-".into(), ck)
            ))
            .collect::<Vec<_>>()
            .join(" ")
    ));
    l.push(format!(
        "parkedTk {}",
        kv(j.parked_tk
            .iter()
            .map(|(k, (t, at))| (k.clone(), format!("{}@{}", t.get().kind.name(), num(*at))))
            .collect())
    ));
    l.push(format!(
        "unblocks {}",
        kv(j.unblocks
            .iter()
            .map(|(k, v)| (k.clone(), v.clone().unwrap_or_else(|| "null".into())))
            .collect())
    ));
    l.push(format!(
        "lost {}",
        kv(j.lost.iter().map(|(k, v)| (k.clone(), num(*v))).collect())
    ));
    l.push(format!(
        "sector {} parts {}",
        kv(j.sector
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect()),
        j.parts.as_ref().map_or("-".into(), |p| p
            .0
            .iter()
            .map(|p| format!("{}..{}/{}..{}:{}", p.x0, p.x1, p.z0, p.z1, num(p.work)))
            .collect::<Vec<_>>()
            .join(" "))
    ));
    let le: Vec<String> =
        j.f.ledger
            .list(|_| true)
            .iter()
            .map(|e| {
                [
                    key(e.c.0, e.c.1, e.c.2),
                    e.state.name().into(),
                    e.by.to_string(),
                    e.how.to_string(),
                    e.item.to_string(),
                    e.released
                        .as_ref()
                        .map_or(String::new(), |m| m.why.to_string()),
                    e.orphan
                        .as_ref()
                        .map_or(String::new(), |m| m.why.to_string()),
                    e.keep.as_deref().unwrap_or("").to_string(),
                    b01(e.wet_ok).into(),
                    e.convert.as_deref().unwrap_or("").to_string(),
                ]
                .join(":")
            })
            .collect();
    l.push(format!("ledger {}", le.join(" ")));
    let t = &j.f.ledger.n;
    let mut lo: Vec<(String, Json)> = vec![
        ("intended".into(), Json::Num(t.intended)),
        ("placed".into(), Json::Num(t.placed)),
        ("never".into(), Json::Num(t.never)),
        ("removed".into(), Json::Num(t.removed)),
        ("replaced".into(), Json::Num(t.replaced)),
        ("released".into(), Json::Num(t.released)),
        ("orphaned".into(), Json::Num(t.orphaned)),
        ("kept".into(), Json::Num(t.kept)),
        (
            "failed".into(),
            Json::Obj(
                t.failed
                    .iter()
                    .map(|(k, v)| (k.clone(), Json::Num(*v)))
                    .collect(),
            ),
        ),
    ];
    if let Some(r) = t.restored {
        lo.push(("restored".into(), Json::Num(r)));
    }
    l.push(format!("lnum {}", Json::Obj(lo)));
    l.push(format!(
        "stats {}",
        Json::Obj(
            j.stats
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        )
    ));
    l.push(format!(
        "pocketed {} probes {}",
        j.pocketed.keys().cloned().collect::<Vec<_>>().join(" "),
        kv(j.probes
            .iter()
            .map(|(k, v)| (k.clone(), v.iter().map(ck).collect::<Vec<_>>().join("+")))
            .collect())
    ));
    l
}
