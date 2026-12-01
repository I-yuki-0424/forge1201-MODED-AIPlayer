//! src/rl/progress.js: progress events for the reward, all graded by the server: statistics deltas (mined, killed, crafted, used, picked_up:
//! the client asks with client_command 1, as the Statistics screen does), advancements the server reports complete, dawn after a night seen
//! (slept = in bed), death (once per life). On Fabric 1.21.1 there is no Forge registry sync: ids are named from the vanilla registry, and
//! the advancements packet arrives decoded (the JS parses raw bytes only for the Forge transport's unparsed packet).
//!
//! The JS waits for the statistics reply on its event loop; here the caller drives the bot and hands the packets in ([`ProgressTracker::on`])
//! and asks [`ProgressTracker::request`] / [`ProgressTracker::reply`] (env code: run_skill_env.rs `stats`).

use super::reward::PEvent;
use crate::bot::Bot;
use crate::client::state::Event;
use crate::proto::json::Json;
use crate::proto::v767::{play_c, play_s};
use std::collections::{HashMap, HashSet};

pub const STAT_TYPES: [&str; 9] = [
    "minecraft:mined",
    "minecraft:crafted",
    "minecraft:used",
    "minecraft:broken",
    "minecraft:picked_up",
    "minecraft:dropped",
    "minecraft:killed",
    "minecraft:killed_by",
    "minecraft:custom",
];
pub const NIGHT_START: f64 = 12542.0;
pub const NIGHT_END: f64 = 23460.0;
pub const ADV_JSON: &str = include_str!("data/advancements.json");

fn item_stat(t: &str) -> bool {
    matches!(
        t,
        "minecraft:crafted" | "minecraft:used" | "minecraft:picked_up"
    )
}

/// progress.js `complete(requirements, criteria)`: every group has at least one criterion with a date.
pub fn complete(requirements: &[Vec<String>], criteria: &HashSet<String>) -> bool {
    !requirements.is_empty()
        && requirements
            .iter()
            .all(|g| g.iter().any(|c| criteria.contains(c)))
}

/// modpack/forgeaip-create.advancements.json's `advancements` (the requirements of the keys the JS reports): key -> requirement groups.
pub fn adv_table() -> Result<HashMap<String, Vec<Vec<String>>>, String> {
    let j = Json::parse(ADV_JSON).map_err(|e| format!("advancements table: {}", e.0))?;
    Ok(j.get("advancements")
        .obj()
        .iter()
        .map(|(k, v)| {
            let req = v
                .get("requirements")
                .items()
                .iter()
                .map(|g| {
                    g.items()
                        .iter()
                        .filter_map(|c| c.str().map(str::to_string))
                        .collect()
                })
                .collect();
            (k.clone(), req)
        })
        .collect())
}

/// A statistics reply named: `'<type> <name>'` -> value, in the packet's order (mined, killed, crafted, used, picked_up only).
pub type Stats = Vec<(String, f64)>;

pub struct ProgressTracker {
    adv_table: HashMap<String, Vec<Vec<String>>>,
    requirements: HashMap<String, Vec<Vec<String>>>,
    criteria: HashMap<String, HashSet<String>>,
    granted: HashSet<String>,
    pub pending: Vec<PEvent>,
    last: Stats,
    sleep_start: Option<f64>,
    last_wake: Option<(f64, f64)>,
    saw_night: bool,
    day: Option<f64>,
    pub dead: bool,
    /// advancements packets that could not be read (the JS counts parse failures; a decoded packet never fails here)
    pub adv_errors: u64,
    /// the statistics reply waited for, once it came
    reply: Option<Vec<play_c::StatisticsEntries>>,
}

impl ProgressTracker {
    pub fn new(adv_table: HashMap<String, Vec<Vec<String>>>) -> ProgressTracker {
        ProgressTracker {
            adv_table,
            requirements: HashMap::new(),
            criteria: HashMap::new(),
            granted: HashSet::new(),
            pending: Vec::new(),
            last: Vec::new(),
            sleep_start: None,
            last_wake: None,
            saw_night: false,
            day: None,
            dead: false,
            adv_errors: 0,
            reply: None,
        }
    }

