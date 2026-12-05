//! The exact baseline classifier (CIRCUIT-CLASSES-v1 section 5): where does a teacher sample occur in a blueprint, under the 8 horizontal
//! symmetries (four turns, each also mirrored), with the stand-ins matching their kind? Air inside the sample's box is "anything"; the
//! properties compared are the builder's decided ones (`build::state::decided_props`: a powered, lit or triggered state does not change what
//! a circuit is). A hit labels the target's cells it covers; the learned classifier (section 6) is for the units no sample covers exactly.

use super::sample::Sample;
use super::wild::{self, Wild};
use crate::build::state::{self as S, St};
use crate::work::jobs::blueprint::{self as bpm, Blueprint};
use std::collections::HashMap;

/// A block whose collision shape is not the full cube, by name (the stand-in `mud_bricks` matches full cubes only). A heuristic over
/// vanilla 1.21.1's names: no registry needed to read a blueprint.
pub fn partial(n: &str) -> bool {
    const SUFFIX: &[&str] = &[
        "_slab",
        "_stairs",
        "_wall",
        "_fence",
        "_fence_gate",
        "_pane",
        "_carpet",
        "_button",
        "_pressure_plate",
        "_door",
        "_trapdoor",
        "_sign",
        "_banner",
        "_torch",
        "_rail",
        "_bed",
        "_candle",
        "_head",
        "_skull",
        "_coral",
        "_coral_fan",
        "_sapling",
        "_flower",
        "_mushroom",
        "_tulip",
        "_lantern",
        "_pot",
    ];
    const NAMES: &[&str] = &[
        "rail",
        "redstone_wire",
        "repeater",
        "comparator",
        "lever",
        "hopper",
        "ladder",
        "chain",
        "lantern",
        "torch",
        "candle",
        "cake",
        "anvil",
        "chipped_anvil",
        "damaged_anvil",
        "bell",
        "brewing_stand",
        "cauldron",
        "enchanting_table",
        "end_rod",
        "lightning_rod",
        "grindstone",
        "stonecutter",
        "campfire",
        "soul_campfire",
        "composter",
        "daylight_detector",
        "chest",
        "trapped_chest",
        "ender_chest",
        "snow",
        "dirt_path",
        "farmland",
        "mud",
        "soul_sand",
        "cactus",
        "bamboo",
        "scaffolding",
        "cobweb",
        "tripwire",
        "tripwire_hook",
        "lectern",
        "conduit",
        "heavy_core",
        "decorated_pot",
        "flower_pot",
        "sea_pickle",
        "turtle_egg",
        "pointed_dripstone",
        "piston_head",
        "moving_piston",
        "honey_block",
        "water",
        "lava",
        "bubble_column",
        "fire",
        "soul_fire",
        "nether_portal",
        "end_portal",
    ];
    SUFFIX.iter().any(|s| n.ends_with(s)) || NAMES.contains(&n)
}

/// One cell of a pattern: its offset, the state the sample has there, its stand-in kind if it is one.
#[derive(Clone, Debug)]
struct PCell {
    at: [i32; 3],
    st: St,
    wild: Option<Wild>,
}

/// A sample under one symmetry.
#[derive(Clone, Debug)]
pub struct Variant {
    /// 0..3 quarter turns after the mirror
    pub turns: u32,
    pub mirrored: bool,
    cells: Vec<PCell>,
}

fn cells_of(bp: &Blueprint) -> Vec<PCell> {
    let mut v: Vec<PCell> = bp
        .blocks
        .iter()
        .map(|b| {
            let p = &bp.palette[b.s as usize];
            PCell {
                at: [b.x, b.y, b.z],
                st: St::new(S::bare(&p.name), p.props.clone()),
                wild: wild::wild_of(&p.name),
            }
        })
        .collect();
    v.sort_by_key(|c| c.at);
    v
}

/// The sample's distinct symmetric variants (a symmetric sample has fewer than 8).
pub fn variants(s: &Sample) -> Vec<Variant> {
    let mut out: Vec<Variant> = Vec::new();
    for mirrored in [false, true] {
        let base = if mirrored {
            match bpm::mirror(&s.bp, "x") {
                Ok(b) => b,
                Err(_) => continue,
            }
        } else {
            s.bp.clone()
        };
        for turns in 0..4u32 {
            let bp = bpm::rotate(&base, f64::from(turns));
            let cells = cells_of(&bp);
            let key = |c: &[PCell]| -> Vec<String> {
                c.iter()
                    .map(|p| {
                        format!(
                            "{:?}{}",
                            p.at,
                            S::str_of(&p.st.name, &S::decided_props(&p.st.name, &p.st.props))
                        )
                    })
                    .collect()
            };
            if out.iter().any(|o| key(&o.cells) == key(&cells)) {
                continue;
            }
            out.push(Variant {
                turns,
                mirrored,
                cells,
            });
        }
    }
    out
}

