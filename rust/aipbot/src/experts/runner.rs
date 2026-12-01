//! src/experts/runner.js: a trained skill expert on a live bot: observe, ask the policy, run the chosen command through the action layer,
//! until the bot is at the target, the budget is spent, it is stopped, or it has made no progress for long enough (the simulator's episode).

use super::features::{self, Layout, Obs};
use super::jsx::Rand;
use super::policy::{choose, forward, Model};
use super::space::{Base, Cand, ExpertSpace};
use crate::nav::env::{exec, Env, ExecO, R};
use crate::proto::json::Json;
use crate::skills::runner::j;

/// steps without a step of 2 blocks closer: then the policy is sampled instead of followed greedily; the same again: give up
pub const PATIENCE: u32 = 25;
pub const IMPROVE: f64 = 2.0;

fn fatal(r: &str) -> bool {
    matches!(r, "died" | "disconnected" | "cancelled")
}

/// What the runner asks of the space (space.js ExpertSpace over SkillSpace).
pub trait RunSpace: Send {
    fn set_target(&mut self, t: [i32; 3]);
    fn remember(&mut self, c: [i32; 3]);
    /// `observe(progress, last, killed, clock)`: the observation, and the candidates it shows
    fn observe(&mut self, last_reason: &str, last_ticks: f64, step: f64) -> Obs;
    fn cand(&self, k: usize) -> Option<Cand>;
}

/// ExpertSpace over a SkillSpace.
pub struct Spaced<B: Base> {
    pub base: B,
    pub ex: ExpertSpace,
    pub layout: Layout,
    cands: Vec<Cand>,
}

impl<B: Base> Spaced<B> {
    pub fn new(base: B, layout: Layout) -> Spaced<B> {
        Spaced {
            base,
            ex: ExpertSpace::default(),
            layout,
            cands: Vec::new(),
        }
    }
}

impl<B: Base> RunSpace for Spaced<B> {
    fn set_target(&mut self, t: [i32; 3]) {
        self.ex.set_target(Some(t));
    }
    fn remember(&mut self, c: [i32; 3]) {
        self.ex.remember(c);
    }
    fn observe(&mut self, last_reason: &str, last_ticks: f64, step: f64) -> Obs {
        let o = self.base.observe(last_reason, last_ticks, step);
        self.cands = self.base.cands().to_vec();
        let me = ExpertSpace::here(self.base.position());
        let k = self.base.k();
        self.ex.observe(&self.layout, o, me, &self.cands, k)
    }
    fn cand(&self, k: usize) -> Option<Cand> {
        self.cands.get(k).cloned()
    }
}

/// A stand-in for the network: (observation, sample) -> candidate index
pub type Decide<'a> = &'a mut (dyn FnMut(&Obs, bool) -> i32 + Send);

/// The runner's options (runner.js `o`).
pub struct RunO<'a> {
    pub names: &'a [String],
    pub layout: &'a Layout,
    pub max_steps: Option<f64>,
    pub max_ms: Option<f64>,
    /// a stand-in for the network (tests): (observation, sample) -> candidate index
    pub decide: Option<Decide<'a>>,
}

