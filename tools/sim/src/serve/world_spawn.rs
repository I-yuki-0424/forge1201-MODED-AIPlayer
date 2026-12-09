//! The initial world spawn of a new overworld (TASK-20261208-094, docs/proposed/sim-real/unit-worldspawn.md): MinecraftServer.setInitialSpawn
//! without the debug level and the bonus chest. Climate.SpawnFinder (findSpawnPosition over OverworldBiomeBuilder.spawnTarget on the
//! RandomState's climate sampler: the origin, then radialSearch(2048, 512) and radialSearch(512, 32)) picks a chunk; the spawn is that chunk's
//! (8, getSpawnHeight = 64, 8) until the 11 x 11 chunk spiral finds a chunk where PlayerRespawnLogic.getSpawnPosInChunk gives a cell.
//! Each chunk the spiral asks for is brought to FULL as serve's generation does (wgen.rs gen_chunks: its 3 x 3 decorated, sorted by (cz, cx),
//! every chunk at CARVERS with its structures' Beardifier input), on its own WorldGen (the server makes its own later).
use super::wgen::{settings, Source};
use crate::data::{Kind, NO_SHAPE};
use crate::wg::biome::quantize;
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::Hm;
use crate::wg::feature::Decorator;
use crate::wg::structure::place::Placer;
use crate::wg::WorldGen;

/// Climate.Parameter.distance(long).
fn dist(p: (i64, i64), l: i64) -> i64 { let m = l - p.1; let n = p.0 - l; if m > 0 { m } else { n.max(0) } }
fn span(a: f32, b: f32) -> (i64, i64) { (quantize(a), quantize(b)) }

/// OverworldBiomeBuilder.spawnTarget: temperature, humidity, continentalness, erosion, depth, weirdness (offset 0).
fn spawn_target() -> [[(i64, i64); 6]; 2] {
    let (full, inland, zero) = (span(-1.0, 1.0), span(-0.11, 0.55), span(0.0, 0.0));
    // Parameter.span(inlandContinentalness, FULL_RANGE): (inland.min, full.max)
    let cont = (inland.0, full.1);
    [[full, full, cont, full, zero, span(-1.0, -0.16)], [full, full, cont, full, zero, span(0.16, 1.0)]]
}

/// Climate.SpawnFinder.getSpawnPositionAndFitness.
fn fitness(wg: &WorldGen, targets: &[[(i64, i64); 6]; 2], i: i32, j: i32) -> i64 {
    let r = (i as i64 * i as i64 + j as i64 * j as i64) as f64 / (2500.0f64 * 2500.0);
    // (long)((double)Mth.square(10000.0F) * Math.pow(r, 2.0))
    let l = (100_000_000.0f64 * (r * r)) as i64;
    let mut t = wg.climate(i >> 2, 0, j >> 2);
    t[4] = 0;
    let m = targets.iter().map(|p| (0..6).map(|k| { let d = dist(p[k], t[k]); d.wrapping_mul(d) }).fold(0i64, |a, b| a.wrapping_add(b))).min().unwrap_or(i64::MAX);
    l.wrapping_add(m)
}

/// Climate.findSpawnPosition (Climate.SpawnFinder): the block x, z.
pub fn find_spawn_position(wg: &WorldGen) -> (i32, i32) {
    let targets = spawn_target();
    let mut best: ((i32, i32), i64) = ((0, 0), fitness(wg, &targets, 0, 0));
    for (f, g) in [(2048.0f32, 512.0f32), (512.0, 32.0)] {
        let (mut h, mut i) = (0.0f32, g);
        let (bx, bz) = best.0;
        while i <= f {
            let j = bx.wrapping_add(((h as f64).sin() * i as f64) as i32);
            let k = bz.wrapping_add(((h as f64).cos() * i as f64) as i32);
            let r = fitness(wg, &targets, j, k);
            if r < best.1 { best = ((j, k), r); }
            h += g / i;
            if h as f64 > std::f64::consts::PI * 2.0 { h = 0.0; i += g; }
        }
    }
    best.0
}

