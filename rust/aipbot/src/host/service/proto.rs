//! The control protocol between the JS console / harness (src/work/service/remote.js) and the host (docs/proposed/bot-rust/service.md
//! section 3): JSON lines over a unix socket. Pure: parsing, closed validation, the wire forms of answers and events. Nothing here
//! touches a bot, a file or the network.
//!
//! - a request is one line `{"v":1,"id":N,"m":"<method>","a":{...}}`, at most [`MAX_LINE`] bytes; `v` must be [`VERSION`]; `id` an
//!   integer 1..2^53 the caller picks; `m` one of [`METHODS`]; `a` an object whose keys are the method's closed list, each value of its type;
//! - every request is answered exactly once: `{"id":N,"ok":true,"r":...}` or `{"id":N,"ok":false,"err":{"code","msg","status"}}`; a line
//!   that is not a request at all is answered with id 0;
//! - the host pushes events `{"ev":"<name>","d":...}` (hello, views, note, cmd, state) without an id.

use crate::proto::json::Json;
use crate::skills::runner::j;

/// The protocol's version: a request with another `v` is refused (both sides change together).
pub const VERSION: i64 = 1;
/// The longest request line (bytes, newline excluded); a longer line closes the connection.
pub const MAX_LINE: usize = 64 * 1024;
/// The largest `args` of a command, as JSON text.
pub const MAX_ARGS: usize = 4096;
/// The largest script or site list of `run_script`, as JSON text.
pub const MAX_SCRIPT: usize = 16 * 1024;
/// janitor.js `pitPolicy`'s keys (`run_script`'s `policy`).
pub const POLICY_KEYS: [&str; 14] = [
    "freeLow",
    "surplusTrip",
    "freeTarget",
    "neverToss",
    "keep",
    "dumpAll",
    "storeMin",
    "discardWorn",
    "food",
    "foodItem",
    "depot",
    "tempReserve",
    "value",
    "stack",
];
/// The most bots one host serves (the console's `maxBots` is lower; this is the protocol's own bound).
pub const MAX_BOTS: usize = 64;
/// Highest id (JS's safe integers).
pub const MAX_ID: f64 = 9_007_199_254_740_991.0;
/// The latest game time a `clock` grant may name (ms; about 317 game years).
pub const MAX_CLOCK_MS: f64 = 1e13;
/// Coordinates (common.js COORD) and heights.
pub const COORD: i64 = 29_999_000;
pub const MAX_Y: i64 = 4096;

/// Every method the host knows (closed). `not_ported` ones are answered with that error and say where they will plug in.
pub const METHODS: [&str; 48] = [
    "hello",
    "restore",
    "status",
    "add_bot",
    "remove_bot",
    "bot_detail",
    "run_command",
    "cancel",
    "set_settings",
    "list_sites",
    "add_site",
    "remove_site",
    "temps",
    "temps_sample",
    "notes",
    "problems",
    "block_at",
    "blocks",
    "metrics",
    "save",
    "stop",
    // the harness clock of `aipbot sim serve --pace follow` (docs/proposed/bot-rust/harness-clock.md)
    "clock",
    // jobs and the work layer: not ported yet (docs/proposed/bot-rust/service.md section 6)
    "create_pit",
    "create_construct",
    "create_build",
    "build_from",
    "create_layout",
    "start_job",
    "pause_job",
    "cancel_job",
    "wrap_job",
    "job_detail",
    // jobs.js deleteJob / repairJob of a build job (unit a3b; host: service::build_admin)
    "delete_job",
    "repair_job",
    "stage_materials",
    "run_script",
    "start_routine",
    "leave_pit",
    "kit_bot",
    // the Litematica page (litematica.rs, unit a3a)
    "sync_placements",
    "sync_fetch",
    "litematic_preview",
    // the operator's stored scripts (scripts.rs; start_routine above)
    "list_scripts",
    "put_script",
    "delete_script",
    // a job's crew and a bot's way back to work (resume.rs, unit a3c)
    "assign",
    "unassign",
    "resume_bot",
];

/// The methods of the work layer that are not ported, each with the module of src/ the port replaces (and where it plugs in on the host).
pub const NOT_PORTED: [(&str, &str); 5] = [
    (
        "create_build",
        "src/work/jobs/build.js + builder/ (host: service::jobs)",
    ),
    (
        "create_layout",
        "src/work/jobs/layout.js + service/jobs.js (host: service::jobs)",
    ),
    (
        "stage_materials",
        "service/litematic.js (host: service::jobs)",
    ),
    ("leave_pit", "src/work/bot/exit.js (host: the work bot)"),
    (
        "kit_bot",
        "service/operator.js (RCON stays with the console; host: not needed)",
    ),
];

/// The console's command catalog (src/work/operator/catalog.js names, closed).
pub const CATALOG: [&str; 33] = [
    "activate",
    "bridge",
    "build_bridge",
    "gather",
    "mine",
    "place",
    "pour",
    "tunnel",
    "say",
    "attack",
    "craft",
    "deposit",
    "eat",
    "equip",
    "obtain",
    "pickup",
    "set_contents",
    "smelt",
    "toss",
    "trade",
    "trades",
    "withdraw",
    "come",
    "expert_escape",
    "expert_walk",
    "journey",
    "look_at",
    "move_to",
    "stop",
    "surface",
    "break_bedrock",
    "set_spawn",
    "teleport",
];

/// The settings keys the host accepts (service/world.js setSettings plus what the harness assigns directly), with their type.
pub const SETTINGS: [(&str, Kind); 34] = [
    ("autoKit", Kind::Bool),
    ("retireWorn", Kind::Bool),
    ("scripts", Kind::Bool),
    ("resumeJobs", Kind::Bool),
    ("defend", Kind::Bool),
    ("glow", Kind::Bool),
    ("directPickup", Kind::Bool),
    ("discardWorn", Kind::Bool),
    ("reflex", Kind::Bool),
    ("forceFall", Kind::Bool),
    ("forceKill", Kind::Bool),
    ("autoRepair", Kind::Bool),
    ("endDump", Kind::Bool),
    ("bedrockExploit", Kind::Bool),
    ("rawCommands", Kind::Bool),
    ("stackJobs", Kind::Bool),
    ("unpackBoxes", Kind::Bool),
    ("experts", Kind::Bool),
    ("router", Kind::Bool),
    ("move3", Kind::Bool),
    ("voidnav", Kind::Bool),
    ("pitExpert", Kind::Bool),
    ("fallGuard", Kind::Bool),
    ("teleport", Kind::OneOf(&["off", "near", "any"])),
    ("navigator", Kind::OneOf(&["nav", "legacy"])),
    ("tempBlock", Kind::Text(200)),
    ("reachChunks", Kind::Int(1, 200)),
    ("chestSlots", Kind::Int(1, 6)),
    ("mapSave", Kind::Int(0, 300)),
    ("toolPolicy", Kind::ToolPolicy),
    ("display", Kind::Flags(&["on", "paths", "lanes", "tags"])),
    ("endDumpEnder", Kind::Ender),
    ("stuckSnapshots", Kind::Bool),
    ("speed", Kind::Int(1, 20)),
];

/// The type of a settings value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Bool,
    OneOf(&'static [&'static str]),
    Text(usize),
    Int(i64, i64),
    ToolPolicy,
    Flags(&'static [&'static str]),
    Ender,
}

/// A refusal: a code from the closed list, a message for the operator and the HTTP status the console answers with.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub msg: String,
    pub status: u16,
}

/// The error codes (closed).
pub const CODES: [&str; 8] = [
    "bad_request",
    "invalid",
    "not_found",
    "conflict",
    "not_ported",
    "unavailable",
    "version",
    "internal",
];

impl Error {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Error {
        let status = match code {
            "not_found" => 404,
            "conflict" => 409,
            "not_ported" => 501,
            "unavailable" => 503,
            "internal" => 500,
            _ => 400,
        };
        let mut msg: String = msg.into();
        if msg.len() > 300 {
            let mut k = 300;
            while !msg.is_char_boundary(k) {
                k -= 1;
            }
            msg.truncate(k);
        }
        Error { code, msg, status }
    }
    pub fn invalid(msg: impl Into<String>) -> Error {
        Error::new("invalid", msg)
    }
    pub fn to_json(&self) -> Json {
        j::o(vec![
            ("code", j::s(self.code)),
            ("msg", j::s(&self.msg)),
            ("status", j::i(self.status.into())),
        ])
    }
}

