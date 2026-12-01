//! Port of src/work/bot/sites.js: named places (tagged blocks), each with ONE purpose from a closed list, links (`via`, like a symbolic link)
//! from a machine to the container that feeds it, portals with their twin and the dimension they lead to, Ender Storage frequencies; and the
//! queries every bot asks (find, pick, sources, placeFor, reachable). One registry per service, shared by all its bots.

use super::js::{self, hypot};
use super::ordmap::OrdMap;
use super::values;
use super::world::dimensions;
use super::world::enderstorage::{self, ColourArg, Frequency};

pub const REACH_CHUNKS: i32 = 50;
pub const REACH_BLOCKS: f64 = (REACH_CHUNKS * 16) as f64;
pub const MAX_HOPS: usize = 4;
const COORD: f64 = 30_000_000.0;
pub const PURPOSES: [(&str, &str); 11] = [
    ("tools", "supplies tools: bots take usable tools from it, nothing is stored there"),
    ("ore", "ore, raw metal, ingots, gems and coal are put in"),
    ("trash", "rubbish is put in: stone, dirt, gravel, rotten flesh"),
    ("food", "food is put in"),
    ("blocks", "low-value building blocks for sealing water and stacking up"),
    ("any", "anything may be put in (the fallback for everything of value)"),
    (
        "materials",
        "building materials for jobs: bots take what a build needs from it, also out of shulker boxes inside it (a box is set down beside the chest and stays there); nothing is stored here",
    ),
    ("free", "its contents may be used freely: bots take what they need, nothing is put in"),
    ("furnace", "treated as a furnace: its items go in and out through the container it is linked to (via)"),
    ("portal", "a Nether or End portal bots may walk through on a route: give its dimension and link it to the gate on the other side (twin)"),
    ("other", "no automatic use: only commands, links and the display work with it"),
];
const PRIORITY: [&str; 11] = [
    "furnace",
    "portal",
    "tools",
    "materials",
    "free",
    "ore",
    "food",
    "blocks",
    "trash",
    "any",
    "other",
];
fn is_purpose(p: &str) -> bool {
    PURPOSES.iter().any(|(k, _)| *k == p)
}
fn known() -> String {
    PURPOSES
        .iter()
        .map(|(k, _)| *k)
        .collect::<Vec<_>>()
        .join(", ")
}
/// `canon(t)`: the old names junk, storage, machine.
pub fn canon(t: &str) -> &str {
    match t {
        "junk" => "trash",
        "storage" => "any",
        "machine" => "furnace",
        o => o,
    }
}
fn store(p: &str) -> bool {
    matches!(p, "ore" | "trash" | "food" | "blocks" | "any")
}
fn container_purpose(p: &str) -> bool {
    matches!(
        p,
        "tools" | "materials" | "ore" | "trash" | "food" | "blocks" | "any" | "free"
    )
}
/// `NAME`: /^[a-z0-9][a-z0-9_-]{0,23}$/
pub fn name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 24
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}
/// `LABEL`: /^[^\u0000-\u001f\u007f<>"`\\]{1,40}$/ (length in UTF-16 units).
fn label_ok(l: &str) -> bool {
    let n = l.encode_utf16().count();
    (1..=40).contains(&n)
        && !l.chars().any(|c| {
            (c as u32) < 0x20 || c == '\u{7f}' || matches!(c, '<' | '>' | '"' | '`' | '\\')
        })
}

/// `ORE` and `/:(raw_|.*_ingot$|.*_nugget$)/`.
fn ore(n: &str) -> bool {
    n.ends_with("_ore")
        || n.starts_with("raw_")
        || n.ends_with("_ingot")
        || n.ends_with("_nugget")
        || matches!(
            n,
            "diamond"
                | "emerald"
                | "coal"
                | "charcoal"
                | "redstone"
                | "lapis_lazuli"
                | "quartz"
                | "ancient_debris"
                | "netherite_scrap"
                | "amethyst_shard"
                | "copper_ingot"
                | "glowstone_dust"
        )
        || n.contains(":raw_")
        || ["_ingot", "_nugget"].iter().any(|s| {
            n.ends_with(s) && {
                let body = &n[..n.len() - s.len()];
                body.rfind(':')
                    .is_some_and(|i| crate::work::pat::no_lt(&body[i + 1..]))
            }
        })
}

