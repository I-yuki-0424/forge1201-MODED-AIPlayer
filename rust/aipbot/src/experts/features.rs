//! src/experts/features.js (moe/features.py in JS): an observation (the simulator's, or SkillSpace's plus the scan fields of space.rs) ->
//! the context vector and the candidate rows of an expert. The layout comes from models/experts/features.json (data, read at run time).

use crate::proto::json::Json;
use aipcore::jsmath::{clip, min, round};
use std::collections::HashMap;

/// models/experts/features.json
#[derive(Clone, Debug)]
pub struct Layout {
    pub core: Vec<String>,
    pub groups: Vec<String>,
    pub cmds: Vec<String>,
    pub m: usize,
    pub t: usize,
    pub k: usize,
    pub n_cmd: usize,
    pub n_cat: usize,
    pub n_reason: usize,
    pub grid_layers: usize,
    pub ctx_dim: usize,
    pub cand_dim: usize,
}

impl Layout {
    pub fn from_json(j: &Json) -> Result<Layout, String> {
        let strs = |k: &str| -> Result<Vec<String>, String> {
            let a = j.get(k);
            if !matches!(a, Json::Arr(_)) {
                return Err(format!("features.json: no {k}"));
            }
            a.items()
                .iter()
                .map(|v| {
                    v.str()
                        .map(str::to_string)
                        .ok_or(format!("features.json: {k}"))
                })
                .collect()
        };
        let n = |k: &str| -> Result<usize, String> {
            j.get(k)
                .num()
                .filter(|v| *v >= 0.0 && v.fract() == 0.0 && *v < 1e6)
                .map(|v| v as usize)
                .ok_or(format!("features.json: no {k}"))
        };
        Ok(Layout {
            core: strs("core")?,
            groups: strs("groups")?,
            cmds: strs("cmds")?,
            m: n("M")?,
            t: n("T")?,
            k: n("K")?,
            n_cmd: n("N_CMD")?,
            n_cat: n("N_CAT")?,
            n_reason: n("N_REASON")?,
            grid_layers: n("GRID_LAYERS")?,
            ctx_dim: n("ctx_dim")?,
            cand_dim: n("cand_dim")?,
        })
    }
    pub fn ng(&self) -> usize {
        self.groups.len()
    }
    /// target row width: dx, dy, dz, dist, present, group one-hot
    pub fn tgt(&self) -> usize {
        5 + self.ng()
    }
    pub fn ncore(&self) -> usize {
        self.core.len()
    }
    /// CMD[name]
    pub fn cmd(&self, name: &str) -> Option<usize> {
        self.cmds.iter().position(|c| c == name)
    }
}

/// An observation as features.js reads it (field names of the simulator / SkillSpace).
#[derive(Clone, Debug, Default)]
pub struct Obs {
    pub self_: Vec<f64>,
    pub clock: Vec<f64>,
    pub inv_item: Vec<i64>,
    pub inv_count: Vec<f64>,
    pub grid: Vec<f64>,
    pub view_cat: Vec<i64>,
    pub view_dist: Vec<f64>,
    pub view_item: Vec<i64>,
    pub ent_feat: Vec<Vec<f64>>,
    pub last_reason: f64,
    pub dt_ticks: f64,
    /// NG * M * 5, or None (no scan)
    pub scan: Option<Vec<f64>>,
    pub cand_cmd: Vec<i64>,
    pub cand_item: Vec<i64>,
    pub cand_mask: Vec<bool>,
    pub cand_ent: Vec<f64>,
    pub cand_feat: Vec<Vec<f64>>,
    pub cand_seen: Option<Vec<f64>>,
    pub cand_scan: Option<Vec<Vec<f64>>>,
}

fn nums(j: &Json) -> Vec<f64> {
    j.items().iter().map(|v| v.num().unwrap_or(0.0)).collect()
}
fn ints(j: &Json) -> Vec<i64> {
    j.items()
        .iter()
        .map(|v| v.num().map_or(0, |n| n as i64))
        .collect()
}

