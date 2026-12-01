//! src/rl/live_board.js: the live view of the training bots for a human watcher (tools/train-dash reads `<root>/<base>.live.json`): what each
//! bot does now, success rates over a rolling window, how far its choices are from a uniform pick among the candidates offered, and warnings.
//! The JS reads the bot objects when it writes; here each bot's environment thread hands its body view in ([`LiveBoard::body`]).

use super::events::now_ms;
use super::js::{self, js_round, Json};

pub const WINDOW: usize = 200;
pub const RECENT: usize = 20;

/// `Math.round(v * 10 ** n) / 10 ** n`
pub fn round(v: f64, n: i32) -> f64 {
    let p = 10f64.powi(n);
    js_round(v * p) / p
}

/// One finished command in the ring.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub t: f64,
    pub episode: i64,
    pub cmd: String,
    pub label: String,
    pub ok: bool,
    pub reason: String,
    pub ms: f64,
    pub ticks: f64,
    pub reward: f64,
    pub offered: Vec<String>,
    pub pos: Option<[f64; 3]>,
}

/// The command running now.
#[derive(Clone, Debug, PartialEq)]
pub struct Cur {
    pub cmd: String,
    pub label: String,
    pub index: Json,
    pub offered: Vec<String>,
    pub t: f64,
}

/// What the snapshot shows of a bot's body (`body` of the JS snapshot), refreshed by the bot's thread.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyView {
    pub pos: [f64; 3],
    pub health: f64,
    pub food: Json,
    pub dim: Json,
    pub time: Json,
    pub sleeping: bool,
}

#[derive(Clone, Debug)]
pub struct BotRow {
    pub name: String,
    pub episode: i64,
    pub step: i64,
    pub cur: Option<Cur>,
    pub ring: Vec<Row>,
    pub total: (u64, u64),
    pub ep: (f64, f64, f64, f64),
    pub episodes: Vec<Json>,
    pub connected: bool,
    pub lost_why: Option<String>,
    pub start: Json,
    pub body: Option<BodyView>,
}

pub struct LiveBoard {
    pub run: String,
    pub base: String,
    pub window: usize,
    pub bots: Vec<(i64, BotRow)>,
    pub t0: f64,
}

/// Per-command statistics (`LiveBoard.stats`'s `cmds` entries) in insertion order.
#[derive(Clone, Debug, PartialEq, Default)]
struct Per {
    n: f64,
    ok: f64,
    offered_steps: f64,
    uniform: f64,
}

impl LiveBoard {
    pub fn new(run: &str, base: &str) -> LiveBoard {
        LiveBoard {
            run: run.into(),
            base: base.into(),
            window: WINDOW,
            bots: Vec::new(),
            t0: now_ms(),
        }
    }
    fn bot(&mut self, env_id: i64) -> Option<&mut BotRow> {
        self.bots
            .iter_mut()
            .find(|(i, _)| *i == env_id)
            .map(|(_, b)| b)
    }
    pub fn attach(&mut self, env_id: i64, name: &str) {
        let row = BotRow {
            name: name.into(),
            episode: 0,
            step: 0,
            cur: None,
            ring: Vec::new(),
            total: (0, 0),
            ep: (0.0, 0.0, 0.0, now_ms()),
            episodes: Vec::new(),
            connected: true,
            lost_why: None,
            start: Json::Null,
            body: None,
        };
        match self.bot(env_id) {
            Some(b) => *b = row,
            None => self.bots.push((env_id, row)),
        }
    }
    pub fn body(&mut self, env_id: i64, body: Option<BodyView>) {
        if let Some(b) = self.bot(env_id) {
            b.body = body;
        }
    }
    pub fn site(&mut self, env_id: i64, start: Json) {
        if let Some(b) = self.bot(env_id) {
            b.start = start;
        }
    }
    pub fn lost(&mut self, env_id: i64, why: &str) {
        if let Some(b) = self.bot(env_id) {
            b.connected = false;
            b.lost_why = Some(why.chars().take(200).collect());
        }
    }
    /// A command starts.
    #[allow(clippy::too_many_arguments)]
    pub fn begin(
        &mut self,
        env_id: i64,
        episode: i64,
        step: i64,
        cmd: &str,
        label: &str,
        index: Json,
        offered: Vec<String>,
    ) {
        let Some(b) = self.bot(env_id) else { return };
        if episode != b.episode {
            b.episode = episode;
            b.ep = (0.0, 0.0, 0.0, now_ms());
        }
        b.step = step;
        b.cur = Some(Cur {
            cmd: cmd.into(),
            label: label.into(),
            index,
            offered,
            t: now_ms(),
        });
    }
    /// The command ended.
    #[allow(clippy::too_many_arguments)]
    pub fn end(
        &mut self,
        env_id: i64,
        ok: bool,
        reason: &str,
        ms: f64,
        ticks: f64,
        reward: f64,
        nights: f64,
        slept: f64,
    ) {
        let window = self.window;
        let Some(b) = self.bot(env_id) else { return };
        let Some(cur) = b.cur.take() else { return };
        let pos = b
            .body
            .as_ref()
            .map(|v| [round(v.pos[0], 1), round(v.pos[1], 1), round(v.pos[2], 1)]);
        b.ring.push(Row {
            t: now_ms(),
            episode: b.episode,
            cmd: cur.cmd,
            label: cur.label,
            ok,
            reason: if ok { "ok".into() } else { reason.into() },
            ms,
            ticks,
            reward: round(reward, 4),
            offered: cur.offered,
            pos,
        });
        if b.ring.len() > window {
            b.ring.remove(0);
        }
        b.total.0 += 1;
        if ok {
            b.total.1 += 1;
        }
        b.ep.0 += reward;
        b.ep.1 += nights;
        b.ep.2 += slept;
    }
    pub fn episode_end(&mut self, env_id: i64, rec: Json) {
        let Some(b) = self.bot(env_id) else { return };
        b.episodes.push(rec);
        if b.episodes.len() > 10 {
            b.episodes.remove(0);
        }
    }

