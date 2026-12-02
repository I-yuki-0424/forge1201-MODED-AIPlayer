//! Streaming reader of the parity corpus (docs/proposed/bot-rust/corpus.md; written by scripts/bot/corpus/record.js).
//!
//! A file is a chain of gzip members, each carrying its total size in the FEXTRA subfield "AB" (u32 LE), so the reader inflates one
//! member (~256 KB of JSON lines) at a time with `crate::zlib::gunzip`; a plain one-member gzip file (no "AB") is read whole. Each line is
//! one event; `Reader` yields them in file order as typed [`Event`]s.
use crate::proto::json::{b64_decode, Json};
use crate::zlib::gunzip;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

/// The format version the recorder writes now (`hello.format`); this reader reads [`FORMATS`].
pub const FORMAT: i64 = 8;
/// The formats this reader reads: 1 (negative zero written as 0), 2 (as `{"$f":"-0"}`, decoded by `Json::float`), 3 (2 plus the body's input events
/// `ctl`, `look`, `call`, `frame`, `timer`, read as [`Event::Other`], and the tick's `now` and `g`) and 4 (3 plus the read boundaries of every `in`,
/// [`Packet::read`] and [`Packet::batch`], and the command an `out` or an input event belongs to, [`Packet::cmd`] / the events' `c`) and 5 (4 plus
/// the walkers and the experts as commands of layers `nav` and `expert`, and the events `temps`, `bot`, `fact` and `timer` kind `sleep`, read as
/// [`Event::Other`]: docs/proposed/bot-rust/corpus.md section 2.3) and 6 (5 plus the work layer's scripts and upkeep as commands of layer `work`
/// and the `bot` rule `__reserve`: section 2.4) and 7 (6 plus the reflexes: `timer` kind `sleep` with `rx`, `fact` `reflex`, the `bot` rules
/// `__builderOwns` and `__noReflexUntil`: section 2.5) and 8 (7 plus the station builder's units as `work` commands `builder_unit` and the
/// `builder_others` facts: section 2.7; the pit's `pit_plan` and each unit as a `work` command `pit_unit`: section 2.8; the build crews' claims,
/// `crew_job` and `crew_claim`, read as [`Event::Other`]: section 2.9).
pub const FORMATS: [i64; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// One packet: `in` (decoded by minecraft-protocol), `out` (serialized by it) or `bad` (inbound, the parser failed).
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    /// ms since the connection's `t0`
    pub t: f64,
    /// handshaking | status | login | configuration | play
    pub state: String,
    /// packet id (-1 for a raw write)
    pub id: i32,
    /// minecraft-protocol's packet name ("" for `bad` and raw writes)
    pub name: String,
    /// the decompressed bytes after the id
    pub body: Vec<u8>,
    /// minecraft-protocol's object (Null for `bad` and raw writes)
    pub obj: Json,
    /// bytes after what the parser read (an `in` the parser under-read), else empty
    pub rest: Vec<u8>,
    /// `bad`: the parser's message
    pub msg: String,
    /// FORMAT 4, `in`: the connection's socket reads ('data' events) so far when the packet was emitted
    pub read: Option<u64>,
    /// FORMAT 4, `in`: the synchronous run that emitted it (per connection, from 1): packets of one run are handled with no microtask checkpoint
    /// between them, so a command awaiting one of them resumes after the run's last packet (docs/proposed/bot-rust/inv.md section 2)
    pub batch: Option<u64>,
    /// FORMAT 4, `out`: the recorded command (`cmd` id) of this connection in whose async context the packet was written
    pub cmd: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
}

