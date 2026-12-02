//! The bot as drive.js reads it: world.js `seen`, `bot.blockAt`, `bot.players`, `bot.entities`, the pack, the body, `bot.chat`.

use super::pure::{Look, Seen};
use crate::bot::Bot;
use crate::build::facts::seen_of;
use crate::build::ledger::Cell;
use crate::build::mover::{bot_world, Blk};
use crate::build::state::St;
use crate::data::Registry;
use crate::proto::v767::play_s;
use aipcore::table::Table;
use aipcore::world::World;

/// A [`Look`] over the bot's own world (its snapshot with its predictions in front).
pub struct BotLook<'a> {
    w: Box<dyn World + 'a>,
    reg: &'a Registry,
    t: &'a Table,
}
impl<'a> BotLook<'a> {
    pub fn new(bot: &'a Bot) -> BotLook<'a> {
        BotLook {
            w: bot_world(bot),
            reg: &bot.kit.reg,
            t: &bot.kit.table,
        }
    }
    /// world.js `seen(bot, c)`
    pub fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
        let s = self.w.state(x, y, z)?;
        Some(seen_of(self.reg, s))
    }
    /// `bot.blockAt(p, false)` as the mover reads it
    pub fn blk(&mut self, x: i32, y: i32, z: i32) -> Option<Blk> {
        let s = self.w.state(x, y, z)?;
        Some(crate::build::mover::blk_of(self.reg, self.t, s))
    }
}
impl Look for BotLook<'_> {
    fn look(&mut self, x: i32, y: i32, z: i32) -> Option<Seen> {
        let s = self.w.state(x, y, z)?;
        let st = seen_of(self.reg, s);
        let empty = self.t.flags(s) & aipcore::flags::BLOCK_BOX == 0;
        Some(Seen { st, empty })
    }
}

/// world.js `seen(bot, c)`.
pub fn seen(bot: &Bot, c: Cell) -> Option<St> {
    BotLook::new(bot).seen(c.0, c.1, c.2)
}
/// `bot.blockAt(c, false)` (name, boundingBox 'block', shapes).
pub fn block_at(bot: &Bot, c: Cell) -> Option<Blk> {
    BotLook::new(bot).blk(c.0, c.1, c.2)
}
/// `(bot.blockAt(c) || {}).name`
pub fn name_at(bot: &Bot, c: Cell) -> Option<String> {
    block_at(bot, c).map(|b| b.name)
}

/// `bot.entity.position`
pub fn pos(bot: &Bot) -> [f64; 3] {
    bot.act.body.entity.pos
}
/// `!!bot.entity` (the bot has logged in and has a body)
pub fn has_entity(bot: &Bot) -> bool {
    bot.session.state.me.is_some()
}
/// move.js `feet(bot)` as a cell.
pub fn feet(bot: &Bot) -> Cell {
    let f = crate::build::mover::feet(bot);
    (f[0], f[1], f[2])
}

/// The players the bot sees with an entity: (username, position) in `bot.players` key order; the bot's own entry reads its body.
pub fn players(bot: &Bot) -> Vec<(String, [f64; 3])> {
    let st = &bot.session.state;
    let me = st.username.clone();
    let mut out = Vec::new();
    for p in st.players() {
        let Some(id) = p.entity else { continue };
        if p.username == me {
            if st.me == Some(id) {
                out.push((p.username.clone(), pos(bot)));
                continue;
            }
        }
        if let Some(e) = st.entity(id) {
            out.push((p.username.clone(), e.position));
        }
    }
    out
}

/// `crewAt(job, bot)`: the live positions of the other bots of the crew (`members`: `job.bots`' names).
pub fn crew_at(bot: &Bot, members: &dyn Fn(&str) -> bool) -> Vec<[f64; 3]> {
    let me = bot.session.state.username.clone();
    players(bot)
        .into_iter()
        .filter(|(n, _)| *n != me && members(n))
        .map(|(_, p)| p)
        .collect()
}

/// `bodyIn`'s bodies: every player's entity position, the bot's own included once.
pub fn bodies(bot: &Bot) -> Vec<[f64; 3]> {
    let me = bot.session.state.username.clone();
    let mut v: Vec<[f64; 3]> = Vec::new();
    let mut own = false;
    for (n, p) in players(bot) {
        if n == me {
            own = true;
        }
        v.push(p);
    }
    if has_entity(bot) && !own {
        v.push(pos(bot));
    }
    v
}

