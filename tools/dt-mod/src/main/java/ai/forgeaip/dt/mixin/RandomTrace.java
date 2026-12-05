package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * Trace (off by default, -Ddt.trace=1): every draw from the overworld's Level.random while a scenario runs, logged with the game time and
 * the calling frames ("dt-trace" lines in server.log), to find which code consumes the level's random (docs/proposed/fabric-engine/dt.md).
 */
@Mixin(LegacyRandomSource.class)
public abstract class RandomTrace {
    @Inject(method = "next", at = @At("HEAD"))
    private void dt$trace(int bits, CallbackInfoReturnable<Integer> cir) {
        if (!DtMod.TRACE || !DtMod.active || (Object) this != DtMod.levelRandom) return;
        StackTraceElement[] st = new Throwable().getStackTrace();
        StringBuilder b = new StringBuilder();
        for (int i = 2; i < Math.min(st.length, 9); i++) b.append(' ').append(st[i].getClassName().replaceAll(".*\\.", "")).append('.').append(st[i].getMethodName()).append(':').append(st[i].getLineNumber());
        DtMod.LOG.info("dt-trace {}{}", DtMod.traceTime(), b);
    }
}
