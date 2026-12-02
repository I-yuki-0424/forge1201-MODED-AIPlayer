//! Driving one `host::Bot` with a recorded connection file (docs/proposed/bot-rust/bot.md sections 3 and 4): the L2 replay of the whole bot
//! and the L4 command replay share this code.
//!
//! [`Follow`] feeds a bot the recorded inbound stream (`Feeder` -> `Bot::feed`) and the recorded inputs (`ctl` -> `Bot::set_control`, `look`,
//! `call` (swingArm, attack, useOn, activateItem, deactivateItem, setQuickBarSlot, dig, stopDigging, _updateBlockState), `frame` ->
//! `Bot::frame` / `Bot::release` per recorded body, `timer`: mineflayer's dig finish and swing; each tick's `now` and fall guard), rebuilds
//! the logic calls the recorder cannot see from their packet (a held_item_slot nobody in the bot wrote: mineflayer's equip -> `Bot::select`;
//! a window_click: `Bot::click`, or the craft machine of a `craft` command, resumed at the end of each read run: FORMAT 4's `m`, else
//! inferred; a close_window), and compares: every packet the bot flushes against the recorded `out` of the same group, byte for byte and in
//! order (movement with teleport_confirm and client_command; entity_action 0/1/3/4; held_item_slot; block_dig; use_item; arm_animation;
//! use_entity; the body's block_place; window_click; close_window) and in total order across the groups; net's deterministic duties
//! (keep_alive, pong) against the packet they answer; at every tick the body (position, velocity bit for bit, onGround, water, lava,
//! collisions), health, food, saturation, the bot's effects, quickBarSlot, held item, inventory hash and rows, open window; `Body::alive`
//! against `State::is_alive` after every packet; crosshair hits, dig times and the held item read at each frame and dig.
//!
//! L4 ([`l4`]): at the start of each top-level action-layer command (`cmd`, layer execute or run) the bot is forked (`Bot::fork`: the
//! recorded state) and the fork is driven alongside the recorded bot with the same inbound stream and the inputs that are not the
//! command's, while the command's own inputs go through an [`Actor`]: [`Recorded`] hands them back (the recording drives the fork: today's
//! check that the harness itself is exact), the action layer of stage 3 will produce them itself (`Use::Own`) from the fork's state at each
//! tick. The fork's packets are compared with the recorded ones from the command's start to its result; the first divergence is reported
//! with the events before it.

use crate::act::inputs::{Cell, Drop, Frame, Hit};
use crate::act::Key;
use crate::bot::{enchant_level, At, Bot, Kit, Options};
use crate::client::inv::craft::{Craft, CraftRecipe, Step, Wait};
use crate::client::inv::Inventory;
use crate::client::Shared;
use crate::net::Incoming;
use crate::proto::json::Json;
use crate::proto::v767::{play_s, V767};
use crate::proto::{Dir, Protocol, State};
use crate::rec::corpus::{self, Cmd, Event, Res, Tick};
use crate::rec::replay::Feeder;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

/// FORMAT 5 lines that record what the work layer did outside any command (`temps`, `bot`, `fact` without `c`: a reflex inside the tick's
/// listeners, the service): they write nothing and say nothing about the tick's position update. With `c` they come from a command's code,
/// which runs after the update.
pub fn info_only(ev: &Event) -> bool {
    match ev {
        Event::Other { kind, obj } => {
            (matches!(kind.as_str(), "temps" | "bot" | "fact") && !obj.has("c"))
                // FORMAT 7 (builder): the station builder's records, written by its synchronous code after the decision
                || matches!(kind.as_str(), "bplan" | "bunit" | "bstation")
                // FORMAT 8 (builder): the other bots' places a unit read (`builder_others`)
                || kind.starts_with("builder_")
                // FORMAT 8 (pit): a pit job's plan, written before its first unit on the connection
                || kind == "pit_plan"
                // FORMAT 8 (build crews): the claims' records, written by the drive's synchronous code after the claim
                || kind.starts_with("crew_")
        }
        _ => false,
    }
}

/// The comparison group of a packet the bot owns (None: logic output or net's).
pub fn group(name: &str, obj: Option<&Json>) -> Option<&'static str> {
    match name {
        "position" | "position_look" | "look" | "flying" | "teleport_confirm"
        | "client_command" => Some("movement"),
        "entity_action" => match obj.map(|o| o.get("actionId").int()) {
            None | Some(Some(0 | 1 | 3 | 4)) => Some("entity_action"),
            _ => None,
        },
        "held_item_slot" => Some("held_item_slot"),
        "block_dig" => Some("block_dig"),
        "use_item" => Some("use_item"),
        "arm_animation" => Some("arm_animation"),
        "use_entity" => Some("use_entity"),
        // body.js's block_place has no worldBorderHit; mineflayer's placeBlock and the crew write their own with it (logic output)
        "block_place" => match obj {
            Some(o) if o.has("worldBorderHit") => None,
            _ => Some("block_place"),
        },
        "window_click" => Some("window_click"),
        "close_window" => Some("close_window"),
        _ => None,
    }
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn same3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| same(a[i], b[i]))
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
fn enc(p: &play_s::Packet) -> Vec<u8> {
    let mut v = Vec::new();
    p.write(&mut v);
    v
}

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

// ---- the inventory's per-tick view (as tests/inv_l2.rs)

fn fnv(s: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for c in s.encode_utf16() {
        h ^= u32::from(c);
        h = h.wrapping_mul(0x01000193);
    }
    format!("{h:08x}")
}
fn js_str(s: &str, o: &mut String) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
}
fn rows_json(inv: &Inventory) -> String {
    let mut o = String::from("[");
    for (k, (i, n, c)) in inv.rows().into_iter().enumerate() {
        if k > 0 {
            o.push(',');
        }
        o.push_str(&format!("[{i},"));
        js_str(n, &mut o);
        o.push_str(&format!(",{c}]"));
    }
    o.push(']');
    o
}

