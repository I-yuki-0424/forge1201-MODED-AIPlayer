//! The rail plan (build/rails.rs) as the job runs it. A rail's shape is set by the rails around it when it is placed, so a planned group is
//! built one step at a time: the last step's temporary rails go, this step's go in, then the step's own rail; the later rails wait. The
//! step a group is at is read from the world on every claim (the first step whose rail is not right), so a bent or dug rail sends the group
//! back to it. Between surveys the tasks are kept in step here: a clear for every rail that must go, a place (any shape) for every
//! temporary rail the step needs, and `rail_hold` for the place tasks that must wait (`ready` reads it).

use super::*;
use crate::build::rails as R;

type P = [i32; 3];

/// A group's progress: the step the world was at when last seen, and whether every rail that must go before that step's temporary rails
/// go in is gone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RailPhase {
    pub seen: bool,
    pub j: Option<usize>,
    pub clear: bool,
}

fn n4(p: P) -> [P; 4] {
    let [x, y, z] = p;
    [[x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]]
}

/// The wanted state of a temporary rail: a plain rail, any shape.
pub fn temp_state() -> St {
    St::new(R::TEMP, Vec::new())
}

fn is_temp_want(w: &Option<St>) -> bool {
    w.as_ref()
        .is_some_and(|w| S::bare(&w.name) == R::TEMP && w.props.is_empty())
}

