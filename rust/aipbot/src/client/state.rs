//! `client::State`: what mineflayer keeps of the server's packets apart from the body, the inventory and the world, ported from
//! mineflayer 4.39.0 lib/plugins/{health,game,time,experience,entities,spawn_point,rain,bed (sleeping),chat (received)}.js,
//! prismarine-entity 2.6.0 and src/transport/time_scale.js. Each handler below names its JS origin; the order of the updates
//! inside one packet is mineflayer's (plugin load order, then listener order). docs/proposed/bot-rust/client.md section 3.

use super::js;
use crate::data::Registry;
use crate::proto::nbt::Nbt;
use crate::proto::v767::play_c::{self, Packet};
use crate::proto::v767::types::{EntityMetadataEntryValue as MV, Slot};
use std::collections::BTreeMap;

const PLAYER_HEIGHT: f64 = 1.8;
const CROUCH_HEIGHT: f64 = 1.5;
const PLAYER_WIDTH: f64 = 0.6;
const PLAYER_EYEHEIGHT: f64 = 1.62;
const CROUCH_EYEHEIGHT: f64 = 1.27;
/// Entity metadata indices kept (mineflayer keeps them all; these are the ones mineflayer itself or our JS code reads):
/// 0 shared flags, 1 air supply, 2 custom name (`getCustomName`), 6 pose, 8 the item of an item entity (`getDroppedItem`).
pub const META_KEPT: [u8; 5] = [0, 1, 2, 6, 8];
/// Events queued beyond this are dropped (counted in `State::events_dropped`): nobody draining them must not grow memory.
pub const MAX_EVENTS: usize = 4096;

/// An entity's `type` field (mineflayer sets it in several places; `None` = never set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Player,
    Orb,
    /// an unknown entity type id (`'other'`)
    Other,
    /// minecraft-data's `type` of this registry entity id (`'object'` when it has none)
    Reg(u32),
}

/// An entity's `name`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    Player,
    Orb,
    Unknown,
    Reg(u32),
}

/// One status effect (prismarine-entity `effects[id]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub id: i32,
    pub amplifier: i32,
    pub duration: i32,
}

/// One attribute modifier as the server sent it (1.21: `uuid` is the modifier's id string).
#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub uuid: String,
    pub amount: f64,
    pub operation: i8,
}

/// `entity.attributes[key] = {value, modifiers}`; `key` is minecraft-protocol's mapped name ("generic.movement_speed"), or the
/// number as text for an id outside the mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub key: String,
    pub value: f64,
    pub modifiers: Vec<Modifier>,
}

/// An entity as mineflayer's `bot.entities[id]` holds it (the fields that something reads). For the bot's own entity the body
/// (position, velocity, yaw, pitch, onGround) belongs to `act`; the fields here are the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub id: i32,
    /// creation order (JS key order of negative ids)
    pub(crate) seq: u64,
    pub ty: Option<Ty>,
    pub name: Option<Name>,
    /// `entityType`: the registry id given by the spawn packet (`setEntityData`); unknown ids are kept as sent
    pub entity_type: Option<i32>,
    /// `displayName` / `kind` source: `Some(Name::Reg(id))`, or `Some(Name::Unknown)` ('unknown' both)
    pub info: Option<Name>,
    pub username: Option<String>,
    pub uuid: Option<u128>,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub head_yaw: Option<f64>,
    pub height: f64,
    pub width: f64,
    pub eye_height: Option<f64>,
    /// in insertion order; [`Entity::effects`] gives JS key order
    pub(crate) effects: Vec<Effect>,
    /// `None` until the first attributes packet
    pub attributes: Option<Vec<Attribute>>,
    /// `equipment[i]` (prismarine-entity: an array of 5; a packet may set any index >= 0); `None` = empty slot. Empty (no allocation)
    /// until the first equipment packet: an array of 5 holes and an empty one read the same
    pub equipment: Vec<Option<Slot>>,
    /// the kept metadata entries ([`META_KEPT`]), by key
    pub metadata: Vec<(u8, MV)>,
    pub crouching: Option<bool>,
    pub elytra_flying: Option<bool>,
    /// the vehicle's entity id (mineflayer holds the object; see client.md on ids reused after a destroy)
    pub vehicle: Option<i32>,
    pub passengers: Vec<i32>,
    /// experience orbs: `count`
    pub count: Option<i16>,
}

impl Entity {
    fn new(id: i32, seq: u64) -> Entity {
        Entity {
            id,
            seq,
            ty: None,
            name: None,
            entity_type: None,
            info: None,
            username: None,
            uuid: None,
            position: [0.0; 3],
            velocity: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            head_yaw: None,
            height: 0.0,
            width: 0.0,
            eye_height: None,
            effects: Vec::new(),
            attributes: None,
            equipment: Vec::new(),
            metadata: Vec::new(),
            crouching: None,
            elytra_flying: None,
            vehicle: None,
            passengers: Vec::new(),
            count: None,
        }
    }
    /// `entity.type`
    pub fn type_name<'a>(&self, reg: &'a Registry) -> Option<&'a str> {
        Some(match self.ty? {
            Ty::Player => "player",
            Ty::Orb => "orb",
            Ty::Other => "other",
            Ty::Reg(id) => match reg.entity(id).map(|e| e.kind.as_str()) {
                Some(k) if !k.is_empty() => k,
                _ => "object",
            },
        })
    }
    /// `entity.name`
    pub fn name<'a>(&self, reg: &'a Registry) -> Option<&'a str> {
        name_str(self.name?, reg)
    }
    /// `entity.kind` (minecraft-data's category)
    pub fn kind<'a>(&self, reg: &'a Registry) -> Option<&'a str> {
        match self.info? {
            Name::Reg(id) => reg.entity(id).map(|e| e.category.as_str()),
            _ => Some("unknown"),
        }
    }
    /// `entity.displayName`
    pub fn display_name<'a>(&self, reg: &'a Registry) -> Option<&'a str> {
        match self.info? {
            Name::Reg(id) => reg.entity(id).map(|e| e.display_name.as_str()),
            _ => Some("unknown"),
        }
    }
    /// `entity.effects` in JS key order
    pub fn effects(&self) -> Vec<Effect> {
        let ids: Vec<i32> = self.effects.iter().map(|e| e.id).collect();
        js::int_key_order(&ids)
            .into_iter()
            .map(|i| self.effects[i])
            .collect()
    }
    /// `entity.attributes` in JS key order
    pub fn attributes(&self) -> Vec<&Attribute> {
        let Some(a) = &self.attributes else {
            return Vec::new();
        };
        let keys: Vec<&str> = a.iter().map(|x| x.key.as_str()).collect();
        js::key_order(&keys).into_iter().map(|i| &a[i]).collect()
    }
    /// `entity.metadata[k]` for a kept key
    pub fn meta(&self, k: u8) -> Option<&MV> {
        self.metadata.iter().find(|(x, _)| *x == k).map(|(_, v)| v)
    }
    /// `getDroppedItem()`: the item of an item entity (`metadata[8]` as an item stack; an empty stack is none, as Item.fromNotch).
    pub fn dropped_item(&self, reg: &Registry) -> Option<&Slot> {
        if self.name(reg) != Some("item") {
            return None;
        }
        match self.meta(8) {
            Some(MV::ItemStack(s)) if s.item_count != 0 => Some(s),
            _ => None,
        }
    }
    /// `getCustomName()`: the custom name component (`metadata[2]`), if set.
    pub fn custom_name(&self) -> Option<&Nbt> {
        match self.meta(2) {
            Some(MV::OptionalComponent(Some(n))) | Some(MV::Component(n)) => Some(n),
            _ => None,
        }
    }
    /// `heldItem` (equipment[0])
    pub fn held_item(&self) -> Option<&Slot> {
        self.equipment.first().and_then(|s| s.as_ref())
    }
}