/// Which bots a command goes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Bots {
    All,
    Names(Vec<String>),
}

/// A pit box / scan box filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x0: i32,
    pub x1: i32,
    pub y0: i32,
    pub y1: i32,
    pub z0: i32,
    pub z1: i32,
}

impl Area {
    /// The number of cells (64-bit: a box may span 2^31 per axis).
    pub fn cells(&self) -> u64 {
        (i64::from(self.x1) - i64::from(self.x0) + 1) as u64
            * (i64::from(self.y1) - i64::from(self.y0) + 1) as u64
            * (i64::from(self.z1) - i64::from(self.z0) + 1) as u64
    }
}

/// The most cells one `blocks` request may ask for (the answer is run-length coded, so it is bounded by this too).
pub const MAX_CELLS: u64 = 131_072;

/// Whose chunks answer a world read: `dim` = only bots in that dimension ("overworld", "nether", "end": fixtures.js `dimOf`), `bot` = only that bot's world; both absent = any bot's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    pub dim: Option<String>,
    pub bot: Option<String>,
}

fn scope_arg(o: &[(String, Json)]) -> Result<Scope, Error> {
    let dim = match get(o, "dim") {
        Json::Null => None,
        Json::Str(s) if matches!(s.as_str(), "overworld" | "nether" | "end") => Some(s.clone()),
        _ => return Err(Error::invalid("dim: overworld, nether or end")),
    };
    let bot = match get(o, "bot") {
        Json::Null => None,
        Json::Str(s) if bot_name_ok(s) => Some(s.clone()),
        _ => return Err(Error::invalid("bot: a bot name")),
    };
    Ok(Scope { dim, bot })
}

/// A validated request.
#[derive(Clone, Debug, PartialEq)]
pub enum Method {
    Hello,
    Status,
    AddBot {
        name: String,
        job: Option<String>,
    },
    RemoveBot {
        name: String,
    },
    BotDetail {
        name: String,
    },
    RunCommand {
        bots: Bots,
        command: String,
        args: Json,
    },
    Cancel {
        name: String,
        id: Option<u64>,
    },
    SetSettings {
        patch: Vec<(String, Json)>,
    },
    ListSites,
    AddSite {
        site: Json,
    },
    RemoveSite {
        name: String,
    },
    /// a work-layer script on one bot (script.js `runScript` over the work env; the result comes as a `script` event)
    RunScript {
        name: String,
        script: Json,
        policy: Option<Json>,
        sites: Option<Json>,
    },
    Temps {
        by: Option<String>,
        area: Option<Area>,
    },
    TempsSample {
        dt: f64,
    },
    Notes {
        n: usize,
    },
    Problems,
    BlockAt {
        x: i32,
        y: i32,
        z: i32,
        scope: Scope,
    },
    /// A box of the world store as runs of palette indexes (at most `MAX_CELLS` cells).
    Blocks {
        area: Area,
        scope: Scope,
    },
    Metrics,
    Save,
    Restore,
    Stop,
    /// The harness lets the simulated game run unpaced until `until` (game ms); 0 withdraws the grant. Answered with the host's game time.
    Clock {
        until: f64,
    },
    NotPorted {
        method: &'static str,
        port: &'static str,
    },
    /// construct.js `createConstruct(spec)`: the .litematic is a file of the service's data dir (`jobs/<file>`, written there first by
    /// the caller, as construct.js stores it): no bytes over the socket
    CreateConstruct(ConstructSpec),
    JobDetail {
        id: String,
        /// what a test harness reads of the build (construct.js `buildDetail`), when asked
        build: Option<DetailOpts>,
    },
    /// jobs.js `pauseJob(id)`: a construct job's drives are cancelled (each releases its own blocks first), a pit job's workers stop; the job is `paused`
    PauseJob {
        id: String,
    },
    CancelJob {
        id: String,
    },
    WrapJob {
        id: String,
    },
    /// jobs.js `_buildFrom(b, origin, spec, structure, extra)`: the station builder (src/work/jobs/build.js) over a blueprint the caller wrote
    /// to the data dir as structure NBT (`jobs/<file>.nbt`, as _buildFrom stores it)
    BuildFrom(BuildSpec),
    /// jobs.js `createPit(spec)` (host: service::pit)
    CreatePit(PitSpec),
    StartJob {
        id: String,
    },
    /// the Litematica page: the shared placements, a placement's file, its preview (litematica.rs)
    Litematica(super::litematica::Req),
    /// jobs.js `deleteJob(id)` (a build job; service::build_admin)
    DeleteJob {
        id: String,
    },
    /// jobs.js `repairJob(id)` (a build job; service::build_admin)
    RepairJob {
        id: String,
    },
    /// the stored scripts and routines (service::scripts, unit a3d)
    Scripts(super::scripts::Req),
    /// jobs.js `assign(id, names)` (resume.rs)
    Assign {
        id: String,
        bots: Vec<String>,
    },
    /// jobs.js `unassign(id, name)` / `unassignMany(id, names)` (resume.rs)
    Unassign {
        id: String,
        bots: Vec<String>,
    },
    /// workers.js `resumeBot(name)` (resume.rs)
    ResumeBot {
        name: String,
    },
}

/// The checked arguments of `build_from`.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildSpec {
    pub file: String,
    pub origin: [i32; 3],
    pub name: Option<String>,
    pub bots: Vec<String>,
    /// `spec.zones` (None: the number of bots)
    pub zones: Option<i64>,
    /// area | layer | zlayer
    pub mode: String,
    pub window: i64,
    pub tile: Option<i64>,
    pub dim: Option<String>,
}

