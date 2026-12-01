//! L3 parity of the body against its JS originals on generated cases (docs/proposed/bot-rust/act.md): src/build/fallguard.js (`held` and the
//! guard's edit of a physics step) and src/skills/body.js (frame sequences on a mock mineflayer bot with mineflayer's own helpers, every packet
//! serialized by minecraft-protocol 1.21.1). Fixtures: tests/fixtures/act_*.jsonl.gz, written by scripts/bot/act_fixtures.js.

use aipbot::act::fallguard::{self, FallGuard, Move};
use aipbot::act::inputs::{Cell, Ctx, Drop, Frame, Held, Inputs, Target};
use aipbot::act::{Body, Facts, GameMode};
use aipbot::data::{table_rows, Registry};
use aipbot::proto::json::Json;

fn parse(s: &str) -> Result<Json, String> {
    Json::parse(s).map_err(|e| format!("{e:?}"))
}
use aipcore::world::World;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn lines(name: &str) -> Vec<Json> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let raw = aipbot::zlib::gunzip(&std::fs::read(&p).expect("fixture")).expect("gunzip");
    String::from_utf8(raw)
        .expect("utf8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| parse(l).expect("json"))
        .collect()
}

fn f(j: &Json) -> f64 {
    j.float().unwrap_or(f64::NAN)
}
fn v3(j: &Json) -> [f64; 3] {
    [f(j.at(0)), f(j.at(1)), f(j.at(2))]
}
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// The generated world: listed cells, air elsewhere, some columns not loaded.
struct TW {
    cells: HashMap<(i32, i32, i32), u32>,
    unloaded: HashSet<(i32, i32)>,
}
impl TW {
    fn of(j: &Json) -> TW {
        TW {
            cells: j
                .get("cells")
                .items()
                .iter()
                .map(|c| {
                    (
                        (
                            c.at(0).int().unwrap_or(0) as i32,
                            c.at(1).int().unwrap_or(0) as i32,
                            c.at(2).int().unwrap_or(0) as i32,
                        ),
                        c.at(3).int().unwrap_or(0) as u32,
                    )
                })
                .collect(),
            unloaded: j
                .get("unloaded")
                .items()
                .iter()
                .map(|c| {
                    (
                        c.at(0).int().unwrap_or(0) as i32,
                        c.at(1).int().unwrap_or(0) as i32,
                    )
                })
                .collect(),
        }
    }
}
impl World for TW {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self.unloaded.contains(&(x, z)) {
            return None;
        }
        Some(self.cells.get(&(x, y, z)).copied().unwrap_or(0))
    }
}

