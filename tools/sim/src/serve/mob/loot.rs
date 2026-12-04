//! The entities' death loot (LivingEntity.dropFromLootTable) on the loot engine of serve/loot.rs: the type's table (a sheep's by its
//! colour unless sheared: Sheep.getDefaultLootTable), the ENTITY parameters (this, the attacking and the direct entity of the damage source,
//! LAST_DAMAGE_PLAYER when a player hurt it within 100 ticks, the damage type), drawn from the table's random sequence
//! (getLootTableSeed is 0 for these mobs: no own seed), the stacks spawned at the mob (Entity.spawnAtLocation).
use super::super::loot::{self, EntInfo};
use super::{spawn, Kind, Mob, Server, Src};

impl Server {
    /// An entity as the loot predicates see it (a player or a mob by its entity id).
    pub fn loot_ent(&self, id: i32) -> Option<EntInfo> {
        if let Some(p) = self.players.iter().find(|p| p.eid == id) { return Some(EntInfo { ty: "player".into(), on_fire: false, mainhand: p.held_item().clone() }); }
        self.ents.get(id).map(|m| EntInfo { ty: m.kind.name().into(), on_fire: m.on_fire(), mainhand: m.equip[0].clone() })
    }
    /// Mob.getLootTable: entities/<type>, a sheep's entities/sheep/<colour> while it has wool.
    pub fn loot_table_of(m: &Mob) -> String {
        if m.kind == Kind::Sheep && !m.own.sheared { format!("entities/sheep/{}", spawn::COLORS[m.own.color as usize % 16]) } else { format!("entities/{}", m.kind.name()) }
    }
    /// LivingEntity.dropFromLootTable(source, causedByPlayer): the table's stacks, spawned in order.
    pub fn drop_from_table(&mut self, m: &Mob, src: &Src) {
        let d = self.d.clone();
        let mut x = loot::Ctx::new(&d);
        x.origin = m.pos;
        x.this = Some(EntInfo { ty: m.kind.name().into(), on_fire: m.on_fire(), mainhand: m.equip[0].clone() });
        x.attacker = src.attacker.and_then(|a| self.loot_ent(a));
        x.direct = src.direct.and_then(|a| self.loot_ent(a));
        x.last_player = m.hurt_by_player_time > 0 && m.hurt_by_player.is_some();
        x.damage = Some(src.ty);
        let mut level = std::mem::replace(&mut self.s.rt.random, crate::jrand::JRandom::new(0));
        let stacks = loot::roll(&Server::loot_table_of(m), &x, &mut self.saved.seqs, &mut level);
        self.s.rt.random = level;
        for it in stacks { self.spawn_at_item(m, it, 0.0); }
    }
}
