//! The planned order as the job runs it (docs/proposed/BUILD-ORDER-v1.md, TASK-20261206-092): `aipbot sequence plan` writes the order of
//! the blueprint's cells (one JSON line per step, blueprint coordinates); with `BUILD_ORDER=<order.jsonl>` the job claims place tasks in that
//! order instead of by height. The plan's frontier is the lowest rank among the place tasks still open; a place task is claimable only
//! within `BUILD_ORDER_WINDOW` ranks (default 64) after it, and nearer ranks score better. The height window (`frontier`, `top_at`) is off
//! then: the plan already orders by support and click access. Clears, temporaries and their removal keep their own rules.

use super::*;

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// world cell -> rank in the order
    pub rank: HashMap<Cell, u32>,
    pub window: u32,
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
        let window = std::env::var("BUILD_ORDER_WINDOW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(64);
        Ok(Some(Plan::parse(&text, bx, window)?))
    }

    pub fn parse(text: &str, bx: [i32; 3], window: u32) -> Result<Plan, String> {
        let mut rank = HashMap::new();
        for (i, l) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let j = crate::proto::json::Json::parse(l)
                .map_err(|e| format!("order line {}: {e:?}", i + 1))?;
            let c = j.get("cell");
            let n = |k: usize| {
                c.at(k)
                    .num()
                    .map(|v| v as i32)
                    .ok_or(format!("order line {}: cell", i + 1))
            };
            let cell = (bx[0] + n(0)?, bx[1] + n(1)?, bx[2] + n(2)?);
            // a cell the plan placed twice (it popped and was placed again) keeps its first rank
            rank.entry(cell).or_insert(i as u32);
        }
        Ok(Plan { rank, window })
    }
}

impl BuildJob {
    /// The rank of a place task's cell in the plan, if a plan is loaded and the cell is in it.
    pub(crate) fn plan_rank(&self, tk: &Task) -> Option<u32> {
        let p = self.plan.as_ref()?;
        p.rank.get(&(tk.x, tk.y, tk.z)).copied()
    }

    /// The plan's frontier: the lowest rank among the open place tasks (None without a plan or when none is open).
    pub(crate) fn plan_front(&self) -> Option<u32> {
        let p = self.plan.as_ref()?;
        self.tasks
            .values()
            .filter(|t| self.live(t))
            .filter_map(|t| {
                let tk = t.get();
                if tk.kind != Kind::Place {
                    return None;
                }
                p.rank.get(&(tk.x, tk.y, tk.z)).copied()
            })
            .min()
    }

    /// May this task be claimed now under the plan? Tasks without a rank (not place tasks, or cells the plan has not) always may.
    pub(crate) fn plan_allows(&self, tk: &Task, front: Option<u32>) -> bool {
        match (self.plan.as_ref(), front, self.plan_rank(tk)) {
            (Some(p), Some(f), Some(r)) if tk.kind == Kind::Place => {
                r <= f.saturating_add(p.window)
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_file_maps_to_world_cells_and_keeps_the_first_rank() {
        let text = "{\"i\":0,\"cell\":[0,0,0],\"stance\":[1,0,0],\"pillar\":0}\n{\"i\":1,\"cell\":[1,0,0]}\n{\"i\":2,\"cell\":[0,0,0]}\n";
        let p = Plan::parse(text, [10, 64, -5], 8).unwrap();
        assert_eq!(p.rank.get(&(10, 64, -5)), Some(&0));
        assert_eq!(p.rank.get(&(11, 64, -5)), Some(&1));
        assert_eq!(p.rank.len(), 2);
        assert_eq!(p.window, 8);
    }
}
