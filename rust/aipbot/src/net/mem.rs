//! The in-memory transport (docs/proposed/bot-rust/sim.md): an in-process server [`listen`]s on an address; [`super::Conn::connect`] to
//! that address gets a byte pipe instead of a TCP socket. Everything else is the TCP connection's own code: the same frames (uncompressed
//! unless the server sends set_compression), the same codec, the same login, configuration and housekeeping (keep-alive, teleport confirm,
//! chunk-batch acknowledgements, brand and settings on `login`), delivered through the same `rx`.
//!
//! What differs is who runs the client's reader: there is no reader thread. The server writes whole frames into the pipe
//! ([`Peer::send`]) and then runs the client's side over them on its own thread ([`Peer::pump`]): decoded, answered, delivered to the bot's
//! `rx`, in order. A simulated run that drives its bots and its server on one thread is therefore deterministic: no thread decides when a
//! bot sees a packet. The pipe holds only whole frames between pumps, so a frame is never read half-written.

use super::{Channels, Config, Conn, LoginPluginHook, Session, Shared, State, Stats};
use super::{Stream, WriterState};
use crate::proto::Protocol;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The two directions of one in-memory connection.
#[derive(Default)]
pub(super) struct Link {
    to_client: Mutex<VecDeque<u8>>,
    to_server: Mutex<Vec<u8>>,
    client_closed: AtomicBool,
    server_closed: AtomicBool,
    /// a client outside this process's net (the simulator's TCP game port): its traffic is counted in [`external_counts`]
    external: bool,
}

/// The traffic of every external connection of this process (unit SIMDET2): connections made, connections closed, bytes the clients
/// wrote that reached the server's side, bytes the server queued for them (less what a closed connection never took).
static EXT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// `[connections, closed, bytes in, bytes out]` of the external connections ([`external`]) so far. The simulated host puts them in
/// its clock events, and the harness that runs the outside client grants game time only when both ends agree (scripts/sim/front/
/// follow.js): an outside client's packets then reach the server at the tick the game stood still at, not at a wall-time tick.
pub fn external_counts() -> [u64; 4] {
    [0, 1, 2, 3].map(|i| EXT[i].load(Ordering::SeqCst))
}

impl Link {
    pub(super) fn to_server(&self, b: &[u8]) -> io::Result<()> {
        if self.client_closed.load(Ordering::SeqCst) || self.server_closed.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"));
        }
        lock(&self.to_server).extend_from_slice(b);
        Ok(())
    }
    pub(super) fn client_close(&self) {
        self.client_closed.store(true, Ordering::SeqCst);
    }
    fn pending(&self) -> bool {
        !lock(&self.to_client).is_empty()
    }
}

/// The client's read side of the pipe: what the server wrote; 0 bytes (end of stream) when it is empty.
struct MemRead(Arc<Link>);
impl Read for MemRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut q = lock(&self.0.to_client);
        let n = buf.len().min(q.len());
        // the ring's two halves copied whole (not byte by byte)
        let (a, b) = q.as_slices();
        let k = n.min(a.len());
        buf[..k].copy_from_slice(&a[..k]);
        buf[k..n].copy_from_slice(&b[..n - k]);
        q.drain(..n);
        Ok(n)
    }
}

/// The servers listening in this process, by address.
fn listeners() -> &'static Mutex<HashMap<String, Sender<Peer>>> {
    static L: OnceLock<Mutex<HashMap<String, Sender<Peer>>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(HashMap::new()))
}

/// An in-process server's listening address; dropped, the address is free again.
pub struct Listener {
    addr: String,
    rx: Receiver<Peer>,
}

/// Listens on `addr` (any text; a connection's `Config::addr` must equal it). An address already listened on is refused.
pub fn listen(addr: &str) -> io::Result<Listener> {
    let mut g = lock(listeners());
    if g.contains_key(addr) {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, addr.to_string()));
    }
    let (tx, rx) = channel();
    g.insert(addr.to_string(), tx);
    Ok(Listener {
        addr: addr.to_string(),
        rx,
    })
}

