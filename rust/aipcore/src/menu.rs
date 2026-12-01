//! Inventory and container menus: src/native/inventory/menu.js (slot layouts, doClick in every mode, quickMoveStack per menu).
//!
//! A port of the JS `Menu`, statement for statement (so the parity test can demand identical slots, carried stack and drops). Rust never sees
//! a string or an object: JS gives every non-null stack of the menu a *template* (`Tmpl`: the identity of name + components, the name alone,
//! the stack's own max size, and the facts that depend on the name: fuel, smeltable, shulker box, bucket, equipment part). A stack here is
//! `St { t, n }`: its template and its count, which is all `I.copy(s, count)` ever changes. JS rebuilds an object from `(template, count)`.

/// Facts of a template, bits of `Tmpl::facts`.
pub const F_FUEL: u32 = 1;
pub const F_SMELT: u32 = 2;
pub const F_SHULKER: u32 = 4;
pub const F_BUCKET: u32 = 8;
/// bits 4..6: equipment part: 0 main hand, 1 head, 2 chest, 3 legs, 4 feet, 5 off hand.
pub const F_EQUIP_SHIFT: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Tmpl {
    /// Identity of (name, components): ItemStack.isSameItemSameComponents.
    pub id: i32,
    /// Identity of the name alone: isSameItem.
    pub name: i32,
    pub max: i64,
    pub facts: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct St {
    pub t: u32,
    pub n: i64,
}
type Slot = Option<St>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Any,
    Result,
    Craft,
    Fuel,
    Input,
    Armor(u8),
    Offhand,
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lay {
    Player,
    Crafting,
    Furnace,
    Shulker,
    /// hopper, dispenser / dropper, chests: `n` plain slots.
    Plain,
}

const INF: i64 = i64::MAX;

#[derive(Clone, Debug)]
pub struct Menu {
    lay: Lay,
    n: usize,
    inv0: usize,
    kinds: Vec<Kind>,
    pub slots: Vec<Slot>,
    pub carried: Slot,
    pub offhand: Slot,
    pub drops: Vec<St>,
    pub qc_status: i64,
    pub qc_type: i64,
    pub qc_slots: Vec<i64>,
    pub tm: Vec<Tmpl>,
}

fn emp(s: Slot) -> bool {
    s.is_none_or(|x| x.n <= 0)
}
fn copy(s: Slot, n: i64) -> Slot {
    if emp(s) {
        None
    } else {
        s.map(|x| St { t: x.t, n })
    }
}

enum Hot {
    Slot(usize),
    Off,
}

impl Menu {
    /// An empty menu of a layout (`n`: the container's slots for `Plain`).
    pub fn new(lay: Lay, n: usize, tm: Vec<Tmpl>) -> Result<Menu, &'static str> {
        let any = |k: usize, kind: Kind| vec![kind; k];
        let inv = any(36, Kind::Any);
        let (front, kinds): (usize, Vec<Kind>) = match lay {
            Lay::Player => {
                let mut v = vec![Kind::Result];
                v.extend(any(4, Kind::Craft));
                v.extend((1..=4).map(Kind::Armor));
                v.extend(inv);
                v.push(Kind::Offhand);
                (5, v)
            }
            Lay::Crafting => {
                let mut v = vec![Kind::Result];
                v.extend(any(9, Kind::Craft));
                v.extend(inv);
                (10, v)
            }
            Lay::Furnace => {
                let mut v = vec![Kind::Input, Kind::Fuel, Kind::Result];
                v.extend(inv);
                (3, v)
            }
            Lay::Shulker => {
                let mut v = any(27, Kind::Box);
                v.extend(inv);
                (27, v)
            }
            Lay::Plain => {
                if n == 0 || n > 1000 {
                    return Err("menu: container size");
                }
                let mut v = any(n, Kind::Any);
                v.extend(inv);
                (n, v)
            }
        };
        let inv0 = match lay {
            Lay::Player => 9,
            _ => front,
        };
        Ok(Menu {
            lay,
            n: front,
            inv0,
            slots: vec![None; kinds.len()],
            kinds,
            carried: None,
            offhand: None,
            drops: Vec::new(),
            qc_status: 0,
            qc_type: 0,
            qc_slots: Vec::new(),
            tm,
        })
    }

    pub fn size(&self) -> usize {
        self.slots.len()
    }

    // ---- stacks -----------------------------------------------------------------------------------------------------
    fn tmpl(&self, s: St) -> &Tmpl {
        &self.tm[s.t as usize]
    }
    fn max(&self, s: St) -> i64 {
        if s.n <= 0 {
            64
        } else {
            self.tmpl(s).max
        }
    }
    fn same(&self, a: Slot, b: Slot) -> bool {
        match (a, b) {
            (Some(a), Some(b)) if a.n > 0 && b.n > 0 => self.tmpl(a).id == self.tmpl(b).id,
            _ => false,
        }
    }
    fn same_item(&self, a: Slot, b: Slot) -> bool {
        match (a, b) {
            (Some(a), Some(b)) if a.n > 0 && b.n > 0 => self.tmpl(a).name == self.tmpl(b).name,
            _ => false,
        }
    }
    fn facts(&self, s: St) -> u32 {
        self.tmpl(s).facts
    }
    fn equip(&self, s: St) -> u32 {
        (self.facts(s) >> F_EQUIP_SHIFT) & 7
    }

    // ---- Slot -------------------------------------------------------------------------------------------------------
    fn may_place(&self, i: usize, s: St) -> bool {
        let f = self.facts(s);
        match self.kinds[i] {
            Kind::Result => false,
            Kind::Fuel => f & (F_FUEL | F_BUCKET) != 0,
            Kind::Armor(e) => self.equip(s) == e as u32,
            Kind::Box => f & F_SHULKER == 0,
            _ => true,
        }
    }
    fn slot_max(&self, i: usize, s: St) -> i64 {
        match self.kinds[i] {
            Kind::Armor(_) => 1,
            Kind::Fuel if self.facts(s) & F_BUCKET != 0 => 1,
            _ => self.max(s).min(99),
        }
    }
    fn allow_modification(&self, i: usize) -> bool {
        let s = self.slots[i];
        emp(s) || self.may_place(i, s.unwrap())
    }
    fn remove(&mut self, i: usize, n: i64) -> Slot {
        let s = self.slots[i];
        if emp(s) {
            return None;
        }
        let s = s.unwrap();
        if self.kinds[i] == Kind::Result {
            self.slots[i] = None;
            return Some(s);
        }
        let t = n.min(s.n);
        let out = copy(Some(s), t);
        self.slots[i] = if s.n - t > 0 {
            copy(Some(s), s.n - t)
        } else {
            None
        };
        out
    }
    fn try_remove(&mut self, i: usize, count: i64, decrement: i64) -> Slot {
        let s = self.slots[i];
        if !self.allow_modification(i) && decrement < s.map_or(0, |x| x.n) {
            return None;
        }
        let got = self.remove(i, count.min(decrement));
        if emp(got) {
            return None;
        }
        self.on_take(i);
        got
    }
    /// Slot.safeInsert: up to `n` of `s`; returns what is left of `s`.
    fn safe_insert(&mut self, i: usize, s: Slot, n: i64) -> Slot {
        if emp(s) || !self.may_place(i, s.unwrap()) {
            return s;
        }
        let st = s.unwrap();
        let cur = self.slots[i];
        let k = n
            .min(st.n)
            .min(self.slot_max(i, st) - cur.map_or(0, |c| c.n));
        if k <= 0 {
            return s;
        }
        if emp(cur) {
            self.slots[i] = copy(s, k);
        } else if self.same(cur, s) {
            self.slots[i] = copy(cur, cur.unwrap().n + k);
        } else {
            return s;
        }
        if st.n - k > 0 {
            copy(s, st.n - k)
        } else {
            None
        }
    }
    fn on_take(&mut self, i: usize) {
        if self.kinds[i] != Kind::Result || !matches!(self.lay, Lay::Crafting | Lay::Player) {
            return;
        }
        for j in 1..self.n {
            let g = self.slots[j];
            if !emp(g) {
                let g = g.unwrap();
                self.slots[j] = if g.n > 1 {
                    copy(Some(g), g.n - 1)
                } else {
                    None
                };
            }
        }
    }

    // ---- moveItemStackTo / quickMoveStack ---------------------------------------------------------------------------
    fn move_to(&mut self, s: &mut St, start: i64, end: i64, reverse: bool) -> bool {
        let mut moved = false;
        let (first, step) = if reverse { (end - 1, -1) } else { (start, 1) };
        let inside = |i: i64| if reverse { i >= start } else { i < end };
        if self.max(*s) > 1 {
            let mut i = first;
            while s.n > 0 && inside(i) {
                let t = self.slots[i as usize];
                if !emp(t) && self.same(Some(*s), t) {
                    let t = t.unwrap();
                    let j = t.n + s.n;
                    let k = self.slot_max(i as usize, t);
                    if j <= k {
                        self.slots[i as usize] = copy(Some(t), j);
                        s.n = 0;
                        moved = true;
                    } else if t.n < k {
                        s.n -= k - t.n;
                        self.slots[i as usize] = copy(Some(t), k);
                        moved = true;
                    }
                }
                i += step;
            }
        }
        if s.n > 0 {
            let mut i = first;
            while inside(i) {
                let u = i as usize;
                if emp(self.slots[u]) && self.may_place(u, *s) {
                    let k = s.n.min(self.slot_max(u, *s));
                    self.slots[u] = copy(Some(*s), k);
                    s.n -= k;
                    moved = true;
                    break;
                }
                i += step;
            }
        }
        moved
    }

    /// quickMoveStack of the menu type: a copy of what was in the slot when anything moved.
    fn quick_move(&mut self, i: usize) -> Slot {
        let src = self.slots[i];
        if emp(src) {
            return None;
        }
        let mut s = src.unwrap();
        let orig = s;
        let size = self.size() as i64;
        let ii = i as i64;
        let (ok, take_check) = match self.lay {
            Lay::Player => {
                let es = self.equip(s);
                let armor_at = if (1..=4).contains(&es) {
                    Some(4 + es as i64)
                } else {
                    None
                };
                let ok = if ii == 0 {
                    self.move_to(&mut s, 9, 45, true)
                } else if (1..9).contains(&ii) {
                    self.move_to(&mut s, 9, 45, false)
                } else if armor_at.is_some_and(|a| emp(self.slots[a as usize])) {
                    let a = armor_at.unwrap();
                    self.move_to(&mut s, a, a + 1, false)
                } else if es == 5 && emp(self.slots[45]) {
                    self.move_to(&mut s, 45, 46, false)
                } else if (9..36).contains(&ii) {
                    self.move_to(&mut s, 36, 45, false)
                } else if (36..45).contains(&ii) {
                    self.move_to(&mut s, 9, 36, false)
                } else {
                    self.move_to(&mut s, 9, 45, false)
                };
                let r = self.finish(i, s, orig, ok, true);
                if r.is_some() && i == 0 && s.n > 0 {
                    self.drops.push(s);
                    self.slots[i] = None;
                }
                return r;
            }
            Lay::Crafting => {
                let ok = if ii == 0 {
                    self.move_to(&mut s, 10, 46, true)
                } else if (10..46).contains(&ii) {
                    self.move_to(&mut s, 1, 10, false)
                        || if ii < 37 {
                            self.move_to(&mut s, 37, 46, false)
                        } else {
                            self.move_to(&mut s, 10, 37, false)
                        }
                } else {
                    self.move_to(&mut s, 10, 46, false)
                };
                (ok, true)
            }
            Lay::Furnace => {
                let f = self.facts(s);
                let ok = if ii == 2 {
                    self.move_to(&mut s, 3, 39, true)
                } else if ii != 1 && ii != 0 {
                    if f & F_SMELT != 0 {
                        self.move_to(&mut s, 0, 1, false)
                    } else if f & F_FUEL != 0 {
                        self.move_to(&mut s, 1, 2, false)
                    } else if (3..30).contains(&ii) {
                        self.move_to(&mut s, 30, 39, false)
                    } else if (30..39).contains(&ii) {
                        self.move_to(&mut s, 3, 30, false)
                    } else {
                        false
                    }
                } else {
                    self.move_to(&mut s, 3, 39, false)
                };
                (ok, true)
            }
            Lay::Shulker | Lay::Plain => {
                let n = self.n as i64;
                let ok = if ii < n {
                    self.move_to(&mut s, n, size, true)
                } else {
                    self.move_to(&mut s, 0, n, false)
                };
                (ok, false)
            }
        };
        self.finish(i, s, orig, ok, take_check)
    }
    fn finish(&mut self, i: usize, s: St, orig: St, ok: bool, take_check: bool) -> Slot {
        if !ok {
            return None;
        }
        self.slots[i] = if s.n > 0 { Some(s) } else { None };
        if take_check && s.n == orig.n {
            return None;
        }
        if take_check {
            self.on_take(i);
        }
        Some(orig)
    }

    // ---- doClick ----------------------------------------------------------------------------------------------------
    fn hot(&self, b: i64) -> Hot {
        if b == 40 {
            if self.lay == Lay::Player {
                Hot::Slot(45)
            } else {
                Hot::Off
            }
        } else {
            Hot::Slot(self.inv0 + 27 + b as usize)
        }
    }
    fn hot_get(&self, h: &Hot) -> Slot {
        match h {
            Hot::Slot(i) => self.slots[*i],
            Hot::Off => self.offhand,
        }
    }
    fn hot_set(&mut self, h: &Hot, v: Slot) {
        match h {
            Hot::Slot(i) => self.slots[*i] = v,
            Hot::Off => self.offhand = v,
        }
    }
    fn can_quick_replace(&self, i: usize, s: St, ignore_count: bool) -> bool {
        let t = self.slots[i];
        if emp(t) {
            return true;
        }
        self.same(t, Some(s)) && t.unwrap().n + if ignore_count { 0 } else { s.n } <= self.max(s)
    }
    fn reset_qc(&mut self) {
        self.qc_status = 0;
        self.qc_type = 0;
        self.qc_slots.clear();
    }

    pub fn click(&mut self, slot: i64, button: i64, mode: i64) {
        if mode == 5 {
            return self.quick_craft(slot, button);
        }
        if self.qc_status != 0 {
            return self.reset_qc();
        }
        let size = self.size() as i64;
        let in_range = slot >= 0 && slot < size;
        if (mode == 0 || mode == 1) && (button == 0 || button == 1) {
            let primary = button == 0;
            if slot == -999 {
                if !emp(self.carried) {
                    let c = self.carried.unwrap();
                    if primary {
                        self.drops.push(c);
                        self.carried = None;
                    } else {
                        self.drops.push(St { t: c.t, n: 1 });
                        self.carried = if c.n > 1 {
                            copy(self.carried, c.n - 1)
                        } else {
                            None
                        };
                    }
                }
                return;
            }
            if !in_range {
                return;
            }
            let u = slot as usize;
            if mode == 1 {
                let mut r = self.quick_move(u);
                let mut guard = 0;
                while !emp(r) && self.same_item(self.slots[u], r) && guard < 64 {
                    r = self.quick_move(u);
                    guard += 1;
                }
                return;
            }
            let st = self.slots[u];
            let c = self.carried;
            if emp(st) {
                if !emp(c) {
                    let n = if primary { c.unwrap().n } else { 1 };
                    self.carried = self.safe_insert(u, c, n);
                }
            } else if emp(c) {
                let st = st.unwrap();
                let cnt = if primary {
                    st.n
                } else {
                    (st.n + 1).div_euclid(2)
                };
                let got = self.try_remove(u, cnt, INF);
                if got.is_some() {
                    self.carried = got;
                }
            } else {
                let cs = c.unwrap();
                if self.may_place(u, cs) {
                    if self.same(st, c) {
                        let n = if primary { cs.n } else { 1 };
                        self.carried = self.safe_insert(u, c, n);
                    } else if cs.n <= self.slot_max(u, cs) {
                        self.carried = st;
                        self.slots[u] = c;
                    }
                } else if self.same(st, c) {
                    let got = self.try_remove(u, st.unwrap().n, self.max(cs) - cs.n);
                    if let Some(g) = got {
                        self.carried = copy(c, cs.n + g.n);
                    }
                }
            }
            return;
        }
        if mode == 2 && ((0..9).contains(&button) || button == 40) {
            if !in_range {
                return;
            }
            let u = slot as usize;
            let hr = self.hot(button);
            let h = self.hot_get(&hr);
            let st = self.slots[u];
            if emp(h) && emp(st) {
                return;
            }
            if emp(h) {
                self.hot_set(&hr, st);
                self.slots[u] = None;
                self.on_take(u);
            } else if emp(st) {
                let hs = h.unwrap();
                if self.may_place(u, hs) {
                    let o = self.slot_max(u, hs);
                    if hs.n > o {
                        self.slots[u] = copy(h, o);
                        self.hot_set(&hr, copy(h, hs.n - o));
                    } else {
                        self.hot_set(&hr, None);
                        self.slots[u] = h;
                    }
                }
            } else if self.may_place(u, h.unwrap()) {
                let hs = h.unwrap();
                let o = self.slot_max(u, hs);
                if hs.n > o {
                    self.slots[u] = copy(h, o);
                    self.hot_set(&hr, copy(h, hs.n - o));
                    self.on_take(u);
                    self.add_to_inventory(st.unwrap());
                } else {
                    self.hot_set(&hr, st);
                    self.slots[u] = h;
                    self.on_take(u);
                }
            }
            return;
        }
        if mode == 3 {
            return;
        }
        if mode == 4 && emp(self.carried) && in_range {
            let u = slot as usize;
            let st = self.slots[u];
            if emp(st) {
                return;
            }
            let cnt = if button == 0 { 1 } else { st.unwrap().n };
            if let Some(g) = self.try_remove(u, cnt, INF) {
                self.drops.push(g);
            }
            return;
        }
        if mode == 6 && in_range {
            let u = slot as usize;
            let c = self.carried;
            if emp(c) || !emp(self.slots[u]) {
                return;
            }
            let mut cs = c.unwrap();
            let (k, o) = if button == 0 { (0, 1) } else { (size - 1, -1) };
            let crafty = matches!(self.lay, Lay::Crafting | Lay::Player);
            for pass in 0..2 {
                let mut p = k;
                while p >= 0 && p < size && cs.n < self.max(cs) {
                    let pu = p as usize;
                    let t = self.slots[pu];
                    let skip = emp(t)
                        || !self.can_quick_replace(pu, cs, true)
                        || (self.kinds[pu] == Kind::Result && crafty);
                    if !skip {
                        let tn = t.unwrap();
                        if pass != 0 || tn.n != self.max(tn) {
                            let got = self.try_remove(pu, tn.n, self.max(cs) - cs.n);
                            if let Some(g) = got {
                                cs.n += g.n;
                            }
                        }
                    }
                    p += o;
                }
            }
            self.carried = Some(cs);
        }
    }

    /// Inventory.add, simplified: onto a matching stack of the 36 slots, else the first empty one, else drop.
    fn add_to_inventory(&mut self, mut s: St) {
        let a = self.inv0 as i64;
        self.move_to(&mut s, a, a + 36, false);
        if s.n > 0 {
            self.drops.push(s);
        }
    }

    fn quick_craft(&mut self, slot: i64, button: i64) {
        let prev = self.qc_status;
        let stage = button & 3;
        let ty = (button >> 2) & 3;
        self.qc_status = stage;
        if (prev != 1 || stage != 2) && prev != stage {
            return self.reset_qc();
        }
        if emp(self.carried) {
            return self.reset_qc();
        }
        if stage == 0 {
            if ty == 0 || ty == 1 {
                self.qc_status = 1;
                self.qc_type = ty;
                self.qc_slots.clear();
            } else {
                self.reset_qc();
            }
            return;
        }
        let c = self.carried.unwrap();
        if stage == 1 {
            if slot < 0 || slot >= self.size() as i64 {
                return;
            }
            let u = slot as usize;
            let drag_ok = self.kinds[u] != Kind::Result;
            if self.can_quick_replace(u, c, true)
                && self.may_place(u, c)
                && (self.qc_type == 2 || c.n > self.qc_slots.len() as i64)
                && drag_ok
                && !self.qc_slots.contains(&slot)
            {
                self.qc_slots.push(slot);
            }
            return;
        }
        if stage == 2 {
            let list = std::mem::take(&mut self.qc_slots);
            let t = self.qc_type;
            if list.len() == 1 {
                self.reset_qc();
                return self.click(list[0], t, 0);
            }
            if !list.is_empty() {
                let s2 = c;
                let mut l = c.n;
                for &p in &list {
                    let pu = p as usize;
                    if self.can_quick_replace(pu, c, true)
                        && self.may_place(pu, c)
                        && (t == 2 || c.n >= list.len() as i64)
                    {
                        let m = if emp(self.slots[pu]) {
                            0
                        } else {
                            self.slots[pu].unwrap().n
                        };
                        let cap = self.max(s2).min(self.slot_max(pu, s2));
                        let each = match t {
                            0 => s2.n.div_euclid(list.len() as i64),
                            1 => 1,
                            _ => self.max(s2),
                        };
                        let o = (each + m).min(cap);
                        l -= o - m;
                        self.slots[pu] = copy(Some(s2), o);
                    }
                }
                self.carried = if l > 0 { copy(Some(s2), l) } else { None };
            }
            return self.reset_qc();
        }
        self.reset_qc();
    }
}

