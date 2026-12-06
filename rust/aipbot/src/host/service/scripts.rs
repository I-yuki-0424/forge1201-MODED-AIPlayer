//! The operator's stored scripts and routines on the host (unit a3d; service/library.js `listScripts`, `putScript`, `deleteScript`,
//! `startRoutine`; script.js `runLoop`). A stored script is the same JSON `{name, steps}` the work layer runs (script.js `validate`,
//! [`crate::work::bot::script::validate`]): the built-in ones (script.js BUILT_IN, `pit_scripts.json`) and the operator's own, one file
//! `<data>/scripts/<name>.json` each (the JS service's layout, so a console switched between runtimes keeps its scripts). The store is
//! read from the directory on every call (a handful of small files; no state to keep in step).
//!
//! The protocol's methods (closed arguments, [`parse`]): `list_scripts {}`, `put_script {script}`, `delete_script {name}`,
//! `start_routine {name, script, pauseMs?}` (name = the bot, script = a stored script's name). `runScript(bot, scriptName)` needs no method
//! of its own: remote.js reads the stored script with `list_scripts` and sends it with `run_script`, as a test harness does.
//!
//! A routine runs the script over and over on the bot's work env (as a job's run of the bot, [`Kind::Job`]) until Stop / cancel, or the
//! same failure ends five rounds in a row (`gave_up`); between rounds it waits `pauseMs`, doubled per failure up to 16 times. Its
//! progress is in the bot view (`script`, `routine`), its end is a `script` event and a note, as library.js does.

use super::brain::{JobMake, JobRun, Kind, Order};
use super::proto::{bot_name_ok, Error, MAX_SCRIPT};
use super::{lock, wall, Service};
use crate::proto::json::Json;
use crate::skills::runner::{j, Cancel};
use crate::skills::Outcome;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The built-in scripts (script.js BUILT_IN), in their order.
const BUILT_IN: &str = include_str!("../../work/jobs/pit_scripts.json");
/// The most script files read from the directory (more are ignored).
pub const MAX_FILES: usize = 512;
/// The longest script file read (bytes).
pub const MAX_FILE: u64 = 4 * MAX_SCRIPT as u64;
/// script.js runLoop's `stopAfterFails`.
pub const STOP_AFTER_FAILS: u32 = 5;
/// library.js startRoutine's `pauseMs` bounds and default.
pub const PAUSE_MIN: u64 = 500;
pub const PAUSE_MAX: u64 = 60000;
pub const PAUSE_DEFAULT: u64 = 2000;

/// A script name (script.js validate: `a-z 0-9 _ -`, first a letter or digit, at most 32): also the file's name, so never a path.
pub fn name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// A checked request of the script store.
#[derive(Clone, Debug, PartialEq)]
pub enum Req {
    List,
    /// a validated script `{name, steps}`
    Put(Json),
    Delete(String),
    Routine {
        bot: String,
        script: String,
        pause_ms: u64,
    },
}

fn args<'a>(a: &'a Json, keys: &[&str]) -> Result<&'a [(String, Json)], Error> {
    let o: &[(String, Json)] = match a {
        Json::Null => &[],
        Json::Obj(o) => o,
        _ => return Err(Error::new("bad_request", "a: an object")),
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

fn arg<'a>(o: &'a [(String, Json)], k: &str) -> &'a Json {
    static NULL: Json = Json::Null;
    o.iter()
        .rev()
        .find(|(n, _)| n == k)
        .map_or(&NULL, |(_, v)| v)
}

