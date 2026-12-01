//! src/rl/crafter_reward.js: reward v6 (data/reward-v6.json) over the progress list (data/progress-list.json), both copies of src/rl's files
//! (the test container sees only rust/; tests/rl_l3.rs compares them with the tables the JS loaded). Pure: it scores progress events
//! ([`PEvent`], from progress.rs) and keeps per-episode counts; every term goes out unweighted, the learner weights them.

use super::js::{self, js_round, Json};

pub const TERMS: [&str; 4] = ["survival", "death", "progress", "invalid"];
pub const DAYS_SCALE: f64 = 10.0;
pub const REWARD_JSON: &str = include_str!("data/reward-v6.json");
pub const LIST_JSON: &str = include_str!("data/progress-list.json");

/// One progress event (progress.js, plus `failed` from the environment); the JSON form is the event log's `progress_events` row.
#[derive(Clone, Debug, PartialEq)]
pub enum PEvent {
    Mined { block: String, n: f64 },
    Killed { entity: String, n: f64 },
    Stat { stat: String, name: String, n: f64 },
    Dawn { slept: bool },
    Death,
    Failed { reason: String },
    Advancement { id: String },
}

impl PEvent {
    pub fn to_json(&self) -> Json {
        match self {
            PEvent::Mined { block, n } => js::obj(vec![
                ("type", js::s("mined")),
                ("block", js::s(block)),
                ("n", js::num(*n)),
            ]),
            PEvent::Killed { entity, n } => js::obj(vec![
                ("type", js::s("killed")),
                ("entity", js::s(entity)),
                ("n", js::num(*n)),
            ]),
            PEvent::Stat { stat, name, n } => js::obj(vec![
                ("type", js::s("stat")),
                ("stat", js::s(stat)),
                ("name", js::s(name)),
                ("n", js::num(*n)),
            ]),
            PEvent::Dawn { slept } => {
                js::obj(vec![("type", js::s("dawn")), ("slept", js::b(*slept))])
            }
            PEvent::Death => js::obj(vec![("type", js::s("death"))]),
            PEvent::Failed { reason } => {
                js::obj(vec![("type", js::s("failed")), ("reason", js::s(reason))])
            }
            PEvent::Advancement { id } => {
                js::obj(vec![("type", js::s("advancement")), ("id", js::s(id))])
            }
        }
    }
}

/// One entry of the progress list.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub stat: Option<String>,
    pub any: Vec<String>,
    pub event: Option<String>,
}

/// The reward table and the progress list.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub version: f64,
    pub day_awake: f64,
    pub day_slept: f64,
    pub death_penalty: f64,
    pub per_entry: f64,
    /// invalid.reasons in file order
    pub invalid: Vec<(String, f64)>,
    /// stages: name -> weights per term (file order)
    pub stages: Vec<(String, Vec<(String, f64)>)>,
    /// the `stages` object as JSON (the hello carries it)
    pub stages_json: Json,
    pub entries: Vec<Entry>,
}

impl Table {
    /// The embedded tables.
    pub fn load() -> Result<Table, String> {
        Table::parse(REWARD_JSON, LIST_JSON)
    }
    pub fn parse(reward: &str, list: &str) -> Result<Table, String> {
        let t = Json::parse(reward).map_err(|e| format!("reward table: {}", e.0))?;
        let l = Json::parse(list).map_err(|e| format!("progress list: {}", e.0))?;
        let n = |v: &Json, what: &str| v.num().ok_or_else(|| format!("reward table: {what}"));
        let entries = l
            .get("entries")
            .items()
            .iter()
            .map(|e| Entry {
                id: e.get("id").str().unwrap_or("").to_string(),
                stat: e.get("stat").str().map(str::to_string),
                any: e
                    .get("any")
                    .items()
                    .iter()
                    .filter_map(|x| x.str().map(str::to_string))
                    .collect(),
                event: e.get("event").str().map(str::to_string),
            })
            .collect();
        Ok(Table {
            version: n(t.get("v"), "v")?,
            day_awake: n(t.get("survival").get("day_awake"), "survival.day_awake")?,
            day_slept: n(t.get("survival").get("day_slept"), "survival.day_slept")?,
            death_penalty: n(t.get("death").get("penalty"), "death.penalty")?,
            per_entry: n(t.get("progress").get("per_entry"), "progress.per_entry")?,
            invalid: t
                .get("invalid")
                .get("reasons")
                .obj()
                .iter()
                .filter_map(|(k, v)| v.num().map(|x| (k.clone(), x)))
                .collect(),
            stages: t
                .get("stages")
                .obj()
                .iter()
                // "doc" is a stage too as JS indexes the object (a string: every weight undefined, the sum 0)
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.obj()
                            .iter()
                            .filter_map(|(t, w)| w.num().map(|x| (t.clone(), x)))
                            .collect(),
                    )
                })
                .collect(),
            stages_json: t.get("stages").clone(),
            entries,
        })
    }
    /// crafter_reward.js MILESTONES
    pub fn milestones(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.id.as_str()).collect()
    }
    /// crafter_reward.js PROGRESS_DIM
    pub fn progress_dim(&self) -> usize {
        self.entries.len() + 2
    }
    fn invalid_of(&self, reason: &str) -> f64 {
        self.invalid
            .iter()
            .find(|(k, _)| k == reason)
            .map_or(0.0, |(_, v)| *v)
    }
    /// crafter_reward.js `stageReward(terms, stage)`.
    pub fn stage_reward(&self, terms: &[f64; 4], stage: &str) -> Result<f64, String> {
        let w = self
            .stages
            .iter()
            .find(|(k, _)| k == stage)
            .ok_or_else(|| format!("unknown stage {stage}"))?;
        let mut s = 0.0;
        for (i, t) in TERMS.iter().enumerate() {
            let wt = w.1.iter().find(|(k, _)| k == t).map_or(0.0, |(_, v)| *v);
            s += wt * terms[i];
        }
        Ok(s)
    }
}