/// The State's and the Inventory's part of a tick (the body's is compared separately).
fn check_client(bot: &Bot, t: &Tick) -> Option<String> {
    let st = &bot.session.state;
    let num = |v: Option<f64>| v;
    if num(st.health.map(f64::from)) != t.st.health {
        return Some(format!(
            "health {:?} != recorded {:?}",
            st.health, t.st.health
        ));
    }
    if st.food.map(f64::from) != t.st.food {
        return Some(format!("food {:?} != recorded {:?}", st.food, t.st.food));
    }
    if st.food_saturation.map(f64::from) != t.st.saturation {
        return Some(format!(
            "saturation {:?} != recorded {:?}",
            st.food_saturation, t.st.saturation
        ));
    }
    let eff: Vec<(i64, i64, i64)> = st
        .me()
        .map(|m| {
            m.effects()
                .iter()
                .map(|e| {
                    (
                        i64::from(e.id),
                        i64::from(e.amplifier),
                        i64::from(e.duration),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if eff != t.st.effects {
        return Some(format!("effects {:?} != recorded {:?}", eff, t.st.effects));
    }
    let inv = &bot.inv;
    if inv.quick_bar.map(i64::from) != t.st.quick_bar_slot {
        return Some(format!(
            "quickBarSlot {:?} != recorded {:?}",
            inv.quick_bar, t.st.quick_bar_slot
        ));
    }
    if bot.act.body.quick_bar_slot.map(i64::from) != t.st.quick_bar_slot {
        return Some(format!(
            "the body's quick bar mirror {:?} != recorded {:?}",
            bot.act.body.quick_bar_slot, t.st.quick_bar_slot
        ));
    }
    let held = inv.held().map(|h| (h.name.to_string(), i64::from(h.count)));
    if held != t.st.held {
        return Some(format!("held {:?} != recorded {:?}", held, t.st.held));
    }
    let rw = t.st.win.as_ref().map(|(id, ty)| {
        (
            id.int().unwrap_or(i64::MIN),
            ty.str().unwrap_or("?").to_string(),
        )
    });
    if inv.window().map(|(i, k)| (i64::from(i), k.to_string())) != rw {
        return Some(format!("window {:?} != recorded {:?}", inv.window(), rw));
    }
    if let Some(rows) = &t.rows {
        let mine: Vec<(i64, String, i64)> = inv
            .rows()
            .into_iter()
            .map(|(i, n, c)| (i, n.to_string(), c))
            .collect();
        if &mine != rows {
            return Some(format!(
                "rows\n      mine     {mine:?}\n      recorded {rows:?}"
            ));
        }
    }
    let h = fnv(&rows_json(inv));
    if h != t.st.inv {
        return Some(format!("inventory hash {h} != recorded {}", t.st.inv));
    }
    None
}

/// A `craft` command of src/skills/commands/gui.js, run by `craft::Craft` on the bot's inventory (tests/inv_l2.rs `CraftSession`): the recipe
/// chosen at its start as gui.js chooses it, one `bot.craft(recipe, 1, table)` per batch, each started at the batch's first click.
#[derive(Clone)]
struct CraftSession {
    cmd: u64,
    recipe: Option<CraftRecipe>,
    table: bool,
    machine: Option<Craft>,
    state: Option<Step>,
}

impl CraftSession {
    fn start(inv: &Inventory, cmd: u64, args: &Json) -> CraftSession {
        let item = args
            .get("item")
            .str()
            .and_then(|n| inv.items.id(n))
            .unwrap_or(-1);
        let n = args.get("count").int().unwrap_or(1);
        let mut table = false;
        let mut recipe = if args.has("x") {
            None
        } else {
            inv.recipes_for(item, n, false).into_iter().next()
        };
        if recipe.is_none() {
            recipe = inv.recipes_for(item, n, true).into_iter().next();
            table = true;
        }
        CraftSession {
            cmd,
            recipe,
            table,
            machine: None,
            state: None,
        }
    }
    fn poll(&mut self, bot: &mut Bot, t: f64) {
        if let Some(m) = self.machine.as_mut() {
            let st = m.poll(&mut bot.inv, t, &mut bot.out);
            if std::env::var("AIPBOT_L2_DEBUG").is_ok() {
                eprintln!(
                    "craft poll t={t}: {st:?} out {:?} rows {:?}",
                    bot.out.iter().map(|p| p.name()).collect::<Vec<_>>(),
                    bot.inv.rows()
                );
            }
            if matches!(st, Step::Done(_)) {
                self.machine = None;
            }
            self.state = Some(st);
        }
    }
    fn poll_due(&mut self, bot: &mut Bot, t: f64) {
        if let Some(Step::Waiting(Wait::Slot0 { deadline, .. })) = self.state {
            if t >= deadline {
                self.poll(bot, t);
            }
        }
    }
    /// A recorded click while no batch runs starts one (its first click goes out at once).
    fn begin(&mut self, bot: &mut Bot, t: f64) {
        let Some(r) = self.recipe.as_ref() else {
            return;
        };
        let m = if self.table {
            Craft::at_open_table(r, &bot.inv)
        } else {
            Craft::new(r, false)
        };
        self.machine = m.ok();
        self.poll(bot, t);
    }
}

/// FORMAT 3 files with a known divergence of the ORACLE (act.md section 3.2): file, last tick it may span (movement group only).
pub const KNOWN: [(&str, u64); 3] = [
    ("corpus-1201-2234-place_b/Bld9", 3038),
    ("corpus-1201-2300-ironfarm/Bd9b.evl", 156),
    // the same class in the FORMAT 4 recording of move_a: one tick, 2 ticks after a server teleport JS falls with no world change on
    // the wire; the server teleports it back (docs/proposed/bot-rust/bot.md section 3)
    ("corpus-1202-0000-move_a/MvN8.evl", 1304),
];

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub file: String,
    pub format: i64,
    pub ticks: u64,
    pub body_bad: u64,
    pub body_span: Option<(u64, u64)>,
    pub client_bad: u64,
    pub packets: u64,
    pub by_group: BTreeMap<&'static str, u64>,
    pub bad_by_group: BTreeMap<&'static str, u64>,
    pub total_order_bad: Option<String>,
    pub net_duties: u64,
    pub net_bad: u64,
    pub frames: u64,
    pub calls: u64,
    pub equips: u64,
    pub clicks: u64,
    pub crafts: u64,
    pub read_boundaries: &'static str,
    pub crosshair_bad: u64,
    pub dig_time_bad: u64,
    pub held_bad: u64,
    pub alive_drift: u64,
    pub first: Vec<(f64, String)>,
    pub skipped: Option<String>,
    /// what the replay did after the client's own quit and is not compared: the connection ended `disconnect.quitting` and the Rust
    /// packet (or the held-item check) came after the recording's last outbound packet. minecraft-protocol's `client.write` drops writes
    /// once `end()` ran, before the serializer the recorder hooks: a release frame's packet, a last tick's update, a held_item_slot of a
    /// hotbar change (whose local change the next frame's `held` shows) are not in the file.
    pub after_quit: u64,
    /// the earliest recorded time among them
    pub after_quit_t: Option<f64>,
}

impl Report {
    fn note(&mut self, t: f64, what: &str, msg: String) {
        if self.first.iter().all(|x| !x.1.starts_with(what)) {
            self.first.push((t, format!("{what}: {msg}")));
        }
    }
}

/// Recorded packets of a group not yet paired: bytes, context, time.
type Expected = VecDeque<(Vec<u8>, String, f64)>;

pub struct Follow {
    pub bot: Bot,
    pub r: Report,
    feeder: Feeder,
    expect: BTreeMap<&'static str, Expected>,
    /// the bot's packets not paired yet: bytes, context, the recorded time of the event they came out at
    got: BTreeMap<&'static str, Expected>,
    /// all owned packets in order: recorded, and the bot's (with the time, as `got`)
    seq_rec: Vec<(&'static str, Vec<u8>, String)>,
    seq_bot: Vec<(&'static str, Vec<u8>, f64)>,
    /// the recorded time of the event being replayed; of the last outbound packet; the connection ended by the client's quit
    ev_t: f64,
    last_out_t: f64,
    quit: bool,
    /// the times of the held-item mismatches (`held_check`)
    held_t: Vec<f64>,
    keep_alive: VecDeque<Vec<u8>>,
    ping: VecDeque<Vec<u8>>,
    craft: Option<CraftSession>,
    /// a held_item_slot nobody in the bot wrote yet (see `out`)
    unexplained_slot: Option<i64>,
    plain_clicks: u64,
    last_tick: String,
    t0: f64,
    /// negative controls of the L2 test (0 none): 1 drops the 5th to 15th set_slot, 3 does not apply the 3rd click to the bot's state, 4
    /// sets the quick bar to slot 8 at the 50th tick, 5 skips the 10th to 40th body.js frames
    pub perturb: u8,
    /// FORMAT 4: the lines that end a run of inbound packets
    ends: Option<Arc<HashSet<u64>>>,
    now: f64,
    n_set_slot: u64,
    n_frames: u64,
    /// L4: the command whose inputs go through an actor
    owner: Option<Owner>,
    /// the last events, for a divergence's context
    recent: VecDeque<String>,
    /// a tick's position update not run yet (see `resolve_update`)
    pending_update: Option<At>,
    /// inputs held while the pending update alone sends nothing (see `hold`): the next event tells on which side of the update they ran
    held: Vec<(u64, Event)>,
    replaying: bool,
}

/// What an [`Actor`] does with one recorded input or logic packet of its command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// apply the recording (the recorded actor)
    Recorded,
    /// skip it: the actor drives the bot itself
    Own,
}

/// The command under test in an L4 replay (rec::l4): stage 3's action layer implements this with its own frame generation.
pub trait Actor {
    /// The command starts (its `cmd` event); the bot is in the recorded state.
    fn start(&mut self, _cmd: &Cmd, _bot: &mut Bot) {}
    /// One recorded input event of the command (`ctl`, `look`, `call`, `frame`, `timer`), or `out` for a logic packet the replay would
    /// rebuild (equip's held_item_slot, a window_click, a close_window): apply it as recorded, or skip it.
    fn input(&mut self, _kind: &str, _ev: &Json) -> Use {
        Use::Recorded
    }
    /// [`Actor::input`] with the bot and the moment (an actor that drives the bot resumes its command here: the recording shows the JS
    /// command running at this event). Defaults to `input`.
    fn input_at(&mut self, kind: &str, ev: &Json, _bot: &mut Bot, _at: At) -> Use {
        self.input(kind, ev)
    }
    /// [`Actor::input_at`] with the recorded command the input belongs to (FORMAT 4 `c`; an `out` packet's `cmd`): an actor whose command
    /// runs nested commands it does not port (nav's `go` and the work layer's moves) applies theirs as recorded. Defaults to `input_at`.
    fn input_of(&mut self, kind: &str, ev: &Json, _c: Option<u64>, bot: &mut Bot, at: At) -> Use {
        self.input_at(kind, ev, bot, at)
    }
    /// FORMAT 5: every other event of the file while the command runs (its nested commands' `cmd` and `res`, the registry's changes, the
    /// work layer's rules and facts), in order, before the fork applies it.
    fn event(&mut self, _ev: &Event, _bot: &mut Bot, _at: At) {}
    /// After each physics tick of the bot (mineflayer's `physicsTick` listeners): where a ported command drives the body.
    fn tick(&mut self, _bot: &mut Bot, _at: At) {}
    /// After each inbound packet was applied (mineflayer's events on it, `death` among them, reach the command's listeners there: a bot
    /// that dies and respawns between two ticks has no tick in between).
    fn inbound(&mut self, _bot: &mut Bot) {}
    /// The recorded result; Some(text) when the actor's own result differs from it.
    fn end(&mut self, _res: &Res, _bot: &mut Bot) -> Option<String> {
        None
    }
}

/// The recording drives the command (the harness checks itself: the fork must equal the recorded bot exactly).
pub struct Recorded;
impl Actor for Recorded {}

struct Owner {
    /// the command and the commands that started inside it
    ids: HashSet<u64>,
    /// FORMAT 4 attributes inputs by `c`; older files: every input while the command runs is its
    by_c: bool,
    actor: Box<dyn Actor>,
}

impl Follow {
    /// Before the next event: a held_item_slot that this event (a frame with that hotbar key) does not explain was mineflayer's equip.
    fn settle(&mut self, ev: &Event) {
        let Some(slot) = self.unexplained_slot.take() else {
            return;
        };
        if let Event::Other { kind, obj } = ev {
            if kind == "frame"
                && obj.get("rel").int() != Some(1)
                && obj.get("f").get("hotbar").int() == Some(slot)
                && self.bot.act.body.quick_bar_slot.map(i64::from) != Some(slot)
            {
                return;
            }
        }
        if let Event::Out(p) = ev {
            // a frame writes no window packets and one held_item_slot at most; its other packets: decide at its line
            if !matches!(
                p.name.as_str(),
                "held_item_slot" | "window_click" | "close_window"
            ) {
                self.unexplained_slot = Some(slot);
                return;
            }
        }
        self.r.equips += 1;
        self.bot.select(slot);
        self.drain("equip");
    }

    fn at(&self, t: f64, now: f64) -> At {
        At {
            real: t,
            wall: self.t0 + t,
            now,
        }
    }

    /// Flushes the bot and pairs its packets with the recorded ones.
    fn drain(&mut self, ctx: &str) {
        self.bot.flush();
        for p in std::mem::take(&mut self.bot.sent) {
            if let Some(g) = group(p.name(), None) {
                let b = enc(&p);
                self.seq_bot.push((g, b.clone(), self.ev_t));
                self.got.entry(g).or_default().push_back((
                    b,
                    format!("{} {ctx}", p.name()),
                    self.ev_t,
                ));
            }
        }
        for (g, exp) in self.expect.iter_mut() {
            let got = self.got.entry(g).or_default();
            while !exp.is_empty() && !got.is_empty() {
                let (eb, ectx, et) = exp.pop_front().unwrap_or_default();
                let (gb, gctx, _) = got.pop_front().unwrap_or_default();
                if eb != gb {
                    *self.r.bad_by_group.entry(g).or_default() += 1;
                    let n = self.r.by_group.get(g).copied().unwrap_or(0) + 1;
                    self.r.note(
                        et,
                        &format!("packet [{g}]"),
                        format!("#{n}: recorded {ectx} {eb:?} | rust {gctx} {gb:?}"),
                    );
                } else {
                    self.r.packets += 1;
                    *self.r.by_group.entry(g).or_default() += 1;
                }
            }
        }
    }

    fn held_check(&mut self, j: &Json, t: f64, what: &str) {
        let h = j.get("h");
        let rec_name = h.at(0).str().map(str::to_string);
        let rec_eff = f(h.at(1));
        let it = self.bot.inv.held();
        let name = it.map(|i| i.name.to_string());
        let eff = enchant_level(&self.bot.kit.reg, it, "efficiency");
        let aq = enchant_level(
            &self.bot.kit.reg,
            self.bot.inv.inventory.slot(5),
            "aqua_affinity",
        ) > 0.0;
        let rec_aq = j.get("aq").bool().unwrap_or(false);
        if name != rec_name || (rec_name.is_some() && rec_eff != Some(eff)) || aq != rec_aq {
            self.r.held_bad += 1;
            self.held_t.push(t);
            self.r.note(
                t,
                "held",
                format!("t={t} {what}: recorded {rec_name:?} eff {rec_eff:?} aq {rec_aq} | rust {name:?} eff {eff} aq {aq}"),
            );
        }
    }

    /// Is an event with command id `c` the command under test's?
    fn owned(&self, c: Option<u64>) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|o| !o.by_c || c.is_some_and(|c| o.ids.contains(&c)))
    }

    fn input(&mut self, kind: &str, j: &Json, at: At) {
        let a = j.get("a");
        let t = at.real;
        self.bot.act.at = at;
        let c = j.get("c").int().and_then(|v| u64::try_from(v).ok());
        if self.owned(c) {
            let Follow { owner, bot, .. } = self;
            if let Some(o) = owner.as_mut() {
                if o.actor.input_of(kind, j, c, bot, at) == Use::Own {
                    self.drain(&format!("{kind} t={t} (actor)"));
                    return;
                }
            }
        }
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
                self.bot.set_control(k, a.get("v").bool().unwrap_or(false));
            }
            "look" => {
                self.bot.look(
                    f(a.get("yaw")).unwrap_or(f64::NAN),
                    f(a.get("pitch")).unwrap_or(f64::NAN),
                    a.get("force").bool().unwrap_or(false),
                );
            }
            "timer" => match j.get("kind").str() {
                Some("dig") => {
                    if self.bot.act.digger.target().is_some() {
                        let c = self.bot.act.digger.finish(at.wall, &mut self.bot.out);
                        self.bot.act.predict(c, 0);
                    }
                }
                // FORMAT 5: a walker's own wait (nav's `sleep`), not the body's
                Some("sleep") => {}
                // FORMAT 6: a walker's event-loop turn (a sliced search's slice boundary), not the body's
                Some("turn") => {}
                _ => self.bot.act.digger.swing(&mut self.bot.out),
            },
            "call" => {
                self.r.calls += 1;
                match j.get("n").str().unwrap_or("") {
                    "swingArm" => self.bot.swing_arm(),
                    "attack" => self.bot.attack(a.get("id").int().unwrap_or(0) as i32),
                    "useOn" => self.bot.use_on(a.get("id").int().unwrap_or(0) as i32),
                    "activateItem" => self.bot.activate_item(),
                    "deactivateItem" => self.bot.deactivate_item(),
                    "setQuickBarSlot" => self.bot.select(a.get("a").at(0).int().unwrap_or(-1)),
                    "stopDigging" => self.bot.stop_digging(),
                    "_updateBlockState" => {
                        if let Some(c) = cell3(a.get("p")) {
                            self.bot
                                .act
                                .predict(c, a.get("s").int().unwrap_or(0) as u32);
                        }
                    }
                    "dig" => {
                        self.held_check(a, t, "dig");
                        let Some(c) = cell3(a.get("p")) else { return };
                        let force = a.get("force").bool().unwrap_or(false);
                        let rec_wt = f(a.get("wt"));
                        let wt = self.bot.dig_time(c);
                        if wt.is_some_and(|w| rec_wt.is_some_and(|r| !same(w, r)))
                            || wt.is_none() != rec_wt.is_none()
                        {
                            self.r.dig_time_bad += 1;
                            self.r.note(
                                t,
                                "dig time",
                                format!("t={t} {c:?}: recorded {rec_wt:?} | rust {wt:?}"),
                            );
                        }
                        let wait = rec_wt.unwrap_or(f64::INFINITY);
                        if wait.is_finite() {
                            self.bot.dig_for(c, wait, force);
                        }
                    }
                    _ => {}
                }
            }
            "frame" => {
                self.r.frames += 1;
                self.held_check(j.get("held"), t, "frame");
                let b = j.get("b").int().unwrap_or(0);
                let hits = if j.get("rel").int() == Some(1) {
                    self.bot.release(b)
                } else {
                    self.bot.frame(b, &frame_of(j.get("f")))
                };
                let rec = j.get("x").items();
                if !(rec.len() == hits.len()
                    && rec.iter().zip(&hits).all(|(r, h)| hit_matches(h, r)))
                {
                    self.r.crosshair_bad += 1;
                    self.r.note(
                        t,
                        "crosshair",
                        format!("t={t}: recorded {rec:?} | rust {hits:?}"),
                    );
                }
            }
            _ => {}
        }
        self.drain(&format!("{kind} t={t}"));
    }

    /// A recorded `out` of the play state: rebuild the logic call it came from when nothing the bot was fed explains it, then expect it.
    fn out(&mut self, p: &corpus::Packet, at: At) {
        self.bot.act.at = at;
        match p.name.as_str() {
            "keep_alive" | "pong" => {
                self.r.net_duties += 1;
                let q = if p.name == "keep_alive" {
                    &mut self.keep_alive
                } else {
                    &mut self.ping
                };
                if q.pop_front().as_deref() != Some(p.body.as_slice()) {
                    self.r.net_bad += 1;
                    self.r.note(
                        p.t,
                        "net duty",
                        format!("{} t={} answers nothing it should", p.name, p.t),
                    );
                }
                return;
            }
            _ => {}
        }
        let own = self.owned(p.cmd) && {
            let Follow { owner, bot, .. } = self;
            owner
                .as_mut()
                .is_some_and(|o| o.actor.input_of("out", &p.obj, p.cmd, bot, at) == Use::Own)
        };
        // an actor that writes the command's logic packets itself (mineflayer's activateBlock: a block_place with worldBorderHit) is
        // compared on them too
        let Some(g) = group(&p.name, Some(&p.obj)).or(if own && p.name == "block_place" {
            Some("block_place")
        } else {
            None
        }) else {
            if own {
                self.drain(&format!("out {} t={} (actor)", p.name, p.t));
            }
            return;
        };
        let pending = |s: &Self, g: &str| s.got.get(g).is_some_and(|q| !q.is_empty());
        match p.name.as_str() {
            _ if own => {}
            // mineflayer's equip / equipEmpty call their own setQuickBarSlot closure (invisible to the recorder): a held_item_slot that nothing
            // fed to the bot wrote is that call, unless the next event is the body.js frame whose hotbar key wrote it (a frame's packets precede
            // its line): decided at the next event (`settle`)
            "held_item_slot" if !pending(self, g) && p.body.len() == 2 => {
                self.unexplained_slot = Some(i64::from(i16::from_be_bytes([p.body[0], p.body[1]])));
            }
            "window_click" if !pending(self, g) => {
                let Ok(crate::proto::v767::Packet::PlayS(play_s::Packet::WindowClick(c))) =
                    V767::decode(State::Play, Dir::ToServer, p.id, &p.body)
                else {
                    return;
                };
                self.r.clicks += 1;
                // inside a craft command the craft machine writes the clicks: a click while it is idle starts the next batch
                let mut crafting = false;
                if let Some(mut cs) = self.craft.take() {
                    if cs.recipe.is_some() {
                        crafting = true;
                        if cs.machine.is_none() && !pending(self, g) {
                            cs.begin(&mut self.bot, p.t);
                        }
                    }
                    self.craft = Some(cs);
                }
                if !crafting {
                    let sync =
                        c.state_id == -1 && c.slot == -999 && c.mode == 5 && c.mouse_button == 2;
                    if !sync {
                        self.plain_clicks += 1;
                    }
                    if sync {
                        let s = self.bot.inv.sync();
                        self.bot.out.push(play_s::Packet::WindowClick(s));
                    } else if self.perturb == 3 && self.plain_clicks == 3 {
                        let mut copy = self.bot.inv.clone();
                        if let Ok(r) = copy.click(c.slot, c.mouse_button, c.mode) {
                            self.bot.out.push(play_s::Packet::WindowClick(r.packet));
                        }
                    } else if let Err(e) = self.bot.click(c.slot, c.mouse_button, c.mode) {
                        self.r
                            .note(p.t, "click", format!("t={} click failed: {e:?}", p.t));
                    }
                }
            }
            "close_window" if !pending(self, g) => {
                let x = p.body.first().map_or(0, |b| i32::from(*b));
                let inv = &mut self.bot.inv;
                let cur = inv.current.as_ref().map(|w| w.id);
                let mine = if cur.is_some_and(|i| i as u8 == x as u8) || (x == 0 && cur.is_none()) {
                    Some(inv.close())
                } else if let Some(c) = inv.close_gone(x) {
                    Some(c)
                } else {
                    inv.close_native()
                };
                if let Some(c) = mine {
                    self.bot.out.push(play_s::Packet::CloseWindow(c));
                }
            }
            _ => {}
        }
        let ctx = format!("{} t={} after {}", p.name, p.t, self.last_tick);
        self.seq_rec.push((g, p.body.clone(), ctx.clone()));
        self.expect
            .entry(g)
            .or_default()
            .push_back((p.body.clone(), ctx, p.t));
        self.drain(&format!("out-rebuild t={}", p.t));
    }

    fn tick(&mut self, tk: &Tick, at: At) {
        self.r.ticks += 1;
        if self.perturb == 4 && self.r.ticks == 50 {
            self.bot.inv.quick_bar = Some(8);
        }
        if let Some(g) = &tk.guard {
            if g.is_null() {
                self.bot.act.body.guard = None;
            } else {
                let mut fg = self.bot.act.body.guard.take().unwrap_or_default();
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
                                let (x, z) = e.at(0).str()?.split_once(',')?;
                                Some(((x.parse().ok()?, z.parse().ok()?), f(e.at(1))?))
                            })
                            .collect(),
                    )
                };
                self.bot.act.body.guard = Some(fg);
            }
        }
        let before = self.bot.act.body.entity;
        // the step; the position update waits for the `physicsTick` listeners (`resolve_update`)
        let ticked = self.bot.step(at);
        if ticked.update {
            self.pending_update = Some(at);
        }
        if let Some(o) = self.owner.as_mut() {
            o.actor.tick(&mut self.bot, at);
        }
        let e = self.bot.act.body.entity;
        let ok = ticked.stepped
            && same3(e.pos, tk.st.pos)
            && same3(e.vel, tk.st.vel)
            && e.on_ground == tk.st.on_ground
            && e.in_water == tk.st.in_water
            && e.in_lava == tk.st.in_lava
            && e.collided_h == tk.st.collided_h
            && e.collided_v == tk.st.collided_v;
        if !ok {
            self.r.body_bad += 1;
            self.r.body_span = Some(self.r.body_span.map_or((tk.k, tk.k), |s| (s.0, tk.k)));
            self.r.note(
                tk.t,
                "body",
                format!(
                    "tick k={} t={} | recorded pos={:?} vel={:?} og={} | rust pos={:?} vel={:?} og={} stepped={} guard={} | before pos={:?}",
                    tk.k, tk.t, tk.st.pos, tk.st.vel, tk.st.on_ground, e.pos, e.vel, e.on_ground, ticked.stepped, ticked.guarded, before.pos
                ),
            );
            let b = &mut self.bot.act.body.entity;
            b.pos = tk.st.pos;
            b.vel = tk.st.vel;
            b.on_ground = tk.st.on_ground;
            b.in_water = tk.st.in_water;
            b.in_lava = tk.st.in_lava;
            b.collided_h = tk.st.collided_h;
            b.collided_v = tk.st.collided_v;
        }
        if let Some(m) = check_client(&self.bot, tk) {
            self.r.client_bad += 1;
            self.r.note(tk.t, "client", format!("tick k={}: {m}", tk.k));
        }
        self.last_tick = format!("tick k={} t={}", tk.k, tk.t);
        self.drain(&format!("tick k={} t={}", tk.k, tk.t));
    }
}

