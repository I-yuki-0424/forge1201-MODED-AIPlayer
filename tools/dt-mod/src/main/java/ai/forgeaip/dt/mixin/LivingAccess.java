package ai.forgeaip.dt.mixin;

import net.minecraft.world.entity.LivingEntity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

/**
 * Unit DT10: the FakePlayer never ticks, so LivingEntity.tick's detectEquipmentUpdates never applies its held item's attribute modifiers and
 * its attackStrengthTicker stays 0. Before an `attack` step the runner does what a player's ticks would have done while holding the item for a
 * while (DtMod.act): the equipment update, and a full attack strength; the Rust runner gives its player the same (serve/dt.rs).
 */
@Mixin(LivingEntity.class)
public interface LivingAccess {
    @Invoker("detectEquipmentUpdates") void dt$detectEquipmentUpdates();
    @Accessor("attackStrengthTicker") void dt$setAttackStrengthTicker(int v);
}