/// runner.js `run(ex, target, o)`: {ok, reason?, steps, dist, sampled, thinkMs, thinkMaxMs, trace}.
pub async fn run(
    env: &mut dyn Env,
    model: &Model,
    space: &mut dyn RunSpace,
    target: [i32; 3],
    o: RunO<'_>,
    rnd: &mut dyn Rand,
) -> Json {
    let reach = model.reach;
    let max_steps = o.max_steps.filter(|m| *m != 0.0).unwrap_or(model.max_steps);
    let max_ms = o.max_ms.filter(|m| *m != 0.0).unwrap_or(180000.0);
    let t0 = env.now();
    let dist = |c: [i32; 3]| {
        let (x, y, z) = (
            f64::from(c[0] - target[0]),
            f64::from(c[1] - target[1]),
            f64::from(c[2] - target[2]),
        );
        (x * x + y * y + z * z).sqrt()
    };
    let mut last: (String, f64) = ("ok".into(), 0.0);
    let mut best = dist(env.here());
    let (mut since, mut sample, mut stalls, mut steps, mut sampled) =
        (0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut think, mut think_max) = (0.0f64, 0.0f64);
    let mut trace: Vec<Json> = Vec::new();
    let mut decide = o.decide;
    let res = |ok: bool,
               reason: Option<&str>,
               steps: u32,
               d: f64,
               sampled: u32,
               think: f64,
               think_max: f64,
               trace: &Vec<Json>| {
        let mut kv = vec![("ok", j::b(ok))];
        if let Some(r) = reason {
            kv.push(("reason", j::s(r)));
        }
        kv.extend([
            ("steps", j::n(f64::from(steps))),
            ("dist", j::n(d)),
            ("sampled", j::n(f64::from(sampled))),
            ("thinkMs", j::n(think)),
            ("thinkMaxMs", j::n(think_max)),
            ("trace", j::a(trace.clone())),
        ]);
        j::o(kv)
    };
    space.set_target(target);
    while f64::from(steps) < max_steps {
        if env.cancel().is_set() {
            return res(
                false,
                Some("cancelled"),
                steps,
                dist(env.here()),
                sampled,
                think,
                think_max,
                &trace,
            );
        }
        let here = env.here();
        let d = dist(here);
        if d <= reach {
            return res(true, None, steps, d, sampled, think, think_max, &trace);
        }
        if env.now() - t0 > max_ms {
            return res(
                false,
                Some("timeout"),
                steps,
                d,
                sampled,
                think,
                think_max,
                &trace,
            );
        }
        if d < best - IMPROVE {
            best = d;
            since = 0;
            stalls = 0;
            sample = 0;
        } else {
            since += 1;
        }
        if since >= PATIENCE {
            since = 0;
            stalls += 1;
            if stalls >= 2 {
                return res(
                    false,
                    Some("stuck"),
                    steps,
                    d,
                    sampled,
                    think,
                    think_max,
                    &trace,
                );
            }
            sample = PATIENCE;
        }
        let tk = env.now();
        let obs = space.observe(&last.0, last.1, f64::from(steps));
        let pick = match decide.as_mut() {
            Some(f) => f(&obs, sample > 0),
            None => {
                let c = features::ctx(o.layout, &obs, o.names, &model.rel, model.anon);
                let (cand, mask) = features::cands(
                    o.layout,
                    &obs,
                    o.names,
                    &model.rel,
                    model.anon,
                    model.actions.as_deref(),
                );
                match c {
                    Ok(c) => {
                        let (logits, _) = forward(model, &c, &cand, &mask);
                        choose(&logits, &mask, sample > 0, rnd)
                    }
                    Err(_) => -1,
                }
            }
        };
        let dt = env.now() - tk;
        think += dt;
        think_max = f64::max(think_max, dt);
        if sample > 0 {
            sample -= 1;
            sampled += 1;
        }
        let Some(cd) = usize::try_from(pick).ok().and_then(|k| space.cand(k)) else {
            env.sleep(200.0).await;
            last = ("invalid_args".into(), 1.0);
            steps += 1;
            continue;
        };
        space.remember(here);
        let r = if cd.cmd == "wait" {
            let t = cd
                .args
                .get("ticks")
                .num()
                .filter(|t| *t != 0.0)
                .unwrap_or(40.0);
            env.sleep(t * 50.0).await;
            R {
                ok: true,
                reason: None,
                detail: Json::Null,
                ticks: Some(t),
            }
        } else {
            exec(env, &cd.cmd, cd.args.clone(), ExecO::default()).await
        };
        last = (
            if r.ok {
                "ok".into()
            } else {
                r.reason().to_string()
            },
            f64::max(r.ticks.filter(|t| *t != 0.0).unwrap_or(1.0), 1.0),
        );
        if trace.len() < 400 {
            trace.push(j::a(vec![
                j::s(&cd.cmd),
                j::s(if r.ok { "ok" } else { r.reason() }),
            ]));
        }
        if !r.ok && fatal(r.reason()) {
            let dd = dist(env.here());
            return res(
                false,
                Some(r.reason()),
                steps + 1,
                dd,
                sampled,
                think,
                think_max,
                &trace,
            );
        }
        steps += 1;
    }
    let d = dist(env.here());
    if d <= reach {
        res(true, None, steps, d, sampled, think, think_max, &trace)
    } else {
        res(
            false,
            Some("timeout"),
            steps,
            d,
            sampled,
            think,
            think_max,
            &trace,
        )
    }
}
