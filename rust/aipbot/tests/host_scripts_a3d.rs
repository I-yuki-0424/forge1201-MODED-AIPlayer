//! Unit a3d over the host's real unix socket: the stored scripts (list / put / delete as files of the data dir), routines refused for an
//! unknown bot or script, and the operator commands ported from commands.js (say, teleport, come, expert_*, bridge) checked and sent,
//! trades / trade / break_bedrock still 501. No game server: the bot's connection is refused, so it stays offline.

use aipbot::host::service::{socket, Config, Service};
use aipbot::proto::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn start(tag: &str) -> (Arc<Service>, PathBuf, PathBuf) {
    let d = std::env::temp_dir().join(format!("aipbot-a3d-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("tmp dir");
    let (sock, data) = (d.join("host.sock"), d.join("data"));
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
        }
    }
    fn call(&mut self, m: &str, a: &str) -> Json {
        self.id += 1;
        let id = self.id;
        writeln!(self.w, r#"{{"v":1,"id":{id},"m":"{m}","a":{a}}}"#).expect("write");
        loop {
            let mut l = String::new();
            let n = self.r.read_line(&mut l).expect("read");
            assert!(n > 0, "the host closed the connection");
            let v = Json::parse(l.trim_end()).expect("JSON");
            if v.has("ev") {
                continue;
            }
            assert_eq!(v.get("id").num(), Some(id as f64), "{v}");
            return v;
        }
    }
    fn ok(&mut self, m: &str, a: &str) -> Json {
        let v = self.call(m, a);
        assert_eq!(v.get("ok").bool(), Some(true), "{m} {a}: {v}");
        v.get("r").clone()
    }
    fn err(&mut self, m: &str, a: &str, code: &str) -> Json {
        let v = self.call(m, a);
        assert_eq!(v.get("ok").bool(), Some(false), "{m} {a}: {v}");
        assert_eq!(v.get("err").get("code").str(), Some(code), "{m} {a}: {v}");
        v.get("err").clone()
    }
}

#[test]
fn a3d_scripts_and_operator_commands_over_the_socket() {
    let (svc, sock, data) = start("all");
    let mut c = Client::new(&sock);
    c.ok("hello", r#"{"v":1,"client":"test"}"#);

    // the store: the built-in scripts, then the operator's own as a file of the data dir
    let l0 = c.ok("list_scripts", "{}").items().len();
    assert!(l0 > 0);
    let p = c.ok(
        "put_script",
        r#"{"script":{"name":"dig-a","steps":[{"put_away":true},{"return":"ok"}]}}"#,
    );
    assert_eq!(p.get("name").str(), Some("dig-a"));
    assert!(data.join("scripts").join("dig-a.json").is_file());
    let l = c.ok("list_scripts", "{}");
    assert_eq!(l.items().len(), l0 + 1);
    let builtin = l.items()[0].get("name").str().unwrap_or("").to_string();
    c.err(
        "put_script",
        &format!(r#"{{"script":{{"name":"{builtin}","steps":[{{"return":"ok"}}]}}}}"#),
        "invalid",
    );
    c.err(
        "put_script",
        r#"{"script":{"name":"../x","steps":[]}}"#,
        "invalid",
    );
    c.err("delete_script", r#"{"name":"../../state"}"#, "invalid");
    c.err(
        "delete_script",
        &format!(r#"{{"name":"{builtin}"}}"#),
        "not_found",
    );

    // routines: an unknown script, an unknown bot, bad arguments
    c.ok("add_bot", r#"{"name":"Svc_1"}"#);
    c.err(
        "start_routine",
        r#"{"name":"Svc_1","script":"nope"}"#,
        "not_found",
    );
    c.err(
        "start_routine",
        r#"{"name":"Nobody","script":"dig-a"}"#,
        "not_found",
    );
    c.err(
        "start_routine",
        r#"{"name":"Svc_1","script":"dig-a","pauseMs":5}"#,
        "invalid",
    );
    c.err(
        "start_routine",
        r#"{"name":"Svc_1","script":"dig-a","extra":1}"#,
        "invalid",
    );
    assert_eq!(
        c.ok("delete_script", r#"{"name":"dig-a"}"#)
            .get("ok")
            .bool(),
        Some(true)
    );
    assert!(!data.join("scripts").join("dig-a.json").exists());
    c.err("delete_script", r#"{"name":"dig-a"}"#, "not_found");

    // the ported operator commands are taken (the offline bot refuses them); bad arguments are invalid; the rest stays 501
    for a in [
        r#"{"bots":["Svc_1"],"command":"say","args":{"text":"hi"}}"#,
        r#"{"bots":["Svc_1"],"command":"teleport","args":{"player":"Steve"}}"#,
        r#"{"bots":["Svc_1"],"command":"come","args":{}}"#,
        r#"{"bots":["Svc_1"],"command":"expert_walk","args":{"x":1,"y":2,"z":3}}"#,
        r#"{"bots":["Svc_1"],"command":"expert_escape","args":{}}"#,
        r#"{"bots":["Svc_1"],"command":"bridge","args":{"x":1,"y":2,"z":3,"job":"mine"}}"#,
    ] {
        let r = c.ok("run_command", a);
        assert_eq!(r.get("started").items().len(), 0, "{a}: {r}");
        assert_eq!(r.get("refused").items().len(), 1, "{a}: {r}");
    }
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"say","args":{"text":"/op Svc_1"}}"#,
        "invalid",
    );
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"teleport","args":{"player":"a b"}}"#,
        "invalid",
    );
    c.err(
        "run_command",
        r#"{"bots":["Svc_1"],"command":"bridge","args":{"x":1,"y":2}}"#,
        "invalid",
    );
    for m in ["trades", "trade", "break_bedrock"] {
        let e = c.err(
            "run_command",
            &format!(r#"{{"bots":["Svc_1"],"command":"{m}","args":{{}}}}"#),
            "not_ported",
        );
        assert!(
            e.get("msg").str().is_some_and(|s| s.contains("unit-a3d")),
            "{e}"
        );
    }
    c.ok("stop", "{}");
    svc.shutdown();
}
