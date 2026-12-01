//! src/rl/damage_log.js: what hurt the bot, per command, from the server's own `damage_event` and `death_combat_event` and the health drops.
//!
//! On Fabric 1.21.1 the JS gets no damage-type names (its `damageTypeNames` reads the login packet's dimension codec, which moved to the
//! configuration phase in 1.20.2: every source is `type<id>`) and no death key (`deathKey` reads `translate` / `text` of a JSON chat object;
//! 1.21.1 sends an NBT component, so the key is "?"). Both are kept for parity (docs/proposed/bot-rust/rl.md section 5).

use super::js::{self, js_round, Json};
use super::observation::dist;
use crate::bot::Bot;
use crate::proto::v767::play_c;

/// One row: a hit (`src`, `by`, `direct`, `dist`, `d`), a loss without a hit (`d`), or a death (`msg`), at physics tick `t`.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Hit {
        t: u64,
        src: String,
        by: Option<String>,
        direct: Option<String>,
        dist: Option<f64>,
        d: Option<f64>,
    },
    Loss {
        t: u64,
        d: f64,
    },
    Death {
        t: u64,
        msg: String,
    },
}

impl Row {
    fn t(&self) -> u64 {
        match self {
            Row::Hit { t, .. } | Row::Loss { t, .. } | Row::Death { t, .. } => *t,
        }
    }
    pub fn to_json(&self) -> Json {
        match self {
            Row::Hit {
                t,
                src,
                by,
                direct,
                dist,
                d,
            } => {
                let mut kv = vec![
                    ("t", js::int(*t as i64)),
                    ("k", js::s("hit")),
                    ("src", js::s(src)),
                    ("by", by.as_deref().map_or(Json::Null, js::s)),
                ];
                if let Some(x) = direct {
                    kv.push(("direct", js::s(x)));
                }
                if let Some(x) = dist {
                    kv.push(("dist", js::num(*x)));
                }
                if let Some(x) = d {
                    kv.push(("d", js::num(*x)));
                }
                js::obj(kv)
            }
            Row::Loss { t, d } => js::obj(vec![
                ("t", js::int(*t as i64)),
                ("k", js::s("loss")),
                ("d", js::num(*d)),
            ]),
            Row::Death { t, msg } => js::obj(vec![
                ("t", js::int(*t as i64)),
                ("k", js::s("death")),
                ("msg", js::s(msg)),
            ]),
        }
    }
}

/// damage_log.js `deathKey(message)` for the message 1.21.1 sends (an NBT text component): no `translate` / `text` the JS can read.
pub fn death_key(_message: &crate::proto::nbt::Nbt) -> String {
    "?".into()
}

pub struct DamageLog {
    pub rows: Vec<Row>,
    /// damage type names by registry id (empty on 1.21.1, see the module doc)
    pub types: Vec<Option<String>>,
    pub cap: usize,
    /// physicsTick events since the log was made
    pub tick: u64,
    /// the last health (NaN until the first)
    pub hp: f64,
}

impl DamageLog {
    pub fn new(bot: &Bot) -> DamageLog {
        DamageLog {
            rows: Vec::new(),
            types: Vec::new(),
            cap: 40,
            tick: 0,
            hp: bot.session.state.health.map_or(f64::NAN, f64::from),
        }
    }

    fn push(&mut self, row: Row) {
        if self.rows.len() < self.cap {
            self.rows.push(row);
        }
    }

    /// `name(id)`: the entity's name or type, '?' when it has neither; None when there is no such entity.
    fn name(bot: &Bot, id: i64) -> Option<String> {
        let reg = &bot.kit.reg;
        let e = bot.session.state.entity(i32::try_from(id).ok()?)?;
        Some(
            e.name(reg)
                .or_else(|| e.type_name(reg))
                .unwrap_or("?")
                .to_string(),
        )
    }

    /// A physicsTick.
    pub fn on_tick(&mut self) {
        self.tick += 1;
    }

    /// `login`: the damage types of the login packet's codec (none on 1.21.1).
    pub fn on_login(&mut self) {
        self.types = Vec::new();
    }

    pub fn on_death_combat(&mut self, p: &play_c::DeathCombatEvent) {
        let msg = death_key(&p.message);
        let t = self.tick;
        self.push(Row::Death { t, msg });
    }

    pub fn on_damage(&mut self, bot: &Bot, p: &play_c::DamageEvent) {
        let st = &bot.session.state;
        let Some(me) = st.me else { return };
        if p.entity_id != me {
            return;
        }
        let (cause, direct) = (i64::from(p.source_cause_id), i64::from(p.source_direct_id));
        let by = if cause != 0 {
            DamageLog::name(bot, cause - 1)
        } else {
            None
        };
        let dname = if direct != 0 {
            DamageLog::name(bot, direct - 1)
        } else {
            None
        };
        let src_id = if cause != 0 { cause } else { direct } - 1;
        let src = i32::try_from(src_id).ok().and_then(|i| st.entity(i));
        let me_pos = bot.act.body.entity.pos;
        let src_name = usize::try_from(p.source_type_id)
            .ok()
            .and_then(|i| self.types.get(i).cloned().flatten())
            .unwrap_or_else(|| format!("type{}", p.source_type_id));
        let mut d = None;
        // the health update can come first: its amount is then in a `loss` row of the last 3 ticks, which this event explains
        if let Some(Row::Loss { t, d: ld }) = self.rows.last() {
            if self.tick - t <= 3 {
                d = Some(*ld);
                self.rows.pop();
            }
        }
        let direct = dname.filter(|x| Some(x) != by.as_ref());
        let row = Row::Hit {
            t: self.tick,
            src: src_name,
            by,
            direct,
            dist: src.map(|e| js_round(dist(e.position, me_pos) * 10.0) / 10.0),
            d,
        };
        self.push(row);
    }

    /// The bot's `health` event.
    pub fn on_health(&mut self, bot: &Bot) {
        let hp = bot.session.state.health.map_or(f64::NAN, f64::from);
        if !self.hp.is_finite() {
            self.hp = hp;
            return;
        }
        let drop = self.hp - hp;
        self.hp = hp;
        if drop.is_nan() || drop <= 0.0 {
            return;
        }
        let amount = js_round(drop * 100.0) / 100.0;
        for i in (0..self.rows.len()).rev() {
            if self.tick - self.rows[i].t() > 3 {
                break;
            }
            if let Row::Hit { d: d @ None, .. } = &mut self.rows[i] {
                *d = Some(amount);
                return;
            }
        }
        let t = self.tick;
        self.push(Row::Loss { t, d: amount });
    }

    /// `take()`: the rows since the last call.
    pub fn take(&mut self) -> Vec<Row> {
        std::mem::take(&mut self.rows)
    }
}
