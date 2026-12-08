//! Port of src/work/world/maps.js: a world's region files listed and decoded for the console's map, cached by file modification time, the
//! last complete picture kept while the server is saving a file. JS decodes in a worker thread and serialises calls through a promise
//! queue; here `region` is a plain call under one lock (the caller runs it off its bot threads), with the 400 ms second read as a sleep.

use super::dimensions;
use super::mca::{read_region, RegionMap};
use crate::work::ordmap::OrdMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The vanilla dimensions' region folders: the classic layout first, then the one of 26.x.
pub fn dims(d: &str) -> Option<[&'static str; 2]> {
    Some(match d {
        "overworld" => ["region", "dimensions/minecraft/overworld/region"],
        "nether" => ["DIM-1/region", "dimensions/minecraft/the_nether/region"],
        "end" => ["DIM1/region", "dimensions/minecraft/the_end/region"],
        _ => return None,
    })
}

/// A region file of the index: rx, rz, bytes, mtime (ms, floored).
#[derive(Clone, Debug, PartialEq)]
pub struct RegionFile {
    pub rx: i64,
    pub rz: i64,
    pub bytes: u64,
    pub mtime: f64,
}

/// A decoded region as served: its coordinates, the file's mtime (floored ms), the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub rx: i64,
    pub rz: i64,
    pub mtime: f64,
    pub map: Option<RegionMap>,
}

/// An error with the HTTP status the console answers with.
#[derive(Clone, Debug, PartialEq)]
pub struct MapError {
    pub status: u16,
    pub message: String,
}
fn bad(m: &str) -> MapError {
    MapError {
        status: 400,
        message: m.into(),
    }
}

fn mtime_ms(p: &Path) -> Option<(f64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64()
        * 1000.0;
    Some((t, m.len()))
}

struct Cached {
    mtime: f64,
    size: u64,
    data: Region,
}

pub struct MapStore {
    pub dir: Option<PathBuf>,
    pub cache_size: usize,
    state: Mutex<(OrdMap<String, Cached>, OrdMap<String, Region>)>,
    /// the wait before the second read of a short decode (400 ms in JS; tests shorten it)
    pub reread: Duration,
}

