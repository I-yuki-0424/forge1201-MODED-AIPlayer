package ai.forgeaip.dt.mixin;

import net.minecraft.world.level.chunk.LevelChunk;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

@Mixin(targets = "net.minecraft.server.level.ServerChunkCache$ChunkAndHolder")
public interface ChunkAndHolderAccess {
    @Accessor("chunk") LevelChunk dt$chunk();
}
