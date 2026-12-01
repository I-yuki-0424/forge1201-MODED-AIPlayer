//! Unit tests of the State's mineflayer semantics on built packets (the corpus covers the common paths; these pin the odd ones).

use super::state::{Duty, Event, State};
use crate::data::Registry;
use crate::proto::v767::play_c::{self, Packet};
use crate::proto::v767::types;

fn reg() -> Registry {
    Registry::vanilla()
}

fn login(st: &mut State, r: &Registry, id: i32) {
    st.apply(
        &Packet::Login(play_c::Login {
            entity_id: id,
            view_distance: 10,
            max_players: 20,
            ..Default::default()
        }),
        r,
    );
}

fn info_add(uuid: u128, name: &str) -> Packet {
    Packet::PlayerInfo(play_c::PlayerInfo {
        action: play_c::PlayerInfoAction(1 | 4 | 16),
        data: vec![play_c::PlayerInfoData {
            uuid,
            player: Some(types::GameProfile {
                name: name.into(),
                properties: vec![],
            }),
            gamemode: Some(1),
            latency: Some(7),
            ..Default::default()
        }],
    })
}

#[test]
fn health_spawn_death_and_respawn_duty() {
    let r = reg();
    let mut st = State::new("B", 1.0);
    login(&mut st, &r, 5);
    let h = |v: f32| {
        Packet::UpdateHealth(play_c::UpdateHealth {
            health: v,
            food: 18,
            food_saturation: 2.5,
        })
    };
    st.apply(&h(20.0), &r);
    st.apply(&h(0.0), &r);
    st.apply(&h(0.0), &r);
    st.apply(&h(20.0), &r);
    let ev: Vec<Event> = st
        .take_events()
        .into_iter()
        .filter(|e| matches!(e, Event::Spawn | Event::Death | Event::Health))
        .collect();
    // the first packet: spawn BEFORE health (the once listener); a death once; respawn() writes on every packet while dead
    assert_eq!(
        ev,
        [
            Event::Spawn,
            Event::Health,
            Event::Health,
            Event::Death,
            Event::Health,
            Event::Health,
            Event::Spawn
        ]
    );
    assert_eq!(st.take_duties(), [Duty::Respawn, Duty::Respawn]);
    assert!(st.is_alive && st.food == Some(18) && st.food_saturation == Some(2.5));
}

#[test]
fn difficulty_is_undefined_and_game_mode_parses_like_mineflayer() {
    let r = reg();
    let mut st = State::new("B", 1.0);
    login(&mut st, &r, 5);
    st.apply(
        &Packet::Difficulty(play_c::Difficulty {
            difficulty: play_c::DifficultyDifficulty(2),
            difficulty_locked: false,
        }),
        &r,
    );
    // difficultyNames["normal"] is undefined: minecraft-protocol hands mineflayer the mapped name
    assert_eq!(st.game.difficulty, None);
    assert_eq!(st.game.hardcore, Some(false));
    for (v, m) in [
        (1.0, "creative"),
        (7.0, "survival"),
        (-1.0, "survival"),
        (f32::NAN, "survival"),
        (3.0, "spectator"),
    ] {
        st.apply(
            &Packet::GameStateChange(play_c::GameStateChange {
                reason: play_c::GameStateChangeReason(3),
                game_mode: v,
            }),
            &r,
        );
        assert_eq!(st.game.game_mode.as_deref(), Some(m), "{v}");
    }
}

#[test]
fn time_low_half_is_signed_as_mineflayer_reads_it() {
    let r = reg();
    let mut st = State::new("B", 1.0);
    // high 1, low 0x80000000: protodef gives [1, -2147483648]; (1n << 32n) | -2147483648n = -2147483648n
    let v = (1i64 << 32) | 0x8000_0000;
    st.apply(
        &Packet::UpdateTime(play_c::UpdateTime { age: v, time: v }),
        &r,
    );
    let t = st.time.unwrap_or_default();
    assert_eq!(t.big_age, -2147483648);
    // negative time: no daylight cycle, the absolute value
    assert!(!t.do_daylight_cycle);
    assert_eq!(t.big_time, 2147483648);
    st.apply(
        &Packet::UpdateTime(play_c::UpdateTime {
            age: 5,
            time: 30000,
        }),
        &r,
    );
    let t = st.time.unwrap_or_default();
    assert_eq!(
        (t.time_of_day(), t.day(), t.is_day(), t.moon_phase()),
        (6000.0, 1.0, true, 1.0)
    );
}

