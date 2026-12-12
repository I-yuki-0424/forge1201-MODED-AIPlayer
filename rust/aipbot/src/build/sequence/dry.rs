//! The dry build: the Rust server (`forgeaip_sim::serve`) in memory, a flat world of stone under the blueprint, the blueprint's cells set one
//! at a time in a planned order, each with its neighbour updates and the ticks until the world is quiet. The judge of an order
//! (docs/proposed/BUILD-ORDER-v1.md): every block change other than the cell just set is a fault (a circuit that fires, a block that pops or
//! falls, a fluid that runs, a piston head in a cell not yet built); after the last cell the world settles and every cell must hold its
//! state (decided properties, `build::state::decided_props`). The world is the truth: the planner reads which cells stand from here.

use crate::build::state as S;
use crate::work::jobs::blueprint::Blueprint;
use forgeaip_sim::data::Data;
use forgeaip_sim::json::J;
use forgeaip_sim::serve::Server;
use forgeaip_sim::sim::Sim;
use forgeaip_sim::tile::{Chunk, Section, Tile, MINY, SECS};
use std::collections::HashMap;
use std::rc::Rc;

/// World y of the blueprint's y 0: section 1 starts here; section 0 (y -64..-49) is stone, the ground.
pub const BASE: i32 = MINY + 16;
/// World x / z of the blueprint's 0: one chunk of margin.
pub const MARGIN: i32 = 16;
/// Ticks a placement may take to quiet down (two quiet ticks end it earlier); the settle at the end.
const SETTLE: usize = 24;
const FINAL: usize = 60;

#[derive(Clone, Debug)]
pub struct Want {
    /// the full state as `setblock` takes it
    pub spec: String,
    pub name: String,
    pub decided: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// a built cell no longer holds its state (popped, pushed, changed by a circuit)
    Disturbed,
    /// a cell of the blueprint not yet built got a block (fluid, piston head, falling block)
    Spill,
    /// a block appeared outside the blueprint
    Outside,
    /// the server refused the state (unknown block, e.g. a newer version's)
    Refused,
    /// after the last cell and the settle, the cell is wrong
    Final,
}

pub struct Dry {
    pub srv: Server,
    pub want: HashMap<[i32; 3], Want>,
    /// cells (blueprint coordinates) that hold their wanted state now
    pub standing: HashMap<[i32; 3], bool>,
    pub faults: Vec<(usize, [i32; 3], Fault)>,
    pub step: usize,
    pub size: [i32; 3],
    /// blueprint cells only the machine fills (a piston head): whatever happens there is no fault
    pub free: std::collections::HashSet<[i32; 3]>,
    /// cells the world derives (flowing water, bubble columns): never placed, not judged while building, judged by `finish`
    pub derived: std::collections::HashSet<[i32; 3]>,
    /// planned temporary blocks standing now (outside the blueprint): their own changes are no fault
    pub temps: std::collections::HashSet<[i32; 3]>,
    /// cells placed in a state that is not yet their final one (a waterlogged block before its bucket): the decided props they hold now
    pub interim: HashMap<[i32; 3], Vec<(String, String)>>,
    /// placements stop ticking only after at least this many ticks (water and circuits act late; set by the replay per step)
    pub min_ticks: usize,
}

/// Properties the running machine sets, not the builder (Fable, 2026-12-06; build_t.js counts them as `dynamic`): compared nowhere here.
fn machine_set(name: &str, k: &str) -> bool {
    match k {
        "extended" | "powered" | "power" | "triggered" | "locked" | "enabled" | "short" => true,
        "lit" => !(name.contains("candle") || name.contains("campfire")),
        _ => false,
    }
}

/// The decided properties of a state without the machine-set ones, sorted (the blueprint and the server list them in different orders).
pub fn decided_of(name: &str, props: &[(String, String)]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = S::decided_props(name, props)
        .into_iter()
        .filter(|(k, _)| !machine_set(name, k))
        .collect();
    v.sort();
    v
}

