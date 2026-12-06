package ai.forgeaip.dt.mixin;

import ai.forgeaip.dt.DtMod;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.ai.navigation.PathNavigation;
import net.minecraft.world.level.pathfinder.Path;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/** Trace (-Ddt.navtrace=true): every path a mob starts to follow (its nodes) and the node it is at after each PathNavigation.tick. */
@Mixin(PathNavigation.class)
public abstract class NavTrace {
    @Shadow @Final protected Mob mob;
    @Shadow protected Path path;
    @Inject(method = "moveTo(Lnet/minecraft/world/level/pathfinder/Path;D)Z", at = @At("RETURN"))
    private void dt$moveTo(Path p, double speed, CallbackInfoReturnable<Boolean> cir) {
        if (!DtMod.TRACE || !DtMod.active || p == null) return;
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < p.getNodeCount(); i++) b.append(' ').append(p.getNode(i).asBlockPos().toShortString().replace(" ", ""));
        DtMod.LOG.info("dt-nav {} mob {} at {} {} {} ok {} path{}", DtMod.traceTime(), mob.getId(), mob.getX(), mob.getY(), mob.getZ(), cir.getReturnValue(), b);
    }
    // unit DT12: the target of every createPath(BlockPos, int) (MoveToTargetSink, goals)
    @Inject(method = "createPath(Lnet/minecraft/core/BlockPos;I)Lnet/minecraft/world/level/pathfinder/Path;", at = @At("HEAD"))
    private void dt$createPath(net.minecraft.core.BlockPos t, int r, CallbackInfoReturnable<Path> cir) {
        if (!DtMod.TRACE || !DtMod.active) return;
        DtMod.LOG.info("dt-nav {} mob {} createPath {} {}", DtMod.traceTime(), mob.getId(), t.toShortString().replace(" ", ""), r);
    }
    @Inject(method = "tick", at = @At("RETURN"))
    private void dt$tick(CallbackInfo ci) {
        if (!DtMod.TRACE || !DtMod.active || path == null) return;
        DtMod.LOG.info("dt-nav {} mob {} next {} of {} pos {} {} {} ground {}", DtMod.traceTime(), mob.getId(), path.getNextNodeIndex(), path.getNodeCount(), mob.getX(), mob.getY(), mob.getZ(), mob.onGround());
    }
}