    /// `statName(type, id)`
    pub fn stat_name(bot: &Bot, ty: i32, id: i32) -> (Option<&'static str>, Option<String>) {
        let t = usize::try_from(ty)
            .ok()
            .and_then(|i| STAT_TYPES.get(i).copied());
        let reg = &bot.kit.reg;
        let id = u32::try_from(id).ok();
        let name = match t {
            Some("minecraft:mined") => id
                .and_then(|i| reg.block(i))
                .map(|b| format!("minecraft:{}", b.name)),
            Some("minecraft:killed") => id
                .and_then(|i| reg.entity(i))
                .map(|e| format!("minecraft:{}", e.name)),
            Some(x) if item_stat(x) => id
                .and_then(|i| reg.item(i))
                .map(|e| format!("minecraft:{}", e.name)),
            _ => None,
        };
        (t, name)
    }

    /// The request `stats()` writes (client_command action 1); the reply comes as a statistics packet ([`ProgressTracker::on`]).
    pub fn request(&mut self, bot: &mut Bot) {
        self.reply = None;
        bot.out
            .push(play_s::Packet::ClientCommand(play_s::ClientCommand {
                action_id: play_s::ClientCommandActionId(1),
            }));
        bot.flush();
    }

    /// The statistics reply since the last request, named (None: not here yet).
    pub fn reply(&mut self, bot: &Bot) -> Option<Stats> {
        let entries = self.reply.take()?;
        let mut out: Stats = Vec::new();
        for e in entries {
            let (t, name) = ProgressTracker::stat_name(bot, e.category_id, e.statistic_id);
            if let (Some(t), Some(name)) = (t, name) {
                if t == "minecraft:mined" || t == "minecraft:killed" || item_stat(t) {
                    let k = format!("{t} {name}");
                    match out.iter_mut().find(|(x, _)| *x == k) {
                        Some(v) => v.1 = f64::from(e.value),
                        None => out.push((k, f64::from(e.value))),
                    }
                }
            }
        }
        Some(out)
    }

    /// `begin()` with the statistics already read (the caller asks up to three times; None = no reply: the JS throws
    /// 'statistics: no reply from the server (3 requests)').
    pub fn begin(&mut self, bot: &Bot, stats: Stats) {
        self.pending.clear();
        self.granted.clear();
        self.dead = false;
        self.saw_night = false;
        self.day = bot.session.state.time.map(|t| t.day());
        self.last_wake = None;
        self.last = stats;
    }

    /// `collect()` with this step's statistics (None: no reply): the events since the last call.
    pub fn collect(&mut self, stats: Option<Stats>) -> (Vec<PEvent>, bool) {
        let ok = stats.is_some();
        if let Some(s) = stats {
            for (k, v) in &s {
                let d = v - self
                    .last
                    .iter()
                    .find(|(x, _)| x == k)
                    .map_or(0.0, |(_, y)| *y);
                if d <= 0.0 {
                    continue;
                }
                let (t, name) = k.split_once(' ').unwrap_or((k, ""));
                // `k.split(' ')`: a name never holds a space
                self.pending.push(match t {
                    "minecraft:mined" => PEvent::Mined {
                        block: name.into(),
                        n: d,
                    },
                    "minecraft:killed" => PEvent::Killed {
                        entity: name.into(),
                        n: d,
                    },
                    _ => PEvent::Stat {
                        stat: t.into(),
                        name: name.into(),
                        n: d,
                    },
                });
            }
            self.last = s;
        }
        (std::mem::take(&mut self.pending), ok)
    }

    /// After the respawn the next death is reported again.
    pub fn revive(&mut self) {
        self.dead = false;
    }