fn name_str(n: Name, reg: &Registry) -> Option<&str> {
    match n {
        Name::Player => Some("player"),
        Name::Orb => Some("experience_orb"),
        Name::Unknown => Some("unknown"),
        Name::Reg(id) => reg.entity(id).map(|e| e.name.as_str()),
    }
}

/// `bot.players[username]`
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub uuid: u128,
    pub username: String,
    pub gamemode: Option<i32>,
    pub listed: Option<i32>,
    pub ping: Option<i32>,
    /// `Some(None)`: the default display name (the username); `Some(Some(c))`: the server's component
    pub display_name: Option<Option<Nbt>>,
    /// the entity id of `player.entity` (`None` for undefined/null)
    pub entity: Option<i32>,
}

/// `bot.game`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub level_type: Option<&'static str>,
    pub hardcore: Option<bool>,
    /// minecraft-protocol's mapped name ("survival"); an id outside the mapping as its number in text
    pub game_mode: Option<String>,
    pub dimension: Option<String>,
    pub min_y: Option<i32>,
    pub height: Option<i32>,
    pub difficulty: Option<&'static str>,
    pub max_players: Option<i32>,
    pub enable_respawn_screen: Option<bool>,
    pub server_view_distance: Option<i32>,
    pub server_brand: Option<String>,
}

/// `bot.time` (the derived fields are computed by [`Time`]'s methods exactly as mineflayer does).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Time {
    pub do_daylight_cycle: bool,
    /// `bigTime` (a BigInt in JS: may exceed i64 by one after the absolute value)
    pub big_time: i128,
    pub big_age: i64,
}
impl Time {
    pub fn time(&self) -> f64 {
        self.big_time as f64
    }
    pub fn time_of_day(&self) -> f64 {
        self.time() % 24000.0
    }
    pub fn day(&self) -> f64 {
        (self.time() / 24000.0).floor()
    }
    pub fn is_day(&self) -> bool {
        let t = self.time_of_day();
        (0.0..13000.0).contains(&t)
    }
    pub fn moon_phase(&self) -> f64 {
        self.day() % 8.0
    }
    pub fn age(&self) -> f64 {
        self.big_age as f64
    }
}

/// `bot.experience`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Experience {
    pub level: i32,
    pub points: i32,
    pub progress: f32,
}

