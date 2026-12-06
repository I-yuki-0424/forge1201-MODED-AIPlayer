//! The commands the harnesses, the work service and the judges send over RCON, answered with vanilla 1.21.1's words where they parse them
//! (`Found N matching`, `has the following ... data:`, `Test passed`, `has N [obj]`, `The difficulty is`, `There are N of a max of`). A command
//! the server does not model answers "Unknown or incomplete command" (a harness's `must` then fails loudly instead of trusting a no-op).
use super::containers::{container_of, is_shulker, Kind};
use super::items::{bare, parse_snbt, Item, Nbt, Slot};
use super::players::Player;
use super::world::coord;
use super::{Server, DIFFICULTIES};
use crate::json::J;

/// The command source: position (execute positioned / at) and the executing player (execute as).
#[derive(Clone, Copy)]
pub struct Ctx { pub pos: [f64; 3], pub who: Option<usize> }

/// The centre and radius of an item selector `@e[type=item,x=..,y=..,z=..,distance=..R]` (None: no distance limit).
pub fn item_sel(sel: &str, pos: [f64; 3]) -> ([f64; 3], Option<f64>) {
    let mut at = pos; let mut r = None;
    let inner = sel.split_once('[').map_or("", |x| x.1).trim_end_matches(']');
    for kv in inner.split(',') {
        let Some((k, v)) = kv.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() { "x" => at[0] = v.parse().unwrap_or(at[0]), "y" => at[1] = v.parse().unwrap_or(at[1]), "z" => at[2] = v.parse().unwrap_or(at[2]),
            "distance" => r = v.rsplit("..").next().and_then(|x| x.parse().ok()), _ => {} }
    }
    (at, r)
}
/// Arguments split on spaces outside brackets and quotes (an SNBT or a JSON text stays one argument).
pub fn split(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth, mut q) = (vec![], String::new(), 0i32, None::<char>);
    for ch in line.chars() {
        match q {
            Some(c) => { if ch == c { q = None; } cur.push(ch); continue; }
            None => {}
        }
        match ch {
            '"' | '\'' => { q = Some(ch); cur.push(ch); }
            '{' | '[' | '(' => { depth += 1; cur.push(ch); }
            '}' | ']' | ')' => { depth -= 1; cur.push(ch); }
            c if c.is_whitespace() && depth <= 0 => { if !cur.is_empty() { out.push(std::mem::take(&mut cur)); } }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}
/// Java's Double.toString for the values the game prints (64.0, 1.5).
pub fn jd(x: f64) -> String { if x.fract() == 0.0 && x.abs() < 1e7 { format!("{:.1}", x) } else { format!("{}", x) } }
/// The English name of an item (its id in title case: what `give` and `loot` print in brackets).
fn display(id: &str) -> String { bare(id).split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ") }
const UNKNOWN: &str = "Unknown or incomplete command, see below for error";

enum Target { Block([i32; 3]), Ent(usize) }

impl Server {
    pub fn command(&mut self, line: &str) -> String {
        // every level's players and `execute in` (dims.rs)
        if let Some(o) = self.dims_command(line) { return o; }
        let ctx = Ctx { pos: self.world_spawn(), who: None };
        let w = split(line.trim().trim_start_matches('/'));
        self.run_cmd(&w, ctx)
    }
    /// EntitySelector: a name, @a / @e (every player; `type=item` none: item entities are not modelled), @p (nearest), @s (the source).
    fn targets(&self, sel: &str, ctx: Ctx) -> Vec<usize> {
        if let Some(rest) = sel.strip_prefix('@') {
            if rest.contains("type=") && !rest.contains("type=player") && !rest.contains("type=minecraft:player") { return vec![]; }
            return match rest.chars().next() {
                Some('a') | Some('e') => (0..self.players.len()).collect(),
                Some('s') => ctx.who.into_iter().collect(),
                Some('p') | Some('r') => {
                    let d = |p: &Player| (0..3).map(|k| (p.pos[k] - ctx.pos[k]).powi(2)).sum::<f64>();
                    (0..self.players.len()).min_by(|&a, &b| d(&self.players[a]).partial_cmp(&d(&self.players[b])).unwrap_or(std::cmp::Ordering::Equal)).into_iter().collect()
                }
                _ => vec![],
            };
        }
        self.pidx(sel).into_iter().collect()
    }
    fn cell(&self, w: &[String], i: usize, ctx: Ctx) -> Option<[i32; 3]> {
        Some([coord(w.get(i)?, ctx.pos[0])?.floor() as i32, coord(w.get(i + 1)?, ctx.pos[1])?.floor() as i32, coord(w.get(i + 2)?, ctx.pos[2])?.floor() as i32])
    }
    fn run_cmd(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        let none = |s: &str| format!("No player was found{}", if s.is_empty() { "" } else { "" });
        match a(0) {
            "setblock" => match self.cell(w, 1, ctx) { Some(c) => self.setblock(c, a(4), a(5)), None => "Expected integer".into() },
            "fill" => match (self.cell(w, 1, ctx), self.cell(w, 4, ctx)) { (Some(p), Some(q)) => { let f = w.get(9).map(|s| s.as_str()); self.fill(p, q, a(7), if a(8).is_empty() { "replace" } else { a(8) }, f) } _ => "Expected integer".into() },
            // clone <from> <to> <dest> [replace|masked|filtered <filter>] [force|move|normal]
            "clone" => match (self.cell(w, 1, ctx), self.cell(w, 4, ctx), self.cell(w, 7, ctx)) {
                (Some(p), Some(q), Some(t)) => {
                    let mask = if a(10).is_empty() { "replace" } else { a(10) };
                    let (filter, mode) = if mask == "filtered" { (w.get(11).map(|s| s.as_str()), a(12)) } else { (None, a(11)) };
                    self.clone_blocks(p, q, t, mask, filter, if mode.is_empty() { "normal" } else { mode })
                }
                _ => "Expected integer".into(),
            },
            "execute" => self.execute(w, ctx),
            "seed" => format!("Seed: [{}]", self.seed),
            "list" => { let n: Vec<String> = self.players.iter().map(|p| p.name.clone()).collect(); format!("There are {} of a max of 20 players online: {}", n.len(), n.join(", ")) }
            "say" | "tellraw" | "tell" | "msg" | "w" | "me" | "title" | "playsound" | "particle" | "bossbar" | "attribute" | "xp" | "experience" | "advancement" | "recipe" | "stopsound" => String::new(),
            "difficulty" => {
                let cap = |s: &str| { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) };
                if a(1).is_empty() { return format!("The difficulty is {}", cap(DIFFICULTIES[self.difficulty])); }
                let Some(k) = DIFFICULTIES.iter().position(|d| *d == a(1)) else { return "Incorrect argument for command".into() };
                if k == self.difficulty { return format!("The difficulty did not change; it already is set to {}", cap(a(1))); }
                self.difficulty = k;
                for pi in 0..self.players.len() { self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(k as f64)), ("difficultyLocked", J::Bool(false))])); }
                format!("The difficulty has been set to {}", cap(a(1)))
            }
            "gamerule" => {
                let Some(v) = self.rules.get(a(1)).cloned() else { return "Incorrect argument for command".into() };
                if a(2).is_empty() { return format!("Gamerule {} is currently set to: {}", a(1), v); }
                self.rules.insert(a(1).to_string(), a(2).to_string());
                if a(1) == "doDaylightCycle" { self.daylight = a(2) == "true"; }
                format!("Gamerule {} is now set to: {}", a(1), a(2))
            }
            "time" => {
                let n = match a(2) { "day" => 1000, "noon" => 6000, "night" => 13000, "midnight" => 18000, s => s.trim_end_matches('t').parse::<i64>().unwrap_or(0) };
                match a(1) {
                    "set" => { self.day = n; format!("Set the time to {}", n) }
                    "add" => { self.day += n; format!("Set the time to {}", self.day.rem_euclid(24000)) }
                    "query" => format!("The time is {}", match a(2) { "gametime" => self.s.tick, "day" => self.day / 24000, _ => self.day.rem_euclid(24000) }),
                    _ => UNKNOWN.into(),
                }
            }
            "weather" => self.weather_command(a(1), a(2)),
            "tick" => match a(1) {
                "freeze" => { self.frozen = true; "The game has been frozen".into() }
                "unfreeze" => { self.frozen = false; "The game is running normally".into() }
                "query" => if self.frozen { "The game is frozen".into() } else { "The game is running normally".into() },
                "rate" => format!("Set the target tick rate to {}", a(2)),
                _ => String::new(),
            },
            "forceload" => {
                let (x0, z0) = (coord(a(2), ctx.pos[0]).unwrap_or(0.0).floor() as i32 >> 4, coord(a(3), ctx.pos[2]).unwrap_or(0.0).floor() as i32 >> 4);
                let (x1, z1) = if w.len() >= 6 { (coord(a(4), ctx.pos[0]).unwrap_or(0.0).floor() as i32 >> 4, coord(a(5), ctx.pos[2]).unwrap_or(0.0).floor() as i32 >> 4) } else { (x0, z0) };
                match a(1) {
                    "add" => { let mut n = 0; for x in x0.min(x1)..=x0.max(x1) { for z in z0.min(z1)..=z0.max(z1) { if self.forced.insert((x, z)) { n += 1; } } } if n == 0 { "No chunks were marked for force loading".into() } else { format!("Marked {} chunk(s) in minecraft:overworld to be force loaded", n) } }
                    "remove" if a(2) == "all" => { self.forced.clear(); "Unmarked all force loaded chunks in minecraft:overworld".into() }
                    "remove" => { let mut n = 0; for x in x0.min(x1)..=x0.max(x1) { for z in z0.min(z1)..=z0.max(z1) { if self.forced.remove(&(x, z)) { n += 1; } } } if n == 0 { "No chunks were removed from force loading".into() } else { format!("Unmarked {} chunk(s) in minecraft:overworld for force loading", n) } }
                    _ => format!("There are {} force loaded chunks in minecraft:overworld", self.forced.len()),
                }
            }
            "gamemode" => {
                let Some(g) = ["survival", "creative", "adventure", "spectator"].iter().position(|m| *m == a(1)) else { return "Incorrect argument for command".into() };
                let ts = if a(2).is_empty() { ctx.who.into_iter().collect() } else { self.targets(a(2), ctx) };
                if ts.is_empty() { return none(a(2)); }
                let mut said = vec![];
                for t in ts {
                    if self.players[t].gm == g as u8 { continue; }
                    self.players[t].gm = g as u8;
                    self.send(t, "game_state_change", J::o(vec![("reason", J::st("change_game_mode")), ("gameMode", J::n(g as f64))]));
                    // Abilities: invulnerable 1, flying 2, mayfly 4, instabuild 8
                    let flags = match g { 1 => 13, 3 => 7, _ => 0 };
                    self.send(t, "abilities", J::o(vec![("flags", J::n(flags)), ("flyingSpeed", J::n(0.05)), ("walkingSpeed", J::n(0.1))]));
                    said.push(format!("Set {}'s game mode to {} Mode", self.players[t].name, ["Survival", "Creative", "Adventure", "Spectator"][g]));
                }
                said.join("\n")
            }
            // EffectCommands (effect.rs): the players of the selector and, for @e, the mobs of its type
            "effect" => {
                let sel = if a(2).is_empty() { "@s" } else { a(2) };
                let ts: Vec<usize> = if a(2).is_empty() { ctx.who.into_iter().collect() } else { self.targets(sel, ctx) };
                let mob_type = sel.split("type=").nth(1).map(|r| r.split(|c| c == ',' || c == ']').next().unwrap_or("").trim_start_matches("minecraft:").to_string());
                let mobs: Vec<i32> = if sel.starts_with("@e") { self.ents.live().filter(|m| mob_type.as_deref().map_or(true, |t| t == m.kind.name())).map(|m| m.id).collect() } else { vec![] };
                if ts.is_empty() && mobs.is_empty() { return if sel.starts_with("@e") { "No entity was found".into() } else { none(sel) }; }
                self.effect_cmd(a(1), &ts, &mobs, w.get(3..).unwrap_or(&[]))
            }
            "tag" => {
                let ts = self.targets(a(1), ctx);
                if ts.is_empty() { return "No entity was found".into(); }
                let n = self.players[ts[0]].name.clone();
                match a(2) {
                    "add" => { self.entity_tags.insert((n.clone(), a(3).to_string())); format!("Added tag '{}' to {}", a(3), n) }
                    "remove" => { self.entity_tags.remove(&(n.clone(), a(3).to_string())); format!("Removed tag '{}' from {}", a(3), n) }
                    _ => { let l: Vec<String> = self.entity_tags.iter().filter(|t| t.0 == n).map(|t| t.1.clone()).collect(); format!("{} has {} tags: {}", n, l.len(), l.join(", ")) }
                }
            }
            "scoreboard" => self.scoreboard(w, ctx),
            "give" => {
                let ts = self.targets(a(1), ctx);
                if ts.is_empty() { return none(a(1)); }
                let Some(proto) = Item::parse(a(2), 1, &self.d) else { return format!("Unknown item '{}'", a(2)) };
                let count: u32 = if a(3).is_empty() { 1 } else { match a(3).parse() { Ok(n) => n, Err(_) => return "Invalid integer".into() } };
                let d = self.d.clone();
                let max = proto.max(&d);
                for &t in &ts {
                    let mut left = count;
                    while left > 0 { let k = left.min(max); left -= k; if let Some(rest) = self.players[t].add(proto.with(k), &d) { self.give_rest(t, rest); } }
                }
                if ts.len() == 1 { format!("Gave {} [{}] to {}", count, display(&proto.id), self.players[ts[0]].name) } else { format!("Gave {} [{}] to {} players", count, display(&proto.id), ts.len()) }
            }
            "clear" => {
                let ts = if a(1).is_empty() { ctx.who.into_iter().collect() } else { self.targets(a(1), ctx) };
                if ts.is_empty() { return none(a(1)); }
                let spec = a(2).split('[').next().unwrap_or("").to_string();
                let max: i64 = if a(3).is_empty() { -1 } else { a(3).parse().unwrap_or(-1) };
                let tags = self.item_tags.clone();
                let pred = move |it: &Item| -> bool {
                    if spec.is_empty() || spec == "*" { return true; }
                    match spec.strip_prefix('#') { Some(t) => tags.get(bare(t)).map_or(false, |l| l.iter().any(|n| *n == it.id)), None => bare(&spec) == it.id }
                };
                let mut out = vec![];
                for t in ts {
                    let n = self.players[t].clear(&pred, max);
                    let name = self.players[t].name.clone();
                    out.push(if n == 0 { format!("No items were found on player {}", name) } else if max == 0 { format!("Found {} matching item(s) on player {}", n, name) } else { format!("Removed {} item(s) from player {}", n, name) });
                }
                out.join("\n")
            }
            "item" => self.item_cmd(w, ctx),
            "loot" => self.loot(w, ctx),
            "data" => self.data(w, ctx),
            "spawnpoint" => {
                let ts = if a(1).is_empty() { ctx.who.into_iter().collect() } else { self.targets(a(1), ctx) };
                if ts.is_empty() { return none(a(1)); }
                let base = Ctx { pos: self.players[ts[0]].pos, ..ctx };
                let c = if w.len() >= 5 { match self.cell(w, 2, base) { Some(c) => c, None => return "Expected integer".into() } } else { let p = base.pos; [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32] };
                let ang = a(5).parse::<f64>().unwrap_or(0.0);
                for &t in &ts { self.players[t].spawn = Some((c, ang, true)); }
                format!("Set spawn point to {}, {}, {} [{}] in minecraft:overworld for {}", c[0], c[1], c[2], jd(ang), self.players[ts[0]].name)
            }
            // simulator only (no vanilla command sets them): `simstate <player> <health> <food> <saturation> [exhaustion]`, so a re-play (scripts/sim/play.js) starts each
            // command with the recorded body; a real server answers "Unknown or incomplete command" and the re-play goes on without it
            "simstate" => {
                let ts = self.targets(a(1), ctx);
                if ts.is_empty() { return none(a(1)); }
                let (hp, food, sat) = (a(2).parse::<f64>().ok(), a(3).parse::<f64>().ok(), a(4).parse::<f64>().ok());
                let (Some(hp), Some(food), Some(sat)) = (hp, food, sat) else { return "Expected a number".into() };
                for &t in &ts { let p = &mut self.players[t]; p.hp = hp.clamp(0.0, 20.0); p.food = food.clamp(0.0, 20.0) as i32; p.sat = sat.clamp(0.0, 20.0); p.exh = a(5).parse::<f64>().unwrap_or(0.0).clamp(0.0, 40.0); }
                format!("Set the state of {}", self.players[ts[0]].name)
            }
            "setworldspawn" => { let c = self.cell(w, 1, ctx).unwrap_or([0, 64, 0]); self.spawn = [c[0] as f64, c[1] as f64, c[2] as f64]; format!("Set the world spawn point to {}, {}, {} [0.0]", c[0], c[1], c[2]) }
            "kill" => {
                let sel = if a(1).is_empty() { "@s" } else { a(1) };
                if sel.contains("type=item") || sel.contains("type=minecraft:item") {
                    // EntitySelector arguments x, y, z, distance=..r around the source (the rest of the selector is not read)
                    let (at, r) = item_sel(sel, ctx.pos);
                    let n = self.kill_items(at, r);
                    return if n == 0 { "No entity was found".into() } else { format!("Killed {} entities", n) };
                }
                // the modelled mobs: @e (all of them) or type=<mob> (KillCommand -> Entity.kill: genericKill)
                let mob_type = sel.split("type=").nth(1).map(|r| r.split(|c| c == ',' || c == ']').next().unwrap_or("").trim_start_matches("minecraft:").to_string());
                let mobs: Vec<i32> = if sel.starts_with("@e") { self.ents.live().filter(|m| mob_type.as_deref().map_or(true, |t| t == m.kind.name())).map(|m| m.id).collect() } else { vec![] };
                for &id in &mobs { self.hurt_mob_id(id, f32::MAX, super::mob::Src::env("generic_kill")); }
                if mob_type.as_deref().map_or(false, |t| t != "player") { return if mobs.is_empty() { "No entity was found".into() } else if mobs.len() == 1 { "Killed 1 entity".into() } else { format!("Killed {} entities", mobs.len()) }; }
                let ts = self.targets(sel, ctx);
                if ts.is_empty() && mobs.is_empty() { return "No entity was found".into(); }
                if ts.is_empty() { return format!("Killed {} entities", mobs.len()); }
                for &t in &ts { if !self.players[t].dead { self.players[t].hp = 0.0; self.die(t); } }
                if ts.len() == 1 { format!("Killed {}", self.players[ts[0]].name) } else { format!("Killed {} entities", ts.len()) }
            }
            "tp" | "teleport" => self.tp(w, ctx),
            "spreadplayers" => {
                let (x, z) = (coord(a(1), ctx.pos[0]).unwrap_or(0.0), coord(a(2), ctx.pos[2]).unwrap_or(0.0));
                let ts = self.targets(w.last().map(|s| s.as_str()).unwrap_or(""), ctx);
                if ts.is_empty() { return "No entity was found".into(); }
                let (cx, cz) = (x.floor() as i32, z.floor() as i32);
                if self.s.blk(cx, 0, cz).is_none() { return "That position is not loaded".into(); }
                let y = self.top(cx, cz);
                for &t in &ts { self.teleport(t, cx as f64 + 0.5, y as f64, cz as f64 + 0.5, None, None); }
                format!("Spread {} player(s) around {:.2}, {:.2} with an average distance of 0.00 block(s) apart", ts.len(), x, z)
            }
            "locate" => format!("Could not find a {} of type \"{}\" within reasonable distance", a(1), a(2)),
            // SummonCommand: a modelled mob at the position (the source's by default), finalizeSpawn(COMMAND); primed TNT
            "summon" => {
                let t = a(1).trim_start_matches("minecraft:");
                let pos = if w.len() >= 5 { match (super::dt8::coord_centered(a(2), ctx.pos[0]), coord(a(3), ctx.pos[1]), super::dt8::coord_centered(a(4), ctx.pos[2])) { (Some(x), Some(y), Some(z)) => [x, y, z], _ => return "Expected integer".into() } } else { ctx.pos };
                if t == "item" { return self.summon_item(pos, a(5)); }   // unit DT7
                if t == "experience_orb" { return self.summon_orb(pos, a(5)); }   // unit DT11 (dt11.rs)
                if let Some(r) = self.summon_vehicle(t, pos) { return r; }
                // item frames, paintings, armour stands with their tag (unit DT14: hanging.rs, mob/armor_stand.rs)
                if let Some(r) = self.summon_hang(t, pos, a(5)) { return r; }
                if t == "armor_stand" { return self.summon_stand(pos, a(5)); }
                if t == "tnt" { self.prime_tnt([pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32], None, None); return "Summoned new Primed TNT".into(); }
                match super::mob::Kind::of(t) {
                    Some(k) => { super::mob::spawn::summon(self, k, pos); let n = k.name(); format!("Summoned new {}{}", n[..1].to_uppercase(), &n[1..]) }
                    None => "Unable to summon entity".into(),
                }
            }
            // saving with a save directory (save.rs); without one nothing is saved, as before
            "save-all" | "save-on" | "save-off" | "stop" if self.save.dir.is_some() => self.save_command(w),
            "reload" | "save-all" | "save-on" | "save-off" => String::new(),
            _ => UNKNOWN.into(),
        }
    }

    /// The item entities an `@e[type=item,...]` selector finds: x / y / z / distance, and nbt={Item:{id:"..."}}.
    fn sel_items(&self, sel: &str, pos: [f64; 3]) -> Vec<Item> {
        let (at, r) = item_sel(sel, pos);
        let want = sel.split_once("Item:{id:\"").and_then(|x| x.1.split('"').next()).map(|x| bare(x).to_string());
        self.items_near(at, r.unwrap_or(f64::INFINITY)).into_iter().filter(|it| want.as_ref().map_or(true, |w| *w == it.id)).collect()
    }
    fn execute(&mut self, w: &[String], mut ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        let mut i = 1;
        let mut count = None;
        while i < w.len() {
            match a(i) {
                "in" => { if let Err(e) = self.dims_exec_in(a(i + 1)) { return e; } i += 2 }
                "align" | "anchored" => i += 2,
                "as" => { ctx.who = self.targets(a(i + 1), ctx).first().copied(); if ctx.who.is_none() { return String::new(); } i += 2; }
                "at" => { match self.targets(a(i + 1), ctx).first() { Some(&t) => { ctx.pos = self.players[t].pos; self.dims_exec_at(t); } None => return String::new() } i += 2; }
                "positioned" => {
                    if a(i + 1) == "as" { match self.targets(a(i + 2), ctx).first() { Some(&t) => ctx.pos = self.players[t].pos, None => return String::new() } i += 3; }
                    else { match (coord(a(i + 1), ctx.pos[0]), coord(a(i + 2), ctx.pos[1]), coord(a(i + 3), ctx.pos[2])) { (Some(x), Some(y), Some(z)) => ctx.pos = [x, y, z], _ => return "Expected double".into() } i += 4; }
                }
                "rotated" => i += 3,
                "facing" => i += if a(i + 1) == "entity" { 4 } else { 4 },
                k @ ("if" | "unless") => {
                    let neg = k == "unless";
                    let (ok, n, used) = match a(i + 1) {
                        "block" => match self.cell(w, i + 2, ctx) { Some(c) => (self.matches(c[0], c[1], c[2], a(i + 5)), None, 5), None => return "Expected integer".into() },
                        "blocks" => match (self.cell(w, i + 2, ctx), self.cell(w, i + 5, ctx), self.cell(w, i + 8, ctx)) {
                            (Some(p), Some(q), Some(t)) => { let r = self.same_blocks(p, q, t, a(i + 11) == "masked"); (r.is_some(), r, 11) }
                            _ => return "Expected integer".into(),
                        },
                        "entity" if a(i + 2).contains("type=item") || a(i + 2).contains("type=minecraft:item") => { let n = self.sel_items(a(i + 2), ctx.pos).len(); (n > 0, Some(n), 2) }
                        "entity" => { let n = self.targets(a(i + 2), ctx).len(); (n > 0, Some(n), 2) }
                        "predicate" => (self.predicate(a(i + 2), ctx), None, 2),
                        "loaded" => match self.cell(w, i + 2, ctx) { Some(c) => (self.s.blk(c[0], c[1], c[2]).is_some(), None, 4), None => return "Expected integer".into() },
                        "dimension" => (self.dims_is(a(i + 2)), None, 2),
                        "data" if a(i + 2) == "block" => match self.cell(w, i + 3, ctx) { Some(c) => (self.block_path(c, a(i + 6)).is_some(), None, 6), None => return "Expected integer".into() },
                        _ => return UNKNOWN.into(),
                    };
                    let pass = ok != neg;
                    let last = i + 1 + used >= w.len();
                    if !pass { return if last { "Test failed".into() } else { String::new() }; }
                    count = if neg { None } else { n };
                    i += 1 + used;
                }
                "run" => return self.run_cmd(&w[i + 1..], ctx),
                _ => return "Incorrect argument for command".into(),
            }
        }
        match count { Some(n) => format!("Test passed, count: {}", n), None => "Test passed".into() }
    }
    /// The predicates the harness uses: minecraft:location_check with can_see_sky (LocationPredicate: Level.canSeeSky at the position).
    fn predicate(&self, snbt: &str, ctx: Ctx) -> bool {
        let Some(t) = parse_snbt(snbt) else { return false };
        let cond = t.get("condition").and_then(|c| c.str()).map(bare).unwrap_or("");
        let p = [ctx.pos[0].floor() as i32, ctx.pos[1].floor() as i32, ctx.pos[2].floor() as i32];
        match cond {
            "location_check" => match t.get("predicate").and_then(|q| q.get("can_see_sky")) { Some(v) => self.sees_sky(p) == (v.num() != 0.0), None => true },
            _ => false,
        }
    }
    fn tp(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        let is_coord = |s: &str| coord(s, 0.0).is_some();
        // tp <dest entity> | tp <targets> <dest entity> | tp <x y z> | tp <targets> <x y z> [yaw pitch]
        let (ts, at) = match w.len() {
            2 => (ctx.who.into_iter().collect::<Vec<_>>(), 1),
            3 => (self.targets(a(1), ctx), 2),
            4 if is_coord(a(1)) => (ctx.who.into_iter().collect(), 1),
            _ => (self.targets(a(1), ctx), 2),
        };
        if ts.is_empty() { return "No entity was found".into(); }
        if !is_coord(a(at)) {
            let Some(&d) = self.targets(a(at), ctx).first() else { return "No entity was found".into() };
            let p = self.players[d].pos;
            for &t in &ts { self.teleport(t, p[0], p[1], p[2], None, None); self.tp_landed(t); }
            return format!("Teleported {} to {}", self.players[ts[0]].name, self.players[d].name);
        }
        let mut last = [0.0; 3];
        for &t in &ts {
            let p = self.players[t].pos;
            let (Some(x), Some(y), Some(z)) = (coord(a(at), p[0]), coord(a(at + 1), p[1]), coord(a(at + 2), p[2])) else { return "Expected double".into() };
            let (yaw, pitch) = (coord(a(at + 3), self.players[t].yaw), coord(a(at + 4), self.players[t].pitch));
            self.teleport(t, x, y, z, yaw, pitch);
            self.tp_landed(t);
            last = [x, y, z];
        }
        format!("Teleported {} to {:.6}, {:.6}, {:.6}", self.players[ts[0]].name, last[0], last[1], last[2])
    }
    fn scoreboard(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        match (a(1), a(2)) {
            ("objectives", "add") => { if self.objectives.contains_key(a(3)) { return "An objective already exists by that name".into(); } self.objectives.insert(a(3).into(), a(4).into()); format!("Created new objective [{}]", a(3)) }
            ("objectives", "remove") => { self.objectives.remove(a(3)); format!("Removed objective [{}]", a(3)) }
            ("objectives", _) => String::new(),
            ("players", op) => {
                let names: Vec<String> = if a(3).starts_with('@') { self.targets(a(3), ctx).into_iter().map(|t| self.players[t].name.clone()).collect() } else { vec![a(3).to_string()] };
                let obj = a(4).to_string();
                if !self.objectives.contains_key(&obj) && op != "reset" && op != "list" { return "Unknown scoreboard objective".into(); }
                let v: i64 = a(5).parse().unwrap_or(0);
                let mut out = vec![];
                for n in names {
                    let k = (obj.clone(), n.clone());
                    match op {
                        "set" => { self.scores.insert(k, v); out.push(format!("Set [{}] for {} to {}", obj, n, v)); }
                        "add" | "remove" => { let e = self.scores.entry(k).or_insert(0); *e += if op == "add" { v } else { -v }; out.push(format!("Set [{}] for {} to {}", obj, n, e)); }
                        "get" => out.push(match self.scores.get(&k) { Some(s) => format!("{} has {} [{}]", n, s, obj), None => format!("Can't get value of {} for {}; none is set", obj, n) }),
                        "reset" => { self.scores.retain(|kk, _| kk.1 != n || (!obj.is_empty() && kk.0 != obj)); out.push(format!("Reset scores for {}", n)); }
                        _ => {}
                    }
                }
                out.join("\n")
            }
            _ => UNKNOWN.into(),
        }
    }
    // ---- slots of blocks and players (item, loot) ----
    fn target(&self, w: &[String], i: usize, ctx: Ctx) -> Option<(Target, usize)> {
        match w.get(i)?.as_str() {
            "block" => Some((Target::Block(self.cell(w, i + 1, ctx)?), 4)),
            "entity" => Some((Target::Ent(*self.targets(w.get(i + 1)?, ctx).first()?), 2)),
            _ => None,
        }
    }
    fn slot_ref(&mut self, t: &Target, slot: &str) -> Result<usize, String> {
        match t {
            Target::Block(c) => {
                if container_of(&self.name_at(*c)).is_none() { return Err(format!("Target position {}, {}, {} is not a container", c[0], c[1], c[2])); }
                let n = self.be(*c).map_or(0, |v| v.len());
                match slot.strip_prefix("container.").and_then(|s| s.parse::<usize>().ok()) { Some(k) if k < n => Ok(k), _ => Err(format!("The target does not have slot {}", slot)) }
            }
            Target::Ent(p) => self.players[*p].slot_of(slot).ok_or_else(|| format!("The target does not have slot {}", slot)),
        }
    }
    fn get_slot(&mut self, t: &Target, k: usize) -> Slot { match t { Target::Block(c) => self.be(*c).and_then(|v| v.get(k).cloned().flatten()), Target::Ent(p) => self.players[*p].inv.get(k).cloned().flatten() } }
    fn set_slot(&mut self, t: &Target, k: usize, s: Slot) { match t { Target::Block(c) => { if let Some(v) = self.be(*c) { if let Some(x) = v.get_mut(k) { *x = s; } } } Target::Ent(p) => { if let Some(x) = self.players[*p].inv.get_mut(k) { *x = s; } } } }
    /// `item replace (block x y z | entity T) <slot> (with <item> [count] | from (block x y z | entity S) <slot>)` (ItemCommands).
    fn item_cmd(&mut self, w: &[String], ctx: Ctx) -> String {
        if w.get(1).map(|s| s.as_str()) != Some("replace") { return UNKNOWN.into(); }
        let Some((t, used)) = self.target(w, 2, ctx) else { return "No entity was found".into() };
        let slot = w.get(2 + used).cloned().unwrap_or_default();
        let k = match self.slot_ref(&t, &slot) { Ok(k) => k, Err(e) => return e };
        let rest = &w[(3 + used).min(w.len())..];
        let it: Slot = match rest.first().map(|s| s.as_str()) {
            Some("with") => {
                let spec = rest.get(1).cloned().unwrap_or_default();
                let n: u32 = rest.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
                if bare(spec.split('[').next().unwrap_or("")) == "air" { None } else { match Item::parse(&spec, n, &self.d) { Some(i) => Some(i), None => return format!("Unknown item '{}'", spec) } }
            }
            Some("from") => {
                let Some((s, u2)) = self.target(rest, 1, ctx) else { return "No entity was found".into() };
                let ss = rest.get(1 + u2).cloned().unwrap_or_default();
                let sk = match self.slot_ref(&s, &ss) { Ok(k) => k, Err(e) => return e.replace("Target", "Source").replace("target", "source") };
                self.get_slot(&s, sk)
            }
            _ => return UNKNOWN.into(),
        };
        let shown = it.as_ref().map_or("Air".to_string(), |i| display(&i.id));
        // Container.setItem: BaseContainerBlockEntity's calls setChanged (comparators told), HopperBlockEntity's does not, the furnaces' only
        // for a new item in slot 0 (AbstractFurnaceBlockEntity.setItem)
        let told = match &t {
            Target::Block(c) => match container_of(&self.name_at(*c)) {
                Some((Kind::Hopper, _)) => false,
                Some((Kind::Furnace(_), _)) => k == 0 && !matches!((&it, self.get_slot(&t, 0)), (Some(a), Some(b)) if a.same(&b)),
                _ => true,
            },
            Target::Ent(_) => false,
        };
        self.set_slot(&t, k, it);
        if let Target::Block(c) = t { if told { self.container_touched(c); } else { self.container_silent(c); } }
        match t { Target::Block(c) => format!("Replaced a slot at {}, {}, {} with [{}]", c[0], c[1], c[2], shown), Target::Ent(p) => format!("Replaced a slot on {} with [{}]", self.players[p].name, shown) }
    }
    /// The items the block at `c` drops when mined with `tool` (its loot table, serve/loot.rs): a shulker box with its contents
    /// (copy_components), any other block what its table gives for the tool.
    fn mine_loot(&mut self, c: [i32; 3], tool: &str) -> Vec<Item> {
        let Some(b) = self.s.blk(c[0], c[1], c[2]) else { return vec![] };
        let name = self.d.block(b).name.clone();
        if is_shulker(&name) {
            let mut it = Item::new(&name, 1);
            if let Some(v) = self.be(c) { it.c.container = v.iter().enumerate().filter_map(|(k, s)| s.clone().map(|x| (k as u8, x))).collect(); }
            return vec![it];
        }
        // LootCommand.dropBlockLoot: the block's table with the tool (no harvest check: that is playerDestroy's)
        let t = if tool.is_empty() { Item::new("air", 0) } else { Item::new(bare(tool), 1) };
        self.block_loot(c, b, Some(t), None, None, None)
    }
    /// `loot (replace (block x y z | entity T) <slot> [count] | give T | insert x y z) mine x y z [tool]` (LootCommand).
    fn loot(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        let src = match (1..w.len()).find(|&i| a(i) == "mine") { Some(i) => i, None => return UNKNOWN.into() };
        let Some(c) = self.cell(w, src + 1, ctx) else { return "Expected integer".into() };
        let tool = Item::parse(a(src + 4), 1, &self.d).map(|i| i.id).unwrap_or_default();
        let items = self.mine_loot(c, &tool);
        let n: u32 = items.iter().map(|i| i.n).sum();
        match a(1) {
            "replace" => {
                let Some((t, used)) = self.target(w, 2, ctx) else { return "No entity was found".into() };
                let k = match self.slot_ref(&t, a(2 + used)) { Ok(k) => k, Err(e) => return e };
                for (j, it) in items.iter().enumerate() { self.set_slot(&t, k + j, Some(it.clone())); }
            }
            "give" => {
                let d = self.d.clone();
                for t in self.targets(a(2), ctx) { for it in &items { if let Some(rest) = self.players[t].add(it.clone(), &d) { self.give_rest(t, rest); } } }
            }
            "insert" => {
                let Some(at) = self.cell(w, 2, ctx) else { return "Expected integer".into() };
                let d = self.d.clone();
                if let Some(v) = self.be(at) { for it in items.iter() { let max = it.max(&d); let mut it = it.clone(); for s in v.iter_mut() { if it.n == 0 { break; } match s { None => { let k = it.n.min(max); *s = Some(it.with(k)); it.n -= k; } Some(h) if h.same(&it) && h.n < max => { let k = (max - h.n).min(it.n); h.n += k; it.n -= k; } _ => {} } } } }
            }
            _ => return UNKNOWN.into(),
        }
        match items.first() { Some(i) if items.len() == 1 => format!("Dropped {} [{}]", i.n, display(&i.id)), _ => format!("Dropped {} items", n) }
    }
    // ---- data ----
    fn block_path(&mut self, c: [i32; 3], path: &str) -> Option<String> {
        let name = self.name_at(c);
        container_of(&name)?;
        let items = self.be(c)?.clone();
        let list: Vec<String> = items.iter().enumerate().filter_map(|(k, s)| s.as_ref().map(|i| i.snbt(Some(k as i32)))).collect();
        match path {
            "" => Some(format!("{{x: {}, y: {}, z: {}, Items: [{}], id: \"minecraft:{}\"}}", c[0], c[1], c[2], list.join(", "), if name == "trapped_chest" { "trapped_chest".into() } else if is_shulker(&name) { "shulker_box".into() } else { name.clone() })),
            "Items" => Some(format!("[{}]", list.join(", "))),
            "id" => Some(format!("\"minecraft:{}\"", if is_shulker(&name) { "shulker_box".into() } else { name })),
            "x" => Some(c[0].to_string()), "y" => Some(c[1].to_string()), "z" => Some(c[2].to_string()),
            p => {
                let k: usize = p.strip_prefix("Items[")?.strip_suffix(']')?.parse().ok()?;
                list.get(k).cloned()
            }
        }
    }
    fn entity_path(&self, pi: usize, path: &str) -> Option<String> {
        let p = &self.players[pi];
        // Inventory.save: the 36 items (hotbar 0-8, main 9-35), then the armour feet to head (Slot 100-103), then the offhand (-106)
        let inv = || -> Vec<String> { (36..45).chain(9..36).chain((5..9).rev()).chain(45..46).filter_map(|i| p.inv[i].as_ref().map(|it| it.snbt(Some(Player::nbt_slot(i))))).collect() };
        Some(match path {
            "Pos" => format!("[{}d, {}d, {}d]", jd(p.pos[0]), jd(p.pos[1]), jd(p.pos[2])),
            "Rotation" => format!("[{}f, {}f]", jd(p.yaw), jd(p.pitch)),
            "Dimension" => format!("\"{}\"", self.player_dim_key(pi)),
            "SpawnX" => p.spawn?.0[0].to_string(), "SpawnY" => p.spawn?.0[1].to_string(), "SpawnZ" => p.spawn?.0[2].to_string(),
            "SpawnDimension" => { p.spawn?; "\"minecraft:overworld\"".into() }
            "SpawnForced" => format!("{}b", p.spawn?.2 as i32),
            "Inventory" => format!("[{}]", inv().join(", ")),
            "SelectedItemSlot" => p.held.to_string(),
            "SelectedItem" => p.held_item().as_ref()?.snbt(None),
            "Health" => format!("{}f", jd(p.hp)), "foodLevel" => p.food.to_string(), "foodSaturationLevel" => format!("{}f", jd(p.sat)),
            "playerGameType" => p.gm.to_string(), "OnGround" => format!("{}b", p.ground as i32), "FallDistance" => format!("{}f", jd(p.fall)),
            "DeathTime" => "0s".into(), "XpLevel" => "0".into(),
            s => { let k: usize = s.strip_prefix("Inventory[")?.strip_suffix(']')?.parse().ok()?; inv().get(k).cloned()? }
        })
    }
    /// `data get|merge|remove block x y z ...`, `data get entity T <path>` (DataCommands).
    fn data(&mut self, w: &[String], ctx: Ctx) -> String {
        let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
        match (a(1), a(2)) {
            ("get", "block") => {
                let Some(c) = self.cell(w, 3, ctx) else { return "Expected integer".into() };
                if container_of(&self.name_at(c)).is_none() { return "The target block is not a block entity".into(); }
                match self.block_path(c, a(6)) { Some(v) => format!("{}, {}, {} has the following block data: {}", c[0], c[1], c[2], v), None => format!("Found no elements matching {}", a(6)) }
            }
            ("get", "entity") if a(3).contains("type=item") || a(3).contains("type=minecraft:item") => {
                // an item entity's Item (ItemEntity.addAdditionalSaveData)
                match self.sel_items(a(3), ctx.pos).first() { Some(it) if a(4) == "Item" => format!("Item has the following entity data: {}", it.snbt(None)), Some(_) => format!("Found no elements matching {}", a(4)), None => "No entity was found".into() }
            }
            ("get", "entity") => {
                let Some(&t) = self.targets(a(3), ctx).first() else { return "No entity was found".into() };
                match self.entity_path(t, a(4)) { Some(v) => format!("{} has the following entity data: {}", self.players[t].name, v), None => format!("Found no elements matching {}", a(4)) }
            }
            ("merge", "block") => {
                let Some(c) = self.cell(w, 3, ctx) else { return "Expected integer".into() };
                if let Some(r) = parse_snbt(a(6)).and_then(|t| self.dt9_merge(c, &t)) { return r; }   // campfires, jukeboxes, lecterns (unit DT9)
                if container_of(&self.name_at(c)).is_none() { return "The target block is not a block entity".into(); }
                let Some(tag) = parse_snbt(a(6)) else { return "Invalid NBT".into() };
                if let Some(Nbt::List(l)) = tag.get("Items") {
                    let d = self.d.clone();
                    let new: Vec<(usize, Item)> = l.iter().filter_map(|e| Some((e.get("Slot")?.num() as usize, Item::from_nbt(e, &d)?))).collect();
                    if let Some(v) = self.be(c) { for s in v.iter_mut() { *s = None; } for (k, it) in new { if let Some(s) = v.get_mut(k) { *s = Some(it); } } }
                }
                self.container_touched(c);   // BlockDataAccessor.setData: setChanged (unit DT7)
                format!("Modified block data of {}, {}, {}", c[0], c[1], c[2])
            }
            ("remove", "block") => {
                let Some(c) = self.cell(w, 3, ctx) else { return "Expected integer".into() };
                if a(6) == "Items" { if let Some(v) = self.be(c) { for s in v.iter_mut() { *s = None; } } }
                format!("Modified block data of {}, {}, {}", c[0], c[1], c[2])
            }
            ("merge" | "modify" | "remove", "entity") => "Unable to modify player data".into(),
            _ => UNKNOWN.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::*;
    /// The answers the harness parses (scripts/t26/lib.js, scripts/ci/tags.js, container_b.js, bed.js, operator.js).
    #[test]
    fn answers_as_vanilla() {
        let mut s = world();
        assert_eq!(cmd(&mut s, "give A minecraft:torch 70"), "Gave 70 [Torch] to A");
        assert_eq!(cmd(&mut s, "clear A minecraft:torch 0"), "Found 70 matching item(s) on player A");
        assert_eq!(cmd(&mut s, "clear A minecraft:dirt 0"), "No items were found on player A");
        assert_eq!(cmd(&mut s, "setblock 2 64 2 minecraft:chest"), "Changed the block at 2, 64, 2");
        assert_eq!(cmd(&mut s, "item replace block 2 64 2 container.0 with minecraft:torch 32"), "Replaced a slot at 2, 64, 2 with [Torch]");
        assert_eq!(cmd(&mut s, "data get block 2 64 2 Items"), "2, 64, 2 has the following block data: [{count: 32, Slot: 0b, id: \"minecraft:torch\"}]");
        assert_eq!(cmd(&mut s, "data merge block 2 64 2 {Items:[{Slot:3b,id:\"minecraft:dirt\",count:5}]}"), "Modified block data of 2, 64, 2");
        assert_eq!(cmd(&mut s, "data get block 2 64 2 Items[0]"), "2, 64, 2 has the following block data: {count: 5, Slot: 3b, id: \"minecraft:dirt\"}");
        assert_eq!(cmd(&mut s, "data get block 2 63 2 Items"), "The target block is not a block entity");
        assert!(cmd(&mut s, "data get entity A Pos").starts_with("A has the following entity data: [0.5d, 64.0d, 0.5d]"));
        assert_eq!(cmd(&mut s, "data get entity A SpawnX"), "Found no elements matching SpawnX");
        cmd(&mut s, "spawnpoint A 1 64 1");
        assert_eq!(cmd(&mut s, "data get entity A SpawnX"), "A has the following entity data: 1");
        assert_eq!(cmd(&mut s, "difficulty peaceful"), "The difficulty has been set to Peaceful");
        assert_eq!(cmd(&mut s, "difficulty"), "The difficulty is Peaceful");
        assert_eq!(cmd(&mut s, "list"), "There are 1 of a max of 20 players online: A");
        assert!(cmd(&mut s, "gamerule keep_inventory false").starts_with("Incorrect"));
        assert_eq!(cmd(&mut s, "gamerule keepInventory false"), "Gamerule keepInventory is now set to: false");
        assert_eq!(cmd(&mut s, "execute if block 2 64 2 minecraft:chest[facing=north]"), "Test passed");
        assert_eq!(cmd(&mut s, "execute unless block 2 64 2 minecraft:chest"), "Test failed");
        assert_eq!(cmd(&mut s, "execute positioned 5 64 5 if predicate {condition:\"minecraft:location_check\",predicate:{can_see_sky:true}}"), "Test passed");
        assert_eq!(cmd(&mut s, "execute positioned 5 60 5 if predicate {condition:\"minecraft:location_check\",predicate:{can_see_sky:true}}"), "Test failed");
        assert_eq!(cmd(&mut s, "execute if blocks 0 64 0 1 64 1 4 64 4 all"), "Test passed, count: 4");
        assert_eq!(cmd(&mut s, "fill 0 70 0 1 70 1 minecraft:air"), "No blocks were filled");
        cmd(&mut s, "scoreboard objectives add t26deaths deathCount");
        cmd(&mut s, "scoreboard players set A t26deaths 0");
        assert_eq!(cmd(&mut s, "scoreboard players get A t26deaths"), "A has 0 [t26deaths]");
        assert_eq!(cmd(&mut s, "execute in minecraft:overworld run tp A 3.5 64 3.5"), "Teleported A to 3.500000, 64.000000, 3.500000");
        assert_eq!(cmd(&mut s, "summon minecraft:zombie 0 64 0"), "Summoned new Zombie");
        assert!(cmd(&mut s, "summon minecraft:armor_stand 0 64 0").starts_with("Summoned"));   // unit DT14
        let _ = q;
    }
    /// The kit's tools keep their components; `clear` with an item tag; a shulker box filled by `item replace`, mined by `loot`, keeps its contents.
    #[test]
    fn kits_tags_and_shulker_loot() {
        let mut s = world();
        s.item_tags.insert("logs".into(), vec!["oak_log".into(), "birch_log".into()]);
        cmd(&mut s, "give A minecraft:netherite_pickaxe[enchantments={efficiency:255},unbreakable={}] 1");
        let pick = s.players[0].inv[36].clone().unwrap();
        assert_eq!((pick.level("efficiency"), pick.c.unbreakable), (255, true));
        cmd(&mut s, "give A minecraft:oak_log 3"); cmd(&mut s, "give A minecraft:birch_log 2");
        assert_eq!(cmd(&mut s, "clear A #minecraft:logs 0"), "Found 5 matching item(s) on player A");
        cmd(&mut s, "setblock 3 64 3 minecraft:white_shulker_box");
        cmd(&mut s, "item replace block 3 64 3 container.4 with minecraft:cobblestone 64");
        cmd(&mut s, "setblock 4 64 4 minecraft:chest");
        cmd(&mut s, "loot replace block 4 64 4 container.0 mine 3 64 3 minecraft:iron_pickaxe");
        let got = s.bes.get(&[4, 64, 4]).unwrap()[0].clone().unwrap();
        assert_eq!(got.id, "white_shulker_box");
        assert_eq!(got.c.container, vec![(4, Item::new("cobblestone", 64))]);
        assert!(cmd(&mut s, "data get block 4 64 4 Items").contains("\"minecraft:container\": [{item: {count: 64, id: \"minecraft:cobblestone\"}, slot: 4}]"));
    }
}
