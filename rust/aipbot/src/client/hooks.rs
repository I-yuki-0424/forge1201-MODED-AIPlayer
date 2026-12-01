//! The two hooks a [`super::Session`] hands play packets to, and which packet goes where (docs/proposed/bot-rust/client.md section 2).
//!
//! Every play packet is decoded once and dispatched in arrival order. For one packet the order is: the world store, then
//! [`super::State`], then the inventory hook, then the act hook; a hook therefore sees the State and the world as they are after
//! the packet. A packet goes to the hooks [`route`] names (some to both).

use crate::proto::v767::play_c::Packet;

/// The inventory and windows (rust/aipbot/src/client/inv/, the inventory agent's): `set_slot`, `window_items`, `open_window`,
/// `close_window`, `craft_progress_bar`, `held_item_slot`, `open_horse_window`, `trade_list`, `craft_recipe_response`, and `login`
/// / `respawn` (mineflayer resets windows on both).
pub trait InvHook: Send {
    fn packet(&mut self, p: &Packet);
}

/// The body and the tick loop (rust/aipbot/src/act/, the act agent's): `position` (teleport), `explosion` (knockback; the world
/// store applies its cells first), the bot's OWN `entity_velocity`, `entity_teleport`, `rel_entity_move`, `entity_move_look`,
/// `entity_look`, `login` / `respawn`, and every play packet nobody else consumes (`acknowledge_player_digging`,
/// `block_break_animation`, `death_combat_event`, `update_view_position`, `set_cooldown`, `vehicle_move`, `face_player`, ...).
pub trait ActHook: Send {
    fn packet(&mut self, p: &Packet);
}

/// A hook that ignores everything (a Session without an inventory or a body: tests, the replay of state alone).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHook;
impl InvHook for NoHook {
    fn packet(&mut self, _p: &Packet) {}
}
impl ActHook for NoHook {
    fn packet(&mut self, _p: &Packet) {}
}

/// Where one play packet goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    /// the world store (`map_chunk`, `unload_chunk`, `block_change`, `multi_block_change`, `tile_entity_data`, `chunk_biomes`, `explosion`)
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
        | Packet::ChunkBiomes(_) => r(true, false, false, false),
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
        Packet::SpawnEntity(_)
        | Packet::SpawnEntityExperienceOrb(_)
        | Packet::Animation(_)
        | Packet::Difficulty(_)
        | Packet::ProfilelessChat(_)
        | Packet::EntityStatus(_)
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
        | Packet::UpdateHealth(_)
        | Packet::SetPassengers(_)
        | Packet::UpdateTime(_)
        | Packet::SystemChat(_)
        | Packet::Collect(_)
        | Packet::EntityTeleport(_)
        | Packet::SetTickingState(_)
        | Packet::StepTick(_)
        | Packet::EntityUpdateAttributes(_)
        | Packet::EntityEffect(_)
        | Packet::CustomPayload(_)
        | Packet::KickDisconnect(_) => r(false, true, false, false),
        _ => r(false, false, false, true),
    }
}