/// `classify(name, policy)`: tools, food, ore, trash (low value) or any.
pub fn classify(name: &str, policy: &[(String, f64)]) -> &'static str {
    if values::is_tool(name) {
        return "tools";
    }
    if values::is_food(name) {
        return "food";
    }
    if ore(name) {
        return "ore";
    }
    if values::value_of(name, policy) <= 5.0 {
        return "trash";
    }
    "any"
}

/// A tagged block. `linked`: set on an answer that followed a link (the site's own name; x, y, z are then the container's).
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub purpose: String,
    pub label: Option<String>,
    pub via: Option<String>,
    pub ender: Option<Frequency>,
    pub dim: Option<String>,
    pub twin: Option<String>,
    pub leads: Option<String>,
    pub linked: Option<String>,
}

/// A request (or a stored entry): every field as `String(v)` of what was sent (None = undefined or null), coordinates as numbers.
#[derive(Clone, Debug, Default)]
pub struct SiteSpec {
    pub name: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub purpose: Option<String>,
    pub tags: Option<Vec<String>>,
    pub dim: Option<String>,
    pub twin: Option<String>,
    pub leads: Option<String>,
    pub ender: Option<(ColourArg, ColourArg, ColourArg, Option<String>)>,
    pub label: Option<String>,
    pub via: Option<String>,
}

/// The container at the end of a link: its cell and the names walked.
pub type LinkEnd = (i32, i32, i32, Vec<String>);

/// A migrated stored entry: (name, the old tags, the purpose kept).
pub type Migrated = (String, Vec<String>, String);

/// Where a bot stands: x, z and its dimension (None: not judged).
#[derive(Clone, Debug, PartialEq)]
pub struct From {
    pub x: f64,
    pub z: f64,
    pub dim: Option<String>,
}

fn flat(a: (f64, f64), b: &From) -> f64 {
    hypot(a.0 - b.x, a.1 - b.z)
}
fn opt(v: &Option<String>) -> Option<&str> {
    v.as_deref().filter(|s| !s.is_empty())
}

pub struct Sites {
    pub map: OrdMap<String, Site>,
    pub migrated: Vec<Migrated>,
    pub reach: f64,
}

fn purpose_of(
    s: &SiteSpec,
    strict: bool,
    name: &str,
    migrated: &mut Vec<Migrated>,
) -> Result<String, String> {
    if let Some(p) = opt(&s.purpose) {
        let c = canon(p);
        if !is_purpose(c) {
            return Err(format!(
                "unknown purpose {}; known: {}",
                crate::build::ledger::utf16_head(p, 20),
                known()
            ));
        }
        return Ok(c.to_string());
    }
    let mut tags: Vec<String> = Vec::new();
    for t in s.tags.iter().flatten() {
        let c = canon(t).to_string();
        if !tags.contains(&c) {
            tags.push(c);
        }
    }
    for t in &tags {
        if !is_purpose(t) {
            return Err(format!(
                "unknown tag {}; known: {}",
                crate::build::ledger::utf16_head(t, 20),
                known()
            ));
        }
    }
    if tags.len() > 1 {
        if strict {
            return Err(format!("choose one purpose, not {}", tags.join(" + ")));
        }
        let keep = PRIORITY
            .iter()
            .find(|p| tags.iter().any(|t| t == *p))
            .map(|p| p.to_string())
            .unwrap_or_default();
        migrated.push((name.to_string(), tags.clone(), keep.clone()));
        return Ok(keep);
    }
    Ok(tags.first().cloned().unwrap_or_else(|| "other".into()))
}

fn need_int(v: Option<f64>, what: &str) -> Result<i32, String> {
    match v {
        Some(x) if x.is_finite() && x.fract() == 0.0 && x.abs() <= COORD => Ok(x as i32),
        _ => Err(format!("{what} must be an integer")),
    }
}

impl Default for Sites {
    fn default() -> Self {
        Sites {
            map: OrdMap::new(),
            migrated: Vec::new(),
            reach: REACH_BLOCKS,
        }
    }
}

impl Sites {
    /// `new Sites(list)`: a stored list, read loosely (a bad entry is dropped), dangling links removed.
    pub fn new(list: &[SiteSpec]) -> Sites {
        let mut s = Sites::default();
        for e in list {
            let _ = s.add(e, true);
        }
        s.drop_dangling();
        s
    }

