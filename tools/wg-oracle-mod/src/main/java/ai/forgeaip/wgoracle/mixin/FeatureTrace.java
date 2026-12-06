package ai.forgeaip.wgoracle.mixin;

import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.feature.ConfiguredFeature;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import java.io.FileWriter;
import java.io.IOException;

/**
 * With -Dwgoracle.trace=x0,z0,x1,z1 (block coordinates, inclusive), every ConfiguredFeature.place whose origin lies in that box is logged to
 * /out/trace.txt as "F <decorated chunk x> <z> <feature type> <x> <y> <z> <result>", in call order (nested placements too). The Rust port
 * prints the same lines (W7_TRACE) so the first difference shows which feature started a divergence.
 */
@Mixin(ConfiguredFeature.class)
public abstract class FeatureTrace {
    private static int[] wgoracle$box;
    private static boolean wgoracle$read;

    private static synchronized int[] wgoracle$box() {
        if (!wgoracle$read) {
            wgoracle$read = true;
            String s = System.getProperty("wgoracle.trace");
            if (s != null && !s.isEmpty()) {
                String[] p = s.split(",");
                if (p.length == 4) wgoracle$box = new int[]{Integer.parseInt(p[0]), Integer.parseInt(p[1]), Integer.parseInt(p[2]), Integer.parseInt(p[3])};
            }
        }
        return wgoracle$box;
    }

    @Inject(method = "place", at = @At("RETURN"))
    private void wgoracle$trace(WorldGenLevel level, ChunkGenerator gen, RandomSource random, BlockPos pos, CallbackInfoReturnable<Boolean> cir) {
        int[] b = wgoracle$box();
        if (b == null || pos.getX() < b[0] || pos.getX() > b[2] || pos.getZ() < b[1] || pos.getZ() > b[3]) return;
        ConfiguredFeature<?, ?> self = (ConfiguredFeature<?, ?>) (Object) this;
        String cx = "?", cz = "?";
        if (level instanceof WorldGenRegion r) { cx = String.valueOf(r.getCenter().x); cz = String.valueOf(r.getCenter().z); }
        String line = "F " + cx + " " + cz + " " + BuiltInRegistries.FEATURE.getKey(self.feature()) + " " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " " + cir.getReturnValue() + "\n";
        synchronized (FeatureTrace.class) {
            try (FileWriter w = new FileWriter("/out/trace.txt", true)) { w.write(line); } catch (IOException e) { /* trace only */ }
        }
    }
}
