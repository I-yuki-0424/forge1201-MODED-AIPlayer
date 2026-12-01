//! What a server sends in the configuration phase and the Registry merges: dynamic registries (`registry_data`) and tags (`update_tags`).
//!
//! The proto/net side feeds these plain structs; nothing here knows the packet codec:
//! - one [`RegistryData`] per `registry_data` packet: `registry` is the registry id ("minecraft:dimension_type", "minecraft:worldgen/biome",
//!   "minecraft:enchantment", "minecraft:damage_type", ...), `entries` its entries in packet order, each with the entry's key ("minecraft:overworld")
//!   and, when the server sent data (a registry may send the keys alone, taking the data from a known pack), the entry's NBT as the raw bytes of the
//!   network form: the type byte 10 and the compound payload with NO root name (1.20.2+). An entry's id is its position in `entries`.
//! - one [`TagSet`] per registry of the `update_tags` packet: `registry` the tagged registry ("minecraft:block", "minecraft:item",
//!   "minecraft:worldgen/biome", ...), `tags` the (tag name, member ids) pairs. A member id is the numeric id in that registry: the static registry's id
//!   for block/item/entity_type/fluid/game_event, the entry position for a dynamic registry.
//!
//! Namespaces: `minecraft:` is dropped everywhere ("plains"), other namespaces are kept ("create:brass_casing").

use std::collections::HashMap;

