//! L4 of the reflex watcher (docs/proposed/bot-rust/work-bot.md section 8): one recorded connection file replayed through `rec::follow`
//! (the recorded bot, its commands' inputs as recorded), with the reflexes' own inputs taken out of the recording and produced by the Rust
//! [`Watcher`] instead, at the JS moments: its check at every physicsTick (after the step, before the position update), its first
//! synchronous part there, its microtask continuations after the update, its timers at the recorded fire times (FORMAT 7 `timer` kind
//! `sleep` with `rx`), its digs at the recorded dig timers.
//!
//! What is compared: the tick at which each reflex fires and its kind (the recorded `bot` `__preempt` true), the moment it lets go (`false`),
//! every packet in between and the body and client state at every tick (rec::follow's checks), and (FORMAT 7) what it reported (`fact`
//! `reflex`: onEvent's names and details). A reflex run is exact when all of these hold over its window. Ticks where the Rust watcher fires
//! and the JS one did not are false fires.
//!
//! A FORMAT 5 or 6 file records the fire ticks and the reflex's inputs but not its timers: a reflex that sleeps cannot be resumed at the
//! JS moment there, so its later part is reported as `untimed` (not compared) and only the fire tick, the synchronous part and the first
//! checkpoint are compared.

use super::watch::{Cx, Wait, Wake, Watcher};
use super::Pack;
use crate::bot::Kit;
use crate::nav::l4::BotRules;
use crate::proto::json::Json;
use crate::rec::corpus::{self, Event};
use crate::rec::follow::{Follow, Report};
use crate::skills::options::Rules;
use crate::skills::runner::j;
use std::path::Path;
use std::sync::Arc;

