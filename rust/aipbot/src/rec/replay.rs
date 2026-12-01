//! The replay driver: streams one corpus file's events in order and hands every `in` to a [`Session`] exactly as `net` would have
//! delivered it (decoded with the recorded state; configuration-phase `registry_data` / `tags` / `feature_flags` collected into the
//! `ServerData` that `Incoming::Configured` carries; the state changes net announces around login success, finish_configuration and
//! start_configuration), and every `tick`, `out`, `cmd`, `res` to a [`Driver`]. docs/proposed/bot-rust/client.md section 5.

use super::corpus::{Cmd, Event, Packet as Rec, Reader, Res, Tick};
use crate::client::Session;
use crate::net::{Incoming, ServerData};
use crate::proto::v767::{conf_c, logi_c, play_c, Packet, V767};
use crate::proto::{Dir, Protocol, State};
use std::io::Read;

/// What a replay calls besides feeding the Session. Every method has an empty default.
pub trait Driver {
    /// a physics tick of the recorded bot: every `in` before it has been fed
    fn tick(&mut self, _s: &mut Session, _t: &Tick) {}
    /// a packet the recorded bot wrote
    fn out(&mut self, _s: &mut Session, _p: &Rec) {}
    fn cmd(&mut self, _s: &mut Session, _c: &Cmd) {}
    fn res(&mut self, _s: &mut Session, _r: &Res) {}
    /// every event, before it is handled (line number from 1)
    fn event(&mut self, _s: &mut Session, _line: u64, _e: &Event) {}
}

/// A driver that does nothing (replay only into the Session).
pub struct Nothing;
impl Driver for Nothing {}

/// Counts of one replay.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub events: u64,
    pub inbound: u64,
    /// inbound packets that did not decode (net reports them as `Incoming::Bad` and drops them)
    pub undecodable: u64,
    pub ticks: u64,
    /// the file ended with an error (a cut member): its message
    pub error: Option<String>,
}

/// Feeds recorded inbound packets to a Session as `net` would.
#[derive(Clone, Default)]
pub struct Feeder {
    data: Option<ServerData<V767>>,
}

impl Feeder {
    pub fn new() -> Feeder {
        Feeder::default()
    }

    /// One recorded `in` (or `bad`: minecraft-protocol could not parse it; the Rust codec may) into the Session. Returns false when
    /// it did not decode.
    pub fn inbound(&mut self, s: &mut Session, p: &Rec) -> bool {
        self.inbound_to(p, &mut |i| s.feed(i))
    }

    /// [`Feeder::inbound`] into any receiver of what net would deliver (the host's `Bot::feed`).
    pub fn inbound_to(&mut self, p: &Rec, s: &mut dyn FnMut(Incoming<V767>)) -> bool {
        let Some(st) = State::from_name(&p.state) else {
            s(Incoming::Bad {
                state: State::Handshaking,
                id: p.id,
                error: format!("unknown state {}", p.state),
                body: p.body.clone(),
            });
            return false;
        };
        let pk = match V767::decode(st, Dir::ToClient, p.id, &p.body) {
            Ok(pk) => pk,
            Err(e) => {
                s(Incoming::Bad {
                    state: st,
                    id: p.id,
                    error: e.0,
                    body: p.body.clone(),
                });
                return false;
            }
        };
        // net::Session::run / handle: state changes first, then the packet itself (unless it is server data of the configuration phase)
        match &pk {
            Packet::LogiC(logi_c::Packet::Success(_)) => {
                s(Incoming::State(State::Configuration));
                self.data = Some(ServerData::default());
            }
            Packet::ConfC(conf_c::Packet::FinishConfiguration(_)) => {
                s(Incoming::State(State::Play));
                let d = self.data.take().unwrap_or_default();
                s(Incoming::Configured(Box::new(d)));
            }
            Packet::PlayC(play_c::Packet::StartConfiguration(_)) => {
                s(Incoming::State(State::Configuration));
                self.data = Some(ServerData::default());
            }
            _ => {}
        }
        match &pk {
            Packet::ConfC(conf_c::Packet::RegistryData(_))
            | Packet::ConfC(conf_c::Packet::Tags(_))
            | Packet::ConfC(conf_c::Packet::FeatureFlags(_)) => {
                self.data
                    .get_or_insert_with(ServerData::default)
                    .registries
                    .push((pk, p.body.clone()));
            }
            Packet::ConfC(conf_c::Packet::SelectKnownPacks(k)) => {
                let d = self.data.get_or_insert_with(ServerData::default);
                d.known_packs = k
                    .packs
                    .iter()
                    .map(|x| crate::proto::KnownPack {
                        namespace: x.namespace.clone(),
                        id: x.id.clone(),
                        version: x.version.clone(),
                    })
                    .collect();
                s(Incoming::Packet(pk));
            }
            _ => s(Incoming::Packet(pk)),
        }
        true
    }
}

/// Replays one file into `s`. Damaged input ends the replay with `Stats::error` set (what was read before counts).
pub fn run<R: Read>(rd: Reader<R>, s: &mut Session, d: &mut impl Driver) -> Stats {
    let mut st = Stats::default();
    let mut f = Feeder::new();
    let mut line = 0u64;
    for ev in rd {
        let ev = match ev {
            Ok(e) => e,
            Err(e) => {
                st.error = Some(e);
                break;
            }
        };
        line += 1;
        st.events += 1;
        d.event(s, line, &ev);
        match &ev {
            Event::In(p) | Event::Bad(p) => {
                st.inbound += 1;
                if !f.inbound(s, p) {
                    st.undecodable += 1;
                }
            }
            Event::Tick(t) => {
                st.ticks += 1;
                d.tick(s, t);
            }
            Event::Out(p) => d.out(s, p),
            Event::Cmd(c) => d.cmd(s, c),
            Event::Res(r) => d.res(s, r),
            Event::Other { kind, obj } if kind == "end" => {
                s.feed(Incoming::Closed(
                    obj.get("reason").str().unwrap_or("").to_string(),
                ));
            }
            _ => {}
        }
    }
    st
}
