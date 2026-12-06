//! The one-piece and template structures: BuriedTreasureStructure, SwampHutStructure, SinglePieceStructure (desert pyramid, jungle temple),
//! IglooStructure with IglooPieces.addPieces, and TemplateStructurePiece's box (StructureTemplate.getBoundingBox with rotation, pivot, mirror)
//! from the template sizes of data/wgs-1.21.1.json.
use super::{bb, data, make_box, Ctx, Dir, Hm, Piece, Stub, Tx, BB, K};

/// BuriedTreasureStructure: on top of the chunk centre by OCEAN_FLOOR_WG; the piece is the single block (blockX(9), 90, blockZ(9)).
pub fn buried_treasure<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let pos = ctx.top_of_center(Hm::OceanFloorWg);
    let (x, z) = ((ctx.cx << 4) + 9, (ctx.cz << 4) + 9);
    Some(Stub { pos, build: Box::new(move |_| vec![Piece { id: "minecraft:btp", bb: [x, 90, z, x, 90, z], o: None, depth: 0, k: K::None }]) })
}

/// ScatteredFeaturePiece(type, x, 64, z, width, height, depth, getRandomHorizontalDirection(random)).
fn scattered_piece(ctx: &mut Ctx, id: &'static str, w: i32, h: i32, d: i32) -> Piece {
    let o = Dir::random(&mut ctx.rng);
    Piece { id, bb: make_box(ctx.cx << 4, 64, ctx.cz << 4, o, w, h, d), o: Some(o), depth: 0, k: K::Scattered { w, h, d, hpos: -1, flags: 0 } }
}

/// SwampHutStructure: on top of the chunk centre (WORLD_SURFACE_WG), SwampHutPiece 7 x 7 x 9.
pub fn swamp_hut<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let pos = ctx.top_of_center(Hm::WorldSurfaceWg);
    Some(Stub { pos, build: Box::new(|ctx: &mut Ctx| vec![scattered_piece(ctx, "minecraft:tesh", 7, 7, 9)]) })
}

/// SinglePieceStructure.findGenerationPoint: none when the lowest corner of width x depth from the chunk's corner is below sea level.
pub fn scattered<'b>(ctx: &mut Ctx, id: &'static str, width: i32, depth: i32, w: i32, h: i32, d: i32) -> Option<Stub<'b>> {
    if ctx.lowest_y(ctx.cx << 4, ctx.cz << 4, width, depth) < ctx.sea_level() { return None; }
    let pos = ctx.top_of_center(Hm::WorldSurfaceWg);
    Some(Stub { pos, build: Box::new(move |ctx: &mut Ctx| vec![scattered_piece(ctx, id, w, h, d)]) })
}

/// A template's size (StructureTemplate.getSize).
pub fn template_size(name: &str) -> Option<[i32; 3]> {
    let s = data().get("templates").get(name);
    if s.is_null() { None } else { Some([s.at(0).i() as i32, s.at(1).i() as i32, s.at(2).i() as i32]) }
}
/// StructureTemplate.transform(pos, mirror, rotation, pivot) (Rotation and Mirror by ordinal).
pub fn transform(p: [i32; 3], mirror: u8, rot: u8, pivot: [i32; 3]) -> [i32; 3] {
    let (mut i, j, mut k) = (p[0], p[1], p[2]);
    let mut m = true;
    match mirror { 1 => k = -k, 2 => i = -i, _ => m = false }
    let (l, n) = (pivot[0], pivot[2]);
    match rot {
        3 => [l - n + k, j, l + n - i],
        1 => [l + n - k, j, n - l + i],
        2 => [l + l - i, j, n + n - k],
        _ => if m { [i, j, k] } else { p },
    }
}
/// StructureTemplate.getBoundingBox(pos, rotation, pivot, mirror, size).
pub fn template_box(pos: [i32; 3], rot: u8, pivot: [i32; 3], mirror: u8, size: [i32; 3]) -> BB {
    let a = transform([0, 0, 0], mirror, rot, pivot);
    let b = transform([size[0] - 1, size[1] - 1, size[2] - 1], mirror, rot, pivot);
    let c = bb(a[0], a[1], a[2], b[0], b[1], b[2]);
    [c[0] + pos[0], c[1] + pos[1], c[2] + pos[2], c[3] + pos[0], c[4] + pos[1], c[5] + pos[2]]
}
/// A TemplateStructurePiece (orientation NORTH).
pub fn template_piece(id: &'static str, depth: i32, name: &str, pos: [i32; 3], rot: u8, mirror: u8, pivot: [i32; 3]) -> Option<Piece> {
    let size = template_size(name)?;
    Some(Piece { id, bb: template_box(pos, rot, pivot, mirror, size), o: Some(Dir::North), depth,
        k: K::Template { name: name.to_string(), pos, rot, mirror, pivot, x: super::Tx::None } })
}

