//! src/experts/route/policy.js: score = lin . x + w2 . tanh(W1 x + b1), x = [DK candidate features, DC context]. The parameters as one flat
//! vector (lin, W1 row-major, b1, w2), as aipcore::route::Model reads them; the heuristic vector when no trained file is there.

use crate::proto::json::Json;
use aipcore::route::{Model, DC, DK};

pub const DIN: usize = DK + DC;
pub const HIDDEN: usize = 16;

/// policy.js IX
pub const FEATURES: [&str; 21] = [
    "prog",
    "rem",
    "lat",
    "dyc",
    "dyt",
    "dyt_gain",
    "reached",
    "cost",
    "in_range",
    "open",
    "water",
    "wall",
    "slope",
    "visits",
    "tabu",
    "back",
    "lateral",
    "diag_or_off",
    "cont",
    "frontier",
    "lat_blocked",
];

/// A loaded policy: its flat parameters, hidden size and name ('rl', 'heuristic', 'custom').
#[derive(Clone, Debug)]
pub struct Params {
    pub v: Vec<f64>,
    pub hidden: usize,
    pub name: String,
}

impl Params {
    pub fn model(&self) -> Option<Model<'_>> {
        Model::from_params(&self.v, self.hidden)
    }
}

/// policy.js `heuristicVector(hidden)`: the hand-written linear term, network part zero.
pub fn heuristic(hidden: usize) -> Params {
    let mut v = vec![0f64; DIN + DIN * hidden + 2 * hidden];
    let lin: [(&str, f64); 14] = [
        ("prog", 2.0),
        ("dyt_gain", 2.5),
        ("reached", 4.0),
        ("cost", -1.0),
        ("open", 1.0),
        ("water", -1.0),
        ("wall", -1.5),
        ("visits", -1.5),
        ("tabu", -8.0),
        ("back", -2.0),
        ("lateral", -0.5),
        ("diag_or_off", -0.2),
        ("cont", 0.6),
        ("lat_blocked", 1.2),
    ];
    for (k, w) in lin {
        if let Some(i) = FEATURES.iter().position(|f| *f == k) {
            v[i] = w;
        }
    }
    Params {
        v,
        hidden,
        name: "heuristic".into(),
    }
}

/// policy.js `load(doc)` ('rl' as router.js names the trained file).
pub fn load(doc: &Json) -> Result<Params, String> {
    if doc.get("kind").str() != Some("route")
        || doc.get("dk").num() != Some(DK as f64)
        || doc.get("dc").num() != Some(DC as f64)
    {
        return Err(format!(
            "route policy: document is for dk {:?} dc {:?}, code has dk {DK} dc {DC}",
            doc.get("dk").num(),
            doc.get("dc").num()
        ));
    }
    let hidden = doc
        .get("hidden")
        .num()
        .filter(|h| *h >= 1.0 && h.fract() == 0.0 && *h < 4096.0)
        .ok_or("route policy: no hidden")? as usize;
    let nums = |j: &Json| -> Result<Vec<f64>, String> {
        j.items()
            .iter()
            .map(|v| {
                v.num()
                    .ok_or_else(|| "route policy: not a number".to_string())
            })
            .collect()
    };
    let mut v = nums(doc.get("lin"))?;
    for row in doc.get("w1").items() {
        v.extend(nums(row)?);
    }
    v.extend(nums(doc.get("b1"))?);
    v.extend(nums(doc.get("w2"))?);
    if v.len() != DIN + DIN * hidden + 2 * hidden {
        return Err(format!(
            "route policy: {} parameters, expected {}",
            v.len(),
            DIN + DIN * hidden + 2 * hidden
        ));
    }
    Ok(Params {
        v,
        hidden,
        name: "rl".into(),
    })
}
