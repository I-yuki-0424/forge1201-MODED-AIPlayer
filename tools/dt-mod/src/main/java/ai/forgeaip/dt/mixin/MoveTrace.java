package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.ai.control.MoveControl;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** Trace (-Ddt.navtrace=true): a mob's yRot, position and wanted position around MoveControl.tick. */
@Mixin(MoveControl.class)
public abstract class MoveTrace {
    @Shadow @Final protected Mob mob;
    @Shadow protected double wantedX;
    @Shadow protected double wantedZ;
    @Inject(method = "tick", at = @At("HEAD"))
    private void dt$head(CallbackInfo ci) { log("head"); }
    @Inject(method = "tick", at = @At("RETURN"))
    private void dt$ret(CallbackInfo ci) { log("ret"); }
    private void log(String w) {
        if (!DtMod.TRACE || !DtMod.active || mob.getYRot() == 0.0F && w.equals("head") && mob.getDeltaMovement().lengthSqr() == 0.0) return;
        DtMod.LOG.info("dt-move {} mob {} {} yRot {} pos {} {} wanted {} {}", DtMod.traceTime(), mob.getId(), w, mob.getYRot(), mob.getX(), mob.getZ(), wantedX, wantedZ);
    }
}
