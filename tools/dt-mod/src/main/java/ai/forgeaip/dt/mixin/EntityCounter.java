package ai.forgeaip.dt.mixin;

import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

/**
 * Seeding 4: Entity.ENTITY_COUNTER (the network ids) counts every entity the JVM ever made, so an id depends on all earlier scenarios.
 * ItemEntity.tick moves a resting item only when (tickCount + getId()) % 4 == 0: the runner sets the counter at each scenario's start so
 * the first entity gets id DtMod.ENTITY_BASE, as the Rust server's first item and mob do (serve/dt.rs).
 */
@Mixin(Entity.class)
public interface EntityCounter {
    @Accessor("ENTITY_COUNTER") static AtomicInteger dt$counter() { throw new AssertionError(); }
}