/// The name without the `minecraft:` namespace.
pub fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegistryData {
    pub registry: String,
    pub entries: Vec<(String, Option<Vec<u8>>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagSet {
    pub registry: String,
    pub tags: Vec<(String, Vec<u32>)>,
}

/// A dynamic registry as the server sent it.
#[derive(Clone, Debug, Default)]
pub struct DynRegistry {
    pub id: String,
    pub entries: Vec<DynEntry>,
    by_name: HashMap<String, u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DynEntry {
    pub name: String,
    pub data: Option<Vec<u8>>,
}

impl DynRegistry {
    pub(super) fn from_data(d: &RegistryData) -> DynRegistry {
        let mut r = DynRegistry {
            id: bare(&d.registry).to_string(),
            ..Default::default()
        };
        for (i, (n, data)) in d.entries.iter().enumerate() {
            let name = bare(n).to_string();
            r.by_name.entry(name.clone()).or_insert(i as u32);
            r.entries.push(DynEntry {
                name,
                data: data.clone(),
            });
        }
        r
    }
    pub fn index_of(&self, name: &str) -> Option<u32> {
        self.by_name.get(bare(name)).copied()
    }
    pub fn name(&self, idx: u32) -> Option<&str> {
        self.entries.get(idx as usize).map(|e| e.name.as_str())
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The members of one tag, ascending.
#[derive(Clone, Debug, Default)]
pub struct TagTable {
    tags: HashMap<(String, String), Vec<u32>>,
}

impl TagTable {
    pub(super) fn apply(&mut self, sets: &[TagSet]) {
        for s in sets {
            let reg = bare(&s.registry).to_string();
            for (name, ids) in &s.tags {
                let mut v = ids.clone();
                v.sort_unstable();
                v.dedup();
                self.tags.insert((reg.clone(), bare(name).to_string()), v);
            }
        }
    }
    /// The members of `tag` ("mineable/pickaxe") in `registry` ("block").
    pub fn members(&self, registry: &str, tag: &str) -> Option<&[u32]> {
        self.tags
            .get(&(bare(registry).to_string(), bare(tag).to_string()))
            .map(|v| v.as_slice())
    }
    pub fn contains(&self, registry: &str, tag: &str, id: u32) -> bool {
        self.members(registry, tag)
            .is_some_and(|m| m.binary_search(&id).is_ok())
    }
    pub fn len(&self) -> usize {
        self.tags.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }
}

/// One scalar found in an NBT compound.
#[derive(Clone, Debug, PartialEq)]
pub enum NbtScalar {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Str(String),
}

impl NbtScalar {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            NbtScalar::Byte(v) => Some(i64::from(*v)),
            NbtScalar::Short(v) => Some(i64::from(*v)),
            NbtScalar::Int(v) => Some(i64::from(*v)),
            NbtScalar::Long(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            NbtScalar::Float(v) => Some(f64::from(*v)),
            NbtScalar::Double(v) => Some(*v),
            other => other.as_i64().map(|v| v as f64),
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        self.as_i64().map(|v| v != 0)
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            NbtScalar::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Cur<'a> {
    b: &'a [u8],
    p: usize,
}

const MAX_DEPTH: u32 = 64;

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.b.len())?;
        let s = &self.b[self.p..end];
        self.p = end;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn be<const N: usize>(&mut self) -> Option<[u8; N]> {
        let t = self.take(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(t);
        Some(a)
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.be()?))
    }
    fn name(&mut self) -> Option<&'a [u8]> {
        let n = u16::from_be_bytes(self.be()?) as usize;
        self.take(n)
    }
    fn len(&mut self) -> Option<usize> {
        usize::try_from(self.i32()?).ok()
    }
    fn scalar(&mut self, ty: u8) -> Option<NbtScalar> {
        Some(match ty {
            1 => NbtScalar::Byte(self.u8()? as i8),
            2 => NbtScalar::Short(i16::from_be_bytes(self.be()?)),
            3 => NbtScalar::Int(self.i32()?),
            4 => NbtScalar::Long(i64::from_be_bytes(self.be()?)),
            5 => NbtScalar::Float(f32::from_be_bytes(self.be()?)),
            6 => NbtScalar::Double(f64::from_be_bytes(self.be()?)),
            8 => NbtScalar::Str(String::from_utf8_lossy(self.name()?).into_owned()),
            _ => return None,
        })
    }
    fn skip(&mut self, ty: u8, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        match ty {
            1 => self.take(1).map(|_| ()),
            2 => self.take(2).map(|_| ()),
            3 | 5 => self.take(4).map(|_| ()),
            4 | 6 => self.take(8).map(|_| ()),
            7 => {
                let n = self.len()?;
                self.take(n).map(|_| ())
            }
            8 => self.name().map(|_| ()),
            9 => {
                let et = self.u8()?;
                let n = self.len()?;
                for _ in 0..n {
                    self.skip(et, depth + 1)?;
                }
                Some(())
            }
            10 => loop {
                let t = self.u8()?;
                if t == 0 {
                    return Some(());
                }
                self.name()?;
                self.skip(t, depth + 1)?;
            },
            11 => {
                let n = self.len()?;
                self.take(n.checked_mul(4)?).map(|_| ())
            }
            12 => {
                let n = self.len()?;
                self.take(n.checked_mul(8)?).map(|_| ())
            }
            _ => None,
        }
    }
    fn find(&mut self, path: &[&str], depth: u32) -> Option<NbtScalar> {
        loop {
            let t = self.u8()?;
            if t == 0 {
                return None;
            }
            let n = self.name()?;
            if n == path[0].as_bytes() {
                if path.len() == 1 {
                    return self.scalar(t);
                }
                if t == 10 && depth < MAX_DEPTH {
                    return self.find(&path[1..], depth + 1);
                }
                return None;
            }
            self.skip(t, depth + 1)?;
        }
    }
}

/// A scalar in an entry's NBT by key path (`["min_y"]`, `["monster_spawn_light_level", "min_inclusive"]`), from the network form (type byte 10, no root
/// name). `None` when the key is absent, not a scalar, or the bytes are malformed.
pub fn nbt_find(bytes: &[u8], path: &[&str]) -> Option<NbtScalar> {
    if path.is_empty() || bytes.first() != Some(&10) {
        return None;
    }
    Cur { b: bytes, p: 1 }.find(path, 0)
}

/// The parts of a `dimension_type` entry the bot reads (the world's height and min y, light, time).
#[derive(Clone, Debug, PartialEq)]
pub struct DimensionType {
    pub min_y: i32,
    pub height: i32,
    pub logical_height: i32,
    pub has_skylight: bool,
    pub has_ceiling: bool,
    pub ultrawarm: bool,
    pub natural: bool,
    pub coordinate_scale: f64,
    pub ambient_light: f64,
    pub fixed_time: Option<i64>,
    pub effects: String,
}

impl DimensionType {
    /// From an entry's NBT; `None` when `min_y` or `height` are missing (the two a world cannot do without).
    pub fn from_nbt(bytes: &[u8]) -> Option<DimensionType> {
        let int = |k: &str| {
            nbt_find(bytes, &[k])
                .and_then(|v| v.as_i64())
                .and_then(|v| i32::try_from(v).ok())
        };
        let flag = |k: &str| {
            nbt_find(bytes, &[k])
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        };
        let min_y = int("min_y")?;
        let height = int("height")?;
        Some(DimensionType {
            min_y,
            height,
            logical_height: int("logical_height").unwrap_or(height),
            has_skylight: flag("has_skylight"),
            has_ceiling: flag("has_ceiling"),
            ultrawarm: flag("ultrawarm"),
            natural: flag("natural"),
            coordinate_scale: nbt_find(bytes, &["coordinate_scale"])
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0),
            ambient_light: nbt_find(bytes, &["ambient_light"])
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            fixed_time: nbt_find(bytes, &["fixed_time"]).and_then(|v| v.as_i64()),
            effects: nbt_find(bytes, &["effects"])
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(out: &mut Vec<u8>, t: &str) {
        out.extend((t.len() as u16).to_be_bytes());
        out.extend(t.as_bytes());
    }

    #[test]
    fn dimension_type_from_network_nbt() {
        let mut b = vec![10u8];
        b.extend([3]);
        s(&mut b, "min_y");
        b.extend((-64i32).to_be_bytes());
        b.extend([9]); // a list of compounds to skip
        s(&mut b, "junk");
        b.push(10);
        b.extend(1i32.to_be_bytes());
        b.extend([1]);
        s(&mut b, "x");
        b.push(7);
        b.push(0);
        b.extend([3]);
        s(&mut b, "height");
        b.extend(384i32.to_be_bytes());
        b.extend([1]);
        s(&mut b, "has_skylight");
        b.push(1);
        b.extend([6]);
        s(&mut b, "coordinate_scale");
        b.extend(8.0f64.to_be_bytes());
        b.extend([10]);
        s(&mut b, "inner");
        b.extend([3]);
        s(&mut b, "v");
        b.extend(5i32.to_be_bytes());
        b.push(0);
        b.extend([8]);
        s(&mut b, "effects");
        s(&mut b, "minecraft:overworld");
        b.push(0);
        let d = DimensionType::from_nbt(&b).unwrap();
        assert_eq!((d.min_y, d.height, d.logical_height), (-64, 384, 384));
        assert!(d.has_skylight && !d.has_ceiling);
        assert_eq!(d.coordinate_scale, 8.0);
        assert_eq!(d.effects, "minecraft:overworld");
        assert_eq!(d.fixed_time, None);
        assert_eq!(nbt_find(&b, &["inner", "v"]), Some(NbtScalar::Int(5)));
        assert_eq!(nbt_find(&b, &["inner", "w"]), None);
        // truncated and wrong-root input is refused, not read past
        assert_eq!(nbt_find(&b[..b.len() - 9], &["effects"]), None);
        assert_eq!(nbt_find(&b[1..], &["height"]), None);
        assert!(DimensionType::from_nbt(&[10, 0]).is_none());
    }

    #[test]
    fn tags_and_dynamic_lookups() {
        let mut t = TagTable::default();
        t.apply(&[TagSet {
            registry: "minecraft:block".into(),
            tags: vec![("minecraft:mineable/pickaxe".into(), vec![5, 1, 3, 3])],
        }]);
        assert_eq!(t.members("block", "mineable/pickaxe"), Some(&[1, 3, 5][..]));
        assert!(
            t.contains("minecraft:block", "minecraft:mineable/pickaxe", 3)
                && !t.contains("block", "mineable/pickaxe", 4)
        );
        let d = DynRegistry::from_data(&RegistryData {
            registry: "minecraft:worldgen/biome".into(),
            entries: vec![
                ("minecraft:plains".into(), None),
                ("create:x".into(), Some(vec![1])),
            ],
        });
        assert_eq!(
            (
                d.index_of("minecraft:plains"),
                d.index_of("plains"),
                d.index_of("create:x")
            ),
            (Some(0), Some(0), Some(1))
        );
        assert_eq!(
            (d.id.as_str(), d.name(1)),
            ("worldgen/biome", Some("create:x"))
        );
    }
}
