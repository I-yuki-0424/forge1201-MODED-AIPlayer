//! One bot, assembled (docs/proposed/bot-rust/bot.md): its connection and client state (`client::Session`: State, its place in the shared
//! world store, the Registry), its inventory (`client::inv::Inventory`) and its body (`act`: `Body` with the fall guard, the per-command
//! `Inputs`, mineflayer's `Digger`, the bot's own predictions `Overlay`, the clock `TimeScale`), wired the way the JS bot wires mineflayer's
//! plugins on Fabric 1.21.1:
//!
//! - every play packet is decoded once by net and dispatched in arrival order: world store, State, inventory, act (`client::hooks`); the act
//!   hook ([`Act`]) clears the bot's predictions and ends its dig on a server update of a cell, keeps the body's facts and runs the body's
//!   packet handlers (teleport, death, knockback ...);
//! - the body owns teleport_confirm and the position_look after it (net's `confirm_teleport` is off for a bot);
//! - `bot.isAlive` is the State's (`State::is_alive`); `Body::alive` is a mirror that the same packets set the same way: [`Bot::alive_drift`]
//!   counts packets after which they differ (the L2 replay asserts 0);
//! - `bot.quickBarSlot` is the inventory's (`Inventory::quick_bar`); `Body::quick_bar_slot` mirrors it, written through after every frame and
//!   every inventory action ([`Bot::select`] is `setQuickBarSlot`; mineflayer's equip changes it through the same function);
//! - every packet any part writes goes through [`Bot::flush`] to the one connection, in the order the parts wrote it.
//!
//! Time is explicit ([`At`]): the live scheduler (`host::sched`) passes the real clock, the corpus replay the recorded one, through the same code.

use crate::act::body::Ticked;
use crate::act::digger::Done;
use crate::act::inputs::{self, Ctx, Frame, Held, Hit, InvChange, Target};
use crate::act::{
    Attr, Body, Clock, Digger, Facts, FallGuard, GameMode, Inputs, Key, Modifier, Overlay,
    TimeScale,
};
use crate::client::hooks::View;
use crate::client::inv::{InvError, Inventory, Item, ItemTable};
use crate::client::{ActHook, Session, Shared};
use crate::data::{table_rows, DigIndex, Registry};
use crate::net::{Channels, Config, Incoming, LoginPluginHook};
use crate::proto::v767::{play_c, play_s, types, V767};
use crate::world::{BotId, World};
use aipcore::table::Table;
use aipcore::world::World as _;
use std::collections::HashMap;
use std::sync::Arc;

/// The tables every bot of a host reads (built once from the vanilla Registry: on vanilla 1.21.1 the server does not define blocks or items,
/// only dynamic registries such as dimension types and biomes, which the Session's Registry holds).
pub struct Kit {
    pub reg: Arc<Registry>,
    pub table: Table,
    pub dig: DigIndex,
    pub items: Arc<ItemTable>,
}

impl Kit {
    pub fn new(reg: Arc<Registry>) -> Result<Kit, String> {
        let rows = table_rows(&reg);
        let table = rows.table().map_err(str::to_string)?;
        Ok(Kit {
            items: Arc::new(ItemTable::new(&reg)),
            dig: rows.dig,
            table,
            reg,
        })
    }
}

/// One moment of the bot's clocks: `real` (ms, monotonic: what the clock scale integrates), `wall` (epoch ms, `Date.now()`: the respawn delay
/// and mineflayer's dig timers), `now` (ms of game time, `performance.now()` as time_scale.js scales it: the one-second position update).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct At {
    pub real: f64,
    pub wall: f64,
    pub now: f64,
}

impl At {
    pub fn clock(&self) -> Clock {
        Clock {
            now: self.now,
            wall: self.wall,
        }
    }
}

/// How a bot is set up (mineflayer's createBot options and what src/work/service/bots.js adds).
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// mineflayer's `respawn` (default true): ask to respawn after a death
    pub auto_respawn: bool,
    /// install the fall guard at spawn (src/build/fallguard.js; the work bots of src/work/service/bots.js)
    pub fall_guard: bool,
    /// `bot.physicsEnabled`
    pub physics: bool,
    /// GAME_SPEED at start (time_scale.js)
    pub speed: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            auto_respawn: true,
            fall_guard: true,
            physics: true,
            speed: 1.0,
        }
    }
}

