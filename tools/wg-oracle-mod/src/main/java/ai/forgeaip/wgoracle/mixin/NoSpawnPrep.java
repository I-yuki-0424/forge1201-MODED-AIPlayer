package ai.forgeaip.wgoracle.mixin;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.progress.ChunkProgressListener;
import net.minecraft.world.level.storage.ServerLevelData;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * With -Dwgoracle.request set, the server generates no chunk on its own before the oracle runs: no spawn search (setInitialSpawn loads
 * full chunks near the origin) and no start region (prepareLevels). Otherwise the chunks the oracle asks for could already stand past
 * the stage it wants to snapshot.
 */
@Mixin(MinecraftServer.class)
public abstract class NoSpawnPrep {
    private static boolean wgoracle$active() {
        String r = System.getProperty("wgoracle.request");
        return r != null && !r.isEmpty();
    }

    @Inject(method = "setInitialSpawn", at = @At("HEAD"), cancellable = true)
    private static void wgoracle$noSpawnSearch(ServerLevel level, ServerLevelData data, boolean bonusChest, boolean debug, CallbackInfo ci) {
        if (wgoracle$active()) {
            data.setSpawn(net.minecraft.core.BlockPos.ZERO.above(80), 0.0F);
            ci.cancel();
        }
    }

    @Inject(method = "prepareLevels", at = @At("HEAD"), cancellable = true)
    private void wgoracle$noStartRegion(ChunkProgressListener listener, CallbackInfo ci) {
        if (wgoracle$active()) ci.cancel();
    }
}
