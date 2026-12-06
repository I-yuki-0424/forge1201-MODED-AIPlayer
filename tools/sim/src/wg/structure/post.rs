//! Unit W5: StructurePiece.postProcess of the template pieces (TemplateStructurePiece: igloo, shipwreck, ocean ruin, ruined portal, nether
//! fossil, end city, with their settings, height adjustments and data markers) and of the jigsaw pieces (PoolElementStructurePiece with the
//! single, legacy, feature, list and empty elements), and the dispatch over every piece type. The StructurePiece-based types are in
//! pieces.rs and mspieces.rs.
use super::simple::transform;
use super::tmpl::{filter_blocks, place_in_world, template, Info, Proc, Settings, Sink};
use super::{data, jigsaw::El, Piece, Tx, BB, K};
use crate::wg::feature::bs::{bs, Dir as D, S};
use crate::wg::feature::region::{Hm, World};
use crate::wg::rand::Rng;

/// What a postProcess gets beside the level: the chunk's writable box (mutable: some pieces encapsulate their own box into it, as
/// vanilla's BoundingBox.encapsulate does), the start's reference position, the structure id, the start's pieces box.
pub struct Ctx<'s> { pub bb: BB, pub pivot: [i32; 3], pub structure: &'s str, pub sink: &'s mut Sink }

fn ignore(names: &[&str]) -> Proc { Proc::Ignore(names.iter().map(|n| bs().id(n)).collect()) }
fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn tp(p: [i32; 3]) -> (i32, i32, i32) { (p[0], p[1], p[2]) }
fn contains(b: &BB, p: [i32; 3]) -> bool { p[0] >= b[0] && p[0] <= b[3] && p[1] >= b[1] && p[1] <= b[4] && p[2] >= b[2] && p[2] <= b[5] }
fn encapsulate(a: &mut BB, b: &BB) { for i in 0..3 { a[i] = a[i].min(b[i]); a[i + 3] = a[i + 3].max(b[i + 3]); } }

/// StructurePiece.postProcess for any piece. `p` is updated in place when the piece changes its fields (vanilla mutates the piece).
pub fn post_process(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    match p.id {
        "minecraft:iglu" | "minecraft:shipwreck" | "minecraft:orp" | "minecraft:rupo" | "minecraft:nefos" | "minecraft:ecp" | "minecraft:wmp" => template_piece(w, p, r, c),
        "minecraft:jigsaw" => pool_piece(w, p, r, c),
        "minecraft:tesh" | "minecraft:tedp" | "minecraft:tejp" | "minecraft:btp" => super::pieces::post_process(w, p, r, c),
        id if id.starts_with("minecraft:ms") => super::mspieces::post_process(w, p, r, c),
        id if id.starts_with("minecraft:ne") => super::nfpieces::post_process(w, p, r, c),
        id if id.starts_with("minecraft:sh") => super::shpieces::post_process(w, p, r, c),
        "minecraft:omb" => if let (super::K::Om(m), Some(o)) = (&p.k, p.o) { super::monument::post_process(w, &p.bb, o, m, r, &c.bb, c.sink) },
        _ => {}
    }
}