/// FORMAT 4: the line numbers of the last `in` of each synchronous run (`m`): a command awaiting a packet resumes after it.
fn run_ends(path: &Path) -> Result<HashSet<u64>, String> {
    let mut ends = HashSet::new();
    let mut rd = corpus::Reader::open(path)?;
    let mut last: Option<(u64, u64)> = None;
    while let Some(ev) = rd.next() {
        if let Event::In(p) | Event::Bad(p) = ev? {
            if let Some(m) = p.batch {
                if let Some((line, lm)) = last {
                    if lm != m {
                        ends.insert(line);
                    }
                }
                last = Some((rd.line_no, m));
            }
        }
    }
    if let Some((line, _)) = last {
        ends.insert(line);
    }
    Ok(ends)
}

fn event_t(ev: &Event) -> f64 {
    match ev {
        Event::In(p) | Event::Out(p) | Event::Bad(p) => p.t,
        Event::Tick(t) => t.t,
        Event::Cmd(c) => c.t,
        Event::Res(r) => r.t,
        Event::Other { obj, .. } => f(obj.get("t")).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn event_text(ev: &Event) -> String {
    match ev {
        Event::In(p) => format!("in {} t={}", p.name, p.t),
        Event::Bad(p) => format!("bad {} t={}", p.id, p.t),
        Event::Out(p) => format!("out {} t={}", p.name, p.t),
        Event::Tick(t) => format!("tick k={} t={}", t.k, t.t),
        Event::Cmd(c) => format!("cmd {} {} t={}", c.id, c.name, c.t),
        Event::Res(r) => format!("res {} t={}", r.id, r.t),
        Event::Other { kind, obj } => {
            let s = obj.to_string();
            format!("{kind} {}", s.chars().take(160).collect::<String>())
        }
        _ => String::new(),
    }
}

impl Follow {
    /// A follower of one connection file (an empty bot until its `hello`).
    pub fn new(kit: &Arc<Kit>, file: &str, perturb: u8) -> Follow {
        let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
        Follow {
            bot: Bot::offline(shared, kit.clone(), 0, "corpus", Options::default(), 0.0),
            r: Report {
                file: file.to_string(),
                ..Report::default()
            },
            feeder: Feeder::new(),
            expect: BTreeMap::new(),
            got: BTreeMap::new(),
            seq_rec: Vec::new(),
            seq_bot: Vec::new(),
            ev_t: f64::NAN,
            last_out_t: f64::NEG_INFINITY,
            quit: false,
            held_t: Vec::new(),
            keep_alive: VecDeque::new(),
            ping: VecDeque::new(),
            craft: None,
            unexplained_slot: None,
            plain_clicks: 0,
            last_tick: "before the first tick".into(),
            t0: 0.0,
            perturb,
            ends: None,
            now: 0.0,
            n_set_slot: 0,
            n_frames: 0,
            owner: None,
            recent: VecDeque::new(),
            pending_update: None,
            held: Vec::new(),
            replaying: false,
        }
    }

    /// A fork of this follower at a command's start (L4): the bot forked, the comparison state copied (packets still to pair stay to pair),
    /// a fresh report; the command's inputs go to `actor`.
    fn fork(&self, cmd: &Cmd, by_c: bool, mut actor: Box<dyn Actor>) -> Follow {
        let mut bot = self.bot.fork();
        actor.start(cmd, &mut bot);
        let mut ids = HashSet::new();
        ids.insert(cmd.id);
        Follow {
            bot,
            r: Report {
                file: self.r.file.clone(),
                format: self.r.format,
                read_boundaries: self.r.read_boundaries,
                ..Report::default()
            },
            feeder: self.feeder.clone(),
            expect: self.expect.clone(),
            got: self.got.clone(),
            seq_rec: Vec::new(),
            seq_bot: Vec::new(),
            ev_t: self.ev_t,
            last_out_t: self.last_out_t,
            quit: false,
            held_t: Vec::new(),
            keep_alive: self.keep_alive.clone(),
            ping: self.ping.clone(),
            craft: self.craft.clone(),
            unexplained_slot: self.unexplained_slot,
            plain_clicks: self.plain_clicks,
            last_tick: self.last_tick.clone(),
            t0: self.t0,
            perturb: 0,
            ends: self.ends.clone(),
            now: self.now,
            n_set_slot: 0,
            n_frames: 0,
            owner: Some(Owner { ids, by_c, actor }),
            recent: self.recent.clone(),
            pending_update: self.pending_update,
            held: self.held.clone(),
            replaying: false,
        }
    }

    /// The file's `hello`: the bot of that username at that game speed. False: a format this replay does not drive (below 3).
    pub fn hello(
        &mut self,
        h: &corpus::Hello,
        path: &Path,
        kit: &Arc<Kit>,
    ) -> Result<bool, String> {
        self.r.format = h.format;
        if !(3..=corpus::FORMAT).contains(&h.format) {
            self.r.skipped = Some(format!("FORMAT {}", h.format));
            return Ok(false);
        }
        self.t0 = h.t0;
        let speed = h.raw.get("speed").float().unwrap_or(1.0);
        let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
        let opts = Options {
            speed,
            ..Options::default()
        };
        self.bot = Bot::offline(shared, kit.clone(), 0, &h.username, opts, 0.0);
        if h.format >= 4 {
            self.ends = Some(Arc::new(run_ends(path)?));
            self.r.read_boundaries = "recorded (m)";
        } else {
            self.r.read_boundaries = "inferred";
        }
        Ok(true)
    }

    /// mineflayer's tickPhysics: step, `physicsTick` (its synchronous listeners: reflexes that look, press keys or call helpers at once),
    /// then updatePosition. The recording shows where the update ran only by its packet, so the tick's update waits: an input event (ctl,
    /// look, call) or a packet of another group is applied before it while the update has a packet to send (its packet then follows in the
    /// recording: those inputs ran in the listeners), otherwise the update runs first; any other event runs it.
    fn resolve_update(&mut self, ev: &Event) {
        let Some(at) = self.pending_update else {
            return;
        };
        // the connection ended inside the tick (a listener quit): updatePosition writes to a closed client, nothing is sent
        if matches!(ev, Event::Other { kind, .. } if kind == "end") {
            self.pending_update = None;
            return;
        }
        // FORMAT 5's records of the work layer (registry, rules, facts) and a walker's wait write nothing: they say nothing about the update
        if info_only(ev) {
            return;
        }
        // an event of the command under test (L4) is the command's own continuation, which JS runs after the tick's update (the runner
        // resumes in a microtask after mineflayer's tick callback): the update goes first
        let of_command = match ev {
            Event::Other { obj, .. } => {
                self.owner.is_some()
                    && self.owned(obj.get("c").int().and_then(|v| u64::try_from(v).ok()))
            }
            Event::Out(p) => self.owner.is_some() && self.owned(p.cmd),
            _ => false,
        };
        let before = match ev {
            _ if of_command => false,
            Event::Other { kind, .. } if matches!(kind.as_str(), "ctl" | "look" | "call") => {
                let mut b = self.bot.act.body.clone();
                let mut o = Vec::new();
                b.tick_update(&at.clock(), &mut o);
                !o.is_empty()
            }
            Event::Out(p) => {
                p.state == "play" && group(&p.name, Some(&p.obj)).is_some_and(|g| g != "movement")
            }
            _ => false,
        };
        if !before {
            self.pending_update = None;
            self.bot.update(at);
            self.drain("update");
        }
    }

    /// Whether an input event waits for the next event before the pending update is placed: an input that is not the command's while the
    /// update alone would send nothing. A synchronous `physicsTick` listener's forced look makes the update send a `look` (JS: the reflex's
    /// first look, corpus-1202-0921-move_a MvS8 k 4752); a look of a continuation after the update leaves it silent. The update's packet
    /// coming next (a movement packet) puts the held inputs before it, anything else after it.
    fn hold(&self, ev: &Event) -> bool {
        let Some(at) = self.pending_update else {
            return false;
        };
        if self.replaying {
            return false;
        }
        let Event::Other { kind, obj } = ev else {
            return false;
        };
        if !matches!(kind.as_str(), "ctl" | "look" | "call") {
            return false;
        }
        if self.owner.is_some()
            && self.owned(obj.get("c").int().and_then(|v| u64::try_from(v).ok()))
        {
            return false;
        }
        let mut b = self.bot.act.body.clone();
        let mut o = Vec::new();
        b.tick_update(&at.clock(), &mut o);
        o.is_empty()
    }

    /// The held inputs, placed before or after the pending update by the event that follows them.
    fn release_held(&mut self, ev: Option<&Event>) {
        if self.held.is_empty() {
            return;
        }
        let held = std::mem::take(&mut self.held);
        let movement = matches!(ev, Some(Event::Out(p)) if p.state == "play" && group(&p.name, Some(&p.obj)) == Some("movement"));
        if movement {
            self.replaying = true;
            for (l, e) in &held {
                self.event(*l, e);
            }
            self.replaying = false;
        } else {
            if let Some(at) = self.pending_update.take() {
                self.bot.update(at);
                self.drain("update");
            }
            for (l, e) in &held {
                self.event(*l, e);
            }
        }
    }

    /// One event of the file (line number from 1), after `hello`.
    pub fn event(&mut self, line: u64, ev: &Event) {
        if !self.replaying {
            if !self.held.is_empty() && self.hold(ev) {
                self.held.push((line, ev.clone()));
                return;
            }
            self.release_held(Some(ev));
            if self.hold(ev) {
                self.held.push((line, ev.clone()));
                return;
            }
        }
        if !self.replaying {
            self.resolve_update(ev);
        }
        if self.recent.len() >= 16 {
            self.recent.pop_front();
        }
        self.recent.push_back(format!("{line}: {}", event_text(ev)));
        let t = event_t(ev);
        match ev {
            Event::Out(p) => self.last_out_t = self.last_out_t.max(p.t),
            Event::Other { kind, obj } if kind == "end" => {
                self.quit = obj.get("reason").str() == Some("disconnect.quitting")
            }
            _ => {}
        }
        if !t.is_nan() {
            self.ev_t = t;
            // the position_look held back after a death fires on its own timer (mineflayer's dig timers are recorded events)
            let at = self.at(t, self.now);
            self.bot.act.at = at;
            self.bot.act.body.poll(&at.clock(), &mut self.bot.out);
            self.drain("delayed");
            // a craft resumes after the run of packets that met its wait (FORMAT 4: at the run's last `in`, below; FORMAT 3: inferred as the
            // next event that is not an `in`), or at its 1 s deadline
            if let Some(mut cs) = self.craft.take() {
                if self.ends.is_none() && !matches!(ev, Event::In(_) | Event::Bad(_)) {
                    cs.poll(&mut self.bot, t);
                } else {
                    cs.poll_due(&mut self.bot, t);
                }
                self.craft = Some(cs);
                self.drain("craft");
            }
        }
        self.settle(ev);
        let at = self.at(t, self.now);
        let other = match ev {
            Event::Cmd(_) | Event::Res(_) => true,
            Event::Other { kind, .. } => matches!(kind.as_str(), "temps" | "bot" | "fact"),
            _ => false,
        };
        if other && self.owner.is_some() {
            let Follow { owner, bot, .. } = self;
            if let Some(o) = owner.as_mut() {
                o.actor.event(ev, bot, at);
            }
            self.drain("actor event");
        }
        match ev {
            Event::In(p) | Event::Bad(p) => {
                if p.state == "play" && p.name == "keep_alive" {
                    self.keep_alive.push_back(p.body.clone());
                }
                if p.state == "play" && p.name == "ping" {
                    self.ping.push_back(p.body.clone());
                }
                if p.name == "set_slot" {
                    self.n_set_slot += 1;
                    if self.perturb == 1 && (5..=15).contains(&self.n_set_slot) {
                        return;
                    }
                }
                let Follow { feeder, bot, .. } = self;
                feeder.inbound_to(p, &mut |i: Incoming<V767>| bot.feed(i, at));
                if let Some(o) = self.owner.as_mut() {
                    o.actor.inbound(&mut self.bot);
                }
                if self.ends.as_ref().is_some_and(|e| e.contains(&line)) {
                    if let Some(mut cs) = self.craft.take() {
                        cs.poll(&mut self.bot, t);
                        self.craft = Some(cs);
                    }
                }
                self.drain(&format!("in {} t={}", p.name, p.t));
            }
            Event::Out(p) if p.state == "play" => self.out(p, at),
            Event::Cmd(c) => {
                if let Some(o) = self.owner.as_mut() {
                    // a command started while the one under test runs: inside it (its inputs are the command's too)
                    o.ids.insert(c.id);
                }
                if c.layer == "run" && c.depth == 0 && c.name == "craft" {
                    self.r.crafts += 1;
                    self.craft = Some(CraftSession::start(&self.bot.inv, c.id, &c.args));
                }
            }
            Event::Res(r) if self.craft.as_ref().is_some_and(|cs| cs.cmd == r.id) => {
                self.craft = None
            }
            Event::Other { kind, obj }
                if matches!(kind.as_str(), "ctl" | "look" | "call" | "frame" | "timer") =>
            {
                if kind == "frame" {
                    self.n_frames += 1;
                    if self.perturb == 5 && (10..=40).contains(&self.n_frames) {
                        return;
                    }
                }
                self.input(kind, obj, at)
            }
            Event::Other { kind, obj } if kind == "end" => {
                self.bot.feed(
                    Incoming::Closed(obj.get("reason").str().unwrap_or("").to_string()),
                    at,
                );
            }
            Event::Tick(tk) => {
                self.now = tk.now.unwrap_or(self.now);
                let at = self.at(t, self.now);
                self.tick(tk, at);
            }
            _ => {}
        }
    }

    /// The end of the file (or of a command, L4): pairs what is left, the total order, the alive mirror.
    pub fn finish(&mut self) {
        let (quit, last) = (self.quit, self.last_out_t);
        self.finish_with(quit, last);
    }

    /// [`Follow::finish`] with the connection's end given: `quit` (it ended `disconnect.quitting`) and `last` (the time of its last
    /// recorded outbound packet). An L4 fork ends at its command's result, before the file's end: l4 finishes it as quitting at the
    /// last packet so far and checks the assumption at the end of the file.
    pub fn finish_with(&mut self, quit: bool, last: f64) {
        self.release_held(None);
        if let Some(at) = self.pending_update.take() {
            self.bot.update(at);
        }
        self.drain("end");
        self.r.alive_drift = self.bot.alive_drift();
        // after the client's own quit (Report::after_quit): the bot's packets left over past the last recorded one, its trailing packets in
        // the total order, the held checks past it
        if quit {
            let mut first = f64::INFINITY;
            for (g, exp) in &self.expect {
                let after = self
                    .got
                    .get(g)
                    .is_some_and(|q| !q.is_empty() && q.iter().all(|x| x.2 > last));
                if exp.is_empty() && after {
                    if let Some(q) = self.got.get_mut(g) {
                        self.r.after_quit += q.len() as u64;
                        first = q.iter().map(|x| x.2).fold(first, f64::min);
                        q.clear();
                    }
                }
            }
            while self.seq_bot.len() > self.seq_rec.len()
                && self.seq_bot.last().is_some_and(|x| x.2 > last)
            {
                if let Some(x) = self.seq_bot.pop() {
                    first = first.min(x.2);
                }
            }
            let late = self.held_t.iter().filter(|t| **t > last).count() as u64;
            first = self
                .held_t
                .iter()
                .filter(|t| **t > last)
                .fold(first, |a, t| a.min(*t));
            if first.is_finite() {
                self.r.after_quit_t = Some(first);
            }
            if late > 0 {
                self.r.held_bad -= late;
                self.r.after_quit += late;
                if self.r.held_bad == 0 {
                    self.r.first.retain(|x| !x.1.starts_with("held"));
                }
            }
        }
        for (g, exp) in &self.expect {
            let got = self.got.get(g).map_or(0, |x| x.len());
            if !exp.is_empty() || got > 0 {
                let at = exp.front().map_or(f64::INFINITY, |x| x.2);
                let msg = format!(
                    "[{g}] after {} equal: {} recorded left over (first {:?}), {} rust left over (first {:?})",
                    self.r.by_group.get(g).copied().unwrap_or(0),
                    exp.len(),
                    exp.front().map(|x| &x.1),
                    got,
                    self.got.get(g).and_then(|x| x.front()).map(|x| &x.1)
                );
                *self.r.bad_by_group.entry(g).or_default() += 1;
                self.r.note(at, &format!("packet [{g}] left over"), msg);
            }
        }
        let n = self.seq_rec.len().min(self.seq_bot.len());
        let first = (0..n).find(|&i| {
            self.seq_rec[i].0 != self.seq_bot[i].0 || self.seq_rec[i].1 != self.seq_bot[i].1
        });
        self.r.total_order_bad = match first {
            Some(i) => Some(format!(
                "#{i}: recorded [{}] {} | rust [{}] {:?}",
                self.seq_rec[i].0, self.seq_rec[i].2, self.seq_bot[i].0, self.seq_bot[i].1
            )),
            None if self.seq_rec.len() != self.seq_bot.len() => Some(format!(
                "lengths: recorded {} rust {}",
                self.seq_rec.len(),
                self.seq_bot.len()
            )),
            None => None,
        };
    }
}

/// L2: one connection file through one bot. `perturb`: see [`Follow::perturb`].
pub fn replay(path: &Path, kit: &Arc<Kit>, perturb: u8) -> Result<Report, String> {
    let mut fl = Follow::new(kit, &path.display().to_string(), perturb);
    let mut rd = corpus::Reader::open(path)?;
    while let Some(ev) = rd.next() {
        let ev = ev?;
        if let Event::Hello(h) = &ev {
            if !fl.hello(h, path, kit)? {
                return Ok(fl.r);
            }
            continue;
        }
        fl.event(rd.line_no, &ev);
    }
    fl.finish();
    Ok(fl.r)
}

/// A file's verdict: (any mismatch, excused by [`KNOWN`]).
pub fn verdict(r: &Report) -> (bool, bool) {
    let mismatch = r.body_bad > 0
        || r.client_bad > 0
        || !r.bad_by_group.is_empty()
        || r.net_bad > 0
        || r.crosshair_bad > 0
        || r.dig_time_bad > 0
        || r.held_bad > 0
        || r.alive_drift > 0
        || r.skipped.as_deref().is_some_and(|s| s.starts_with("error"));
    let excused = KNOWN
        .iter()
        .find(|k| r.file.contains(k.0))
        .is_some_and(|k| {
            r.body_span.is_none_or(|s| s.1 <= k.1)
                && r.client_bad == 0
                && r.crosshair_bad == 0
                && r.dig_time_bad == 0
                && r.held_bad == 0
                && r.alive_drift == 0
                && r.net_bad == 0
                && r.bad_by_group.keys().all(|g| *g == "movement")
        });
    (mismatch, excused)
}

/// The L4 result of one command.
#[derive(Clone, Debug)]
pub struct CmdResult {
    pub id: u64,
    pub name: String,
    pub layer: String,
    /// ticks the command ran (recorded)
    pub ticks: u64,
    /// the fork's packets equal to the recorded ones, in total order, before the first divergence
    pub packets: u64,
    /// the first divergence (None: none until the result), with the events before it
    pub divergence: Option<String>,
    /// the actor's result differed from the recorded one
    pub result: Option<String>,
}

/// The L4 result of one connection file.
#[derive(Clone, Debug, Default)]
pub struct L4Report {
    pub file: String,
    pub format: i64,
    pub commands: Vec<CmdResult>,
    /// the recorded bot's own L2 report (the reference the forks start from)
    pub reference: Report,
}

/// Which recorded commands an L4 run tests: an actor for a top-level command (`cmd` with no tested command running), or None to skip it.
pub type Actors<'a> = dyn Fn(&Cmd) -> Option<Box<dyn Actor>> + 'a;

/// L4: every top-level action-layer command of one file, replayed on a fork of the recorded bot from the recorded state, its inputs through
/// the actor `actors` gives it; compared until the first divergence (module doc).
pub fn l4(path: &Path, kit: &Arc<Kit>, actors: &Actors<'_>) -> Result<L4Report, String> {
    let mut fl = Follow::new(kit, &path.display().to_string(), 0);
    let mut out = L4Report {
        file: path.display().to_string(),
        ..L4Report::default()
    };
    // the forks under way: (cmd, start tick, follower, first divergence seen)
    let mut forks: Vec<(Cmd, u64, Follow)> = Vec::new();
    // commands whose packets or held checks after the last recorded outbound packet were not compared: (index, earliest time)
    let mut late: Vec<(usize, f64)> = Vec::new();
    let mut rd = corpus::Reader::open(path)?;
    while let Some(ev) = rd.next() {
        let ev = ev?;
        let line = rd.line_no;
        if let Event::Hello(h) = &ev {
            out.format = h.format;
            if !fl.hello(h, path, kit)? {
                out.reference = fl.r;
                return Ok(out);
            }
            continue;
        }
        // the recorded bot first (it writes the world the forks read), then each fork
        fl.event(line, &ev);
        for (_, _, f) in forks.iter_mut() {
            f.event(line, &ev);
        }
        match &ev {
            Event::Cmd(c)
                if matches!(c.layer.as_str(), "execute" | "run" | "nav" | "work")
                    && forks.is_empty() =>
            {
                if let Some(a) = actors(c) {
                    let k = fl.r.ticks;
                    forks.push((c.clone(), k, fl.fork(c, out.format >= 4, a)));
                }
            }
            Event::Res(r) => {
                if let Some(i) = forks.iter().position(|x| x.0.id == r.id) {
                    let (c, k, mut f) = forks.swap_remove(i);
                    let result = f.owner.as_mut().and_then(|o| o.actor.end(r, &mut f.bot));
                    // as if the connection ended here by the client's quit (Report::after_quit); checked at the file's end
                    f.finish_with(true, fl.last_out_t);
                    if let Some(t) = f.r.after_quit_t {
                        late.push((out.commands.len(), t));
                    }
                    let n = f.seq_rec.len().min(f.seq_bot.len());
                    let first = (0..n).find(|&j| {
                        f.seq_rec[j].0 != f.seq_bot[j].0 || f.seq_rec[j].1 != f.seq_bot[j].1
                    });
                    let (mismatch, _) = verdict(&f.r);
                    let divergence = match (first, mismatch || f.r.total_order_bad.is_some()) {
                        (_, false) => None,
                        (Some(j), _) => Some(format!(
                            "packet #{j} (total order): recorded [{}] {} | rust [{}] {:?}; first per kind: {:?}; events before the end: {:?}",
                            f.seq_rec[j].0,
                            f.seq_rec[j].2,
                            f.seq_bot[j].0,
                            f.seq_bot[j].1,
                            f.r.first.first().map(|x| &x.1),
                            f.recent
                        )),
                        (None, true) => Some(format!(
                            "{}; first per kind: {:?}; events before the end: {:?}",
                            f.r.total_order_bad.as_deref().unwrap_or("state"),
                            f.r.first.first().map(|x| &x.1),
                            f.recent
                        )),
                    };
                    out.commands.push(CmdResult {
                        id: c.id,
                        name: c.name.clone(),
                        layer: c.layer.clone(),
                        ticks: fl.r.ticks.saturating_sub(k),
                        packets: first.unwrap_or(n) as u64,
                        divergence,
                        result,
                    });
                }
            }
            _ => {}
        }
    }
    fl.finish();
    // the connection did not end by the client's quit, or wrote again after them: they were divergences
    for (i, t) in late {
        if !fl.quit || fl.last_out_t >= t {
            if let Some(c) = out.commands.get_mut(i) {
                c.divergence.get_or_insert_with(|| {
                    format!("packets or held items after the last recorded outbound packet ({t}), and the connection wrote on or did not end by a quit")
                });
            }
        }
    }
    out.reference = fl.r;
    Ok(out)
}
