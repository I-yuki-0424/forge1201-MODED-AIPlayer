//! Shared by tests/pit_*.rs: the worlds of scripts/bot/pit_fixtures.js (kinds and names), cells as [x, y, z].
#![allow(dead_code)]

use aipbot::proto::json::Json;
use aipbot::skills::world::K;
use aipbot::work::jobs::pit::{PitWorld, C3};
use std::cell::RefCell;

pub struct W {
    pub x0: i32,
    pub y0: i32,
    pub z0: i32,
    pub nx: i32,
    pub ny: i32,
    pub nz: i32,
    pub k: RefCell<Vec<u8>>,
    pub n: RefCell<Vec<u8>>,
    pub names: Vec<Option<String>>,
}

pub fn kind_of(l: u8) -> K {
    match l {
        b'a' => K::Air,
        b's' => K::Solid,
        b'p' => K::Partial,
        b'w' => K::Water,
        b'l' => K::Liquid,
        b'd' => K::Danger,
        b'c' => K::Climb,
        _ => K::Unknown,
    }
}
pub fn letter_of(k: &str) -> u8 {
    match k {
        "air" => b'a',
        "solid" => b's',
        "partial" => b'p',
        "water" => b'w',
        "liquid" => b'l',
        "danger" => b'd',
        "climb" => b'c',
        _ => b'u',
    }
}

impl W {
    pub fn of(s: &Json, names: &Json) -> W {
        let n = |k: &str| s.get(k).num().unwrap_or(0.0) as i32;
        W {
            x0: n("x0"),
            y0: n("y0"),
            z0: n("z0"),
            nx: n("nx"),
            ny: n("ny"),
            nz: n("nz"),
            k: RefCell::new(s.get("k").str().unwrap_or("").as_bytes().to_vec()),
            n: RefCell::new(s.get("n").str().unwrap_or("").as_bytes().to_vec()),
            names: names
                .items()
                .iter()
                .map(|v| v.str().map(str::to_string))
                .collect(),
        }
    }
    pub fn idx(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (a, b, c) = (x - self.x0, y - self.y0, z - self.z0);
        if a < 0 || b < 0 || c < 0 || a >= self.nx || b >= self.ny || c >= self.nz {
            return None;
        }
        Some(((b * self.nz + c) * self.nx + a) as usize)
    }
    /// A cell changed (a replay's world diff): kind name and block name.
    pub fn set(&mut self, c: C3, kind: &str, name: Option<&str>) {
        let Some(i) = self.idx(c[0], c[1], c[2]) else {
            return;
        };
        let ni = match self.names.iter().position(|q| q.as_deref() == name) {
            Some(p) => p,
            None => {
                self.names.push(name.map(str::to_string));
                self.names.len() - 1
            }
        };
        self.k.borrow_mut()[i] = letter_of(kind);
        self.n.borrow_mut()[i] = 97 + ni as u8;
    }
}

impl PitWorld for W {
    fn kind(&self, x: i32, y: i32, z: i32) -> K {
        self.idx(x, y, z)
            .map_or(K::Unknown, |i| kind_of(self.k.borrow()[i]))
    }
    fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let i = self.idx(x, y, z)?;
        let ni = (self.n.borrow()[i] - 97) as usize;
        self.names.get(ni).cloned().flatten()
    }
}

pub fn c3(v: &Json) -> C3 {
    if let Json::Arr(a) = v {
        return [
            a.first().and_then(Json::num).unwrap_or(0.0) as i32,
            a.get(1).and_then(Json::num).unwrap_or(0.0) as i32,
            a.get(2).and_then(Json::num).unwrap_or(0.0) as i32,
        ];
    }
    [
        v.get("x").num().unwrap_or(0.0) as i32,
        v.get("y").num().unwrap_or(0.0) as i32,
        v.get("z").num().unwrap_or(0.0) as i32,
    ]
}
pub fn cells(v: &Json) -> Vec<C3> {
    v.items().iter().map(c3).collect()
}