    /// The bot's packets and events (`now`: Date.now()).
    pub fn on(&mut self, bot: &Bot, ev: &super::drive::Ev, now: f64) {
        use super::drive::Ev;
        match ev {
            Ev::Packet(p) => match &**p {
                play_c::Packet::Advancements(a) => self.on_advancements(a),
                play_c::Packet::Statistics(s) => self.reply = Some(s.entries.clone()),
                _ => {}
            },
            Ev::State(Event::Time) => self.on_time(bot, now),
            Ev::State(Event::Sleep) => self.sleep_start = Some(now),
            Ev::State(Event::Wake) => {
                if let Some(s) = self.sleep_start {
                    self.last_wake = Some((now, now - s));
                }
                self.sleep_start = None;
            }
            Ev::State(Event::Death) if !self.dead => {
                self.dead = true;
                self.pending.push(PEvent::Death);
            }
            _ => {}
        }
    }

    fn on_advancements(&mut self, p: &play_c::Advancements) {
        if p.reset {
            self.requirements.clear();
            self.criteria.clear();
        }
        for a in &p.advancement_mapping {
            self.requirements
                .insert(a.key.clone(), a.value.requirements.clone());
        }
        for id in &p.identifiers {
            self.requirements.remove(id);
            self.criteria.remove(id);
        }
        for pr in &p.progress_mapping {
            let set: HashSet<String> = pr
                .value
                .iter()
                .filter(|c| c.criterion_progress.is_some())
                .map(|c| c.criterion_identifier.clone())
                .collect();
            let empty = Vec::new();
            let req = self
                .requirements
                .get(&pr.key)
                .or_else(|| self.adv_table.get(&pr.key))
                .unwrap_or(&empty);
            let done = complete(req, &set);
            self.criteria.insert(pr.key.clone(), set);
            if done {
                if !self.granted.contains(&pr.key) && self.adv_table.contains_key(&pr.key) {
                    self.granted.insert(pr.key.clone());
                    self.pending
                        .push(PEvent::Advancement { id: pr.key.clone() });
                }
            } else {
                // revoked (episode reset)
                self.granted.remove(&pr.key);
            }
        }
    }

