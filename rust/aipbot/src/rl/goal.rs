//! src/rl/goal.js: the goal schema v1 (the contract the LLM front-end will emit and the control-level policy consumes), its fixed-length
//! encoding and the reward / termination from a snapshot.

use super::js::{self, Json};
use aipcore::jsmath::hypot2;

pub const TYPES: [&str; 2] = ["reach", "collect"];
pub const ITEMS: [&str; 16] = [
    "oak_log",
    "oak_planks",
    "stick",
    "cobblestone",
    "dirt",
    "stone",
    "coal",
    "raw_iron",
    "iron_ingot",
    "crafting_table",
    "wooden_pickaxe",
    "stone_pickaxe",
    "apple",
    "bread",
    "sand",
    "gravel",
];
pub const GOAL_DIM: usize = TYPES.len() + 3 + ITEMS.len() + 1;
pub const DEFAULT_MAX_STEPS: i64 = 150;
pub const DEFAULT_TOLERANCE: f64 = 1.0;
const REL_SCALE: f64 = 16.0;

/// A validated goal (goal.js `validateGoal`'s result).
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    Reach {
        offset: [f64; 2],
        tolerance: f64,
        max_steps: i64,
    },
    Collect {
        item: String,
        count: i64,
        max_steps: i64,
    },
}

/// goal.js `GoalError` (its message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalError(pub String);

fn is_num(x: &Json) -> Option<f64> {
    x.num().filter(|v| v.is_finite())
}
fn is_int(x: &Json) -> Option<i64> {
    x.num()
        .filter(|v| v.is_finite() && v.trunc() == *v)
        .map(|v| v as i64)
}

/// `JSON.stringify(x)` of a field as JS would interpolate it (`undefined` for an absent field).
fn shown(x: &Json, present: bool) -> String {
    if present {
        js::stringify_lossy(x)
    } else {
        "undefined".into()
    }
}

impl Goal {
    pub fn kind(&self) -> &'static str {
        match self {
            Goal::Reach { .. } => "reach",
            Goal::Collect { .. } => "collect",
        }
    }
    pub fn max_steps(&self) -> i64 {
        match self {
            Goal::Reach { max_steps, .. } | Goal::Collect { max_steps, .. } => *max_steps,
        }
    }

    /// goal.js `validateGoal`: an untrusted goal object to the normalised goal; unknown fields are refused, not ignored.
    pub fn validate(g: &Json) -> Result<Goal, GoalError> {
        let err = |m: String| Err(GoalError(m));
        if !matches!(g, Json::Obj(_)) {
            return err("goal must be an object".into());
        }
        if g.get("v").num() != Some(1.0) {
            return err("unsupported goal version".into());
        }
        let ty = g.get("type");
        let t = match ty.str() {
            Some(t) if TYPES.contains(&t) => t,
            _ => return err(format!("unknown goal type {}", shown(ty, g.has("type")))),
        };
        let allowed: &[&str] = if t == "reach" {
            &["v", "type", "offset", "tolerance", "max_steps"]
        } else {
            &["v", "type", "item", "count", "max_steps"]
        };
        for k in js::keys(g) {
            if !allowed.contains(&k) {
                return err(format!("unknown field {k} for {t}"));
            }
        }
        let ms = g.get("max_steps");
        let max_steps = if ms.is_null() {
            Some(DEFAULT_MAX_STEPS)
        } else {
            is_int(ms)
        };
        let Some(max_steps) = max_steps.filter(|m| (1..=2000).contains(m)) else {
            return err("max_steps must be an integer in 1..2000".into());
        };
        if t == "reach" {
            let o = g.get("offset");
            let ok = match o {
                Json::Arr(a) if a.len() == 2 => {
                    a.iter().all(|x| is_num(x).is_some_and(|v| v.abs() <= 64.0))
                }
                _ => false,
            };
            if !ok {
                return err("offset must be [dx, dz], each within 64".into());
            }
            let tol = g.get("tolerance");
            let tolerance = if tol.is_null() {
                Some(DEFAULT_TOLERANCE)
            } else {
                is_num(tol)
            };
            let Some(tolerance) = tolerance.filter(|t| (0.5..=5.0).contains(t)) else {
                return err("tolerance must be within 0.5..5".into());
            };
            let (a, b) = (o.at(0).num().unwrap_or(0.0), o.at(1).num().unwrap_or(0.0));
            return Ok(Goal::Reach {
                offset: [a, b],
                tolerance,
                max_steps,
            });
        }
        let item = g.get("item");
        let Some(name) = item.str().filter(|n| ITEMS.contains(n)) else {
            return err(format!(
                "item {} not in the closed item list",
                shown(item, g.has("item"))
            ));
        };
        let Some(count) = is_int(g.get("count")).filter(|c| (1..=8).contains(c)) else {
            return err("count must be an integer in 1..8".into());
        };
        Ok(Goal::Collect {
            item: name.to_string(),
            count,
            max_steps,
        })
    }

    /// The normalised goal as JSON (JS key order).
    pub fn to_json(&self) -> Json {
        match self {
            Goal::Reach {
                offset,
                tolerance,
                max_steps,
            } => js::obj(vec![
                ("v", js::int(1)),
                ("type", js::s("reach")),
                ("offset", js::nums(offset)),
                ("tolerance", js::num(*tolerance)),
                ("max_steps", js::int(*max_steps)),
            ]),
            Goal::Collect {
                item,
                count,
                max_steps,
            } => js::obj(vec![
                ("v", js::int(1)),
                ("type", js::s("collect")),
                ("item", js::s(item)),
                ("count", js::int(*count)),
                ("max_steps", js::int(*max_steps)),
            ]),
        }
    }

    /// goal.js `encodeGoal`: the fixed-length numeric view; positions relative to the bot.
    pub fn encode(&self, pos: [f64; 3], origin: [f64; 3]) -> [f64; GOAL_DIM] {
        let mut v = [0.0; GOAL_DIM];
        match self {
            Goal::Reach { offset, .. } => {
                v[0] = 1.0;
                v[2] = js::clip1((origin[0] + offset[0] - pos[0]) / REL_SCALE);
                v[4] = js::clip1((origin[2] + offset[1] - pos[2]) / REL_SCALE);
            }
            Goal::Collect { item, count, .. } => {
                v[1] = 1.0;
                if let Some(i) = ITEMS.iter().position(|n| n == item) {
                    v[2 + 3 + i] = 1.0;
                }
                v[GOAL_DIM - 1] = (*count).min(16) as f64 / 16.0;
            }
        }
        v
    }
}

