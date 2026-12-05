package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.level.Level;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Seeding 1 (docs/proposed/fabric-engine/dt.md): Entity.random is `RandomSource.create()` (seeded from RandomSupport.generateUniqueSeed, the
 * clock). While a scenario runs, every entity made on a server level gets its spawn index, and its random is reseeded at the end of
 * Entity.<init> (after the UUID draw, before the subclass constructors) from one of two LCG counters the Rust server keeps too:
 * falling blocks from the falling counter (tools/sim gravity.rs rt.entity_seed), every other non-player entity but items and experience
 * orbs from the mob counter (mob/mod.rs Ents.rng), items and experience orbs from a third counter (seed + 3000; Rt.item_rng). Players keep theirs.
 */
@Mixin(Entity.class)
public abstract class EntitySeed {
    @Shadow @Final protected RandomSource random;

    @Inject(method = "<init>", at = @At("RETURN"))
    private void dt$seed(EntityType<?> type, Level level, CallbackInfo ci) {
        if (DtMod.active && level instanceof ServerLevel) DtMod.onEntity((Entity) (Object) this, type, this.random);
    }
}