/// The bot's state right after one physics tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickState {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub on_ground: bool,
    pub in_water: bool,
    pub in_lava: bool,
    pub collided_h: bool,
    pub collided_v: bool,
    pub health: Option<f64>,
    pub food: Option<f64>,
    pub saturation: Option<f64>,
    pub quick_bar_slot: Option<i64>,
    /// (item name, count) in the selected hotbar slot
    pub held: Option<(String, i64)>,
    /// FNV-1a 32 of the inventory rows' JSON, 8 hex digits
    pub inv: String,
    /// the open window: (id, type) as mineflayer holds them
    pub win: Option<(Json, Json)>,
    /// (effect id, amplifier, duration)
    pub effects: Vec<(i64, i64, i64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub t: f64,
    /// the connection's physics tick number, from 1
    pub k: u64,
    pub controls: Controls,
    pub yaw: f64,
    pub pitch: f64,
    pub st: TickState,
    /// the inventory rows (slot, name, count), present whenever `st.inv` changed (and on the first tick)
    pub rows: Option<Vec<(i64, String, i64)>>,
    /// FORMAT 3: mineflayer's `now` of this tick (performance.now() as time_scale.js scales it)
    pub now: Option<f64>,
    /// FORMAT 3: the fall guard ({on, maxFall, allow: [["x,z", depth], ...]} or null = not installed), present when it changed (and on the first tick)
    pub guard: Option<Box<Json>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cmd {
    pub t: f64,
    /// per connection (layers execute/run) or per process (layer svc), from 1; `Res.id` pairs with it
    pub id: u64,
    /// execute (src/skills/index.js) | run (src/skills/runner.js) | svc (WorkService)
    pub layer: String,
    /// nesting depth within the same layer
    pub depth: u64,
    /// the connection's tick count when it started
    pub k: u64,
    pub name: String,
    pub args: Json,
    pub opts: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Res {
    pub t: f64,
    pub id: u64,
    pub k: u64,
    /// the result (absent when it threw); a too large one is {"$cut":true,"keys":[..],"kept":{ok,reason,ticks,ms,phases}}
    pub result: Option<Json>,
    pub throw: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    pub format: i64,
    pub version: Option<String>,
    pub username: String,
    pub run: Option<String>,
    pub sha: Option<String>,
    /// epoch ms of t = 0
    pub t0: f64,
    /// the whole line (conn, pid, script, world, profile, speed ...)
    pub raw: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Hello(Hello),
    In(Packet),
    Out(Packet),
    Bad(Packet),
    Tick(Tick),
    Cmd(Cmd),
    Res(Res),
    Rand {
        t: f64,
        v: Vec<f64>,
    },
    /// state, end, err, stats and any kind this reader does not know: the kind and the whole line
    Other {
        kind: String,
        obj: Json,
    },
}

impl Event {
    /// The `e` field: hello, in, out, bad, tick, cmd, res, rand, or the kind of `Other`.
    pub fn kind(&self) -> &str {
        match self {
            Event::Hello(_) => "hello",
            Event::In(_) => "in",
            Event::Out(_) => "out",
            Event::Bad(_) => "bad",
            Event::Tick(_) => "tick",
            Event::Cmd(_) => "cmd",
            Event::Res(_) => "res",
            Event::Rand { .. } => "rand",
            Event::Other { kind, .. } => kind,
        }
    }
}

fn f(j: &Json, k: &str) -> f64 {
    j.get(k).float().unwrap_or(0.0)
}
fn u(j: &Json, k: &str) -> u64 {
    j.get(k).int().unwrap_or(0).max(0) as u64
}
fn s(j: &Json, k: &str) -> String {
    j.get(k).str().unwrap_or("").to_string()
}
fn opt_s(j: &Json, k: &str) -> Option<String> {
    j.get(k).str().map(str::to_string)
}
fn b64(j: &Json, k: &str) -> Result<Vec<u8>, String> {
    match j.get(k) {
        Json::Null => Ok(Vec::new()),
        Json::Str(x) => b64_decode(x).map_err(|e| e.0),
        _ => Err(format!("field {k} is not base64")),
    }
}
fn vec3(j: &Json) -> [f64; 3] {
    [
        j.at(0).float().unwrap_or(f64::NAN),
        j.at(1).float().unwrap_or(f64::NAN),
        j.at(2).float().unwrap_or(f64::NAN),
    ]
}

fn packet(j: &Json) -> Result<Packet, String> {
    Ok(Packet {
        t: f(j, "t"),
        state: s(j, "s"),
        id: j.get("id").int().unwrap_or(-1) as i32,
        name: s(j, "n"),
        body: b64(j, "b")?,
        obj: j.get("o").clone(),
        rest: b64(j, "rest")?,
        msg: s(j, "msg"),
        read: j.get("r").int().and_then(|v| u64::try_from(v).ok()),
        batch: j.get("m").int().and_then(|v| u64::try_from(v).ok()),
        cmd: j.get("c").int().and_then(|v| u64::try_from(v).ok()),
    })
}

fn tick(j: &Json) -> Tick {
    let c = j.get("c");
    let cb = |k: &str| c.get(k).bool().unwrap_or(false);
    let st = j.get("st");
    let bb = |k: &str| st.get(k).bool().unwrap_or(false);
    let held = st.get("held");
    let win = st.get("win");
    Tick {
        t: f(j, "t"),
        k: u(j, "k"),
        controls: Controls {
            forward: cb("forward"),
            back: cb("back"),
            left: cb("left"),
            right: cb("right"),
            jump: cb("jump"),
            sprint: cb("sprint"),
            sneak: cb("sneak"),
        },
        yaw: j.get("yaw").float().unwrap_or(f64::NAN),
        pitch: j.get("pitch").float().unwrap_or(f64::NAN),
        st: TickState {
            pos: vec3(st.get("pos")),
            vel: vec3(st.get("vel")),
            on_ground: bb("onGround"),
            in_water: bb("isInWater"),
            in_lava: bb("isInLava"),
            collided_h: bb("isCollidedHorizontally"),
            collided_v: bb("isCollidedVertically"),
            health: st.get("health").float(),
            food: st.get("food").float(),
            saturation: st.get("saturation").float(),
            quick_bar_slot: st.get("quickBarSlot").int(),
            held: held
                .at(0)
                .str()
                .map(|n| (n.to_string(), held.at(1).int().unwrap_or(0))),
            inv: s(st, "inv"),
            win: if win.is_null() {
                None
            } else {
                Some((win.get("id").clone(), win.get("type").clone()))
            },
            effects: st
                .get("effects")
                .items()
                .iter()
                .map(|e| {
                    (
                        e.at(0).int().unwrap_or(0),
                        e.at(1).int().unwrap_or(0),
                        e.at(2).int().unwrap_or(0),
                    )
                })
                .collect(),
        },
        now: j.get("now").float(),
        guard: if j.has("g") {
            Some(Box::new(j.get("g").clone()))
        } else {
            None
        },
        rows: if j.has("rows") {
            Some(
                j.get("rows")
                    .items()
                    .iter()
                    .map(|r| {
                        (
                            r.at(0).int().unwrap_or(-1),
                            r.at(1).str().unwrap_or("").to_string(),
                            r.at(2).int().unwrap_or(0),
                        )
                    })
                    .collect(),
            )
        } else {
            None
        },
    }
}

/// One line of a corpus file as a typed event.
pub fn event(line: &str) -> Result<Event, String> {
    let j = Json::parse(line).map_err(|e| e.0)?;
    let kind = j.get("e").str().ok_or("event without \"e\"")?.to_string();
    Ok(match kind.as_str() {
        "hello" => Event::Hello(Hello {
            format: j.get("format").int().unwrap_or(0),
            version: opt_s(&j, "version"),
            username: s(&j, "username"),
            run: opt_s(&j, "run"),
            sha: opt_s(&j, "sha"),
            t0: f(&j, "t0"),
            raw: j,
        }),
        "in" => Event::In(packet(&j)?),
        "out" => Event::Out(packet(&j)?),
        "bad" => Event::Bad(packet(&j)?),
        "tick" => Event::Tick(tick(&j)),
        "cmd" => Event::Cmd(Cmd {
            t: f(&j, "t"),
            id: u(&j, "id"),
            layer: s(&j, "layer"),
            depth: u(&j, "d"),
            k: u(&j, "k"),
            name: s(&j, "name"),
            args: j.get("args").clone(),
            opts: j.get("opts").clone(),
        }),
        "res" => Event::Res(Res {
            t: f(&j, "t"),
            id: u(&j, "id"),
            k: u(&j, "k"),
            result: if j.has("r") {
                Some(j.get("r").clone())
            } else {
                None
            },
            throw: opt_s(&j, "throw"),
        }),
        "rand" => Event::Rand {
            t: f(&j, "t"),
            v: j.get("v").items().iter().filter_map(Json::num).collect(),
        },
        _ => Event::Other { kind, obj: j },
    })
}

/// The size a member header names (FEXTRA subfield "AB"), if any. `h` holds at least the 10 fixed bytes.
fn member_size(h: &[u8]) -> Result<Option<usize>, String> {
    if h.len() < 10 || h[0] != 0x1f || h[1] != 0x8b || h[2] != 8 {
        return Err("corpus: not a gzip member".into());
    }
    if h[3] & 4 == 0
        || h.len() < 20
        || h[12] != b'A'
        || h[13] != b'B'
        || u16::from_le_bytes([h[14], h[15]]) != 4
    {
        return Ok(None);
    }
    Ok(Some(
        u32::from_le_bytes([h[16], h[17], h[18], h[19]]) as usize
    ))
}

/// Events of one corpus file, in order, one member in memory at a time.
pub struct Reader<R: Read> {
    src: R,
    lines: VecDeque<String>,
    done: bool,
    /// members read so far
    pub members: usize,
    /// compressed bytes read so far
    pub bytes: u64,
    /// lines read so far
    pub line_no: u64,
}

impl Reader<BufReader<File>> {
    pub fn open(p: &Path) -> Result<Self, String> {
        let f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Reader::new(BufReader::with_capacity(1 << 16, f)))
    }
}

impl<R: Read> Reader<R> {
    pub fn new(src: R) -> Self {
        Reader {
            src,
            lines: VecDeque::new(),
            done: false,
            members: 0,
            bytes: 0,
            line_no: 0,
        }
    }

    /// Read up to n bytes (fewer only at the end of the stream).
    fn fill(&mut self, buf: &mut Vec<u8>, n: usize) -> Result<(), String> {
        let have = buf.len();
        buf.resize(have + n, 0);
        let mut got = 0;
        while got < n {
            match self.src.read(&mut buf[have + got..]) {
                Ok(0) => break,
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("corpus: read: {e}")),
            }
        }
        buf.truncate(have + got);
        self.bytes += got as u64;
        Ok(())
    }

    /// The next member's lines into `self.lines`; false at the end of the file.
    fn next_member(&mut self) -> Result<bool, String> {
        let mut m = Vec::with_capacity(1 << 16);
        self.fill(&mut m, 20)?;
        if m.is_empty() {
            return Ok(false);
        }
        match member_size(&m)? {
            Some(n) if n >= 28 => {
                self.fill(&mut m, n - 20)?;
                if m.len() != n {
                    return Err(format!(
                        "corpus: member {} cut short ({} of {n} bytes)",
                        self.members,
                        m.len()
                    ));
                }
            }
            Some(n) => {
                return Err(format!(
                    "corpus: member {} names a size of {n}",
                    self.members
                ))
            }
            None => loop {
                // a plain gzip file: the rest of the file is one member
                let before = m.len();
                self.fill(&mut m, 1 << 20)?;
                if m.len() == before {
                    break;
                }
            },
        }
        let raw = gunzip(&m).map_err(|e| format!("corpus: member {}: {e}", self.members))?;
        self.members += 1;
        let text =
            String::from_utf8(raw).map_err(|e| format!("corpus: member {}: {e}", self.members))?;
        self.lines
            .extend(text.lines().filter(|l| !l.is_empty()).map(str::to_string));
        Ok(true)
    }

    /// The next line, raw.
    pub fn next_line(&mut self) -> Option<Result<String, String>> {
        loop {
            if let Some(l) = self.lines.pop_front() {
                self.line_no += 1;
                return Some(Ok(l));
            }
            if self.done {
                return None;
            }
            match self.next_member() {
                Ok(true) => {}
                Ok(false) => self.done = true,
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            }
        }
    }
}

