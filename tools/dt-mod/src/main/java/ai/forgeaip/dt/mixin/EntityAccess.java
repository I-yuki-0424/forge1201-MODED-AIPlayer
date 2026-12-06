package ai.forgeaip.dt.mixin;

import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

/** Unit DT10: Entity.unsetRemoved (protected), to bring the action player back for its next action (DtMod.act). */
@Mixin(Entity.class)
public interface EntityAccess {
    @Invoker("unsetRemoved") void dt$unsetRemoved();
}
