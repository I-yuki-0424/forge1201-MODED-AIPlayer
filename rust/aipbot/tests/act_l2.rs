//! L2 parity of the body on the real-server corpus (docs/proposed/bot-rust/act.md, corpus format: docs/proposed/bot-rust/corpus.md).
//!
//! Each FORMAT 2+ connection file is replayed in order: its `in` packets go to the world store (chunks, block changes) and to the body
//! (teleports, the bot's velocity, explosions, health, respawn, held slot), its facts (attributes, effects, food, game mode) are tracked as
//! mineflayer tracks them; at each `tick` the recorded controls and look are the input of that tick, the body ticks, and its state must
//! equal the recorded one exactly (position, velocity bit for bit, -0 included; onGround, in water / lava, collision flags). The packets
//! the body writes (movement packets, teleport_confirm, sprint / sneak entity_action, the respawn request; FORMAT 3: every packet of the
//! body's frames) must equal the recorded `out` packets byte for byte and in order.
//!
//! FORMAT 2 has no input events: key changes are taken from consecutive ticks' controls (in body.js order), a look change as a forced
//! look to the recorded angles, and the clock of mineflayer's one-second update from the recorded times (exact for the ticks that sent a
//! position, which the next packet's `time` reveals; estimated between them, and counted as `clock-ambiguous` within 2 ms of the edge).
//! FORMAT 3 records the inputs themselves (`ctl`, `look`, `frame`, the tick's `now`), see corpus.md.
//!
//! Reads AIPBOT_CORPUS (scripts/bot/test.sh mounts the corpus at /corpus); skips when absent. AIPBOT_L2_RUNS=a,b limits the runs (substring
//! of the run directory); AIPBOT_L2_REPORT=path writes the per-file report there too.

use aipbot::act::facts::{Attr, Modifier};
use aipbot::act::{Body, Clock, Facts, FallGuard, GameMode, Out, KEYS};
use aipbot::data::{table_rows, Registry};
use aipbot::proto::v767::{play_c, V767};
use aipbot::proto::{Dir, Protocol, State};
use aipbot::rec::corpus::{self, Event, Tick};
use aipbot::rec::json::Json;
use aipbot::world::{decode, Dim, Widths, World};
use aipcore::table::Table;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const BOT: u32 = 0;

fn dim_of(name: &str) -> Dim {
    let (min_y, height) = match name {
        "minecraft:the_nether" | "minecraft:the_end" => (0, 256),
        _ => (-64, 384),
    };
    Dim {
        min_y,
        height,
        widths: Widths {
            state_bits: 15,
            biome_bits: 7,
        },
    }
}

/// The out packets the body writes (FORMAT 2: those it writes without a frame).
fn owned(name: &str, obj: &Json, frames: bool) -> bool {
    match name {
        "position" | "position_look" | "look" | "flying" | "teleport_confirm"
        | "client_command" => true,
        "entity_action" => matches!(obj.get("actionId").int(), Some(0 | 1 | 3 | 4)),
        "held_item_slot" | "block_dig" | "block_place" | "use_item" | "arm_animation"
        | "use_entity" => frames,
        _ => false,
    }
}

#[derive(Default, Clone)]
struct Report {
    file: String,
    format: i64,
    ticks: u64,
    compared: u64,
    state_bad: u64,
    first_state: Option<String>,
    packets: u64,
    first_packet: Option<String>,
    clock_ambiguous: u64,
    unstepped: u64,
    guard_stops: u64,
    skipped: Option<String>,
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn same3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| same(a[i], b[i]))
}

fn ctl_str(c: &aipbot::act::Controls) -> String {
    let mut s = String::new();
    for (k, ch) in KEYS.iter().zip("FBLRJSN".chars()) {
        if c.get(*k) {
            s.push(ch);
        }
    }
    s
}

/// The anchors of mineflayer's `now`: tick k -> its exact `performance.now()` (revealed by the next movement packet's `time`), and the scale integral.
struct Clocks {
    exact: HashMap<u64, f64>,
}

