//! The protocol codec (docs/implemented/BOT-RUST-v1.md section 2, docs/proposed/bot-rust/proto-net.md).
//!
//! - `codec`: wire primitives (reader, writer, ProtoDef helpers); `json`: minecraft-protocol's object shape; `nbt`: network NBT
//! - one module per protocol version, generated from minecraft-data (`v767`: Fabric/vanilla 1.21.1) plus a short glue that implements
//!   [`Protocol`]: the only place that maps the version's packets to the version-independent [`Event`]s and [`Out`]s that `net` uses.
//!   A second version (Forge 1.20.1 = 763, ...) is a second generated table and glue; nothing in `net` or above changes.

pub mod codec;
pub mod json;
pub mod nbt;
pub mod v767;

pub use codec::{Error, Res};
pub use json::Json;
pub use nbt::Nbt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Handshaking,
    Status,
    Login,
    Configuration,
    Play,
}
impl State {
    /// minecraft-protocol's state names
    pub fn name(self) -> &'static str {
        match self {
            State::Handshaking => "handshaking",
            State::Status => "status",
            State::Login => "login",
            State::Configuration => "configuration",
            State::Play => "play",
        }
    }
    pub fn from_name(s: &str) -> Option<State> {
        [
            State::Handshaking,
            State::Status,
            State::Login,
            State::Configuration,
            State::Play,
        ]
        .into_iter()
        .find(|x| x.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    ToClient,
    ToServer,
}
impl Dir {
    pub fn name(self) -> &'static str {
        match self {
            Dir::ToClient => "toClient",
            Dir::ToServer => "toServer",
        }
    }
    pub fn from_name(s: &str) -> Option<Dir> {
        match s {
            "toClient" => Some(Dir::ToClient),
            "toServer" => Some(Dir::ToServer),
            _ => None,
        }
    }
}

/// One resource pack of `select_known_packs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

/// Client information (`settings` in minecraft-protocol), as the client sends it in configuration and play.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientInfo {
    pub locale: String,
    pub view_distance: i8,
    pub chat_flags: i32,
    pub chat_colors: bool,
    pub skin_parts: u8,
    pub main_hand: i32,
    pub text_filtering: bool,
    pub server_listing: bool,
}
impl ClientInfo {
    /// What minecraft-protocol sends when it enters configuration.
    pub fn protocol_default() -> ClientInfo {
        ClientInfo {
            locale: "en_us".into(),
            view_distance: 10,
            chat_flags: 0,
            chat_colors: true,
            skin_parts: 127,
            main_hand: 1,
            text_filtering: false,
            server_listing: true,
        }
    }
    /// What mineflayer sends on `login` in play (settings.js defaults: view distance "far" = 12).
    pub fn mineflayer_default() -> ClientInfo {
        ClientInfo {
            locale: "en_US".into(),
            // AIPBOT_VIEW_DISTANCE: a wider view for sites larger than 12 chunks (the owner's 369 x 369 main storage, 2026-12-12)
            view_distance: std::env::var("AIPBOT_VIEW_DISTANCE")
                .ok()
                .and_then(|v| v.parse::<i8>().ok())
                .filter(|v| (2..=32).contains(v))
                .unwrap_or(12),
            ..ClientInfo::protocol_default()
        }
    }
}

/// What `net` needs to know of an incoming packet, independent of the version. Everything else is `Other` (and still delivered upward).
#[derive(Debug)]
pub enum Event<'a> {
    /// login disconnect, configuration/play kick: the reason as JSON text
    Disconnect(String),
    EncryptionRequest,
    Compression(i32),
    LoginSuccess {
        uuid: u128,
        name: &'a str,
    },
    LoginPlugin {
        id: i32,
        channel: &'a str,
        data: &'a [u8],
    },
    CookieRequest(&'a str),
    KeepAlive(i64),
    Ping(i32),
    KnownPacks(Vec<KnownPack>),
    RegistryData,
    Tags,
    FeatureFlags,
    FinishConfiguration,
    StartConfiguration,
    /// play: a server teleport (relative flags bit 0..4 = x, y, z, yaw, pitch)
    Teleport {
        id: i32,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
        flags: i32,
    },
    ChunkBatchStart,
    ChunkBatchFinished(i32),
    CustomPayload {
        channel: &'a str,
        data: &'a [u8],
    },
    /// the login packet of play (entity id)
    JoinGame(i32),
    AddResourcePack(u128),
    Other,
}

/// Packets `net` builds, independent of the version.
#[derive(Debug)]
pub enum Out<'a> {
    Handshake {
        host: &'a str,
        port: u16,
        next: i32,
    },
    LoginStart {
        name: &'a str,
        uuid: u128,
    },
    LoginPluginResponse {
        id: i32,
        data: Option<&'a [u8]>,
    },
    LoginAck,
    CookieResponse {
        state: State,
        key: &'a str,
    },
    ClientInfo {
        state: State,
        info: &'a ClientInfo,
    },
    KnownPacks(&'a [KnownPack]),
    FinishConfiguration,
    ConfigurationAck,
    KeepAlive {
        state: State,
        id: i64,
    },
    Pong {
        state: State,
        id: i32,
    },
    TeleportConfirm(i32),
    PositionLook {
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    },
    ChunkBatchReceived(f32),
    CustomPayload {
        state: State,
        channel: &'a str,
        data: &'a [u8],
    },
    /// resource pack status (0 successfully loaded, 1 declined, 3 accepted ...)
    ResourcePackStatus {
        state: State,
        uuid: u128,
        result: i32,
    },
}

/// One protocol version: its generated packet table and the glue that maps it to [`Event`]/[`Out`].
pub trait Protocol: Send + Sync + 'static {
    type Packet: Send + Clone + std::fmt::Debug + 'static;
    const VERSION: i32;
    const LABEL: &'static str;
    /// Decodes a packet body (after the id). Ids outside the table give the version's raw variant.
    fn decode(state: State, dir: Dir, id: i32, body: &[u8]) -> Res<Self::Packet>;
    /// The packet's state, direction, id and name.
    fn meta(p: &Self::Packet) -> (State, Dir, i32, &'static str);
    /// Writes the body (without the id).
    fn write(p: &Self::Packet, w: &mut Vec<u8>);
    fn event(p: &Self::Packet) -> Event<'_>;
    fn make(o: Out<'_>) -> Self::Packet;
    /// minecraft-protocol's `params` object of the packet
    fn to_json(p: &Self::Packet) -> Json;
    fn from_json(state: State, dir: Dir, name: &str, params: &Json) -> Res<Self::Packet>;
}
