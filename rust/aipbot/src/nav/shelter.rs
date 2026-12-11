//! src/nav/shelter.js: the night. A player without armour digs in: three blocks straight down, one block over the head, wait for the
//! morning, take the block away, climb out. The cover is a registered temporary block (kind scaffold) and is broken before the bot leaves.

use super::env::{exec, Env, ExecO, R};
use super::plan::{dig_cost, node_kind_of};
use crate::skills::options::dim_of;
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use aipcore::jsmath::{hypot, round};
use aipcore::nav::NK;
use std::sync::Mutex;

/// mobs spawn in the open from about 13000 (sunset 12000): the hole is dug before; zombies and skeletons start to burn at about 23460
/// (`Level.isDay`). Unit b2night: the bot stays in until the day's start (24000 = 0), so that the burning has begun when it climbs out
/// (before: 23400, and a bot left at 23419 was shot by a stray at 23475).
pub const NIGHT_FROM: f64 = 11800.0;
pub const NIGHT_TO: f64 = 24000.0;

/// The server difficulty, polled by the work service over RCON (process-wide in the JS module, kept so here).
static DIFFICULTY: Mutex<Option<String>> = Mutex::new(None);

/// NIGHT_TRACE=1 (unit b2night): the walker's night and the fight reflex print one line per event to stderr (diagnosis of a simulated run;
/// nothing the bot does depends on it).
pub fn night_trace() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("NIGHT_TRACE").is_ok_and(|v| v == "1"))
}

/// shelter.js `setDifficulty(d)`
pub fn set_difficulty(d: Option<&str>) {
    let v = d.filter(|s| !s.is_empty()).map(str::to_lowercase);
    *DIFFICULTY.lock().unwrap_or_else(|e| e.into_inner()) = v;
}
pub fn difficulty() -> Option<String> {
    DIFFICULTY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// shelter.js `isNight(bot)`: None when the server sent no time; false on Peaceful (no mob to hide from).
pub fn is_night(time_of_day: Option<f64>, difficulty: Option<&str>) -> Option<bool> {
    if difficulty == Some("peaceful") {
        return Some(false);
    }
    let t = time_of_day.filter(|t| t.is_finite())?;
    Some((NIGHT_FROM..NIGHT_TO).contains(&t))
}

/// The bot's `bot.time.timeOfDay` (None before the first time packet).
pub fn time_of_day(env: &dyn Env) -> Option<f64> {
    env.io()
        .bot()
        .session
        .state
        .time
        .as_ref()
        .map(|t| t.time_of_day())
}

/// `isNight(env.bot)` with the env's difficulty: `true` only (JS truthiness).
pub fn night_now(env: &dyn Env) -> bool {
    is_night(time_of_day(env), env.difficulty().as_deref()) == Some(true)
}

/// shelter.js `canDigIn(w, f, dig, keep)`: three diggable cells under the feet with nothing fluid beside them, and solid ground under the third.
pub fn can_dig_in(
    w: &mut Wv,
    f: [i32; 3],
    dig: &mut dyn FnMut(&str) -> Option<f64>,
    keep: &mut dyn FnMut(i32, i32, i32) -> bool,
) -> bool {
    for d in 1..=3 {
        if dig_cost(w, dig, keep, f[0], f[1] - d, f[2]).is_none() {
            return false;
        }
    }
    w.kind_at(f[0], f[1] - 4, f[2]) == K::Solid && walled(w, f)
}

/// Unit b2night: the two cells the bot will stand in at the hole's bottom (feet three down, head two down) have a solid block on all four
/// sides. Before, only the dug cells were checked, so a hole beside a slope, a cave or a ditch was open on one side: on the simulator the
/// bots "sheltered" there were shot all night by skeletons and strays and fought zombies in the hole (sweep b2night-d1: 8 of 16 first deaths).
pub fn walled(w: &mut Wv, f: [i32; 3]) -> bool {
    for d in 2..=3 {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if w.kind_at(f[0] + dx, f[1] - d, f[2] + dz) != K::Solid {
                return false;
            }
        }
    }
    true
}

/// What `shelter` returns: {ok, waited (s), reason?, covered?}.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheltered {
    pub ok: bool,
    pub waited: f64,
    pub reason: Option<String>,
    pub covered: Option<bool>,
}

