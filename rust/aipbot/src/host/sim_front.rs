//! The packet front end of the in-process simulated server (docs/proposed/bot-rust/sim.md): the Rust port of scripts/sim/front/server.js
//! and items.js. `forgeaip-sim serve` (tools/sim, linked as a library) owns every piece of game state; this file is what a socket and a
//! codec would be on a real server: it accepts the bots' in-memory connections ([`crate::net::mem`]), runs login and configuration with
//! the captured packets of a real 1.21.1 session (scripts/sim/capture.js), turns each client packet into a serve request and each answer's
//! block changes and packets into 1.21.1 packets, and sends the chunks each client needs (from serve's world, before the position packet
//! that needs them). Its behaviour follows server.js line by line; where it differs, the comment says why.
//!
//! Why here and not in tools/sim: the translation needs the protocol's packet types (`proto::v767`), which live in this crate, and
//! tools/sim stays protocol-free (its interface is serve's JSON requests); aipbot depends on tools/sim, not the other way round.
//!
//! Differences from server.js, all of them below the bot: login and configuration are the real exchange (server.js hands mineflayer a
//! client already in play and only replays the configuration packets), packets are encoded to bytes and decoded by the bot's own net
//! (server.js passes objects). The Syncmatica server side (front/syncmatica.js) is [`super::sim_sync`]; clients outside the process reach
//! the front end through the TCP game port ([`super::sim_tcp`]).

use super::sim_lat::Delay;
use crate::data::Registry;
use crate::net::mem::{Listener, Peer};
use crate::proto::codec::{Reader, Wr};
use crate::proto::json::Json;
use crate::proto::v767::{conf_c, logi_c, play_c, Packet, V767};
use crate::proto::{Dir, Protocol, State};
use aipcore::fx::FxMap;
use forgeaip_sim::json::J;
use forgeaip_sim::serve::chunk_send::{self, ChunkSender, Loader, SimProfile, View};
use forgeaip_sim::serve::Server;
use forgeaip_sim::tile::{HEIGHT, MINY};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// What a captured real session gives the front end: the configuration packets (encoded, id first), the play `login`, a `map_chunk`
/// as the template of every chunk sent (heightmaps), and the tags by name for serve.
pub struct Capture {
    config: Vec<Vec<u8>>,
    login: play_c::Login,
    chunk: play_c::MapChunk,
    tags: Option<Json>,
    /// The captured `worldgen/biome` registry_data's entries in packet order (names without `minecraft:`): a biome's id on the wire is its
    /// index here (the client numbers registry entries by their order in the packet), so chunk biomes are written through this list.
    biomes: Vec<String>,
}

/// The capture's JSON (scripts/sim/capture.js: buffers as `{b64}`, BigInts as `{big}`) in the codec's shape (base64 strings, decimal strings).
fn uncapture(v: Json) -> Json {
    match v {
        Json::Obj(o) => {
            if o.len() == 1 && (o[0].0 == "b64" || o[0].0 == "big") {
                if let Json::Str(s) = &o[0].1 {
                    return Json::Str(s.clone());
                }
            }
            Json::Obj(o.into_iter().map(|(k, x)| (k, uncapture(x))).collect())
        }
        Json::Arr(a) => Json::Arr(a.into_iter().map(uncapture).collect()),
        x => x,
    }
}

/// The packet's id and fields (what [`Peer::send`] frames).
pub fn body(p: &Packet) -> Vec<u8> {
    let mut b = Vec::with_capacity(64);
    b.w_varint(V767::meta(p).2);
    V767::write(p, &mut b);
    b
}

/// The packets of the real 1.21.1 capture that [`Capture::parse`] reads (all configuration registry_data, feature_flags and tags, the first
/// login and map_chunk; the lines unchanged), so `aipbot sim` runs without the 35 MB capture file (CAPTURE / `--capture` still override).
pub const BUILTIN_CAPTURE: &str = include_str!("../../data/capture-1.21.1.jsonl");

impl Capture {
    /// Reads a capture file (only its `in` packets: registry_data, tags, feature_flags in configuration order; the first login and map_chunk).
    /// `builtin`: [`BUILTIN_CAPTURE`].
    pub fn load(path: &str) -> Result<Capture, String> {
        if path == "builtin" {
            return Capture::parse(BUILTIN_CAPTURE).map_err(|e| format!("builtin capture: {e}"));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("capture {path}: {e}"))?;
        Capture::parse(&text).map_err(|e| format!("capture {path}: {e}"))
    }
    pub fn parse(text: &str) -> Result<Capture, String> {
        let (mut config, mut login, mut chunk, mut tags) = (Vec::new(), None, None, None);
        let mut biomes: Vec<String> = Vec::new();
        for l in text.lines() {
            // only the few packets needed are parsed (a capture is ~35 MB of chunks and entities)
            let want = [
                "\"registry_data\"",
                "\"tags\"",
                "\"feature_flags\"",
                "\"login\"",
                "\"map_chunk\"",
            ];
            if !l.contains("\"d\":\"in\"") || !want.iter().any(|w| l.contains(w)) {
                continue;
            }
            let j = Json::parse(l).map_err(|e| e.0)?;
            let name = j.get("n").str().unwrap_or("");
            let p = uncapture(j.get("p").clone());
            let pk = |st: State| {
                V767::from_json(st, Dir::ToClient, name, &p).map_err(|e| format!("{name}: {}", e.0))
            };
            match name {
                "registry_data" | "feature_flags" => {
                    if name == "registry_data"
                        && p.get("id").str() == Some("minecraft:worldgen/biome")
                    {
                        biomes = p
                            .get("entries")
                            .items()
                            .iter()
                            .filter_map(|e| e.get("key").str())
                            .map(|k| k.trim_start_matches("minecraft:").to_string())
                            .collect();
                    }
                    config.push(body(&pk(State::Configuration)?))
                }
                "tags" if j.get("st").str() == Some("configuration") => {
                    config.push(body(&pk(State::Configuration)?));
                    tags = Some(p.clone());
                }
                "login" if login.is_none() => {
                    if let Packet::PlayC(play_c::Packet::Login(x)) = pk(State::Play)? {
                        login = Some(x);
                    }
                }
                "map_chunk" if chunk.is_none() => {
                    if let Packet::PlayC(play_c::Packet::MapChunk(x)) = pk(State::Play)? {
                        chunk = Some(x);
                    }
                }
                _ => {}
            }
        }
        let login = login.ok_or("no login packet")?;
        let chunk = chunk.ok_or("no map_chunk packet")?;
        Ok(Capture {
            config,
            login,
            chunk,
            tags,
            biomes,
        })
    }

    /// The item and block tags of the captured `tags` packet by name (serve answers `clear ... #tag` and `if block ... #tag`).
    fn tag_names(&self, reg: &Registry) -> J {
        let by = |kind: &str, name: &dyn Fn(u32) -> Option<String>| {
            let t = self
                .tags
                .as_ref()
                .map(|t| t.get("tags").items().to_vec())
                .unwrap_or_default();
            let g = t.iter().find(|x| x.get("tagType").str() == Some(kind));
            J::Obj(
                g.map(|g| g.get("tags").items().to_vec())
                    .unwrap_or_default()
                    .iter()
                    .map(|x| {
                        let names = x
                            .get("entries")
                            .items()
                            .iter()
                            .filter_map(|e| {
                                e.int().and_then(|i| u32::try_from(i).ok()).and_then(name)
                            })
                            .map(J::Str)
                            .collect();
                        (
                            x.get("tagName").str().unwrap_or("").to_string(),
                            J::Arr(names),
                        )
                    })
                    .collect(),
            )
        };
        J::o(vec![
            ("op", J::st("tags")),
            (
                "items",
                by("minecraft:item", &|i| reg.item(i).map(|d| d.name.clone())),
            ),
            (
                "blocks",
                by("minecraft:block", &|i| reg.block(i).map(|d| d.name.clone())),
            ),
        ])
    }
}

// ---- JSON between serve (tools/sim's J) and the codec (proto::json::Json) ------------------------------------------------------------

/// Unit E5: the last packet `deliver_one` shaped and encoded: serve's name and params, the packet, its body.
type Last<'a> = Option<(&'a str, &'a J, Packet, Vec<u8>)>;

/// Unit E5: two serve values equal to the bit (numbers by their bits: 0.0 and -0.0, or two NaNs, are told apart as the encoding does).
fn same_bits(a: &J, b: &J) -> bool {
    match (a, b) {
        (J::Num(x), J::Num(y)) => x.to_bits() == y.to_bits(),
        (J::Arr(x), J::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_bits(p, q))
        }
        (J::Obj(x), J::Obj(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((k, p), (l, q))| k == l && same_bits(p, q))
        }
        (J::Null, J::Null) => true,
        (J::Bool(x), J::Bool(y)) => x == y,
        (J::Str(x), J::Str(y)) => x == y,
        _ => false,
    }
}

pub fn to_json(v: &J) -> Json {
    match v {
        J::Null => Json::Null,
        J::Bool(b) => Json::Bool(*b),
        J::Num(n) => Json::Num(*n),
        J::Str(s) => Json::Str(s.clone()),
        J::Arr(a) => Json::Arr(a.iter().map(to_json).collect()),
        J::Obj(o) => Json::Obj(o.iter().map(|(k, x)| (k.clone(), to_json(x))).collect()),
    }
}

fn obj(kv: Vec<(&str, Json)>) -> Json {
    Json::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn num(v: f64) -> Json {
    Json::Num(v)
}

/// A text component as the vanilla server sends a translated message or title (anonymous NBT compound with `translate`).
fn text(key: &str) -> Json {
    obj(vec![
        ("type", Json::Str("compound".into())),
        ("name", Json::Str(String::new())),
        (
            "value",
            obj(vec![(
                "translate",
                obj(vec![
                    ("type", Json::Str("string".into())),
                    ("value", Json::Str(key.into())),
                ]),
            )]),
        ),
    ])
}

// ---- items (front/items.js) ------------------------------------------------------------------------------------------------------------

/// serve's item ({id, n, ench, unb, dmg, box}) -> a 1.21.1 Slot with components (null -> empty).
pub fn to_notch(reg: &Registry, j: &J) -> Json {
    let empty = || obj(vec![("itemCount", num(0.0))]);
    if j.is_null() || j.get("n").i() == 0 {
        return empty();
    }
    let Some(info) = reg.item_by_name(j.get("id").s()) else {
        return empty();
    };
    let mut comps = Vec::new();
    if j.get("dmg").i() != 0 {
        comps.push(obj(vec![
            ("type", Json::Str("damage".into())),
            ("data", num(j.get("dmg").f())),
        ]));
    }
    if j.get("unb").b() {
        comps.push(obj(vec![
            ("type", Json::Str("unbreakable".into())),
            ("data", Json::Bool(true)),
        ]));
    }
    let ench: Vec<Json> = j
        .get("ench")
        .arr()
        .iter()
        .filter_map(|e| {
            reg.enchantment_by_name(e.at(0).s())
                .map(|d| obj(vec![("id", num(d.id as f64)), ("level", num(e.at(1).f()))]))
        })
        .collect();
    let stored: Vec<Json> = j
        .get("stored")
        .arr()
        .iter()
        .filter_map(|e| {
            reg.enchantment_by_name(e.at(0).s())
                .map(|d| obj(vec![("id", num(d.id as f64)), ("level", num(e.at(1).f()))]))
        })
        .collect();
    if !j.get("ench").arr().is_empty() {
        comps.push(obj(vec![
            ("type", Json::Str("enchantments".into())),
            (
                "data",
                obj(vec![
                    ("enchantments", Json::Arr(ench)),
                    ("showTooltip", Json::Bool(true)),
                ]),
            ),
        ]));
    }
    if !stored.is_empty() {
        comps.push(obj(vec![
            ("type", Json::Str("stored_enchantments".into())),
            (
                "data",
                obj(vec![
                    ("enchantments", Json::Arr(stored)),
                    ("showTooltip", Json::Bool(true)),
                ]),
            ),
        ]));
    }
    let bx = j.get("box").arr();
    if !bx.is_empty() {
        let last = bx
            .iter()
            .map(|b| b.at(0).i())
            .max()
            .unwrap_or(0)
            .clamp(0, 255);
        let contents = (0..=last)
            .map(|s| {
                bx.iter()
                    .find(|b| b.at(0).i() == s)
                    .map_or_else(empty, |b| to_notch(reg, b.at(1)))
            })
            .collect();
        comps.push(obj(vec![
            ("type", Json::Str("container".into())),
            ("data", obj(vec![("contents", Json::Arr(contents))])),
        ]));
    }
    obj(vec![
        ("itemCount", num(j.get("n").f())),
        ("itemId", num(info.id as f64)),
        ("addedComponentCount", num(comps.len() as f64)),
        ("removedComponentCount", num(0.0)),
        ("components", Json::Arr(comps)),
        ("removeComponents", Json::Arr(vec![])),
    ])
}

/// A 1.21.1 Slot (a click's changed slots and cursor, a creative slot) -> serve's item.
pub fn from_notch(reg: &Registry, s: &Json) -> J {
    let n = s.get("itemCount").int().unwrap_or(0);
    if n == 0 {
        return J::Null;
    }
    let Some(info) = s
        .get("itemId")
        .int()
        .and_then(|i| u32::try_from(i).ok())
        .and_then(|i| reg.item(i))
    else {
        return J::Null;
    };
    let mut v = vec![("id", J::st(&info.name)), ("n", J::n(n as f64))];
    for c in s.get("components").items() {
        let d = c.get("data");
        match c.get("type").str() {
            Some("damage") => v.push(("dmg", J::n(d.num().unwrap_or(0.0)))),
            Some("unbreakable") => v.push(("unb", J::Bool(true))),
            Some(k @ ("enchantments" | "stored_enchantments")) => v.push((
                if k == "enchantments" {
                    "ench"
                } else {
                    "stored"
                },
                J::Arr(
                    d.get("enchantments")
                        .items()
                        .iter()
                        .filter_map(|e| {
                            let id = e.get("id").int().and_then(|i| u32::try_from(i).ok())?;
                            let name = reg.enchantments().iter().find(|x| x.id == id)?.name.clone();
                            Some(J::Arr(vec![
                                J::Str(name),
                                J::n(e.get("level").num().unwrap_or(0.0)),
                            ]))
                        })
                        .collect(),
                ),
            )),
            Some("container") => v.push((
                "box",
                J::Arr(
                    d.get("contents")
                        .items()
                        .iter()
                        .enumerate()
                        .filter_map(|(k, x)| {
                            let it = from_notch(reg, x);
                            (!it.is_null()).then(|| J::Arr(vec![J::n(k as f64), it]))
                        })
                        .collect(),
                ),
            )),
            _ => {}
        }
    }
    J::o(v)
}

// ---- chunks ------------------------------------------------------------------------------------------------------------------------------

/// One column of serve's world as `map_chunk` chunk data (1.21.1: per section the non-air count, the block states, the biomes), the
/// paletted containers as vanilla writes them (single value, indirect 4..8 bits, direct at the registry's width); the biomes are the
/// chunk's own quart grid (`srv.ents.biomes`, what ChunkAccess.getNoiseBiome reads) numbered by `biome_reg` (see [`Capture::biomes`]).
/// None when serve has no such chunk.
fn column(
    srv: &Server,
    cx: i32,
    cz: i32,
    state_bits: u32,
    biome_reg: &[String],
) -> Option<Vec<u8>> {
    srv.s.blk(cx * 16, MINY, cz * 16)?;
    // serve's biome name index -> the registry id the client knows; plains where serve has no grid or the name is not in the registry
    // (Biomes::at's default)
    let reg_id = |n: &str| biome_reg.iter().position(|b| b == n).map(|i| i as u32);
    let plains = reg_id("plains").unwrap_or(0);
    let bm = &srv.ents.biomes;
    let ids: Vec<u32> = bm
        .names
        .iter()
        .map(|n| reg_id(n).unwrap_or(plains))
        .collect();
    let grid = bm.map.get(&(cx, cz));
    let mut out = Vec::with_capacity(16 * 1024);
    let mut cells = vec![0u32; 4096];
    for sy in 0..HEIGHT / 16 {
        let y0 = MINY + sy * 16;
        let mut solid = 0i16;
        let mut pal: Vec<u32> = Vec::new();
        let mut ix: FxMap<u32, u32> = FxMap::default();
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let s = u32::from(srv.s.blk(cx * 16 + x, y0 + y, cz * 16 + z).unwrap_or(0));
                    if s != 0 {
                        solid += 1;
                    }
                    cells[((y * 16 + z) * 16 + x) as usize] = s;
                    if let std::collections::hash_map::Entry::Vacant(e) = ix.entry(s) {
                        e.insert(pal.len() as u32);
                        pal.push(s);
                    }
                }
            }
        }
        out.w_i16(solid);
        if pal.len() == 1 {
            out.push(0);
            out.w_varint(pal[0] as i32);
            out.w_varint(0);
        } else {
            let need = 32 - (pal.len() as u32 - 1).leading_zeros();
            if need <= 8 {
                let bits = need.max(4);
                out.push(bits as u8);
                out.w_varint(pal.len() as i32);
                for p in &pal {
                    out.w_varint(*p as i32);
                }
                pack(
                    &mut out,
                    cells.iter().map(|c| ix.get(c).copied().unwrap_or(0)),
                    bits,
                );
            } else {
                out.push(state_bits as u8);
                pack(&mut out, cells.iter().copied(), state_bits);
            }
        }
        // biomes: PalettedContainer(SECTION_BIOMES), 4 x 4 x 4 cells, index y << 4 | z << 2 | x as serve keeps them
        let cells: Vec<u32> = (0..64)
            .map(|i| {
                grid.and_then(|g| g.get(sy as usize))
                    .and_then(|s| ids.get(s[i] as usize))
                    .copied()
                    .unwrap_or(plains)
            })
            .collect();
        biome_container(&mut out, &cells, biome_reg.len());
    }
    Some(out)
}