impl Obs {
    /// From the JSON of a recorded observation (golden files, fixtures).
    pub fn from_json(o: &Json) -> Obs {
        let opt_rows = |k: &str| -> Option<Vec<Vec<f64>>> {
            match o.get(k) {
                Json::Arr(a) => Some(a.iter().map(nums).collect()),
                _ => None,
            }
        };
        Obs {
            self_: nums(o.get("self")),
            clock: nums(o.get("clock")),
            inv_item: ints(o.get("inv_item")),
            inv_count: nums(o.get("inv_count")),
            grid: nums(o.get("grid")),
            view_cat: ints(o.get("view_cat")),
            view_dist: nums(o.get("view_dist")),
            view_item: ints(o.get("view_item")),
            ent_feat: o.get("ent_feat").items().iter().map(nums).collect(),
            last_reason: o.get("last_reason").num().unwrap_or(0.0),
            dt_ticks: o.get("dt_ticks").num().unwrap_or(0.0),
            scan: match o.get("scan") {
                Json::Arr(_) => Some(nums(o.get("scan"))),
                _ => None,
            },
            cand_cmd: ints(o.get("cand_cmd")),
            cand_item: ints(o.get("cand_item")),
            cand_mask: o
                .get("cand_mask")
                .items()
                .iter()
                .map(|v| {
                    v.bool()
                        .unwrap_or_else(|| v.num().is_some_and(|n| n != 0.0))
                })
                .collect(),
            cand_ent: nums(o.get("cand_ent")),
            cand_feat: o.get("cand_feat").items().iter().map(nums).collect(),
            cand_seen: match o.get("cand_seen") {
                Json::Arr(_) => Some(nums(o.get("cand_seen"))),
                _ => None,
            },
            cand_scan: opt_rows("cand_scan"),
        }
    }
}

/// Per-vocabulary tables (features.js `tablesFor`): item index -> core slot (NCORE = other), log / planks flags, scan group (-1 none).
pub struct Tables {
    pub core_of: Vec<usize>,
    pub is_log: Vec<bool>,
    pub is_planks: Vec<bool>,
    pub group_of: Vec<i32>,
}

pub fn tables_for(l: &Layout, names: &[String]) -> Tables {
    let nc = l.ncore();
    let mut t = Tables {
        core_of: vec![nc; names.len()],
        is_log: vec![false; names.len()],
        is_planks: vec![false; names.len()],
        group_of: vec![-1; names.len()],
    };
    for (i, n) in names.iter().enumerate() {
        if let Some(c) = l.core.iter().position(|c| c == n) {
            t.core_of[i] = c;
        }
        t.is_log[i] = n.ends_with("_log") || n.ends_with("_stem");
        t.is_planks[i] = n.ends_with("_planks");
        if t.is_log[i] {
            t.group_of[i] = 0;
        } else if n == "coal_ore" || n == "deepslate_coal_ore" {
            t.group_of[i] = 1;
        } else if n == "iron_ore" || n == "deepslate_iron_ore" {
            t.group_of[i] = 2;
        }
    }
    if !t.core_of.is_empty() {
        t.core_of[0] = nc;
    }
    t
}

/// `t.coreOf[i]`: None where the JS reads `undefined` (an index past the vocabulary: the write that follows is a no-op there).
fn core_at(t: &Tables, i: i64) -> Option<usize> {
    usize::try_from(i)
        .ok()
        .and_then(|i| t.core_of.get(i).copied())
}

fn at<T: Copy + Default>(v: &[T], i: i64) -> T {
    usize::try_from(i)
        .ok()
        .and_then(|i| v.get(i).copied())
        .unwrap_or_default()
}

/// `inventory(o)`: (item index, count) in first-seen order (a JS Map), counts `Math.round(count * 64)` summed.
pub fn inventory(o: &Obs) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = Vec::new();
    for (k, &i) in o.inv_item.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let n = round(o.inv_count.get(k).copied().unwrap_or(0.0) * 64.0);
        match out.iter_mut().find(|x| x.0 == i) {
            Some(x) => x.1 += n,
            None => out.push((i, 0.0 + n)),
        }
    }
    out
}