/// A target blueprint indexed for matching.
pub struct Index<'a> {
    bp: &'a Blueprint,
    at: HashMap<[i32; 3], u32>,
    by_name: HashMap<String, Vec<[i32; 3]>>,
}

impl<'a> Index<'a> {
    pub fn new(bp: &'a Blueprint) -> Index<'a> {
        let mut at = HashMap::new();
        let mut by_name: HashMap<String, Vec<[i32; 3]>> = HashMap::new();
        for b in &bp.blocks {
            let n = S::bare(&bp.palette[b.s as usize].name).to_string();
            if crate::work::pat::is_air_ns(&n) {
                continue;
            }
            at.insert([b.x, b.y, b.z], b.s);
            by_name.entry(n).or_default().push([b.x, b.y, b.z]);
        }
        Index { bp, at, by_name }
    }
    fn state(&self, c: [i32; 3]) -> Option<(&str, &[(String, String)])> {
        self.at.get(&c).map(|&s| {
            let p = &self.bp.palette[s as usize];
            (S::bare(&p.name), p.props.as_slice())
        })
    }
}

/// Does the target cell fit the pattern cell?
fn fits(c: &PCell, have: Option<(&str, &[(String, String)])>) -> bool {
    let Some((n, props)) = have else { return false };
    match c.wild {
        Some(w) => wild::fits(w, n, props, &c.st.props, !partial(n)),
        None => S::matches(&c.st, &St::new(n, props.to_vec())),
    }
}

/// A place where a variant fits: the target position of the variant's (0, 0, 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub at: [i32; 3],
    pub turns: u32,
    pub mirrored: bool,
    /// the target cells the sample covers
    pub cells: Vec<[i32; 3]>,
}

/// Every place the sample fits in the target.
pub fn find(s: &Sample, ix: &Index<'_>) -> Vec<Hit> {
    let mut out = Vec::new();
    for v in variants(s) {
        // the anchor: the sample's concrete (non-stand-in) block the target has fewest of
        let anchor = v
            .cells
            .iter()
            .filter(|c| c.wild.is_none())
            .min_by_key(|c| ix.by_name.get(c.st.name.as_str()).map_or(0, Vec::len));
        let Some(anchor) = anchor else { continue };
        let Some(cands) = ix.by_name.get(anchor.st.name.as_str()) else {
            continue;
        };
        for &t in cands {
            let o = [
                t[0] - anchor.at[0],
                t[1] - anchor.at[1],
                t[2] - anchor.at[2],
            ];
            let at = |c: &PCell| [o[0] + c.at[0], o[1] + c.at[1], o[2] + c.at[2]];
            if v.cells.iter().all(|c| fits(c, ix.state(at(c)))) {
                out.push(Hit {
                    at: o,
                    turns: v.turns,
                    mirrored: v.mirrored,
                    cells: v.cells.iter().map(at).collect(),
                });
            }
        }
    }
    out
}

/// A partial placement: how many of the sample's cells fit, and what the target has where they do not.
#[derive(Clone, Debug)]
pub struct Near {
    pub at: [i32; 3],
    pub turns: u32,
    pub mirrored: bool,
    pub fit: usize,
    pub of: usize,
    /// (the target cell, what the sample wants there, what the target has)
    pub misses: Vec<([i32; 3], String, String)>,
}

