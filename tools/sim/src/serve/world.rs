//! The world commands of the harness: setblock, fill, clone (SetBlockCommand, FillCommand, CloneCommand: a replaced block's block entity is
//! cleared, Clearable.tryClear; clone copies it), the block tests of `execute if|unless block(s)`, and the sky (Level.canSeeSky: full sky
//! light, no block above that takes any away). Answers as vanilla 1.21.1 words them.
use super::items::bare;
use super::Server;

/// A coordinate argument: absolute, or relative (`~`, `^` read as `~`) to `base`.
pub fn coord(tok: &str, base: f64) -> Option<f64> {
    if let Some(r) = tok.strip_prefix('~').or_else(|| tok.strip_prefix('^')) { return Some(base + if r.is_empty() { 0.0 } else { r.parse::<f64>().ok()? }); }
    tok.parse::<f64>().ok()
}

impl Server {
    pub fn parse_state(&self, spec: &str) -> Option<u16> {
        let spec = bare(spec);
        let (name, props) = match spec.find('[') { Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')), None => (spec, "") };
        let def = self.d.bid(name);
        if def == self.d.unknown { return None; }
        let mut kv = self.d.props_of_state(def);
        for pair in props.split(',').filter(|s| !s.is_empty()) { if let Some((k, v)) = pair.split_once('=') { if let Some(e) = kv.iter_mut().find(|e| e.0 == k.trim()) { e.1 = v.trim().to_string(); } } }
        self.d.state_of(name, &kv).or(Some(def))
    }
    /// BlockPredicateArgument: a block (or `#tag`) with the properties named.
    pub fn matches(&self, x: i32, y: i32, z: i32, spec: &str) -> bool {
        let have = self.s.blk(x, y, z).unwrap_or(0);
        let (name, props) = match spec.find('[') { Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')), None => (spec, "") };
        let hn = &self.d.block(have).name;
        let ok = match name.strip_prefix('#') { Some(tag) => self.block_tags.get(bare(tag)).map_or(false, |l| l.iter().any(|n| n == hn)), None => hn == bare(name) };
        if !ok { return false; }
        let hp = self.d.props_of_state(have);
        props.split(',').filter(|s| !s.is_empty()).all(|pair| pair.split_once('=').map_or(true, |(k, v)| hp.iter().any(|e| e.0 == k.trim() && e.1 == v.trim())))
    }
    /// Set a block as the commands do: the old block entity cleared first.
    pub fn put(&mut self, c: [i32; 3], st: u16) -> bool {
        if self.s.blk(c[0], c[1], c[2]) == Some(st) { return false; }
        self.drop_be(c);
        self.s.set(c[0], c[1], c[2], st);
        true
    }
    pub fn setblock(&mut self, c: [i32; 3], spec: &str, mode: &str) -> String {
        if self.s.blk(c[0], c[1], c[2]).is_none() { return "That position is not loaded".into(); }
        let Some(st) = self.parse_state(spec) else { return format!("Unknown block type '{}'", spec) };
        if mode == "keep" && !self.s.name(c[0], c[1], c[2]).ends_with("air") { return "Could not set the block".into(); }
        if self.put(c, st) { format!("Changed the block at {}, {}, {}", c[0], c[1], c[2]) } else { "Could not set the block".into() }
    }
    pub fn fill(&mut self, a: [i32; 3], b: [i32; 3], spec: &str, mode: &str, filter: Option<&str>) -> String {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]);
        let vol = (0..3).map(|k| (hi[k] - lo[k] + 1) as i64).product::<i64>();
        if vol > 32768 { return format!("Too many blocks in the specified area (maximum 32768, specified {})", vol); }
        let Some(st) = self.parse_state(spec) else { return format!("Unknown block type '{}'", spec) };
        let air = self.d.air;
        let mut n = 0;
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { for z in lo[2]..=hi[2] {
            if self.s.blk(x, y, z).is_none() { return "That position is not loaded".into(); }
            let edge = x == lo[0] || x == hi[0] || y == lo[1] || y == hi[1] || z == lo[2] || z == hi[2];
            let want = match mode {
                "keep" => if self.s.name(x, y, z).ends_with("air") { st } else { continue },
                "hollow" => if edge { st } else { air },
                "outline" => if edge { st } else { continue },
                "replace" => if filter.map_or(true, |f| self.matches(x, y, z, f)) { st } else { continue },
                _ => st,
            };
            if self.put([x, y, z], want) { n += 1; }
        } } }
        if n == 0 { "No blocks were filled".into() } else { format!("Successfully filled {} block(s)", n) }
    }
    pub fn clone_blocks(&mut self, a: [i32; 3], b: [i32; 3], to: [i32; 3], masked: bool) -> String {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]);
        let mut cells = vec![];
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { for z in lo[2]..=hi[2] {
            let Some(s) = self.s.blk(x, y, z) else { return "That position is not loaded".into() };
            if masked && self.d.block(s).name.ends_with("air") { continue; }
            cells.push(([x - lo[0] + to[0], y - lo[1] + to[1], z - lo[2] + to[2]], s, self.bes.get(&[x, y, z]).cloned()));
        } } }
        let mut n = 0;
        for (p, s, be) in cells { if self.put(p, s) { n += 1; } if let Some(v) = be { self.bes.insert(p, v); } }
        if n == 0 { "No blocks were cloned".into() } else { format!("Successfully cloned {} block(s)", n) }
    }
    /// `if blocks`: the number of matching cells, or None at the first difference.
    pub fn same_blocks(&self, a: [i32; 3], b: [i32; 3], to: [i32; 3], masked: bool) -> Option<usize> {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]);
        let mut n = 0;
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { for z in lo[2]..=hi[2] {
            let s = self.s.blk(x, y, z).unwrap_or(0);
            if masked && self.d.block(s).name.ends_with("air") { continue; }
            if s != self.s.blk(x - lo[0] + to[0], y - lo[1] + to[1], z - lo[2] + to[2]).unwrap_or(0) { return None; }
            n += 1;
        } } }
        Some(n)
    }
    /// Level.canSeeSky: sky light 15 at the cell, i.e. no block from the cell up that takes sky light away (minecraft-data filterLight).
    pub fn sees_sky(&self, c: [i32; 3]) -> bool {
        (c[1]..crate::tile::MINY + crate::tile::HEIGHT).all(|y| self.s.blk(c[0], y, c[2]).map_or(true, |b| self.d.light.get(b as usize).copied().unwrap_or(15) == 0))
    }
}
