//! The planned order as the job runs it (docs/proposed/BUILD-ORDER-v1.md, TASK-20261206-092): `aipbot sequence plan` writes, per cell, the
//! cells that must stand before it (a partial order: support, attachment, what an observer watches, and the edges the dry build's faults
//! added). With `BUILD_ORDER=<order.jsonl>` a place task is claimable exactly when no open task is left at any of its predecessors (the job's
//! view of the world, not the plan's belief), or the predecessor goes earlier in the same batch. Everything else (sectors, the height
//! window, distance) stays the claim loop's own: the partial order serialises nothing it does not have to.

use super::*;

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// world cell -> the world cells that must stand before it
    pub after: HashMap<Cell, Vec<Cell>>,
    /// the access columns (`sequence/access.rs`): world x, z and the top layer a bot stands in; the foot is at the box's floor layer
    pub columns: Vec<(i32, i32, i32)>,
}

impl Plan {
    /// The order file of `BUILD_ORDER` mapped to world cells (the target's 0,0,0 at `bx`); None without the variable, an error when the
    /// file cannot be read.
    pub fn from_env(bx: [i32; 3]) -> Result<Option<Plan>, String> {
        let Ok(path) = std::env::var("BUILD_ORDER") else {
            return Ok(None);
        };
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("BUILD_ORDER {path}: {e}"))?;
        Ok(Some(Plan::parse(&text, bx)?))
    }

    pub fn parse(text: &str, bx: [i32; 3]) -> Result<Plan, String> {
        let mut after: HashMap<Cell, Vec<Cell>> = HashMap::new();
        let mut columns = Vec::new();
        let w = |c: &crate::proto::json::Json| -> Option<Cell> {
            Some((
                bx[0] + c.at(0).num()? as i32,
                bx[1] + c.at(1).num()? as i32,
                bx[2] + c.at(2).num()? as i32,
            ))
        };
        for (i, l) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let j = crate::proto::json::Json::parse(l)
                .map_err(|e| format!("order line {}: {e:?}", i + 1))?;
            let col = j.get("column");
            if let (Some(x), Some(z), Some(top)) =
                (col.at(0).num(), col.at(1).num(), col.at(2).num())
            {
                columns.push((bx[0] + x as i32, bx[2] + z as i32, bx[1] + top as i32));
                continue;
            }
            let Some(cell) = w(j.get("cell")) else {
                continue;
            };
            let pre: Vec<Cell> = j.get("after").items().iter().filter_map(w).collect();
            if !pre.is_empty() {
                let e = after.entry(cell).or_default();
                for p in pre {
                    if !e.contains(&p) {
                        e.push(p);
                    }
                }
            }
        }
        Ok(Plan { after, columns })
    }
}

impl BuildJob {
    /// May this task be claimed now under the plan? A place task whose predecessors all stand (no open task at them) or go earlier in
    /// the same batch (`earlier`). Without a plan, and for other tasks, always.
    pub(crate) fn plan_allows(&self, tk: &Task, earlier: &HashSet<Cell>) -> bool {
        let Some(p) = self.plan.as_ref() else {
            return true;
        };
        if tk.kind != Kind::Place {
            return true;
        }
        let Some(pre) = p.after.get(&(tk.x, tk.y, tk.z)) else {
            return true;
        };
        pre.iter().all(|c| {
            earlier.contains(c)
                || self
                    .tasks
                    .get(&key(c.0, c.1, c.2))
                    .is_none_or(|t| !self.live(t))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_file_gives_each_cell_its_predecessors_in_world_cells() {
        let text = "{\"i\":0,\"cell\":[0,0,0],\"after\":[]}\n{\"i\":1,\"cell\":[0,1,0],\"after\":[[0,0,0]]}\n{\"column\":[-2,1,9]}\n{\"no_temp\":[]}\n";
        let p = Plan::parse(text, [10, 64, -5]).unwrap();
        assert_eq!(p.after.get(&(10, 65, -5)), Some(&vec![(10, 64, -5)]));
        assert!(!p.after.contains_key(&(10, 64, -5)));
        assert_eq!(p.columns, vec![(8, -4, 73)]);
    }
}
