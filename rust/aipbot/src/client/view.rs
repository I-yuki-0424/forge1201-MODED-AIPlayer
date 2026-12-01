//! The client state as JSON in the shape scripts/bot/client_fixtures.js dumps a mineflayer bot's (the parity contract of the L2 fixtures,
//! and a debug view): a field mineflayer holds as `undefined` is left out, numbers are the doubles JS holds, a BigInt is `{"$i": "..."}`.

use super::state::{Event, State};
use crate::data::Registry;
use crate::proto::json::{uuid_str, Json};
use crate::proto::v767::types::EntityMetadataEntryValue as MV;

fn num(x: f64) -> Json {
    Json::Num(x)
}
fn put(o: &mut Vec<(String, Json)>, k: &str, v: Option<Json>) {
    if let Some(v) = v {
        o.push((k.to_string(), v));
    }
}
fn s(x: &str) -> Json {
    Json::Str(x.to_string())
}
fn arr(v: Vec<Json>) -> Json {
    Json::Arr(v)
}
fn big(x: i128) -> Json {
    Json::Obj(vec![("$i".into(), Json::Str(x.to_string()))])
}

/// A metadata value as minecraft-protocol gives it to JS (the kinds kept: numbers, booleans, strings, components).
fn meta_json(v: &MV) -> Option<Json> {
    Some(match v {
        MV::Byte(x) => num(*x as f64),
        MV::Int(x) => num(*x as f64),
        MV::Float(x) => num(*x as f64),
        MV::Boolean(b) => Json::Bool(*b),
        MV::String(t) => s(t),
        MV::Component(n) => n.to_json(),
        MV::OptionalComponent(Some(n)) => n.to_json(),
        MV::OptionalComponent(None) => return None,
        _ => Json::Null,
    })
}

