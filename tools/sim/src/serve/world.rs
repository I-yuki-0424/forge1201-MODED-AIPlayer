//! The world commands of the harness: setblock, fill, clone as SetBlockCommand, FillCommand and CloneCommands run them (the state written as
//! given: no getStateForPlacement, no setPlacedBy; flags 2 per cell, the neighbour updates after all cells; a replaced block's block entity
//! cleared, Clearable.tryClear; clone copies it and the waiting block ticks), the block tests of `execute if|unless block(s)`, and the sky
//! (Level.canSeeSky: full sky light, no block above that takes any away). Answers as vanilla 1.21.1 words them.
use super::items::bare;
use super::Server;
use crate::redstone;

/// A coordinate argument: absolute, or relative (`~`, `^` read as `~`) to `base`.
pub fn coord(tok: &str, base: f64) -> Option<f64> {
    if let Some(r) = tok.strip_prefix('~').or_else(|| tok.strip_prefix('^')) { return Some(base + if r.is_empty() { 0.0 } else { r.parse::<f64>().ok()? }); }
    tok.parse::<f64>().ok()
}

impl Server {
    pub fn parse_state(&self, spec: &str) -> Option<u16> {
        let spec = bare(super::dt7::split_spec(spec).0);   // unit DT7: the block entity tag is not part of the state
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
    /// BlockInput.place(level, pos, 2): the state after Block.updateFromNeighbourShapes (the written state when that gives air), set with flags
    /// 2: no getStateForPlacement, no setPlacedBy, no neighbour updates (the command's blockUpdated comes after). False if nothing changed.
    fn place_input(&mut self, c: [i32; 3], st: u16) -> bool {
        let sh = redstone::shaped(&mut self.s, st, c);
        let st = if self.d.block(sh).name.ends_with("air") { st } else { sh };
        redstone::level_set(&mut self.s, c, st, 2)
    }
    fn loaded(&self, lo: [i32; 3], hi: [i32; 3]) -> bool {
        (lo[0]..=hi[0]).all(|x| (lo[1]..=hi[1]).all(|y| (lo[2]..=hi[2]).all(|z| self.s.blk(x, y, z).is_some())))
    }
    /// SetBlockCommand.setBlock: `keep` only into air; `destroy` breaks the old block with its drops (Level.destroyBlock), else its block
    /// entity is cleared (Clearable.tryClear); BlockInput.place with flags 2; then Level.blockUpdated (the six neighbours' neighborChanged).
    pub fn setblock(&mut self, c: [i32; 3], spec: &str, mode: &str) -> String {
        if self.s.blk(c[0], c[1], c[2]).is_none() { return "That position is not loaded".into(); }
        let Some(st) = self.parse_state(spec) else { return format!("Unknown block type '{}'", spec) };
        if mode == "keep" && !self.s.name(c[0], c[1], c[2]).ends_with("air") { return "Could not set the block".into(); }
        let go = if mode == "destroy" {
            redstone::level_destroy(&mut self.s, c, true);
            !self.d.block(st).name.ends_with("air") || !self.s.name(c[0], c[1], c[2]).ends_with("air")
        } else { self.drop_be(c); true };
        if go && !self.place_input(c, st) { return "Could not set the block".into(); }
        if let Some(t) = super::dt7::split_spec(spec).1 { self.load_be_tag(c, t); }   // unit DT7
        redstone::update_neighbors(&mut self.s, c);
        format!("Changed the block at {}, {}, {}", c[0], c[1], c[2])
    }
    /// FillCommand.fillBlocks: every cell of the box in BlockPos.betweenClosed order (x fastest, then y, then z) that passes the filter (`keep`:
    /// air; `replace <filter>`) gets the mode's block (`outline`: the shell only; `hollow`: the inside air; `destroy`: Level.destroyBlock with
    /// drops first), its block entity cleared, BlockInput.place with flags 2; then Level.blockUpdated of every placed cell, in the same order.
    pub fn fill(&mut self, a: [i32; 3], b: [i32; 3], spec: &str, mode: &str, filter: Option<&str>) -> String {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]);
        let vol = (0..3).map(|k| (hi[k] - lo[k] + 1) as i64).product::<i64>();
        if vol > 32768 { return format!("Too many blocks in the specified area (maximum 32768, specified {})", vol); }
        if !self.loaded(lo, hi) { return "That position is not loaded".into(); }
        let Some(st) = self.parse_state(spec) else { return format!("Unknown block type '{}'", spec) };
        let air = self.d.air;
        let mut placed = vec![];
        for z in lo[2]..=hi[2] { for y in lo[1]..=hi[1] { for x in lo[0]..=hi[0] {
            let pass = match mode { "keep" => self.s.name(x, y, z).ends_with("air"), "replace" => filter.map_or(true, |f| self.matches(x, y, z, f)), _ => true };
            if !pass { continue; }
            let inner = x != lo[0] && x != hi[0] && y != lo[1] && y != hi[1] && z != lo[2] && z != hi[2];
            let want = match mode {
                "outline" => if inner { continue } else { st },
                "hollow" => if inner { air } else { st },
                "destroy" => { redstone::level_destroy(&mut self.s, [x, y, z], true); st }
                _ => st,
            };
            self.drop_be([x, y, z]);
            if self.place_input([x, y, z], want) { placed.push([x, y, z]); if let (true, Some(t)) = (want == st, super::dt7::split_spec(spec).1) { self.load_be_tag([x, y, z], t); } }
        } } }
        for &p in &placed { redstone::update_neighbors(&mut self.s, p); }
        if placed.is_empty() { "No blocks were filled".into() } else { format!("Successfully filled {} block(s)", placed.len()) }
    }
    /// CloneCommands.clone: the source cells (z, y, x loops, x fastest) that pass the mask (`masked`: not air; `filtered <filter>`) sorted
    /// into three lists: full blocks (solid render or a full collision cube), block entities, the rest. `move` first sets the sources to
    /// barrier (flags 2) and then air (flags 3), the non-full ones first. At the destination: barriers in the reverse order (flags 2, the
    /// block entities cleared), the states in list order (flags 2, no shape fixes), the block entities' contents with their state again,
    /// Level.blockUpdated in the reverse order; the source's waiting block ticks copied (LevelTicks.copyAreaFrom). `force` allows an overlap.
    pub fn clone_blocks(&mut self, a: [i32; 3], b: [i32; 3], to: [i32; 3], mask: &str, filter: Option<&str>, mode: &str) -> String {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]);
        let off = [to[0] - lo[0], to[1] - lo[1], to[2] - lo[2]];
        let dhi = [hi[0] + off[0], hi[1] + off[1], hi[2] + off[2]];
        if mode != "force" && (0..3).all(|k| to[k] <= hi[k] && lo[k] <= dhi[k]) { return "The source and destination areas cannot overlap".into(); }
        let vol = (0..3).map(|k| (hi[k] - lo[k] + 1) as i64).product::<i64>();
        if vol > 32768 { return format!("Too many blocks in the specified area (maximum 32768, specified {})", vol); }
        if !self.loaded(lo, hi) || !self.loaded(to, dhi) { return "That position is not loaded".into(); }
        type Info = ([i32; 3], u16, Option<Vec<super::items::Slot>>);
        let (mut full, mut with_be, mut rest): (Vec<Info>, Vec<Info>, Vec<Info>) = (vec![], vec![], vec![]);
        let mut sources: std::collections::VecDeque<[i32; 3]> = Default::default();
        for z in lo[2]..=hi[2] { for y in lo[1]..=hi[1] { for x in lo[0]..=hi[0] {
            let st = self.s.blk(x, y, z).unwrap_or(self.d.air);
            let pass = match mask { "masked" => !self.d.block(st).name.ends_with("air"), "filtered" => filter.map_or(true, |f| self.matches(x, y, z, f)), _ => true };
            if !pass { continue; }
            let dest = [x + off[0], y + off[1], z + off[2]];
            if self.d.fact(st).be { with_be.push((dest, st, self.bes.get(&[x, y, z]).cloned())); sources.push_back([x, y, z]); }
            else if !self.full_block(st) { rest.push((dest, st, None)); sources.push_front([x, y, z]); }
            else { full.push((dest, st, None)); sources.push_back([x, y, z]); }
        } } }
        if mode == "move" {
            let barrier = self.d.bid("barrier");
            for &p in &sources { self.drop_be(p); redstone::level_set(&mut self.s, p, barrier, 2); }
            for &p in &sources { redstone::level_set(&mut self.s, p, self.d.air, 3); }
        }
        let all: Vec<Info> = full.into_iter().chain(with_be.iter().cloned()).chain(rest).collect();
        let barrier = self.d.bid("barrier");
        for (p, _, _) in all.iter().rev() { self.drop_be(*p); redstone::level_set(&mut self.s, *p, barrier, 2); }
        let mut n = 0;
        for (p, st, _) in &all { if redstone::level_set(&mut self.s, *p, *st, 2) { n += 1; } }
        for (p, st, be) in &with_be {
            if let Some(v) = be { self.bes.insert(*p, v.clone()); self.be_dirty = true; self.container_touched(*p); }
            redstone::level_set(&mut self.s, *p, *st, 2);
        }
        for (p, _, _) in all.iter().rev() { redstone::update_neighbors(&mut self.s, *p); }
        redstone::copy_block_ticks(&mut self.s, lo, hi, off);
        if n == 0 { "No blocks were cloned".into() } else { format!("Successfully cloned {} block(s)", n) }
    }
    /// BlockState.isSolidRender || isCollisionShapeFullBlock (CloneCommands' first list): a full collision cube, or a full outline that takes
    /// all light (an opaque full-looking block such as soul sand or mud); the tables carry no occlusion shapes.
    fn full_block(&self, st: u16) -> bool {
        let cube = |i: u16| i != crate::data::NO_SHAPE && self.d.shapes.get(i as usize).map_or(false, |v| v.len() == 1 && v[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let b = self.d.block(st);
        cube(b.coll) || (cube(b.aim) && self.d.fact(st).light_block == 15)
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

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    fn tick(s: &mut super::Server, n: i64) { q(s, &format!(r#"{{"op":"tick","n":{}}}"#, n)); }
    fn passed(s: &mut super::Server, test: &str) -> bool { cmd(s, &format!("execute if block {}", test)) == "Test passed" }
    /// /setblock writes the state it is given (no getStateForPlacement, no setPlacedBy: a lit lamp without power and a powered repeater without
    /// input stay as written), only updateFromNeighbourShapes (a wire connects to the block beside it) and onPlace run (the wire's power; an
    /// unlit torch's onPlace updates the neighbours of its neighbours, itself among them, so it lights; a piston's onPlace checks its power, so
    /// an extended one without power retracts); the neighbours get blockUpdated afterwards.
    #[test]
    fn setblock_writes_the_state_as_given() {
        let mut s = world();
        cmd(&mut s, "setblock -3 64 -3 minecraft:redstone_torch[lit=false]");
        cmd(&mut s, "setblock -3 64 5 minecraft:redstone_lamp[lit=true]");
        cmd(&mut s, "setblock 3 64 -4 minecraft:repeater[facing=west,powered=true]");
        cmd(&mut s, "setblock 6 64 4 minecraft:piston[facing=up,extended=true]");
        cmd(&mut s, "setblock 6 64 0 minecraft:redstone_block");
        assert_eq!(cmd(&mut s, "setblock 7 64 0 minecraft:redstone_wire"), "Changed the block at 7, 64, 0");
        tick(&mut s, 10);
        assert!(passed(&mut s, "-3 64 -3 minecraft:redstone_torch[lit=true]"));
        assert!(passed(&mut s, "-3 64 5 minecraft:redstone_lamp[lit=true]"));
        assert!(passed(&mut s, "3 64 -4 minecraft:repeater[powered=true]"));
        assert!(passed(&mut s, "6 64 4 minecraft:piston[extended=false]"), "PistonBaseBlock.onPlace: checkIfExtend retracts it");
        assert!(passed(&mut s, "7 64 0 minecraft:redstone_wire[west=side,east=side,power=15]"));
        assert_eq!(cmd(&mut s, "setblock 6 64 0 minecraft:redstone_block"), "Could not set the block");
    }
    /// /fill places in BlockPos.betweenClosed order (x fastest, then y, then z), every cell before any neighbour update.
    #[test]
    fn fill_goes_x_first_then_y_then_z() {
        let mut s = world();
        q(&mut s, r#"{"op":"tick"}"#);
        s.s.journal = Some(vec![]);
        assert_eq!(cmd(&mut s, "fill 0 64 3 1 65 4 minecraft:stone"), "Successfully filled 8 block(s)");
        let order: Vec<(i32, i32, i32)> = s.s.journal.clone().unwrap_or_default().into_iter().map(|e| e.0).collect();
        assert_eq!(order, vec![(0, 64, 3), (1, 64, 3), (0, 65, 3), (1, 65, 3), (0, 64, 4), (1, 64, 4), (0, 65, 4), (1, 65, 4)]);
        assert_eq!(cmd(&mut s, "fill 0 64 3 1 65 4 minecraft:stone"), "No blocks were filled");
        assert_eq!(cmd(&mut s, "fill 0 64 3 1 64 3 minecraft:dirt keep"), "No blocks were filled");
    }
    /// /clone copies the block entity's contents and the waiting block ticks of the source box (LevelTicks.copyAreaFrom): a repeater whose
    /// tick is pending is cloned with it, so the copy, which has no input, still pulses once.
    #[test]
    fn clone_copies_contents_and_waiting_ticks() {
        let mut s = world();
        cmd(&mut s, "setblock 0 64 6 minecraft:repeater[facing=west]");
        cmd(&mut s, "setblock 3 64 6 minecraft:chest");
        cmd(&mut s, "item replace block 3 64 6 container.3 with minecraft:torch 7");
        cmd(&mut s, "setblock -1 64 6 minecraft:redstone_block");               // the repeater's tick, due in 2
        assert_eq!(cmd(&mut s, "clone 0 64 6 3 64 6 0 64 9"), "Successfully cloned 4 block(s)");
        assert_eq!(s.bes.get(&[3, 64, 9]).and_then(|v| v[3].clone()).map(|i| (i.id, i.n)), Some(("torch".to_string(), 7)));
        assert!(passed(&mut s, "0 64 9 minecraft:repeater[powered=false]"));
        tick(&mut s, 2);
        assert!(passed(&mut s, "0 64 9 minecraft:repeater[powered=true]"), "the copied tick ran");
        assert_eq!(cmd(&mut s, "clone 0 64 6 3 64 6 1 64 6"), "The source and destination areas cannot overlap");
        assert_eq!(cmd(&mut s, "clone 0 64 6 3 64 6 0 64 12 replace move"), "Successfully cloned 4 block(s)");
        assert_eq!((s.name_at([3, 64, 6]), s.name_at([3, 64, 12])), ("air".to_string(), "chest".to_string()));
    }
    /// A dropper fires in its own block tick (DispenserBlock.tick -> dispenseFrom): within a request of several ticks the item comes out on
    /// the fourth and is ticked in that tick's entity phase; the chest it fills tells its comparator at once (setChanged), whose output follows
    /// two ticks later, all inside the same request.
    #[test]
    fn droppers_and_comparators_act_inside_the_tick() {
        for (n, power) in [(5, "0"), (6, "1")] {
            let mut s = world();
            cmd(&mut s, "setblock 3 64 3 minecraft:dropper[facing=east]");
            cmd(&mut s, "setblock 4 64 3 minecraft:chest");
            cmd(&mut s, "setblock 5 64 3 minecraft:comparator[facing=west]");
            cmd(&mut s, "setblock 6 64 3 minecraft:redstone_wire");
            cmd(&mut s, "item replace block 3 64 3 container.0 with minecraft:cobblestone 3");
            tick(&mut s, 1);
            cmd(&mut s, "setblock 3 64 2 minecraft:redstone_block");
            tick(&mut s, n);
            assert_eq!(s.bes.get(&[4, 64, 3]).and_then(|v| v[0].clone()).map(|i| i.n), Some(1), "n {}", n);
            assert!(passed(&mut s, &format!("6 64 3 minecraft:redstone_wire[power={}]", power)), "n {}", n);
        }
        let mut s = world();
        cmd(&mut s, "setblock 3 64 3 minecraft:dropper[facing=up]");
        cmd(&mut s, "item replace block 3 64 3 container.0 with minecraft:cobblestone 3");
        cmd(&mut s, "setblock 3 64 2 minecraft:redstone_block");
        tick(&mut s, 6);
        let e = s.s.fl.items.first().cloned().expect("thrown");
        assert_eq!(e.ticks, 3, "spawned in tick 4, ticked in 4, 5 and 6");
    }
}