/// A structure file name in the data dir's `jobs/`: plain, `.nbt`, at most 80 bytes, no leading dot.
pub fn nbt_name_ok(s: &str) -> bool {
    s.len() <= 80
        && s.len() > ".nbt".len()
        && s.ends_with(".nbt")
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

fn bots_arg(v: &Json) -> Result<Vec<String>, Error> {
    match v {
        Json::Arr(l) if !l.is_empty() && l.len() <= MAX_BOTS => {
            let mut out: Vec<String> = Vec::new();
            for n in l {
                match n.str() {
                    Some(s) if bot_name_ok(s) && !out.iter().any(|x| x == s) => {
                        out.push(s.to_string())
                    }
                    _ => return Err(Error::invalid("bots: distinct bot names")),
                }
            }
            Ok(out)
        }
        _ => Err(Error::invalid(format!("bots: 1..{MAX_BOTS} bot names"))),
    }
}
fn job_name_arg(v: &Json) -> Result<Option<String>, Error> {
    match v {
        Json::Null => Ok(None),
        Json::Str(s)
            if s.chars().count() <= 40
                && s.chars().all(|c| c.is_alphanumeric() || " _.-".contains(c)) =>
        {
            Ok(Some(s.clone()))
        }
        _ => Err(Error::invalid(
            "name: at most 40 letters, digits, space, _ . -",
        )),
    }
}
fn dim_arg(v: &Json) -> Result<Option<String>, Error> {
    match v {
        Json::Null => Ok(None),
        Json::Str(s)
            if ["overworld", "the_nether", "the_end", "nether", "end"].contains(&s.as_str()) =>
        {
            Ok(Some(s.clone()))
        }
        _ => Err(Error::invalid("dim: overworld, the_nether or the_end")),
    }
}

fn build_args(a: &Json) -> Result<BuildSpec, Error> {
    let o = args_of(
        a,
        &[
            "file", "origin", "name", "bots", "zones", "mode", "window", "tile", "dim",
        ],
    )?;
    let file = match get(o, "file").str() {
        Some(s) if nbt_name_ok(s) => s.to_string(),
        _ => return Err(Error::invalid("file: a .nbt name in the data dir's jobs/")),
    };
    let origin = match get(o, "origin") {
        Json::Obj(q) => {
            for (k, _) in q {
                need(
                    ["x", "y", "z"].contains(&k.as_str()),
                    "origin: x, y, z only",
                )?;
            }
            [
                int_in(get(q, "x"), -COORD, COORD, "origin.x")? as i32,
                int_in(get(q, "y"), -MAX_Y, MAX_Y, "origin.y")? as i32,
                int_in(get(q, "z"), -COORD, COORD, "origin.z")? as i32,
            ]
        }
        _ => return Err(Error::invalid("origin {x,y,z} (whole numbers) missing")),
    };
    let zones = match get(o, "zones") {
        Json::Null => None,
        v => Some(int_in(v, 1, 8, "zones")?),
    };
    let mode = match get(o, "mode") {
        Json::Null => "area".to_string(),
        Json::Str(s) if ["area", "layer", "zlayer"].contains(&s.as_str()) => s.clone(),
        _ => return Err(Error::invalid("mode: area, layer or zlayer")),
    };
    let window = match get(o, "window") {
        Json::Null => 0,
        v => int_in(v, 0, 64, "window")?,
    };
    let tile = match get(o, "tile") {
        Json::Null => None,
        v => Some(int_in(v, 8, 256, "tile")?),
    };
    Ok(BuildSpec {
        file,
        origin,
        name: job_name_arg(get(o, "name"))?,
        bots: bots_arg(get(o, "bots"))?,
        zones,
        mode,
        window,
        tile,
        dim: dim_arg(get(o, "dim"))?,
    })
}

/// The checked arguments of `create_pit` (jobs.js `createPit`'s spec; the box's limits are the service's, against the dimension).
#[derive(Clone, Debug, PartialEq)]
pub struct PitSpec {
    pub name: Option<String>,
    /// x0, z0, x1, z1, top, bottom as given (whole numbers within the world's coordinates)
    pub box_: [i64; 6],
    pub depot: Option<Json>,
    pub bots: Vec<String>,
    pub start: bool,
    pub force: bool,
    pub lanes: Option<i64>,
    pub method: Option<String>,
    pub road: Option<bool>,
    pub plants: bool,
    pub dim: Option<String>,
}

/// common.js COORD
pub const COORD_PIT: i64 = 29_999_000;

fn pit_args(a: &Json) -> Result<PitSpec, Error> {
    let o = args_of(
        a,
        &[
            "name", "box", "depot", "bots", "start", "force", "lanes", "method", "road", "plants",
            "dim",
        ],
    )?;
    let b = match get(o, "box") {
        Json::Obj(b) => b.as_slice(),
        _ => return Err(Error::invalid("box missing")),
    };
    let mut box_ = [0i64; 6];
    for (i, k) in ["x0", "z0", "x1", "z1", "top", "bottom"].iter().enumerate() {
        box_[i] = match get(b, k) {
            Json::Num(x) if x.fract() == 0.0 && x.abs() <= COORD_PIT as f64 => *x as i64,
            _ => return Err(Error::invalid(format!("{k} must be an integer"))),
        };
    }
    for (k, _) in b {
        need(
            ["x0", "z0", "x1", "z1", "top", "bottom"].contains(&k.as_str()),
            "box: x0, z0, x1, z1, top, bottom only",
        )?;
    }
    let name = match get(o, "name") {
        Json::Null => None,
        Json::Str(s) if s.chars().count() <= 60 && !s.chars().any(char::is_control) => {
            Some(s.clone())
        }
        _ => return Err(Error::invalid("name: at most 60 characters")),
    };
    let depot = match get(o, "depot") {
        Json::Null => None,
        d @ Json::Obj(_) if size(d) <= 512 => Some(d.clone()),
        _ => return Err(Error::invalid("depot.kind is chest or shulker")),
    };
    let bots = match get(o, "bots") {
        Json::Null => Vec::new(),
        Json::Arr(l) if l.len() <= MAX_BOTS => {
            let mut v: Vec<String> = Vec::new();
            for n in l {
                match n.str() {
                    Some(s) if bot_name_ok(s) => {
                        if !v.iter().any(|x| x == s) {
                            v.push(s.to_string())
                        }
                    }
                    _ => return Err(Error::invalid("bots: bot names")),
                }
            }
            v
        }
        _ => {
            return Err(Error::invalid(format!(
                "bots: at most {MAX_BOTS} bot names"
            )))
        }
    };
    let flag = |k: &str| -> Result<Option<bool>, Error> {
        match get(o, k) {
            Json::Null => Ok(None),
            Json::Bool(b) => Ok(Some(*b)),
            _ => Err(Error::invalid(format!("{k}: true or false"))),
        }
    };
    let lanes = match get(o, "lanes") {
        Json::Null => None,
        v => Some(int_in(v, 1, 32, "lanes: 1..32; lanes")?),
    };
    let method = match get(o, "method") {
        Json::Null => None,
        Json::Str(s) if ["sweep", "rows", "expert"].contains(&s.as_str()) => Some(s.clone()),
        _ => return Err(Error::invalid("method: expert, sweep or rows")),
    };
    let dim = match get(o, "dim") {
        Json::Null => None,
        Json::Str(s) if s.len() <= 64 => Some(s.clone()),
        _ => return Err(Error::invalid("dim: a dimension name")),
    };
    Ok(PitSpec {
        name,
        box_,
        depot,
        bots,
        start: flag("start")?.unwrap_or(false),
        force: flag("force")?.unwrap_or(false),
        lanes,
        method,
        road: flag("road")?,
        plants: flag("plants")?.unwrap_or(false),
        dim,
    })
}

/// `job_detail`'s build options (construct.js `buildDetail`'s `o`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DetailOpts {
    /// the temporary-block peaks start a new period after this read
    pub reset: bool,
    /// the pause table of the last `since_ms` (0: since the start)
    pub since_ms: f64,
    /// whyNot answered from this bot's world (`Some("")`: a crew member's)
    pub leftover: Option<String>,
    /// cells each classified by the temporary-block ledger
    pub cells: Option<Vec<[i32; 3]>>,
    /// every item the ledger saw
    pub items: bool,
}

/// The checked arguments of `create_construct`.
#[derive(Clone, Debug, PartialEq)]
pub struct ConstructSpec {
    pub file: String,
    pub pos: [i32; 3],
    pub rotation: String,
    pub mirror: String,
    pub name: Option<String>,
    pub bots: Vec<String>,
    pub dim: Option<String>,
}

