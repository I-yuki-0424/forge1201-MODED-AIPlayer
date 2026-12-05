package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.Level;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/** The draw trace (-Ddt.trace): every Level.getBlockRandomPos position of the traced level (randValue). */
@Mixin(Level.class)
public abstract class BlockPosTrace {
    @Inject(method = "getBlockRandomPos", at = @At("RETURN"))
    private void dt$pos(int x, int y, int z, int mask, CallbackInfoReturnable<BlockPos> cir) {
        if (DtMod.traced != null && DtMod.traced == ((Level) (Object) this).random) { BlockPos p = cir.getReturnValue(); DtMod.traceLine("P " + p.getX() + " " + p.getY() + " " + p.getZ()); }
    }
}
