package ai.forgeaip.dt.mixin;

import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.ai.sensing.Sensor;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

/** Seeding 6: Sensor.RANDOM (static, RandomSource.createThreadSafe(): the clock) draws each new sensor's first scan offset; the runner
 * sets it to seed + 5000 at each scenario's start (Rust: Ents.sensor_rng). */
@Mixin(Sensor.class)
public interface SensorAccess {
    @Accessor("RANDOM") static RandomSource dt$random() { throw new AssertionError(); }
}
