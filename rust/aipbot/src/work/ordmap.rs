//! A JS `Map`: iteration in insertion order, `set` on a present key keeps its place, `delete` then `set` moves it to the end. The registries
//! iterate their entries in this order (which block a cleanup takes first, which entry the size cap drops), so the order is part of parity.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

#[derive(Clone, Debug)]
pub struct OrdMap<K: Eq + Hash + Clone, V> {
    at: HashMap<K, u64>,
    order: BTreeMap<u64, (K, V)>,
    seq: u64,
}

impl<K: Eq + Hash + Clone, V> Default for OrdMap<K, V> {
    fn default() -> Self {
        OrdMap {
            at: HashMap::new(),
            order: BTreeMap::new(),
            seq: 0,
        }
    }
}

impl<K: Eq + Hash + Clone, V> OrdMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.at.len()
    }
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
    pub fn get(&self, k: &K) -> Option<&V> {
        self.order.get(self.at.get(k)?).map(|e| &e.1)
    }
    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        let s = *self.at.get(k)?;
        self.order.get_mut(&s).map(|e| &mut e.1)
    }
    pub fn has(&self, k: &K) -> bool {
        self.at.contains_key(k)
    }
    /// `map.set(k, v)`.
    pub fn set(&mut self, k: K, v: V) {
        match self.at.get(&k) {
            Some(s) => {
                if let Some(e) = self.order.get_mut(s) {
                    e.1 = v;
                }
            }
            None => {
                self.seq += 1;
                self.at.insert(k.clone(), self.seq);
                self.order.insert(self.seq, (k, v));
            }
        }
    }
    /// `map.delete(k)`: the value when it was there.
    pub fn delete(&mut self, k: &K) -> Option<V> {
        let s = self.at.remove(k)?;
        self.order.remove(&s).map(|e| e.1)
    }
    /// The first key (`map.keys().next().value`).
    pub fn first_key(&self) -> Option<&K> {
        self.order.values().next().map(|e| &e.0)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.order.values().map(|e| (&e.0, &e.1))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.order.values_mut().map(|e| (&e.0, &mut e.1))
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.order.values().map(|e| &e.1)
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.order.values().map(|e| &e.0)
    }
    pub fn clear(&mut self) {
        self.at.clear();
        self.order.clear();
    }
}

/// A JS object used as a counter map (`o[k] = (o[k] || 0) + n`): keys in first-assignment order (names are never array indexes here).
pub type Counts = Vec<(String, f64)>;

/// `o[k] = (o[k] || 0) + n`.
pub fn bump(o: &mut Counts, k: &str, n: f64) {
    match o.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += n,
        None => o.push((k.to_string(), n)),
    }
}
