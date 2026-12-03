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

/**
 * The per-state facts the Rust engine needs and the game's data files lack, read from the running game instead of guessed from names
 * (docs/proposed/FABRIC-ENGINE-v1.md section 3). One JSON array per block state, in state-id order:
 * [id, name, conductor, push, sturdyFull, sturdyCenter, sturdyRigid, signalSource, analog, randomTicks, replaceable, burnOdds, igniteOdds,
 *  ignitedByLava, lightEmission, lightBlock, skyDown, blocksMotion, hasBlockEntity]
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
                w.write(String.format("[%d,\"%s\",%d,\"%s\",%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%d]%s\n", id, name,
                        b(s.isRedstoneConductor(g, o)), s.getPistonPushReaction().name().toLowerCase(), full, centre, rigid,
                        b(s.isSignalSource()), b(s.hasAnalogOutputSignal()), b(s.isRandomlyTicking()), b(s.canBeReplaced()),
                        fire.aipserver$burnOdds(s), fire.aipserver$igniteOdds(s), b(s.ignitedByLava()), s.getLightEmission(),
                        s.getLightBlock(g, o), b(s.propagatesSkylightDown(g, o)), b(s.blocksMotion()), b(s.hasBlockEntity()),
                        id + 1 < n ? "," : ""));
            }
            w.write("]\n");
        }
    }

    private static int b(boolean v) {
        return v ? 1 : 0;
    }
}
