//! The build's unit of work (src/build/job.js, survey.js: the task objects): its kind, its cell, the fields the survey, the claim and the
//! report add to it. JS tasks are plain objects shared by reference between `job.tasks`, the buckets, `untemps`, `parkedTk` and the claim's
//! lists; identity (`job.tasks.get(tk.k) === tk`) decides whether a bucket entry is still live, so a task is a [`TaskRef`] (one shared,
//! mutable value; `ptr_eq` is JS's `===`). A claim's batch entries are copies (`{...tk, way}`): [`Claimed`].

use super::state::St;
use std::sync::{Arc, Mutex, MutexGuard};

/// `tk.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Seal,
    Fill,
    Clear,
    Place,
    Fix,
    Scaffold,
    Pour,
    Ignite,
    Contents,
    Untemp,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Seal => "seal",
            Kind::Fill => "fill",
            Kind::Clear => "clear",
            Kind::Place => "place",
            Kind::Fix => "fix",
            Kind::Scaffold => "scaffold",
            Kind::Pour => "pour",
            Kind::Ignite => "ignite",
            Kind::Contents => "contents",
            Kind::Untemp => "untemp",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "seal" => Kind::Seal,
            "fill" => Kind::Fill,
            "clear" => Kind::Clear,
            "place" => Kind::Place,
            "fix" => Kind::Fix,
            "scaffold" => Kind::Scaffold,
            "pour" => Kind::Pour,
            "ignite" => Kind::Ignite,
            "contents" => Kind::Contents,
            "untemp" => Kind::Untemp,
            _ => return None,
        })
    }
    /// job.js `STAGE_OF[kind]`.
    pub fn stage(self) -> Stage {
        match self {
            Kind::Seal | Kind::Fill | Kind::Clear => Stage::Prepare,
            Kind::Place | Kind::Fix | Kind::Scaffold => Stage::Place,
            Kind::Pour | Kind::Ignite | Kind::Contents => Stage::Late,
            Kind::Untemp => Stage::Cleanup,
        }
    }
    /// `place` or `fix` (the kinds the window and the machine rule hold).
    pub fn placing(self) -> bool {
        matches!(self, Kind::Place | Kind::Fix)
    }
}

/// A build stage (job.js `ORDER` plus the survey and settle states).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Survey,
    Prepare,
    Place,
    Late,
    Cleanup,
    Settle,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Survey => "survey",
            Stage::Prepare => "prepare",
            Stage::Place => "place",
            Stage::Late => "late",
            Stage::Cleanup => "cleanup",
            Stage::Settle => "settle",
        }
    }
    /// job.js `ORDER`.
    pub const ORDER: [Stage; 4] = [Stage::Prepare, Stage::Place, Stage::Late, Stage::Cleanup];
}

/// A fix task's clicks (survey.js `clicksFor`): how many, and the look a fence gate's click needs (`{h: facing}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub clicks: f64,
    pub look_h: Option<Option<String>>,
}

/// One task. Fields a JS task lacks are `None` / `false` here; the JS reads them by truthiness.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// `k`: 'x,y,z', `portal@x,y,z` (ignite) or the container goal's key (contents)
    pub k: String,
    pub kind: Kind,
    /// the target cell index, -1 outside the box (seal, scaffold, untemp)
    pub i: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// the survey's own wanted state (a piston's other phase: `want`)
    pub want: Option<St>,
    /// place: a wrong block stands in the cell (`wrong`)
    pub wrong: bool,
    /// fix: `clicks`, `look`
    pub fix: Option<Fix>,
    /// ignite: the portal (index into `Target::portals`)
    pub portal: Option<usize>,
    /// seal: the fluid is a waterlogged block (`waterlogged`)
    pub waterlogged: bool,
    /// untemp: turned into terrain (`convert`)
    pub convert: bool,
    /// `stageAs`
    pub stage_as: Option<Stage>,
    /// `after`: the kind a clear turns into once the cell is empty
    pub after: Option<Kind>,
    /// `waitFor`: a task key this one waits for
    pub wait_for: Option<String>,
    /// `unblock`: the closed cell a dig-out opens
    pub unblock: Option<String>,
    /// `digBy`: the bots that get the block back (None: any)
    pub dig_by: Option<Vec<String>>,
    /// `loses`: the item a dig-out costs
    pub loses: Option<String>,
    /// scaffold: the task key it was put there for (`for`)
    pub for_: Option<String>,
    /// scaffold of a support cycle: the cell index (`cycle`)
    pub cycle: Option<usize>,
    /// `lowSince`
    pub low_since: Option<f64>,
    /// contents: the goal (index into `Target::contents`)
    pub goal: Option<usize>,
}

impl Task {
    pub fn new(k: String, kind: Kind, i: i64, c: [i32; 3]) -> Task {
        Task {
            k,
            kind,
            i,
            x: c[0],
            y: c[1],
            z: c[2],
            want: None,
            wrong: false,
            fix: None,
            portal: None,
            waterlogged: false,
            convert: false,
            stage_as: None,
            after: None,
            wait_for: None,
            unblock: None,
            dig_by: None,
            loses: None,
            for_: None,
            cycle: None,
            low_since: None,
            goal: None,
        }
    }
    /// A task of a cell, its key 'x,y,z'.
    pub fn at(kind: Kind, i: i64, c: [i32; 3]) -> Task {
        Task::new(key(c[0], c[1], c[2]), kind, i, c)
    }
    pub fn cell(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
    /// job.js `stageOf(tk)`.
    pub fn stage(&self) -> Stage {
        self.stage_as.unwrap_or_else(|| self.kind.stage())
    }
}

/// A task shared by reference (a JS task object).
#[derive(Clone, Debug)]
pub struct TaskRef(Arc<Mutex<Task>>);

impl TaskRef {
    pub fn new(t: Task) -> TaskRef {
        TaskRef(Arc::new(Mutex::new(t)))
    }
    /// The task (a poisoned lock is read through: every writer changes one field at a time).
    pub fn get(&self) -> MutexGuard<'_, Task> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// JS `===`.
    pub fn ptr_eq(&self, o: &TaskRef) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
    /// The value's address: a key for identity sets (stable while the value lives).
    pub fn addr(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
    /// A copy of the task's fields now.
    pub fn snap(&self) -> Task {
        self.get().clone()
    }
}

/// `key(x, y, z)`.
pub fn key(x: i32, y: i32, z: i32) -> String {
    format!("{x},{y},{z}")
}

/// `seen(bot, c)` (src/build/world.js): the state a bot sees at a cell, None when its chunk is not loaded.
pub trait Seen {
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St>;
}

/// A world of state ids read through a registry (the bot's view: `snapshot_for(bot)`).
pub struct RegSeen<'a, W: aipcore::world::World> {
    pub world: W,
    pub reg: &'a crate::data::Registry,
}

impl<W: aipcore::world::World> Seen for RegSeen<'_, W> {
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
        let s = self.world.state(x, y, z)?;
        let mut st = super::facts::seen_of(self.reg, s);
        // world.js AIR_SEEN: air has no properties
        if st.name == "air" {
            st.props.clear();
        }
        Some(st)
    }
}