/// The last `abilities` packet (mineflayer keeps none; the body needs flying and the speeds).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Abilities {
    pub flags: i8,
    pub flying_speed: f32,
    pub walking_speed: f32,
}
impl Abilities {
    pub fn invulnerable(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn flying(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn may_fly(&self) -> bool {
        self.flags & 4 != 0
    }
    pub fn instabuild(&self) -> bool {
        self.flags & 8 != 0
    }
}

/// A chat line received (mineflayer's `message` event; `actionBar` for `game_info`).
#[derive(Clone, Debug, PartialEq)]
pub struct Chat {
    /// "system", "game_info" (the action bar) or "chat"
    pub position: &'static str,
    /// the sender's uuid (player chat)
    pub sender: Option<u128>,
    /// prismarine-chat's `msg.translate`: a system message's translation key; a player message's chat type format ("<%s> %s")
    pub translate: Option<String>,
    pub body: ChatBody,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatBody {
    /// `system_chat`: the text component
    System(Nbt),
    /// `player_chat` / `profileless_chat`: the chat type (its registry id; -1 inline), the content (`profileless_chat`'s component;
    /// `player_chat` gives mineflayer none, so its content is `{text: plain}`), the unsigned content (`msg.unsigned`), the sender's
    /// and the target's names
    Player {
        chat_type: i32,
        content: Option<Nbt>,
        plain: Option<String>,
        unsigned: Option<Nbt>,
        name: Nbt,
        target: Option<Nbt>,
    },
}

/// en_us strings of the vanilla chat types' translation keys (prismarine-registry: `formatString = language[key] || key`). A key outside
/// this table stays the key, which differs from JS only for a server-defined chat type that uses another vanilla key (client.md).
const CHAT_FORMATS: [(&str, &str); 8] = [
    ("chat.type.text", "<%s> %s"),
    ("chat.type.emote", "* %s %s"),
    (
        "commands.message.display.incoming",
        "%s whispers to you: %s",
    ),
    ("commands.message.display.outgoing", "You whisper to %s: %s"),
    ("chat.type.announcement", "[%s] %s"),
    ("chat.type.team.text", "%s <%s> %s"),
    ("chat.type.team.sent", "-> %s <%s> %s"),
    ("chat.type.admin", "[%s: %s]"),
];

/// prismarine-chat's `translate` of a system message: the component's `translate`, unless it has a `text` (or `""`) string or number.
fn system_translate(n: &Nbt) -> Option<String> {
    let textual = |v: Option<&Nbt>| {
        matches!(
            v,
            Some(
                Nbt::String(_)
                    | Nbt::Byte(_)
                    | Nbt::Short(_)
                    | Nbt::Int(_)
                    | Nbt::Float(_)
                    | Nbt::Double(_)
            )
        )
    };
    if !matches!(n, Nbt::Compound(_)) || textual(n.get("text")) || textual(n.get("")) {
        return None;
    }
    match n.get("translate") {
        Some(Nbt::String(s)) => Some(s.clone()),
        _ => None,
    }
}

/// The format string prismarine-registry keeps for chat type `n` (its registry id; on 1.21.1 the formats are keyed by the id itself):
/// `None` for an unknown id or a type without a `chat` element (then `ChatMessage.fromNetwork` throws and mineflayer emits no message).
fn chat_format(reg: &Registry, n: i32) -> Option<String> {
    let ct = reg.dynamic("chat_type")?;
    let d = ct.entries.get(usize::try_from(n).ok()?)?.data.as_deref()?;
    let key = crate::data::nbt_find(d, &["chat", "decoration", "translation_key"])
        .or_else(|| crate::data::nbt_find(d, &["chat", "translation_key"]))?;
    let key = key.as_str()?.to_string();
    Some(
        CHAT_FORMATS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
            .unwrap_or(key),
    )
}

/// What mineflayer emits that our JS code listens to, in order; drained by the logic layer ([`State::take_events`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Login,
    /// `game` (login, respawn, game mode change, spawn position)
    Game,
    Spawn,
    Death,
    Respawn,
    Health,
    Experience,
    Breath,
    Time,
    Rain,
    Sleep,
    Wake,
    EntitySpawn(i32),
    EntityGone(i32),
    PlayerCollect {
        collector: i32,
        collected: i32,
    },
    PlayerJoined(String),
    PlayerLeft(String),
    Message(Box<Chat>),
    Kicked(String),
    End(String),
}

/// A packet the client sends because mineflayer would (not movement, not protocol housekeeping: those are `act`'s and `net`'s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duty {
    /// `client_command` action 0: health.js `respawn()` after a death (options.respawn, true by default), and game.js on `win_game`
    Respawn,
}

/// Everything the client keeps of the server's packets except the body, the inventory and the world.
#[derive(Clone, Debug)]
pub struct State {
    pub username: String,
    /// `bot.entity.id` (from `login`)
    pub me: Option<i32>,
    pub is_alive: bool,
    pub health: Option<f32>,
    pub food: Option<i32>,
    pub food_saturation: Option<f32>,
    health_seen: bool,
    pub game: Game,
    pub time: Option<Time>,
    pub experience: Option<Experience>,
    pub oxygen_level: Option<f64>,
    pub spawn_point: [i32; 3],
    pub is_raining: bool,
    pub rain_state: f32,
    pub thunder_state: f32,
    pub is_sleeping: bool,
    pub abilities: Option<Abilities>,
    /// `bot.vehicle` (entity id)
    pub vehicle: Option<i32>,
    /// by id: `entities()` reads the non-negative ids in order without a sort
    entities: BTreeMap<i32, Entity>,
    seq: u64,
    /// `bot.players` in insertion order ([`State::players`] gives JS key order)
    players: Vec<Player>,
    /// `bot.uuidToUsername` in insertion order (its keys are never array indices)
    uuid_to_username: Vec<(u128, String)>,
    /// `bot.player`: the username of the player entry whose entity was the bot's when a player_info named it (it stays set)
    pub bot_player: Option<String>,
    /// player chat of an unknown chat type (mineflayer's listener throws; no message)
    pub chat_dropped: u64,
    /// `set_ticking_state`: the server's tick rate and frozen flag
    pub tick_rate: Option<f32>,
    pub frozen: Option<bool>,
    /// src/transport/time_scale.js `k`: the client clock's speed (GAME_SPEED at start, then tick rate / 20, clamped to [0.1, 10])
    pub time_scale: f64,
    /// mineflayer's createBot option `respawn` (default true)
    pub auto_respawn: bool,
    events: Vec<Event>,
    pub events_dropped: u64,
    duties: Vec<Duty>,
}

impl State {
    pub fn new(username: &str, time_scale: f64) -> State {
        State {
            username: username.to_string(),
            me: None,
            is_alive: true,
            health: None,
            food: None,
            food_saturation: None,
            health_seen: false,
            game: Game::default(),
            time: None,
            experience: None,
            oxygen_level: None,
            spawn_point: [0, 0, 0],
            is_raining: false,
            rain_state: 0.0,
            thunder_state: 0.0,
            is_sleeping: false,
            abilities: None,
            vehicle: None,
            entities: BTreeMap::new(),
            seq: 0,
            players: Vec::new(),
            uuid_to_username: Vec::new(),
            bot_player: None,
            chat_dropped: 0,
            tick_rate: None,
            frozen: None,
            time_scale,
            auto_respawn: true,
            events: Vec::new(),
            events_dropped: 0,
            duties: Vec::new(),
        }
    }

    // ---- reads ----

