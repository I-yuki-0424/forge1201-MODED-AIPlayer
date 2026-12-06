//! Unit DT12: the Rust side of the real side's -Ddt.navtrace=true (tools/dt-mod NavTrace / MoveTrace): with DT_NAVTRACE=1 in the
//! environment, every createPath target, every path a mob starts to follow, the node after each navigation tick and the yaw / position /
//! wanted position around MoveControl.tick go to stderr in the real side's format (docs/proposed/fabric-engine/dt.md). Off: one load.
use super::{Mob, Server};
use std::sync::OnceLock;

static ON: OnceLock<bool> = OnceLock::new();
pub fn on() -> bool { *ON.get_or_init(|| std::env::var("DT_NAVTRACE").is_ok_and(|v| v == "1")) }
fn j(x: f64) -> String { if x == x.trunc() && x.abs() < 1e7 { format!("{x:.1}") } else { format!("{x}") } }
pub fn create_path(srv: &Server, m: &Mob, p: [i32; 3], reach: i32) {
    if on() { eprintln!("dt-nav {} mob {} createPath {},{},{} {}", srv.game_time(), m.id, p[0], p[1], p[2], reach); }
}
pub fn move_to(srv: &Server, m: &Mob, ok: bool) {
    if !on() { return; }
    let nodes = m.nav.path.as_ref().map_or(String::new(), |p| p.nodes.iter().map(|n| format!(" {},{},{}", n.x, n.y, n.z)).collect());
    eprintln!("dt-nav {} mob {} at {} {} {} ok {} path{}", srv.game_time(), m.id, j(m.pos[0]), j(m.pos[1]), j(m.pos[2]), ok, nodes);
}
pub fn tick(srv: &Server, m: &Mob) {
    if !on() { return; }
    if let Some(p) = &m.nav.path { eprintln!("dt-nav {} mob {} next {} of {} pos {} {} {} ground {}", srv.game_time(), m.id, p.next, p.nodes.len(), j(m.pos[0]), j(m.pos[1]), j(m.pos[2]), m.ground); }
}
pub fn mv(srv: &Server, m: &Mob, w: &str) {
    if !on() || m.yaw == 0.0 && w == "head" && m.vel.iter().all(|v| *v == 0.0) { return; }
    eprintln!("dt-move {} mob {} {} yRot {:?} pos {} {} wanted {} {}", srv.game_time(), m.id, w, m.yaw, j(m.pos[0]), j(m.pos[2]), j(m.mv.wanted[0]), j(m.mv.wanted[2]));
}
