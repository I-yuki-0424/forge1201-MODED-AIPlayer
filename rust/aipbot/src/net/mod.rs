//! One connection to a server (docs/proposed/bot-rust/proto-net.md): framing, compression, handshake -> login -> configuration -> play,
//! keep-alive, ping, teleport confirm, chunk-batch acknowledgements, plugin channels and the login-plugin hook. Version-independent: every
//! packet goes through a [`Protocol`] (`proto::v767::V767` for 1.21.1).
//!
//! Threads: one reader thread per connection (blocking reads; idle costs no CPU), which also answers the protocol housekeeping itself so
//! it never waits on the bot's logic. The bot's side holds a [`Conn`]: `send` frames and writes under a mutex from any thread; `rx`
//! delivers every decoded packet in order, the state changes, the server data of each configuration phase, and the close reason.
//! Offline mode only (the test servers run `online-mode=false`): an encryption request closes the connection; the cipher would wrap the
//! stream at [`Wire`] (reader) and in `Shared::write_frame` (writer).
//!
//! In-memory transport ([`mem`], docs/proposed/bot-rust/sim.md): an address an in-process server listens on ([`mem::listen`]) is reached
//! through a byte pipe instead of TCP: the same framing, codec and housekeeping, no reader thread; the server runs the client's side of the
//! pipe on its own thread ([`mem::Peer::pump`]), so a simulated run is single-threaded and deterministic. Nothing above `net` can tell.

mod md5;
pub mod mem;
pub mod syncmatica;

use crate::proto::codec::{Reader, Wr};
use crate::proto::{ClientInfo, Dir, Event, KnownPack, Out, Protocol, State};
use aipcore::fx::FxMap;
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// Largest frame vanilla accepts (3-byte varint length).
pub const MAX_FRAME: usize = 2_097_151;
/// Largest decompressed packet vanilla accepts.
pub const MAX_PACKET: usize = 8_388_608;

/// Reply to the server's `select_known_packs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownPacksReply {
    /// no packs (minecraft-protocol/mineflayer): the server sends every registry entry with its data
    Empty,
    /// the server's own list (what vanilla answers when it has the same version): entries of known packs come without data
    Echo,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// address to connect to (host:port)
    pub addr: String,
    /// host and port written into the handshake
    pub host: String,
    pub port: u16,
    pub name: String,
    /// sent in login_start; default the offline UUID of the name (as minecraft-protocol)
    pub uuid: u128,
    /// client information sent on entering configuration (minecraft-protocol's defaults)
    pub info_config: ClientInfo,
    /// client information sent on the play `login` (mineflayer's defaults); None sends none
    pub info_play: Option<ClientInfo>,
    pub known_packs: KnownPacksReply,
    /// `minecraft:brand` sent on the play `login` (mineflayer sends "vanilla"); None sends none
    pub brand: Option<String>,
    /// answer a server teleport (`position`) with teleport_confirm here, on the reader thread (true: the probe, a client without a body).
    /// A bot sets it false: its body (act::Body) owns the confirm and the position_look after it, in its packet order, and holds both back
    /// after a death as mineflayer does (docs/proposed/bot-rust/bot.md)
    pub confirm_teleport: bool,
    /// with `confirm_teleport`: also answer with a position_look as mineflayer's physics does (a client without its own physics, like the probe)
    pub echo_teleport: bool,
    pub connect_timeout: Duration,
    /// no bytes for this long closes the connection (minecraft-protocol: 30 s without keep-alive)
    pub read_timeout: Duration,
    /// stack of the reader thread (decoding nests at most proto::codec::MAX_DEPTH named types)
    pub stack: usize,
}
impl Config {
    pub fn offline(addr: &str, name: &str) -> Config {
        let (host, port) = match addr.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().unwrap_or(25565)),
            None => (addr.to_string(), 25565),
        };
        Config {
            addr: if addr.contains(':') {
                addr.to_string()
            } else {
                format!("{addr}:25565")
            },
            host,
            port,
            name: name.to_string(),
            uuid: offline_uuid(name),
            info_config: ClientInfo::protocol_default(),
            info_play: Some(ClientInfo::mineflayer_default()),
            known_packs: KnownPacksReply::Empty,
            brand: Some("vanilla".into()),
            confirm_teleport: true,
            echo_teleport: false,
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(30),
            stack: 1 << 20,
        }
    }
}

