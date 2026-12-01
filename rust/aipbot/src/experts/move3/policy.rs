//! src/experts/move3/policy.js: the MLP 2964 -> 256 -> 256 -> 19 (tanh), weights from models/experts/move3.json (float32, base64,
//! row-major [in, out]). The JS keeps the hidden layers in Float32Arrays: every accumulation is a double sum of the f32 value and an exact
//! f32 x f32 product, rounded back to f32 at each store; the output layer accumulates in doubles. That order is kept here.

use super::spec::{NA, OBS_DIM};
use crate::experts::jsx::{exp, Rand};
use crate::proto::json::{b64_decode, Json};
use aipcore::jsmath::tanh;

#[derive(Clone, Debug)]
pub struct Model {
    pub hid: usize,
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
    pub wp: Vec<f32>,
    pub bp: Vec<f32>,
    /// `meta.name` ('move3' when absent: walk.js's `info.model`)
    pub name: Option<String>,
}

fn f32s(j: &Json, k: &str) -> Result<Vec<f32>, String> {
    let s = j
        .get(k)
        .str()
        .ok_or_else(|| format!("move3 policy: no {k}"))?;
    let b = b64_decode(s).map_err(|_| format!("move3 policy: {k} is not base64"))?;
    if b.len() % 4 != 0 {
        return Err(format!("move3 policy: {k} has {} bytes", b.len()));
    }
    Ok(b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

/// policy.js `load(doc)`.
pub fn load(doc: &Json) -> Result<Model, String> {
    let obs = doc.get("obs_dim").num();
    let na = doc.get("na").num();
    if doc.get("kind").str() != Some("move3")
        || obs != Some(OBS_DIM as f64)
        || na != Some(NA as f64)
    {
        return Err(format!(
            "move3 policy: file is for obs {obs:?} / {na:?} actions, code has {OBS_DIM} / {NA}"
        ));
    }
    let hid = doc
        .get("hid")
        .num()
        .filter(|h| *h >= 1.0 && h.fract() == 0.0 && *h <= 65536.0)
        .ok_or("move3 policy: no hid")? as usize;
    let m = Model {
        hid,
        w1: f32s(doc, "w1")?,
        b1: f32s(doc, "b1")?,
        w2: f32s(doc, "w2")?,
        b2: f32s(doc, "b2")?,
        wp: f32s(doc, "wp")?,
        bp: f32s(doc, "bp")?,
        name: doc.get("meta").get("name").str().map(str::to_string),
    };
    if m.w1.len() != OBS_DIM * hid
        || m.w2.len() != hid * hid
        || m.wp.len() != hid * NA
        || m.b1.len() < hid
        || m.b2.len() < hid
        || m.bp.len() < NA
    {
        return Err("move3 policy: matrix sizes do not match".into());
    }
    Ok(m)
}

/// policy.js `logits(m, x)`: the first layer skips zero inputs.
pub fn logits(m: &Model, x: &[f32]) -> [f64; NA] {
    let h = m.hid;
    let mut h1: Vec<f32> = m.b1[..h].to_vec();
    for (i, &v) in x.iter().enumerate().take(OBS_DIM) {
        if v == 0.0 {
            continue;
        }
        let r = i * h;
        let vd = f64::from(v);
        for (u, hu) in h1.iter_mut().enumerate() {
            *hu = (f64::from(*hu) + vd * f64::from(m.w1[r + u])) as f32;
        }
    }
    for hu in h1.iter_mut() {
        *hu = tanh(f64::from(*hu)) as f32;
    }
    let mut h2: Vec<f32> = m.b2[..h].to_vec();
    for (i, &v) in h1.iter().enumerate() {
        let r = i * h;
        let vd = f64::from(v);
        for (u, hu) in h2.iter_mut().enumerate() {
            *hu = (f64::from(*hu) + vd * f64::from(m.w2[r + u])) as f32;
        }
    }
    for hu in h2.iter_mut() {
        *hu = tanh(f64::from(*hu)) as f32;
    }
    let mut out = [0f64; NA];
    for (a, o) in out.iter_mut().enumerate() {
        *o = f64::from(m.bp[a]);
    }
    for (i, &v) in h2.iter().enumerate() {
        let r = i * NA;
        let vd = f64::from(v);
        for (a, o) in out.iter_mut().enumerate() {
            *o += vd * f64::from(m.wp[r + a]);
        }
    }
    out
}

/// policy.js `act(m, x, mask, ban, temperature)`: the best allowed action (first on ties), -1 when none; with a temperature > 0 a draw
/// from softmax(logits / temperature) over the allowed actions (`rnd`: Math.random).
pub fn act(
    m: &Model,
    x: &[f32],
    mask: &[bool; NA],
    ban: &[bool; NA],
    temperature: f64,
    rnd: &mut dyn Rand,
) -> (i32, [f64; NA]) {
    let l = logits(m, x);
    let mut best: i32 = -1;
    for a in 0..NA {
        if mask[a] && !ban[a] && (best < 0 || l[a] > l[best as usize]) {
            best = a as i32;
        }
    }
    // `!(temperature > 0)`: NaN is greedy too
    if best < 0 || temperature.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return (best, l);
    }
    let lb = l[best as usize];
    let mut w = [0f64; NA];
    let mut sum = 0.0;
    for a in 0..NA {
        if mask[a] && !ban[a] {
            w[a] = exp((l[a] - lb) / temperature);
            sum += w[a];
        }
    }
    let mut u = rnd.next() * sum;
    let mut pick = best;
    for (a, wa) in w.iter().enumerate() {
        if *wa <= 0.0 {
            continue;
        }
        u -= wa;
        if u <= 0.0 {
            pick = a as i32;
            break;
        }
    }
    (pick, l)
}
