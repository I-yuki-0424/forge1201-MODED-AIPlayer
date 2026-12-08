//! EntitySelector over players AND mobs (unit fid, TASK-20261208-094, docs/proposed/sim-real/unit-fid.md, D4): `@e[type=..]`,
//! `execute if entity`, `execute as / at`, `kill`, `tp`, `spreadplayers` see the modelled mobs (armour stands included) as vanilla's
//! EntitySelector does. Item entities keep their own path (commands.rs `sel_items`, entities.rs).
//!
//! EntitySelectorParser: `@a` every player (alive or not), `@e` every living entity (Entity::isAlive), `@p` the nearest player (limit 1,
//! sort nearest), `@r` a random player (here the first: a deterministic stand-in), `@s` the source; a bare name is a player. Arguments read:
//! `type` (`!` negates, several `type=!` allowed), `distance` (a MinMaxBounds.Doubles range, compared squared against
//! Entity.distanceToSqr from the selector's position), `x` / `y` / `z` (the position; integers are not centred), `limit`, `sort`
//! (nearest | furthest | random | arbitrary), `name`. Order: EntitySelector.findEntities collects in the level's order (players by join,
//! then the mobs by when they were added: EntityLookup's insertion order), then `sort` (a stable sort, as List.sort) and `limit`.
//! Not read (accepted and ignored): dx / dy / dz, tag, scores, nbt, gamemode, level, x_rotation, y_rotation, team, advancements, predicate.
use super::commands::Ctx;
use super::Server;

/// One entity a selector found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ent { P(usize), M(i32) }

/// A parsed `@x[...]`.
#[derive(Clone, Debug, Default)]
pub struct Sel {
    pub kind: char,
    /// (negated, type name without `minecraft:`)
    pub types: Vec<(bool, String)>,
    pub dist: Option<(Option<f64>, Option<f64>)>,
    pub at: [Option<f64>; 3],
    pub limit: Option<usize>,
    pub sort: Option<String>,
    pub name: Option<(bool, String)>,
}

/// The arguments of `[...]` split at top-level commas (nbt={a:1,b:2} and quoted strings stay whole).
fn split_args(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (vec![], 0i32, false, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quote = !quote,
            '{' | '[' if !quote => depth += 1,
            '}' | ']' if !quote => depth -= 1,
            ',' if !quote && depth == 0 => { out.push(&s[start..i]); start = i + 1; }
            _ => {}
        }
    }
    if start < s.len() { out.push(&s[start..]); }
    out
}

/// MinMaxBounds.Doubles: `a`, `a..`, `..b`, `a..b`.
fn range(v: &str) -> Option<(Option<f64>, Option<f64>)> {
    let num = |s: &str| if s.is_empty() { Some(None) } else { s.parse::<f64>().ok().map(Some) };
    match v.split_once("..") {
        Some((a, b)) => Some((num(a)?, num(b)?)),
        None => { let x = v.parse::<f64>().ok()?; Some((Some(x), Some(x))) }
    }
}

/// None when `s` is not a selector (`@` and one of a e p r s).
pub fn parse(s: &str) -> Option<Sel> {
    let rest = s.strip_prefix('@')?;
    let kind = rest.chars().next().filter(|c| "aeprs".contains(*c))?;
    let mut sel = Sel { kind, ..Default::default() };
    let body = &rest[1..];
    if let Some(inner) = body.strip_prefix('[').and_then(|b| b.strip_suffix(']')) {
        for arg in split_args(inner) {
            let Some((k, v)) = arg.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let (neg, val) = match v.strip_prefix('!') { Some(x) => (true, x), None => (false, v) };
            match k {
                "type" => sel.types.push((neg, val.trim_start_matches("minecraft:").to_string())),
                "distance" => sel.dist = range(v),
                "x" => sel.at[0] = v.parse().ok(),
                "y" => sel.at[1] = v.parse().ok(),
                "z" => sel.at[2] = v.parse().ok(),
                "limit" => sel.limit = v.parse().ok(),
                "sort" => sel.sort = Some(v.to_string()),
                "name" => sel.name = Some((neg, val.trim_matches('"').to_string())),
                _ => {}
            }
        }
    }
    match kind {
        'p' => { sel.limit = sel.limit.or(Some(1)); sel.sort = sel.sort.or(Some("nearest".into())); }
        'r' => { sel.limit = sel.limit.or(Some(1)); }
        _ => {}
    }
    Some(sel)
}

impl Sel {
    /// The type filter alone (EntityTypeTest plus the negated types' predicates).
    pub fn type_ok(&self, t: &str) -> bool {
        self.types.iter().all(|(neg, n)| (n == t) != *neg)
    }
    /// The selector can only find players (`@a`, `@p`, `@r`, or type=player).
    pub fn players_only(&self) -> bool { matches!(self.kind, 'a' | 'p' | 'r') || self.types.iter().any(|(neg, n)| !neg && n == "player") }
}

