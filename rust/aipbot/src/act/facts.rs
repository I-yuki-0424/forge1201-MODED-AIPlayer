//! What the body reads from the client's state each tick (health, attributes, effects, game mode, ...), as plain values. `client::State` owns
//! them; the host fills a [`Facts`] per tick (cheap: borrowed slices). Each field names the mineflayer value it stands for, so the lookups
//! below behave as the JS ones do, including where those miss (see [`Facts::attr`]).

/// mineflayer's `bot.game.gameMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GameMode {
    #[default]
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    /// From the protocol's game mode number (login, respawn, game_state_change reason 3).
    pub fn from_id(id: i32) -> GameMode {
        match id & 3 {
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => GameMode::Survival,
        }
    }
}

/// One attribute modifier as the 767 packet carries it (`uuid` is a resource id string on 1.21.1, e.g. "minecraft:sprinting").
#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub id: String,
    pub amount: f64,
    pub operation: i32,
}

/// One entry of mineflayer's `entity.attributes`: the key exactly as the packet names it (1.21.1: "generic.movement_speed", without
/// "minecraft:"), the base value and the modifiers.
#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub key: String,
    pub value: f64,
    pub modifiers: Vec<Modifier>,
}

/// The facts of one tick.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// `bot.game.gameMode`
    pub game_mode: GameMode,
    /// `bot.food` (None before the first update_health: the physics then takes 20)
    pub food: Option<f64>,
    /// `bot.entity.attributes` of the bot's own entity, in arrival order of their keys
    pub attributes: &'a [Attr],
    /// `bot.entity.effects` of the bot's own entity: (effect id as the packet sends it, amplifier)
    pub effects: &'a [(i32, i32)],
    /// `bot.inventory.slots[8]` (feet) is leather boots
    pub feet_leather_boots: bool,
    /// prismarine-physics' `depthStrider` (read from the boots' NBT; 0 when the boots carry components, as on 1.21.1)
    pub depth_strider: f64,
    /// `/nether/.test(bot.game.dimension)`
    pub ultra_warm: bool,
    /// `bot.game.minY` (-64 when not a finite number)
    pub min_y: f64,
    /// `bot.physicsEnabled` (mineflayer's; the RL environment switches it)
    pub physics_enabled: bool,
}

impl Default for Facts<'_> {
    fn default() -> Self {
        Facts {
            game_mode: GameMode::Survival,
            food: None,
            attributes: &[],
            effects: &[],
            feet_leather_boots: false,
            depth_strider: 0.0,
            ultra_warm: false,
            min_y: -64.0,
            physics_enabled: true,
        }
    }
}

impl Facts<'_> {
    /// `attributes[resource]` as src/native/physics/index.js and dig.js look it up: by the registry's resource name ("minecraft:generic.gravity").
    /// On 1.21.1 mineflayer keys the map by the packet's name without the namespace, so these lookups find nothing and the defaults apply; this
    /// is the JS behaviour (the oracle) and is kept here on purpose (docs/proposed/bot-rust/act.md, open issues).
    pub fn attr(&self, resource: &str) -> Option<&Attr> {
        self.attributes.iter().rev().find(|a| a.key == resource)
    }

    /// prismarine-physics `getEffectLevel(mcData, name, effects)`: amplifier + 1 of the effect whose id the data names, else 0.
    pub fn effect_level(&self, id: Option<u32>) -> f64 {
        match id {
            Some(id) => self
                .effects
                .iter()
                .rev()
                .find(|e| e.0 as i64 == id as i64)
                .map_or(0.0, |e| (e.1 + 1) as f64),
            None => 0.0,
        }
    }
}

/// AttributeInstance.calculateValue of a mineflayer attribute entry (src/native/physics/index.js `attrValue`).
pub fn attr_value(e: Option<&Attr>, def: f64) -> f64 {
    let e = match e {
        Some(e) => e,
        None => return def,
    };
    let mut d = e.value;
    for m in &e.modifiers {
        if m.operation == 0 {
            d += m.amount;
        }
    }
    let mut v = d;
    for m in &e.modifiers {
        if m.operation == 1 {
            v += d * m.amount;
        }
    }
    for m in &e.modifiers {
        if m.operation == 2 {
            v *= 1.0 + m.amount;
        }
    }
    v
}
