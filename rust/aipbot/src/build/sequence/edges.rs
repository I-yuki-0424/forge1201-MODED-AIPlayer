//! The static partial order of a blueprint, part 1 (docs/proposed/build-order/unit-plan.md, unit U1a of the main-storage order design):
//! the blueprint as a dense cell list (`Model`), the step graph (`Graph`: place, bucket, fill, temporary and gate nodes with their hard
//! predecessors), and the edges from block semantics: support, attachment, an observer after the cell it watches and that cell's
//! neighbours, container contents after the container and before its last free face closes. Cells only the world makes (piston heads,
//! bubble columns, flowing water) are never steps; only the dry build's final check judges them. The click is not an edge here: it is an
//! OR over a cell's allowed faces (`click_mask`), resolved by the planner (`static_order`) when the cell becomes ready.
//! Water (U1b) is `basins`, machines and rails (U1c) are `machine_edges`.

use super::dry::{self, Want};
use crate::build::state as S;
use crate::work::jobs::blueprint::Blueprint;
use std::collections::{HashMap, HashSet};

pub type Cell = [i32; 3];

/// Protocol face order (0 down, 1 up, 2 north, 3 south, 4 west, 5 east): the face of a cell toward its neighbour.
pub const FACES: [Cell; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub fn add(a: Cell, b: Cell) -> Cell {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn face_of(d: Cell) -> Option<usize> {
    FACES.iter().position(|f| *f == d)
}

/// The blueprint as the planner reads it: every cell a step places, dense (index = `u32`).
pub struct Model {
    pub size: [i32; 3],
    pub cells: Vec<Cell>,
    pub want: Vec<Want>,
    /// the state the place step sets: the final one, or for a waterlogged block the block without its water (the bucket is its own step)
    pub place_spec: Vec<String>,
    /// raw properties (machine-set ones included: a lever's `powered`)
    pub props: Vec<Vec<(String, String)>>,
    pub idx: HashMap<Cell, u32>,
    /// cells the world makes: flowing water / lava, bubble columns (judged at the end), and piston heads (`free`: never judged)
    pub derived: HashMap<Cell, Want>,
    pub free: HashSet<Cell>,
    /// the block entity holds items: a fill step
    pub items: Vec<bool>,
}

fn fluid(n: &str) -> bool {
    n == "water" || n == "lava"
}

impl Model {
    pub fn new(bp: &Blueprint) -> Model {
        let mut m = Model {
            size: bp.size,
            cells: Vec::new(),
            want: Vec::new(),
            place_spec: Vec::new(),
            props: Vec::new(),
            idx: HashMap::new(),
            derived: HashMap::new(),
            free: HashSet::new(),
            items: Vec::new(),
        };
        let mut blocks: Vec<&crate::work::jobs::blueprint::BpBlock> = bp.blocks.iter().collect();
        blocks.sort_by_key(|b| (b.y, b.x, b.z));
        for b in blocks {
            let p = &bp.palette[b.s as usize];
            let name = S::bare(&p.name).to_string();
            let c = [b.x, b.y, b.z];
            if dry::is_air(&name) || m.idx.contains_key(&c) {
                continue;
            }
            if dry::machine_made(&name) {
                m.free.insert(c);
                continue;
            }
            let w = Want {
                spec: S::str_of(&p.name, &p.props),
                decided: dry::decided_of(&name, &p.props),
                name: name.clone(),
            };
            let level0 = p.props.iter().all(|(k, v)| k != "level" || v == "0");
            if name == "bubble_column" || (fluid(&name) && !level0) {
                m.derived.insert(c, w);
                continue;
            }
            let logged = p
                .props
                .iter()
                .any(|(k, v)| k == "waterlogged" && v == "true");
            // the state a player's placement gives: dry (its water is a bucket step), and not yet moved by power (a piston retracted,
            // an observer or a diode unpowered; the machine sets those once its sources stand)
            let off = |k: &str| match k {
                "waterlogged" => logged,
                "extended" => name.ends_with("piston"),
                "powered" => name == "observer" || name == "repeater" || name == "comparator",
                "triggered" => true,
                _ => false,
            };
            let place_props: Vec<(String, String)> = p
                .props
                .iter()
                .map(|(k, v)| {
                    if off(k) {
                        (k.clone(), "false".into())
                    } else {
                        (k.clone(), v.clone())
                    }
                })
                .collect();
            let place_spec = if place_props == p.props {
                w.spec.clone()
            } else {
                S::str_of(&p.name, &place_props)
            };
            let items = b
                .nbt
                .as_ref()
                .and_then(|n| n.get("Items"))
                .is_some_and(|l| !crate::work::nbtfile::list(l).is_empty());
            m.idx.insert(c, m.cells.len() as u32);
            m.cells.push(c);
            m.want.push(w);
            m.place_spec.push(place_spec);
            m.props.push(p.props.clone());
            m.items.push(items);
        }
        m
    }

    pub fn at(&self, c: Cell) -> Option<u32> {
        self.idx.get(&c).copied()
    }

    pub fn name(&self, i: u32) -> &str {
        &self.want[i as usize].name
    }

    pub fn prop(&self, i: u32, k: &str) -> Option<&str> {
        self.props[i as usize]
            .iter()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }

    /// A waterlogged block (its water is a bucket step after the block).
    pub fn logged(&self, i: u32) -> bool {
        self.prop(i, "waterlogged") == Some("true")
    }

    /// A fluid source cell (a bucket step, nothing to click on it afterwards).
    pub fn source(&self, i: u32) -> bool {
        fluid(self.name(i))
    }

    /// Something a click can be made on once it stands (not a fluid, not wire or string: their outline is too thin to aim at reliably).
    pub fn clickable(&self, i: u32) -> bool {
        let n = self.name(i);
        !(fluid(n) || n == "redstone_wire" || n == "tripwire" || n == "light")
    }

    /// The dry build's wanted states: every placed cell and every derived one.
    pub fn wants(&self) -> HashMap<Cell, Want> {
        let mut w: HashMap<Cell, Want> = self
            .cells
            .iter()
            .zip(self.want.iter())
            .map(|(c, w)| (*c, w.clone()))
            .collect();
        for (c, d) in &self.derived {
            w.insert(*c, d.clone());
        }
        w
    }
}

/// A step of the order. Cells are `Model` indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// place the block (for a waterlogged block: without its water)
    Place(u32),
    /// a bucket: a fluid source, or the water of a waterlogged block
    Bucket(u32),
    /// put the blueprint's items into the container
    Fill(u32),
    /// a temporary block (rail: a temporary rail) outside the blueprint, and its removal
    Temp(Cell, bool),
    Untemp(Cell, bool),
    /// no action: a barrier many cells wait for (a machine's "all parts stand", a basin's "all walls stand")
    Gate,
}

/// Why an edge exists (reported, and kept in the plan for repair).
pub mod why {
    pub const SUPPORT: u8 = 1;
    pub const ATTACHED: u8 = 2;
    pub const WATCHED: u8 = 3;
    pub const WATCH_AROUND: u8 = 4;
    pub const FILL: u8 = 5;
    pub const KEEP_OPEN: u8 = 6;
    pub const PART: u8 = 7;
    pub const SOURCE: u8 = 8;
    pub const OBSERVER: u8 = 9;
    pub const PUSH: u8 = 10;
    pub const RAIL: u8 = 11;
    pub const RAIL_TEMP: u8 = 12;
    pub const WALL: u8 = 13;
    pub const WATER: u8 = 14;
    pub const CLICK: u8 = 15;
    pub const TEMP: u8 = 16;
    pub const LOGGED: u8 = 17;
    pub const NAMES: [&str; 18] = [
        "-",
        "support",
        "attached",
        "watched",
        "watch_around",
        "fill",
        "keep_open",
        "part",
        "source",
        "observer",
        "push",
        "rail",
        "rail_temp",
        "wall",
        "water",
        "click",
        "temp",
        "logged",
    ];
}

/// The step graph: nodes and their hard predecessors.
pub struct Graph {
    pub nodes: Vec<Step>,
    pub preds: Vec<Vec<(u32, u8)>>,
    /// per cell: its place node, its bucket and fill nodes if any
    pub place: Vec<u32>,
    pub bucket: HashMap<u32, u32>,
    pub fill: HashMap<u32, u32>,
    /// cells a temporary block may not take (an observer's watched cell, beside water, a temporary rail's cell)
    pub no_temp: HashSet<Cell>,
    /// cells a temporary block takes only when nothing else will do (beside a redstone part: before the machine's sources stand, a
    /// temporary there powers nothing; the dry build judges it)
    pub soft_no_temp: HashSet<Cell>,
    /// the cell (Model index) a temporary rail serves, per temp node
    pub serves: HashMap<u32, u32>,
    /// piston heads (cells only the machine fills): the gate after which the head stands (its machine's sources are in)
    pub head_gate: HashMap<Cell, u32>,
    /// (neighbour of a watched cell, observer): soft edges, added by `machine_edges` where they close no cycle
    pub watch_around: Vec<(u32, u32)>,
    /// observers that hold up the cell they watch: built with the machine's parts, not last
    pub early_obs: HashSet<u32>,
}

impl Graph {
    pub fn add(&mut self, s: Step) -> u32 {
        self.nodes.push(s);
        self.preds.push(Vec::new());
        (self.nodes.len() - 1) as u32
    }

    pub fn edge(&mut self, a: u32, b: u32, w: u8) {
        if a != b {
            self.preds[b as usize].push((a, w));
        }
    }

    /// The cell a node belongs to (its own, or the one a temporary serves).
    pub fn cell_of(&self, n: u32) -> Option<u32> {
        match self.nodes[n as usize] {
            Step::Place(i) | Step::Bucket(i) | Step::Fill(i) => Some(i),
            _ => self.serves.get(&n).copied(),
        }
    }

    pub fn edges(&self) -> usize {
        self.preds.iter().map(Vec::len).sum()
    }
}

fn dir(f: &str) -> Option<Cell> {
    Some(match f {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => return None,
    })
}

fn neg(c: Cell) -> Cell {
    [-c[0], -c[1], -c[2]]
}

/// The cell a block hangs on, if other than the one under it (as graph.rs `attached_to`).
pub fn attached_to(m: &Model, i: u32) -> Option<Cell> {
    let c = m.cells[i as usize];
    let n = m.name(i);
    let facing = m.prop(i, "facing").and_then(dir);
    let wall = n.ends_with("wall_torch")
        || n == "ladder"
        || n.ends_with("_wall_sign")
        || n.ends_with("_wall_banner")
        || n.ends_with("_wall_head")
        || n.ends_with("_wall_skull")
        || n == "tripwire_hook"
        || n == "cocoa";
    if wall {
        return facing.map(|f| add(c, neg(f)));
    }
    if n.ends_with("_button") || n == "lever" || n == "grindstone" {
        return match m.prop(i, "face") {
            Some("floor") => Some(add(c, [0, -1, 0])),
            Some("ceiling") => Some(add(c, [0, 1, 0])),
            Some("wall") => facing.map(|f| add(c, neg(f))),
            _ => None,
        };
    }
    if n == "pointed_dripstone" && m.prop(i, "vertical_direction") == Some("down") {
        return Some(add(c, [0, 1, 0]));
    }
    if n.ends_with("_hanging_sign") || (n == "lantern" && m.prop(i, "hanging") == Some("true")) {
        return Some(add(c, [0, 1, 0]));
    }
    None
}

pub fn needs_under(n: &str) -> bool {
    forgeaip_sim::sim::needs_floor(n)
        || forgeaip_sim::sim::gravity_block(n)
        || n.ends_with("anvil")
        || n == "scaffolding"
        || n.ends_with("_bed")
        || n == "pointed_dripstone"
        || n == "redstone_torch"
        || n == "torch"
        || n == "soul_torch"
}

const ALL: u8 = 0b11_1111;
const SIDES: u8 = 0b11_1100;

/// The faces (bits in `FACES` order) a click may be made on to place this state: the block it hangs on, the floor for what stands on
/// one, the face a hopper points into, the axis of a log, the half of a slab / stair / trapdoor. Everything else takes its facing from
/// the look, so any face does.
pub fn click_mask(m: &Model, i: u32) -> u8 {
    let c = m.cells[i as usize];
    let n = m.name(i);
    if let Some(a) = attached_to(m, i) {
        return face_of([a[0] - c[0], a[1] - c[1], a[2] - c[2]]).map_or(ALL, |f| 1 << f);
    }
    if needs_under(n) && !forgeaip_sim::sim::gravity_block(n) && !n.ends_with("anvil") {
        return 1;
    }
    if n == "hopper" {
        return match m.prop(i, "facing").and_then(dir).and_then(face_of) {
            Some(0) | None => 0b11,
            Some(f) => 1 << f,
        };
    }
    if n != "nether_portal" {
        match m.prop(i, "axis") {
            Some("y") => return 0b11,
            Some("z") => return 0b1100,
            Some("x") => return 0b11_0000,
            _ => {}
        }
    }
    match (m.prop(i, "type"), m.prop(i, "half")) {
        (Some("top"), _) if n.ends_with("_slab") => SIDES | 0b10,
        (Some("bottom"), _) if n.ends_with("_slab") => SIDES | 0b1,
        (_, Some("top")) if n.ends_with("_stairs") || n.ends_with("_trapdoor") => SIDES | 0b10,
        (_, Some("bottom")) if n.ends_with("_stairs") || n.ends_with("_trapdoor") => SIDES | 0b1,
        _ => ALL,
    }
}

/// Blocks whose own state follows their neighbours (an observer watching one fires when a neighbour comes): its watch-around edges.
fn shape_follows(n: &str) -> bool {
    n == "redstone_wire"
        || n.ends_with("rail")
        || n.ends_with("_fence")
        || n.ends_with("_wall")
        || n.ends_with("_pane")
        || n == "iron_bars"
        || n.ends_with("_stairs")
        || n.ends_with("chest")
        || n == "note_block"
        || n == "tripwire"
        || n == "repeater"
        || n == "comparator"
        || n.ends_with("_door")
}

/// The graph with the part-1 edges: one place node per cell, support, attachment, watched (+ around), container contents.
pub fn base(m: &Model) -> Graph {
    let n = m.cells.len();
    let mut g = Graph {
        nodes: Vec::with_capacity(n + n / 8),
        preds: Vec::with_capacity(n + n / 8),
        place: Vec::with_capacity(n),
        bucket: HashMap::new(),
        fill: HashMap::new(),
        no_temp: HashSet::new(),
        soft_no_temp: HashSet::new(),
        serves: HashMap::new(),
        head_gate: HashMap::new(),
        watch_around: Vec::new(),
        early_obs: HashSet::new(),
    };
    for i in 0..n as u32 {
        let k = if m.source(i) {
            Step::Bucket(i)
        } else {
            Step::Place(i)
        };
        let p = g.add(k);
        g.place.push(p);
        if k == Step::Bucket(i) {
            g.bucket.insert(i, p);
        }
    }
    for i in 0..n as u32 {
        let c = m.cells[i as usize];
        let name = m.name(i);
        let me = g.place[i as usize];
        let hangs = name == "pointed_dripstone" && m.prop(i, "vertical_direction") == Some("down");
        if needs_under(name) && !hangs {
            if let Some(u) = m.at(add(c, [0, -1, 0])) {
                g.edge(g.place[u as usize], me, why::SUPPORT);
            }
        }
        if let Some(a) = attached_to(m, i).and_then(|a| m.at(a)) {
            g.edge(g.place[a as usize], me, why::ATTACHED);
        }
        if name == "observer" {
            if let Some(f) = m.prop(i, "facing").and_then(dir) {
                let w = add(c, f);
                // a watched cell that stands on or hangs from this observer (a comparator on it): the observer first and early, with the
                // machine's parts (its one pulse comes before the sources: nothing is armed); `machine_edges` keeps it out of the last phase
                let rests = m.at(w).is_some_and(|wi| {
                    (needs_under(m.name(wi)) && add(w, [0, -1, 0]) == c)
                        || attached_to(m, wi) == Some(c)
                });
                if rests {
                    g.early_obs.insert(i);
                } else if let Some(wi) = m.at(w) {
                    g.edge(g.place[wi as usize], me, why::WATCHED);
                    if shape_follows(m.name(wi)) {
                        for d in FACES {
                            let k = add(w, d);
                            if k == c {
                                continue;
                            }
                            if let Some(ki) = m.at(k) {
                                // kept only if ki does not itself come after an observer (machine_edges decides: a cycle else)
                                g.watch_around.push((ki, i));
                            }
                        }
                    }
                }
            }
        }
    }
    // container contents: after the container, before the last of its faces closes (the cell above if it is a face of the blueprint:
    // a chest does not open under a block; else the first face that does not hold the container up)
    for i in 0..n as u32 {
        if !m.items[i as usize] {
            continue;
        }
        let c = m.cells[i as usize];
        let f = g.add(Step::Fill(i));
        g.fill.insert(i, f);
        g.edge(g.place[i as usize], f, why::FILL);
        let faces: Vec<u32> = FACES.iter().filter_map(|d| m.at(add(c, *d))).collect();
        if faces.len() < 6 {
            continue;
        }
        let holds: HashSet<u32> = g.preds[g.place[i as usize] as usize]
            .iter()
            .map(|(p, _)| *p)
            .collect();
        let keep = [1usize, 2, 3, 4, 5, 0]
            .iter()
            .filter_map(|&k| m.at(add(c, FACES[k])))
            .find(|k| !holds.contains(&g.place[*k as usize]));
        if let Some(k) = keep {
            g.edge(f, g.place[k as usize], why::KEEP_OPEN);
        }
    }
    // cells a temporary block may not take: an observer's watched cell, the free neighbours of redstone parts
    for i in 0..n as u32 {
        let c = m.cells[i as usize];
        let name = m.name(i);
        if name == "observer" {
            if let Some(f) = m.prop(i, "facing").and_then(dir) {
                g.no_temp.insert(add(c, f));
            }
        }
        if super::plan::redstone(name) {
            for d in FACES {
                g.soft_no_temp.insert(add(c, d));
            }
        }
        // scaffolding takes its distance and `bottom` from what is under and beside it: a temporary there changes it
        if name == "scaffolding" {
            for d in FACES {
                g.no_temp.insert(add(c, d));
            }
        }
    }
    g.no_temp.retain(|c| !m.idx.contains_key(c));
    g.soft_no_temp.retain(|c| !m.idx.contains_key(c));
    g
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::work::jobs::blueprint::{BpBlock, PState};

    pub fn bp(cells: &[([i32; 3], &str, &[(&str, &str)])]) -> Blueprint {
        let mut palette = vec![PState {
            name: "minecraft:air".into(),
            props: vec![],
        }];
        let mut blocks = vec![];
        for (at, n, p) in cells {
            palette.push(PState {
                name: format!("minecraft:{n}"),
                props: p
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            });
            blocks.push(BpBlock {
                x: at[0],
                y: at[1],
                z: at[2],
                s: (palette.len() - 1) as u32,
                nbt: None,
            });
        }
        Blueprint {
            size: [12, 8, 12],
            palette,
            blocks,
            entities: vec![],
            data_version: 3955,
            offset: None,
        }
    }

    #[test]
    fn order_plan_edges_support_attach_watch_and_click_faces() {
        let b = bp(&[
            ([0, 0, 0], "stone", &[]),
            ([0, 1, 0], "rail", &[("shape", "north_south")]),
            ([1, 0, 0], "redstone_wall_torch", &[("facing", "east")]),
            ([0, 0, 2], "observer", &[("facing", "north")]),
            ([0, 0, 1], "redstone_wire", &[]),
            ([3, 0, 3], "hopper", &[("facing", "east")]),
            ([5, 0, 5], "oak_log", &[("axis", "x")]),
            ([6, 0, 6], "piston_head", &[("facing", "east")]),
            ([7, 0, 7], "water", &[("level", "3")]),
        ]);
        let m = Model::new(&b);
        assert_eq!(m.cells.len(), 7);
        assert!(m.free.contains(&[6, 0, 6]) && m.derived.contains_key(&[7, 0, 7]));
        let g = base(&m);
        let pre = |c: Cell| -> Vec<(Cell, u8)> {
            let i = m.at(c).unwrap();
            g.preds[g.place[i as usize] as usize]
                .iter()
                .map(|(p, w)| (m.cells[g.cell_of(*p).unwrap() as usize], *w))
                .collect()
        };
        assert_eq!(pre([0, 1, 0]), vec![([0, 0, 0], why::SUPPORT)]);
        assert_eq!(pre([1, 0, 0]), vec![([0, 0, 0], why::ATTACHED)]);
        let obs = pre([0, 0, 2]);
        assert!(obs.contains(&([0, 0, 1], why::WATCHED)), "{obs:?}");
        assert_eq!(click_mask(&m, m.at([3, 0, 3]).unwrap()), 1 << 5);
        assert_eq!(click_mask(&m, m.at([5, 0, 5]).unwrap()), 0b11_0000);
        assert_eq!(click_mask(&m, m.at([1, 0, 0]).unwrap()), 1 << 4);
        assert!(g.soft_no_temp.contains(&[0, 0, 3]) && !g.no_temp.contains(&[0, 0, 1]));
    }
}
