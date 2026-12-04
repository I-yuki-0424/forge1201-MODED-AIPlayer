# Unit P0 of the Fabric engine: every 1.21.1 mob kind registered, and mob effects

Unit P0 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) is the base the family units start from: the Rust server
(`tools/sim`) now knows every 1.21.1 mob type, and runs MobEffect / MobEffectInstance on mobs and players as vanilla does.

## Part A: the kind registry (`tools/sim/src/serve/mob/mod.rs`)

- `Kind` has all 81 mob types, one variant per line; `INFO` holds each type's EntityType.Builder data in `Kind` order (name, MobCategory,
  sized width / height, eyeHeight with the 0.85F default, clientTrackingRange with the default 5, fireImmune), one line per kind.
- `Kind::attrs` has each type's createAttributes (DefaultAttributes), one arm per kind (the horse / chested horse / zombie bases as
  closures). `Attrs` gained `attack_speed`, `luck`, `max_absorption`, `fly` (flying_speed); `Attrs::player()` is Player.createAttributes.
- Tags and class predicates over all kinds: `undead` (#undead = #skeletons, #zombies, wither, phantom), `breathes_water`, `fall_immune`
  (FALL_DAMAGE_IMMUNE), `animal` (extends Animal), `arthropod`, `illager`, `fire_immune`.
- `Kind::ALL` is a slice; `Kind::implemented()` is true for the first ten only. `Kind::of` (natural spawning, /summon, reinforcements,
  every maker of mobs) returns implemented kinds only, so the server behaves as before; `Kind::by_name` finds any kind. A family unit adds
  its kinds to `implemented` when it lands. The two exhaustive matches (goals.rs registerGoals, track.rs entity data) got a `_ => {}` arm.
- `Kind::family() -> Fam` is the ownership map: Base (the first eight), Golem, Villager, Illager, Witch, Zombie, Skeleton, Cave, Nether,
  End, Water, Horse, Pet, as in the unit plan.
- Kept as it was, unlike vanilla: the villager's category is CREATURE (vanilla MISC; the villager tests pin it).

## Part B: effects (`tools/sim/src/serve/effect.rs`)

What matches vanilla:
- The 39 MobEffects in registry order (network ids), category, colour, display name, attribute modifiers with their ids and float amounts
  (amount x (amplifier + 1)), darkness's blend duration, which ones are instantaneous, shouldApplyEffectTickThisTick (poison 25, wither 40,
  regeneration 50 >> amplifier with Java's shift by amount mod 32; instantaneous at >= 1; hunger, absorption, bad omen every tick; raid
  omen at 1).
- MobEffectInstance: amplifier clamped to 0-255, -1 infinite, `update()` with the hidden instance chain, tickDownDuration of the hidden
  chain, the hidden instance taking over at 0 (onEffectUpdated), the 600-tick refresh, the update packet flags.
- LivingEntity: addEffect / canBeAffected (undead refuse regeneration and poison; spider and cave spider poison; wither skeleton and wither
  wither; silverfish infested and slime oozing by their tags), onEffectStarted (absorption = max(current, 4 x (1 + amp)) clamped),
  removeEffect, removeAllEffects, onEffectAdded / Updated / Removed with the attribute modifiers and refreshDirtyAttributes' clamp of the
  health and the absorption, tickEffects at the end of LivingEntity.baseTick (mobs after the hurt-by timers; players in the connection's
  doTick before the item in use), the removal inside the iteration ending the loop (vanilla's caught ConcurrentModificationException),
  effectsDirty -> invisible and glowing shared flags (sent in the mob's entity data byte 0), and the particle roll's draws on the mob's own
  random (nextInt(4 or 15 x 1 or 5), then the list pick and three doubles).
- Per-tick effects: poison (magic, not below 1 health), wither (wither damage, kills), regeneration, instant health / damage (undead
  inverted; 4 << amp heal, 6 << amp magic damage), hunger (exhaustion 0.005F x level), saturation (FoodData.eat(amp + 1, 1.0F)), absorption
  (removed when used up).
- Damage: fire resistance refuses fire; getDamageAfterMagicAbsorb's resistance; the absorption amount taken before the health (mobs and
  players); jump boost in a mob's jump power; the player's max health follows health boost (natural regeneration heals up to it).
- Packets: `entity_effect` (update_mob_effect, blend flag on add) and `remove_entity_effect` to the player itself, as ServerPlayer does.
  Mobs send none (vanilla sends them only to passengers).
- `/effect give <targets> <effect> [seconds|infinite] [amplifier] [hideParticles]` and `/effect clear [targets] [effect]` over players and
  `@e[type=...]` mobs, with EffectCommands' durations and messages.
- Infested's onMobHurt draws (the hurt mob's nextFloat <= 0.1, the count, per silverfish one entity and one level nextFloat).

Differences that remain:
- activeEffects is a HashMap keyed by identity-hashed holders in vanilla (order not reproducible); here registry order.
- Not ported (marked `// UNIT` at the call site): bad omen -> raid omen and the raid start (UNIT 9a), the silverfish of infested, oozing's
  slimes and weaving's cobwebs (UNIT cave), wind charged's burst (UNIT end).
- Not modelled: effect sounds (bad / trial / raid omen), DATA_EFFECT_PARTICLES / AMBIENCE entity data and the dirty attribute sync of
  mobs (ClientboundUpdateAttributesPacket after a speed effect), the player's particle roll (no player random), the player's absorption
  entity data, milk (the server has no milk drinking), golden apples' and the totem's effects, levitation / slow falling / dolphin's grace
  movement, blindness / darkness on mob sensing, haste / mining fatigue on digging speed, enchantment protection.
- Effects are not saved or loaded (the server keeps no entity NBT).

## Tests

`tools/sim/src/serve/effect.rs` (`cargo test effect_`): update() stacking and the hidden chain, registry ids / modifiers / tick
intervals / canBeAffected, poison never kills, wither kills, regeneration interval by amplifier, instant health inverted for the undead,
attribute modifiers applied and removed (health boost clamp, speed, strength, absorption, resistance), the /effect command, a mob's
countdown with the glowing flag. `mob/tests.rs` `kinds_registry_covers_every_mob`: the table, `of` vs `by_name`, builder and attribute
values, tags, families. Gate: `scripts/pc/gate.sh effect 6`.