/// The offline-mode UUID of a name: UUID v3 of "OfflinePlayer:<name>" (Java's UUID.nameUUIDFromBytes).
pub fn offline_uuid(name: &str) -> u128 {
    let mut h = md5::digest(format!("OfflinePlayer:{name}").as_bytes());
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;
    u128::from_be_bytes(h)
}

/// Answers `login_plugin_request` (the place FML3 goes later). None = "not understood", as the vanilla client answers.
pub trait LoginPluginHook: Send {
    fn request(&mut self, channel: &str, data: &[u8]) -> Option<Vec<u8>>;
}
pub struct NotUnderstood;
impl LoginPluginHook for NotUnderstood {
    fn request(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// A plugin channel (custom_payload in configuration and play). `reply(channel, data)` writes a custom_payload in the current state.
/// Payloads of channels without a handler are delivered upward as packets.
pub trait Channel: Send {
    fn payload(&mut self, state: State, data: &[u8], reply: &mut dyn FnMut(&str, &[u8]));
}

/// The channel registry of a connection.
#[derive(Default)]
pub struct Channels {
    map: HashMap<String, Box<dyn Channel>>,
}
impl Channels {
    pub fn register(&mut self, name: &str, c: Box<dyn Channel>) {
        self.map.insert(name.to_string(), c);
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(|s| s.as_str())
    }
}

/// What the server sent in one configuration phase, for the data module: every registry_data, tags and feature_flags packet (decoded,
/// with its raw body), the known packs it offered, its brand and channels.
#[derive(Debug)]
pub struct ServerData<P: Protocol> {
    pub registries: Vec<(P::Packet, Vec<u8>)>,
    pub known_packs: Vec<KnownPack>,
    pub brand: Option<String>,
    pub channels: Vec<String>,
}
impl<P: Protocol> Clone for ServerData<P>
where
    P::Packet: Clone,
{
    fn clone(&self) -> Self {
        ServerData {
            registries: self.registries.clone(),
            known_packs: self.known_packs.clone(),
            brand: self.brand.clone(),
            channels: self.channels.clone(),
        }
    }
}
impl<P: Protocol> Default for ServerData<P> {
    fn default() -> Self {
        ServerData {
            registries: Vec::new(),
            known_packs: Vec::new(),
            brand: None,
            channels: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum Incoming<P: Protocol> {
    /// every decoded packet, in order (including the ones the connection already answered)
    Packet(P::Packet),
    /// the client-side state changed (login -> configuration -> play, play -> configuration)
    State(State),
    /// a configuration phase finished; its server data
    Configured(Box<ServerData<P>>),
    /// the connection ended; the reason (server kick text, decode error, IO error, "closed by client")
    Closed(String),
    /// a packet of a known id that did not decode (dropped, as minecraft-protocol does): its state, id, the error and the body
    Bad {
        state: State,
        id: i32,
        error: String,
        body: Vec<u8>,
    },
}

/// Packet counts and bytes by name, in and out (the probe's report, and metrics).
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// name -> (count, wire bytes, body bytes)
    pub inbound: FxMap<&'static str, (u64, u64, u64)>,
    pub outbound: FxMap<&'static str, (u64, u64, u64)>,
    pub frames_in: u64,
    /// packets of known ids that did not decode
    pub bad: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// Where a connection's frames go: a socket, or the in-memory pipe of [`mem`].
enum Stream {
    Tcp(TcpStream),
    Mem(Arc<mem::Link>),
}
impl Stream {
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        match self {
            Stream::Tcp(s) => s.write_all(b),
            Stream::Mem(l) => l.to_server(b),
        }
    }
    fn shutdown(&self) {
        match self {
            Stream::Tcp(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
            Stream::Mem(l) => l.client_close(),
        }
    }
}

struct WriterState {
    stream: Stream,
    threshold: i32,
    /// state of the packets the client may send now
    state: State,
    buf: Vec<u8>,
}

struct Shared {
    w: Mutex<WriterState>,
    stats: Mutex<Stats>,
    closed: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // a poisoned lock only means another thread panicked while holding it; the data stays usable
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    /// Frames and writes one packet; `state` checks that the packet belongs to the client's current state.
    fn write_frame<P: Protocol>(&self, p: &P::Packet) -> io::Result<()> {
        let (st, dir, id, name) = P::meta(p);
        let mut w = lock(&self.w);
        if dir != Dir::ToServer || st != w.state {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} is {st:?}/{dir:?}, connection is {:?}", w.state),
            ));
        }
        let mut body = Vec::with_capacity(64);
        body.w_varint(id);
        P::write(p, &mut body);
        let blen = body.len();
        let threshold = w.threshold;
        let WriterState { stream, buf, .. } = &mut *w;
        buf.clear();
        if threshold >= 0 {
            let mut inner = Vec::with_capacity(blen + 8);
            if blen as i64 >= threshold as i64 {
                inner.w_varint(blen as i32);
                inner.extend_from_slice(&crate::zlib::zlib_stored(&body));
            } else {
                inner.w_varint(0);
                inner.extend_from_slice(&body);
            }
            buf.w_varint(inner.len() as i32);
            buf.extend_from_slice(&inner);
        } else {
            buf.w_varint(blen as i32);
            buf.extend_from_slice(&body);
        }
        stream.write_all(buf)?;
        let n = buf.len() as u64;
        drop(w);
        let mut s = lock(&self.stats);
        s.bytes_out += n;
        let e = s.outbound.entry(name).or_default();
        e.0 += 1;
        e.1 += n;
        e.2 += blen as u64;
        Ok(())
    }
}

/// Vanilla 1.21.1's chunk-batch estimate (net.minecraft.client.multiplayer.ChunkBatchSizeCalculator, unit b2nav): the running average
/// of nanoseconds per chunk after a batch of `n` chunks that took `ns`, the sample clamped to [avg / 3, avg * 3], the old samples' weight
/// capped at 49; a batch of no chunks changes nothing. Starts at (2 000 000, 1). Returns (average, weight); the answer to the server is
/// [`batch_desired`].
pub fn batch_average(avg: f64, weight: i32, ns: f64, n: i32) -> (f64, i32) {
    if n <= 0 {
        return (avg, weight);
    }
    let per = ns / f64::from(n);
    let clamped = per.clamp(avg / 3.0, avg * 3.0);
    (
        (avg * f64::from(weight) + clamped) / f64::from(weight + 1),
        (weight + 1).min(49),
    )
}

/// `getDesiredChunksPerTick`: the chunks per tick the client asks for.
pub fn batch_desired(avg: f64) -> f32 {
    (7000000.0 / avg) as f32
}

/// One connection, as the bot holds it.
pub struct Conn<P: Protocol> {
    shared: Arc<Shared>,
    pub rx: Receiver<Incoming<P>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl<P: Protocol> Conn<P> {
    /// Connects and starts the reader thread, which runs login and configuration on its own.
    pub fn connect(
        cfg: Config,
        hook: Box<dyn LoginPluginHook>,
        channels: Channels,
    ) -> io::Result<Conn<P>> {
        if let Some(server) = mem::find(&cfg.addr) {
            return mem::connect(server, cfg, hook, channels);
        }
        let addr = cfg.addr.to_socket_addrs()?.next().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no address for {}", cfg.addr),
            )
        })?;
        let stream = TcpStream::connect_timeout(&addr, cfg.connect_timeout)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(cfg.read_timeout))?;
        let shared = Arc::new(Shared {
            w: Mutex::new(WriterState {
                stream: Stream::Tcp(stream.try_clone()?),
                threshold: -1,
                state: State::Handshaking,
                buf: Vec::new(),
            }),
            stats: Mutex::new(Stats::default()),
            closed: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        let sh = shared.clone();
        let stack = cfg.stack;
        let thread = thread::Builder::new()
            .name(format!("conn-{}", cfg.name))
            .stack_size(stack)
            .spawn(move || {
                let r = Box::new(BufReader::with_capacity(16 * 1024, stream));
                let mut s = Session::<P>::new(cfg, sh, tx, r, hook, channels);
                let reason = match s.run() {
                    Ok(r) => r,
                    Err(e) => e,
                };
                s.finish(reason);
            })?;
        Ok(Conn {
            shared,
            rx,
            thread: Some(thread),
        })
    }
    /// Sends a packet of the client's current state (an error if the state does not match, e.g. play packets during reconfiguration).
    pub fn send(&self, p: &P::Packet) -> io::Result<()> {
        self.shared.write_frame::<P>(p)
    }
    pub fn send_out(&self, o: Out<'_>) -> io::Result<()> {
        self.send(&P::make(o))
    }
    pub fn state(&self) -> State {
        lock(&self.shared.w).state
    }
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }
    pub fn stats(&self) -> Stats {
        lock(&self.shared.stats).clone()
    }
    /// Closes the socket (the vanilla client just closes it); the reader thread ends with "closed by client".
    pub fn close(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        lock(&self.shared.w).stream.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl<P: Protocol> Drop for Conn<P> {
    fn drop(&mut self) {
        self.close();
    }
}

/// The inbound byte stream: framing and decompression.
struct Wire {
    r: Box<dyn Read + Send>,
    threshold: i32,
}
impl Wire {
    fn varint(&mut self) -> io::Result<Option<i32>> {
        let mut v: u32 = 0;
        for i in 0..3 {
            let mut b = [0u8; 1];
            match self.r.read(&mut b)? {
                0 if i == 0 => return Ok(None),
                0 => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "eof in frame length",
                    ))
                }
                _ => {}
            }
            v |= ((b[0] & 0x7f) as u32) << (7 * i);
            if b[0] & 0x80 == 0 {
                return Ok(Some(v as i32));
            }
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame length longer than 3 bytes",
        ))
    }
    /// One packet (id + body, decompressed) and its wire size; None at a clean end of stream.
    fn frame(&mut self) -> io::Result<Option<(Vec<u8>, usize)>> {
        let Some(len) = self.varint()? else {
            return Ok(None);
        };
        let len = len as usize;
        if len == 0 || len > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bad frame length {len}"),
            ));
        }
        let mut buf = vec![0u8; len];
        self.r.read_exact(&mut buf)?;
        let wire = len + crate::proto::codec::varint_len(len as i32);
        if self.threshold < 0 {
            return Ok(Some((buf, wire)));
        }
        let mut r = Reader::new(&buf);
        let dlen = r
            .varint()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.0))?;
        let at = r.pos();
        if dlen == 0 {
            buf.drain(..at);
            return Ok(Some((buf, wire)));
        }
        if dlen < 0 || dlen as usize > MAX_PACKET {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bad decompressed length {dlen}"),
            ));
        }
        let out = crate::zlib::zlib_limit(&buf[at..], dlen as usize)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if out.len() != dlen as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("decompressed {} bytes, header says {dlen}", out.len()),
            ));
        }
        Ok(Some((out, wire)))
    }
}