/// What the logic above learns from the body between calls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    /// mineflayer's dig ended (finish timer, the server cleared the cell, or stopDigging)
    Dig(Done, [i32; 3]),
}

/// The act part of a bot: the Session's act hook. Fields are public for the replay and the logic.
#[derive(Clone)]
pub struct Act {
    pub body: Body,
    pub digger: Digger,
    pub overlay: Overlay,
    pub clock: TimeScale,
    /// the bot's own attributes and effects as the body reads them (refreshed from the State after each own attribute / effect packet)
    pub attrs: Vec<Attr>,
    pub effects: Vec<(i32, i32)>,
    pub opts: Options,
    /// the moment of the item being handled
    pub at: At,
    pub notes: Vec<Note>,
    /// packets after which `Body::alive` differed from `State::is_alive` (must stay 0)
    pub alive_drift: u64,
    /// the dimension type index of the last login / respawn (blocks.js's world switch)
    dimension: Option<i32>,
    /// B2 (unit b2mbfall, diagnostics, FALL_TRACE=1 only): the last cells that became air on this connection (cell, wall ms, predicted)
    pub gone: std::collections::VecDeque<([i32; 3], f64, bool)>,
}

/// FALL_TRACE=1: the act part keeps the last cells that became air, for the fall reflex's note (diagnosis, unit b2mbfall).
pub fn fall_trace() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("FALL_TRACE").is_ok_and(|v| v == "1"))
}

/// mineflayer's game mode from the State's name.
pub fn game_mode(name: Option<&str>) -> GameMode {
    match name {
        Some("creative") => GameMode::Creative,
        Some("adventure") => GameMode::Adventure,
        Some("spectator") => GameMode::Spectator,
        _ => GameMode::Survival,
    }
}

/// The body's facts of one tick from the State and the act part's own copies (`boots`: the inventory's feet slot holds leather boots), as
/// src/native/physics/index.js reads them (food 20 when unknown is the physics' default; dimension and min y from `bot.game`).
pub fn facts_of<'a>(
    attrs: &'a [Attr],
    effects: &'a [(i32, i32)],
    physics: bool,
    st: &crate::client::State,
    boots: bool,
) -> Facts<'a> {
    Facts {
        game_mode: game_mode(st.game.game_mode.as_deref()),
        food: st.food.map(f64::from),
        attributes: attrs,
        effects,
        feet_leather_boots: boots,
        depth_strider: 0.0,
        ultra_warm: st
            .game
            .dimension
            .as_deref()
            .is_some_and(|d| d.contains("nether")),
        min_y: st.game.min_y.map_or(-64.0, f64::from),
        physics_enabled: physics,
    }
}

impl Act {
    fn new(reg: &Registry, opts: Options, real: f64) -> Act {
        let mut body = Body::new(reg);
        body.auto_respawn = opts.auto_respawn;
        Act {
            body,
            digger: Digger::new(),
            overlay: Overlay::default(),
            clock: TimeScale::new(real, opts.speed),
            attrs: Vec::new(),
            effects: Vec::new(),
            opts,
            at: At::default(),
            notes: Vec::new(),
            alive_drift: 0,
            dimension: None,
            gone: std::collections::VecDeque::new(),
        }
    }

    fn refresh_facts(&mut self, st: &crate::client::State) {
        self.attrs.clear();
        self.effects.clear();
        if let Some(me) = st.me() {
            for a in me.attributes() {
                self.attrs.push(Attr {
                    key: a.key.clone(),
                    value: a.value,
                    modifiers: a
                        .modifiers
                        .iter()
                        .map(|m| Modifier {
                            id: m.uuid.clone(),
                            amount: m.amount,
                            operation: i32::from(m.operation),
                        })
                        .collect(),
                });
            }
            for e in me.effects() {
                self.effects.push((e.id, e.amplifier));
            }
        }
    }

