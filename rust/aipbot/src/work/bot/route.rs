//! src/work/bot/route.js: routes across dimensions through tagged gates (sites of purpose `portal` with a `twin` or `leads`), and the
//! Nether shortcut for a long overworld walk. Pure planning; the walks and the crossing are the env's.

use crate::work::sites::{Site, Sites};

pub const SCALE: f64 = 8.0;

fn hd(a: (f64, f64), b: (f64, f64)) -> f64 {
    aipcore::jsmath::hypot2(a.0 - b.0, a.1 - b.1)
}
fn xz(s: &Site) -> (f64, f64) {
    (f64::from(s.x), f64::from(s.z))
}
fn dim_of(s: &Site) -> &str {
    s.dim
        .as_deref()
        .filter(|d| !d.is_empty())
        .unwrap_or("overworld")
}

/// route.js `leadsTo(sites, g)`
pub fn leads_to(sites: &Sites, g: &Site) -> Option<String> {
    if let Some(t) = g.twin.as_deref().filter(|t| !t.is_empty()) {
        if let Some(tw) = sites.get(t) {
            return Some(dim_of(tw).to_string());
        }
    }
    g.leads.clone().filter(|l| !l.is_empty())
}

/// route.js `gates(sites, dim)`
pub fn gates(sites: &Sites, dim: &str) -> Vec<Site> {
    sites
        .list()
        .into_iter()
        .filter(|s| s.purpose == "portal" && dim_of(s) == dim && leads_to(sites, s).is_some())
        .cloned()
        .collect()
}

/// route.js `gateTo(sites, dim, toDim, p)`: the nearest gate of `dim` that leads to `to_dim`.
pub fn gate_to(sites: &Sites, dim: &str, to_dim: &str, p: (f64, f64)) -> Option<Site> {
    let mut g: Vec<Site> = gates(sites, dim)
        .into_iter()
        .filter(|g| leads_to(sites, g).as_deref() == Some(to_dim))
        .collect();
    g.sort_by(|a, b| hd(xz(a), p).total_cmp(&hd(xz(b), p)));
    g.into_iter().next()
}

/// A place with a dimension (`{dim, x, y?, z}`).
#[derive(Clone, Debug, PartialEq)]
pub struct At {
    pub dim: String,
    pub x: f64,
    pub y: Option<f64>,
    pub z: f64,
}

/// One step of a route.
#[derive(Clone, Debug, PartialEq)]
pub enum RouteStep {
    Walk { at: At, gate: bool },
    Cross(String),
}

/// route.js `plan(sites, from, to, {viaNether})`: the steps, or None when no gate leads where it must.
pub fn plan(sites: &Sites, from: &At, to: &At, via_nether: bool) -> Option<Vec<RouteStep>> {
    let walk = |dim: &str, x: f64, y: Option<f64>, z: f64, gate: bool| RouteStep::Walk {
        at: At {
            dim: dim.to_string(),
            x,
            y,
            z,
        },
        gate,
    };
    if from.dim == to.dim {
        if via_nether && from.dim == "overworld" {
            if let Some(a) = gate_to(sites, "overworld", "nether", (from.x, from.z)) {
                if let Some(a_twin) = a.twin.as_deref().and_then(|t| sites.get(t)) {
                    if let Some(b) =
                        gate_to(sites, "nether", "overworld", (to.x / SCALE, to.z / SCALE))
                    {
                        if let Some(b_twin) = b.twin.as_deref().and_then(|t| sites.get(t)) {
                            let direct = hd((from.x, from.z), (to.x, to.z));
                            let cost = hd((from.x, from.z), xz(&a))
                                + hd(xz(a_twin), xz(&b))
                                + hd(xz(b_twin), (to.x, to.z));
                            if cost < 0.7 * direct {
                                return Some(vec![
                                    walk(
                                        "overworld",
                                        f64::from(a.x),
                                        Some(f64::from(a.y)),
                                        f64::from(a.z),
                                        true,
                                    ),
                                    RouteStep::Cross(a.name.clone()),
                                    walk(
                                        "nether",
                                        f64::from(b.x),
                                        Some(f64::from(b.y)),
                                        f64::from(b.z),
                                        true,
                                    ),
                                    RouteStep::Cross(b.name.clone()),
                                    walk("overworld", to.x, to.y, to.z, false),
                                ]);
                            }
                        }
                    }
                }
            }
        }
        return Some(vec![walk(&to.dim, to.x, to.y, to.z, false)]);
    }
    let g = gate_to(sites, &from.dim, &to.dim, (from.x, from.z))?;
    Some(vec![
        walk(
            &from.dim,
            f64::from(g.x),
            Some(f64::from(g.y)),
            f64::from(g.z),
            true,
        ),
        RouteStep::Cross(g.name.clone()),
        walk(&to.dim, to.x, to.y, to.z, false),
    ])
}