/// Cells only a running machine makes: a piston's head, a moving piston (not placed; build_t.js judges them as `dynamic`).
pub fn machine_made(name: &str) -> bool {
    name == "piston_head" || name == "moving_piston"
}

fn decided(d: &Data, sid: u16) -> (String, Vec<(String, String)>) {
    let name = d.block(sid).name.clone();
    let props = d.props_of_state(sid);
    let dec = decided_of(&name, &props);
    (name, dec)
}

/// `minecraft:name[a=b,...]` -> (bare name, props).
pub fn parse_spec(spec: &str) -> (String, Vec<(String, String)>) {
    let (n, rest) = match spec.find('[') {
        Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')),
        None => (spec, ""),
    };
    let props = rest
        .split(',')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    (S::bare(n).to_string(), props)
}

pub fn is_air(n: &str) -> bool {
    n == "air" || n == "cave_air" || n == "void_air"
}

impl Dry {
    pub fn new(d: Rc<Data>, bp: &Blueprint) -> Dry {
        let mut want = HashMap::new();
        let mut free = std::collections::HashSet::new();
        for b in &bp.blocks {
            let p = &bp.palette[b.s as usize];
            let name = S::bare(&p.name).to_string();
            if machine_made(&name) {
                free.insert([b.x, b.y, b.z]);
                continue;
            }
            if is_air(&name) {
                continue;
            }
            want.insert(
                [b.x, b.y, b.z],
                Want {
                    spec: S::str_of(&p.name, &p.props),
                    decided: decided_of(&name, &p.props),
                    name,
                },
            );
        }
        Self::with(d, bp.size, want, free)
    }

    /// The dry world for `want` (blueprint coordinates) in a box of `size`, `free` cells never judged.
    pub fn with(
        d: Rc<Data>,
        size: [i32; 3],
        want: HashMap<[i32; 3], Want>,
        free: std::collections::HashSet<[i32; 3]>,
    ) -> Dry {
        let sx = size[0].abs() + 2 * MARGIN;
        let sz = size[2].abs() + 2 * MARGIN;
        let (w, h) = ((sx + 15) / 16, (sz + 15) / 16);
        let stone = d.bid("stone");
        let chunks = (0..w * h)
            .map(|_| {
                Some(Chunk {
                    secs: (0..SECS)
                        .map(|s| Section::Uniform(if s == 0 { stone } else { 0 }))
                        .collect(),
                })
            })
            .collect();
        let tile = Rc::new(Tile {
            name: "dry".into(),
            site: [MARGIN, BASE, MARGIN],
            cx0: 0,
            cz0: 0,
            w,
            h,
            chunks,
            extra: Default::default(),
        });
        let mut s = Sim::new(d.clone(), tile, 1);
        s.hostile_scale = 0.0;
        s.tick = 6000;
        s.journal = Some(vec![]);
        let mut srv = Server::new(d, s);
        for g in [
            "randomTickSpeed 0",
            "doMobSpawning false",
            "doFireTick false",
            "doDaylightCycle false",
            "doWeatherCycle false",
        ] {
            srv.command(&format!("gamerule {g}"));
        }
        // seeded as serve/dt.rs seeds a scenario (Level.random, randValue, the entity counters): the same order gives the same faults
        srv.set_world_seed(1);
        srv.s.rt.random = forgeaip_sim::jrand::JRandom::new(1);
        srv.s.rt.rand_value = 1;
        srv.ents.seed = 1001;
        srv.s.rt.entity_seed = 2001;
        srv.s.rt.item_seed = 3001;
        srv.ents.shuffle_seed = 4001;
        srv.ents.sensor_rng = forgeaip_sim::jrand::JRandom::new(5001);
        srv.s.next_id = 1000;
        let _ = srv.changes();
        Dry {
            srv,
            standing: want.keys().map(|k| (*k, false)).collect(),
            want,
            faults: Vec::new(),
            step: 0,
            size,
            free,
            derived: Default::default(),
            temps: Default::default(),
            interim: HashMap::new(),
            min_ticks: 0,
        }
    }

