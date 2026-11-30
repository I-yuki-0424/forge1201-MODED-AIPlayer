//! `forgeaip-sim serve`: the world side of the packet front end (scripts/sim/front.js, docs/implemented/SIM-PARITY-v1.md section 7). One JSON request
//! per line on stdin, one JSON answer per line on stdout. The world is a block-state world (1.21.1 tables) loaded from a server's region files around
//! a centre (or from a recorded trace), and the rules are the simulator's: digging accepted at >= 70 % of the vanilla break time (ServerPlayerGameMode),
//! the drop the tool harvests, blocks that lose their support, water that flows into a dug cell, sand and gravel that fall and land later; placing
//! with the state the click and the look give (Block.getStateForPlacement per family, the rules src/work/jobs/orient.js models); the world commands
//! the test harness sends (setblock, fill, clone, execute if/unless block(s)). Players, inventories and packets stay in front.js.
//!
//!   {"op":"open","regions":DIR,"cx":0,"cz":0,"r":16}   {"op":"chunk","cx":..,"cz":..}   {"op":"dig","x","y","z","tool","eff","ground","water","elapsed"}
//!   {"op":"place","x","y","z","face","hy","yaw","pitch","item","solid_below"}   {"op":"tick","n":..}   {"op":"cmd","line":".."}   {"op":"block","x","y","z"}
//!
//! Files: mod.rs (the request loop and dispatch), world.rs (the world commands), dig.rs (digging), place.rs (placement states), items.rs (items with
//! components), players.rs (players), containers.rs (block entities and menus).
mod containers; mod dig; mod items; mod place; mod players; mod world;
pub use dig::break_progress;
pub use place::placement;
use crate::anvil::{chunk_sections, Region};
use crate::data::{Data, Kind};
use crate::json::{self, J};
use crate::sim::Sim;
use crate::tile::{Chunk, Section, Tile, HEIGHT, MINY, SECS};
use place::{block_of_item, dir_of_yrot, DIRS};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::rc::Rc;

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(A[(n >> 18) as usize & 63] as char); s.push(A[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' }); s.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    s
}

/// The world: the chunks of the region files within `r` chunks of (cx, cz), as a tile of block states.
pub fn load_regions(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<Tile, String> {
    let (w, h) = (2 * r + 1, 2 * r + 1);
    let mut chunks: Vec<Option<Chunk>> = (0..w * h).map(|_| None).collect();
    let mut regs: HashMap<(i32, i32), Option<Region>> = HashMap::new();
    let mut unknown = HashMap::new();
    for z in 0..h { for x in 0..w {
        let (ccx, ccz) = (cx - r + x, cz - r + z);
        let (rx, rz) = (ccx.div_euclid(32), ccz.div_euclid(32));
        let reg = regs.entry((rx, rz)).or_insert_with(|| Region::open(&format!("{}/r.{}.{}.mca", dir, rx, rz)).ok());
        if let Some(reg) = reg.as_mut() {
            let (lx, lz) = (ccx.rem_euclid(32) as usize, ccz.rem_euclid(32) as usize);
            if !reg.has(lx, lz) { continue; }
            if let Ok(Some(root)) = reg.chunk_nbt(lx, lz) { chunks[(z * w + x) as usize] = chunk_sections(&root, d, &mut unknown); }
        }
    } }
    Ok(Tile { name: dir.to_string(), site: [cx * 16 + 8, 64, cz * 16 + 8], cx0: cx - r, cz0: cz - r, w, h, chunks })
}

pub struct Server { pub d: Rc<Data>, pub s: Sim }
impl Server {
    pub fn changes(&mut self) -> J {
        let j = self.s.journal.take().unwrap_or_default();
        self.s.journal = Some(vec![]);
        let mut seen: HashMap<[i32; 3], u16> = HashMap::new();
        for ((x, y, z), old) in j { seen.entry([x, y, z]).or_insert(old); }
        J::Arr(seen.into_iter().filter_map(|(p, old)| { let now = self.s.blk(p[0], p[1], p[2]).unwrap_or(0); if now != old { Some(J::nums(&[p[0] as f64, p[1] as f64, p[2] as f64, now as f64])) } else { None } }).collect())
    }
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool { self.s.kind(x, y, z) == Kind::Solid }
    pub fn handle(&mut self, q: &J) -> J {
        let i = |k: &str| q.get(k).i() as i32;
        match q.get("op").s() {
            "chunk" => {
                let (cx, cz) = (i("cx"), i("cz"));
                if self.s.blk(cx * 16, 0, cz * 16).is_none() { return J::o(vec![("cells", J::Null)]); }
                let mut bytes = Vec::with_capacity(256 * HEIGHT as usize * 2);
                for y in MINY..MINY + HEIGHT { for z in 0..16 { for x in 0..16 { let s = self.s.blk(cx * 16 + x, y, cz * 16 + z).unwrap_or(0); bytes.extend_from_slice(&s.to_le_bytes()); } } }
                J::o(vec![("minY", J::n(MINY)), ("height", J::n(HEIGHT)), ("cells", J::st(&b64(&bytes)))])
            }
            "block" => J::o(vec![("s", J::n(self.s.blk(i("x"), i("y"), i("z")).map_or(-1.0, |b| b as f64)))]),
            "dig" => {
                // ServerPlayerGameMode: START (elapsed -1) breaks at once when one tick's progress is >= 1; STOP breaks when progress x (ticks + 1) >= 0.7;
                // else the answer carries `need` (ticks to 100 %), when the server breaks it on its own (the delayed destroy, front.js schedules it)
                let (x, y, z) = (i("x"), i("y"), i("z"));
                let bid = match self.s.blk(x, y, z) { Some(b) => b, None => return J::o(vec![("ok", J::Bool(false))]) };
                let tool = q.get("tool").s().trim_start_matches("minecraft:").to_string();
                let slow = if !q.get("ground").is_null() && !q.get("ground").b() { 5.0 } else { 1.0 } * if q.get("water").b() { 5.0 } else { 1.0 };
                let (per, harvest) = match break_progress(&self.d, bid, &tool, q.get("eff").i() as i32) { Some(t) => t, None => return J::o(vec![("ok", J::Bool(false)), ("why", J::st("unbreakable"))]) };
                let per = per / slow;
                let elapsed = q.get("elapsed").i();
                let ok = if elapsed < 0 { per >= 1.0 } else { per * (elapsed + 1) as f64 >= 0.7 };
                if !ok { return J::o(vec![("ok", J::Bool(false)), ("need", J::n((1.0 / per).ceil().min(1e9)))]); }
                // the tool in a scratch pack so the simulator's harvest rule sees it; what else is in the pack afterwards is the drop
                self.s.inv = vec![None; 36];
                if !tool.is_empty() { self.s.give(&tool, 1); }
                let mut ev = vec![];
                self.s.break_block_pub([x, y, z], &mut ev);
                let drops: Vec<J> = if harvest { self.s.held().into_iter().filter_map(|(n, c)| { let c = if n == tool { c.saturating_sub(1) } else { c }; if c > 0 { Some(J::Arr(vec![J::st(&n), J::n(c as f64)])) } else { None } }).collect() } else { vec![] };
                self.s.inv = vec![None; 36];
                J::o(vec![("ok", J::Bool(true)), ("changes", self.changes()), ("drops", J::Arr(drops))])
            }
            "place" => {
                let (x, y, z) = (i("x"), i("y"), i("z"));
                let face = q.get("face").i() as usize;
                let clicked = DIRS.get(face).map(|d| d.0).unwrap_or("up");
                let cur = match self.s.blk(x, y, z) { Some(b) => b, None => return J::o(vec![("ok", J::Bool(false))]) };
                let t = if crate::sim::replaceable(&self.d.block(cur).name) || self.d.block(cur).name == "water" { [x, y, z] } else { let n = DIRS[face.min(5)].1; [x + n[0], y + n[1], z + n[2]] };
                let tn = self.d.block(self.s.blk(t[0], t[1], t[2]).unwrap_or(0)).name.clone();
                if !(crate::sim::replaceable(&tn) || tn == "water" || tn == "lava") { return J::o(vec![("ok", J::Bool(false)), ("why", J::st("occupied"))]); }
                let item = block_of_item(q.get("item").s().trim_start_matches("minecraft:"));
                if self.d.bid(&item) == self.d.unknown { return J::o(vec![("ok", J::Bool(false)), ("why", J::st("not a block"))]); }
                let solid = |dn: &str| { let v = DIRS.iter().find(|d| d.0 == dn).unwrap().1; self.solid(t[0] + v[0], t[1] + v[1], t[2] + v[2]) };
                let (name, props) = match placement(&item, clicked, q.get("hy").f(), q.get("yaw").f(), q.get("pitch").f(), &solid) { Some(r) => r, None => return J::o(vec![("ok", J::Bool(false)), ("why", J::st("refused"))]) };
                let mut kv = self.d.props_of_state(self.d.bid(&name));
                for (k, v) in props { if let Some(e) = kv.iter_mut().find(|e| e.0 == k) { e.1 = v; } }
                if tn == "water" { if let Some(e) = kv.iter_mut().find(|e| e.0 == "waterlogged") { e.1 = "true".into(); } }
                let st = self.d.state_of(&name, &kv).unwrap_or(self.d.bid(&name));
                // a bed is two blocks: the head in the cell the placer faces, refused when that cell is not free (BedBlock.getStateForPlacement)
                if name.ends_with("_bed") {
                    let fv = DIRS.iter().find(|d| d.0 == dir_of_yrot(q.get("yaw").f())).map(|d| d.1).unwrap_or([0, 0, 1]);
                    let h = [t[0] + fv[0], t[1], t[2] + fv[2]];
                    if !self.s.blk(h[0], h[1], h[2]).map_or(false, |b| crate::sim::replaceable(&self.d.block(b).name)) { return J::o(vec![("ok", J::Bool(false)), ("why", J::st("no room for the head"))]); }
                    let mut hk = kv.clone();
                    if let Some(e) = hk.iter_mut().find(|e| e.0 == "part") { e.1 = "head".into(); }
                    if let Some(hs) = self.d.state_of(&name, &hk) { self.s.set(h[0], h[1], h[2], hs); }
                }
                self.s.set(t[0], t[1], t[2], st);
                J::o(vec![("ok", J::Bool(true)), ("at", J::nums(&[t[0] as f64, t[1] as f64, t[2] as f64])), ("changes", self.changes())])
            }
            "tick" => { let mut ev = vec![]; self.s.advance(q.get("n").i().max(1), &mut ev); J::o(vec![("changes", self.changes())]) }
            "cmd" => { let (handled, out) = self.command(q.get("line").s()); J::o(vec![("handled", J::Bool(handled)), ("out", J::st(&out)), ("changes", self.changes())]) }
            o => J::o(vec![("error", J::st(&format!("unknown op {}", o)))]),
        }
    }
}

/// `forgeaip-sim serve --regions DIR --cx N --cz N [--r 16] [--data data-1.21.1.json]`
pub fn run(args: &[String]) -> Result<(), String> {
    let (mut regions, mut cx, mut cz, mut r, mut data, mut trace) = (String::new(), 0, 0, 16, format!("{}/data/data-1.21.1.json", env!("CARGO_MANIFEST_DIR")), String::new());
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() { "--regions" => regions = v, "--trace" => trace = v, "--cx" => cx = v.parse().unwrap_or(0), "--cz" => cz = v.parse().unwrap_or(0), "--r" => r = v.parse().unwrap_or(16), "--data" => data = v, _ => {} }
        i += 2;
    }
    if !std::path::Path::new(&data).exists() { data = "tools/sim/data/data-1.21.1.json".into(); }
    let d = Rc::new(Data::from_file(&data)?);
    if !d.states { return Err("serve needs the per-state tables (gen_data.js SIM_MC_VERSION)".into()); }
    // the world: region files around a centre, or the first snapshot of every chunk of a recorded run (`--trace DIR`)
    let (tile, vine) = if !trace.is_empty() {
        let mut files: Vec<String> = std::fs::read_dir(&trace).map_err(|e| format!("{}: {}", trace, e))?.filter_map(|e| e.ok()).map(|e| e.path().display().to_string()).filter(|p| p.ends_with(".jsonl")).collect();
        files.sort();
        let mut all: Option<crate::replay::Trace> = None;
        for f in &files {
            let t = crate::replay::Trace::parse(&std::fs::read_to_string(f).map_err(|e| e.to_string())?)?;
            match all.as_mut() { None => all = Some(t), Some(a) => { a.chunks.extend(t.chunks); for (k, v) in t.states { a.states.insert(k, v); } for (k, v) in t.vine_bits { a.vine_bits.insert(k, v); } } }
        }
        let t = all.ok_or("no traces")?;
        let w = crate::replay::world(&t, &d);
        (w.tile, w.vine)
    } else { (Rc::new(load_regions(&regions, &d, cx, cz, r)?), HashMap::new()) };
    let loaded = tile.chunks.iter().filter(|c| c.is_some()).count();
    let mut s = Sim::new(d.clone(), tile, 1);
    s.vine = vine;
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server { d, s };
    let out = std::io::stdout();
    let mut o = out.lock();
    writeln!(o, "{}", J::o(vec![("ready", J::Bool(true)), ("chunks", J::n(loaded as f64))]).dump()).map_err(|e| e.to_string())?;
    o.flush().ok();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() { continue; }
        let ans = match json::parse(&line) { Ok(q) => { let mut a = srv.handle(&q); if let J::Obj(v) = &mut a { v.insert(0, ("id".into(), q.get("id").clone())); } a } Err(e) => J::o(vec![("error", J::st(&e))]) };
        writeln!(o, "{}", ans.dump()).map_err(|e| e.to_string())?;
        o.flush().ok();
    }
    let _ = (Section::Uniform(0), SECS);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
    /// prismarine-block's state ids: every block's default state round-trips through its properties.
    #[test]
    fn state_ids_round_trip_through_properties() {
        let d = d();
        let mut n = 0;
        for (name, (min, _)) in &d.props_of {
            let ds = d.bid(name);
            assert!(ds >= *min, "{}", name);
            assert_eq!(d.state_of(name, &d.props_of_state(ds)), Some(ds), "{}", name);
            n += 1;
        }
        assert!(n > 1000);
        let st = d.state_of("oak_stairs", &[("facing".into(), "east".into()), ("half".into(), "top".into())]).unwrap();
        let p = d.props_of_state(st);
        assert!(p.contains(&("facing".into(), "east".into())) && p.contains(&("half".into(), "top".into())));
    }
}
