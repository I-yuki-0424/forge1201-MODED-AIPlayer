//! The host as a service (`aipbot serve`, docs/proposed/bot-rust/service.md): one process for many bots of one game server, driven by the
//! JS console or a test harness through src/work/service/remote.js over a unix socket ([`proto`], [`socket`]). It owns the shared world
//! store, the work registries ([`WorkShared`]: temps, sites, the bots' own boxes), the bots on the scheduler ([`brain`]), the notes and
//! state.json ([`state`]).
//!
//! The network: the host connects to exactly one game server, the one it was started with (`--server`); no request names an address.
//! It listens on nothing but its unix socket.
//!
//! Ported now: the roster (add, remove, reconnect with the JS back-off), the bot views, one-off commands of the action layer through the
//! router (`runCommand`), cancel, settings, sites, temps, notes, state.json. Not ported (answered `not_ported`): jobs, scripts, the work
//! bots' moves (proto::NOT_PORTED names where each plugs in: a job runs as a second kind of [`brain::Order`] on the same brain).

pub mod brain;
mod build_admin;
pub mod builder;
pub mod clock;
pub mod construct;
pub mod litematica;
pub mod operator;
pub mod pit;
pub mod proto;
pub mod rcon_link;
pub mod resume;
pub mod scripts;
pub mod socket;
pub mod state;

use crate::bot::{Kit, Link, Options};
use crate::client::Shared;
use crate::data::Registry;
use crate::host::sched::{Clocks, Host};
use crate::proto::json::Json;
use crate::skills::options::{Opts, Rules, ToolPolicy, TIERS};
use crate::skills::runner::{j, Cancel};
use crate::stack::router::ROUTED;
use crate::work::bot::env::{Misses, OthersFn, PerBot, Settings as WorkSettings, Work};
use crate::work::bot::queue::{Gates, GatesO};
use crate::work::shared::{read, write, WorkShared};
use crate::work::sites::Sites;
use crate::work::tempblocks::TempBlocks;
use crate::work::temps::{Other, Temps};
use brain::{Ctl, HostSite, Kind, Order, Snap, SvcBrain, WorkCtx, OPS};
use proto::{Bots, Error, Method};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The view distance (chunks) a served bot asks for in play: the JS work service's (src/work/service/index.js defaultFactory `viewDistance: 4`).
pub const WORK_VIEW_DISTANCE: i8 = 4;

/// The connection of a served bot: offline mode to the host's server, asking for [`WORK_VIEW_DISTANCE`] in play as the JS service's bots do.
/// mineflayer's default 12 (capped at the server's 10) made the server generate and send 441 columns per bot; on a NEW world four bots walking
/// outward outran the generation after ~150 s (move_a "unreachable" on three new worlds, T26 2026-12-03; the JS bots on the same seeds passed).
pub fn work_link(server: &str, name: &str) -> Link {
    let mut link = Link::offline(server, name);
    if let Some(p) = link.cfg.info_play.as_mut() {
        // AIPBOT_VIEW_DISTANCE (2..32): a wider view for a site larger than the default view (the owner's 369 x 369 main storage)
        p.view_distance = std::env::var("AIPBOT_VIEW_DISTANCE")
            .ok()
            .and_then(|v| v.parse::<i8>().ok())
            .filter(|v| (2..=32).contains(v))
            .unwrap_or(WORK_VIEW_DISTANCE);
    }
    link
}

/// How the host was started.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// the control socket (created 0600; its directory must exist)
    pub socket: PathBuf,
    /// where state.json lives
    pub data: PathBuf,
    /// the one game server, host:port
    pub server: String,
    pub max_bots: usize,
    pub reconnect_ms: f64,
    pub workers: usize,
    /// how often bot views are pushed (ms): the second part of the mirror's staleness bound
    pub view_ms: u64,
    /// the game server's RCON, host:port (`--rcon`; the password from AIPBOT_RCON_PASSWORD): the work env's server moves and clears
    pub rcon: Option<(String, u16)>,
}

fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

impl Config {
    /// `--socket P --data D --server host:port [--max-bots N] [--reconnect-ms N] [--workers N] [--view-ms N] [--rcon host:port]`
    pub fn from_args(a: &[String]) -> Result<Config, String> {
        let mut c = Config {
            socket: PathBuf::new(),
            data: PathBuf::new(),
            server: String::new(),
            max_bots: 24,
            reconnect_ms: 3000.0,
            workers: 1,
            view_ms: 100,
            rcon: None,
        };
        let mut i = 0;
        while i < a.len() {
            let v = a
                .get(i + 1)
                .ok_or_else(|| format!("{} needs a value", a[i]))?;
            let num = |lo: u64, hi: u64| -> Result<u64, String> {
                v.parse::<u64>()
                    .ok()
                    .filter(|n| (lo..=hi).contains(n))
                    .ok_or_else(|| format!("{}: {lo}..{hi}", a[i]))
            };
            match a[i].as_str() {
                "--socket" => c.socket = PathBuf::from(v),
                "--data" => c.data = PathBuf::from(v),
                "--server" => {
                    let (h, p) = v.rsplit_once(':').ok_or("--server host:port")?;
                    if !host_ok(h) || !p.parse::<u16>().is_ok_and(|p| p > 0) {
                        return Err("--server host:port".into());
                    }
                    c.server = v.clone();
                }
                "--max-bots" => c.max_bots = num(1, proto::MAX_BOTS as u64)? as usize,
                "--reconnect-ms" => c.reconnect_ms = num(100, 60000)? as f64,
                "--workers" => c.workers = num(1, 16)? as usize,
                "--view-ms" => c.view_ms = num(20, 2000)?,
                "--rcon" => {
                    let (h, p) = v.rsplit_once(':').ok_or("--rcon host:port")?;
                    match p.parse::<u16>() {
                        Ok(p) if host_ok(h) && p > 0 => c.rcon = Some((h.to_string(), p)),
                        _ => return Err("--rcon host:port".into()),
                    }
                }
                o => return Err(format!("unknown option {o}")),
            }
            i += 2;
        }
        if c.socket.as_os_str().is_empty() || c.data.as_os_str().is_empty() || c.server.is_empty() {
            return Err("--socket, --data and --server are required".into());
        }
        Ok(c)
    }
}

/// A running or finished one-off command of a bot (commands.js `rec.cmd`).
struct Cmd {
    id: u64,
    name: String,
    args: Json,
    via: Vec<String>,
    status: &'static str,
    started: f64,
    cancel: Cancel,
    result: Option<Json>,
}

/// A bot of the roster (bots.js `rec`).
struct Rec {
    name: String,
    state: &'static str,
    job: Json,
    ctl: Arc<Ctl>,
    rules: Arc<Mutex<Arc<Rules>>>,
    cmd: Option<Cmd>,
    history: VecDeque<Json>,
    attempts: u32,
    /// when the reconnect is due (the host's `clocks.real()` ms: game time under `aipbot sim serve`)
    retry_at: Option<f64>,
    error: Option<String>,
    since: f64,
    snap: Snap,
    /// a running work-layer script (`run_script`): its id and cancel
    script: Option<(u64, Cancel)>,
    /// what the bot keeps across its envs (`bot.__stations`)
    per_bot: PerBot,
}

struct Inner {
    bots: BTreeMap<String, Rec>,
    settings: Json,
    seq: f64,
    jobs: Vec<Json>,
    log: VecDeque<Json>,
    cmd_seq: u64,
    /// since when a save is pending (`clocks.real()` ms)
    dirty: Option<f64>,
    pushed: HashMap<String, String>,
    restored: bool,
}