/// `bot.inventory.items()` as (name, count).
pub fn items(bot: &Bot) -> Vec<(String, f64)> {
    bot.inv
        .inventory
        .items()
        .iter()
        .map(|(_, i)| (i.name.to_string(), f64::from(i.count)))
        .collect()
}
/// `bot.inventory.items().some((i) => i.name === n)`
pub fn carries(bot: &Bot, n: &str) -> bool {
    bot.inv.inventory.items().iter().any(|(_, i)| &*i.name == n)
}

/// `Object.values(bot.entities)` of item entities: (id, position).
pub fn item_entities(bot: &Bot) -> Vec<(i32, [f64; 3])> {
    let reg = &bot.kit.reg;
    bot.session
        .state
        .entities()
        .into_iter()
        .filter(|e| e.name(reg) == Some("item"))
        .map(|e| (e.id, e.position))
        .collect()
}

/// The players' entities in the cell column (`Object.values(bot.entities).filter(type === 'player' ...)`): their usernames.
pub fn players_in(bot: &Bot, x: i32, z: i32, y: i32) -> Vec<String> {
    let me = bot.session.state.username.clone();
    let mut out = Vec::new();
    for e in bot.session.state.entities() {
        if e.username.is_none() {
            continue;
        }
        let p = if Some(e.id) == bot.session.state.me {
            pos(bot)
        } else {
            e.position
        };
        let _ = &me;
        if p[0].floor() as i32 == x && p[2].floor() as i32 == z && (p[1] - f64::from(y)).abs() < 1.8
        {
            out.push(e.username.clone().unwrap_or_default());
        }
    }
    out
}

/// `bot.game.dimension`
pub fn dimension(bot: &Bot) -> String {
    bot.session.state.game.dimension.clone().unwrap_or_default()
}
/// `/nether/.test(String(bot.game && bot.game.dimension))`
pub fn in_nether(bot: &Bot) -> bool {
    dimension(bot).contains("nether")
}
/// `bot.game.gameMode`
pub fn game_mode(bot: &Bot) -> String {
    bot.session.state.game.game_mode.clone().unwrap_or_default()
}
/// `bot.health`
pub fn health(bot: &Bot) -> f64 {
    bot.session.state.health.map_or(0.0, f64::from)
}
/// `bot.oxygenLevel` (None: never sent)
pub fn oxygen(bot: &Bot) -> Option<f64> {
    bot.session.state.oxygen_level
}
/// `bot.entity.isInWater`
pub fn in_water(bot: &Bot) -> bool {
    bot.act.body.entity.in_water
}
/// `bot.entity.onGround`
pub fn on_ground(bot: &Bot) -> bool {
    bot.act.body.entity.on_ground
}
/// `bot._client.ended` (or no world: the connection is gone)
pub fn ended(bot: &Bot) -> bool {
    bot.is_closed()
}

/// `bot.chat(msg)`: a chat_message as mineflayer sends it on 1.21.1 (unsigned: salt 0, no signature, no acknowledgements).
pub fn chat(bot: &mut Bot, msg: &str) {
    let ts = bot.act.at.wall as i64;
    bot.out
        .push(play_s::Packet::ChatMessage(play_s::ChatMessage {
            message: msg.to_string(),
            timestamp: ts,
            salt: 0,
            signature: None,
            offset: 0,
            acknowledged: vec![0, 0, 0],
        }));
}

/// The bot's world as a [`Look`] that holds no lock of the bot: for goals read inside a search (where the bot is locked).
#[derive(Clone)]
pub struct SnapLook {
    world: Option<std::sync::Arc<crate::world::World>>,
    bot: crate::world::BotId,
    overlay: crate::act::overlay::Overlay,
    reg: std::sync::Arc<Registry>,
    t: std::sync::Arc<Table>,
}
impl SnapLook {
    pub fn new(bot: &Bot) -> SnapLook {
        SnapLook {
            world: bot.session.world().cloned(),
            bot: bot.session.bot,
            overlay: bot.act.overlay.clone(),
            reg: bot.kit.reg.clone(),
            t: crate::skills::planner::table_rc(bot),
        }
    }
}
impl Look for SnapLook {
    fn look(&mut self, x: i32, y: i32, z: i32) -> Option<Seen> {
        let w = self.world.as_ref()?;
        let s = self.overlay.over(w.snapshot_for(self.bot)).state(x, y, z)?;
        let st = seen_of(&self.reg, s);
        let empty = self.t.flags(s) & aipcore::flags::BLOCK_BOX == 0;
        Some(Seen { st, empty })
    }
}