    fn note_gone(&mut self, cell: [i32; 3], state: u32, predicted: bool) {
        if fall_trace() {
            let p = self.body.entity.pos;
            if (f64::from(cell[0]) + 0.5 - p[0]).abs() <= 3.0
                && (f64::from(cell[2]) + 0.5 - p[2]).abs() <= 3.0
                && (f64::from(cell[1]) - p[1]).abs() <= 4.0
            {
                eprintln!(
                    "[fall-trace] cell {},{},{} state {state} {} wall {} feet {:.2},{:.2},{:.2}",
                    cell[0],
                    cell[1],
                    cell[2],
                    if predicted { "predicted" } else { "server" },
                    self.at.wall,
                    p[0],
                    p[1],
                    p[2]
                );
            }
        }
        if state == 0 && fall_trace() {
            if self.gone.len() >= 32 {
                self.gone.pop_front();
            }
            self.gone.push_back((cell, self.at.wall, predicted));
        }
    }

    /// A server update of `cell` on this bot's connection: its prediction there is gone; mineflayer's `blockUpdate:<pos>` reaches the dig.
    fn server_cell(&mut self, cell: [i32; 3], state: u32) {
        self.overlay.server_cell(cell);
        self.note_gone(cell, state, false);
        if let Some(d) = self.digger.block_update(cell, state, self.at.wall) {
            self.notes.push(Note::Dig(d, cell));
        }
    }

    /// The bot predicts `state` at `cell` (mineflayer's `_updateBlockState`: its own world, then `blockUpdate`).
    pub fn predict(&mut self, cell: [i32; 3], state: u32) {
        self.overlay.predict(cell, state);
        self.note_gone(cell, state, true);
        if let Some(d) = self.digger.block_update(cell, state, self.at.wall) {
            self.notes.push(Note::Dig(d, cell));
        }
    }
}

impl ActHook for Act {
    fn packet(&mut self, p: &play_c::Packet, v: &View<'_>, out: &mut Vec<play_s::Packet>) {
        use play_c::Packet as P;
        let me = v.state.me;
        match p {
            P::MapChunk(m) => self.overlay.server_column(m.x, m.z),
            P::UnloadChunk(u) => self.overlay.server_column(u.chunk_x, u.chunk_z),
            P::BlockChange(b) => {
                self.server_cell([b.location.x, b.location.y, b.location.z], b.type_ as u32)
            }
            P::MultiBlockChange(m) => {
                let cc = &m.chunk_coordinates;
                for &rec in &m.records {
                    let r = rec as i64;
                    let c = [
                        cc.x * 16 + ((r >> 8) & 15) as i32,
                        cc.y * 16 + (r & 15) as i32,
                        cc.z * 16 + ((r >> 4) & 15) as i32,
                    ];
                    self.server_cell(c, (r >> 12) as u32);
                }
            }
            P::Explosion(x) => {
                // mineflayer sets every affected cell to air in its world (blockUpdate each): the store did, the predictions and the dig follow
                let (bx, by, bz) = (x.x.floor() as i32, x.y.floor() as i32, x.z.floor() as i32);
                for o in &x.affected_block_offsets {
                    self.server_cell(
                        [
                            bx + i32::from(o.x),
                            by + i32::from(o.y),
                            bz + i32::from(o.z),
                        ],
                        0,
                    );
                }
            }
            P::SpawnEntity(e) if fall_trace() => {
                // B2 (unit b2mbfall, diagnostics): a falling block (gravel, sand ...) and the state it carries
                if v.reg
                    .entity_by_name("falling_block")
                    .is_some_and(|f| f.internal_id as i32 == e.type_)
                {
                    eprintln!(
                        "[fall-trace] falling_block at {:.1},{:.1},{:.1} state {} {}",
                        e.x,
                        e.y,
                        e.z,
                        e.object_data,
                        v.reg
                            .block_of_state(e.object_data as u32)
                            .map_or("?", |b| b.name.as_str())
                    );
                }
            }
            P::SetTickingState(s) => {
                self.clock
                    .ticking_state(self.at.real, f64::from(s.tick_rate));
            }
            P::EntityUpdateAttributes(_) | P::EntityEffect(_) | P::RemoveEntityEffect(_) => {
                self.refresh_facts(v.state)
            }
            P::Login(l) => {
                self.dimension = Some(l.world_state.dimension);
                self.overlay.clear();
                self.refresh_facts(v.state);
            }
            // blocks.js: another dimension type switches mineflayer's world (its predictions go with it); the same type keeps it
            P::Respawn(r) if self.dimension != Some(r.world_state.dimension) => {
                self.dimension = Some(r.world_state.dimension);
                self.overlay.clear();
            }
            _ => {}
        }
        let alive_before = self.body.alive;
        let clock = self.at.clock();
        // the body's packet handlers read the game mode (knockback) and whether the physics is on
        let facts = Facts {
            game_mode: game_mode(v.state.game.game_mode.as_deref()),
            physics_enabled: self.opts.physics,
            ..Facts::default()
        };
        self.body.packet(p, &clock, &facts, out);
        if let P::UpdateHealth(h) = p {
            // health.js `spawn`: bots.js installs the fall guard on it
            if h.health > 0.0 && self.body.guard.is_none() && self.opts.fall_guard {
                self.body.guard = Some(FallGuard::default());
            }
            // mineflayer's digging plugin stops a dig on death
            if h.health <= 0.0 && alive_before {
                if let Some(d) = self.digger.stop(self.at.wall, out) {
                    self.notes.push(Note::Dig(d, [0; 3]));
                }
            }
        }
        if me.is_some() && self.body.alive != v.state.is_alive {
            self.alive_drift += 1;
        }
    }
}