    pub fn entity(&self, id: i32) -> Option<&Entity> {
        self.entities.get(&id)
    }
    /// `bot.entity` (its body is `act`'s)
    pub fn me(&self) -> Option<&Entity> {
        self.entities.get(&self.me?)
    }
    /// `bot.entities` in JS key order (`Object.values`)
    pub fn entities(&self) -> Vec<&Entity> {
        // ids >= 0 ascending (the map's order), then the negative ones by creation (JS object key order)
        let mut v: Vec<&Entity> = Vec::with_capacity(self.entities.len());
        v.extend(self.entities.range(0..).map(|(_, e)| e));
        let neg = v.len();
        v.extend(self.entities.range(..0).map(|(_, e)| e));
        v[neg..].sort_by_key(|e| e.seq);
        v
    }
    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }
    /// `bot.players` in JS key order
    pub fn players(&self) -> Vec<&Player> {
        let keys: Vec<&str> = self.players.iter().map(|p| p.username.as_str()).collect();
        js::key_order(&keys)
            .into_iter()
            .map(|i| &self.players[i])
            .collect()
    }
    pub fn player(&self, username: &str) -> Option<&Player> {
        self.players.iter().find(|p| p.username == username)
    }
    /// `bot.uuidToUsername[uuid]`
    pub fn username_of(&self, uuid: u128) -> Option<&str> {
        self.uuid_to_username
            .iter()
            .find(|(u, _)| *u == uuid)
            .map(|(_, s)| s.as_str())
    }
    /// `Object.entries(bot.uuidToUsername)`
    pub fn uuid_to_username(&self) -> &[(u128, String)] {
        &self.uuid_to_username
    }
    /// Takes the events queued since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    /// Takes the packets mineflayer would have written since the last call.
    pub fn take_duties(&mut self) -> Vec<Duty> {
        std::mem::take(&mut self.duties)
    }
    /// Approximate heap bytes held (entities, players, events), for the memory figures.
    pub fn heap_bytes(&self) -> usize {
        let ent: usize = self
            .entities
            .values()
            .map(|e| {
                std::mem::size_of::<Entity>()
                    + e.username.as_ref().map_or(0, |s| s.capacity())
                    + e.effects.capacity() * std::mem::size_of::<Effect>()
                    + e.attributes.as_ref().map_or(0, |a| {
                        a.iter()
                            .map(|x| {
                                std::mem::size_of::<Attribute>()
                                    + x.key.capacity()
                                    + x.modifiers.capacity() * std::mem::size_of::<Modifier>()
                                    + x.modifiers.iter().map(|m| m.uuid.capacity()).sum::<usize>()
                            })
                            .sum()
                    })
                    + e.equipment.capacity() * std::mem::size_of::<Option<Slot>>()
                    + e.metadata.capacity() * std::mem::size_of::<(u8, MV)>()
                    + e.passengers.capacity() * 4
            })
            .sum();
        let map = self.entities.len() * (std::mem::size_of::<(i32, Entity)>() + 8);
        let pl: usize = self.players.capacity() * std::mem::size_of::<Player>()
            + self
                .players
                .iter()
                .map(|p| p.username.capacity())
                .sum::<usize>()
            + self.uuid_to_username.capacity() * std::mem::size_of::<(u128, String)>()
            + self
                .uuid_to_username
                .iter()
                .map(|(_, s)| s.capacity())
                .sum::<usize>();
        ent + map + pl + self.events.capacity() * std::mem::size_of::<Event>()
    }

    // ---- updates ----

    fn emit(&mut self, e: Event) {
        if self.events.len() >= MAX_EVENTS {
            self.events_dropped += 1;
            return;
        }
        self.events.push(e);
    }

    /// prismarine-entity via entities.js `fetchEntity`: the entity, created bare when unknown.
    fn fetch(&mut self, id: i32) -> &mut Entity {
        let seq = &mut self.seq;
        self.entities.entry(id).or_insert_with(|| {
            *seq += 1;
            Entity::new(id, *seq)
        })
    }

    /// The internal id -> entity lookup of entities.js `entityDataByInternalId`.
    fn by_internal(reg: &Registry, internal: i32) -> Option<u32> {
        let i = u32::try_from(internal).ok()?;
        reg.entities().find(|e| e.internal_id == i).map(|e| e.id)
    }

    /// One play packet routed to the State (hooks::route), after the world store saw it.
    pub fn apply(&mut self, p: &Packet, reg: &Registry) {
        match p {
            Packet::Login(l) => self.login(l, reg),
            Packet::Respawn(r) => {
                // game.js handleRespawnPacketData + `game`; health.js: isAlive = false, `respawn`
                self.respawn_data(&r.world_state, reg);
                self.emit(Event::Game);
                self.is_alive = false;
                self.emit(Event::Respawn);
            }
            Packet::UpdateHealth(h) => self.update_health(h),
            Packet::Difficulty(d) => {
                // game.js: difficultyNames[packet.difficulty]; minecraft-protocol gives the mapped NAME on 1.21.1, which is not an index:
                // the result is undefined (an id outside the mapping stays a number and does index the table)
                self.game.difficulty = match d.difficulty.name() {
                    Some(_) => None,
                    None => ["peaceful", "easy", "normal", "hard"]
                        .get(usize::try_from(d.difficulty.0).unwrap_or(usize::MAX))
                        .copied(),
                };
            }
            Packet::GameStateChange(g) => self.game_state_change(g),
            Packet::Experience(x) => {
                self.experience = Some(Experience {
                    level: x.level,
                    points: x.total_experience,
                    progress: x.experience_bar,
                });
                self.emit(Event::Experience);
            }
            Packet::SpawnPosition(s) => {
                self.spawn_point = [s.location.x, s.location.y, s.location.z];
                self.emit(Event::Game);
            }
            Packet::UpdateTime(t) => {
                // time.js (no clockUpdates on 1.21.1): longToBigInt as mineflayer computes it: (high << 32) | low with the low half
                // SIGNED (protodef reads both halves with readInt32BE), so a low half >= 2^31 sign-extends over the high one
                let l2b = |v: i64| ((v >> 32) << 32) | ((v as i32) as i64);
                let time = l2b(t.time) as i128;
                let age = l2b(t.age);
                let cycle = time >= 0;
                self.time = Some(Time {
                    do_daylight_cycle: cycle,
                    big_time: if cycle { time } else { time.abs() },
                    big_age: age,
                });
                self.emit(Event::Time);
            }
            Packet::SetTickingState(s) => {
                self.tick_rate = Some(s.tick_rate);
                self.frozen = Some(s.is_frozen);
                // time_scale.js follow(): rate / 20 clamped to [0.1, 10]; a rate that is not > 0 is ignored
                let rate = s.tick_rate as f64;
                if rate > 0.0 {
                    self.time_scale = (rate / 20.0).clamp(0.1, 10.0);
                }
            }
            Packet::StepTick(_) => {}
            Packet::Abilities(a) => {
                self.abilities = Some(Abilities {
                    flags: a.flags,
                    flying_speed: a.flying_speed,
                    walking_speed: a.walking_speed,
                })
            }
            Packet::CustomPayload(c) => self.custom_payload(&c.channel, &c.data),
            Packet::KickDisconnect(k) => self.emit(Event::Kicked(k.reason.text())),
            Packet::SystemChat(c) => {
                // minecraft-protocol chat.js `systemChat` (positionId 2 for the action bar) -> mineflayer chat.js `message`
                let position = if c.is_action_bar {
                    "game_info"
                } else {
                    "system"
                };
                self.emit(Event::Message(Box::new(Chat {
                    position,
                    sender: None,
                    translate: system_translate(&c.content),
                    body: ChatBody::System(c.content.clone()),
                })));
            }
            Packet::PlayerChat(c) => {
                let ct = chat_type(&c.type_);
                // an unknown chat type: ChatMessage.fromNetwork throws inside the listener and no message is emitted
                let Some(f) = chat_format(reg, ct) else {
                    self.chat_dropped += 1;
                    return;
                };
                self.emit(Event::Message(Box::new(Chat {
                    position: "chat",
                    sender: Some(c.sender_uuid),
                    translate: Some(f),
                    body: ChatBody::Player {
                        chat_type: ct,
                        content: None,
                        plain: Some(c.plain_message.clone()),
                        unsigned: c.unsigned_chat_content.clone(),
                        name: c.network_name.clone(),
                        target: c.network_target_name.clone(),
                    },
                })))
            }
            Packet::ProfilelessChat(c) => {
                let ct = chat_type(&c.type_);
                let Some(f) = chat_format(reg, ct) else {
                    self.chat_dropped += 1;
                    return;
                };
                self.emit(Event::Message(Box::new(Chat {
                    position: "chat",
                    sender: None,
                    translate: Some(f),
                    body: ChatBody::Player {
                        chat_type: ct,
                        content: Some(c.message.clone()),
                        plain: None,
                        unsigned: None,
                        name: c.name.clone(),
                        target: c.target.clone(),
                    },
                })))
            }
            _ => self.entities_apply(p, reg),
        }
    }

