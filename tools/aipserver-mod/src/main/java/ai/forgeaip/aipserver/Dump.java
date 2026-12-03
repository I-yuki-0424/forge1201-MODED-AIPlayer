package ai.forgeaip.aipserver;

import ai.forgeaip.aipserver.mixin.FireBlockAccess;
import java.io.IOException;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.VoxelShape;

/**
 * The per-state facts the Rust engine needs and the game's data files lack, read from the running game instead of guessed from names
 * (docs/proposed/FABRIC-ENGINE-v1.md section 3). One JSON array per block state, in state-id order:
 * [id, name, conductor, push, sturdyFull, sturdyCenter, sturdyRigid, signalSource, analog, randomTicks, replaceable, burnOdds, igniteOdds,
 *  ignitedByLava, lightEmission, lightBlock, skyDown, blocksMotion, hasBlockEntity, useShapeForLightOcclusion, canOcclude, faces]
 * faces (the light engine's occlusion, LightEngine.getOcclusionShape): "" when LightEngine.isEmptyShape, else six face codes in Direction
 * order joined by ',': getFaceOcclusionShape(dir) as a 16 x 16 coverage of the face, "0" empty, "f" full, else 64 hex digits (bit
 * v * 16 + u, u and v the two other axes in x, y, z order, most significant digit first). Every shape here lies on the 1/16 grid; a shape
 * off it fails the dump.
 * Sturdy masks: bit d set when face Direction.get3DDataValue() == d is sturdy (DOWN, UP, NORTH, SOUTH, WEST, EAST). Queried at the origin
 * of an empty world, as the game itself does for its cached shapes.
 */
final class Dump {
    private Dump() {}

    static void write(Path out) throws IOException {
        EmptyBlockGetter g = EmptyBlockGetter.INSTANCE;
        BlockPos o = BlockPos.ZERO;
        FireBlockAccess fire = (FireBlockAccess) Blocks.FIRE;
        try (Writer w = Files.newBufferedWriter(out, StandardCharsets.UTF_8)) {
            w.write("[\n");
            int n = Block.BLOCK_STATE_REGISTRY.size();
            for (int id = 0; id < n; id++) {
                BlockState s = Block.BLOCK_STATE_REGISTRY.byId(id);
                int full = 0, centre = 0, rigid = 0;
                for (Direction d : Direction.values()) {
                    int bit = 1 << d.get3DDataValue();
                    if (s.isFaceSturdy(g, o, d, SupportType.FULL)) full |= bit;
                    if (s.isFaceSturdy(g, o, d, SupportType.CENTER)) centre |= bit;
                    if (s.isFaceSturdy(g, o, d, SupportType.RIGID)) rigid |= bit;
                }
                String name = BuiltInRegistries.BLOCK.getKey(s.getBlock()).getPath();
                w.write(String.format("[%d,\"%s\",%d,\"%s\",%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,\"%s\"]%s\n", id, name,
                        b(s.isRedstoneConductor(g, o)), s.getPistonPushReaction().name().toLowerCase(), full, centre, rigid,
                        b(s.isSignalSource()), b(s.hasAnalogOutputSignal()), b(s.isRandomlyTicking()), b(s.canBeReplaced()),
                        fire.aipserver$burnOdds(s), fire.aipserver$igniteOdds(s), b(s.ignitedByLava()), s.getLightEmission(),
                        s.getLightBlock(g, o), b(s.propagatesSkylightDown(g, o)), b(s.blocksMotion()), b(s.hasBlockEntity()),
                        b(s.useShapeForLightOcclusion()), b(s.canOcclude()), faces(s, g, o),
                        id + 1 < n ? "," : ""));
            }
            w.write("]\n");
        }
    }

    /** The six face occlusion shapes of LightEngine.getOcclusionShape as coverage masks (class comment), "" for an empty shape. */
    private static String faces(BlockState s, EmptyBlockGetter g, BlockPos o) {
        if (!s.canOcclude() || !s.useShapeForLightOcclusion()) return "";
        StringBuilder out = new StringBuilder();
        for (Direction d : Direction.values()) {
            if (out.length() > 0) out.append(',');
            VoxelShape f = s.getFaceOcclusionShape(g, o, d);
            Direction.Axis ax = d.getAxis();
            Direction.Axis ua = ax == Direction.Axis.X ? Direction.Axis.Y : Direction.Axis.X;
            Direction.Axis va = ax == Direction.Axis.Z ? Direction.Axis.Y : Direction.Axis.Z;
            long[] bits = new long[4];
            int set = 0;
            for (AABB a : f.toAabbs()) {
                int u0 = grid(a.min(ua)), u1 = grid(a.max(ua)), v0 = grid(a.min(va)), v1 = grid(a.max(va));
                for (int v = v0; v < v1; v++) for (int u = u0; u < u1; u++) {
                    int k = v * 16 + u;
                    if ((bits[k >> 6] >> (k & 63) & 1) == 0) { bits[k >> 6] |= 1L << (k & 63); set++; }
                }
            }
            if (set == 0) out.append('0');
            else if (set == 256) out.append('f');
            else for (int i = 3; i >= 0; i--) out.append(String.format("%016x", bits[i]));
        }
        return out.toString();
    }

    private static int grid(double c) {
        double g = c * 16.0;
        long r = Math.round(g);
        if (Math.abs(g - r) > 1.0E-6) throw new IllegalStateException("occlusion shape off the 1/16 grid: " + c);
        return (int) Math.max(0, Math.min(16, r));
    }

    private static int b(boolean v) {
        return v ? 1 : 0;
    }
}
