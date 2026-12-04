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

use crate::data::Registry;
use crate::net::mem::{Listener, Peer};
use crate::proto::codec::{Reader, Wr};
use crate::proto::json::Json;
use crate::proto::v767::{conf_c, logi_c, play_c, Packet, V767};
use crate::proto::{Dir, Protocol, State};
use forgeaip_sim::json::J;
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

impl Capture {
    /// Reads a capture file (only its `in` packets: registry_data, tags, feature_flags in configuration order; the first login and map_chunk).
    pub fn load(path: &str) -> Result<Capture, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("capture {path}: {e}"))?;
        Capture::parse(&text).map_err(|e| format!("capture {path}: {e}"))
    }
    pub fn parse(text: &str) -> Result<Capture, String> {
        let (mut config, mut login, mut chunk, mut tags) = (Vec::new(), None, None, None);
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
                "registry_data" | "feature_flags" => config.push(body(&pk(State::Configuration)?)),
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
/// paletted containers as vanilla writes them (single value, indirect 4..8 bits, direct at the registry's width); biomes all 0 as the
/// JS front end's prismarine-chunk sends them. None when serve has no such chunk.
fn column(srv: &Server, cx: i32, cz: i32, state_bits: u32) -> Option<Vec<u8>> {
    srv.s.blk(cx * 16, MINY, cz * 16)?;
    let mut out = Vec::with_capacity(16 * 1024);
    let mut cells = vec![0u32; 4096];
    for sy in 0..HEIGHT / 16 {
        let y0 = MINY + sy * 16;
        let mut solid = 0i16;
        let mut pal: Vec<u32> = Vec::new();
        let mut ix: HashMap<u32, u32> = HashMap::new();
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
        // biomes: one value (0)
        out.push(0);
        out.w_varint(0);
        out.w_varint(0);
    }
    Some(out)
}

/// 4096 values packed into longs without spanning (1.16+), the long count first.
fn pack(out: &mut Vec<u8>, vals: impl Iterator<Item = u32>, bits: u32) {
    let per = (64 / bits) as usize;
    let n = 4096usize.div_ceil(per);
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

/// One client connection and its player.
struct Client {
    peer: Peer,
    state: State,
    name: String,
    pos: [f64; 3],
    sent: HashSet<(i32, i32)>,
    joined: bool,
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
    /// client packets that did not decode, serve packets that did not encode (both logged once each kind)
    pub bad: u64,
}

pub struct Front {
    pub srv: Server,
    cap: Capture,
    listener: Listener,
    clients: Vec<Client>,
    cols: HashMap<(i32, i32), Option<Rc<Vec<u8>>>>,
    reg: Arc<Registry>,
    view: i32,
    state_bits: u32,
    item_type: i32,
    falling_type: i32,
    player_type: i32,
    pub stats: Stats,
    logged: HashSet<String>,
    /// the tick the driver is in (for the outbound hashes)
    pub now: u64,
    /// keep a hash of every client's outbound packet stream (the determinism check)
    pub hash: bool,
    hashes: BTreeMap<String, (u64, u64)>,
    /// SIM_TRACE=1: every packet's name both ways to stderr (diagnosis)
    trace: bool,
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
        let view = std::env::var("SIM_VIEW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4)
            .clamp(1, 16);
        Front {
            srv,
            cap,
            listener,
            clients: Vec::new(),
            cols: HashMap::new(),
            reg,
            view,
            state_bits,
            item_type,
            falling_type,
            player_type,
            stats: Stats::default(),
            logged: HashSet::new(),
            now: 0,
            hash: false,
            hashes: BTreeMap::new(),
            trace: std::env::var("SIM_TRACE").is_ok_and(|v| v == "1"),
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
        self.stats.packets_out += 1;
        if self.trace {
            if let Some(c) = self.clients.get(ci) {
                eprintln!("[sim] t{} {} < {}", self.now, c.name, p.name());
            }
        }
        let b = body(p);
        if let Some(c) = self.clients.get(ci) {
            c.peer.send(&b);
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
        for c in &mut self.clients {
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
                joined: false,
            });
        }
        let mut n = 0;
        let mut ci = 0;
        while ci < self.clients.len() {
            let frames = self.clients[ci].peer.take();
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
        let a = self.srv.handle(&J::o(vec![("op", J::st("tick"))]));
        self.deliver(&a);
    }

    /// An RCON command: the line to serve as it is; its answer text back (server.js `rcon`).
    pub fn rcon(&mut self, line: &str) -> String {
        self.stats.rcon += 1;
        let a = self.srv.handle(&J::o(vec![
            ("op", J::st("cmd")),
            ("line", J::st(line.trim())),
        ]));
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
            Packet::LogiS(logi_s::Packet::LoginStart(l)) => {
                self.clients[ci].name = l.username.clone();
                let s = Packet::LogiC(logi_c::Packet::Success(logi_c::Success {
                    uuid: l.player_uuid,
                    username: l.username,
                    properties: Vec::new(),
                    strict_error_handling: true,
                }));
                self.send(ci, &s);
            }
            Packet::LogiS(logi_s::Packet::LoginAcknowledged(_)) => {
                self.clients[ci].state = State::Configuration;
                // the captured configuration (registry data, feature flags, tags), then its end
                for i in 0..self.cap.config.len() {
                    self.stats.packets_out += 1;
                    self.clients[ci].peer.send(&self.cap.config[i]);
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
            Packet::PlayS(crate::proto::v767::play_s::Packet::CustomPayload(c))
                if c.channel == crate::net::syncmatica::CHANNEL =>
            {
                let who = self.clients[ci].name.clone();
                self.sync.receive(&who, &c.data);
                self.flush_sync();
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
                    self.send_chunks(ci);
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
                ("right", J::Bool(a.get("rightPaddle").bool().unwrap_or(false))),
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

    /// The chunks within the view of the client's position it does not have yet (server.js `sendChunks`).
    fn send_chunks(&mut self, ci: usize) {
        let [x, _, z] = self.clients[ci].pos;
        let (cx, cz) = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
        let r = self.view;
        for dx in -r..=r {
            for dz in -r..=r {
                let k = (cx + dx, cz + dz);
                if !self.clients[ci].sent.insert(k) {
                    continue;
                }
                let data = match self.cols.get(&k) {
                    Some(d) => d.clone(),
                    None => {
                        let d = column(&self.srv, k.0, k.1, self.state_bits).map(Rc::new);
                        self.cols.insert(k, d.clone());
                        d
                    }
                };
                let Some(data) = data else { continue };
                let mut m = self.cap.chunk.clone();
                m.x = k.0;
                m.z = k.1;
                m.chunk_data = data.as_ref().clone();
                m.block_entities = Vec::new();
                m.sky_light_mask = Vec::new();
                m.block_light_mask = Vec::new();
                m.empty_sky_light_mask = Vec::new();
                m.empty_block_light_mask = Vec::new();
                m.sky_light = Vec::new();
                m.block_light = Vec::new();
                self.stats.chunks += 1;
                self.send(ci, &Packet::PlayC(play_c::Packet::MapChunk(m)));
            }
        }
    }

    /// An answer of serve: its block changes to every client that has the chunk, its packets to their players in order (server.js `deliver`).
    pub fn deliver(&mut self, a: &J) {
        for c in a.get("changes").arr() {
            let (x, y, z, s) = (
                c.at(0).i() as i32,
                c.at(1).i() as i32,
                c.at(2).i() as i32,
                c.at(3).f(),
            );
            let k = (x >> 4, z >> 4);
            self.cols.remove(&k);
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
            for ci in 0..self.clients.len() {
                if self.clients[ci].sent.contains(&k) {
                    self.send_json(ci, "block_change", &p);
                }
            }
        }
        for o in a.get("out").arr() {
            let (to, name, params) = (o.at(0).s(), o.at(1).s(), o.at(2));
            let Some(ci) = self.clients.iter().position(|c| c.joined && c.name == to) else {
                continue;
            };
            if name == "position" {
                self.clients[ci].pos = [
                    params.get("x").f(),
                    params.get("y").f(),
                    params.get("z").f(),
                ];
                self.send_chunks(ci);
            }
            // ServerGamePacketListenerImpl.disconnect: the reason, then the connection closed (serve has already dropped the player)
            if name == "kick" {
                let reason = obj(vec![("reason", text(params.get("translate").s()))]);
                self.send_json(ci, "kick_disconnect", &reason);
                self.clients[ci].joined = false;
                self.clients[ci].peer.close();
                continue;
            }
            let (pname, shaped) = self.shape(name, params);
            self.send_json(ci, pname, &shaped);
        }
    }

    /// serve's packet params -> the protocol's shapes (server.js `shape`): items with components, menu ids, text components, entities.
    fn shape(&self, name: &str, a: &J) -> (&'static str, Json) {
        let reg = &self.reg;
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
            "set_slot" => (
                "set_slot",
                with(base(), vec![("item", to_notch(reg, a.get("item")))]),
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
            "system_chat" => (
                "system_chat",
                obj(vec![
                    ("content", text(a.get("translate").s())),
                    ("isActionBar", Json::Bool(a.get("isActionBar").b())),
                ]),
            ),
            "respawn" => {
                let mut ws = V767::to_json(&Packet::PlayC(play_c::Packet::Login(
                    self.cap.login.clone(),
                )))
                .get("worldState")
                .clone();
                let gm = GAMEMODES
                    .get(a.get("gamemode").i() as usize)
                    .copied()
                    .unwrap_or("survival");
                if let Json::Obj(v) = &mut ws {
                    v.retain(|(k, _)| k != "gamemode" && k != "death");
                    v.push(("gamemode".into(), Json::Str(gm.into())));
                }
                (
                    "respawn",
                    obj(vec![("worldState", ws), ("copyMetadata", num(0.0))]),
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
                                        ("value", to_json(e.at(2))),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
            ),
            // ClientboundExplodePacket: the particles and the sound are vanilla's defaults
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
                        ("sound", obj(vec![("soundId", num(1.0))])),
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
    const NAMES: [&str; 27] = [
        "animation",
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

    #[test]
    fn uuids_offline_players_and_js_items() {
        assert_eq!(player_uuid("Notch"), "b50ad385-829d-3141-a216-7e7d7539ba7f");
        assert_eq!(entity_uuid(7), "00000000-0000-4000-8000-000000000007");
    }
}