/// The level of an enchantment on a stack as src/native/dig.js `enchantLevel` reads it on 1.21.1: prismarine-item's `enchants` is the
/// `enchantments` component's list, each id named through minecraft-data's static table; the first entry of that name, its level.
pub fn enchant_level(reg: &Registry, it: Option<&Item>, name: &str) -> f64 {
    let Some(it) = it else { return 0.0 };
    for c in &it.wire.components {
        if let types::SlotComponentData::Enchantments(e) = &c.data {
            for x in &e.enchantments {
                let n = u32::try_from(x.id)
                    .ok()
                    .and_then(|id| reg.enchantments().iter().find(|d| d.id == id));
                if n.is_some_and(|d| d.name == name) {
                    return f64::from(x.level);
                }
            }
            return 0.0;
        }
    }
    0.0
}

/// How a bot reaches its server: net's configuration, the login-plugin hook (FML3 later) and the plugin channels.
pub struct Link {
    pub cfg: Config,
    pub hook: Box<dyn LoginPluginHook>,
    pub channels: Channels,
}

impl Link {
    /// An offline-mode vanilla connection (no login plugins, no channels).
    pub fn offline(addr: &str, name: &str) -> Link {
        Link {
            cfg: Config::offline(addr, name),
            hook: Box::new(crate::net::NotUnderstood),
            channels: Channels::default(),
        }
    }
}

/// Counters of one bot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub ticks: u64,
    pub stepped: u64,
    pub sent: u64,
    /// packets the connection refused (wrong state, closed)
    pub send_errors: u64,
}

/// One bot (module doc).
pub struct Bot {
    pub kit: Arc<Kit>,
    pub session: Session,
    pub inv: Inventory,
    pub act: Act,
    /// body.js `Body` objects by the logic's number (one per command)
    pub inputs: HashMap<i64, Inputs>,
    /// what the parts wrote and [`Bot::flush`] has not sent yet, in order
    pub out: Vec<play_s::Packet>,
    /// offline (replay): what was flushed, in order
    pub sent: Vec<play_s::Packet>,
    pub stats: Stats,
}

impl Bot {
    /// A bot over a recorded or scripted stream (feed it with [`Bot::feed`]; flushed packets collect in [`Bot::sent`]).
    pub fn offline(
        shared: Arc<Shared>,
        kit: Arc<Kit>,
        id: BotId,
        username: &str,
        opts: Options,
        real: f64,
    ) -> Bot {
        let mut session = Session::offline(shared, id, "corpus", username, opts.speed);
        // the respawn request after a death is the body's (health.js through the physics plugin's order); the State's duty stays for win_game
        session.state.auto_respawn = false;
        Bot {
            inv: Inventory::with_table(kit.items.clone()),
            act: Act::new(&kit.reg, opts, real),
            kit,
            session,
            inputs: HashMap::new(),
            out: Vec::new(),
            sent: Vec::new(),
            stats: Stats::default(),
        }
    }

    /// Connects (net runs login and configuration on its own thread, with `confirm_teleport` off: the body confirms).
    pub fn connect(
        shared: Arc<Shared>,
        kit: Arc<Kit>,
        id: BotId,
        link: Link,
        opts: Options,
        real: f64,
    ) -> std::io::Result<Bot> {
        let Link {
            mut cfg,
            hook,
            channels,
        } = link;
        cfg.confirm_teleport = false;
        cfg.echo_teleport = false;
        let mut b = Bot::offline(shared.clone(), kit, id, &cfg.name.clone(), opts, real);
        b.session = Session::connect(shared, id, cfg, hook, channels, opts.speed)?;
        b.session.state.auto_respawn = false;
        Ok(b)
    }