    pub fn world(c: [i32; 3]) -> [i32; 3] {
        [c[0] + MARGIN, c[1] + BASE, c[2] + MARGIN]
    }

    fn local(w: [i32; 3]) -> [i32; 3] {
        [w[0] - MARGIN, w[1] - BASE, w[2] - MARGIN]
    }

    /// Is a world cell (blueprint coordinates) occupied by a block now (anything but air; the ground counts)?
    pub fn occupied(&self, c: [i32; 3]) -> bool {
        let w = Self::world(c);
        match self.srv.s.blk(w[0], w[1], w[2]) {
            Some(b) => !is_air(&self.srv.d.block(b).name),
            None => true,
        }
    }

    /// Is the block at c something a click can be made on (a full or partial block, not air or a fluid)?
    pub fn clickable(&self, c: [i32; 3]) -> bool {
        let w = Self::world(c);
        match self.srv.s.blk(w[0], w[1], w[2]) {
            Some(b) => {
                let n = &self.srv.d.block(b).name;
                !is_air(n) && n != "water" && n != "lava" && n != "bubble_column"
            }
            None => false,
        }
    }

    fn holds(&self, c: [i32; 3], sid: u16) -> bool {
        let Some(w) = self.want.get(&c) else {
            return false;
        };
        let (n, dec) = decided(&self.srv.d, sid);
        n == w.name && dec == w.decided
    }

    /// Set one cell (blueprint coordinates) to its wanted state, let the world run until it is quiet, record the faults. Returns false
    /// when the server refused the state.
    pub fn place(&mut self, c: [i32; 3]) -> bool {
        let Some(w) = self.want.get(&c) else {
            self.step += 1;
            return false;
        };
        let spec = w.spec.clone();
        self.place_as(c, &spec, true)
    }

    /// Set a blueprint cell to `spec`: its final state (`last`), or an interim one (a waterlogged block before its water), judged against
    /// that state until the final one comes.
    pub fn place_as(&mut self, c: [i32; 3], spec: &str, last: bool) -> bool {
        self.step += 1;
        let out = self.srv.setblock(Self::world(c), spec, "replace");
        if !out.starts_with("Changed") {
            self.faults.push((self.step, c, Fault::Refused));
            return false;
        }
        if last {
            self.interim.remove(&c);
        } else {
            let (n, props) = parse_spec(spec);
            self.interim.insert(c, decided_of(&n, &props));
        }
        self.run(SETTLE.max(self.min_ticks + 2), Some(c));
        true
    }

    /// Put a planned temporary block (outside the blueprint) at c, or take it away (`spec` None); its own changes are no fault.
    pub fn temp(&mut self, c: [i32; 3], spec: Option<&str>) -> bool {
        self.step += 1;
        let out = self
            .srv
            .setblock(Self::world(c), spec.unwrap_or("minecraft:air"), "replace");
        let ok = out.starts_with("Changed");
        if spec.is_some() {
            self.temps.insert(c);
        }
        self.run(SETTLE.max(self.min_ticks + 2), Some(c));
        if spec.is_none() {
            self.temps.remove(&c);
        }
        if !ok {
            self.faults.push((self.step, c, Fault::Refused));
        }
        ok
    }