impl Sheltered {
    fn no(reason: &str) -> Sheltered {
        Sheltered {
            ok: false,
            waited: 0.0,
            reason: Some(reason.into()),
            covered: None,
        }
    }
    pub fn to_json(&self) -> crate::proto::json::Json {
        let mut kv = vec![("ok", j::b(self.ok))];
        if let Some(r) = &self.reason {
            kv.push(("reason", j::s(r)));
        }
        kv.push(("waited", j::n(self.waited)));
        if let Some(c) = self.covered {
            kv.push(("covered", j::b(c)));
        }
        j::o(kv)
    }
}

fn can_dig_in_env(env: &dyn Env, f: [i32; 3], dig: &mut dyn FnMut(&str) -> Option<f64>) -> bool {
    let io = env.io().clone();
    let rules = env.rules().clone();
    let b = io.bot();
    let mut w = Wv::of(&b, &rules);
    let mut keep = |x: i32, y: i32, z: i32| env.keep([x, y, z]) == Some(true);
    can_dig_in(&mut w, f, dig, &mut keep)
}

fn kind_env(env: &dyn Env, c: [i32; 3]) -> K {
    let io = env.io().clone();
    let rules = env.rules().clone();
    let b = io.bot();
    let k = Wv::of(&b, &rules).kind_at(c[0], c[1], c[2]);
    k
}