struct Session<P: Protocol> {
    cfg: Config,
    shared: Arc<Shared>,
    tx: Sender<Incoming<P>>,
    wire: Wire,
    /// state of inbound packets
    state: State,
    hook: Box<dyn LoginPluginHook>,
    channels: Channels,
    data: ServerData<P>,
    /// vanilla's `chunkBatchStartTime` (set when the session starts, as the calculator's field initialiser)
    batch_start: Instant,
    /// the simulated client (in-memory transport, `aipbot sim serve`; unit chunks): a batch takes this many ns per chunk in game time
    /// (SIM_PROFILE's `client_chunk_ns`) instead of the wall time between the two packets, so a run is the same run to run
    batch_model: Option<f64>,
    batch_avg: f64,
    batch_weight: i32,
    /// last position from teleports (x, y, z, yaw, pitch), for the optional echo
    pos: (f64, f64, f64, f32, f32),
}

type Flow = Result<String, String>;

impl<P: Protocol> Session<P> {
    fn new(
        cfg: Config,
        shared: Arc<Shared>,
        tx: Sender<Incoming<P>>,
        r: Box<dyn Read + Send>,
        hook: Box<dyn LoginPluginHook>,
        channels: Channels,
    ) -> Session<P> {
        Session {
            cfg,
            shared,
            tx,
            wire: Wire { r, threshold: -1 },
            state: State::Handshaking,
            hook,
            channels,
            data: ServerData::default(),
            // wall: only a placeholder until a live batch starts; with a batch model (simulated) it is never read
            batch_start: Instant::now(),
            batch_model: None,
            batch_avg: 2000000.0,
            batch_weight: 1,
            pos: (0.0, 0.0, 0.0, 0.0, 0.0),
        }
    }
    /// The end of the connection: closed for writers, the socket shut, the reason to the bot.
    fn finish(&mut self, reason: String) {
        self.shared.closed.store(true, Ordering::SeqCst);
        lock(&self.shared.w).stream.shutdown();
        let _ = self.tx.send(Incoming::Closed(reason));
    }
    fn out(&self, o: Out<'_>) -> Result<(), String> {
        self.shared
            .write_frame::<P>(&P::make(o))
            .map_err(|e| format!("write: {e}"))
    }
    /// Moves both directions to a new state (the writer switches under its lock, after the packet that ends the old state was written).
    fn set_state(&mut self, s: State) {
        self.state = s;
        lock(&self.shared.w).state = s;
        let _ = self.tx.send(Incoming::State(s));
    }
    fn enter_configuration(&mut self) -> Result<(), String> {
        self.set_state(State::Configuration);
        self.data = ServerData::default();
        let info = self.cfg.info_config.clone();
        self.out(Out::ClientInfo {
            state: State::Configuration,
            info: &info,
        })
    }