#[test]
fn fall_guard_matches_js() {
    let reg = Registry::vanilla();
    let (mut held_n, mut steps_n, mut stops) = (0, 0, 0);
    for (ci, case) in lines("act_fallguard.jsonl.gz").iter().enumerate() {
        let mut w = TW::of(case.get("world"));
        for h in case.get("held").items() {
            let (x, y, z, d) = (f(h.at(0)), f(h.at(1)), f(h.at(2)), f(h.at(3)));
            let want = h.at(4).bool().unwrap_or(false);
            assert_eq!(
                fallguard::held(&reg, &mut w, x, y, z, d),
                want,
                "case {ci}: held({x}, {y}, {z}, {d})"
            );
            held_n += 1;
        }
        for s in case.get("steps").items() {
            let from = v3(s.get("from"));
            let mut pos = v3(s.get("to"));
            let mut vel = v3(s.get("vel"));
            let fl = s.get("flags");
            let mode = s.get("mode").str().unwrap_or("");
            let mut g = FallGuard {
                on: s.get("on").bool().unwrap_or(true),
                ..FallGuard::default()
            };
            if !s.get("allow").is_null() {
                g.allow = Some(
                    s.get("allow")
                        .items()
                        .iter()
                        .map(|e| {
                            let k = e.at(0).str().unwrap_or("0,0");
                            let (x, z) = k.split_once(',').unwrap_or(("0", "0"));
                            ((x.parse().unwrap_or(0), z.parse().unwrap_or(0)), f(e.at(1)))
                        })
                        .collect(),
                );
            }
            let stopped = g.check(
                &reg,
                &mut w,
                Move {
                    from,
                    pos: &mut pos,
                    vel: &mut vel,
                    in_water: fl.get("isInWater").bool().unwrap_or(false),
                    in_lava: fl.get("isInLava").bool().unwrap_or(false),
                    elytra_flying: fl.get("elytraFlying").bool().unwrap_or(false),
                    flying_mode: mode == "creative" || mode == "spectator",
                },
            );
            let (wp, wv) = (v3(s.get("pos")), v3(s.get("outVel")));
            assert!(
                (0..3).all(|i| same(pos[i], wp[i]) && same(vel[i], wv[i])),
                "case {ci} step {s:?}: rust pos {pos:?} vel {vel:?}"
            );
            assert_eq!(
                stopped as i64,
                s.get("stops").int().unwrap_or(-1),
                "case {ci}: stops of {s:?}"
            );
            stops += stopped as u32;
            steps_n += 1;
        }
    }
    eprintln!("fall guard: {held_n} held() and {steps_n} guarded steps equal to JS ({stops} of them held the body back)");
    assert!(stops > 10, "the cases exercise the guard");
}

fn frame_of(j: &Json) -> Frame {
    let b = |k: &str| j.get(k).bool().unwrap_or(false);
    let c = j.get("cell");
    Frame {
        forward: b("forward"),
        back: b("back"),
        left: b("left"),
        right: b("right"),
        jump: b("jump"),
        sprint: b("sprint"),
        sneak: b("sneak"),
        attack: b("attack"),
        use_: b("use"),
        yaw: j.get("yaw").float(),
        pitch: j.get("pitch").float(),
        hotbar: j.get("hotbar").int().map(|v| v as i32),
        drop: match j.get("drop").str() {
            Some("stack") => Some(Drop::Stack),
            Some(_) => Some(Drop::One),
            None => None,
        },
        swap: b("swap"),
        cell: if c.is_null() {
            None
        } else {
            let k = c.get("cursor");
            Some(Cell {
                x: c.get("x").int().unwrap_or(0) as i32,
                y: c.get("y").int().unwrap_or(0) as i32,
                z: c.get("z").int().unwrap_or(0) as i32,
                face: c.get("face").int().map(|v| v as i32),
                cursor: if k.is_null() {
                    None
                } else {
                    Some(v3(&Json::Arr(vec![
                        k.get("x").clone(),
                        k.get("y").clone(),
                        k.get("z").clone(),
                    ])))
                },
            })
        },
    }
}

