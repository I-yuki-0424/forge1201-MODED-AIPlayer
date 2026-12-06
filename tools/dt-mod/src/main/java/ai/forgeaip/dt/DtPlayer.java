package ai.forgeaip.dt;

import ai.forgeaip.dt.mixin.ConnectionAccess;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.authlib.GameProfile;
import io.netty.channel.embedded.EmbeddedChannel;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Set;
import java.util.UUID;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.core.UUIDUtil;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.Connection;
import net.minecraft.network.DisconnectionDetails;
import net.minecraft.network.PacketListener;
import net.minecraft.network.PacketSendListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.network.protocol.common.ClientboundDisconnectPacket;
import net.minecraft.network.protocol.common.ClientboundKeepAlivePacket;
import net.minecraft.network.protocol.common.ServerboundKeepAlivePacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ServerboundAcceptTeleportationPacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerCommandPacket;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.CommonListenerCookie;
import net.minecraft.world.level.storage.LevelResource;

/**
 * Unit DT11: a real ServerPlayer that moves (docs/proposed/fabric-engine/unit-DT11.md). The player "dt" joins through PlayerList.placeNewPlayer
 * with a Connection whose channel is a netty EmbeddedChannel (nothing goes on a network); the connection is added to the server's
 * connection list, so vanilla ticks it where it ticks every client (MinecraftServer.tickChildren -> ServerConnectionListener.tick ->
 * ServerGamePacketListenerImpl.tick -> ServerPlayer.doTick). The scenario's `move` entries are serverbound packets handed to the packet
 * listener between two ticks (where the network thread's packets run too): a teleport the server sent is confirmed first (a real client
 * does so before its next move), then the player commands, then one ServerboundMovePlayerPacket.PosRot; then one tick runs.
 * Recorded per step: every teleport (ClientboundPlayerPositionPacket) and kick (ClientboundDisconnectPacket) the server sent.
 */
public final class DtPlayer {
    private DtPlayer() {}
    public static final String NAME = "dtp";
    /** The saved keys compared (ServerPlayer.saveWithoutId: the movement, health, food, air, fire, experience and inventory state). */
    public static final Set<String> KEEP = Set.of("Pos", "Motion", "Rotation", "FallDistance", "Fire", "Air", "OnGround", "Health", "HurtTime", "DeathTime",
        "AbsorptionAmount", "active_effects", "Inventory", "SelectedItemSlot", "XpP", "XpLevel", "XpTotal", "Score", "foodLevel", "foodTickTimer",
        "foodSaturationLevel", "foodExhaustionLevel", "abilities", "playerGameType");

    /** The fake connection: an embedded channel, the listener set without a pipeline, every packet recorded instead of sent. */
    public static final class Conn extends Connection {
        public final JsonArray events = new JsonArray();
        public ServerPlayer player;
        public int lastTeleport = -1;
        public boolean pendingTeleport = false;
        public Conn() { super(PacketFlow.SERVERBOUND); ((ConnectionAccess) (Object) this).dt$setChannel(new EmbeddedChannel()); }
        @Override public <T extends PacketListener> void setupInboundProtocol(ProtocolInfo<T> info, T listener) { ((ConnectionAccess) (Object) this).dt$setListener(listener); }
        @Override public void send(Packet<?> packet, PacketSendListener l, boolean flush) {
            if (packet instanceof ClientboundPlayerPositionPacket p) {
                JsonArray a = new JsonArray(); a.add("tp"); a.add(p.getId()); a.add(p.getX()); a.add(p.getY()); a.add(p.getZ()); a.add((double) p.getYRot()); a.add((double) p.getXRot());
                events.add(a); lastTeleport = p.getId(); pendingTeleport = true;
            } else if (packet instanceof ClientboundDisconnectPacket d) {
                JsonArray a = new JsonArray(); a.add("kick");
                a.add(d.reason().getContents() instanceof TranslatableContents t ? t.getKey() : d.reason().getString());
                events.add(a);
            } else if (packet instanceof ClientboundKeepAlivePacket k && player != null) {
                // answered at once (a real client does; the check is on the wall clock, which the fast tick rate would otherwise trip)
                long id = k.getId();
                player.getServer().execute(() -> { if (player != null && player.connection != null) player.connection.handleKeepAlive(new ServerboundKeepAlivePacket(id)); });
            }
            if (l != null) l.onSuccess();
        }
    }

    public static Conn conn;
    static MinecraftServer srv;

    public static boolean present() { return conn != null && conn.player != null && !conn.player.isRemoved() && conn.player.connection != null && conn.isConnected(); }

