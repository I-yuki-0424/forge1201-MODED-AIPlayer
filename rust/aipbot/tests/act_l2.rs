//! L2 parity of the body on the real-server corpus (docs/proposed/bot-rust/act.md; corpus format: docs/proposed/bot-rust/corpus.md).
//!
//! Each FORMAT 2+ connection file is replayed in order. `in` packets go to the bot's world (chunks, block changes; its own predictions in an
//! overlay), to the body (teleports, its velocity, explosions, health, respawn, held slot) and to the facts mineflayer tracks (attributes,
//! effects, food, game mode); entities are tracked for the crosshair. At each `tick` the body ticks, and its state must equal the recorded one
//! exactly (position and velocity bit for bit, -0 included; onGround, in water / lava, the collision flags). The packets the body writes
//! must equal the recorded `out` packets byte for byte and in order, per group (the movement packets with teleport_confirm and the respawn
//! request are one group, every other packet name its own: the order between groups is the event loop's, not the body's).
//!
//! FORMAT 3 replays the recorded inputs themselves: `ctl` (setControlState), `look`, `call` (swingArm, attack, useOn, activateItem,
//! deactivateItem, setQuickBarSlot, dig, stopDigging, _updateBlockState made outside body.js and digging.js), `frame` (body.js frames,
//! each through an `Inputs` per recorded body), `timer` (mineflayer's dig finish and swing), and each tick's `now`. The crosshair hits of a
//! frame and the dig time of a dig are checked against the recorded ones too. FORMAT 2 has no input events: key changes come from
//! consecutive ticks' controls (in body.js order), a look change is taken as a forced look to the recorded angles, the clock of the
//! one-second update is reconstructed from the movement packets' `time`, and mineflayer's dig is reconstructed from its finish packet
//! (block_dig status 2 without a sequence field: air predicted there); only the movement group is compared.
//!
//! Reads AIPBOT_CORPUS (scripts/bot/act_l2.sh mounts the corpus at /corpus); skips when absent. AIPBOT_L2_RUNS=a,b limits the runs
//! (substrings of the run directory), AIPBOT_L2_REPORT=path writes the report there too.

use aipbot::act::digger::Digger;
use aipbot::act::facts::{Attr, Modifier};
use aipbot::act::inputs::{self, Cell, Ctx as ICtx, Drop, Frame, Held, Hit, Inputs, Target};
use aipbot::act::{Body, Clock, Facts, FallGuard, GameMode, Key, Out, Overlay, KEYS};
use aipbot::data::{table_rows, DigIndex, Registry};
use aipbot::proto::json::Json;
use aipbot::proto::v767::{play_c, V767};
use aipbot::proto::{Dir, Protocol, State};
use aipbot::rec::corpus::{self, Event, Tick};
use aipbot::world::{decode, Dim, Snapshot, Widths, World};
use aipcore::table::Table;
use aipcore::world::World as _;
use std::collections::{BTreeMap, HashMap, VecDeque};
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

/// The comparison group of a packet (None: not the body's).
fn group(name: &str, obj: Option<&Json>, f3: bool) -> Option<&'static str> {
    match name {
        "position" | "position_look" | "look" | "flying" | "teleport_confirm"
        | "client_command" => Some("movement"),
        "entity_action" => match obj.map(|o| o.get("actionId").int()) {
            None | Some(Some(0 | 1 | 3 | 4)) => Some("entity_action"),
            _ => None,
        },
        _ if !f3 => None,
        "held_item_slot" => Some("held_item_slot"),
        "block_dig" => Some("block_dig"),
        "use_item" => Some("use_item"),
        "arm_animation" => Some("arm_animation"),
        "use_entity" => Some("use_entity"),
        // body.js's block_place has no worldBorderHit field; mineflayer's placeBlock and the crew (src/build/move.js) write their own with it
        // (callers above the body: their packets are logic output, not the body's)
        "block_place" => match obj {
            Some(o) if o.has("worldBorderHit") => None,
            _ => Some("block_place"),
        },
        _ => None,
    }
}

#[derive(Default, Clone)]
struct Report {
    file: String,
    format: i64,
    ticks: u64,
    state_bad: u64,
    /// the ticks of the mismatches: first and last k
    state_span: Option<(u64, u64)>,
    first_state: Option<String>,
    packets: u64,
    by_group: BTreeMap<&'static str, u64>,
    bad_by_group: BTreeMap<&'static str, u64>,
    first_packet: Option<(f64, String)>,
    clock_ambiguous: u64,
    unstepped: u64,
    guard_stops: u64,
    frames: u64,
    calls: u64,
    /// held slot changes by mineflayer's equip (replayed from their packet)
    equips: u64,
    crosshair_bad: u64,
    first_crosshair: Option<String>,
    dig_time_bad: u64,
    first_dig_time: Option<String>,
    skipped: Option<String>,
    /// Rust packets after the client's own quit: the connection ended `disconnect.quitting` and the packet came after the recording's
    /// last outbound packet (minecraft-protocol's `client.write` drops writes once `end()` ran; the recorder hooks the serializer, which
    /// they no longer reach). Reported, not compared.
    after_quit: u64,
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn same3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| same(a[i], b[i]))
}

fn ctl_str(c: &[bool; 7]) -> String {
    c.iter()
        .zip("FBLRJSN".chars())
        .filter(|x| *x.0)
        .map(|x| x.1)
        .collect()
}

