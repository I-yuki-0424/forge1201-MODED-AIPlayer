//! Protocol 767 (Minecraft 1.21.1, vanilla and Fabric): the generated table (`gen.rs`, scripts/bot/gen_proto.sh) and the glue to
//! [`Protocol`]. Everything 767-specific that `net` needs lives in this file.

#[allow(clippy::all, unused_parens, unused_imports)]
#[rustfmt::skip]
pub mod gen;

pub use gen::*;

use super::{ClientInfo, Dir, Event, Json, KnownPack, Out, Protocol, Res, State};

/// A packet of any state and direction (play packets dominate its size; it moves by value once, from the reader to the bot).
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Packet {
    HandC(hand_c::Packet),
    HandS(hand_s::Packet),
    StatC(stat_c::Packet),
    StatS(stat_s::Packet),
    LogiC(logi_c::Packet),
    LogiS(logi_s::Packet),
    ConfC(conf_c::Packet),
    ConfS(conf_s::Packet),
    PlayC(play_c::Packet),
    PlayS(play_s::Packet),
}

macro_rules! each_group {
    ($p:expr, $x:ident => $e:expr) => {
        match $p {
            Packet::HandC($x) => $e,
            Packet::HandS($x) => $e,
            Packet::StatC($x) => $e,
            Packet::StatS($x) => $e,
            Packet::LogiC($x) => $e,
            Packet::LogiS($x) => $e,
            Packet::ConfC($x) => $e,
            Packet::ConfS($x) => $e,
            Packet::PlayC($x) => $e,
            Packet::PlayS($x) => $e,
        }
    };
}

impl Packet {
    pub fn group(&self) -> (State, Dir) {
        match self {
            Packet::HandC(_) => (State::Handshaking, Dir::ToClient),
            Packet::HandS(_) => (State::Handshaking, Dir::ToServer),
            Packet::StatC(_) => (State::Status, Dir::ToClient),
            Packet::StatS(_) => (State::Status, Dir::ToServer),
            Packet::LogiC(_) => (State::Login, Dir::ToClient),
            Packet::LogiS(_) => (State::Login, Dir::ToServer),
            Packet::ConfC(_) => (State::Configuration, Dir::ToClient),
            Packet::ConfS(_) => (State::Configuration, Dir::ToServer),
            Packet::PlayC(_) => (State::Play, Dir::ToClient),
            Packet::PlayS(_) => (State::Play, Dir::ToServer),
        }
    }
    pub fn name(&self) -> &'static str {
        each_group!(self, p => p.name())
    }
    pub fn id(&self) -> i32 {
        each_group!(self, p => p.id())
    }
}

pub struct V767;

fn info(i: &ClientInfo) -> types::CommonSettings {
    types::CommonSettings {
        locale: i.locale.clone(),
        view_distance: i.view_distance,
        chat_flags: i.chat_flags,
        chat_colors: i.chat_colors,
        skin_parts: i.skin_parts,
        main_hand: i.main_hand,
        enable_text_filtering: i.text_filtering,
        enable_server_listing: i.server_listing,
    }
}

impl Protocol for V767 {
    type Packet = Packet;
    const VERSION: i32 = gen::PROTOCOL;
    const LABEL: &'static str = gen::LABEL;