/// mineflayer's state as client_fixtures.js `dumpState` writes it (without `e`, `k`, `line`, `events`).
pub fn mineflayer_view(st: &State, reg: &Registry) -> Json {
    let mut o = Vec::new();
    put(&mut o, "username", Some(s(&st.username)));
    o.push((
        "me".into(),
        st.me.map(|m| num(m as f64)).unwrap_or(Json::Null),
    ));
    put(&mut o, "health", st.health.map(|x| num(x as f64)));
    put(&mut o, "food", st.food.map(|x| num(x as f64)));
    put(
        &mut o,
        "foodSaturation",
        st.food_saturation.map(|x| num(x as f64)),
    );
    put(&mut o, "isAlive", Some(Json::Bool(st.is_alive)));
    let g = &st.game;
    let mut go = Vec::new();
    put(&mut go, "levelType", g.level_type.map(s));
    put(&mut go, "hardcore", g.hardcore.map(Json::Bool));
    put(&mut go, "gameMode", g.game_mode.as_deref().map(s));
    put(&mut go, "dimension", g.dimension.as_deref().map(s));
    put(&mut go, "minY", g.min_y.map(|x| num(x as f64)));
    put(&mut go, "height", g.height.map(|x| num(x as f64)));
    put(&mut go, "difficulty", g.difficulty.map(s));
    put(&mut go, "maxPlayers", g.max_players.map(|x| num(x as f64)));
    put(
        &mut go,
        "enableRespawnScreen",
        g.enable_respawn_screen.map(Json::Bool),
    );
    put(
        &mut go,
        "serverViewDistance",
        g.server_view_distance.map(|x| num(x as f64)),
    );
    put(&mut go, "serverBrand", g.server_brand.as_deref().map(s));
    o.push(("game".into(), Json::Obj(go)));
    o.push((
        "time".into(),
        match &st.time {
            Some(t) => Json::Obj(vec![
                ("doDaylightCycle".into(), Json::Bool(t.do_daylight_cycle)),
                ("bigTime".into(), big(t.big_time)),
                ("time".into(), num(t.time())),
                ("timeOfDay".into(), num(t.time_of_day())),
                ("day".into(), num(t.day())),
                ("isDay".into(), Json::Bool(t.is_day())),
                ("moonPhase".into(), num(t.moon_phase())),
                ("bigAge".into(), big(t.big_age as i128)),
                ("age".into(), num(t.age())),
            ]),
            None => Json::Null,
        },
    ));
    o.push((
        "experience".into(),
        match &st.experience {
            Some(x) => Json::Obj(vec![
                ("level".into(), num(x.level as f64)),
                ("points".into(), num(x.points as f64)),
                ("progress".into(), num(x.progress as f64)),
            ]),
            None => Json::Null,
        },
    ));
    put(&mut o, "oxygenLevel", st.oxygen_level.map(num));
    o.push((
        "spawnPoint".into(),
        arr(st.spawn_point.iter().map(|&x| num(x as f64)).collect()),
    ));
    o.push(("isRaining".into(), Json::Bool(st.is_raining)));
    o.push(("rainState".into(), num(st.rain_state as f64)));
    o.push(("thunderState".into(), num(st.thunder_state as f64)));
    o.push(("isSleeping".into(), Json::Bool(st.is_sleeping)));
    o.push((
        "vehicle".into(),
        st.vehicle.map(|v| num(v as f64)).unwrap_or(Json::Null),
    ));
    o.push(("timeScale".into(), num(st.time_scale)));
    let ents = st
        .entities()
        .into_iter()
        .map(|e| {
            let mut x = Vec::new();
            x.push(("id".to_string(), num(e.id as f64)));
            put(&mut x, "type", e.type_name(reg).map(s));
            put(&mut x, "name", e.name(reg).map(s));
            put(&mut x, "entityType", e.entity_type.map(|t| num(t as f64)));
            put(&mut x, "kind", e.kind(reg).map(s));
            put(&mut x, "displayName", e.display_name(reg).map(s));
            put(&mut x, "username", e.username.as_deref().map(s));
            put(&mut x, "uuid", e.uuid.map(|u| s(&uuid_str(u))));
            put(&mut x, "headYaw", e.head_yaw.map(num));
            put(&mut x, "height", Some(num(e.height)));
            put(&mut x, "width", Some(num(e.width)));
            put(&mut x, "eyeHeight", e.eye_height.map(num));
            put(
                &mut x,
                "effects",
                Some(arr(e
                    .effects()
                    .iter()
                    .map(|f| {
                        arr(vec![
                            num(f.id as f64),
                            num(f.amplifier as f64),
                            num(f.duration as f64),
                        ])
                    })
                    .collect())),
            );
            if e.attributes.is_some() {
                put(
                    &mut x,
                    "attributes",
                    Some(arr(e
                        .attributes()
                        .iter()
                        .map(|a| {
                            arr(vec![
                                s(&a.key),
                                num(a.value),
                                arr(a
                                    .modifiers
                                    .iter()
                                    .map(|m| {
                                        arr(vec![
                                            s(&m.uuid),
                                            num(m.amount),
                                            num(m.operation as f64),
                                        ])
                                    })
                                    .collect()),
                            ])
                        })
                        .collect())),
                );
            }
            // the bot's own equipment is mineflayer's getter over the inventory after `spawn` (client/inv), not kept here
            put(
                &mut x,
                "equipment",
                (Some(e.id) != st.me).then(|| {
                    arr(e
                        .equipment
                        .iter()
                        .enumerate()
                        .filter_map(|(i, it)| {
                            let it = it.as_ref()?;
                            Some(arr(vec![
                                num(i as f64),
                                it.anon1
                                    .as_ref()
                                    .map(|a| num(a.item_id as f64))
                                    .unwrap_or(Json::Null),
                                num(it.item_count as f64),
                            ]))
                        })
                        .collect())
                }),
            );
            let mut meta = Vec::new();
            for k in [0u8, 1, 2, 6] {
                if let Some(v) = e.meta(k).and_then(meta_json) {
                    meta.push(arr(vec![num(k as f64), v]));
                }
            }
            put(&mut x, "meta", Some(arr(meta)));
            let dropped = if e.name(reg) == Some("item") {
                match e.meta(8) {
                    None => s("throws"),
                    Some(MV::ItemStack(sl)) if sl.item_count == 0 => Json::Null,
                    Some(MV::ItemStack(sl)) => arr(vec![
                        sl.anon1
                            .as_ref()
                            .map(|a| num(a.item_id as f64))
                            .unwrap_or(Json::Null),
                        num(sl.item_count as f64),
                    ]),
                    Some(_) => arr(vec![Json::Null, Json::Null]),
                }
            } else {
                Json::Null
            };
            x.push(("dropped".into(), dropped));
            put(&mut x, "crouching", e.crouching.map(Json::Bool));
            put(&mut x, "elytraFlying", e.elytra_flying.map(Json::Bool));
            x.push((
                "vehicle".into(),
                e.vehicle.map(|v| num(v as f64)).unwrap_or(Json::Null),
            ));
            x.push((
                "passengers".into(),
                arr(e.passengers.iter().map(|&p| num(p as f64)).collect()),
            ));
            put(&mut x, "count", e.count.map(|c| num(c as f64)));
            if Some(e.id) != st.me {
                x.push((
                    "position".into(),
                    arr(e.position.iter().map(|&v| num(v)).collect()),
                ));
                x.push((
                    "velocity".into(),
                    arr(e.velocity.iter().map(|&v| num(v)).collect()),
                ));
                x.push(("yaw".into(), num(e.yaw)));
                x.push(("pitch".into(), num(e.pitch)));
            }
            Json::Obj(x)
        })
        .collect();
    o.push(("entities".into(), arr(ents)));
    let players = st
        .players()
        .into_iter()
        .map(|p| {
            let mut x = vec![
                ("username".to_string(), s(&p.username)),
                ("uuid".to_string(), s(&uuid_str(p.uuid))),
            ];
            put(&mut x, "gamemode", p.gamemode.map(|v| num(v as f64)));
            put(&mut x, "listed", p.listed.map(|v| num(v as f64)));
            put(&mut x, "ping", p.ping.map(|v| num(v as f64)));
            x.push((
                "entity".into(),
                p.entity.map(|v| num(v as f64)).unwrap_or(Json::Null),
            ));
            Json::Obj(x)
        })
        .collect();
    o.push(("players".into(), arr(players)));
    o.push((
        "uuidToUsername".into(),
        arr(st
            .uuid_to_username()
            .iter()
            .map(|(u, n)| arr(vec![s(&uuid_str(*u)), s(n)]))
            .collect()),
    ));
    o.push((
        "player".into(),
        st.bot_player.as_deref().map(s).unwrap_or(Json::Null),
    ));
    Json::Obj(o)
}