    fn on_time(&mut self, bot: &Bot, now: f64) {
        let Some(t) = bot.session.state.time else {
            return;
        };
        let tod = t.time_of_day();
        if (NIGHT_START..NIGHT_END).contains(&tod) {
            self.saw_night = true;
        }
        if let Some(day) = self.day {
            if t.day() > day && self.saw_night {
                let in_bed = bot.session.state.is_sleeping;
                let slept = (in_bed && self.sleep_start.is_some_and(|s| now - s >= 4500.0))
                    || self
                        .last_wake
                        .is_some_and(|(wt, ms)| now - wt < 5000.0 && ms >= 4500.0);
                self.pending.push(PEvent::Dawn { slept });
                self.saw_night = false;
            }
        }
        self.day = Some(t.day());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> Bot {
        use std::sync::Arc;
        let reg = Arc::new(crate::data::Registry::vanilla());
        let kit = Arc::new(crate::bot::Kit::new(reg.clone()).expect("kit"));
        let shared = Arc::new(crate::client::Shared::with_vanilla(reg));
        Bot::offline(shared, kit, 1, "T", crate::bot::Options::default(), 0.0)
    }

    fn stats(t: &mut ProgressTracker, b: &mut Bot, e: &[(i32, i32, i32)]) -> Option<Stats> {
        use super::super::drive::Ev;
        t.request(b);
        let entries = e
            .iter()
            .map(|&(c, s, v)| play_c::StatisticsEntries {
                category_id: c,
                statistic_id: s,
                value: v,
            })
            .collect();
        t.on(
            b,
            &Ev::Packet(Box::new(play_c::Packet::Statistics(play_c::Statistics {
                entries,
            }))),
            0.0,
        );
        t.reply(b)
    }

    /// tests/test_rl_v2_pure.js 'progress: statistics deltas become kill/mine events' and '... stat events with item names; custom stats are ignored'
    #[test]
    fn statistics_deltas() {
        let mut b = bot();
        let reg = b.kit.reg.clone();
        let zombie = reg.entity_id("zombie").expect("z") as i32;
        let iron = reg.block_id("iron_ore").expect("i") as i32;
        let it = |n: &str| reg.item_id(n).expect("item") as i32;
        let mut t = ProgressTracker::new(adv_table().expect("t"));
        let s0 = stats(
            &mut t,
            &mut b,
            &[(6, zombie, 4), (0, iron, 2), (1, it("oak_planks"), 8)],
        )
        .expect("s");
        t.begin(&b, s0);
        let s1 = stats(
            &mut t,
            &mut b,
            &[
                (6, zombie, 5),
                (0, iron, 4),
                (8, 1, 99),
                (1, it("oak_planks"), 12),
                (2, it("crafting_table"), 1),
                (4, it("cobblestone"), 3),
            ],
        );
        let (ev, ok) = t.collect(s1);
        assert!(ok);
        assert_eq!(
            ev,
            vec![
                PEvent::Killed {
                    entity: "minecraft:zombie".into(),
                    n: 1.0
                },
                PEvent::Mined {
                    block: "minecraft:iron_ore".into(),
                    n: 2.0
                },
                PEvent::Stat {
                    stat: "minecraft:crafted".into(),
                    name: "minecraft:oak_planks".into(),
                    n: 4.0
                },
                PEvent::Stat {
                    stat: "minecraft:used".into(),
                    name: "minecraft:crafting_table".into(),
                    n: 1.0
                },
                PEvent::Stat {
                    stat: "minecraft:picked_up".into(),
                    name: "minecraft:cobblestone".into(),
                    n: 3.0
                },
            ]
        );
    }

    /// 'progress: dawn after a lived night; slept only when in bed at the skip; a night joined late does not count' (deaths once per life)
    #[test]
    fn dawn_and_death() {
        use super::super::drive::Ev;
        use crate::client::state::Time;
        let mut b = bot();
        let mut t = ProgressTracker::new(HashMap::new());
        let at = |b: &mut Bot, tod: i128, day: i128| {
            b.session.state.time = Some(Time {
                do_daylight_cycle: true,
                big_time: day * 24000 + tod,
                big_age: 0,
            });
        };
        at(&mut b, 6000, 3);
        t.begin(&b, Vec::new());
        for (tod, day) in [(13000, 3), (23999, 3), (10, 4)] {
            at(&mut b, tod, day);
            t.on(&b, &Ev::State(Event::Time), 0.0);
        }
        t.on(&b, &Ev::State(Event::Sleep), 1000.0);
        at(&mut b, 13500, 4);
        t.on(&b, &Ev::State(Event::Time), 7000.0);
        t.on(&b, &Ev::State(Event::Wake), 7000.0);
        at(&mut b, 0, 5);
        t.on(&b, &Ev::State(Event::Time), 7100.0);
        assert_eq!(
            t.collect(None).0,
            vec![PEvent::Dawn { slept: false }, PEvent::Dawn { slept: true }]
        );
        at(&mut b, 100, 6);
        t.begin(&b, Vec::new());
        t.on(&b, &Ev::State(Event::Time), 8000.0);
        assert!(t.collect(None).0.is_empty());
        t.on(&b, &Ev::State(Event::Death), 0.0);
        t.on(&b, &Ev::State(Event::Death), 0.0);
        assert_eq!(t.collect(None).0, vec![PEvent::Death]);
        t.revive();
        t.on(&b, &Ev::State(Event::Death), 0.0);
        assert_eq!(t.collect(None).0, vec![PEvent::Death]);
    }

    #[test]
    fn requirement_groups() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<HashSet<_>>();
        let g = |v: &[&[&str]]| {
            v.iter()
                .map(|x| x.iter().map(|y| y.to_string()).collect())
                .collect::<Vec<Vec<String>>>()
        };
        assert!(complete(&g(&[&["a", "b"], &["c"]]), &s(&["b", "c"])));
        assert!(!complete(&g(&[&["a"], &["c"]]), &s(&["a"])));
        assert!(!complete(&[], &s(&["a"])));
        assert!(adv_table()
            .expect("table")
            .contains_key("minecraft:story/mine_stone"));
    }
}