/// One reflex window (a recorded one, or a Rust fire the recording does not have).
#[derive(Clone, Debug, Default)]
pub struct RunCheck {
    /// the tick it fired at
    pub k: u64,
    pub rec_kind: Option<String>,
    pub rust_kind: Option<String>,
    /// recorded inputs of the reflex taken out of the replay
    pub rec_inputs: u64,
    pub exact: bool,
    /// the first difference
    pub why: Option<String>,
    /// FORMAT < 7: the reflex slept and its timers are not recorded
    pub untimed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ReflexReport {
    pub file: String,
    pub format: i64,
    pub runs: Vec<RunCheck>,
    /// the whole file's rec::follow report (L2 checks with the Rust reflexes)
    pub follow: Report,
    pub skipped: Option<String>,
    /// FORMAT 7 onEvent records compared / differing
    pub events: u64,
    pub events_bad: u64,
    /// the first differing onEvent records (recorded | rust)
    pub event_diffs: Vec<String>,
}

fn bad_total(r: &Report) -> u64 {
    r.bad_by_group.values().sum::<u64>()
        + r.body_bad
        + r.client_bad
        + r.crosshair_bad
        + r.dig_time_bad
        + r.held_bad
        + r.net_bad
}

/// The JSON of an onEvent detail with the keys the Rust port does not reproduce left out (`by`, `last`: the JS runner's tags; `at` of
/// `reflex_end`: the wall clock).
fn comparable(name: &str, d: &Json) -> String {
    let mut kv: Vec<(&str, Json)> = Vec::new();
    for (k, v) in d.obj() {
        if matches!(k.as_str(), "by" | "last") || (name == "reflex_end" && k == "at") {
            continue;
        }
        kv.push((k.as_str(), v.clone()));
    }
    format!("{name} {}", j::o(kv))
}

struct State {
    w: Option<Watcher>,
    rules: Rules,
    br: BotRules,
    pack: Pack,
    events: Vec<(String, Json)>,
    rec_events: std::collections::VecDeque<String>,
    /// recorded preempt (inside a recorded window)
    rec_on: bool,
    /// the Rust watcher fired at this tick (kind), not yet matched
    fire: Option<(u64, String)>,
    cur: Option<RunCheck>,
    /// a window to grade at the next tick (its last packets are paired by then): (check, bad count at its start)
    grade: Option<(RunCheck, u64)>,
    bad0: u64,
    tick_k: u64,
    format: i64,
    /// the current window's reflex sleeps and the file has no reflex timers (FORMAT < 7)
    untimed: bool,
    /// since the fire tick, before the next macrotask (an `in`, a tick, a timer): the reflex's synchronous part and its first checkpoint,
    /// which the Rust watcher produced
    timed_part: bool,
}

impl State {
    fn rules(&self) -> Rules {
        let mut r = self.rules.clone();
        r.no_vines = self.br.no_vines;
        r
    }
    fn now(fl: &Follow) -> f64 {
        fl.bot.act.at.wall.floor()
    }
    fn with_cx<R>(
        &mut self,
        fl: &mut Follow,
        f: impl FnOnce(&mut Watcher, &mut Cx<'_>) -> R,
    ) -> Option<R> {
        let rules = self.rules();
        self.pack.reserve = self.br.reserve.clone();
        let now = Self::now(fl);
        let w = self.w.as_mut()?;
        let mut cx = Cx {
            bot: &mut fl.bot,
            rules: &rules,
            pack: &self.pack,
            now,
            events: &mut self.events,
            view: None,
        };
        Some(f(w, &mut cx))
    }
    fn active(&self) -> bool {
        self.w.as_ref().is_some_and(Watcher::active)
    }
    fn note(&mut self, why: String) {
        if let Some(c) = self.cur.as_mut() {
            if c.why.is_none() {
                c.why = Some(why);
            }
        }
    }
    /// Compares the Rust onEvent records made so far with the recorded ones (FORMAT 7).
    fn events(&mut self, rep: &mut ReflexReport) {
        if self.format < 7 {
            self.events.clear();
            return;
        }
        while !self.events.is_empty() && !self.rec_events.is_empty() {
            let (n, d) = self.events.remove(0);
            let r = self.rec_events.pop_front().unwrap_or_default();
            let g = comparable(&n, &d);
            rep.events += 1;
            if g != r {
                rep.events_bad += 1;
                if rep.event_diffs.len() < 8 {
                    rep.event_diffs.push(format!("recorded {r} | rust {g}"));
                }
                self.note(format!("onEvent: recorded {r} | rust {g}"));
            }
        }
    }
}

/// Replays one connection file with the Rust reflexes (module doc).
pub fn replay(path: &Path, kit: &Arc<Kit>) -> Result<ReflexReport, String> {
    let mut rep = ReflexReport {
        file: path.display().to_string(),
        ..ReflexReport::default()
    };
    let mut fl = Follow::new(kit, &rep.file, 0);
    let site = Arc::new(super::l4::ReplayTemps {
        reg: std::sync::Mutex::new(crate::nav::l4::Replica::default()),
        avoid: false,
    });
    let mut st = State {
        w: None,
        rules: Rules::work(site.clone()),
        br: BotRules::default(),
        pack: super::l4::corpus_pack(),
        events: Vec::new(),
        rec_events: Default::default(),
        rec_on: false,
        fire: None,
        cur: None,
        grade: None,
        bad0: 0,
        tick_k: 0,
        format: 0,
        untimed: false,
        timed_part: false,
    };
    let mut rd = corpus::Reader::open(path)?;
    while let Some(ev) = rd.next() {
        let ev = ev?;
        let line = rd.line_no;
        if let Event::Hello(h) = &ev {
            rep.format = h.format;
            st.format = h.format;
            if h.format < 5 {
                rep.skipped = Some(format!("FORMAT {} (no `bot` events)", h.format));
                return Ok(rep);
            }
            if !fl.hello(h, path, kit)? {
                rep.skipped = fl.r.skipped.clone();
                return Ok(rep);
            }
            continue;
        }
        if matches!(&ev, Event::In(_) | Event::Tick(_))
            || matches!(&ev, Event::Other { kind, .. } if kind == "timer")
        {
            st.timed_part = false;
        }
        match &ev {
            Event::Other { kind, obj } if kind == "bot" && !obj.has("c") => {
                let n = obj.get("n").str().unwrap_or("");
                let v = obj.get("v");
                st.br.apply(n, v);
                match n {
                    "__preempt" => {
                        let on = v.bool() == Some(true);
                        if st.w.is_none() {
                            // attach (bots.js addBot): `bot.__preempt = false`
                            st.w = Some(Watcher::attach(&fl.bot, &st.rules()));
                        } else if on && !st.rec_on {
                            st.rec_on = true;
                            let k = obj.get("k").int().unwrap_or(0) as u64;
                            let mut c = RunCheck {
                                k,
                                ..RunCheck::default()
                            };
                            match st.fire.take() {
                                Some((fk, kind)) if fk == k => c.rust_kind = Some(kind),
                                Some((fk, kind)) => {
                                    c.rust_kind = Some(kind);
                                    c.why =
                                        Some(format!("rust fired at tick {fk}, recorded at {k}"));
                                }
                                None => c.why = Some(format!("rust did not fire at tick {k}")),
                            }
                            st.bad0 = bad_total(&fl.r);
                            c.untimed = st.untimed;
                            st.cur = Some(c);
                        } else if !on && st.rec_on {
                            st.rec_on = false;
                            let active = st.active();
                            let wait = st.w.as_ref().and_then(Watcher::wait);
                            if active {
                                st.note(format!(
                                    "rust still running ({wait:?}) when the JS let go"
                                ));
                            }
                            if let Some(mut c) = st.cur.take() {
                                c.untimed |= st.untimed;
                                st.grade = Some((c, st.bad0));
                            }
                            st.untimed = false;
                        }
                    }
                    "__builderOwns" => {
                        if let Some(w) = st.w.as_mut() {
                            w.builder_owns = v.bool() == Some(true);
                        }
                    }
                    "__noReflexUntil" => {
                        if let Some(w) = st.w.as_mut() {
                            w.no_reflex_until = v.num().unwrap_or(0.0);
                        }
                    }
                    _ => {}
                }
                fl.event(line, &ev);
            }
            Event::Other { kind, obj } if kind == "temps" => {
                site.apply(obj);
                fl.event(line, &ev);
            }
            Event::Other { kind, obj }
                if kind == "fact" && obj.get("k").str() == Some("reflex") && !obj.has("c") =>
            {
                let v = obj.get("v");
                let n = v.get("n").str().unwrap_or("");
                if n == "reflex" {
                    if let Some(c) = st.cur.as_mut() {
                        if c.rec_kind.is_none() {
                            c.rec_kind = v.get("d").get("kind").str().map(str::to_string);
                        }
                    }
                }
                st.rec_events.push_back(comparable(n, v.get("d")));
                fl.event(line, &ev);
                st.events(&mut rep);
            }
            // the reflex's own inputs: produced by the Rust watcher
            Event::Other { kind, obj }
                if st.rec_on
                    && (!st.untimed || st.timed_part)
                    && !obj.has("c")
                    && matches!(kind.as_str(), "ctl" | "look" | "call" | "frame") =>
            {
                if let Some(c) = st.cur.as_mut() {
                    c.rec_inputs += 1;
                }
            }
            Event::Other { kind, obj }
                if kind == "timer"
                    && obj.get("kind").str() == Some("sleep")
                    && obj.has("rx")
                    && !obj.has("c") =>
            {
                fl.event(line, &ev);
                let ms = obj.get("ms").num().unwrap_or(f64::NAN);
                match st.w.as_ref().and_then(Watcher::wait) {
                    Some(Wait::Sleep { ms: m, .. }) if m == ms => {}
                    Some(Wait::Tick { .. }) if ms == 120.0 => {}
                    w => st.note(format!(
                        "line {line}: the recorded reflex timer ({ms} ms) fired, rust waits {w:?}"
                    )),
                }
                st.with_cx(&mut fl, |w, cx| w.resume(cx, Wake::Timer));
                st.events(&mut rep);
            }
            Event::Tick(tk) => {
                // the window of the previous reflex is graded now (its packets are paired)
                if let Some((mut c, b0)) = st.grade.take() {
                    let bad = bad_total(&fl.r) - b0;
                    if bad > 0 && c.why.is_none() {
                        c.why = Some(format!(
                            "{bad} differences in the window; first: {:?}",
                            fl.r.first.last().map(|x| &x.1)
                        ));
                    }
                    c.exact = c.why.is_none() && !c.untimed && kinds_agree(&c);
                    rep.runs.push(c);
                }
                if let Some((k, kind)) = st.fire.take() {
                    rep.runs.push(RunCheck {
                        k,
                        rust_kind: Some(kind),
                        why: Some("false fire: the JS watcher did not fire".into()),
                        ..RunCheck::default()
                    });
                }
                if st.rec_on && !st.active() && !st.untimed {
                    st.note(format!(
                        "rust let go before tick {} (the JS still runs)",
                        tk.k
                    ));
                }
                fl.event(line, &ev);
                st.tick_k = tk.k;
                // an untimed window: the JS reflex still has the body (its watcher returns at once while one runs)
                let fired = if st.untimed && st.rec_on {
                    None
                } else {
                    st.with_cx(&mut fl, |w, cx| {
                        w.tick(cx).then(|| w.last_fired.unwrap_or(""))
                    })
                    .flatten()
                };
                if let Some(kind) = fired {
                    st.timed_part = true;
                    st.fire = Some((tk.k, kind.to_string()));
                }
                if st.w.as_ref().is_some_and(|w| w.micro_due) {
                    // the microtask checkpoint comes after the tick's position update
                    let mark = Event::Other {
                        kind: "rx-checkpoint".into(),
                        obj: j::o(vec![("t", j::n(tk.t))]),
                    };
                    fl.event(line, &mark);
                    st.with_cx(&mut fl, |w, cx| w.checkpoint(cx));
                }
                // FORMAT < 7: a reflex that sleeps cannot be resumed at the JS moment; from here its recorded inputs drive the bot
                if st.format < 7
                    && st.w.as_ref().is_some_and(|w| {
                        matches!(
                            w.wait(),
                            Some(Wait::Sleep { .. } | Wait::Tick { .. } | Wait::Dig)
                        )
                    })
                {
                    if let Some(w) = st.w.as_mut() {
                        w.abandon();
                    }
                    st.untimed = true;
                }
                st.events(&mut rep);
            }
            Event::In(p) => {
                fl.event(line, &ev);
                if p.name == "update_health" {
                    let now = State::now(&fl);
                    if let Some(w) = st.w.as_mut() {
                        w.health(&fl.bot, now);
                    }
                }
            }
            _ => fl.event(line, &ev),
        }
        // a dig the reflex waits for ended (the recorded dig timer, or the block changed)
        if st.w.as_ref().is_some_and(|w| w.wait() == Some(Wait::Dig))
            && fl.bot.act.digger.target().is_none()
        {
            st.with_cx(&mut fl, |w, cx| w.resume(cx, Wake::Dig));
            st.events(&mut rep);
        }
    }
    fl.finish();
    if let Some((mut c, b0)) = st.grade.take() {
        if bad_total(&fl.r) > b0 && c.why.is_none() {
            c.why = Some("differences in the window".into());
        }
        c.exact = c.why.is_none() && !c.untimed && kinds_agree(&c);
        rep.runs.push(c);
    }
    if let Some(mut c) = st.cur.take() {
        c.why
            .get_or_insert_with(|| "the file ended inside the reflex".into());
        rep.runs.push(c);
    }
    rep.follow = fl.r;
    Ok(rep)
}

/// A no-material fall fires and lets go inside the listener: the recorded `true` / `false` come in one tick; this helper says whether a
/// check's kinds agree (FORMAT < 7 has no recorded kind: the Rust kind stands).
pub fn kinds_agree(c: &RunCheck) -> bool {
    c.rec_kind.is_none() || c.rec_kind == c.rust_kind
}
