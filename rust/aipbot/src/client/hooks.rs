//! The two hooks a [`super::Session`] hands play packets to, and which packet goes where (docs/proposed/bot-rust/client.md section 2).
//!
//! Every play packet is decoded once and dispatched in arrival order. For one packet the order is: the world store, then
//! [`super::State`], then the inventory hook, then the act hook; a hook therefore sees the State and the world as they are after
//! the packet ([`View`]). A packet goes to the hooks [`route`] names (some to both). What a hook writes in answer goes into `out`, in
//! that order, and leaves through the bot's one connection in that order (the host's `Bot`, docs/proposed/bot-rust/bot.md).

use super::state::State;
use crate::data::Registry;
use crate::proto::v767::{play_c::Packet, play_s};
use crate::world::{BotId, World};
use std::sync::Arc;

/// What a hook may read while it handles a packet: the Session's State, Registry and world, after the packet was applied to them.
pub struct View<'a> {
    pub bot: BotId,
    pub state: &'a State,
    pub reg: &'a Arc<Registry>,
    pub world: Option<&'a Arc<World>>,
}

/// The inventory and windows (rust/aipbot/src/client/inv/): `set_slot`, `window_items`, `open_window`, `close_window`,
/// `craft_progress_bar`, `held_item_slot`, `open_horse_window`, `trade_list`, `craft_recipe_response`, and `login` / `respawn`
/// (mineflayer resets windows on both). Implemented by `client::inv::Inventory`.
pub trait InvHook: Send {
    fn packet(&mut self, p: &Packet, v: &View<'_>, out: &mut Vec<play_s::Packet>);
}

/// The body and the tick loop (rust/aipbot/src/act/; the host's `bot::Act` implements it): `position` (teleport), `explosion` (knockback;
/// the world store applies its cells first), the bot's OWN `entity_velocity`, `entity_teleport`, `rel_entity_move`, `entity_move_look`,
/// `entity_look`, `entity_metadata`, `entity_effect`, `remove_entity_effect`, `entity_update_attributes` (after the State: the body's facts),
/// `login` / `respawn`, `update_health` (death, the respawn request), `entity_status`, `set_ticking_state` (the clock), every world packet
/// after the store (the bot's own predictions and its dig: `Overlay::server_cell`, `Digger::block_update`), and every play packet nobody
/// else consumes (`acknowledge_player_digging`, `block_break_animation`, `death_combat_event`, `update_view_position`, `set_cooldown`, ...).
pub trait ActHook: Send {
    fn packet(&mut self, p: &Packet, v: &View<'_>, out: &mut Vec<play_s::Packet>);
}

/// A hook that ignores everything (a Session without an inventory or a body: tests, the replay of state alone).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHook;
impl InvHook for NoHook {
    fn packet(&mut self, _p: &Packet, _v: &View<'_>, _out: &mut Vec<play_s::Packet>) {}
}
impl ActHook for NoHook {
    fn packet(&mut self, _p: &Packet, _v: &View<'_>, _out: &mut Vec<play_s::Packet>) {}
}

/// Where one play packet goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    /// the world store (`map_chunk`, `unload_chunk`, `block_change`, `multi_block_change`, `tile_entity_data`, `chunk_biomes`, `explosion`);
    /// every world packet also goes to act, after the store (the bot's own predictions of cells it changed)
    pub world: bool,
    /// [`super::State`]
    pub state: bool,
    pub inv: bool,
    pub act: bool,
}

/// The route of `p` for a bot whose entity id is `me` (`None` before `login`).
pub fn route(p: &Packet, me: Option<i32>) -> Route {
    let own = |id: i32| me == Some(id);
    let r = |world, state, inv, act| Route {
        world,
        state,
        inv,
        act,
    };
    match p {
        Packet::MapChunk(_)
        | Packet::UnloadChunk(_)
        | Packet::BlockChange(_)
        | Packet::MultiBlockChange(_)
        | Packet::TileEntityData(_)
        | Packet::ChunkBiomes(_) => r(true, false, false, true),
        Packet::Explosion(_) => r(true, false, false, true),
        // light is not kept anywhere (world.md section 3)
        Packet::UpdateLight(_) => r(false, false, false, false),
        Packet::SetSlot(_)
        | Packet::WindowItems(_)
        | Packet::OpenWindow(_)
        | Packet::CloseWindow(_)
        | Packet::CraftProgressBar(_)
        | Packet::HeldItemSlot(_)
        | Packet::OpenHorseWindow(_)
        | Packet::TradeList(_)
        | Packet::CraftRecipeResponse(_) => r(false, false, true, false),
        Packet::Login(_) | Packet::Respawn(_) => r(false, true, true, true),
        Packet::EntityVelocity(x) if own(x.entity_id) => r(false, false, false, true),
        Packet::EntityTeleport(x) if own(x.entity_id) => r(false, false, false, true),
        Packet::RelEntityMove(x) if own(x.entity_id) => r(false, false, false, true),
        Packet::EntityMoveLook(x) if own(x.entity_id) => r(false, false, false, true),
        Packet::EntityLook(x) if own(x.entity_id) => r(false, false, false, true),
        // the bot's own entity record is the State's; the body reads crouching (eye height), effects and attributes (its facts) after it
        Packet::EntityMetadata(x) if own(x.entity_id) => r(false, true, false, true),
        Packet::EntityEffect(x) if own(x.entity_id) => r(false, true, false, true),
        Packet::RemoveEntityEffect(x) if own(x.entity_id) => r(false, true, false, true),
        Packet::EntityUpdateAttributes(x) if own(x.entity_id) => r(false, true, false, true),
        // health.js and the physics plugin both read it (one alive flag: the State's, mirrored by the body, docs/proposed/bot-rust/bot.md);
        // entity_status ends an item use (inventory plugin); set_ticking_state moves the clock (time_scale.js)
        Packet::UpdateHealth(_) | Packet::EntityStatus(_) | Packet::SetTickingState(_) => {
            r(false, true, false, true)
        }
        Packet::SpawnEntity(_)
        | Packet::SpawnEntityExperienceOrb(_)
        | Packet::Animation(_)
        | Packet::Difficulty(_)
        | Packet::ProfilelessChat(_)
        | Packet::GameStateChange(_)
        | Packet::RelEntityMove(_)
        | Packet::EntityMoveLook(_)
        | Packet::EntityLook(_)
        | Packet::Abilities(_)
        | Packet::PlayerChat(_)
        | Packet::PlayerRemove(_)
        | Packet::PlayerInfo(_)
        | Packet::EntityDestroy(_)
        | Packet::RemoveEntityEffect(_)
        | Packet::EntityHeadRotation(_)
        | Packet::SpawnPosition(_)
        | Packet::EntityMetadata(_)
        | Packet::EntityVelocity(_)
        | Packet::EntityEquipment(_)
        | Packet::Experience(_)
        | Packet::SetPassengers(_)
        | Packet::UpdateTime(_)
        | Packet::SystemChat(_)
        | Packet::Collect(_)
        | Packet::EntityTeleport(_)
        | Packet::StepTick(_)
        | Packet::EntityUpdateAttributes(_)
        | Packet::EntityEffect(_)
        | Packet::CustomPayload(_)
        | Packet::KickDisconnect(_) => r(false, true, false, false),
        _ => r(false, false, false, true),
    }
}