    fn decode(state: State, dir: Dir, id: i32, b: &[u8]) -> Res<Packet> {
        Ok(match (state, dir) {
            (State::Handshaking, Dir::ToClient) => Packet::HandC(hand_c::Packet::decode(id, b)?),
            (State::Handshaking, Dir::ToServer) => Packet::HandS(hand_s::Packet::decode(id, b)?),
            (State::Status, Dir::ToClient) => Packet::StatC(stat_c::Packet::decode(id, b)?),
            (State::Status, Dir::ToServer) => Packet::StatS(stat_s::Packet::decode(id, b)?),
            (State::Login, Dir::ToClient) => Packet::LogiC(logi_c::Packet::decode(id, b)?),
            (State::Login, Dir::ToServer) => Packet::LogiS(logi_s::Packet::decode(id, b)?),
            (State::Configuration, Dir::ToClient) => Packet::ConfC(conf_c::Packet::decode(id, b)?),
            (State::Configuration, Dir::ToServer) => Packet::ConfS(conf_s::Packet::decode(id, b)?),
            (State::Play, Dir::ToClient) => Packet::PlayC(play_c::Packet::decode(id, b)?),
            (State::Play, Dir::ToServer) => Packet::PlayS(play_s::Packet::decode(id, b)?),
        })
    }
    fn meta(p: &Packet) -> (State, Dir, i32, &'static str) {
        let (s, d) = p.group();
        (s, d, p.id(), p.name())
    }
    fn write(p: &Packet, w: &mut Vec<u8>) {
        each_group!(p, x => x.write(w))
    }
    fn to_json(p: &Packet) -> Json {
        each_group!(p, x => x.to_json())
    }
    fn from_json(state: State, dir: Dir, name: &str, j: &Json) -> Res<Packet> {
        Ok(match (state, dir) {
            (State::Handshaking, Dir::ToClient) => {
                Packet::HandC(hand_c::Packet::from_json(name, j)?)
            }
            (State::Handshaking, Dir::ToServer) => {
                Packet::HandS(hand_s::Packet::from_json(name, j)?)
            }
            (State::Status, Dir::ToClient) => Packet::StatC(stat_c::Packet::from_json(name, j)?),
            (State::Status, Dir::ToServer) => Packet::StatS(stat_s::Packet::from_json(name, j)?),
            (State::Login, Dir::ToClient) => Packet::LogiC(logi_c::Packet::from_json(name, j)?),
            (State::Login, Dir::ToServer) => Packet::LogiS(logi_s::Packet::from_json(name, j)?),
            (State::Configuration, Dir::ToClient) => {
                Packet::ConfC(conf_c::Packet::from_json(name, j)?)
            }
            (State::Configuration, Dir::ToServer) => {
                Packet::ConfS(conf_s::Packet::from_json(name, j)?)
            }
            (State::Play, Dir::ToClient) => Packet::PlayC(play_c::Packet::from_json(name, j)?),
            (State::Play, Dir::ToServer) => Packet::PlayS(play_s::Packet::from_json(name, j)?),
        })
    }