/// `String(id).replace(/^minecraft:/, '')`
pub fn short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// crafter_reward.js `CrafterReward`.
#[derive(Clone, Debug)]
pub struct CrafterReward {
    pub table: std::sync::Arc<Table>,
    /// entries reached this episode (Set insertion order: `progress` in the episode record lists them so)
    pub done: Vec<String>,
    /// kills this episode by short entity name (Map insertion order)
    pub kills: Vec<(String, f64)>,
    pub days: f64,
    pub slept: f64,
    pub deaths: f64,
    pub died_today: bool,
}

/// `score`'s result: the rounded total and the terms in TERMS order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    pub total: f64,
    pub terms: [f64; 4],
}

impl Score {
    pub fn terms_json(&self) -> Json {
        terms_json(&self.terms)
    }
}

/// `{survival, death, progress, invalid}`
pub fn terms_json(t: &[f64; 4]) -> Json {
    js::obj(
        TERMS
            .iter()
            .zip(t)
            .map(|(k, v)| (*k, js::num(*v)))
            .collect(),
    )
}

impl CrafterReward {
    pub fn new(table: std::sync::Arc<Table>) -> CrafterReward {
        CrafterReward {
            table,
            done: Vec::new(),
            kills: Vec::new(),
            days: 0.0,
            slept: 0.0,
            deaths: 0.0,
            died_today: false,
        }
    }

    pub fn new_episode(&mut self) {
        self.done.clear();
        self.kills.clear();
        self.days = 0.0;
        self.slept = 0.0;
        self.deaths = 0.0;
        self.died_today = false;
    }

    /// `CrafterReward.entriesOf(e)`: indices of the entries an event reaches.
    pub fn entries_of(table: &Table, e: &PEvent) -> Vec<usize> {
        let all = |p: &dyn Fn(&Entry) -> bool| -> Vec<usize> {
            table
                .entries
                .iter()
                .enumerate()
                .filter(|(_, x)| p(x))
                .map(|(i, _)| i)
                .collect()
        };
        let (stat, name, n) = match e {
            PEvent::Dawn { slept } => {
                return if *slept {
                    all(&|x| x.event.as_deref() == Some("slept"))
                } else {
                    Vec::new()
                }
            }
            PEvent::Mined { block, n } => ("mined", short(block), *n),
            PEvent::Killed { entity, n } => ("killed", short(entity), *n),
            PEvent::Stat { stat, name, n } => (short(stat), short(name), *n),
            _ => return Vec::new(),
        };
        if n > 0.0 {
            all(&|x| x.stat.as_deref() == Some(stat) && x.any.iter().any(|a| a == name))
        } else {
            Vec::new()
        }
    }

    /// `score(events)`: the terms of these events (each progress entry once per episode); total and terms rounded to 1e-6.
    pub fn score(&mut self, events: &[PEvent]) -> Score {
        let mut terms = [0.0f64; 4];
        for e in events {
            match e {
                PEvent::Death => {
                    self.deaths += 1.0;
                    self.died_today = true;
                    terms[1] += self.table.death_penalty;
                }
                PEvent::Failed { reason } => terms[3] += self.table.invalid_of(reason),
                PEvent::Killed { entity, n } => {
                    let k = short(entity).to_string();
                    match self.kills.iter_mut().find(|(x, _)| *x == k) {
                        Some(v) => v.1 += n,
                        None => self.kills.push((k, *n)),
                    }
                }
                _ => {}
            }
            if let PEvent::Dawn { slept } = e {
                if !self.died_today {
                    self.days += 1.0;
                    if *slept {
                        self.slept += 1.0;
                    }
                    terms[0] += if *slept {
                        self.table.day_slept
                    } else {
                        self.table.day_awake
                    };
                }
                self.died_today = false;
            }
            for i in CrafterReward::entries_of(&self.table, e) {
                let id = self.table.entries[i].id.clone();
                if !self.done.contains(&id) {
                    self.done.push(id);
                    terms[2] += self.table.per_entry;
                }
            }
        }
        for t in terms.iter_mut() {
            *t = js_round(*t * 1e6) / 1e6;
        }
        let sum = terms.iter().fold(0.0, |s, t| s + t);
        Score {
            total: js_round(sum * 1e6) / 1e6,
            terms,
        }
    }