/// An event as client_fixtures.js lists it: (counted, tag). Counted kinds appear as `<tag>x<count>` after the others; `None` for
/// events the fixture does not listen to.
pub fn event_tag(e: &Event) -> Option<(bool, String)> {
    Some(match e {
        Event::Login => (false, "login".into()),
        Event::Game => (true, "game".into()),
        Event::Spawn => (false, "spawn".into()),
        Event::Death => (false, "death".into()),
        Event::Respawn => (false, "respawn".into()),
        Event::Health => (true, "health".into()),
        Event::Experience => (true, "experience".into()),
        Event::Breath => (true, "breath".into()),
        Event::Time => (true, "time".into()),
        Event::Rain => (true, "rain".into()),
        Event::Sleep => (false, "sleep".into()),
        Event::Wake => (false, "wake".into()),
        Event::EntitySpawn(_) => (true, "entitySpawn".into()),
        Event::EntityGone(_) => (true, "entityGone".into()),
        Event::PlayerCollect {
            collector,
            collected,
        } => (false, format!("collect:{collector}:{collected}")),
        Event::PlayerJoined(u) => (false, format!("joined:{u}")),
        Event::PlayerLeft(u) => (false, format!("left:{u}")),
        Event::Message(c) => (
            false,
            format!(
                "message:{}:{}",
                c.position,
                c.translate.as_deref().unwrap_or("")
            ),
        ),
        Event::Kicked(_) => (false, "kicked".into()),
        Event::End(_) => return None,
    })
}
