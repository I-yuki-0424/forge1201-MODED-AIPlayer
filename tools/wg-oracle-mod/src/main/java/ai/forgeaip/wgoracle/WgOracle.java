package ai.forgeaip.wgoracle;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import it.unimi.dsi.fastutil.longs.LongSet;
import java.io.IOException;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.minecraft.commands.arguments.blocks.BlockStateParser;
import net.minecraft.core.BlockPos;
import net.minecraft.world.Container;
import net.minecraft.world.RandomizableContainer;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.Tag;
import net.minecraft.core.Holder;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.DensityFunction;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.NoiseRouter;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.level.levelgen.structure.PoolElementStructurePiece;
import net.minecraft.world.level.levelgen.structure.Structure;
import net.minecraft.world.level.levelgen.structure.StructurePiece;
import net.minecraft.world.level.levelgen.structure.StructureStart;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * World generation oracle (docs/proposed/fabric-engine/wg-oracle.md). With -Dwgoracle.request=FILE the server, once started (before its
 * first tick; the spawn search and the start region are switched off by mixin.NoSpawnPrep), reads the request
 * {"dimension": "minecraft:overworld", "out": DIR, "chunks": [[cx, cz], ...], "featuresOrder": [[cx, cz], ...], "samples": [[x, y, z], ...],
 * "quarts": [[qx, qy, qz], ...]}
 * and writes into DIR: density.json (NoiseRouter values and biome per sample), STAGE/CX_CZ.json per chunk for the stages noise, surface,
 * carvers, features, full, post, structures.json and done.json; then it stops the server.
 *
 * Stages are taken breadth-first: every requested chunk is brought to NOISE and copied, then every one to SURFACE, and so on. No pyramid
 * step needs a neighbour at its own or a later status, so a chunk is never past the stage when it is copied. FEATURES writes into the
 * 3 x 3 around a chunk: the features pass therefore runs over the requested chunks and their ring of neighbours and copies afterwards,
 * so each requested chunk holds its own decoration and that of all eight neighbours (the state the saved world has). A feature reads the
 * blocks its neighbours' features wrote before it, so the result depends on the order: the request's "featuresOrder" (oracle.sh: each
 * area from its centre outwards, as the server's ticket levels do around the spawn) comes first, the rest sorted by (cz, cx); done.json
 * records the order used.
 * full = getChunk(FULL) as the server hands it out; post = after LevelChunk.postProcessGeneration (what a chunk has once it ticked).
 */
public final class WgOracle implements ModInitializer {
    private static final Logger LOG = LoggerFactory.getLogger("wgoracle");
    static final String[] FIELDS = {"finalDensity", "initialDensityWithoutJaggedness", "temperature", "vegetation", "continents", "erosion",
            "depth", "ridges", "barrierNoise", "fluidLevelFloodedness", "fluidLevelSpread", "lava", "veinToggle", "veinRidged", "veinGap"};

    @Override
    public void onInitialize() {
        String req = System.getProperty("wgoracle.request");
        if (req == null || req.isEmpty()) return;
        ServerLifecycleEvents.SERVER_STARTED.register(server -> {
            try {
                run(server, Path.of(req));
            } catch (Throwable t) {
                LOG.error("wgoracle failed", t);
            } finally {
                server.halt(false);
            }
        });
    }

    private static void run(MinecraftServer server, Path reqFile) throws IOException {
        JsonObject req = JsonParser.parseString(Files.readString(reqFile)).getAsJsonObject();
        String dim = req.has("dimension") ? req.get("dimension").getAsString() : "minecraft:overworld";
        Path out = Path.of(req.has("out") ? req.get("out").getAsString() : "/out");
        ServerLevel level = server.getLevel(ResourceKey.create(Registries.DIMENSION, ResourceLocation.parse(dim)));
        if (level == null) throw new IllegalArgumentException("no dimension " + dim);
        Files.createDirectories(out);
        long t0 = System.nanoTime();
        List<int[]> samples = triples(req, "samples");
        List<int[]> quarts = triples(req, "quarts");
        writeDensity(level, out.resolve("density.json"), samples, quarts);
        LOG.info("density: {} samples, {} quarts", samples.size(), quarts.size());
        if (req.has("biomeParameters")) writeBiomeParameters(out.resolve("biome_parameters.json"));

        List<ChunkPos> chunks = new ArrayList<>();
        if (req.has("chunks")) for (JsonElement e : req.getAsJsonArray("chunks")) {
            JsonArray a = e.getAsJsonArray();
            chunks.add(new ChunkPos(a.get(0).getAsInt(), a.get(1).getAsInt()));
        }
        ServerChunkCache cache = level.getChunkSource();
        String[] names = {"noise", "surface", "carvers"};
        ChunkStatus[] statuses = {ChunkStatus.NOISE, ChunkStatus.SURFACE, ChunkStatus.CARVERS};
        for (int s = 0; s < names.length; s++) {
            for (ChunkPos p : chunks) {
                ChunkAccess c = cache.getChunk(p.x, p.z, statuses[s], true);
                writeChunk(level, c, names[s], out);
            }
            LOG.info("stage {} done", names[s]);
            if (s == 0) writeBeard(level, chunks, out.resolve("beard.json"));
        }
        // the features pass: first the chunks of the request's "featuresOrder" in that order, then the rest of the requested chunks and
        // their ring sorted by (cz, cx)
        Set<Long> ring = new LinkedHashSet<>();
        if (req.has("featuresOrder")) for (JsonElement e : req.getAsJsonArray("featuresOrder")) {
            JsonArray a = e.getAsJsonArray();
            ring.add(ChunkPos.asLong(a.get(0).getAsInt(), a.get(1).getAsInt()));
        }
        List<ChunkPos> rest = new ArrayList<>();
        for (ChunkPos p : chunks) for (int dz = -1; dz <= 1; dz++) for (int dx = -1; dx <= 1; dx++) rest.add(new ChunkPos(p.x + dx, p.z + dz));
        rest.sort(Comparator.<ChunkPos>comparingInt(p -> p.z).thenComparingInt(p -> p.x));
        for (ChunkPos p : rest) ring.add(p.toLong());
        List<ChunkPos> order = new ArrayList<>();
        for (long l : ring) order.add(new ChunkPos(l));
        for (ChunkPos p : order) cache.getChunk(p.x, p.z, ChunkStatus.FEATURES, true);
        for (ChunkPos p : chunks) writeChunk(level, cache.getChunk(p.x, p.z, ChunkStatus.FEATURES, true), "features", out);
        LOG.info("stage features done ({} chunks decorated)", order.size());
        // the entities the structure pieces put into each requested chunk at FEATURES (before SPAWN adds spawnOriginalMobs; unit W9)
        JsonObject sents = new JsonObject();
        for (ChunkPos p : chunks) {
            ChunkAccess c = cache.getChunk(p.x, p.z, ChunkStatus.FEATURES, true);
            JsonArray list = new JsonArray();
            if (c instanceof ProtoChunk pc) for (CompoundTag t : pc.getEntities()) {
                JsonObject e = new JsonObject();
                e.addProperty("id", t.getString("id"));
                ListTag pos = t.getList("Pos", Tag.TAG_DOUBLE);
                JsonArray pa = new JsonArray(); for (int i = 0; i < pos.size(); i++) pa.add(pos.getDouble(i));
                e.add("pos", pa);
                list.add(e);
            }
            sents.add(p.x + "_" + p.z, list);
        }
        Files.writeString(out.resolve("structure_entities.json"), sents.toString() + "\n");
        // the entities generation put into each requested chunk (structure pieces at FEATURES, spawnOriginalMobs at SPAWN), as the
        // ProtoChunk holds them before FULL hands them to the level (unit W8)
        JsonObject ents = new JsonObject();
        for (ChunkPos p : chunks) {
            ChunkAccess c = cache.getChunk(p.x, p.z, ChunkStatus.SPAWN, true);
            JsonArray list = new JsonArray();
            if (c instanceof ProtoChunk pc) for (CompoundTag t : pc.getEntities()) {
                JsonObject e = new JsonObject();
                e.addProperty("id", t.getString("id"));
                ListTag pos = t.getList("Pos", Tag.TAG_DOUBLE);
                JsonArray pa = new JsonArray(); for (int i = 0; i < pos.size(); i++) pa.add(pos.getDouble(i));
                e.add("pos", pa);
                ListTag rot = t.getList("Rotation", Tag.TAG_FLOAT);
                JsonArray ra = new JsonArray(); for (int i = 0; i < rot.size(); i++) ra.add(rot.getFloat(i));
                e.add("rot", ra);
                e.addProperty("nbt", t.toString());
                list.add(e);
            }
            ents.add(p.x + "_" + p.z, list);
        }
        Files.writeString(out.resolve("entities.json"), ents.toString() + "\n");
        LOG.info("stage entities done");
        List<LevelChunk> full = new ArrayList<>();
        for (ChunkPos p : chunks) {
            LevelChunk c = (LevelChunk) cache.getChunk(p.x, p.z, ChunkStatus.FULL, true);
            full.add(c);
            writeChunk(level, c, "full", out);
        }
        LOG.info("stage full done");
        for (LevelChunk c : full) c.postProcessGeneration();
        for (LevelChunk c : full) writeChunk(level, c, "post", out);
        LOG.info("stage post done");
        writeStructures(level, chunks, out.resolve("structures.json"));
        writeContainers(level, full, out.resolve("containers.json"));

        JsonObject done = new JsonObject();
        done.addProperty("seed", Long.toString(level.getSeed()));
        done.addProperty("dimension", dim);
        done.addProperty("chunks", chunks.size());
        done.addProperty("samples", samples.size());
        done.addProperty("quarts", quarts.size());
        JsonArray ord = new JsonArray();
        for (ChunkPos p : order) { JsonArray a = new JsonArray(); a.add(p.x); a.add(p.z); ord.add(a); }
        done.add("featuresOrder", ord);
        done.addProperty("seconds", (System.nanoTime() - t0) / 1e9);
        Files.writeString(out.resolve("done.json"), done.toString() + "\n");
        LOG.info("wgoracle: all written to {}", out);
    }

    private static List<int[]> triples(JsonObject req, String key) {
        List<int[]> r = new ArrayList<>();
        if (req.has(key)) for (JsonElement e : req.getAsJsonArray(key)) {
            JsonArray a = e.getAsJsonArray();
            r.add(new int[] {a.get(0).getAsInt(), a.get(1).getAsInt(), a.get(2).getAsInt()});
        }
        return r;
    }

    private static String biomeName(Holder<Biome> h) {
        return h.unwrapKey().map(k -> k.location().toString()).orElse("?");
    }

    // biome_parameters.json: every MultiNoiseBiomeSourceParameterList preset (overworld, nether) in list order, each entry
    // [tmin, tmax, hmin, hmax, cmin, cmax, emin, emax, dmin, dmax, wmin, wmax, offset, "biome"] (quantized longs)
    private static void writeBiomeParameters(Path file) throws IOException {
        StringBuilder b = new StringBuilder("{");
        boolean first = true;
        for (var e : MultiNoiseBiomeSourceParameterList.knownPresets().entrySet()) {
            if (!first) b.append(',');
            first = false;
            b.append('"').append(e.getKey().id()).append("\":[");
            boolean f2 = true;
            for (var pair : e.getValue().values()) {
                if (!f2) b.append(',');
                f2 = false;
                Climate.ParameterPoint p = pair.getFirst();
                b.append('[');
                for (Climate.Parameter q : List.of(p.temperature(), p.humidity(), p.continentalness(), p.erosion(), p.depth(), p.weirdness()))
                    b.append(q.min()).append(',').append(q.max()).append(',');
                b.append(p.offset()).append(",\"").append(pair.getSecond().location()).append("\"]");
            }
            b.append(']');
        }
        b.append("}\n");
        Files.writeString(file, b.toString(), StandardCharsets.UTF_8);
    }

    private static void writeDensity(ServerLevel level, Path file, List<int[]> samples, List<int[]> quarts) throws IOException {
        RandomState rs = level.getChunkSource().randomState();
        NoiseRouter r = rs.router();
        DensityFunction[] fs = {r.finalDensity(), r.initialDensityWithoutJaggedness(), r.temperature(), r.vegetation(), r.continents(),
                r.erosion(), r.depth(), r.ridges(), r.barrierNoise(), r.fluidLevelFloodednessNoise(), r.fluidLevelSpreadNoise(), r.lavaNoise(),
                r.veinToggle(), r.veinRidged(), r.veinGap()};
        ChunkGenerator gen = level.getChunkSource().getGenerator();
        Climate.Sampler sampler = rs.sampler();
        StringBuilder b = new StringBuilder(1 << 20);
        b.append("{\"seed\":\"").append(level.getSeed()).append("\",\"dimension\":\"").append(level.dimension().location()).append("\",\"fields\":[");
        for (int i = 0; i < FIELDS.length; i++) b.append(i == 0 ? "" : ",").append('"').append(FIELDS[i]).append('"');
        b.append("],\"climateFields\":[\"temperature\",\"humidity\",\"continentalness\",\"erosion\",\"depth\",\"weirdness\"],\"samples\":[\n");
        for (int i = 0; i < samples.size(); i++) {
            int[] p = samples.get(i);
            DensityFunction.SinglePointContext ctx = new DensityFunction.SinglePointContext(p[0], p[1], p[2]);
            b.append("{\"pos\":[").append(p[0]).append(',').append(p[1]).append(',').append(p[2]).append("],\"v\":[");
            for (int j = 0; j < fs.length; j++) b.append(j == 0 ? "" : ",").append(num(fs[j].compute(ctx)));
            b.append("],");
            quart(b, gen, sampler, p[0] >> 2, p[1] >> 2, p[2] >> 2);
            b.append('}').append(i + 1 < samples.size() ? ",\n" : "\n");
        }
        b.append("],\"quarts\":[\n");
        for (int i = 0; i < quarts.size(); i++) {
            int[] q = quarts.get(i);
            b.append("{\"q\":[").append(q[0]).append(',').append(q[1]).append(',').append(q[2]).append("],");
            quart(b, gen, sampler, q[0], q[1], q[2]);
            b.append('}').append(i + 1 < quarts.size() ? ",\n" : "\n");
        }
        b.append("]}\n");
        Files.writeString(file, b);
    }

    private static void quart(StringBuilder b, ChunkGenerator gen, Climate.Sampler sampler, int qx, int qy, int qz) {
        Climate.TargetPoint t = sampler.sample(qx, qy, qz);
        b.append("\"biome\":\"").append(biomeName(gen.getBiomeSource().getNoiseBiome(qx, qy, qz, sampler))).append("\",\"climate\":[")
                .append(t.temperature()).append(',').append(t.humidity()).append(',').append(t.continentalness()).append(',')
                .append(t.erosion()).append(',').append(t.depth()).append(',').append(t.weirdness()).append(']');
    }

    private static String num(double d) {
        if (Double.isNaN(d)) return "\"NaN\"";
        if (Double.isInfinite(d)) return d > 0 ? "\"Infinity\"" : "\"-Infinity\"";
        return Double.toString(d);
    }

    private static String esc(String s) {
        return s.replace("\\", "\\\\").replace("\"", "\\\"");
    }

    /** One chunk at one stage: palette, blocks by section (an int = the whole section is that entry), heightmaps, biomes. */
    private static void writeChunk(ServerLevel level, ChunkAccess c, String stage, Path out) throws IOException {
        Path dir = out.resolve(stage);
        Files.createDirectories(dir);
        ChunkPos p = c.getPos();
        Map<BlockState, Integer> pal = new LinkedHashMap<>();
        StringBuilder blocks = new StringBuilder(1 << 18);
        LevelChunkSection[] secs = c.getSections();
        int[] idx = new int[4096];
        for (int si = 0; si < secs.length; si++) {
            LevelChunkSection s = secs[si];
            boolean uniform = true;
            for (int y = 0; y < 16; y++) for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++) {
                BlockState st = s.getBlockState(x, y, z);
                Integer k = pal.get(st);
                if (k == null) { k = pal.size(); pal.put(st, k); }
                int i = (y * 16 + z) * 16 + x;
                idx[i] = k;
                if (idx[i] != idx[0]) uniform = false;
            }
            blocks.append(si == 0 ? "" : ",\n");
            if (uniform) blocks.append(idx[0]);
            else {
                blocks.append('[');
                for (int i = 0; i < 4096; i++) blocks.append(i == 0 ? "" : ",").append(idx[i]);
                blocks.append(']');
            }
        }
        StringBuilder b = new StringBuilder(blocks.length() + 32768);
        b.append("{\"chunk\":[").append(p.x).append(',').append(p.z).append("],\"stage\":\"").append(stage)
                .append("\",\"status\":\"").append(BuiltInRegistries.CHUNK_STATUS.getKey(c.getPersistedStatus()))
                .append("\",\"minY\":").append(c.getMinBuildHeight()).append(",\"height\":").append(c.getHeight())
                .append(",\"order\":\"index = (y*16 + z)*16 + x within a section; sections bottom-up\",\n\"palette\":[");
        int n = 0;
        for (BlockState st : pal.keySet()) b.append(n++ == 0 ? "" : ",").append('"').append(esc(BlockStateParser.serialize(st))).append('"');
        b.append("],\n\"sections\":[\n").append(blocks).append("],\n\"heightmaps\":{");
        n = 0;
        for (Map.Entry<Heightmap.Types, Heightmap> e : c.getHeightmaps()) {
            b.append(n++ == 0 ? "" : ",").append('"').append(e.getKey().getSerializationKey()).append("\":[");
            for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++) b.append(z + x == 0 ? "" : ",").append(e.getValue().getFirstAvailable(x, z));
            b.append(']');
        }
        // biomes: quart grid, index = (qy*4 + qz)*4 + qx with qy from the bottom of the chunk
        Map<String, Integer> bpal = new LinkedHashMap<>();
        StringBuilder bi = new StringBuilder();
        int qMin = c.getMinBuildHeight() >> 2, qH = c.getHeight() >> 2;
        for (int qy = 0; qy < qH; qy++) for (int qz = 0; qz < 4; qz++) for (int qx = 0; qx < 4; qx++) {
            String name = biomeName(c.getNoiseBiome((p.x << 2) + qx, qMin + qy, (p.z << 2) + qz));
            Integer k = bpal.computeIfAbsent(name, x -> bpal.size());
            bi.append(bi.length() == 0 ? "" : ",").append(k);
        }
        b.append("},\n\"biomePalette\":[");
        n = 0;
        for (String s : bpal.keySet()) b.append(n++ == 0 ? "" : ",").append('"').append(s).append('"');
        b.append("],\n\"biomes\":[").append(bi).append("]}\n");
        Files.writeString(dir.resolve(p.x + "_" + p.z + ".json"), b);
    }

    // beard.json: the Beardifier's inputs of each chunk's NOISE stage, as Beardifier.forStructuresInChunk collects them, in its order:
    // {"cx_cz": {"rigids": [[minX, minY, minZ, maxX, maxY, maxZ, "adaptation", groundLevelDelta], ...], "junctions": [[x, groundY, z], ...]}}
    private static void writeBeard(ServerLevel level, List<ChunkPos> chunks, Path file) throws IOException {
        StringBuilder b = new StringBuilder("{");
        int n = 0;
        for (ChunkPos p : chunks) {
            int i = p.getMinBlockX(), j = p.getMinBlockZ();
            StringBuilder r = new StringBuilder(), jn = new StringBuilder();
            for (StructureStart st : level.structureManager().startsForStructure(p, s -> s.terrainAdaptation() != net.minecraft.world.level.levelgen.structure.TerrainAdjustment.NONE)) {
                String ad = st.getStructure().terrainAdaptation().getSerializedName();
                for (StructurePiece sp : st.getPieces()) {
                    if (!sp.isCloseToChunk(p, 12)) continue;
                    if (sp instanceof PoolElementStructurePiece pe) {
                        if (pe.getElement().getProjection() == net.minecraft.world.level.levelgen.structure.pools.StructureTemplatePool.Projection.RIGID)
                            r.append(r.length() == 0 ? "" : ",").append(rigid(pe.getBoundingBox(), ad, pe.getGroundLevelDelta()));
                        for (net.minecraft.world.level.levelgen.structure.pools.JigsawJunction jj : pe.getJunctions()) {
                            int k = jj.getSourceX(), l = jj.getSourceZ();
                            if (k > i - 12 && l > j - 12 && k < i + 15 + 12 && l < j + 15 + 12)
                                jn.append(jn.length() == 0 ? "" : ",").append('[').append(k).append(',').append(jj.getSourceGroundY()).append(',').append(l).append(']');
                        }
                    } else r.append(r.length() == 0 ? "" : ",").append(rigid(sp.getBoundingBox(), ad, 0));
                }
            }
            b.append(n++ == 0 ? "\n" : ",\n").append('"').append(p.x).append('_').append(p.z).append("\":{\"rigids\":[").append(r)
                    .append("],\"junctions\":[").append(jn).append("]}");
        }
        Files.writeString(file, b.append("\n}\n").toString(), StandardCharsets.UTF_8);
    }

    private static String rigid(BoundingBox bb, String ad, int delta) {
        return "[" + bb.minX() + "," + bb.minY() + "," + bb.minZ() + "," + bb.maxX() + "," + bb.maxY() + "," + bb.maxZ() + ",\"" + ad + "\"," + delta + "]";
    }

    private static void writeStructures(ServerLevel level, List<ChunkPos> chunks, Path file) throws IOException {
        Registry<Structure> reg = level.registryAccess().registryOrThrow(Registries.STRUCTURE);
        ServerChunkCache cache = level.getChunkSource();
        StringBuilder b = new StringBuilder("{\n");
        int n = 0;
        for (ChunkPos p : chunks) {
            ChunkAccess c = cache.getChunk(p.x, p.z, ChunkStatus.FULL, true);
            b.append(n++ == 0 ? "" : ",\n").append('"').append(p.x).append('_').append(p.z).append("\":[");
            // starts referenced by this chunk (STRUCTURE_REFERENCES: every start whose box reaches into the chunk), by structure id
            Map<String, List<StructureStart>> found = new java.util.TreeMap<>();
            for (Map.Entry<Structure, LongSet> e : c.getAllReferences().entrySet()) {
                String id = String.valueOf(reg.getKey(e.getKey()));
                long[] refs = e.getValue().toLongArray();
                java.util.Arrays.sort(refs);
                for (long l : refs) {
                    ChunkPos sp = new ChunkPos(l);
                    StructureStart s = cache.getChunk(sp.x, sp.z, ChunkStatus.STRUCTURE_STARTS, true).getStartForStructure(e.getKey());
                    if (s != null && s.isValid()) found.computeIfAbsent(id, k -> new ArrayList<>()).add(s);
                }
            }
            int m = 0;
            for (Map.Entry<String, List<StructureStart>> e : found.entrySet()) for (StructureStart s : e.getValue()) {
                b.append(m++ == 0 ? "\n" : ",\n").append("{\"structure\":\"").append(e.getKey()).append("\",\"start\":[")
                        .append(s.getChunkPos().x).append(',').append(s.getChunkPos().z).append("],\"box\":").append(box(s.getBoundingBox()))
                        .append(",\"pieces\":[");
                int k = 0;
                for (StructurePiece pc : s.getPieces()) {
                    b.append(k++ == 0 ? "" : ",").append("{\"type\":\"").append(BuiltInRegistries.STRUCTURE_PIECE.getKey(pc.getType()))
                            .append("\",\"box\":").append(box(pc.getBoundingBox())).append(",\"orientation\":\"")
                            .append(pc.getOrientation() == null ? "none" : pc.getOrientation().getSerializedName()).append("\",\"depth\":")
                            .append(pc.getGenDepth());
                    if (pc instanceof PoolElementStructurePiece pe) b.append(",\"element\":\"").append(esc(pe.getElement().toString())).append('"');
                    b.append('}');
                }
                b.append("]}");
            }
            b.append("]");
        }
        b.append("\n}\n");
        Files.writeString(file, b);
    }

    /** containers.json (unit W9): every RandomizableContainer with a LootTable in the requested chunks, (y, z, x) order, before and after
     *  RandomizableContainer.unpackLootTable(null) (LootTable.fill with the seed): the table, the seed, the size and every non-empty slot as
     *  ItemStack.save writes it. Runs after every other dump (an exploration map's structure search may generate more chunks). */
    private static void writeContainers(ServerLevel level, List<LevelChunk> full, Path file) throws IOException {
        JsonObject all = new JsonObject();
        for (LevelChunk c : full) {
            List<BlockPos> ps = new ArrayList<>(c.getBlockEntities().keySet());
            ps.sort(Comparator.<BlockPos>comparingInt(BlockPos::getY).thenComparingInt(BlockPos::getZ).thenComparingInt(BlockPos::getX));
            JsonArray list = new JsonArray();
            for (BlockPos bp : ps) {
                BlockEntity be = c.getBlockEntity(bp);
                if (!(be instanceof RandomizableContainer rc) || !(be instanceof Container ct) || rc.getLootTable() == null) continue;
                JsonObject e = new JsonObject();
                JsonArray pa = new JsonArray(); pa.add(bp.getX()); pa.add(bp.getY()); pa.add(bp.getZ());
                e.add("pos", pa);
                e.addProperty("type", String.valueOf(BuiltInRegistries.BLOCK_ENTITY_TYPE.getKey(be.getType())));
                e.addProperty("block", String.valueOf(BuiltInRegistries.BLOCK.getKey(be.getBlockState().getBlock())));
                e.addProperty("table", rc.getLootTable().location().toString());
                e.addProperty("seed", Long.toString(rc.getLootTableSeed()));
                e.addProperty("size", ct.getContainerSize());
                rc.unpackLootTable(null);
                JsonArray items = new JsonArray();
                for (int i = 0; i < ct.getContainerSize(); i++) {
                    ItemStack st = ct.getItem(i);
                    if (st.isEmpty()) continue;
                    JsonArray it = new JsonArray(); it.add(i); it.add(st.save(level.registryAccess()).toString());
                    items.add(it);
                }
                e.add("items", items);
                list.add(e);
            }
            all.add(c.getPos().x + "_" + c.getPos().z, list);
        }
        Files.writeString(file, all.toString() + "\n");
        LOG.info("stage containers done");
    }

    private static String box(BoundingBox bb) {
        return "[" + bb.minX() + "," + bb.minY() + "," + bb.minZ() + "," + bb.maxX() + "," + bb.maxY() + "," + bb.maxZ() + "]";
    }
}