    /// `progress()`: the episode's position in the progress space.
    pub fn progress(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self
            .table
            .entries
            .iter()
            .map(|e| if self.done.contains(&e.id) { 1.0 } else { 0.0 })
            .collect();
        v.push(aipcore::jsmath::min(self.days / DAYS_SCALE, 1.0));
        v.push(aipcore::jsmath::min(self.slept / DAYS_SCALE, 1.0));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }
    fn stat(s: &str, n: &str, k: f64) -> PEvent {
        PEvent::Stat {
            stat: s.into(),
            name: n.into(),
            n: k,
        }
    }

    /// tests/test_rl_v2_pure.js 'progress list (owner 2026-11-02)'
    #[test]
    fn progress_list() {
        let t = Arc::new(Table::load().expect("tables"));
        let ms = t.milestones();
        assert_eq!(ms[0], "collect_wood");
        assert_eq!(*ms.last().expect("m"), "craft_diamond_pickaxe");
        assert_eq!(t.progress_dim(), ms.len() + 2);
        let mut r = CrafterReward::new(t.clone());
        let sc = r.score(&[
            PEvent::Mined {
                block: "minecraft:oak_log".into(),
                n: 3.0,
            },
            stat("minecraft:crafted", "minecraft:oak_planks", 4.0),
        ]);
        near(sc.terms[2], 2.0 * t.per_entry);
        near(
            r.score(&[PEvent::Mined {
                block: "minecraft:birch_log".into(),
                n: 1.0,
            }])
            .total,
            0.0,
        );
        let sc = r.score(&[
            stat("minecraft:used", "minecraft:crafting_table", 1.0),
            stat("minecraft:picked_up", "minecraft:diamond", 1.0),
        ]);
        near(sc.terms[2], 2.0);
        assert_eq!(r.progress()[..4], [1.0, 1.0, 0.0, 1.0]);
        let mut neg = CrafterReward::new(t.clone());
        near(
            neg.score(&[
                PEvent::Mined {
                    block: "minecraft:dirt".into(),
                    n: 1000.0,
                },
                stat("minecraft:used", "minecraft:dirt", 500.0),
                stat("minecraft:crafted", "minecraft:oak_button", 9.0),
                PEvent::Advancement {
                    id: "minecraft:story/mine_stone".into(),
                },
            ])
            .total,
            0.0,
        );
        r.new_episode();
        near(
            r.score(&[PEvent::Mined {
                block: "minecraft:oak_log".into(),
                n: 1.0,
            }])
            .terms[2],
            1.0,
        );
    }

    /// 'reward v6: a death costs the small penalty and voids that day ...'
    #[test]
    fn reward_v6() {
        let t = Arc::new(Table::load().expect("tables"));
        let mut r = CrafterReward::new(t.clone());
        near(
            r.score(&[PEvent::Dawn { slept: false }]).terms[0],
            t.day_awake,
        );
        near(
            r.score(&[PEvent::Dawn { slept: true }]).terms[0],
            t.day_slept,
        );
        let d = r.score(&[PEvent::Death]);
        near(d.terms[1], t.death_penalty);
        near(r.score(&[PEvent::Dawn { slept: false }]).terms[0], 0.0);
        near(r.score(&[PEvent::Dawn { slept: false }]).terms[0], 1.0);
        assert_eq!((r.days, r.slept, r.deaths), (3.0, 1.0, 1.0));
        let ms = t.milestones();
        let bed = ms.iter().position(|m| *m == "sleep_in_bed").expect("bed");
        assert_eq!(r.progress()[bed], 1.0);
        near(r.progress()[t.progress_dim() - 2], 0.3);
        let f = CrafterReward::new(t.clone()).score(&[
            PEvent::Failed {
                reason: "unreachable".into(),
            },
            PEvent::Failed {
                reason: "died".into(),
            },
        ]);
        near(f.terms[3], -0.1);
        near(
            t.stage_reward(&d.terms, "days").expect("s"),
            t.death_penalty,
        );
        assert!(t.stage_reward(&d.terms, "dragon").is_err());
    }
}