/// What the reward reads (env.js `snapshot`): position, the episode origin, inventory counts by name, death.
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub pos: [f64; 3],
    pub origin: [f64; 3],
    pub inv: Vec<(String, i64)>,
    pub dead: bool,
}

impl Snap {
    fn count(&self, item: &str) -> i64 {
        self.inv
            .iter()
            .find(|(n, _)| n == item)
            .map_or(0, |(_, c)| *c)
    }
}

/// goal.js `assess`'s result.
#[derive(Clone, Debug, PartialEq)]
pub struct Assessed {
    pub task: f64,
    pub shaping: f64,
    pub terminated: bool,
    pub outcome: &'static str,
}

/// goal.js `assess`: `task` is the goal's own reward, `shaping` a potential difference (reach only).
pub fn assess(goal: &Goal, snap: &Snap, prev: Option<&Snap>) -> Assessed {
    if snap.dead {
        return Assessed {
            task: -1.0,
            shaping: 0.0,
            terminated: true,
            outcome: "dead",
        };
    }
    match goal {
        Goal::Reach {
            offset, tolerance, ..
        } => {
            let dist = |s: &Snap| {
                hypot2(
                    s.origin[0] + offset[0] - s.pos[0],
                    s.origin[2] + offset[1] - s.pos[2],
                )
            };
            let d = dist(snap);
            let ok = d <= *tolerance && (snap.pos[1] - snap.origin[1]).abs() <= 1.5;
            Assessed {
                task: if ok { 1.0 } else { 0.0 },
                shaping: prev.map_or(0.0, |p| (dist(p) - d) / 10.0),
                terminated: ok,
                outcome: if ok { "success" } else { "running" },
            }
        }
        Goal::Collect { item, count, .. } => {
            let ok = snap.count(item) >= *count;
            Assessed {
                task: if ok { 1.0 } else { 0.0 },
                shaping: 0.0,
                terminated: ok,
                outcome: if ok { "success" } else { "running" },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Json {
        Json::parse(s).expect("json")
    }

    /// tests/test_rl_env_pure.js 'goal validation'
    #[test]
    fn validation() {
        assert_eq!(
            Goal::validate(&p(r#"{"v":1,"type":"reach","offset":[3,-2]}"#)),
            Ok(Goal::Reach {
                offset: [3.0, -2.0],
                tolerance: 1.0,
                max_steps: 150
            })
        );
        assert!(matches!(
            Goal::validate(&p(r#"{"v":1,"type":"collect","item":"oak_log","count":2}"#)),
            Ok(Goal::Collect { count: 2, .. })
        ));
        for bad in [
            "null",
            "[]",
            r#"{"v":2,"type":"reach","offset":[1,1]}"#,
            r#"{"v":1,"type":"fly"}"#,
            r#"{"v":1,"type":"reach","offset":[1]}"#,
            r#"{"v":1,"type":"reach","offset":[100,0]}"#,
            r#"{"v":1,"type":"reach","offset":[1,1],"extra":1}"#,
            r#"{"v":1,"type":"reach","offset":[1,1],"max_steps":0}"#,
            r#"{"v":1,"type":"collect","item":"netherite_block","count":1}"#,
            r#"{"v":1,"type":"collect","item":"oak_log","count":9}"#,
            r#"{"v":1,"type":"collect","item":"oak_log","count":1.5}"#,
        ] {
            assert!(Goal::validate(&p(bad)).is_err(), "{bad}");
        }
    }

    /// 'goal encoding: fixed length, relative, clipped'
    #[test]
    fn encoding() {
        let reach = Goal::validate(&p(r#"{"v":1,"type":"reach","offset":[8,-4]}"#)).expect("g");
        let v = reach.encode([0.5, -60.0, 0.5], [0.5, -60.0, 0.5]);
        assert_eq!([v[0], v[1], v[2], v[4]], [1.0, 0.0, 0.5, -0.25]);
        let far = Goal::validate(&p(r#"{"v":1,"type":"reach","offset":[60,0]}"#)).expect("g");
        assert_eq!(far.encode([0.0; 3], [0.0; 3])[2], 1.0);
        let col =
            Goal::validate(&p(r#"{"v":1,"type":"collect","item":"stick","count":4}"#)).expect("g");
        let c = col.encode([0.0; 3], [0.0; 3]);
        assert_eq!(c[5 + 2], 1.0);
        assert_eq!(c[GOAL_DIM - 1], 0.25);
    }

    /// 'reward: reach success, potential-based shaping telescopes, death and collect'
    #[test]
    fn reward() {
        let goal = Goal::validate(&p(r#"{"v":1,"type":"reach","offset":[4,0]}"#)).expect("g");
        let origin = [0.0, -60.0, 0.0];
        let at = |x: f64, y: f64| Snap {
            pos: [x, y, 0.0],
            origin,
            inv: vec![],
            dead: false,
        };
        let mut prev = at(0.0, -60.0);
        let mut total = 0.0;
        for x in [1.0, 0.5, 2.0, 2.5] {
            let r = assess(&goal, &at(x, -60.0), Some(&prev));
            total += r.shaping;
            assert_eq!(r.task, 0.0);
            prev = at(x, -60.0);
        }
        assert!((total - (4.0 - 1.5) / 10.0).abs() < 1e-9);
        let win = assess(&goal, &at(3.5, -60.0), Some(&prev));
        assert_eq!(
            (win.task, win.terminated, win.outcome),
            (1.0, true, "success")
        );
        assert!(!assess(&goal, &at(4.0, -57.0), Some(&prev)).terminated);
        let mut dead = at(0.0, -60.0);
        dead.dead = true;
        assert_eq!(
            assess(&goal, &dead, Some(&prev)),
            Assessed {
                task: -1.0,
                shaping: 0.0,
                terminated: true,
                outcome: "dead"
            }
        );
        let c = Goal::validate(&p(r#"{"v":1,"type":"collect","item":"oak_log","count":2}"#))
            .expect("g");
        let mut s = at(0.0, -60.0);
        s.inv = vec![("oak_log".into(), 1)];
        assert!(!assess(&c, &s, None).terminated);
        s.inv = vec![("oak_log".into(), 2)];
        assert_eq!(assess(&c, &s, None).task, 1.0);
    }
}
