package ai.forgeaip.dt.mixin;

import net.minecraft.world.level.Level;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

/** Seeding 2: Level.randValue (getBlockRandomPos) is `RandomSource.create().nextInt()`; the runner sets it from the scenario's seed. */
@Mixin(Level.class)
public interface LevelAccess {
    @Accessor("randValue") void dt$setRandValue(int v);
}
