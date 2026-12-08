//! SpreadPlayersCommand of vanilla 1.21.1 (unit fid, TASK-20261208-094, docs/proposed/sim-real/unit-fid.md, D2):
//! `spreadplayers <center> <spreadDistance> <maxRange> [under <maxHeight>] <respectTeams> <targets>`.
//!
//! The centre is a Vec2Argument with centerCorrect (an absolute integer gets +0.5) held as floats; the area is centre +- maxRange computed
//! in float. createInitialPositions draws every position with Mth.nextDouble over the area; spreadPositions moves positions closer than
//! spreadDistance apart, clamps them to the area and, once none moved, re-randomizes each position that is not safe (Position.isSafe: the
//! block under getSpawnY is below maxHeight, not a liquid (water, lava, bubble column) and not fire); after 10000 rounds without a stable
//! safe set the command fails ("Could not spread ..."). setPlayerPositions teleports each entity (respectTeams: one position per team) to
//! the floor of its position + 0.5 and getSpawnY: the first non-air block under two air blocks, scanning down from maxHeight + 1.
//!
//! The random: vanilla draws from `RandomSource.create()`, a NEW LegacyRandomSource seeded from RandomSupport.generateUniqueSeed (the
//! wall clock's nanoTime): unseedable, and NOT the level random (Level.random is untouched, so no later draw of the level moves). The
//! simulated server must not read wall time: it seeds the same LegacyRandomSource algorithm from the world seed, the game time and the
//! centre, so a run is reproducible and the outcome has vanilla's distribution. The differential scenarios use geometry whose outcome
//! does not depend on the draws (one safe cell in range; no safe cell at all).
//! Teams are not modelled: every entity's team is null, so respectTeams=true gives one position for all of them.
use super::commands::Ctx;
use super::selector::Ent;
use super::Server;
use crate::jrand::JRandom;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos { pub x: f64, pub z: f64 }

impl Pos {
    fn dist(&self, o: &Pos) -> f64 { let (d, e) = (self.x - o.x, self.z - o.z); (d * d + e * e).sqrt() }
    fn len(&self) -> f64 { (self.x * self.x + self.z * self.z).sqrt() }
    fn clamp(&mut self, d: f64, e: f64, f: f64, g: f64) -> bool {
        let mut moved = false;
        if self.x < d { self.x = d; moved = true; } else if self.x > f { self.x = f; moved = true; }
        if self.z < e { self.z = e; moved = true; } else if self.z > g { self.z = g; moved = true; }
        moved
    }
    fn randomize(&mut self, r: &mut JRandom, d: f64, e: f64, f: f64, g: f64) { self.x = next_double(r, d, f); self.z = next_double(r, e, g); }
}

/// Mth.nextDouble(random, a, b).
fn next_double(r: &mut JRandom, a: f64, b: f64) -> f64 { if a >= b { a } else { r.next_double() * (b - a) + a } }

/// Java's Float.toString for the replies' centre (100.5 -> "100.5", 100 -> "100.0").
fn jfloat(v: f32) -> String { if v.fract() == 0.0 && v.abs() < 1e7 { format!("{:.1}", v) } else { format!("{}", v) } }

/// WorldCoordinate.parseDouble(reader, centerCorrect=true) of one Vec2 component: `~` relative to the source, an absolute value without
/// a '.' gets +0.5.
fn vec2_coord(s: &str, base: f64) -> Option<f64> {
    if let Some(r) = s.strip_prefix('~') { return Some(base + if r.is_empty() { 0.0 } else { r.parse::<f64>().ok()? }); }
    if s.starts_with('^') { return None; }
    let v = s.parse::<f64>().ok()?;
    Some(if s.contains('.') { v } else { v + 0.5 })
}

