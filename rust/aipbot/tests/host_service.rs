//! The host service over its real unix socket (docs/proposed/bot-rust/service.md section 8): every method answered once, refusals with
//! the right code, malformed input never panics nor kills the connection (except an over-long line, which closes it), the events,
//! state.json read and written in the JS service's shape (jobs kept verbatim). No game server: the bots' connections are refused
//! (127.0.0.1:1), so the roster's offline/back-off path is what runs; the live end-to-end is scripts/bot/service_live.sh.

use aipbot::host::service::{proto, socket, state, Config, Service};
use aipbot::proto::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aipbot-svc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("tmp dir");
    d
}

fn start(tag: &str, data: Option<PathBuf>) -> (Arc<Service>, PathBuf, PathBuf) {
    let d = tmp(tag);
    let data = data.unwrap_or_else(|| d.join("data"));
    let sock = d.join("host.sock");
    let cfg = Config::from_args(&[
        "--socket".into(),
        sock.display().to_string(),
        "--data".into(),
        data.display().to_string(),
        "--server".into(),
        "127.0.0.1:1".into(),
        "--reconnect-ms".into(),
        "100".into(),
        "--view-ms".into(),
        "20".into(),
    ])
    .expect("config");
    let svc = Service::new(cfg).expect("service");
    let l = socket::bind(&sock).expect("bind");
    let s2 = svc.clone();
    std::thread::spawn(move || socket::accept(l, s2));
    let s3 = svc.clone();
    std::thread::spawn(move || {
        while !s3.stopping.load(Ordering::SeqCst) {
            s3.pass();
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    (svc, sock, data)
}

struct Client {
    w: UnixStream,
    r: BufReader<UnixStream>,
    id: u64,
    events: Vec<Json>,
}

impl Client {
    fn new(p: &PathBuf) -> Client {
        let s = UnixStream::connect(p).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        Client {
            r: BufReader::new(s.try_clone().expect("clone")),
            w: s,
            id: 0,
            events: Vec::new(),
        }
    }
    fn line(&mut self) -> Option<Json> {
        let mut l = String::new();
        match self.r.read_line(&mut l) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(Json::parse(l.trim_end()).expect("the host writes JSON")),
        }
    }
    /// Sends a raw line and returns the answer with id `id` (events in between are kept).
    fn raw(&mut self, text: &str, id: u64) -> Json {
        writeln!(self.w, "{text}").expect("write");
        loop {
            let v = self.line().expect("an answer");
            if v.has("ev") {
                self.events.push(v);
                continue;
            }
            assert_eq!(
                v.get("id").num(),
                Some(id as f64),
                "answers come in order: {v}"
            );
            return v;
        }
    }
    fn call(&mut self, m: &str, a: &str) -> Json {
        self.id += 1;
        let id = self.id;
        self.raw(&format!(r#"{{"v":1,"id":{id},"m":"{m}","a":{a}}}"#), id)
    }
    fn ok(&mut self, m: &str, a: &str) -> Json {
        let v = self.call(m, a);
        assert_eq!(v.get("ok").bool(), Some(true), "{m} {a}: {v}");
        v.get("r").clone()
    }
    fn err(&mut self, m: &str, a: &str, code: &str) {
        let v = self.call(m, a);
        assert_eq!(v.get("ok").bool(), Some(false), "{m} {a}: {v}");
        assert_eq!(v.get("err").get("code").str(), Some(code), "{m} {a}: {v}");
    }
    /// Reads events until `f` holds for one (10 s).
    fn until(&mut self, f: impl Fn(&Json) -> bool) -> Json {
        let t0 = Instant::now();
        if let Some(e) = self.events.iter().find(|e| f(e)) {
            return e.clone();
        }
        while t0.elapsed() < Duration::from_secs(10) {
            if let Some(v) = self.line() {
                if f(&v) {
                    return v;
                }
                self.events.push(v);
            }
        }
        panic!("no such event in 10 s; got {:?}", self.events.last());
    }
}

#[test]
fn every_method_over_the_socket() {
    let (svc, sock, data) = start("all", None);
    let mode = std::fs::metadata(&sock)
        .expect("socket")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "the socket is the owner's only");
    let mut c = Client::new(&sock);
    let h = c.ok("hello", r#"{"v":1,"client":"test"}"#);
    assert_eq!(h.get("v").num(), Some(1.0));
    assert_eq!(h.get("runtime").str(), Some("rust"));
    assert_eq!(h.get("settings").get("teleport").str(), Some("off"));
    c.err("hello", r#"{"v":2}"#, "invalid");

    // the roster: a bot whose server refuses goes offline with the error, and is tried again with the back-off
    let v = c.ok("add_bot", r#"{"name":"Svc_1"}"#);
    assert_eq!(v.get("name").str(), Some("Svc_1"));
    assert_eq!(v.get("state").str(), Some("connecting"));
    c.err("add_bot", r#"{"name":"Svc_1"}"#, "conflict");
    c.err("add_bot", r#"{"name":"x!"}"#, "invalid");
    let off = c.until(|e| {
        e.get("ev").str() == Some("views")
            && e.get("d")
                .get("bots")
                .items()
                .iter()
                .any(|b| b.get("view").get("state").str() == Some("offline"))
    });
    let b = &off.get("d").get("bots").items()[0];
    assert!(b.get("view").get("error").str().is_some(), "{off}");
    assert_eq!(b.get("raw").get("state").str(), Some("offline"));
    c.until(|e| {
        e.get("ev").str() == Some("note")
            && e.get("d")
                .get("msg")
                .str()
                .is_some_and(|m| m.contains("disconnected"))
    });
    let st = c.ok("status", "{}");
    assert_eq!(st.get("bots").items().len(), 1);
    assert_eq!(st.get("runtime").str(), Some("rust"));
    let d = c.ok("bot_detail", r#"{"name":"Svc_1"}"#);
    assert!(d.get("attempts").num().is_some_and(|n| n >= 1.0), "{d}");
    c.err("bot_detail", r#"{"name":"Nobody"}"#, "not_found");

    // commands: nobody online; the work layer's commands are not ported; unknown names are refused
    let r = c.call(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"mine","args":{"x":1,"y":2,"z":3}}"#,
    );
    assert_eq!(r.get("ok").bool(), Some(true), "{r}");
    assert_eq!(r.get("r").get("started").items().len(), 0);
    assert_eq!(
        r.get("r").get("refused").items()[0].get("why").str(),
        Some("offline")
    );
    c.err(
        "run_command",
        r#"{"bots":"all","command":"mine","args":{"x":1,"y":2,"z":3}}"#,
        "conflict",
    );
    // journey and move_to with `dim` are the work env's (ported): an offline bot is refused, bad arguments make the request invalid
    for a in [
        r#"{"bots":["Svc_1"],"command":"journey","args":{"x":1,"z":3}}"#,
        r#"{"bots":["Svc_1"],"command":"move_to","args":{"x":1,"y":2,"z":3,"dim":"nether"}}"#,
    ] {
        let r = c.call("run_command", a);
        assert_eq!(
            r.get("r").get("refused").items()[0].get("why").str(),
            Some("offline"),
            "{a}: {r}"
        );
    }
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"journey","args":{"x":1.5,"z":3}}"#,
        "invalid",
    );
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"journey","args":{"x":1,"z":3,"dim":"mars"}}"#,
        "invalid",
    );
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"trades","args":{}}"#,
        "not_ported",
    );
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"sudo"}"#,
        "invalid",
    );
    let x = c.ok("cancel", r#"{"name":"Svc_1"}"#);
    assert_eq!(x.get("cancelled").bool(), Some(false));
    // a work script (run_script): checked before anything runs; an offline bot is refused, as an unknown one
    c.err(
        "run_script",
        r#"{"name":"Svc_1","script":{"name":"s","steps":[{"put_away":true},{"return":"ok"}]}}"#,
        "conflict",
    );
    c.err(
        "run_script",
        r#"{"name":"Svc_9","script":{"name":"s","steps":[{"return":"ok"}]}}"#,
        "not_found",
    );
    c.err(
        "run_script",
        r#"{"name":"Svc_1","script":{"name":"s","steps":[{"cmd":"rm_rf"}]}}"#,
        "invalid",
    );

    // settings: closed keys and types; the result is the whole object
    let s = c.ok(
        "set_settings",
        r#"{"tempBlock":"pumpkin","fallGuard":false,"toolPolicy":{"diamond":"use_up"}}"#,
    );
    assert_eq!(s.get("tempBlock").str(), Some("pumpkin"));
    assert_eq!(s.get("toolPolicy").get("diamond").str(), Some("use_up"));
    assert_eq!(
        s.get("toolPolicy").get("iron").str(),
        Some("use_up"),
        "a partial policy merges"
    );
    c.err("set_settings", r#"{"teleport":"anywhere"}"#, "invalid");
    c.err("set_settings", r#"{"exec":"ls"}"#, "invalid");
    c.until(|e| e.get("ev").str() == Some("settings"));

    // sites
    let s = c.ok(
        "add_site",
        r#"{"site":{"name":"ci-tools","x":1,"y":64,"z":3,"purpose":"tools"}}"#,
    );
    assert_eq!(
        s.to_string(),
        r#"{"name":"ci-tools","x":1,"y":64,"z":3,"purpose":"tools","tags":["tools"]}"#
    );
    c.err(
        "add_site",
        r#"{"site":{"name":"Bad Name","x":1,"y":64,"z":3,"purpose":"tools"}}"#,
        "invalid",
    );
    c.err(
        "add_site",
        r#"{"site":{"name":"ci-x","x":1,"y":64,"z":3,"purpose":"tools"}}"#,
        "invalid",
    );
    c.until(|e| e.get("ev").str() == Some("sites"));
    let l = c.ok("list_sites", "{}");
    assert_eq!(l.get("sites").items().len(), 1);
    assert!(
        l.get("sites").items()[0].get("block").is_null(),
        "no bot sees the cell"
    );
    assert!(l.get("purposes").has("tools"));
    c.ok(
        "add_site",
        r#"{"site":{"name":"ci-any","x":5,"y":64,"z":3,"purpose":"any"}}"#,
    );
    c.ok("remove_site", r#"{"name":"ci-any"}"#);
    c.err("remove_site", r#"{"name":"ci-any"}"#, "not_found");

    // temps, notes, problems, block_at, metrics
    let t = c.ok("temps", r#"{"by":"Svc_1"}"#);
    assert_eq!(t.get("size").num(), Some(0.0));
    let o = c.ok("temps_sample", r#"{"dt":1}"#);
    assert!(o.get("samples").num().is_some(), "{o}");
    let n = c.ok("notes", r#"{"n":5}"#);
    assert!(!n.items().is_empty() && n.items().len() <= 5);
    assert_eq!(c.ok("problems", "{}").get("list").items().len(), 0);
    assert!(c.ok("block_at", r#"{"x":0,"y":64,"z":0}"#).is_null());
    assert!(c
        .ok("block_at", r#"{"x":0,"y":64,"z":0,"dim":"nether"}"#)
        .is_null());
    assert!(c
        .ok("block_at", r#"{"x":0,"y":64,"z":0,"bot":"Nobody_1"}"#)
        .is_null());
    c.err("block_at", r#"{"x":0,"y":64,"z":0,"bot":"a"}"#, "invalid");
    // no bot has a chunk: one run of "not loaded" over the whole box, an empty palette
    let b = c.ok("blocks", r#"{"x0":0,"x1":3,"y0":60,"y1":69,"z0":0,"z1":1}"#);
    assert_eq!(b.get("palette").items().len(), 0);
    let runs: Vec<f64> = b
        .get("runs")
        .items()
        .iter()
        .filter_map(|v| v.num())
        .collect();
    assert_eq!(runs, [-1.0, 80.0]);
    c.err(
        "blocks",
        r#"{"x0":0,"x1":99,"y0":0,"y1":99,"z0":0,"z1":99}"#,
        "invalid",
    );
    c.err(
        "blocks",
        r#"{"x0":0,"x1":1,"y0":0,"y1":1,"z0":0,"z1":1,"dim":"x"}"#,
        "invalid",
    );
    assert!(c
        .ok("metrics", "{}")
        .get("rssKb")
        .num()
        .is_some_and(|k| k > 0.0));

    // the pit jobs (host::service::pit): the box against the dimension's limits, the plan's errors, a job without bots, its views
    c.err(
        "create_pit",
        r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":400,"bottom":63}}"#,
        "invalid",
    );
    c.err(
        "create_pit",
        r#"{"box":{"x0":0,"z0":0,"x1":2000,"z1":15,"top":70,"bottom":63}}"#,
        "invalid",
    );
    c.err(
        "create_pit",
        r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63},"bots":["Nobody"]}"#,
        "not_found",
    );
    c.err(
        "create_pit",
        r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":63},"depot":{"kind":"barrel"}}"#,
        "invalid",
    );
    let pv = c.ok("create_pit", r#"{"box":{"x0":15,"z0":0,"x1":0,"z1":15,"top":63,"bottom":70},"method":"sweep","plants":true}"#);
    let pid = pv.get("id").str().unwrap_or("").to_string();
    assert_eq!(pv.get("kind").str(), Some("pit"));
    assert_eq!(pv.get("state").str(), Some("ready"));
    assert_eq!(pv.get("name").str(), Some("pit 16x16x8"));
    assert_eq!(
        pv.get("spec").get("box").get("x0").num(),
        Some(0.0),
        "the box normalised"
    );
    assert_eq!(
        pv.get("spec").get("road").bool(),
        Some(false),
        "a sweep keeps no road"
    );
    assert_eq!(pv.get("progress").get("finished").bool(), Some(false));
    c.err(
        "create_pit",
        r#"{"box":{"x0":4,"z0":4,"x1":8,"z1":8,"top":66,"bottom":64}}"#,
        "conflict",
    );
    c.ok(
        "create_pit",
        r#"{"box":{"x0":4,"z0":4,"x1":8,"z1":8,"top":66,"bottom":64},"force":true}"#,
    );
    c.err("start_job", &format!(r#"{{"id":"{pid}"}}"#), "conflict");
    c.err("pause_job", &format!(r#"{{"id":"{pid}"}}"#), "conflict");
    c.err("start_job", r#"{"id":"j999"}"#, "not_found");
    let d = c.ok("job_detail", &format!(r#"{{"id":"{pid}"}}"#));
    assert!(
        !d.get("regions").items().is_empty() && d.get("report").has("bots"),
        "{d}"
    );
    assert!(c
        .ok("status", "{}")
        .get("jobs")
        .items()
        .iter()
        .any(|j| j.get("id").str() == Some(pid.as_str())));
    assert_eq!(
        c.ok("wrap_job", &format!(r#"{{"id":"{pid}"}}"#))
            .get("ok")
            .bool(),
        Some(false),
        "not running"
    );
    assert_eq!(
        c.ok("cancel_job", &format!(r#"{{"id":"{pid}"}}"#))
            .get("state")
            .str(),
        Some("cancelled")
    );
    c.err("cancel_job", &format!(r#"{{"id":"{pid}"}}"#), "conflict");

    // the jobs and the work bots: not ported, with the place they plug in
    for (m, _) in proto::NOT_PORTED {
        let v = c.call(m, r#"{"box":{}}"#);
        assert_eq!(v.get("err").get("code").str(), Some("not_ported"), "{m}");
        assert_eq!(v.get("err").get("status").num(), Some(501.0));
    }

    // malformed lines: answered (id 0 when none could be read), the connection stays
    for bad in [
        "",
        "{",
        "[]",
        "null",
        r#"{"v":1}"#,
        r#"{"v":1,"id":-3,"m":"status"}"#,
        "\u{0}\u{1}",
        r#"{"v":1,"id":1e400,"m":"x"}"#,
    ] {
        let v = c.raw(bad, 0);
        assert_eq!(v.get("ok").bool(), Some(false), "{bad:?}: {v}");
    }
    let v = c.raw(r#"{"v":9,"id":77,"m":"status"}"#, 77);
    assert_eq!(v.get("err").get("code").str(), Some("version"));
    c.ok("status", "{}");

    // a second client sees the same host; an over-long line closes only its own connection
    let mut c2 = Client::new(&sock);
    c2.ok("hello", r#"{"v":1}"#);
    let big = "x".repeat(proto::MAX_LINE + 10);
    let _ = writeln!(c2.w, "{big}");
    let mut closed = false;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        if c2.line().is_none() {
            closed = true;
            break;
        }
    }
    assert!(closed, "an over-long line closes the connection");
    c.ok("status", "{}");

    // remove, save, state.json in the JS shape
    c.ok("remove_bot", r#"{"name":"Svc_1"}"#);
    c.err("remove_bot", r#"{"name":"Svc_1"}"#, "not_found");
    c.ok("save", "{}");
    let saved = Json::parse(&std::fs::read_to_string(data.join("state.json")).expect("state.json"))
        .expect("JSON");
    let keys: Vec<&str> = saved.obj().iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        ["settings", "seq", "sites", "placed", "temps", "bots", "jobs"]
    );
    assert_eq!(saved.get("sites").items().len(), 1);
    assert_eq!(
        saved.get("settings").get("tempBlock").str(),
        Some("pumpkin")
    );
    assert_eq!(
        std::fs::metadata(data.join("state.json"))
            .expect("meta")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    c.ok("stop", "{}");
    assert!(svc.stopping.load(Ordering::SeqCst));
    c.err("status", "{}", "unavailable");
}

#[test]
fn state_json_of_the_js_service_round_trips() {
    // a state.json as service/index.js save() writes it, with a job of a kind the host does not know (kept verbatim) and its bot
    let d = tmp("state");
    let data = d.join("data");
    std::fs::create_dir_all(&data).expect("data");
    let job = r#"{"id":"j3","kind":"legacy","name":"pit 3","spec":{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":60},"depot":{"x":1,"y":71,"z":1}},"state":"paused","created":1795000000000,"bots":["Work1"],"homes":{"Work1":"r0"}}"#;
    let js = format!(
        r#"{{"settings":{{"autoKit":false,"teleport":"off","tempBlock":"pumpkin","reachChunks":40,"toolPolicy":{{"wooden":"use_up","stone":"use_up","iron":"use_up","golden":"use_up","diamond":"keep","netherite":"keep"}},"extraFromAFutureJs":7}},"seq":3,"sites":[{{"name":"tools","x":1,"y":64,"z":2,"purpose":"tools","tags":["tools"]}},{{"name":"oven","x":3,"y":64,"z":2,"purpose":"furnace","tags":["furnace"],"via":"tools"}}],"placed":["1,2,3","bad",""],"temps":[{{"dim":"overworld","x":5,"y":64,"z":5,"item":"pumpkin","kind":"pillar","by":"Work1","at":{now}}}],"bots":[{{"name":"Work1","job":"j3"}},{{"name":"Work2","job":"j9"}},{{"name":"no","job":null}}],"jobs":[{job}]}}"#,
        now = aipbot::host::service::wall().floor()
    );
    std::fs::write(data.join("state.json"), &js).expect("write");
    let (svc, sock, _) = start("state2", Some(data.clone()));
    let mut c = Client::new(&sock);
    let r = c.ok("restore", "{}");
    assert_eq!(r.get("bots").num(), Some(2.0), "{r}");
    assert_eq!(r.get("jobs").num(), Some(1.0));
    c.err("restore", "{}", "conflict");
    let st = c.ok("status", "{}");
    let bots = st.get("bots").items();
    assert_eq!(
        bots.iter()
            .find(|b| b.get("name").str() == Some("Work1"))
            .map(|b| b.get("job").clone()),
        Some(Json::Str("j3".into()))
    );
    assert_eq!(
        bots.iter()
            .find(|b| b.get("name").str() == Some("Work2"))
            .map(|b| b.get("job").clone()),
        Some(Json::Null),
        "a job that is not there is dropped (restore)"
    );
    assert_eq!(
        st.get("jobs").items()[0].get("notPorted").bool(),
        Some(true)
    );
    assert_eq!(
        st.get("settings").get("extraFromAFutureJs").num(),
        Some(7.0),
        "unknown settings are kept for the JS side"
    );
    let t = c.ok("temps", "{}");
    assert_eq!(t.get("list").items().len(), 1);
    c.ok("save", "{}");
    let saved = Json::parse(&std::fs::read_to_string(data.join("state.json")).expect("read"))
        .expect("JSON");
    assert_eq!(
        saved.get("jobs").items()[0].to_string(),
        Json::parse(job).expect("job").to_string(),
        "jobs verbatim"
    );
    assert_eq!(saved.get("placed").to_string(), r#"["1,2,3"]"#);
    assert_eq!(
        saved.get("sites").to_string(),
        r#"[{"name":"oven","x":3,"y":64,"z":2,"purpose":"furnace","tags":["furnace"],"via":"tools"},{"name":"tools","x":1,"y":64,"z":2,"purpose":"tools","tags":["tools"]}]"#
    );
    assert_eq!(saved.get("temps").items()[0].get("by").str(), Some("Work1"));
    assert_eq!(saved.get("seq").num(), Some(3.0));
    assert_eq!(
        saved.get("bots").to_string(),
        r#"[{"name":"Work1","job":"j3"},{"name":"Work2","job":null}]"#
    );
    let back = state::load(&data);
    assert_eq!(back.settings.get("reachChunks").num(), Some(40.0));
    c.ok("stop", "{}");
    drop(svc);
}

/// A deterministic generator (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[(self.next() % v.len() as u64) as usize]
    }
}

#[test]
fn malformed_input_never_panics() {
    let (svc, _sock, _) = start("fuzz", None);
    let mut g = Rng(0x9e37_79b9_7f4a_7c15);
    let values = [
        "null",
        "true",
        "1",
        "-1",
        "1.5",
        "1e308",
        "\"\"",
        "\"x\"",
        "\"Bot_1\"",
        "[]",
        "[1,2]",
        "{}",
        r#"{"a":1}"#,
        "\"all\"",
        "\"mine\"",
        "\"\\u0000\"",
        "99999999999999999999",
        r#"{"x":1,"y":2,"z":3}"#,
        r#"[{"name":"a"}]"#,
    ];
    let keys = [
        "name",
        "job",
        "bots",
        "command",
        "args",
        "id",
        "x",
        "y",
        "z",
        "site",
        "by",
        "area",
        "dt",
        "n",
        "v",
        "client",
        "teleport",
        "tempBlock",
        "toolPolicy",
        "display",
        "reachChunks",
        "endDumpEnder",
        "purpose",
    ];
    let mut answered = 0;
    for i in 0..20000 {
        let m = g.pick(&proto::METHODS);
        let mut a = String::from("{");
        for k in 0..(g.next() % 4) {
            if k > 0 {
                a.push(',');
            }
            a.push_str(&format!("\"{}\":{}", g.pick(&keys), g.pick(&values)));
        }
        a.push('}');
        // keep the host running: stop and restore are exercised in the socket test
        let m = if m == "stop" || m == "restore" {
            "status"
        } else {
            m
        };
        let mut line = format!(r#"{{"v":1,"id":{},"m":"{m}","a":{a}}}"#, i + 1);
        // and mutate some lines byte-wise
        if g.next().is_multiple_of(3) {
            let mut b = line.into_bytes();
            for _ in 0..(1 + g.next() % 4) {
                let p = (g.next() % b.len() as u64) as usize;
                b[p] = (g.next() % 128) as u8;
            }
            line = String::from_utf8_lossy(&b).into_owned();
        }
        let out = socket::answer(&svc, &line);
        let v = Json::parse(&out).expect("every answer is JSON");
        assert!(v.get("ok").bool().is_some(), "{line} -> {out}");
        if v.get("ok").bool() == Some(false) {
            assert!(
                proto::CODES.contains(&v.get("err").get("code").str().unwrap_or("?")),
                "{out}"
            );
        }
        answered += 1;
    }
    assert_eq!(answered, 20000);
    // random bytes
    for _ in 0..5000 {
        let n = (g.next() % 200) as usize;
        let b: Vec<u8> = (0..n).map(|_| (g.next() & 0xff) as u8).collect();
        let _ = proto::parse(&String::from_utf8_lossy(&b));
    }
    // deep nesting
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(proto::parse(&deep).is_err());
    let deep = format!(
        r#"{{"v":1,"id":1,"m":"status","a":{}1{}}}"#,
        "[".repeat(5000),
        "]".repeat(5000)
    );
    assert!(proto::parse(&deep).is_err());
    svc.stopping.store(true, Ordering::SeqCst);
}

/// A served bot asks for the JS work service's view distance in play (4 chunks: src/work/service/index.js defaultFactory), not mineflayer's
/// default 12; the configuration phase keeps minecraft-protocol's 10, as the JS bots send it.
#[test]
fn served_bots_ask_for_the_work_services_view_distance() {
    let l = aipbot::host::service::work_link("mc:25565", "Vd_1");
    assert_eq!(l.cfg.info_play.as_ref().map(|i| i.view_distance), Some(4));
    assert_eq!(l.cfg.info_config.view_distance, 10);
    assert_eq!(l.cfg.addr, "mc:25565");
    assert_eq!(aipbot::host::service::WORK_VIEW_DISTANCE, 4);
}

#[test]
fn a3c_pit_and_build_jobs_come_back_after_a_restart() {
    // a running pit job with its post and four done units, a build job whose structure file is gone (not restored, as JS), their bots
    let d = tmp("a3c");
    let data = d.join("data");
    std::fs::create_dir_all(&data).expect("data");
    let pit = r#"{"id":"j3","kind":"pit","name":"pit 3","spec":{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":67},"depot":null,"lanes":1,"method":"rows","road":true,"dim":"overworld"},"state":"running","bots":["Work1"],"created":1795000000000,"homes":{"Work1":"c0_0"},"done":{"c0_0":[[0,3]]}}"#;
    let build = r#"{"id":"j4","kind":"build","name":"b","spec":{"structure":null,"origin":{"x":1,"y":64,"z":2},"file":"gone.nbt","zones":1,"mode":"area","window":0,"dim":null},"state":"running","created":1795000000000,"bots":["Work2"]}"#;
    let js = format!(
        r#"{{"settings":{{"resumeJobs":true}},"seq":4,"sites":[],"placed":[],"temps":[],"bots":[{{"name":"Work1","job":"j3"}},{{"name":"Work2","job":"j4"}}],"jobs":[{pit},{build}]}}"#
    );
    std::fs::write(data.join("state.json"), &js).expect("write");
    let (svc, sock, _) = start("a3c2", Some(data.clone()));
    let mut c = Client::new(&sock);
    c.ok("restore", "{}");
    let st = c.ok("status", "{}");
    let jobs = st.get("jobs").items();
    let j3 = jobs
        .iter()
        .find(|j| j.get("id").str() == Some("j3"))
        .expect("the pit job is back");
    assert_eq!(j3.get("kind").str(), Some("pit"));
    assert_eq!(
        j3.get("state").str(),
        Some("running"),
        "running again (resumeJobs)"
    );
    assert_eq!(j3.get("notPorted").bool(), None);
    assert_eq!(j3.get("progress").get("done").num(), Some(4.0), "{j3}");
    assert!(jobs.iter().all(|j| j.get("id").str() != Some("j4")));
    // the crew: assign, unassign, resume_bot (refusals first)
    c.err("assign", r#"{"id":"j99","bots":["Work2"]}"#, "not_found");
    c.err("assign", r#"{"id":"j3","bots":["Nobody"]}"#, "not_found");
    c.err("assign", r#"{"id":"j3","bots":[]}"#, "invalid");
    let v = c.ok("assign", r#"{"id":"j3","bots":["Work2"]}"#);
    assert_eq!(v.get("bots").to_string(), r#"["Work1","Work2"]"#);
    let v = c.ok("unassign", r#"{"id":"j3","bots":["Work2"]}"#);
    assert_eq!(v.get("bots").to_string(), r#"["Work1"]"#);
    c.err("resume_bot", r#"{"name":"Nobody"}"#, "not_found");
    let v = c.ok("resume_bot", r#"{"name":"Work1"}"#);
    assert_eq!(v.get("name").str(), Some("Work1"));
    let v = c.ok("pause_job", r#"{"id":"j3"}"#);
    assert_eq!(v.get("state").str(), Some("paused"));
    c.ok("save", "{}");
    let saved = Json::parse(&std::fs::read_to_string(data.join("state.json")).expect("read"))
        .expect("JSON");
    let sj = saved.get("jobs").items();
    assert_eq!(sj.len(), 1, "{saved}");
    let p = &sj[0];
    let want = Json::parse(pit).expect("pit");
    for k in [
        "id", "kind", "name", "spec", "bots", "created", "homes", "done",
    ] {
        assert_eq!(p.get(k).to_string(), want.get(k).to_string(), "{k}");
    }
    assert_eq!(p.get("state").str(), Some("paused"));
    assert_eq!(
        saved.get("bots").to_string(),
        r#"[{"name":"Work1","job":"j3"},{"name":"Work2","job":null}]"#
    );
    c.ok("stop", "{}");
    drop(svc);
}
