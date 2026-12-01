//! src/experts/policy.js: a trained candidate-scoring policy (moe/policy.py) with weights from models/experts/<name>.json (moe/export.py):
//! context -> two tanh layers -> h; every candidate row -> two tanh layers -> c_k; score_k = s2(tanh(s1([c_k, c_k * h]))); value =
//! v2(tanh(v1(h))). Doubles throughout, the JS order of every sum.

use super::jsx::{exp, Rand};
use crate::proto::json::Json;
use aipcore::jsmath::tanh;

pub const NEG: f64 = -1e9;

#[derive(Clone, Debug)]
pub struct Layer {
    pub n_in: usize,
    pub n_out: usize,
    pub w: Vec<f64>,
    pub b: Vec<f64>,
}

/// policy.js `layer(l)`: w is [nIn][nOut].
fn layer(l: &Json) -> Result<Layer, String> {
    let rows = l.get("w").items();
    let n_in = rows.len();
    let n_out = rows.first().map_or(0, |r| r.items().len());
    if n_in == 0 || n_out == 0 {
        return Err("expert policy: an empty layer".into());
    }
    let mut w = Vec::with_capacity(n_in * n_out);
    for r in rows {
        let r = r.items();
        if r.len() != n_out {
            return Err("expert policy: a ragged layer".into());
        }
        for v in r {
            w.push(v.num().ok_or("expert policy: a weight is not a number")?);
        }
    }
    let b: Vec<f64> = l
        .get("b")
        .items()
        .iter()
        .map(|v| v.num().ok_or("expert policy: a bias is not a number"))
        .collect::<Result<_, _>>()?;
    if b.len() < n_out {
        return Err("expert policy: bias too short".into());
    }
    Ok(Layer { n_in, n_out, w, b })
}

/// y = x W + b at `off`, optionally tanh (zero inputs are skipped as in the JS).
#[allow(clippy::needless_range_loop)]
fn dense(l: &Layer, x: &[f64], off: usize, act: bool, out: &mut [f64]) {
    out[..l.n_out].copy_from_slice(&l.b[..l.n_out]);
    for i in 0..l.n_in {
        let xi = x.get(off + i).copied().unwrap_or(f64::NAN);
        if xi == 0.0 {
            continue;
        }
        let row = i * l.n_out;
        for j in 0..l.n_out {
            out[j] += xi * l.w[row + j];
        }
    }
    if act {
        for v in out[..l.n_out].iter_mut() {
            *v = tanh(*v);
        }
    }
}

/// The model of one expert (policy.js `load`): the exported document's fields and the eight layers.
#[derive(Clone, Debug)]
pub struct Model {
    pub hidden: usize,
    pub ctx_dim: usize,
    pub cand_dim: usize,
    pub reach: f64,
    pub max_steps: f64,
    pub rel: Vec<usize>,
    pub anon: bool,
    pub actions: Option<Vec<usize>>,
    c1: Layer,
    c2: Layer,
    k1: Layer,
    k2: Layer,
    s1: Layer,
    s2: Layer,
    v1: Layer,
    v2: Layer,
}

pub fn load(doc: &Json) -> Result<Model, String> {
    let p = doc.get("params");
    let l = |k: &str| layer(p.get(k));
    let usz = |k: &str| {
        doc.get(k)
            .num()
            .filter(|v| *v >= 0.0 && v.fract() == 0.0 && *v < 1e7)
            .map(|v| v as usize)
            .ok_or(format!("expert policy: no {k}"))
    };
    let m = Model {
        hidden: usz("hidden")?,
        ctx_dim: usz("ctx_dim")?,
        cand_dim: usz("cand_dim")?,
        reach: doc.get("reach").num().unwrap_or(f64::NAN),
        max_steps: doc.get("max_steps").num().unwrap_or(f64::NAN),
        rel: doc
            .get("rel")
            .items()
            .iter()
            .filter_map(|v| v.num().map(|n| n as usize))
            .collect(),
        anon: doc.get("anon").bool().unwrap_or(false),
        actions: match doc.get("actions") {
            Json::Arr(a) => Some(
                a.iter()
                    .filter_map(|v| v.num().map(|n| n as usize))
                    .collect(),
            ),
            _ => None,
        },
        c1: l("c1")?,
        c2: l("c2")?,
        k1: l("k1")?,
        k2: l("k2")?,
        s1: l("s1")?,
        s2: l("s2")?,
        v1: l("v1")?,
        v2: l("v2")?,
    };
    let h = m.hidden;
    if m.c1.n_out != h
        || m.c2.n_out != h
        || m.k1.n_out != h
        || m.k2.n_out != h
        || m.s1.n_in != 2 * h
        || m.s1.n_out != h
        || m.v1.n_out != h
        || m.s2.n_out < 1
        || m.v2.n_out < 1
    {
        return Err("expert policy: layer sizes do not match `hidden`".into());
    }
    Ok(m)
}