/// Block.isFaceFull(state.getCollisionShape(level, pos), Direction.UP): the boxes reaching y = 1 cover the whole top face.
fn top_face_full(s: S) -> bool {
    let d = &bs().d;
    let b = d.block(s);
    let boxes: Vec<[f64; 6]> = if b.coll != NO_SHAPE { d.shapes.get(b.coll as usize).cloned().unwrap_or_default() } else if b.kind == Kind::Solid { vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] } else { vec![] };
    let top: Vec<&[f64; 6]> = boxes.iter().filter(|c| c[4] >= 1.0).collect();
    if top.is_empty() { return false; }
    let mut xs: Vec<f64> = vec![0.0, 1.0];
    let mut zs: Vec<f64> = vec![0.0, 1.0];
    for c in &top { for v in [c[0], c[3]] { if v > 0.0 && v < 1.0 { xs.push(v); } } for v in [c[2], c[5]] { if v > 0.0 && v < 1.0 { zs.push(v); } } }
    xs.sort_by(|a, b| a.total_cmp(b)); zs.sort_by(|a, b| a.total_cmp(b));
    for xw in xs.windows(2) { for zw in zs.windows(2) {
        if xw[1] <= xw[0] || zw[1] <= zw[0] { continue; }
        let (mx, mz) = ((xw[0] + xw[1]) / 2.0, (zw[0] + zw[1]) / 2.0);
        if !top.iter().any(|c| c[0] <= mx && mx <= c[3] && c[2] <= mz && mz <= c[5]) { return false; }
    } }
    true
}

/// Chunk (cx, cz) at FULL: its 3 x 3 decorated (wgen.rs gen_chunks' order).
fn full(dec: &mut Decorator, features: bool, cx: i32, cz: i32) {
    let mut order: Vec<(i32, i32)> = vec![];
    for dz in -1..=1 { for dx in -1..=1 {
        let c = (cx + dx, cz + dz);
        if !dec.w.chunks.get(&c).map_or(false, |f| f.decorated) { order.push(c); }
    } }
    order.sort_by_key(|c| (c.1, c.0));
    for &(x, z) in &order { for dz in -1..=1 { for dx in -1..=1 {
        let c = (x + dx, z + dz);
        if dec.w.chunks.contains_key(&c) { continue; }
        if features && !dec.beards.contains_key(&c) { if let Some(pl) = dec.structures.as_ref() { let b = pl.st.beard(c.0, c.1); dec.beards.insert(c, b); } }
    } } }
    dec.ensure(cx, cz);
    for &(x, z) in &order { dec.decorate(x, z); }
}

/// PlayerRespawnLogic.getSpawnPosInChunk (getOverworldRespawnPos for every column, x then z, of the chunk; no ceiling).
fn spawn_pos_in_chunk(dec: &mut Decorator, features: bool, cx: i32, cz: i32) -> Option<[i32; 3]> {
    full(dec, features, cx, cz);
    let c = dec.w.chunks.get_mut(&(cx, cz))?;
    let min_y = c.min_y;
    let b = bs();
    for x in 0..16 { for z in 0..16 {
        // ChunkAccess.getHeight = getFirstAvailable - 1
        let k = c.first_available(Hm::MotionBlocking, x, z) - 1;
        if k < min_y { continue; }
        let l = c.first_available(Hm::WorldSurface, x, z) - 1;
        if l <= k && l > c.first_available(Hm::OceanFloor, x, z) - 1 { continue; }
        let mut m = k + 1;
        while m >= min_y {
            let s = c.get(x, m, z);
            if b.fluid(s) { break; }
            if top_face_full(s) { return Some([cx * 16 + x, m + 1, cz * 16 + z]); }
            m -= 1;
        }
    } }
    None
}

/// MinecraftServer.setInitialSpawn on a generator: the spawn cell (x, y, z).
pub fn initial_spawn(wg: &WorldGen, features: bool, settings_id: &str) -> Result<[i32; 3], String> {
    let (sx, sz) = find_spawn_position(wg);
    let (ccx, ccz) = (sx >> 4, sz >> 4);
    let mut spawn = [ccx * 16 + 8, 64, ccz * 16 + 8];
    let mut dec = Decorator::new(wg)?;
    dec.cache = crate::wg::gcache::Cache::open(wg.rs.seed, &wg.dim, settings_id);
    if features { dec.structures = Some(Placer::new(wg)); }
    let (mut j, mut k, mut l, mut m) = (0i32, 0i32, 0i32, -1i32);
    for _ in 0..121 {
        if (-5..=5).contains(&j) && (-5..=5).contains(&k) {
            if let Some(p) = spawn_pos_in_chunk(&mut dec, features, ccx + j, ccz + k) { spawn = p; break; }
        }
        if j == k || j < 0 && j == -k || j > 0 && j == 1 - k { let o = l; l = -m; m = o; }
        j += l;
        k += m;
    }
    Ok(spawn)
}

