//! The construct job's service paths (docs/proposed/bot-rust/build-crews.md section 6): state.json's construct jobs rebuilt from their
//! .litematic and placement after a host restart (jobs.js `_rebuild` -> construct.js `_rebuildConstruct`: a running job comes back running
//! unless `resumeJobs` is off, finished stays, a missing file is noted and the job left out), `job_detail` with the build's detail (construct.js
//! `buildDetail`'s shape: what build_t reads), `pause_job`, the saved job. No game server: the bots stay offline (their drives start when
//! they come online: the simulator runs cover that).

use aipbot::host::service::construct::{build_detail, crew_of, spec_of, target_of};
use aipbot::host::service::proto::DetailOpts;
use aipbot::host::service::{socket, Config, Service};
use aipbot::proto::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aipbot-crews-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("data").join("jobs")).expect("tmp dir");
    d
}

fn fixture() -> PathBuf {
    PathBuf::from(format!(
        "{}/tests/fixtures/litematic/sorter-cell.litematic",
        env!("CARGO_MANIFEST_DIR")
    ))
}

fn start(d: &std::path::Path) -> (Arc<Service>, PathBuf) {
    let sock = d.join("host.sock");
    let cfg = Config::from_args(&[
        "--socket".into(),
        sock.display().to_string(),
        "--data".into(),
        d.join("data").display().to_string(),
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
    (svc, sock)
}

struct Client {
    w: UnixStream,
    r: BufReader<UnixStream>,
    id: u64,
}
impl Client {
    fn new(p: &PathBuf) -> Client {
        let w = UnixStream::connect(p).expect("connect");
        w.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let r = BufReader::new(w.try_clone().expect("clone"));
        let mut c = Client { w, r, id: 0 };
        c.ok("hello", r#"{"v":1,"client":"build_crews_host"}"#);
        c
    }
    fn call(&mut self, m: &str, a: &str) -> Json {
        self.id += 1;
        writeln!(self.w, r#"{{"v":1,"id":{},"m":"{m}","a":{a}}}"#, self.id).expect("write");
        loop {
            let mut s = String::new();
            self.r.read_line(&mut s).expect("read");
            let v = Json::parse(s.trim()).expect("json line");
            if v.get("id").num() == Some(self.id as f64) {
                return v;
            }
        }
    }
    fn ok(&mut self, m: &str, a: &str) -> Json {
        let v = self.call(m, a);
        assert_eq!(v.get("ok").bool(), Some(true), "{m} {a}: {v}");
        v.get("r").clone()
    }
    fn err(&mut self, m: &str, a: &str, code: &str) {
        let v = self.call(m, a);
        assert_eq!(v.get("err").get("code").str(), Some(code), "{m} {a}: {v}");
    }
}

fn job_json(id: &str, file: &str, state: &str) -> String {
    format!(
        r#"{{"id":"{id}","kind":"construct","name":"sorter","spec":{{"file":"{file}","placement":{{"pos":{{"x":100,"y":64,"z":-200}},"rotation":"CLOCKWISE_90","mirror":"NONE"}},"dim":null,"origin":{{"x":0,"y":0,"z":0}}}},"state":"{state}","bots":["Work1","Work2"],"created":1795000000000}}"#
    )
}

#[test]
fn construct_jobs_come_back_after_a_restart() {
    let d = tmp("restore");
    std::fs::copy(fixture(), d.join("data/jobs/j4.litematic")).expect("copy");
    std::fs::copy(fixture(), d.join("data/jobs/j5.litematic")).expect("copy");
    let pit = r#"{"id":"j3","kind":"pit","name":"pit 3","spec":{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":60}},"state":"paused","created":1795000000000,"bots":["Work3"]}"#;
    let js = format!(
        r#"{{"settings":{{"teleport":"off"}},"seq":7,"sites":[],"placed":[],"temps":[],"bots":[{{"name":"Work1","job":"j4"}},{{"name":"Work2","job":"j4"}}],"jobs":[{pit},{},{},{}]}}"#,
        job_json("j4", "j4.litematic", "running"),
        job_json("j5", "j5.litematic", "finished"),
        job_json("j6", "gone.litematic", "running"),
    );
    std::fs::write(d.join("data/state.json"), js).expect("state.json");
    let (svc, sock) = start(&d);
    let mut c = Client::new(&sock);
    let r = c.ok("restore", "{}");
    assert_eq!(r.get("bots").num(), Some(2.0), "{r}");
    let st = c.ok("status", "{}");
    let jobs = st.get("jobs").items();
    let by = |id: &str| jobs.iter().find(|j| j.get("id").str() == Some(id)).cloned();
    let j4 = by("j4").expect("j4 rebuilt");
    assert_eq!(
        j4.get("state").str(),
        Some("running"),
        "a running job comes back running"
    );
    assert_eq!(j4.get("kind").str(), Some("construct"));
    assert!(
        j4.get("notPorted").is_null(),
        "a construct job is a live job again: {j4}"
    );
    assert_eq!(j4.get("bots").to_string(), r#"["Work1","Work2"]"#);
    assert_eq!(by("j5").expect("j5").get("state").str(), Some("finished"));
    assert!(
        by("j6").is_none(),
        "a job whose .litematic is gone is left out"
    );
    // a pit job is rebuilt as well (unit a3c, resume.rs): it was paused, it stays paused
    let j3 = by("j3").expect("the pit job rebuilt");
    assert!(j3.get("notPorted").is_null(), "{j3}");
    assert_eq!(j3.get("state").str(), Some("paused"));
    // the target is the same as the placement's: 24 cells of the sorter cell
    let v = c.ok("job_detail", r#"{"id":"j4","build":true,"cells":[[1,2,3]],"items":true,"leftover":true,"reset":true,"sinceMs":60000}"#);
    let b = v.get("build");
    assert_eq!(b.get("status").get("total").num(), Some(24.0), "{b}");
    assert_eq!(
        b.get("status").get("stage").str(),
        Some("survey"),
        "the world is the truth: a survey first"
    );
    assert_eq!(
        b.get("classified").to_string(),
        r#"[{"cause":"a","why":"no entry"}]"#
    );
    assert_eq!(b.get("items").to_string(), "[]");
    assert_eq!(b.get("open").num(), Some(0.0));
    assert!(b.get("pit").is_null());
    assert_eq!(b.get("pauses").get("pauses").num(), Some(0.0));
    assert_eq!(b.get("leftover").get("n").num(), Some(0.0));
    // without build: the view only
    assert!(c.ok("job_detail", r#"{"id":"j4"}"#).get("build").is_null());
    c.err("job_detail", r#"{"id":"j9"}"#, "not_found");
    // pause: running -> paused (only a running job)
    assert_eq!(
        c.ok("pause_job", r#"{"id":"j4"}"#).get("state").str(),
        Some("paused")
    );
    c.err("pause_job", r#"{"id":"j4"}"#, "conflict");
    c.err("pause_job", r#"{"id":"j5"}"#, "conflict");
    c.ok("save", "{}");
    let saved = Json::parse(&std::fs::read_to_string(d.join("data/state.json")).expect("read"))
        .expect("json");
    let s4 = saved
        .get("jobs")
        .items()
        .iter()
        .find(|j| j.get("id").str() == Some("j4"))
        .cloned()
        .expect("j4 saved");
    assert_eq!(s4.get("state").str(), Some("paused"));
    assert_eq!(s4.get("spec").get("file").str(), Some("j4.litematic"));
    assert_eq!(s4.get("bots").to_string(), r#"["Work1","Work2"]"#);
    assert!(
        saved
            .get("jobs")
            .items()
            .iter()
            .any(|j| j.get("id").str() == Some("j3")),
        "the pit job saved"
    );
    c.ok("stop", "{}");
    drop(svc);
    // resumeJobs off: a running job comes back paused
    let d2 = tmp("restore2");
    std::fs::copy(fixture(), d2.join("data/jobs/j4.litematic")).expect("copy");
    std::fs::write(
        d2.join("data/state.json"),
        format!(
            r#"{{"settings":{{"resumeJobs":false}},"seq":7,"jobs":[{}],"bots":[]}}"#,
            job_json("j4", "j4.litematic", "running")
        ),
    )
    .expect("state.json");
    let (svc2, sock2) = start(&d2);
    let mut c2 = Client::new(&sock2);
    c2.ok("restore", "{}");
    assert_eq!(
        c2.ok("job_detail", r#"{"id":"j4"}"#).get("state").str(),
        Some("paused")
    );
    c2.ok("stop", "{}");
    drop(svc2);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn the_build_detail_reads_the_ledger_as_temps_js() {
    let d = tmp("detail");
    std::fs::copy(fixture(), d.join("data/jobs/j1.litematic")).expect("copy");
    let spec = spec_of(
        &Json::parse(r#"{"file":"j1.litematic","placement":{"pos":{"x":10,"y":64,"z":-20},"rotation":"NONE","mirror":"NONE"}}"#)
            .expect("spec"),
    )
    .expect("spec_of");
    assert_eq!(spec.pos, [10, 64, -20]);
    let t = target_of(&d.join("data"), &spec).expect("target");
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_| {});
    let crew = crew_of(t, Arc::new(|| 1_000.0), log, Vec::new());
    {
        let mut job = crew.job();
        let l = &mut job.f.ledger;
        l.peak.set("Ba".into(), 5.0);
        l.peak_ever.set("Ba".into(), 5.0);
        l.loose_ever.set("Bb".into(), 2.0);
    }
    let o = DetailOpts {
        reset: true,
        since_ms: 0.0,
        leftover: None,
        cells: Some(vec![[1, 70, 2]]),
        items: true,
    };
    let b = build_detail(&crew, &o);
    // the progress line's read: the status (its temps without reset), then the ledger's status with the reset
    assert_eq!(
        b.get("status").get("temps").get("peak").to_string(),
        r#"{"bot":"Ba","n":5}"#
    );
    assert_eq!(
        b.get("temps").get("peak").to_string(),
        r#"{"bot":"Ba","n":5}"#
    );
    assert_eq!(
        build_detail(&crew, &DetailOpts::default())
            .get("temps")
            .get("peak")
            .to_string(),
        r#"{"bot":null,"n":0}"#,
        "reset: a new period"
    );
    assert_eq!(b.get("peakByBot").to_string(), r#"{"Ba":5}"#);
    assert_eq!(b.get("looseByBot").to_string(), r#"{"Bb":2}"#);
    let keys: Vec<&str> = match b.get("status") {
        Json::Obj(o) => o.iter().map(|(k, _)| k.as_str()).collect(),
        _ => Vec::new(),
    };
    assert_eq!(
        keys,
        [
            "temps", "stage", "time", "work", "claimed", "parked", "right", "total", "stats",
            "frontier", "result"
        ],
        "job.js status() keys in order"
    );
    let tk: Vec<&str> = match b.get("temps") {
        Json::Obj(o) => o.iter().map(|(k, _)| k.as_str()).collect(),
        _ => Vec::new(),
    };
    assert_eq!(
        tk,
        [
            "inPlace",
            "pending",
            "due",
            "kept",
            "loose",
            "looseEver",
            "looseOver2s",
            "looseHow",
            "peak",
            "peakEver",
            "over2",
            "n",
            "byHow"
        ],
        "temps.js status() keys in order"
    );
    assert_eq!(
        b.get("temps").get("n").to_string(),
        r#"{"intended":0,"placed":0,"never":0,"removed":0,"replaced":0,"released":0,"orphaned":0,"kept":0,"failed":{}}"#
    );
    let _ = std::fs::remove_dir_all(&d);
}
