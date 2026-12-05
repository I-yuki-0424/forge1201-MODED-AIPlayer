package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import it.unimi.dsi.fastutil.objects.ObjectArrayList;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.Explosion;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** The draw trace (-Ddt.trace): each explosion's centre (Explosion.explode) and the size of its block list (finalizeExplosion). */
@Mixin(Explosion.class)
public abstract class ExplosionTrace {
    @Shadow @Final private double x;
    @Shadow @Final private double y;
    @Shadow @Final private double z;
    @Shadow @Final private ObjectArrayList<BlockPos> toBlow;

    @Inject(method = "explode", at = @At("HEAD"))
    private void dt$explode(CallbackInfo ci) { if (DtMod.traced != null) DtMod.traceLine("X " + x + " " + y + " " + z); }

    @Inject(method = "finalizeExplosion", at = @At("HEAD"))
    private void dt$blow(boolean bl, CallbackInfo ci) { if (DtMod.traced != null) DtMod.traceLine("B " + toBlow.size()); }
}
