//! src/experts/pit/policy.js: the scoring network (models/experts/pit.json): the same small MLP scores every candidate station from its
//! features and the chunk's context; the best allowed one is taken. Without a model the first candidate is taken (model.rs's greedy order).
//! Weights are f32, the hidden values doubles (the JS uses Float64Arrays here).

use super::model::{Obs, K, NF, NG};
use crate::proto::json::{b64_decode, Json};
use aipcore::jsmath::tanh;

#[derive(Clone, Debug)]
pub struct Model {
    pub hid: usize,
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
    pub ws: Vec<f32>,
    pub bs: Vec<f32>,
    pub name: Option<String>,
}

fn f32s(j: &Json, k: &str) -> Result<Vec<f32>, String> {
    let s = j
        .get(k)
        .str()
        .ok_or_else(|| format!("pit policy: no {k}"))?;
    let b = b64_decode(s).map_err(|_| format!("pit policy: {k} is not base64"))?;
    if b.len() % 4 != 0 {
        return Err(format!("pit policy: {k} has {} bytes", b.len()));
    }
    Ok(b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

/// policy.js `load(doc)`.
pub fn load(doc: &Json) -> Result<Model, String> {
    let (nf, ng, k) = (doc.get("nf").num(), doc.get("ng").num(), doc.get("k").num());
    if doc.get("kind").str() != Some("pit")
        || nf != Some(NF as f64)
        || ng != Some(NG as f64)
        || k != Some(K as f64)
    {
        return Err(format!(
            "pit policy: file is for nf {nf:?} ng {ng:?} k {k:?}, code has {NF} {NG} {K}"
        ));
    }
    let hid = doc
        .get("hid")
        .num()
        .filter(|h| *h >= 1.0 && h.fract() == 0.0 && *h <= 65536.0)
        .ok_or("pit policy: no hid")? as usize;
    let m = Model {
        hid,
        w1: f32s(doc, "w1")?,
        b1: f32s(doc, "b1")?,
        w2: f32s(doc, "w2")?,
        b2: f32s(doc, "b2")?,
        ws: f32s(doc, "ws")?,
        bs: f32s(doc, "bs")?,
        name: doc.get("meta").get("name").str().map(str::to_string),
    };
    if m.w1.len() != (NF + NG) * hid
        || m.w2.len() != hid * hid
        || m.ws.len() != hid
        || m.b1.len() < hid
        || m.b2.len() < hid
        || m.bs.is_empty()
    {
        return Err("pit policy: matrix sizes do not match".into());
    }
    Ok(m)
}

/// policy.js `scores(m, feats, glob)`.
pub fn scores(m: &Model, feats: &[f32], glob: &[f32]) -> [f64; K] {
    let h = m.hid;
    let mut out = [0f64; K];
    let mut g = vec![0f64; h];
    let mut h1 = vec![0f64; h];
    let mut h2 = vec![0f64; h];
    for (u, gu) in g.iter_mut().enumerate() {
        let mut a = f64::from(m.b1[u]);
        for j in 0..NG {
            a += f64::from(glob.get(j).copied().unwrap_or(0.0)) * f64::from(m.w1[(NF + j) * h + u]);
        }
        *gu = a;
    }
    for (k, o) in out.iter_mut().enumerate() {
        h1.copy_from_slice(&g);
        for i in 0..NF {
            let v = f64::from(feats.get(k * NF + i).copied().unwrap_or(0.0));
            if v == 0.0 {
                continue;
            }
            for (u, hu) in h1.iter_mut().enumerate() {
                *hu += v * f64::from(m.w1[i * h + u]);
            }
        }
        for hu in h1.iter_mut() {
            *hu = tanh(*hu);
        }
        for (u, hu) in h2.iter_mut().enumerate() {
            *hu = f64::from(m.b2[u]);
        }
        for (i, &v) in h1.iter().enumerate() {
            for (u, hu) in h2.iter_mut().enumerate() {
                *hu += v * f64::from(m.w2[i * h + u]);
            }
        }
        let mut s = f64::from(m.bs[0]);
        for (u, hu) in h2.iter().enumerate() {
            s += tanh(*hu) * f64::from(m.ws[u]);
        }
        *o = s;
    }
    out
}

/// policy.js `choose(m, obs, ban)`: the index of the best allowed candidate, or -1; without a model the first allowed one.
pub fn choose(m: Option<&Model>, obs: &Obs, ban: &[usize]) -> i32 {
    choose_raw(m, &obs.feats, &obs.glob, &obs.mask, ban)
}

/// [`choose`] over the raw arrays (the corpus records them).
pub fn choose_raw(
    m: Option<&Model>,
    feats: &[f32],
    glob: &[f32],
    mask: &[bool; K],
    ban: &[usize],
) -> i32 {
    let sc = m.map(|m| scores(m, feats, glob));
    let mut best: i32 = -1;
    for k in 0..K {
        if !mask[k] || ban.contains(&k) {
            continue;
        }
        let Some(sc) = sc.as_ref() else {
            return k as i32;
        };
        if best < 0 || sc[k] > sc[best as usize] {
            best = k as i32;
        }
    }
    best
}