/// PalettedContainer.write of a biome container (Strategy.SECTION_BIOMES): one value = 0 bits; 2..=8 values = a linear palette of 1..3
/// bits (`ceillog2` of the palette size); more = the global palette at Mth.ceillog2(registry size) bits with the registry ids as values.
/// The palette is in first-occurrence order of the cells.
fn biome_container(out: &mut Vec<u8>, cells: &[u32], registry_size: usize) {
    let mut pal: Vec<u32> = Vec::new();
    for c in cells {
        if !pal.contains(c) {
            pal.push(*c);
        }
    }
    if pal.len() == 1 {
        out.push(0);
        out.w_varint(pal[0] as i32);
        out.w_varint(0);
        return;
    }
    let need = 32 - (pal.len() as u32 - 1).leading_zeros();
    if need <= 3 {
        out.push(need as u8);
        out.w_varint(pal.len() as i32);
        for p in &pal {
            out.w_varint(*p as i32);
        }
        pack_n(
            out,
            cells
                .iter()
                .map(|c| pal.iter().position(|p| p == c).unwrap_or(0) as u32),
            need,
            cells.len(),
        );
    } else {
        let bits = 32 - (registry_size.max(1) as u32 - 1).leading_zeros();
        out.push(bits as u8);
        pack_n(out, cells.iter().copied(), bits, cells.len());
    }
}

/// 4096 values packed into longs without spanning (1.16+), the long count first.
fn pack(out: &mut Vec<u8>, vals: impl Iterator<Item = u32>, bits: u32) {
    pack_n(out, vals, bits, 4096)
}

/// `count` values packed into longs without spanning (SimpleBitStorage), the long count first.
fn pack_n(out: &mut Vec<u8>, vals: impl Iterator<Item = u32>, bits: u32, count: usize) {
    let per = (64 / bits) as usize;
    let n = count.div_ceil(per);
    out.w_varint(n as i32);
    let mut longs = vec![0u64; n];
    for (i, v) in vals.enumerate() {
        longs[i / per] |= (u64::from(v) & ((1u64 << bits) - 1)) << ((i % per) as u32 * bits);
    }
    for l in longs {
        out.w_u64(l);
    }
}

// ---- the server --------------------------------------------------------------------------------------------------------------------------

/// A cached chunk column: the level (serve's dims.rs) and the chunk.
type ColKey = (u8, i32, i32);

/// One client connection and its player.
struct Client {
    peer: Peer,
    state: State,
    name: String,
    pos: [f64; 3],
    /// the chunks sent and not forgotten (ChunkMap.isChunkTracked: in view and not pending; block changes go to these)
    sent: HashSet<(i32, i32)>,
    /// PlayerChunkSender (tools/sim serve/chunk_send.rs, unit chunks)
    sender: ChunkSender,
    /// the player's ChunkTrackingView (None: empty, after joining or a change of level)
    tview: Option<View>,
    joined: bool,
    /// the level the player is in (serve's dims.rs: 0 overworld, 1 nether, 2 end), set by a respawn packet naming one
    dim: u8,
    /// unit lat: frames to the client held for the profile's s2c latency, and the client's frames held for c2s + its thinking time
    lat_down: Delay,
    lat_up: Delay,
    /// unit lat: thinking ticks to add to the frames the client wrote since the last exchange ([`Front::hold`])
    lat_extra: u64,
}

/// Counters (front.js `stats`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub packets_in: u64,
    pub packets_out: u64,
    pub digs: u64,
    pub places: u64,
    pub rcon: u64,
    pub chunks: u64,
    /// chunk batches sent, forget packets sent (unit chunks)
    pub batches: u64,
    pub forgets: u64,
    /// client packets that did not decode, serve packets that did not encode (both logged once each kind)
    pub bad: u64,
}

/// The real-time path for a person's own client (SIM_HUMAN=1, scripts/sim/human.sh): off in every test and CI run, so their packet
/// streams (`[det]`) are unchanged. On: play `keep_alive` every 300 game ticks (15 s at --speed 1, as ServerCommonPacketListenerImpl),
/// login success without strict error handling (a packet the client cannot apply is logged, not a disconnect). The status ping is
/// answered always (no bot or test ever asks for it). Chunk biomes are the chunks' own for every client (unit h-biome).
#[derive(Clone, Copy, Debug, Default)]
pub struct Human {
    pub on: bool,
}

impl Human {
    pub const KEEPALIVE_TICKS: u64 = 300;
    pub fn from_env() -> Human {
        let on = std::env::var("SIM_HUMAN").is_ok_and(|v| v == "1");
        Human { on }
    }
}

pub struct Front {
    pub srv: Server,
    cap: Capture,
    listener: Listener,
    clients: Vec<Client>,
    cols: HashMap<ColKey, Option<Rc<Vec<u8>>>>,
    reg: Arc<Registry>,
    view: i32,
    /// SIM_PROFILE (unit chunks) and the chunks it makes FULL in game ticks
    pub prof: SimProfile,
    loader: Loader,
    state_bits: u32,
    item_type: i32,
    falling_type: i32,
    player_type: i32,
    pub stats: Stats,
    logged: HashSet<String>,
    /// packets sent to clients by protocol name (the scenario report's `sent`)
    pub sent: BTreeMap<&'static str, u64>,
    /// the tick the driver is in (for the outbound hashes)
    pub now: u64,
    /// unit lat: the tick a packet sent now would be seen at without latency (the driver's: `now` in the clients' exchange, `now + 1` in
    /// serve's tick, whose packets the bots read at the next tick)
    pub stamp: u64,
    /// unit lat: frames held by the latency model (counted when held)
    pub lat_held: u64,
    /// keep a hash of every client's outbound packet stream (the determinism check)
    pub hash: bool,
    /// SIM_HUMAN=1 (scripts/sim/human.sh, docs/proposed/sim-real/unit-human.md): what a vanilla client needs beyond the bots
    pub human: Human,
    hashes: BTreeMap<String, (u64, u64)>,
    /// with `hash` on: the same per client of everything serve sent it (the server's side of the run; `[det]`, unit SIMDET)
    down: BTreeMap<String, (u64, u64)>,
    /// SIM_TRACE=1: every packet's name both ways to stderr (diagnosis)
    trace: bool,
    /// SIM_TRACE=2: also every outbound packet's length and FNV-1a hash (the first packet two runs differ in, unit SIMDET2)
    trace_bytes: bool,
    /// SIM_TRACE=ext: every packet of an outside client (the TCP game port) both ways with its tick (unit pcdet)
    trace_ext: bool,
    /// the Syncmatica server side (front/syncmatica.js)
    sync: super::sim_sync::SyncServer,
}

