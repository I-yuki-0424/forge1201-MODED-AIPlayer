//! The Litematica page on the Rust host (unit a3a; docs/proposed/bot-rust/unit-a3a.md): the shared Syncmatica placements as a bot sees them,
//! their files downloaded through a bot's Syncmatica client (hash checked) into the data dir, and the preview of a placement (the plan's count,
//! materials, unsupported blocks; service/litematic.js `litematicPreview`). The construct job itself is construct.rs (`create_construct`), which
//! the console calls with the file this module stored (service/jobs.js `createBuildFromPlacement`, remote.js).
//!
//! Every served bot gets a Syncmatica client on `syncmatica:main` (fabric_bot.js attaches one unless SYNCMATICA=0): [`SyncBox`] holds it,
//! the payloads the service wants sent (a `request_download`) and the downloads' outcomes. The bot's brain is wrapped ([`SyncBrain`]): after
//! each of its ticks the outbox is written on the bot's connection and the client's events are taken (a download done or failed), so the
//! service thread never touches a connection. A download is asked for and polled (`sync_fetch` answers `pending` until it is there): a slow
//! one never blocks the control socket. The file is stored as `jobs/sm-<hash>.litematic` (content addressed: a second fetch of the same file
//! is answered from the disk).

use super::proto::{litematic_name_ok, Error, COORD};
use super::{lock, Service};
use crate::bot::{At, Bot};
use crate::host::sched::Brain;
use crate::net::syncmatica::{hash_of, Event, Placement, Syncmatica, SyncmaticaChannel};
use crate::net::syncmatica::{CHANNEL, MIRRORS, ROTATIONS};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::builder::cells::Abs;
use crate::work::builder::plan;
use crate::work::jobs::{blueprint, litematic};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How long a download may take (syncmatica.js: 60 s).
pub const FETCH_MS: u64 = 60_000;
/// The largest file the preview reads (as construct.rs / builder.rs).
pub const MAX_FILE: u64 = 32 * 1024 * 1024;

/// A download as the service sees it.
#[derive(Debug)]
pub enum Fetch {
    /// asked at (`sched::now_real` ms: game time under `aipbot sim serve`)
    Pending(f64),
    Done(Vec<u8>),
    Failed(String),
}

/// One bot's Syncmatica client, its outbox and its downloads (module doc).
#[derive(Default)]
pub struct SyncBox {
    pub client: Arc<Mutex<Syncmatica>>,
    outbox: Mutex<Vec<Vec<u8>>>,
    fetches: Mutex<HashMap<String, Fetch>>,
}

impl SyncBox {
    /// The channel handler of a connection (net::Channels).
    pub fn channel(&self) -> Box<dyn crate::net::Channel> {
        Box::new(SyncmaticaChannel(self.client.clone()))
    }