/// A .litematic file name in the data dir's `jobs/`: plain, `.litematic`, at most 80 bytes, no leading dot.
pub fn litematic_name_ok(s: &str) -> bool {
    s.len() <= 80
        && s.len() > ".litematic".len()
        && s.ends_with(".litematic")
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

fn construct_args(a: &Json) -> Result<ConstructSpec, Error> {
    let o = args_of(a, &["file", "placement", "name", "bots", "dim"])?;
    let file = match get(o, "file").str() {
        Some(s) if litematic_name_ok(s) => s.to_string(),
        _ => {
            return Err(Error::invalid(
                "file: a .litematic name in the data dir's jobs/",
            ))
        }
    };
    let p = match get(o, "placement") {
        Json::Obj(p) => p.as_slice(),
        _ => {
            return Err(Error::invalid(
                "placement: {pos: {x, y, z}, rotation?, mirror?}",
            ))
        }
    };
    for (k, _) in p {
        need(
            ["pos", "rotation", "mirror"].contains(&k.as_str()),
            "placement: pos, rotation, mirror only",
        )?;
    }
    let pos = match get(p, "pos") {
        Json::Obj(q) => {
            for (k, _) in q {
                need(
                    ["x", "y", "z"].contains(&k.as_str()),
                    "placement.pos: x, y, z only",
                )?;
            }
            [
                int_in(get(q, "x"), -COORD, COORD, "pos.x")? as i32,
                int_in(get(q, "y"), -MAX_Y, MAX_Y, "pos.y")? as i32,
                int_in(get(q, "z"), -COORD, COORD, "pos.z")? as i32,
            ]
        }
        _ => {
            return Err(Error::invalid(
                "placement.pos {x,y,z} (whole numbers) missing",
            ))
        }
    };
    let one_of = |v: &Json, l: &[&str], what: &str| -> Result<String, Error> {
        match v {
            Json::Null => Ok("NONE".into()),
            Json::Str(s) if l.contains(&s.as_str()) => Ok(s.clone()),
            _ => Err(Error::invalid(format!("{what}: one of {}", l.join(", ")))),
        }
    };
    let rotation = one_of(
        get(p, "rotation"),
        &[
            "NONE",
            "CLOCKWISE_90",
            "CLOCKWISE_180",
            "COUNTERCLOCKWISE_90",
        ],
        "rotation",
    )?;
    let mirror = one_of(
        get(p, "mirror"),
        &["NONE", "LEFT_RIGHT", "FRONT_BACK"],
        "mirror",
    )?;
    let name = match get(o, "name") {
        Json::Null => None,
        Json::Str(s)
            if s.chars().count() <= 40
                && s.chars().all(|c| c.is_alphanumeric() || " _.-".contains(c)) =>
        {
            Some(s.clone())
        }
        _ => {
            return Err(Error::invalid(
                "name: at most 40 letters, digits, space, _ . -",
            ))
        }
    };
    let bots = match get(o, "bots") {
        Json::Arr(l) if !l.is_empty() && l.len() <= MAX_BOTS => {
            let mut v: Vec<String> = Vec::new();
            for n in l {
                match n.str() {
                    Some(s) if bot_name_ok(s) && !v.iter().any(|x| x == s) => v.push(s.to_string()),
                    _ => return Err(Error::invalid("bots: distinct bot names")),
                }
            }
            v
        }
        _ => return Err(Error::invalid(format!("bots: 1..{MAX_BOTS} bot names"))),
    };
    let dim = match get(o, "dim") {
        Json::Null => None,
        Json::Str(s)
            if ["overworld", "the_nether", "the_end", "nether", "end"].contains(&s.as_str()) =>
        {
            Some(s.clone())
        }
        _ => return Err(Error::invalid("dim: overworld, the_nether or the_end")),
    };
    Ok(ConstructSpec {
        file,
        pos,
        rotation,
        mirror,
        name,
        bots,
        dim,
    })
}
/// `job_detail {id, build?, reset?, sinceMs?, leftover?, cells?, items?}` (the options only with `build`).
fn detail_args(a: &Json) -> Result<Method, Error> {
    let o = args_of(
        a,
        &[
            "id", "build", "reset", "sinceMs", "leftover", "cells", "items",
        ],
    )?;
    let id = match get(o, "id").str() {
        Some(s) if plain_ok(s, 24) => s.to_string(),
        _ => return Err(Error::invalid("id: a job id")),
    };
    let flag = |k: &str| -> Result<bool, Error> {
        match get(o, k) {
            Json::Null => Ok(false),
            Json::Bool(b) => Ok(*b),
            _ => Err(Error::invalid(format!("{k}: true or false"))),
        }
    };
    if !flag("build")? {
        for k in ["reset", "sinceMs", "leftover", "cells", "items"] {
            need(
                get(o, k).is_null(),
                "reset, sinceMs, leftover, cells, items: with build only",
            )?;
        }
        return Ok(Method::JobDetail { id, build: None });
    }
    let since_ms = match get(o, "sinceMs") {
        Json::Null => 0.0,
        v => int_in(v, 0, 86_400_000, "sinceMs")? as f64,
    };
    let leftover = match get(o, "leftover") {
        Json::Null | Json::Bool(false) => None,
        Json::Bool(true) => Some(String::new()),
        Json::Str(s) if bot_name_ok(s) => Some(s.clone()),
        _ => return Err(Error::invalid("leftover: true or a bot name")),
    };
    let cells = match get(o, "cells") {
        Json::Null => None,
        Json::Arr(l) => {
            let mut v = Vec::with_capacity(l.len());
            for c in l {
                let Json::Arr(q) = c else {
                    return Err(Error::invalid("cells: [[x, y, z] ...]"));
                };
                need(q.len() == 3, "cells: [[x, y, z] ...]")?;
                v.push([
                    int_in(&q[0], -COORD, COORD, "cell x")? as i32,
                    int_in(&q[1], -MAX_Y, MAX_Y, "cell y")? as i32,
                    int_in(&q[2], -COORD, COORD, "cell z")? as i32,
                ]);
            }
            Some(v)
        }
        _ => return Err(Error::invalid("cells: [[x, y, z] ...]")),
    };
    Ok(Method::JobDetail {
        id,
        build: Some(DetailOpts {
            reset: flag("reset")?,
            since_ms,
            leftover,
            cells,
            items: flag("items")?,
        }),
    })
}

fn job_id_arg(a: &Json) -> Result<String, Error> {
    let o = args_of(a, &["id"])?;
    match get(o, "id").str() {
        Some(s) if plain_ok(s, 24) => Ok(s.to_string()),
        _ => Err(Error::invalid("id: a job id")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: u64,
    pub m: Method,
}

/// common.js BOT_NAME: 3-16 letters, digits or _.
pub fn bot_name_ok(s: &str) -> bool {
    (3..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
/// A job id (the JS service's `j<seq>`), a site name, an item: short, plain.
fn plain_ok(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b))
}

fn need(c: bool, msg: &str) -> Result<(), Error> {
    if c {
        Ok(())
    } else {
        Err(Error::invalid(msg))
    }
}

/// The argument object of a method: only `keys` may appear.
fn args_of<'a>(a: &'a Json, keys: &[&str]) -> Result<&'a [(String, Json)], Error> {
    let o = match a {
        Json::Null => return Ok(&[]),
        Json::Obj(o) => o.as_slice(),
        _ => return Err(Error::invalid("a: an object")),
    };
    for (k, _) in o {
        if !keys.contains(&k.as_str()) {
            return Err(Error::invalid(format!(
                "unknown argument {}",
                k.chars().take(24).collect::<String>()
            )));
        }
    }
    Ok(o)
}

fn get<'a>(o: &'a [(String, Json)], k: &str) -> &'a Json {
    static NULL: Json = Json::Null;
    o.iter().find(|(x, _)| x == k).map_or(&NULL, |(_, v)| v)
}

fn name_arg(o: &[(String, Json)]) -> Result<String, Error> {
    match get(o, "name").str() {
        Some(s) if bot_name_ok(s) => Ok(s.to_string()),
        _ => Err(Error::invalid("bot name: 3-16 letters, digits or _")),
    }
}

/// An integer argument in [lo, hi].
pub fn int_in(v: &Json, lo: i64, hi: i64, what: &str) -> Result<i64, Error> {
    match v {
        Json::Num(x) if x.fract() == 0.0 && *x >= lo as f64 && *x <= hi as f64 => Ok(*x as i64),
        _ => Err(Error::invalid(format!(
            "{what} must be an integer {lo}..{hi}"
        ))),
    }
}

/// The JSON text size of a value (the args cap).
fn size(v: &Json) -> usize {
    v.to_string().len()
}

/// One settings entry checked against [`SETTINGS`].
pub fn check_setting(k: &str, v: &Json) -> Result<(), Error> {
    let Some((_, kind)) = SETTINGS.iter().find(|(n, _)| *n == k) else {
        return Err(Error::invalid(format!(
            "unknown setting {}",
            k.chars().take(24).collect::<String>()
        )));
    };
    match *kind {
        Kind::Bool => need(v.bool().is_some(), &format!("{k}: true or false")),
        Kind::OneOf(l) => need(
            v.str().is_some_and(|s| l.contains(&s)),
            &format!("{k}: one of {}", l.join(", ")),
        ),
        Kind::Text(n) => need(
            v.str().is_some_and(|s| {
                s.len() <= n
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b",_: ".contains(&b))
            }),
            &format!("{k}: names separated by commas (at most {n} characters)"),
        ),
        Kind::Int(lo, hi) => int_in(v, lo, hi, k).map(|_| ()),
        Kind::ToolPolicy => {
            let Json::Obj(o) = v else {
                return Err(Error::invalid("toolPolicy: an object {tier: use_up|keep}"));
            };
            for (t, p) in o {
                need(
                    crate::skills::options::TIERS.contains(&t.as_str()),
                    "toolPolicy: unknown tier",
                )?;
                need(
                    matches!(p.str(), Some("use_up" | "keep")),
                    "toolPolicy: use_up or keep",
                )?;
            }
            Ok(())
        }
        Kind::Flags(l) => {
            let Json::Obj(o) = v else {
                return Err(Error::invalid(format!("{k}: an object of booleans")));
            };
            for (f, b) in o {
                need(
                    l.contains(&f.as_str()) && b.bool().is_some(),
                    &format!("{k}: booleans {}", l.join(", ")),
                )?;
            }
            Ok(())
        }
        Kind::Ender => {
            let Json::Obj(o) = v else {
                return Err(Error::invalid("endDumpEnder: {left, middle, right}"));
            };
            for (f, c) in o {
                need(
                    ["left", "middle", "right"].contains(&f.as_str())
                        && (c.str().is_some_and(|s| plain_ok(s, 24))
                            || c.num()
                                .is_some_and(|n| n.fract() == 0.0 && (0.0..16.0).contains(&n))),
                    "endDumpEnder: three colours (left, middle, right), no owner",
                )?;
            }
            Ok(())
        }
    }
}

