package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Unit DT12 (docs/proposed/fabric-engine/dt.md, seeding table): LivingEntity.<init> sets yRot to `Math.random() * 2 PI` (unseeded; the
 * constructor's value is overwritten by Entity.load or moveTo for nearly every entity, but a subclass constructor can capture it first:
 * Slime.SlimeMoveControl's yRot = 180 * getYRot() / PI is the slime's first hop direction, and a split slime's children keep theirs).
 * While a scenario runs, a non-player living entity's constructor yRot (and yHeadRot) is 0, as on the Rust server (Mob::new).
 */
@Mixin(LivingEntity.class)
public abstract class LivingYaw {
    @Inject(method = "<init>", at = @At("RETURN"))
    private void dt$yaw(EntityType<?> type, Level level, CallbackInfo ci) {
        LivingEntity self = (LivingEntity) (Object) this;
        if (DtMod.active && level instanceof ServerLevel && !(self instanceof Player)) { self.setYRot(0.0F); self.yHeadRot = 0.0F; }
    }
}