    /** {"join": {"pos": [x, y, z], "yaw", "pitch"}}: the player logs in (no saved data), takes entity id 999 (below the scenario's first, as the
     * Rust runner's player), its random seeded from seed + 6000, then is teleported to `pos` and confirms both teleports. */
    public static void join(MinecraftServer s, ServerLevel lvl, JsonObject a, long seed) throws Exception {
        srv = s;
        if (conn != null) leave(s);
        UUID id = UUIDUtil.createOfflinePlayerUUID(NAME);
        Path dir = s.getWorldPath(LevelResource.PLAYER_DATA_DIR);
        Files.deleteIfExists(dir.resolve(id + ".dat")); Files.deleteIfExists(dir.resolve(id + ".dat_old"));
        // the join's spawn as the Rust runner's (Server.spawn 8.5 0 8.5): the world spawn at 8 0 8 and no spawn radius, so
        // ServerPlayer.adjustSpawnLocation (whose offset is drawn from an unseeded RandomSource) has one place to choose
        CommandSourceStack src = s.createCommandSourceStack().withSuppressedOutput().withPermission(4);
        s.getCommands().performPrefixedCommand(src, "gamerule spawnRadius 0"); s.getCommands().performPrefixedCommand(src, "setworldspawn 8 0 8");
        int c = ai.forgeaip.dt.mixin.EntityCounter.dt$counter().get();
        ServerPlayer p = new ServerPlayer(s, lvl, new GameProfile(id, NAME), ClientInformation.createDefault());
        ai.forgeaip.dt.mixin.EntityCounter.dt$counter().set(c);
        p.setId(999);
        p.getRandom().setSeed(seed + 6000);
        conn = new Conn(); conn.player = p;
        s.getPlayerList().placeNewPlayer(conn, p, new CommonListenerCookie(p.getGameProfile(), 0, ClientInformation.createDefault(), false));
        s.getConnection().getConnections().add(conn);
        confirm();
        double[] pos = arr(a, "pos", new double[]{0.5, 0, 0.5});
        float yaw = a.has("yaw") ? a.get("yaw").getAsFloat() : 0f, pitch = a.has("pitch") ? a.get("pitch").getAsFloat() : 0f;
        p.connection.teleport(pos[0], pos[1], pos[2], yaw, pitch);
        confirm();
        look = new float[]{yaw, pitch};
    }
    private static float[] look = {0f, 0f};

    static void confirm() { if (present() && conn.pendingTeleport) { conn.pendingTeleport = false; conn.player.connection.handleAcceptTeleportPacket(new ServerboundAcceptTeleportationPacket(conn.lastTeleport)); } }

    static double[] arr(JsonObject o, String k, double[] d) {
        if (!o.has(k)) return d;
        JsonArray a = o.getAsJsonArray(k); double[] r = new double[a.size()];
        for (int i = 0; i < r.length; i++) r[i] = a.get(i).getAsDouble();
        return r;
    }

    /** One `move` entry, the packets of one client tick: [x, y, z, ground] or {"pos", "ground", "yaw", "pitch", "cmd": [...], "noconfirm", "still"}. */
    public static void entry(JsonElement e) {
        if (!present()) return;
        JsonObject o;
        if (e.isJsonArray()) { JsonArray a = e.getAsJsonArray(); o = new JsonObject(); JsonArray p = new JsonArray(); p.add(a.get(0)); p.add(a.get(1)); p.add(a.get(2)); o.add("pos", p); if (a.size() > 3) o.add("ground", a.get(3)); }
        else o = e.getAsJsonObject();
        if (!(o.has("noconfirm") && o.get("noconfirm").getAsBoolean())) confirm();
        if (o.has("cmd")) for (JsonElement c : o.getAsJsonArray("cmd")) {
            if (!present()) return;
            ServerboundPlayerCommandPacket.Action act = ServerboundPlayerCommandPacket.Action.valueOf(c.getAsString().toUpperCase());
            conn.player.connection.handlePlayerCommand(new ServerboundPlayerCommandPacket(conn.player, act));
        }
        if (o.has("yaw")) look[0] = o.get("yaw").getAsFloat();
        if (o.has("pitch")) look[1] = o.get("pitch").getAsFloat();
        if (o.has("still") && o.get("still").getAsBoolean() || !o.has("pos") || !present()) return;
        double[] p = arr(o, "pos", null);
        boolean g = o.has("ground") && o.get("ground").getAsBoolean();
        conn.player.connection.handleMovePlayer(new ServerboundMovePlayerPacket.PosRot(p[0], p[1], p[2], look[0], look[1], g));
    }

    public static void leave(MinecraftServer s) {
        if (conn == null) return;
        if (s == null) s = srv;
        if (conn.player != null && conn.player.connection != null && !conn.player.isRemoved()) conn.player.connection.onDisconnect(new DisconnectionDetails(Component.literal("dt")));
        ((ConnectionAccess) (Object) conn).dt$channel().close();
        s.getConnection().getConnections().remove(conn);
        conn.player = null; conn = null;
    }

    /** The player as an entity of the dump: the kept saved keys and "dt:events", what the server sent it since the last dump. */
    public static JsonObject dump() {
        if (conn == null) return null;
        JsonObject j = new JsonObject();
        JsonObject n = new JsonObject();
        if (present()) {
            CompoundTag t = new CompoundTag();
            conn.player.saveWithoutId(t);
            JsonObject all = DtMod.js(t).getAsJsonObject();
            for (String k : all.keySet()) if (KEEP.contains(k)) n.add(k, all.get(k));
        } else n.addProperty("gone", 1);
        n.add("dt:events", conn.events.deepCopy());
        while (conn.events.size() > 0) conn.events.remove(0);
        j.addProperty("type", "minecraft:player"); j.addProperty("k", -1); j.add("nbt", n);
        if (!present()) leave(srv);
        return j;
    }
}