/// FORMAT 2: tick k -> its exact `performance.now()`, revealed by the next movement packet's `time` (lastSent.time).
fn prescan(path: &Path) -> Result<HashMap<u64, f64>, String> {
    let mut exact = HashMap::new();
    let (mut tick_k, mut teleport, mut sent) = (0u64, false, false);
    let mut pending: Option<u64> = None;
    let mut known = f64::NAN;
    for ev in corpus::Reader::open(path)? {
        match ev? {
            Event::Tick(t) => {
                tick_k = t.k;
                teleport = false;
                sent = false;
            }
            Event::Out(p) if p.state == "play" => match p.name.as_str() {
                "teleport_confirm" => teleport = true,
                "position" | "position_look" | "look" => {
                    let time = p.obj.get("time").float().unwrap_or(f64::NAN);
                    if time != known && !time.is_nan() {
                        if let Some(k) = pending {
                            exact.insert(k, time);
                        }
                        known = time;
                    }
                    if p.name != "look" && !teleport && !sent && tick_k > 0 {
                        pending = Some(tick_k);
                        sent = true;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(exact)
}

struct Shared<'a> {
    reg: &'a Registry,
    table: &'a Table,
    dig: &'a DigIndex,
}

fn out_bytes(p: &Out) -> Vec<u8> {
    let mut v = Vec::new();
    p.write(&mut v);
    v
}

/// mineflayer's entity table, as far as the crosshair reads it.
#[derive(Clone, Debug)]
struct Ent {
    name: String,
    pos: [f64; 3],
    w: f64,
    h: f64,
}

fn f(j: &Json) -> Option<f64> {
    j.float()
}
fn v3(j: &Json) -> Option<[f64; 3]> {
    Some([f(j.at(0))?, f(j.at(1))?, f(j.at(2))?])
}
fn cell3(j: &Json) -> Option<[i32; 3]> {
    let v = v3(j)?;
    Some([v[0] as i32, v[1] as i32, v[2] as i32])
}

/// A recorded body.js frame object as an `inputs::Frame`.
fn frame_of(j: &Json) -> Frame {
    let b = |k: &str| j.get(k).bool().unwrap_or(false);
    let cell = j.get("cell");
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
        yaw: f(j.get("yaw")),
        pitch: f(j.get("pitch")),
        hotbar: j.get("hotbar").int().map(|v| v as i32),
        drop: match j.get("drop").str() {
            Some("stack") => Some(Drop::Stack),
            Some(_) => Some(Drop::One),
            None => None,
        },
        swap: b("swap"),
        cell: if cell.is_null() {
            None
        } else {
            Some(Cell {
                x: cell.get("x").int().unwrap_or(0) as i32,
                y: cell.get("y").int().unwrap_or(0) as i32,
                z: cell.get("z").int().unwrap_or(0) as i32,
                face: cell.get("face").int().map(|v| v as i32),
                cursor: {
                    let c = cell.get("cursor");
                    match (f(c.get("x")), f(c.get("y")), f(c.get("z"))) {
                        (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                        _ => None,
                    }
                },
            })
        },
    }
}

/// Does a crosshair hit equal the recorded one ({e, d} | {c, f, p, d} | null)?
fn hit_matches(h: &Option<Hit>, j: &Json) -> bool {
    match (h, j.is_null()) {
        (None, true) => true,
        (Some(Hit::Entity { id, dist }), false) => {
            j.get("e").int() == Some(*id as i64) && f(j.get("d")).is_some_and(|d| same(d, *dist))
        }
        (
            Some(Hit::Block {
                cell,
                face,
                point,
                dist,
                ..
            }),
            false,
        ) => {
            cell3(j.get("c")) == Some(*cell)
                && j.get("f").int() == Some(*face as i64)
                && v3(j.get("p")).is_some_and(|p| same3(p, *point))
                && f(j.get("d")).is_some_and(|d| same(d, *dist))
        }
        _ => false,
    }
}

fn facts_of<'x>(
    attrs: &'x [Attr],
    effects: &'x [(i32, i32)],
    mode: GameMode,
    food: Option<f64>,
    dim: &str,
) -> Facts<'x> {
    Facts {
        game_mode: mode,
        food,
        attributes: attrs,
        effects,
        ultra_warm: dim.contains("nether"),
        min_y: dim_of(dim).min_y as f64,
        ..Facts::default()
    }
}

/// Recorded packets of a group not yet compared: bytes, context, time.
type Expected = VecDeque<(Vec<u8>, String, f64)>;

/// One file's replay state.
/// A Rust packet not compared yet: its bytes, its context, the recorded time it was emitted at.
type Emitted = (Vec<u8>, String, f64);

struct Replay<'a> {
    s: &'a Shared<'a>,
    r: Report,
    f3: bool,
    body: Body,
    digger: Digger,
    overlay: Overlay,
    inputs: HashMap<i64, Inputs>,
    world: Option<World>,
    dim_index: Option<i32>,
    dim_name: String,
    attrs: Vec<Attr>,
    effects: Vec<(i32, i32)>,
    food: Option<f64>,
    mode: GameMode,
    ents: BTreeMap<i32, Ent>,
    held: Option<(String, f64)>,
    hotbar: [Option<(String, u32)>; 9],
    offhand: Option<String>,
    aqua: bool,
    expect: BTreeMap<&'static str, Expected>,
    /// the Rust packets not compared yet: bytes, context, the recorded time they were emitted at
    got: BTreeMap<&'static str, VecDeque<Emitted>>,
    /// the recorded time of the event being replayed, and of the last outbound packet of the recording
    now_t: f64,
    last_out_t: f64,
    /// the connection ended by the client's own quit (`end` reason `disconnect.quitting`)
    quit: bool,
    dead: BTreeMap<&'static str, bool>,
    last_tick: String,
    t0: f64,
    scale: f64,
    /// a tick's position update not run yet (`resolve_update`)
    pending_update: Option<Clock>,
}

impl<'a> Replay<'a> {
    fn facts(&self) -> Facts<'_> {
        facts_of(
            &self.attrs,
            &self.effects,
            self.mode,
            self.food,
            &self.dim_name,
        )
    }

    fn emit(&mut self, out: &mut Vec<Out>, ctx: &str) {
        for o in out.drain(..) {
            if let Some(g) = group(o.name(), None, self.f3) {
                self.got.entry(g).or_default().push_back((
                    out_bytes(&o),
                    format!("{} {}", o.name(), ctx),
                    self.now_t,
                ));
            }
        }
        self.drain();
    }

    fn drain(&mut self) {
        for (g, exp) in self.expect.iter_mut() {
            let got = self.got.entry(g).or_default();
            let dead = self.dead.entry(g).or_default();
            while !*dead && !exp.is_empty() && !got.is_empty() {
                let (eb, ectx, et) = exp.pop_front().unwrap_or_default();
                let (gb, gctx, _) = got.pop_front().unwrap_or_default();
                if eb != gb {
                    // counted, and the comparison goes on pairwise (a missing or extra packet shifts the rest: the first mismatch is the one to read)
                    *self.r.bad_by_group.entry(g).or_default() += 1;
                    let msg = format!(
                        "[{g}] #{}: recorded {ectx} {eb:?} | rust {gctx} {gb:?}",
                        self.r.by_group.get(g).copied().unwrap_or(0) + 1
                    );
                    if self.r.first_packet.as_ref().is_none_or(|x| et < x.0) {
                        self.r.first_packet = Some((et, msg));
                    }
                } else {
                    self.r.packets += 1;
                    *self.r.by_group.entry(g).or_default() += 1;
                }
            }
        }
    }

    fn predict(&mut self, cell: [i32; 3], state: u32, wall: f64) {
        self.overlay.predict(cell, state);
        self.digger.block_update(cell, state, wall);
    }

    /// A server update of a cell on this connection: the prediction there is gone, mineflayer's `blockUpdate` reaches the dig.
    fn server_cell(&mut self, cell: [i32; 3], state: u32, wall: f64) {
        self.overlay.server_cell(cell);
        self.digger.block_update(cell, state, wall);
    }

    fn snapshot(&self) -> Option<Snapshot<'_>> {
        self.world.as_ref().map(|w| w.snapshot_for(BOT))
    }

    fn inbound(&mut self, p: &corpus::Packet, clock: &Clock) -> Result<(), String> {
        let pk = match V767::decode(State::Play, Dir::ToClient, p.id, &p.body) {
            Ok(aipbot::proto::v767::Packet::PlayC(x)) => x,
            _ => return Ok(()),
        };
        use play_c::Packet as P;
        let wall = clock.wall;
        match &pk {
            P::Login(l) => {
                self.dim_name = l.world_state.name.clone();
                self.dim_index = Some(l.world_state.dimension);
                self.world = Some(World::new(dim_of(&self.dim_name)));
                self.mode = GameMode::from_id(l.world_state.gamemode.0);
                self.ents.clear();
                self.overlay.clear();
            }
            P::Respawn(x) => {
                self.mode = GameMode::from_id(x.world_state.gamemode.0);
                if self.dim_index != Some(x.world_state.dimension) {
                    self.dim_index = Some(x.world_state.dimension);
                    self.dim_name = x.world_state.name.clone();
                    self.world = Some(World::new(dim_of(&self.dim_name)));
                    self.overlay.clear();
                }
            }
            P::GameStateChange(g) if g.reason.0 == 3 => {
                self.mode = GameMode::from_id(g.game_mode as i32)
            }
            P::MapChunk(m) => {
                if let Some(w) = &self.world {
                    w.map_chunk(BOT, &p.body).map_err(|e| e.to_string())?;
                }
                self.overlay.server_column(m.x, m.z);
            }
            P::UnloadChunk(_) => {
                let (x, z) = decode::unload_chunk(&p.body).map_err(|e| e.to_string())?;
                if let Some(w) = &self.world {
                    w.unload(BOT, x, z);
                }
                self.overlay.server_column(x, z);
            }
            P::BlockChange(b) => {
                if let Some(w) = &self.world {
                    w.block_change(BOT, &p.body).map_err(|e| e.to_string())?;
                }
                let c = [b.location.x, b.location.y, b.location.z];
                self.server_cell(c, b.type_ as u32, wall);
            }
            P::MultiBlockChange(m) => {
                if let Some(w) = &self.world {
                    w.multi_block_change(BOT, &p.body)
                        .map_err(|e| e.to_string())?;
                }
                let cc = &m.chunk_coordinates;
                for &rec in &m.records {
                    let r = rec as i64;
                    let c = [
                        cc.x * 16 + ((r >> 8) & 15) as i32,
                        cc.y * 16 + (r & 15) as i32,
                        cc.z * 16 + ((r >> 4) & 15) as i32,
                    ];
                    self.server_cell(c, (r >> 12) as u32, wall);
                }
            }
            P::Explosion(x) => {
                if let Some(w) = &self.world {
                    let offs: Vec<_> = x
                        .affected_block_offsets
                        .iter()
                        .map(|o| (o.x, o.y, o.z))
                        .collect();
                    w.explosion(BOT, x.x, x.y, x.z, &offs);
                }
            }
            P::EntityUpdateAttributes(a) if a.entity_id == self.body.entity_id => {
                for prop in &a.properties {
                    self.attrs.push(Attr {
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
            P::EntityEffect(x) if x.entity_id == self.body.entity_id => {
                self.effects.retain(|e| e.0 != x.effect_id);
                self.effects.push((x.effect_id, x.amplifier));
            }
            P::RemoveEntityEffect(x) if x.entity_id == self.body.entity_id => {
                self.effects.retain(|e| e.0 != x.effect_id)
            }
            P::UpdateHealth(h) => self.food = Some(h.food as f64),
            P::SetTickingState(s) => {
                let rate = s.tick_rate as f64;
                if rate > 0.0 {
                    self.scale = (rate / 20.0).clamp(0.1, 10.0);
                }
            }
            P::SpawnEntity(s) => {
                let d = self.s.reg.entity(s.type_ as u32);
                self.ents.insert(
                    s.entity_id,
                    Ent {
                        name: d.map_or(String::new(), |d| d.name.clone()),
                        pos: [s.x, s.y, s.z],
                        w: d.map_or(0.0, |d| d.width),
                        h: d.map_or(0.0, |d| d.height),
                    },
                );
            }
            P::EntityTeleport(t) => self.ent(t.entity_id).pos = [t.x, t.y, t.z],
            P::RelEntityMove(m) => {
                let e = self.ent(m.entity_id);
                e.pos[0] += m.d_x as f64 / 4096.0;
                e.pos[1] += m.d_y as f64 / 4096.0;
                e.pos[2] += m.d_z as f64 / 4096.0;
            }
            P::EntityMoveLook(m) => {
                let e = self.ent(m.entity_id);
                e.pos[0] += m.d_x as f64 / 4096.0;
                e.pos[1] += m.d_y as f64 / 4096.0;
                e.pos[2] += m.d_z as f64 / 4096.0;
            }
            P::EntityDestroy(d) => {
                for id in &d.entity_ids {
                    self.ents.remove(id);
                }
            }
            _ => {}
        }
        let mut out = Vec::new();
        let alive_before = self.body.alive;
        let facts = facts_of(
            &self.attrs,
            &self.effects,
            self.mode,
            self.food,
            &self.dim_name,
        );
        let body = &mut self.body;
        body.packet(&pk, clock, &facts, &mut out);
        // health.js `spawn` (first health > 0, or alive again): bots.js installs the fall guard on it
        if let P::UpdateHealth(h) = &pk {
            if h.health > 0.0 && (!alive_before || body.guard.is_none()) && body.guard.is_none() {
                body.guard = Some(FallGuard::default());
            }
            if h.health <= 0.0 && alive_before {
                // mineflayer's digging plugin stops the dig on death
                self.digger.stop(wall, &mut out);
            }
        }
        self.emit(&mut out, &format!("in {} t={}", p.name, p.t));
        Ok(())
    }

    fn ent(&mut self, id: i32) -> &mut Ent {
        self.ents.entry(id).or_insert(Ent {
            name: String::new(),
            pos: [0.0; 3],
            w: 0.0,
            h: 0.0,
        })
    }

    /// An `inputs::Ctx` over this bot's world (snapshot + predictions) and its entities, with the held item as recorded.
    fn with_ctx<R>(
        &mut self,
        scale: f64,
        f: impl FnOnce(&mut Body, &mut ICtx<'_, aipbot::act::overlay::View<'_, Snapshot<'_>>>) -> R,
    ) -> Option<R> {
        // the hotbar as the last tick's rows had it; the held slot's efficiency as the frame or dig recorded it
        let slot = self.body.quick_bar_slot.unwrap_or(0).clamp(0, 8) as usize;
        let mut hotbar: [Option<Held>; 9] = [None; 9];
        let mut counts = [0u32; 9];
        for (i, h) in self.hotbar.iter().enumerate() {
            if let Some((n, c)) = h {
                counts[i] = *c;
                let eff = match &self.held {
                    Some((hn, e)) if i == slot && hn == n => *e,
                    _ => 0.0,
                };
                hotbar[i] = self.s.reg.item_id(n).map(|id| Held {
                    item: id,
                    efficiency: eff,
                });
            }
        }
        // the held item as the frame or dig read it (the rows are the last tick's: an equip since then moved it)
        hotbar[slot] = self.held.as_ref().and_then(|(n, e)| {
            self.s.reg.item_id(n).map(|id| Held {
                item: id,
                efficiency: *e,
            })
        });
        if hotbar[slot].is_some() && counts[slot] == 0 {
            counts[slot] = 1;
        }
        let off_name = self.offhand.clone();
        let offhand = off_name.as_ref().and_then(|n| {
            self.s.reg.item_id(n).map(|id| Held {
                item: id,
                efficiency: 0.0,
            })
        });
        let targets: Vec<Target> = self
            .ents
            .iter()
            .map(|(id, e)| Target {
                id: *id,
                name: &e.name,
                pos: e.pos,
                width: e.w,
                height: e.h,
            })
            .collect();
        let facts = self.facts();
        let snap = self.world.as_ref()?.snapshot_for(BOT);
        let mut view = self.overlay.over(snap);
        let mut ctx = ICtx {
            reg: self.s.reg,
            table: self.s.table,
            dig: self.s.dig,
            world: &mut view,
            entities: &targets,
            hotbar,
            counts,
            offhand,
            helmet_aqua_affinity: self.aqua,
            facts: &facts,
            scale,
        };
        let mut body = self.body.clone();
        let r = f(&mut body, &mut ctx);
        self.body = body;
        Some(r)
    }

    fn held_from(&mut self, j: &Json) {
        let h = j.get("h");
        self.held = h
            .at(0)
            .str()
            .map(|n| (n.to_string(), f(h.at(1)).unwrap_or(0.0)));
        self.aqua = j.get("aq").bool().unwrap_or(false);
    }

    /// A FORMAT 3 input event.
    fn input(&mut self, kind: &str, j: &Json, clock: &Clock) {
        let a = j.get("a");
        let mut out = Vec::new();
        let wall = clock.wall;
        let t = f(j.get("t")).unwrap_or(0.0);
        match kind {
            "ctl" => {
                let k = match a.get("k").str() {
                    Some("forward") => Key::Forward,
                    Some("back") => Key::Back,
                    Some("left") => Key::Left,
                    Some("right") => Key::Right,
                    Some("jump") => Key::Jump,
                    Some("sprint") => Key::Sprint,
                    _ => Key::Sneak,
                };
                self.body
                    .set_control(k, a.get("v").bool().unwrap_or(false), &mut out);
            }
            "look" => {
                self.body.look(
                    f(a.get("yaw")).unwrap_or(f64::NAN),
                    f(a.get("pitch")).unwrap_or(f64::NAN),
                    a.get("force").bool().unwrap_or(false),
                );
            }
            "timer" => match j.get("kind").str() {
                Some("dig") => {
                    if self.digger.target().is_some() {
                        let c = self.digger.finish(wall, &mut out);
                        self.predict(c, 0, wall);
                    }
                }
                // FORMAT 5: a walker's own wait, not the body's
                Some("sleep") => {}
                // FORMAT 6: a walker's event-loop turn
                Some("turn") => {}
                _ => self.digger.swing(&mut out),
            },
            "call" => {
                self.r.calls += 1;
                let n = j.get("n").str().unwrap_or("");
                match n {
                    "swingArm" => out.push(inputs::swing_arm()),
                    "attack" => {
                        let id = a.get("id").int().unwrap_or(0) as i32;
                        out.push(inputs::use_entity(&self.body, id, 1));
                        out.push(inputs::swing_arm());
                    }
                    "useOn" => {
                        let id = a.get("id").int().unwrap_or(0) as i32;
                        out.push(inputs::use_entity(&self.body, id, 0));
                    }
                    "activateItem" => inputs::activate_item(&mut self.body, &mut out),
                    "deactivateItem" => inputs::deactivate_item(&mut self.body, &mut out),
                    "setQuickBarSlot" => {
                        let s = a.get("a").at(0).int().unwrap_or(-1) as i32;
                        self.body.set_quick_bar_slot(s, &mut out);
                    }
                    "stopDigging" => {
                        self.digger.stop(wall, &mut out);
                    }
                    "_updateBlockState" => {
                        if let Some(c) = cell3(a.get("p")) {
                            let s = a.get("s").int().unwrap_or(0) as u32;
                            self.predict(c, s, wall);
                        }
                    }
                    "dig" => {
                        self.held_from(a);
                        let Some(c) = cell3(a.get("p")) else { return };
                        let force = a.get("force").bool().unwrap_or(false);
                        let rec_wt = f(a.get("wt"));
                        let scale = self.scale;
                        let wt = self
                            .with_ctx(scale, |body, ctx| {
                                ctx.world
                                    .state(c[0], c[1], c[2])
                                    .map(|s| inputs::dig_time(body, ctx, s))
                            })
                            .flatten();
                        if wt.is_some_and(|w| rec_wt.is_some_and(|r| !same(w, r)))
                            || wt.is_none() != rec_wt.is_none()
                        {
                            self.r.dig_time_bad += 1;
                            if self.r.first_dig_time.is_none() {
                                self.r.first_dig_time = Some(format!("t={t} dig {c:?}: recorded {rec_wt:?} ms, rust {wt:?} ms (held {:?})", self.held));
                            }
                        }
                        let wait = rec_wt.unwrap_or(f64::INFINITY);
                        if wait.is_finite() {
                            self.digger
                                .start(&mut self.body, c, wait, force, wall, &mut out);
                        }
                    }
                    _ => {}
                }
            }
            "frame" => {
                self.r.frames += 1;
                self.held_from(j.get("held"));
                let id = j.get("b").int().unwrap_or(0);
                let fr = frame_of(j.get("f"));
                let rel = j.get("rel").int() == Some(1);
                let mut inp = self.inputs.remove(&id).unwrap_or_default();
                let scale = self.scale;
                let mut inv = Vec::new();
                let _ = self.with_ctx(scale, |body, ctx| {
                    if rel {
                        inp.release(body, ctx, &mut out, &mut inv);
                    } else {
                        inp.apply(&fr, body, ctx, &mut out, &mut inv);
                    }
                });
                let rec = j.get("x").items();
                let ok = rec.len() == inp.hits.len()
                    && rec.iter().zip(&inp.hits).all(|(r, h)| hit_matches(h, r));
                if !ok {
                    self.r.crosshair_bad += 1;
                    if self.r.first_crosshair.is_none() {
                        let e = &self.body.entity;
                        self.r.first_crosshair = Some(format!(
                            "t={t} frame {}: recorded {:?} | rust {:?} (eye pos {:?} yaw {} pitch {})",
                            j.get("f").diff_hint(),
                            rec,
                            inp.hits,
                            e.pos,
                            e.yaw,
                            e.pitch
                        ));
                    }
                }
                self.inputs.insert(id, inp);
            }
            _ => {}
        }
        self.emit(&mut out, &format!("{kind} t={t}"));
    }
}

/// A short text of a JSON value for the report.
trait Hint {
    fn diff_hint(&self) -> String;
}
impl Hint for Json {
    fn diff_hint(&self) -> String {
        let s = format!("{self:?}");
        s.chars().take(300).collect()
    }
}

fn replay(path: &Path, s: &Shared) -> Result<Report, String> {
    let mut rp = Replay {
        s,
        r: Report {
            file: path.display().to_string(),
            ..Report::default()
        },
        f3: false,
        body: Body::new(s.reg),
        digger: Digger::new(),
        overlay: Overlay::default(),
        inputs: HashMap::new(),
        world: None,
        dim_index: None,
        dim_name: "minecraft:overworld".into(),
        attrs: Vec::new(),
        effects: Vec::new(),
        food: None,
        mode: GameMode::Survival,
        ents: BTreeMap::new(),
        held: None,
        hotbar: Default::default(),
        offhand: None,
        aqua: false,
        expect: BTreeMap::new(),
        got: BTreeMap::new(),
        now_t: f64::NAN,
        last_out_t: f64::NEG_INFINITY,
        quit: false,
        dead: BTreeMap::new(),
        last_tick: "before the first tick".into(),
        t0: 0.0,
        scale: 1.0,
        pending_update: None,
    };
    let mut exact = HashMap::new();
    let (mut integ, mut integ_t) = (0.0f64, 0.0f64);
    let mut offset: Option<f64> = None;
    let mut first = true;
    let mut rd = corpus::Reader::open(path)?;
    // events read ahead (an input inside the tick's listeners is known by the update's packet that follows it: `resolve_update`)
    let mut ahead: std::collections::VecDeque<Event> = std::collections::VecDeque::new();
    loop {
        let ev = match ahead.pop_front() {
            Some(e) => e,
            None => match rd.next() {
                Some(e) => e?,
                None => break,
            },
        };
        let is_input = |e: &Event| matches!(e, Event::Other { kind, .. } if matches!(kind.as_str(), "ctl" | "look" | "call"));
        let mut next_movement = false;
        if rp.pending_update.is_some() && rp.f3 && is_input(&ev) {
            let mut i = 0;
            loop {
                if i == ahead.len() {
                    match rd.next() {
                        Some(e) => ahead.push_back(e?),
                        None => break,
                    }
                }
                let Some(e) = ahead.get(i) else { break };
                if is_input(e) || aipbot::rec::follow::info_only(e) {
                    i += 1;
                    continue;
                }
                next_movement = matches!(e, Event::Out(p) if p.state == "play" && group(&p.name, Some(&p.obj), rp.f3) == Some("movement"));
                break;
            }
        }
        let t = match &ev {
            Event::In(p) | Event::Out(p) | Event::Bad(p) => p.t,
            Event::Tick(t) => t.t,
            Event::Other { obj, .. } => f(obj.get("t")).unwrap_or(f64::NAN),
            _ => f64::NAN,
        };
        if !t.is_nan() {
            rp.now_t = t;
            integ += (t - integ_t) * rp.scale;
            integ_t = t;
            let clock = Clock {
                now: offset.map_or(0.0, |o| o + integ),
                wall: rp.t0 + t,
            };
            let mut out = Vec::new();
            rp.body.poll(&clock, &mut out);
            rp.emit(&mut out, "delayed");
        }
        let clock = Clock {
            now: offset.map_or(0.0, |o| o + integ),
            wall: rp.t0 + t,
        };
        resolve_update(&mut rp, &ev, next_movement);
        match &ev {
            Event::Out(p) => rp.last_out_t = rp.last_out_t.max(p.t),
            Event::Other { kind, obj } if kind == "end" => {
                rp.quit = obj.get("reason").str() == Some("disconnect.quitting")
            }
            _ => {}
        }
        match ev {
            Event::Hello(h) => {
                rp.r.format = h.format;
                // FORMAT 1 has no -0; a format newer than this reader is another branch's recording (its own tests check it)
                if !(2..=aipbot::rec::corpus::FORMAT).contains(&h.format) {
                    rp.r.skipped = Some(format!("FORMAT {}", h.format));
                    return Ok(rp.r);
                }
                rp.f3 = h.format >= 3;
                rp.t0 = h.t0;
                rp.scale = h.raw.get("speed").float().unwrap_or(1.0);
                if !rp.f3 && first {
                    exact = prescan(path)?;
                }
                first = false;
            }
            Event::In(p) if p.state == "play" => rp.inbound(&p, &clock)?,
            Event::Out(p) if p.state == "play" => {
                // FORMAT 2: mineflayer's dig finish (no sequence field) predicted air at its cell
                if !rp.f3
                    && p.name == "block_dig"
                    && p.obj.get("status").int() == Some(2)
                    && !p.obj.has("sequence")
                {
                    if let Some(c) = cell3(&Json::Arr(vec![
                        p.obj.get("location").get("x").clone(),
                        p.obj.get("location").get("y").clone(),
                        p.obj.get("location").get("z").clone(),
                    ])) {
                        rp.predict(c, 0, clock.wall);
                    }
                }
                // mineflayer's equip / equipEmpty call their own setQuickBarSlot closure (no `bot.` access the recorder could see): a held_item_slot
                // the body has not written is that call; the inventory's equip calls Body::set_quick_bar_slot in the Rust bot, so it is replayed here
                if rp.f3
                    && p.name == "held_item_slot"
                    && rp.got.get("held_item_slot").is_none_or(|q| q.is_empty())
                    && p.body.len() == 2
                {
                    let slot = i16::from_be_bytes([p.body[0], p.body[1]]) as i32;
                    let mut out = Vec::new();
                    rp.body.set_quick_bar_slot(slot, &mut out);
                    rp.r.equips += 1;
                    rp.emit(&mut out, &format!("equip t={}", p.t));
                }
                if let Some(g) = group(&p.name, Some(&p.obj), rp.f3) {
                    let ctx = format!("{} t={} after {}", p.name, p.t, rp.last_tick);
                    rp.expect
                        .entry(g)
                        .or_default()
                        .push_back((p.body.clone(), ctx, p.t));
                    rp.drain();
                }
            }
            Event::Other { kind, obj }
                if rp.f3
                    && matches!(kind.as_str(), "ctl" | "look" | "call" | "frame" | "timer") =>
            {
                rp.input(&kind, &obj, &clock);
            }
            Event::Other { kind, obj }
                if kind == "state"
                    && obj.get("s").str() == Some("configuration")
                    && rp.body.playing =>
            {
                rp.body.start_configuration();
            }
            Event::Tick(tk) => tick(&mut rp, &tk, &exact, integ, &mut offset)?,
            _ => {}
        }
    }
    if let Some(c) = rp.pending_update.take() {
        let mut out = Vec::new();
        rp.body.tick_update(&c, &mut out);
        rp.emit(&mut out, "update");
    }
    rp.drain();
    for (g, exp) in &rp.expect {
        let left = rp.got.get(g);
        if rp.quit
            && exp.is_empty()
            && left.is_some_and(|q| !q.is_empty() && q.iter().all(|x| x.2 > rp.last_out_t))
        {
            rp.r.after_quit += left.map_or(0, |q| q.len()) as u64;
            continue;
        }
        let got = rp.got.get(g).map_or(0, |x| x.len());
        if !rp.dead.get(g).copied().unwrap_or(false) && (!exp.is_empty() || got > 0) {
            let msg = format!(
                "[{g}] after {} equal: {} recorded left over (first {:?}), {} rust left over (first {:?})",
                rp.r.by_group.get(g).copied().unwrap_or(0),
                exp.len(),
                exp.front().map(|x| &x.1),
                got,
                rp.got.get(g).and_then(|x| x.front()).map(|x| &x.1)
            );
            let at = exp.front().map_or(f64::INFINITY, |x| x.2);
            if rp.r.first_packet.as_ref().is_none_or(|x| at < x.0) {
                rp.r.first_packet = Some((at, msg));
            }
        }
    }
    Ok(rp.r)
}

fn tick(
    rp: &mut Replay,
    tk: &Tick,
    exact: &HashMap<u64, f64>,
    integ: f64,
    offset: &mut Option<f64>,
) -> Result<(), String> {
    rp.r.ticks += 1;
    // what the inventory holds (the body reads the held stack's count and the off-hand item for Q and F)
    if let Some(rows) = &tk.rows {
        rp.offhand = rows.iter().find(|r| r.0 == 45).map(|r| r.1.clone());
        rp.hotbar = Default::default();
        for r in rows.iter().filter(|r| (36..45).contains(&r.0)) {
            rp.hotbar[(r.0 - 36) as usize] = Some((r.1.clone(), r.2.max(0) as u32));
        }
    }
    let now = if let Some(n) = tk.now {
        n
    } else {
        if let Some(&n) = exact.get(&tk.k) {
            *offset = Some(n - integ);
        }
        let n = offset.map_or(0.0, |o| o + integ);
        if (n - rp.body.last_sent().time - 975.0).abs() < 2.0 * rp.scale
            && !exact.contains_key(&tk.k)
        {
            rp.r.clock_ambiguous += 1;
        }
        n
    };
    let clock = Clock {
        now,
        wall: rp.t0 + tk.t,
    };
    let mut out = Vec::new();
    let want = [
        tk.controls.forward,
        tk.controls.back,
        tk.controls.left,
        tk.controls.right,
        tk.controls.jump,
        tk.controls.sprint,
        tk.controls.sneak,
    ];
    if !rp.f3 {
        // FORMAT 2: the inputs from the recorded state (key changes in body.js order, a look change as a forced look)
        for (k, v) in KEYS.iter().zip(want) {
            rp.body.set_control(*k, v, &mut out);
        }
        if !same(tk.yaw, rp.body.entity.yaw) || !same(tk.pitch, rp.body.entity.pitch) {
            rp.body.set_look(tk.yaw, tk.pitch, true);
        }
        rp.emit(&mut out, &format!("input before tick k={}", tk.k));
    }
    // the fall guard as recorded (FORMAT 3): installed, on, and the columns a planned drop opened
    if let Some(g) = &tk.guard {
        if g.is_null() {
            rp.body.guard = None;
        } else {
            let mut fg = rp.body.guard.take().unwrap_or_default();
            fg.on = g.get("on").bool().unwrap_or(true);
            fg.max_fall = f(g.get("maxFall")).unwrap_or(3.0);
            fg.allow = if g.get("allow").is_null() {
                None
            } else {
                Some(
                    g.get("allow")
                        .items()
                        .iter()
                        .filter_map(|e| {
                            let k = e.at(0).str()?;
                            let (x, z) = k.split_once(',')?;
                            Some(((x.parse().ok()?, z.parse().ok()?), f(e.at(1))?))
                        })
                        .collect(),
                )
            };
            rp.body.guard = Some(fg);
        }
    }
    let facts = rp.facts();
    let before = rp.body.entity;
    let mut body = rp.body.clone();
    let ticked = {
        let Some(snap) = rp.snapshot() else {
            return Err(format!("tick k={} before any world", tk.k));
        };
        let mut view = rp.overlay.over(snap);
        body.tick_step(rp.s.reg, rp.s.table, &mut view, &facts, &mut out)
    };
    rp.body = body;
    // the position update runs after mineflayer's `physicsTick` listeners: see `resolve_update`
    if ticked.update {
        rp.pending_update = Some(clock);
    }
    if ticked.guarded {
        rp.r.guard_stops += 1;
    }
    if !ticked.stepped {
        rp.r.unstepped += 1;
    }
    let e = rp.body.entity;
    let ok = ticked.stepped
        && same3(e.pos, tk.st.pos)
        && same3(e.vel, tk.st.vel)
        && e.on_ground == tk.st.on_ground
        && e.in_water == tk.st.in_water
        && e.in_lava == tk.st.in_lava
        && e.collided_h == tk.st.collided_h
        && e.collided_v == tk.st.collided_v;
    if !ok {
        rp.r.state_bad += 1;
        rp.r.state_span = Some(rp.r.state_span.map_or((tk.k, tk.k), |s| (s.0, tk.k)));
        if rp.r.first_state.is_none() {
            rp.r.first_state = Some(format!(
                "tick k={} t={} c={} yaw={} pitch={} | recorded pos={:?} vel={:?} og={} w={} l={} ch={} cv={} | rust pos={:?} vel={:?} og={} w={} l={} ch={} cv={} stepped={} guard={} | before pos={:?} vel={:?} og={} | predictions {}",
                tk.k, tk.t, ctl_str(&want), tk.yaw, tk.pitch,
                tk.st.pos, tk.st.vel, tk.st.on_ground, tk.st.in_water, tk.st.in_lava, tk.st.collided_h, tk.st.collided_v,
                e.pos, e.vel, e.on_ground, e.in_water, e.in_lava, e.collided_h, e.collided_v, ticked.stepped, ticked.guarded,
                before.pos, before.vel, before.on_ground, rp.overlay.len()
            ));
        }
        // resync to the recording to go on comparing (the physics' carried state is kept)
        let e = &mut rp.body.entity;
        e.pos = tk.st.pos;
        e.vel = tk.st.vel;
        e.on_ground = tk.st.on_ground;
        e.in_water = tk.st.in_water;
        e.in_lava = tk.st.in_lava;
        e.collided_h = tk.st.collided_h;
        e.collided_v = tk.st.collided_v;
    }
    rp.last_tick = format!("tick k={} t={}", tk.k, tk.t);
    rp.emit(&mut out, &format!("tick k={} t={}", tk.k, tk.t));
    Ok(())
}

/// mineflayer's tickPhysics: step, `physicsTick` (its synchronous listeners: reflexes that look, press keys or call helpers at once), then
/// updatePosition. The update of a tick waits: an input event (ctl, look, call) or a body packet of another group goes before it while the
/// update has a packet to send (that packet then follows in the recording), otherwise the update runs first; any other event runs it
/// (the same rule as rust/aipbot/src/rec/follow.rs).
/// `next_movement`: the first event after this input (and the inputs right after it) is a movement packet: the tick's update, which
/// then ran after the input (a synchronous `physicsTick` listener's forced look makes the update send a `look`: corpus-1202-0921-move_a
/// MvS8 k 4752); otherwise an input with nothing for the update to send ran after it.
fn resolve_update(rp: &mut Replay, ev: &Event, next_movement: bool) {
    let Some(c) = rp.pending_update else { return };
    // the connection ended inside the tick (a listener quit): updatePosition writes to a closed client, nothing is sent
    if matches!(ev, Event::Other { kind, .. } if kind == "end") {
        rp.pending_update = None;
        return;
    }
    // FORMAT 5's records of the work layer and the walkers write nothing
    if aipbot::rec::follow::info_only(ev) {
        return;
    }
    let before = match ev {
        Event::Other { kind, .. } if rp.f3 && matches!(kind.as_str(), "ctl" | "look" | "call") => {
            let mut b = rp.body.clone();
            let mut o = Vec::new();
            b.tick_update(&c, &mut o);
            !o.is_empty() || next_movement
        }
        Event::Out(p) => {
            p.state == "play"
                && group(&p.name, Some(&p.obj), rp.f3).is_some_and(|g| g != "movement")
        }
        _ => false,
    };
    if !before {
        rp.pending_update = None;
        let mut out = Vec::new();
        rp.body.tick_update(&c, &mut out);
        rp.emit(&mut out, "update");
    }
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
        if !run.is_dir() || !name.starts_with("corpus-") {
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

/// FORMAT 3 files with a known divergence of the ORACLE (file, last tick it may span, why), docs/proposed/bot-rust/act.md section 3.2: the JS bot's
/// physics world missed blocks the server had sent, the server corrected it with teleports; the Rust body follows the packets.
const KNOWN: [(&str, u64, &str); 3] = [
    (
        "corpus-1201-2234-place_b/Bld9",
        3038,
        "JS fell through the platform the test had just set (block updates 2712-2714 ms); 210 server teleports; Rust stands as the server says",
    ),
    (
        "corpus-1201-2300-ironfarm/Bd9b.evl",
        156,
        "the same at the first join: JS falls from its spawn platform at tick 2, the server teleports it back; Rust stands",
    ),
    (
        "corpus-1202-0000-move_a/MvN8.evl",
        1304,
        "the same, one tick: 2 ticks after a server teleport to (-3.5, 68, -0.5) JS falls (no world change on the wire), the server teleports it back at 80001 ms; Rust stands (bot.md section 3)",
    ),
];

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
    let shared = Shared {
        reg: &reg,
        table: &table,
        dig: &rows.dig,
    };
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let queue = std::sync::Mutex::new(fs.into_iter().collect::<VecDeque<_>>());
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                let Some(file) = next else { break };
                let r = replay(&file, &shared).unwrap_or_else(|e| Report {
                    file: file.display().to_string(),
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
    let (mut bad, mut files_bad, mut ticks, mut pk) = (0, 0, 0, 0);
    for r in &rs {
        let groups: Vec<String> = r
            .by_group
            .iter()
            .map(|(g, n)| match r.bad_by_group.get(g) {
                Some(b) => format!("{g} {n} (+{b} unequal)"),
                None => format!("{g} {n}"),
            })
            .collect();
        let _ = writeln!(
            text,
            "{} F{}: ticks {} state-mismatch {}{} | packets equal {} ({}) | frames {} calls {} equips {} crosshair-mismatch {} dig-time-mismatch {} | clock-ambiguous {} unstepped {} guard-stops {} after-quit {}{}",
            r.file, r.format, r.ticks, r.state_bad, r.state_span.map(|s| format!(" (ticks {}..{})", s.0, s.1)).unwrap_or_default(), r.packets, groups.join(", "), r.frames, r.calls, r.equips, r.crosshair_bad, r.dig_time_bad,
            r.clock_ambiguous, r.unstepped, r.guard_stops, r.after_quit,
            r.skipped.as_ref().map(|s| format!(" | SKIPPED {s}")).unwrap_or_default()
        );
        for (what, v) in [
            ("state", &r.first_state),
            ("crosshair", &r.first_crosshair),
            ("dig time", &r.first_dig_time),
        ] {
            if let Some(s) = v {
                let _ = writeln!(text, "    first {what} mismatch: {s}");
            }
        }
        if let Some((_, s)) = &r.first_packet {
            let _ = writeln!(text, "    first packet mismatch: {s}");
        }
        ticks += r.ticks;
        pk += r.packets;
        let mismatch = r.state_bad > 0
            || r.first_packet.is_some()
            || r.crosshair_bad > 0
            || r.dig_time_bad > 0
            || r.skipped.as_deref().is_some_and(|s| s.starts_with("error"));
        if mismatch {
            files_bad += 1;
        }
        // the verdict: FORMAT 3 files are strict; FORMAT 2 files are reported only (they carry no inputs: see the module doc)
        let known = KNOWN.iter().find(|k| r.file.contains(k.0));
        let excused = match known {
            Some(k) => {
                r.state_span.is_none_or(|s| s.1 <= k.1)
                    && r.crosshair_bad == 0
                    && r.dig_time_bad == 0
                    && r.bad_by_group.keys().all(|g| *g == "movement")
            }
            None => false,
        };
        if r.format >= 3 && mismatch && !excused {
            bad += 1;
        }
    }
    let _ = writeln!(
        text,
        "L2 body: {} files, {} ticks compared, {} packets equal, {} files with a mismatch, {} FORMAT 3 files failing",
        rs.len(),
        ticks,
        pk,
        files_bad,
        bad
    );
    eprintln!("{text}");
    if let Ok(p) = std::env::var("AIPBOT_L2_REPORT") {
        let _ = std::fs::write(p, &text);
    }
    assert_eq!(bad, 0, "L2 body: FORMAT 3 mismatches (report above)");
}
