//! src/work/bot/guard.js: defence during a job. A bot that is attacked while it works stops, kills what attacks it, and goes on. Defensive
//! only: a threat exists only when the bot lost health a moment ago AND a hostile mob is close enough to be the cause. [`Guard`] is the
//! pure part (health readings, entity lists); [`threat`] and [`defend`] are guard.js `attach`'s `threat()` / `defend(execute)` over the work
//! env (the health readings come from the host's brain, which sees every update: `PerBot::hurt`).
//!
//! Kept as in the JS: `defend` eats only when hurt and hungry (health <= 12, food < 20); an `invalid_target` forgets the hurt.

use super::env::BotEnv;
use crate::proto::json::Json;
use crate::skills::runner::{j, Reason};

/// guard.js MELEE_R, RANGED_R, HURT_MS
pub const MELEE_R: f64 = 5.0;
pub const RANGED_R: f64 = 20.0;
pub const HURT_MS: f64 = 4000.0;

/// guard.js HOSTILE
pub fn hostile_name(n: &str) -> bool {
    matches!(
        n,
        "zombie"
            | "zombie_villager"
            | "husk"
            | "drowned"
            | "skeleton"
            | "stray"
            | "wither_skeleton"
            | "spider"
            | "cave_spider"
            | "creeper"
            | "witch"
            | "pillager"
            | "vindicator"
            | "evoker"
            | "vex"
            | "ravager"
            | "phantom"
            | "slime"
            | "magma_cube"
            | "blaze"
            | "ghast"
            | "piglin_brute"
            | "hoglin"
            | "zoglin"
            | "silverfish"
            | "endermite"
            | "guardian"
            | "elder_guardian"
            | "warden"
            | "shulker"
            | "enderman"
            | "zombified_piglin"
            | "piglin"
    )
}
/// guard.js RANGED
pub fn ranged(n: &str) -> bool {
    matches!(
        n,
        "skeleton"
            | "stray"
            | "blaze"
            | "ghast"
            | "pillager"
            | "witch"
            | "guardian"
            | "elder_guardian"
            | "shulker"
            | "wither_skeleton"
    )
}

/// An entity as guard.js reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub id: i32,
    pub name: String,
    pub ty: String,
    pub pos: [f64; 3],
}

/// The mob to fight: (id, name, distance).
#[derive(Clone, Debug, PartialEq)]
pub struct Threat {
    pub id: i32,
    pub name: String,
    pub d: f64,
}

/// guard.js `Guard`.
#[derive(Clone, Debug)]
pub struct Guard {
    pub hp: Option<f64>,
    pub hurt_at: f64,
    pub defending: bool,
    pub fights: u32,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            hp: None,
            hurt_at: f64::NEG_INFINITY,
            defending: false,
            fights: 0,
        }
    }
}

impl Guard {
    /// A health reading: a drop is damage; the first reading only sets the baseline.
    pub fn health(&mut self, hp: f64, now: f64) {
        if self.hp.is_some_and(|h| hp < h) {
            self.hurt_at = now;
        }
        self.hp = Some(hp);
    }

    /// Hurt recently, hostile, and near enough to be the attacker (melee range, or a shooter within its range); nearest first.
    pub fn threat(&self, me: [f64; 3], entities: &[Seen], now: f64) -> Option<Threat> {
        if now - self.hurt_at > HURT_MS || !self.hp.is_some_and(|h| h > 0.0) {
            return None;
        }
        let mut best: Option<Threat> = None;
        for e in entities {
            if !(e.ty == "hostile" || hostile_name(&e.name)) {
                continue;
            }
            let d = aipcore::jsmath::hypot([e.pos[0] - me[0], e.pos[1] - me[1], e.pos[2] - me[2]]);
            let r = if ranged(&e.name) { RANGED_R } else { MELEE_R };
            if d <= r && best.as_ref().is_none_or(|b| d < b.d) {
                best = Some(Threat {
                    id: e.id,
                    name: e.name.clone(),
                    d,
                });
            }
        }
        best
    }
}

/// attach's `look()`: the entities (not the bot, not players, not items) as guard.js lists them.
fn look(env: &BotEnv, g: &Guard) -> Option<Threat> {
    let (me, list) = {
        let b = env.io.bot();
        let st = &b.session.state;
        let reg = &b.kit.reg;
        let list: Vec<Seen> = st
            .entities()
            .into_iter()
            .filter(|e| Some(e.id) != st.me)
            .filter_map(|e| {
                let ty = e.type_name(reg).unwrap_or("").to_string();
                let name = e.name(reg).unwrap_or("").to_string();
                (ty != "player" && name != "item").then_some(Seen {
                    id: e.id,
                    name,
                    ty,
                    pos: e.position,
                })
            })
            .collect();
        (b.act.body.entity.pos, list)
    };
    g.threat(me, &list, env.now())
}

