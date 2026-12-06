package ai.forgeaip.dt;

import ai.forgeaip.dt.mixin.ChunkAndHolderAccess;
import ai.forgeaip.dt.mixin.LevelAccess;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.JsonPrimitive;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import java.util.WeakHashMap;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.entity.FakePlayer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.arguments.blocks.BlockStateParser;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.CollectionTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NumericTag;
import net.minecraft.nbt.Tag;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.storage.ChunkSerializer;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Differential test runner, the real side (docs/proposed/fabric-engine/dt.md). With -Ddt.request=FILE ({"out": DIR, "scenarios": [...]})
 * the server, once started, prepares the area (game rules, forceload of chunks -2..2, time), then runs every scenario in turn at the end of
 * server ticks (ServerTickEvents.END_SERVER_TICK = between two ticks, where the Rust runner's requests land too):
 *   reset (every non-player entity discarded, the area x/z -16..31 refilled: stone y -16..-1 (a whole section: water a scenario set
 *   below the floor would keep it randomly ticking, LevelChunkSection.setBlockState's tickingFluidCount), air y 0..31, the area's scheduled ticks
 *   cleared, 10 ticks to settle) -> start (game time 6000, day time 6000, Level.random.setSeed(seed), Level.randValue = seed, the two entity
 *   counters, see mixin.EntitySeed) -> setup commands -> dump 0 -> each step, then a dump.
 * Steps: {"run": [commands]}, {"ticks": N}, {"use_on": {...}}, {"use": {...}}, {"break": {...}} (a Fabric FakePlayer: not in the level's
 * player list, so no mob sees it and it picks nothing up). Each scenario goes to DIR/<id>.json; then done.json and the server stops.
 */
public class DtMod implements ModInitializer {
    public static final Logger LOG = LoggerFactory.getLogger("dtmod");
    public static final long T0 = 6000;
    public static final int ENTITY_BASE = 1000;
    public static volatile boolean active = false;
    /** -Ddt.navtrace=true: log mob paths and MoveControl inputs (mixins NavTrace, MoveTrace: dt-nav / dt-move lines in server.log); off by default. */
    public static final boolean TRACE = Boolean.getBoolean("dt.navtrace");
    public static volatile Object levelRandom = null;
    private static volatile ServerLevel traceLevel = null;
    public static long traceTime() { ServerLevel l = traceLevel; return l == null ? -1 : l.getGameTime(); }
    public static long mobSeed, fallSeed, itemSeed, shuffleSeed;
    public static int counter;
    public static final Map<Entity, Integer> INDEX = new WeakHashMap<>();

    // ---- the draw trace (-Ddt.trace=id,id|all; off by default): out/<id>.trace, the same lines as the Rust runner's DT_TRACE ----
    public static volatile Object traced;
    /** Unit DT10 (-Ddt.tracemob=true): the trace follows the first entity random of the mob counter instead of Level.random. */
    public static volatile Object tracedMob; static final boolean TRACE_MOB = Boolean.getBoolean("dt.tracemob");
    private static Writer traceOut;
    private static final java.util.Set<String> SKIP = java.util.Set.of("net.minecraft.class_5820", "net.minecraft.class_6566", "net.minecraft.class_5819",
        "net.minecraft.class_6672", "ai.forgeaip.dt.DtMod");
    public static void traceLine(String l) { if (traceOut == null) return; try { traceOut.write(l); traceOut.write('\n'); } catch (Exception e) { traceOut = null; } }
    public static void traceDraw(int bits, int v) {
        StringBuilder b = new StringBuilder("D ").append(bits).append(' ').append(v);
        StackWalker.getInstance().walk(fs -> { fs.filter(f -> !SKIP.contains(f.getClassName()) && !f.getMethodName().startsWith("handler$")).limit(4)
            .forEach(f -> b.append(' ').append(f.getClassName()).append('.').append(f.getMethodName()).append(':').append(f.getLineNumber())); return null; });
        traceLine(b.toString());
    }

    /** The runner's game rules, set again before every scenario (a scenario's own "rules" would otherwise stay for the next ones). */
    static final String[] RULES = {"gamerule doMobSpawning false", "gamerule doWeatherCycle false", "gamerule doDaylightCycle false",
        "gamerule doTraderSpawning false", "gamerule doPatrolSpawning false", "gamerule doInsomnia false", "gamerule randomTickSpeed 3"};

    private JsonObject req;
    private Path out;
    private final List<JsonObject> scenarios = new ArrayList<>();
    private int si = -1, step, wait = 0, phase = 0;   // phase 0 init, 1 reset wait, 2 steps, 3 done
    private JsonArray dumps;
    private ServerLevel lvl;
    private long startNs;

    @Override
    public void onInitialize() {
        String f = System.getProperty("dt.request");
        if (f == null || f.isEmpty()) return;
        try {
            req = JsonParser.parseString(Files.readString(Path.of(f))).getAsJsonObject();
            out = Path.of(req.get("out").getAsString());
            for (JsonElement e : req.getAsJsonArray("scenarios")) scenarios.add(e.getAsJsonObject());
        } catch (Exception e) { LOG.error("dt: bad request {}", f, e); return; }
        ServerLifecycleEvents.SERVER_STARTED.register(s -> { lvl = s.overworld(); levelRandom = lvl.random; traceLevel = lvl; startNs = System.nanoTime(); });
        ServerTickEvents.END_SERVER_TICK.register(this::tick);
        ServerTickEvents.START_SERVER_TICK.register(s -> { if (traceOut != null && lvl != null) traceLine("T " + lvl.getGameTime()); });
    }

    // ---- seeding (mixins) ----
    static long lcg(long s) { return s * 6364136223846793005L + 1442695040888963407L; }
    public static void onEntity(Entity e, EntityType<?> type, RandomSource random) {
        if (e instanceof Player) return;
        INDEX.put(e, counter++);
        if (type == EntityType.ITEM || type == EntityType.EXPERIENCE_ORB) { itemSeed = lcg(itemSeed); random.setSeed(itemSeed); }
        else if (type == EntityType.FALLING_BLOCK) { fallSeed = lcg(fallSeed); random.setSeed(fallSeed); }
        else { mobSeed = lcg(mobSeed); random.setSeed(mobSeed); if (TRACE_MOB && traceOut != null && tracedMob == null) tracedMob = random; }
        // Seeding 8 (unit DT10): a mob's UUID is drawn from the unseeded random before the reseed above; it is set to the Rust server's
        // (mob/mod.rs Mob::new: most bits 0x4000 | id, least Long.MIN_VALUE) so the UUIDs a save holds (AngryAt, an arrow's Owner) compare
        if (e instanceof net.minecraft.world.entity.Mob) e.setUUID(new java.util.UUID(0x4000L | e.getId(), Long.MIN_VALUE));
    }
    /** Seeding 5 (mixin.ShufflingSeed): every new ShufflingList's random from the fourth counter (Rust: Ents.shuffle_rng). */
    public static void onShuffling(RandomSource random) { shuffleSeed = lcg(shuffleSeed); random.setSeed(shuffleSeed); }
    public static boolean inArea(ChunkPos p) { return p.x >= -2 && p.x <= 2 && p.z >= -2 && p.z <= 2; }
    @SuppressWarnings("unchecked")
    public static void normalize(List<?> list) {
        List<Object> l = (List<Object>) list;
        l.removeIf(o -> !inArea(((ChunkAndHolderAccess) o).dt$chunk().getPos()));
        l.sort(Comparator.comparingInt((Object o) -> ((ChunkAndHolderAccess) o).dt$chunk().getPos().z).thenComparingInt(o -> ((ChunkAndHolderAccess) o).dt$chunk().getPos().x));
    }

    // ---- the scenario loop ----
    private void cmd(MinecraftServer s, String line) {
        CommandSourceStack src = s.createCommandSourceStack().withSuppressedOutput().withPermission(4);
        String l = line.startsWith("/") ? line.substring(1) : line;
        traceLine("C " + l);
        s.getCommands().performPrefixedCommand(src, l);
    }

    private void tick(MinecraftServer s) {
        if (lvl == null || phase == 3) return;
        try { loop(s); } catch (Exception e) {
            LOG.error("dt: scenario {} failed", si >= 0 && si < scenarios.size() ? id(scenarios.get(si)) : "-", e);
            if (si >= 0 && si < scenarios.size()) { JsonObject o = new JsonObject(); o.addProperty("error", e.toString()); dumps.add(o); finish(); }
            else { phase = 3; s.halt(false); }
        }
    }

    private static String id(JsonObject sc) { return sc.get("id").getAsString(); }

    private void loop(MinecraftServer s) throws Exception {
        if (phase == 0) {
            for (String c : RULES) cmd(s, c);
            for (String c : new String[]{"difficulty normal", "weather clear", "time set 6000", "forceload add -32 -32 47 47", "tick rate 200"}) cmd(s, c);
            FakePlayer.get(lvl);   // made now, so its entity id is not drawn inside a scenario
            phase = 1; wait = 40; si = -1; next(s); return;
        }
        if (wait > 0) { wait--; if (wait > 0) return; }
        if (phase == 1) {
            // every chunk in -2..2 must tick blocks and entities (ServerChunkCache.tickChunks: isNaturalSpawningAllowed and
            // shouldTickBlocksAt) before a scenario starts: forceload reaches entity ticking a few hundred ticks after startup, and
            // until then tickChunk's Level.random draws depend on how far the loading got (the first scenario was not repeatable)
            if (!allTicking() && waited++ < 4000) return;
            if (waited >= 4000) LOG.warn("dt: chunks -2..2 not all ticking, starting anyway");
            waited = 0;
            start(s); return;
        }
        if (phase == 2) { runSteps(s); }
    }

    private int waited = 0;
    private boolean allTicking() {
        for (int x = -2; x <= 2; x++) for (int z = -2; z <= 2; z++) {
            ChunkPos p = new ChunkPos(x, z);
            if (!lvl.isNaturalSpawningAllowed(p) || !lvl.shouldTickBlocksAt(p.toLong()) || lvl.getChunkSource().getChunkNow(x, z) == null) return false;
        }
        return true;
    }

    /** The next scenario: reset the area, then wait. */
    private void next(MinecraftServer s) throws Exception {
        si++;
        if (si >= scenarios.size()) {
            JsonObject d = new JsonObject(); d.addProperty("scenarios", scenarios.size()); d.addProperty("seconds", (System.nanoTime() - startNs) / 1e9);
            Files.writeString(out.resolve("done.json"), d.toString());
            phase = 3; s.halt(false); return;
        }
        active = false;
        List<Entity> gone = new ArrayList<>();
        for (Entity e : lvl.getAllEntities()) if (!(e instanceof Player)) gone.add(e);
        for (Entity e : gone) e.discard();
        // stone y -16..-1 in two fills (the fill limit 32768): every scenario box lies above y -16 (the Rust test nextfix_scenarios_inside_the_reset);
        // the n3_dt13 pools reach y -11, and water left under the floor keeps section -16..-1 randomly ticking for the next scenario
        cmd(s, "fill -16 -16 -16 31 -9 31 minecraft:stone");
        cmd(s, "fill -16 -8 -16 31 -1 31 minecraft:stone");
        for (int z = -16; z < 32; z += 16) cmd(s, "fill -16 0 " + z + " 31 31 " + (z + 15) + " minecraft:air");
        BoundingBox all = new BoundingBox(-32, -64, -32, 47, 319, 47);
        lvl.getBlockTicks().clearArea(all); lvl.getFluidTicks().clearArea(all);
        phase = 1; wait = Math.max(wait, 10);
    }

    private void start(MinecraftServer s) throws Exception {
        JsonObject sc = scenarios.get(si);
        long seed = sc.has("seed") ? sc.get("seed").getAsLong() : 1L;
        for (String c : RULES) cmd(s, c);
        // anything the reset left behind (items it dropped, ticks it scheduled) goes before the seeds are set
        List<Entity> gone = new ArrayList<>();
        for (Entity e : lvl.getAllEntities()) if (!(e instanceof Player)) gone.add(e);
        for (Entity e : gone) e.discard();
        BoundingBox all = new BoundingBox(-32, -64, -32, 47, 319, 47);
        lvl.getBlockTicks().clearArea(all); lvl.getFluidTicks().clearArea(all);
        s.getWorldData().overworldData().setGameTime(T0);
        lvl.setDayTime(T0);
        lvl.random.setSeed(seed);
        ((LevelAccess) lvl).dt$setRandValue((int) seed);
        mobSeed = seed + 1000; fallSeed = seed + 2000; itemSeed = seed + 3000; shuffleSeed = seed + 4000; counter = 0; INDEX.clear();
        ai.forgeaip.dt.mixin.SensorAccess.dt$random().setSeed(seed + 5000);   // Sensor.RANDOM (static, clock-seeded): each sensor's first scan offset
        ai.forgeaip.dt.mixin.EntityCounter.dt$counter().set(ENTITY_BASE - 1);
        lvl.getRandomSequences().clear();   // the loot tables' random sequences start afresh from the world seed (1) in every scenario
        active = true;
        String tr = System.getProperty("dt.trace", "");
        if (java.util.Arrays.asList(tr.split(",")).stream().anyMatch(x -> x.equals("all") || x.equals(id(sc)))) {
            traceOut = Files.newBufferedWriter(out.resolve(id(sc) + ".trace"), StandardCharsets.UTF_8); traced = TRACE_MOB ? null : lvl.random; tracedMob = null;
        }
        dumps = new JsonArray();
        if (sc.has("rules")) for (Map.Entry<String, JsonElement> r : sc.getAsJsonObject("rules").entrySet()) cmd(s, "gamerule " + r.getKey() + " " + r.getValue().getAsString());
        if (sc.has("setup")) for (JsonElement c : sc.getAsJsonArray("setup")) cmd(s, c.getAsString());
        dumps.add(dump(sc, "setup"));
        step = 0; phase = 2;
        runSteps(s);
    }

    private void runSteps(MinecraftServer s) throws Exception {
        JsonObject sc = scenarios.get(si);
        JsonArray steps = sc.has("steps") ? sc.getAsJsonArray("steps") : new JsonArray();
        // a "ticks" step whose wait just ran out ends here
        if (step > 0 && steps.get(step - 1).getAsJsonObject().has("ticks") && wait == 0 && pendingTicks) { pendingTicks = false; dumps.add(dump(sc, "ticks")); }
        if (pendingMove && wait == 0) {
            if (moveAt < moveLeft.size()) { DtPlayer.entry(moveLeft.get(moveAt++)); wait = 1; return; }
            pendingMove = false; dumps.add(dump(sc, "move"));
        }
        while (step < steps.size()) {
            JsonObject st = steps.get(step).getAsJsonObject();
            step++;
            if (st.has("ticks")) { int n = st.get("ticks").getAsInt(); if (n <= 0) { dumps.add(dump(sc, "ticks")); continue; } wait = n; pendingTicks = true; return; }
            if (st.has("run")) { for (JsonElement c : st.getAsJsonArray("run")) cmd(s, c.getAsString()); dumps.add(dump(sc, "run")); continue; }
            // unit DT11: a real player that moves (DtPlayer): join, the per-tick packets of a `move` step (one tick after each entry), leave
            if (st.has("join")) { long seed = sc.has("seed") ? sc.get("seed").getAsLong() : 1L; DtPlayer.join(s, lvl, st.getAsJsonObject("join"), seed); dumps.add(dump(sc, "join")); continue; }
            if (st.has("leave")) { DtPlayer.leave(s); dumps.add(dump(sc, "leave")); continue; }
            if (st.has("move")) { moveLeft = st.getAsJsonArray("move"); moveAt = 0; if (moveLeft.size() == 0) { dumps.add(dump(sc, "move")); continue; } DtPlayer.entry(moveLeft.get(moveAt++)); wait = 1; pendingMove = true; return; }
            String kind = st.has("use_on") ? "use_on" : st.has("use") ? "use" : st.has("break") ? "break" : st.has("interact") ? "interact" : st.has("attack") ? "attack" : null;
            if (kind == null) throw new IllegalArgumentException("unknown step " + st);
            act(kind, st.getAsJsonObject(kind));
            dumps.add(dump(sc, kind));
        }
        finish();
    }
    private boolean pendingTicks = false, pendingMove = false;
    private JsonArray moveLeft; private int moveAt;
    private int warm = 0;
    /** Every chunk -2..2 block ticking (ServerChunkCache.tickChunks lists it) and entity ticking (isNaturalSpawningAllowed: tickChunk runs). */
    private boolean areaTicking() {
        for (int x = -2; x <= 2; x++) for (int z = -2; z <= 2; z++) {
            net.minecraft.world.level.ChunkPos p = new net.minecraft.world.level.ChunkPos(x, z);
            if (!lvl.getChunkSource().isPositionTicking(p.toLong()) || !lvl.isNaturalSpawningAllowed(p)) return false;
        }
        return true;
    }

    private void finish() {
        try {
            JsonObject sc = scenarios.get(si);
            JsonObject o = new JsonObject(); o.addProperty("id", id(sc)); o.add("steps", dumps);
            try (Writer w = Files.newBufferedWriter(out.resolve(id(sc) + ".json"), StandardCharsets.UTF_8)) { w.write(o.toString()); }
            LOG.info("dt: {} done ({} dumps)", id(sc), dumps.size());
            if (traceOut != null) { traced = null; tracedMob = null; traceOut.close(); traceOut = null; }
            DtPlayer.leave(lvl.getServer());
            active = false; pendingTicks = false; pendingMove = false;
            next(lvl.getServer());
        } catch (Exception e) { LOG.error("dt: finish", e); phase = 3; lvl.getServer().halt(false); }
    }

    // ---- player actions ----
    private static double[] arr(JsonObject o, String k, double[] d) {
        if (!o.has(k)) return d;
        JsonArray a = o.getAsJsonArray(k); double[] r = new double[a.size()];
        for (int i = 0; i < r.length; i++) r[i] = a.get(i).getAsDouble();
        return r;
    }
    public static double[] faceHit(String face) {
        return switch (face) { case "down" -> new double[]{0.5, 0, 0.5}; case "up" -> new double[]{0.5, 1, 0.5}; case "north" -> new double[]{0.5, 0.5, 0};
            case "south" -> new double[]{0.5, 0.5, 1}; case "west" -> new double[]{0, 0.5, 0.5}; default -> new double[]{1, 0.5, 0.5}; };
    }
    private void act(String kind, JsonObject a) {
        FakePlayer fp = FakePlayer.get(lvl);
        if (fp.isRemoved()) ((ai.forgeaip.dt.mixin.EntityAccess) fp).dt$unsetRemoved();
        fp.getInventory().clearContent();
        ItemStack st = ItemStack.EMPTY;
        if (a.has("item")) st = new ItemStack(BuiltInRegistries.ITEM.get(ResourceLocation.parse(a.get("item").getAsString())), a.has("count") ? a.get("count").getAsInt() : 1);
        fp.setItemInHand(InteractionHand.MAIN_HAND, st);
        double[] p = arr(a, "player", new double[]{0.5, 0, 0.5});
        float yaw = a.has("yaw") ? a.get("yaw").getAsFloat() : 0f, pitch = a.has("pitch") ? a.get("pitch").getAsFloat() : 0f;
        fp.moveTo(p[0], p[1], p[2], yaw, pitch);
        fp.setYHeadRot(yaw);
        fp.setShiftKeyDown(a.has("sneak") && a.get("sneak").getAsBoolean());
        double[] pos = arr(a, "pos", new double[]{0, 0, 0});
        BlockPos bp = BlockPos.containing(pos[0], pos[1], pos[2]);
        switch (kind) {
            case "use_on" -> {
                String face = a.has("face") ? a.get("face").getAsString() : "up";
                double[] h = arr(a, "hit", faceHit(face));
                BlockHitResult hit = new BlockHitResult(new Vec3(bp.getX() + h[0], bp.getY() + h[1], bp.getZ() + h[2]), Direction.byName(face), bp, false);
                fp.gameMode.useItemOn(fp, lvl, st, InteractionHand.MAIN_HAND, hit);
            }
            case "use" -> fp.gameMode.useItem(fp, lvl, st, InteractionHand.MAIN_HAND);
            // unit DT8: Player.interactOn / Player.attack on the entity of type `target` nearest to the player (the first in spawn order on a tie)
            case "interact", "attack" -> {
                net.minecraft.world.entity.Entity best = null; double bd = Double.MAX_VALUE;
                EntityType<?> ty = BuiltInRegistries.ENTITY_TYPE.get(ResourceLocation.parse(a.get("target").getAsString()));
                for (net.minecraft.world.entity.Entity e : lvl.getAllEntities()) {
                    if (e.getType() != ty || e.isRemoved()) continue;
                    double d = e.position().distanceToSqr(p[0], p[1], p[2]);
                    if (d < bd || (d == bd && best != null && e.getId() < best.getId())) { bd = d; best = e; }
                }
                // unit DT10: an attack as a player that has held the item for a while (mixin.LivingAccess): its modifiers applied, full strength
                if (kind.equals("attack")) { ((ai.forgeaip.dt.mixin.LivingAccess) fp).dt$detectEquipmentUpdates(); ((ai.forgeaip.dt.mixin.LivingAccess) fp).dt$setAttackStrengthTicker(100); }
                if (best != null) {
                    if (kind.equals("attack")) fp.attack(best);
                    // unit DT14: `at` (relative to the entity) = the client's INTERACT_AT first (ArmorStand.interactAt), then INTERACT when it passed
                    else if (a.has("at")) { double[] at = arr(a, "at", new double[]{0, 0, 0}); if (!best.interactAt(fp, new Vec3(at[0], at[1], at[2]), InteractionHand.MAIN_HAND).consumesAction()) fp.interactOn(best, InteractionHand.MAIN_HAND); }
                    else fp.interactOn(best, InteractionHand.MAIN_HAND);
                }
            }
            default -> fp.gameMode.destroyBlock(bp);
        }
        fp.getInventory().clearContent();
        fp.setShiftKeyDown(false);
        // unit DT10: the action player leaves after its action, as the Rust runner's player does (a disconnected player is removed:
        // a mob that targets it or remembers its hit lets go, Entity.isAlive false); the next action brings it back
        fp.setRemoved(net.minecraft.world.entity.Entity.RemovalReason.UNLOADED_WITH_PLAYER);
    }

    // ---- the dump ----
    public static JsonElement js(Tag t) {
        if (t instanceof CompoundTag c) { JsonObject o = new JsonObject(); for (String k : new TreeSet<>(c.getAllKeys())) o.add(k, js(c.get(k))); return o; }
        if (t instanceof CollectionTag<?> l) { JsonArray a = new JsonArray(); for (Object x : l) a.add(js((Tag) x)); return a; }
        if (t instanceof NumericTag n) return new JsonPrimitive(n.getAsNumber());
        return new JsonPrimitive(t.getAsString());
    }
    private static String key(int x, int y, int z) { return x + "," + y + "," + z; }

    private JsonObject dump(JsonObject sc, String what) {
        JsonArray b = sc.getAsJsonArray("box");
        int x0 = b.get(0).getAsInt(), y0 = b.get(1).getAsInt(), z0 = b.get(2).getAsInt(), x1 = b.get(3).getAsInt(), y1 = b.get(4).getAsInt(), z1 = b.get(5).getAsInt();
        JsonObject o = new JsonObject();
        o.addProperty("what", what);
        o.addProperty("time", lvl.getGameTime());
        JsonObject blocks = new JsonObject();
        BlockPos.MutableBlockPos m = new BlockPos.MutableBlockPos();
        for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) for (int x = x0; x <= x1; x++) {
            BlockState st = lvl.getBlockState(m.set(x, y, z));
            if (!st.isAir()) blocks.addProperty(key(x, y, z), BlockStateParser.serialize(st));
        }
        o.add("blocks", blocks);
        JsonObject bes = new JsonObject();
        JsonArray ticks = new JsonArray(), fticks = new JsonArray();
        for (int cz = z0 >> 4; cz <= z1 >> 4; cz++) for (int cx = x0 >> 4; cx <= x1 >> 4; cx++) {
            LevelChunk ch = lvl.getChunk(cx, cz);
            CompoundTag t = ChunkSerializer.write(lvl, ch);
            for (Tag e : t.getList("block_entities", Tag.TAG_COMPOUND)) {
                CompoundTag c = (CompoundTag) e;
                int x = c.getInt("x"), y = c.getInt("y"), z = c.getInt("z");
                if (x < x0 || x > x1 || y < y0 || y > y1 || z < z0 || z > z1) continue;
                bes.add(key(x, y, z), js(c));
            }
            for (int k = 0; k < 2; k++) {
                ListTag l = t.getList(k == 0 ? "block_ticks" : "fluid_ticks", Tag.TAG_COMPOUND);
                for (Tag e : l) {
                    CompoundTag c = (CompoundTag) e;
                    int x = c.getInt("x"), y = c.getInt("y"), z = c.getInt("z");
                    if (x < x0 || x > x1 || y < y0 || y > y1 || z < z0 || z > z1) continue;
                    (k == 0 ? ticks : fticks).add(js(c));
                }
            }
        }
        o.add("bes", bes); o.add("ticks", ticks); o.add("fluid_ticks", fticks);
        JsonArray ents = new JsonArray();
        List<Entity> es = new ArrayList<>();
        for (Entity e : lvl.getAllEntities()) {
            if (e instanceof Player || e.isRemoved()) continue;
            double x = e.getX(), y = e.getY(), z = e.getZ();
            if (x < x0 || x >= x1 + 1 || y < y0 || y >= y1 + 1 || z < z0 || z >= z1 + 1) continue;
            es.add(e);
        }
        es.sort(Comparator.comparingInt(e -> INDEX.getOrDefault(e, Integer.MAX_VALUE)));
        for (Entity e : es) {
            CompoundTag t = new CompoundTag();
            e.saveWithoutId(t);
            JsonObject j = new JsonObject();
            j.addProperty("type", EntityType.getKey(e.getType()).toString());
            j.addProperty("k", INDEX.getOrDefault(e, -1));
            j.add("nbt", js(t));
            ents.add(j);
        }
        JsonObject pj = DtPlayer.dump();   // unit DT11: the moving player, if one joined
        if (pj != null) ents.add(pj);
        o.add("entities", ents);
        return o;
    }
}