    fn run(&mut self) -> Flow {
        self.start()?;
        loop {
            if let Some(end) = self.step()? {
                return Ok(end);
            }
        }
    }

    /// The client's first packets: handshake and login_start.
    fn start(&mut self) -> Result<(), String> {
        lock(&self.shared.w).state = State::Handshaking;
        self.out(Out::Handshake {
            host: &self.cfg.host.clone(),
            port: self.cfg.port,
            next: 2,
        })?;
        lock(&self.shared.w).state = State::Login;
        self.state = State::Login;
        let name = self.cfg.name.clone();
        self.out(Out::LoginStart {
            name: &name,
            uuid: self.cfg.uuid,
        })
    }

    /// One frame: read, decode, housekeeping, delivered. Some(reason) ends the connection.
    fn step(&mut self) -> Result<Option<String>, String> {
        {
            if self.shared.closed.load(Ordering::SeqCst) {
                return Ok(Some("closed by client".into()));
            }
            let (pkt, wire) = match self.wire.frame() {
                Ok(Some(f)) => f,
                Ok(None) => return Err("server closed the connection".into()),
                Err(e) if self.shared.closed.load(Ordering::SeqCst) => {
                    return Ok(Some(format!("closed by client ({e})")))
                }
                Err(e) => return Err(format!("read: {e}")),
            };
            let mut r = Reader::new(&pkt);
            let id = r.varint().map_err(|e| format!("packet id: {e}"))?;
            let body = &pkt[r.pos()..];
            let p = match P::decode(self.state, Dir::ToClient, id, body) {
                Ok(p) => p,
                Err(e) => {
                    // as minecraft-protocol: a packet of a known id that does not parse is reported and dropped, the connection goes on
                    // (framing and compression errors above are fatal). The 1.21.1 table's one known case is patched (scripts/bot/proto_patches.js).
                    lock(&self.shared.stats).bad += 1;
                    let _ = self.tx.send(Incoming::Bad {
                        state: self.state,
                        id,
                        error: e.0,
                        body: body.to_vec(),
                    });
                    return Ok(None);
                }
            };
            let pname = P::meta(&p).3;
            {
                let mut s = lock(&self.shared.stats);
                s.frames_in += 1;
                s.bytes_in += wire as u64;
                let e = s.inbound.entry(pname).or_default();
                e.0 += 1;
                e.1 += wire as u64;
                e.2 += body.len() as u64;
            }
            if let Some(end) = self.handle(&p, body)? {
                return Ok(Some(end));
            }
            if !matches!(
                P::event(&p),
                Event::RegistryData | Event::Tags | Event::FeatureFlags
            ) || self.state == State::Play
            {
                if self.tx.send(Incoming::Packet(p)).is_err() {
                    return Ok(Some("receiver dropped".into()));
                }
            } else {
                self.data.registries.push((p, body.to_vec()));
            }
        }
        Ok(None)
    }

