//! Unit DT13: what drowned bots on the simulated CI (docs/proposed/fabric-engine/unit-DT13.md). The server never told a player its own air
//! supply (ServerEntity.sendDirtyEntityData -> broadcastAndSend also sends a ServerPlayer its own entity data: the client's air bar, mineflayer's
//! oxygenLevel), so a bot's "out of breath" checks never fired; and a respawned player kept the dead one's air supply (PlayerList.respawn makes a
//! new ServerPlayer whose entity data holds the default 300; restoreFrom copies no air). The tests: tracking.rs (the packet) and players.rs (respawn).
//! A player touching water has its fall distance reset in every base tick (pmove.rs player_fluids).
#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use crate::json::J;
    fn own_air(a: &J, eid: i32) -> Vec<i64> {
        a.get("out").arr().iter().filter(|p| p.at(0).s() == "A" && p.at(1).s() == "mob_meta" && p.at(2).get("entityId").f() as i32 == eid)
            .flat_map(|p| p.at(2).get("metadata").arr().iter().filter(|m| m.at(0).f() == 1.0).map(|m| m.at(2).f() as i64).collect::<Vec<_>>()).collect()
    }
    /// Under water the air goes down one a tick and the player is told each new value (key 1, an int) by the next tick's tracker (ChunkMap.tick
    /// in the level tick runs before the connection's ServerPlayer.doTick that changed it); out of the water it is told the rising values up to
    /// 300, then nothing more.
    #[test]
    fn dt13_own_air_supply_is_sent_to_the_player() {
        let mut s = world();
        let eid = s.players[0].eid;
        cmd(&mut s, "fill -1 64 -1 1 66 1 minecraft:water");
        let mut seen = vec![];
        for _ in 0..5 { let a = q(&mut s, r#"{"op":"tick"}"#); seen.extend(own_air(&a, eid)); }
        assert_eq!(seen, vec![299, 298, 297, 296]);
        cmd(&mut s, "fill -1 64 -1 1 66 1 minecraft:air");
        let mut up = vec![];
        for _ in 0..4 { let a = q(&mut s, r#"{"op":"tick"}"#); up.extend(own_air(&a, eid)); }
        assert_eq!(up, vec![295, 299, 300]);
        assert_eq!(s.players[0].air_sent, 300);
    }
    /// A player that drowned respawns with a full air supply (a new ServerPlayer), not the dead one's 0, and no motion.
    #[test]
    fn dt13_respawn_restores_the_air_supply() {
        let mut s = world();
        s.players[0].spawn_invulnerable = 0;
        s.players[0].air = 0; s.players[0].vel = [0.1, -0.5, 0.0]; s.players[0].hurt_time = 7;
        s.hurt(0, 100.0, "drown");
        assert!(s.players[0].dead);
        q(&mut s, r#"{"op":"respawn","p":"A"}"#);
        assert!(!s.players[0].dead);
        assert_eq!((s.players[0].air, s.players[0].air_sent, s.players[0].vel, s.players[0].hurt_time), (300, 300, [0.0; 3], 0));
    }
    /// Entity.updateInWaterStateAndDoWaterCurrentPushing in the base tick resets the fall distance of a player touching water, and the server's own
    /// travel step adds none back (ServerPlayer.checkFallDamage is empty): the real server's FallDistance 0 under a client sinking at -0.025 a tick
    /// (scripts/dt n3_dt13_sink), not the packet's 0.025.
    #[test]
    fn dt13_water_resets_the_fall_in_the_base_tick() {
        let mut s = world();
        cmd(&mut s, "fill -1 60 -1 1 66 1 minecraft:water");
        let mut y = 63.0;
        for _ in 0..5 {
            y -= 0.025;
            q(&mut s, &format!(r#"{{"op":"move","p":"A","x":0.5,"y":{},"z":0.5,"ground":false}}"#, y));
            q(&mut s, r#"{"op":"tick"}"#);
            assert_eq!(s.players[0].fall, 0.0);
        }
    }
}