    /// An offline copy of this bot at this moment (rec::l4: a command replayed from the recorded state): the same client state, inventory,
    /// body, inputs and clocks; it reads the world this bot writes and never writes it (`Session::fork`). Nothing unsent is copied.
    pub fn fork(&self) -> Bot {
        Bot {
            kit: self.kit.clone(),
            session: self.session.fork(),
            inv: self.inv.clone(),
            act: self.act.clone(),
            inputs: self.inputs.clone(),
            out: Vec::new(),
            sent: Vec::new(),
            stats: Stats::default(),
        }
    }

    pub fn is_live(&self) -> bool {
        self.session.conn().is_some()
    }
    pub fn is_closed(&self) -> bool {
        self.session.conn().is_some_and(|c| c.is_closed())
    }
    /// `bot.isAlive` (one source: the State)
    pub fn alive(&self) -> bool {
        self.session.state.is_alive
    }
    pub fn alive_drift(&self) -> u64 {
        self.act.alive_drift
    }
    /// The bot's game-time clock at real time `real` (time_scale.js `performance.now()`).
    pub fn now(&self, real: f64) -> f64 {
        self.act.clock.now(real)
    }
    /// The real period of the physics poll (ms): 50 / the server's tick rate factor.
    pub fn period(&self) -> f64 {
        self.act.clock.period()
    }

    /// One item from net (or a recorded stream) at `at`, through the Session to the parts; their answers queue in order.
    pub fn feed(&mut self, inc: Incoming<V767>, at: At) {
        self.act.at = at;
        let Bot {
            session,
            inv,
            act,
            out,
            ..
        } = self;
        session.feed_with(inc, inv, act, out);
        self.slot_from_inv();
        for d in self.session.state.take_duties() {
            self.out.push(crate::client::duty_packet(d));
        }
    }

    /// Live: drains what the connection delivered (in order), then fires the timers due; sends what that produced. Returns items handled.
    pub fn poll(&mut self, at: At) -> usize {
        let mut n = 0;
        while let Some(i) = self.session.recv() {
            self.feed(i, at);
            n += 1;
        }
        self.timers(at);
        self.flush();
        n
    }

    /// The timers due at `at` (wall clock, as JS's setTimeout / setInterval): the position_look held back after a death, mineflayer's dig
    /// swing and finish (a finish predicts air at the cell in the bot's own world).
    pub fn timers(&mut self, at: At) {
        self.act.at = at;
        self.act.body.poll(&at.clock(), &mut self.out);
        if let Some((d, cell)) = self.act.digger.poll(at.wall, &mut self.out) {
            self.act.predict(cell, 0);
            self.act.notes.push(Note::Dig(d, cell));
        }
    }