impl BuildJob {
    /// Brings the tasks of every planned rail group in line with the step the world is at (`bot`'s view); sets `rail_hold`.
    pub fn rail_sync<B: JobBot>(&mut self, bot: &mut B) {
        let t = self.t.clone();
        let groups = t.rail_groups();
        if groups.is_empty() {
            return;
        }
        if self.rail_phase.len() != groups.len() {
            self.rail_phase = vec![RailPhase::default(); groups.len()];
        }
        let mut hold: HashSet<String> = HashSet::new();
        for (gi, g) in groups.iter().enumerate() {
            let mut region: Vec<P> = Vec::new();
            for s in &g.steps {
                for p in std::iter::once(s.c).chain(s.temps.iter().copied()) {
                    for q in std::iter::once(p).chain(n4(p)) {
                        if t.inside(q[0], q[1], q[2]) && !region.contains(&q) {
                            region.push(q);
                        }
                    }
                }
            }
            let have: HashMap<P, Option<St>> = region
                .iter()
                .map(|p| (*p, bot.seen(p[0], p[1], p[2])))
                .collect();
            if have.values().any(|h| h.is_none()) {
                // not loaded: nothing of the group may go in
                for s in &g.steps {
                    hold.insert(key(s.c[0], s.c[1], s.c[2]));
                    for p in &s.temps {
                        hold.insert(key(p[0], p[1], p[2]));
                    }
                }
                continue;
            }
            let rail_at = |p: &P| {
                have.get(p)
                    .and_then(|h| h.as_ref())
                    .is_some_and(|h| R::is_rail(S::bare(&h.name)))
            };
            let right = |p: &P| {
                have.get(p)
                    .and_then(|h| h.as_ref())
                    .is_some_and(|h| S::matches(t.state_of(t.idx(p[0], p[1], p[2])), h))
            };
            let j = g.steps.iter().position(|s| !right(&s.c));
            let n = j.unwrap_or(g.steps.len());
            let done: Vec<P> = g.steps[..n].iter().map(|s| s.c).collect();
            let temps: Vec<P> = j.map(|j| g.steps[j].temps.clone()).unwrap_or_default();
            let c = j.map(|j| g.steps[j].c);
            let ph = &mut self.rail_phase[gi];
            if !ph.seen || ph.j != j {
                *ph = RailPhase {
                    seen: true,
                    j,
                    clear: false,
                };
            }
            // a wrong rail in the step's own cell: the step starts again from nothing
            if c.is_some_and(|c| rail_at(&c)) {
                ph.clear = false;
            }
            let strays = |clear: bool| -> Vec<P> {
                region
                    .iter()
                    .filter(|p| rail_at(p) && !done.contains(p) && !(clear && temps.contains(p)))
                    .copied()
                    .collect()
            };
            if ph.clear && !strays(true).is_empty() {
                ph.clear = false;
            }
            if !ph.clear && strays(false).is_empty() {
                ph.clear = true;
            }
            let clear = ph.clear;
            let strays = strays(clear);
            let temps_up = temps.iter().all(&rail_at);
            // this step's rail and the later ones: their own state, waiting for their turn
            for (k, s) in g.steps.iter().enumerate().skip(n) {
                let kk = key(s.c[0], s.c[1], s.c[2]);
                if !(Some(k) == j && clear && temps_up) && !temps.contains(&s.c) {
                    hold.insert(kk.clone());
                }
                // a gravity block over it (the CI sample's anvils) waits until the rail's step is done: a temporary rail of an earlier
                // step that stands there with the right shape by chance is bent later, and the column on it is dug out and lost
                let up = [s.c[0], s.c[1] + 1, s.c[2]];
                if t.at(up[0], up[1], up[2])
                    .is_some_and(|w| crate::build::rules::gravity(S::bare(&w.name)))
                {
                    hold.insert(key(up[0], up[1], up[2]));
                }
                if temps.contains(&s.c) || strays.contains(&s.c) || self.claims.has(&kk) {
                    continue;
                }
                match self.task(&kk) {
                    Some(tr) => {
                        let mut tk = tr.get();
                        if is_temp_want(&tk.want) {
                            tk.want = None;
                        }
                    }
                    None => {
                        if !right(&s.c) {
                            let i = t.idx(s.c[0], s.c[1], s.c[2]);
                            let tr = TaskRef::new(Task::at(Kind::Place, i as i64, s.c));
                            self.set_task(&tr);
                            self.push_bucket(&tr);
                        }
                    }
                }
            }
            // rails that must go: a clear, then the cell's own block
            for p in &strays {
                let kk = key(p[0], p[1], p[2]);
                if self.claims.has(&kk) {
                    continue;
                }
                match self.task(&kk) {
                    Some(tr) => {
                        if tr.get().kind != Kind::Clear {
                            self.set_kind(&tr, Kind::Clear);
                        }
                        let mut tk = tr.get();
                        tk.after = Some(Kind::Place);
                        tk.want = None;
                    }
                    None => {
                        let i = t.idx(p[0], p[1], p[2]);
                        let mut tk = Task::at(Kind::Clear, i as i64, *p);
                        tk.after = Some(Kind::Place);
                        let tr = TaskRef::new(tk);
                        self.set_task(&tr);
                        self.push_bucket(&tr);
                    }
                }
            }
            // this step's temporary rails: a plain rail each, once the last step's are gone
            for p in &temps {
                let kk = key(p[0], p[1], p[2]);
                if !clear {
                    hold.insert(kk.clone());
                }
                if self.claims.has(&kk) || strays.contains(p) {
                    continue;
                }
                let tr = self.task(&kk);
                if rail_at(p) {
                    // standing: nothing may take it away while the step needs it
                    if let Some(tr) = tr {
                        let k = tr.get().kind;
                        if matches!(k, Kind::Clear | Kind::Untemp) {
                            self.del_task(&kk);
                        }
                    }
                    continue;
                }
                match tr {
                    Some(tr) => {
                        let air = have
                            .get(p)
                            .and_then(|h| h.as_ref())
                            .is_some_and(|h| S::is_air(&h.name));
                        if air && tr.get().kind != Kind::Place {
                            self.set_kind(&tr, Kind::Place);
                            tr.get().after = None;
                        }
                        tr.get().want = Some(temp_state());
                    }
                    None => {
                        if clear {
                            let i = t.idx(p[0], p[1], p[2]);
                            let mut tk = Task::at(Kind::Place, i as i64, *p);
                            tk.want = Some(temp_state());
                            let tr = TaskRef::new(tk);
                            self.set_task(&tr);
                            self.push_bucket(&tr);
                        }
                    }
                }
            }
            // a temporary rail's task left over from another step: back to the cell's own block
            for p in &region {
                if temps.contains(p) {
                    continue;
                }
                let kk = key(p[0], p[1], p[2]);
                if self.claims.has(&kk) {
                    continue;
                }
                let Some(tr) = self.task(&kk) else { continue };
                if !is_temp_want(&tr.get().want) {
                    continue;
                }
                if t.is_air(t.idx(p[0], p[1], p[2])) && tr.get().kind == Kind::Place {
                    self.del_task(&kk);
                } else {
                    tr.get().want = None;
                }
            }
        }
        self.rail_hold = hold;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_rail_s_want_is_a_plain_rail() {
        assert!(is_temp_want(&Some(temp_state())));
        assert!(!is_temp_want(&None));
        assert!(!is_temp_want(&Some(St::new(
            "rail",
            vec![("shape".into(), "south_east".into())]
        ))));
    }
}
