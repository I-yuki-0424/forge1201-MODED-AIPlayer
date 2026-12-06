//! Unit DT2 (TASK-20261203-089): Item.useOn of bone meal (BoneMealItem.useOn: bonemeal.rs) and of hoes (HoeItem.useOn: TILLABLES), and the
//! dispenser's bone meal behaviour. Open: tilling rooted dirt (changeIntoStateAndDropItem: the hanging roots popped from the face).
use super::items::Item;
use super::Server;

impl Server {
    /// BoneMealItem.useOn and HoeItem.useOn; true when the item was used (the click consumed).
    pub(super) fn dt2_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, it: &Item) -> bool {
        let creative = self.players[pi].creative();
        if it.id == "bone_meal" {
            if !crate::bonemeal::use_on(&mut self.s, c, face) { return false; }
            // growCrop / growWaterPlant shrink the stack; ServerPlayerGameMode.useItemOn gives a creative player the count back
            if !creative { let s = &mut self.players[pi].inv[slot]; if let Some(x) = s { x.n -= 1; if x.n == 0 { *s = None; } } }
            return true;
        }
        if it.id.ends_with("_hoe") {
            let name = self.name_at(c);
            let into = match name.as_str() { "grass_block" | "dirt_path" | "dirt" => "farmland", "coarse_dirt" => "dirt", _ => return false };
            // HoeItem.onlyIfAirAbove
            let up = self.s.blk(c[0], c[1] + 1, c[2]).unwrap_or(self.d.air);
            if face == 0 || !matches!(self.d.block(up).name.as_str(), "air" | "cave_air" | "void_air") { return false; }
            let st = self.d.bid(into);
            crate::redstone::level_set(&mut self.s, c, st, 11);
            // hurtAndBreak(1) on the hand's item (no wear in creative)
            if !creative { let held = self.players[pi].held; if slot == 36 + held { self.wear(pi, 1); } else if let Some(x) = self.players[pi].inv[slot].as_mut() { x.c.damage += 1; } }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, world};
    use super::*;
    fn name(s: &Server, c: [i32; 3]) -> String { s.name_at(c) }
    /// A hoe tills dirt with air above into farmland, not from below, not under a block; coarse dirt becomes dirt.
    #[test]
    fn dtg_hoe_tills_dirt() {
        let mut s = world();
        cmd(&mut s, "setblock 1 63 1 minecraft:dirt");
        cmd(&mut s, "setblock 2 63 1 minecraft:coarse_dirt");
        cmd(&mut s, "setblock 3 63 1 minecraft:dirt");
        cmd(&mut s, "setblock 3 64 1 minecraft:stone");
        let hoe = Item::new("iron_hoe", 1);
        assert!(!s.dt2_use_on(0, 36, [1, 63, 1], 0, &hoe));
        assert!(s.dt2_use_on(0, 36, [1, 63, 1], 1, &hoe));
        assert_eq!(name(&s, [1, 63, 1]), "farmland");
        assert!(s.dt2_use_on(0, 36, [2, 63, 1], 1, &hoe));
        assert_eq!(name(&s, [2, 63, 1]), "dirt");
        assert!(!s.dt2_use_on(0, 36, [3, 63, 1], 1, &hoe));
    }
    /// Bone meal on a stage-0 sapling: valid, success with Level.random.nextFloat() < 0.45, then stage 1 (advanceTree).
    #[test]
    fn dtg_bone_meal_on_a_sapling_draws_the_success() {
        let mut s = world();
        cmd(&mut s, "setblock 1 63 1 minecraft:dirt");
        cmd(&mut s, "setblock 1 64 1 minecraft:oak_sapling");
        let bm = Item::new("bone_meal", 1);
        let mut r = s.s.rt.random.clone();
        let ok = (r.next_float() as f64) < 0.45;
        assert!(s.dt2_use_on(0, 36, [1, 64, 1], 1, &bm));
        assert_eq!(s.s.rt.random.state(), r.state(), "one float drawn");
        let st = s.s.blk(1, 64, 1).unwrap_or(0);
        assert_eq!(s.d.prop_any(st, "stage").as_deref(), Some(if ok { "1" } else { "0" }));
        // not a target: stone
        assert!(!s.dt2_use_on(0, 36, [1, 63, 2], 1, &bm));
    }
}