/// `targets(o, rel, anon)`: the T nearest scanned cells of the groups in `rel`, rows flattened, and the group of the nearest (or -1).
pub fn targets(l: &Layout, o: &Obs, rel: &[usize], anon: bool) -> (Vec<f64>, i32) {
    let tg = l.tgt();
    let mut out = vec![0f64; l.t * tg];
    let Some(scan) = o.scan.as_ref() else {
        return (out, -1);
    };
    if rel.is_empty() {
        return (out, -1);
    }
    let mut rows: Vec<(f64, usize, usize)> = Vec::new();
    for &g in rel {
        for m in 0..l.m {
            let b = (g * l.m + m) * 5;
            if scan.get(b + 4).copied().unwrap_or(0.0) > 0.0 {
                rows.push((scan.get(b + 3).copied().unwrap_or(0.0), g, b));
            }
        }
    }
    // stable: ties keep the group order of `rel`
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (i, r) in rows.iter().take(l.t).enumerate() {
        for j in 0..5 {
            out[i * tg + j] = scan.get(r.2 + j).copied().unwrap_or(0.0);
        }
        if !anon {
            out[i * tg + 5 + r.1] = 1.0;
        }
    }
    (out, rows.first().map_or(-1, |r| r.1 as i32))
}

/// `ctx(o, names, rel, anon)`: the context vector (length ctx_dim). Err when the parts do not add up to it (the JS throws).
pub fn ctx(
    l: &Layout,
    o: &Obs,
    names: &[String],
    rel: &[usize],
    anon: bool,
) -> Result<Vec<f64>, String> {
    let t = tables_for(l, names);
    let nc = l.ncore();
    let n_cat = l.n_cat;
    let mut inv = vec![0f64; nc + 1];
    let (mut logs, mut planks) = (0.0, 0.0);
    for (i, n) in inventory(o) {
        if let Some(v) = core_at(&t, i).and_then(|ci| inv.get_mut(ci)) {
            *v += n;
        }
        if at(&t.is_log, i) {
            logs += n;
        }
        if at(&t.is_planks, i) {
            planks += n;
        }
    }
    for v in inv.iter_mut() {
        *v = min(*v / 64.0, 1.0);
    }
    let tot = [min(logs / 64.0, 1.0), min(planks / 64.0, 1.0)];
    let per = o.grid.len() as f64 / l.grid_layers as f64;
    let mut hist = vec![0f64; l.grid_layers * n_cat];
    let per_n = per as usize;
    for li in 0..l.grid_layers {
        for j in 0..per_n {
            let g = o.grid.get(li * per_n + j).copied().unwrap_or(0.0);
            let c = clip(g, 0.0, (n_cat - 1) as f64) as usize;
            hist[li * n_cat + c] += 1.0 / aipcore::jsmath::max(per, 1.0);
        }
    }
    let n = o.view_cat.len();
    let mut cat_cnt = vec![0f64; n_cat];
    let mut cat_min = vec![1f64; n_cat];
    let mut item_cnt = vec![0f64; nc + 1];
    let mut item_min = vec![1f64; nc + 1];
    for r in 0..n {
        let c = o.view_cat[r];
        let d = o.view_dist.get(r).copied().unwrap_or(0.0);
        let it = o.view_item.get(r).copied().unwrap_or(0);
        cat_cnt[clip(c as f64, 0.0, (n_cat - 1) as f64) as usize] += 1.0 / n as f64;
        if it == 0 && c == 0 {
            continue;
        }
        if let Ok(ci) = usize::try_from(c.min(n_cat as i64 - 1)) {
            cat_min[ci] = min(cat_min[ci], d);
        }
        if let Some(k) = core_at(&t, it).filter(|k| *k < item_cnt.len()) {
            item_cnt[k] += 1.0 / n as f64;
            item_min[k] = min(item_min[k], d);
        }
    }
    let ent: Vec<f64> = o.ent_feat.iter().flatten().copied().collect();
    let mut reason = vec![0f64; l.n_reason];
    let ri = (o.last_reason.trunc() as i64).min(l.n_reason as i64 - 1);
    if let Ok(ri) = usize::try_from(ri) {
        reason[ri] = 1.0;
    }
    let mut relv = vec![0f64; l.ng()];
    if !anon {
        for &g in rel {
            if let Some(v) = relv.get_mut(g) {
                *v = 1.0;
            }
        }
    }
    let (tg, _) = targets(l, o, rel, anon);
    let dt = [min(o.dt_ticks / 100.0, 5.0)];
    let parts: [&[f64]; 14] = [
        &o.self_, &o.clock, &inv, &tot, &hist, &cat_cnt, &cat_min, &item_cnt, &item_min, &ent,
        &reason, &dt, &relv, &tg,
    ];
    let total: usize = parts.iter().map(|p| p.len()).sum();
    if total != l.ctx_dim {
        return Err(format!(
            "ctx has {total} numbers, the model wants {}",
            l.ctx_dim
        ));
    }
    Ok(parts.concat())
}

