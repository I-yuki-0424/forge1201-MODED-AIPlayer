//! Structures (unit W4 of TASK-20261203-089, docs/proposed/fabric-engine/unit-W4.md): ChunkStatus STRUCTURE_STARTS and STRUCTURE_REFERENCES and
//! the Beardifier's input of the NOISE stage.
//!   placement: StructurePlacement (random_spread with its spread types, concentric_rings with ChunkGeneratorStructureState's ring positions
//!   and their biome search, the four frequency reduction methods, exclusion zones); ChunkGenerator.createStructures (the weighted pick
//!   among a set's structures) and tryGenerateStructure; Structure.generate (findGenerationPoint, the biome check at the stub's position).
//!   Starts are ported per structure type in their own files (mineshaft.rs, fortress.rs, simple.rs); the jigsaw types are not (see the unit doc).
//!   ChunkGenerator.createReferences (every start within 8 chunks whose box reaches the chunk) and Beardifier.forStructuresInChunk.
//! The data (structures, structure sets, template sizes) is data/wgs-1.21.1.json, made by gen_wgs.py from the server jar.
pub mod fortress;
pub mod jigsaw;
pub mod jungle;
pub mod mansion;
pub mod mineshaft;
pub mod monument;
pub mod mspieces;
pub mod nfpieces;
pub mod pieces;
pub mod place;
pub mod post;
pub mod shpieces;
pub mod simple;
pub mod stronghold;
pub mod templates;
pub mod tmpl;

use super::chunk::{Adapt, Beard};
use super::rand::Rng;
use super::WorldGen;
use crate::json::J;
use std::cell::RefCell;
use std::collections::HashMap;

const RAW: &str = include_str!("../../../data/wgs-1.21.1.json");
/// The structure data (data/wgs-1.21.1.json), parsed once.
pub fn data() -> &'static J {
    static D: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    D.get_or_init(|| crate::json::parse(RAW).unwrap_or(J::Null))
}

/// A BoundingBox: [minX, minY, minZ, maxX, maxY, maxZ].
pub type BB = [i32; 6];
/// new BoundingBox(a..f): the constructor sorts each axis (it logs inverted bounds and swaps them).
pub fn bb(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> BB { [a.min(d), b.min(e), c.min(f), a.max(d), b.max(e), c.max(f)] }
pub fn intersects(a: &BB, b: &BB) -> bool { a[3] >= b[0] && a[0] <= b[3] && a[5] >= b[2] && a[2] <= b[5] && a[4] >= b[1] && a[1] <= b[4] }
/// BoundingBox.intersects(minX, minZ, maxX, maxZ).
pub fn intersects_xz(a: &BB, x0: i32, z0: i32, x1: i32, z1: i32) -> bool { a[3] >= x0 && a[0] <= x1 && a[5] >= z0 && a[2] <= z1 }
pub fn moved(b: &BB, x: i32, y: i32, z: i32) -> BB { [b[0] + x, b[1] + y, b[2] + z, b[3] + x, b[4] + y, b[5] + z] }
/// BoundingBox.encapsulatingBoxes.
pub fn encapsulate<'a>(it: impl Iterator<Item = &'a BB>) -> Option<BB> {
    let mut o: Option<BB> = None;
    for b in it { o = Some(match o { None => *b, Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2]), a[3].max(b[3]), a[4].max(b[4]), a[5].max(b[5])] }); }
    o
}
/// BoundingBox.getCenter.
pub fn center(b: &BB) -> [i32; 3] { [b[0] + (b[3] - b[0] + 1) / 2, b[1] + (b[4] - b[1] + 1) / 2, b[2] + (b[5] - b[2] + 1) / 2] }
/// BoundingBox.orientBox.
#[allow(clippy::too_many_arguments)]
pub fn orient_box(i: i32, j: i32, k: i32, l: i32, m: i32, n: i32, o: i32, p: i32, q: i32, d: Dir) -> BB {
    match d {
        Dir::North => bb(i + l, j + m, k - q + 1 + n, i + o - 1 + l, j + p - 1 + m, k + n),
        Dir::West => bb(i - q + 1 + n, j + m, k + l, i + n, j + p - 1 + m, k + o - 1 + l),
        Dir::East => bb(i + n, j + m, k + l, i + q - 1 + n, j + p - 1 + m, k + o - 1 + l),
        Dir::South => bb(i + l, j + m, k + n, i + o - 1 + l, j + p - 1 + m, k + q - 1 + n),
    }
}
/// StructurePiece.makeBoundingBox.
pub fn make_box(i: i32, j: i32, k: i32, d: Dir, l: i32, m: i32, n: i32) -> BB {
    if d.z_axis() { bb(i, j, k, i + l - 1, j + m - 1, k + n - 1) } else { bb(i, j, k, i + n - 1, j + m - 1, k + l - 1) }
}