/// The service (module doc).
pub struct Service {
    pub cfg: Config,
    host: Mutex<Option<Host>>,
    clocks: Clocks,
    kit: Arc<Kit>,
    shared: Arc<Shared>,
    pub ws: Arc<WorkShared>,
    /// what every bot's work env is given (env.js botEnv's options: lines, misses, other bots, settings)
    work: Arc<Mutex<Work>>,
    /// the setting chestSlots (index.js `_slotsFor`)
    chest_slots: Arc<AtomicUsize>,
    placed: Arc<Mutex<HashSet<[i32; 3]>>>,
    inner: Mutex<Inner>,
    roster: Arc<Mutex<Vec<Arc<Ctl>>>>,
    clients: Mutex<Vec<socket::Out>>,
    next_id: AtomicU32,
    pub stopping: AtomicBool,
    /// the harness clock's grant (sim serve --pace follow)
    pub gate: clock::Gate,
    /// `clocks.real()` at the start (ms)
    started: f64,
    /// the RCON link (`--rcon` with AIPBOT_RCON_PASSWORD set)
    rcon: Option<Arc<rcon_link::RconLink>>,
    /// the construct jobs (construct.rs)
    constructs: Mutex<construct::Registry>,
    /// the station builder's build jobs (builder.rs)
    builds: Mutex<builder::Registry>,
    /// the pit jobs (pit.rs; locked after `inner`, never before)
    pits: Mutex<pit::Registry>,
    /// the bots' Syncmatica clients (litematica.rs)
    syncs: litematica::Syncs,
    /// the running routines (scripts.rs)
    routines: scripts::Book,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The simulated host's clocks ([`wall_on`]): `wall()` then reads its game clock, so every date and time limit of the service is game
/// time and the same in every run (unit SIMDET).
/// `aipbot sim serve`: [`wall`] (and every other reader of the host's clock, `sched::now_real` / `now_wall`) follows `c` from now on.
pub fn wall_on(c: Clocks) {
    crate::host::sched::install(c);
}

/// epoch ms
pub fn wall() -> f64 {
    crate::host::sched::now_wall()
}

/// The reconnect back-off (bots.js): `reconnect_ms` x 2^min(attempts, 5), at most a minute, counted from `now` on the host's clock
/// (`clocks.real()`: game ms under `aipbot sim serve`, so a fast simulated run waits the same game time as a 1x server).
pub fn backoff_due(now: f64, reconnect_ms: f64, attempts: u32) -> f64 {
    now + (reconnect_ms * 2f64.powi(attempts.min(5) as i32))
        .min(60000.0)
        .floor()
}

/// The delayed save: due 500 ms of the host's clock after the first change (`dirty`, `sched::now_real` ms).
pub fn save_due(dirty: Option<f64>, now: f64) -> bool {
    dirty.is_some_and(|t| now - t >= 500.0)
}

/// queue.js `byName`: `localeCompare(..., {numeric: true})` over bot names (digit runs by value).
pub fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    fn runs(s: &str) -> Vec<(bool, &str)> {
        let mut v = Vec::new();
        let mut start = 0;
        let bytes = s.as_bytes();
        for i in 1..=bytes.len() {
            if i == bytes.len() || bytes[i].is_ascii_digit() != bytes[start].is_ascii_digit() {
                v.push((bytes[start].is_ascii_digit(), &s[start..i]));
                start = i;
            }
        }
        v
    }
    let (ra, rb) = (runs(a), runs(b));
    for (x, y) in ra.iter().zip(rb.iter()) {
        let o = match (x.0, y.0) {
            (true, true) => {
                let (p, q) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
                p.len().cmp(&q.len()).then(p.cmp(q))
            }
            _ => crate::work::js::locale_cmp(x.1, y.1),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ra.len().cmp(&rb.len())
}

/// A string cut to `n` characters.
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl Service {
    pub fn new(cfg: Config) -> Result<Arc<Service>, String> {
        let host = Host::new(cfg.workers);
        Service::with_host(cfg, host, None)
    }

    /// The service over a given scheduler (host::sim hands it one whose bots it drives in lockstep with the simulated server).
    /// `direct`: an RCON link that replaces the one `--rcon` would open (host::sim answers it on its simulation thread).
    pub fn with_host(
        cfg: Config,
        host: Host,
        direct: Option<rcon_link::RconLink>,
    ) -> Result<Arc<Service>, String> {
        // the password from the environment only (remote.js sets AIPBOT_RCON_PASSWORD; a harness container has RCON_PASSWORD)
        let pw = std::env::var("AIPBOT_RCON_PASSWORD")
            .ok()
            .filter(|p| !p.is_empty())
            .or_else(|| {
                std::env::var("RCON_PASSWORD")
                    .ok()
                    .filter(|p| !p.is_empty())
            });
        let rcon = match (&cfg.rcon, pw, direct) {
            (Some(_), Some(_), Some(d)) => Some(Arc::new(d)),
            (Some((h, p)), Some(pw), None) => {
                Some(Arc::new(rcon_link::RconLink::new(h.clone(), *p, pw)))
            }
            _ => None,
        };
        let reg = Arc::new(Registry::try_vanilla()?);
        let kit = Arc::new(Kit::new(reg.clone())?);
        let shared = Arc::new(Shared::with_vanilla(reg));
        // the worlds' handover windows on the host's clock (game time under `aipbot sim serve`)
        shared.worlds.set_clocks(host.clocks);
        let t0 = host.clocks.real();
        let clock: crate::build::ledger::Clock = Arc::new(wall);
        let ws = WorkShared::new(
            Temps::new(clock),
            Sites::new(&[]),
            TempBlocks::from_env(std::env::var("TEMP_BLOCK").ok().as_deref()),
        );
        let clocks = host.clocks;
        let roster: Arc<Mutex<Vec<Arc<Ctl>>>> = Arc::new(Mutex::new(Vec::new()));
        {
            let (r1, r2) = (roster.clone(), roster.clone());
            write(&ws.temps).attach(
                Some(Arc::new(move |name: &str| {
                    lock(&r1).iter().any(|c| {
                        c.name == name && !c.gone.load(Ordering::SeqCst) && {
                            let s = c.snap();
                            s.online && s.alive && s.health.is_some_and(|h| h > 0.0)
                        }
                    })
                })),
                Some(Arc::new(move || {
                    lock(&r2)
                        .iter()
                        .filter(|c| !c.gone.load(Ordering::SeqCst))
                        .filter_map(|c| {
                            let s = c.snap();
                            s.online.then(|| Other {
                                name: c.name.clone(),
                                x: s.pos[0],
                                y: s.pos[1],
                                z: s.pos[2],
                            })
                        })
                        .collect()
                })),
            );
        }
        std::fs::create_dir_all(&cfg.data).map_err(|e| format!("data dir: {e}"))?;
        // the lines at containers (bot/queue.js; index.js: holdMs 60 s, waitMs 180 s, `_slotsFor`)
        let chest_slots = Arc::new(AtomicUsize::new(3));
        let gates = {
            let (ws2, cs) = (ws.clone(), chest_slots.clone());
            Gates::new(GatesO {
                hold_ms: 60000.0,
                wait_ms: 180000.0,
                slots_for: Some(Arc::new(move |key: &str| slots_for(&ws2, &cs, key))),
            })
        };
        let others: OthersFn = {
            let r3 = roster.clone();
            Arc::new(move |me: &str| {
                lock(&r3)
                    .iter()
                    .filter(|c| c.name != me && !c.gone.load(Ordering::SeqCst))
                    .filter_map(|c| {
                        let s = c.snap();
                        s.online.then(|| crate::nav::env::Spot {
                            name: c.name.clone(),
                            pos: s.pos,
                        })
                    })
                    .collect()
            })
        };
        let work = Arc::new(Mutex::new(Work {
            ws: Some(ws.clone()),
            gates: Some(gates),
            stock_miss: Some(Misses::new(120000.0)),
            others: Some(others),
            settings: work_settings(&state::default_settings()),
            worker: false,
        }));
        Ok(Arc::new(Service {
            work,
            chest_slots,
            cfg,
            host: Mutex::new(Some(host)),
            clocks,
            kit,
            shared,
            ws,
            placed: Arc::new(Mutex::new(HashSet::new())),
            inner: Mutex::new(Inner {
                bots: BTreeMap::new(),
                settings: state::default_settings(),
                seq: 0.0,
                jobs: Vec::new(),
                log: VecDeque::new(),
                cmd_seq: 0,
                dirty: None,
                pushed: HashMap::new(),
                restored: false,
            }),
            roster,
            clients: Mutex::new(Vec::new()),
            next_id: AtomicU32::new(1),
            stopping: AtomicBool::new(false),
            gate: clock::Gate::default(),
            started: t0,
            rcon,
            constructs: Mutex::new(construct::Registry::default()),
            builds: Mutex::new(builder::Registry::default()),
            pits: Mutex::new(pit::Registry::default()),
            syncs: litematica::Syncs::default(),
            routines: scripts::Book::default(),
        }))
    }

    // ---- notes, events -------------------------------------------------------------------------------------------------------------

    /// index.js `note`: kept (400), pushed to the clients, printed unless debug.
    pub fn note(&self, level: &str, msg: &str) {
        let e = j::o(vec![
            ("t", j::n(wall().floor())),
            ("level", j::s(level)),
            ("msg", j::s(&cut(msg, 900))),
        ]);
        {
            let mut g = lock(&self.inner);
            g.log.push_back(e.clone());
            if g.log.len() > 400 {
                g.log.pop_front();
            }
        }
        if level != "debug" || std::env::var_os("AIPBOT_DEBUG_NOTES").is_some() {
            println!("[host] {level} {}", cut(msg, 900));
        }
        self.broadcast(&proto::event("note", e));
    }

    pub fn add_client(&self, o: socket::Out) {
        // a client that connects to a running host (a console restarted next to its host container) gets every bot's view and the jobs at the
        // next pass, not only the ones that change afterwards: idle bots would be missing from its mirror
        {
            let mut g = lock(&self.inner);
            g.pushed.clear();
        }
        let mut c = lock(&self.clients);
        c.retain(|x| x.alive());
        // follow: the game time at once, so the harness's clock follows this connection from its start (unit SIMDET: until its first clock
        // line the other connection's time moved the clock, and a timer could fire before this connection's views of that time were read)
        if self.gate.follows() {
            o.send(&clock::event(self.clocks.real()));
        }
        c.push(o);
    }
    pub fn clients(&self) -> usize {
        let mut c = lock(&self.clients);
        c.retain(|x| x.alive());
        c.len()
    }
    pub fn broadcast(&self, line: &str) {
        // an event the harness may act on (a finished command, a script's end, a state change) ends a grant: the game waits at its pace
        // for the harness's answer instead of running on to its next timer (clock.rs); views, notes and the clock itself do not
        if clock::acts_on(line) {
            self.gate.withdraw();
        }
        let mut c = lock(&self.clients);
        c.retain(|x| x.send(line));
    }

    fn dirty(g: &mut Inner) {
        if g.dirty.is_none() {
            g.dirty = Some(crate::host::sched::now_real());
        }
    }

    // ---- rules -----------------------------------------------------------------------------------------------------------------------

    fn rules_of(&self, settings: &Json) -> Rules {
        let tp = settings.get("toolPolicy");
        let mut pol = [None; 6];
        for (i, t) in TIERS.iter().enumerate() {
            pol[i] = match tp.get(t).str() {
                Some("use_up") => Some(ToolPolicy::UseUp),
                Some("keep") => Some(ToolPolicy::Keep),
                _ => None,
            };
        }
        let site = Arc::new(HostSite {
            ws: self.ws.clone(),
            placed: self.placed.clone(),
        });
        Rules {
            opts: Opts {
                retire_worn: settings.get("retireWorn").bool() != Some(false),
                tool_policy: Some(pol),
                ..Opts::default()
            },
            placed: self.placed.clone(),
            ..Rules::work(site)
        }
    }

    // ---- the roster ------------------------------------------------------------------------------------------------------------------

    fn connect(self: &Arc<Self>, name: &str) {
        let (ctl, rules, fall_guard, per_bot) = {
            let mut g = lock(&self.inner);
            let settings = g.settings.clone();
            let Some(r) = g.bots.get_mut(name) else {
                return;
            };
            r.ctl = Ctl::new(name);
            r.state = "connecting";
            r.error = None;
            *lock(&r.rules) = Arc::new(self.rules_of(&settings));
            (
                r.ctl.clone(),
                r.rules.clone(),
                settings.get("fallGuard").bool() != Some(false),
                r.per_bot.clone(),
            )
        };
        let wctx = WorkCtx {
            work: self.work.clone(),
            ws: self.ws.clone(),
            per_bot,
            rcon: self
                .rcon
                .clone()
                .map(|l| Arc::new(move |c: &str| l.command(c)) as crate::work::bot::env::Rcon),
            moved: {
                let c = ctl.clone();
                Some(Arc::new(move |m: Json| c.moved(m)) as crate::work::bot::env::Moved)
            },
        };
        {
            let mut ro = lock(&self.roster);
            ro.retain(|c| c.name != name);
            ro.push(ctl.clone());
        }
        let me = self.clone();
        let name = name.to_string();
        let who = name.clone();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let sync = self.syncs.fresh(&name);
        let job = move || {
            let opts = Options {
                fall_guard,
                ..Options::default()
            };
            let r = crate::bot::Bot::connect(
                me.shared.clone(),
                me.kit.clone(),
                id,
                {
                    let mut l = work_link(&me.cfg.server, &name);
                    if litematica::enabled() {
                        l.channels
                            .register(crate::net::syncmatica::CHANNEL, sync.channel());
                    }
                    l
                },
                opts,
                me.clocks.real(),
            );
            match r {
                Ok(bot) => {
                    let mut h = lock(&me.host);
                    match h.as_mut() {
                        Some(h) => h.add(
                            bot,
                            Box::new(litematica::SyncBrain {
                                inner: SvcBrain::new(ctl, rules).with_work(wctx),
                                sb: sync,
                            }),
                        ),
                        None => ctl.gone.store(true, Ordering::SeqCst),
                    }
                }
                Err(e) => {
                    {
                        let mut g = lock(&me.inner);
                        if let Some(r) = g.bots.get_mut(&name) {
                            r.error = Some(cut(&e.to_string(), 200));
                        }
                    }
                    ctl.gone.store(true, Ordering::SeqCst);
                }
            }
        };
        // a simulated server in this process (net::mem): the connect does not block, so it runs here, in the order of the requests, and the
        // bot joins at the next tick (unit SIMDET: on a thread of its own the OS decided which bot joined first, and at which tick)
        if crate::net::mem::listening(&self.cfg.server) {
            job();
            return;
        }
        let spawned = std::thread::Builder::new()
            .name(format!("connect-{who}"))
            .spawn(job);
        if spawned.is_err() {
            self.note("warn", &format!("bot {who}: no thread to connect"));
        }
    }

    fn add_bot(self: &Arc<Self>, name: &str, job: Json) -> Result<Json, Error> {
        {
            let mut g = lock(&self.inner);
            if g.bots.contains_key(name) {
                return Err(Error::new("conflict", format!("bot {name} exists")));
            }
            if g.bots.len() >= self.cfg.max_bots {
                return Err(Error::new(
                    "conflict",
                    format!("at most {} bots", self.cfg.max_bots),
                ));
            }
            g.bots.insert(
                name.to_string(),
                Rec {
                    name: name.to_string(),
                    state: "connecting",
                    job,
                    ctl: Ctl::new(name),
                    rules: Arc::new(Mutex::new(Arc::new(Rules::default()))),
                    cmd: None,
                    history: VecDeque::new(),
                    attempts: 0,
                    retry_at: None,
                    error: None,
                    since: wall(),
                    snap: Snap::default(),
                    script: None,
                    per_bot: PerBot::default(),
                },
            );
            Self::dirty(&mut g);
        }
        self.connect(name);
        self.note("info", &format!("bot {name} added"));
        let g = lock(&self.inner);
        Ok(g.bots.get(name).map_or(Json::Null, |r| self.view(&g, r)))
    }

    fn remove_bot(&self, name: &str) -> Result<Json, Error> {
        {
            let mut g = lock(&self.inner);
            let Some(r) = g.bots.remove(name) else {
                return Err(Error::new("not_found", format!("no bot {name}")));
            };
            if let Some(c) = &r.cmd {
                c.cancel.cancel();
            }
            r.ctl.quit.store(true, Ordering::SeqCst);
            g.pushed.remove(name);
            Self::dirty(&mut g);
        }
        lock(&self.roster).retain(|c| c.name != name);
        self.note("info", &format!("bot {name} removed"));
        self.broadcast(&proto::event("removed", j::o(vec![("name", j::s(name))])));
        Ok(j::o(vec![("ok", j::b(true))]))
    }

    // ---- views -----------------------------------------------------------------------------------------------------------------------

    fn cmd_view(c: &Cmd) -> Json {
        j::o(vec![
            ("id", j::n(c.id as f64)),
            ("name", j::s(&c.name)),
            ("status", j::s(c.status)),
            ("since", j::n(c.started)),
            ("result", c.result.clone().unwrap_or(Json::Null)),
            ("progress", Json::Null),
        ])
    }

    /// bots.js `_botView` (the work layer's fields null until it is ported).
    fn view(&self, _g: &Inner, r: &Rec) -> Json {
        let on = r.state == "online";
        let s = &r.snap;
        let rules = lock(&r.rules).clone();
        let round = |v: f64| (v * 10.0).round() / 10.0;
        let items: &[(i64, String, i64, i64, Option<u32>)] = if on { &s.items } else { &[] };
        let inv: Vec<_> = items.iter().filter(|i| (9..45).contains(&i.0)).collect();
        let pickaxes: i64 = inv
            .iter()
            .filter(|i| i.1.ends_with("_pickaxe"))
            .map(|i| i.2)
            .sum();
        let free = (9..45)
            .filter(|k| !s.items.iter().any(|i| i.0 == *k))
            .count();
        let tools: Vec<Json> = inv
            .iter()
            .filter(|i| {
                i.4.is_some()
                    && ["_pickaxe", "_axe", "_shovel", "_hoe", "_sword"]
                        .iter()
                        .any(|t| i.1.ends_with(t))
            })
            .take(12)
            .map(|i| {
                let max = i.4.unwrap_or(0);
                let left = f64::from(max) - i.3 as f64;
                let worn = rules.opts.retire_worn
                    && !(rules.opts.tool_policy.is_some_and(|p| {
                        crate::skills::options::tier_of(&i.1)
                            .is_some_and(|t| p[t] == Some(ToolPolicy::UseUp))
                    }))
                    && left
                        <= aipcore::jsmath::max(
                            rules.opts.worn_min,
                            (f64::from(max) * rules.opts.worn_reserve).ceil(),
                        );
                j::o(vec![
                    ("name", j::s(&i.1)),
                    ("left", j::n(left)),
                    ("max", j::i(max.into())),
                    ("worn", j::b(worn)),
                ])
            })
            .collect();
        let dim = if on {
            s.dim.as_deref().map_or(Json::Null, |d| {
                j::s(
                    &crate::work::world::dimensions::canon(Some(d))
                        .unwrap_or_else(|| d.to_string()),
                )
            })
        } else {
            Json::Null
        };
        let null = Json::Null;
        j::o(vec![
            ("name", j::s(&r.name)),
            ("state", j::s(r.state)),
            ("dim", dim),
            ("job", r.job.clone()),
            ("working", j::b(false)),
            ("retired", null.clone()),
            ("error", r.error.as_deref().map_or(Json::Null, j::s)),
            ("cmd", r.cmd.as_ref().map_or(Json::Null, Self::cmd_view)),
            (
                "pos",
                if on {
                    j::o(vec![
                        ("x", j::n(round(s.pos[0]))),
                        ("y", j::n(round(s.pos[1]))),
                        ("z", j::n(round(s.pos[2]))),
                    ])
                } else {
                    Json::Null
                },
            ),
            (
                "health",
                if on {
                    s.health.map_or(Json::Null, j::n)
                } else {
                    Json::Null
                },
            ),
            (
                "food",
                if on {
                    s.food.map_or(Json::Null, j::n)
                } else {
                    Json::Null
                },
            ),
            ("pickaxes", j::i(pickaxes)),
            ("free", if on { j::i(free as i64) } else { Json::Null }),
            ("tools", j::a(tools)),
            (
                "script",
                self.routines
                    .script_view(&r.name, r.script.as_ref().map(|s| s.0)),
            ),
            (
                "routine",
                self.routines
                    .routine_view(&r.name, r.script.as_ref().map(|s| s.0)),
            ),
            ("phase", null.clone()),
            ("act", null.clone()),
            ("problem", null.clone()),
            ("inPit", j::b(false)),
            (
                "reflex",
                match (&s.reflex, on) {
                    (Some((kind, at)), true) if wall() - at < 120000.0 => j::o(vec![
                        ("kind", j::s(kind)),
                        ("s", j::n(((wall() - at) / 1000.0).round())),
                        ("n", j::i(s.reflexes as i64)),
                    ]),
                    _ => null.clone(),
                },
            ),
            ("moved", null),
        ])
    }

    fn status(&self) -> Json {
        let cjobs: Vec<Json> = self.construct_views();
        let bjobs: Vec<Json> = self.build_views();
        let g = lock(&self.inner);
        let pjobs = self.pit_views(&g);
        let counts = read(&self.ws.temps).counts();
        let (host, port) = self
            .cfg
            .server
            .rsplit_once(':')
            .unwrap_or((&self.cfg.server, "25565"));
        j::o(vec![
            ("now", j::n(wall().floor())),
            (
                "uptime",
                j::n((self.clocks.real() - self.started).max(0.0).floor()),
            ),
            (
                "server",
                j::o(vec![
                    ("host", j::s(host)),
                    ("port", j::n(port.parse::<f64>().unwrap_or(25565.0))),
                ]),
            ),
            ("settings", g.settings.clone()),
            ("rcon", j::b(self.rcon.is_some())),
            (
                "temps",
                Json::Obj(
                    crate::work::nbtfile::js_entries(&counts)
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), j::n(*v)))
                        .collect(),
                ),
            ),
            ("maxBots", j::i(self.cfg.max_bots as i64)),
            ("map", j::b(false)),
            ("problems", j::i(0)),
            (
                "bots",
                j::a(g.bots.values().map(|r| self.view(&g, r)).collect()),
            ),
            (
                "jobs",
                j::a(
                    cjobs
                        .into_iter()
                        .chain(bjobs)
                        .chain(pjobs)
                        .chain(g.jobs.iter().map(kept_job_view))
                        .collect(),
                ),
            ),
            ("harness", j::a(vec![])),
            ("log", {
                let l: Vec<Json> = g
                    .log
                    .iter()
                    .filter(|e| e.get("level").str() != Some("debug"))
                    .cloned()
                    .collect();
                j::a(l[l.len().saturating_sub(60)..].to_vec())
            }),
            ("runtime", j::s("rust")),
        ])
    }

    // ---- commands --------------------------------------------------------------------------------------------------------------------

    /// links.js `_link`: `site` becomes coordinates; deposit / withdraw on a linked machine go to its container.
    fn link(&self, command: &str, mut args: Json) -> Result<(Json, Vec<String>), Error> {
        let sites = read(&self.ws.sites);
        if args.has("site") {
            let Some(n) = args.get("site").str() else {
                return Err(Error::invalid("site must be the name of a tagged block"));
            };
            let Some(s) = sites.get(n) else {
                return Err(Error::invalid(format!("no tagged block {}", cut(n, 24))));
            };
            let (x, y, z) = (s.x, s.y, s.z);
            if let Json::Obj(o) = &mut args {
                o.retain(|(k, _)| k != "site");
            }
            args = j::merge(args, j::cell([x, y, z]));
        }
        let xyz = ["x", "y", "z"].map(|k| args.get(k).int().and_then(|v| i32::try_from(v).ok()));
        let [Some(x), Some(y), Some(z)] = xyz else {
            return Ok((args, vec![]));
        };
        let Some(at) = sites.at(x, y, z) else {
            return Ok((args, vec![]));
        };
        if ["smelt", "craft"].contains(&command) && (at.via.is_some() || at.purpose == "furnace") {
            return Err(Error::invalid(format!(
                "{} is a machine: use deposit to put items in and withdraw to take them out",
                at.name
            )));
        }
        if !["deposit", "withdraw"].contains(&command) || at.via.is_none() {
            return Ok((args, vec![]));
        }
        match sites.through(x, y, z) {
            Ok(Some((ex, ey, ez, via))) => Ok((j::merge(args, j::cell([ex, ey, ez])), via)),
            Ok(None) => Ok((args, vec![])),
            Err(e) => Err(Error::invalid(e)),
        }
    }

    fn run_command(&self, bots: Bots, command: &str, args: Json) -> Result<Json, Error> {
        // the meta commands are the work layer's (journey, gather, bridge ...): not ported
        let ported = crate::skills::COMMANDS.contains(&command)
            || command == "stop"
            || OPS.contains(&command)
            || operator::OPS.contains(&command);
        if !ported {
            return Err(Error::new(
                "not_ported",
                operator::not_ported(command).unwrap_or_else(|| format!("command {command} is not ported to BOT_RUNTIME=rust (the work layer: src/work/service/commands.js)")),
            ));
        }
        operator::check_args(command, &args).map_err(Error::invalid)?;
        if command == "journey" {
            crate::work::bot::journey::check_args(&args).map_err(Error::invalid)?;
        }
        if command == "set_spawn" {
            crate::work::bot::bed::check_args(&args).map_err(Error::invalid)?;
        }
        if command == "gather" || command == "obtain" {
            crate::work::jobs::gather::check_args(command, &args).map_err(Error::invalid)?;
        }
        if command == "move_to" && !args.get("dim").absent() {
            let ok = crate::work::world::dimensions::is_dim(args.get("dim").str());
            if !ok {
                return Err(Error::invalid(
                    "dim: overworld, nether, end, or a dimension id such as twilightforest:twilight_forest",
                ));
            }
        }
        let (args, via) = self.link(command, args)?;
        let raw = {
            let g = lock(&self.inner);
            g.settings.get("rawCommands").bool() == Some(true)
        };
        let mut g = lock(&self.inner);
        let mut names: Vec<String> = match bots {
            Bots::All => g
                .bots
                .values()
                .filter(|r| r.state == "online")
                .map(|r| r.name.clone())
                .collect(),
            Bots::Names(v) => v,
        };
        if names.is_empty() {
            return Err(Error::new("conflict", "no bot is online"));
        }
        names.sort_by(|a, b| by_name(a, b));
        names.dedup();
        let (mut started, mut refused, mut cmds) = (Vec::new(), Vec::new(), Vec::new());
        for n in names {
            let refuse = |why: String| j::o(vec![("name", j::s(&n)), ("why", j::s(&why))]);
            let seq = g.cmd_seq + 1;
            let Some(r) = g.bots.get_mut(&n) else {
                refused.push(refuse("no such bot".into()));
                continue;
            };
            if r.state != "online" {
                refused.push(refuse(r.state.into()));
                continue;
            }
            let running =
                r.cmd.as_ref().is_some_and(|c| c.status == "running") || r.script.is_some();
            if command == "stop" {
                if let Some(c) = r.cmd.as_ref().filter(|c| c.status == "running") {
                    c.cancel.cancel();
                }
                // commands.js: Stop ends a routine too (never a one-off script)
                if let Some((id, c)) = &r.script {
                    if self.routines.is_routine(&n, Some(*id)) {
                        c.cancel();
                    }
                }
                started.push(j::s(&n));
                continue;
            }
            if running {
                let busy = match (&r.cmd, &r.script) {
                    (_, Some(_)) => "a script".to_string(),
                    (Some(c), None) => c.name.clone(),
                    (None, None) => String::new(),
                };
                refused.push(refuse(format!("busy with {busy} (send Stop first)")));
                continue;
            }
            // commands.js: the operator's move_to climbs / walks in legs, a container verb at a cell goes through its line, build_bridge and
            // surface are the work env's (the work port); the rest of the action layer's commands go to the router or the instruction
            let op = match command {
                "move_to" => true,
                "deposit" | "withdraw" => ["x", "y", "z"]
                    .iter()
                    .all(|k| args.get(k).num().is_some_and(|v| v.fract() == 0.0)),
                "build_bridge" | "surface" | "journey" | "gather" | "obtain" | "set_spawn" => true,
                _ => operator::OPS.contains(&command),
            };
            let skills_cmd = crate::skills::COMMANDS.contains(&command);
            // the operator's `dim` of move_to is the work env's (commands.js: another dimension -> journey, the same one -> dropped)
            let checked = if command == "move_to" && !args.get("dim").absent() {
                j::o(vec![
                    ("x", args.get("x").clone()),
                    ("y", args.get("y").clone()),
                    ("z", args.get("z").clone()),
                ])
            } else {
                args.clone()
            };
            if let Some(f) = skills_cmd
                .then(|| crate::skills::validate_args(command, &checked).err())
                .flatten()
            {
                let why = f
                    .detail
                    .get("why")
                    .str()
                    .map_or_else(|| f.reason.as_str().to_string(), str::to_string);
                refused.push(refuse(why));
                continue;
            }
            let cancel = Cancel::default();
            r.cmd = Some(Cmd {
                id: seq,
                name: command.to_string(),
                args: args.clone(),
                via: via.clone(),
                status: "running",
                started: wall().floor(),
                cancel: cancel.clone(),
                result: None,
            });
            r.ctl.order(Order {
                id: seq,
                name: command.to_string(),
                args: args.clone(),
                routed: !raw && ROUTED.contains(&command),
                cancel,
                kind: if op { Kind::Op } else { Kind::Instr },
            });
            if let Some(c) = &r.cmd {
                cmds.push((n.clone(), Self::cmd_view(c)));
            }
            g.cmd_seq = seq;
            started.push(j::s(&n));
        }
        Self::dirty(&mut g);
        let mut out = vec![("started", j::a(started)), ("refused", j::a(refused))];
        if !via.is_empty() {
            out.push(("via", j::a(via.iter().map(|v| j::s(v)).collect())));
        }
        out.push(("cmds", Json::Obj(cmds.into_iter().collect())));
        Ok(j::o(out))
    }

    fn cancel(&self, name: &str, id: Option<u64>) -> Result<Json, Error> {
        let g = lock(&self.inner);
        let Some(r) = g.bots.get(name) else {
            return Err(Error::new("not_found", format!("no bot {name}")));
        };
        let hit = r
            .cmd
            .as_ref()
            .filter(|c| c.status == "running" && id.is_none_or(|i| i == c.id));
        if let Some(c) = hit {
            c.cancel.cancel();
        }
        let sc = r
            .script
            .as_ref()
            .filter(|(sid, _)| id.is_none_or(|i| i == *sid));
        if let Some((_, c)) = sc {
            c.cancel();
        }
        Ok(j::o(vec![(
            "cancelled",
            j::b(hit.is_some() || sc.is_some()),
        )]))
    }

    /// A finished command (commands.js `_exec`'s `finish`).
    fn finished(
        &self,
        g: &mut Inner,
        name: &str,
        id: u64,
        o: &crate::skills::Outcome,
    ) -> Option<Json> {
        let r = g.bots.get_mut(name)?;
        let c = r.cmd.as_mut().filter(|c| c.id == id)?;
        let ok = o.ok;
        c.status = if c.cancel.is_set() && !ok {
            "cancelled"
        } else if ok {
            "ok"
        } else {
            "failed"
        };
        let ms = (wall().floor() - c.started).max(0.0);
        let detail = if o.detail.is_null() {
            Json::Null
        } else {
            j::s(&cut(&o.detail.to_string(), 240))
        };
        c.result = Some(j::o(vec![
            ("ok", j::b(ok)),
            (
                "reason",
                if ok {
                    Json::Null
                } else {
                    j::s(o.reason.map_or("error", |r| r.as_str()))
                },
            ),
            ("detail", detail),
            ("ms", j::n(ms)),
        ]));
        let h = j::o(vec![
            ("id", j::n(c.id as f64)),
            ("name", j::s(&c.name)),
            ("args", c.args.clone()),
            ("status", j::s(c.status)),
            ("ms", j::n(ms)),
            (
                "reason",
                if ok {
                    Json::Null
                } else {
                    j::s(o.reason.map_or("error", |r| r.as_str()))
                },
            ),
            ("at", j::n(c.started)),
        ]);
        let view = Self::cmd_view(c);
        r.history.push_front(h);
        r.history.truncate(12);
        Self::dirty(g);
        Some(view)
    }

    /// `run_script`: script.js `runScript(script, env)` on one bot's work env (remote.js's `envFactory(bot).runRemote`); answers the id at
    /// once, the outcome comes as a `script` event {name, id, result}.
    fn run_script(
        &self,
        name: &str,
        script: Json,
        policy: Option<Json>,
        sites: Option<Json>,
    ) -> Result<Json, Error> {
        let mut g = lock(&self.inner);
        let seq = g.cmd_seq + 1;
        let Some(r) = g.bots.get_mut(name) else {
            return Err(Error::new("not_found", format!("no bot {name}")));
        };
        if r.state != "online" {
            return Err(Error::new("conflict", format!("bot {name} is {}", r.state)));
        }
        if r.script.is_some() || r.cmd.as_ref().is_some_and(|c| c.status == "running") {
            return Err(Error::new("conflict", format!("bot {name} is busy")));
        }
        let cancel = Cancel::default();
        r.script = Some((seq, cancel.clone()));
        r.ctl.order(Order {
            id: seq,
            name: "script".into(),
            args: Json::Null,
            routed: false,
            cancel,
            kind: Kind::Script {
                script,
                policy,
                sites,
            },
        });
        g.cmd_seq = seq;
        Ok(j::o(vec![("id", j::i(seq as i64))]))
    }

    // ---- settings, sites, temps ------------------------------------------------------------------------------------------------------

    fn set_settings(&self, patch: &[(String, Json)]) -> Result<Json, Error> {
        let mut g = lock(&self.inner);
        let mut s = g.settings.clone();
        for (k, v) in patch {
            let v = match k.as_str() {
                "tempBlock" => {
                    let t = v.str().unwrap_or("");
                    let names = write(&self.ws.temp_blocks)
                        .set_extra_str(t)
                        .map_err(Error::invalid)?;
                    j::s(&names.join(","))
                }
                "reachChunks" => {
                    let n = v.num().unwrap_or(50.0);
                    write(&self.ws.sites).set_reach(n).map_err(Error::invalid)?;
                    v.clone()
                }
                "toolPolicy" | "display" => j::merge(s.get(k).clone(), v.clone()),
                _ => v.clone(),
            };
            s = j::merge(s, Json::Obj(vec![(k.clone(), v)]));
        }
        g.settings = s.clone();
        self.sync_work(&s);
        let rules = self.rules_of(&s);
        for r in g.bots.values() {
            let mut cur = lock(&r.rules);
            let preempt = cur.preempt.clone();
            *cur = Arc::new(Rules {
                preempt,
                ..rules.clone()
            });
        }
        Self::dirty(&mut g);
        drop(g);
        self.broadcast(&proto::event("settings", s.clone()));
        Ok(s)
    }

    /// The settings every work env reads (and the line's chest slots), from the service's settings.
    fn sync_work(&self, s: &Json) {
        lock(&self.work).settings = work_settings(s);
        let n = s.get("chestSlots").int().unwrap_or(3).clamp(1, 6) as usize;
        self.chest_slots.store(n, Ordering::SeqCst);
    }

    /// library.js `_blockName`: the block at a cell from any online bot's world (null when nobody has the chunk).
    fn block_name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.block_name_in(x, y, z, &proto::Scope::default())
    }

    /// The worlds of the online bots (each once), only those of the bot / the bots in the dimension the scope names.
    fn worlds_in(&self, sc: &proto::Scope) -> Vec<Arc<crate::world::World>> {
        let dim = sc.dim.as_deref();
        let mut out: Vec<Arc<crate::world::World>> = Vec::new();
        for c in lock(&self.roster)
            .iter()
            .filter(|c| !c.gone.load(Ordering::SeqCst))
        {
            if sc.bot.as_deref().is_some_and(|b| b != c.name) {
                continue;
            }
            if let Some(d) = dim {
                if crate::skills::options::dim_of(c.snap().dim.as_deref()) != d {
                    continue;
                }
            }
            if let Some(w) = c.world() {
                if !out.iter().any(|o| Arc::ptr_eq(o, &w)) {
                    out.push(w);
                }
            }
        }
        out
    }

    /// `block_name` for the bots of one dimension (a test that builds in the Nether must not read the Overworld's cell at the same coordinates).
    fn block_name_in(&self, x: i32, y: i32, z: i32, sc: &proto::Scope) -> Option<String> {
        for w in self.worlds_in(sc) {
            if let Some(s) = w.state(x, y, z) {
                return Some(self.kit.reg.state_name(s).to_string());
            }
        }
        None
    }

    /// `blocks {x0..z1, dim?}`: the box x outer, z middle, y inner (ascending) as runs `[palette index, length, ...]`; -1 = no bot has the chunk.
    /// The palette holds the block names; a waterlogged state is its own entry, `name[waterlogged=true]` (the one property tests read).
    /// Each cell comes from the first world that holds it, as `block_name` does.
    fn blocks(&self, a: proto::Area, sc: &proto::Scope) -> Json {
        let worlds = self.worlds_in(sc);
        let mut snaps: Vec<_> = worlds.iter().map(|w| w.snapshot()).collect();
        let reg = &self.kit.reg;
        proto::encode_blocks(
            &a,
            |x, y, z| snaps.iter_mut().find_map(|s| s.state(x, y, z)),
            |st| {
                let mut name = reg.state_name(st).to_string();
                if matches!(
                    reg.state_property(st, "waterlogged"),
                    Some(crate::data::PropValue::Bool(true))
                ) {
                    name.push_str("[waterlogged=true]");
                }
                name
            },
        )
    }

    fn list_sites(&self) -> Json {
        let sites = read(&self.ws.sites);
        let list: Vec<Json> = sites
            .list()
            .into_iter()
            .map(|s| {
                let block = self.block_name(s.x, s.y, s.z);
                let missing = block.as_deref().is_some_and(is_air) && s.purpose != "other";
                let mut o = state::site_json(s);
                o = j::merge(
                    o,
                    j::o(vec![
                        ("block", block.as_deref().map_or(Json::Null, j::s)),
                        ("missing", j::b(missing)),
                    ]),
                );
                if s.via.is_some() {
                    match sites.through(s.x, s.y, s.z) {
                        Ok(Some((x, y, z, via))) => {
                            o = j::merge(
                                o,
                                j::o(vec![(
                                    "end",
                                    j::o(vec![
                                        ("x", j::i(x.into())),
                                        ("y", j::i(y.into())),
                                        ("z", j::i(z.into())),
                                        ("path", j::a(via.iter().map(|v| j::s(v)).collect())),
                                    ]),
                                )]),
                            )
                        }
                        Ok(None) => {}
                        Err(e) => o = j::merge(o, j::o(vec![("broken", j::s(&e))])),
                    }
                }
                o
            })
            .collect();
        let purposes = Json::Obj(
            crate::work::sites::PURPOSES
                .iter()
                .map(|(k, v)| (k.to_string(), j::s(v)))
                .collect(),
        );
        j::o(vec![
            ("tags", purposes.clone()),
            ("purposes", purposes),
            ("sites", j::a(list)),
            (
                "migrated",
                j::a(
                    sites
                        .migrated
                        .iter()
                        .map(|(n, t, p)| {
                            j::o(vec![
                                ("name", j::s(n)),
                                ("was", j::a(t.iter().map(|x| j::s(x)).collect())),
                                ("now", j::s(p)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "colours",
                j::a(
                    crate::work::world::enderstorage::COLOURS
                        .iter()
                        .map(|c| j::s(c))
                        .collect(),
                ),
            ),
        ])
    }

    fn add_site(&self, site: &Json) -> Result<Json, Error> {
        let spec = state::site_spec(site);
        if let (Some(x), Some(y), Some(z)) = (spec.x, spec.y, spec.z) {
            let whole = |v: f64| v.fract() == 0.0;
            let p = spec.purpose.as_deref();
            if whole(x) && whole(y) && whole(z) && p != Some("other") && p != Some("portal") {
                if let Some(b) = self.block_name(x as i32, y as i32, z as i32) {
                    if is_air(&b) {
                        return Err(Error::invalid(format!(
                            "there is nothing at {x} {y} {z} (air): check the coordinates"
                        )));
                    }
                }
            }
        }
        let s = write(&self.ws.sites)
            .add(&spec, false)
            .map_err(Error::invalid)?;
        Self::dirty(&mut lock(&self.inner));
        self.broadcast(&proto::event("sites", self.sites_raw()));
        Ok(state::site_json(&s))
    }

    fn remove_site(&self, name: &str) -> Result<Json, Error> {
        let gone = write(&self.ws.sites)
            .remove(name)
            .map_err(|e| Error::new("conflict", e))?;
        if !gone {
            return Err(Error::new(
                "not_found",
                format!("no site {}", cut(name, 24)),
            ));
        }
        Self::dirty(&mut lock(&self.inner));
        self.broadcast(&proto::event("sites", self.sites_raw()));
        Ok(j::o(vec![("ok", j::b(true))]))
    }

    fn sites_raw(&self) -> Json {
        j::a(
            read(&self.ws.sites)
                .list()
                .into_iter()
                .map(state::site_json)
                .collect(),
        )
    }

    fn temps(&self, by: Option<&str>, area: Option<proto::Area>) -> Json {
        let t = read(&self.ws.temps);
        let rows: Vec<Json> = t
            .list(|r| {
                by.is_none_or(|b| r.by.as_deref() == Some(b))
                    && area.is_none_or(|a| {
                        (a.x0..=a.x1).contains(&r.x)
                            && (a.y0..=a.y1).contains(&r.y)
                            && (a.z0..=a.z1).contains(&r.z)
                    })
            })
            .into_iter()
            .take(20000)
            .map(state::rec_json)
            .collect();
        j::o(vec![
            ("size", j::i(t.size() as i64)),
            ("converted", j::n(t.converted)),
            ("list", j::a(rows)),
        ])
    }

    fn temps_sample(&self, dt: f64) -> Json {
        let mut t = write(&self.ws.temps);
        let o = t.sample(dt).clone();
        let counts = |c: &crate::work::ordmap::Counts| {
            Json::Obj(
                crate::work::nbtfile::js_entries(c)
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), j::n(*v)))
                    .collect(),
            )
        };
        j::o(vec![
            ("seconds", j::n(o.seconds)),
            ("samples", j::n(o.samples)),
            ("by", counts(&o.by)),
            ("how", counts(&o.how)),
            ("cellBound", j::n(o.cell_bound)),
        ])
    }

    fn metrics(&self) -> Json {
        let (rss, cpu) = crate::host::live::usage();
        let h = lock(&self.host);
        let m = h.as_ref().map(|h| h.metrics.clone());
        let ld = |a: &std::sync::atomic::AtomicU64| j::n(a.load(Ordering::Relaxed) as f64);
        let mut o = vec![
            ("rssKb", j::n(rss as f64)),
            ("cpuS", j::n(cpu)),
            ("clients", j::i(self.clients() as i64)),
        ];
        if let Some(m) = m {
            o.push(("bots", ld(&m.bots)));
            o.push(("ticks", ld(&m.ticks)));
            o.push(("passes", ld(&m.passes)));
            o.push(("late", ld(&m.late)));
        }
        j::o(o)
    }

    // ---- state.json ------------------------------------------------------------------------------------------------------------------

    pub fn save(&self) -> Result<(), Error> {
        let mut cj: Vec<Json> = self.construct_saved();
        cj.extend(self.pit_saved());
        cj.extend(self.builds_saved());
        let v = {
            let mut g = lock(&self.inner);
            g.dirty = None;
            let bots: Vec<(String, Json)> = g
                .bots
                .values()
                .map(|r| (r.name.clone(), r.job.clone()))
                .collect();
            let mut placed: Vec<[i32; 3]> = lock(&self.placed).iter().copied().collect();
            placed.sort();
            state::to_json(
                &g.settings,
                g.seq,
                &read(&self.ws.sites),
                &placed,
                &read(&self.ws.temps),
                &bots,
                &cj.iter()
                    .chain(g.jobs.iter())
                    .cloned()
                    .collect::<Vec<Json>>(),
            )
        };
        state::save(&self.cfg.data, &v).map_err(|e| Error::new("internal", format!("save: {e}")))
    }

    /// index.js `restore()`: settings, registries and jobs from state.json (construct, build and pit jobs rebuilt: construct.rs, resume.rs),
    /// then the bots, who go back to their jobs when they come online.
    pub fn restore(self: &Arc<Self>) -> Result<Json, Error> {
        let st = state::load(&self.cfg.data);
        {
            let mut g = lock(&self.inner);
            if g.restored || !g.bots.is_empty() {
                return Err(Error::new(
                    "conflict",
                    "restore runs once, before any bot is added",
                ));
            }
            g.restored = true;
            g.settings = st.settings.clone();
            g.seq = st.seq;
        }
        // construct jobs are rebuilt from their .litematic and placement (construct.rs), build and pit jobs with their progress (resume.rs);
        // other kinds are kept as they were
        let resume = st.settings.get("resumeJobs").bool() != Some(false);
        let kept = self.construct_restore(&st.jobs, resume);
        let kept = self.jobs_restore(kept, resume);
        lock(&self.inner).jobs = kept;
        self.sync_work(&st.settings);
        {
            let tb = st.settings.get("tempBlock").str().unwrap_or("").to_string();
            if !tb.is_empty() && write(&self.ws.temp_blocks).set_extra_str(&tb).is_err() {
                self.note("warn", "tempBlock of state.json refused: the defaults stay");
            }
            let mut t = write(&self.ws.temps);
            let mut sites = state::registries(&st, &mut t);
            let reach = st.settings.get("reachChunks").num().unwrap_or(50.0);
            let _ = sites.set_reach(reach);
            *write(&self.ws.sites) = sites;
            lock(&self.placed).extend(st.placed.iter().copied());
        }
        // (a job that could not be rebuilt is gone: its bots come back without a job, as JS `this.jobs.has(b.job)`)
        let job_ids: Vec<String> = st
            .jobs
            .iter()
            .filter_map(|j| j.get("id").str().map(str::to_string))
            .filter(|id| self.job_known(id))
            .collect();
        let mut n = 0;
        for (name, job) in &st.bots {
            let job = match job.str() {
                Some(id) if job_ids.iter().any(|x| x == id) => job.clone(),
                _ => Json::Null,
            };
            if self.add_bot(name, job).is_ok() {
                n += 1;
            }
        }
        self.note(
            "info",
            &format!(
                "restored {n} bots, {} jobs (bots work as soon as they are online)",
                st.jobs.len()
            ),
        );
        Ok(j::o(vec![
            ("bots", j::i(n)),
            ("jobs", j::i(st.jobs.len() as i64)),
        ]))
    }

    // ---- the protocol ----------------------------------------------------------------------------------------------------------------

    pub fn hello(&self) -> Json {
        let (host, port) = self
            .cfg
            .server
            .rsplit_once(':')
            .unwrap_or((&self.cfg.server, "25565"));
        j::o(vec![
            ("v", j::i(proto::VERSION)),
            ("runtime", j::s("rust")),
            ("version", j::s(env!("CARGO_PKG_VERSION"))),
            ("pid", j::i(std::process::id().into())),
            (
                "server",
                j::o(vec![
                    ("host", j::s(host)),
                    ("port", j::n(port.parse::<f64>().unwrap_or(25565.0))),
                ]),
            ),
            ("maxBots", j::i(self.cfg.max_bots as i64)),
            ("viewMs", j::i(self.cfg.view_ms as i64)),
            ("snapMs", j::n(brain::SNAP_MS)),
            ("settings", lock(&self.inner).settings.clone()),
            ("sites", self.sites_raw()),
            (
                "notPorted",
                j::a(proto::NOT_PORTED.iter().map(|(m, _)| j::s(m)).collect()),
            ),
            // where the host reads job files (`jobs/<file>`: a construct's .litematic, a build's .nbt): the proxy on the same machine writes them there
            ("dataDir", j::s(&self.cfg.data.display().to_string())),
        ])
    }

    /// One request; the answer line.
    pub fn handle(self: &Arc<Self>, m: Method) -> Result<Json, Error> {
        if self.stopping.load(Ordering::SeqCst) && m != Method::Stop {
            return Err(Error::new("unavailable", "the host is stopping"));
        }
        // any request but `clock` is the harness acting: the simulated game goes back to its pace (clock.rs)
        if !matches!(m, Method::Clock { .. }) {
            if self.gate.until().is_some_and(|u| u > self.clocks.real()) {
                // a request while the game runs on a grant takes effect at a tick that depends on wall time (unit SIMDET)
                self.gate.late(&format!("{m:?}"), self.clocks.real());
            }
            self.gate.withdraw();
        }
        match m {
            Method::Clock { until } => Ok(self.gate.grant(until, self.clocks.real())),
            Method::Hello => Ok(self.hello()),
            Method::Status => Ok(self.status()),
            Method::AddBot { name, job } => {
                self.add_bot(&name, job.map_or(Json::Null, |s| j::s(&s)))
            }
            Method::RemoveBot { name } => self.remove_bot(&name),
            Method::BotDetail { name } => {
                let g = lock(&self.inner);
                let Some(r) = g.bots.get(&name) else {
                    return Err(Error::new("not_found", format!("no bot {name}")));
                };
                let on = r.state == "online";
                let held = r
                    .snap
                    .items
                    .iter()
                    .find(|i| on && i.0 == 36 + i64::from(r.snap.quick_bar.unwrap_or(0)))
                    .map_or(Json::Null, |i| {
                        j::o(vec![("id", j::s(&i.1)), ("count", j::i(i.2))])
                    });
                Ok(j::merge(
                    self.view(&g, r),
                    j::o(vec![
                        ("held", held),
                        ("history", j::a(r.history.iter().cloned().collect())),
                        (
                            "cmdArgs",
                            r.cmd.as_ref().map_or(Json::Null, |c| c.args.clone()),
                        ),
                        (
                            "via",
                            r.cmd.as_ref().map_or(Json::Null, |c| {
                                j::a(c.via.iter().map(|v| j::s(v)).collect())
                            }),
                        ),
                        (
                            "game",
                            if on {
                                j::o(vec![
                                    ("mode", r.snap.game_mode.as_deref().map_or(Json::Null, j::s)),
                                    ("dimension", r.snap.dim.as_deref().map_or(Json::Null, j::s)),
                                ])
                            } else {
                                Json::Null
                            },
                        ),
                        ("since", j::n(r.since)),
                        ("attempts", j::i(r.attempts.into())),
                    ]),
                ))
            }
            Method::RunCommand {
                bots,
                command,
                args,
            } => self.run_command(bots, &command, args),
            Method::Cancel { name, id } => self.cancel(&name, id),
            Method::SetSettings { patch } => self.set_settings(&patch),
            Method::ListSites => Ok(self.list_sites()),
            Method::AddSite { site } => self.add_site(&site),
            Method::RemoveSite { name } => self.remove_site(&name),
            Method::RunScript {
                name,
                script,
                policy,
                sites,
            } => self.run_script(&name, script, policy, sites),
            Method::Temps { by, area } => Ok(self.temps(by.as_deref(), area)),
            Method::TempsSample { dt } => Ok(self.temps_sample(dt)),
            Method::Notes { n } => {
                let g = lock(&self.inner);
                let k = g.log.len().saturating_sub(n);
                Ok(j::a(g.log.iter().skip(k).cloned().collect()))
            }
            Method::Problems => Ok(j::o(vec![("list", j::a(vec![]))])),
            Method::BlockAt { x, y, z, scope } => Ok(self
                .block_name_in(x, y, z, &scope)
                .map_or(Json::Null, |b| j::s(&b))),
            Method::Blocks { area, scope } => Ok(self.blocks(area, &scope)),
            Method::Metrics => Ok(self.metrics()),
            Method::Save => self.save().map(|_| j::o(vec![("ok", j::b(true))])),
            Method::Restore => self.restore(),
            Method::Stop => {
                // every bot told to quit BEFORE `stopping` is set: the simulated host runs its last ticks as soon as it sees `stopping`, and
                // with the flag first the quits fell into one of them at a wall-time tick (unit SIMDET2: container_b's fingerprint
                // differed run to run in those ticks)
                let r = self.save();
                let g = lock(&self.inner);
                for r in g.bots.values() {
                    if let Some(c) = &r.cmd {
                        c.cancel.cancel();
                    }
                    if let Some((_, c)) = &r.script {
                        c.cancel();
                    }
                    r.ctl.quit.store(true, Ordering::SeqCst);
                }
                drop(g);
                self.stopping.store(true, Ordering::SeqCst);
                r.map(|_| j::o(vec![("ok", j::b(true))]))
            }
            Method::CreateConstruct(spec) => self.create_construct(&spec),
            Method::Litematica(r) => self.litematica(r),
            Method::BuildFrom(spec) => self.build_from(&spec),
            Method::JobDetail { id, .. } if self.is_build(&id) => self.build_detail(&id),
            Method::JobDetail { id, build } => match self.pit_detail(&id) {
                Some(v) => Ok(v),
                None => self.job_detail(&id, build.as_ref()),
            },
            Method::CancelJob { id } if self.is_build(&id) => self.build_cancel(&id),
            Method::CancelJob { id } => match self.pit_cancel(&id) {
                Some(v) => v,
                None => self.cancel_job(&id),
            },
            // jobs.js wrapJob: a build job has no wrap-up (false)
            Method::WrapJob { id } if self.is_build(&id) => Ok(j::b(false)),
            Method::WrapJob { id } => match self.pit_wrap(&id) {
                Some(v) => v,
                None => self.wrap_job(&id),
            },
            Method::PauseJob { id } if self.is_build(&id) => self.build_pause(&id),
            Method::PauseJob { id } => match self.pit_pause(&id) {
                Some(v) => v,
                None => self.pause_job(&id),
            },
            Method::CreatePit(spec) => self.create_pit(&spec),
            Method::Scripts(r) => self.scripts_call(r),
            Method::StartJob { id } if self.is_build(&id) => self.build_start(&id),
            Method::StartJob { id } if lock(&self.constructs).get(&id).is_some() => {
                self.construct_start(&id)
            }
            Method::StartJob { id } => self.start_job(&id),
            Method::DeleteJob { id } if self.is_build(&id) => self.build_delete(&id),
            Method::RepairJob { id } if self.is_build(&id) => self.build_repair(&id),
            Method::DeleteJob { .. } | Method::RepairJob { .. } => Err(Error::new(
                "not_ported",
                "delete_job / repair_job: only build jobs are ported (docs/proposed/bot-rust/unit-a3b.md)",
            )),
            Method::Assign { id, bots } => self.assign(&id, &bots),
            Method::Unassign { id, bots } => self.unassign(&id, &bots),
            Method::ResumeBot { name } => self.resume_bot(&name),
            Method::NotPorted { method, port } => Err(Error::new(
                "not_ported",
                format!("{method} is not ported to BOT_RUNTIME=rust yet ({port})"),
            )),
        }
    }

    // ---- the pass over the roster (the pusher thread) --------------------------------------------------------------------------------

    /// States, reconnects, finished commands, view events, the delayed save. Called every `view_ms`.
    pub fn pass(self: &Arc<Self>) {
        self.construct_notes();
        self.builds_pass();
        let now = self.clocks.real();
        let mut reconnect = Vec::new();
        let mut notes: Vec<(&str, String)> = Vec::new();
        let mut events = Vec::new();
        let mut changed = Vec::new();
        let mut pit_ended = Vec::new();
        let jobs_view;
        let mut onlined = Vec::new();
        {
            let mut g = lock(&self.inner);
            let names: Vec<String> = g.bots.keys().cloned().collect();
            for n in &names {
                if let Some(r) = g.bots.get(n) {
                    notes.extend(r.ctl.take_notes());
                    for m in r.ctl.take_moves() {
                        events.push(proto::event(
                            "moved",
                            j::o(vec![("name", j::s(n)), ("m", m)]),
                        ));
                    }
                }
                let done = g.bots.get(n).map(|r| r.ctl.take_done()).unwrap_or_default();
                for (id, o) in done {
                    // a pit job's worker, end-of-job dump or replace script ended (pit.rs)
                    if lock(&self.pits).owns(n, id) {
                        pit_ended.push((n.clone(), id, o));
                        continue;
                    }
                    // a construct job's bot ended its drive (construct.rs)
                    if let Some(line) = self.build_ended(&mut g, n, id, &o) {
                        notes.push(("info", line));
                        continue;
                    }
                    if let Some(line) = lock(&self.constructs).ended(n, id, &o) {
                        notes.push(("info", line));
                        continue;
                    }
                    let script = g
                        .bots
                        .get_mut(n)
                        .filter(|r| r.script.as_ref().is_some_and(|s| s.0 == id))
                        .map(|r| r.script.take());
                    if script.is_some() {
                        // the outcome of a script ({ok, ended, steps, log, reason?, detail?}); a disconnect before it ended: cancelled
                        let result = if o.detail.has("ended") {
                            o.detail.clone()
                        } else {
                            j::o(vec![
                                ("ok", j::b(false)),
                                ("ended", j::s("cancelled")),
                                ("steps", j::i(0)),
                                ("log", j::a(vec![])),
                                ("reason", o.reason.map_or(Json::Null, |r| j::s(r.as_str()))),
                            ])
                        };
                        events.push(proto::event(
                            "script",
                            j::o(vec![
                                ("name", j::s(n)),
                                ("id", j::i(id as i64)),
                                ("result", result),
                            ]),
                        ));
                        continue;
                    }
                    if let Some(v) = self.finished(&mut g, n, id, &o) {
                        notes.push((
                            "debug",
                            format!(
                                "{n} {} {}",
                                v.get("name").str().unwrap_or(""),
                                v.get("status").str().unwrap_or("")
                            ),
                        ));
                        events.push(proto::event(
                            "cmd",
                            j::o(vec![
                                ("name", j::s(n)),
                                ("cmd", v),
                                ("ticks", j::i(o.ticks as i64)),
                            ]),
                        ));
                    }
                }
                let reconnect_ms = self.cfg.reconnect_ms;
                let Some(r) = g.bots.get_mut(n) else { continue };
                r.snap = r.ctl.snap();
                let gone = r.ctl.gone.load(Ordering::SeqCst);
                let was = r.state;
                if gone {
                    if r.state != "offline" {
                        r.state = "offline";
                        r.retry_at = Some(backoff_due(now, reconnect_ms, r.attempts));
                        r.attempts += 1;
                        if let Some(c) = &r.cmd {
                            c.cancel.cancel();
                        }
                        if let Some((_, c)) = &r.script {
                            c.cancel();
                        }
                        notes.push((
                            "warn",
                            format!(
                                "bot {n} disconnected{}",
                                r.error.as_ref().map_or(String::new(), |e| format!(": {e}"))
                            ),
                        ));
                    } else if r.retry_at.is_some_and(|t| now >= t)
                        && !self.stopping.load(Ordering::SeqCst)
                    {
                        r.retry_at = None;
                        reconnect.push(n.clone());
                    }
                } else if r.snap.online && r.state != "online" {
                    r.state = "online";
                    r.attempts = 0;
                    r.since = wall();
                    notes.push(("info", format!("bot {n} online")));
                    onlined.push(n.clone());
                }
                if was != r.state {
                    Self::dirty(&mut g);
                }
            }
            for n in &names {
                let Some(r) = g.bots.get(n) else { continue };
                let v = self.view(&g, r);
                let raw = brain::snap_json(n, r.state, &r.snap);
                let key = format!("{v}{raw}");
                if g.pushed.get(n) != Some(&key) {
                    changed.push(j::o(vec![("view", v), ("raw", raw)]));
                    g.pushed.insert(n.clone(), key);
                }
            }
            // the pit jobs' views (remote.js mirrors them in `svc.jobs`), pushed when they changed
            let pj = j::a(self.pit_views(&g));
            let key = pj.to_string();
            jobs_view = if g.pushed.get("@jobs") != Some(&key) {
                g.pushed.insert("@jobs".into(), key);
                Some(pj)
            } else {
                None
            };
        }
        self.pit_pass(pit_ended);
        for e in events {
            self.broadcast(&e);
        }
        if !changed.is_empty() || jobs_view.is_some() {
            let mut d = vec![("t", j::n(wall().floor())), ("bots", j::a(changed))];
            if let Some(v) = jobs_view {
                d.push(("jobs", v));
            }
            self.broadcast(&proto::event("views", j::o(d)));
        }
        for (l, m) in notes {
            self.note(l, &m);
        }
        for n in reconnect {
            self.connect(&n);
        }
        // bots.js: a bot that comes online goes back to its job (workers.js `_resume`; construct jobs: construct.rs)
        self.construct_resume(&onlined);
        self.jobs_resume(&onlined);
        let due = save_due(lock(&self.inner).dirty, crate::host::sched::now_real());
        if due {
            if let Err(e) = self.save() {
                self.note("warn", &e.msg);
            }
        }
    }

    /// Stops the scheduler (the bots close).
    pub fn shutdown(&self) {
        if let Some(h) = lock(&self.host).take() {
            for mut b in h.stop() {
                b.close();
            }
        }
    }
}

/// index.js `_slotsFor(key)`: a tools or free chest serves two at a time, other containers `chestSlots` (default 3), the rest one.
fn slots_for(ws: &WorkShared, chest_slots: &AtomicUsize, key: &str) -> usize {
    let Some(rest) = key.strip_prefix("box:") else {
        return 1;
    };
    let c: Vec<i32> = rest.split(',').filter_map(|v| v.parse().ok()).collect();
    if c.len() != 3 {
        return 1;
    }
    let purpose = read(&ws.sites)
        .at(c[0], c[1], c[2])
        .map(|s| s.purpose.clone());
    if matches!(purpose.as_deref(), Some("tools" | "free")) {
        return 2;
    }
    chest_slots.load(Ordering::SeqCst).clamp(1, 6)
}

/// The settings a work env reads (index.js envFactory: experts, navigator, stackJobs, teleport).
fn work_settings(s: &Json) -> WorkSettings {
    WorkSettings {
        experts: s.get("experts").bool() != Some(false),
        nav: s.get("navigator").str() != Some("legacy"),
        stack_jobs: s.get("stackJobs").bool() == Some(true),
        teleport: s.get("teleport").str().unwrap_or("off").to_string(),
        reflex: s.get("reflex").bool() != Some(false),
    }
}

fn is_air(b: &str) -> bool {
    matches!(
        b.strip_prefix("minecraft:").unwrap_or(b),
        "air" | "cave_air" | "void_air"
    )
}

/// A job kept from state.json as the page lists it (not ported: shown, never run).
fn kept_job_view(jb: &Json) -> Json {
    j::o(vec![
        ("id", jb.get("id").clone()),
        ("kind", jb.get("kind").clone()),
        ("name", jb.get("name").clone()),
        ("state", jb.get("state").clone()),
        ("spec", jb.get("spec").clone()),
        ("bots", jb.get("bots").clone()),
        ("created", jb.get("created").clone()),
        ("notPorted", j::b(true)),
    ])
}

/// The opt-in worker count of a real-server host: AIPBOT_WORKERS (1..=16), used only when `--workers` is not on the command line. Only `serve`
/// reads it: the simulated host (`aipbot sim serve`) stays one thread in lockstep, so its runs repeat.
fn workers_env(a: &[String]) -> Option<usize> {
    if a.iter().any(|x| x == "--workers") {
        return None;
    }
    parse_workers(std::env::var("AIPBOT_WORKERS").ok().as_deref())
}

fn parse_workers(v: Option<&str>) -> Option<usize> {
    v?.trim().parse::<usize>().ok().filter(|n| (1..=16).contains(n))
}

/// `aipbot serve ...`: runs until a `stop` request (or the socket cannot be bound). Exit code 0 after a clean stop.
pub fn serve(a: &[String]) -> i32 {
    let cfg = match Config::from_args(a) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("aipbot serve: {e}\nusage: aipbot serve --socket PATH --data DIR --server host:port [--max-bots N] [--reconnect-ms N] [--workers N] [--view-ms N] [--rcon host:port (password: AIPBOT_RCON_PASSWORD)]");
            return 2;
        }
    };
    let mut cfg = cfg;
    if let Some(n) = workers_env(a) {
        cfg.workers = n;
    }
    let svc = match Service::new(cfg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("aipbot serve: {e}");
            return 1;
        }
    };
    let listener = match socket::bind(&svc.cfg.socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("aipbot serve: socket {}: {e}", svc.cfg.socket.display());
            return 1;
        }
    };
    println!(
        "[host] serving {} for {} (protocol {}, pid {})",
        svc.cfg.socket.display(),
        svc.cfg.server,
        proto::VERSION,
        std::process::id()
    );
    let acc = {
        let svc = svc.clone();
        std::thread::Builder::new()
            .name("accept".into())
            .spawn(move || socket::accept(listener, svc))
    };
    if acc.is_err() {
        return 1;
    }
    let period = Duration::from_millis(svc.cfg.view_ms);
    while !svc.stopping.load(Ordering::SeqCst) {
        svc.pass();
        // wall: the live host's pass cadence (`aipbot serve` against a real server; the simulated host calls pass on game time)
        std::thread::sleep(period);
    }
    // the bots leave (their brains see `quit`), the last views and notes go out, then the scheduler stops
    for _ in 0..10 {
        svc.pass();
        // wall: the live host's last passes before it stops
        std::thread::sleep(Duration::from_millis(50));
    }
    svc.shutdown();
    let _ = svc.save();
    let _ = std::fs::remove_file(&svc.cfg.socket);
    println!("[host] stopped");
    0
}

#[cfg(test)]
mod workers_env_tests {
    use super::*;

    #[test]
    fn workers_are_opt_in_and_bounded() {
        assert_eq!(parse_workers(None), None);
        assert_eq!(parse_workers(Some("")), None);
        assert_eq!(parse_workers(Some("0")), None);
        assert_eq!(parse_workers(Some("17")), None);
        assert_eq!(parse_workers(Some("x")), None);
        assert_eq!(parse_workers(Some(" 8 ")), Some(8));
        // the command line wins over the environment
        assert_eq!(workers_env(&["--workers".into(), "2".into()]), None);
    }
}
