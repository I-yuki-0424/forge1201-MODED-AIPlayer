//! jobs.js `deleteJob(id)` and `repairJob(id)` for the host's build jobs (unit a3b, docs/proposed/bot-rust/unit-a3b.md).
//!
//! `delete_job`: as jobs.js, only a job that is not active (`ready` counts as deletable, `running` and `paused` do not: "cancel it first");
//! its bots are released (their orders cancelled, their record's job cleared), the job leaves the registry and its immutable blueprint copy
//! (`<data>/jobs/<file>`, the name checked again by `nbt_name_ok`: never a path outside the data dir's jobs/) is removed.
//! `repair_job`: every stuck unit is requeued (crew.js `requeueStuck(now)`: no filter, the operator's repair retries all); when some were,
//! the job's quick repairs start over (`repairs = 0`), a finished job runs again (`state = 'paused'; startJob(id)`: its crew gets new
//! orders), and a running job's idle bots get theirs. Answer `{requeued, job}` as jobs.js.

use super::builder::build_view;
use super::proto::{nbt_name_ok, Error};
use super::{lock, Inner};
use crate::proto::json::Json;
use crate::skills::runner::j;

/// jobs.js ACTIVE minus `ready` (deleteJob: `!ACTIVE.has(state) || state === 'ready'`).
fn deletable(state: &str) -> bool {
    !matches!(state, "running" | "paused")
}

impl super::Service {
    /// jobs.js `deleteJob(id)` of a build job.
    pub(super) fn build_delete(&self, id: &str) -> Result<Json, Error> {
        let file = {
            let mut g = lock(&self.inner);
            let mut r = lock(&self.builds);
            let i = r
                .jobs
                .iter()
                .position(|j| j.id == id)
                .ok_or_else(|| Error::new("not_found", format!("no build job {id}")))?;
            if !deletable(&r.jobs[i].state) {
                return Err(Error::new(
                    "conflict",
                    format!("job is {}: cancel it first", r.jobs[i].state),
                ));
            }
            let jb = r.jobs.remove(i);
            release(&mut g, &jb.id, &jb.bots);
            super::Service::dirty(&mut g);
            jb.spec.get("file").str().map(str::to_string)
        };
        if let Some(f) = file.filter(|f| nbt_name_ok(f)) {
            let _ = std::fs::remove_file(self.cfg.data.join("jobs").join(f));
        }
        self.note("info", &format!("job {id} deleted"));
        Ok(j::o(vec![("ok", j::b(true)), ("id", j::s(id))]))
    }

    /// jobs.js `repairJob(id)` of a build job.
    pub(super) fn build_repair(&self, id: &str) -> Result<Json, Error> {
        let now = self.clocks.wall();
        let (n, v, restarted) = {
            let mut g = lock(&self.inner);
            let mut r = lock(&self.builds);
            let jb = r
                .jobs
                .iter_mut()
                .find(|j| j.id == id)
                .ok_or_else(|| Error::new("not_found", format!("no build job {id}")))?;
            let n = crate::work::builder::job::lk(&jb.sh.ledger).requeue_stuck(now, &mut |_| true);
            let mut restarted = false;
            if n > 0 {
                jb.repairs = 0;
                jb.repair_at = None;
                if jb.state == "finished" {
                    jb.state = "running".into();
                    jb.ended = None;
                    restarted = true;
                }
                if jb.state == "running" {
                    for bi in 0..jb.bots.len() {
                        let b = &jb.bots[bi];
                        if !b.running && b.resume_at.is_none() {
                            self.order_worker(&mut g, jb, bi);
                        }
                    }
                }
            }
            super::Service::dirty(&mut g);
            (n, build_view(jb, false), restarted)
        };
        if restarted {
            self.note(
                "info",
                &format!("job {id}: repaired, {n} units requeued, running again"),
            );
        }
        Ok(j::o(vec![("requeued", j::i(n as i64)), ("job", v)]))
    }
}

