//! L3 parity of rust/aipbot/src/build/job.rs with src/build/job.js (docs/proposed/bot-rust/build-crews.md): the op sequences of
//! scripts/bot/build_job_fixtures.js (surveys, claims, claimNext, reports, the world changing, temporary blocks, orphans, wrap-up, stock,
//! floods, readiness, leftovers, reopen) replayed through `BuildJob` with the same seams the JS side faked (world, feet, View, the click
//! search, getBack, the survey's recorded output); every op's result, the job's state lines (as FNV-1a digests) and its log lines compared.

#![allow(clippy::manual_is_multiple_of, clippy::type_complexity)]

mod work_common;

use aipbot::build::job::{
    self, BuildJob, Claim, Claimed, Done, JobBot, OBlock, Over, Prev, Stance, StanceView,
    SurveyOut, VKind, Way,
};
use aipbot::build::ledger::Cell as C3;
use aipbot::build::state::St;
use aipbot::build::target::Target;
use aipbot::build::task::{key, Fix, Kind, Task};
use aipbot::proto::json::Json;
use aipbot::work::jobs::litematic;
use aipbot::work::js;
use aipbot::work::ordmap::OrdMap;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use work_common::{fixture, s};

type World = HashMap<C3, Option<St>>;

fn h(a: &[i32]) -> u32 {
    let mut h: u32 = 0x9e37_79b1;
    for &v in a {
        h = (h ^ v as u32).wrapping_mul(0x85eb_ca6b);
        h ^= h >> 13;
    }
    h
}
fn str_h(s: &str) -> i32 {
    let mut h: i32 = 7;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as i32);
    }
    h
}
fn fnv(line: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in line.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}
fn air(n: &str) -> bool {
    matches!(n, "air" | "cave_air" | "void_air")
}
fn st_of(j: &Json) -> St {
    St::new(
        &s(j.at(0)),
        j.at(1)
            .items()
            .iter()
            .map(|e| (s(e.at(0)), s(e.at(1))))
            .collect(),
    )
}
fn n(j: &Json) -> i32 {
    j.num().unwrap_or(0.0) as i32
}
fn c3(j: &Json) -> C3 {
    (n(j.at(0)), n(j.at(1)), n(j.at(2)))
}

struct Fake {
    name: String,
    feet: C3,
    w: Rc<RefCell<World>>,
    sv: Rc<RefCell<VecDeque<SurveyOut>>>,
}

