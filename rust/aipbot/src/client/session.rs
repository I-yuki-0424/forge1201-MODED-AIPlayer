//! `client::Session`: one bot's connection, its Registry, its place in the shared world store and its [`State`]; it decodes nothing
//! itself (net delivers decoded packets) and dispatches each play packet once (hooks::route). docs/proposed/bot-rust/client.md.

use super::hooks::{self, ActHook, InvHook, NoHook, View};
use super::state::{Duty, State};
use crate::data::{Registry, RegistryData, TagSet};
use crate::net::{Channels, Config, Conn, Incoming, LoginPluginHook, ServerData};
use crate::proto::v767::{conf_c, logi_c, play_c, play_s, Packet, V767};
use crate::proto::State as Phase;
use crate::world::{BotId, Dim, Outcome, Widths, World, Worlds};
use std::sync::{Arc, Mutex, Weak};

/// What every Session of a host shares: the world store and the Registries built from the servers' data (one per distinct data,
/// shared by every bot that received the same bytes).
pub struct Shared {
    pub worlds: Worlds,
    vanilla: Arc<Registry>,
    registries: Mutex<Vec<Built>>,
}

/// A Registry built from one configuration phase's packet bodies (kept while some Session holds it).
type Built = (Vec<Vec<u8>>, Weak<Registry>);

impl Shared {
    pub fn new() -> Shared {
        Shared::with_vanilla(Arc::new(Registry::vanilla()))
    }
    pub fn with_vanilla(vanilla: Arc<Registry>) -> Shared {
        Shared {
            worlds: Worlds::new(),
            vanilla,
            registries: Mutex::new(Vec::new()),
        }
    }
    pub fn vanilla(&self) -> &Arc<Registry> {
        &self.vanilla
    }

    /// The Registry for one configuration phase's data: vanilla plus the server's registry_data and tags (in packet order), built
    /// once per distinct set of packet bodies.
    pub fn registry_for(&self, d: &ServerData<V767>) -> Arc<Registry> {
        let key: Vec<Vec<u8>> = d.registries.iter().map(|(_, b)| b.clone()).collect();
        let mut g = self.registries.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|(_, w)| w.strong_count() > 0);
        if let Some(r) = g
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, w)| w.upgrade())
        {
            return r;
        }
        let mut reg = Registry::vanilla();
        for (p, _) in &d.registries {
            match p {
                Packet::ConfC(conf_c::Packet::RegistryData(r)) => {
                    reg.apply_registry_data(&RegistryData {
                        registry: r.id.clone(),
                        entries: r
                            .entries
                            .iter()
                            .map(|e| {
                                (
                                    e.key.clone(),
                                    e.value.as_ref().map(|n| {
                                        let mut b = Vec::new();
                                        n.write(&mut b);
                                        b
                                    }),
                                )
                            })
                            .collect(),
                    })
                }
                Packet::ConfC(conf_c::Packet::Tags(t)) => reg.apply_tags(
                    &t.tags
                        .iter()
                        .map(|s| TagSet {
                            registry: s.tag_type.clone(),
                            tags: s
                                .tags
                                .iter()
                                .map(|e| {
                                    (
                                        e.tag_name.clone(),
                                        e.entries.iter().map(|&x| x as u32).collect(),
                                    )
                                })
                                .collect(),
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => {}
            }
        }
        let reg = Arc::new(reg);
        g.push((key, Arc::downgrade(&reg)));
        reg
    }
}

impl Default for Shared {
    fn default() -> Self {
        Shared::new()
    }
}

/// Counters of one Session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub packets: u64,
    /// packets of known ids that did not decode (net dropped them)
    pub bad: u64,
    /// world packets the store refused as undecodable
    pub world_errors: u64,
    /// world packets that arrived with no world entered (before `login`)
    pub world_orphans: u64,
    pub applied: u64,
    pub shadowed: u64,
    pub untracked: u64,
}

/// One bot's session.
pub struct Session {
    pub bot: BotId,
    /// the server's id in the world store (its address)
    pub server: String,
    shared: Arc<Shared>,
    conn: Option<Conn<V767>>,
    reg: Arc<Registry>,
    world: Option<Arc<World>>,
    /// blocks.js `dimension` (the dimension type index) and `worldName`, for its respawn rule
    dim: Option<(i32, String)>,
    pub phase: Phase,
    pub state: State,
    inv: Box<dyn InvHook>,
    act: Box<dyn ActHook>,
    scratch: Vec<u8>,
    pub counts: Counts,
    /// a fork ([`Session::fork`]): reads the world its original writes, never writes or leaves it
    follower: bool,
}