const ITEM_META: i64 = 8; // EntityType.ITEM's DATA_ITEM (minecraft-data metadataIxOfItem)
const GAMEMODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const MENUS: [&str; 25] = [
    "generic_9x1",
    "generic_9x2",
    "generic_9x3",
    "generic_9x4",
    "generic_9x5",
    "generic_9x6",
    "generic_3x3",
    "crafter_3x3",
    "anvil",
    "beacon",
    "blast_furnace",
    "brewing_stand",
    "crafting",
    "enchantment",
    "furnace",
    "grindstone",
    "hopper",
    "lectern",
    "loom",
    "merchant",
    "shulker_box",
    "smithing",
    "smoker",
    "cartography_table",
    "stonecutter",
];
/// ClientboundSetEquipmentPacket from serve's `entity_equipment` ({entityId, equipments: [{slot, item}]}: items as serve writes them).
fn equipment_json(reg: &Registry, a: &J) -> Json {
    obj(vec![
        ("entityId", num(a.get("entityId").f())),
        (
            "equipments",
            Json::Arr(
                a.get("equipments")
                    .arr()
                    .iter()
                    .map(|e| {
                        obj(vec![
                            ("slot", num(e.get("slot").f())),
                            ("item", to_notch(reg, e.get("item"))),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// ClientboundMerchantOffersPacket from serve's `merchant_offers` ({windowId, offers: [{a, b, result, out, uses, maxUses, xp, special, pm,
/// demand}], level, xp, showProgress, canRestock}): each cost as an ItemCost (item, base count, no component predicate), the result as a Slot.
fn trade_list_json(reg: &Registry, a: &J) -> Json {
    let cost = |c: &J| {
        let id = reg
            .item_by_name(c.get("id").s())
            .map_or(0.0, |i| i.id as f64);
        obj(vec![
            ("itemId", num(id)),
            ("itemCount", num(c.get("n").f())),
            ("addedComponentCount", num(0.0)),
            ("components", Json::Arr(vec![])),
        ])
    };
    let trades = a
        .get("offers")
        .arr()
        .iter()
        .map(|o| {
            let mut v = vec![
                ("inputItem1", cost(o.get("a"))),
                ("outputItem", to_notch(reg, o.get("result"))),
            ];
            if !o.get("b").is_null() {
                v.push(("inputItem2", cost(o.get("b"))));
            }
            v.extend([
                ("tradeDisabled", Json::Bool(o.get("out").b())),
                ("nbTradeUses", num(o.get("uses").f())),
                ("maximumNbTradeUses", num(o.get("maxUses").f())),
                ("xp", num(o.get("xp").f())),
                ("specialPrice", num(o.get("special").f())),
                ("priceMultiplier", num(o.get("pm").f())),
                ("demand", num(o.get("demand").f())),
            ]);
            obj(v)
        })
        .collect();
    obj(vec![
        ("windowId", num(a.get("windowId").f())),
        ("trades", Json::Arr(trades)),
        ("villagerLevel", num(a.get("level").f())),
        ("experience", num(a.get("xp").f())),
        ("isRegularVillager", Json::Bool(a.get("showProgress").b())),
        ("canRestock", Json::Bool(a.get("canRestock").b())),
    ])
}

/// The window title serve sends (the container's default name in English, `windowTitle`: a barrel is "Barrel", a dropper "Dropper", though they
/// open the chest and 3x3 menus) as the translatable component the vanilla server sends (BaseContainerBlockEntity.getDisplayName: the
/// `container.*` key); a title it does not know goes as plain text.
fn window_title(title: &str) -> Json {
    // a merchant menu's title is the villager's type name (Villager.getTypeName), sent as its key
    if title.starts_with("entity.minecraft.") {
        return text(title);
    }
    let key = match title {
        "Chest" => "container.chest",
        "Large Chest" => "container.chestDouble",
        "Barrel" => "container.barrel",
        "Shulker Box" => "container.shulkerBox",
        "Item Hopper" => "container.hopper",
        "Dispenser" => "container.dispenser",
        "Dropper" => "container.dropper",
        "Furnace" => "container.furnace",
        "Blast Furnace" => "container.blast_furnace",
        "Smoker" => "container.smoker",
        "Crafting" => "container.crafting",
        _ => {
            return obj(vec![
                ("type", Json::Str("compound".into())),
                ("name", Json::Str(String::new())),
                (
                    "value",
                    obj(vec![(
                        "text",
                        obj(vec![
                            ("type", Json::Str("string".into())),
                            ("value", Json::Str(title.into())),
                        ]),
                    )]),
                ),
            ])
        }
    };
    text(key)
}
/// A player's uuid: the offline-mode uuid of its name, as an offline server sends it and as the bot logged in with (front/client.js gave its
/// fake clients made-up uuids and server.js used those; here the bot's own net picks the uuid, so the server follows it).
fn player_uuid(name: &str) -> String {
    crate::proto::json::uuid_str(crate::net::offline_uuid(name))
}
/// An item entity's uuid (server.js entityUuid).
fn entity_uuid(id: i64) -> String {
    format!("00000000-0000-4000-8000-{:012x}", id as u32)
}

impl Front {
    /// The front end over `srv`, listening on `listener`; the world spawn and seed (front.js `SIM_SPAWN`, `SIM_SEED`) and the tags go to serve.
    pub fn new(
        mut srv: Server,
        cap: Capture,
        listener: Listener,
        reg: Arc<Registry>,
        spawn: Option<[f64; 3]>,
        seed: &str,
    ) -> Front {
        let spawn_q = match spawn {
            Some(s) => J::o(vec![
                ("op", J::st("spawn")),
                ("x", J::n(s[0])),
                (
                    "y",
                    if s[1].is_finite() {
                        J::n(s[1])
                    } else {
                        J::Null
                    },
                ),
                ("z", J::n(s[2])),
                ("seed", J::st(seed)),
            ]),
            None => J::o(vec![
                ("op", J::st("spawn")),
                ("x", J::n(8)),
                ("y", J::Null),
                ("z", J::n(8)),
                ("seed", J::st(seed)),
            ]),
        };
        srv.handle(&spawn_q);
        if cap.tags.is_some() {
            srv.handle(&cap.tag_names(&reg));
        }
        let state_bits = 32 - reg.state_count().saturating_sub(1).leading_zeros();
        let item_type = reg
            .entity_by_name("item")
            .map_or(0, |e| e.internal_id as i32);
        let player_type = reg
            .entity_by_name("player")
            .map_or(0, |e| e.internal_id as i32);
        let falling_type = reg
            .entity_by_name("falling_block")
            .map_or(0, |e| e.internal_id as i32);
        // the server's view distance: the profile's, else SIM_VIEW; a player's is clamp(requested, 2, server) (ChunkMap.getPlayerViewDistance;
        // the bots request at least the server's)
        let prof = SimProfile::global().cloned().unwrap_or_else(|e| {
            eprintln!("[sim] {e}; profile quiet");
            SimProfile::quiet()
        });
        let view = prof
            .view
            .unwrap_or_else(|| {
                std::env::var("SIM_VIEW")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(4)
            })
            .clamp(2, 32);
        eprintln!("[sim] chunk profile {} (view {view})", prof.describe());
        let mut loader = Loader::new(&prof);
        // the spawn chunks are FULL before anyone joins (MinecraftServer.prepareLevels)
        let (sx, sz) = (
            (srv.spawn[0].floor() as i32) >> 4,
            (srv.spawn[2].floor() as i32) >> 4,
        );
        for x in sx - prof.spawn_ready..=sx + prof.spawn_ready {
            for z in sz - prof.spawn_ready..=sz + prof.spawn_ready {
                loader.set_ready((srv.dims.dim, x, z));
            }
        }
        Front {
            srv,
            cap,
            listener,
            clients: Vec::new(),
            cols: HashMap::new(),
            reg,
            view,
            prof,
            loader,
            state_bits,
            item_type,
            falling_type,
            player_type,
            stats: Stats::default(),
            logged: HashSet::new(),
            sent: BTreeMap::new(),
            now: 0,
            stamp: 0,
            lat_held: 0,
            hash: false,
            human: Human::from_env(),
            hashes: BTreeMap::new(),
            down: BTreeMap::new(),
            trace: std::env::var("SIM_TRACE").is_ok_and(|v| v == "1" || v == "2"),
            trace_bytes: std::env::var("SIM_TRACE").is_ok_and(|v| v == "2"),
            trace_ext: std::env::var("SIM_TRACE").is_ok_and(|v| v == "ext"),
            sync: super::sim_sync::SyncServer::default(),
        }
    }

    /// Per client name: packets and the FNV-1a hash of (tick, packet bytes) of everything it sent, in order (with `hash` on).
    pub fn hashes(&self) -> Vec<(String, u64, u64)> {
        self.hashes
            .iter()
            .map(|(k, v)| (k.clone(), v.0, v.1))
            .collect()
    }

    /// The run's fingerprint (with `hash` on): FNV-1a over every client's name, packet counts and hashes, both directions, by name.
    pub fn det(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for (m, dir) in [(&self.hashes, b'>'), (&self.down, b'<')] {
            for (k, v) in m {
                h = super::sim::fnv(h, k.as_bytes());
                h = super::sim::fnv(h, &[dir]);
                h = super::sim::fnv(h, &v.0.to_le_bytes());
                h = super::sim::fnv(h, &v.1.to_le_bytes());
            }
        }
        h
    }

    /// The per-client parts of [`Self::det`] (`name>count:hash name<count:hash ...`): which client's stream two runs part in (unit pcdet).
    pub fn det_clients(&self) -> String {
        let mut out = Vec::new();
        for (m, dir) in [(&self.hashes, '>'), (&self.down, '<')] {
            for (k, v) in m {
                out.push(format!("{k}{dir}{}:{:016x}", v.0, v.1));
            }
        }
        out.join(" ")
    }

    /// The chunk delivery of the run (unit chunks): profile, chunks sent, batches, forget packets, chunks the loader generated / loaded.
    pub fn chunk_report(&self) -> String {
        format!(
            "profile {} view {}: {} chunks in {} batches, {} forgotten, loader made {} generated + {} loaded, {} queued",
            self.prof.name,
            self.view,
            self.stats.chunks,
            self.stats.batches,
            self.stats.forgets,
            self.loader.made.0,
            self.loader.made.1,
            self.loader.queued()
        )
    }

    pub fn players(&self) -> usize {
        self.clients.iter().filter(|c| c.joined).count()
    }

    fn log_once(&mut self, key: String) {
        self.stats.bad += 1;
        if self.logged.len() < 64 && self.logged.insert(key.clone()) {
            eprintln!("[sim] {key}");
        }
    }

    /// Sends one packet to a client (by index).
    fn send(&mut self, ci: usize, p: &Packet) {
        let b = body(p);
        self.send_enc(ci, p, &b);
    }
    /// `send` with the packet's body already encoded (unit E5: one encoding for the clients that get the same packet).
    fn send_enc(&mut self, ci: usize, p: &Packet, b: &[u8]) {
        self.stats.packets_out += 1;
        *self.sent.entry(p.name()).or_insert(0) += 1;
        if self.trace {
            if let Some(c) = self.clients.get(ci) {
                // the packets that tell a fight (who appeared, who was hurt, how much health is left, where the mobs went) with their
                // fields; the moves let a script follow each mob next to the bot's own position packets (unit B1)
                let more = matches!(
                    p.name(),
                    "update_health"
                        | "spawn_entity"
                        | "damage_event"
                        | "death_combat_event"
                        | "rel_entity_move"
                        | "entity_move_look"
                        | "entity_teleport"
                        | "entity_destroy"
                );
                if more {
                    eprintln!(
                        "[sim] t{} {} < {} {}",
                        self.now,
                        c.name,
                        p.name(),
                        V767::to_json(p)
                    );
                } else {
                    eprintln!("[sim] t{} {} < {}", self.now, c.name, p.name());
                }
            }
        }
        if self.trace_ext {
            if let Some(c) = self.clients.get(ci).filter(|c| c.peer.external()) {
                eprintln!("[ext] t{} {} < {} {}", self.now, c.name, p.name(), b.len());
            }
        }
        if self.trace_bytes {
            if let Some(c) = self.clients.get(ci) {
                let h = super::sim::fnv(0xcbf2_9ce4_8422_2325, b);
                eprintln!(
                    "[sim] t{} {} <# {} {} {h:016x}",
                    self.now,
                    c.name,
                    p.name(),
                    b.len()
                );
            }
        }
        if let Some(c) = self.clients.get(ci) {
            if self.hash {
                let e = self
                    .down
                    .entry(c.peer.name().to_string())
                    .or_insert((0, 0xcbf2_9ce4_8422_2325));
                e.0 += 1;
                e.1 = super::sim::fnv(super::sim::fnv(e.1, &self.now.to_le_bytes()), b);
            }
        }
        self.put(ci, b);
    }
    /// One frame body to client `ci`: straight into the pipe, or held for the profile's s2c latency (unit lat).
    fn put(&mut self, ci: usize, b: &[u8]) {
        let (s2c, stamp) = (self.prof.s2c_ticks as u64, self.stamp);
        let Some(c) = self.clients.get_mut(ci) else {
            return;
        };
        if s2c == 0 && c.lat_down.is_empty() {
            c.peer.send(b);
        } else {
            c.lat_down.push(stamp, s2c, b.to_vec());
            self.lat_held += 1;
        }
    }
    /// unit lat: the frames client `name` wrote since the last exchange reach the server `ticks` later (its pass thought that long).
    pub fn hold(&mut self, name: &str, ticks: u64) {
        if let Some(c) = self.clients.iter_mut().find(|c| c.name == name) {
            c.lat_extra = c.lat_extra.max(ticks);
        }
    }
    /// unit lat: the latency model is on (some delay is not zero).
    pub fn lat_on(&self) -> bool {
        !self.prof.no_latency()
    }
    /// unit lat: at the start of a tick, the frames held until now reach their clients (pumped; a client with nothing held is left
    /// alone, so with s2c 0 nothing changes).
    pub fn release_due(&mut self) {
        let now = self.now;
        for c in &mut self.clients {
            if c.lat_down.is_empty() {
                continue;
            }
            let due = c.lat_down.due(now);
            if due.is_empty() {
                continue;
            }
            for f in due {
                c.peer.send(&f);
            }
            c.peer.pump();
        }
    }
    /// A play packet from its minecraft-protocol params; a shape the codec refuses is counted and logged once.
    fn send_json(&mut self, ci: usize, name: &str, params: &Json) {
        match V767::from_json(State::Play, Dir::ToClient, name, params) {
            Ok(p) => self.send(ci, &p),
            Err(e) => self.log_once(format!("{name}: does not encode: {}", e.0)),
        }
    }

    /// Runs every client's side over what was sent to it (net decodes, answers and delivers to the bot).
    pub fn pump(&mut self) {
        let now = self.now;
        for c in &mut self.clients {
            if !c.lat_down.is_empty() {
                for f in c.lat_down.due(now) {
                    c.peer.send(&f);
                }
            }
            c.peer.pump();
        }
    }

    /// New connections, then every client's packets in order (client by client, in connection order) to serve, each answer delivered.
    /// Returns the number of client packets handled.
    pub fn exchange(&mut self) -> usize {
        while let Some(peer) = self.listener.accept() {
            let name = peer.name().to_string();
            self.clients.push(Client {
                peer,
                state: State::Handshaking,
                name,
                pos: [0.5, 100.0, 0.5],
                sent: HashSet::new(),
                sender: ChunkSender::new(false),
                tview: None,
                joined: false,
                dim: self.srv.dims.dim,
                lat_down: Delay::default(),
                lat_up: Delay::default(),
                lat_extra: 0,
            });
        }
        let mut n = 0;
        let mut ci = 0;
        while ci < self.clients.len() {
            let mut frames = self.clients[ci].peer.take();
            let c2s = self.prof.c2s_ticks as u64;
            let c = &mut self.clients[ci];
            if c2s > 0 || c.lat_extra > 0 || !c.lat_up.is_empty() {
                // unit lat: the client's frames reach serve c2s ticks (+ its thinking time) after the tick they were written in
                let extra = std::mem::take(&mut c.lat_extra);
                self.lat_held += frames.len() as u64;
                for f in frames {
                    c.lat_up.push(self.now, c2s + extra, f);
                }
                frames = c.lat_up.due(self.now);
            }
            for f in frames {
                n += 1;
                self.stats.packets_in += 1;
                if self.hash {
                    let e = self
                        .hashes
                        .entry(self.clients[ci].peer.name().to_string())
                        .or_insert((0, 0xcbf2_9ce4_8422_2325));
                    e.0 += 1;
                    e.1 = super::sim::fnv(super::sim::fnv(e.1, &self.now.to_le_bytes()), &f);
                }
                let mut r = Reader::new(&f);
                let Ok(id) = r.varint() else { continue };
                let st = self.clients[ci].state;
                match V767::decode(st, Dir::ToServer, id, &f[r.pos()..]) {
                    Ok(p) => {
                        if self.trace_ext && self.clients[ci].peer.external() {
                            eprintln!(
                                "[ext] t{} {} > {} {}",
                                self.now,
                                self.clients[ci].name,
                                p.name(),
                                f.len()
                            );
                        }
                        if self.trace {
                            eprintln!(
                                "[sim] t{} {} > {} {}",
                                self.now,
                                self.clients[ci].name,
                                p.name(),
                                V767::to_json(&p)
                            );
                        }
                        self.client_packet(ci, p)
                    }
                    Err(e) => self.log_once(format!("client packet {st:?} {id:#x}: {}", e.0)),
                }
            }
            if self.clients[ci].peer.client_closed() {
                let c = self.clients.remove(ci);
                self.sync.leave(&c.name);
                if c.joined {
                    let a = self
                        .srv
                        .handle(&J::o(vec![("op", J::st("leave")), ("p", J::st(&c.name))]));
                    self.deliver(&a);
                }
                continue;
            }
            ci += 1;
        }
        n
    }

    /// One game tick of serve (front.js: after the clients acted on the step); its answer delivered.
    pub fn tick(&mut self) {
        let a = self.tick_answer();
        self.deliver(&a);
        self.end_tick();
    }
    /// serve's tick alone: its answer, not yet delivered ([`Front::tick`] = this + [`Front::deliver`]; the BENCH times them apart).
    pub fn tick_answer(&mut self) -> J {
        self.srv.handle(&J::o(vec![("op", J::st("tick"))]))
    }

    /// An RCON command: the line to serve as it is; its answer text back (server.js `rcon`).
    pub fn rcon(&mut self, line: &str) -> String {
        self.rcon_as(line, "")
    }

    /// `rcon`, typed by the person `who` (unit h-op: checked against the operators' list, tools/sim serve/ops.rs); "" = the console.
    fn rcon_as(&mut self, line: &str, who: &str) -> String {
        self.stats.rcon += 1;
        let mut q = vec![("op", J::st("cmd")), ("line", J::st(line.trim()))];
        if !who.is_empty() {
            q.push(("as", J::st(who)));
        }
        let a = self.srv.handle(&J::o(q));
        self.deliver(&a);
        a.get("out_text").s().to_string()
    }

    fn client_packet(&mut self, ci: usize, p: Packet) {
        use crate::proto::v767::{conf_s, hand_s, logi_s};
        match p {
            Packet::HandS(hand_s::Packet::SetProtocol(h)) => {
                self.clients[ci].state = if h.next_state == 2 {
                    State::Login
                } else {
                    State::Status
                };
            }
            // the server list ping (ServerStatusPacketListenerImpl): never asked by a bot
            Packet::StatS(crate::proto::v767::stat_s::Packet::PingStart(_)) => {
                use crate::proto::v767::stat_c;
                let r = format!(
                    r#"{{"version":{{"name":"1.21.1","protocol":767}},"players":{{"max":20,"online":{},"sample":[]}},"description":{{"text":"forgeaip Rust server (tools/sim)"}},"enforcesSecureChat":false}}"#,
                    self.clients.iter().filter(|c| c.joined).count()
                );
                self.send(
                    ci,
                    &Packet::StatC(stat_c::Packet::ServerInfo(stat_c::ServerInfo {
                        response: r,
                    })),
                );
            }
            Packet::StatS(crate::proto::v767::stat_s::Packet::Ping(p)) => {
                use crate::proto::v767::stat_c;
                self.send(
                    ci,
                    &Packet::StatC(stat_c::Packet::Ping(stat_c::Ping { time: p.time })),
                );
            }
            Packet::LogiS(logi_s::Packet::LoginStart(l)) => {
                self.clients[ci].name = l.username.clone();
                let s = Packet::LogiC(logi_c::Packet::Success(logi_c::Success {
                    uuid: l.player_uuid,
                    username: l.username,
                    properties: Vec::new(),
                    strict_error_handling: !self.human.on,
                }));
                self.send(ci, &s);
            }
            Packet::LogiS(logi_s::Packet::LoginAcknowledged(_)) => {
                self.clients[ci].state = State::Configuration;
                // the captured configuration (registry data, feature flags, tags), then its end
                for i in 0..self.cap.config.len() {
                    self.stats.packets_out += 1;
                    let f = self.cap.config[i].clone();
                    self.put(ci, &f);
                }
                self.send(
                    ci,
                    &Packet::ConfC(conf_c::Packet::FinishConfiguration(
                        conf_c::FinishConfiguration {},
                    )),
                );
            }
            Packet::ConfS(conf_s::Packet::FinishConfiguration(_)) => {
                self.clients[ci].state = State::Play;
                self.join(ci);
            }
            // ServerGamePacketListenerImpl.handleChunkBatchReceived
            Packet::PlayS(crate::proto::v767::play_s::Packet::ChunkBatchReceived(b)) => {
                self.clients[ci].sender.on_batch_received(b.chunks_per_tick);
            }
            Packet::PlayS(crate::proto::v767::play_s::Packet::CustomPayload(c))
                if c.channel == crate::net::syncmatica::CHANNEL =>
            {
                let who = self.clients[ci].name.clone();
                self.sync.receive(&who, &c.data);
                self.flush_sync();
            }
            // SIM_HUMAN: a person's `/command` runs as the console's (the front end has no permission model; `@s` is the sender), so the
            // owner can /gamemode, /tp, /time from the client; its answer text is not sent back (serve's packets of it are)
            Packet::PlayS(crate::proto::v767::play_s::Packet::ChatCommand(c)) if self.human.on => {
                let line = c.command.replace("@s", &self.clients[ci].name);
                eprintln!("[sim] {} ran /{line}", self.clients[ci].name);
                let who = self.clients[ci].name.clone();
                let _ = self.rcon_as(&line, &who);
            }
            Packet::PlayS(p) => {
                use crate::proto::v767::play_s;
                let name = p.name();
                // the codec's JSON names mapped values ("stop_sprinting"); the requests take the protocol's numbers (mineflayer writes those)
                let action = match &p {
                    play_s::Packet::EntityAction(e) => Some(e.action_id.0),
                    play_s::Packet::ClientCommand(c) => Some(c.action_id.0),
                    _ => None,
                };
                let mut a = V767::to_json(&Packet::PlayS(p));
                if let (Some(v), Json::Obj(o)) = (action, &mut a) {
                    o.retain(|(k, _)| k != "actionId");
                    o.push(("actionId".into(), num(v.into())));
                }
                self.play_packet(ci, name, &a);
            }
            _ => {} // settings, known packs, custom payloads (brand) in configuration, ...
        }
    }

    /// The client is in play: serve's `join`, the play `login` with its entity id, then the join's packets (server.js `join`).
    fn join(&mut self, ci: usize) {
        let name = self.clients[ci].name.clone();
        let a = self
            .srv
            .handle(&J::o(vec![("op", J::st("join")), ("p", J::st(&name))]));
        let mut login = self.cap.login.clone();
        login.entity_id = a.get("eid").i() as i32;
        self.send(ci, &Packet::PlayC(play_c::Packet::Login(login)));
        self.clients[ci].joined = true;
        self.deliver(&a);
        // PlayerList.sendLevelInfo's LEVEL_CHUNKS_LOAD_START comes in serve's join, to every client (unit h-respawn)
        if self.human.on {
            self.send_permission_level(ci);
        }
        // the Syncmatica server greets the player after its join (server.js: `p.chain.then(() => this.sync.join(p.name))`)
        self.sync.join(&name);
        self.flush_sync();
    }

    /// The Syncmatica server's payloads to their players (custom_payload on `syncmatica:main`), its errors logged once each.
    fn flush_sync(&mut self) {
        for e in std::mem::take(&mut self.sync.errors) {
            self.log_once(e);
        }
        for (to, data) in std::mem::take(&mut self.sync.out) {
            let Some(ci) = self.clients.iter().position(|c| c.joined && c.name == to) else {
                continue;
            };
            let p = Packet::PlayC(play_c::Packet::CustomPayload(play_c::CustomPayload {
                channel: crate::net::syncmatica::CHANNEL.to_string(),
                data,
            }));
            self.send(ci, &p);
        }
    }

    /// A client play packet -> a serve request (server.js `onPacket`); the answer delivered at once.
    fn play_packet(&mut self, ci: usize, name: &str, a: &Json) {
        let p = J::st(&self.clients[ci].name);
        let n = |k: &str| J::n(a.get(k).num().unwrap_or(0.0));
        let loc = |v: &mut Vec<(&str, J)>| {
            let l = a.get("location");
            for k in ["x", "y", "z"] {
                v.push((k, J::n(l.get(k).num().unwrap_or(0.0))));
            }
        };
        let q: Vec<(&str, J)> = match name {
            "position" | "position_look" | "look" | "flying" => {
                let mut q = vec![("op", J::st("move"))];
                if a.has("x") {
                    let pos = [
                        a.get("x").num().unwrap_or(0.0),
                        a.get("y").num().unwrap_or(0.0),
                        a.get("z").num().unwrap_or(0.0),
                    ];
                    q.extend([
                        ("x", J::n(pos[0])),
                        ("y", J::n(pos[1])),
                        ("z", J::n(pos[2])),
                    ]);
                    self.clients[ci].pos = pos;
                    self.update_tracking(ci);
                }
                if a.has("yaw") {
                    q.extend([("yaw", n("yaw")), ("pitch", n("pitch"))]);
                }
                let ground = match a.get("onGround") {
                    Json::Bool(b) => *b,
                    _ => {
                        let f = a.get("flags");
                        f.get("onGround").bool().unwrap_or(false)
                            || f.get("_value").int().unwrap_or(0) & 1 == 1
                    }
                };
                q.push(("ground", J::Bool(ground)));
                q
            }
            "teleport_confirm" => vec![("op", J::st("confirm")), ("tp", n("teleportId"))],
            "held_item_slot" => vec![("op", J::st("held")), ("slot", n("slotId"))],
            "entity_action" => vec![("op", J::st("action")), ("a", n("actionId"))],
            "block_dig" => {
                self.stats.digs += 1;
                let mut v = vec![("op", J::st("dig")), ("status", n("status"))];
                loc(&mut v);
                v.extend([("face", n("face")), ("seq", n("sequence"))]);
                v
            }
            "block_place" => {
                self.stats.places += 1;
                let mut v = vec![("op", J::st("use_on")), ("hand", n("hand"))];
                loc(&mut v);
                v.extend([
                    ("face", n("direction")),
                    ("cx", n("cursorX")),
                    ("cy", n("cursorY")),
                    ("cz", n("cursorZ")),
                    ("seq", n("sequence")),
                ]);
                v
            }
            "use_item" => {
                let mut v = vec![
                    ("op", J::st("use")),
                    ("hand", n("hand")),
                    ("seq", n("sequence")),
                ];
                let r = a.get("rotation");
                if !r.is_null() {
                    v.extend([
                        ("yaw", J::n(r.get("x").num().unwrap_or(0.0))),
                        ("pitch", J::n(r.get("y").num().unwrap_or(0.0))),
                    ]);
                }
                v
            }
            "window_click" => {
                let changed = a
                    .get("changedSlots")
                    .items()
                    .iter()
                    .map(|c| {
                        J::Arr(vec![
                            J::n(c.get("location").num().unwrap_or(0.0)),
                            from_notch(&self.reg, c.get("item")),
                        ])
                    })
                    .collect();
                vec![
                    ("op", J::st("click")),
                    ("win", n("windowId")),
                    ("state", n("stateId")),
                    ("slot", n("slot")),
                    ("button", n("mouseButton")),
                    ("mode", n("mode")),
                    ("changed", J::Arr(changed)),
                    ("carried", from_notch(&self.reg, a.get("cursorItem"))),
                ]
            }
            "close_window" => vec![("op", J::st("close")), ("win", n("windowId"))],
            // ServerboundSelectTradePacket -> handleSelectTrade (serve/containers.rs)
            "select_trade" => vec![("op", J::st("select_trade")), ("slot", n("slot"))],
            // ServerboundInteractPacket: an attack (mouse 1) goes to Player.attack, INTERACT (mouse 0) to Player.interactOn (serve/mob);
            // INTERACT_AT (mouse 2) reaches Entity.interactAt, which no modelled entity overrides (PASS)
            "use_entity" => match a.get("mouse").int() {
                Some(1) => vec![("op", J::st("attack")), ("target", n("target"))],
                Some(0) => vec![
                    ("op", J::st("interact")),
                    ("target", n("target")),
                    ("hand", n("hand")),
                ],
                _ => return,
            },
            "arm_animation" => vec![("op", J::st("swing"))],
            // ServerboundPlayerInputPacket (flags: 1 jump, 2 shift), ServerboundMoveVehiclePacket, ServerboundPaddleBoatPacket
            // (tools/sim serve/mob/ride)
            "steer_vehicle" => {
                let f = a.get("jump").int().unwrap_or(0);
                vec![
                    ("op", J::st("steer")),
                    ("sideways", n("sideways")),
                    ("forward", n("forward")),
                    ("jump", J::Bool(f & 1 != 0)),
                    ("sneak", J::Bool(f & 2 != 0)),
                ]
            }
            "vehicle_move" => vec![
                ("op", J::st("move_vehicle")),
                ("x", n("x")),
                ("y", n("y")),
                ("z", n("z")),
                ("yaw", n("yaw")),
                ("pitch", n("pitch")),
            ],
            "steer_boat" => vec![
                ("op", J::st("paddle")),
                ("left", J::Bool(a.get("leftPaddle").bool().unwrap_or(false))),
                (
                    "right",
                    J::Bool(a.get("rightPaddle").bool().unwrap_or(false)),
                ),
            ],
            "client_command" => {
                let v = if a.has("payload") {
                    a.get("payload")
                } else {
                    a.get("actionId")
                };
                if v.int() != Some(0) {
                    return;
                }
                vec![("op", J::st("respawn"))]
            }
            "set_creative_slot" => vec![
                ("op", J::st("creative")),
                ("slot", n("slot")),
                ("item", from_notch(&self.reg, a.get("item"))),
            ],
            _ => return, // settings, keep_alive, arm_animation, chat, custom_payload (Syncmatica: not ported), ...
        };
        let mut q = q;
        q.push(("p", p));
        let ans = self.srv.handle(&J::o(q));
        if !ans.get("error").is_null() {
            self.log_once(format!("serve: {}", ans.get("error").s()));
        }
        self.deliver(&ans);
    }

    /// ChunkMap.updateChunkTracking after the player moved (a move packet, a teleport): the cache centre when the chunk changed, then the
    /// view's difference: a chunk that enters is pending if it is FULL, else requested from the loader; a chunk that leaves is dropped
    /// (the forget packet unless it was pending).
    fn update_tracking(&mut self, ci: usize) {
        let [x, _, z] = self.clients[ci].pos;
        let (cx, cz) = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
        let new = View {
            cx,
            cz,
            r: self.view,
        };
        let old = self.clients[ci].tview;
        if old == Some(new) {
            return;
        }
        if old.is_none_or(|o| (o.cx, o.cz) != (cx, cz)) {
            let p = Packet::PlayC(play_c::Packet::UpdateViewPosition(
                play_c::UpdateViewPosition {
                    chunk_x: cx,
                    chunk_z: cz,
                },
            ));
            self.send(ci, &p);
        }
        let dim = self.clients[ci].dim;
        for (enters, k) in chunk_send::difference(old, Some(new)) {
            if enters {
                if self.loader.is_ready((dim, k.0, k.1)) {
                    self.clients[ci].sender.mark_pending(k);
                } else {
                    self.loader.request((dim, k.0, k.1));
                }
            } else {
                self.clients[ci].sent.remove(&k);
                if self.clients[ci].sender.drop_chunk(k, true) {
                    self.stats.forgets += 1;
                    let p = Packet::PlayC(play_c::Packet::UnloadChunk(play_c::UnloadChunk {
                        chunk_z: k.1,
                        chunk_x: k.0,
                    }));
                    self.send(ci, &p);
                }
            }
        }
        self.clients[ci].tview = Some(new);
    }

    /// The end of a server tick (MinecraftServer.tickChildren): the chunks whose loading or generation ends now become FULL and pending
    /// for every player whose view holds them (ChunkMap.onChunkReadyToSend), then each player's PlayerChunkSender.sendNextChunks.
    pub fn end_tick(&mut self) {
        if self.human.on && self.now > 0 && self.now.is_multiple_of(Human::KEEPALIVE_TICKS) {
            let id = self.now as i64;
            for ci in 0..self.clients.len() {
                if self.clients[ci].joined {
                    self.send(
                        ci,
                        &Packet::PlayC(play_c::Packet::KeepAlive(play_c::KeepAlive {
                            keep_alive_id: id,
                        })),
                    );
                }
            }
        }
        let views: Vec<(u8, View)> = self
            .clients
            .iter()
            .filter(|c| c.joined)
            .filter_map(|c| c.tview.map(|v| (c.dim, v)))
            .collect();
        let need = |k: chunk_send::Key| {
            views
                .iter()
                .filter(|(d, v)| *d == k.0 && v.contains(k.1, k.2))
                .map(|(_, v)| (k.1 - v.cx).abs().max((k.2 - v.cz).abs()))
                .min()
        };
        let srv = &self.srv;
        let saved = |k: chunk_send::Key| {
            srv.level(k.0)
                .is_some_and(|l| l.s.blk(k.1 * 16, MINY, k.2 * 16).is_some())
        };
        let ready = self.loader.tick(self.now, need, saved);
        for k in ready {
            for c in self.clients.iter_mut() {
                if c.joined && c.dim == k.0 && c.tview.is_some_and(|v| v.contains(k.1, k.2)) {
                    c.sender.mark_pending((k.1, k.2));
                }
            }
        }
        for ci in 0..self.clients.len() {
            if !self.clients[ci].joined {
                continue;
            }
            let Some(v) = self.clients[ci].tview else {
                continue;
            };
            let Some(list) = self.clients[ci].sender.next_batch((v.cx, v.cz)) else {
                continue;
            };
            self.stats.batches += 1;
            self.send(
                ci,
                &Packet::PlayC(play_c::Packet::ChunkBatchStart(play_c::ChunkBatchStart {})),
            );
            let mut n = 0;
            for k in list {
                if self.send_chunk(ci, k) {
                    n += 1;
                }
            }
            self.send(
                ci,
                &Packet::PlayC(play_c::Packet::ChunkBatchFinished(
                    play_c::ChunkBatchFinished { batch_size: n },
                )),
            );
        }
    }

    /// One chunk to the client (ClientboundLevelChunkWithLightPacket); serve generates it first if it has not (a chunk the loader made
    /// FULL beyond serve's own generation radius). False when serve has no such chunk.
    fn send_chunk(&mut self, ci: usize, k: (i32, i32)) -> bool {
        let dim = self.clients[ci].dim;
        let data = match self.cols.get(&(dim, k.0, k.1)) {
            Some(Some(d)) => Some(d.clone()),
            _ => {
                let lv = self.srv.level(dim).unwrap_or(&self.srv);
                let mut d = column(lv, k.0, k.1, self.state_bits, &self.cap.biomes).map(Rc::new);
                if d.is_none() {
                    self.srv.with_level(dim, |s| s.gen_chunks(&[k]));
                    let lv = self.srv.level(dim).unwrap_or(&self.srv);
                    d = column(lv, k.0, k.1, self.state_bits, &self.cap.biomes).map(Rc::new);
                }
                if d.is_some() {
                    self.cols.insert((dim, k.0, k.1), d.clone());
                }
                d
            }
        };
        let Some(data) = data else { return false };
        // the captured chunk's heightmaps; nothing else of it (its data and light are not cloned only to be replaced)
        let m = play_c::MapChunk {
            x: k.0,
            z: k.1,
            heightmaps: self.cap.chunk.heightmaps.clone(),
            chunk_data: data.as_ref().clone(),
            block_entities: Vec::new(),
            sky_light_mask: Vec::new(),
            block_light_mask: Vec::new(),
            empty_sky_light_mask: Vec::new(),
            empty_block_light_mask: Vec::new(),
            sky_light: Vec::new(),
            block_light: Vec::new(),
        };
        self.stats.chunks += 1;
        self.clients[ci].sent.insert(k);
        self.send(ci, &Packet::PlayC(play_c::Packet::MapChunk(m)));
        true
    }

    /// An answer of serve: its block changes to every client that has the chunk, its packets to their players in order (server.js `deliver`).
    pub fn deliver(&mut self, a: &J) {
        let main = self.srv.dims.dim;
        self.deliver_changes(main, a.get("changes"));
        // the other levels' changes (serve's dims.rs), to the clients in each
        for d in a.get("dims").arr() {
            self.deliver_changes(d.at(0).i() as u8, d.at(1));
        }
        let out = a.get("out").arr();
        // the first joined client of each name (what `position` finds), when the answer has enough packets to pay for the index; a
        // client kicked meanwhile falls back to the scan (no client joins during a delivery)
        let ix: Option<FxMap<String, usize>> = (out.len() >= 16).then(|| {
            let mut m = FxMap::default();
            for (ci, c) in self.clients.iter().enumerate() {
                if c.joined {
                    m.entry(c.name.clone()).or_insert(ci);
                }
            }
            m
        });
        // unit E5: the last shaped and encoded packet; the copies serve makes for each watcher reuse it (equal to the bit)
        let mut last: Last = None;
        for o in out {
            let (to, name, params) = (o.at(0).s(), o.at(1).s(), o.at(2));
            let scan = |cs: &[Client]| cs.iter().position(|c| c.joined && c.name == to);
            let found = match &ix {
                Some(m) => match m.get(to) {
                    Some(&ci) if self.clients[ci].joined => Some(ci),
                    Some(_) => scan(&self.clients),
                    None => None,
                },
                None => scan(&self.clients),
            };
            let Some(ci) = found else {
                continue;
            };
            // a respawn: the view from scratch. PlayerList.respawn removes the old player (ChunkMap.removeEntity -> updatePlayerStatus(false):
            // its view EMPTY; PlayerChunkSender.dropChunk sends no forget packet, the old player is not alive) and adds the new one
            // (addRespawnedPlayer -> ChunkMap.addEntity -> updatePlayerStatus(true): the cache centre, every chunk in view pending again), so a
            // respawn in the same level sends the whole view again too (unit h-respawn); into another level the client starts it empty
            if name == "respawn" {
                if !params.get("dimension").is_null() {
                    self.clients[ci].dim = match params.get("dimension").s() {
                        "minecraft:the_nether" => 1,
                        "minecraft:the_end" => 2,
                        _ => 0,
                    };
                }
                self.clients[ci].sent.clear();
                self.clients[ci].sender.clear_pending();
                self.clients[ci].tview = None;
            }
            self.deliver_one(ci, name, params, &mut last);
            // PlayerList.respawn (a new LocalPlayer after a death or a change of level) ends with sendPlayerPermissionLevel
            if self.human.on && name == "respawn" {
                self.send_permission_level(ci);
            }
        }
    }

    /// PlayerList.sendPlayerPermissionLevel: ClientboundEntityEventPacket 24 + the player's level (ops list, unit h-op), for a person's client
    /// only (the bots' streams stay as they are). The command tree that vanilla sends with it is not modelled (docs/proposed/sim-real/unit-human.md).
    fn send_permission_level(&mut self, ci: usize) {
        let Some(pi) = self.srv.pidx(&self.clients[ci].name) else {
            return;
        };
        let e = play_c::EntityStatus {
            entity_id: self.srv.players[pi].eid,
            entity_status: Server::perm_event(self.srv.op_level(&self.clients[ci].name)),
        };
        self.send(ci, &Packet::PlayC(play_c::Packet::EntityStatus(e)));
    }

    /// The block changes of one level to the clients in it that have the chunk.
    fn deliver_changes(&mut self, dim: u8, changes: &J) {
        for c in changes.arr() {
            let (x, y, z, s) = (
                c.at(0).i() as i32,
                c.at(1).i() as i32,
                c.at(2).i() as i32,
                c.at(3).f(),
            );
            let k = (x >> 4, z >> 4);
            self.cols.remove(&(dim, k.0, k.1));
            let p = obj(vec![
                (
                    "location",
                    obj(vec![
                        ("x", num(x.into())),
                        ("y", num(y.into())),
                        ("z", num(z.into())),
                    ]),
                ),
                ("type", num(s)),
            ]);
            // unit E5: encoded once for the clients that have the chunk
            let mut enc: Option<(Packet, Vec<u8>)> = None;
            for ci in 0..self.clients.len() {
                if self.clients[ci].dim == dim && self.clients[ci].sent.contains(&k) {
                    if enc.is_none() {
                        match V767::from_json(State::Play, Dir::ToClient, "block_change", &p) {
                            Ok(pk) => {
                                let b = body(&pk);
                                enc = Some((pk, b));
                            }
                            Err(e) => {
                                self.log_once(format!("block_change: does not encode: {}", e.0));
                                continue;
                            }
                        }
                    }
                    if let Some((pk, b)) = &enc {
                        self.send_enc(ci, pk, b);
                    }
                }
            }
        }
    }

    /// One packet of serve to its client.
    fn deliver_one<'a>(&mut self, ci: usize, name: &'a str, params: &'a J, last: &mut Last<'a>) {
        if name == "position" {
            self.clients[ci].pos = [
                params.get("x").f(),
                params.get("y").f(),
                params.get("z").f(),
            ];
            self.update_tracking(ci);
        }
        // ServerGamePacketListenerImpl.disconnect: the reason, then the connection closed (serve has already dropped the player)
        if name == "kick" {
            let reason = obj(vec![("reason", text(params.get("translate").s()))]);
            self.send_json(ci, "kick_disconnect", &reason);
            self.clients[ci].joined = false;
            self.clients[ci].peer.close();
            return;
        }
        if let Some((n, j, p, b)) = last.as_ref() {
            if *n == name && same_bits(j, params) {
                self.send_enc(ci, p, b);
                return;
            }
        }
        let (pname, shaped) = self.shape(name, params);
        match V767::from_json(State::Play, Dir::ToClient, pname, &shaped) {
            Ok(p) => {
                let b = body(&p);
                self.send_enc(ci, &p, &b);
                *last = Some((name, params, p, b));
            }
            Err(e) => {
                self.log_once(format!("{pname}: does not encode: {}", e.0));
                *last = None;
            }
        }
    }

    /// serve's packet params -> the protocol's shapes (server.js `shape`).
    fn shape(&self, name: &str, a: &J) -> (&'static str, Json) {
        Shaper {
            reg: &self.reg,
            login: &self.cap.login,
            item_type: self.item_type,
            falling_type: self.falling_type,
            player_type: self.player_type,
        }
        .shape(name, a)
    }
}

/// What the translation of serve's packets reads from the front end: the registry, the captured login (respawn's world state) and the
/// entity type ids of items, falling blocks and players.
struct Shaper<'a> {
    reg: &'a Registry,
    login: &'a play_c::Login,
    item_type: i32,
    falling_type: i32,
    player_type: i32,
}

impl Shaper<'_> {
    /// serve's packet params -> the protocol's shapes (server.js `shape`): items with components, menu ids, text components, entities.
    fn shape(&self, name: &str, a: &J) -> (&'static str, Json) {
        let reg = self.reg;
        let base = || to_json(a);
        let with = |mut o: Json, kv: Vec<(&str, Json)>| {
            if let Json::Obj(v) = &mut o {
                for (k, x) in kv {
                    v.retain(|(n, _)| n != k);
                    v.push((k.to_string(), x));
                }
            }
            o
        };
        match name {
            "window_items" => (
                "window_items",
                with(
                    base(),
                    vec![
                        (
                            "items",
                            Json::Arr(
                                a.get("items")
                                    .arr()
                                    .iter()
                                    .map(|i| to_notch(reg, i))
                                    .collect(),
                            ),
                        ),
                        ("carriedItem", to_notch(reg, a.get("carriedItem"))),
                    ],
                ),
            ),
            // the window id is one byte on the wire (ClientboundContainerSetSlotPacket writeByte): the carried item's -1 goes out as 0xff, as a
            // real server's does (B4, TASK-20261208-094: the codec's u8 refused -1 and the packet was dropped, so the client kept an old state id)
            "set_slot" => (
                "set_slot",
                with(
                    base(),
                    vec![
                        ("item", to_notch(reg, a.get("item"))),
                        (
                            "windowId",
                            num(f64::from((a.get("windowId").f() as i64 & 0xff) as u8)),
                        ),
                    ],
                ),
            ),
            "open_window" => {
                let menu = a.get("inventoryType").s();
                (
                    "open_window",
                    obj(vec![
                        ("windowId", num(a.get("windowId").f())),
                        (
                            "inventoryType",
                            num(MENUS
                                .iter()
                                .position(|m| *m == menu)
                                .map_or(-1.0, |i| i as f64)),
                        ),
                        ("windowTitle", window_title(a.get("windowTitle").s())),
                    ]),
                )
            }
            // ServerEntity.sendPairingData: the equipment slots (ClientboundSetEquipmentPacket) and the syncable attributes
            "entity_equipment" => ("entity_equipment", equipment_json(reg, a)),
            "merchant_offers" => ("trade_list", trade_list_json(reg, a)),
            "entity_attributes" => ("entity_update_attributes", base()),
            // ClientboundBossEventPacket: the title as a component (anonymous NBT), the rest as serve has it
            "boss_bar" => {
                let o = base();
                if a.get("title").is_null() {
                    ("boss_bar", o)
                } else {
                    (
                        "boss_bar",
                        with(o, vec![("title", component_nbt(a.get("title")))]),
                    )
                }
            }
            // ClientboundSoundPacket: the event by name as a direct holder (or its registry id), the position as (int) (x * 8.0)
            "sound_effect" => {
                let snd = a.get("sound");
                let sound = match snd {
                    J::Num(n) => obj(vec![("soundId", num(*n))]),
                    // a built-in sound is the registry holder (index + 1 on the wire, as vanilla's wrapAsHolder); an unknown name stays inline
                    _ => match forgeaip_sim::sounds::sound_id(snd.s()) {
                        Some(id) => obj(vec![("soundId", num(id as f64))]),
                        None => obj(vec![(
                            "data",
                            obj(vec![(
                                "soundName",
                                Json::Str(format!(
                                    "minecraft:{}",
                                    snd.s().trim_start_matches("minecraft:")
                                )),
                            )]),
                        )]),
                    },
                };
                let fixed = |k: &str| num((a.get(k).f() * 8.0) as i32 as f64);
                (
                    "sound_effect",
                    with(
                        base(),
                        vec![
                            ("sound", sound),
                            ("x", fixed("x")),
                            ("y", fixed("y")),
                            ("z", fixed("z")),
                        ],
                    ),
                )
            }
            "system_chat" => (
                "system_chat",
                obj(vec![
                    ("content", text(a.get("translate").s())),
                    ("isActionBar", Json::Bool(a.get("isActionBar").b())),
                ]),
            ),
            "respawn" => {
                let mut ws =
                    V767::to_json(&Packet::PlayC(play_c::Packet::Login(self.login.clone())))
                        .get("worldState")
                        .clone();
                let gm = GAMEMODES
                    .get(a.get("gamemode").i() as usize)
                    .copied()
                    .unwrap_or("survival");
                if let Json::Obj(v) = &mut ws {
                    v.retain(|(k, _)| k != "gamemode" && k != "death");
                    v.push(("gamemode".into(), Json::Str(gm.into())));
                    // a level of serve's dims.rs: its key, its dimension type id, the portal cooldown
                    if !a.get("dimension").is_null() {
                        v.retain(|(k, _)| k != "name" && k != "dimension" && k != "portalCooldown");
                        v.push(("dimension".into(), num(a.get("dimensionType").f())));
                        v.push(("name".into(), Json::Str(a.get("dimension").s().into())));
                        v.push(("portalCooldown".into(), num(a.get("portalCooldown").f())));
                    }
                }
                let keep = a.get("copyMetadata").f();
                (
                    "respawn",
                    obj(vec![("worldState", ws), ("copyMetadata", num(keep))]),
                )
            }
            "spawn_entity" => (
                "spawn_entity",
                with(
                    {
                        let mut o = base();
                        if let Json::Obj(v) = &mut o {
                            v.retain(|(k, _)| k != "falling");
                        }
                        o
                    },
                    vec![
                        ("objectUUID", Json::Str(entity_uuid(a.get("entityId").i()))),
                        // a falling block (serve/falling.rs): its type and the block state as the data
                        (
                            "type",
                            num(if a.get("falling").is_null() {
                                self.item_type
                            } else {
                                self.falling_type
                            }
                            .into()),
                        ),
                        ("pitch", num(0.0)),
                        ("yaw", num(0.0)),
                        ("headPitch", num(0.0)),
                        (
                            "objectData",
                            num(if a.get("falling").is_null() {
                                0.0
                            } else {
                                a.get("falling").f()
                            }),
                        ),
                    ],
                ),
            ),
            // serve/mob/track.rs: a mob, an arrow or a primed TNT (ClientboundAddEntityPacket with its type by name)
            "mob_spawn" => (
                "spawn_entity",
                obj(vec![
                    ("entityId", num(a.get("entityId").f())),
                    ("objectUUID", Json::Str(entity_uuid(a.get("entityId").i()))),
                    (
                        "type",
                        num(reg.entity_id(a.get("type").s()).map_or(0.0, |v| v as f64)),
                    ),
                    ("x", num(a.get("x").f())),
                    ("y", num(a.get("y").f())),
                    ("z", num(a.get("z").f())),
                    ("pitch", num(a.get("pitch").f())),
                    ("yaw", num(a.get("yaw").f())),
                    ("headPitch", num(a.get("headPitch").f())),
                    ("objectData", num(a.get("data").f())),
                    ("velocity", to_json(a.get("velocity"))),
                ]),
            ),
            // the entity data as [index, type, value] (SynchedEntityData.DataValue)
            "mob_meta" => (
                "entity_metadata",
                obj(vec![
                    ("entityId", num(a.get("entityId").f())),
                    (
                        "metadata",
                        Json::Arr(
                            a.get("metadata")
                                .arr()
                                .iter()
                                .map(|e| {
                                    obj(vec![
                                        ("key", num(e.at(0).f())),
                                        ("type", Json::Str(e.at(1).s().into())),
                                        ("value", meta_value(e.at(1).s(), e.at(2))),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
            ),
            // ClientboundExplodePacket: the particles and the sound are vanilla's defaults (Explosion: GENERIC_EXPLODE, by its registry index)
            "explosion" => (
                "explosion",
                with(
                    base(),
                    vec![
                        (
                            "small_explosion_particle",
                            obj(vec![("type", Json::Str("explosion".into()))]),
                        ),
                        (
                            "large_explosion_particle",
                            obj(vec![("type", Json::Str("explosion_emitter".into()))]),
                        ),
                        (
                            "sound",
                            obj(vec![(
                                "soundId",
                                num(forgeaip_sim::sounds::sound_id("entity.generic.explode")
                                    .unwrap_or(-1) as f64),
                            )]),
                        ),
                    ],
                ),
            ),
            "entity_metadata" => (
                "entity_metadata",
                obj(vec![
                    ("entityId", num(a.get("entityId").f())),
                    (
                        "metadata",
                        Json::Arr(vec![obj(vec![
                            ("key", num(ITEM_META as f64)),
                            ("type", Json::Str("item_stack".into())),
                            ("value", to_notch(reg, a.get("item"))),
                        ])]),
                    ),
                ]),
            ),
            "spawn_player" => (
                "spawn_entity",
                obj(vec![
                    ("entityId", num(a.get("entityId").f())),
                    ("objectUUID", Json::Str(player_uuid(a.get("name").s()))),
                    ("type", num(self.player_type.into())),
                    ("x", num(a.get("x").f())),
                    ("y", num(a.get("y").f())),
                    ("z", num(a.get("z").f())),
                    ("pitch", num(a.get("pitch").f())),
                    ("yaw", num(a.get("yaw").f())),
                    ("headPitch", num(a.get("yaw").f())),
                    ("objectData", num(0.0)),
                    (
                        "velocity",
                        obj(vec![("x", num(0.0)), ("y", num(0.0)), ("z", num(0.0))]),
                    ),
                ]),
            ),
            // Entity.DATA_SHARED_FLAGS_ID bit 1 (crouching) and DATA_POSE (5 = CROUCHING)
            "player_meta" => {
                let s = a.get("sneak").b();
                (
                    "entity_metadata",
                    obj(vec![
                        ("entityId", num(a.get("entityId").f())),
                        (
                            "metadata",
                            Json::Arr(vec![
                                obj(vec![
                                    ("key", num(0.0)),
                                    ("type", Json::Str("byte".into())),
                                    ("value", num(if s { 2.0 } else { 0.0 })),
                                ]),
                                obj(vec![
                                    ("key", num(6.0)),
                                    ("type", Json::Str("pose".into())),
                                    ("value", num(if s { 5.0 } else { 0.0 })),
                                ]),
                            ]),
                        ),
                    ]),
                )
            }
            "player_info" => {
                let data = a
                    .get("players")
                    .arr()
                    .iter()
                    .map(|q| {
                        obj(vec![
                            ("uuid", Json::Str(player_uuid(q.get("name").s()))),
                            (
                                "player",
                                obj(vec![
                                    ("name", Json::Str(q.get("name").s().into())),
                                    ("properties", Json::Arr(vec![])),
                                ]),
                            ),
                            ("gamemode", num(q.get("gamemode").f())),
                            ("listed", num(1.0)),
                            ("latency", num(0.0)),
                        ])
                    })
                    .collect();
                let action = obj(vec![
                    ("add_player", Json::Bool(true)),
                    ("initialize_chat", Json::Bool(false)),
                    ("update_game_mode", Json::Bool(true)),
                    ("update_listed", Json::Bool(true)),
                    ("update_latency", Json::Bool(true)),
                    ("update_display_name", Json::Bool(false)),
                ]);
                (
                    "player_info",
                    obj(vec![("action", action), ("data", Json::Arr(data))]),
                )
            }
            "player_remove" => (
                "player_remove",
                obj(vec![(
                    "players",
                    Json::Arr(vec![Json::Str(player_uuid(a.get("name").s()))]),
                )]),
            ),
            other => (static_name(other), base()),
        }
    }
}

/// The packet names serve sends as they are (a closed list: an unknown one is not sent).
fn static_name(n: &str) -> &'static str {
    const NAMES: [&str; 34] = [
        "bundle_delimiter",
        "animation",
        "attach_entity",
        "block_break_animation",
        "entity_effect",
        "remove_entity_effect",
        "spawn_entity_experience_orb",
        "open_horse_window",
        "damage_event",
        "acknowledge_player_digging",
        "block_change",
        "close_window",
        "craft_progress_bar",
        "difficulty",
        "entity_status",
        "held_item_slot",
        "position",
        "spawn_position",
        "update_health",
        "update_time",
        "game_state_change",
        "abilities",
        "entity_destroy",
        "entity_head_rotation",
        "entity_teleport",
        "entity_move_look",
        "rel_entity_move",
        "entity_look",
        "entity_velocity",
        "collect",
        "experience",
        "world_event",
        "set_passengers",
        "vehicle_move",
    ];
    NAMES
        .iter()
        .find(|x| **x == n)
        .copied()
        .unwrap_or("unknown_packet")
}

/// Every packet name tools/sim's serve sends to players (`Server.send`, `to_watchers`, `to_all` and the tracking lists); `kick` is the
/// disconnect (handled in [`Front::deliver`]), the others go through [`Shaper::shape`].
pub const SERVE_PACKETS: [&str; 54] = [
    "abilities",
    "acknowledge_player_digging",
    "animation",
    "attach_entity",
    "block_break_animation",
    "block_change",
    "boss_bar",
    "bundle_delimiter",
    "close_window",
    "collect",
    "craft_progress_bar",
    "damage_event",
    "difficulty",
    "entity_attributes",
    "entity_destroy",
    "entity_effect",
    "entity_equipment",
    "entity_head_rotation",
    "entity_look",
    "entity_metadata",
    "entity_move_look",
    "entity_status",
    "entity_teleport",
    "entity_velocity",
    "experience",
    "explosion",
    "game_state_change",
    "held_item_slot",
    "kick",
    "merchant_offers",
    "mob_meta",
    "mob_spawn",
    "open_horse_window",
    "open_window",
    "player_info",
    "player_meta",
    "player_remove",
    "position",
    "rel_entity_move",
    "remove_entity_effect",
    "respawn",
    "set_passengers",
    "set_slot",
    "sound_effect",
    "spawn_entity",
    "spawn_entity_experience_orb",
    "spawn_player",
    "spawn_position",
    "system_chat",
    "update_health",
    "update_time",
    "vehicle_move",
    "window_items",
    "world_event",
];

/// A text component as serve builds it (`{translate, with, extra, text}`, strings, numbers) -> the anonymous NBT the 1.21.1 protocol
/// carries (ComponentSerialization over NbtOps): objects are compounds, a list of strings a string list, any other list a compound list
/// (a bare string in it as `{text}`).
fn component_nbt(j: &J) -> Json {
    let mut t = component_tag(j);
    if let Json::Obj(v) = &mut t {
        v.push(("name".into(), Json::Str(String::new())));
    }
    t
}
fn tag(ty: &str, v: Json) -> Json {
    obj(vec![("type", Json::Str(ty.into())), ("value", v)])
}
fn component_tag(j: &J) -> Json {
    let p = component_payload(j);
    tag(component_type(j), p)
}
fn component_type(j: &J) -> &'static str {
    match j {
        J::Obj(_) => "compound",
        J::Arr(_) => "list",
        J::Bool(_) => "byte",
        J::Num(n) if n.fract() == 0.0 && n.abs() < 2.0e9 => "int",
        J::Num(_) => "double",
        _ => "string",
    }
}
fn component_payload(j: &J) -> Json {
    match j {
        J::Obj(o) => Json::Obj(
            o.iter()
                .filter(|(_, x)| !x.is_null())
                .map(|(k, x)| (k.clone(), component_tag(x)))
                .collect(),
        ),
        J::Arr(a) if a.iter().all(|x| matches!(x, J::Str(_))) => tag(
            "string",
            Json::Arr(a.iter().map(|x| Json::Str(x.s().into())).collect()),
        ),
        J::Arr(a) => tag(
            "compound",
            Json::Arr(
                a.iter()
                    .map(|x| match x {
                        J::Obj(_) => component_payload(x),
                        _ => obj(vec![("text", tag("string", Json::Str(x.s().into())))]),
                    })
                    .collect(),
            ),
        ),
        J::Bool(b) => num(if *b { 1.0 } else { 0.0 }),
        J::Num(n) => num(*n),
        J::Null => Json::Str(String::new()),
        J::Str(s) => Json::Str(s.clone()),
    }
}

/// An entity data value of serve (`[index, type, value]`) in the codec's shape: an optional unsigned int as id + 1 (0 = empty), a wolf
/// variant as its registry id, an optional UUID as the string (absent when empty; a bare number is an entity id).
fn meta_value(ty: &str, v: &J) -> Json {
    match ty {
        "optional_unsigned_int" => num(if v.is_null() { 0.0 } else { v.f() + 1.0 }),
        "wolf_variant" => obj(vec![("variantId", num(v.f()))]),
        "optional_uuid" => match v {
            J::Num(n) => Json::Str(entity_uuid(*n as i64)),
            _ => to_json(v),
        },
        _ => to_json(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Registry {
        Registry::vanilla()
    }

    /// An item with every component serve knows goes to a Slot the codec writes and back unchanged.
    #[test]
    fn items_round_trip_through_slots() {
        let reg = reg();
        let it = forgeaip_sim::json::parse(
            r#"{"id":"diamond_pickaxe","n":1,"ench":[["efficiency",5],["unbreaking",3]],"unb":true,"dmg":7}"#,
        )
        .unwrap();
        let s = to_notch(&reg, &it);
        // through the codec: a set_slot with it encodes and decodes
        let p = V767::from_json(
            State::Play,
            Dir::ToClient,
            "set_slot",
            &obj(vec![
                ("windowId", num(0.0)),
                ("stateId", num(1.0)),
                ("slot", num(36.0)),
                ("item", s.clone()),
            ]),
        )
        .unwrap();
        let b = body(&p);
        let mut r = Reader::new(&b);
        let id = r.varint().unwrap();
        let back = V767::decode(State::Play, Dir::ToClient, id, &b[r.pos()..]).unwrap();
        let j = V767::to_json(&back);
        let it2 = from_notch(&reg, j.get("item"));
        assert_eq!(it2.get("id").s(), "diamond_pickaxe");
        assert_eq!(it2.get("dmg").i(), 7);
        assert!(it2.get("unb").b());
        assert_eq!(it2.get("ench").arr().len(), 2);
        assert_eq!(it2.get("ench").at(0).at(0).s(), "efficiency");
        // a shulker box with contents
        let bx = forgeaip_sim::json::parse(
            r#"{"id":"red_shulker_box","n":1,"box":[[2,{"id":"cobblestone","n":40}]]}"#,
        )
        .unwrap();
        let back = from_notch(&reg, &to_notch(&reg, &bx));
        assert_eq!(back.get("box").at(0).at(0).i(), 2);
        assert_eq!(back.get("box").at(0).at(1).get("n").i(), 40);
        assert!(from_notch(&reg, &to_notch(&reg, &J::Null)).is_null());
    }

    /// serve's merchant_offers -> trade_list through the codec: the costs as ItemCost (base count), the second cost optional, an enchanted
    /// book's stored enchantments, the offer's counters and the villager's level and xp.
    #[test]
    fn merchant_offers_encode_as_trade_list() {
        let reg = reg();
        let a = forgeaip_sim::json::parse(
            r#"{"windowId":3,"offers":[{"a":{"id":"emerald","n":12},"b":{"id":"book","n":1},"result":{"id":"enchanted_book","n":1,"stored":[["mending",1]]},"out":false,"uses":2,"maxUses":12,"xp":1,"special":-5,"pm":0.2,"demand":4},{"a":{"id":"wheat","n":20},"b":null,"result":{"id":"emerald","n":1},"out":true,"uses":16,"maxUses":16,"xp":2,"special":0,"pm":0.05,"demand":0}],"level":2,"xp":15,"showProgress":true,"canRestock":true}"#,
        )
        .unwrap();
        let p = V767::from_json(
            State::Play,
            Dir::ToClient,
            "trade_list",
            &trade_list_json(&reg, &a),
        )
        .unwrap();
        let b = body(&p);
        let mut r = Reader::new(&b);
        let id = r.varint().unwrap();
        let back = V767::decode(State::Play, Dir::ToClient, id, &b[r.pos()..]).unwrap();
        let j = V767::to_json(&back);
        assert_eq!(j.get("windowId").int(), Some(3));
        assert_eq!(j.get("villagerLevel").int(), Some(2));
        assert_eq!(j.get("experience").int(), Some(15));
        let t = j.get("trades").items();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].get("inputItem1").get("itemCount").int(), Some(12));
        assert_eq!(t[0].get("inputItem2").get("itemCount").int(), Some(1));
        assert_eq!(t[0].get("specialPrice").int(), Some(-5));
        assert_eq!(t[0].get("demand").int(), Some(4));
        let book = from_notch(&reg, t[0].get("outputItem"));
        assert_eq!(book.get("stored").at(0).at(0).s(), "mending");
        assert!(t[1].get("inputItem2").absent());
        assert_eq!(t[1].get("tradeDisabled"), &Json::Bool(true));
    }

    /// Paletted containers: single values, indirect palettes and the direct width decode to the same cells in the bot's world decoder.
    #[test]
    fn packed_sections_decode_in_the_world_decoder() {
        for (bits, n) in [(4u32, 16u32), (5, 17), (8, 256)] {
            let mut out = Vec::new();
            pack(&mut out, (0..4096u32).map(|i| i % n), bits);
            let mut r = crate::world::decode::Reader::new(&out);
            let cnt = r.varint().unwrap() as usize;
            assert_eq!(cnt, 4096usize.div_ceil((64 / bits) as usize));
            let mut longs = Vec::new();
            for _ in 0..cnt {
                longs.push(r.i64().unwrap() as u64);
            }
            let per = (64 / bits) as usize;
            for i in [0usize, 1, 15, 16, 17, 4095] {
                let v = (longs[i / per] >> ((i % per) as u32 * bits)) & ((1 << bits) - 1);
                assert_eq!(v as u32, i as u32 % n);
            }
        }
    }

    /// Unit h-biome: a biome container (one value, a linear palette of 1..3 bits, the global palette at ceillog2(64) = 6 bits) decodes to the
    /// cells it was written from, in the bot's world decoder at the width Strategy.SECTION_BIOMES uses.
    #[test]
    fn biomeh_container_round_trips() {
        let w = crate::world::decode::Widths {
            state_bits: 15,
            biome_bits: 6,
        };
        for k in [1u32, 2, 3, 4, 8, 9, 20, 64] {
            let cells: Vec<u32> = (0..64).map(|i| (i * 7 + i / 5) % k * 3 % 64).collect();
            let want: std::collections::BTreeSet<u32> = cells.iter().copied().collect();
            let mut out = Vec::new();
            biome_container(&mut out, &cells, 64);
            let bits = out[0];
            let n = want.len();
            assert_eq!(
                bits,
                if n == 1 {
                    0
                } else if n <= 8 {
                    (32 - (n as u32 - 1).leading_zeros()) as u8
                } else {
                    6
                },
                "{n} values"
            );
            let c = crate::world::decode::biomes(&out, 1, w).unwrap();
            for (i, v) in cells.iter().enumerate() {
                assert_eq!(c[0].get(i as u32), Some(*v), "{n} values, cell {i}");
            }
        }
    }

    /// Unit h-biome: a chunk's packet carries its own quart grid numbered by the registry the client got (here a taiga cell at the front of
    /// serve's names but id 2 in the registry), cells without a grid go to plains.
    #[test]
    fn biomeh_column_carries_the_chunks_biomes() {
        use forgeaip_sim::tile::{Chunk, Section, Tile, SECS};
        let d = Rc::new(forgeaip_sim::data::Data::load());
        let chunks = (0..2)
            .map(|_| {
                Some(Chunk {
                    secs: (0..SECS).map(|_| Section::Uniform(0)).collect(),
                })
            })
            .collect();
        let tile = Rc::new(Tile {
            name: "t".into(),
            site: [8, 64, 8],
            cx0: 0,
            cz0: 0,
            w: 2,
            h: 1,
            chunks,
            extra: Default::default(),
        });
        let mut srv = Server::new(d.clone(), forgeaip_sim::sim::Sim::new(d, tile, 1));
        let reg: Vec<String> = ["badlands", "plains", "taiga"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        srv.ents.biomes.names = vec!["taiga".into(), "desert".into()];
        let mut grid = vec![[0u16; 64]; SECS];
        grid[8][5] = 1; // section 8, quart 5: desert, not in the registry: plains
        srv.ents.biomes.map.insert((0, 0), grid);
        let state_bits = 15;
        let w = crate::world::decode::Widths {
            state_bits,
            biome_bits: 2,
        };
        let cells = |cx: i32, sy: usize| {
            let data = column(&srv, cx, 0, state_bits, &reg).unwrap();
            let c = crate::world::decode::column(&data, SECS, w).unwrap();
            (0..64)
                .map(|i| c.biomes[sy].get(i).unwrap())
                .collect::<Vec<u32>>()
        };
        assert_eq!(cells(0, 0), vec![2; 64]);
        let s8 = cells(0, 8);
        assert_eq!((s8[5], s8[4], s8[6]), (1, 2, 2));
        assert_eq!(cells(1, 3), vec![1; 64]); // no grid: plains
    }

    /// serve's `windowTitle` is the one that reaches the client: a barrel and a dropper are not the chest and dispenser of their menus; a title the
    /// table does not know goes as plain text.
    #[test]
    fn window_titles_follow_serve() {
        assert_eq!(window_title("Barrel"), text("container.barrel"));
        assert_eq!(window_title("Dropper"), text("container.dropper"));
        assert_eq!(window_title("Large Chest"), text("container.chestDouble"));
        assert_ne!(window_title("Anvil"), text("container.chest"));
    }

    /// serve's equipment and attribute packets become the protocol's: the slots with their items, the attributes by name.
    #[test]
    fn pairing_packets_translate() {
        let reg = reg();
        let a = forgeaip_sim::json::parse(
            r#"{"entityId":5,"equipments":[{"slot":0,"item":{"id":"diamond_sword","n":1}},{"slot":4,"item":{"id":"iron_chestplate","n":1}}]}"#,
        )
        .unwrap();
        let p = equipment_json(&reg, &a);
        let pk = V767::from_json(State::Play, Dir::ToClient, "entity_equipment", &p).unwrap();
        let back = V767::to_json(&pk);
        assert_eq!(back.get("equipments").items().len(), 2);
        assert_eq!(back.get("equipments").items()[1].get("slot").int(), Some(4));
        let b = forgeaip_sim::json::parse(
            r#"{"entityId":5,"properties":[{"key":"generic.max_health","value":20,"modifiers":[{"uuid":"minecraft:creative_mode_block_range","amount":0.5,"operation":0}]}]}"#,
        )
        .unwrap();
        let pk = V767::from_json(
            State::Play,
            Dir::ToClient,
            "entity_update_attributes",
            &to_json(&b),
        )
        .unwrap();
        assert_eq!(
            V767::to_json(&pk).get("properties").items()[0]
                .get("key")
                .str(),
            Some("generic.max_health")
        );
    }

    /// One packet of each name serve sends, in serve's own JSON shape (the send sites in tools/sim/src/serve).
    fn serve_sample(name: &str) -> &'static str {
        match name {
            "abilities" => r#"{"flags":4,"flyingSpeed":0.05,"walkingSpeed":0.1}"#,
            "acknowledge_player_digging" => r#"{"sequenceId":3}"#,
            "animation" => r#"{"entityId":7,"animation":0}"#,
            "attach_entity" => r#"{"entityId":7,"vehicleId":0}"#,
            "block_break_animation" => {
                r#"{"entityId":7,"location":{"x":1,"y":64,"z":-3},"destroyStage":4}"#
            }
            "block_change" => r#"{"location":{"x":1,"y":64,"z":-3},"type":1}"#,
            "boss_bar" => {
                r#"{"entityUUID":"d7a90000000040008000000000000e0d","action":0,"title":{"translate":"event.minecraft.raid","extra":[{"text":" - "},{"translate":"event.minecraft.raid.raiders_remaining","with":["3"]}]},"health":0.5,"color":2,"dividers":2,"flags":0}"#
            }
            "bundle_delimiter" => "{}",
            "close_window" => r#"{"windowId":2}"#,
            "collect" => r#"{"collectedEntityId":9,"collectorEntityId":1,"pickupItemCount":1}"#,
            "craft_progress_bar" => r#"{"windowId":2,"property":0,"value":120}"#,
            "damage_event" => {
                r#"{"entityId":7,"sourceTypeId":3,"sourceCauseId":0,"sourceDirectId":0,"sourcePosition":{"x":1.5,"y":64,"z":2.5}}"#
            }
            "difficulty" => r#"{"difficulty":2,"difficultyLocked":false}"#,
            "entity_attributes" => {
                r#"{"entityId":7,"properties":[{"key":"generic.max_health","value":20,"modifiers":[]}]}"#
            }
            "entity_destroy" => r#"{"entityIds":[7,8]}"#,
            "entity_effect" => {
                r#"{"entityId":1,"effectId":18,"amplifier":0,"duration":200,"flags":6}"#
            }
            "entity_equipment" => {
                r#"{"entityId":7,"equipments":[{"slot":0,"item":{"id":"iron_sword","n":1}}]}"#
            }
            "entity_head_rotation" => r#"{"entityId":7,"headYaw":-12}"#,
            "entity_look" => r#"{"entityId":7,"yaw":10,"pitch":-3,"onGround":true}"#,
            "entity_metadata" => r#"{"entityId":9,"item":{"id":"cobblestone","n":3}}"#,
            "entity_move_look" => {
                r#"{"entityId":7,"dX":40,"dY":0,"dZ":-40,"yaw":10,"pitch":-3,"onGround":true}"#
            }
            "entity_status" => r#"{"entityId":7,"entityStatus":9}"#,
            "entity_teleport" => {
                r#"{"entityId":7,"x":1.5,"y":64,"z":2.5,"yaw":0,"pitch":0,"onGround":false}"#
            }
            "entity_velocity" => r#"{"entityId":7,"velocity":{"x":0,"y":-627,"z":80}}"#,
            "experience" => r#"{"experienceBar":0.25,"level":3,"totalExperience":30}"#,
            "explosion" => {
                r#"{"x":1.5,"y":64,"z":2.5,"radius":4,"affectedBlockOffsets":[],"playerMotionX":0.1,"playerMotionY":0.2,"playerMotionZ":0,"block_interaction_type":1}"#
            }
            "game_state_change" => r#"{"reason":"rain_level_change","gameMode":0.5}"#,
            "held_item_slot" => r#"{"slot":2}"#,
            "kick" => r#"{"translate":"multiplayer.disconnect.kicked"}"#,
            "merchant_offers" => {
                r#"{"windowId":3,"offers":[],"level":1,"xp":0,"showProgress":true,"canRestock":true}"#
            }
            "mob_meta" => {
                r#"{"entityId":7,"metadata":[[0,"byte",0],[1,"int",300],[6,"pose",0],[8,"float",1.5],[15,"boolean",true],[16,"direction",1],[17,"string","red"],[17,"long",12],[17,"block_pos",{"x":1,"y":2,"z":3}],[14,"optional_block_pos",null],[14,"optional_block_pos",{"x":1,"y":2,"z":3}],[18,"optional_uuid",null],[18,"optional_uuid","b50ad385829d3141a2167e7d7539ba7f"],[18,"optional_uuid",12],[18,"villager_data",{"villagerType":2,"villagerProfession":5,"level":1}],[22,"wolf_variant",3],[19,"cat_variant",1],[17,"frog_variant",0],[18,"optional_unsigned_int",null],[18,"optional_unsigned_int",5],[16,"optional_block_state",0],[17,"sniffer_state",0],[17,"armadillo_state",1]]}"#
            }
            "mob_spawn" => {
                r#"{"entityId":7,"type":"zombie","x":1.5,"y":64,"z":2.5,"pitch":0,"yaw":0,"headPitch":0,"data":0,"velocity":{"x":0,"y":0,"z":0}}"#
            }
            "open_horse_window" => r#"{"windowId":2,"nbSlots":15,"entityId":7}"#,
            "open_window" => {
                r#"{"windowId":2,"inventoryType":"generic_9x3","windowTitle":"Chest"}"#
            }
            "player_info" => r#"{"players":[{"name":"A","gamemode":0}]}"#,
            "player_meta" => r#"{"entityId":1,"sneak":true}"#,
            "player_remove" => r#"{"name":"A"}"#,
            "position" => r#"{"x":1.5,"y":64,"z":2.5,"yaw":0,"pitch":0,"flags":0,"teleportId":1}"#,
            "rel_entity_move" => r#"{"entityId":7,"dX":40,"dY":0,"dZ":-40,"onGround":true}"#,
            "remove_entity_effect" => r#"{"entityId":1,"effectId":18}"#,
            "respawn" => r#"{"gamemode":0}"#,
            "set_passengers" => r#"{"entityId":7,"passengers":[1]}"#,
            "set_slot" => r#"{"windowId":0,"stateId":4,"slot":36,"item":{"id":"stone","n":5}}"#,
            "sound_effect" => {
                r#"{"sound":"event.raid.horn","soundCategory":6,"x":12.75,"y":64,"z":-3.2,"volume":64,"pitch":1,"seed":-4962768465676381896}"#
            }
            "spawn_entity" => {
                r#"{"entityId":9,"x":1.5,"y":64,"z":2.5,"velocity":{"x":0,"y":0,"z":0}}"#
            }
            "spawn_entity_experience_orb" => r#"{"entityId":9,"x":1.5,"y":64,"z":2.5,"count":7}"#,
            "spawn_player" => {
                r#"{"entityId":1,"name":"A","x":1.5,"y":64,"z":2.5,"yaw":0,"pitch":0}"#
            }
            "spawn_position" => r#"{"location":{"x":1,"y":64,"z":2},"angle":0}"#,
            "system_chat" => r#"{"translate":"chat.type.text","text":"hi","isActionBar":false}"#,
            "update_health" => r#"{"health":20,"food":20,"foodSaturation":5}"#,
            "update_time" => r#"{"age":[0,120],"time":[0,6000]}"#,
            "vehicle_move" => r#"{"x":1.5,"y":64,"z":2.5,"yaw":0,"pitch":0}"#,
            "window_items" => {
                r#"{"windowId":0,"stateId":1,"items":[null,{"id":"stone","n":5}],"carriedItem":null}"#
            }
            "world_event" => {
                r#"{"effectId":1023,"location":{"x":1,"y":64,"z":2},"data":0,"global":true}"#
            }
            _ => "",
        }
    }

    /// The carried item's set_slot (window -1, serve's containers.rs sync_menu) encodes, as the byte 0xff a real server sends (B4, TASK-20261208-094):
    /// the codec's u8 refused -1 and the simulated client lost the packet and its state id.
    #[test]
    fn b4_set_slot_carried_window_minus_one_encodes() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        for (w, wire) in [(-1.0, 255u8), (0.0, 0), (3.0, 3)] {
            let a = forgeaip_sim::json::parse(&format!(
                r#"{{"windowId":{w},"stateId":7,"slot":-1,"item":{{"id":"stone","n":5}}}}"#
            ))
            .unwrap();
            let (pname, params) = sh.shape("set_slot", &a);
            let p = V767::from_json(State::Play, Dir::ToClient, pname, &params)
                .unwrap_or_else(|e| panic!("set_slot {w}: {} {params}", e.0));
            let Packet::PlayC(play_c::Packet::SetSlot(s)) = p else {
                panic!("not a set_slot: {p:?}")
            };
            assert_eq!((s.window_id, s.state_id, s.slot), (wire, 7, -1));
        }
    }

    /// A respawn into another level (serve's dims.rs) carries the level's key, its dimension type id, the cooldown and the data kept.
    #[test]
    fn u16fam_respawn_into_another_level_encodes() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        let a = forgeaip_sim::json::parse(
            r#"{"gamemode":0,"dimension":"minecraft:the_nether","dimensionType":3,"copyMetadata":3,"portalCooldown":10}"#,
        )
        .unwrap();
        let (pname, params) = sh.shape("respawn", &a);
        let p = V767::from_json(State::Play, Dir::ToClient, pname, &params)
            .unwrap_or_else(|e| panic!("respawn: {} {params}", e.0));
        let Packet::PlayC(play_c::Packet::Respawn(r)) = p else {
            panic!("not a respawn")
        };
        assert_eq!(r.world_state.name, "minecraft:the_nether");
        assert_eq!(r.world_state.dimension, 3);
        assert_eq!(r.world_state.portal_cooldown, 10);
        assert_eq!(r.copy_metadata, 3);
    }

    /// Every packet serve sends to players encodes as a 1.21.1 packet (the front end's `bad` stays 0): boss bars of raids, withers and the
    /// dragon, sounds, effects, experience orbs, the lead link, the horse menu and every entity data type serve uses.
    #[test]
    fn u15fam_every_serve_packet_encodes() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        for name in SERVE_PACKETS {
            let a = forgeaip_sim::json::parse(serve_sample(name))
                .unwrap_or_else(|e| panic!("{name}: sample {e:?}"));
            let (pname, params) = if name == "kick" {
                (
                    "kick_disconnect",
                    obj(vec![("reason", text(a.get("translate").s()))]),
                )
            } else {
                sh.shape(name, &a)
            };
            let p = V767::from_json(State::Play, Dir::ToClient, pname, &params)
                .unwrap_or_else(|e| panic!("{name} -> {pname}: {} {params}", e.0));
            let b = body(&p);
            let mut r = Reader::new(&b);
            let id = r.varint().unwrap();
            V767::decode(State::Play, Dir::ToClient, id, &b[r.pos()..])
                .unwrap_or_else(|e| panic!("{name}: does not decode back: {}", e.0));
        }
        assert_eq!(static_name("no_such_packet"), "unknown_packet");
    }

    /// A raid's boss bar title (translate with an extra list holding a `with` argument) reaches the client as its text; a progress update
    /// carries no title.
    #[test]
    fn u15fam_boss_bar_title_is_a_component() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        let a = forgeaip_sim::json::parse(serve_sample("boss_bar")).unwrap();
        let (n, j) = sh.shape("boss_bar", &a);
        let p = V767::from_json(State::Play, Dir::ToClient, n, &j).unwrap();
        let Packet::PlayC(play_c::Packet::BossBar(b)) = p else {
            panic!("not a boss bar")
        };
        let t = b.title.map(|t| t.text()).unwrap_or_default();
        assert!(t.contains("event.minecraft.raid"), "{t}");
        assert_eq!(b.color, Some(2));
        let u = forgeaip_sim::json::parse(
            r#"{"entityUUID":"d7a90000000040008000000000000e0d","action":2,"health":0.25}"#,
        )
        .unwrap();
        let (n, j) = sh.shape("boss_bar", &u);
        let p = V767::from_json(State::Play, Dir::ToClient, n, &j).unwrap();
        let Packet::PlayC(play_c::Packet::BossBar(b)) = p else {
            panic!("not a boss bar")
        };
        assert_eq!(b.health, Some(0.25));
        assert!(b.title.is_none());
    }

    /// ClientboundSoundPacket's fixed-point position ((int) (x * 8.0), truncation towards zero) and the event as a named holder.
    #[test]
    fn u15fam_sound_positions_are_fixed_point() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        let a = forgeaip_sim::json::parse(serve_sample("sound_effect")).unwrap();
        let (_, j) = sh.shape("sound_effect", &a);
        assert_eq!(j.get("x").int(), Some(102));
        assert_eq!(j.get("z").int(), Some(-25));
        // a built-in sound is its registry holder (event.raid.horn = 1152 in vanilla's own order), not an inline event
        assert_eq!(j.get("sound").get("soundId").int(), Some(1152));
    }

    /// Unit h-sound: the wire holds registry index + 1 for the sound of a ClientboundSoundPacket and of a ClientboundExplodePacket
    /// (entity.generic.explode = 576, block.chest.open = 302), so a vanilla client plays the right file.
    #[test]
    fn soundh_wire_holds_the_registry_index_plus_one() {
        let reg = reg();
        let login = play_c::Login::default();
        let sh = Shaper {
            reg: &reg,
            login: &login,
            item_type: 1,
            falling_type: 2,
            player_type: 3,
        };
        let a = forgeaip_sim::json::parse(
            r#"{"sound":"block.chest.open","soundCategory":4,"x":1.5,"y":64.5,"z":0.5,"volume":0.5,"pitch":0.95,"seed":7}"#,
        )
        .unwrap();
        let (n, j) = sh.shape("sound_effect", &a);
        let p = V767::from_json(State::Play, Dir::ToClient, n, &j).unwrap();
        let mut bytes = Vec::new();
        V767::write(&p, &mut bytes);
        assert_eq!(&bytes[0..2], &[0xaf, 0x02], "varint 303");
        let e = forgeaip_sim::json::parse(
            r#"{"x":1,"y":2,"z":3,"radius":3,"affectedBlockOffsets":[],"playerMotionX":0,"playerMotionY":0,"playerMotionZ":0,"block_interaction_type":1}"#,
        )
        .unwrap();
        let (_, j) = sh.shape("explosion", &e);
        assert_eq!(j.get("sound").get("soundId").int(), Some(576));
    }

    /// Entity data values: an optional unsigned int as id + 1 (0 empty), the wolf variant as a registry holder id, an optional UUID as
    /// the string serve sends.
    #[test]
    fn u15fam_entity_data_values() {
        assert_eq!(meta_value("optional_unsigned_int", &J::Null).int(), Some(0));
        assert_eq!(
            meta_value("optional_unsigned_int", &J::n(4.0)).int(),
            Some(5)
        );
        assert_eq!(
            meta_value("wolf_variant", &J::n(3.0))
                .get("variantId")
                .int(),
            Some(3)
        );
        assert!(meta_value("optional_uuid", &J::Null).absent());
        assert_eq!(
            meta_value("optional_uuid", &J::st("b50ad385829d3141a2167e7d7539ba7f"))
                .uuid()
                .ok(),
            Some(0xb50ad385829d3141a2167e7d7539ba7f)
        );
    }

    #[test]
    fn uuids_offline_players_and_js_items() {
        assert_eq!(player_uuid("Notch"), "b50ad385-829d-3141-a216-7e7d7539ba7f");
        assert_eq!(entity_uuid(7), "00000000-0000-4000-8000-000000000007");
    }
}