impl Server {
    /// The entities a selector (or a player name) finds, in vanilla's order (module doc).
    pub fn entities(&self, s: &str, ctx: Ctx) -> Vec<Ent> {
        let Some(sel) = parse(s) else { return self.pidx(s).map(Ent::P).into_iter().collect() };
        let pos = [sel.at[0].unwrap_or(ctx.pos[0]), sel.at[1].unwrap_or(ctx.pos[1]), sel.at[2].unwrap_or(ctx.pos[2])];
        let d2 = |p: [f64; 3]| (0..3).map(|k| (p[k] - pos[k]).powi(2)).sum::<f64>();
        let in_range = |p: [f64; 3]| sel.dist.map_or(true, |(lo, hi)| { let d = d2(p); lo.map_or(true, |a| d >= a * a) && hi.map_or(true, |b| d <= b * b) });
        let mut found: Vec<(Ent, [f64; 3], &'static str)> = vec![];
        if sel.kind == 's' {
            if let Some(p) = ctx.who { found.push((Ent::P(p), self.players[p].pos, "player")); }
            if let Some(id) = ctx.mob { if let Some(m) = self.ents.get(id).filter(|m| !m.removed) { found.push((Ent::M(id), m.pos, m.kind.name())); } }
        } else {
            for (i, p) in self.players.iter().enumerate() {
                if sel.kind == 'e' && p.dead { continue; }
                found.push((Ent::P(i), p.pos, "player"));
            }
            if !sel.players_only() {
                for m in self.ents.live() { if !m.dead { found.push((Ent::M(m.id), m.pos, m.kind.name())); } }
            }
        }
        let name_of = |e: Ent| match e { Ent::P(i) => Some(self.players[i].name.clone()), Ent::M(_) => None };
        found.retain(|&(e, p, t)| {
            sel.type_ok(t) && in_range(p) && sel.name.as_ref().map_or(true, |(neg, n)| (name_of(e).as_deref() == Some(n.as_str())) != *neg)
        });
        match sel.sort.as_deref() {
            Some("nearest") => found.sort_by(|a, b| d2(a.1).partial_cmp(&d2(b.1)).unwrap_or(std::cmp::Ordering::Equal)),
            Some("furthest") => found.sort_by(|a, b| d2(b.1).partial_cmp(&d2(a.1)).unwrap_or(std::cmp::Ordering::Equal)),
            _ => {}
        }
        if let Some(n) = sel.limit { found.truncate(n); }
        found.into_iter().map(|e| e.0).collect()
    }
    /// The position of a found entity.
    pub fn sel_pos(&self, e: Ent) -> Option<[f64; 3]> {
        match e { Ent::P(i) => self.players.get(i).map(|p| p.pos), Ent::M(id) => self.ents.get(id).filter(|m| !m.removed).map(|m| m.pos) }
    }
    /// Entity.getDisplayName's text for the command replies (a player's name, a mob's type name: "Zombie", "Armor Stand").
    pub fn ent_name(&self, e: Ent) -> String {
        match e {
            Ent::P(i) => self.players.get(i).map(|p| p.name.clone()).unwrap_or_default(),
            Ent::M(id) => self.ents.get(id).filter(|m| !m.removed).map(|m| m.kind.name().split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
        }
    }
    /// Entity.teleportTo(level, x, y, z, relatives, yRot, xRot) of a mob in its own level: moveTo (position, old position; the rotation kept).
    pub fn mob_move_to(&mut self, id: i32, p: [f64; 3]) {
        if let Some(m) = self.ents.get_mut(id) { m.pos = p; m.old = p; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fid094_selector_parse() {
        let s = parse("@e[type=minecraft:zombie,distance=..5,limit=2,sort=nearest,nbt={a:1,b:2}]").expect("sel");
        assert_eq!(s.kind, 'e');
        assert_eq!(s.types, vec![(false, "zombie".to_string())]);
        assert_eq!(s.dist, Some((None, Some(5.0))));
        assert_eq!(s.limit, Some(2));
        assert_eq!(s.sort.as_deref(), Some("nearest"));
        let n = parse("@e[type=!player,type=!cow]").expect("sel");
        assert!(n.type_ok("zombie") && !n.type_ok("cow") && !n.type_ok("player"));
        let p = parse("@p").expect("sel");
        assert_eq!((p.limit, p.sort.as_deref()), (Some(1), Some("nearest")));
        assert_eq!(range("2..").expect("r"), (Some(2.0), None));
        assert_eq!(range("3").expect("r"), (Some(3.0), Some(3.0)));
        assert!(parse("Steve").is_none());
    }
}