    /// `setReach(chunks)`.
    pub fn set_reach(&mut self, chunks: f64) -> Result<(), String> {
        if !(chunks.fract() == 0.0 && (1.0..=200.0).contains(&chunks)) {
            return Err("reach: 1..200 chunks".into());
        }
        self.reach = chunks * 16.0;
        Ok(())
    }

    /// `add(s, {loose})`. A link that loops is refused after the site is stored (as in JS: the site stays).
    pub fn add(&mut self, s: &SiteSpec, loose: bool) -> Result<Site, String> {
        let name = match &s.name {
            Some(n) if name_ok(n) => n.clone(),
            _ => return Err("site name: a-z 0-9 _ - (max 24)".into()),
        };
        let purpose = purpose_of(s, !loose, &name, &mut self.migrated)?;
        let mut dim = match opt(&s.dim) {
            Some(d) => Some(dimensions::canon(Some(d)).ok_or("dim: overworld, nether, end, or a dimension id such as twilightforest:twilight_forest")?),
            None => None,
        };
        let twin = opt(&s.twin).map(str::to_string);
        if let Some(t) = &twin {
            if !name_ok(t) {
                return Err("twin: the name of the gate on the other side".into());
            }
            if *t == name {
                return Err("a gate cannot be its own twin".into());
            }
            if purpose != "portal" {
                return Err("twin belongs to a portal".into());
            }
        }
        let leads = match opt(&s.leads) {
            Some(l) => {
                if purpose != "portal" {
                    return Err("leads belongs to a portal".into());
                }
                Some(
                    dimensions::canon(Some(l))
                        .ok_or("leads: the dimension the portal leads to (overworld, nether, end, or an id such as twilightforest:twilight_forest)")?,
                )
            }
            None => None,
        };
        if purpose == "portal" && dim.is_none() {
            dim = Some("overworld".into());
        }
        if leads.is_some() && leads.as_deref() == Some(dim.as_deref().unwrap_or("overworld")) {
            return Err("a portal does not lead to the dimension it stands in: \"stands in\" is where the block is, \"leads to\" is where it takes the bot".into());
        }
        let freq = match &s.ender {
            Some((l, m, r, o)) => Some(enderstorage::frequency(l, m, r, o.as_deref())?),
            None => None,
        };
        let label = match &s.label {
            Some(l) if !l.is_empty() => {
                let t = js::trim(l).to_string();
                if !label_ok(&t) {
                    return Err(
                        "label: 1-40 characters, no control characters or < > \" ` \\".into(),
                    );
                }
                Some(t)
            }
            _ => None,
        };
        let via = opt(&s.via).map(str::to_string);
        if let Some(v) = &via {
            if !name_ok(v) {
                return Err("via: the name of another site".into());
            }
            if *v == name {
                return Err("a site cannot be linked to itself".into());
            }
            if !loose && !self.map.has(v) {
                return Err(format!(
                    "via: no site {} (tag the container first)",
                    crate::build::ledger::utf16_head(v, 24)
                ));
            }
            if !loose && self.map.get(v).is_some_and(|t| t.purpose == "furnace") {
                return Err("via: link to the container, not to another machine".into());
            }
        }
        if purpose == "other" && label.is_none() && via.is_none() && freq.is_none() {
            return Err("choose a purpose or write a label".into());
        }
        let site = Site {
            name: name.clone(),
            x: need_int(s.x, "x")?,
            y: need_int(s.y, "y")?,
            z: need_int(s.z, "z")?,
            purpose,
            label,
            via,
            ender: freq,
            dim,
            twin,
            leads,
            linked: None,
        };
        if let Some(same) = self.at(site.x, site.y, site.z) {
            if same.name != site.name {
                return Err(format!(
                    "{} {} {} is already tagged as {}",
                    site.x, site.y, site.z, same.name
                ));
            }
        }
        self.map.set(name, site.clone());
        if !loose {
            self.through(site.x, site.y, site.z)?;
        }
        Ok(site)
    }