/// The best partial placements of the sample (a diagnosis when there is no exact hit): each concrete cell of each variant is tried as
/// the anchor, so one wrong cell does not hide a near match. At most `top`, best first, one per target position.
pub fn near(s: &Sample, ix: &Index<'_>, top: usize) -> Vec<Near> {
    let mut best: HashMap<([i32; 3], u32, bool), Near> = HashMap::new();
    for v in variants(s) {
        for anchor in v.cells.iter().filter(|c| c.wild.is_none()) {
            let Some(cands) = ix.by_name.get(anchor.st.name.as_str()) else {
                continue;
            };
            for &t in cands {
                let o = [
                    t[0] - anchor.at[0],
                    t[1] - anchor.at[1],
                    t[2] - anchor.at[2],
                ];
                let key = (o, v.turns, v.mirrored);
                if best.contains_key(&key) {
                    continue;
                }
                let mut fit = 0;
                let mut misses = Vec::new();
                for c in &v.cells {
                    let at = [o[0] + c.at[0], o[1] + c.at[1], o[2] + c.at[2]];
                    let have = ix.state(at);
                    if fits(c, have) {
                        fit += 1;
                    } else {
                        let want = match c.wild {
                            Some(w) => w.name().to_string(),
                            None => {
                                S::str_of(&c.st.name, &S::decided_props(&c.st.name, &c.st.props))
                            }
                        };
                        let has = have.map_or("air".to_string(), |(n, p)| {
                            S::str_of(n, &S::decided_props(n, p))
                        });
                        misses.push((at, want, has));
                    }
                }
                best.insert(
                    key,
                    Near {
                        at: o,
                        turns: v.turns,
                        mirrored: v.mirrored,
                        fit,
                        of: v.cells.len(),
                        misses,
                    },
                );
            }
        }
    }
    let mut out: Vec<Near> = best.into_values().collect();
    out.sort_by(|a, b| b.fit.cmp(&a.fit).then(a.at.cmp(&b.at)));
    out.truncate(top);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::jobs::blueprint::{BpBlock, PState};

    type Cells<'a> = [([i32; 3], &'a str, &'a [(&'a str, &'a str)])];

    fn bp(cells: &Cells<'_>) -> Blueprint {
        let mut palette: Vec<PState> = Vec::new();
        let mut blocks = Vec::new();
        let mut hi = [0; 3];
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
            for k in 0..3 {
                hi[k] = hi[k].max(at[k] + 1);
            }
        }
        Blueprint {
            size: hi,
            palette,
            blocks,
            entities: Vec::new(),
            data_version: 3955,
            offset: None,
        }
    }

    fn sample(b: Blueprint) -> Sample {
        Sample {
            label: "test".into(),
            world: "w".into(),
            chunk: (0, 0),
            origin: [0, 0, 0],
            bp: b,
        }
    }

    /// The sample: a hopper facing east into a dropper, an any-opaque block on the dropper.
    fn hopper_line() -> Sample {
        sample(bp(&[
            (
                [0, 0, 0],
                "hopper",
                &[("facing", "east"), ("enabled", "true")],
            ),
            (
                [1, 0, 0],
                "dropper",
                &[("facing", "down"), ("triggered", "false")],
            ),
            ([1, 1, 0], "mud_bricks", &[]),
        ]))
    }

    #[test]
    fn found_under_a_turn_with_its_stand_in_filled_by_concrete() {
        // the same unit turned a quarter (east -> south), with white concrete for the stand-in, powered differently, among other blocks
        let t = bp(&[
            (
                [5, 2, 5],
                "hopper",
                &[("facing", "south"), ("enabled", "false")],
            ),
            (
                [5, 2, 6],
                "dropper",
                &[("facing", "down"), ("triggered", "true")],
            ),
            ([5, 3, 6], "white_concrete", &[]),
            ([0, 0, 0], "stone", &[]),
        ]);
        let ix = Index::new(&t);
        let hits = find(&hopper_line(), &ix);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].cells.contains(&[5, 3, 6]));
    }

    #[test]
    fn a_stand_in_does_not_take_a_block_that_behaves_otherwise() {
        let t = bp(&[
            (
                [0, 0, 0],
                "hopper",
                &[("facing", "east"), ("enabled", "true")],
            ),
            (
                [1, 0, 0],
                "dropper",
                &[("facing", "down"), ("triggered", "false")],
            ),
            ([1, 1, 0], "obsidian", &[]),
        ]);
        assert!(find(&hopper_line(), &Index::new(&t)).is_empty());
        let wrong_way = bp(&[
            (
                [0, 0, 0],
                "hopper",
                &[("facing", "west"), ("enabled", "true")],
            ),
            (
                [1, 0, 0],
                "dropper",
                &[("facing", "down"), ("triggered", "false")],
            ),
            ([1, 1, 0], "white_concrete", &[]),
        ]);
        assert!(find(&hopper_line(), &Index::new(&wrong_way)).is_empty());
    }

    #[test]
    fn near_reports_the_one_cell_that_differs() {
        let t = bp(&[
            (
                [0, 0, 0],
                "hopper",
                &[("facing", "east"), ("enabled", "true")],
            ),
            (
                [1, 0, 0],
                "dropper",
                &[("facing", "down"), ("triggered", "false")],
            ),
            ([1, 1, 0], "obsidian", &[]),
        ]);
        let n = near(&hopper_line(), &Index::new(&t), 1);
        assert_eq!((n[0].fit, n[0].of), (2, 3));
        assert_eq!(n[0].misses[0].1, "any_opaque");
        assert_eq!(n[0].misses[0].2, "minecraft:obsidian");
    }

    #[test]
    fn variants_of_a_symmetric_sample_are_counted_once() {
        let one = sample(bp(&[([0, 0, 0], "dropper", &[("facing", "down")])]));
        assert_eq!(variants(&one).len(), 1);
        assert_eq!(variants(&hopper_line()).len(), 4);
    }
}