/// The protocol's arguments of `list_scripts`, `put_script`, `delete_script`, `start_routine` (closed; pure).
pub fn parse(m: &str, a: &Json) -> Result<Req, Error> {
    match m {
        "list_scripts" => {
            args(a, &[])?;
            Ok(Req::List)
        }
        "put_script" => {
            let o = args(a, &["script"])?;
            let sc = arg(o, "script");
            if !matches!(sc, Json::Obj(_)) {
                return Err(Error::invalid("script: an object"));
            }
            if sc.to_string().len() > MAX_SCRIPT {
                return Err(Error::invalid("script: too large"));
            }
            crate::work::bot::script::validate(sc)
                .map(Req::Put)
                .map_err(|e| Error::invalid(e.chars().take(200).collect::<String>()))
        }
        "delete_script" => {
            let o = args(a, &["name"])?;
            match arg(o, "name").str() {
                Some(n) if name_ok(n) => Ok(Req::Delete(n.to_string())),
                _ => Err(Error::invalid("name: a script name (a-z 0-9 _ -, max 32)")),
            }
        }
        "start_routine" => {
            let o = args(a, &["name", "script", "pauseMs"])?;
            let bot = match arg(o, "name").str() {
                Some(s) if bot_name_ok(s) => s.to_string(),
                _ => return Err(Error::invalid("name: a bot name")),
            };
            let script = match arg(o, "script").str() {
                Some(s) if name_ok(s) => s.to_string(),
                _ => return Err(Error::invalid("script: a script name")),
            };
            let pause_ms = match arg(o, "pauseMs") {
                Json::Null => PAUSE_DEFAULT,
                Json::Num(v)
                    if v.fract() == 0.0 && *v >= PAUSE_MIN as f64 && *v <= PAUSE_MAX as f64 =>
                {
                    *v as u64
                }
                _ => return Err(Error::invalid("pauseMs: 500..60000")),
            };
            Ok(Req::Routine {
                bot,
                script,
                pause_ms,
            })
        }
        _ => Err(Error::new("bad_request", "not a script method")),
    }
}

// ---- the store -------------------------------------------------------------------------------------------------------------------------

/// One script of the library: its name, the script, whether it is the built-in one, the file it came from (the operator's).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub script: Json,
    pub built_in: bool,
    pub file: Option<PathBuf>,
}

/// The directory of the operator's scripts.
pub fn dir(data: &Path) -> PathBuf {
    data.join("scripts")
}

/// The built-in scripts, validated, in script.js BUILT_IN's order.
pub fn built_ins() -> Vec<(String, Json)> {
    let Ok(Json::Obj(all)) = Json::parse(BUILT_IN) else {
        return Vec::new();
    };
    all.iter()
        .filter_map(|(n, sc)| {
            crate::work::bot::script::validate(sc)
                .ok()
                .map(|v| (n.clone(), v))
        })
        .collect()
}

pub fn is_built_in(name: &str) -> bool {
    built_ins().iter().any(|(n, _)| n == name)
}

/// library.js `_loadScripts` over `new Map(BUILT_IN)`: the built-in ones, then every valid `<dir>/*.json` (in file-name order) by its
/// script's name (a file may stand in for a built-in name: then that one is not `builtIn`). Bad files are skipped, each with a warning.
pub fn load(data: &Path) -> (Vec<Entry>, Vec<String>) {
    let mut out: Vec<Entry> = built_ins()
        .into_iter()
        .map(|(name, script)| Entry {
            name,
            script,
            built_in: true,
            file: None,
        })
        .collect();
    let mut warn = Vec::new();
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir(data)) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "json")
                    && p.file_name()
                        .and_then(|f| f.to_str())
                        .is_some_and(|f| !f.starts_with('.'))
            })
            .take(MAX_FILES)
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort();
    for p in files {
        let f = p
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("?")
            .to_string();
        let read = std::fs::symlink_metadata(&p)
            .map_err(|e| e.to_string())
            .and_then(|m| {
                if !m.is_file() {
                    Err("not a plain file".to_string())
                } else if m.len() > MAX_FILE {
                    Err("too large".to_string())
                } else {
                    std::fs::read_to_string(&p).map_err(|e| e.to_string())
                }
            })
            .and_then(|t| Json::parse(&t).map_err(|_| "not JSON".to_string()))
            .and_then(|v| crate::work::bot::script::validate(&v));
        match read {
            Ok(sc) => {
                let name = sc.get("name").str().unwrap_or("").to_string();
                let e = Entry {
                    name: name.clone(),
                    script: sc,
                    built_in: false,
                    file: Some(p.clone()),
                };
                match out.iter_mut().find(|x| x.name == name) {
                    Some(x) => *x = e,
                    None => out.push(e),
                }
            }
            Err(e) => warn.push(format!(
                "script {f}: {}",
                e.chars().take(120).collect::<String>()
            )),
        }
    }
    (out, warn)
}