/// The world spawn of the world in folder `root` as vanilla has it: level.dat's Data.SpawnX/Y/Z when the world has them (an initialized world),
/// else the initial spawn of a new world (level.dat's WorldGenSettings; `server_seed` when it has none). None for a flat or debug overworld
/// (not ported: SIM_SPAWN stays the way to place those).
pub fn vanilla_spawn(root: &str, server_seed: i64) -> Result<Option<[i32; 3]>, String> {
    let l = if root.is_empty() { None } else { crate::rsupport::read_gz_nbt(&format!("{root}/level.dat")) };
    if let Some(d) = l.as_ref().and_then(|l| l.get("Data")) {
        if let (Some(x), Some(y), Some(z)) = (d.get("SpawnX"), d.get("SpawnY"), d.get("SpawnZ")) { return Ok(Some([x.int() as i32, y.int() as i32, z.int() as i32])); }
    }
    let (seed, src, features) = settings(root, super::dims::OVERWORLD, server_seed);
    let Source::Noise(s) = src else { return Ok(None) };
    let wg = WorldGen::new(seed, "minecraft:overworld", Some(&s))?;
    initial_spawn(&wg, features, &s).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The REAL server's level.dat SpawnX/Y/Z per seed (scripts/wg/spawn_oracle.sh, 2026-12-10; the table of unit-worldspawn.md).
    const REAL: &[(i64, [i32; 3])] = &[
        (104826413787301492, [-96, 67, 336]),
        (1082013240725284109, [0, 77, 0]),
        (1, [112, 67, 176]),
        (123456789, [64, 68, -48]),
        (-1273358801984586228, [-112, 106, -32]),
        (-1, [448, 72, 112]),
        (176112173816964294, [0, 57, 0]),
        (-2122723119857412842, [0, 72, 0]),
        (-2127548840023625897, [272, 97, -224]),
        (2183260714802031086, [144, 66, -224]),
        (-224369133467338658, [-32, 68, 48]),
        (-2288347723189789748, [0, 68, 0]),
        (2881319413658426512, [0, 66, 32]),
        (3101525815118948855, [0, 76, 0]),
        (-3217767375545668423, [0, 64, 112]),
        (3466388674783428812, [0, 65, 0]),
        (-3787938015361664871, [16, 69, 0]),
        (42, [-32, 81, 0]),
        (-4478838892722203142, [0, 66, 0]),
        (-4868116279633443435, [0, 74, 0]),
        (492616077280625494, [272, 67, 0]),
        (5267211198458701401, [16, 87, 0]),
        (-5280079951902735668, [0, 74, 0]),
        (-5394121754121179656, [0, 64, 32]),
        (-5453055785745549264, [16, 81, 80]),
        (6197580434362453401, [0, 88, 0]),
        (-6260910299219824153, [-48, 67, 80]),
        (6484167704111602101, [0, 123, 0]),
        (6787335518947524859, [0, 132, 0]),
        (6911554112844058535, [-478, 68, 17]),
        (7108870174250507893, [16, 67, -48]),
        (7231798053515843605, [0, 98, 0]),
        (7334367504543075630, [0, 75, 0]),
        (7429636410057809290, [-208, 70, 128]),
        (7537244530522855402, [96, 72, 64]),
        (7777777, [0, 64, 0]),
        (-7817549791644433260, [416, 69, 480]),
        (-8034250419589610173, [0, 131, 0]),
        (-8105238146665096906, [0, 93, 0]),
        (-8515792169566397787, [0, 70, 0]),
        (8538981767008857261, [32, 102, -96]),
        (-8548706111282507099, [32, 88, -64]),
        (-857048361871967149, [0, 156, 0]),
        (-8623151481083366631, [0, 71, 0]),
        (8947174757638454848, [0, 67, 0]),
        (9000000000000000000, [0, 88, 0]),
        (9208748567382084859, [0, 70, 0]),
        (-987654321987654321, [0, 64, 32]),
    ];
    #[test]
    fn worldspawn_matches_real_server() {
        let only: Option<i64> = std::env::var("WS_SEED").ok().and_then(|v| v.parse().ok());
        let mut bad = vec![];
        for &(seed, want) in REAL {
            if only.is_some_and(|o| o != seed) { continue; }
            let wg = WorldGen::new(seed, "minecraft:overworld", None).unwrap();
            let got = initial_spawn(&wg, true, "minecraft:overworld").unwrap();
            println!("WORLDSPAWN {seed} real {want:?} sim {got:?} {}", if got == want { "ok" } else { "DIFF" });
            if got != want { bad.push(seed); }
        }
        assert!(bad.is_empty(), "spawn differs for {bad:?}");
    }
    #[test]
    fn worldspawn_spawn_target_quantized() {
        let t = spawn_target();
        assert_eq!(t[0][2], (-1100, 10000));
        assert_eq!(t[0][5], (-10000, -1600));
        assert_eq!(t[1][5], (1600, 10000));
    }
}