impl Listener {
    /// The next connection made since the last call (never blocks).
    pub fn accept(&self) -> Option<Peer> {
        self.rx.try_recv().ok()
    }
    pub fn addr(&self) -> &str {
        &self.addr
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        lock(listeners()).remove(&self.addr);
    }
}

/// Is a simulated server of this process listening on `addr` (a connect to it does not block)?
pub fn listening(addr: &str) -> bool {
    find(addr).is_some()
}

pub(super) fn find(addr: &str) -> Option<Sender<Peer>> {
    lock(listeners()).get(addr).cloned()
}

/// The server's end of one in-memory connection.
pub struct Peer {
    link: Arc<Link>,
    name: String,
    /// runs the client's side over what is in the pipe (type-erased: the server's side needs no protocol type)
    pump: Box<dyn FnMut() + Send>,
}

impl Peer {
    /// The name the client connects as (its `Config::name`, as the server would learn from login_start).
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Is this a client outside this process's net (the simulator's TCP game port, [`external`])?
    pub fn external(&self) -> bool {
        self.link.external
    }
    /// One packet to the client: `body` is the packet id and its fields (uncompressed), framed here.
    pub fn send(&self, body: &[u8]) {
        if self.link.server_closed.load(Ordering::SeqCst) {
            return;
        }
        // the frame's length (varint) and the body straight into the pipe, no frame copy in between
        let (mut h, mut k, mut v) = ([0u8; 5], 0, body.len() as u32);
        loop {
            h[k] = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                k += 1;
                break;
            }
            h[k] |= 0x80;
            k += 1;
        }
        let mut q = lock(&self.link.to_client);
        if self.link.external && !self.link.client_closed.load(Ordering::SeqCst) {
            EXT[3].fetch_add((k + body.len()) as u64, Ordering::SeqCst);
        }
        q.extend(&h[..k]);
        q.extend(body);
    }
    /// Runs the client's side over everything sent since the last pump: decoded, answered, delivered to the bot in order.
    pub fn pump(&mut self) {
        (self.pump)();
    }
    /// The client's packets since the last call (each the id and its fields; uncompressed: the in-memory server never compresses).
    /// A malformed frame ends the list (and is dropped with everything after it).
    pub fn take(&self) -> Vec<Vec<u8>> {
        let raw = std::mem::take(&mut *lock(&self.link.to_server));
        let mut out = Vec::new();
        let mut i = 0;
        while i < raw.len() {
            let (mut len, mut k) = (0usize, 0);
            loop {
                let Some(b) = raw.get(i + k) else { return out };
                len |= ((b & 0x7f) as usize) << (7 * k);
                k += 1;
                if b & 0x80 == 0 {
                    break;
                }
                if k == 3 {
                    return out;
                }
            }
            let Some(f) = raw.get(i + k..i + k + len) else {
                return out;
            };
            out.push(f.to_vec());
            i += k + len;
        }
        out
    }
    /// The client closed its side (the bot quit).
    pub fn client_closed(&self) -> bool {
        self.link.client_closed.load(Ordering::SeqCst)
    }
    /// The server closes the connection: the client's next pump ends it with "server closed the connection" (as a TCP end of stream).
    pub fn close(&mut self) {
        self.link.server_closed.store(true, Ordering::SeqCst);
        self.pump();
    }
}