/// library.js `listScripts()`: `[{name, builtIn, steps}]`.
pub fn list(data: &Path) -> Json {
    j::a(
        load(data)
            .0
            .iter()
            .map(|e| {
                j::o(vec![
                    ("name", j::s(&e.name)),
                    ("builtIn", j::b(e.built_in)),
                    ("steps", e.script.get("steps").clone()),
                ])
            })
            .collect(),
    )
}

/// A stored script by name (validated).
pub fn get(data: &Path, name: &str) -> Option<Json> {
    load(data)
        .0
        .into_iter()
        .find(|e| e.name == name)
        .map(|e| e.script)
}

/// library.js `putScript(sc)`: `sc` is validated ([`parse`]); a built-in name is refused; written to `<dir>/<name>.json` (a temporary
/// file renamed over it). Answers `{name, steps}`.
pub fn put(data: &Path, sc: &Json) -> Result<Json, Error> {
    let v = crate::work::bot::script::validate(sc)
        .map_err(|e| Error::invalid(e.chars().take(200).collect::<String>()))?;
    let name = v.get("name").str().unwrap_or("").to_string();
    if !name_ok(&name) {
        return Err(Error::invalid("script name: a-z 0-9 _ - (max 32)"));
    }
    if is_built_in(&name) {
        return Err(Error::invalid(
            "a built-in script cannot be replaced: give yours another name",
        ));
    }
    let d = dir(data);
    std::fs::create_dir_all(&d).map_err(|e| Error::new("internal", format!("scripts: {e}")))?;
    let tmp = d.join(format!(".{name}.json.tmp"));
    let path = d.join(format!("{name}.json"));
    std::fs::write(&tmp, v.to_string())
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| Error::new("internal", format!("scripts: {e}")))?;
    Ok(j::o(vec![
        ("name", j::s(&name)),
        ("steps", v.get("steps").clone()),
    ]))
}

/// library.js `deleteScript(name)`: an operator's script (every file that holds it); a built-in one stays.
pub fn delete(data: &Path, name: &str) -> Result<Json, Error> {
    let (all, _) = load(data);
    let hit = all.iter().find(|e| e.name == name);
    let Some(e) = hit.filter(|_| name_ok(name) && !is_built_in(name)) else {
        return Err(Error::new(
            "not_found",
            format!(
                "no script {} (built-in scripts stay)",
                name.chars().take(32).collect::<String>()
            ),
        ));
    };
    let d = dir(data);
    let mut files: Vec<PathBuf> = vec![d.join(format!("{name}.json"))];
    if let Some(f) = &e.file {
        files.push(f.clone());
    }
    for f in files {
        // only files of the scripts directory itself
        if f.parent() == Some(d.as_path()) && f.exists() {
            std::fs::remove_file(&f)
                .map_err(|e| Error::new("internal", format!("scripts: {e}")))?;
        }
    }
    Ok(j::o(vec![("ok", j::b(true))]))
}

// ---- routines --------------------------------------------------------------------------------------------------------------------------

/// A routine's progress (library.js `rec.script.routine`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub rounds: u64,
    pub fails: u32,
    pub since: f64,
    pub last: Option<String>,
}

impl Progress {
    pub fn to_json(&self) -> Json {
        j::o(vec![
            ("rounds", j::i(self.rounds as i64)),
            ("fails", j::i(self.fails.into())),
            ("since", j::n(self.since)),
            ("last", self.last.as_deref().map_or(Json::Null, j::s)),
        ])
    }
}

/// A running routine of a bot.
#[derive(Clone)]
struct Running {
    order: u64,
    script: String,
    progress: Arc<Mutex<Progress>>,
}