    /// The configuration phase's `custom_payload` too: game.js listens to the brand channel from injection on.
    pub fn custom_payload(&mut self, channel: &str, data: &[u8]) {
        if channel == "minecraft:brand" {
            // minecraft-protocol parses the channel as a varint-prefixed string; a parse error emits `error` and changes nothing
            let mut r = crate::proto::codec::Reader::new(data);
            if let Ok(s) = r.string() {
                self.game.server_brand = Some(s);
            }
        }
    }

    /// The connection ended (mineflayer `end`).
    pub fn end(&mut self, reason: &str) {
        self.emit(Event::End(reason.to_string()));
    }

    fn login(&mut self, l: &play_c::Login, reg: &Registry) {
        // entities.js 'login' (registered before game.js's): players, uuidToUsername and entities reset; bot.entity
        self.players.clear();
        self.uuid_to_username.clear();
        self.entities.clear();
        self.me = Some(l.entity_id);
        let name = self.username.clone();
        let e = self.fetch(l.entity_id);
        e.username = Some(name);
        e.ty = Some(Ty::Player);
        e.name = Some(Name::Player);
        e.height = PLAYER_HEIGHT;
        e.width = PLAYER_WIDTH;
        e.eye_height = Some(PLAYER_EYEHEIGHT);
        // game.js 'login'
        self.respawn_data(&l.world_state, reg);
        self.game.max_players = Some(l.max_players);
        if l.enable_respawn_screen {
            self.game.enable_respawn_screen = Some(true);
        }
        if l.view_distance != 0 {
            self.game.server_view_distance = Some(l.view_distance);
        }
        self.emit(Event::Login);
        self.emit(Event::Game);
    }

    /// game.js handleRespawnPacketData (1.20.5+: the worldState of login / respawn).
    fn respawn_data(&mut self, w: &crate::proto::v767::play_c::SpawnInfo, reg: &Registry) {
        // levelType ?? (isFlat ? 'flat' : 'default'); isHardcore ?? Boolean(gameMode & 4): worldState has neither field, so false
        self.game.level_type = Some(if w.is_flat { "flat" } else { "default" });
        self.game.hardcore = Some(false);
        self.game.game_mode = Some(match w.gamemode.name() {
            Some(n) => n.to_string(),
            None => w.gamemode.0.to_string(),
        });
        // dimensionsArray[packet.dimension]?.name (the dimension_type registry in the server's order)
        self.game.dimension = u32::try_from(w.dimension)
            .ok()
            .and_then(|i| reg.dynamic("dimension_type")?.name(i))
            .map(str::to_string);
        self.game.min_y = Some(0);
        self.game.height = Some(256);
        if let Some(d) = self
            .game
            .dimension
            .as_deref()
            .and_then(|n| reg.dimension_type_by_name(n))
        {
            self.game.min_y = Some(d.min_y);
            self.game.height = Some(d.height);
        }
    }

    fn update_health(&mut self, h: &play_c::UpdateHealth) {
        // health.js: the `once` listener (first packet ever) emits spawn before the `on` listener stores the values
        if !self.health_seen {
            self.health_seen = true;
            if h.health > 0.0 {
                self.spawn();
            }
        }
        self.health = Some(h.health);
        self.food = Some(h.food);
        self.food_saturation = Some(h.food_saturation);
        self.emit(Event::Health);
        if h.health <= 0.0 {
            if self.is_alive {
                self.is_alive = false;
                self.emit(Event::Death);
            }
            if self.auto_respawn && !self.is_alive {
                self.duties.push(Duty::Respawn);
            }
        } else if h.health > 0.0 && !self.is_alive {
            self.is_alive = true;
            self.spawn();
        }
    }

    fn spawn(&mut self) {
        self.emit(Event::Spawn);
        // entities.js bot.on('spawn') -> entitySpawn of bot.entity
        if let Some(me) = self.me {
            self.emit(Event::EntitySpawn(me));
        }
    }