    fn event(p: &Packet) -> Event<'_> {
        use conf_c::Packet as C;
        use logi_c::Packet as L;
        use play_c::Packet as G;
        match p {
            Packet::LogiC(L::Disconnect(d)) => Event::Disconnect(d.reason.clone()),
            Packet::LogiC(L::EncryptionBegin(_)) => Event::EncryptionRequest,
            Packet::LogiC(L::Success(s)) => Event::LoginSuccess {
                uuid: s.uuid,
                name: &s.username,
            },
            Packet::LogiC(L::Compress(c)) => Event::Compression(c.threshold),
            Packet::LogiC(L::LoginPluginRequest(r)) => Event::LoginPlugin {
                id: r.message_id,
                channel: &r.channel,
                data: &r.data,
            },
            Packet::LogiC(L::CookieRequest(c)) => Event::CookieRequest(&c.cookie),
            Packet::ConfC(C::CookieRequest(c)) => Event::CookieRequest(&c.cookie),
            Packet::PlayC(G::CookieRequest(c)) => Event::CookieRequest(&c.cookie),
            Packet::ConfC(C::Disconnect(d)) => Event::Disconnect(d.reason.to_json().to_string()),
            Packet::PlayC(G::KickDisconnect(d)) => {
                Event::Disconnect(d.reason.to_json().to_string())
            }
            Packet::ConfC(C::KeepAlive(k)) => Event::KeepAlive(k.keep_alive_id),
            Packet::PlayC(G::KeepAlive(k)) => Event::KeepAlive(k.keep_alive_id),
            Packet::ConfC(C::Ping(x)) => Event::Ping(x.id),
            Packet::PlayC(G::Ping(x)) => Event::Ping(x.id),
            Packet::ConfC(C::SelectKnownPacks(k)) => Event::KnownPacks(
                k.packs
                    .iter()
                    .map(|p| KnownPack {
                        namespace: p.namespace.clone(),
                        id: p.id.clone(),
                        version: p.version.clone(),
                    })
                    .collect(),
            ),
            Packet::ConfC(C::RegistryData(_)) => Event::RegistryData,
            Packet::ConfC(C::Tags(_)) | Packet::PlayC(G::Tags(_)) => Event::Tags,
            Packet::ConfC(C::FeatureFlags(_)) => Event::FeatureFlags,
            Packet::ConfC(C::FinishConfiguration(_)) => Event::FinishConfiguration,
            Packet::ConfC(C::CustomPayload(c)) => Event::CustomPayload {
                channel: &c.channel,
                data: &c.data,
            },
            Packet::PlayC(G::CustomPayload(c)) => Event::CustomPayload {
                channel: &c.channel,
                data: &c.data,
            },
            Packet::ConfC(C::AddResourcePack(a)) | Packet::PlayC(G::AddResourcePack(a)) => {
                Event::AddResourcePack(a.uuid)
            }
            Packet::PlayC(G::StartConfiguration(_)) => Event::StartConfiguration,
            Packet::PlayC(G::Position(t)) => Event::Teleport {
                id: t.teleport_id,
                x: t.x,
                y: t.y,
                z: t.z,
                yaw: t.yaw,
                pitch: t.pitch,
                flags: t.flags.0,
            },
            Packet::PlayC(G::ChunkBatchStart(_)) => Event::ChunkBatchStart,
            Packet::PlayC(G::ChunkBatchFinished(b)) => Event::ChunkBatchFinished(b.batch_size),
            Packet::PlayC(G::Login(l)) => Event::JoinGame(l.entity_id),
            _ => Event::Other,
        }
    }

    fn make(o: Out<'_>) -> Packet {
        use conf_s::Packet as C;
        use play_s::Packet as G;
        match o {
            Out::Handshake { host, port, next } => {
                Packet::HandS(hand_s::Packet::SetProtocol(hand_s::SetProtocol {
                    protocol_version: gen::PROTOCOL,
                    server_host: host.to_string(),
                    server_port: port,
                    next_state: next,
                }))
            }
            Out::LoginStart { name, uuid } => {
                Packet::LogiS(logi_s::Packet::LoginStart(logi_s::LoginStart {
                    username: name.to_string(),
                    player_uuid: uuid,
                }))
            }
            Out::LoginPluginResponse { id, data } => Packet::LogiS(
                logi_s::Packet::LoginPluginResponse(logi_s::LoginPluginResponse {
                    message_id: id,
                    data: data.map(|d| d.to_vec()),
                }),
            ),
            Out::LoginAck => Packet::LogiS(logi_s::Packet::LoginAcknowledged(
                logi_s::LoginAcknowledged {},
            )),
            Out::CookieResponse { state, key } => {
                let c = types::CommonCookieResponse {
                    key: key.to_string(),
                    value: None,
                };
                match state {
                    State::Login => Packet::LogiS(logi_s::Packet::CookieResponse(c)),
                    State::Configuration => Packet::ConfS(C::CookieResponse(c)),
                    _ => Packet::PlayS(G::CookieResponse(c)),
                }
            }
            Out::ClientInfo { state, info: i } => match state {
                State::Configuration => Packet::ConfS(C::Settings(info(i))),
                _ => Packet::PlayS(G::Settings(info(i))),
            },
            Out::KnownPacks(k) => {
                Packet::ConfS(C::SelectKnownPacks(types::CommonSelectKnownPacks {
                    packs: k
                        .iter()
                        .map(|p| types::CommonSelectKnownPacksPacks {
                            namespace: p.namespace.clone(),
                            id: p.id.clone(),
                            version: p.version.clone(),
                        })
                        .collect(),
                }))
            }
            Out::FinishConfiguration => {
                Packet::ConfS(C::FinishConfiguration(conf_s::FinishConfiguration {}))
            }
            Out::ConfigurationAck => Packet::PlayS(G::ConfigurationAcknowledged(
                play_s::ConfigurationAcknowledged {},
            )),
            Out::KeepAlive { state, id } => match state {
                State::Configuration => {
                    Packet::ConfS(C::KeepAlive(conf_s::KeepAlive { keep_alive_id: id }))
                }
                _ => Packet::PlayS(G::KeepAlive(play_s::KeepAlive { keep_alive_id: id })),
            },
            Out::Pong { state, id } => match state {
                State::Configuration => Packet::ConfS(C::Pong(conf_s::Pong { id })),
                _ => Packet::PlayS(G::Pong(play_s::Pong { id })),
            },
            Out::TeleportConfirm(id) => {
                Packet::PlayS(G::TeleportConfirm(play_s::TeleportConfirm {
                    teleport_id: id,
                }))
            }
            Out::PositionLook {
                x,
                y,
                z,
                yaw,
                pitch,
                on_ground,
            } => Packet::PlayS(G::PositionLook(play_s::PositionLook {
                x,
                y,
                z,
                yaw,
                pitch,
                on_ground,
            })),
            Out::ChunkBatchReceived(c) => {
                Packet::PlayS(G::ChunkBatchReceived(play_s::ChunkBatchReceived {
                    chunks_per_tick: c,
                }))
            }
            Out::CustomPayload {
                state,
                channel,
                data,
            } => match state {
                State::Configuration => Packet::ConfS(C::CustomPayload(conf_s::CustomPayload {
                    channel: channel.to_string(),
                    data: data.to_vec(),
                })),
                _ => Packet::PlayS(G::CustomPayload(play_s::CustomPayload {
                    channel: channel.to_string(),
                    data: data.to_vec(),
                })),
            },
            Out::ResourcePackStatus {
                state,
                uuid,
                result,
            } => match state {
                State::Configuration => {
                    Packet::ConfS(C::ResourcePackReceive(conf_s::ResourcePackReceive {
                        uuid,
                        result,
                    }))
                }
                _ => Packet::PlayS(G::ResourcePackReceive(play_s::ResourcePackReceive {
                    uuid,
                    result,
                })),
            },
        }
    }
}
