//! The warden's AngerManagement and AngerLevel of vanilla 1.21.1 (unit U11; the warden itself is open, unit-U11.md): the suspects with
//! their anger (at most 150), the anger kept by UUID for entities not in the level (converted back every 2 ticks), the decay of 1 a tick,
//! the suspects sorted angry first (ANGRY = 80 or more), then players, then by anger (List.sort: stable), highestAnger (the single
//! suspect's anger, or the largest anger the comparator saw), getActiveEntity (the first suspect the filter accepts). The maps' iteration
//! orders (Object2IntOpenHashMap over identity hashes in vanilla) are taken as insertion order here.

/// AngerLevel: CALM 0, AGITATED 40, ANGRY 80.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level { Calm, Agitated, Angry }
impl Level {
    /// AngerLevel.byAnger.
    pub fn by_anger(i: i32) -> Level { if i >= 80 { Level::Angry } else if i >= 40 { Level::Agitated } else { Level::Calm } }
    pub fn is_angry(self) -> bool { self == Level::Angry }
}
pub const MAX_ANGER: i32 = 150;

/// A suspect: the entity id, its UUID, whether it is a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suspect { pub id: i32, pub uuid: u128, pub player: bool }
/// AngerManagement.
#[derive(Clone, Debug, Default)]
pub struct Anger {
    pub conversion_delay: i32, pub highest: i32,
    /// suspects (sorted) and angerBySuspect.
    pub suspects: Vec<Suspect>, pub by_suspect: Vec<(Suspect, i32)>,
    /// angerByUuid.
    pub by_uuid: Vec<(u128, i32)>,
}
impl Anger {
    /// new AngerManagement: conversionDelay from an unseeded RandomSource (randomBetweenInclusive 0..2) given by the caller.
    pub fn new(conversion_delay: i32, saved: Vec<(u128, i32)>) -> Anger { Anger { conversion_delay, by_uuid: saved, ..Anger::default() } }
    fn get(&self, s: &Suspect) -> i32 { self.by_suspect.iter().find(|e| e.0.id == s.id).map_or(0, |e| e.1) }
    /// AngerManagement.tick: `level` finds an entity by UUID; `keep` is the warden's canTargetEntity, `gone` the entity's removal (Some(true):
    /// unloaded or changed dimension, its anger kept by UUID; Some(false): killed or discarded).
    pub fn tick(&mut self, level: &dyn Fn(u128) -> Option<Suspect>, keep: &dyn Fn(&Suspect) -> bool, gone: &dyn Fn(&Suspect) -> Option<bool>) {
        self.conversion_delay -= 1;
        if self.conversion_delay <= 0 {
            // convertFromUuids
            let mut rest = vec![];
            for (u, i) in std::mem::take(&mut self.by_uuid) {
                match level(u) { Some(s) => { self.by_suspect.retain(|e| e.0.id != s.id); self.by_suspect.push((s, i)); self.suspects.push(s); } None => rest.push((u, i)) }
            }
            self.by_uuid = rest;
            self.conversion_delay = 2;
        }
        self.by_uuid.retain_mut(|e| { if e.1 <= 1 { false } else { e.1 -= 1; true } });
        let mut keep_list = vec![];
        for (s, j) in std::mem::take(&mut self.by_suspect) {
            let g = gone(&s);
            if j > 1 && keep(&s) && g.is_none() { keep_list.push((s, j - 1)); }
            else {
                self.suspects.retain(|x| x.id != s.id);
                if j > 1 && g == Some(true) { self.by_uuid.retain(|e| e.0 != s.uuid); self.by_uuid.push((s.uuid, j - 1)); }
            }
        }
        self.by_suspect = keep_list;
        self.sort_and_update_highest();
    }
    /// sortAndUpdateHighestAnger with the Sorter (the comparator also raises highestAnger over every pair it compares).
    fn sort_and_update_highest(&mut self) {
        self.highest = 0;
        let mut v = std::mem::take(&mut self.suspects);
        let angers: Vec<i32> = v.iter().map(|s| self.get(s)).collect();
        if v.len() >= 2 { self.highest = angers.iter().copied().max().unwrap_or(0); }
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|&a, &b| {
            let (i, j) = (angers[a], angers[b]);
            let (x, y) = (Level::by_anger(i).is_angry(), Level::by_anger(j).is_angry());
            if v[a].id == v[b].id { std::cmp::Ordering::Equal }
            else if x != y { if x { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater } }
            else if v[a].player != v[b].player { if v[a].player { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater } }
            else { j.cmp(&i) }
        });
        v = idx.into_iter().map(|k| v[k]).collect();
        if v.len() == 1 { self.highest = self.get(&v[0]); }
        self.suspects = v;
    }
    /// AngerManagement.increaseAnger: the new anger (a new suspect adds what was kept by its UUID).
    pub fn increase(&mut self, s: Suspect, i: i32) -> i32 {
        let pos = self.by_suspect.iter().position(|e| e.0.id == s.id);
        let mut j = (pos.map_or(0, |k| self.by_suspect[k].1) + i).min(MAX_ANGER);
        match pos {
            Some(k) => self.by_suspect[k].1 = j,
            None => {
                let kept = self.by_uuid.iter().position(|e| e.0 == s.uuid).map_or(0, |k| self.by_uuid.remove(k).1);
                j += kept;
                self.by_suspect.push((s, j));
                self.suspects.push(s);
            }
        }
        self.sort_and_update_highest();
        j
    }
    /// AngerManagement.clearAnger.
    pub fn clear(&mut self, id: i32) { self.by_suspect.retain(|e| e.0.id != id); self.suspects.retain(|s| s.id != id); self.sort_and_update_highest(); }
    /// getActiveAnger (None: the highest).
    pub fn active_anger(&self, id: Option<i32>) -> i32 { match id { None => self.highest, Some(i) => self.by_suspect.iter().find(|e| e.0.id == i).map_or(0, |e| e.1) } }
    /// getActiveEntity: the first suspect the filter accepts.
    pub fn active_entity(&self, filter: &dyn Fn(&Suspect) -> bool) -> Option<i32> { self.suspects.iter().find(|s| filter(s)).map(|s| s.id) }
}