/// [`Conn::connect`] to an in-process listener: the client's first packets are written at once (as a TCP connect followed by the
/// reader thread's start); the server learns of the connection from [`Listener::accept`].
pub(super) fn connect<P: Protocol>(
    server: Sender<Peer>,
    cfg: Config,
    hook: Box<dyn LoginPluginHook>,
    channels: Channels,
) -> io::Result<Conn<P>> {
    let link = Arc::new(Link::default());
    let shared = Arc::new(Shared {
        w: Mutex::new(WriterState {
            stream: Stream::Mem(link.clone()),
            threshold: -1,
            state: State::Handshaking,
            buf: Vec::new(),
        }),
        stats: Mutex::new(Stats::default()),
        closed: AtomicBool::new(false),
    });
    let (tx, rx) = channel();
    let name = cfg.name.clone();
    let mut s = Session::<P>::new(
        cfg,
        shared.clone(),
        tx,
        Box::new(MemRead(link.clone())),
        hook,
        channels,
    );
    // the client's batch timing in game time (unit chunks): SIM_PROFILE's per-chunk time, never the wall clock
    s.batch_model = Some(
        forgeaip_sim::serve::chunk_send::SimProfile::global().map_or(
            forgeaip_sim::serve::chunk_send::SimProfile::quiet().client_chunk_ns,
            |p| p.client_chunk_ns,
        ),
    );
    let mut failed = s.start().err();
    let mut session = Some(s);
    let l = link.clone();
    let pump = move || {
        let Some(s) = session.as_mut() else { return };
        let end = loop {
            if let Some(e) = failed.take() {
                break e;
            }
            // nothing to read and the server still open: the client waits (a TCP reader would block here)
            if !l.pending() && !l.server_closed.load(Ordering::SeqCst) {
                if s.shared.closed.load(Ordering::SeqCst) {
                    break "closed by client".into();
                }
                return;
            }
            match s.step() {
                Ok(None) => {}
                Ok(Some(r)) | Err(r) => break r,
            }
        };
        s.finish(end);
        session = None;
    };
    server
        .send(Peer {
            link,
            name,
            pump: Box::new(pump),
        })
        .map_err(|_| io::Error::new(io::ErrorKind::ConnectionRefused, "listener gone"))?;
    Ok(Conn {
        shared,
        rx,
        thread: None,
    })
}

/// The client side of an in-memory connection run by someone outside this process's net (the simulator's TCP game port bridges a socket
/// in): the bridge writes the client's whole frames with [`External::write`] and forwards what the server sent from [`External::take`].
pub struct External(Arc<Link>);

impl External {
    /// The client's frames (whole frames only: a partial one would end the server's [`Peer::take`]).
    pub fn write(&self, frames: &[u8]) -> io::Result<()> {
        self.0.to_server(frames)?;
        EXT[2].fetch_add(frames.len() as u64, Ordering::SeqCst);
        Ok(())
    }
    /// What the server sent since the last call (whole frames).
    pub fn take(&self) -> Vec<u8> {
        lock(&self.0.to_client).drain(..).collect()
    }
    /// The client went away: what the server queued and the client never took leaves the count of bytes out.
    pub fn close(&self) {
        let mut q = lock(&self.0.to_client);
        if !self.0.client_closed.swap(true, Ordering::SeqCst) {
            EXT[3].fetch_sub(q.len() as u64, Ordering::SeqCst);
            q.clear();
            EXT[1].fetch_add(1, Ordering::SeqCst);
        }
    }
    /// The server closed the connection.
    pub fn server_closed(&self) -> bool {
        self.0.server_closed.load(Ordering::SeqCst)
    }
}