    /// `LiveBoard.stats(ring, episode)`.
    pub fn stats(ring: &[Row], episode: Option<i64>) -> Json {
        let n = ring.len() as f64;
        let mut by: Vec<(String, Per)> = Vec::new();
        let mut reasons: Vec<(String, f64)> = Vec::new();
        let mut ok = 0.0;
        let entry = |by: &mut Vec<(String, Per)>, c: &str| -> usize {
            match by.iter().position(|(k, _)| k == c) {
                Some(i) => i,
                None => {
                    by.push((c.to_string(), Per::default()));
                    by.len() - 1
                }
            }
        };
        for s in ring {
            if s.ok {
                ok += 1.0;
            }
            let i = entry(&mut by, &s.cmd);
            by[i].1.n += 1.0;
            if s.ok {
                by[i].1.ok += 1.0;
            } else {
                let k = format!("{}:{}", s.cmd, s.reason);
                match reasons.iter_mut().find(|(x, _)| *x == k) {
                    Some(e) => e.1 += 1.0,
                    None => reasons.push((k, 1.0)),
                }
            }
        }
        for s in ring {
            let k = s.offered.len();
            if k == 0 {
                continue;
            }
            let mut cnt: Vec<(&str, f64)> = Vec::new();
            for c in &s.offered {
                match cnt.iter_mut().find(|(x, _)| x == c) {
                    Some(e) => e.1 += 1.0,
                    None => cnt.push((c, 1.0)),
                }
            }
            for (c, m) in cnt {
                let i = entry(&mut by, c);
                by[i].1.offered_steps += 1.0;
                by[i].1.uniform += m / k as f64;
            }
        }
        let opt = |v: Option<f64>| v.map_or(Json::Null, js::num);
        let mut cmds: Vec<(String, f64, Json)> = by
            .iter()
            .map(|(c, e)| {
                (
                    c.clone(),
                    e.n,
                    js::obj(vec![
                        ("n", js::num(e.n)),
                        (
                            "share",
                            js::num(if n > 0.0 { round(e.n / n, 3) } else { 0.0 }),
                        ),
                        ("ok_rate", opt((e.n > 0.0).then(|| round(e.ok / e.n, 3)))),
                        (
                            "offered",
                            js::num(if n > 0.0 {
                                round(e.offered_steps / n, 3)
                            } else {
                                0.0
                            }),
                        ),
                        (
                            "uniform_share",
                            js::num(if n > 0.0 {
                                round(e.uniform / n, 3)
                            } else {
                                0.0
                            }),
                        ),
                        (
                            "bias",
                            opt((e.uniform != 0.0).then(|| round(e.n / e.uniform, 2))),
                        ),
                    ]),
                )
            })
            .collect();
        // Object.entries(...).sort((a, b) => b[1].n - a[1].n): stable, by count descending (keys are not integer-like)
        cmds.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let pos: Vec<[f64; 3]> = ring
            .iter()
            .filter(|s| episode.is_none_or(|e| s.episode == e))
            .filter_map(|s| s.pos)
            .collect();
        let spread = if pos.is_empty() {
            Json::Null
        } else {
            let span = |i: usize| {
                pos.iter().map(|q| q[i]).fold(f64::NEG_INFINITY, f64::max)
                    - pos.iter().map(|q| q[i]).fold(f64::INFINITY, f64::min)
            };
            js::num(round(
                [0.0, span(0), span(1), span(2)]
                    .into_iter()
                    .fold(f64::NEG_INFINITY, f64::max),
                1,
            ))
        };
        let span = if ring.len() > 1 {
            (ring[ring.len() - 1].t - ring[0].t) / 1000.0
        } else {
            0.0
        };
        reasons.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        reasons.truncate(8);
        js::obj(vec![
            ("n", js::num(n)),
            ("ok_rate", opt((n > 0.0).then(|| round(ok / n, 3)))),
            (
                "cmds",
                Json::Obj(cmds.into_iter().map(|(c, _, j)| (c, j)).collect()),
            ),
            (
                "reasons",
                Json::Obj(reasons.into_iter().map(|(k, v)| (k, js::num(v))).collect()),
            ),
            ("spread", spread),
            ("spread_n", js::num(pos.len() as f64)),
            (
                "steps_per_min",
                if span > 0.0 {
                    js::num(round((n - 1.0) / span * 60.0, 1))
                } else {
                    Json::Null
                },
            ),
        ])
    }

