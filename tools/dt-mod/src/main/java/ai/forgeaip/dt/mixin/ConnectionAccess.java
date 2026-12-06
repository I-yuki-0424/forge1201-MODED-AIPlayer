package ai.forgeaip.dt.mixin;

import io.netty.channel.Channel;
import net.minecraft.network.Connection;
import net.minecraft.network.PacketListener;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

/** Unit DT11: the fake connection of the moving player (DtPlayer.Conn) sets its embedded channel and its packet listener without a pipeline. */
@Mixin(Connection.class)
public interface ConnectionAccess {
    @Accessor("channel") void dt$setChannel(Channel c);
    @Accessor("channel") Channel dt$channel();
    @Accessor("packetListener") void dt$setListener(PacketListener l);
}