#[test]
fn body_frames_match_js() {
    let reg = Registry::vanilla();
    let rows = table_rows(&reg);
    let table = rows.table().expect("table");
    let (mut frames, mut packets) = (0, 0);
    let mut kinds: HashMap<String, u32> = HashMap::new();
    for (ci, case) in lines("act_body.jsonl.gz").iter().enumerate() {
        let mut w = TW::of(case.get("world"));
        let st = case.get("start");
        let mut body = Body::new(&reg);
        body.entity_id = 7;
        body.entity.pos = v3(st.get("pos"));
        body.entity.yaw = f(st.get("yaw"));
        body.entity.pitch = f(st.get("pitch"));
        body.entity.on_ground = st.get("onGround").bool().unwrap_or(true);
        body.quick_bar_slot = Some(0);
        let mode = if st.get("mode").str() == Some("creative") {
            GameMode::Creative
        } else {
            GameMode::Survival
        };
        let names: Vec<String> = st
            .get("entities")
            .items()
            .iter()
            .map(|e| e.at(1).str().unwrap_or("").to_string())
            .collect();
        let targets: Vec<Target> = st
            .get("entities")
            .items()
            .iter()
            .zip(&names)
            .map(|(e, n)| Target {
                id: e.at(0).int().unwrap_or(0) as i32,
                name: n,
                pos: v3(e.at(2)),
                width: f(e.at(3)),
                height: f(e.at(4)),
            })
            .collect();
        let mut sorted = targets.clone();
        sorted.sort_by_key(|t| t.id);
        let facts = Facts {
            game_mode: mode,
            ..Facts::default()
        };
        let hb_names: Vec<Option<(String, f64)>> = case
            .get("hotbar")
            .items()
            .iter()
            .map(|h| h.at(0).str().map(|n| (n.to_string(), f(h.at(1)))))
            .collect();
        let mut hotbar: [Option<Held>; 9] = [None; 9];
        for (i, h) in hb_names.iter().enumerate().take(9) {
            hotbar[i] = h.as_ref().and_then(|(n, e)| {
                reg.item_id(n).map(|id| Held {
                    item: id,
                    efficiency: *e,
                })
            });
        }
        let mut counts = [0u32; 9];
        for (i, h) in hotbar.iter().enumerate() {
            counts[i] = if h.is_some() { 3 } else { 0 };
        }
        let mut offhand = None;
        let mut inp = Inputs::new();
        for (si, s) in case.get("steps").items().iter().enumerate() {
            let mut out = Vec::new();
            let mut inv = Vec::new();
            {
                let mut ctx = Ctx {
                    reg: &reg,
                    table: &table,
                    dig: &rows.dig,
                    world: &mut w,
                    entities: &sorted,
                    hotbar,
                    counts,
                    offhand,
                    helmet_aqua_affinity: false,
                    facts: &facts,
                    scale: 1.0,
                };
                if s.get("rel").bool() == Some(true) {
                    inp.release(&mut body, &mut ctx, &mut out, &mut inv);
                } else {
                    inp.apply(
                        &frame_of(s.get("frame")),
                        &mut body,
                        &mut ctx,
                        &mut out,
                        &mut inv,
                    );
                }
                (hotbar, counts, offhand) = (ctx.hotbar, ctx.counts, ctx.offhand);
            }
            let want: Vec<(String, Vec<u8>)> = s
                .get("packets")
                .items()
                .iter()
                .map(|p| {
                    (
                        p.at(0).str().unwrap_or("").to_string(),
                        p.at(1).tag_bytes().unwrap_or_default(),
                    )
                })
                .collect();
            let got: Vec<(String, Vec<u8>)> = out
                .iter()
                .map(|o| {
                    let mut b = Vec::new();
                    o.write(&mut b);
                    (o.name().to_string(), b)
                })
                .collect();
            assert_eq!(got, want, "case {ci} step {si}: frame {:?}", s.get("frame"));
            let a = s.get("after");
            assert!(
                same(body.entity.yaw, f(a.get("yaw")))
                    && same(body.entity.pitch, f(a.get("pitch"))),
                "case {ci} step {si}: look"
            );
            assert_eq!(
                body.quick_bar_slot.map(i64::from),
                a.get("slot").int(),
                "case {ci} step {si}: slot"
            );
            for (n, _) in &want {
                *kinds.entry(n.clone()).or_default() += 1;
            }
            packets += want.len();
            frames += 1;
            if !s.get("clear").is_null() {
                let c = s.get("clear");
                w.cells.insert(
                    (
                        c.at(0).int().unwrap_or(0) as i32,
                        c.at(1).int().unwrap_or(0) as i32,
                        c.at(2).int().unwrap_or(0) as i32,
                    ),
                    0,
                );
            }
        }
    }
    let mut k: Vec<_> = kinds.into_iter().collect();
    k.sort();
    eprintln!("body frames: {frames} frames, {packets} packets equal to JS byte for byte ({k:?})");
}