    fn game_state_change(&mut self, g: &play_c::GameStateChange) {
        let reason = g.reason.name();
        // bed.js: no_respawn_block_available -> `spawnReset` (no state)
        // game.js
        if reason == Some("win_game") && g.game_mode == 1.0 {
            self.duties.push(Duty::Respawn);
        }
        if reason == Some("change_game_mode") {
            self.game.game_mode = Some(parse_game_mode(g.game_mode).to_string());
            self.emit(Event::Game);
        }
        // rain.js
        match reason {
            Some("start_raining") => self.set_raining(true),
            Some("stop_raining") => self.set_raining(false),
            Some("rain_level_change") => {
                let was_wet = self.rain_state > 0.0;
                self.rain_state = g.game_mode;
                if was_wet != (g.game_mode > 0.0) {
                    self.set_raining(g.game_mode > 0.0);
                }
            }
            Some("thunder_level_change") => self.thunder_state = g.game_mode,
            _ => {}
        }
    }

    fn set_raining(&mut self, r: bool) {
        if self.is_raining == r {
            return;
        }
        self.is_raining = r;
        self.emit(Event::Rain);
    }

    fn sleep_wake(&mut self, id: i32, sleep: bool) {
        // bed.js: entitySleep / entityWake of bot.entity
        if self.me == Some(id) {
            self.is_sleeping = sleep;
            self.emit(if sleep { Event::Sleep } else { Event::Wake });
        }
    }

    /// entities.js handlers.
    fn entities_apply(&mut self, p: &Packet, reg: &Registry) {
        match p {
            Packet::EntityEquipment(q) => {
                let e = self.fetch(q.entity_id);
                for eq in &q.equipments {
                    let Ok(i) = usize::try_from(eq.slot) else {
                        // a negative index is a plain property of the JS array, not an element: nothing reads it
                        continue;
                    };
                    if e.equipment.len() <= i {
                        e.equipment.resize((i + 1).max(5), None);
                    }
                    e.equipment[i] = (eq.item.item_count != 0).then(|| eq.item.clone());
                }
            }
            Packet::Animation(a) => {
                self.fetch(a.entity_id);
                if a.animation == 2 {
                    self.sleep_wake(a.entity_id, false);
                }
            }
            Packet::Collect(c) => {
                self.fetch(c.collector_entity_id);
                self.fetch(c.collected_entity_id);
                self.emit(Event::PlayerCollect {
                    collector: c.collector_entity_id,
                    collected: c.collected_entity_id,
                });
            }
            Packet::SpawnEntity(s) => {
                let is_player = Self::by_internal(reg, s.type_)
                    .and_then(|id| reg.entity(id))
                    .is_some_and(|e| e.kind == "player");
                let id = s.entity_id;
                if is_player {
                    self.add_player(id, s.object_uuid, [s.x, s.y, s.z], s.yaw, s.pitch);
                } else {
                    // addNewNonPlayer: registry.entities[type] (by id), setEntityData, updateEntityPos, uuid
                    let known = u32::try_from(s.type_)
                        .ok()
                        .filter(|&t| reg.entity(t).is_some());
                    let e = self.fetch(id);
                    set_entity_data(e, s.type_, known, reg);
                    e.position = [s.x, s.y, s.z];
                    e.yaw = js::yaw_byte(s.yaw);
                    e.pitch = js::pitch_byte(s.pitch);
                    e.uuid = Some(s.object_uuid);
                }
                let v = &s.velocity;
                let e = self.fetch(id);
                e.velocity = [
                    v.x as f64 * js::FROM_NOTCH_VEL,
                    v.y as f64 * js::FROM_NOTCH_VEL,
                    v.z as f64 * js::FROM_NOTCH_VEL,
                ];
                self.emit(Event::EntitySpawn(id));
            }
            Packet::SpawnEntityExperienceOrb(o) => {
                let e = self.fetch(o.entity_id);
                e.ty = Some(Ty::Orb);
                e.name = Some(Name::Orb);
                e.width = 0.5;
                e.height = 0.5;
                e.position = [o.x, o.y, o.z];
                e.count = Some(o.count);
                self.emit(Event::EntitySpawn(o.entity_id));
            }
            Packet::EntityVelocity(v) => {
                let e = self.fetch(v.entity_id);
                let w = &v.velocity;
                e.velocity = [
                    w.x as f64 * js::FROM_NOTCH_VEL,
                    w.y as f64 * js::FROM_NOTCH_VEL,
                    w.z as f64 * js::FROM_NOTCH_VEL,
                ];
            }
            Packet::EntityDestroy(d) => {
                for &id in &d.entity_ids {
                    let user = self.fetch(id).username.clone();
                    self.emit(Event::EntityGone(id));
                    if let Some(u) = user {
                        if let Some(p) = self.players.iter_mut().find(|p| p.username == u) {
                            p.entity = None;
                        }
                    }
                    self.entities.remove(&id);
                }
            }
            Packet::RelEntityMove(m) => {
                let e = self.fetch(m.entity_id);
                translate(e, m.d_x, m.d_y, m.d_z);
            }
            Packet::EntityLook(m) => {
                let e = self.fetch(m.entity_id);
                e.yaw = js::yaw_byte(m.yaw);
                e.pitch = js::pitch_byte(m.pitch);
            }
            Packet::EntityMoveLook(m) => {
                let e = self.fetch(m.entity_id);
                translate(e, m.d_x, m.d_y, m.d_z);
                e.yaw = js::yaw_byte(m.yaw);
                e.pitch = js::pitch_byte(m.pitch);
            }
            Packet::EntityTeleport(t) => {
                let e = self.fetch(t.entity_id);
                e.position = [t.x, t.y, t.z];
                e.yaw = js::yaw_byte(t.yaw);
                e.pitch = js::pitch_byte(t.pitch);
            }
            Packet::EntityHeadRotation(h) => {
                self.fetch(h.entity_id).head_yaw = Some(js::yaw_byte(h.head_yaw));
            }
            Packet::EntityStatus(s) => {
                let e = self.fetch(s.entity_id);
                if s.entity_status == 55 {
                    // entityHandSwap: equipment[0] <-> equipment[1]
                    // two holes swapped is no change; once set, the vector holds at least 5
                    if e.equipment.len() >= 2 {
                        e.equipment.swap(0, 1);
                    }
                }
            }
            Packet::EntityMetadata(m) => self.metadata(m, reg),
            Packet::EntityEffect(x) => {
                let e = self.fetch(x.entity_id);
                let eff = Effect {
                    id: x.effect_id,
                    amplifier: x.amplifier,
                    duration: x.duration,
                };
                match e.effects.iter_mut().find(|f| f.id == x.effect_id) {
                    Some(f) => *f = eff,
                    None => e.effects.push(eff),
                }
            }
            Packet::RemoveEntityEffect(x) => {
                let e = self.fetch(x.entity_id);
                e.effects.retain(|f| f.id != x.effect_id);
            }
            Packet::EntityUpdateAttributes(a) => {
                let e = self.fetch(a.entity_id);
                let at = e.attributes.get_or_insert_with(Vec::new);
                for prop in &a.properties {
                    let key = match prop.key.name() {
                        Some(n) => n.to_string(),
                        None => prop.key.0.to_string(),
                    };
                    let v = Attribute {
                        key,
                        value: prop.value,
                        modifiers: prop
                            .modifiers
                            .iter()
                            .map(|m| Modifier {
                                uuid: m.uuid.clone(),
                                amount: m.amount,
                                operation: m.operation,
                            })
                            .collect(),
                    };
                    match at.iter_mut().find(|x| x.key == v.key) {
                        Some(x) => *x = v,
                        None => at.push(v),
                    }
                }
            }
            Packet::PlayerInfo(pi) => self.player_info(pi),
            Packet::PlayerRemove(r) => {
                for uuid in &r.players {
                    let Some(i) = self.players.iter().position(|p| p.uuid == *uuid) else {
                        continue;
                    };
                    // `player.entity === bot.entity` (both undefined before login counts as equal too)
                    if self.players[i].entity == self.me {
                        continue;
                    }
                    let p = self.players.remove(i);
                    self.uuid_to_username.retain(|(u, _)| u != uuid);
                    self.emit(Event::PlayerLeft(p.username));
                }
            }
            Packet::SetPassengers(s) => self.set_passengers(s),
            _ => {}
        }
    }