/// jobs.js `_release(job)`: every bot's order cancelled, its record's job cleared when it is this one.
fn release(g: &mut Inner, id: &str, bots: &[super::builder::BBot]) {
    for b in bots {
        b.cancel.cancel();
        if let Some(rec) = g.bots.get_mut(&b.name) {
            if rec.job.str() == Some(id) {
                rec.job = Json::Null;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::builder::{BBot, BJob, LEASE_MS};
    use super::super::proto::{parse, Method};
    use super::super::{Config, Service};
    use super::*;
    use crate::skills::runner::Cancel;
    use crate::work::builder::cells::Abs;
    use crate::work::builder::job::{create_build_job, ledger_opts, lk, CrewLedger};
    use crate::work::builder::plan;
    use crate::work::jobs::crew::{Pos, RegionSpec};
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aipbot-a3b-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("jobs")).expect("tmp dir");
        d
    }

    fn svc(d: &std::path::Path) -> Arc<Service> {
        let cfg = Config::from_args(&[
            "--socket".into(),
            d.join("h.sock").display().to_string(),
            "--data".into(),
            d.display().to_string(),
            "--server".into(),
            "127.0.0.1:1".into(),
        ])
        .expect("config");
        Service::new(cfg).expect("service")
    }

    /// A build job of three stone cells, its blueprint file `jobs/<file>`, in `state`, with an offline bot `Bd1`.
    fn job(s: &Service, id: &str, file: &str, state: &str) {
        let cells: Vec<Abs> = (0..3)
            .map(|x| Abs {
                p: [x, 64, 0],
                block: "stone".into(),
                props: Default::default(),
            })
            .collect();
        let clock: crate::work::builder::job::Clock = Arc::new(|| 0.0);
        let sh = create_build_job(
            &cells,
            [0, 64, 0],
            ledger_opts(LEASE_MS, None),
            &plan::Opts::default(),
            clock,
        )
        .expect("job");
        std::fs::write(s.cfg.data.join("jobs").join(file), b"x").expect("file");
        lock(&s.builds).jobs.push(BJob {
            id: id.into(),
            name: "t".into(),
            spec: j::o(vec![("file", j::s(file))]),
            summary: Json::Null,
            state: state.into(),
            created: 0.0,
            started: 0.0,
            ended: None,
            sh,
            bots: vec![BBot {
                name: "Bd1".into(),
                order: 0,
                cancel: Cancel::default(),
                running: false,
                ended: None,
                last: None,
                resume_at: None,
                cool: 0,
                retired: None,
                idle_since: None,
                auto_tries: 0,
            }],
            repairs: 3,
            repair_at: None,
            diff: None,
            dim: None,
            recent: Arc::new(Mutex::new(VecDeque::new())),
            pushed: state.into(),
        });
    }

    fn req(m: &str, a: &str) -> String {
        format!(r#"{{"v":1,"id":7,"m":"{m}","a":{a}}}"#)
    }

    #[test]
    fn a3b_delete_and_repair_parse() {
        for m in ["delete_job", "repair_job"] {
            let r = parse(&req(m, r#"{"id":"j3"}"#)).expect(m);
            match (m, r.m) {
                ("delete_job", Method::DeleteJob { id })
                | ("repair_job", Method::RepairJob { id }) => {
                    assert_eq!(id, "j3")
                }
                (m, o) => panic!("{m}: {o:?}"),
            }
        }
    }

    #[test]
    fn a3b_bad_job_ids_are_refused() {
        for m in ["delete_job", "repair_job"] {
            for a in [
                r#"{"id":"../state.json"}"#,
                r#"{"id":"j3/.."}"#,
                r#"{"id":3}"#,
                r#"{}"#,
                r#"{"id":"j3","file":"x.nbt"}"#,
                r#"{"id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
            ] {
                assert!(parse(&req(m, a)).is_err(), "{m} {a}");
            }
        }
    }

    #[test]
    fn a3b_delete_removes_a_finished_job_and_its_file() {
        let d = tmp("del");
        let s = svc(&d);
        job(&s, "j5", "b1-1.nbt", "finished");
        let v = s.build_delete("j5").expect("deleted");
        assert_eq!(v.get("ok").bool(), Some(true));
        assert!(!s.is_build("j5"));
        assert!(!d.join("jobs").join("b1-1.nbt").exists());
        assert_eq!(
            s.build_delete("j5").err().map(|e| e.code),
            Some("not_found")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a3b_delete_refuses_an_active_job() {
        let d = tmp("act");
        let s = svc(&d);
        job(&s, "j6", "b1-2.nbt", "running");
        job(&s, "j7", "b1-3.nbt", "paused");
        job(&s, "j8", "b1-4.nbt", "ready");
        for id in ["j6", "j7"] {
            let Err(e) = s.build_delete(id) else {
                panic!("{id} refused")
            };
            assert_eq!(e.code, "conflict");
            assert!(s.is_build(id));
        }
        assert!(d.join("jobs").join("b1-2.nbt").exists());
        // ready is deletable (jobs.js: `!ACTIVE.has(state) || state === 'ready'`)
        assert!(s.build_delete("j8").is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a3b_delete_never_removes_outside_jobs() {
        let d = tmp("esc");
        let s = svc(&d);
        std::fs::write(d.join("state.json"), b"{}").expect("state");
        job(&s, "j9", "b1-5.nbt", "cancelled");
        // a spec whose file is not a plain jobs/ name (it never is: build_from checks it) is left alone
        lock(&s.builds).jobs[0].spec = j::o(vec![("file", j::s("../state.json"))]);
        assert!(s.build_delete("j9").is_ok());
        assert!(d.join("state.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a3b_repair_requeues_stuck_units_and_restarts_a_finished_job() {
        let d = tmp("rep");
        let s = svc(&d);
        job(&s, "j4", "b1-6.nbt", "finished");
        // nothing stuck: nothing changes
        let v = s.build_repair("j4").expect("repair");
        assert_eq!(v.get("requeued").num(), Some(0.0));
        assert_eq!(v.get("job").get("state").str(), Some("finished"));
        // a ledger with one stuck unit (one attempt allowed, a hookless region)
        {
            let r = lock(&s.builds);
            let mut l = lk(&r.jobs[0].sh.ledger);
            *l = CrewLedger::new(ledger_opts(LEASE_MS, Some(1.0)));
            l.add_region(RegionSpec::<Json>::new("b0", Pos { x: 0.0, z: 0.0 }, 1, 1))
                .expect("region");
            let mut stuck = false;
            for t in 0..8 {
                let now = 10000.0 * f64::from(t);
                if let Some(c) = l.claim("Bd1", Pos { x: 0.0, z: 0.0 }, now, 1.0) {
                    let u = c.units[0].unit;
                    l.fail("Bd1", &c.region, u, "cannot_place", now, &Json::Null);
                }
                if !l.stuck.is_empty() {
                    stuck = true;
                    break;
                }
            }
            assert!(stuck, "a stuck unit");
        }
        let v = s.build_repair("j4").expect("repair");
        assert_eq!(v.get("requeued").num(), Some(1.0));
        assert_eq!(v.get("job").get("state").str(), Some("running"));
        {
            let r = lock(&s.builds);
            assert_eq!(r.jobs[0].repairs, 0);
            assert!(lk(&r.jobs[0].sh.ledger).stuck.is_empty());
        }
        assert_eq!(
            s.build_repair("nope").err().map(|e| e.code),
            Some("not_found")
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