struct FView {
    w: Rc<RefCell<World>>,
}
impl FView {
    fn v(&self, x: i32, y: i32, z: i32) -> Option<Option<St>> {
        self.w.borrow().get(&(x, y, z)).cloned()
    }
}
fn kind_of(v: &Option<Option<St>>) -> VKind {
    match v {
        Some(None) => VKind::Unknown,
        None => VKind::Free,
        Some(Some(s)) if air(&s.name) || s.name == "short_grass" => VKind::Free,
        Some(Some(s)) if s.name == "water" => VKind::Water,
        Some(Some(s)) if s.name == "lava" => VKind::Avoid,
        _ => VKind::Solid,
    }
}
impl StanceView for FView {
    fn kind(&mut self, x: i32, y: i32, z: i32) -> VKind {
        kind_of(&self.v(x, y, z))
    }
    fn stands(&mut self, x: i32, y: i32, z: i32) -> bool {
        let v = self.v(x, y, z);
        kind_of(&v) == VKind::Solid
            && !v.flatten().is_some_and(|s| {
                s.name.ends_with("hopper")
                    || s.name.ends_with("_slab")
                    || s.name.ends_with("_trapdoor")
            })
    }
    fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool {
        match self.v(x, y, z) {
            Some(None) => false,
            None => true,
            Some(Some(s)) => air(&s.name) || s.name == "water" || s.name == "short_grass",
        }
    }
    fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool {
        for dy in -2..=3 {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    if dx.abs() + dz.abs() > 2 {
                        continue;
                    }
                    if self
                        .v(x + dx, y + dy, z + dz)
                        .flatten()
                        .is_some_and(|s| s.name == "lava")
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool {
        let v = self.v(x, y, z);
        kind_of(&v) == VKind::Solid
            && !v
                .flatten()
                .is_some_and(|s| s.name == "bedrock" || s.name.ends_with("chest"))
    }
    fn raw_name(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        match self.v(x, y, z) {
            Some(None) => None,
            None => Some("air".into()),
            Some(Some(s)) => Some(s.name),
        }
    }
}

fn solid_b(b: &Option<OBlock>) -> bool {
    b.as_ref()
        .is_some_and(|b| !air(&b.name) && b.name != "water" && b.name != "lava")
}

impl JobBot for Fake {
    type Way = (u32, Option<[i32; 2]>);
    type Click = u32;
    fn username(&self) -> String {
        self.name.clone()
    }
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
        match self.w.borrow().get(&(x, y, z)) {
            None => Some(St::new("air", Vec::new())),
            Some(None) => None,
            Some(Some(s)) => Some(s.clone()),
        }
    }
    fn feet(&mut self) -> C3 {
        self.feet
    }
    fn block(&mut self, over: &Over, x: i32, y: i32, z: i32) -> Option<OBlock> {
        if let Some(b) = over.get(&(x, y, z)) {
            return Some(b.clone());
        }
        match self.w.borrow().get(&(x, y, z)) {
            Some(None) => None,
            None => Some(OBlock::air()),
            Some(Some(s)) if air(&s.name) => Some(OBlock::air()),
            Some(Some(s)) => Some(OBlock {
                name: s.name.clone(),
                props: s.props.clone(),
                shapes: vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            }),
        }
    }
    fn way(
        &mut self,
        over: &Over,
        tk: &Task,
        _want: &St,
        item: &str,
        f: Stance,
        no_under: bool,
    ) -> Option<Self::Way> {
        let lean = f.lean.map_or(0, |l| 1 + (l[0] + 1) * 3 + (l[1] + 1));
        let hh = h(&[
            tk.x,
            tk.y,
            tk.z,
            f.x,
            f.y,
            f.z,
            lean,
            no_under as i32,
            str_h(item),
        ]);
        self.block(over, tk.x, tk.y, tk.z)?;
        let sup = solid_b(&self.block(over, tk.x, tk.y - 1, tk.z));
        if hh % 4 == 0 && !sup {
            return None;
        }
        Some((hh % 1000, f.lean))
    }
    fn clickable(&mut self, over: &Over, at: C3, f: Stance, up_only: bool) -> Option<u32> {
        let hh = h(&[at.0, at.1, at.2, f.x, f.y, f.z, if up_only { 7 } else { 0 }]);
        if self.block(over, at.0, at.1, at.2).is_none() || hh % 5 == 0 {
            return None;
        }
        Some(hh % 1000)
    }
    fn get_back(&mut self, block: &str, item: &str) -> Result<(), String> {
        if h(&[str_h(&self.name), str_h(block), str_h(item)]) % 3 != 0 {
            Ok(())
        } else {
            Err("needs Silk Touch".into())
        }
    }
    fn crew_get_back(&mut self, _block: &str, _item: &str) -> Vec<String> {
        // (the JS fake bot has no `entity`: `b && b.entity && ...` is false for the whole crew)
        Vec::new()
    }
    fn survey(&mut self, _t: &Target) -> SurveyOut {
        self.sv.borrow_mut().pop_front().unwrap_or_default()
    }
    fn view<'a>(&'a mut self, _f: &'a aipbot::build::facts::JobFacts) -> Box<dyn StanceView + 'a> {
        Box::new(FView { w: self.w.clone() })
    }
}

fn task_of(j: &Json) -> Task {
    let mut t = Task::new(
        s(j.at(0)),
        Kind::parse(&s(j.at(1))).unwrap_or(Kind::Clear),
        j.at(2).num().unwrap_or(-1.0) as i64,
        [n(j.at(3)), n(j.at(4)), n(j.at(5))],
    );
    if !j.at(6).is_null() {
        t.want = Some(st_of(j.at(6)));
    }
    t.wrong = j.at(7).bool().unwrap_or(false);
    if !j.at(8).is_null() {
        let f = j.at(8);
        let look = f.at(1);
        t.fix = Some(Fix {
            clicks: f.at(0).num().unwrap_or(f64::NAN),
            look_h: if look.is_null() {
                None
            } else if look.str() == Some("u") {
                Some(None)
            } else {
                Some(Some(s(look)))
            },
        });
    }
    let p = j.at(9).num().unwrap_or(-1.0);
    t.portal = if p >= 0.0 { Some(p as usize) } else { None };
    t.waterlogged = j.at(10).bool().unwrap_or(false);
    t
}
fn survey_of(j: &Json, hpal: &[St]) -> SurveyOut {
    SurveyOut {
        tasks: j.get("tasks").items().iter().map(task_of).collect(),
        kept: j.get("kept").items().iter().map(task_of).collect(),
        unknown: n(j.get("unknown")) as usize,
        right: n(j.get("right")) as usize,
        dynamic: n(j.get("dynamic")) as usize,
        phased: n(j.get("phased")) as usize,
        have: j
            .get("have")
            .items()
            .iter()
            .flat_map(|r| {
                let i = r.at(0).num().unwrap_or(-1.0);
                let v = if i < 0.0 {
                    None
                } else {
                    hpal.get(i as usize).cloned()
                };
                std::iter::repeat_n(v, r.at(1).num().unwrap_or(0.0) as usize)
            })
            .collect(),
    }
}

fn num(v: f64) -> String {
    js::num_str(v)
}
fn opt_num(v: Option<f64>) -> String {
    v.map_or("0".into(), num)
}
fn b01(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

fn state(j: &BuildJob) -> Vec<String> {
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

fn way_str(w: &Way<(u32, Option<[i32; 2]>), u32>) -> String {
    match w {
        Way::Descend => "D".into(),
        Way::Pour => "T".into(),
        Way::Light { light, click } => format!("L{}c{click}", key(light.0, light.1, light.2)),
        Way::Fix(c) | Way::Contents(c) => format!("C{c}"),
        Way::Ways((id, lean)) => format!(
            "W{id}{}",
            lean.map_or(String::new(), |l| format!("l{}_{}", l[0], l[1]))
        ),
        Way::Dig(c) => format!("D{c}"),
    }
}
type Cl = Claim<(u32, Option<[i32; 2]>), u32>;
fn claim_json(c: &Option<Cl>) -> Json {
    match c {
        None => Json::Null,
        Some(Claim::Need(need)) => Json::Obj(vec![(
            "need".into(),
            Json::Arr(
                need.iter()
                    .map(|(k, v)| Json::Arr(vec![Json::Str(k.clone()), Json::Num(*v)]))
                    .collect(),
            ),
        )]),
        Some(Claim::MoveOff) => Json::Obj(vec![("moveOff".into(), Json::Bool(true))]),
        Some(Claim::Work {
            station,
            tasks,
            run,
        }) => Json::Obj(vec![
            (
                "station".into(),
                Json::Arr(vec![
                    Json::Num(station.0 as f64),
                    Json::Num(station.1 as f64),
                    Json::Num(station.2 as f64),
                ]),
            ),
            (
                "run".into(),
                run.map_or(Json::Null, |r| {
                    Json::Arr(vec![Json::Num(r[0] as f64), Json::Num(r[1] as f64)])
                }),
            ),
            (
                "tasks".into(),
                Json::Arr(
                    tasks
                        .iter()
                        .map(|t| {
                            Json::Arr(vec![
                                Json::Str(t.tk.k.clone()),
                                Json::Str(t.tk.kind.name().into()),
                                Json::Str(if t.descend() {
                                    "D".into()
                                } else {
                                    way_str(&t.way)
                                }),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    }
}

fn same(a: &Json, b: &Json) -> bool {
    a.same(b)
}

#[test]
fn build_job_matches_js() {
    let fx = fixture("build_job.json.gz");
    let mut bad: Vec<String> = Vec::new();
    let (mut nops, mut nscn) = (0usize, 0usize);
    for scn in fx.get("scenarios").items() {
        nscn += 1;
        let file = s(scn.get("file"));
        let buf = std::fs::read(format!(
            "{}/tests/fixtures/litematic/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("litematic");
        let parsed = litematic::parse(&buf).expect("parse");
        let pl = litematic::Placement {
            pos: [100, 64, -200],
            rotation: s(scn.get("rotation")),
            mirror: "NONE".into(),
            sub_regions: 0,
        };
        let (bp, origin, _) = litematic::place(&parsed, &pl, true).expect("place");
        let t = Arc::new(Target::new(&bp, origin).expect("target"));
        let pal: Vec<St> = scn.get("palette").items().iter().map(st_of).collect();
        let hpal: Vec<St> = scn.get("hpal").items().iter().map(st_of).collect();
        let w: Rc<RefCell<World>> = Rc::new(RefCell::new(HashMap::new()));
        for c in scn.get("world").items() {
            let i = c.at(3).num().unwrap_or(-1.0);
            w.borrow_mut().insert(
                c3(c),
                if i < 0.0 {
                    None
                } else {
                    pal.get(i as usize).cloned()
                },
            );
        }
        let svq: Rc<RefCell<VecDeque<SurveyOut>>> = Rc::new(RefCell::new(
            scn.get("surveys")
                .items()
                .iter()
                .map(|j| survey_of(j, &hpal))
                .collect(),
        ));
        let ops = scn.get("ops").items();
        let t0 = ops.first().and_then(|o| o.get("t").num()).unwrap_or(0.0);
        let clock = Arc::new(Mutex::new(t0));
        let ck = clock.clone();
        let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let lg = logs.clone();
        let mut job = BuildJob::new(
            t.clone(),
            Arc::new(move || *ck.lock().unwrap()),
            Arc::new(move |m: &str| lg.lock().unwrap().push(m.to_string())),
        );
        job.temp_only = vec!["pumpkin".into()];
        if !scn.get("avail").is_null() {
            let mut m = OrdMap::new();
            for it in scn.get("avail").items() {
                m.set(s(it), ());
            }
            job.available = Some(m);
        }
        if !scn.get("tempItem").is_null() {
            job.temp_item = Some(s(scn.get("tempItem")));
        }
        job.own_block = scn.get("ownBlock").bool().unwrap_or(false);
        job.pit_rounds = scn.get("pitRounds").num().unwrap_or(0.0) as u32;
        let mut bots: Vec<Fake> = Vec::new();
        let mut packs: Vec<HashMap<String, f64>> = Vec::new();
        let mut last: Vec<Option<Cl>> = Vec::new();
        for b in scn.get("bots").items() {
            bots.push(Fake {
                name: s(b.get("name")),
                feet: c3(b.get("feet")),
                w: w.clone(),
                sv: svq.clone(),
            });
            packs.push(
                b.get("pack")
                    .items()
                    .iter()
                    .map(|e| (s(e.at(0)), e.at(1).num().unwrap_or(0.0)))
                    .collect(),
            );
            last.push(None);
        }
        let set_w = |w: &Rc<RefCell<World>>, c: &Json| {
            let cell = c3(c);
            let name = s(c.at(3));
            if name == "air" {
                w.borrow_mut().remove(&cell);
            } else {
                w.borrow_mut().insert(
                    cell,
                    Some(St::new(
                        &name,
                        c.at(4)
                            .items()
                            .iter()
                            .map(|e| (s(e.at(0)), s(e.at(1))))
                            .collect(),
                    )),
                );
            }
            (cell, name)
        };
        for (oi, op) in ops.iter().enumerate() {
            nops += 1;
            let name_op = s(op.get("op"));
            let tnow = op.get("t").num().unwrap_or(0.0);
            *clock.lock().unwrap() = tnow;
            let a = op.get("args");
            let bi = a.get("bot").num().unwrap_or(0.0) as usize;
            let label = format!("{file} {} #{oi} {name_op}", s(scn.get("rotation")));
            let mut out = Json::Null;
            match name_op.as_str() {
                "survey" => {
                    let before = svq.borrow().len();
                    let why = format!("{}: start", bots[bi].name);
                    job.resurvey(&mut bots[bi], &why);
                    out = Json::Obj(vec![(
                        "sv".into(),
                        Json::Num((before - svq.borrow().len()) as f64),
                    )]);
                }
                "tick" => {}
                "claim" => {
                    let skip: HashSet<String> = a.get("skip").items().iter().map(s).collect();
                    let pk = packs[bi].clone();
                    let name = bots[bi].name.clone();
                    let cr = job.claim(
                        &mut bots[bi],
                        &name,
                        tnow,
                        &|it| pk.get(it).copied().unwrap_or(0.0),
                        &|it| skip.contains(it),
                    );
                    out = claim_json(&cr);
                    if let Some(Claim::Work { station, .. }) = &cr {
                        bots[bi].feet = *station;
                    }
                    last[bi] = if matches!(cr, Some(Claim::Work { .. })) {
                        cr
                    } else {
                        None
                    };
                }
                "claimNext" => {
                    let prev = match &last[bi] {
                        Some(Claim::Work {
                            station,
                            tasks,
                            run,
                        }) => {
                            let placed: Vec<C3> = tasks
                                .iter()
                                .filter(|t| t.tk.kind == Kind::Place)
                                .map(|t| (t.tk.x, t.tk.y, t.tk.z))
                                .collect();
                            if placed.is_empty() {
                                None
                            } else {
                                Some(Prev {
                                    station: *station,
                                    placed,
                                    dir: *run,
                                })
                            }
                        }
                        _ => None,
                    };
                    let pk = packs[bi].clone();
                    let name = bots[bi].name.clone();
                    let cr = match &prev {
                        Some(p) => job.claim_next(
                            &mut bots[bi],
                            &name,
                            p,
                            &|it| pk.get(it).copied().unwrap_or(0.0),
                            tnow,
                        ),
                        None => None,
                    };
                    if a.get("prev").is_null() != prev.is_none() {
                        bad.push(format!(
                            "{label}: prev differs (js {}, rust {})",
                            a.get("prev"),
                            prev.is_some()
                        ));
                    }
                    out = claim_json(&cr);
                    if let Some(Claim::Work { station, .. }) = &cr {
                        bots[bi].feet = *station;
                        last[bi] = cr;
                    }
                }
                "report" => {
                    let res = a.get("res").items();
                    let tasks: Vec<Claimed<(u32, Option<[i32; 2]>), u32>> = match &last[bi] {
                        Some(Claim::Work { tasks, .. }) => tasks.clone(),
                        _ => Vec::new(),
                    };
                    if tasks.len() != res.len() {
                        bad.push(format!(
                            "{label}: the claim to report has {} tasks in Rust, {} in JS",
                            tasks.len(),
                            res.len()
                        ));
                    }
                    let mut done = Vec::new();
                    for (r, t) in res.iter().zip(tasks.iter()) {
                        if s(r.at(0)) != t.tk.k {
                            bad.push(format!("{label}: report task {} vs {}", s(r.at(0)), t.tk.k));
                        }
                        done.push(Done {
                            tk: t.tk.clone(),
                            ok: r.at(1).bool().unwrap_or(false),
                            why: if r.at(2).is_null() {
                                None
                            } else {
                                Some(s(r.at(2)))
                            },
                        });
                    }
                    for c in a.get("changed").items() {
                        set_w(&w, c);
                    }
                    let name = bots[bi].name.clone();
                    job.report(&name, &done, tnow);
                    last[bi] = None;
                }
                "world" => {
                    for c in a.get("changed").items() {
                        let (cell, name) = set_w(&w, c);
                        if job.f.ledger.size() > 0 {
                            job.f.ledger.observe(cell, &name);
                        }
                    }
                }
                "temp" => {
                    let c = c3(a.get("c"));
                    let name = bots[bi].name.clone();
                    job.add_temp(c, &s(a.get("how")), &name, Some("pumpkin"));
                    if a.get("placed").bool() == Some(true) {
                        w.borrow_mut()
                            .insert(c, Some(St::new("pumpkin", Vec::new())));
                        job.f.ledger.observe(c, "pumpkin");
                    }
                    if a.get("rel").bool() == Some(true) {
                        job.f.ledger.release(&name, None, "step done");
                    }
                }
                "dropTemp" => {
                    let c = c3(a.get("c"));
                    w.borrow_mut().remove(&c);
                    job.drop_temp(c);
                }
                "exhausted" => {
                    let ex = job.exhausted();
                    let mut sv = 0;
                    if ex {
                        let before = svq.borrow().len();
                        let why = format!("{}: stage {} done", bots[bi].name, job.stage.name());
                        job.resurvey(&mut bots[bi], &why);
                        sv = before - svq.borrow().len();
                    }
                    out = Json::Obj(vec![
                        ("ex".into(), Json::Bool(ex)),
                        ("sv".into(), Json::Num(sv as f64)),
                    ]);
                }
                "orphan" => {
                    let name = bots[bi].name.clone();
                    let k = job.orphan_of(&name, &s(a.get("why")));
                    out = Json::Obj(vec![("n".into(), Json::Num(k as f64))]);
                }
                "wrapUp" => job.wrap_up(),
                "stock" => {
                    let mut o = OrdMap::new();
                    for it in a.get("out").items() {
                        o.set(s(it), ());
                    }
                    let (p, b) = job.stock(&o);
                    out = Json::Obj(vec![
                        ("parked".into(), Json::Num(p as f64)),
                        ("back".into(), Json::Num(b as f64)),
                    ]);
                }
                "flood" => {
                    let name = bots[bi].name.clone();
                    let f = bots[bi].feet;
                    let mut fl = job::Flood {
                        from: key(f.0, f.1, f.2),
                        at: tnow,
                        complete: a.get("complete").bool().unwrap_or(false),
                        ..Default::default()
                    };
                    for c in a.get("cost").items() {
                        fl.cost.insert(c3(c), c.at(3).num().unwrap_or(0.0));
                    }
                    for c in a.get("placed").items() {
                        fl.placed.insert(c3(c), c.at(3).num().unwrap_or(0.0));
                    }
                    job.floods.set(name.clone(), fl);
                    job.temps_of
                        .set(name.clone(), a.get("temps").num().unwrap_or(0.0));
                    job.mover_rules.insert(name);
                }
                "ready" => {
                    let tl: Vec<_> = job.tasks.values().take(60).cloned().collect();
                    let mut o = Vec::new();
                    for tr in tl {
                        let k = tr.get().k.clone();
                        let r = job.ready(&tr, &mut bots[bi], tnow, None, false);
                        let why = job.why_not(&tr, &mut bots[bi], tnow);
                        o.push(Json::Arr(vec![
                            Json::Str(k),
                            Json::Num(if r { 1.0 } else { 0.0 }),
                            Json::Str(why),
                        ]));
                    }
                    out = Json::Arr(o);
                }
                "leftover" => {
                    let lo = job.leftover(Some(&mut bots[bi]));
                    out = Json::Obj(vec![
                        ("n".into(), Json::Num(lo.n as f64)),
                        (
                            "byWhy".into(),
                            Json::Arr(
                                lo.by_why
                                    .iter()
                                    .map(|(k, v)| {
                                        Json::Arr(vec![Json::Str(k.clone()), Json::Num(*v)])
                                    })
                                    .collect(),
                            ),
                        ),
                        (
                            "cells".into(),
                            Json::Arr(lo.cells.into_iter().take(80).collect()),
                        ),
                    ]);
                }
                "reopen" => {
                    let ok = job.reopen(c3(a.get("c")), &s(a.get("name")));
                    out = Json::Obj(vec![("ok".into(), Json::Bool(ok))]);
                }
                other => bad.push(format!("{label}: unknown op {other}")),
            }
            if !same(&out, op.get("out")) {
                bad.push(format!(
                    "{label}: out\n   js   {}\n   rust {}",
                    head(&op.get("out").to_string()),
                    head(&out.to_string())
                ));
            }
            let st = state(&job);
            let want = op.get("state").items();
            for (i, line) in st.iter().enumerate() {
                let wd = want.get(i).map(s).unwrap_or_default();
                if fnv(line) != wd {
                    let js0 = if i == 0 {
                        format!(" (js: {})", s(op.get("stage")))
                    } else {
                        String::new()
                    };
                    bad.push(format!(
                        "{label}: state line {i} differs{js0}: rust {}",
                        head(line)
                    ));
                }
            }
            let got: Vec<String> = std::mem::take(&mut *logs.lock().unwrap());
            let wl: Vec<String> = op.get("logs").items().iter().map(s).collect();
            if got != wl {
                bad.push(format!(
                    "{label}: logs\n   js   {:?}\n   rust {:?}",
                    wl, got
                ));
            }
            if bad.len() > 40 {
                break;
            }
        }
        if bad.len() > 40 {
            break;
        }
    }
    eprintln!(
        "build_job_l3: {nscn} scenarios, {nops} ops, {} differences",
        bad.len()
    );
    if !bad.is_empty() {
        panic!(
            "{} differences (first {}):\n{}",
            bad.len(),
            bad.len().min(40),
            bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}

fn head(s: &str) -> String {
    s.chars().take(600).collect()
}