/// A site as the console sends it (bot/sites.js `add`): the closed key list, short strings, numbers; Sites::add checks the rest.
fn check_site(v: &Json) -> Result<(), Error> {
    let Json::Obj(o) = v else {
        return Err(Error::invalid("site: an object"));
    };
    const KEYS: [&str; 12] = [
        "name", "x", "y", "z", "purpose", "tags", "dim", "twin", "leads", "ender", "label", "via",
    ];
    for (k, x) in o {
        need(KEYS.contains(&k.as_str()), "site: unknown field")?;
        let ok = match k.as_str() {
            "x" | "z" => x.num().is_some_and(|n| n.abs() <= COORD as f64),
            "y" => x.num().is_some_and(|n| n.abs() <= MAX_Y as f64),
            "tags" => {
                x.items().len() <= 8
                    && x.items()
                        .iter()
                        .all(|t| t.str().is_some_and(|s| s.len() <= 24))
            }
            "ender" => {
                matches!(x, Json::Obj(e) if e.len() <= 4 && e.iter().all(|(f, c)| ["left", "middle", "right", "owner"].contains(&f.as_str()) && (c.str().is_some_and(|s| s.len() <= 40) || c.num().is_some())))
            }
            _ => x.is_null() || x.str().is_some_and(|s| s.len() <= 80) || x.num().is_some(),
        };
        need(ok, &format!("site: bad {k}"))?;
    }
    Ok(())
}

/// Parses and validates one request line. Never panics; the error carries the id when one could be read.
pub fn parse(line: &str) -> Result<Request, (u64, Error)> {
    if line.len() > MAX_LINE {
        return Err((0, Error::new("bad_request", "line too long")));
    }
    let v = Json::parse(line).map_err(|_| (0, Error::new("bad_request", "not JSON")))?;
    let Json::Obj(top) = &v else {
        return Err((0, Error::new("bad_request", "a request is an object")));
    };
    let id = match get(top, "id") {
        Json::Num(x) if x.fract() == 0.0 && *x >= 1.0 && *x <= MAX_ID => *x as u64,
        _ => return Err((0, Error::new("bad_request", "id: an integer 1..2^53"))),
    };
    let e = |err: Error| (id, err);
    for (k, _) in top {
        if !["v", "id", "m", "a"].contains(&k.as_str()) {
            return Err(e(Error::new("bad_request", "unknown field in the request")));
        }
    }
    if get(top, "v").int() != Some(VERSION) {
        return Err(e(Error::new(
            "version",
            format!("protocol version {VERSION} expected"),
        )));
    }
    let Some(m) = get(top, "m").str() else {
        return Err(e(Error::new("bad_request", "m: the method name")));
    };
    let Some(&m) = METHODS.iter().find(|x| **x == m) else {
        return Err(e(Error::new(
            "bad_request",
            format!("unknown method {}", m.chars().take(24).collect::<String>()),
        )));
    };
    let a = get(top, "a");
    method(m, a).map(|m| Request { id, m }).map_err(e)
}