/// The host's running routines, by bot.
#[derive(Default)]
pub struct Book {
    m: Mutex<BTreeMap<String, Running>>,
}

impl Book {
    fn set(&self, bot: &str, r: Running) {
        lock(&self.m).insert(bot.to_string(), r);
    }
    fn end(&self, bot: &str, order: u64) {
        let mut g = lock(&self.m);
        if g.get(bot).is_some_and(|r| r.order == order) {
            g.remove(bot);
        }
    }
    /// The routine behind the bot's running script order `order` (None: none, or a one-off script).
    fn of(&self, bot: &str, order: Option<u64>) -> Option<Running> {
        let order = order?;
        lock(&self.m).get(bot).filter(|r| r.order == order).cloned()
    }
    /// bots.js `_botView`'s `script` (the routine's script name).
    pub fn script_view(&self, bot: &str, order: Option<u64>) -> Json {
        self.of(bot, order).map_or(Json::Null, |r| j::s(&r.script))
    }
    /// bots.js `_botView`'s `routine` ({rounds, fails, since, last}).
    pub fn routine_view(&self, bot: &str, order: Option<u64>) -> Json {
        self.of(bot, order)
            .map_or(Json::Null, |r| lock(&r.progress).to_json())
    }
    /// Is the bot's running script order a routine (Stop ends a routine, never a one-off script: commands.js)?
    pub fn is_routine(&self, bot: &str, order: Option<u64>) -> bool {
        self.of(bot, order).is_some()
    }
}

/// script.js runLoop's wait after a round: `pauseMs`, times 2^fails (at most 16) after failures.
pub fn wait_ms(pause_ms: u64, fails: u32) -> u64 {
    if fails == 0 {
        pause_ms
    } else {
        pause_ms * 16u64.min(1u64 << fails.min(5))
    }
}

/// What a round's result means for the loop: Some(the loop's end) or None (go on); updates the counts (script.js runLoop).
pub fn after_round(p: &mut Progress, last: &crate::work::bot::script::Outcome) -> Option<Json> {
    if last.ended == "cancelled" {
        return Some(stopped(p, &last.log));
    }
    p.rounds += 1;
    p.fails = if last.ok { 0 } else { p.fails + 1 };
    p.last = Some(if last.ok {
        "ok".to_string()
    } else {
        last.reason
            .clone()
            .unwrap_or_else(|| last.ended.to_string())
    });
    if p.fails >= STOP_AFTER_FAILS {
        return Some(j::o(vec![
            ("ok", j::b(false)),
            ("ended", j::s("gave_up")),
            ("rounds", j::i(p.rounds as i64)),
            (
                "reason",
                j::s(
                    &last
                        .reason
                        .clone()
                        .unwrap_or_else(|| last.ended.to_string()),
                ),
            ),
            ("steps", j::i(last.steps as i64)),
            ("log", j::a(last.log.iter().map(|s| j::s(s)).collect())),
        ]));
    }
    None
}

fn stopped(p: &Progress, log: &[String]) -> Json {
    j::o(vec![
        ("ok", j::b(true)),
        ("ended", j::s("stopped")),
        ("rounds", j::i(p.rounds as i64)),
        ("steps", j::i(0)),
        ("log", j::a(log.iter().map(|s| j::s(s)).collect())),
    ])
}

impl Service {
    /// The script store's methods.
    pub(super) fn scripts_call(self: &Arc<Self>, r: Req) -> Result<Json, Error> {
        match r {
            Req::List => {
                let (_, warn) = load(&self.cfg.data);
                for w in warn {
                    self.note("warn", &w);
                }
                Ok(list(&self.cfg.data))
            }
            Req::Put(sc) => put(&self.cfg.data, &sc),
            Req::Delete(n) => delete(&self.cfg.data, &n),
            Req::Routine {
                bot,
                script,
                pause_ms,
            } => self.start_routine(&bot, &script, pause_ms),
        }
    }