/// The StructurePlaceSettings a TemplateStructurePiece type makes (makeSettings), with the template's pivot.
fn settings(p: &Piece) -> Settings {
    let K::Template { name, rot, mirror, pivot, x, .. } = &p.k else { return Settings::default() };
    let mut s = Settings { rot: *rot, mirror: *mirror, pivot: *pivot, ..Settings::default() };
    match (p.id, x) {
        ("minecraft:iglu", _) => { s.procs = vec![ignore(&["structure_block"])]; s.waterlog = false; }
        // WoodlandMansionPiece.makeSettings (unit W7)
        ("minecraft:wmp", _) => { s.ignore_entities = true; s.procs = vec![ignore(&["structure_block"])]; }
        ("minecraft:ecp", Tx::EndCity { ow }) => {
            s.ignore_entities = true;
            s.procs = vec![if *ow { ignore(&["structure_block"]) } else { ignore(&["air", "structure_block"]) }];
        }
        ("minecraft:orp", Tx::Ruin { integrity, warm, .. }) => {
            let (from, to) = if *warm { ("sand", "suspicious_sand") } else { ("gravel", "suspicious_gravel") };
            let rule = super::tmpl::PRule { input: crate::wg::feature::place::Rule::Block(bs().id(from)), loc: crate::wg::feature::place::Rule::True,
                pos: super::tmpl::PosTest::True, out: bs().id(to), modifier: crate::json::parse(r#"{"type":"minecraft:append_loot"}"#).unwrap_or(crate::json::J::Null) };
            s.procs = vec![Proc::Rot { blocks: None, integrity: *integrity }, ignore(&["air", "structure_block"]),
                Proc::Capped { delegate: Box::new(Proc::Rule(vec![rule])), limit: crate::wg::feature::place::IntP::C(5) }];
        }
        ("minecraft:rupo", Tx::Portal { placement, cold, mossiness, air_pocket, blackstone, .. }) => {
            let b = bs();
            let rb = |from: &str, f: f32, to: &str| super::tmpl::PRule { input: crate::wg::feature::place::Rule::RandomBlock(b.id(from), f),
                loc: crate::wg::feature::place::Rule::True, pos: super::tmpl::PosTest::True, out: b.id(to), modifier: crate::json::J::Null };
            let bm = |from: &str, to: &str| super::tmpl::PRule { input: crate::wg::feature::place::Rule::Block(b.id(from)),
                loc: crate::wg::feature::place::Rule::True, pos: super::tmpl::PosTest::True, out: b.id(to), modifier: crate::json::J::Null };
            let mut rules = vec![rb("gold_block", 0.3, "air")];
            rules.push(if placement == "on_ocean_floor" { bm("lava", "magma_block") } else if *cold { bm("lava", "netherrack") } else { rb("lava", 0.2, "magma_block") });
            if !*cold { rules.push(rb("netherrack", 0.07, "magma_block")); }
            s.procs = vec![if *air_pocket { ignore(&["structure_block"]) } else { ignore(&["air", "structure_block"]) }, Proc::Rule(rules), Proc::Age(*mossiness),
                Proc::Protected("minecraft:features_cannot_replace".into()), Proc::LavaSubmerged];
            if *blackstone { s.procs.push(Proc::Blackstone); }
        }
        // ShipwreckPieces, NetherFossilPieces
        _ => { s.procs = vec![ignore(&["air", "structure_block"])]; }
    }
    let _ = name;
    s
}

/// TemplateStructurePiece.postProcess with the type's overrides.
fn template_piece(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let K::Template { name, pos, .. } = p.k.clone() else { return };
    let Some(t) = template(&name) else { return };
    let mut st = settings(p);
    let b = bs();
    match p.id {
        "minecraft:iglu" => {
            // IglooPiece.postProcess: the template lowered to the surface for this call only
            let off = match name.as_str() { "minecraft:igloo/middle" => [2, -3, 4], "minecraft:igloo/bottom" => [0, -3, -2], _ => [0, 0, 0] };
            let p3 = add(pos, transform([3 - off[0], 0, -off[2]], st.mirror, st.rot, st.pivot));
            let i = w.height(Hm::WorldSurfaceWg, p3[0], p3[2]);
            let moved = [pos[0], pos[1] + i - 90 - 1, pos[2]];
            set_pos(p, moved);
            place_template(w, p, &t, &mut st, r, c, &mut |w, m, q, r, _| if m == "chest" {
                w.set(tp(q), bs().air);
                if bs().name(w.get((q[0], q[1] - 1, q[2]))) == "chest" { let _ = r.next_long(); }
            });
            if name == "minecraft:igloo/top" {
                let p5 = add(moved, transform([3, 0, 5], st.mirror, st.rot, st.pivot));
                let below = w.get((p5[0], p5[1] - 1, p5[2]));
                if !b.air(below) && b.name(below) != "ladder" { w.set(tp(p5), b.id("snow_block")); }
            }
            set_pos(p, pos);
        }
        "minecraft:shipwreck" => {
            let beached = matches!(p.k, K::Template { x: Tx::Ship { beached: true }, .. });
            let hm = if beached { Hm::WorldSurfaceWg } else { Hm::OceanFloorWg };
            let (mut i, mut j) = (w.max_y(), 0);
            let k = t.size[0] * t.size[2];
            if k == 0 { j = w.height(hm, pos[0], pos[2]); } else {
                for z in pos[2]..pos[2] + t.size[2] { for x in pos[0]..pos[0] + t.size[0] {
                    let l = w.height(hm, x, z);
                    j += l;
                    i = i.min(l);
                } }
                j /= k;
            }
            let y = if beached { i - t.size[1] / 2 - r.next_int_b(3) } else { j };
            set_pos(p, [pos[0], y, pos[2]]);
            place_template(w, p, &t, &mut st, r, c, &mut |w, m, q, r, _| {
                if ["map_chest", "treasure_chest", "supply_chest"].contains(&m) && bs().name(w.get((q[0], q[1] - 1, q[2]))) == "chest" { let _ = r.next_long(); }
            });
        }
        "minecraft:orp" => {
            let large = matches!(p.k, K::Template { x: Tx::Ruin { large: true, .. }, .. });
            let y0 = w.height(Hm::OceanFloorWg, pos[0], pos[2]);
            let tpos = [pos[0], y0, pos[2]];
            let p2 = add(transform([t.size[0] - 1, 0, t.size[2] - 1], 0, st.rot, [0, 0, 0]), tpos);
            let y = ruin_height(w, tpos, p2);
            set_pos(p, [pos[0], y, pos[2]]);
            let sea = w.wg.rs.settings.sea_level;
            let mut drowned: Vec<[i32; 3]> = vec![];
            place_template(w, p, &t, &mut st, r, c, &mut |w, m, q, r, _| {
                if m == "chest" {
                    let wl = super::tmpl::is_water(w.get(tp(q)));
                    w.set(tp(q), bs().set_bool(bs().id("chest"), "waterlogged", wl));
                    let _ = r.next_long();
                    let _ = large;
                } else if m == "drowned" {
                    // the drowned (setPersistenceRequired, moveTo(pos, 0, 0), finalizeSpawn STRUCTURE: unit W9) and the block it stood in
                    drowned.push(q);
                    w.set(tp(q), if q[1] > sea { bs().air } else { bs().water });
                }
            });
            for q in drowned { c.sink.entities.push(("minecraft:drowned".into(), [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5], super::tmpl::How::Plain { finalize: true, persist: true, hut: false })); }
        }
        "minecraft:rupo" => {
            let tb = t_box(p, &t);
            if !contains(&c.bb, super::center(&tb)) { return; }
            encapsulate(&mut c.bb, &tb);
            place_template(w, p, &t, &mut st, r, c, &mut |_, _, _, _, _| {});
            super::pieces::ruined_portal_after(w, p, r);
        }
        "minecraft:nefos" => {
            let tb = t_box(p, &t);
            encapsulate(&mut c.bb, &tb);
            place_template(w, p, &t, &mut st, r, c, &mut |_, _, _, _, _| {});
        }
        "minecraft:wmp" => {
            // the markers in their order after placeInWorld (the closure cannot reach the sink place_template holds)
            let rot = st.rot;
            let mut ms: Vec<(String, [i32; 3])> = vec![];
            place_template(w, p, &t, &mut st, r, c, &mut |_, m, q, _, _| ms.push((m.to_string(), q)));
            let bb = c.bb;
            for (m, q) in ms { super::mansion::marker(w, &m, q, r, &bb, rot, c.sink); }
        }
        _ => {
            // EndCityPiece
            let mut sentries: Vec<[i32; 3]> = vec![];
            let in_bounds = |q: [i32; 3]| q[0].abs() < 30_000_000 && q[2].abs() < 30_000_000 && q[1] >= -20_000_000 && q[1] < 20_000_000;
            place_template(w, p, &t, &mut st, r, c, &mut |_, m, q, r, bb| {
                if m.starts_with("Chest") { if contains(bb, [q[0], q[1] - 1, q[2]]) { let _ = r.next_long(); } }
                // the Sentry shulker (setPos at the cell's bottom centre, addFreshEntity; unit W9); Elytra's item frame is not modelled
                else if contains(bb, q) && in_bounds(q) && m.starts_with("Sentry") { sentries.push(q); }
            });
            for q in sentries { c.sink.entities.push(("minecraft:shulker".into(), [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5], super::tmpl::How::Bare)); }
        }
    }
}
fn set_pos(p: &mut Piece, q: [i32; 3]) { if let K::Template { pos, .. } = &mut p.k { *pos = q; } }
fn t_box(p: &Piece, t: &super::tmpl::Template) -> BB {
    let K::Template { pos, rot, mirror, pivot, .. } = &p.k else { return p.bb };
    super::simple::template_box(*pos, *rot, *pivot, *mirror, t.size)
}
/// OceanRuinPiece.getHeight.
fn ruin_height(w: &World, a: [i32; 3], b2: [i32; 3]) -> i32 {
    let b = bs();
    let mut i = a[1];
    let mut j = 512;
    let k = i - 1;
    let mut l = 0;
    for x in a[0].min(b2[0])..=a[0].max(b2[0]) { for z in a[2].min(b2[2])..=a[2].max(b2[2]) {
        let mut o = a[1] - 1;
        let mut s = w.get((x, o, z));
        while (b.air(s) || super::tmpl::is_water(s) || b.tag(s, "minecraft:ice")) && o > w.min_y() + 1 { o -= 1; s = w.get((x, o, z)); }
        j = j.min(o);
        if o < k - 2 { l += 1; }
    } }
    let p = (a[0] - b2[0]).abs();
    if k - j > 2 && l > p - 2 { i = j + 1; }
    i
}
/// TemplateStructurePiece.postProcess: the box from the template, placeInWorld, the data markers, the jigsaw blocks set to their final state.
fn place_template(w: &mut World, p: &mut Piece, t: &super::tmpl::Template, st: &mut Settings, r: &mut Rng, c: &mut Ctx,
                  marker: &mut dyn FnMut(&mut World, &str, [i32; 3], &mut Rng, &BB)) {
    let K::Template { pos, .. } = p.k.clone() else { return };
    st.bb = Some(c.bb);
    p.bb = t_box(p, t);
    if !place_in_world(t, w, pos, c.pivot, st, r, c.sink) { return; }
    for i in filter_blocks(t, pos, st, "structure_block") {
        let Some(n) = &i.nbt else { continue };
        if n.get("mode").map_or("", |x| x.str()) == "DATA" { marker(w, n.get("metadata").map_or("", |x| x.str()), i.pos, r, &c.bb); }
    }
    for i in filter_blocks(t, pos, st, "jigsaw") {
        let Some(n) = &i.nbt else { continue };
        let fs = n.get("final_state").map_or("", |x| x.str());
        let s = bs().from_str(fs.split('{').next().unwrap_or(fs)).unwrap_or(bs().air);
        w.set(tp(i.pos), s);
    }
}

// ---------------------------------------------------------------- PoolElementStructurePiece

fn pool_piece(w: &mut World, p: &mut Piece, r: &mut Rng, c: &mut Ctx) {
    let K::Pool { pos, rot, elem, .. } = &p.k else { return };
    let waterlog = data().get("structures").get(c.structure).get("liquid_settings").s() != "ignore_waterlogging";
    place_element(w, elem, *pos, *rot, r, c, waterlog);
}
/// StructurePoolElement.place(..., keepJigsaws false).
fn place_element(w: &mut World, el: &El, pos: [i32; 3], rot: u8, r: &mut Rng, c: &mut Ctx, waterlog: bool) -> bool {
    match el {
        El::Empty => true,
        El::List { els, .. } => { for e in els { if !place_element(w, e, pos, rot, r, c, waterlog) { return false; } } true }
        El::Feature { feature, .. } => {
            let reg = crate::wg::feature::place::registry();
            match reg.placed.get(feature) { Some(pl) => { let pl = pl.clone(); crate::wg::feature::features::place_placed(&pl, w, r, tp(pos), false) } None => false }
        }
        El::Single { legacy, loc, rigid, procs } => {
            let Some(t) = template(loc) else { return false };
            // SinglePoolElement.getSettings (LegacySinglePoolElement swaps STRUCTURE_BLOCK for STRUCTURE_AND_AIR at the end)
            let mut st = Settings { rot, bb: Some(c.bb), known_shape: true, waterlog, finalize: true, ..Settings::default() };
            if !legacy { st.procs.push(ignore(&["structure_block"])); }
            st.procs.push(Proc::Jigsaw);
            st.procs.extend(Proc::list(&crate::json::J::Str(procs.clone())));
            if !rigid { st.procs.push(Proc::Gravity { hm: Hm::WorldSurfaceWg, off: -1 }); }
            if *legacy { st.procs.push(ignore(&["air", "structure_block"])); }
            place_in_world(&t, w, pos, c.pivot, &mut st, r, c.sink)
        }
    }
}

/// A block state at a position for pieces.rs (BlockGetter.getBlockState).
pub fn get(w: &World, p: [i32; 3]) -> S { w.get(tp(p)) }
/// Direction helpers for pieces.rs.
pub fn dir_of(s: &str) -> D { D::from_name(s).unwrap_or(D::North) }
/// The infos a filter returns (re-exported for the tests).
pub type Infos = Vec<Info>;
