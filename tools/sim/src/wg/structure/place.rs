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

/// Unit W5: the structures of a world being decorated (the starts with their pieces, which postProcess mutates) and what placement
/// leaves beside the blocks.
pub struct Placer<'a> { pub st: Structures<'a>, pub sink: std::cell::RefCell<super::tmpl::Sink> }
impl<'a> Placer<'a> {
    pub fn new(wg: &'a crate::wg::WorldGen) -> Placer<'a> { Placer { st: Structures::new(wg, wg.rs.seed), sink: std::cell::RefCell::new(Default::default()) } }
}

/// ChunkGenerator.applyBiomeDecoration's structure part for step `step` of chunk (cx, cz): per structure of the step in registry order
/// setFeatureSeed(decorationSeed, index, step), then StructureStart.placeInChunk of each start referencing the chunk: the writable area
/// (made anew per start, as getWritableArea is), the reference position (the first piece's box centre at its minY), each piece meeting
/// the area postProcessed in order, then Structure.afterPlace. A piece's changes are kept in the start (vanilla mutates the piece).
pub fn place_step(pl: &Placer, w: &mut crate::wg::feature::region::World, r: &mut Rng, decoration_seed: i64, step: usize, cx: i32, cz: i32) {
    let st = &pl.st;
    let (x0, z0) = (cx << 4, cz << 4);
    let (y0, y1) = (st.wg.level_min_y + 1, st.wg.level_min_y + st.wg.level_height - 1);
    let ids = structures_of_step(step);
    if ids.is_empty() { return; }
    let refs = st.references(cx, cz);
    let mut sink = pl.sink.borrow_mut();
    for (m, id) in ids.into_iter().enumerate() {
        r.set_feature_seed(decoration_seed, m as i32, step as i32);
        for s in refs.iter().filter(|s| s.id == id) {
            // the start as it is now (earlier chunks may have changed its pieces)
            let Some(mut start) = st.starts_in(s.cx, s.cz).into_iter().find(|x| x.id == id) else { continue };
            if start.pieces.is_empty() { continue; }
            let b0 = start.pieces[0].bb;
            let c = super::center(&b0);
            let mut ctx = super::post::Ctx { bb: [x0, y0, z0, x0 + 15, y1, z0 + 15], pivot: [c[0], b0[1], c[2]], structure: id, sink: &mut sink };
            for i in 0..start.pieces.len() {
                if !intersects(&start.pieces[i].bb, &ctx.bb) { continue; }
                let before = start.pieces[i].clone();
                super::post::post_process(w, &mut start.pieces[i], r, &mut ctx);
                if start.pieces[i] != before { st.update_piece((s.cx, s.cz), id, i, start.pieces[i].clone()); }
            }
            // UNIT W5 (not ported): Structure.afterPlace of the desert pyramid (suspicious sand) and the woodland mansion
        }
    }
}