    /// `remove(name)`: refused while another site links to it; a twin pointing at it loses its twin.
    pub fn remove(&mut self, name: &str) -> Result<bool, String> {
        let users: Vec<String> = self
            .list()
            .into_iter()
            .filter(|s| s.via.as_deref() == Some(name))
            .map(|s| s.name.clone())
            .collect();
        if !users.is_empty() {
            return Err(format!(
                "{name} is the target of {}: remove those links first",
                users.join(", ")
            ));
        }
        for (_, g) in self.map.iter_mut() {
            if g.twin.as_deref() == Some(name) {
                g.twin = None;
            }
        }
        Ok(self.map.delete(&name.to_string()).is_some())
    }
    pub fn get(&self, name: &str) -> Option<&Site> {
        self.map.get(&name.to_string())
    }
    /// `list()`: by name (localeCompare).
    pub fn list(&self) -> Vec<&Site> {
        let mut v: Vec<&Site> = self.map.values().collect();
        v.sort_by(|a, b| js::locale_cmp(&a.name, &b.name));
        v
    }
    /// `at(x, y, z)`: the first site (in insertion order) at that block.
    pub fn at(&self, x: i32, y: i32, z: i32) -> Option<&Site> {
        self.map.values().find(|s| s.x == x && s.y == y && s.z == z)
    }
    fn drop_dangling(&mut self) {
        let names: std::collections::HashSet<String> = self.map.keys().cloned().collect();
        for (_, s) in self.map.iter_mut() {
            if s.via.as_ref().is_some_and(|v| !names.contains(v)) {
                s.via = None;
            }
            if s.twin.as_ref().is_some_and(|t| !names.contains(t)) {
                s.twin = None;
            }
        }
    }

    /// `through(x, y, z)`: the container at the end of the links from a block, with the names walked; None when the block has no link.
    pub fn through(&self, x: i32, y: i32, z: i32) -> Result<Option<LinkEnd>, String> {
        let Some(mut s) = self.at(x, y, z) else {
            return Ok(None);
        };
        if s.via.is_none() {
            return Ok(None);
        }
        let mut walked: Vec<String> = Vec::new();
        while let Some(v) = &s.via {
            if walked.contains(&s.name) || walked.len() >= MAX_HOPS {
                return Err(format!("link loop or deeper than {MAX_HOPS} at {}", s.name));
            }
            walked.push(s.name.clone());
            match self.map.get(v) {
                Some(n) => s = n,
                None => {
                    return Err(format!(
                        "link target {} -> missing site",
                        walked[walked.len() - 1]
                    ))
                }
            }
        }
        walked.push(s.name.clone());
        Ok(Some((s.x, s.y, s.z, walked)))
    }

    /// `_end(best)`: the site with its link followed (a broken link: the site itself).
    pub fn end(&self, best: &Site) -> Site {
        match self.through(best.x, best.y, best.z) {
            Ok(Some((x, y, z, _))) => Site {
                x,
                y,
                z,
                linked: Some(best.name.clone()),
                ..best.clone()
            },
            _ => best.clone(),
        }
    }

    /// `reachable(s, from)`.
    pub fn reachable(&self, s: &Site, from: Option<&From>) -> bool {
        let Some(from) = from else { return true };
        if !container_purpose(&s.purpose) {
            return true;
        }
        if let (Some(fd), Some(sd)) = (opt(&from.dim), opt(&s.dim)) {
            if sd != fd {
                return false;
            }
        }
        let e = self.end(s);
        flat((e.x as f64, e.z as f64), from) <= self.reach
    }