/// policy.js `forward(model, ctx, cand, mask)`: logits (NEG where masked) and the value.
pub fn forward(m: &Model, ctx: &[f64], cand: &[f64], mask: &[bool]) -> (Vec<f64>, f64) {
    let h = m.hidden;
    let (mut t1, mut hv, mut v1, mut v2) = (vec![0.0; h], vec![0.0; h], vec![0.0; h], vec![0.0; 1]);
    dense(&m.c1, ctx, 0, true, &mut t1);
    dense(&m.c2, &t1, 0, true, &mut hv);
    dense(&m.v1, &hv, 0, true, &mut v1);
    dense(&m.v2, &v1, 0, false, &mut v2);
    let (mut a, mut c, mut s_in, mut s, mut o) = (
        vec![0.0; h],
        vec![0.0; h],
        vec![0.0; 2 * h],
        vec![0.0; h],
        vec![0.0; 1],
    );
    let mut logits = vec![0.0; mask.len()];
    for (k, lk) in logits.iter_mut().enumerate() {
        if !mask[k] {
            *lk = NEG;
            continue;
        }
        dense(&m.k1, cand, k * m.cand_dim, true, &mut a);
        dense(&m.k2, &a, 0, true, &mut c);
        for j in 0..h {
            s_in[j] = c[j];
            s_in[h + j] = c[j] * hv[j];
        }
        dense(&m.s1, &s_in, 0, true, &mut s);
        dense(&m.s2, &s, 0, false, &mut o);
        *lk = o[0];
    }
    (logits, v2[0])
}

/// policy.js `choose(logits, mask, {sample, rnd})`: the greedy index, or a draw from softmax(logits); -1 when nothing is allowed.
#[allow(clippy::needless_range_loop)]
pub fn choose(logits: &[f64], mask: &[bool], sample: bool, rnd: &mut dyn Rand) -> i32 {
    let mut best: i32 = -1;
    for k in 0..logits.len() {
        if mask.get(k).copied().unwrap_or(false) && (best < 0 || logits[k] > logits[best as usize])
        {
            best = k as i32;
        }
    }
    if best < 0 || !sample {
        return best;
    }
    let lb = logits[best as usize];
    let mut z = 0.0;
    let mut p = Vec::with_capacity(logits.len());
    for k in 0..logits.len() {
        let e = if mask.get(k).copied().unwrap_or(false) {
            exp(logits[k] - lb)
        } else {
            0.0
        };
        p.push(e);
        z += e;
    }
    let mut r = rnd.next() * z;
    for (k, pk) in p.iter().enumerate() {
        r -= pk;
        if r <= 0.0 && *pk > 0.0 {
            return k as i32;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experts::jsx::Draws;

    /// test_experts_pure.js "masked candidates never win and sampling stays inside the mask"
    #[test]
    fn masked_never_win() {
        let logits = [0.1, 5.0, -2.0, 3.0];
        let mask = [true, false, true, true];
        let mut d = Draws(Default::default());
        assert_eq!(choose(&logits, &mask, false, &mut d), 3);
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..400 {
            let mut r = Draws(vec![(i as f64 + 0.5) / 400.0].into());
            seen.insert(choose(&logits, &mask, true, &mut r));
        }
        assert!(
            !seen.contains(&1) && seen.contains(&3) && seen.contains(&0),
            "{seen:?}"
        );
        assert_eq!(choose(&logits, &[false; 4], false, &mut d), -1);
    }
}