    /// After a tick: the outbox written through `send`, the client's events taken (downloads done or failed; the rest dropped), the
    /// downloads older than [`FETCH_MS`] expired.
    pub fn pump(&self, send: &mut dyn FnMut(&[u8])) {
        for p in std::mem::take(&mut *lock(&self.outbox)) {
            send(&p);
        }
        let mut c = lock(&self.client);
        let mut f = lock(&self.fetches);
        let late: Vec<String> = f
            .iter()
            .filter(|(_, v)| {
                matches!(v, Fetch::Pending(t) if crate::host::sched::now_real() - *t > FETCH_MS as f64)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for id in late {
            c.expire_download(&id);
            if matches!(f.get(&id), Some(Fetch::Pending(_))) {
                f.insert(
                    id.clone(),
                    Fetch::Failed(format!("download of {id} timed out")),
                );
            }
        }
        for e in std::mem::take(&mut c.events) {
            match e {
                Event::Downloaded { id, file } => {
                    f.insert(id, Fetch::Done(file));
                }
                Event::DownloadFailed { id, why } => {
                    f.insert(id, Fetch::Failed(why));
                }
                _ => {}
            }
        }
    }

    /// Starts a download of `id` or reports where it stands (Some: done or failed, the entry taken; None: pending).
    pub fn fetch(&self, id: &str) -> Result<Option<Result<Vec<u8>, String>>, Error> {
        let mut f = lock(&self.fetches);
        match f.remove(id) {
            Some(Fetch::Done(b)) => return Ok(Some(Ok(b))),
            Some(Fetch::Failed(w)) => return Ok(Some(Err(w))),
            Some(p @ Fetch::Pending(_)) => {
                f.insert(id.to_string(), p);
                return Ok(None);
            }
            None => {}
        }
        let payload = lock(&self.client)
            .fetch(id)
            .map_err(|e| Error::new("not_found", e))?;
        if let Some(p) = payload {
            lock(&self.outbox).push(p);
        }
        f.insert(
            id.to_string(),
            Fetch::Pending(crate::host::sched::now_real()),
        );
        Ok(None)
    }

    pub fn ready(&self) -> bool {
        lock(&self.client).ready
    }
}

/// The served bots' Syncmatica boxes by bot name (a fresh one per connection).
#[derive(Default)]
pub struct Syncs(Mutex<HashMap<String, Arc<SyncBox>>>);
impl Syncs {
    pub fn fresh(&self, name: &str) -> Arc<SyncBox> {
        let b = Arc::new(SyncBox::default());
        lock(&self.0).insert(name.to_string(), b.clone());
        b
    }
    pub fn get(&self, name: &str) -> Option<Arc<SyncBox>> {
        lock(&self.0).get(name).cloned()
    }
}

/// Whether the bots get a Syncmatica client (fabric_bot.js: unless SYNCMATICA=0).
pub fn enabled() -> bool {
    std::env::var("SYNCMATICA").map_or(true, |v| v != "0")
}

/// A brain that pumps its bot's [`SyncBox`] after each tick.
pub struct SyncBrain<B: Brain> {
    pub inner: B,
    pub sb: Arc<SyncBox>,
}
impl<B: Brain> Brain for SyncBrain<B> {
    fn tick(&mut self, bot: &mut Bot, at: At, ticked: bool) -> bool {
        let leave = self.inner.tick(bot, at, ticked);
        if !leave {
            if let Some(c) = bot.session.conn() {
                self.sb.pump(&mut |d| {
                    let _ = c.send_out(crate::proto::Out::CustomPayload {
                        state: crate::proto::State::Play,
                        channel: CHANNEL,
                        data: d,
                    });
                });
            }
        }
        leave
    }
    fn after(&mut self, bot: &mut Bot, at: At, ticked: bool) {
        self.inner.after(bot, at, ticked)
    }
}

// ---- the protocol --------------------------------------------------------------------------------------------------------------------

/// The checked arguments of the three methods.
#[derive(Clone, Debug, PartialEq)]
pub enum Req {
    /// jobs.js `syncPlacements(bot)`
    Placements { bot: Option<String> },
    /// a placement's file into the data dir (`pending` until it is there)
    Fetch {
        placement: String,
        bot: Option<String>,
    },
    /// litematic.js `litematicPreview`'s plan over a stored file
    Preview {
        file: String,
        pos: [i32; 3],
        rotation: String,
        mirror: String,
        sub_regions: usize,
        origin: Option<[i32; 3]>,
    },
}

pub const METHODS: [&str; 3] = ["sync_placements", "sync_fetch", "litematic_preview"];

fn obj<'a>(a: &'a Json, keys: &[&str]) -> Result<&'a [(String, Json)], Error> {
    let o = match a {
        Json::Null => return Ok(&[]),
        Json::Obj(o) => o.as_slice(),
        _ => return Err(Error::invalid("arguments: an object")),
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
fn bot_arg(v: &Json) -> Result<Option<String>, Error> {
    match v {
        Json::Null => Ok(None),
        Json::Str(s) if super::proto::bot_name_ok(s) => Ok(Some(s.clone())),
        _ => Err(Error::invalid("bot: 3-16 letters, digits or _")),
    }
}
/// A Syncmatica placement id: a UUID.
pub fn uuid_ok(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn coord(v: &Json, what: &str, lo: i64, hi: i64) -> Result<i32, Error> {
    match v {
        Json::Num(x) if x.fract() == 0.0 && *x >= lo as f64 && *x <= hi as f64 => Ok(*x as i32),
        _ => Err(Error::invalid(format!("{what}: an integer {lo}..{hi}"))),
    }
}
fn cell(v: &Json, what: &str) -> Result<[i32; 3], Error> {
    let o = obj(v, &["x", "y", "z"]).map_err(|_| Error::invalid(format!("{what}: {{x, y, z}}")))?;
    Ok([
        coord(get(o, "x"), &format!("{what}.x"), -COORD, COORD)?,
        coord(get(o, "y"), &format!("{what}.y"), -4096, 4096)?,
        coord(get(o, "z"), &format!("{what}.z"), -COORD, COORD)?,
    ])
}
fn one_of(v: &Json, list: &[&str], what: &str) -> Result<String, Error> {
    match v {
        Json::Null => Ok("NONE".into()),
        Json::Str(s) if list.contains(&s.as_str()) => Ok(s.clone()),
        _ => Err(Error::invalid(format!(
            "{what}: one of {}",
            list.join(", ")
        ))),
    }
}

/// Parses the arguments of one of [`METHODS`] (closed: names by pattern, numbers by range).
pub fn parse(m: &str, a: &Json) -> Result<Req, Error> {
    Ok(match m {
        "sync_placements" => Req::Placements {
            bot: bot_arg(get(obj(a, &["bot"])?, "bot"))?,
        },
        "sync_fetch" => {
            let o = obj(a, &["placement", "bot"])?;
            let placement = match get(o, "placement").str() {
                Some(s) if uuid_ok(s) => s.to_string(),
                _ => {
                    return Err(Error::invalid(
                        "placement: a Syncmatica placement id (a UUID)",
                    ))
                }
            };
            Req::Fetch {
                placement,
                bot: bot_arg(get(o, "bot"))?,
            }
        }
        "litematic_preview" => {
            let o = obj(
                a,
                &["file", "pos", "rotation", "mirror", "subRegions", "origin"],
            )?;
            let file = match get(o, "file").str() {
                Some(s) if litematic_name_ok(s) => s.to_string(),
                _ => return Err(Error::invalid("file: a .litematic of the data dir's jobs/")),
            };
            let sub_regions = match get(o, "subRegions") {
                Json::Null => 0,
                v => coord(v, "subRegions", 0, 10_000)? as usize,
            };
            let origin = match get(o, "origin") {
                Json::Null => None,
                v => Some(cell(v, "origin")?),
            };
            Req::Preview {
                file,
                pos: cell(get(o, "pos"), "pos")?,
                rotation: one_of(get(o, "rotation"), &ROTATIONS, "rotation")?,
                mirror: one_of(get(o, "mirror"), &MIRRORS, "mirror")?,
                sub_regions,
                origin,
            }
        }
        _ => return Err(Error::invalid("not a litematica method")),
    })
}

// ---- the answers ---------------------------------------------------------------------------------------------------------------------

fn opt_s(v: &Option<String>) -> Json {
    v.as_deref().map_or(Json::Null, j::s)
}
fn opt_i(v: Option<i32>) -> Json {
    v.map_or(Json::Null, |x| j::i(x.into()))
}

/// jobs.js `syncPlacements`' row of one placement.
pub fn placement_row(p: &Placement) -> Json {
    j::o(vec![
        ("id", j::s(&p.id)),
        ("name", opt_s(&p.name)),
        ("fileName", j::s(&p.file_name)),
        ("owner", opt_s(&p.owner_name)),
        ("lastModifiedBy", opt_s(&p.last_modified_name)),
        ("pos", j::cell([p.pos.0, p.pos.1, p.pos.2])),
        ("dimension", j::s(&p.dimension)),
        ("rotation", j::s(&p.rotation)),
        ("mirror", j::s(&p.mirror)),
        ("subRegions", j::i(p.sub_regions.len() as i64)),
        ("hash", j::s(&p.hash)),
        ("litematicVersion", opt_i(p.litematic_version)),
        ("dataVersion", opt_i(p.data_version)),
    ])
}

/// The stored file of a placement: content addressed by its hash.
pub fn file_for(hash: &str) -> Option<String> {
    let f = format!("sm-{}.litematic", hash.to_ascii_lowercase());
    (uuid_ok(hash) && litematic_name_ok(&f)).then_some(f)
}

/// The preview of a placed file: { size, origin, count, materials, unsupported, skipped, ignoredSubRegions } (litematic.js
/// `litematicPreview` without its name and dim, which the caller has from the placement list).
pub fn preview(buf: &[u8], pl: &litematic::Placement, at: Option<[i32; 3]>) -> Result<Json, Error> {
    let parsed = litematic::parse(buf)
        .map_err(|e| Error::invalid(format!("not a usable litematic: {e}")))?;
    let (bp, placed, ignored) = litematic::place(&parsed, pl, false)
        .map_err(|e| Error::invalid(format!("not a usable litematic: {e}")))?;
    let origin = at.unwrap_or(placed);
    let cells: Vec<Abs> = blueprint::cells(&bp)
        .into_iter()
        .map(|c| Abs {
            p: [c.x, c.y, c.z],
            block: c.block,
            props: c.props,
        })
        .collect();
    let po = plan::Opts {
        zones: 1.0,
        weights: crate::work::builder::policy::from_env(std::path::Path::new(".")),
        ..plan::Opts::default()
    };
    let p = plan::plan_build(&cells, origin, &po).map_err(Error::invalid)?;
    Ok(j::o(vec![
        ("size", j::arr3(bp.size)),
        ("origin", j::cell(origin)),
        ("count", j::i(p.count as i64)),
        (
            "materials",
            Json::Obj(
                p.materials
                    .iter()
                    .map(|(k, v)| (k.clone(), j::n(*v)))
                    .collect(),
            ),
        ),
        (
            "unsupported",
            j::a(p.unsupported.iter().map(|s| j::s(s)).collect()),
        ),
        (
            "skipped",
            j::o(vec![
                ("flow", j::i(p.skipped.flow as i64)),
                ("derived", j::i(p.skipped.derived as i64)),
                ("unbuildable", j::i(p.skipped.unbuildable as i64)),
            ]),
        ),
        ("ignoredSubRegions", j::i(ignored as i64)),
    ]))
}

const NO_LIST: &str = "no Syncmatica list on that bot (Fabric mode and a server with the Syncmatica mod; the list arrives when the bot joins)";

impl Service {
    /// jobs.js `_syncClient(name)`: the named bot's box, or the first online bot's (by name) whose list is there.
    fn sync_box(&self, bot: Option<&str>) -> Result<(String, Arc<SyncBox>), Error> {
        let names: Vec<String> = {
            let g = lock(&self.inner);
            let mut v: Vec<String> = g
                .bots
                .values()
                .filter(|r| r.state == "online")
                .map(|r| r.name.clone())
                .collect();
            v.sort_by(|a, b| super::by_name(a, b));
            v
        };
        let pick = |n: &str| self.syncs.get(n).filter(|b| b.ready());
        let found = match bot {
            Some(n) => pick(n).map(|b| (n.to_string(), b)),
            None => names.iter().find_map(|n| pick(n).map(|b| (n.clone(), b))),
        };
        found.ok_or_else(|| Error::new("not_found", NO_LIST))
    }

    pub(super) fn litematica(&self, r: Req) -> Result<Json, Error> {
        match r {
            Req::Placements { bot } => {
                let (_, b) = self.sync_box(bot.as_deref())?;
                let c = lock(&b.client);
                Ok(j::a(c.placements.values().map(placement_row).collect()))
            }
            Req::Fetch { placement, bot } => self.sync_fetch(&placement, bot.as_deref()),
            Req::Preview {
                file,
                pos,
                rotation,
                mirror,
                sub_regions,
                origin,
            } => {
                let p = self.cfg.data.join("jobs").join(&file);
                let meta = std::fs::metadata(&p)
                    .map_err(|_| Error::new("not_found", format!("no file jobs/{file}")))?;
                if meta.len() > MAX_FILE {
                    return Err(Error::invalid(format!(
                        "jobs/{file}: larger than {MAX_FILE} bytes"
                    )));
                }
                let buf = std::fs::read(&p)
                    .map_err(|e| Error::new("internal", format!("jobs/{file}: {e}")))?;
                let pl = litematic::Placement {
                    pos,
                    rotation,
                    mirror,
                    sub_regions,
                };
                preview(&buf, &pl, origin)
            }
        }
    }

    /// The placement's file into `jobs/sm-<hash>.litematic`: `{state: "pending"}` while it downloads, then `{state: "done", file, bot,
    /// placement}` (the row of the list). A file already there with the right hash is not downloaded again.
    fn sync_fetch(&self, id: &str, bot: Option<&str>) -> Result<Json, Error> {
        let (who, b) = self.sync_box(bot)?;
        let p = lock(&b.client)
            .placements
            .get(&id.to_string())
            .cloned()
            .ok_or_else(|| Error::new("not_found", format!("no placement {id} in the list")))?;
        let file = file_for(&p.hash)
            .ok_or_else(|| Error::invalid("the placement's hash is not a UUID"))?;
        let dir = self.cfg.data.join("jobs");
        let path = dir.join(&file);
        let done = |bytes: usize| {
            j::o(vec![
                ("state", j::s("done")),
                ("file", j::s(&file)),
                ("bytes", j::i(bytes as i64)),
                ("bot", j::s(&who)),
                ("placement", placement_row(&p)),
            ])
        };
        if let Ok(have) = std::fs::read(&path) {
            if hash_of(&have) == p.hash {
                return Ok(done(have.len()));
            }
        }
        match b.fetch(id)? {
            None => Ok(j::o(vec![("state", j::s("pending")), ("bot", j::s(&who))])),
            Some(Err(why)) => Err(Error::new(
                "unavailable",
                format!("the download failed: {why}"),
            )),
            Some(Ok(bytes)) => {
                if hash_of(&bytes) != p.hash {
                    return Err(Error::new(
                        "unavailable",
                        "the download failed: the file's hash is not the placement's",
                    ));
                }
                std::fs::create_dir_all(&dir)
                    .map_err(|e| Error::new("internal", format!("jobs/: {e}")))?;
                write_private(&path, &bytes)
                    .map_err(|e| Error::new("internal", format!("jobs/{file}: {e}")))?;
                Ok(done(bytes.len()))
            }
        }
    }
}

fn write_private(p: &std::path::Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = p.with_extension("part");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(b)?;
    drop(f);
    std::fs::rename(&tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::syncmatica::{encode, write_metadata, Writer, FEATURES};

    #[test]
    fn a3a_parse_accepts_the_three_methods() {
        let a = Json::parse(r#"{"bot":"Bot_1"}"#).unwrap();
        assert_eq!(
            parse("sync_placements", &a).unwrap(),
            Req::Placements {
                bot: Some("Bot_1".into())
            }
        );
        assert_eq!(
            parse("sync_placements", &Json::Null).unwrap(),
            Req::Placements { bot: None }
        );
        let a = Json::parse(r#"{"placement":"8452b188-941f-487a-a5db-c4c2a9cbf322"}"#).unwrap();
        assert!(matches!(
            parse("sync_fetch", &a).unwrap(),
            Req::Fetch { bot: None, .. }
        ));
        let a = Json::parse(
            r#"{"file":"sm-8452b188-941f-487a-a5db-c4c2a9cbf322.litematic","pos":{"x":1,"y":-60,"z":-3},"rotation":"CLOCKWISE_90","subRegions":2,"origin":{"x":0,"y":64,"z":0}}"#,
        )
        .unwrap();
        assert_eq!(
            parse("litematic_preview", &a).unwrap(),
            Req::Preview {
                file: "sm-8452b188-941f-487a-a5db-c4c2a9cbf322.litematic".into(),
                pos: [1, -60, -3],
                rotation: "CLOCKWISE_90".into(),
                mirror: "NONE".into(),
                sub_regions: 2,
                origin: Some([0, 64, 0]),
            }
        );
    }

    #[test]
    fn a3a_parse_refuses_bad_arguments() {
        let bad = [
            ("sync_placements", r#"{"bot":"x"}"#),
            ("sync_placements", r#"{"other":1}"#),
            ("sync_fetch", r#"{"placement":"../../etc/passwd"}"#),
            ("sync_fetch", r#"{}"#),
            (
                "sync_fetch",
                r#"{"placement":"8452b188-941f-487a-a5db-c4c2a9cbf32z"}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"../state.json","pos":{"x":0,"y":0,"z":0}}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"a/b.litematic","pos":{"x":0,"y":0,"z":0}}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"a.litematic","pos":{"x":0.5,"y":0,"z":0}}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"a.litematic","pos":{"x":0,"y":0,"z":99999999}}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"a.litematic","pos":{"x":0,"y":0,"z":0},"rotation":"SIDEWAYS"}"#,
            ),
            (
                "litematic_preview",
                r#"{"file":"a.litematic","pos":{"x":0,"y":0,"z":0},"subRegions":-1}"#,
            ),
            ("litematic_preview", r#"{"file":"a.litematic"}"#),
        ];
        for (m, a) in bad {
            let e = parse(m, &Json::parse(a).unwrap()).unwrap_err();
            assert_eq!(e.status, 400, "{m} {a}");
        }
    }

    #[test]
    fn a3a_wire_methods_parse_and_refuse() {
        use super::super::proto;
        let ok = proto::parse(r#"{"v":1,"id":3,"m":"sync_placements","a":{}}"#).unwrap();
        assert!(matches!(
            ok.m,
            proto::Method::Litematica(Req::Placements { bot: None })
        ));
        let ok = proto::parse(
            r#"{"v":1,"id":4,"m":"sync_fetch","a":{"placement":"8452b188-941f-487a-a5db-c4c2a9cbf322","bot":"Seia_Y"}}"#,
        )
        .unwrap();
        assert!(matches!(ok.m, proto::Method::Litematica(Req::Fetch { .. })));
        let (id, e) = proto::parse(
            r#"{"v":1,"id":5,"m":"litematic_preview","a":{"file":"/etc/x.litematic"}}"#,
        )
        .unwrap_err();
        assert_eq!((id, e.status), (5, 400));
    }

    #[test]
    fn a3a_file_names_stay_in_jobs() {
        assert_eq!(
            file_for("8452B188-941F-487A-A5DB-C4C2A9CBF322").as_deref(),
            Some("sm-8452b188-941f-487a-a5db-c4c2a9cbf322.litematic")
        );
        assert_eq!(file_for("../x"), None);
        assert_eq!(file_for(""), None);
        assert!(uuid_ok("8452b188-941f-487a-a5db-c4c2a9cbf322"));
        assert!(!uuid_ok("8452b188x941f-487a-a5db-c4c2a9cbf322"));
    }

    fn placement(id: &str, hash: &str) -> Placement {
        Placement {
            id: id.into(),
            file_name: "farm.litematic".into(),
            hash: hash.into(),
            name: Some("farm".into()),
            owner: Some("8452b188-941f-487a-a5db-c4c2a9cbf322".into()),
            owner_name: Some("Seia_Y".into()),
            last_modified_by: Some("8452b188-941f-487a-a5db-c4c2a9cbf322".into()),
            last_modified_name: Some("Seia_Y".into()),
            litematic_version: Some(7),
            data_version: Some(3955),
            pos: (10, 64, -5),
            dimension: "minecraft:overworld".into(),
            rotation: "NONE".into(),
            mirror: "NONE".into(),
            sub_regions: Vec::new(),
        }
    }

    #[test]
    fn a3a_placement_row_has_the_js_shape() {
        let r = placement_row(&placement("8452b188-941f-487a-a5db-c4c2a9cbf322", "x"));
        assert_eq!(r.get("pos").get("z").num(), Some(-5.0));
        assert_eq!(r.get("owner").str(), Some("Seia_Y"));
        assert_eq!(r.get("lastModifiedBy").str(), Some("Seia_Y"));
        assert_eq!(r.get("subRegions").num(), Some(0.0));
        assert_eq!(r.get("fileName").str(), Some("farm.litematic"));
        assert_eq!(r.get("litematicVersion").num(), Some(7.0));
    }

    /// The download round trip through the box: fetch -> request_download in the outbox -> the server's chunks -> pump -> done.
    #[test]
    fn a3a_fetch_round_trip_through_the_box() {
        let file = b"not really a litematic, but bytes".to_vec();
        let hash = hash_of(&file);
        let id = "8452b188-941f-487a-a5db-c4c2a9cbf322";
        let sb = SyncBox::default();
        {
            let mut c = lock(&sb.client);
            c.ready = true;
            c.placements.set(id.to_string(), placement(id, &hash));
        }
        assert!(sb.ready());
        assert!(matches!(sb.fetch(id), Ok(None)));
        // a second ask while it runs: still pending, no second request
        assert!(matches!(sb.fetch(id), Ok(None)));
        let mut sent = Vec::new();
        sb.pump(&mut |d| sent.push(d.to_vec()));
        assert_eq!(sent.len(), 1);
        assert_eq!(
            crate::net::syncmatica::decode(&sent[0]).unwrap().0,
            Some("request_download")
        );
        // the server sends the file in one chunk, then finished_litematic
        let mut out = Vec::new();
        let send = encode(
            "send_litematic",
            &Writer::default()
                .uuid(Some(id))
                .int(file.len() as i32)
                .bytes(&file)
                .done(),
        )
        .unwrap();
        let fin = encode(
            "finished_litematic",
            &Writer::default().uuid(Some(id)).done(),
        )
        .unwrap();
        {
            let mut c = lock(&sb.client);
            c.receive(&send, &mut |b| out.push(b.to_vec()));
            c.receive(&fin, &mut |b| out.push(b.to_vec()));
        }
        sb.pump(&mut |_| {});
        match sb.fetch(id) {
            Ok(Some(Ok(b))) => assert_eq!(b, file),
            other => panic!("not done: {other:?}"),
        }
        // the entry is taken: the next ask starts a new download
        assert!(matches!(sb.fetch(id), Ok(None)));
        // an unknown placement is refused
        assert_eq!(
            sb.fetch("00000000-0000-0000-0000-000000000000")
                .unwrap_err()
                .status,
            404
        );
        let _ = write_metadata(&placement(id, &hash), &FEATURES);
    }

    #[test]
    fn a3a_preview_of_a_small_litematic() {
        let buf = include_bytes!("../../../tests/fixtures/litematic/sorter-cell.litematic");
        let pl = litematic::Placement {
            pos: [100, 64, -20],
            rotation: "CLOCKWISE_90".into(),
            mirror: "NONE".into(),
            sub_regions: 1,
        };
        let v = preview(buf, &pl, None).unwrap();
        let (_, placed, _) = litematic::place(&litematic::parse(buf).unwrap(), &pl, false).unwrap();
        assert_eq!(v.get("origin").get("x").num(), Some(placed[0].into()));
        let count = v.get("count").num().unwrap();
        assert!(count > 0.0);
        let Json::Obj(m) = v.get("materials") else {
            panic!("materials")
        };
        assert!(!m.is_empty());
        assert_eq!(v.get("ignoredSubRegions").num(), Some(1.0));
        assert!(v.get("skipped").get("flow").num().is_some());
        // `origin` moves the box corner: the same plan elsewhere
        let w = preview(buf, &pl, Some([0, 70, 0])).unwrap();
        assert_eq!(w.get("origin").get("y").num(), Some(70.0));
        assert_eq!(w.get("count").num(), Some(count));
        assert_eq!(w.get("size"), v.get("size"));
        // bytes that are not a litematic are refused, never a panic
        let e = preview(b"garbage", &pl, None).unwrap_err();
        assert_eq!(e.status, 400);
        assert!(e.msg.starts_with("not a usable litematic"), "{}", e.msg);
    }
}