    fn by_distance<'a>(&self, mut c: Vec<&'a Site>, from: Option<&From>) -> Vec<&'a Site> {
        if let Some(f) = from {
            c.sort_by(|a, b| {
                flat((a.x as f64, a.z as f64), f).total_cmp(&flat((b.x as f64, b.z as f64), f))
            });
        }
        c
    }

    /// `find(tag, from)`: the nearest site with that purpose (links resolved).
    pub fn find(&self, tag: &str, from: Option<&From>) -> Option<Site> {
        let t = canon(tag);
        let c: Vec<&Site> = self
            .list()
            .into_iter()
            .filter(|s| s.purpose == t && self.reachable(s, from))
            .collect();
        self.by_distance(c, from).first().map(|b| self.end(b))
    }

    /// `pick(nameOrTag, from)`.
    pub fn pick(&self, name_or_tag: &str, from: Option<&From>) -> Option<Site> {
        match self.get(name_or_tag) {
            None => self.find(name_or_tag, from),
            Some(s) => self.reachable(s, from).then(|| self.end(s)),
        }
    }

    /// `findAll(tag, from)`.
    pub fn find_all(&self, tag: &str, from: Option<&From>) -> Vec<Site> {
        let t = canon(tag);
        let c: Vec<&Site> = self
            .list()
            .into_iter()
            .filter(|s| s.purpose == t && self.reachable(s, from))
            .collect();
        self.by_distance(c, from)
            .into_iter()
            .map(|b| self.end(b))
            .collect()
    }

    /// `sources(from, prefer)`: where to look for something: Ender Storage first, then the `prefer` purpose, then the rest, each nearest first.
    pub fn sources(&self, from: Option<&From>, prefer: Option<&str>) -> Vec<Site> {
        let want = prefer.filter(|p| !p.is_empty()).map(canon);
        let rank = |s: &Site| {
            (if s.ender.is_some() { 0 } else { 2 })
                + if want.is_some_and(|w| s.purpose == w) {
                    0
                } else {
                    1
                }
        };
        let mut c: Vec<&Site> = self
            .list()
            .into_iter()
            .filter(|s| {
                self.withdrawable(s)
                    && container_purpose(&s.purpose)
                    && (!(s.purpose == "trash" || s.purpose == "food")
                        || Some(s.purpose.as_str()) == want)
                    && self.reachable(s, from)
            })
            .collect();
        c.sort_by(|a, b| {
            rank(a).cmp(&rank(b)).then_with(|| match from {
                Some(f) => {
                    flat((a.x as f64, a.z as f64), f).total_cmp(&flat((b.x as f64, b.z as f64), f))
                }
                None => std::cmp::Ordering::Equal,
            })
        });
        c.into_iter().map(|s| self.end(s)).collect()
    }

    /// `withdrawable(s)`: not from `any` (insert-only).
    pub fn withdrawable(&self, s: &Site) -> bool {
        s.purpose != "any"
    }
    /// `withdrawable(name)` / `withdrawable({x, y, z})`: a site looked up first; an unknown block is not judged.
    pub fn withdrawable_at(&self, name: Option<&str>, cell: Option<(i32, i32, i32)>) -> bool {
        let site = match (name, cell) {
            (Some(n), _) => self.get(n),
            (None, Some(c)) => self.at(c.0, c.1, c.2),
            _ => None,
        };
        site.is_none_or(|s| s.purpose != "any")
    }

    /// `classSite(item, policy)`.
    pub fn class_site(&self, item: &str, policy: &[(String, f64)]) -> Option<Site> {
        self.find(classify(item, policy), None)
    }

    /// `storesFor(item, from, policy)`.
    pub fn stores_for(
        &self,
        item: &str,
        from: Option<&From>,
        policy: &[(String, f64)],
    ) -> Vec<Site> {
        let rest: Vec<&Site> = self
            .list()
            .into_iter()
            .filter(|s| store(&s.purpose) && self.reachable(s, from))
            .collect();
        let rest: Vec<Site> = self
            .by_distance(rest, from)
            .into_iter()
            .map(|s| self.end(s))
            .collect();
        let mut all: Vec<Site> = Vec::new();
        if let Some(p) = self.place_for(item, from, policy) {
            all.push(p);
        }
        all.extend(rest);
        let mut out: Vec<Site> = Vec::new();
        for s in all {
            if !out.iter().any(|t| t.x == s.x && t.y == s.y && t.z == s.z) {
                out.push(s);
            }
        }
        out
    }

    /// `placeFor(item, from, policy)`.
    pub fn place_for(
        &self,
        item: &str,
        from: Option<&From>,
        policy: &[(String, f64)],
    ) -> Option<Site> {
        let tag = classify(item, policy);
        if let Some(s) = self.find(if tag == "tools" { "any" } else { tag }, from) {
            return Some(s);
        }
        if let Some(s) = self.find("any", from) {
            return Some(s);
        }
        let c: Vec<&Site> = self
            .list()
            .into_iter()
            .filter(|s| store(&s.purpose) && self.reachable(s, from))
            .collect();
        self.by_distance(c, from).first().map(|s| (*s).clone())
    }
}
