//! Port of src/work/world/enderstorage.js: Ender Storage (CodeChicken's `enderstorage`) as data: colours, frequencies, the keys the mod saves
//! them under, the summary of a frequency's items, and the world's data files (EnderStorage/data1.dat / data2.dat, gzip NBT). Read-only.

use crate::proto::nbt::Nbt;
use crate::work::jobs::blueprint::json_str;
use crate::work::nbtfile::{self, js_string, simple_number};
use std::path::Path;

pub const COLOURS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// A colour argument: a name or a wool index.
#[derive(Clone, Debug, PartialEq)]
pub enum ColourArg {
    Name(String),
    Index(f64),
}

/// `colour(v)`: a colour from its name ("light blue", "lightBlue", "silver" ...) or wool index 0..15.
pub fn colour(v: &ColourArg) -> Result<&'static str, String> {
    let shown = match v {
        ColourArg::Index(i) => {
            if i.fract() == 0.0 && *i >= 0.0 && *i < 16.0 {
                return Ok(COLOURS[*i as usize]);
            }
            crate::work::js::num_str(*i)
        }
        ColourArg::Name(s) => s.clone(),
    };
    // String(v).trim().replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase().replace(/[\s-]+/g, '_')
    let t: Vec<char> = crate::work::js::trim(&shown).chars().collect();
    let mut a = String::new();
    let mut i = 0;
    while i < t.len() {
        a.push(t[i]);
        if t[i].is_ascii_lowercase() && t.get(i + 1).is_some_and(|c| c.is_ascii_uppercase()) {
            a.push('_');
            a.push(t[i + 1]);
            i += 2;
            continue;
        }
        i += 1;
    }
    let low = a.to_lowercase();
    let mut s = String::new();
    let mut run = false;
    for c in low.chars() {
        if crate::work::js::is_js_space(c) || c == '-' {
            if !run {
                s.push('_');
            }
            run = true;
        } else {
            s.push(c);
            run = false;
        }
    }
    let c = match s.as_str() {
        "silver" | "light_grey" | "lightgray" | "lightgrey" => "light_gray",
        "grey" => "gray",
        "lightblue" => "light_blue",
        o => o,
    };
    COLOURS.iter().find(|k| **k == c).copied().ok_or_else(|| {
        format!(
            "colour {}: one of {}",
            crate::build::ledger::utf16_head(&shown, 16),
            COLOURS.join(", ")
        )
    })
}

/// A frequency: three colours and, for a private chest, the owner's UUID (lower case).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frequency {
    pub left: String,
    pub middle: String,
    pub right: String,
    pub owner: Option<String>,
}

fn uuid_ok(o: &str) -> bool {
    let b = o.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *c == b'-'
            } else {
                c.is_ascii_digit() || (b'a'..=b'f').contains(c)
            }
        })
}

/// `frequency({left, middle, right, owner?})`.
pub fn frequency(
    left: &ColourArg,
    middle: &ColourArg,
    right: &ColourArg,
    owner: Option<&str>,
) -> Result<Frequency, String> {
    let f = Frequency {
        left: colour(left)?.into(),
        middle: colour(middle)?.into(),
        right: colour(right)?.into(),
        owner: None,
    };
    match owner.filter(|o| !o.is_empty()) {
        None => Ok(f),
        Some(o) => {
            let o = o.to_lowercase();
            if !uuid_ok(&o) {
                return Err("ender.owner: the player UUID of a private chest (leave empty for a public one)".into());
            }
            Ok(Frequency {
                owner: Some(o),
                ..f
            })
        }
    }
}

/// `keyOf(f, type)`.
pub fn key_of(f: &Frequency, ty: &str) -> String {
    format!(
        "left={},middle={},right={}{},type={ty}",
        f.left,
        f.middle,
        f.right,
        f.owner
            .as_ref()
            .map(|o| format!(",owner={o}"))
            .unwrap_or_default()
    )
}

/// `parseKey(key)`: (frequency, type), None when the text is not a key.
pub fn parse_key(key: &str) -> Option<(Frequency, String)> {
    // /^left=([a-z_]+),middle=([a-z_]+),right=([a-z_]+)(?:,owner=([0-9a-f-]{36}))?,type=([a-z_]+)$/
    let az = |s: &str| crate::work::pat::az_(s, true);
    let rest = key.strip_prefix("left=")?;
    let (l, rest) = rest.split_once(",middle=")?;
    let (m, rest) = rest.split_once(",right=")?;
    let (r, rest) = rest.split_once(',')?;
    let (owner, ty) = if let Some(o) = rest.strip_prefix("owner=") {
        let (o, t) = o.split_once(",type=")?;
        if o.len() != 36
            || !o
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c) || c == b'-')
        {
            return None;
        }
        (Some(o), t)
    } else {
        (None, rest.strip_prefix("type=")?)
    };
    if !az(l) || !az(m) || !az(r) || !az(ty) {
        return None;
    }
    let n = |s: &str| ColourArg::Name(s.to_string());
    frequency(&n(l), &n(m), &n(r), owner)
        .ok()
        .map(|f| (f, ty.to_string()))
}

/// `label(f)`.
pub fn label(f: &Frequency) -> String {
    format!(
        "{} / {} / {}{}",
        f.left,
        f.middle,
        f.right,
        if f.owner.is_some() { " (private)" } else { "" }
    )
}