/// A horizontal Direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir { North, East, South, West }
impl Dir {
    /// Direction.Plane.HORIZONTAL.getRandomDirection (Util.getRandom over NORTH, EAST, SOUTH, WEST).
    pub fn random(r: &mut Rng) -> Dir { [Dir::North, Dir::East, Dir::South, Dir::West][r.next_int_b(4) as usize] }
    pub fn z_axis(self) -> bool { matches!(self, Dir::North | Dir::South) }
    pub fn name(self) -> &'static str { match self { Dir::North => "north", Dir::East => "east", Dir::South => "south", Dir::West => "west" } }
}

/// What a piece type keeps for its postProcess (the fields its constructor draws).
#[derive(Clone, Debug, PartialEq)]
pub enum K {
    None,
    /// MineshaftPieces: the type (mesa) and the piece's own fields.
    Ms { mesa: bool, v: mineshaft::Ms },
    /// NetherFortressPieces: the piece class, isNeedingChest, BridgeEndFiller.selfSeed.
    Nf { kind: fortress::Nf, chest: bool, seed: i32 },
    /// StrongholdPieces: the class and the fields its constructor draws.
    Sh(stronghold::ShData),
    /// ScatteredFeaturePiece: width, height, depth, heightPosition (-1 until postProcess sets it, unit W5) and the piece's placed-once
    /// flags (unit W5: chests, traps, witch).
    Scattered { w: i32, h: i32, d: i32, hpos: i32, flags: u8 },
    /// TemplateStructurePiece: the template, its position, rotation (Rotation ordinal), mirror (Mirror ordinal), rotation pivot and the
    /// type's own fields its placement reads (unit W5).
    Template { name: String, pos: [i32; 3], rot: u8, mirror: u8, pivot: [i32; 3], x: Tx },
    /// PoolElementStructurePiece: the element (as its toString), position, rotation, ground level delta, projection and junctions (x, ground y, z),
    /// and the element itself (unit W5).
    Pool { el: String, pos: [i32; 3], rot: u8, gld: i32, rigid: bool, junctions: Vec<[i32; 3]>, elem: jigsaw::El },
    /// OceanMonumentPieces.MonumentBuilding: its room graph and child pieces (unit W7).
    Om(Box<monument::Building>),
}
/// The fields of a TemplateStructurePiece type that only its placement reads (unit W5).
#[derive(Clone, Debug, PartialEq)]
pub enum Tx {
    None,
    /// EndCityPiece: overwrite (STRUCTURE_BLOCK ignored instead of STRUCTURE_AND_AIR).
    EndCity { ow: bool },
    /// OceanRuinPiece: integrity, isLarge, warm.
    Ruin { integrity: f32, large: bool, warm: bool },
    /// RuinedPortalPiece: vertical placement and Properties.
    Portal { placement: String, cold: bool, mossiness: f32, air_pocket: bool, overgrown: bool, vines: bool, blackstone: bool },
    /// ShipwreckPiece: isBeached.
    Ship { beached: bool },
}
/// A StructurePiece: its registry id, box, orientation, genDepth and the type's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece { pub id: &'static str, pub bb: BB, pub o: Option<Dir>, pub depth: i32, pub k: K }
/// A valid StructureStart: the structure, its start chunk, the references counter and the pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct Start { pub id: String, pub cx: i32, pub cz: i32, pub pieces: Vec<Piece> }
impl Start {
    /// StructureStart.getBoundingBox: the pieces' box, Structure.adjustBoundingBox (inflated by 12 when the structure adapts the terrain).
    pub fn bb(&self) -> BB {
        let b = encapsulate(self.pieces.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
        if adaptation(&self.id) != Adapt::None { [b[0] - 12, b[1] - 12, b[2] - 12, b[3] + 12, b[4] + 12, b[5] + 12] } else { b }
    }
}
/// The structure's terrain_adaptation.
pub fn adaptation(id: &str) -> Adapt { Adapt::parse(data().get("structures").get(id).get("terrain_adaptation").s()) }
/// StructurePieceAccessor.findCollisionPiece over the pieces so far.
pub fn collides(pieces: &[Piece], b: &BB) -> bool { pieces.iter().any(|p| intersects(&p.bb, b)) }
/// StructurePiecesBuilder.offsetPiecesVertically.
pub fn offset_vertically(pieces: &mut [Piece], i: i32) {
    for p in pieces.iter_mut() {
        p.bb = moved(&p.bb, 0, i, 0);
        match &mut p.k {
            K::Template { pos, .. } | K::Pool { pos, .. } => pos[1] += i,
            // MineShaftRoom.move moves childEntranceBoxes too (unit W5)
            K::Ms { v: mineshaft::Ms::Room { entrances }, .. } => for e in entrances.iter_mut() { *e = moved(e, 0, i, 0); },
            _ => {}
        }
    }
}
/// StructurePiecesBuilder.moveBelowSeaLevel.
pub fn move_below_sea_level(pieces: &mut [Piece], i: i32, j: i32, r: &mut Rng, k: i32) -> i32 {
    let l = i - k;
    let b = encapsulate(pieces.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
    let mut m = (b[4] - b[1] + 1) + j + 1;
    if m < l { m += r.next_int_b(l - m); }
    let n = m - b[4];
    offset_vertically(pieces, n);
    n
}
/// StructurePiecesBuilder.moveInsideHeights.
pub fn move_inside_heights(pieces: &mut [Piece], r: &mut Rng, i: i32, j: i32) {
    let b = encapsulate(pieces.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
    let k = j - i + 1 - (b[4] - b[1] + 1);
    let l = if k > 1 { i + r.next_int_b(k) } else { i };
    offset_vertically(pieces, l - b[1]);
}

/// Heightmap.Types of the generation stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hm { WorldSurfaceWg, OceanFloorWg }
fn is_air(s: &str) -> bool { s == "minecraft:air" || s == "minecraft:cave_air" || s == "minecraft:void_air" }
fn is_fluid(s: &str) -> bool { s.starts_with("minecraft:water") || s.starts_with("minecraft:lava") }

/// Structure.GenerationContext: the generator, the seed, the chunk and its WorldgenRandom (setLargeFeatureSeed(seed, cx, cz)).
pub struct Ctx<'a> { pub wg: &'a WorldGen, pub seed: i64, pub cx: i32, pub cz: i32, pub rng: Rng }
impl<'a> Ctx<'a> {
    pub fn new(wg: &'a WorldGen, seed: i64, cx: i32, cz: i32) -> Ctx<'a> {
        let mut rng = Rng::legacy(0);
        rng.set_large_feature_seed(seed, cx, cz);
        Ctx { wg, seed, cx, cz, rng }
    }
    pub fn sea_level(&self) -> i32 { if self.wg.flat.is_some() { -63 } else { self.wg.rs.settings.sea_level } }
    pub fn min_y(&self) -> i32 { self.wg.rs.settings.min_y }
    /// ChunkGenerator.getBaseHeight.
    pub fn base_height(&self, x: i32, z: i32, t: Hm) -> i32 {
        match t {
            Hm::WorldSurfaceWg => self.wg.base_height(x, z, &|s| !is_air(s)),
            Hm::OceanFloorWg => self.wg.base_height(x, z, &|s| !is_air(s) && !is_fluid(s)),
        }
    }
    /// ChunkGenerator.getBaseColumn: the column's states from the noise bottom (settings min_y) up, no structures.
    pub fn base_column(&self, x: i32, z: i32) -> Vec<String> {
        if let Some(f) = &self.wg.flat { return f.column.clone(); }
        let w = self.wg.rs.settings.cell_width;
        let mut nc = super::chunk::NoiseChunk::new(1, &self.wg.rs, x.div_euclid(w) * w, z.div_euclid(w) * w, Beard::default());
        nc.column(x, z, &|_| false).1
    }
    /// ChunkGenerator.getFirstOccupiedHeight.
    pub fn first_occupied(&self, x: i32, z: i32, t: Hm) -> i32 { self.base_height(x, z, t) - 1 }
    /// Structure.getLowestY(context, x, z, width, depth): the lowest of the four corners' WORLD_SURFACE_WG heights.
    pub fn lowest_y(&self, i: i32, j: i32, k: i32, l: i32) -> i32 {
        let h = [self.first_occupied(i, j, Hm::WorldSurfaceWg), self.first_occupied(i, j + l, Hm::WorldSurfaceWg),
            self.first_occupied(i + k, j, Hm::WorldSurfaceWg), self.first_occupied(i + k, j + l, Hm::WorldSurfaceWg)];
        h[0].min(h[1]).min(h[2].min(h[3]))
    }
    /// Structure.onTopOfChunkCenter's position.
    pub fn top_of_center(&self, t: Hm) -> [i32; 3] {
        let (x, z) = ((self.cx << 4) + 8, (self.cz << 4) + 8);
        [x, self.first_occupied(x, z, t), z]
    }
}

/// What a structure type's findGenerationPoint returns: the stub's position (for the biome check) and a builder run only after the check.
pub struct Stub<'b> { pub pos: [i32; 3], pub build: Box<dyn FnOnce(&mut Ctx) -> Vec<Piece> + 'b> }

/// Structure.generate for structure `id` at the context's chunk: findGenerationPoint by type, the biome check at the stub (isValidBiome), the
/// pieces; None when the start is invalid. `ported` is false for the types not ported yet (the jigsaw structures and the others listed in the doc).
pub fn generate(ctx: &mut Ctx, id: &str) -> Result<Option<Start>, String> {
    let s = data().get("structures").get(id);
    let stub = match s.get("type").s() {
        "minecraft:mineshaft" => Some(mineshaft::find(ctx, s.get("mineshaft_type").s() == "mesa")),
        "minecraft:fortress" => Some(fortress::find(ctx)),
        "minecraft:buried_treasure" => simple::buried_treasure(ctx),
        "minecraft:swamp_hut" => simple::swamp_hut(ctx),
        "minecraft:desert_pyramid" => simple::scattered(ctx, "minecraft:tedp", 21, 21, 21, 15, 21),
        "minecraft:jungle_temple" => simple::scattered(ctx, "minecraft:tejp", 12, 15, 12, 10, 15),
        "minecraft:igloo" => simple::igloo(ctx),
        "minecraft:jigsaw" => jigsaw::find(ctx, s),
        "minecraft:stronghold" => Some(stronghold::find(ctx)),
        "minecraft:nether_fossil" => templates::nether_fossil(ctx, s),
        "minecraft:shipwreck" => templates::shipwreck(ctx, s.get("is_beached").b()),
        "minecraft:ocean_ruin" => templates::ocean_ruin(ctx, s),
        "minecraft:ruined_portal" => templates::ruined_portal(ctx, s),
        "minecraft:end_city" => templates::end_city(ctx),
        "minecraft:ocean_monument" => simple::monument(ctx),
        "minecraft:woodland_mansion" => mansion::find(ctx),
        t => return Err(format!("structure type {t} not ported")),
    };
    let Some(stub) = stub else { return Ok(None) };
    let [x, y, z] = stub.pos;
    let biome = ctx.wg.biome_at(x >> 2, y >> 2, z >> 2);
    if !s.get("biomes").arr().iter().any(|b| b.s() == biome) { return Ok(None); }
    let pieces = (stub.build)(ctx);
    Ok(if pieces.is_empty() { None } else { Some(Start { id: id.to_string(), cx: ctx.cx, cz: ctx.cz, pieces }) })
}

/// One structure set's placement.
#[derive(Clone, Debug)]
pub enum Placement {
    Spread { spacing: i32, separation: i32, triangular: bool },
    Rings { distance: i32, spread: i32, count: i32, preferred: Vec<String> },
}
#[derive(Clone, Debug)]
pub struct Set {
    pub id: String, pub p: Placement, pub salt: i32, pub frequency: f32, pub reduction: String, pub exclusion: Option<(String, i32)>,
    pub structures: Vec<(String, i32)>,
}
impl Set {
    fn from_json(id: &str, j: &J) -> Set {
        let p = j.get("placement");
        let pl = if p.get("type").s() == "minecraft:concentric_rings" {
            Placement::Rings { distance: p.get("distance").i() as i32, spread: p.get("spread").i() as i32, count: p.get("count").i() as i32,
                preferred: p.get("preferred_biomes").arr().iter().map(|b| b.s().to_string()).collect() }
        } else {
            Placement::Spread { spacing: p.get("spacing").i() as i32, separation: p.get("separation").i() as i32, triangular: p.get("spread_type").s() == "triangular" }
        };
        let ex = p.get("exclusion_zone");
        Set {
            id: id.to_string(), p: pl, salt: p.get("salt").i() as i32,
            frequency: if p.get("frequency").is_null() { 1.0 } else { p.get("frequency").f() as f32 },
            reduction: if p.get("frequency_reduction_method").is_null() { "default".into() } else { p.get("frequency_reduction_method").s().to_string() },
            exclusion: if ex.is_null() { None } else { Some((ex.get("other_set").s().to_string(), ex.get("chunk_count").i() as i32)) },
            structures: j.get("structures").arr().iter().map(|e| (e.get("structure").s().to_string(), e.get("weight").i() as i32)).collect(),
        }
    }
}

/// RandomSpreadStructurePlacement.getPotentialStructureChunk.
pub fn potential_chunk(seed: i64, spacing: i32, separation: i32, triangular: bool, salt: i32, i: i32, j: i32) -> (i32, i32) {
    let (k, m) = (i.div_euclid(spacing), j.div_euclid(spacing));
    let mut r = Rng::legacy(0);
    r.set_large_feature_with_salt(seed, k, m, salt);
    let n = spacing - separation;
    let ev = |r: &mut Rng| if triangular { (r.next_int_b(n) + r.next_int_b(n)) / 2 } else { r.next_int_b(n) };
    let o = ev(&mut r);
    let p = ev(&mut r);
    (k * spacing + o, m * spacing + p)
}
/// StructurePlacement.FrequencyReductionMethod.shouldGenerate.
pub fn should_generate(method: &str, l: i64, i: i32, j: i32, k: i32, f: f32) -> bool {
    let mut r = Rng::legacy(0);
    match method {
        "legacy_type_1" => {
            let (m, n) = (j >> 4, k >> 4);
            r.set_seed(((m ^ (n << 4)) as i64) ^ l);
            r.next_int();
            r.next_int_b((1.0f32 / f) as i32) == 0
        }
        "legacy_type_2" => { r.set_large_feature_with_salt(l, j, k, 10387320); r.next_float() < f }
        "legacy_type_3" => { r.set_large_feature_seed(l, j, k); r.next_double() < f as f64 }
        _ => { r.set_large_feature_with_salt(l, j, k, i); r.next_float() < f }
    }
}

/// A concentric-rings set's positions before their biome searches, the searches' randoms and the searched positions found so far.
struct Ring { raw: Vec<(i32, i32)>, forks: Vec<Rng>, found: Vec<Option<(i32, i32)>> }

/// ChunkGeneratorStructureState with ChunkGenerator.createStructures / createReferences / Beardifier.forStructuresInChunk for one generator.
pub struct Structures<'a> {
    pub wg: &'a WorldGen, pub seed: i64, pub sets: Vec<Set>,
    rings: RefCell<HashMap<String, Vec<(i32, i32)>>>,
    lazy: RefCell<HashMap<String, Ring>>,
    starts: RefCell<crate::wg::fx::FxMap<(i32, i32), Vec<Start>>>,
    /// The structures whose type is not ported (a placement chunk of theirs that passes the placement but is not generated), with counts.
    pub skipped: RefCell<HashMap<String, usize>>,
}
impl<'a> Structures<'a> {
    /// createForNormal: the sets with a structure whose biomes the biome source can make.
    pub fn new(wg: &'a WorldGen, seed: i64) -> Structures<'a> {
        let possible: Vec<String> = if let Some(f) = &wg.flat { vec![f.biome.clone()] } else { match &wg.biomes {
            super::biome::Source::Multi(p) => p.biomes.clone(),
            super::biome::Source::End => ["minecraft:the_end", "minecraft:end_highlands", "minecraft:end_midlands", "minecraft:small_end_islands", "minecraft:end_barrens"].map(String::from).to_vec(),
        } };
        let d = data();
        let mut sets = vec![];
        for id in d.get("order").arr() {
            // unit W9: ChunkGeneratorStructureState.createForFlat: only the flat settings' structure_overrides
            if wg.flat.as_ref().map_or(false, |f| !f.sets.iter().any(|x| x == id.s())) { continue; }
            let s = Set::from_json(id.s(), d.get("structure_sets").get(id.s()));
            let ok = s.structures.iter().any(|(st, _)| d.get("structures").get(st).get("biomes").arr().iter().any(|b| possible.iter().any(|p| p == b.s())));
            if ok { sets.push(s); }
        }
        Structures { wg, seed, sets, rings: RefCell::new(HashMap::new()), lazy: RefCell::new(HashMap::new()), starts: RefCell::new(Default::default()), skipped: RefCell::new(HashMap::new()) }
    }
    fn set(&self, id: &str) -> Option<&Set> { self.sets.iter().find(|s| s.id == id) }
    /// ChunkGeneratorStructureState.generateRingPositions (the futures joined in list order).
    pub fn ring_positions(&self, s: &Set) -> Vec<(i32, i32)> {
        if let Some(v) = self.rings.borrow().get(&s.id) { return v.clone(); }
        let Placement::Rings { .. } = &s.p else { return vec![] };
        let n = self.with_ring(s, |r| r.raw.len());
        let out: Vec<(i32, i32)> = (0..n).map(|k| self.ring_at(s, k)).collect();
        self.rings.borrow_mut().insert(s.id.clone(), out.clone());
        out
    }
    /// Unit E2: generateRingPositions without the biome searches: each position's chunk before findBiomeHorizontal and the random the
    /// search draws from (r.fork() in the loop: the main sequence does not depend on the searches), made once per set.
    fn with_ring<T>(&self, s: &Set, f: impl FnOnce(&mut Ring) -> T) -> T {
        let mut m = self.lazy.borrow_mut();
        let ring = m.entry(s.id.clone()).or_insert_with(|| {
            let mut ring = Ring { raw: vec![], forks: vec![], found: vec![] };
            let Placement::Rings { distance: i, spread, count: j, .. } = &s.p else { return ring };
            let mut r = Rng::legacy(self.seed);
            let mut d = r.next_double() * std::f64::consts::PI * 2.0;
            let (mut l, mut m, mut k) = (0, 0, *spread);
            let i = *i;
            for n in 0..*j {
                let e = (4 * i + i * m * 6) as f64 + (r.next_double() - 0.5) * i as f64 * 2.5;
                let o = super::surface::java_round(d.cos() * e) as i32;
                let p = super::surface::java_round(d.sin() * e) as i32;
                ring.raw.push((o, p));
                ring.forks.push(r.fork());
                d += std::f64::consts::PI * 2.0 / k as f64;
                l += 1;
                if l == k {
                    m += 1;
                    l = 0;
                    k += 2 * k / (m + 1);
                    k = k.min(j - n);
                    d += r.next_double() * std::f64::consts::PI * 2.0;
                }
            }
            ring.found = vec![None; ring.raw.len()];
            ring
        });
        f(ring)
    }
    /// Ring position `k` (its biome search run on first use and kept).
    fn ring_at(&self, s: &Set, k: usize) -> (i32, i32) {
        let (raw, fork, found) = self.with_ring(s, |r| (r.raw[k], r.forks[k].clone(), r.found[k]));
        if let Some(v) = found { return v; }
        let Placement::Rings { preferred, .. } = &s.p else { return raw };
        let (o, p) = raw;
        let mut r2 = fork;
        let v = self.find_biome_horizontal((o << 4) + 8, 0, (p << 4) + 8, 112, preferred, &mut r2).map_or((o, p), |(x, z)| (x >> 4, z >> 4));
        self.with_ring(s, |r| r.found[k] = Some(v));
        v
    }
    /// `ring_positions(s).contains(&(i, j))`, searching only the positions that can end at (i, j): a search of radius 112 blocks around
    /// chunk (o, p)'s block (o << 4) + 8 returns a quart within 28 of quart 4o + 2, i.e. a chunk within 7 of o.
    fn is_ring_chunk(&self, s: &Set, i: i32, j: i32) -> bool {
        if let Some(v) = self.rings.borrow().get(&s.id) { return v.contains(&(i, j)); }
        let near: Vec<usize> = self.with_ring(s, |r| r.raw.iter().enumerate().filter(|(_, c)| (c.0 - i).abs() <= 8 && (c.1 - j).abs() <= 8).map(|(k, _)| k).collect());
        near.into_iter().any(|k| self.ring_at(s, k) == (i, j))
    }
    /// BiomeSource.findBiomeHorizontal(x, y, z, radius, 1, predicate, random, false): the last-drawn of the matching quarts, as a block pos.
    pub fn find_biome_horizontal(&self, i: i32, j: i32, k: i32, l: i32, pred: &[String], r: &mut Rng) -> Option<(i32, i32)> {
        let (n, o, p, q) = (i >> 2, k >> 2, l >> 2, j >> 2);
        let mut pair = None;
        let mut cnt = 0;
        let t = p;
        for u in -t..=t {
            for v in -t..=t {
                let (w, x) = (n + v, o + u);
                let b = self.wg.biome_at(w, q, x);
                if pred.iter().any(|s| *s == b) {
                    if pair.is_none() || r.next_int_b(cnt + 1) == 0 { pair = Some((w << 2, x << 2)); }
                    cnt += 1;
                }
            }
        }
        pair
    }
    /// StructurePlacement.isStructureChunk.
    pub fn is_structure_chunk(&self, s: &Set, i: i32, j: i32) -> bool {
        let placed = match &s.p {
            Placement::Spread { spacing, separation, triangular } => potential_chunk(self.seed, *spacing, *separation, *triangular, s.salt, i, j) == (i, j),
            Placement::Rings { .. } => self.is_ring_chunk(s, i, j),
        };
        if !placed { return false; }
        if s.frequency < 1.0 && !should_generate(&s.reduction, self.seed, s.salt, i, j, s.frequency) { return false; }
        if let Some((other, c)) = &s.exclusion {
            if let Some(o) = self.set(other) {
                for l in i - c..=i + c { for m in j - c..=j + c { if self.is_structure_chunk(o, l, m) { return false; } } }
            }
        }
        true
    }
    /// ChunkGenerator.createStructures for chunk (cx, cz): the valid starts, in the sets' order.
    pub fn starts_in(&self, cx: i32, cz: i32) -> Vec<Start> {
        if let Some(v) = self.starts.borrow().get(&(cx, cz)) { return v.clone(); }
        let mut out = vec![];
        for s in &self.sets {
            if !self.is_structure_chunk(s, cx, cz) { continue; }
            let mut list = s.structures.clone();
            if list.len() == 1 {
                if let Some(st) = self.try_generate(&list[0].0, cx, cz) { out.push(st); }
                continue;
            }
            let mut r = Rng::legacy(0);
            r.set_large_feature_seed(self.seed, cx, cz);
            let mut i: i32 = list.iter().map(|e| e.1).sum();
            while !list.is_empty() {
                let mut j = r.next_int_b(i);
                let mut k = 0;
                for e in &list { j -= e.1; if j < 0 { break; } k += 1; }
                let k = k.min(list.len() - 1);
                if let Some(st) = self.try_generate(&list[k].0, cx, cz) { out.push(st); break; }
                i -= list[k].1;
                list.remove(k);
            }
        }
        self.starts.borrow_mut().insert((cx, cz), out.clone());
        out
    }
    fn try_generate(&self, id: &str, cx: i32, cz: i32) -> Option<Start> {
        let mut ctx = Ctx::new(self.wg, self.seed, cx, cz);
        match generate(&mut ctx, id) {
            Ok(s) => s,
            Err(_) => { *self.skipped.borrow_mut().entry(id.to_string()).or_insert(0) += 1; None }
        }
    }
    /// Unit W5: a piece's postProcess changed its fields (heightPosition, the template position, flags): vanilla keeps the start object, so
    /// later chunks see the change; here the cached start is updated.
    pub fn update_piece(&self, start: (i32, i32), id: &str, index: usize, p: Piece) {
        if let Some(v) = self.starts.borrow_mut().get_mut(&start) {
            if let Some(s) = v.iter_mut().find(|s| s.id == id) { if let Some(q) = s.pieces.get_mut(index) { *q = p; } }
        }
    }
    /// ChunkGenerator.createReferences: the starts within 8 chunks whose box reaches into chunk (cx, cz).
    pub fn references(&self, cx: i32, cz: i32) -> Vec<Start> {
        let (l, m) = (cx << 4, cz << 4);
        let mut out = vec![];
        for n in cx - 8..=cx + 8 { for o in cz - 8..=cz + 8 {
            // the cached starts read in place (unit E2: only the ones reaching the chunk are copied)
            if !self.starts.borrow().contains_key(&(n, o)) { let _ = self.starts_in(n, o); }
            if let Some(v) = self.starts.borrow().get(&(n, o)) { for s in v { if intersects_xz(&s.bb(), l, m, l + 15, m + 15) { out.push(s.clone()); } } }
        } }
        out
    }
    /// Beardifier.forStructuresInChunk: the rigid pieces of the referenced starts that adapt the terrain, near the chunk (12 blocks).
    /// Jigsaw pieces add their box only when rigid (with their ground level delta) and their junctions near the chunk.
    pub fn beard(&self, cx: i32, cz: i32) -> Beard {
        let (i, j) = (cx << 4, cz << 4);
        let mut b = Beard::default();
        for s in self.references(cx, cz) {
            let a = adaptation(&s.id);
            if a == Adapt::None { continue; }
            for p in &s.pieces {
                if !intersects_xz(&p.bb, i - 12, j - 12, i + 15 + 12, j + 15 + 12) { continue; }
                match &p.k {
                    K::Pool { gld, rigid, junctions, .. } => {
                        if *rigid { b.rigids.push((p.bb, a, *gld)); }
                        for &[k, y, l] in junctions { if k > i - 12 && l > j - 12 && k < i + 15 + 12 && l < j + 15 + 12 { b.junctions.push((k, y, l)); } }
                    }
                    _ => b.rigids.push((p.bb, a, 0)),
                }
            }
        }
        b
    }
}

#[cfg(test)]
mod wg4_tests;
#[cfg(test)]
mod wg5_tests;
