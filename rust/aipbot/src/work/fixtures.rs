//! The data side of src/skills/fixtures.js and of the library's `isFixture` (src/work/service/library.js): what a box and a bed are, which
//! container a block on top would shut, a bot's short dimension name, and the shared set of boxes and beds the bots placed themselves
//! (`bot.__placed` / `service.placed`: one Set of "x,y,z" for every bot of the service, no dimension in the key, as in JS).
//! What the skills layer does with it (refusing to break a fixture, `place` refusing a cell over a container) is the skills port's.

use super::pat::shulker;
use std::collections::HashSet;

/// `BOX`: /^((minecraft:)?(chest|trapped_chest|barrel|ender_chest|(?:[a-z]+_)?shulker_box)|enderstorage:ender_(chest|tank))$/
pub fn is_box(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(n, "chest" | "trapped_chest" | "barrel" | "ender_chest")
        || shulker(n)
        || matches!(name, "enderstorage:ender_chest" | "enderstorage:ender_tank")
}

/// `BED`: /(^|:)[a-z_]*_bed$/
pub fn is_bed(name: &str) -> bool {
    let tail = |t: &str| {
        t.strip_suffix("_bed")
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
    };
    tail(name)
        || name
            .char_indices()
            .filter(|(_, c)| *c == ':')
            .any(|(i, _)| tail(&name[i + 1..]))
}

/// `CONTAINER_TOP`: /(^|:)(chest|trapped_chest|ender_chest|(?:[a-z]+_)?shulker_box)$/
pub fn is_container_top(name: &str) -> bool {
    let t = |s: &str| matches!(s, "chest" | "trapped_chest" | "ender_chest") || shulker(s);
    t(name)
        || name
            .char_indices()
            .filter(|(_, c)| *c == ':')
            .any(|(i, _)| t(&name[i + 1..]))
}

/// `coversContainer(w, cell)`: would a block at `cell` sit on a container? `name_below`: the name of the block under it (None: not loaded).
pub fn covers_container(name_below: Option<&str>) -> bool {
    name_below.is_some_and(is_container_top)
}

/// `dimOf(bot)`: overworld, nether, end, or the dimension's id without `minecraft:`.
pub fn dim_of(dimension: Option<&str>) -> String {
    let d = dimension.filter(|d| !d.is_empty()).unwrap_or("overworld");
    let d = d.strip_prefix("minecraft:").unwrap_or(d);
    match d {
        "the_nether" => "nether".into(),
        "the_end" => "end".into(),
        _ => d.into(),
    }
}

/// The shared set of boxes and beds the bots placed from their packs (`placed`), keyed by cell only.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub cells: HashSet<(i32, i32, i32)>,
}
impl Placed {
    /// `isOwn(bot, cell)`.
    pub fn is_own(&self, c: (i32, i32, i32)) -> bool {
        self.cells.contains(&c)
    }
    /// `markPlaced(bot, name, cell)`: remembered while it is a box or a bed.
    pub fn mark_placed(&mut self, name: &str, c: (i32, i32, i32)) {
        if is_box(name) || is_bed(name) {
            self.cells.insert(c);
        }
    }
    /// `unmark(bot, cell)`.
    pub fn unmark(&mut self, c: (i32, i32, i32)) {
        self.cells.remove(&c);
    }
    /// Kept across restarts (state.json `placed`): "x,y,z" keys.
    pub fn keys(&self) -> Vec<String> {
        self.cells
            .iter()
            .map(|c| format!("{},{},{}", c.0, c.1, c.2))
            .collect()
    }
}

/// `library.isFixture(name, x, y, z)`: a box, a bed or a tagged site that no bot placed from its pack: never broken.
pub fn is_fixture(
    placed: &Placed,
    sites: &super::sites::Sites,
    name: &str,
    c: (i32, i32, i32),
) -> bool {
    if placed.is_own(c) {
        return false;
    }
    is_box(name) || is_bed(name) || sites.at(c.0, c.1, c.2).is_some()
}
