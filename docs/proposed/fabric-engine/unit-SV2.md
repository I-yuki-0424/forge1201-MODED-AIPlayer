# Unit SV2: the Rust server saves exactly the keys vanilla 1.21.1 saves (strict differential test)

Unit SV2 of TASK-20261203-089 made tools/sim write the same NBT key sets as the real Fabric 1.21.1 server for every block entity and
entity the differential test dumps, made the comparator strict on request (`STRICT=1`), and closed the saving gaps unit M left open
(villager Brain memories, tipped arrows, an arrow's owner loaded later). Strict result: 64 of 64 scenarios identical
(report-20261206-070002.json; the two new scenarios sv_villager_poi and sv_tipped_arrow included).

## What now matches vanilla

- **Container block entities** (save.rs `block_entities`, save_keys.rs `container_keys`): ContainerHelper.saveAllItems always writes
  `Items` (empty list too) for chests, barrels, dispensers, droppers, hoppers, furnaces and crafters; a shulker box writes it only when
  non-empty (ShulkerBoxBlockEntity passes false). HopperBlockEntity `TransferCooldown` (-1 when new), AbstractFurnaceBlockEntity
  `BurnTime` / `CookTime` / `CookTimeTotal` (shorts) and `RecipesUsed`. A container block the server keeps no state for (placed, never
  filled) is found by the section scan the chunk writer already does and saved as vanilla's new block entity. LevelChunk adds
  `keepPacked` false to every block entity.
- **Furnaces' recipesUsed**: setRecipeUsed on every smelt with the recipe ids of the 1.21.1 data (103 cooking recipes, from the server
  jar), cleared with awardUsedRecipesAndPopExperience when a player takes from the result slot (XP: count x experience, fraction by
  chance); loaded back. CookTimeTotal is kept when the input runs out (getTotalCookTime only when the input changes or a smelt ends).
- **Attributes**: the summon command loads its tag (Entity.load -> readAdditionalSaveData): Zombie (and husk, drowned, zombie villager,
  zombified piglin) and Piglin call setBaby, whose getAttribute(MOVEMENT_SPEED) makes the instance, so it is saved from the first dump.
- **Villagers**: Brain.serializeStart / the Brain codec (save_brain.rs): every memory type registered with a codec in MemoryModuleType
  (home, job_site, potential_job_site, meeting_point, golem_detected_recently, last_slept, last_woken, last_worked_at_poi, angry_at,
  the cooldowns ...) as {value, ttl (only when it expires)}, read back through setMemoryInternal (registered types only). The saved POI
  tickets and the memories now agree after a load. Saving a villager calls getOffers (AbstractVillager.addAdditionalSaveData): offers
  never asked for are made by the save itself, on the villager's random (`Server::presave`, before every level save and DT dump);
  `Offers` only when non-empty, MerchantOffer.CODEC's fields left out at their defaults.
- **Tipped arrows**: item components `potion_contents` are kept on items (commands, loads, containers: items.rs); a dispensed tipped
  arrow saves its tipped_arrow item, a stray's or bogged's arrow a plain arrow with `custom_effects`; a loaded arrow takes its effects
  from the item (the potion's at duration / 8, custom ones in full); 600 ticks in the ground make the pickup item a plain arrow
  (Arrow.tick).
- **Projectile.getOwner**: an arrow's owner UUID not found at load is kept, saved again and resolved once the owner is loaded.
- **Mth.atan2**: ASIN_TAB / COS_TAB as the JVM fills them (mth_tab.rs, bits from JDK 21): the platform libm differs in the last bit for
  ten entries.
- **Comparator**: `STRICT=1 scripts/dt/compare.py ...` counts nbt_only_real / nbt_only_rust as differences (IGNORE unchanged); without
  it the output is as before.

## Differences that remain

- An arrow hitting the ground from a low dispenser (y 0, 7 blocks) gets a pitch one float step off the real server's on the hit tick,
  with position, motion and the previous pitch identical; a JVM copy of vanilla's arithmetic gives the Rust value, so the cause is not
  found (the scenario sv_tipped_arrow shoots into a wall instead; the plain-arrow experiment is in this unit's history, not the catalogue).
- XP of a furnace broken or replaced with recipes used (AbstractFurnaceBlock.onRemove's getRecipesToAwardAndPopExperience) is not popped;
  the Math.random of createExperience is the server's own generator.
- Other projectiles (snowballs, potions, tridents' item components) keep the old owner resolution; the arrow's ID_EFFECT_COLOR entity
  data is not sent.
- A furnace's CookTimeTotal after an unsmeltable input is put in by a player keeps the last recipe's time (vanilla: 200).

## Tests (`cargo test sv2`, 9)

sv2_cooking_recipe_ids, sv2_new_containers_save_vanilla_keys, sv2_hopper_and_furnace_defaults, sv2_furnace_recipes_used,
sv2_summoned_zombie_saves_speed, sv2_tipped_arrow_keeps_potion, sv2_mob_arrow_effects_and_lazy_owner, sv2_mth_atan2_matches_java (save_keys.rs),
sv2_brain_memories_round_trip (save_brain.rs). The differential test in strict mode: 64 of 64; host_sim passes.
