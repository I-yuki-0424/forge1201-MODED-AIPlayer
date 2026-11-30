//! The world commands of the test harness: setblock, fill, clone, execute if|unless block(s).
use super::Server;

impl Server {
    pub fn parse_state(&self, spec: &str) -> Option<u16> {
        let spec = spec.trim_start_matches("minecraft:");
        let (name, props) = match spec.find('[') { Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')), None => (spec, "") };
        let def = self.d.bid(name);
        if def == self.d.unknown { return None; }
        let mut kv = self.d.props_of_state(def);
        for pair in props.split(',').filter(|s| !s.is_empty()) { if let Some((k, v)) = pair.split_once('=') { if let Some(e) = kv.iter_mut().find(|e| e.0 == k) { e.1 = v.to_string(); } } }
        self.d.state_of(name, &kv).or(Some(def))
    }
    pub fn matches(&self, x: i32, y: i32, z: i32, spec: &str) -> bool {
        let have = self.s.blk(x, y, z).unwrap_or(0);
        let spec = spec.trim_start_matches("minecraft:");
        let (name, props) = match spec.find('[') { Some(i) => (&spec[..i], spec[i + 1..].trim_end_matches(']')), None => (spec, "") };
        if self.d.block(have).name != name { return false; }
        let hp = self.d.props_of_state(have);
        props.split(',').filter(|s| !s.is_empty()).all(|pair| pair.split_once('=').map_or(true, |(k, v)| hp.iter().any(|e| e.0 == k && e.1 == v)))
    }
    fn coord(tok: &str) -> Option<i32> { tok.trim_start_matches('~').parse::<f64>().ok().map(|v| v.floor() as i32) }
    /// The world commands of the harness. Returns (handled, output).
    pub fn command(&mut self, line: &str) -> (bool, String) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let c = |i: usize| w.get(i).and_then(|t| Server::coord(t));
        match w.first().copied() {
            Some("setblock") => {
                let (x, y, z) = match (c(1), c(2), c(3)) { (Some(a), Some(b), Some(cc)) => (a, b, cc), _ => return (true, "bad coordinates".into()) };
                match w.get(4).and_then(|s| self.parse_state(s)) { Some(st) => { if self.s.blk(x, y, z).is_none() { return (true, "That position is not loaded".into()); } self.s.set(x, y, z, st); (true, "Changed the block".into()) } None => (true, "Unknown block".into()) }
            }
            Some("fill") => {
                let v: Vec<Option<i32>> = (1..7).map(c).collect();
                if v.iter().any(|x| x.is_none()) { return (true, "bad coordinates".into()); }
                let v: Vec<i32> = v.into_iter().map(|x| x.unwrap()).collect();
                let st = match w.get(7).and_then(|s| self.parse_state(s)) { Some(s) => s, None => return (true, "Unknown block".into()) };
                let mode = w.get(8).copied().unwrap_or("replace");
                let mut n = 0;
                for x in v[0].min(v[3])..=v[0].max(v[3]) { for y in v[1].min(v[4])..=v[1].max(v[4]) { for z in v[2].min(v[5])..=v[2].max(v[5]) {
                    let cur = match self.s.blk(x, y, z) { Some(b) => b, None => continue };
                    if mode == "keep" && !self.s.is_air(x, y, z) { continue; }
                    if mode == "replace" && w.len() > 9 { if let Some(f) = w.get(9) { if !self.matches(x, y, z, f) { continue; } } }
                    if cur != st { self.s.set(x, y, z, st); n += 1; }
                } } }
                (true, format!("Successfully filled {} block(s)", n))
            }
            Some("clone") => {
                let v: Vec<Option<i32>> = (1..10).map(c).collect();
                if v.iter().any(|x| x.is_none()) { return (true, "bad coordinates".into()); }
                let v: Vec<i32> = v.into_iter().map(|x| x.unwrap()).collect();
                let (x0, y0, z0, x1, y1, z1) = (v[0].min(v[3]), v[1].min(v[4]), v[2].min(v[5]), v[0].max(v[3]), v[1].max(v[4]), v[2].max(v[5]));
                let mut cells = vec![];
                for x in x0..=x1 { for y in y0..=y1 { for z in z0..=z1 { cells.push(([x - x0 + v[6], y - y0 + v[7], z - z0 + v[8]], self.s.blk(x, y, z).unwrap_or(0))); } } }
                let n = cells.len();
                for (p, b) in cells { self.s.set(p[0], p[1], p[2], b); }
                (true, format!("Successfully cloned {} block(s)", n))
            }
            Some("execute") => {
                // execute [in <dim>] (if|unless) block x y z <state> | (if|unless) blocks x0 y0 z0 x1 y1 z1 dx dy dz (all|masked) [run ...]: only the test forms
                let mut i = 1;
                if w.get(1) == Some(&"in") { i = 3; }
                if w.get(i) == Some(&"positioned") { return (false, String::new()); }
                let neg = match w.get(i) { Some(&"if") => false, Some(&"unless") => true, _ => return (false, String::new()) };
                let ok = match w.get(i + 1) {
                    Some(&"block") => { let (x, y, z) = (c(i + 2), c(i + 3), c(i + 4)); match (x, y, z, w.get(i + 5)) { (Some(x), Some(y), Some(z), Some(s)) => self.matches(x, y, z, s), _ => false } }
                    Some(&"blocks") => {
                        let v: Vec<Option<i32>> = (i + 2..i + 11).map(c).collect();
                        if v.iter().any(|x| x.is_none()) { return (true, "bad coordinates".into()); }
                        let v: Vec<i32> = v.into_iter().map(|x| x.unwrap()).collect();
                        let masked = w.get(i + 11) == Some(&"masked");
                        let (x0, y0, z0, x1, y1, z1) = (v[0].min(v[3]), v[1].min(v[4]), v[2].min(v[5]), v[0].max(v[3]), v[1].max(v[4]), v[2].max(v[5]));
                        let mut same = true;
                        'o: for x in x0..=x1 { for y in y0..=y1 { for z in z0..=z1 {
                            let a = self.s.blk(x, y, z).unwrap_or(0);
                            if masked && self.d.block(a).name == "air" { continue; }
                            if a != self.s.blk(x - x0 + v[6], y - y0 + v[7], z - z0 + v[8]).unwrap_or(0) { same = false; break 'o; }
                        } } }
                        same
                    }
                    _ => return (false, String::new()),
                };
                let pass = ok != neg;
                (true, if pass { "Test passed".into() } else { "Test failed".into() })
            }
            _ => (false, String::new()),
        }
    }
}