    /// library.js `startRoutine(botName, scriptName, {pauseMs})`: returns at once; the progress is in the bot view.
    fn start_routine(
        self: &Arc<Self>,
        bot: &str,
        script: &str,
        pause_ms: u64,
    ) -> Result<Json, Error> {
        let Some(sc) = get(&self.cfg.data, script) else {
            return Err(Error::new(
                "not_found",
                format!("no script {}", script.chars().take(32).collect::<String>()),
            ));
        };
        let mut g = lock(&self.inner);
        let seq = g.cmd_seq + 1;
        let working = lock(&self.pits)
            .bots
            .get(bot)
            .is_some_and(|b| b.worker.is_some());
        let Some(r) = g.bots.get_mut(bot).filter(|r| r.state == "online") else {
            return Err(Error::new("not_found", format!("no online bot {bot}")));
        };
        if working || r.script.is_some() || r.cmd.as_ref().is_some_and(|c| c.status == "running") {
            return Err(Error::new("conflict", format!("bot {bot} is busy")));
        }
        let cancel = Cancel::default();
        r.script = Some((seq, cancel.clone()));
        let progress = Arc::new(Mutex::new(Progress {
            since: wall().floor(),
            ..Progress::default()
        }));
        self.routines.set(
            bot,
            Running {
                order: seq,
                script: script.to_string(),
                progress: progress.clone(),
            },
        );
        let wctx = self.pit_wctx(r);
        let svc = Arc::downgrade(self);
        let (me, sname) = (bot.to_string(), script.to_string());
        let make: JobMake = Arc::new(move |io, rules, cancel| {
            let (wctx, sc, progress, svc, me, sname) = (
                wctx.clone(),
                sc.clone(),
                progress.clone(),
                svc.clone(),
                me.clone(),
                sname.clone(),
            );
            Box::pin(async move {
                let mut env = wctx.env(io, rules, cancel.clone());
                env.sites = Some(super::pit::sites_of(&wctx.ws));
                let end = loop {
                    if cancel.is_set() {
                        break stopped(&lock(&progress), &[]);
                    }
                    let out = crate::work::bot::script::run_script(&sc, &mut env, None).await;
                    let end = after_round(&mut lock(&progress), &out);
                    if let Some(e) = end {
                        break e;
                    }
                    let wait = wait_ms(pause_ms, lock(&progress).fails) as f64;
                    let mut t = 0.0;
                    while t < wait && !cancel.is_set() {
                        let d = (wait - t).min(250.0);
                        env.sleep_ms(d).await;
                        t += d;
                    }
                };
                if let Some(s) = svc.upgrade() {
                    s.routines.end(&me, seq);
                    let ok = end.get("ok").bool() == Some(true);
                    let why = end
                        .get("reason")
                        .str()
                        .map_or(String::new(), |r| format!(" ({r})"));
                    s.note(
                        if ok { "info" } else { "warn" },
                        &format!(
                            "{me}: routine {sname} {} after {} rounds{why}",
                            end.get("ended").str().unwrap_or(""),
                            end.get("rounds").int().unwrap_or(0)
                        ),
                    );
                }
                Outcome {
                    ok: end.get("ok").bool() == Some(true),
                    reason: None,
                    detail: end,
                    ticks: 0,
                    ms: 0.0,
                    phases: Vec::new(),
                    trace: Vec::new(),
                }
            })
        });
        r.ctl.order(Order {
            id: seq,
            name: "routine".into(),
            args: Json::Null,
            routed: false,
            cancel,
            kind: Kind::Job(JobRun { make, pulse: None }),
        });
        g.cmd_seq = seq;
        Service::dirty(&mut g);
        Ok(j::o(vec![
            ("started", j::b(true)),
            ("bot", j::s(bot)),
            ("script", j::s(script)),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "a3d-scripts-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::create_dir_all(&d);
        d
    }

    fn sc(name: &str) -> Json {
        Json::parse(&format!(
            r#"{{"name":"{name}","steps":[{{"put_away":true}},{{"return":"ok"}}]}}"#
        ))
        .unwrap_or(Json::Null)
    }

    #[test]
    fn a3d_parse_takes_the_four_methods() {
        assert_eq!(parse("list_scripts", &Json::Null), Ok(Req::List));
        assert!(matches!(
            parse("put_script", &j::o(vec![("script", sc("dig-a"))])),
            Ok(Req::Put(_))
        ));
        assert_eq!(
            parse("delete_script", &j::o(vec![("name", j::s("dig-a"))])),
            Ok(Req::Delete("dig-a".into()))
        );
        assert_eq!(
            parse(
                "start_routine",
                &j::o(vec![("name", j::s("Bot_1")), ("script", j::s("dig-a"))])
            ),
            Ok(Req::Routine {
                bot: "Bot_1".into(),
                script: "dig-a".into(),
                pause_ms: 2000
            })
        );
    }

    #[test]
    fn a3d_parse_refuses_bad_arguments() {
        let bad = [
            ("list_scripts", j::o(vec![("x", j::i(1))])),
            ("put_script", j::o(vec![("script", j::s("x"))])),
            ("put_script", j::o(vec![("script", sc("../etc"))])),
            ("put_script", j::o(vec![("script", sc("Up"))])),
            (
                "put_script",
                j::o(vec![(
                    "script",
                    j::o(vec![("name", j::s("x")), ("steps", j::s("rm"))]),
                )]),
            ),
            ("delete_script", j::o(vec![("name", j::s("../../x"))])),
            ("delete_script", j::o(vec![("name", j::s("a/b"))])),
            ("delete_script", j::o(vec![("name", j::i(3))])),
            (
                "start_routine",
                j::o(vec![("name", j::s("Bot_1")), ("script", j::s("../a"))]),
            ),
            (
                "start_routine",
                j::o(vec![("name", j::s("a b")), ("script", j::s("x"))]),
            ),
            (
                "start_routine",
                j::o(vec![
                    ("name", j::s("Bot_1")),
                    ("script", j::s("x")),
                    ("pauseMs", j::i(100)),
                ]),
            ),
            (
                "start_routine",
                j::o(vec![
                    ("name", j::s("Bot_1")),
                    ("script", j::s("x")),
                    ("pauseMs", j::n(1000.5)),
                ]),
            ),
        ];
        for (m, a) in bad {
            assert!(parse(m, &a).is_err(), "{m} {a}");
        }
        // a script too large for the protocol
        let big = j::o(vec![
            ("name", j::s("big")),
            (
                "steps",
                j::a((0..4000).map(|_| j::o(vec![("log", j::s("x"))])).collect()),
            ),
        ]);
        assert!(parse("put_script", &j::o(vec![("script", big)])).is_err());
    }

    #[test]
    fn a3d_store_round_trip() {
        let d = tmp("rt");
        let n0 = built_ins().len();
        assert!(n0 > 0, "the built-in scripts load");
        let l = list(&d);
        assert_eq!(l.items().len(), n0);
        assert!(l
            .items()
            .iter()
            .all(|e| e.get("builtIn").bool() == Some(true)));
        let r = put(&d, &sc("dig-a"));
        assert_eq!(
            r.as_ref().map(|v| v.get("name").str() == Some("dig-a")),
            Ok(true)
        );
        assert!(dir(&d).join("dig-a.json").is_file());
        let l = list(&d);
        assert_eq!(l.items().len(), n0 + 1);
        let mine = l
            .items()
            .iter()
            .find(|e| e.get("name").str() == Some("dig-a"));
        assert_eq!(mine.and_then(|e| e.get("builtIn").bool()), Some(false));
        assert_eq!(get(&d, "dig-a"), Some(sc("dig-a")));
        // replaced in place
        assert!(put(&d, &sc("dig-a")).is_ok());
        assert_eq!(list(&d).items().len(), n0 + 1);
        assert_eq!(delete(&d, "dig-a"), Ok(j::o(vec![("ok", j::b(true))])));
        assert!(!dir(&d).join("dig-a.json").exists());
        assert_eq!(list(&d).items().len(), n0);
        assert_eq!(delete(&d, "dig-a").map_err(|e| e.status), Err(404));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a3d_built_ins_stay() {
        let d = tmp("bi");
        let (n, _) = built_ins().into_iter().next().unwrap_or_default();
        assert!(!n.is_empty());
        assert_eq!(put(&d, &sc(&n)).map_err(|e| e.code), Err("invalid"));
        assert_eq!(delete(&d, &n).map_err(|e| e.status), Err(404));
        assert!(get(&d, &n).is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a3d_load_skips_bad_files_and_names_by_the_script() {
        let d = tmp("bad");
        let s = dir(&d);
        let _ = std::fs::create_dir_all(&s);
        let _ = std::fs::write(s.join("broken.json"), "{not json");
        let _ = std::fs::write(s.join("wrong.json"), r#"{"name":"x","steps":"no"}"#);
        let _ = std::fs::write(s.join("other.json"), sc("named-in").to_string());
        let _ = std::fs::write(s.join("note.txt"), "ignored");
        let (all, warn) = load(&d);
        assert_eq!(warn.len(), 2, "{warn:?}");
        let e = all.iter().find(|e| e.name == "named-in");
        assert_eq!(e.map(|e| e.built_in), Some(false));
        // deleting removes the file it came from, never anything outside the directory
        assert!(delete(&d, "named-in").is_ok());
        assert!(!s.join("other.json").exists());
        assert!(s.join("broken.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn out(
        ok: bool,
        ended: &'static str,
        reason: Option<&str>,
    ) -> crate::work::bot::script::Outcome {
        crate::work::bot::script::Outcome {
            ok,
            ended,
            steps: 2,
            reason: reason.map(str::to_string),
            detail: None,
            log: vec!["a".into()],
        }
    }

    #[test]
    fn a3d_routine_loop_counts_like_run_loop() {
        let mut p = Progress::default();
        assert_eq!(after_round(&mut p, &out(true, "returned", None)), None);
        assert_eq!((p.rounds, p.fails, p.last.as_deref()), (1, 0, Some("ok")));
        for k in 1..STOP_AFTER_FAILS {
            assert_eq!(
                after_round(&mut p, &out(false, "failed", Some("missing_item"))),
                None
            );
            assert_eq!(p.fails, k);
        }
        assert_eq!(wait_ms(2000, 0), 2000);
        assert_eq!(wait_ms(2000, 1), 4000);
        assert_eq!(wait_ms(2000, 4), 32000);
        assert_eq!(wait_ms(2000, 9), 32000);
        let end = after_round(&mut p, &out(false, "failed", Some("missing_item")));
        let end = end.unwrap_or(Json::Null);
        assert_eq!(end.get("ended").str(), Some("gave_up"));
        assert_eq!(end.get("reason").str(), Some("missing_item"));
        assert_eq!(end.get("rounds").int(), Some(6));
        // a cancelled round ends the loop as stopped, not counted
        let mut q = Progress::default();
        let end = after_round(&mut q, &out(false, "cancelled", None)).unwrap_or(Json::Null);
        assert_eq!(end.get("ended").str(), Some("stopped"));
        assert_eq!(end.get("ok").bool(), Some(true));
        assert_eq!(q.rounds, 0);
    }

    #[test]
    fn a3d_book_views_only_the_running_routine() {
        let b = Book::default();
        b.set(
            "Bot_1",
            Running {
                order: 7,
                script: "dig-a".into(),
                progress: Arc::new(Mutex::new(Progress {
                    rounds: 3,
                    ..Progress::default()
                })),
            },
        );
        assert_eq!(b.script_view("Bot_1", Some(7)), j::s("dig-a"));
        assert_eq!(
            b.routine_view("Bot_1", Some(7)).get("rounds").int(),
            Some(3)
        );
        assert_eq!(b.script_view("Bot_1", Some(8)), Json::Null);
        assert!(!b.is_routine("Bot_1", None));
        b.end("Bot_1", 8);
        assert!(b.is_routine("Bot_1", Some(7)));
        b.end("Bot_1", 7);
        assert!(!b.is_routine("Bot_1", Some(7)));
    }
}