fn method(m: &'static str, a: &Json) -> Result<Method, Error> {
    if let Some((_, port)) = NOT_PORTED.iter().find(|(n, _)| *n == m) {
        // the shape is not checked: nothing runs
        return Ok(Method::NotPorted { method: m, port });
    }
    Ok(match m {
        "hello" => {
            let o = args_of(a, &["v", "client"])?;
            need(
                get(o, "v").int() == Some(VERSION),
                "hello: v must be the protocol version",
            )?;
            need(
                get(o, "client").is_null() || get(o, "client").str().is_some_and(|s| s.len() <= 40),
                "client: a short name",
            )?;
            Method::Hello
        }
        "status" => {
            args_of(a, &[])?;
            Method::Status
        }
        "add_bot" => {
            let o = args_of(a, &["name", "job"])?;
            let job = match get(o, "job") {
                Json::Null => None,
                Json::Str(s) if plain_ok(s, 24) => Some(s.clone()),
                _ => return Err(Error::invalid("job: a job id")),
            };
            Method::AddBot {
                name: name_arg(o)?,
                job,
            }
        }
        "create_construct" => Method::CreateConstruct(construct_args(a)?),
        "sync_placements" | "sync_fetch" | "litematic_preview" => {
            Method::Litematica(super::litematica::parse(m, a)?)
        }
        "build_from" => Method::BuildFrom(build_args(a)?),
        "job_detail" => detail_args(a)?,
        "cancel_job" => Method::CancelJob { id: job_id_arg(a)? },
        "wrap_job" => Method::WrapJob { id: job_id_arg(a)? },
        "delete_job" => Method::DeleteJob { id: job_id_arg(a)? },
        "repair_job" => Method::RepairJob { id: job_id_arg(a)? },
        "create_pit" => Method::CreatePit(pit_args(a)?),
        "start_job" => Method::StartJob { id: job_id_arg(a)? },
        "pause_job" => Method::PauseJob { id: job_id_arg(a)? },
        "assign" | "unassign" => {
            let o = args_of(a, &["id", "bots"])?;
            let id = match get(o, "id").str() {
                Some(s) if plain_ok(s, 24) => s.to_string(),
                _ => return Err(Error::invalid("id: a job id")),
            };
            let bots = bots_arg(get(o, "bots"))?;
            if m == "assign" {
                Method::Assign { id, bots }
            } else {
                Method::Unassign { id, bots }
            }
        }
        "resume_bot" => Method::ResumeBot {
            name: name_arg(args_of(a, &["name"])?)?,
        },
        "remove_bot" => Method::RemoveBot {
            name: name_arg(args_of(a, &["name"])?)?,
        },
        "bot_detail" => Method::BotDetail {
            name: name_arg(args_of(a, &["name"])?)?,
        },
        "run_command" => {
            let o = args_of(a, &["bots", "command", "args"])?;
            let bots = match get(o, "bots") {
                Json::Str(s) if s == "all" => Bots::All,
                Json::Arr(l) if !l.is_empty() && l.len() <= MAX_BOTS => {
                    let mut v = Vec::new();
                    for n in l {
                        match n.str() {
                            Some(s) if bot_name_ok(s) => v.push(s.to_string()),
                            _ => {
                                return Err(Error::invalid("bots: a list of bot names or \"all\""))
                            }
                        }
                    }
                    Bots::Names(v)
                }
                _ => return Err(Error::invalid("bots: a list of bot names or \"all\"")),
            };
            let command = match get(o, "command").str() {
                Some(c) if CATALOG.contains(&c) => c.to_string(),
                Some(c) => {
                    return Err(Error::invalid(format!(
                        "unknown command {}",
                        c.chars().take(40).collect::<String>()
                    )))
                }
                None => return Err(Error::invalid("command: a name from the catalog")),
            };
            let args = match get(o, "args") {
                Json::Null => Json::Obj(Vec::new()),
                x @ Json::Obj(_) => x.clone(),
                _ => return Err(Error::invalid("args must be an object")),
            };
            need(size(&args) <= MAX_ARGS, "args: too large")?;
            Method::RunCommand {
                bots,
                command,
                args,
            }
        }
        "cancel" => {
            let o = args_of(a, &["name", "id"])?;
            let id = match get(o, "id") {
                Json::Null => None,
                v => Some(int_in(v, 1, MAX_ID as i64, "id")? as u64),
            };
            Method::Cancel {
                name: name_arg(o)?,
                id,
            }
        }
        "set_settings" => {
            let Json::Obj(o) = a else {
                return Err(Error::invalid("settings: an object"));
            };
            need(o.len() <= SETTINGS.len(), "settings: too many")?;
            for (k, v) in o {
                check_setting(k, v)?;
            }
            Method::SetSettings { patch: o.clone() }
        }
        "list_sites" => {
            args_of(a, &[])?;
            Method::ListSites
        }
        "add_site" => {
            let o = args_of(a, &["site"])?;
            check_site(get(o, "site"))?;
            Method::AddSite {
                site: get(o, "site").clone(),
            }
        }
        "list_scripts" | "put_script" | "delete_script" | "start_routine" => {
            Method::Scripts(super::scripts::parse(m, a)?)
        }
        "run_script" => {
            let o = args_of(a, &["name", "script", "policy", "sites"])?;
            let name = name_arg(o)?;
            let script = get(o, "script");
            need(matches!(script, Json::Obj(_)), "script: an object")?;
            need(size(script) <= MAX_SCRIPT, "script: too large")?;
            if let Err(e) = crate::work::bot::script::validate(script) {
                return Err(Error::invalid(format!(
                    "script: {}",
                    e.chars().take(200).collect::<String>()
                )));
            }
            let policy = match get(o, "policy") {
                Json::Null => None,
                p @ Json::Obj(kv) => {
                    need(size(p) <= MAX_ARGS, "policy: too large")?;
                    for (k, _) in kv {
                        need(
                            POLICY_KEYS.contains(&k.as_str()),
                            &format!(
                                "policy: unknown key {}",
                                k.chars().take(24).collect::<String>()
                            ),
                        )?;
                    }
                    Some(p.clone())
                }
                _ => return Err(Error::invalid("policy: an object")),
            };
            let sites = match get(o, "sites") {
                Json::Null => None,
                x @ Json::Obj(_) => {
                    args_of(x, &["reach", "list"])?;
                    need(size(x) <= MAX_SCRIPT, "sites: too large")?;
                    match x.get("reach") {
                        Json::Null => {}
                        Json::Num(r) if r.is_finite() && *r >= 0.0 && *r <= 100_000.0 => {}
                        _ => return Err(Error::invalid("sites.reach: blocks, 0..100000")),
                    }
                    let list = match x.get("list") {
                        Json::Arr(v) => v,
                        _ => return Err(Error::invalid("sites.list: a list")),
                    };
                    need(list.len() <= 256, "sites.list: too long")?;
                    for st in list {
                        check_site(st)?;
                    }
                    Some(x.clone())
                }
                _ => return Err(Error::invalid("sites: {reach, list}")),
            };
            Method::RunScript {
                name,
                script: script.clone(),
                policy,
                sites,
            }
        }
        "remove_site" => {
            let o = args_of(a, &["name"])?;
            match get(o, "name").str() {
                Some(s) if plain_ok(s, 24) => Method::RemoveSite {
                    name: s.to_string(),
                },
                _ => return Err(Error::invalid("name: a site name")),
            }
        }
        "temps" => {
            let o = args_of(a, &["by", "area"])?;
            let by = match get(o, "by") {
                Json::Null => None,
                Json::Str(s) if bot_name_ok(s) => Some(s.clone()),
                _ => return Err(Error::invalid("by: a bot name")),
            };
            let area = match get(o, "area") {
                Json::Null => None,
                x @ Json::Obj(_) => {
                    args_of(x, &["x0", "x1", "y0", "y1", "z0", "z1"])?;
                    let c = |k: &str, lim: i64| int_in(x.get(k), -lim, lim, k).map(|v| v as i32);
                    Some(Area {
                        x0: c("x0", COORD)?,
                        x1: c("x1", COORD)?,
                        y0: c("y0", MAX_Y)?,
                        y1: c("y1", MAX_Y)?,
                        z0: c("z0", COORD)?,
                        z1: c("z1", COORD)?,
                    })
                }
                _ => return Err(Error::invalid("area: {x0, x1, y0, y1, z0, z1}")),
            };
            Method::Temps { by, area }
        }
        "temps_sample" => {
            let o = args_of(a, &["dt"])?;
            let dt = match get(o, "dt") {
                Json::Null => 1.0,
                Json::Num(x) if x.is_finite() && *x > 0.0 && *x <= 60.0 => *x,
                _ => return Err(Error::invalid("dt: seconds, 0..60")),
            };
            Method::TempsSample { dt }
        }
        "notes" => {
            let o = args_of(a, &["n"])?;
            let n = match get(o, "n") {
                Json::Null => 60,
                v => int_in(v, 1, 400, "n")? as usize,
            };
            Method::Notes { n }
        }
        "problems" => {
            args_of(a, &[])?;
            Method::Problems
        }
        "block_at" => {
            let o = args_of(a, &["x", "y", "z", "dim", "bot"])?;
            Method::BlockAt {
                x: int_in(get(o, "x"), -COORD, COORD, "x")? as i32,
                y: int_in(get(o, "y"), -MAX_Y, MAX_Y, "y")? as i32,
                z: int_in(get(o, "z"), -COORD, COORD, "z")? as i32,
                scope: scope_arg(o)?,
            }
        }
        "blocks" => {
            let o = args_of(a, &["x0", "x1", "y0", "y1", "z0", "z1", "dim", "bot"])?;
            let c = |k: &str, lim: i64| int_in(get(o, k), -lim, lim, k).map(|v| v as i32);
            let area = Area {
                x0: c("x0", COORD)?,
                x1: c("x1", COORD)?,
                y0: c("y0", MAX_Y)?,
                y1: c("y1", MAX_Y)?,
                z0: c("z0", COORD)?,
                z1: c("z1", COORD)?,
            };
            if area.x0 > area.x1 || area.y0 > area.y1 || area.z0 > area.z1 {
                return Err(Error::invalid("the box: x0 <= x1, y0 <= y1, z0 <= z1"));
            }
            if area.cells() > MAX_CELLS {
                return Err(Error::invalid(format!(
                    "the box holds {} cells, at most {MAX_CELLS} (ask in slabs)",
                    area.cells()
                )));
            }
            Method::Blocks {
                area,
                scope: scope_arg(o)?,
            }
        }
        "metrics" => {
            args_of(a, &[])?;
            Method::Metrics
        }
        "save" => {
            args_of(a, &[])?;
            Method::Save
        }
        "restore" => {
            args_of(a, &[])?;
            Method::Restore
        }
        "stop" => {
            args_of(a, &[])?;
            Method::Stop
        }
        "clock" => {
            let o = args_of(a, &["until"])?;
            let until = get(o, "until").num().unwrap_or(-1.0);
            need(
                until.is_finite() && (0.0..=MAX_CLOCK_MS).contains(&until),
                "until: game ms, 0..1e13",
            )?;
            Method::Clock { until }
        }
        _ => return Err(Error::new("bad_request", "unknown method")),
    })
}