// ---- the wire form (JS marshals a menu as numbers, see src/core/menu.js) ----------------------------------------------

fn rd(a: &[i32], p: &mut usize) -> Result<i64, &'static str> {
    let v = *a.get(*p).ok_or("menu: input too short")?;
    *p += 1;
    Ok(v as i64)
}
fn stack(a: &[i32], p: &mut usize) -> Result<Slot, &'static str> {
    let t = rd(a, p)?;
    let n = rd(a, p)?;
    Ok(if t < 0 {
        None
    } else {
        Some(St { t: t as u32, n })
    })
}

/// A click from its input: `[layout, container slots, slot, button, mode, qc status, qc type, qc count, qc slots.., templates, (id, name, max,
/// facts)*, size, (t, n)*, carried (t, n), off hand (t, n)]`; t < 0 is an empty slot. Returns the result as f64s (see `encode`).
pub fn run(a: &[i32]) -> Result<Vec<f64>, &'static str> {
    let mut p = 0;
    let lay = match rd(a, &mut p)? {
        0 => Lay::Player,
        1 => Lay::Crafting,
        2 => Lay::Furnace,
        3 => Lay::Shulker,
        4 => Lay::Plain,
        _ => return Err("menu: layout"),
    };
    let n = rd(a, &mut p)?.clamp(0, 1000) as usize;
    let (slot, button, mode) = (rd(a, &mut p)?, rd(a, &mut p)?, rd(a, &mut p)?);
    let qs = rd(a, &mut p)?;
    let qt = rd(a, &mut p)?;
    let nq = rd(a, &mut p)?.clamp(0, 1000) as usize;
    let mut qcs = Vec::with_capacity(nq);
    for _ in 0..nq {
        qcs.push(rd(a, &mut p)?);
    }
    let nt = rd(a, &mut p)?.clamp(0, 100_000) as usize;
    let mut tm = Vec::with_capacity(nt);
    for _ in 0..nt {
        tm.push(Tmpl {
            id: rd(a, &mut p)? as i32,
            name: rd(a, &mut p)? as i32,
            max: rd(a, &mut p)?,
            facts: rd(a, &mut p)? as u32,
        });
    }
    let mut m = Menu::new(lay, n, tm)?;
    let size = rd(a, &mut p)? as usize;
    if size != m.size() {
        return Err("menu: slot count");
    }
    for i in 0..size {
        m.slots[i] = stack(a, &mut p)?;
    }
    m.carried = stack(a, &mut p)?;
    m.offhand = stack(a, &mut p)?;
    for s in m.slots.iter().chain([&m.carried, &m.offhand]).flatten() {
        if s.t as usize >= nt {
            return Err("menu: template index");
        }
    }
    m.qc_status = qs;
    m.qc_type = qt;
    m.qc_slots = qcs;
    if m.qc_slots.iter().any(|&q| q < 0 || q >= size as i64) {
        return Err("menu: qc slot");
    }
    let before = (m.slots.clone(), m.carried, m.offhand);
    m.click(slot, button, mode);
    Ok(encode(&m, &before))
}

