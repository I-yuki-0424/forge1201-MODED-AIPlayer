//! Unit W7: FossilFeature.place (a template and its coal overlay under the surface, with the configuration's processor lists and the
//! feature's own random as the settings' random).
use super::bs::bs;
use super::place::P;
use super::region::{Hm, World};
use crate::json::J;
use crate::wg::rand::Rng;
use crate::wg::structure::simple::template_box;
use crate::wg::structure::tmpl::{place_in_world, template, Proc, Settings, Sink};

thread_local! {
    /// The origins of the fossils placed on this thread (wg7_find_fossils reads them to choose oracle requests).
    pub static PLACED: std::cell::RefCell<Vec<P>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn fossil(j: &J, w: &mut World, r: &mut Rng, p: P) -> bool {
    let rot = r.next_int_b(4) as u8;
    let n = j.get("fossil_structures").arr().len() as i32;
    if n == 0 { return false; }
    let i = r.next_int_b(n) as usize;
    let (Some(t), Some(t2)) = (template(j.get("fossil_structures").at(i).s()), template(j.get("overlay_structures").at(i).s())) else { return false };
    let (cx, cz) = (p.0 >> 4, p.2 >> 4);
    let bb = [(cx << 4) - 16, w.min_y(), (cz << 4) - 16, (cx << 4) + 15 + 16, w.max_y(), (cz << 4) + 15 + 16];
    let mut st = Settings { rot, bb: Some(bb), ..Settings::default() };
    // StructureTemplate.getSize(rotation)
    let (sx, sz) = if rot & 1 == 1 { (t.size[2], t.size[0]) } else { (t.size[0], t.size[2]) };
    let p2 = (p.0 - sx / 2, p.1, p.2 - sz / 2);
    let mut y = p.1;
    for k in 0..sx { for l in 0..sz { y = y.min(w.height(Hm::OceanFloorWg, p2.0 + k, p2.2 + l)); } }
    let k = (y - 15 - r.next_int_b(10)).max(w.min_y() + 10);
    // getZeroPositionWithTransform(p2 at y k, NONE, rot) with the template's own size
    let (a, b) = (t.size[0] - 1, t.size[2] - 1);
    let off = match rot { 3 => [0, 0, a], 1 => [b, 0, 0], 2 => [a, 0, b], _ => [0, 0, 0] };
    let p3 = [p2.0 + off[0], k, p2.2 + off[2]];
    let tb = template_box(p3, rot, [0, 0, 0], 0, t.size);
    let x = bs();
    let mut empty = 0;
    for cx in [tb[0], tb[3]] { for cy in [tb[1], tb[4]] { for cz in [tb[2], tb[5]] {
        let s = w.get((cx, cy, cz));
        if x.air(s) || matches!(x.name(s), "lava" | "water") { empty += 1; }
    } } }
    if empty > j.get("max_empty_corners_allowed").i() as i32 { return false; }
    let mut sink = Sink::default();
    st.random = Some(r.clone());
    // placeInWorld's own random draws only for containers (none in the fossils)
    let mut unused = Rng::legacy(0);
    st.procs = Proc::list(j.get("fossil_processors"));
    place_in_world(&t, w, p3, p3, &mut st, &mut unused, &mut sink);
    st.procs = Proc::list(j.get("overlay_processors"));
    place_in_world(&t2, w, p3, p3, &mut st, &mut unused, &mut sink);
    if let Some(r2) = st.random.take() { *r = r2; }
    PLACED.with(|v| v.borrow_mut().push(p));
    true
}