    /// `LiveBoard.warnings(st)`: repeated failure, one command dominating, not moving.
    pub fn warnings(st: &Json) -> Vec<String> {
        let mut w = Vec::new();
        let n = st.get("n").num().unwrap_or(0.0);
        if let Some(r) = st.get("ok_rate").num() {
            if n >= 50.0 && r < 0.3 {
                w.push(format!(
                    "fails {}% of the last {} commands",
                    js::number(aipcore::jsmath::round((1.0 - r) * 100.0)),
                    js::number(n)
                ));
            }
        }
        if let Some((name, top)) = st.get("cmds").obj().first() {
            let share = top.get("share").num().unwrap_or(0.0);
            if let Some(bias) = top.get("bias").num() {
                if n >= 50.0 && share >= 0.7 && bias >= 2.0 {
                    w.push(format!(
                        "{name} is {}% of choices ({}x a uniform pick)",
                        js::number(aipcore::jsmath::round(share * 100.0)),
                        js::number(bias)
                    ));
                }
            }
        }
        let sn = st.get("spread_n").num().unwrap_or(0.0);
        if let Some(sp) = st.get("spread").num() {
            if sn >= 100.0 && sp < 3.0 {
                w.push(format!(
                    "moved less than 3 blocks in the last {} commands",
                    js::number(sn)
                ));
            }
        }
        w
    }