/// `[carried (t, n), off hand (t, n), qc status, qc type, qc count, qc slots.., drops, (t, n)*, changed, (slot, t, n)*]`, t = -1 for empty.
fn encode(m: &Menu, before: &(Vec<Slot>, Slot, Slot)) -> Vec<f64> {
    let put = |o: &mut Vec<f64>, s: Slot| match s {
        Some(s) => {
            o.push(s.t as f64);
            o.push(s.n as f64);
        }
        None => {
            o.push(-1.0);
            o.push(0.0);
        }
    };
    let mut o = Vec::with_capacity(16 + m.drops.len() * 2);
    put(&mut o, m.carried);
    put(&mut o, m.offhand);
    o.push(m.qc_status as f64);
    o.push(m.qc_type as f64);
    o.push(m.qc_slots.len() as f64);
    o.extend(m.qc_slots.iter().map(|&q| q as f64));
    o.push(m.drops.len() as f64);
    for d in &m.drops {
        put(&mut o, Some(*d));
    }
    let at = o.len();
    o.push(0.0);
    let mut k = 0;
    for (i, (&s, &b)) in m.slots.iter().zip(&before.0).enumerate() {
        if s != b {
            o.push(i as f64);
            put(&mut o, s);
            k += 1;
        }
    }
    o[at] = k as f64;
    o
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use crate::abi;

    /// One click of a menu (see `run`): 0 on success, the result in the out buffer.
    ///
    /// # Safety
    /// `p` from `alloc`, holding `n` i32s.
    #[no_mangle]
    pub unsafe extern "C" fn menu_click(p: *const i32, n: usize) -> i32 {
        match super::run(abi::slice(p, n)) {
            Ok(v) => {
                abi::put_out(&v);
                0
            }
            Err(e) => abi::fail(-1, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // templates: 0 dirt (max 64), 1 stone, 2 iron_boots (max 1, feet), 3 shulker box (max 1), 4 bucket (max 16)
    fn tm() -> Vec<Tmpl> {
        let t = |id, max, facts| Tmpl {
            id,
            name: id,
            max,
            facts,
        };
        vec![
            t(0, 64, 0),
            t(1, 64, F_SMELT),
            t(2, 1, 4 << F_EQUIP_SHIFT),
            t(3, 1, F_SHULKER),
            t(4, 16, F_BUCKET),
        ]
    }
    fn st(t: u32, n: i64) -> Slot {
        Some(St { t, n })
    }
    fn chest() -> Menu {
        Menu::new(Lay::Plain, 27, tm()).unwrap()
    }

    #[test]
    fn pickup_left_right_and_merge() {
        let mut m = chest();
        m.slots[0] = st(0, 7);
        m.click(0, 1, 0);
        assert_eq!((m.carried, m.slots[0]), (st(0, 4), st(0, 3)));
        m.click(1, 1, 0);
        assert_eq!((m.carried, m.slots[1]), (st(0, 3), st(0, 1)));
        m.click(0, 0, 0);
        assert_eq!((m.carried, m.slots[0]), (None, st(0, 6)));
        m.click(0, 0, 0);
        assert_eq!(m.carried, st(0, 6));
        let mut k = chest();
        k.slots[0] = st(0, 60);
        k.carried = st(0, 10);
        k.click(0, 0, 0);
        assert_eq!((k.slots[0], k.carried), (st(0, 64), st(0, 6)));
    }

    #[test]
    fn shift_click_moves_between_container_and_pack() {
        let mut m = chest();
        m.slots[0] = st(0, 5);
        m.click(0, 0, 1);
        assert_eq!((m.slots[0], m.slots[27 + 35]), (None, st(0, 5)));
        m.click(27 + 35, 0, 1);
        assert_eq!((m.slots[0], m.slots[27 + 35]), (st(0, 5), None));
    }

    #[test]
    fn slots_refuse_what_they_must() {
        let mut b = Menu::new(Lay::Shulker, 0, tm()).unwrap();
        b.carried = st(3, 1);
        b.click(0, 0, 0);
        assert_eq!(b.slots[0], None);
        let mut p = Menu::new(Lay::Player, 0, tm()).unwrap();
        p.carried = st(2, 1);
        p.click(5, 0, 0);
        assert_eq!(p.slots[5], None);
        p.click(8, 0, 0);
        assert_eq!(p.slots[8], st(2, 1));
        let mut f = Menu::new(Lay::Furnace, 0, tm()).unwrap();
        f.carried = st(4, 1);
        f.click(1, 0, 0);
        assert_eq!(f.slots[1], st(4, 1));
    }

    #[test]
    fn crafting_result_takes_one_of_each_ingredient() {
        let mut m = Menu::new(Lay::Crafting, 0, tm()).unwrap();
        m.slots[0] = st(0, 4);
        m.slots[1] = st(1, 3);
        m.click(0, 1, 0);
        assert_eq!(
            (m.carried, m.slots[0], m.slots[1]),
            (st(0, 4), None, st(1, 2))
        );
        m.click(0, 0, 0);
        assert_eq!(m.slots[0], None);
    }

    #[test]
    fn drop_outside_and_swap_and_drag() {
        let mut m = chest();
        m.carried = st(0, 5);
        m.click(-999, 1, 0);
        m.click(-999, 0, 0);
        assert_eq!(
            (m.carried, m.drops.iter().map(|d| d.n).collect::<Vec<_>>()),
            (None, vec![1, 4])
        );
        let mut m = chest();
        m.slots[0] = st(1, 9);
        m.slots[27 + 27 + 2] = st(0, 3);
        m.click(0, 2, 2);
        assert_eq!((m.slots[0], m.slots[27 + 27 + 2]), (st(0, 3), st(1, 9)));
        // drag split of 7 over 3 slots: 2 each, 1 left
        let mut m = chest();
        m.carried = st(0, 7);
        m.click(-999, 0, 5);
        for s in 0..3 {
            m.click(s, 1 << 2 | 1, 5);
        }
        m.click(-999, 2, 5);
        assert_eq!(
            (m.slots[0], m.slots[2], m.carried),
            (st(0, 2), st(0, 2), st(0, 1))
        );
    }

    #[test]
    fn double_click_gathers() {
        let mut m = chest();
        m.slots[3] = st(0, 20);
        m.slots[4] = st(0, 30);
        m.carried = st(0, 5);
        m.click(0, 0, 6);
        assert_eq!((m.carried, m.slots[3], m.slots[4]), (st(0, 55), None, None));
    }

    #[test]
    fn wire_round_trip() {
        // a chest of 27: slot 0 dirt x5, shift-click it
        let mut a = vec![4, 27, 0, 0, 1, 0, 0, 0, 1, 0, 0, 64, 0, 27 + 36];
        for i in 0..63 {
            a.extend(if i == 0 { [0, 5] } else { [-1, 0] });
        }
        a.extend([-1, 0, -1, 0]);
        let o = run(&a).unwrap();
        // carried none, offhand none, qc 0 0 0, no drops, 2 changed slots: 0 -> empty, 62 -> dirt 5
        assert_eq!(&o[..9], &[-1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0]);
        assert_eq!(&o[9..], &[0.0, -1.0, 0.0, 62.0, 0.0, 5.0]);
        assert!(run(&a[..20]).is_err());
    }
}
