//! src/work/builder/policy.js: the order expert's linear score (TASK-20261121-071). Without weights the planner keeps its fixed rule.

use crate::work::js;

pub const NAMES: [&str; 8] = [
    "height", "dist", "dy", "unlocks", "supports", "attached", "centre", "level",
];
/// The rule of the planner as weights.
pub const DEFAULT: [f64; 8] = [8.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

/// The inputs of `features` besides the cell.
pub struct Fx {
    /// the last cell placed in the cell's area (x, y, z)
    pub last: Option<[f64; 3]>,
    pub centre: [f64; 2],
    pub low: f64,
    pub sup: bool,
    pub unlocks: f64,
    pub attached: bool,
}

/// `features(c, x)`.
pub fn features(c: [i32; 3], x: &Fx) -> [f64; 8] {
    let (cx, cy, cz) = (c[0] as f64, c[1] as f64, c[2] as f64);
    let l = x.last.unwrap_or([x.centre[0], cy, x.centre[1]]);
    let h = cy - x.low;
    [
        h,
        js::hypot(cx - l[0], cz - l[2]) / 2.0,
        (cy - l[1]).abs(),
        x.unlocks.min(8.0),
        if x.sup { 0.0 } else { 1.0 },
        if x.attached { 1.0 } else { 0.0 },
        js::hypot(cx - x.centre[0], cz - x.centre[1]) / 4.0,
        h * h / 4.0,
    ]
}

/// `score(w, f)`: `(w[i] || 0) * f[i]` summed in order.
pub fn score(w: &[f64], f: &[f64; 8]) -> f64 {
    let mut s = 0.0;
    for (i, v) in f.iter().enumerate() {
        let wi = w.get(i).copied().unwrap_or(0.0);
        let wi = if wi.is_nan() || wi == 0.0 { 0.0 } else { wi };
        s += wi * v;
    }
    s
}

/// `fromEnv()`: the weights BUILD_ORDER_MODEL names (or models/experts/build_order.json with BUILD_ORDER=expert), else None (the fixed
/// rule). A file that cannot be read or holds no finite weights gives None, as in JS.
pub fn from_env(repo: &std::path::Path) -> Option<Vec<f64>> {
    let f = match std::env::var("BUILD_ORDER_MODEL") {
        Ok(v) if !v.is_empty() => std::path::PathBuf::from(v),
        _ if std::env::var("BUILD_ORDER").as_deref() == Ok("expert") => {
            repo.join("models/experts/build_order.json")
        }
        _ => return None,
    };
    let text = std::fs::read_to_string(f).ok()?;
    let j = crate::proto::json::Json::parse(&text).ok()?;
    let w = j.get("weights");
    if !matches!(w, crate::proto::json::Json::Arr(_)) {
        return None;
    }
    let mut out = Vec::new();
    for v in w.items() {
        let n = v.num()?;
        if !n.is_finite() {
            return None;
        }
        out.push(n);
    }
    Some(out)
}