impl Session {
    /// A session over a recorded or scripted stream (no socket): feed it with [`Session::feed`].
    pub fn offline(
        shared: Arc<Shared>,
        bot: BotId,
        server: &str,
        username: &str,
        time_scale: f64,
    ) -> Session {
        Session {
            bot,
            server: server.to_string(),
            reg: shared.vanilla.clone(),
            shared,
            conn: None,
            world: None,
            dim: None,
            phase: Phase::Login,
            state: State::new(username, time_scale),
            inv: Box::new(NoHook),
            act: Box::new(NoHook),
            scratch: Vec::new(),
            counts: Counts::default(),
            follower: false,
        }
    }

    /// An offline copy of this session's client state that reads the same world (same bot id) but never writes it: the L4 replay forks
    /// the recorded bot at a command's start and drives the copy alongside it (rec::l4); the original keeps writing the world from the
    /// same recorded packets. The fork has no connection and no hooks of its own.
    pub fn fork(&self) -> Session {
        Session {
            bot: self.bot,
            server: self.server.clone(),
            shared: self.shared.clone(),
            conn: None,
            reg: self.reg.clone(),
            world: self.world.clone(),
            dim: self.dim.clone(),
            phase: self.phase,
            state: self.state.clone(),
            inv: Box::new(NoHook),
            act: Box::new(NoHook),
            scratch: Vec::new(),
            counts: self.counts,
            follower: true,
        }
    }

    /// Connects (net runs login and configuration on its own thread); drive it with [`Session::poll`].
    pub fn connect(
        shared: Arc<Shared>,
        bot: BotId,
        cfg: Config,
        login_hook: Box<dyn LoginPluginHook>,
        channels: Channels,
        time_scale: f64,
    ) -> std::io::Result<Session> {
        let mut s = Session::offline(shared, bot, &cfg.addr, &cfg.name, time_scale);
        s.conn = Some(Conn::connect(cfg, login_hook, channels)?);
        Ok(s)
    }

    pub fn set_hooks(&mut self, inv: Box<dyn InvHook>, act: Box<dyn ActHook>) {
        self.inv = inv;
        self.act = act;
    }
    pub fn hooks_mut(&mut self) -> (&mut dyn InvHook, &mut dyn ActHook) {
        (self.inv.as_mut(), self.act.as_mut())
    }
    pub fn registry(&self) -> &Arc<Registry> {
        &self.reg
    }
    /// The world the bot is in (after `login`).
    pub fn world(&self) -> Option<&Arc<World>> {
        self.world.as_ref()
    }
    pub fn conn(&self) -> Option<&Conn<V767>> {
        self.conn.as_ref()
    }
    /// Heap bytes this session holds of its own (the State and the re-encode buffer; the Registry and the world are shared).
    pub fn heap_bytes(&self) -> usize {
        self.state.heap_bytes() + self.scratch.capacity()
    }

    /// Drains what the connection delivered since the last call, in order (the Session's own hooks; what they answer is sent in
    /// order), then writes the duties (respawn). Returns the number of items handled. Call once per tick. A host `Bot` drains with
    /// [`Session::recv`] and [`Session::feed_with`] instead.
    pub fn poll(&mut self) -> usize {
        let mut n = 0;
        while let Some(i) = self.recv() {
            self.feed(i);
            n += 1;
        }
        if self.conn.is_some() {
            for d in self.state.take_duties() {
                let _ = self.send(&duty_packet(d));
            }
        }
        n
    }

    /// The next item the connection delivered, if any (never blocks).
    pub fn recv(&mut self) -> Option<Incoming<V767>> {
        self.conn.as_ref().and_then(|c| c.rx.try_recv().ok())
    }
    /// The next item, waiting at most `d` (a host thread that has nothing else due).
    pub fn recv_timeout(&mut self, d: std::time::Duration) -> Option<Incoming<V767>> {
        self.conn.as_ref().and_then(|c| c.rx.recv_timeout(d).ok())
    }

