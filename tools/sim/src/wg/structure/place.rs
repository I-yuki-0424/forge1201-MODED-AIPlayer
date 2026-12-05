//! The structure part of ChunkGenerator.applyBiomeDecoration, for unit W3a's features stage (`// UNIT structures` there): per
//! GenerationStep.Decoration, the structures of that step in registry order (RegistryDataLoader loads the worldgen JSON sorted by id), each
//! with WorldgenRandom.setFeatureSeed(decorationSeed, index, step), then StructureStart.placeInChunk of every start referencing the chunk:
//! the pieces whose box meets the chunk's writable area (the chunk's columns, the level's height), in the start's order. Several starts of
//! one structure come in StructureManager.startsForStructure's order (a hash set of references); here in the references' order.
//! The pieces' postProcess (blocks, templates with their processors, chests, spawners, entities) is not ported yet: `place_structures`
//! returns the pieces it would place so the caller can count them, and places nothing.
use super::{data, intersects, Piece, Structures};
use crate::wg::rand::Rng;

/// GenerationStep.Decoration, by ordinal.
pub const STEPS: [&str; 11] = ["raw_generation", "lakes", "local_modifications", "underground_structures", "surface_structures", "strongholds",
    "underground_ores", "underground_decoration", "fluid_springs", "vegetal_decoration", "top_layer_modification"];

/// The structures of a step in registry order.
pub fn structures_of_step(step: usize) -> Vec<&'static str> {
    let name = STEPS.get(step).copied().unwrap_or("");
    data().get("structures").obj().iter().filter(|(_, v)| v.get("step").s() == name).map(|(k, _)| k.as_str()).collect()
}

/// A piece to place: the structure, its start chunk, the piece, the feature-seeded random it gets (shared by the starts of one structure).
pub struct ToPlace<'p> { pub structure: &'static str, pub start: (i32, i32), pub piece: &'p Piece }

/// The structure placements of chunk (cx, cz) at decoration step `step` (index into STEPS), with `decoration_seed` from
/// WorldgenRandom.setDecorationSeed(levelSeed, minBlockX, minBlockZ). `each` gets the pieces in vanilla's order with the random as vanilla
/// sets it before each structure; it is where a piece's postProcess goes once ported.
pub fn place_structures(st: &Structures, cx: i32, cz: i32, step: usize, decoration_seed: i64, each: &mut dyn FnMut(&ToPlace, &mut Rng)) -> usize {
    let (x0, z0) = (cx << 4, cz << 4);
    // ChunkGenerator.getWritableArea: the chunk columns from minBuildHeight + 1 to maxBuildHeight - 1
    let (y0, y1) = (st.wg.level_min_y + 1, st.wg.level_min_y + st.wg.level_height - 1);
    let area = [x0, y0, z0, x0 + 15, y1, z0 + 15];
    let refs = st.references(cx, cz);
    let mut n = 0;
    let mut rng = Rng::legacy(0);
    for (m, id) in structures_of_step(step).into_iter().enumerate() {
        rng.set_feature_seed(decoration_seed, m as i32, step as i32);
        for s in refs.iter().filter(|s| s.id == id) {
            // StructureStart.placeInChunk: each piece meeting the area (then Structure.afterPlace, the desert pyramid's suspicious sand)
            for p in &s.pieces {
                if intersects(&p.bb, &area) { each(&ToPlace { structure: id, start: (s.cx, s.cz), piece: p }, &mut rng); n += 1; }
            }
        }
    }
    n
}