/// /^r\.(-?\d{1,7})\.(-?\d{1,7})\.mca$/
fn file_name(f: &str) -> Option<(i64, i64)> {
    let r = f.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (a, b) = r.split_once('.')?;
    let num = |s: &str| {
        let d = s.strip_prefix('-').unwrap_or(s);
        ((1..=7).contains(&d.len()) && d.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    Some((num(a)?, num(b)?))
}

impl MapStore {
    pub fn new(world_dir: Option<PathBuf>, cache_size: usize) -> MapStore {
        MapStore {
            dir: world_dir,
            cache_size,
            state: Mutex::new((OrdMap::new(), OrdMap::new())),
            reread: Duration::from_millis(400),
        }
    }
    /// `available`: the folder holds an overworld in either layout.
    pub fn available(&self) -> bool {
        self.dir.as_ref().is_some_and(|d| {
            dims("overworld").is_some_and(|l| l.iter().any(|x| d.join(x).exists()))
        })
    }
    /// `_dir(dim)`: the region folder of a dimension (a mod's dimension under dimensions/<ns>/<path>/region).
    pub fn dir_of(&self, dim: &str) -> Result<PathBuf, MapError> {
        let d = dimensions::canon(Some(dim))
            .ok_or_else(|| bad("dimension is overworld, nether, end or a dimension id"))?;
        let base = self.dir.clone().unwrap_or_default();
        if let Some(l) = dims(&d) {
            let all: Vec<PathBuf> = l.iter().map(|x| base.join(x)).collect();
            return Ok(all
                .iter()
                .find(|x| x.exists())
                .cloned()
                .unwrap_or_else(|| all[0].clone()));
        }
        // canon refused '..' and empty segments: the folder stays under dimensions/
        let (ns, rest) = d.split_once(':').unwrap_or((&d, ""));
        Ok(base.join("dimensions").join(ns).join(rest).join("region"))
    }
    /// `index(dim)`: the region files that hold data (more than 8192 bytes), by rz then rx.
    pub fn index(&self, dim: &str) -> Result<Vec<RegionFile>, MapError> {
        let d = self.dir_of(dim)?;
        let Ok(rd) = std::fs::read_dir(&d) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((rx, rz)) = file_name(&name) else {
                continue;
            };
            let Some((t, size)) = mtime_ms(&e.path()) else {
                continue;
            };
            if size > 8192 {
                out.push(RegionFile {
                    rx,
                    rz,
                    bytes: size,
                    mtime: t.floor(),
                });
            }
        }
        out.sort_by(|a, b| a.rz.cmp(&b.rz).then(a.rx.cmp(&b.rx)));
        Ok(out)
    }

    /// `region(dim, rx, rz, top)`: one decoded region, cached by the file's mtime and size; a decode with fewer chunks than the last good one is
    /// read once more, and when it is still short and the file was written less than 10 s ago the last complete picture is kept.
    pub fn region(
        &self,
        dim: &str,
        rx: f64,
        rz: f64,
        top: Option<f64>,
    ) -> Result<Region, MapError> {
        if let Some(t) = top {
            if !(t.fract() == 0.0 && (-64.0..=320.0).contains(&t)) {
                return Err(bad("top must be a whole number from -64 to 320"));
            }
        }
        if !(rx.fract() == 0.0 && rz.fract() == 0.0 && rx.abs() <= 1e6 && rz.abs() <= 1e6) {
            return Err(bad("bad region"));
        }
        let (rx, rz) = (rx as i64, rz as i64);
        let file = self.dir_of(dim)?.join(format!("r.{rx}.{rz}.mca"));
        let Some((mt, size)) = mtime_ms(&file) else {
            return Ok(Region {
                rx,
                rz,
                mtime: 0.0,
                map: None,
            });
        };
        let key = format!(
            "{dim}/{rx}/{rz}/{}",
            top.map(|t| (t as i64).to_string())
                .unwrap_or_else(|| "s".into())
        );
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // a fresh hit moves to the end (LRU); a stale entry keeps its place until it is replaced below (Map.set in place)
        if st
            .0
            .get(&key)
            .is_some_and(|h| h.mtime == mt && h.size == size)
        {
            if let Some(hit) = st.0.delete(&key) {
                let data = hit.data.clone();
                st.0.set(key, hit);
                return Ok(data);
            }
        }
        let top_i = top.map(|t| t as i32);
        let read = |f: &Path| {
            read_region(f, top_i).map_err(|m| MapError {
                status: 500,
                message: crate::build::ledger::utf16_head(&m, 200),
            })
        };
        let mut data = Region {
            rx,
            rz,
            mtime: mt.floor(),
            map: Some(read(&file)?),
        };
        let chunks = |r: &Region| r.map.as_ref().map_or(0, |m| m.chunks);
        if let Some(prev) = st.1.get(&key).cloned() {
            if chunks(&data) < chunks(&prev) {
                // wall: re-read of a region file the server process is writing, against its file mtime (filesystem time)
                std::thread::sleep(self.reread);
                let again = Region {
                    rx,
                    rz,
                    mtime: data.mtime,
                    map: Some(read(&file)?),
                };
                if chunks(&again) >= chunks(&data) {
                    data = again;
                }
                // wall: re-read of a region file the server process is writing, against its file mtime (filesystem time)
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs_f64() * 1000.0)
                    .unwrap_or(0.0);
                if chunks(&data) < chunks(&prev) && now - mt < 10000.0 {
                    data = Region {
                        mtime: mt.floor(),
                        ..prev.clone()
                    };
                }
            }
        }
        let prev_chunks = st.1.get(&key).map(chunks);
        if prev_chunks.is_none_or(|p| chunks(&data) >= p) {
            st.1.delete(&key);
            st.1.set(key.clone(), data.clone());
            while st.1.len() > self.cache_size * 2 {
                let Some(f) = st.1.first_key().cloned() else {
                    break;
                };
                st.1.delete(&f);
            }
        }
        st.0.set(
            key,
            Cached {
                mtime: mt,
                size,
                data: data.clone(),
            },
        );
        while st.0.len() > self.cache_size {
            let Some(f) = st.0.first_key().cloned() else {
                break;
            };
            st.0.delete(&f);
        }
        Ok(data)
    }
    /// `invalidate()`.
    pub fn invalidate(&self) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .clear();
    }
}