    /// Sends a play packet (an error when not connected or not in play).
    pub fn send(&self, p: &play_s::Packet) -> std::io::Result<()> {
        self.send_owned(p.clone())
    }
    /// [`Session::send`] of a packet the caller gives up.
    pub fn send_owned(&self, p: play_s::Packet) -> std::io::Result<()> {
        match &self.conn {
            Some(c) => c.send(&Packet::PlayS(p)),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "offline session",
            )),
        }
    }

    /// One item from the connection (or from a recorded stream), in arrival order, through the Session's own hooks; what they answer
    /// is sent at once, in order (dropped when offline).
    pub fn feed(&mut self, inc: Incoming<V767>) {
        let mut inv = std::mem::replace(&mut self.inv, Box::new(NoHook));
        let mut act = std::mem::replace(&mut self.act, Box::new(NoHook));
        let mut out = Vec::new();
        self.feed_with(inc, inv.as_mut(), act.as_mut(), &mut out);
        self.inv = inv;
        self.act = act;
        for p in out {
            let _ = self.send_owned(p);
        }
    }

    /// One item through hooks the caller holds (the host's `Bot`: its inventory and its body); what they answer is appended to `out`
    /// in the order they wrote it, for the caller to send.
    pub fn feed_with(
        &mut self,
        inc: Incoming<V767>,
        inv: &mut dyn InvHook,
        act: &mut dyn ActHook,
        out: &mut Vec<play_s::Packet>,
    ) {
        match inc {
            Incoming::Packet(p) => self.packet_with(&p, inv, act, out),
            Incoming::State(s) => self.phase = s,
            Incoming::Configured(d) => self.reg = self.shared.registry_for(&d),
            Incoming::Closed(reason) => {
                self.state.end(&reason);
                self.leave();
            }
            Incoming::Bad { .. } => self.counts.bad += 1,
        }
    }

    /// One decoded packet (the Session's own hooks; answers are sent).
    pub fn packet(&mut self, p: &Packet) {
        self.feed(Incoming::Packet(p.clone()));
    }

    fn packet_with(
        &mut self,
        p: &Packet,
        inv: &mut dyn InvHook,
        act: &mut dyn ActHook,
        out: &mut Vec<play_s::Packet>,
    ) {
        self.counts.packets += 1;
        match p {
            Packet::LogiC(logi_c::Packet::Success(s)) => self.state.username = s.username.clone(),
            Packet::ConfC(conf_c::Packet::CustomPayload(c)) => {
                self.state.custom_payload(&c.channel, &c.data)
            }
            Packet::PlayC(p) => self.play(p, inv, act, out),
            _ => {}
        }
    }

    fn play(
        &mut self,
        p: &play_c::Packet,
        inv: &mut dyn InvHook,
        act: &mut dyn ActHook,
        out: &mut Vec<play_s::Packet>,
    ) {
        let r = hooks::route(p, self.state.me);
        // blocks.js (loaded before entities.js and game.js): the world switch of login / respawn
        match p {
            play_c::Packet::Login(l) => {
                self.dim = Some((l.world_state.dimension, l.world_state.name.clone()));
                self.enter(l.world_state.dimension, &l.world_state.name);
            }
            play_c::Packet::Respawn(x) => {
                let w = &x.world_state;
                // 1.20.5+: same dimension type -> nothing; same name with copyMetadata === true never holds (a u8 is not `true`)
                if self.dim.as_ref().map(|d| d.0) != Some(w.dimension) {
                    let same_name =
                        self.dim.as_ref().map(|d| d.1.as_str()) == Some(w.name.as_str());
                    self.dim = Some((w.dimension, w.name.clone()));
                    if same_name {
                        if !self.follower {
                            self.shared.worlds.reset(self.bot);
                        }
                    } else {
                        self.enter(w.dimension, &w.name);
                    }
                }
            }
            _ => {}
        }
        if r.world {
            self.world_packet(p);
        }
        if r.state {
            self.state.apply(p, &self.reg);
        }
        if r.inv || r.act {
            let v = View {
                bot: self.bot,
                state: &self.state,
                reg: &self.reg,
                world: self.world.as_ref(),
            };
            if r.inv {
                inv.packet(p, &v, out);
            }
            if r.act {
                act.packet(p, &v, out);
            }
        }
    }

    /// The world's shape from the dimension type (prismarine: min y and height of the dimension; palette widths from the registry).
    fn dim_of(&self, dim_type: i32) -> Dim {
        let t = u32::try_from(dim_type)
            .ok()
            .and_then(|i| self.reg.dimension_type(i));
        let (min_y, height) = t
            .map(|t| (t.min_y, t.height.max(0) as u32))
            .unwrap_or((0, 256));
        let biomes = self
            .reg
            .dynamic("worldgen/biome")
            .map(|d| d.len())
            .unwrap_or(self.reg.biomes().len());
        Dim {
            min_y,
            height,
            widths: Widths {
                state_bits: needed_bits(self.reg.state_count().saturating_sub(1)),
                // PalettedContainer.Strategy.SECTION_BIOMES: the global palette is Mth.ceillog2(registry size) wide (64 entries: 6, not 7)
                biome_bits: needed_bits((biomes as u32).saturating_sub(1)),
            },
        }
    }

    fn enter(&mut self, dim_type: i32, name: &str) {
        if self.follower {
            // the original enters; the fork reads the world it entered
            self.world = self.shared.worlds.get(&self.server, name);
            return;
        }
        let dim = self.dim_of(dim_type);
        // Err: a world of that name with another shape exists; the bot is not in it (its world packets count as orphans)
        self.world = self
            .shared
            .worlds
            .enter(self.bot, &self.server, name, dim)
            .ok();
    }

    fn leave(&mut self) {
        if !self.follower {
            self.shared.worlds.leave(self.bot);
        }
        self.world = None;
    }

    fn world_packet(&mut self, p: &play_c::Packet) {
        let Some(w) = self.world.clone() else {
            self.counts.world_orphans += 1;
            return;
        };
        if self.follower {
            return;
        }
        let bot = self.bot;
        let mut buf = std::mem::take(&mut self.scratch);
        buf.clear();
        let out = match p {
            play_c::Packet::UnloadChunk(u) => Ok(w.unload(bot, u.chunk_x, u.chunk_z)),
            play_c::Packet::BlockChange(b) => Ok(w.set(
                bot,
                b.location.x,
                b.location.y,
                b.location.z,
                b.type_ as u32,
            )),
            play_c::Packet::Explosion(e) => {
                let offs: Vec<(i8, i8, i8)> = e
                    .affected_block_offsets
                    .iter()
                    .map(|o| (o.x, o.y, o.z))
                    .collect();
                Ok(w.explosion(bot, e.x, e.y, e.z, &offs))
            }
            // the body as the store decodes it: re-encoded from the packet (L1: equal to the bytes received)
            play_c::Packet::MapChunk(_) => {
                p.write(&mut buf);
                w.map_chunk(bot, &buf)
            }
            play_c::Packet::MultiBlockChange(_) => {
                p.write(&mut buf);
                w.multi_block_change(bot, &buf)
            }
            play_c::Packet::TileEntityData(_) => {
                p.write(&mut buf);
                w.block_entity_data(bot, &buf)
            }
            play_c::Packet::ChunkBiomes(_) => {
                p.write(&mut buf);
                w.chunk_biomes(bot, &buf)
            }
            _ => Ok(Outcome::Untracked),
        };
        // a chunk's buffer (~40-120 kB) is not kept between packets: idle bots hold only small ones
        if buf.capacity() > 16 << 10 {
            buf = Vec::new();
        }
        self.scratch = buf;
        match out {
            Ok(Outcome::Applied) => self.counts.applied += 1,
            Ok(Outcome::Shadowed) => self.counts.shadowed += 1,
            Ok(Outcome::Untracked) => self.counts.untracked += 1,
            Err(_) => self.counts.world_errors += 1,
        }
    }

    /// Leaves the world store and closes the connection.
    pub fn close(&mut self) {
        if let Some(c) = &mut self.conn {
            c.close();
        }
        self.leave();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.follower {
            self.shared.worlds.leave(self.bot);
        }
    }
}

/// The packet of a duty.
pub fn duty_packet(d: Duty) -> play_s::Packet {
    match d {
        Duty::Respawn => play_s::Packet::ClientCommand(play_s::ClientCommand {
            action_id: play_s::ClientCommandActionId(0),
        }),
    }
}

/// prismarine-chunk neededBits: 32 - clz32(v)
fn needed_bits(v: u32) -> u32 {
    32 - v.leading_zeros()
}