/// `cands(o, names, rel, anon, actions)`: the K candidate rows (row-major) and the mask. `actions`: the command indices the expert may use
/// (wait is always allowed); walking to or mining a log / coal / iron block of a group not in `rel` is masked.
pub fn cands(
    l: &Layout,
    o: &Obs,
    names: &[String],
    rel: &[usize],
    anon: bool,
    actions: Option<&[usize]>,
) -> (Vec<f64>, Vec<bool>) {
    let t = tables_for(l, names);
    let (k_n, cd) = (l.k, l.cand_dim);
    let mut out = vec![0f64; k_n * cd];
    let mut mask = vec![false; k_n];
    let inv: HashMap<i64, f64> = inventory(o).into_iter().collect();
    let base = l.n_cmd + l.ncore() + 1;
    let rel_nat: Vec<i32> = rel.iter().filter(|g| **g < 3).map(|g| *g as i32).collect();
    let wait = l.cmd("wait").map_or(-1, |w| w as i64);
    let allow = |c: i64| actions.is_none_or(|a| c == wait || a.iter().any(|x| *x as i64 == c));
    let (_, g) = targets(l, o, rel, anon);
    for (k, mk) in mask.iter_mut().enumerate() {
        let cmd = o.cand_cmd.get(k).copied().unwrap_or(0);
        let item = o.cand_item.get(k).copied().unwrap_or(0);
        let mut ok = o.cand_mask.get(k).copied().unwrap_or(false) && cmd > 0;
        if ok && !allow(cmd) {
            ok = false;
        }
        let grp = if usize::try_from(item).is_ok_and(|i| i < t.group_of.len()) {
            t.group_of[item as usize]
        } else {
            -1
        };
        if ok && (cmd == 1 || cmd == 2) && grp >= 0 && !rel_nat.contains(&grp) {
            ok = false;
        }
        *mk = ok;
        if !ok {
            continue;
        }
        let row = k * cd;
        out[row + clip(cmd as f64, 0.0, (l.n_cmd - 1) as f64) as usize] = 1.0;
        if let Some(c) = core_at(&t, item).and_then(|ci| out.get_mut(row + l.n_cmd + ci)) {
            *c = 1.0;
        }
        out[row + base] = if o.cand_ent.get(k).copied().unwrap_or(0.0) > 0.0 {
            1.0
        } else {
            0.0
        };
        let f = o.cand_feat.get(k);
        for j in 0..8 {
            out[row + base + 1 + j] = f.and_then(|f| f.get(j)).copied().unwrap_or(f64::NAN);
        }
        out[row + base + 9] = if item != 0 {
            min(inv.get(&item).copied().unwrap_or(0.0) / 64.0, 1.0)
        } else {
            0.0
        };
        if let Some(s) = o.cand_seen.as_ref() {
            out[row + base + 10] = s.get(k).copied().unwrap_or(f64::NAN);
        }
        if let Some(s) = o.cand_scan.as_ref() {
            if !rel.is_empty() && g >= 0 {
                out[row + base + 11] = s
                    .get(k)
                    .and_then(|r| r.get(g as usize))
                    .copied()
                    .unwrap_or(f64::NAN);
            }
        }
    }
    (out, mask)
}