    fn add_player(&mut self, id: i32, uuid: u128, pos: [f64; 3], yaw: i8, pitch: i8) {
        // entities.js addNewPlayer
        let username = self.username_of(uuid).map(str::to_string);
        let e = self.fetch(id);
        e.ty = Some(Ty::Player);
        e.name = Some(Name::Player);
        e.username = username.clone();
        e.uuid = Some(uuid);
        e.position = pos;
        e.yaw = js::yaw_byte(yaw);
        e.pitch = js::pitch_byte(pitch);
        e.eye_height = Some(PLAYER_EYEHEIGHT);
        e.height = PLAYER_HEIGHT;
        e.width = PLAYER_WIDTH;
        if let Some(u) = username {
            if let Some(p) = self.players.iter_mut().find(|p| p.username == u) {
                if p.entity.is_none() {
                    p.entity = Some(id);
                }
            }
        }
    }

    fn metadata(&mut self, m: &play_c::EntityMetadata, reg: &Registry) {
        let e = self.fetch(m.entity_id);
        for entry in &m.metadata {
            if META_KEPT.contains(&entry.key) {
                match e.metadata.iter_mut().find(|(k, _)| *k == entry.key) {
                    Some((_, v)) => *v = entry.value.clone(),
                    None => {
                        // exact capacity: a handful of 128-byte values per entity, never the doubling growth
                        e.metadata.reserve_exact(1);
                        e.metadata.push((entry.key, entry.value.clone()));
                    }
                }
            }
        }
        // mcDataHasEntityMetadata: `metas` = {metadataKeys[key]: value} (later entries win)
        let Some(keys) = e
            .name
            .and_then(|n| name_str(n, reg))
            .and_then(|n| reg.entity_by_name(n))
            .map(|d| &d.metadata_keys)
        else {
            return;
        };
        let meta = |name: &str| {
            m.metadata
                .iter()
                .rev()
                .find(|x| keys.get(x.key as usize).map(|s| s.as_str()) == Some(name))
                .map(|x| &x.value)
        };
        let sleeping =
            meta("sleeping_pos").is_some_and(truthy) || meta("pose").and_then(number) == Some(2.0);
        let flags = meta("shared_flags")
            .filter(|v| present(v))
            .map(|v| to_int32(number(v)));
        let air = meta("air_supply")
            .filter(|v| present(v))
            .map(|v| number(v).unwrap_or(f64::NAN));
        let id = e.id;
        if sleeping {
            self.sleep_wake(id, true);
        }
        if let Some(f) = flags {
            let e = self.fetch(id);
            // setElytraFlyingState (the firework bookkeeping of the bot is not kept: it is random and nothing reads it)
            if f & 0x80 != 0 {
                e.elytra_flying = Some(true);
            } else if e.elytra_flying == Some(true) {
                e.elytra_flying = Some(false);
            }
            if f & 2 != 0 {
                e.crouching = Some(true);
                e.eye_height = Some(CROUCH_EYEHEIGHT);
                e.height = CROUCH_HEIGHT;
            } else if e.crouching == Some(true) {
                e.crouching = Some(false);
                e.eye_height = Some(PLAYER_EYEHEIGHT);
                e.height = PLAYER_HEIGHT;
            }
        }
        if let Some(a) = air {
            // any entity's air supply sets bot.oxygenLevel (mineflayer does not check the entity)
            self.oxygen_level = Some(js::round(a / 15.0));
            self.emit(Event::Breath);
        }
    }

