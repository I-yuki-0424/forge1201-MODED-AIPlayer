package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.ai.behavior.ShufflingList;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Seeding 5 (docs/proposed/fabric-engine/dt.md): ShufflingList.random is `RandomSource.create()` (the clock), so every SHUFFLED GateBehavior
 * (RunOne, TriggerGate.triggerOneShuffled) of a Brain shuffles unrepeatably. While a scenario runs, each new list's random is reseeded at
 * the end of its constructor from a fourth LCG counter (seed + 4000); the Rust Brain framework takes one value per list made, in the same
 * order (mob/brain/behavior.rs Ctl::gate, Ents::shuffle_rng).
 */
@Mixin(ShufflingList.class)
public abstract class ShufflingSeed {
    @Shadow @Final private RandomSource random;

    @Inject(method = "<init>*", at = @At("RETURN"))
    private void dt$seed(CallbackInfo ci) {
        if (DtMod.active) DtMod.onShuffling(this.random);
    }
}
