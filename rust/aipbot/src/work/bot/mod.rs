//! Port of src/work/bot (docs/proposed/bot-rust/work-bot.md): the work bot's behaviour on top of the action layer (skills), the stack, nav and
//! the experts. The JS is the oracle: the moves are compared on the corpus (L4, `work::bot::l4`), the pure parts on generated cases (L3).
//!
//! Every `bot.__*` field the JS hangs on a bot and every closure of `botEnv` is explicit state here: [`Pack`] (what the temporary-block
//! choice reads: the operator's temporary blocks, the job's hold-back), the action layer's `Rules` / `Site` (temps, fixtures, the mine box,
//! the preempt flag), and the env ([`env::WorkEnv`]).

pub mod abyss;
pub mod bed;
pub mod bridge;
pub mod climb;
pub mod drops;
pub mod enddump;
pub mod env;
pub mod escape;
pub mod exit;
pub mod force;
pub mod guard;
pub mod janitor;
pub mod journey;
pub mod l4;
pub mod l4_reflex;
pub mod l4_work;
pub mod moves;
pub mod problems;
pub mod queue;
pub mod ranged;
pub mod reach;
pub mod reflex;
pub mod route;
pub mod script;
pub mod travel;
pub mod upkeep;
pub mod v8sort;
pub mod watch;
pub mod water;
pub mod worker;

use crate::bot::Bot;
use crate::work::tempblocks::TempBlocks;

/// What the work layer's temporary-block choice reads beside the pack (tempblocks.js module state and `bot.__reserve`).
#[derive(Clone, Debug, Default)]
pub struct Pack {
    /// tempblocks.js `EXTRA` / `ONLY` (the process' `TEMP_BLOCK`, the console's `tempBlock`)
    pub temp_blocks: TempBlocks,
    /// `bot.__reserve`: what a build job holds back from temporary use (item name -> count)
    pub reserve: Vec<(String, f64)>,
}

impl Pack {
    /// The pack of a bot whose process has `TEMP_BLOCK` = `v`.
    pub fn with_env(v: Option<&str>) -> Pack {
        Pack {
            temp_blocks: TempBlocks::from_env(v),
            reserve: Vec::new(),
        }
    }
    /// tempblocks.js `freeHeld(bot)`: the pack as [(name, count)] less what a job holds back.
    pub fn free_held(&self, bot: &Bot) -> Vec<(String, f64)> {
        crate::work::tempblocks::free_held(&held(bot), &self.reserve)
    }
    /// tempblocks.js `reservedOf(bot, name)`
    pub fn reserved_of(&self, name: &str) -> f64 {
        crate::work::tempblocks::reserved_of(&self.reserve, name)
    }
    /// tempblocks.js `choose(freeHeld(bot), bot.registry, {min, hand, valueOf: janitor.valueOf})`
    pub fn choose(&self, bot: &Bot, min: f64, hand: bool) -> Option<String> {
        let held = self.free_held(bot);
        let v = |n: &str| crate::work::values::value_of(n, &[]);
        self.temp_blocks
            .choose(&held, Some(&bot.kit.reg), min, hand, Some(&v))
    }
    /// tempblocks.js `isTemp(name, bot.registry, janitor.valueOf)`
    pub fn is_temp(&self, bot: &Bot, name: &str) -> bool {
        let v = |n: &str| crate::work::values::value_of(n, &[]);
        self.temp_blocks.is_temp(name, Some(&bot.kit.reg), Some(&v))
    }
    /// moves.js `TEMP_ITEMS[0]` (tempblocks.js BASE: the operator's names, then cobblestone ...)
    pub fn first_base(&self) -> String {
        self.temp_blocks
            .base()
            .first()
            .map_or_else(|| "cobblestone".to_string(), |s| s.to_string())
    }
}

/// `bot.inventory.items()` as [(name, count)] in slot order.
pub fn held(bot: &Bot) -> Vec<(String, f64)> {
    bot.inv
        .inventory
        .items()
        .iter()
        .map(|(_, i)| (i.name.to_string(), f64::from(i.count)))
        .collect()
}

/// The bot's dimension as fixtures.js `dimOf` names it.
pub fn dim_of(bot: &Bot) -> String {
    crate::skills::options::dim_of(bot.session.state.game.dimension.as_deref())
}
