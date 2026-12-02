//! Port of src/experts (docs/implemented/BOT-RUST-v1.md stage 3; docs/proposed/bot-rust/nav-experts.md): the trained experts and their loops.
//!
//! - `move3`: the learned cell-level walk (RL-MOVE-v3: spec, rules, obs, policy, view, walk, stats)
//! - `pit`: the open-pit station planner (model, policy)
//! - `route`: chunk-exit routing (the decision is aipcore::route; policy, router, stats)
//! - `features`, `policy`, `runner`, `space`: the v2 skill experts (`move`, `unstick`: EXPERTS-v1) over SkillSpace (the RL port's)
//! - `ground`: the ground above a stuck bot
//! - `jsx`: V8's `Math.exp` and the random source of the samplers
//!
//! The models are data: models/experts/*.json is read at run time ([`Models`]: the directory from AIPBOT_MODELS, else the repository's),
//! parsed once per process and shared; nothing is compiled in. Inference keeps the JS order of operations and its float32 / float64 choices
//! (move3's hidden layers are Float32Arrays, the pit's and the v2 experts' Float64Arrays).

pub mod features;
pub mod ground;
pub mod jsx;
pub mod move3;
pub mod pit;
pub mod policy;
pub mod route;
pub mod runner;
pub mod space;

use crate::proto::json::Json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The directory of the model files: AIPBOT_MODELS, else `<repo>/models/experts` next to this crate.
pub fn models_dir() -> PathBuf {
    match std::env::var_os("AIPBOT_MODELS") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/experts"),
    }
}

/// Reads and parses one JSON file (errors as text: a missing or damaged file never panics).
pub fn read_json(path: &Path) -> Result<Json, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Json::parse(&s).map_err(|e| format!("{}: {e:?}", path.display()))
}

/// The loaded models of a process (each read on first use; a file that is missing or does not fit the code is None, as the JS's
/// `defaultModel()` gives null and the caller then goes without it).
#[derive(Default)]
pub struct Models {
    dir: PathBuf,
    move3: OnceLock<Option<Arc<move3::policy::Model>>>,
    pit: OnceLock<Option<Arc<pit::policy::Model>>>,
    route: OnceLock<Arc<route::policy::Params>>,
    layout: OnceLock<Option<Arc<features::Layout>>>,
    skill: Mutex<Vec<(String, Option<Arc<policy::Model>>)>>,
}

impl Models {
    pub fn new(dir: PathBuf) -> Models {
        Models {
            dir,
            ..Models::default()
        }
    }
    /// The process-wide set over [`models_dir`].
    pub fn shared() -> &'static Models {
        static M: OnceLock<Models> = OnceLock::new();
        M.get_or_init(|| Models::new(models_dir()))
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    fn read(&self, name: &str) -> Result<Json, String> {
        read_json(&self.dir.join(name))
    }
    /// move3/policy.js `defaultModel()`
    pub fn move3(&self) -> Option<Arc<move3::policy::Model>> {
        self.move3
            .get_or_init(|| {
                self.read("move3.json")
                    .and_then(|d| move3::policy::load(&d))
                    .ok()
                    .map(Arc::new)
            })
            .clone()
    }
    /// pit/policy.js `defaultModel()`
    pub fn pit(&self) -> Option<Arc<pit::policy::Model>> {
        self.pit
            .get_or_init(|| {
                self.read("pit.json")
                    .and_then(|d| pit::policy::load(&d))
                    .ok()
                    .map(Arc::new)
            })
            .clone()
    }
    /// route/router.js `defaultModel()`: the trained policy, or the heuristic when the file is missing
    pub fn route(&self) -> Arc<route::policy::Params> {
        self.route
            .get_or_init(|| {
                Arc::new(
                    self.read("route.json")
                        .and_then(|d| route::policy::load(&d))
                        .unwrap_or_else(|_| route::policy::heuristic(route::policy::HIDDEN)),
                )
            })
            .clone()
    }
    /// models/experts/features.json (features.js's layout)
    pub fn layout(&self) -> Option<Arc<features::Layout>> {
        self.layout
            .get_or_init(|| {
                self.read("features.json")
                    .and_then(|d| features::Layout::from_json(&d))
                    .ok()
                    .map(Arc::new)
            })
            .clone()
    }
    /// index.js `expert(name)`: models/experts/<name>.json ('move', 'unstick')
    pub fn skill(&self, name: &str) -> Option<Arc<policy::Model>> {
        let mut l = self.skill.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, m)) = l.iter().find(|(n, _)| n == name) {
            return m.clone();
        }
        let ok = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        let m = if ok {
            self.read(&format!("{name}.json"))
                .and_then(|d| policy::load(&d))
                .ok()
                .map(Arc::new)
        } else {
            None
        };
        l.push((name.to_string(), m.clone()));
        m
    }
}