/// Connects an external client to the in-process listener on `addr` (its name until login: `name`); the server sees an ordinary [`Peer`]
/// whose pump does nothing (the bridge forwards the frames itself).
pub fn external(addr: &str, name: &str) -> io::Result<External> {
    let server = find(addr)
        .ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionRefused, addr.to_string()))?;
    let link = Arc::new(Link {
        external: true,
        ..Link::default()
    });
    server
        .send(Peer {
            link: link.clone(),
            name: name.to_string(),
            pump: Box::new(|| {}),
        })
        .map_err(|_| io::Error::new(io::ErrorKind::ConnectionRefused, "listener gone"))?;
    EXT[0].fetch_add(1, Ordering::SeqCst);
    Ok(External(link))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Incoming, NotUnderstood};
    use crate::proto::codec::{Reader, Wr};
    use crate::proto::v767::V767;
    use crate::proto::{Dir, Out};

    fn decode(state: State, f: &[u8]) -> (&'static str, <V767 as Protocol>::Packet) {
        let mut r = Reader::new(f);
        let id = r.varint().unwrap();
        let p = V767::decode(state, Dir::ToServer, id, &f[r.pos()..]).unwrap();
        (V767::meta(&p).3, p)
    }

    /// A scripted in-memory server: login, configuration, play; the client's net answers exactly as over TCP (net's tests), the bot's
    /// `rx` gets the states and packets in order, nothing runs on another thread, and the address is free again after the listener goes.
    #[test]
    fn login_and_play_over_the_pipe() {
        let l = listen("mem-test:1").unwrap();
        assert!(listen("mem-test:1").is_err());
        let mut cfg = Config::offline("mem-test:1", "Bot");
        cfg.confirm_teleport = true;
        let c = Conn::<V767>::connect(cfg, Box::new(NotUnderstood), Channels::default()).unwrap();
        let mut p = l.accept().unwrap();
        assert_eq!(p.name(), "Bot");
        let f = p.take();
        assert_eq!(f.len(), 2);
        assert_eq!(decode(State::Handshaking, &f[0]).0, "set_protocol");
        assert_eq!(decode(State::Login, &f[1]).0, "login_start");
        // login success -> login_acknowledged + settings (configuration)
        let mut b = Vec::new();
        b.w_varint(0x02);
        b.uuid(1);
        b.w_string("Bot");
        b.w_varint(0);
        b.push(1);
        p.send(&b);
        p.pump();
        let f = p.take();
        assert_eq!(f.len(), 2);
        assert_eq!(decode(State::Login, &f[0]).0, "login_acknowledged");
        assert_eq!(decode(State::Configuration, &f[1]).0, "settings");
        // finish_configuration -> its answer; then a keep-alive and a teleport in play, in one pump
        p.send(&[0x03]);
        p.pump();
        assert_eq!(
            decode(State::Configuration, &p.take()[0]).0,
            "finish_configuration"
        );
        let mut ka = vec![0x26];
        ka.extend_from_slice(&7i64.to_be_bytes());
        p.send(&ka);
        let mut b = vec![0x40];
        for v in [1.5f64, 64.0, -2.5] {
            b.w_f64(v);
        }
        b.w_f32(0.0);
        b.w_f32(0.0);
        b.push(0);
        b.w_varint(3);
        p.send(&b);
        p.pump();
        let names: Vec<&str> = p.take().iter().map(|f| decode(State::Play, f).0).collect();
        assert_eq!(names, ["keep_alive", "teleport_confirm"]);
        let mut got = Vec::new();
        while let Ok(i) = c.rx.try_recv() {
            got.push(match i {
                Incoming::State(s) => format!("{s:?}"),
                Incoming::Configured(_) => "configured".into(),
                Incoming::Packet(p) => V767::meta(&p).3.to_string(),
                Incoming::Closed(r) => format!("closed {r}"),
                Incoming::Bad { .. } => "bad".into(),
            });
        }
        assert_eq!(
            got,
            [
                "Configuration",
                "success",
                "Play",
                "configured",
                "finish_configuration",
                "keep_alive",
                "position"
            ]
        );
        // (net's own order, as over TCP: the state change before the packet that caused it)
        // a client packet in play goes through the pipe; the server's close ends the client
        c.send_out(Out::Pong {
            state: State::Play,
            id: 5,
        })
        .unwrap();
        assert_eq!(decode(State::Play, &p.take()[0]).0, "pong");
        assert_eq!(c.stats().outbound.get("pong").map(|e| e.0), Some(1));
        p.close();
        assert!(c.is_closed());
        assert!(
            matches!(c.rx.try_recv(), Ok(Incoming::Closed(r)) if r == "server closed the connection")
        );
        drop(l);
        assert!(find("mem-test:1").is_none());
    }

    /// The bot closes: the server sees it; writes fail afterwards.
    #[test]
    fn client_close_is_seen_by_the_server() {
        let l = listen("mem-test:2").unwrap();
        let mut c = Conn::<V767>::connect(
            Config::offline("mem-test:2", "B"),
            Box::new(NotUnderstood),
            Channels::default(),
        )
        .unwrap();
        let p = l.accept().unwrap();
        assert!(!p.client_closed());
        c.close();
        assert!(p.client_closed());
        assert!(c.is_closed());
    }
}