    /// Tick until two quiet ticks (at most `max`), judging every change.
    fn run(&mut self, max: usize, just: Option<[i32; 3]>) {
        let mut ch = self.take_changes();
        let mut quiet = 0;
        for t in 0..max {
            if quiet >= 2 && t >= self.min_ticks {
                break;
            }
            // the answer carries the tick's changes (handle drains the journal into it)
            let a = self.srv.handle(&J::o(vec![("op", J::st("tick"))]));
            let more = Self::changes_of(a.get("changes"));
            quiet = if more.is_empty() { quiet + 1 } else { 0 };
            ch.extend(more);
        }
        // a cell judged once per step, by the state it ends the step in (a rail bent and bent back, a piston through moving_piston and
        // back are no fault; what they moved elsewhere is judged there)
        let mut last: HashMap<[i32; 3], u16> = HashMap::new();
        let mut order = Vec::new();
        for (wpos, sid) in ch {
            if last.insert(wpos, sid).is_none() {
                order.push(wpos);
            }
        }
        let ch: Vec<([i32; 3], u16)> = order.into_iter().map(|w| (w, last[&w])).collect();
        for (wpos, sid) in ch {
            let c = Self::local(wpos);
            if self.free.contains(&c) || self.derived.contains(&c) || self.temps.contains(&c) {
                continue;
            }
            let air = is_air(&self.srv.d.block(sid).name);
            if let Some(dec) = self.interim.get(&c) {
                let (n, have) = decided(&self.srv.d, sid);
                if n != self.want.get(&c).map_or("", |w| w.name.as_str()) || &have != dec {
                    self.faults.push((self.step, c, Fault::Disturbed));
                }
                continue;
            }
            if Some(c) == just {
                let ok = self.holds(c, sid);
                self.standing.insert(c, ok);
                if !ok {
                    self.faults.push((self.step, c, Fault::Disturbed));
                }
                continue;
            }
            match self.standing.get(&c).copied() {
                Some(true) => {
                    if !self.holds(c, sid) {
                        self.standing.insert(c, false);
                        self.faults.push((self.step, c, Fault::Disturbed));
                    }
                }
                Some(false) => {
                    // a fluid reaching a cell of its own basin that is still to be filled is no spill
                    let same_fluid = self.want.get(&c).is_some_and(|w| {
                        (w.name == "water" || w.name == "lava")
                            && self.srv.d.block(sid).name == w.name
                    });
                    if self.holds(c, sid) {
                        self.standing.insert(c, true);
                    } else if !air && !same_fluid {
                        self.faults.push((self.step, c, Fault::Spill));
                    }
                }
                None => {
                    if !air {
                        self.faults.push((self.step, c, Fault::Outside));
                    }
                }
            }
        }
    }

    /// The changes since the last call: (world cell, its state now), each cell once, only when it differs from before.
    fn take_changes(&mut self) -> Vec<([i32; 3], u16)> {
        Self::changes_of(&self.srv.changes())
    }

    fn changes_of(j: &J) -> Vec<([i32; 3], u16)> {
        j.arr()
            .iter()
            .map(|c| {
                (
                    [c.at(0).i() as i32, c.at(1).i() as i32, c.at(2).i() as i32],
                    c.at(3).i() as u16,
                )
            })
            .collect()
    }

    /// The state the world holds at a cell (blueprint coordinates), as `name[props]` (for reports).
    pub fn state_at(&self, c: [i32; 3]) -> String {
        let w = Self::world(c);
        let sid = self.srv.s.blk(w[0], w[1], w[2]).unwrap_or(0);
        let (n, props) = (
            self.srv.d.block(sid).name.clone(),
            self.srv.d.props_of_state(sid),
        );
        S::str_of(&n, &props)
    }

    /// After the last cell: settle, then every cell must hold its state.
    pub fn finish(&mut self) -> usize {
        self.step += 1;
        self.run(FINAL, None);
        let mut wrong = 0;
        let mut cells: Vec<[i32; 3]> = self.want.keys().copied().collect();
        cells.sort();
        for c in cells {
            let w = Self::world(c);
            let sid = self.srv.s.blk(w[0], w[1], w[2]).unwrap_or(0);
            if !self.holds(c, sid) {
                wrong += 1;
                self.faults.push((self.step, c, Fault::Final));
            }
        }
        wrong
    }
}