fn prescan(path: &Path) -> Result<Clocks, String> {
    let mut exact = HashMap::new();
    let mut tick_k = 0u64;
    let mut since_tick_teleport = false;
    let mut sent_since_tick = false;
    let mut pending: Option<u64> = None;
    let mut known = f64::NAN;
    for ev in corpus::Reader::open(path)? {
        match ev? {
            Event::Tick(t) => {
                tick_k = t.k;
                since_tick_teleport = false;
                sent_since_tick = false;
            }
            Event::Out(p) if p.state == "play" => match p.name.as_str() {
                "teleport_confirm" => since_tick_teleport = true,
                "position" | "position_look" | "look" => {
                    let time = p.obj.get("time").float().unwrap_or(f64::NAN);
                    if time != known && !time.is_nan() {
                        if let Some(k) = pending {
                            exact.insert(k, time);
                        }
                        known = time;
                    }
                    if p.name != "look" && !since_tick_teleport && !sent_since_tick && tick_k > 0 {
                        pending = Some(tick_k);
                        sent_since_tick = true;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(Clocks { exact })
}

struct Ctx<'a> {
    reg: &'a Registry,
    table: &'a Table,
}

fn tick_ctx(t: &Tick, body: &Body) -> String {
    let e = &body.entity;
    format!(
        "tick k={} t={} c={} yaw={} pitch={} | recorded pos={:?} vel={:?} og={} w={} l={} ch={} cv={} | rust pos={:?} vel={:?} og={} w={} l={} ch={} cv={}",
        t.k, t.t, {
            let c = aipbot::act::Controls {
                forward: t.controls.forward,
                back: t.controls.back,
                left: t.controls.left,
                right: t.controls.right,
                jump: t.controls.jump,
                sprint: t.controls.sprint,
                sneak: t.controls.sneak,
            };
            ctl_str(&c)
        }, t.yaw, t.pitch,
        t.st.pos, t.st.vel, t.st.on_ground, t.st.in_water, t.st.in_lava, t.st.collided_h, t.st.collided_v,
        e.pos, e.vel, e.on_ground, e.in_water, e.in_lava, e.collided_h, e.collided_v
    )
}

fn out_bytes(p: &Out) -> Vec<u8> {
    let mut v = Vec::new();
    p.write(&mut v);
    v
}

fn replay(path: &Path, cx: &Ctx) -> Result<Report, String> {
    let mut r = Report {
        file: path.display().to_string(),
        ..Report::default()
    };
    let clocks = prescan(path)?;
    let mut body = Body::new(cx.reg);
    let mut world: Option<World> = None;
    let mut dim_index: Option<i32> = None;
    let mut attrs: Vec<Attr> = Vec::new();
    let mut effects: Vec<(i32, i32)> = Vec::new();
    let mut food: Option<f64> = None;
    let mut mode = GameMode::Survival;
    let mut dim_name = String::from("minecraft:overworld");
    let mut spawned = false;
    let mut t0 = 0.0;
    let mut frames = false;
    // the scale integral of recorded time (performance.now advances `scale` ms per real ms)
    let mut scale = 1.0;
    let (mut integ, mut integ_t) = (0.0f64, 0.0f64);
    let mut offset: Option<f64> = None;
    let mut expect: VecDeque<(String, Vec<u8>, String)> = VecDeque::new();
    let mut got: VecDeque<(String, Vec<u8>, String)> = VecDeque::new();
    let mut packet_dead = false;
    let mut last_tick: Option<Tick> = None;
    let mut out: Vec<Out> = Vec::new();

    let drain = |expect: &mut VecDeque<(String, Vec<u8>, String)>,
                 got: &mut VecDeque<(String, Vec<u8>, String)>,
                 r: &mut Report,
                 dead: &mut bool,
                 frames: bool| {
        got.retain(|g| owned(&g.0, &Json::Null, frames) || g.0 == "entity_action");
        while !*dead && !expect.is_empty() && !got.is_empty() {
            let (en, eb, ectx) = expect.pop_front().unwrap_or_default();
            let (gn, gb, gctx) = got.pop_front().unwrap_or_default();
            if en != gn || eb != gb {
                *dead = true;
                r.first_packet = Some(format!(
                    "packet #{}: recorded {} {:?} ({}) | rust {} {:?} ({})",
                    r.packets + 1,
                    en,
                    eb,
                    ectx,
                    gn,
                    gb,
                    gctx
                ));
            } else {
                r.packets += 1;
            }
        }
    };

    for ev in corpus::Reader::open(path)? {
        let ev = ev?;
        let t = match &ev {
            Event::In(p) | Event::Out(p) | Event::Bad(p) => p.t,
            Event::Tick(t) => t.t,
            _ => f64::NAN,
        };
        if !t.is_nan() {
            integ += (t - integ_t) * scale;
            integ_t = t;
            let clock = Clock {
                now: offset.map_or(0.0, |o| o + integ),
                wall: t0 + t,
            };
            out.clear();
            body.poll(&clock, &mut out);
            for p in out.drain(..) {
                got.push_back((p.name().to_string(), out_bytes(&p), "delayed".into()));
            }
        }
        match ev {
            Event::Hello(h) => {
                r.format = h.format;
                if h.format < 2 {
                    r.skipped = Some(format!("FORMAT {}", h.format));
                    return Ok(r);
                }
                frames = h.format >= 3;
                t0 = h.t0;
                scale = h.raw.get("speed").float().unwrap_or(1.0);
            }
            Event::In(p) if p.state == "play" => {
                let pk = match V767::decode(State::Play, Dir::ToClient, p.id, &p.body) {
                    Ok(aipbot::proto::v767::Packet::PlayC(x)) => x,
                    Ok(_) => continue,
                    Err(_) => continue,
                };
                use play_c::Packet as P;
                match &pk {
                    P::Login(l) => {
                        dim_name = l.world_state.name.clone();
                        dim_index = Some(l.world_state.dimension);
                        world = Some(World::new(dim_of(&dim_name)));
                        mode = GameMode::from_id(l.world_state.gamemode.0);
                    }
                    P::Respawn(x) => {
                        mode = GameMode::from_id(x.world_state.gamemode.0);
                        if dim_index != Some(x.world_state.dimension) {
                            dim_index = Some(x.world_state.dimension);
                            dim_name = x.world_state.name.clone();
                            world = Some(World::new(dim_of(&dim_name)));
                        }
                    }
                    P::GameStateChange(g) if g.reason.0 == 3 => {
                        mode = GameMode::from_id(g.game_mode as i32)
                    }
                    P::MapChunk(_) => {
                        if let Some(w) = &world {
                            w.map_chunk(BOT, &p.body).map_err(|e| e.to_string())?;
                        }
                    }
                    P::UnloadChunk(_) => {
                        if let Some(w) = &world {
                            let (x, z) =
                                decode::unload_chunk(&p.body).map_err(|e| e.to_string())?;
                            w.unload(BOT, x, z);
                        }
                    }
                    P::BlockChange(_) => {
                        if let Some(w) = &world {
                            w.block_change(BOT, &p.body).map_err(|e| e.to_string())?;
                        }
                    }
                    P::MultiBlockChange(_) => {
                        if let Some(w) = &world {
                            w.multi_block_change(BOT, &p.body)
                                .map_err(|e| e.to_string())?;
                        }
                    }
                    P::Explosion(x) => {
                        if let Some(w) = &world {
                            let offs: Vec<_> = x
                                .affected_block_offsets
                                .iter()
                                .map(|o| (o.x, o.y, o.z))
                                .collect();
                            w.explosion(BOT, x.x, x.y, x.z, &offs);
                        }
                    }
                    P::EntityUpdateAttributes(a) if a.entity_id == body.entity_id => {
                        for prop in &a.properties {
                            attrs.push(Attr {
                                key: prop.key.name().unwrap_or("").to_string(),
                                value: prop.value,
                                modifiers: prop
                                    .modifiers
                                    .iter()
                                    .map(|m| Modifier {
                                        id: m.uuid.clone(),
                                        amount: m.amount,
                                        operation: m.operation as i32,
                                    })
                                    .collect(),
                            });
                        }
                    }
                    P::EntityEffect(x) if x.entity_id == body.entity_id => {
                        effects.retain(|e| e.0 != x.effect_id);
                        effects.push((x.effect_id, x.amplifier));
                    }
                    P::RemoveEntityEffect(x) if x.entity_id == body.entity_id => {
                        effects.retain(|e| e.0 != x.effect_id)
                    }
                    P::UpdateHealth(h) => {
                        food = Some(h.food as f64);
                    }
                    P::SetTickingState(s) => {
                        let rate = s.tick_rate as f64;
                        if rate > 0.0 {
                            scale = (rate / 20.0).clamp(0.1, 10.0);
                        }
                    }
                    _ => {}
                }
                let facts = Facts {
                    game_mode: mode,
                    food,
                    attributes: &attrs,
                    effects: &effects,
                    ultra_warm: dim_name.contains("nether"),
                    min_y: dim_of(&dim_name).min_y as f64,
                    ..Facts::default()
                };
                let clock = Clock {
                    now: offset.map_or(0.0, |o| o + integ),
                    wall: t0 + p.t,
                };
                let alive_before = body.alive;
                body.packet(&pk, &clock, &facts, &mut out);
                for o in out.drain(..) {
                    got.push_back((
                        o.name().to_string(),
                        out_bytes(&o),
                        format!("in {}", p.name),
                    ));
                }
                // health.js `spawn` (first health > 0, or alive again): bots.js installs the fall guard on the first one
                if let P::UpdateHealth(h) = &pk {
                    if h.health > 0.0 && (!spawned || !alive_before) {
                        spawned = true;
                        if body.guard.is_none() {
                            body.guard = Some(FallGuard::default());
                        }
                    }
                }
                drain(&mut expect, &mut got, &mut r, &mut packet_dead, frames);
            }
            Event::Out(p) if p.state == "play" && owned(&p.name, &p.obj, frames) => {
                let ctx = match &last_tick {
                    Some(t) => format!("after tick k={} t={}", t.k, t.t),
                    None => "before the first tick".into(),
                };
                expect.push_back((p.name.clone(), p.body.clone(), format!("t={} {}", p.t, ctx)));
                drain(&mut expect, &mut got, &mut r, &mut packet_dead, frames);
            }
            Event::Tick(tk) => {
                r.ticks += 1;
                // the clock: exact for a tick whose position update revealed it, else the last known offset over the scale integral
                if let Some(&now) = clocks.exact.get(&tk.k) {
                    offset = Some(now - integ);
                }
                let now = offset.map_or(0.0, |o| o + integ);
                let since = now - body.last_sent().time;
                if (since - 975.0).abs() < 2.0 * scale && !clocks.exact.contains_key(&tk.k) {
                    r.clock_ambiguous += 1;
                }
                let clock = Clock {
                    now,
                    wall: t0 + tk.t,
                };
                // inputs: key changes in body.js order, a look change as body.js's forced look
                let want = [
                    tk.controls.forward,
                    tk.controls.back,
                    tk.controls.left,
                    tk.controls.right,
                    tk.controls.jump,
                    tk.controls.sprint,
                    tk.controls.sneak,
                ];
                for (k, v) in KEYS.iter().zip(want) {
                    body.set_control(*k, v, &mut out);
                }
                if !same(tk.yaw, body.entity.yaw) || !same(tk.pitch, body.entity.pitch) {
                    // body.look(.., force): the next packet carries the look
                    body.set_look(tk.yaw, tk.pitch, true);
                }
                for o in out.drain(..) {
                    got.push_back((
                        o.name().to_string(),
                        out_bytes(&o),
                        format!("input before tick k={}", tk.k),
                    ));
                }
                let facts = Facts {
                    game_mode: mode,
                    food,
                    attributes: &attrs,
                    effects: &effects,
                    ultra_warm: dim_name.contains("nether"),
                    min_y: dim_of(&dim_name).min_y as f64,
                    ..Facts::default()
                };
                let w = match &world {
                    Some(w) => w,
                    None => return Err(format!("tick k={} before any world", tk.k)),
                };
                let before = body.clone();
                let mut snap = w.snapshot_for(BOT);
                let ticked = body.tick(&clock, cx.reg, cx.table, &mut snap, &facts, &mut out);
                if ticked.guarded {
                    r.guard_stops += 1;
                }
                if !ticked.stepped {
                    r.unstepped += 1;
                }
                // the recorded tick event comes before the position packet of its tick: compare the state, then queue the packets
                r.compared += 1;
                let e = &body.entity;
                let ok = ticked.stepped
                    && same3(e.pos, tk.st.pos)
                    && same3(e.vel, tk.st.vel)
                    && e.on_ground == tk.st.on_ground
                    && e.in_water == tk.st.in_water
                    && e.in_lava == tk.st.in_lava
                    && e.collided_h == tk.st.collided_h
                    && e.collided_v == tk.st.collided_v;
                if !ok {
                    r.state_bad += 1;
                    if r.first_state.is_none() {
                        let b = &before.entity;
                        r.first_state = Some(format!(
                            "{} | before pos={:?} vel={:?} og={} stepped={} guard={}",
                            tick_ctx(&tk, &body),
                            b.pos,
                            b.vel,
                            b.on_ground,
                            ticked.stepped,
                            ticked.guarded
                        ));
                    }
                    // resync to the recording to keep comparing (the carried physics state is not reset)
                    let e = &mut body.entity;
                    e.pos = tk.st.pos;
                    e.vel = tk.st.vel;
                    e.on_ground = tk.st.on_ground;
                    e.in_water = tk.st.in_water;
                    e.in_lava = tk.st.in_lava;
                    e.collided_h = tk.st.collided_h;
                    e.collided_v = tk.st.collided_v;
                }
                for o in out.drain(..) {
                    got.push_back((
                        o.name().to_string(),
                        out_bytes(&o),
                        format!("tick k={} t={}", tk.k, tk.t),
                    ));
                }
                last_tick = Some(tk);
                drain(&mut expect, &mut got, &mut r, &mut packet_dead, frames);
            }
            Event::Other { kind, obj }
                if kind == "state"
                    && obj.get("s").str() == Some("configuration")
                    && body.playing =>
            {
                body.start_configuration();
            }
            _ => {}
        }
    }
    drain(&mut expect, &mut got, &mut r, &mut packet_dead, frames);
    if !packet_dead && (!expect.is_empty() || !got.is_empty()) {
        r.first_packet = Some(format!(
            "after {} equal packets: {} recorded left over (first {:?}), {} rust left over (first {:?})",
            r.packets,
            expect.len(),
            expect.front().map(|x| (&x.0, &x.2)),
            got.len(),
            got.front().map(|x| (&x.0, &x.2))
        ));
    }
    Ok(r)
}

fn files(root: &Path) -> Vec<PathBuf> {
    let filter: Vec<String> = std::env::var("AIPBOT_L2_RUNS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let mut runs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    runs.sort();
    let mut out = Vec::new();
    for run in runs {
        let name = run
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !run.is_dir() || name.starts_with("control-") || name == "logs" {
            continue;
        }
        if !filter.is_empty() && !filter.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        if let Ok((bots, _)) = corpus::run_files(&run) {
            out.extend(bots);
        }
    }
    out
}

#[test]
fn body_replays_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root));
    let reg = Registry::vanilla();
    let rows = table_rows(&reg);
    let table = rows.table().expect("table");
    let cx = Ctx {
        reg: &reg,
        table: &table,
    };
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let queue = std::sync::Mutex::new(fs.into_iter().collect::<VecDeque<_>>());
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                let Some(f) = next else { break };
                let r = replay(&f, &cx).unwrap_or_else(|e| Report {
                    file: f.display().to_string(),
                    skipped: Some(format!("error: {e}")),
                    ..Report::default()
                });
                if let Ok(mut v) = results.lock() {
                    v.push(r);
                }
            });
        }
    });
    let mut rs = results.into_inner().unwrap_or_default();
    rs.sort_by(|a, b| a.file.cmp(&b.file));
    let mut text = String::new();
    let (mut bad, mut ticks, mut pk) = (0, 0, 0);
    for r in &rs {
        let _ = writeln!(
            text,
            "{} F{}: ticks {} compared {} state-mismatch {} | packets equal {} | clock-ambiguous {} unstepped {} guard-stops {}{}",
            r.file, r.format, r.ticks, r.compared, r.state_bad, r.packets, r.clock_ambiguous, r.unstepped, r.guard_stops,
            r.skipped.as_ref().map(|s| format!(" | SKIPPED {s}")).unwrap_or_default()
        );
        if let Some(s) = &r.first_state {
            let _ = writeln!(text, "    first state mismatch: {s}");
        }
        if let Some(s) = &r.first_packet {
            let _ = writeln!(text, "    first packet mismatch: {s}");
        }
        ticks += r.compared;
        pk += r.packets;
        if r.state_bad > 0
            || r.first_packet.is_some()
            || r.skipped.as_deref().is_some_and(|s| s.starts_with("error"))
        {
            bad += 1;
        }
    }
    let _ = writeln!(
        text,
        "L2 body: {} files, {} ticks compared, {} packets equal, {} files with a mismatch",
        rs.len(),
        ticks,
        pk,
        bad
    );
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L2_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    assert_eq!(bad, 0, "L2 body mismatches (report above)");
}