    fn player_info(&mut self, pi: &play_c::PlayerInfo) {
        // entities.js handlePlayerInfoBitfield
        let act = &pi.action;
        for item in &pi.data {
            let found = self.players.iter().position(|p| p.uuid == item.uuid);
            let mut p = match found {
                Some(i) => self.players[i].clone(),
                None => Player {
                    uuid: item.uuid,
                    username: String::new(),
                    gamemode: None,
                    listed: None,
                    ping: None,
                    display_name: None,
                    entity: None,
                },
            };
            if act.add_player() {
                if let Some(g) = &item.player {
                    p.username = g.name.clone();
                } else {
                    // item.player undefined: `item.player.name` throws in JS and the rest of the packet is lost
                    return;
                }
                p.display_name = Some(None);
            }
            if act.update_game_mode() {
                p.gamemode = item.gamemode;
            }
            if act.update_listed() {
                p.listed = item.listed;
            }
            if act.update_latency() {
                p.ping = item.latency;
            }
            if act.update_display_name() {
                p.display_name = Some(item.display_name.clone().flatten());
            }
            if found.is_none() {
                // `if (!player.username) continue` (an empty name too)
                if p.username.is_empty() {
                    continue;
                }
                // bot.players[username] = player (an existing key keeps its place)
                match self.players.iter().position(|q| q.username == p.username) {
                    Some(i) => self.players[i] = p.clone(),
                    None => self.players.push(p.clone()),
                }
                match self.uuid_to_username.iter_mut().find(|(u, _)| *u == p.uuid) {
                    Some((_, n)) => *n = p.username.clone(),
                    None => self.uuid_to_username.push((p.uuid, p.username.clone())),
                }
            }
            // player.entity = the first player entity with that username (JS key order), or undefined
            let ent = self
                .entities()
                .into_iter()
                .find(|e| {
                    e.ty == Some(Ty::Player) && e.username.as_deref() == Some(p.username.as_str())
                })
                .map(|e| e.id);
            p.entity = ent;
            // `if (playerEntity === bot.entity) bot.player = player` (undefined === undefined before login too)
            if ent == self.me {
                self.bot_player = Some(p.username.clone());
            }
            let name = p.username.clone();
            match found {
                Some(i) => self.players[i] = p,
                None => {
                    if let Some(q) = self.players.iter_mut().find(|q| q.username == name) {
                        q.entity = ent;
                    }
                }
            }
            if found.is_none() {
                self.emit(Event::PlayerJoined(name));
            }
        }
    }

    fn set_passengers(&mut self, s: &play_c::SetPassengers) {
        // entities.js 'set_passengers': passengers are fetched (created), the vehicle is looked up (not created)
        for &pid in &s.passengers {
            self.fetch(pid);
        }
        let vehicle =
            (s.entity_id != -1 && self.entities.contains_key(&s.entity_id)).then_some(s.entity_id);
        for &pid in &s.passengers {
            if let Some(orig) = self.entities.get(&pid).and_then(|e| e.vehicle) {
                if let Some(v) = self.entities.get_mut(&orig) {
                    // passengers.splice(indexOf(p), 1): an index of -1 removes the last element
                    match v.passengers.iter().position(|&x| x == pid) {
                        Some(i) => {
                            v.passengers.remove(i);
                        }
                        None => {
                            v.passengers.pop();
                        }
                    }
                }
            }
            if let Some(e) = self.entities.get_mut(&pid) {
                e.vehicle = vehicle;
            }
            if let Some(v) = vehicle.and_then(|v| self.entities.get_mut(&v)) {
                v.passengers.push(pid);
            }
        }
        if let Some(me) = self.me {
            if s.passengers.contains(&me) {
                self.vehicle = if s.entity_id == -1 { None } else { vehicle };
            }
        }
    }
}

/// entities.js setEntityData with the registry entry `known` (by id) or the unknown branch.
fn set_entity_data(e: &mut Entity, type_: i32, known: Option<u32>, reg: &Registry) {
    match known {
        Some(id) => {
            e.ty = Some(Ty::Reg(id));
            e.info = Some(Name::Reg(id));
            e.entity_type = Some(id as i32);
            e.name = Some(Name::Reg(id));
            if let Some(d) = reg.entity(id) {
                e.height = d.height;
                e.width = d.width;
            }
        }
        None => {
            e.ty = Some(Ty::Other);
            e.entity_type = Some(type_);
            e.info = Some(Name::Unknown);
            e.name = Some(Name::Unknown);
        }
    }
}

/// rel_entity_move / entity_move_look (fixedPointDelta128): position.translate(d / (128 * 32))
fn translate(e: &mut Entity, dx: i16, dy: i16, dz: i16) {
    e.position[0] += dx as f64 / 4096.0;
    e.position[1] += dy as f64 / 4096.0;
    e.position[2] += dz as f64 / 4096.0;
}

/// game.js parseGameMode (a float from game_state_change)
fn parse_game_mode(bits: f32) -> &'static str {
    // NaN passes both comparisons as in JS, and NaN & 3 is 0
    if bits < 0.0 || bits > 3.0 {
        return "survival";
    }
    ["survival", "creative", "adventure", "spectator"][(to_int32(Some(bits as f64)) & 3) as usize]
}

/// The chat type of a player chat packet: its registry id (minecraft-protocol's `chatType` is the varint - 1), or -1 for an inline
/// chat type (mineflayer indexes the formats with the object itself: undefined, no message).
fn chat_type(h: &play_c::ChatTypesHolder) -> i32 {
    match h {
        play_c::ChatTypesHolder::ChatType(i) => *i,
        play_c::ChatTypesHolder::Data(_) => -1,
    }
}

/// The JS number of a metadata value, if it is one.
fn number(v: &MV) -> Option<f64> {
    match v {
        MV::Byte(x) => Some(*x as f64),
        MV::Int(x) => Some(*x as f64),
        MV::Float(x) => Some(*x as f64),
        MV::OptionalBlockState(x) => Some(*x as f64),
        _ => None,
    }
}

/// JS ToInt32 of a number (NaN and non-numbers are 0).
fn to_int32(v: Option<f64>) -> i32 {
    match v {
        Some(x) if x.is_finite() => (x.trunc() as i64) as i32,
        _ => 0,
    }
}

/// `value != null` (an absent optional is undefined)
fn present(v: &MV) -> bool {
    !matches!(
        v,
        MV::OptionalComponent(None)
            | MV::OptionalBlockPos(None)
            | MV::OptionalUuid(None)
            | MV::OptionalGlobalPos(None)
    )
}

/// JS truthiness of a metadata value
fn truthy(v: &MV) -> bool {
    match v {
        MV::Byte(x) => *x != 0,
        MV::Int(x) => *x != 0,
        MV::Float(x) => *x != 0.0 && !x.is_nan(),
        MV::OptionalBlockState(x) => *x != 0,
        MV::String(s) => !s.is_empty(),
        MV::Boolean(b) => *b,
        MV::Default => false,
        other => present(other),
    }
}