    /// The protocol housekeeping of one packet; Some(reason) ends the connection.
    fn handle(&mut self, p: &P::Packet, _body: &[u8]) -> Result<Option<String>, String> {
        let st = self.state;
        match P::event(p) {
            Event::Disconnect(reason) => return Ok(Some(format!("kicked: {reason}"))),
            Event::EncryptionRequest => {
                return Err("encryption requested: online-mode servers are not supported".into())
            }
            Event::Compression(t) => {
                self.wire.threshold = t;
                lock(&self.shared.w).threshold = t;
            }
            Event::LoginPlugin { id, channel, data } => {
                let a = self.hook.request(channel, data);
                self.out(Out::LoginPluginResponse {
                    id,
                    data: a.as_deref(),
                })?;
            }
            Event::CookieRequest(key) => {
                let key = key.to_string();
                self.out(Out::CookieResponse {
                    state: st,
                    key: &key,
                })?;
            }
            Event::LoginSuccess { .. } => {
                self.out(Out::LoginAck)?;
                self.enter_configuration()?;
            }
            Event::KeepAlive(id) => self.out(Out::KeepAlive { state: st, id })?,
            Event::Ping(id) => self.out(Out::Pong { state: st, id })?,
            Event::KnownPacks(k) => {
                let reply = match self.cfg.known_packs {
                    KnownPacksReply::Empty => Vec::new(),
                    KnownPacksReply::Echo => k.clone(),
                };
                self.data.known_packs = k;
                self.out(Out::KnownPacks(&reply))?;
            }
            Event::FinishConfiguration => {
                self.out(Out::FinishConfiguration)?;
                self.set_state(State::Play);
                let mut d = std::mem::take(&mut self.data);
                d.channels = self.channels.names().map(str::to_string).collect();
                let _ = self.tx.send(Incoming::Configured(Box::new(d)));
            }
            Event::StartConfiguration => {
                self.out(Out::ConfigurationAck)?;
                self.enter_configuration()?;
            }
            Event::JoinGame(_) => {
                if let Some(b) = self.cfg.brand.clone() {
                    let mut d = Vec::new();
                    d.w_string(&b);
                    self.out(Out::CustomPayload {
                        state: State::Play,
                        channel: "minecraft:brand",
                        data: &d,
                    })?;
                }
                if let Some(i) = self.cfg.info_play.clone() {
                    self.out(Out::ClientInfo {
                        state: State::Play,
                        info: &i,
                    })?;
                }
            }
            Event::Teleport {
                id,
                x,
                y,
                z,
                yaw,
                pitch,
                flags,
            } => {
                if !self.cfg.confirm_teleport {
                    return Ok(None);
                }
                self.out(Out::TeleportConfirm(id))?;
                let o = self.pos;
                let rel = |bit: i32, base: f64, v: f64| if flags & bit != 0 { base + v } else { v };
                self.pos = (
                    rel(1, o.0, x),
                    rel(2, o.1, y),
                    rel(4, o.2, z),
                    rel(8, o.3 as f64, yaw as f64) as f32,
                    rel(16, o.4 as f64, pitch as f64) as f32,
                );
                if self.cfg.echo_teleport {
                    let (x, y, z, yaw, pitch) = self.pos;
                    self.out(Out::PositionLook {
                        x,
                        y,
                        z,
                        yaw,
                        pitch,
                        on_ground: false,
                    })?;
                }
            }
            // timed on this reader thread when the packet is read, as vanilla's handlers on the network thread (no hop to the bot's
            // tick): many bots in one host must not inflate the estimate by their handling time
            Event::ChunkBatchStart => {
                if self.batch_model.is_none() {
                    // wall: a live server's chunk batch timing only (no batch model); simulated clients take the profile's time
                    self.batch_start = Instant::now();
                }
            }
            Event::ChunkBatchFinished(n) => {
                // simulated: the batch's chunks at the modelled time each (start and finish reach the client in one pump of the server)
                let ns = match self.batch_model {
                    Some(per) => per * f64::from(n.max(0)),
                    None => self.batch_start.elapsed().as_nanos() as f64,
                };
                (self.batch_avg, self.batch_weight) =
                    batch_average(self.batch_avg, self.batch_weight, ns, n);
                self.out(Out::ChunkBatchReceived(batch_desired(self.batch_avg)))?;
            }
            Event::CustomPayload { channel, data } => {
                if channel == "minecraft:brand" {
                    self.data.brand = Reader::new(data).string().ok();
                }
                if let Some(c) = self.channels.map.get_mut(channel) {
                    let shared = self.shared.clone();
                    let mut err = None;
                    let mut reply = |ch: &str, d: &[u8]| {
                        if let Err(e) = shared.write_frame::<P>(&P::make(Out::CustomPayload {
                            state: st,
                            channel: ch,
                            data: d,
                        })) {
                            err = Some(format!("write: {e}"));
                        }
                    };
                    c.payload(st, data, &mut reply);
                    if let Some(e) = err {
                        return Err(e);
                    }
                }
            }
            Event::RegistryData
            | Event::Tags
            | Event::FeatureFlags
            | Event::AddResourcePack(_)
            | Event::Other => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn b2nav_batch_average_is_vanillas() {
        // ChunkBatchSizeCalculator.onBatchFinished from its start values (2 000 000 ns, weight 1), computed by the Java formula
        let a0 = 2000000.0;
        // fast (clamped up to avg / 3), slow (clamped down to avg * 3), in range
        assert_eq!(
            super::batch_average(a0, 1, 0.0, 4),
            ((a0 + a0 / 3.0) / 2.0, 2)
        );
        assert_eq!(
            super::batch_average(a0, 1, 1e9, 4),
            ((a0 + a0 * 3.0) / 2.0, 2)
        );
        assert_eq!(super::batch_average(a0, 1, 12e6, 4), ((a0 + 3e6) / 2.0, 2));
        // `if (i > 0)`: an empty batch changes nothing
        assert_eq!(super::batch_average(a0, 1, 5e6, 0), (a0, 1));
        assert_eq!(super::batch_average(a0, 49, 8e6, 4).1, 49);
        // a run of slow batches (30 ms for 4 chunks each): the Java loop step by step, then 7e6 / avg as a float
        let (mut avg, mut w) = (a0, 1i32);
        let (mut javg, mut jw) = (a0, 1i32);
        for _ in 0..60 {
            (avg, w) = super::batch_average(avg, w, 30e6, 4);
            let e = 30e6 / 4.0;
            let f = if e < javg / 3.0 {
                javg / 3.0
            } else if e > javg * 3.0 {
                javg * 3.0
            } else {
                e
            };
            javg = (javg * f64::from(jw) + f) / f64::from(jw + 1);
            jw = 49.min(jw + 1);
            assert_eq!((avg, w), (javg, jw));
        }
        assert_eq!(super::batch_desired(avg), (7000000.0 / javg) as f32);
        assert_eq!(super::batch_desired(a0), 3.5);
    }
    use super::*;
    use crate::proto::v767::V767;
    use std::net::TcpListener;

    #[test]
    fn offline_uuid_matches_java() {
        // UUID.nameUUIDFromBytes("OfflinePlayer:Notch") = b50ad385-829d-3141-a216-7e7d7539ba7f
        assert_eq!(
            crate::proto::json::uuid_str(offline_uuid("Notch")),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    fn frame(threshold: i32, id: i32, body: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        p.w_varint(id);
        p.extend_from_slice(body);
        let mut inner = Vec::new();
        if threshold >= 0 {
            if p.len() as i32 >= threshold {
                inner.w_varint(p.len() as i32);
                inner.extend_from_slice(&crate::zlib::zlib_stored(&p));
            } else {
                inner.w_varint(0);
                inner.extend_from_slice(&p);
            }
        } else {
            inner = p;
        }
        let mut f = Vec::new();
        f.w_varint(inner.len() as i32);
        f.extend_from_slice(&inner);
        f
    }
    fn read_frames(s: &mut TcpStream, threshold: i32, n: usize) -> Vec<(i32, Vec<u8>)> {
        let mut w = Wire {
            r: Box::new(BufReader::new(s.try_clone().unwrap())),
            threshold,
        };
        (0..n)
            .map(|_| {
                let (p, _) = w.frame().unwrap().unwrap();
                let mut r = Reader::new(&p);
                let id = r.varint().unwrap();
                (id, p[r.pos()..].to_vec())
            })
            .collect()
    }

    /// A scripted server: login with compression and a login-plugin request, configuration with known packs, a registry and a
    /// keep-alive, then play with a teleport and a chunk batch. Checks every answer of the client.
    #[test]
    fn login_configuration_play_against_a_scripted_server() {
        scripted(true);
    }

    /// A bot's connection (`confirm_teleport` off): net leaves the teleport to the body and answers only the chunk batch.
    #[test]
    fn a_bot_connection_leaves_the_teleport_to_the_body() {
        scripted(false);
    }

    fn scripted(confirm: bool) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let f = read_frames(&mut s, -1, 2);
            assert_eq!(f[0].0, 0); // set_protocol
            assert_eq!(f[1].0, 0); // login_start
            let mut body = Vec::new();
            body.w_varint(256);
            s.write_all(&frame(-1, 0x03, &body)).unwrap(); // compress
            let mut b = Vec::new();
            b.w_varint(7);
            b.w_string("fml:loginwrapper");
            b.extend_from_slice(&[1, 2, 3]);
            s.write_all(&frame(256, 0x04, &b)).unwrap();
            let f = read_frames(&mut s, 256, 1);
            assert_eq!(f[0], (0x02, vec![7, 0])); // login_plugin_response: not understood
            let mut b = Vec::new();
            b.uuid(1);
            b.w_string("bot");
            b.w_varint(0);
            b.push(1);
            s.write_all(&frame(256, 0x02, &b)).unwrap(); // success
            let f = read_frames(&mut s, 256, 2);
            assert_eq!(f[0].0, 0x03); // login_acknowledged
            assert_eq!(f[1].0, 0x00); // settings (configuration)
            let mut b = Vec::new();
            b.w_varint(1);
            for x in ["minecraft", "core", "1.21.1"] {
                b.w_string(x);
            }
            s.write_all(&frame(256, 0x0e, &b)).unwrap(); // select_known_packs
            let mut b = Vec::new();
            b.w_string("minecraft:dimension_type");
            b.w_varint(300); // a big registry: compressed by the server
            for i in 0..300 {
                b.w_string(&format!("minecraft:dim_{i}"));
                b.push(0);
            }
            s.write_all(&frame(256, 0x07, &b)).unwrap(); // registry_data
            s.write_all(&frame(256, 0x04, &42i64.to_be_bytes()))
                .unwrap(); // keep_alive
            s.write_all(&frame(256, 0x03, &[])).unwrap(); // finish_configuration
            let f = read_frames(&mut s, 256, 3);
            assert_eq!(f[0], (0x07, vec![0])); // select_known_packs: none
            assert_eq!(f[1], (0x04, 42i64.to_be_bytes().to_vec()));
            assert_eq!(f[2].0, 0x03); // finish_configuration
            let mut b = Vec::new();
            for v in [1.5f64, 64.0, -2.5] {
                b.w_f64(v);
            }
            b.w_f32(90.0);
            b.w_f32(0.0);
            b.push(0);
            b.w_varint(5);
            s.write_all(&frame(256, 0x40, &b)).unwrap(); // position
            s.write_all(&frame(256, 0x0d, &[])).unwrap(); // chunk_batch_start
            s.write_all(&frame(256, 0x0c, &[4])).unwrap(); // chunk_batch_finished(4)
            let f = read_frames(&mut s, 256, if confirm { 3 } else { 1 });
            if confirm {
                assert_eq!(f[0], (0x00, vec![5])); // teleport_confirm
                assert_eq!(f[1].0, 0x1b); // position_look (echo on)
            }
            let last = &f[f.len() - 1];
            assert_eq!(last.0, 0x08); // chunk_batch_received
            let cpt = f32::from_be_bytes(last.1[..4].try_into().unwrap());
            // the answer depends on how long the batch took on this machine (wall time): only its clamped range is fixed here;
            // the formula itself is checked exactly by b2nav_batch_average_is_vanillas
            assert!(
                (7.0 / 6.0 - 0.01..=7.0 / (2.0 / 3.0) + 0.01).contains(&cpt),
                "chunks per tick {cpt}"
            );
        });
        let mut cfg = Config::offline(&addr, "bot");
        cfg.confirm_teleport = confirm;
        cfg.echo_teleport = true;
        let mut c =
            Conn::<V767>::connect(cfg, Box::new(NotUnderstood), Channels::default()).unwrap();
        let mut got_config = false;
        let mut states = Vec::new();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(10) {
            match c.rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Incoming::Configured(d)) => {
                    assert_eq!(d.registries.len(), 1);
                    assert_eq!(d.known_packs.len(), 1);
                    got_config = true;
                }
                Ok(Incoming::State(s)) => states.push(s),
                Ok(Incoming::Packet(p)) if V767::meta(&p).3 == "chunk_batch_finished" => break,
                Ok(Incoming::Closed(r)) => panic!("closed: {r}"),
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
        server.join().unwrap();
        assert!(got_config);
        assert_eq!(states, vec![State::Configuration, State::Play]);
        assert_eq!(c.state(), State::Play);
        // a configuration packet in play is refused before it reaches the wire
        assert!(c.send_out(Out::FinishConfiguration).is_err());
        let st = c.stats();
        assert_eq!(st.inbound.get("registry_data").map(|e| e.0), Some(1));
        c.close();
        assert!(c.is_closed());
    }
}