/// `isMod(blockName)`: the mod's chest or tank.
pub fn is_mod(n: &str) -> bool {
    n == "enderstorage:ender_chest"
}
/// `isVanillaEnderChest(blockName)`.
pub fn is_vanilla_ender_chest(n: &str) -> bool {
    n == "ender_chest" || n == "minecraft:ender_chest"
}

/// A stack of a frequency's file (simplified NBT: `Slot`, `id`, `Count`, `tag`).
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub slot: f64,
    /// `String(s.id)` ("undefined" when absent)
    pub id: String,
    /// `String(it.id || '')`: what `summarize` keys by
    pub sum_id: String,
    pub count: f64,
    pub tag: Option<Nbt>,
}

/// `summarize(items)`: [(item, count)] biggest first, empty slots left out.
pub fn summarize(items: &[Stack]) -> Vec<(String, f64)> {
    let mut m: Vec<(String, f64)> = Vec::new();
    for it in items {
        let n = if it.count.is_nan() { 0.0 } else { it.count };
        if n == 0.0 || it.sum_id == "minecraft:air" {
            continue;
        }
        match m.iter_mut().find(|e| e.0 == it.sum_id) {
            Some(e) => e.1 += n,
            None => m.push((it.sum_id.clone(), n)),
        }
    }
    m.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| crate::work::js::locale_cmp(&a.0, &b.0))
    });
    m
}

/// One frequency of a data file.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub key: String,
    pub ty: String,
    pub freq: Frequency,
    pub size: f64,
    pub used: usize,
    pub items: Vec<(String, f64)>,
    pub slots: Vec<Stack>,
}

/// `readStore(worldDir)`: the newer of data1.dat / data2.dat that can be read: (file, mtime ms, frequencies sorted by key).
/// Ok(None) when the files exist but none can be read; an empty store when there are none.
pub fn read_store(world_dir: &Path) -> Option<(Option<String>, f64, Vec<Saved>)> {
    let dir = world_dir.join("EnderStorage");
    let mut files: Vec<(std::path::PathBuf, f64)> = ["data1.dat", "data2.dat"]
        .iter()
        .map(|f| dir.join(f))
        .filter(|f| f.exists())
        .filter_map(|f| {
            let t = std::fs::metadata(&f)
                .ok()?
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs_f64()
                * 1000.0;
            Some((f, t))
        })
        .collect();
    files.sort_by(|a, b| b.1.total_cmp(&a.1));
    let any = !files.is_empty();
    for (f, t) in files {
        let Ok(buf) = std::fs::read(&f) else { continue };
        let Ok(root) = nbtfile::read_file(&buf, 256 * 1024 * 1024) else {
            continue;
        };
        let Nbt::Compound(_) = root else { continue };
        let mut out = Vec::new();
        for (key, v) in nbtfile::entries(&root) {
            let Some((freq, ty)) = parse_key(key) else {
                continue;
            };
            let stacks: Vec<Stack> = match v.get("Items") {
                Some(l @ Nbt::List(..)) => nbtfile::list(l)
                    .iter()
                    .map(|s| Stack {
                        slot: s.get("Slot").map(simple_number).unwrap_or(f64::NAN),
                        id: s
                            .get("id")
                            .map(js_string)
                            .unwrap_or_else(|| "undefined".into()),
                        sum_id: s
                            .get("id")
                            .filter(|i| nbtfile::simple_truthy(i))
                            .map(js_string)
                            .unwrap_or_default(),
                        count: s.get("Count").map(simple_number).unwrap_or(f64::NAN),
                        // s.tag && Object.keys(s.tag).length: a non-empty compound, list, array or string
                        tag: s
                            .get("tag")
                            .filter(|t| match t {
                                Nbt::Compound(m) => !m.is_empty(),
                                Nbt::List(_, v) => !v.is_empty(),
                                Nbt::String(x) => !x.is_empty(),
                                Nbt::ByteArray(a) => !a.is_empty(),
                                Nbt::IntArray(a) => !a.is_empty(),
                                Nbt::LongArray(a) => !a.is_empty(),
                                Nbt::Long(_) => true,
                                _ => false,
                            })
                            .cloned(),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let sizes = [9.0, 27.0, 54.0];
            let size = v
                .get("size")
                .map(simple_number)
                .filter(|s| s.fract() == 0.0 && *s >= 0.0 && *s < 3.0)
                .map(|s| sizes[s as usize])
                .unwrap_or(stacks.len() as f64);
            let kept: Vec<Stack> = stacks
                .iter()
                .filter(|s| s.id != "minecraft:air" && s.count > 0.0)
                .cloned()
                .collect();
            out.push(Saved {
                key: key.to_string(),
                ty,
                freq,
                size,
                used: kept.len(),
                items: summarize(&stacks),
                slots: kept,
            });
        }
        out.sort_by(|a, b| crate::work::js::locale_cmp(&a.key, &b.key));
        return Some((Some(f.to_string_lossy().into_owned()), t, out));
    }
    if any {
        None
    } else {
        Some((None, 0.0, Vec::new()))
    }
}

/// The quoted spelling of an invalid colour in an error (JSON).
pub fn quoted(s: &str) -> String {
    json_str(s)
}
