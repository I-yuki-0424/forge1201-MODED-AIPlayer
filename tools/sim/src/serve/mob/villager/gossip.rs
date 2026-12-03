//! The villagers' gossip (world/entity/ai/gossip): GossipType (weight, max, decay per day, decay per transfer) and GossipContainer (add with
//! the max rule, decay, getReputation, transferFrom with selectGossipsForTransfer's weighted draws).
//!
//! Orders: the targets are a java.util.HashMap<UUID, EntityGossips> (`java_hash_order` of UUID.hashCode, insertion order inside a bucket);
//! the types of one target are an Object2IntOpenHashMap keyed by the enum's identity hash (a different order in every JVM run): here the
//! enum's order. transferFrom merges with max, so the order of the picked entries changes nothing but the insertion order of new targets
//! (vanilla: an identity HashSet, here the order of the first pick).
use crate::jrand::JRandom;
use crate::serve::mob::brain::java_hash_order;

/// GossipType.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum GossipType { MajorNegative, MinorNegative, MinorPositive, MajorPositive, Trading }
impl GossipType {
    pub const ALL: [GossipType; 5] = [GossipType::MajorNegative, GossipType::MinorNegative, GossipType::MinorPositive, GossipType::MajorPositive, GossipType::Trading];
    pub fn id(self) -> &'static str { ["major_negative", "minor_negative", "minor_positive", "major_positive", "trading"][self as usize] }
    pub fn weight(self) -> i32 { [-5, -1, 1, 5, 1][self as usize] }
    pub fn max(self) -> i32 { [100, 200, 25, 20, 25][self as usize] }
    pub fn decay_per_day(self) -> i32 { [10, 20, 1, 0, 2][self as usize] }
    pub fn decay_per_transfer(self) -> i32 { [10, 20, 5, 20, 20][self as usize] }
}

/// UUID.hashCode.
pub fn uuid_hash(u: u128) -> i32 { let hilo = ((u >> 64) as u64) ^ (u as u64); ((hilo >> 32) as i32) ^ (hilo as i32) }

/// GossipContainer: per target (in insertion order) its values by type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gossips { pub map: Vec<(u128, Vec<(GossipType, i32)>)> }

impl Gossips {
    /// The targets in HashMap order.
    fn order(&self) -> Vec<usize> { let h: Vec<i32> = self.map.iter().map(|e| uuid_hash(e.0)).collect(); java_hash_order(&h) }
    fn entry(&mut self, u: u128) -> &mut Vec<(GossipType, i32)> {
        let i = match self.map.iter().position(|e| e.0 == u) { Some(i) => i, None => { self.map.push((u, vec![])); self.map.len() - 1 } };
        &mut self.map[i].1
    }
    fn get(&self, u: u128, t: GossipType) -> i32 { self.map.iter().find(|e| e.0 == u).and_then(|e| e.1.iter().find(|x| x.0 == t)).map_or(0, |x| x.1) }
    fn put(v: &mut Vec<(GossipType, i32)>, t: GossipType, n: i32) { match v.iter_mut().find(|x| x.0 == t) { Some(x) => x.1 = n, None => { v.push((t, n)); v.sort_by_key(|x| x.0); } } }
    /// The value of one target and type (0 when absent).
    pub fn value(&self, u: u128, t: GossipType) -> i32 { self.get(u, t) }
    /// GossipContainer.add: mergeValuesForAddition (over the max: the larger of the max and the old value), then
    /// makeSureValueIsntTooLowOrTooHigh (clamped to the max, removed under 2), the target dropped when it has no entries.
    pub fn add(&mut self, u: u128, t: GossipType, n: i32) {
        let old = self.map.iter().find(|e| e.0 == u).and_then(|e| e.1.iter().find(|x| x.0 == t)).map(|x| x.1);
        let v = self.entry(u);
        let merged = match old { None => n, Some(i) => { let k = i + n; if k > t.max() { t.max().max(i) } else { k } } };
        Self::put(v, t, merged);
        let i = merged;
        if i > t.max() { Self::put(v, t, t.max()); }
        if i < 2 { v.retain(|x| x.0 != t); }
        if v.is_empty() { self.map.retain(|e| e.0 != u); }
    }
    /// GossipContainer.remove(uuid, type, n).
    pub fn remove(&mut self, u: u128, t: GossipType, n: i32) { self.add(u, t, -n); }
    /// GossipContainer.decay: every value loses its type's decay per day, under 2 it goes; empty targets go.
    pub fn decay(&mut self) {
        for e in self.map.iter_mut() { e.1.retain_mut(|x| { let i = x.1 - x.0.decay_per_day(); if i < 2 { false } else { x.1 = i; true } }); }
        self.map.retain(|e| !e.1.is_empty());
    }
    /// GossipContainer.getReputation(uuid, predicate): the sum of value x weight.
    pub fn reputation(&self, u: u128, pred: &dyn Fn(GossipType) -> bool) -> i32 {
        self.map.iter().find(|e| e.0 == u).map_or(0, |e| e.1.iter().filter(|x| pred(x.0)).map(|x| x.1 * x.0.weight()).sum())
    }
    /// GossipContainer.unpack: (target, type, value) in map order.
    pub fn unpack(&self) -> Vec<(u128, GossipType, i32)> {
        let mut out = vec![];
        for i in self.order() { let (u, v) = &self.map[i]; for &(t, n) in v { out.push((*u, t, n)); } }
        out
    }
    /// GossipContainer.selectGossipsForTransfer: `i` draws of nextInt(total |weighted value|), each picking by binary search over the running sums.
    pub fn select_for_transfer(&self, r: &mut JRandom, i: i32) -> Vec<(u128, GossipType, i32)> {
        let list = self.unpack();
        if list.is_empty() { return vec![]; }
        let mut is = vec![0i32; list.len()];
        let mut j = 0i32;
        for (k, e) in list.iter().enumerate() { j += (e.2 * e.1.weight()).abs(); is[k] = j - 1; }
        let mut set: Vec<usize> = vec![];
        for _ in 0..i {
            let m = r.next_int_b(j);
            // Arrays.binarySearch: the found index, else the insertion point
            let n = match is.binary_search(&m) { Ok(x) => x, Err(x) => x };
            if !set.contains(&n) { set.push(n); }
        }
        set.into_iter().map(|k| list[k]).collect()
    }
    /// GossipContainer.transferFrom(other, random, i): each picked entry less its type's decay per transfer, kept when at least 2 (merged by max).
    pub fn transfer_from(&mut self, other: &Gossips, r: &mut JRandom, i: i32) {
        for (u, t, n) in other.select_for_transfer(r, i) {
            let ix = n - t.decay_per_transfer();
            if ix >= 2 {
                let old = self.get(u, t);
                let v = self.entry(u);
                Self::put(v, t, if old == 0 && !v.iter().any(|x| x.0 == t) { ix } else { old.max(ix) });
            }
        }
    }
}