/// shelter.js `shelter(env, dig, {maxWaitMs, cancel})`: dig in and wait for the morning; nothing (ok, waited 0) by day; gives up (and the
/// walk goes on) when no cell within six blocks and two levels can be dug into.
pub async fn shelter(
    env: &mut dyn Env,
    dig: &mut (dyn FnMut(&str) -> Option<f64> + Send),
    max_wait_ms: f64,
) -> Sheltered {
    if !night_now(env) {
        return Sheltered {
            ok: true,
            waited: 0.0,
            reason: None,
            covered: None,
        };
    }
    let mut f = env.here();
    if !can_dig_in_env(env, f, dig) {
        let mut near: Vec<[i32; 3]> = Vec::new();
        {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let mut w = Wv::of(&b, &rules);
            for dx in -6..=6 {
                for dz in -6..=6 {
                    for dy in -2..=2 {
                        let c = [f[0] + dx, f[1] + dy, f[2] + dz];
                        if (dx != 0 || dz != 0 || dy != 0)
                            && node_kind_of(&mut w, c[0], c[1], c[2], false) == Some(NK::Stand)
                        {
                            let mut keep =
                                |x: i32, y: i32, z: i32| env.keep([x, y, z]) == Some(true);
                            if can_dig_in(&mut w, c, dig, &mut keep) {
                                near.push(c);
                            }
                        }
                    }
                }
            }
        }
        let d = |c: &[i32; 3]| {
            hypot([
                f64::from(c[0] - f[0]),
                f64::from(c[1] - f[1]),
                f64::from(c[2] - f[2]),
            ])
        };
        near.sort_by(|a, b| d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal));
        let mut moved = false;
        for c in near.iter().take(4) {
            let r = exec(
                env,
                "move_to",
                j::cell(*c),
                ExecO {
                    max_ticks: Some(200),
                    cancel: None,
                },
            )
            .await;
            if r.ok {
                moved = true;
                break;
            }
        }
        f = env.here();
        if !moved || !can_dig_in_env(env, f, dig) {
            env.say(&format!(
                "shelter: none ({} cells near, moved {moved})",
                near.len()
            ));
            return Sheltered::no("no_shelter");
        }
    }
    let top = f;
    for d in 1..=3 {
        let c = [top[0], top[1] - d, top[2]];
        let m = exec(
            env,
            "mine",
            j::merge(j::cell(c), j::o(vec![("collect", j::b(true))])),
            ExecO {
                max_ticks: Some(300),
                cancel: None,
            },
        )
        .await;
        if !m.ok && kind_env(env, c) == K::Solid {
            env.say(&format!("shelter: dig {c:?} failed {:?}", m.reason));
            return Sheltered::no(m.reason.as_deref().unwrap_or("stuck"));
        }
        let mut i = 0;
        while i < 30 && env.here()[1] > c[1] {
            env.sleep(100.0).await;
            i += 1;
        }
    }
    let cover = [top[0], top[1] - 1, top[2]];
    // unit b2night: the bot must be at the bottom (feet three down) before it closes the hole; elsewhere the cover protects nothing
    let bottom = [top[0], top[1] - 3, top[2]];
    // a bot that stood across a cell edge stays on the rim when the cell under it is dug: it steps into the hole
    if env.here() != bottom {
        let _ = exec(
            env,
            "move_to",
            j::cell(bottom),
            ExecO {
                max_ticks: Some(100),
                cancel: None,
            },
        )
        .await;
        let mut i = 0;
        while i < 20 && env.here() != bottom {
            env.sleep(100.0).await;
            i += 1;
        }
    }
    if env.here() != bottom {
        env.say(&format!("shelter: not at the bottom {bottom:?}"));
        return Sheltered::no("not_down");
    }
    let temps = env.temps();
    let dim = dim_of(env.io().bot().session.state.game.dimension.as_deref());
    let me = env.io().bot().session.state.username.clone();
    let item = env.temp_item(1);
    let mut covered = false;
    if let Some(item) = item {
        if let Some(t) = temps.as_ref() {
            t.add(&dim, cover, Some(&item), "scaffold", &me);
        }
        let p = exec(
            env,
            "place",
            j::merge(j::cell(cover), j::o(vec![("item", j::s(&item))])),
            ExecO {
                max_ticks: Some(160),
                cancel: None,
            },
        )
        .await;
        covered = p.ok || kind_env(env, cover) == K::Solid;
    }
    env.say(&format!("shelter: in, covered {covered}"));
    let t0 = env.now();
    let mut breached = false;
    while night_now(env) && env.now() - t0 < max_wait_ms {
        if env.cancel().is_set() {
            break;
        }
        // unit b2night: a reflex (or a blast) took the bot out of its hole: this shelter protects nothing any more; the walker digs in
        // again where the bot is
        let h = env.here();
        if h != bottom {
            env.say(&format!(
                "shelter: out of the hole {bottom:?} -> {h:?} (cover {:?})",
                kind_env(env, cover)
            ));
            breached = true;
            break;
        }
        let (food, hp) = {
            let b = env.io().bot();
            (b.session.state.food, b.session.state.health)
        };
        // the walker's meal rule (vanilla heals only from 18 food up); before, 14
        if food.is_some_and(|f| super::go::wants_meal(i64::from(f), hp.map_or(20.0, f64::from))) {
            let _ = exec(
                env,
                "eat",
                j::o(vec![]),
                ExecO {
                    max_ticks: Some(200),
                    cancel: None,
                },
            )
            .await;
        }
        env.sleep(2000.0).await;
    }
    env.say(&format!(
        "shelter: out after {} s (cancel {}, breached {breached})",
        round((env.now() - t0) / 1000.0),
        env.cancel().is_set()
    ));
    if covered {
        let m = exec(
            env,
            "mine",
            j::merge(j::cell(cover), j::o(vec![("collect", j::b(true))])),
            ExecO {
                max_ticks: Some(200),
                cancel: None,
            },
        )
        .await;
        if m.ok || kind_env(env, cover) != K::Solid {
            if let Some(t) = temps.as_ref() {
                t.remove(&dim, cover);
            }
        }
    }
    Sheltered {
        ok: true,
        waited: round((env.now() - t0) / 1000.0),
        reason: breached.then(|| "breached".to_string()),
        covered: Some(covered),
    }
}

/// A result of `exec` as shelter.js reads it (kept for callers that want the R).
pub fn r_ok(r: &R) -> bool {
    r.ok
}

#[cfg(test)]
mod tests {
    use super::*;

    /// test_nav_shelter_pure.js: the night rule is off on Peaceful and on for every other difficulty.
    #[test]
    fn night_rule_and_difficulty() {
        assert_eq!(is_night(Some(15000.0), None), Some(true));
        assert_eq!(is_night(Some(3000.0), None), Some(false));
        assert_eq!(is_night(Some(15000.0), Some("peaceful")), Some(false));
        assert_eq!(is_night(Some(15000.0), Some("normal")), Some(true));
        assert_eq!(is_night(Some(15000.0), Some("hard")), Some(true));
        assert_eq!(is_night(None, None), None);
        set_difficulty(Some("Peaceful"));
        assert_eq!(difficulty().as_deref(), Some("peaceful"));
        set_difficulty(None);
        assert_eq!(difficulty(), None);
    }
}
