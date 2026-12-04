//! PatrolSpawner of vanilla 1.21.1 (a custom spawner of the overworld): every 12000 + nextInt(1200) ticks from day 5, in daylight, 1 in 5,
//! a random player outside villages (2 sections) gets a pillager patrol 24..47 blocks away on each axis: ceil(effective difficulty) + 1
//! members on the MOTION_BLOCKING_NO_LEAVES height, the first the leader with a patrol target and the ominous banner; the members step by
//! nextInt(5) - nextInt(5) on x and z. Every draw is on the level's random, the patrol target on the leader's own.
use super::super::{Kind, Server};

impl Server {
    /// PatrolSpawner.tick (spawnEnemies: not Peaceful). Run once per game tick at the entity phase (vanilla: right after the chunk loop of
    /// ServerChunkCache.tickChunks). The number of members tried.
    pub fn patrol_tick(&mut self) -> i32 {
        if !self.rule("doMobSpawning") || self.difficulty == 0 || !self.rule("doPatrolSpawning") { return 0; }
        self.ents.ill.patrol_next -= 1;
        if self.ents.ill.patrol_next > 0 { return 0; }
        let r = &mut self.s.rt.random;
        self.ents.ill.patrol_next += 12000 + r.next_int_b(1200);
        if self.day / 24000 < 5 || !self.is_day() { return 0; }
        if self.s.rt.random.next_int_b(5) != 0 { return 0; }
        let n = self.players.len() as i32;
        if n < 1 { return 0; }
        let pi = self.s.rt.random.next_int_b(n) as usize;
        if self.players[pi].gm == 3 { return 0; }
        let pp = self.players[pi].pos;
        let pc = [pp[0].floor() as i32, pp[1].floor() as i32, pp[2].floor() as i32];
        if self.s.rt.poi.is_close_to_village(pc, 2) { return 0; }
        let r = &mut self.s.rt.random;
        let j = (24 + r.next_int_b(24)) * if r.next(1) != 0 { -1 } else { 1 };
        let k = (24 + r.next_int_b(24)) * if r.next(1) != 0 { -1 } else { 1 };
        let mut m = [pc[0] + j, pc[1], pc[2] + k];
        if ![(-10, -10), (10, -10), (-10, 10), (10, 10)].iter().all(|(a, b)| self.s.blk(m[0] + a, 0, m[2] + b).is_some()) { return 0; }
        // BiomeTags.WITHOUT_PATROL_SPAWNS (mushroom fields) is not checked: the server's worlds have none
        let o = self.local_difficulty().0.ceil() as i32 + 1;
        let mut count = 0;
        for p in 0..o {
            count += 1;
            m[1] = super::motion_blocking_no_leaves(self, m[0], m[2]);
            if p == 0 { if !self.spawn_patrol_member(m, true) { break; } } else { self.spawn_patrol_member(m, false); }
            let r = &mut self.s.rt.random;
            m[0] += r.next_int_b(5) - r.next_int_b(5);
            m[2] += r.next_int_b(5) - r.next_int_b(5);
        }
        count
    }
    /// PatrolSpawner.spawnPatrolMember: a valid empty cell with block light 8 or less over a valid spawn block (the ON_GROUND placement here,
    /// which also wants the cell above empty), a pillager at the cell's corner, the leader with its patrol target, finalizeSpawn(PATROL).
    fn spawn_patrol_member(&mut self, p: [i32; 3], leader: bool) -> bool {
        if !super::super::spawn::placement_ok(self, Kind::Pillager, p) { return false; }
        if crate::ticking::block_light(&mut self.s, p) > 8 { return false; }
        let mut m = self.new_mob(Kind::Pillager, [p[0] as f64, p[1] as f64, p[2] as f64], 0.0);
        if leader {
            if let Some(i) = m.ill.as_mut() { i.patrol_leader = true; }
            super::find_patrol_target(&mut m);
        }
        let mut g = None;
        self.finalize_spawn(&mut m, "patrol", &mut g);
        self.add_mob(m);
        true
    }
}