impl Server {
    fn spread_air(&self, x: i32, y: i32, z: i32) -> bool { self.s.blk(x, y, z).map_or(true, |b| matches!(self.d.block(b).name.as_str(), "air" | "cave_air" | "void_air")) }
    /// The chunk of a column, made when missing (ServerLevel.getBlockState loads or generates it at once).
    fn spread_load(&mut self, x: i32, z: i32) {
        if self.s.blk(x, 0, z).is_none() && self.wgen.is_some() { self.gen_chunks(&[(x >> 4, z >> 4)]); }
    }
    /// Position.getSpawnY(level, maxHeight).
    pub fn spread_spawn_y(&mut self, p: Pos, i: i32) -> i32 {
        let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
        self.spread_load(x, z);
        let mut y = i + 1;
        let mut a = self.spread_air(x, y, z);
        y -= 1;
        let mut b = self.spread_air(x, y, z);
        while y > crate::tile::MINY {
            y -= 1;
            let c = self.spread_air(x, y, z);
            if !c && b && a { return y + 1; }
            a = b; b = c;
        }
        i + 1
    }
    /// Position.isSafe(level, maxHeight).
    pub fn spread_safe(&mut self, p: Pos, i: i32) -> bool {
        let y = self.spread_spawn_y(p, i) - 1;
        let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
        let n = self.s.blk(x, y, z).map_or("air", |b| self.d.block(b).name.as_str());
        y < i && !matches!(n, "water" | "lava" | "bubble_column") && !matches!(n, "fire" | "soul_fire")
    }
    /// SpreadPlayersCommand.spreadPositions: Ok(min distance) or Err(min distance) after 10000 rounds.
    #[allow(clippy::too_many_arguments)]
    pub fn spread_positions(&mut self, spread: f64, r: &mut JRandom, d: f64, e: f64, f: f64, g: f64, i: i32, ps: &mut [Pos]) -> Result<f64, f64> {
        let mut again = true;
        let mut j = f32::MAX as f64;
        let mut k = 0;
        while k < 10000 && again {
            again = false;
            j = f32::MAX as f64;
            for l in 0..ps.len() {
                let mut m = 0;
                let mut push = Pos::default();
                for n in 0..ps.len() {
                    if l == n { continue; }
                    let o = ps[l].dist(&ps[n]);
                    j = j.min(o);
                    if o < spread { m += 1; push.x += ps[n].x - ps[l].x; push.z += ps[n].z - ps[l].z; }
                }
                if m > 0 {
                    push.x /= m as f64; push.z /= m as f64;
                    let len = push.len();
                    if len > 0.0 { push.x /= len; push.z /= len; ps[l].x -= push.x; ps[l].z -= push.z; } else { ps[l].randomize(r, d, e, f, g); }
                    again = true;
                }
                if ps[l].clamp(d, e, f, g) { again = true; }
            }
            if !again {
                for q in ps.iter_mut() {
                    if !self.spread_safe(*q, i) { q.randomize(r, d, e, f, g); again = true; }
                }
            }
            k += 1;
        }
        if j == f32::MAX as f64 { j = 0.0; }
        if k >= 10000 { Err(j) } else { Ok(j) }
    }

    /// The command (module doc).
    pub fn spreadplayers(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        let (Some(cx), Some(cz)) = (vec2_coord(a(1), ctx.pos[0]), vec2_coord(a(2), ctx.pos[2])) else { return "Expected double".into() };
        let (vx, vz) = (cx as f32, cz as f32);
        let Ok(spread) = a(3).parse::<f32>() else { return "Expected float".into() };
        let Ok(range) = a(4).parse::<f32>() else { return "Expected float".into() };
        if spread < 0.0 { return format!("Float must not be less than 0.0, found {}", a(3)); }
        if range < 1.0 { return format!("Float must not be less than 1.0, found {}", a(4)); }
        let (max_h, teams_at) = if a(5) == "under" { match a(6).parse::<i32>() { Ok(h) => (h, 7), Err(_) => return "Expected integer".into() } } else { (crate::tile::MINY + crate::tile::HEIGHT, 5) };
        let teams = match a(teams_at) { "true" => true, "false" => false, _ => return "Expected bool".into() };
        let sel = w.get(teams_at + 1..).map(|v| v.join(" ")).unwrap_or_default();
        let min_h = crate::tile::MINY;
        if max_h < min_h { return format!("Invalid maxHeight {}; expected higher than world minimum {}", max_h, min_h); }
        let ents = self.entities(&sel, ctx);
        if ents.is_empty() { return "No entity was found".into(); }
        // RandomSource.create(): see the module doc (no wall time here)
        let seed = self.saved.seqs.world_seed ^ self.s.tick.wrapping_mul(0x5DEE_CE66D) ^ ((vx.to_bits() as i64) << 32 | vz.to_bits() as i64);
        let mut r = JRandom::new(seed);
        let (d, e, f, g) = ((vx - range) as f64, (vz - range) as f64, (vx + range) as f64, (vz + range) as f64);
        let n = if teams { 1 } else { ents.len() };
        let mut ps: Vec<Pos> = (0..n).map(|_| { let mut p = Pos::default(); p.randomize(&mut r, d, e, f, g); p }).collect();
        match self.spread_positions(spread as f64, &mut r, d, e, f, g, max_h, &mut ps) {
            Err(j) => format!("Could not spread {} {} around {}, {} (too many entities for space - try using spread of at most {:.2})",
                ps.len(), if teams { "team(s)" } else { "entity/entities" }, jfloat(vx), jfloat(vz), j),
            Ok(_) => {
                // setPlayerPositions
                let mut sum = 0.0;
                for (k, &ent) in ents.iter().enumerate() {
                    let ix = if teams { 0 } else { k };
                    let p = ps[ix];
                    let y = self.spread_spawn_y(p, max_h) as f64;
                    let (x, z) = (p.x.floor() + 0.5, p.z.floor() + 0.5);
                    match ent {
                        Ent::P(pi) => self.teleport(pi, x, y, z, None, None),
                        Ent::M(id) => self.mob_move_to(id, [x, y, z]),
                    }
                    let mut near = f64::MAX;
                    for (q, o) in ps.iter().enumerate() { if q != ix { near = near.min(p.dist(o)); } }
                    sum += near;
                }
                let avg = if ents.len() < 2 { 0.0 } else { sum / ents.len() as f64 };
                format!("Spread {} {} around {}, {} with an average distance of {:.2} blocks apart", ps.len(), if teams { "team(s)" } else { "player(s)" }, jfloat(vx), jfloat(vz), avg)
            }
        }
    }
}