/// `{"id":N,"ok":true,"r":...}`
pub fn answer(id: u64, r: Json) -> String {
    j::o(vec![("id", j::n(id as f64)), ("ok", j::b(true)), ("r", r)]).to_string()
}
/// `{"id":N,"ok":false,"err":{...}}`
pub fn refuse(id: u64, e: &Error) -> String {
    j::o(vec![
        ("id", j::n(id as f64)),
        ("ok", j::b(false)),
        ("err", e.to_json()),
    ])
    .to_string()
}
/// The `blocks` answer: the box x outer, z middle, y inner (ascending) as runs `[palette index, length, ...]` (-1: the cell is not loaded) and the palette of names.
/// `state_at` gives a cell's state (None: not loaded), `name_of` the palette text of a state; equal texts share an entry.
pub fn encode_blocks(
    a: &Area,
    mut state_at: impl FnMut(i32, i32, i32) -> Option<u32>,
    name_of: impl Fn(u32) -> String,
) -> Json {
    let mut palette: Vec<String> = Vec::new();
    let mut by_name: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut by_state: std::collections::HashMap<u32, i64> = std::collections::HashMap::new();
    let mut runs: Vec<Json> = Vec::new();
    let (mut cur, mut len) = (i64::MIN, 0i64);
    for x in a.x0..=a.x1 {
        for z in a.z0..=a.z1 {
            for y in a.y0..=a.y1 {
                let idx = match state_at(x, y, z) {
                    None => -1,
                    Some(st) => match by_state.get(&st) {
                        Some(&i) => i,
                        None => {
                            let name = name_of(st);
                            let i = *by_name.entry(name.clone()).or_insert_with(|| {
                                palette.push(name);
                                palette.len() as i64 - 1
                            });
                            by_state.insert(st, i);
                            i
                        }
                    },
                };
                if idx == cur {
                    len += 1;
                } else {
                    if len > 0 {
                        runs.push(j::i(cur));
                        runs.push(j::i(len));
                    }
                    cur = idx;
                    len = 1;
                }
            }
        }
    }
    if len > 0 {
        runs.push(j::i(cur));
        runs.push(j::i(len));
    }
    j::o(vec![
        ("palette", j::a(palette.iter().map(|p| j::s(p)).collect())),
        ("runs", j::a(runs)),
    ])
}

