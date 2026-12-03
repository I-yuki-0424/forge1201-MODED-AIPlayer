//! Entity loot tables as LootTable.getRandomItems runs them, read from the game's own tables (data/mobs-1.21.1.json `loot`, verbatim from
//! the server jar): pools (conditions, constant rolls), LootPool.addRandomItem (one entry: no draw; else nextInt(total weight)), item and
//! tag entries (`expand`: one entry per item), the functions set_count (UniformGenerator through Mth.nextInt, constants), furnace_smelt
//! with its conditions, enchanted_count_increase (looting; level 0 draws nothing), and the conditions killed_by_player,
//! random_chance_with_enchanted_bonus, entity_properties (on fire, attacker type #skeletons), any_of.
//! The random source is Level.random (vanilla's LootContext takes the table's RandomSequence, a Xoroshiro stream per world seed and table:
//! the draws are the same calls, the stream differs).
use crate::jrand::{mth_next_int, JRandom};
use crate::json::J;

/// What the conditions read: the killer was a player (LAST_DAMAGE_PLAYER), the mob burned, the attacker's looting level, the attacker is a
/// skeleton.
pub struct Ctx { pub killed_by_player: bool, pub on_fire: bool, pub looting: i32, pub attacker_skeleton: bool }

fn num(j: &J, r: &mut JRandom) -> i32 {
    // NumberProvider.getInt: a constant rounds (Math.round), a uniform draws Mth.nextInt(min, max) of the rounded bounds
    if !j.get("type").is_null() && j.get("type").s() == "minecraft:uniform" {
        let lo = (j.get("min").f() as f32).round() as i32; let hi = (j.get("max").f() as f32).round() as i32;
        return mth_next_int(r, lo, hi);
    }
    if j.get("value").is_null() { (j.f() as f32).round() as i32 } else { (j.get("value").f() as f32).round() as i32 }
}
fn cond(c: &J, x: &Ctx, r: &mut JRandom) -> bool {
    match c.get("condition").s() {
        "minecraft:killed_by_player" => x.killed_by_player,
        "minecraft:random_chance_with_enchanted_bonus" => {
            let f = if x.looting > 0 { let e = c.get("enchanted_chance"); (e.get("base").f() + e.get("per_level_above_first").f() * (x.looting - 1) as f64) as f32 } else { c.get("unenchanted_chance").f() as f32 };
            r.next_float() < f
        }
        "minecraft:random_chance" => r.next_float() < c.get("chance").f() as f32,
        "minecraft:any_of" => c.get("terms").arr().iter().any(|t| cond(t, x, r)),
        "minecraft:entity_properties" => {
            let p = c.get("predicate");
            match c.get("entity").s() {
                "this" => !p.get("flags").is_null() && p.get("flags").get("is_on_fire").b() && x.on_fire,
                "attacker" => p.get("type").s() == "#minecraft:skeletons" && x.attacker_skeleton,
                _ => false,
            }
        }
        _ => true,
    }
}
fn smelt(id: &str) -> &str { match id { "beef" => "cooked_beef", "porkchop" => "cooked_porkchop", "chicken" => "cooked_chicken", "mutton" => "cooked_mutton", "potato" => "baked_potato", "cod" => "cooked_cod", "salmon" => "cooked_salmon", "rabbit" => "cooked_rabbit", _ => id } }
const DISCS: [&str; 12] = ["music_disc_13", "music_disc_cat", "music_disc_blocks", "music_disc_chirp", "music_disc_far", "music_disc_mall", "music_disc_mellohi", "music_disc_stal", "music_disc_strad", "music_disc_ward", "music_disc_11", "music_disc_wait"];

/// The stacks the table gives, in order (empty stacks dropped: spawnAtLocation makes no entity for them).
pub fn roll(t: &super::spawn::Tables, table: &str, x: &Ctx, r: &mut JRandom) -> Vec<(String, u32)> {
    let mut out = vec![];
    let Some(tab) = t.loot.get(table) else { return out };
    for pool in tab.get("pools").arr() {
        if !pool.get("conditions").arr().iter().all(|c| cond(c, x, r)) { continue; }
        let rolls = num(pool.get("rolls"), r);
        for _ in 0..rolls {
            // expand the entries (a tag with expand: one entry per item), weights 1 unless given
            let mut list: Vec<(String, i32, &J)> = vec![];
            for e in pool.get("entries").arr() {
                if !e.get("conditions").arr().iter().all(|c| cond(c, x, r)) { continue; }
                let w = if e.get("weight").is_null() { 1 } else { e.get("weight").i() as i32 };
                match e.get("type").s() {
                    "minecraft:item" => list.push((e.get("name").s().trim_start_matches("minecraft:").to_string(), w, e)),
                    "minecraft:tag" => for d in DISCS { list.push((d.to_string(), w, e)); },
                    _ => {}
                }
            }
            let total: i32 = list.iter().map(|e| e.1).sum();
            if total == 0 || list.is_empty() { continue; }
            let pick = if list.len() == 1 { 0 } else {
                let mut j = r.next_int_b(total);
                let mut k = 0;
                for (i, e) in list.iter().enumerate() { j -= e.1; if j < 0 { k = i; break; } }
                k
            };
            let (mut id, _, e) = (list[pick].0.clone(), 0, list[pick].2);
            let mut n: i32 = 1;
            if e.get("type").s() == "minecraft:item" {
                for f in e.get("functions").arr() {
                    if !f.get("conditions").arr().iter().all(|c| cond(c, x, r)) { continue; }
                    match f.get("function").s() {
                        "minecraft:set_count" => { let v = num(f.get("count"), r); n = if f.get("add").b() { n + v } else { v }; }
                        "minecraft:furnace_smelt" => id = smelt(&id).to_string(),
                        "minecraft:enchanted_count_increase" => if x.looting > 0 { let fv = x.looting as f32 * { let c = f.get("count"); let lo = c.get("min").f() as f32; let hi = c.get("max").f() as f32; r.next_float() * (hi - lo) + lo }; n += fv.round() as i32; },
                        _ => {}
                    }
                }
            }
            if n > 0 { out.push((id, n as u32)); }
        }
    }
    out
}
