//! Items with components (1.20.5+ DataComponents): the stack, its count and the components the bots and the harness use (enchantments,
//! unbreakable, damage, container contents of a shulker box, custom name). Read from the command syntax (`item[comp=value,...]`), from SNBT
//! (`data merge block ... {Items:[...]}`), from the front end's JSON; written as the JSON the front end turns into packets and as the SNBT
//! `data get` prints.
use crate::data::Data;
use crate::json::J;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Comps {
    pub ench: Vec<(String, i32)>, pub unbreakable: bool, pub damage: u32, pub container: Vec<(u8, Item)>, pub name: Option<String>,
    /// minecraft:stored_enchantments (an enchanted book's), in insertion order.
    pub stored: Vec<(String, i32)>,
    /// The other components a stack can carry here (potion_contents, dyed_color, suspicious_stew_effects, item_name ...): the component's
    /// name without the namespace and its SNBT value, sorted by name. Compared as written; the front end does not put them on the wire.
    pub extra: Vec<(String, String)>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item { pub id: String, pub n: u32, pub c: Comps }
pub type Slot = Option<Item>;

impl Item {
    pub fn new(id: &str, n: u32) -> Item { Item { id: bare(id).to_string(), n, c: Comps::default() } }
    /// ItemStack.isSameItemSameComponents.
    pub fn same(&self, o: &Item) -> bool { self.id == o.id && self.c == o.c }
    /// ItemStack.getMaxStackSize: 1 for anything that takes damage, else the item's own size.
    pub fn max(&self, d: &Data) -> u32 { if d.max_damage(&self.id) > 0 { 1 } else { d.stack_size(&self.id) } }
    /// ItemStack.split: `k` off this stack (this one keeps the rest).
    pub fn split(&mut self, k: u32) -> Item { let k = k.min(self.n); self.n -= k; Item { n: k, ..self.clone() } }
    pub fn with(&self, n: u32) -> Item { Item { n, ..self.clone() } }
    pub fn level(&self, ench: &str) -> i32 { self.c.ench.iter().find(|e| e.0 == ench).map_or(0, |e| e.1) }
    /// The front end's JSON: {id, n, ench?, unb?, dmg?, box?, name?}.
    pub fn json(&self) -> J {
        let mut v = vec![("id", J::st(&self.id)), ("n", J::n(self.n))];
        if !self.c.ench.is_empty() { v.push(("ench", J::Arr(self.c.ench.iter().map(|(k, l)| J::Arr(vec![J::st(k), J::n(*l)])).collect()))); }
        if self.c.unbreakable { v.push(("unb", J::Bool(true))); }
        if self.c.damage > 0 { v.push(("dmg", J::n(self.c.damage))); }
        if !self.c.container.is_empty() { v.push(("box", J::Arr(self.c.container.iter().map(|(s, it)| J::Arr(vec![J::n(*s), it.json()])).collect()))); }
        if let Some(n) = &self.c.name { v.push(("name", J::st(n))); }
        if !self.c.stored.is_empty() { v.push(("stored", J::Arr(self.c.stored.iter().map(|(k, l)| J::Arr(vec![J::st(k), J::n(*l)])).collect()))); }
        if !self.c.extra.is_empty() { v.push(("extra", J::Arr(self.c.extra.iter().map(|(k, x)| J::Arr(vec![J::st(k), J::st(x)])).collect()))); }
        J::o(v)
    }
    pub fn from_json(j: &J) -> Slot {
        let id = bare(j.get("id").s());
        let n = j.get("n").i();
        if id.is_empty() || id == "air" || n <= 0 { return None; }
        let mut c = Comps { ench: j.get("ench").arr().iter().map(|e| (bare(e.at(0).s()).to_string(), e.at(1).i() as i32)).collect(), unbreakable: j.get("unb").b(), damage: j.get("dmg").i().max(0) as u32, container: vec![], name: None, stored: vec![], extra: vec![] };
        c.stored = j.get("stored").arr().iter().map(|e| (bare(e.at(0).s()).to_string(), e.at(1).i() as i32)).collect();
        c.extra = j.get("extra").arr().iter().map(|e| (bare(e.at(0).s()).to_string(), e.at(1).s().to_string())).collect();
        c.container = j.get("box").arr().iter().filter_map(|e| Item::from_json(e.at(1)).map(|it| (e.at(0).i() as u8, it))).collect();
        if !j.get("name").is_null() { c.name = Some(j.get("name").s().to_string()); }
        Some(Item { id: id.to_string(), n: n as u32, c })
    }
    /// The command syntax `minecraft:name[enchantments={levels:{"minecraft:efficiency":255}},unbreakable={},damage=3,container=[...]]`
    /// (ItemParser); the `{efficiency:255}` short form of enchantments too (ItemEnchantments.CODEC takes both).
    pub fn parse(spec: &str, n: u32, d: &Data) -> Option<Item> {
        let (name, comps) = match spec.find('[') { Some(i) => (&spec[..i], &spec[i..]), None => (spec, "") };
        let name = bare(name);
        if !d.item_ix.contains_key(name) || name.is_empty() { return None; }
        let mut it = Item::new(name, n);
        if !comps.is_empty() {
            let mut p = Snbt { b: comps.as_bytes(), i: 0, eq: true };
            let tag = p.compound_in(b'[', b']')?;
            it.c = comps_of(&tag);
        }
        Some(it)
    }
    /// The item as a saved stack (ItemStack.save, ContainerHelper adds Slot first): keys in CompoundTag's HashMap order (count, Slot, id, components).
    pub fn snbt(&self, slot: Option<i32>) -> String {
        let mut s = format!("{{count: {}", self.n);
        if let Some(sl) = slot { s += &format!(", Slot: {}b", sl); }
        s += &format!(", id: \"minecraft:{}\"", self.id);
        let mut c = vec![];
        if !self.c.container.is_empty() { c.push(format!("\"minecraft:container\": [{}]", self.c.container.iter().map(|(sl, it)| format!("{{item: {}, slot: {}}}", it.snbt(None), sl)).collect::<Vec<_>>().join(", "))); }
        if self.c.damage > 0 { c.push(format!("\"minecraft:damage\": {}", self.c.damage)); }
        if !self.c.ench.is_empty() { c.push(format!("\"minecraft:enchantments\": {{levels: {{{}}}}}", self.c.ench.iter().map(|(k, l)| format!("\"minecraft:{}\": {}", k, l)).collect::<Vec<_>>().join(", "))); }
        if self.c.unbreakable { c.push("\"minecraft:unbreakable\": {}".into()); }
        if let Some(n) = &self.c.name { c.push(format!("\"minecraft:custom_name\": '\"{}\"'", n)); }
        if !self.c.stored.is_empty() { c.push(format!("\"minecraft:stored_enchantments\": {{levels: {{{}}}}}", self.c.stored.iter().map(|(k, l)| format!("\"minecraft:{}\": {}", k, l)).collect::<Vec<_>>().join(", "))); }
        for (k, x) in &self.c.extra { c.push(format!("\"minecraft:{}\": {}", k, x)); }
        if !c.is_empty() { s += &format!(", components: {{{}}}", c.join(", ")); }
        s + "}"
    }
    /// A saved stack (SNBT compound: id, count or Count, components) back into an item.
    pub fn from_nbt(t: &Nbt, d: &Data) -> Slot {
        let id = bare(t.get("id")?.str()?);
        if !d.item_ix.contains_key(id) || id == "air" { return None; }
        let n = t.get("count").or_else(|| t.get("Count")).map_or(1, |v| v.num() as i64);
        if n <= 0 { return None; }
        let mut it = Item::new(id, n as u32);
        if let Some(c) = t.get("components") { it.c = comps_of(c); }
        Some(it)
    }
}

pub fn bare(s: &str) -> &str { s.trim_start_matches("minecraft:") }

/// The components of a compound (`[k=v,...]` or `components: {...}`), keys with or without the namespace.
fn comps_of(t: &Nbt) -> Comps {
    let mut c = Comps::default();
    let Nbt::Comp(v) = t else { return c };
    for (k, val) in v {
        match bare(k) {
            "enchantments" => {
                let lv = val.get("levels").unwrap_or(val);
                if let Nbt::Comp(l) = lv { for (e, n) in l { if bare(e) != "show_in_tooltip" { c.ench.push((bare(e).to_string(), n.num() as i32)); } } }
            }
            "stored_enchantments" => {
                let lv = val.get("levels").unwrap_or(val);
                if let Nbt::Comp(l) = lv { for (e, n) in l { if bare(e) != "show_in_tooltip" { c.stored.push((bare(e).to_string(), n.num() as i32)); } } }
            }
            "unbreakable" => c.unbreakable = true,
            "damage" => c.damage = val.num().max(0.0) as u32,
            "custom_name" => c.name = val.str().map(|s| s.trim_matches('"').to_string()),
            "potion_contents" => c.extra.push(("potion_contents".into(), super::save_keys::potion_snbt(val))),   // unit SV2
            "writable_book_content" => c.extra.push(("writable_book_content".into(), super::dt9::writable_snbt(val))),   // unit DT9
            "container" => if let Nbt::List(l) = val {
                for e in l { if let (Some(sl), Some(it)) = (e.get("slot"), e.get("item")) { if let Some(it) = item_any(it) { c.container.push((sl.num() as u8, it)); } } }
            },
            _ => {}
        }
    }
    c.container.sort_by_key(|e| e.0);
    c
}
/// An item compound without the tables (inside a container component: id and count are all that is read).
fn item_any(t: &Nbt) -> Slot {
    let id = bare(t.get("id")?.str()?);
    let n = t.get("count").or_else(|| t.get("Count")).map_or(1, |v| v.num() as i64);
    if n <= 0 || id == "air" { return None; }
    let mut it = Item::new(id, n as u32);
    if let Some(c) = t.get("components") { it.c = comps_of(c); }
    Some(it)
}

/// SNBT values (TagParser): numbers keep their suffix-free value.
#[derive(Clone, Debug, PartialEq)]
pub enum Nbt { Comp(Vec<(String, Nbt)>), List(Vec<Nbt>), Str(String), Num(f64) }
impl Nbt {
    pub fn get(&self, k: &str) -> Option<&Nbt> { if let Nbt::Comp(v) = self { v.iter().find(|e| e.0 == k).map(|e| &e.1) } else { None } }
    pub fn str(&self) -> Option<&str> { if let Nbt::Str(s) = self { Some(s) } else { None } }
    pub fn num(&self) -> f64 { match self { Nbt::Num(n) => *n, Nbt::Str(s) if s == "true" => 1.0, _ => 0.0 } }
}
pub fn parse_snbt(s: &str) -> Option<Nbt> { let mut p = Snbt { b: s.trim().as_bytes(), i: 0, eq: false }; p.value() }

struct Snbt<'a> { b: &'a [u8], i: usize, eq: bool }
impl Snbt<'_> {
    fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() { self.i += 1; } }
    fn peek(&mut self) -> Option<u8> { self.ws(); self.b.get(self.i).copied() }
    fn value(&mut self) -> Option<Nbt> {
        match self.peek()? {
            b'{' => self.compound_in(b'{', b'}'),
            b'[' => {
                self.i += 1;
                // typed arrays [B; ...] [I; ...] [L; ...]
                if self.b.get(self.i + 1) == Some(&b';') { self.i += 2; }
                let mut v = vec![];
                if self.peek()? == b']' { self.i += 1; return Some(Nbt::List(v)); }
                loop { v.push(self.value()?); match self.peek()? { b',' => self.i += 1, b']' => { self.i += 1; return Some(Nbt::List(v)); } _ => return None } }
            }
            b'"' | b'\'' => self.quoted().map(Nbt::Str),
            _ => {
                let w = self.word();
                if w.is_empty() { return None; }
                let t = w.trim_end_matches(|c: char| "bBsSlLfFdD".contains(c));
                match t.parse::<f64>() { Ok(n) if t.len() + 1 >= w.len() && !t.is_empty() => Some(Nbt::Num(n)), _ => Some(match w.as_str() { "true" => Nbt::Num(1.0), "false" => Nbt::Num(0.0), _ => Nbt::Str(w) }) }
            }
        }
    }
    fn compound_in(&mut self, open: u8, close: u8) -> Option<Nbt> {
        if self.peek()? != open { return None; }
        self.i += 1;
        let mut v = vec![];
        if self.peek()? == close { self.i += 1; return Some(Nbt::Comp(v)); }
        loop {
            let k = if matches!(self.peek()?, b'"' | b'\'') { self.quoted()? } else { self.word() };
            match self.peek()? { b':' => self.i += 1, b'=' if self.eq => self.i += 1, _ => return None }
            let val = self.value()?;
            v.push((k, val));
            match self.peek()? { b',' => self.i += 1, c if c == close => { self.i += 1; return Some(Nbt::Comp(v)); } _ => return None }
        }
    }
    fn word(&mut self) -> String {
        self.ws();
        let st = self.i;
        while self.i < self.b.len() && (self.b[self.i].is_ascii_alphanumeric() || b"_-.+:".contains(&self.b[self.i])) { self.i += 1; }
        // a key ends at ':' only when what follows is not part of a namespaced id (minecraft:efficiency as a bare key)
        let mut w = String::from_utf8_lossy(&self.b[st..self.i]).to_string();
        if w.ends_with(':') { w.pop(); self.i -= 1; }
        if let Some(c) = w.rfind(':') { if c > 0 && (!w.starts_with("minecraft:") || w.matches(':').count() > 1) { self.i = st + c; w.truncate(c); } }
        w
    }
    fn quoted(&mut self) -> Option<String> {
        let q = self.b[self.i];
        self.i += 1;
        let mut out = vec![];
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'\\' { if let Some(&n) = self.b.get(self.i) { out.push(n); self.i += 1; } continue; }
            if c == q { return String::from_utf8(out).ok(); }
            out.push(c);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d() -> Data { Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap() }
    /// The kit's tools (scripts/t26/lib.js toolItems) and the long enchantment form parse to the same components.
    #[test]
    fn component_syntax_of_the_commands() {
        let d = d();
        let a = Item::parse("minecraft:netherite_pickaxe[enchantments={efficiency:255},unbreakable={}]", 1, &d).unwrap();
        assert_eq!(a.c.ench, vec![("efficiency".to_string(), 255)]);
        assert!(a.c.unbreakable);
        let b = Item::parse("minecraft:netherite_pickaxe[enchantments={levels:{\"minecraft:efficiency\":255}},unbreakable={}]", 1, &d).unwrap();
        assert!(a.same(&b));
        let c = Item::parse("diamond_pickaxe[damage=12]", 1, &d).unwrap();
        assert_eq!(c.c.damage, 12);
        assert!(Item::parse("minecraft:no_such_thing", 1, &d).is_none());
        assert_eq!(a.max(&d), 1);
        assert_eq!(Item::new("ender_pearl", 1).max(&d), 16);
    }
    /// A shulker box's contents survive SNBT (data merge / data get) and the front end's JSON.
    #[test]
    fn shulker_contents_round_trip() {
        let d = d();
        let it = Item::parse("white_shulker_box[container=[{slot:0,item:{id:\"minecraft:stone\",count:64}},{slot:5,item:{id:\"minecraft:torch\",count:3}}]]", 1, &d).unwrap();
        assert_eq!(it.c.container.len(), 2);
        assert_eq!(Item::from_json(&it.json()), Some(it.clone()));
        let s = it.snbt(Some(4));
        assert!(s.starts_with("{count: 1, Slot: 4b, id: \"minecraft:white_shulker_box\""), "{}", s);
        assert_eq!(Item::from_nbt(&parse_snbt(&s).unwrap(), &d), Some(it));
        let list = parse_snbt("{Items:[{Slot:0b,id:\"minecraft:torch\",count:32},{Slot:3b,id:\"minecraft:dirt\",Count:5b}]}").unwrap();
        let Some(Nbt::List(l)) = list.get("Items") else { panic!() };
        assert_eq!(l[1].get("Slot").unwrap().num(), 3.0);
        assert_eq!(Item::from_nbt(&l[1], &d).unwrap().n, 5);
    }
}
