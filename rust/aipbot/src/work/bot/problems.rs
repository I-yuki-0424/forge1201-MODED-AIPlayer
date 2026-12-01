//! src/work/bot/problems.js: problem bots made visible: each problem written down with where the bot stood, faced, stood on and ran into,
//! and what the problems have in common (`common`). The glow (an RCON effect) and the JSONL file are the service's.

use crate::proto::json::Json;
use crate::skills::runner::j;

pub const GLOW_SECONDS: u32 = 120;

/// problems.js `headingOf(yaw)` (mineflayer's yaw: forward is (-sin, -cos)).
pub fn heading_of(yaw: f64) -> &'static str {
    let (dx, dz) = (-yaw.sin(), -yaw.cos());
    if dx.abs() > dz.abs() {
        if dx > 0.0 {
            "east"
        } else {
            "west"
        }
    } else if dz > 0.0 {
        "south"
    } else {
        "north"
    }
}

/// `Math.round(v * 10) / 10`
fn r1(v: f64) -> f64 {
    crate::skills::runner::js_round(v * 10.0) / 10.0
}

/// problems.js `surroundings(bot, w)`: what the bot stands in, on and faces. `name_at` as the world model gives it.
pub fn surroundings(
    pos: [f64; 3],
    yaw: f64,
    on_ground: bool,
    name_at: &mut dyn FnMut(i32, i32, i32) -> Option<String>,
) -> Json {
    let (fx, fy, fz) = (
        pos[0].floor() as i32,
        (pos[1] + 0.2).floor() as i32,
        pos[2].floor() as i32,
    );
    let h = heading_of(yaw);
    let d = match h {
        "east" => (1, 0),
        "west" => (-1, 0),
        "south" => (0, 1),
        _ => (0, -1),
    };
    let mut nm = |x, y, z| name_at(x, y, z).map_or(Json::Null, |s| j::s(&s));
    j::o(vec![
        (
            "pos",
            j::a(vec![j::n(r1(pos[0])), j::n(r1(pos[1])), j::n(r1(pos[2]))]),
        ),
        ("cell", j::arr3([fx, fy, fz])),
        ("heading", j::s(h)),
        ("in", nm(fx, fy, fz)),
        ("below", nm(fx, fy - 1, fz)),
        ("ahead", nm(fx + d.0, fy, fz + d.1)),
        ("ahead_up", nm(fx + d.0, fy + 1, fz + d.1)),
        ("step_up", nm(fx + d.0, fy + 2, fz + d.1)),
        ("onGround", j::b(on_ground)),
    ])
}

/// `String(v)` of a JSON value as problems.js tallies it.
fn text(v: &Json) -> Option<String> {
    match v {
        Json::Null => None,
        Json::Str(s) => Some(s.clone()),
        Json::Num(n) => Some(crate::work::js::num_str(*n)),
        Json::Bool(b) => Some(b.to_string()),
        other => Some(other.to_string()),
    }
}

/// problems.js `Problems` without the file (the service appends the rows it returns).
pub struct Problems {
    pub max: usize,
    pub list: Vec<Json>,
}

impl Default for Problems {
    fn default() -> Self {
        Problems {
            max: 300,
            list: Vec::new(),
        }
    }
}

impl Problems {
    /// `record(e, ctx)`: the row (t first, then the problem, then the surroundings; null and undefined fields dropped).
    pub fn record(&mut self, t: f64, e: &Json, ctx: Option<&Json>) -> Json {
        let mut row: Vec<(String, Json)> = vec![("t".into(), j::n(t))];
        let mut put = |k: &str, v: &Json| match row.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 = v.clone(),
            None => row.push((k.to_string(), v.clone())),
        };
        for (k, v) in e.obj() {
            put(k, v);
        }
        if let Some(c) = ctx {
            for (k, v) in c.obj() {
                put(k, v);
            }
        }
        row.retain(|(_, v)| !v.is_null() && !v.absent());
        let row = Json::Obj(row);
        self.list.push(row.clone());
        if self.list.len() > self.max {
            self.list.remove(0);
        }
        row
    }
    pub fn recent(&self, n: usize) -> Vec<Json> {
        self.list[self.list.len().saturating_sub(n)..].to_vec()
    }
    /// `common(n)`: per factor the values seen twice or more, most frequent first.
    pub fn common(&self, n: usize) -> Json {
        let mut tally: Vec<(String, Vec<(String, u64)>)> = Vec::new();
        let mut add = |f: &str, v: Option<String>| {
            let Some(v) = v else { return };
            let i = match tally.iter().position(|e| e.0 == f) {
                Some(i) => i,
                None => {
                    tally.push((f.to_string(), Vec::new()));
                    tally.len() - 1
                }
            };
            let m = &mut tally[i].1;
            match m.iter_mut().find(|e| e.0 == v) {
                Some(e) => e.1 += 1,
                None => m.push((v, 1)),
            }
        };
        for r in &self.list {
            for k in [
                "reason", "stage", "kind", "heading", "below", "ahead", "job",
            ] {
                add(k, text(r.get(k)));
            }
            let c = r.get("cell");
            if let (Some(x), Some(y), Some(z)) = (c.at(0).num(), c.at(1).num(), c.at(2).num()) {
                let (x, y, z) = (x as i64, y as i64, z as i64);
                add("y", Some(y.to_string()));
                add("x_in_chunk", Some((((x % 16) + 16) % 16).to_string()));
                add("z_in_chunk", Some((((z % 16) + 16) % 16).to_string()));
                add("z", Some(z.to_string()));
                add("x", Some(x.to_string()));
                add("cell", Some(format!("{x},{y},{z}")));
            }
        }
        let mut out: Vec<(String, Json)> = Vec::new();
        for (f, m) in tally {
            let mut top: Vec<(String, u64)> = m.into_iter().filter(|e| e.1 >= 2).collect();
            top.sort_by_key(|e| std::cmp::Reverse(e.1));
            top.truncate(n);
            if !top.is_empty() {
                out.push((
                    f,
                    j::a(
                        top.into_iter()
                            .map(|(value, count)| {
                                j::o(vec![("value", j::s(&value)), ("count", j::i(count as i64))])
                            })
                            .collect(),
                    ),
                ));
            }
        }
        j::o(vec![
            ("total", j::i(self.list.len() as i64)),
            ("factors", Json::Obj(out)),
        ])
    }
}

/// problems.js BOT: a name the glow may be given to.
pub fn glow_name_ok(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_and_common() {
        assert_eq!(heading_of(0.0), "north");
        assert_eq!(heading_of(std::f64::consts::PI), "south");
        assert_eq!(heading_of(-std::f64::consts::FRAC_PI_2), "east");
        let mut p = Problems::default();
        for _ in 0..3 {
            let e = Json::parse(r#"{"bot":"a","kind":"unit","reason":"stuck","why":null}"#)
                .unwrap_or(Json::Null);
            let c = Json::parse(r#"{"cell":[-17,64,33],"heading":"east"}"#).unwrap_or(Json::Null);
            let row = p.record(5.0, &e, Some(&c));
            assert!(!row.has("why"));
        }
        let c = p.common(8);
        assert_eq!(
            c.get("factors").get("x_in_chunk").at(0).get("value").str(),
            Some("15")
        );
        assert_eq!(
            c.get("factors").get("cell").at(0).get("count").num(),
            Some(3.0)
        );
    }
}