/// The guard's readings so far (the brain's health readings since this env's guard was attached).
fn guard_of(env: &BotEnv) -> Guard {
    let h = env.per_bot.hurt.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = env.guard.clone().unwrap_or_default();
    g.hp = h.0;
    // a hurt before the guard was attached is not one (attach: the first reading is the baseline)
    if h.1 >= env.guard_since {
        g.hurt_at = h.1;
    }
    g
}

/// attach's `threat()`: none while the bot defends.
pub fn threat(env: &BotEnv) -> Option<Threat> {
    let g = guard_of(env);
    if g.defending {
        return None;
    }
    look(env, &g)
}

/// attach's `defend(execute)`: fight until nothing attacks the bot any more (at most 8 rounds); eats when hurt and hungry.
/// `{fought, killed, ended?}`.
pub async fn defend(env: &mut BotEnv) -> Json {
    let (mut fought, mut killed) = (0i64, 0i64);
    let mut g = env.guard.take().unwrap_or_default();
    g.defending = true;
    env.guard = Some(g);
    let mut ended: Option<Reason> = None;
    for _ in 0..8 {
        if env.cancel.is_set() {
            break;
        }
        let mut g = guard_of(env);
        g.defending = false;
        let Some(t) = look(env, &g) else { break };
        fought += 1;
        let c = env.cancel.clone();
        let r = env
            .execute(
                "attack",
                &j::o(vec![("entity", j::i(i64::from(t.id)))]),
                c,
                None,
            )
            .await;
        if r.ok {
            killed += 1;
        } else if matches!(
            r.reason,
            Some(Reason::Died | Reason::Disconnected | Reason::Cancelled)
        ) {
            ended = r.reason;
            break;
        } else if r.reason == Some(Reason::InvalidTarget) {
            // gone before the first blow: not a threat any more (`hurtAt = -Infinity`: only a later hurt counts)
            env.guard_since = env.now() + 0.5;
        }
    }
    if ended.is_none() {
        let (hp, food) = {
            let b = env.io.bot();
            (
                b.session.state.health.map_or(20.0, f64::from),
                b.session.state.food.unwrap_or(20),
            )
        };
        if hp <= 12.0 && food < 20 && !env.cancel.is_set() {
            let c = env.cancel.clone();
            let _ = env.execute("eat", &j::o(vec![]), c, None).await;
        }
    }
    if let Some(g) = env.guard.as_mut() {
        g.defending = false;
        g.fights += fought as u32;
    }
    let mut out = vec![("fought", j::i(fought)), ("killed", j::i(killed))];
    if let Some(e) = ended {
        out.push(("ended", j::s(e.as_str())));
    }
    j::o(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(id: i32, name: &str, ty: &str, pos: [f64; 3]) -> Seen {
        Seen {
            id,
            name: name.into(),
            ty: ty.into(),
            pos,
        }
    }

    #[test]
    fn a_threat_needs_a_recent_hurt_and_a_hostile_in_range() {
        let mut g = Guard::default();
        g.health(20.0, 0.0);
        let mobs = [
            seen(1, "zombie", "hostile", [3.0, 0.0, 0.0]),
            seen(2, "skeleton", "hostile", [15.0, 0.0, 0.0]),
            seen(3, "cow", "passive", [1.0, 0.0, 0.0]),
        ];
        assert_eq!(
            g.threat([0.0; 3], &mobs, 100.0),
            None,
            "the first reading is the baseline: no hurt"
        );
        g.health(16.0, 1000.0);
        assert_eq!(
            g.threat([0.0; 3], &mobs, 1500.0).map(|t| t.id),
            Some(1),
            "the nearest hostile"
        );
        assert_eq!(
            g.threat([0.0; 3], &mobs[1..], 1500.0).map(|t| t.id),
            Some(2),
            "a shooter counts within 20"
        );
        assert_eq!(
            g.threat([0.0; 3], &mobs[2..], 1500.0),
            None,
            "a cow is not a threat"
        );
        assert_eq!(
            g.threat([0.0; 3], &mobs, 1000.0 + HURT_MS + 1.0),
            None,
            "the hurt is old"
        );
        g.health(0.0, 6000.0);
        assert_eq!(g.threat([0.0; 3], &mobs, 6000.0), None, "dead");
    }
}