    /// `snapshot()`.
    pub fn snapshot(&self) -> Json {
        let now = now_ms();
        let mut bots: Vec<&(i64, BotRow)> = self.bots.iter().collect();
        bots.sort_by_key(|(i, _)| *i);
        let rows: Vec<Json> = bots
            .into_iter()
            .map(|(env_id, b)| {
                let st = LiveBoard::stats(&b.ring, Some(b.episode));
                let warn = LiveBoard::warnings(&st);
                let mut kv: Vec<(&str, Json)> = vec![
                    ("env_id", js::int(*env_id)),
                    ("name", js::s(&b.name)),
                    ("connected", js::b(b.connected)),
                ];
                if let Some(l) = &b.lost_why {
                    kv.push(("lost", js::s(l)));
                }
                kv.push(("start", b.start.clone()));
                kv.push(("episode", js::int(b.episode)));
                kv.push(("step", js::int(b.step)));
                kv.push((
                    "now",
                    b.cur.as_ref().map_or(Json::Null, |c| {
                        js::obj(vec![
                            ("cmd", js::s(&c.cmd)),
                            ("label", js::s(&c.label)),
                            ("candidate", c.index.clone()),
                            ("of", js::int(c.offered.len() as i64)),
                            ("for_s", js::num(round((now - c.t) / 1000.0, 1))),
                        ])
                    }),
                ));
                kv.push((
                    "body",
                    b.body.as_ref().map_or(Json::Null, |v| {
                        js::obj(vec![
                            (
                                "pos",
                                js::nums(&[
                                    round(v.pos[0], 1),
                                    round(v.pos[1], 1),
                                    round(v.pos[2], 1),
                                ]),
                            ),
                            ("health", js::num(round(v.health, 1))),
                            ("food", v.food.clone()),
                            ("dim", v.dim.clone()),
                            ("time", v.time.clone()),
                            ("sleeping", js::b(v.sleeping)),
                        ])
                    }),
                ));
                kv.push((
                    "episode_now",
                    js::obj(vec![
                        ("return", js::num(round(b.ep.0, 3))),
                        ("nights", js::num(b.ep.1)),
                        ("slept", js::num(b.ep.2)),
                        (
                            "wall_s",
                            js::num(aipcore::jsmath::round((now - b.ep.3) / 1000.0)),
                        ),
                    ]),
                ));
                kv.push((
                    "total",
                    js::obj(vec![
                        ("n", js::int(b.total.0 as i64)),
                        (
                            "ok_rate",
                            if b.total.0 > 0 {
                                js::num(round(b.total.1 as f64 / b.total.0 as f64, 3))
                            } else {
                                Json::Null
                            },
                        ),
                    ]),
                ));
                kv.push(("window", st));
                kv.push(("warnings", js::strs(&warn)));
                kv.push((
                    "recent",
                    Json::Arr(
                        b.ring
                            .iter()
                            .rev()
                            .take(RECENT)
                            .map(|s| {
                                js::obj(vec![
                                    ("t", js::num(s.t)),
                                    ("cmd", js::s(&s.cmd)),
                                    ("label", js::s(&s.label)),
                                    ("ok", js::b(s.ok)),
                                    ("reason", js::s(&s.reason)),
                                    ("ms", js::num(s.ms)),
                                    ("ticks", js::num(s.ticks)),
                                    ("reward", js::num(s.reward)),
                                    ("pos", s.pos.map_or(Json::Null, |p| js::nums(&p))),
                                ])
                            })
                            .collect(),
                    ),
                ));
                kv.push((
                    "episodes",
                    Json::Arr(b.episodes.iter().rev().cloned().collect()),
                ));
                js::obj(kv)
            })
            .collect();
        js::obj(vec![
            ("v", js::int(1)),
            ("run", js::s(&self.run)),
            ("base", js::s(&self.base)),
            ("t", js::num(now)),
            (
                "up_s",
                js::num(aipcore::jsmath::round((now - self.t0) / 1000.0)),
            ),
            ("window", js::int(self.window as i64)),
            ("bots", Json::Arr(rows)),
        ])
    }

    /// Atomic write (tmp + rename).
    pub fn write(&self, file: &std::path::Path) -> std::io::Result<()> {
        let tmp = file.with_extension(format!(
            "{}.tmp",
            file.extension().and_then(|e| e.to_str()).unwrap_or("")
        ));
        std::fs::write(&tmp, js::stringify_lossy(&self.snapshot()))?;
        std::fs::rename(&tmp, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cmd: &str, ok: bool, offered: &[&str], pos: Option<[f64; 3]>, t: f64) -> Row {
        Row {
            t,
            episode: 0,
            cmd: cmd.into(),
            label: String::new(),
            ok,
            reason: if ok {
                "ok".into()
            } else {
                "unreachable".into()
            },
            ms: 10.0,
            ticks: 5.0,
            reward: 0.0,
            offered: offered.iter().map(|s| s.to_string()).collect(),
            pos,
        }
    }

    /// tests/test_rl_v2_pure.js 'live board: success rates, bias against a uniform pick, warnings for failing, dominating and standing still'
    #[test]
    fn stats_and_warnings() {
        let mut ring = Vec::new();
        for i in 0..100 {
            ring.push(row(
                "mine",
                i % 10 == 0,
                &["mine", "move_to", "move_to", "wait"],
                Some([1.0, 64.0, 1.0]),
                f64::from(i) * 1000.0,
            ));
        }
        let st = LiveBoard::stats(&ring, Some(0));
        assert_eq!(st.get("n").num(), Some(100.0));
        assert_eq!(st.get("ok_rate").num(), Some(0.1));
        let mine = st.get("cmds").get("mine");
        assert_eq!(mine.get("share").num(), Some(1.0));
        assert_eq!(mine.get("uniform_share").num(), Some(0.25));
        assert_eq!(mine.get("bias").num(), Some(4.0));
        let w = LiveBoard::warnings(&st);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w[0].starts_with("fails 90% of the last 100"));
        assert!(w[1].starts_with("mine is 100% of choices (4x"));
        assert!(w[2].starts_with("moved less than 3 blocks in the last 100"));
        assert_eq!(st.get("steps_per_min").num(), Some(60.0));
    }
}