/// The piece with its template fields set (unit W5).
pub fn with_x(mut p: Piece, tx: Tx) -> Piece { if let K::Template { x, .. } = &mut p.k { *x = tx; } p }

/// IglooStructure: on top of the chunk centre; Rotation.getRandom, then IglooPieces.addPieces at (minX, 90, minZ).
pub fn igloo<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let pos = ctx.top_of_center(Hm::WorldSurfaceWg);
    Some(Stub { pos, build: Box::new(|ctx: &mut Ctx| {
        let base = [ctx.cx << 4, 90, ctx.cz << 4];
        let r = &mut ctx.rng;
        let rot = r.next_int_b(4) as u8;
        let mut out = vec![];
        let mk = |name: &str, off: [i32; 3], pivot: [i32; 3], down: i32| {
            template_piece("minecraft:iglu", 0, name, [base[0] + off[0], base[1] + off[1] - down, base[2] + off[2]], rot, 0, pivot)
        };
        if r.next_double() < 0.5 {
            let i = r.next_int_b(8) + 4;
            out.extend(mk("minecraft:igloo/bottom", [0, -3, -2], [3, 6, 7], i * 3));
            for j in 0..i - 1 { out.extend(mk("minecraft:igloo/middle", [2, -3, 4], [1, 3, 1], j * 3)); }
        }
        out.extend(mk("minecraft:igloo/top", [0, 0, 0], [3, 5, 5], 0));
        out
    }) })
}

/// OceanMonumentStructure.findGenerationPoint: every biome within 29 blocks of (blockX(9), sea level, blockZ(9)) must be in
/// #required_ocean_monument_surrounding (BiomeSource.getBiomesWithin), then on top of the chunk centre (OCEAN_FLOOR_WG); the start is the
/// MonumentBuilding piece alone (its rooms are its own children, not the start's pieces), 58 x 23 x 58 from (minX - 29, 39, minZ - 29).
pub fn monument<'b>(ctx: &mut Ctx) -> Option<Stub<'b>> {
    let (i, j, k, l) = ((ctx.cx << 4) + 9, ctx.sea_level(), (ctx.cz << 4) + 9, 29);
    let ok = data().get("tags").get("minecraft:required_ocean_monument_surrounding");
    let (m, n, o, p, q, r) = ((i - l) >> 2, (j - l) >> 2, (k - l) >> 2, (i + l) >> 2, (j + l) >> 2, (k + l) >> 2);
    let mut seen: Vec<String> = vec![];
    for v in 0..=r - o { for w in 0..=p - m { for x in 0..=q - n {
        let b = ctx.wg.biome_at(m + w, n + x, o + v);
        if seen.contains(&b) { continue; }
        if !ok.arr().iter().any(|t| t.s() == b) { return None; }
        seen.push(b);
    } } }
    let pos = ctx.top_of_center(Hm::OceanFloorWg);
    Some(Stub { pos, build: Box::new(|ctx: &mut Ctx| {
        let d = Dir::random(&mut ctx.rng);
        // unit W7: the constructor's room graph and children (they draw from the same random after the direction)
        let (bb, m) = super::monument::building_new(&mut ctx.rng, (ctx.cx << 4) - 29, (ctx.cz << 4) - 29, d);
        vec![Piece { id: "minecraft:omb", bb, o: Some(d), depth: 0, k: K::Om(Box::new(m)) }]
    }) })
}
