package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import java.util.List;
import net.minecraft.Util;
import net.minecraft.server.level.ChunkMap;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.ChunkPos;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

/**
 * Seeding 3: ServerChunkCache.tickChunks shuffles the ticking chunks with Level.random, but the list comes in the insertion order of
 * ChunkMap's visibleChunkMap (Long2ObjectLinkedOpenHashMap: the order chunks happened to load in). While a scenario runs the list is cut
 * to the scenario area (chunks -2..2) and sorted by (z, x), the order the Rust tile lists its chunks, before vanilla's shuffle; and a
 * chunk counts as near a player (anyPlayerCloseEnoughForSpawning) as for a non-spectator player standing in the box (the Rust server's
 * phantom), since the runner has no real player.
 */
@Mixin(ServerChunkCache.class)
public abstract class ChunkTickOrder {
    @Redirect(method = "tickChunks", at = @At(value = "INVOKE", target = "Lnet/minecraft/Util;shuffle(Ljava/util/List;Lnet/minecraft/util/RandomSource;)V"))
    private void dt$shuffle(List<?> list, RandomSource random) {
        if (DtMod.active) DtMod.normalize(list);
        Util.shuffle(list, random);
    }

    @Redirect(method = "tickChunks", at = @At(value = "INVOKE", target = "Lnet/minecraft/server/level/ChunkMap;anyPlayerCloseEnoughForSpawning(Lnet/minecraft/world/level/ChunkPos;)Z"))
    private boolean dt$close(ChunkMap map, ChunkPos pos) {
        if (DtMod.active) return DtMod.inArea(pos);
        return ((ChunkMapAccess) map).dt$close(pos);
    }
}
