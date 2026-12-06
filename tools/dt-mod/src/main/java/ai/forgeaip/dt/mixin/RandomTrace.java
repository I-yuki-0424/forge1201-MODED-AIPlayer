package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/** The draw trace (-Ddt.trace, off by default): every next(bits) of the traced scenario's Level.random, with its value and callers. */
@Mixin(LegacyRandomSource.class)
public abstract class RandomTrace {
    @Inject(method = "next", at = @At("RETURN"))
    private void dt$trace(int bits, CallbackInfoReturnable<Integer> cir) {
        if (DtMod.traced == (Object) this || DtMod.tracedMob == (Object) this) DtMod.traceDraw(bits, cir.getReturnValueI());
    }
}