/// `{"ev":name,"d":...}`
pub fn event(name: &str, d: Json) -> String {
    j::o(vec![("ev", j::s(name)), ("d", d)]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(m: &str, a: &str) -> String {
        format!(r#"{{"v":1,"id":7,"m":"{m}","a":{a}}}"#)
    }

    #[test]
    fn blocks_runs_palette_and_unloaded() {
        // a 2 x 3 x 2 box: column (0,0) air 1, 1 stone x2 / water-logged slab 3; column x1 not loaded; palette entries shared by text
        let a = Area {
            x0: 0,
            x1: 1,
            y0: 0,
            y1: 2,
            z0: 0,
            z1: 1,
        };
        assert_eq!(a.cells(), 12);
        let r = encode_blocks(
            &a,
            |x, y, z| match (x, z) {
                (1, _) => None,
                (0, 0) => Some([1, 2, 2][y as usize]),
                _ => Some(if y == 2 { 3 } else { 4 }),
            },
            |s| match s {
                1 => "air".to_string(),
                2 => "stone".to_string(),
                3 => "oak_slab[waterlogged=true]".to_string(),
                _ => "stone".to_string(),
            },
        );
        let pal: Vec<_> = r
            .get("palette")
            .items()
            .iter()
            .map(|v| v.to_string())
            .collect();
        assert_eq!(
            pal,
            [r#""air""#, r#""stone""#, r#""oak_slab[waterlogged=true]""#]
        );
        let runs: Vec<f64> = r
            .get("runs")
            .items()
            .iter()
            .filter_map(|v| v.num())
            .collect();
        // x0 z0: air, stone, stone | x0 z1: stone, stone, slab | x1 z0: 3 unloaded | x1 z1: 3 unloaded
        assert_eq!(runs, [0.0, 1.0, 1.0, 4.0, 2.0, 1.0, -1.0, 6.0]);
        let total: f64 = runs.chunks(2).map(|c| c[1]).sum();
        assert_eq!(total as u64, a.cells());
    }

    #[test]
    fn every_method_parses_and_the_rest_is_refused() {
        let ok = [
            ("hello", r#"{"v":1,"client":"remote.js"}"#),
            ("status", "{}"),
            ("add_bot", r#"{"name":"Bot_1"}"#),
            ("remove_bot", r#"{"name":"Bot_1"}"#),
            ("bot_detail", r#"{"name":"Bot_1"}"#),
            (
                "create_construct",
                r#"{"file":"j3.litematic","placement":{"pos":{"x":1,"y":64,"z":-2},"rotation":"CLOCKWISE_90"},"bots":["Bd1","Bd2"],"name":"farm 2"}"#,
            ),
            ("job_detail", r#"{"id":"j3"}"#),
            (
                "build_from",
                r#"{"file":"j4.nbt","origin":{"x":1,"y":64,"z":-2},"bots":["Bd1","Bd2"],"name":"iron-farm","zones":2,"mode":"area","window":0,"tile":64,"dim":"overworld"}"#,
            ),
            (
                "job_detail",
                r#"{"id":"j3","build":true,"reset":true,"sinceMs":60000,"leftover":"Bd1","cells":[[1,64,-2],[-29000000,-64,29000000]],"items":true}"#,
            ),
            ("cancel_job", r#"{"id":"j3"}"#),
            ("wrap_job", r#"{"id":"j3"}"#),
            ("delete_job", r#"{"id":"j3"}"#),
            ("repair_job", r#"{"id":"j3"}"#),
            (
                "create_pit",
                r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63},"bots":["Pit1"],"start":true,"plants":true,"method":"sweep"}"#,
            ),
            ("start_job", r#"{"id":"j3"}"#),
            ("pause_job", r#"{"id":"j3"}"#),
            ("assign", r#"{"id":"j3","bots":["Bd1","Bd2"]}"#),
            ("unassign", r#"{"id":"j3","bots":["Bd1"]}"#),
            ("resume_bot", r#"{"name":"Bd1"}"#),
            (
                "run_command",
                r#"{"bots":["Bot_1"],"command":"mine","args":{"x":1,"y":2,"z":3}}"#,
            ),
            ("cancel", r#"{"name":"Bot_1","id":3}"#),
            (
                "set_settings",
                r#"{"teleport":"off","tempBlock":"pumpkin","fallGuard":false}"#,
            ),
            ("list_sites", "{}"),
            (
                "add_site",
                r#"{"site":{"name":"ci-tools","x":1,"y":2,"z":3,"purpose":"tools"}}"#,
            ),
            ("remove_site", r#"{"name":"ci-tools"}"#),
            (
                "run_script",
                r#"{"name":"Bot_1","script":{"name":"s","steps":[{"put_away":true},{"return":"ok"}]},"policy":{"freeLow":6,"keep":{"dirt":{"min":0,"max":32}}},"sites":{"reach":800,"list":[{"name":"ci-ore","x":3,"y":96,"z":-2,"purpose":"ore","tags":["ore"]}]}}"#,
            ),
            (
                "temps",
                r#"{"by":"Bot_1","area":{"x0":0,"x1":1,"y0":0,"y1":1,"z0":0,"z1":1}}"#,
            ),
            ("temps_sample", r#"{"dt":1}"#),
            ("notes", r#"{"n":10}"#),
            ("problems", "{}"),
            ("sync_placements", r#"{"bot":"Bot_1"}"#),
            (
                "sync_fetch",
                r#"{"placement":"8452b188-941f-487a-a5db-c4c2a9cbf322"}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"sm-1.litematic","pos":{"x":1,"y":64,"z":-2},"mirror":"FRONT_BACK"}"#,
            ),
            ("block_at", r#"{"x":1,"y":-64,"z":3}"#),
            ("block_at", r#"{"x":1,"y":-64,"z":3,"dim":"nether"}"#),
            ("block_at", r#"{"x":1,"y":-64,"z":3,"bot":"Bot_1"}"#),
            (
                "blocks",
                r#"{"x0":0,"x1":15,"y0":-64,"y1":319,"z0":0,"z1":15}"#,
            ),
            (
                "blocks",
                r#"{"x0":-5,"x1":5,"y0":0,"y1":10,"z0":-5,"z1":5,"dim":"end","bot":"Bot_1"}"#,
            ),
            ("metrics", "{}"),
            ("save", "{}"),
            ("restore", "{}"),
            ("stop", "{}"),
            ("clock", r#"{"until":1250}"#),
            ("clock", r#"{"until":0}"#),
            ("list_scripts", "{}"),
            (
                "put_script",
                r#"{"script":{"name":"s","steps":[{"put_away":true},{"return":"ok"}]}}"#,
            ),
            ("delete_script", r#"{"name":"s"}"#),
            (
                "start_routine",
                r#"{"name":"Bot_1","script":"s","pauseMs":1000}"#,
            ),
        ];
        for (m, a) in ok {
            let r = parse(&req(m, a));
            assert!(r.is_ok(), "{m}: {r:?}");
            assert_eq!(r.map(|r| r.id).ok(), Some(7));
        }
        for (m, _) in NOT_PORTED {
            assert!(
                matches!(
                    parse(&req(m, "{}")),
                    Ok(Request {
                        m: Method::NotPorted { .. },
                        ..
                    })
                ),
                "{m}"
            );
        }
        // (block_at is listed three times and blocks twice above: the extra forms carry `dim` / `bot`; clock twice: a grant and its withdrawal; job_detail twice: with build)
        assert_eq!(ok.len() - 5 + NOT_PORTED.len(), METHODS.len());
        let bad = [
            (
                "create_pit",
                r#"{"box":{"x0":0.5,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63}}"#,
            ),
            (
                "create_pit",
                r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63},"method":"dig"}"#,
            ),
            (
                "create_pit",
                r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63},"lanes":33}"#,
            ),
            (
                "create_pit",
                r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63,"y":1}}"#,
            ),
            (
                "create_construct",
                r#"{"file":"../state.json.litematic","placement":{"pos":{"x":1,"y":64,"z":-2}},"bots":["Bd1"]}"#,
            ),
            (
                "create_construct",
                r#"{"file":"a/b.litematic","placement":{"pos":{"x":1,"y":64,"z":-2}},"bots":["Bd1"]}"#,
            ),
            (
                "create_construct",
                r#"{"file":"j.litematic","placement":{"pos":{"x":1.5,"y":64,"z":-2}},"bots":["Bd1"]}"#,
            ),
            (
                "create_construct",
                r#"{"file":"j.litematic","placement":{"pos":{"x":1,"y":64,"z":-2},"rotation":"SIDEWAYS"},"bots":["Bd1"]}"#,
            ),
            (
                "create_construct",
                r#"{"file":"j.litematic","placement":{"pos":{"x":1,"y":64,"z":-2}},"bots":[]}"#,
            ),
            (
                "create_construct",
                r#"{"file":"j.litematic","placement":{"pos":{"x":1,"y":64,"z":-2}},"bots":["Bd1"],"bytes":"AAAA"}"#,
            ),
            ("job_detail", r#"{"id":"j/../x"}"#),
            ("job_detail", r#"{"id":"j3","reset":true}"#),
            ("job_detail", r#"{"id":"j3","build":true,"cells":[[1,2]]}"#),
            (
                "job_detail",
                r#"{"id":"j3","build":true,"leftover":"../x"}"#,
            ),
            ("job_detail", r#"{"id":"j3","build":true,"sinceMs":-1}"#),
            ("add_bot", r#"{"name":"x"}"#),
            ("add_bot", r#"{"name":"Bot1","host":"evil:25565"}"#),
            ("run_command", r#"{"bots":["Bot1"],"command":"rm"}"#),
            ("run_command", r#"{"bots":[],"command":"mine"}"#),
            ("run_command", r#"{"bots":"some","command":"mine"}"#),
            (
                "run_command",
                r#"{"bots":["Bot1"],"command":"mine","args":[1]}"#,
            ),
            ("set_settings", r#"{"teleport":"anywhere"}"#),
            ("set_settings", r#"{"shell":"true"}"#),
            ("set_settings", r#"{"reachChunks":1000}"#),
            ("set_settings", r#"{"toolPolicy":{"wood":"keep"}}"#),
            ("add_site", r#"{"site":{"name":"a","cmd":"x"}}"#),
            (
                "run_script",
                r#"{"name":"Bot_1","script":{"name":"s","steps":[{"rm":1}]}}"#,
            ),
            ("run_script", r#"{"name":"Bot_1","script":[1]}"#),
            (
                "run_script",
                r#"{"name":"Bot_1","script":{"name":"s","steps":[{"return":"ok"}]},"policy":{"shell":1}}"#,
            ),
            (
                "run_script",
                r#"{"name":"Bot_1","script":{"name":"s","steps":[{"return":"ok"}]},"sites":{"list":[{"name":"a","cmd":"x"}]}}"#,
            ),
            ("block_at", r#"{"x":1.5,"y":0,"z":0}"#),
            ("block_at", r#"{"x":1,"y":99999,"z":0}"#),
            ("block_at", r#"{"x":1,"y":1,"z":0,"dim":"mars"}"#),
            ("block_at", r#"{"x":1,"y":1,"z":0,"bot":"x y"}"#),
            (
                "blocks",
                r#"{"x0":0,"x1":1,"y0":0,"y1":1,"z0":0,"z1":1,"bot":7}"#,
            ),
            ("blocks", r#"{"x0":0,"x1":15,"y0":0,"y1":10}"#),
            ("blocks", r#"{"x0":5,"x1":4,"y0":0,"y1":10,"z0":0,"z1":1}"#),
            (
                "blocks",
                r#"{"x0":0,"x1":99,"y0":0,"y1":99,"z0":0,"z1":99}"#,
            ),
            (
                "blocks",
                r#"{"x0":0,"x1":1,"y0":0,"y1":1,"z0":0,"z1":1,"cmd":1}"#,
            ),
            ("temps_sample", r#"{"dt":-1}"#),
            ("notes", r#"{"n":100000}"#),
            ("status", r#"{"x":1}"#),
            ("cancel", r#"{"name":"Bot1","id":0}"#),
            ("clock", r#"{"until":-1}"#),
            ("clock", r#"{"until":"soon"}"#),
            ("clock", r#"{"until":1e14}"#),
            ("clock", r#"{"until":5,"pace":"max"}"#),
            ("clock", "{}"),
        ];
        for (m, a) in bad {
            let r = parse(&req(m, a));
            assert!(
                matches!(&r, Err((7, e)) if e.code == "invalid"),
                "{m} {a}: {r:?}"
            );
        }
    }

    #[test]
    fn the_envelope_is_closed() {
        let cases = [
            (r#"{"v":1,"m":"status"}"#, 0, "bad_request"),
            (r#"{"v":1,"id":0,"m":"status"}"#, 0, "bad_request"),
            (r#"{"v":1,"id":1.5,"m":"status"}"#, 0, "bad_request"),
            (r#"{"v":2,"id":3,"m":"status"}"#, 3, "version"),
            (r#"{"id":3,"m":"status"}"#, 3, "version"),
            (r#"{"v":1,"id":3,"m":"exec"}"#, 3, "bad_request"),
            (r#"{"v":1,"id":3,"m":"status","x":1}"#, 3, "bad_request"),
            (r#"[1,2]"#, 0, "bad_request"),
            ("", 0, "bad_request"),
            ("{", 0, "bad_request"),
        ];
        for (l, id, code) in cases {
            match parse(l) {
                Err((i, e)) => assert!(i == id && e.code == code, "{l}: {i} {e:?}"),
                Ok(r) => panic!("{l}: accepted {r:?}"),
            }
        }
        let long = format!(
            r#"{{"v":1,"id":1,"m":"status","a":{{"p":"{}"}}}}"#,
            "x".repeat(MAX_LINE)
        );
        assert!(parse(&long).is_err());
        let big = format!(
            r#"{{"v":1,"id":1,"m":"run_command","a":{{"bots":"all","command":"mine","args":{{"p":"{}"}}}}}}"#,
            "x".repeat(MAX_ARGS)
        );
        assert!(matches!(parse(&big), Err((1, e)) if e.code == "invalid"));
    }

    #[test]
    fn wire_forms() {
        assert_eq!(answer(5, Json::Null), r#"{"id":5,"ok":true,"r":null}"#);
        let e = Error::new("not_ported", "x".repeat(400));
        assert_eq!(e.status, 501);
        assert_eq!(e.msg.len(), 300);
        assert!(refuse(5, &e).starts_with(r#"{"id":5,"ok":false,"err":{"code":"not_ported""#));
        assert_eq!(event("note", j::s("a")), r#"{"ev":"note","d":"a"}"#);
        for c in CODES {
            assert!(Error::new(c, "m").status >= 400);
        }
    }
}