    /// The next wall time a timer is due, if any.
    pub fn next_timer(&self) -> Option<f64> {
        match (self.act.body.due(), self.act.digger.next_due()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Sends what the parts wrote, in order (offline: into [`Bot::sent`]).
    pub fn flush(&mut self) {
        if self.out.is_empty() {
            return;
        }
        if self.is_live() {
            for p in self.out.drain(..) {
                self.stats.sent += 1;
                if self.session.send_owned(p).is_err() {
                    self.stats.send_errors += 1;
                }
            }
        } else {
            self.stats.sent += self.out.len() as u64;
            self.sent.append(&mut self.out);
        }
    }

    /// One physics tick (mineflayer's physics loop at the server's rate): the step and the position update, on the bot's own view of the world.
    pub fn tick(&mut self, at: At) -> Ticked {
        let t = self.step(at);
        if t.update {
            self.update(at);
        }
        t
    }

    /// The position update of the tick whose step ran (physics.js `updatePosition`, after the `physicsTick` listeners: [`Bot::step`]).
    pub fn update(&mut self, at: At) {
        self.act.at = at;
        self.act.body.tick_update(&at.clock(), &mut self.out);
    }

    /// The step of a physics tick alone; mineflayer's `physicsTick` listeners run before [`Bot::update`] (`Ticked::update` says it is due).
    pub fn step(&mut self, at: At) -> Ticked {
        self.act.at = at;
        self.stats.ticks += 1;
        let boots = self
            .inv
            .inventory
            .slot(8)
            .is_some_and(|i| &*i.name == "leather_boots");
        let Bot {
            session,
            act,
            kit,
            out,
            ..
        } = self;
        let Some(world) = session.world() else {
            return Ticked::default();
        };
        let facts = facts_of(
            &act.attrs,
            &act.effects,
            act.opts.physics,
            &session.state,
            boots,
        );
        let mut view = act.overlay.over(world.snapshot_for(session.bot));
        let t = act
            .body
            .tick_step(&kit.reg, &kit.table, &mut view, &facts, out);
        if t.stepped {
            self.stats.stepped += 1;
        }
        t
    }

    // ---- the body's inputs (what the logic calls)

    /// The quick bar slot as the inventory holds it, into the body's mirror.
    fn slot_from_inv(&mut self) {
        self.act.body.quick_bar_slot = self.inv.quick_bar.map(i32::from);
    }
    /// The body's quick bar slot (a frame's hotbar key) into the inventory.
    fn slot_from_body(&mut self) {
        self.inv.quick_bar = self
            .act
            .body
            .quick_bar_slot
            .and_then(|s| u8::try_from(s).ok());
    }

    /// `bot.setControlState(key, v)`.
    pub fn set_control(&mut self, k: Key, v: bool) {
        self.act.body.set_control(k, v, &mut self.out);
    }
    /// `bot.look(yaw, pitch, force)`.
    pub fn look(&mut self, yaw: f64, pitch: f64, force: bool) -> bool {
        self.act.body.look(yaw, pitch, force)
    }
    /// `bot.setQuickBarSlot(slot)` (simple_inventory.js; mineflayer's equip calls the same function): held_item_slot when it changes.
    pub fn select(&mut self, slot: i64) {
        if let Some(p) = self.inv.select(slot) {
            self.out.push(play_s::Packet::HeldItemSlot(p));
        }
        self.slot_from_inv();
    }
    /// `bot.clickWindow(slot, button, mode)` through the native client.
    pub fn click(
        &mut self,
        slot: i16,
        button: i8,
        mode: i32,
    ) -> Result<crate::client::inv::Click, InvError> {
        let c = self.inv.click(slot, button, mode)?;
        self.out.push(play_s::Packet::WindowClick(c.packet.clone()));
        Ok(c)
    }
    /// An inventory strategy (ops: transfer, equip, deposit ...) run to its end: its packets go out in order, the body's slot follows.
    pub fn inv_op<R>(
        &mut self,
        f: impl FnOnce(&mut Inventory, &mut Vec<play_s::Packet>) -> R,
    ) -> R {
        let r = f(&mut self.inv, &mut self.out);
        self.slot_from_inv();
        r
    }
    /// `swingArm`, `attack`, `useOn`, `activateItem`, `deactivateItem` called by the logic directly (not through a frame).
    pub fn swing_arm(&mut self) {
        self.out.push(inputs::swing_arm());
    }
    pub fn attack(&mut self, entity: i32) {
        self.out.push(inputs::use_entity(&self.act.body, entity, 1));
        self.out.push(inputs::swing_arm());
    }
    pub fn use_on(&mut self, entity: i32) {
        self.out.push(inputs::use_entity(&self.act.body, entity, 0));
    }
    pub fn activate_item(&mut self) {
        inputs::activate_item(&mut self.act.body, &mut self.out);
    }
    pub fn deactivate_item(&mut self) {
        inputs::deactivate_item(&mut self.act.body, &mut self.out);
    }

    /// The hotbar, the off hand and the helmet's aqua affinity as the body reads them (`bot.inventory.slots`).
    fn held_view(&self) -> ([Option<Held>; 9], [u32; 9], Option<Held>, bool) {
        let reg = &self.kit.reg;
        let held = |it: Option<&Item>| {
            it.and_then(|i| u32::try_from(i.id).ok()).map(|id| Held {
                item: id,
                efficiency: enchant_level(reg, it, "efficiency"),
            })
        };
        let mut hotbar = [None; 9];
        let mut counts = [0u32; 9];
        for (i, (h, c)) in hotbar.iter_mut().zip(counts.iter_mut()).enumerate() {
            let it = self.inv.inventory.slot(36 + i as i64);
            *h = held(it);
            *c = it.map_or(0, |i| u32::try_from(i.count).unwrap_or(0));
        }
        let off = held(self.inv.inventory.slot(45));
        let aqua = enchant_level(reg, self.inv.inventory.slot(5), "aqua_affinity") > 0.0;
        (hotbar, counts, off, aqua)
    }

    /// Runs `f` with the body and an `inputs::Ctx` over the bot's own view (its tracked columns + predictions), its entities and its hotbar.
    pub fn with_ctx<R>(
        &mut self,
        f: impl FnOnce(
            &mut Body,
            &mut Ctx<'_, crate::act::overlay::View<'_, crate::world::Snapshot<'_>>>,
        ) -> R,
    ) -> Option<R> {
        let (hotbar, counts, offhand, aqua) = self.held_view();
        let boots = self
            .inv
            .inventory
            .slot(8)
            .is_some_and(|i| &*i.name == "leather_boots");
        let Bot {
            session, act, kit, ..
        } = self;
        let world: &Arc<World> = session.world()?;
        let st = &session.state;
        let reg = &kit.reg;
        let targets: Vec<Target> = st
            .entities()
            .into_iter()
            .filter(|e| Some(e.id) != st.me)
            .map(|e| Target {
                id: e.id,
                name: e.name(reg).unwrap_or(""),
                pos: e.position,
                width: e.width,
                height: e.height,
            })
            .collect();
        let scale = act.clock.scale();
        let facts = facts_of(&act.attrs, &act.effects, act.opts.physics, st, boots);
        let mut view = act.overlay.over(world.snapshot_for(session.bot));
        let mut ctx = Ctx {
            reg,
            table: &kit.table,
            dig: &kit.dig,
            world: &mut view,
            entities: &targets,
            hotbar,
            counts,
            offhand,
            helmet_aqua_affinity: aqua,
            facts: &facts,
            scale,
        };
        Some(f(&mut act.body, &mut ctx))
    }

    /// body.js `apply(frame)` of the logic's body `b` (one per command): the frame's packets go out in order, Q / F change the inventory as
    /// the JS body's copy does. Returns the crosshair hits it computed.
    pub fn frame(&mut self, b: i64, frame: &Frame) -> Vec<Option<Hit>> {
        self.frame_or_release(b, Some(frame))
    }
    /// body.js `release()` of body `b`.
    pub fn release(&mut self, b: i64) -> Vec<Option<Hit>> {
        self.frame_or_release(b, None)
    }

    fn frame_or_release(&mut self, b: i64, frame: Option<&Frame>) -> Vec<Option<Hit>> {
        let mut inp = self.inputs.remove(&b).unwrap_or_default();
        let mut changes = Vec::new();
        let mut out = std::mem::take(&mut self.out);
        let _ = self.with_ctx(|body, ctx| match frame {
            Some(f) => inp.apply(f, body, ctx, &mut out, &mut changes),
            None => inp.release(body, ctx, &mut out, &mut changes),
        });
        self.out = out;
        self.slot_from_body();
        for c in changes {
            match c {
                InvChange::DropHeld { stack, .. } => self.inv.drop_held(stack),
                InvChange::SwapHands { .. } => self.inv.swap_hands(),
            }
        }
        let hits = inp.hits.clone();
        self.inputs.insert(b, inp);
        hits
    }

    /// `bot.digTime(block)` of the cell as the bot sees it (None: not loaded; Infinity: not diggable).
    pub fn dig_time(&mut self, cell: [i32; 3]) -> Option<f64> {
        self.with_ctx(|body, ctx| {
            ctx.world
                .state(cell[0], cell[1], cell[2])
                .map(|s| inputs::dig_time(body, ctx, s))
        })
        .flatten()
    }

    /// `bot.dig(block, force)` with mineflayer's 'auto' face: refuses a cell not loaded or not diggable (mineflayer throws). Returns the dig
    /// time used (ms of the wall clock).
    pub fn dig(&mut self, cell: [i32; 3], force: bool) -> Result<f64, String> {
        let wt = self.dig_time(cell).ok_or("dig: the cell is not loaded")?;
        if !wt.is_finite() {
            return Err("dig: the block cannot be dug".into());
        }
        self.dig_for(cell, wt, force);
        Ok(wt)
    }
    /// `bot.dig` with a dig time the caller already knows (a replay checks it against the recorded one first).
    pub fn dig_for(&mut self, cell: [i32; 3], wait_ms: f64, force: bool) {
        let wall = self.act.at.wall;
        if let Some(d) = self.act.digger.start(
            &mut self.act.body,
            cell,
            wait_ms,
            force,
            wall,
            &mut self.out,
        ) {
            self.act.notes.push(Note::Dig(d, cell));
        }
    }
    /// `bot.stopDigging()`.
    pub fn stop_digging(&mut self) {
        if let Some(d) = self.act.digger.stop(self.act.at.wall, &mut self.out) {
            self.act.notes.push(Note::Dig(d, [0; 3]));
        }
    }

    /// Closes the connection and leaves the world store.
    pub fn close(&mut self) {
        self.flush();
        self.session.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::v767::{play_c, Packet};

    fn at(ms: f64) -> At {
        At {
            real: ms,
            wall: ms,
            now: ms,
        }
    }

    fn feed(b: &mut Bot, p: play_c::Packet, ms: f64) {
        b.feed(Incoming::Packet(Packet::PlayC(p)), at(ms));
        b.flush();
    }

    fn sent(b: &mut Bot) -> Vec<&'static str> {
        let v = b.sent.iter().map(|p| p.name()).collect();
        b.sent.clear();
        v
    }

    /// One alive flag (the State's) with the body's mirror, one respawn request per death (the body's; the State's duty is off), the
    /// teleport after a respawn confirmed by the body at once and its position_look held back 1500 ms, the quick bar the inventory's.
    #[test]
    fn death_respawn_and_the_mirrors() {
        let reg = Arc::new(Registry::vanilla());
        let kit = Arc::new(Kit::new(reg.clone()).expect("kit"));
        let shared = Arc::new(Shared::with_vanilla(reg));
        let mut b = Bot::offline(shared, kit, 1, "T", Options::default(), 0.0);
        let mut login = play_c::Login {
            entity_id: 7,
            ..Default::default()
        };
        login.world_state.name = "minecraft:overworld".into();
        feed(&mut b, play_c::Packet::Login(login), 1000.0);
        let health = |h: f32| {
            play_c::Packet::UpdateHealth(play_c::UpdateHealth {
                health: h,
                food: 20,
                food_saturation: 5.0,
            })
        };
        feed(&mut b, health(20.0), 1000.0);
        assert!(b.alive() && b.act.body.alive);
        assert!(b.act.body.guard.is_some(), "fall guard at spawn");
        feed(&mut b, health(0.0), 2000.0);
        assert!(!b.alive() && !b.act.body.alive);
        assert_eq!(sent(&mut b), ["client_command"], "one respawn request");
        let mut r = play_c::Respawn::default();
        r.world_state.name = "minecraft:overworld".into();
        feed(&mut b, play_c::Packet::Respawn(r), 2100.0);
        let tp = play_c::Position {
            x: 1.5,
            y: 70.0,
            z: 2.5,
            teleport_id: 3,
            ..Default::default()
        };
        feed(&mut b, play_c::Packet::Position(tp), 2200.0);
        assert_eq!(
            sent(&mut b),
            ["teleport_confirm"],
            "the position_look waits after a death"
        );
        assert_eq!(b.next_timer(), Some(3700.0));
        b.timers(at(3700.0));
        b.flush();
        assert_eq!(sent(&mut b), ["position_look"]);
        feed(&mut b, health(20.0), 3800.0);
        assert!(b.alive() && b.act.body.alive);
        assert_eq!(b.alive_drift(), 0);
        // the server's held_item_slot: the inventory answers once, the body follows
        let h = play_c::HeldItemSlot { slot: 4 };
        feed(&mut b, play_c::Packet::HeldItemSlot(h), 3900.0);
        assert_eq!(
            (b.inv.quick_bar, b.act.body.quick_bar_slot),
            (Some(4), Some(4))
        );
        assert_eq!(sent(&mut b), ["held_item_slot"], "one echo");
        b.select(2);
        assert_eq!(
            (b.inv.quick_bar, b.act.body.quick_bar_slot),
            (Some(2), Some(2))
        );
    }
}