#[test]
fn players_entities_and_destroy() {
    let r = reg();
    let mut st = State::new("B", 1.0);
    login(&mut st, &r, 5);
    st.apply(&info_add(77, "Alex"), &r);
    st.apply(&info_add(78, "B"), &r);
    // a player spawns as spawn_entity with the player type (internal id)
    let player_type = r
        .entity_by_name("player")
        .map(|e| e.internal_id as i32)
        .unwrap_or(-1);
    st.apply(
        &Packet::SpawnEntity(play_c::SpawnEntity {
            entity_id: 9,
            object_uuid: 77,
            type_: player_type,
            x: 1.5,
            y: 64.0,
            z: -2.5,
            yaw: 64,
            velocity: types::Vec3i16 {
                x: 8000,
                y: 0,
                z: -800,
            },
            ..Default::default()
        }),
        &r,
    );
    let e = st.entity(9).cloned().unwrap_or_else(|| panic!("entity 9"));
    let v = super::js::FROM_NOTCH_VEL;
    assert_eq!(
        (e.username.as_deref(), e.height, e.velocity),
        (Some("Alex"), 1.8, [8000.0 * v, 0.0, -800.0 * v])
    );
    assert_eq!(st.player("Alex").and_then(|p| p.entity), Some(9));
    // the bot's own entry is named by the entity search (the bot's entity has the username B)
    assert_eq!(st.bot_player.as_deref(), Some("B"));
    // velocity of an unknown entity creates a bare entity (fetchEntity), as mineflayer does
    st.apply(
        &Packet::EntityVelocity(play_c::EntityVelocity {
            entity_id: 40,
            velocity: types::Vec3i16 { x: 0, y: 8, z: 0 },
        }),
        &r,
    );
    assert!(st.entity(40).is_some_and(|e| e.ty.is_none()));
    st.apply(
        &Packet::EntityDestroy(play_c::EntityDestroy {
            entity_ids: vec![9, 40, 41],
        }),
        &r,
    );
    assert!(st.entity(9).is_none() && st.entity(41).is_none());
    assert_eq!(st.player("Alex").and_then(|p| p.entity), None);
    st.apply(
        &Packet::PlayerRemove(play_c::PlayerRemove {
            players: vec![77, 78],
        }),
        &r,
    );
    // B is the bot itself (player.entity === bot.entity): mineflayer keeps it
    assert_eq!(
        st.players()
            .iter()
            .map(|p| p.username.as_str())
            .collect::<Vec<_>>(),
        ["B"]
    );
}

#[test]
fn set_passengers_splices_the_last_when_not_found() {
    let r = reg();
    let mut st = State::new("B", 1.0);
    login(&mut st, &r, 5);
    let sp = |v: i32, p: Vec<i32>| {
        Packet::SetPassengers(play_c::SetPassengers {
            entity_id: v,
            passengers: p,
        })
    };
    // a vehicle (entity 20 must exist: set_passengers does not create it)
    st.apply(
        &Packet::EntityVelocity(play_c::EntityVelocity {
            entity_id: 20,
            velocity: Default::default(),
        }),
        &r,
    );
    st.apply(&sp(20, vec![5, 6]), &r);
    assert_eq!(st.vehicle, Some(20));
    assert_eq!(
        st.entity(20).map(|e| e.passengers.clone()),
        Some(vec![5, 6])
    );
    // 21 does not exist: the passengers' vehicle becomes undefined; their old vehicle loses them
    st.apply(&sp(21, vec![6]), &r);
    assert_eq!(st.entity(20).map(|e| e.passengers.clone()), Some(vec![5]));
    assert_eq!(st.entity(6).and_then(|e| e.vehicle), None);
    st.apply(&sp(-1, vec![5]), &r);
    assert_eq!(st.vehicle, None);
}

#[test]
fn time_scale_follows_the_server() {
    let r = reg();
    let mut st = State::new("B", 3.0);
    let t = |rate: f32| {
        Packet::SetTickingState(play_c::SetTickingState {
            tick_rate: rate,
            is_frozen: false,
        })
    };
    st.apply(&t(0.0), &r);
    assert_eq!(st.time_scale, 3.0);
    st.apply(&t(60.0), &r);
    assert_eq!(st.time_scale, 3.0);
    st.apply(&t(1000.0), &r);
    assert_eq!(st.time_scale, 10.0);
    st.apply(&t(1.0), &r);
    assert_eq!(st.time_scale, 0.1);
}
