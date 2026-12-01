//! Port of src/build/pistons.js: a piston of the blueprint in the other phase (the same build, another moment of its machine) and what the
//! push or the pull makes of the cells in front of it. Pure.

use super::rules::vec_of;
use super::state::{self as S, St};
use super::target::Target;
use crate::work::pat::alt;

pub const PUSH_LIMIT: i32 = 12;

pub fn immovable(n: &str) -> bool {
    alt(
        n,
        &[
            "obsidian",
            "crying_obsidian",
            "bedrock",
            "barrier",
            "end_portal_frame",
            "enchanting_table",
            "ender_chest",
            "respawn_anchor",
            "reinforced_deepslate",
            "nether_portal",
            "end_portal",
            "end_gateway",
            "barrel",
            "hopper",
            "dropper",
            "dispenser",
            "furnace",
            "blast_furnace",
            "smoker",
            "beacon",
            "brewing_stand",
            "jukebox",
            "lectern",
            "spawner",
            "piston_head",
            "moving_piston",
        ],
        &["chest", "shulker_box", "_sign", "_banner"],
        &[],
    )
}
fn air(st: Option<&St>) -> bool {
    st.is_none_or(|s| S::is_air(S::bare(&s.name)))
}

/// A piston of the target: its cell index, its cell, its facing vector (None: the state's facing is no direction), sticky, extended.
#[derive(Clone, Debug, PartialEq)]
pub struct Piston {
    pub i: usize,
    pub at: [i32; 3],
    pub f: Option<[i32; 3]>,
    pub sticky: bool,
    pub extended: bool,
}

/// `pistonsOf(target)`.
pub fn pistons_of(t: &Target) -> Vec<Piston> {
    let mut out = Vec::new();
    for i in 0..t.n {
        if t.is_air(i) {
            continue;
        }
        let st = t.state_of(i);
        let n = S::bare(&st.name);
        if n != "piston" && n != "sticky_piston" {
            continue;
        }
        out.push(Piston {
            i,
            at: t.cell(i),
            f: st.prop("facing").and_then(vec_of),
            sticky: n == "sticky_piston",
            extended: st.prop("extended") == Some("true"),
        });
    }
    out
}

/// A cell in front of a piston as the other phase leaves it (None = air).
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseCell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub state: Option<St>,
}

/// `otherPhase(target, p)`: Ok(None) when the other phase is impossible; Err where JS throws (a piston whose facing is no direction).
pub fn other_phase(t: &Target, p: &Piston) -> Result<Option<Vec<PhaseCell>>, String> {
    let f =
        p.f.ok_or("Cannot read properties of undefined (reading '0')")?;
    let at = |k: i32| [p.at[0] + f[0] * k, p.at[1] + f[1] * k, p.at[2] + f[2] * k];
    let tt = |k: i32| {
        let c = at(k);
        t.at(c[0], c[1], c[2]).cloned()
    };
    let pc = |k: i32, state: Option<St>| {
        let c = at(k);
        PhaseCell {
            x: c[0],
            y: c[1],
            z: c[2],
            state,
        }
    };
    let mut hp = Vec::new();
    if let Some(fc) = t.state_of(p.i).prop("facing") {
        hp.push(("facing".to_string(), fc.to_string()));
    }
    hp.push((
        "type".to_string(),
        if p.sticky { "sticky" } else { "normal" }.to_string(),
    ));
    hp.push(("short".to_string(), "false".to_string()));
    let head = St {
        name: "piston_head".into(),
        props: hp,
    };
    if p.extended {
        let b = tt(2);
        let pulled = p.sticky
            && !air(b.as_ref())
            && b.as_ref().is_some_and(|b| !immovable(S::bare(&b.name)));
        return Ok(Some(vec![
            pc(1, if pulled { b.clone() } else { None }),
            pc(2, if pulled || air(b.as_ref()) { None } else { b }),
        ]));
    }
    let mut row = Vec::new();
    for k in 1..=PUSH_LIMIT + 1 {
        let Some(s) = tt(k) else { return Ok(None) };
        if air(Some(&s)) {
            row.push(k);
            break;
        }
        if immovable(S::bare(&s.name)) {
            return Ok(None);
        }
        row.push(k);
        if k == PUSH_LIMIT + 1 {
            return Ok(None);
        }
    }
    let mut out = vec![pc(1, Some(head))];
    for &k in row.iter().skip(1) {
        out.push(pc(k, tt(k - 1)));
    }
    Ok(Some(out))
}

/// `inOtherPhase(target, p, have)`: the cells when the world holds piston p in the other phase, else None.
pub fn in_other_phase(
    t: &Target,
    p: &Piston,
    have: &dyn Fn(i32, i32, i32) -> Option<St>,
) -> Result<Option<Vec<PhaseCell>>, String> {
    let Some(h) = have(p.at[0], p.at[1], p.at[2]) else {
        return Ok(None);
    };
    if S::bare(&h.name) != S::bare(&t.state_of(p.i).name) {
        return Ok(None);
    }
    let ext = h.prop("extended") == Some("true");
    if ext == p.extended {
        return Ok(None);
    }
    let Some(cells) = other_phase(t, p)? else {
        return Ok(None);
    };
    for c in &cells {
        let Some(w) = have(c.x, c.y, c.z) else {
            return Ok(None);
        };
        let wn = S::bare(&w.name);
        match &c.state {
            None => {
                if !S::is_air(wn) && wn != "moving_piston" {
                    return Ok(None);
                }
            }
            Some(s) if S::bare(&s.name) == "piston_head" => {
                if wn != "piston_head" && wn != "moving_piston" {
                    return Ok(None);
                }
            }
            Some(s) => {
                if !S::matches(s, &w) {
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(cells))
}