impl<R: Read> Iterator for Reader<R> {
    type Item = Result<Event, String>;
    fn next(&mut self) -> Option<Self::Item> {
        let l = self.next_line()?;
        let n = self.line_no;
        Some(l.and_then(|l| event(&l).map_err(|e| format!("line {n}: {e}"))))
    }
}

/// A run directory's files: the bot connections (sorted by name) and the process file (`@process.evl.gz`) if present.
pub fn run_files(dir: &Path) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
    let mut bots = Vec::new();
    let mut proc = None;
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !name.ends_with(".evl.gz") {
            continue;
        }
        if name == "@process.evl.gz" {
            proc = Some(p);
        } else {
            bots.push(p);
        }
    }
    bots.sort();
    Ok((bots, proc))
}

/// Events by kind of one file, and the counts its own closing `stats` event states (None when the file has none: the process died first).
#[derive(Debug, Default)]
pub struct Counts {
    pub by_kind: Vec<(String, u64)>,
    pub stated: Option<Vec<(String, u64)>>,
}

impl Counts {
    pub fn get(&self, kind: &str) -> u64 {
        self.by_kind
            .iter()
            .find(|(k, _)| k == kind)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    }
}

/// Read a whole file, counting events by kind; checks along the way that it starts with a `hello` of this format and that packet bodies decode.
pub fn count(p: &Path) -> Result<Counts, String> {
    let mut c = Counts::default();
    let mut first = true;
    for ev in Reader::open(p)? {
        let ev = ev.map_err(|e| format!("{}: {e}", p.display()))?;
        if first {
            match &ev {
                Event::Hello(h) if FORMATS.contains(&h.format) => {}
                Event::Hello(h) => {
                    return Err(format!(
                        "{}: format {} (this reader: {FORMATS:?})",
                        p.display(),
                        h.format
                    ))
                }
                _ => return Err(format!("{}: does not start with hello", p.display())),
            }
            first = false;
        }
        if let Event::Other { kind, obj } = &ev {
            if kind == "stats" {
                c.stated = Some(
                    obj.get("counts")
                        .obj()
                        .iter()
                        .map(|(k, v)| (k.clone(), v.int().unwrap_or(0).max(0) as u64))
                        .collect(),
                );
            }
        }
        let k = ev.kind();
        match c.by_kind.iter_mut().find(|(x, _)| x == k) {
            Some((_, n)) => *n += 1,
            None => c.by_kind.push((k.to_string(), 1)),
        }
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("fixture.evl.gz");

    fn events(d: &[u8]) -> Vec<Event> {
        Reader::new(d)
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn fixture_events_typed() {
        let ev = events(FIXTURE);
        assert_eq!(ev.len(), 2009);
        let Event::Hello(h) = &ev[0] else {
            panic!("hello first")
        };
        assert_eq!(
            (h.format, h.username.as_str(), h.version.as_deref(), h.t0),
            (FORMAT, "T", Some("1.21.1"), 1764580000000.0)
        );
        let Event::In(p) = &ev[1] else { panic!("in") };
        assert_eq!(
            (p.state.as_str(), p.id, p.name.as_str(), p.body.as_slice()),
            ("login", 2, "success", &[0u8, 1, 2][..])
        );
        assert_eq!(
            p.obj
                .obj()
                .iter()
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>(),
            ["uuid", "username", "properties", "strictErrorHandling"]
        );
        let Event::Out(o) = &ev[2] else { panic!("out") };
        assert_eq!(
            (o.state.as_str(), o.name.as_str(), o.body.len()),
            ("configuration", "finish_configuration", 0)
        );
        let Event::In(k) = &ev[3] else {
            panic!("keep_alive")
        };
        assert_eq!(k.obj.get("keepAliveId").bigint(), Some(42));
        assert_eq!(k.body, [0, 0, 0, 0, 0, 0, 0, 42]);
        let Event::Tick(t) = &ev[4] else {
            panic!("tick")
        };
        assert_eq!(
            (t.k, t.controls.forward, t.controls.jump, t.yaw, t.pitch),
            (1, true, false, 2.75, -0.5)
        );
        assert_eq!(t.st.pos, [0.5, 64.0, -1.5]);
        assert_eq!(t.st.vel[1], -0.0784000015258789);
        assert!(t.st.vel[2] == 0.0 && t.st.vel[2].is_sign_negative());
        assert_eq!(
            (
                t.st.on_ground,
                t.st.collided_v,
                t.st.health,
                t.st.quick_bar_slot
            ),
            (true, true, Some(20.0), Some(0))
        );
        assert_eq!(t.st.held, Some(("stone".to_string(), 64)));
        assert_eq!((t.st.inv.as_str(), t.st.win.is_none()), ("0badc0de", true));
        assert_eq!(t.rows, Some(vec![(36, "stone".to_string(), 64)]));
        let Event::Cmd(c) = &ev[5] else { panic!("cmd") };
        assert_eq!(
            (
                c.id,
                c.layer.as_str(),
                c.name.as_str(),
                c.args.get("z").int()
            ),
            (1, "execute", "walk", Some(2))
        );
        let Event::Res(r) = &ev[6] else { panic!("res") };
        assert_eq!(
            (
                r.id,
                r.k,
                r.result.as_ref().and_then(|j| j.get("ok").bool()),
                r.throw.is_none()
            ),
            (1, 3, Some(true), true)
        );
        assert_eq!(
            ev[7],
            Event::Rand {
                t: 71.0,
                v: vec![0.25, 0.5]
            }
        );
        let Event::In(q) = &ev[8] else {
            panic!("unicode")
        };
        assert_eq!(
            (q.name.as_str(), q.obj.get("text").str()),
            ("unicode \"q\" \u{e9}", Some("\u{3042}\u{1f600}"))
        );
        let ks: Vec<u64> = ev[9..]
            .iter()
            .filter_map(|e| {
                if let Event::Tick(t) = e {
                    Some(t.k)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(ks, (2..2002).collect::<Vec<_>>());
    }

    #[test]
    fn fixture_streams_member_by_member() {
        let mut r = Reader::new(FIXTURE);
        assert!(matches!(r.next(), Some(Ok(Event::Hello(_)))));
        assert_eq!(r.members, 1);
        assert!((r.bytes as usize) < FIXTURE.len());
        let rest = r.by_ref().count();
        assert_eq!(
            (rest, r.members as u64 > 1, r.bytes as usize),
            (2008, true, FIXTURE.len())
        );
    }

    #[test]
    fn damaged_files_are_errors() {
        // cut inside the second member
        let cut = &FIXTURE[..FIXTURE.len() - 100];
        let r: Vec<_> = Reader::new(cut).collect();
        assert!(r.last().is_some_and(|e| e.is_err()));
        assert!(r.iter().filter(|e| e.is_ok()).count() >= 9);
        // not gzip at all
        assert!(Reader::new(&b"hello world, this is not gzip"[..])
            .next()
            .is_some_and(|e| e.is_err()));
        // a bad line
        assert!(event("{\"e\":\"in\",\"b\":\"!!\"}").is_err());
        assert!(event("{\"x\":1}").is_err());
        assert!(event("[").is_err());
        // empty file: no events
        assert_eq!(Reader::new(&b""[..]).count(), 0);
    }

    #[test]
    fn unknown_kinds_are_kept() {
        let e = event(r#"{"e":"end","t":5,"reason":"socketClosed"}"#);
        assert!(
            matches!(e, Ok(Event::Other { ref kind, ref obj }) if kind == "end" && obj.get("reason").str() == Some("socketClosed"))
        );
    }

    /// Every file of the recorded corpus (AIPBOT_CORPUS = the corpus root, one directory per run; scripts/bot/test.sh mounts it at /corpus):
    /// it reads to the end, starts with a hello of this format, its packet bodies are base64, and its counts by kind equal what its closing
    /// `stats` event says. Skips when the variable is unset or the directory holds no runs.
    #[test]
    fn recorded_corpus_reads_and_counts() {
        let Some(root) = std::env::var_os("AIPBOT_CORPUS").map(PathBuf::from) else {
            return;
        };
        let Ok(rd) = std::fs::read_dir(&root) else {
            return;
        };
        let mut runs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        runs.sort();
        let (mut files, mut events, mut newer) = (0u64, 0u64, 0u64);
        for run in &runs {
            let Ok((bots, proc)) = run_files(run) else {
                continue;
            };
            for p in bots.iter().chain(proc.iter()) {
                // a run recorded by a newer recorder (another branch's FORMAT) is not this reader's to check: counted, not failed
                let c = match count(p) {
                    Err(e) if e.contains("(this reader:") => {
                        newer += 1;
                        continue;
                    }
                    r => r.unwrap_or_else(|e| panic!("{e}")),
                };
                if let Some(stated) = &c.stated {
                    for (k, n) in stated {
                        assert_eq!(c.get(k), *n, "{}: {k}", p.display());
                    }
                }
                if p.file_name().and_then(|n| n.to_str()) != Some("@process.evl.gz") {
                    assert!(c.get("in") > 0, "{}: no inbound packets", p.display());
                }
                files += 1;
                events += c.by_kind.iter().map(|(_, n)| n).sum::<u64>();
            }
        }
        eprintln!(
            "corpus {}: {} runs, {files} files, {events} events, {newer} files of a newer format skipped",
            root.display(),
            runs.len()
        );
    }
}
