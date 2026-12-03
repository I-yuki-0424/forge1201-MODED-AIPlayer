package ai.forgeaip.aipserver.mixin;

import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

/** FireBlock's flammability table (private in vanilla), read by the dump only. */
@Mixin(FireBlock.class)
public interface FireBlockAccess {
    @Invoker("getBurnOdds") int aipserver$burnOdds(BlockState state);

    @Invoker("getIgniteOdds") int aipserver$igniteOdds(BlockState state);
}
