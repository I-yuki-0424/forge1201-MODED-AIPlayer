//! drive.js's materials: `needsFor`, `worn`, `supplyTrip`, `enterSupply`, `nearContainer`, `boxSpot` / `pickBoxSpot`, `quarry`, `bench`,
//! `keepRubble`.

use super::bot as B;
use super::hooks::{view_of, with_plain_view, Bw, DriveHooks};
use super::out::{edge_of, escape, tell, unwedge};
use super::pure::{self, get_count, KeepRubble, NeedsIn};
use super::{key, lk, stat_add, Dx, Tok};
use crate::build::job::BuildJob;
use crate::build::ledger::Cell;
use crate::build::mover::plan::{GoalCx, ViewMemo};
use crate::build::mover::{bot_world, DigTool, GotoOpts, Mover};
use crate::build::place;
use crate::build::state::St;
use crate::build::supply::{self, DepotBox, SpotFinder};
use crate::build::task::Stage;
use crate::nav::env::Step;
use crate::work::js;
use crate::work::ordmap::Counts;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// `keepRubble(job)` for this crew now.
pub fn keep_rubble(dx: &Dx) -> KeepRubble {
    let available: HashSet<String> = dx
        .crew
        .job()
        .available
        .as_ref()
        .map(|a| a.keys().cloned().collect())
        .unwrap_or_default();
    KeepRubble::new(dx.crew.temp_kinds(), dx.crew.items.clone(), available)
}

/// `needsFor(job, bot, need)` now.
pub fn needs_for(dx: &Dx, need: &Counts) -> Counts {
    // (the pack first: `carried` reads the bot through its own lock, which the guard below would hold)
    let have = dx.hands.carried();
    let (have, tools, stack) = {
        let bot = dx.io.bot();
        let tools: Vec<(String, bool)> = bot
            .inv
            .inventory
            .items()
            .iter()
            .map(|(_, i)| {
                let max = bot
                    .kit
                    .reg
                    .item_by_name(&i.name)
                    .and_then(|d| d.max_durability)
                    .map(f64::from);
                (
                    i.name.to_string(),
                    pure::worn(max, crate::skills::options::damage_of(i) as f64),
                )
            })
            .collect();
        let reg = bot.kit.reg.clone();
        (have, tools, reg)
    };
    let now = dx.now();
    let mut job = dx.crew.job();
    let crew = job.crew_needs();
    let ds = dx.crew.ds();
    let kinds = dx.crew.temp_kinds();
    let items = dx.crew.items.clone();
    let stack_of = |it: &str| supply::stack_of(stack.item_by_name(it).map(|d| d.stack_size));
    let i = NeedsIn {
        have: &have,
        crew: &crew,
        totals: job.supply.as_ref().map(|s| &s.totals),
        stack_of: &stack_of,
        kinds: &kinds,
        build: &|t| items.contains(t),
        temp_item: job.temp_item.as_deref(),
        tools: &tools,
        out_of: &ds.out_of,
        now,
    };
    let mut out = pure::needs_for(&i, need);
    // TASK-090: a target's scaffolding column is raised by one bot (drive/column.rs); the others' bills count its cells too, and one of them
    // carried off 254 of the 342 the crew had while the raiser got 17 (cl30b). Others fetch at most the cells outside the columns.
    let in_cols: i32 = job.f.scaffold_cols.iter().map(|c| c.y1 - c.y0 + 1).sum();
    if in_cols > 0 && ds.column_by.as_deref() != Some(dx.name.as_str()) {
        let all = pure::get_count(&job.t.items, "scaffolding");
        let outside = (all - f64::from(in_cols)).max(0.0);
        for e in out.iter_mut().filter(|e| e.0 == "scaffolding") {
            e.1 = e.1.min(outside);
        }
        out.retain(|e| e.0 != "scaffolding" || e.1 > 0.0);
    }
    // TASK-092: the raiser of an access column takes the scaffolding it asked for, up to what the supply holds: the build's own needs do not
    // count the kit's extra scaffolding (build_t SCAFFOLDS), so the bill above has none of it
    if ds.column_by.as_deref() == Some(dx.name.as_str()) {
        let want = pure::get_count(need, "scaffolding");
        let avail = job
            .supply
            .as_ref()
            .and_then(|s| s.totals.get(&"scaffolding".to_string()).copied())
            .unwrap_or(0.0);
        let n = want.min(avail);
        if n > 0.0 {
            match out.iter_mut().find(|e| e.0 == "scaffolding") {
                Some(e) => e.1 = e.1.max(n),
                None => out.push(("scaffolding".to_string(), n)),
            }
        }
    }
    out
}

/// `nearContainer(c)`: beside the container, not on it nor on the cell over its front.
pub fn near_container(c: Cell) -> impl Fn(i32, i32, i32) -> bool + Send + Sync + Clone {
    move |x, y, z| {
        (x - c.0).abs() <= 2
            && (z - c.2).abs() <= 2
            && y >= c.1 - 1
            && y <= c.1 + 1
            && !((x - c.0).abs() <= 1 && z == c.2 && y == c.1 + 1)
            && !(x == c.0 && z == c.2)
    }
}
/// A walk to the container.
pub async fn goto_near(
    mv: &mut Mover<DriveHooks>,
    c: Cell,
    cancel: &Tok,
) -> crate::build::mover::GotoResult {
    let nc = near_container(c);
    let mut g = Box::new(move |_: &mut GoalCx<'_>, x, y, z| nc(x, y, z));
    mv.goto(
        [c.0, c.1, c.2],
        GotoOpts {
            goal: Some(&mut *g),
            cancel: cancel.c.clone(),
            max_nodes: 40000.0,
            ..GotoOpts::default()
        },
    )
    .await
}

fn iso_hms(t: f64) -> String {
    crate::rl::events::iso(t)
        .get(11..19)
        .unwrap_or("")
        .to_string()
}

/// `supplyTrip(job, name, bot, mv, need, cancel)`: one trip to the materials containers. True when it brought something. The stock is
/// spread over the chests (the temporary block and the tools in one, the items in others): after a leg that brought something, the next
/// leg goes to the nearest chest not visited yet that holds something still wanted (at most 3 legs, while the pack has room).
pub async fn supply_trip(dx: &Dx, mv: &mut Mover<DriveHooks>, need: &Counts, cancel: &Tok) -> bool {
    let mut seen: Vec<Cell> = Vec::new();
    let mut got = false;
    for leg in 0..3 {
        if leg > 0 {
            let w = needs_for(dx, need);
            if w.is_empty() || dx.hands.free_slots() <= 2.0 || !holds_wanted_at(dx, &w, &seen) {
                break;
            }
        }
        let (g, at) = supply_leg(dx, mv, need, cancel, &seen).await;
        got |= g;
        match at {
            Some(c) if g => seen.push(c),
            _ => break,
        }
    }
    got
}

/// One leg of a supply trip: to the chest the index picks (not one of `skip`). True when it brought something, and the chest it went to.
async fn supply_leg(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    need: &Counts,
    cancel: &Tok,
    skip: &[Cell],
) -> (bool, Option<Cell>) {
    let name = dx.name.clone();
    let wants0 = needs_for(dx, need);
    let Some(sc) = pick_site(dx, &wants0, skip) else {
        return (false, None);
    };
    if wants0.is_empty() {
        let now = dx.now();
        let ks: Vec<String> = need.iter().map(|e| e.0.clone()).collect();
        let log = {
            let mut ds = dx.crew.ds();
            if !ks.is_empty() && now - ds.no_fetch_at > 60000.0 {
                ds.no_fetch_at = now;
                true
            } else {
                false
            }
        };
        if log {
            let carried = dx.hands.carried();
            let parts: Vec<String> = {
                let job = dx.crew.job();
                let ds = dx.crew.ds();
                ks.iter()
                    .take(4)
                    .map(|k| {
                        let until = ds.out_of.get(k).copied().filter(|v| *v != 0.0);
                        format!(
                            "{k} out until {}, supply {}, carried {}",
                            until.map_or("-".into(), iso_hms),
                            js::num_str(
                                job.supply
                                    .as_ref()
                                    .and_then(|s| s.totals.get(k).copied())
                                    .unwrap_or(0.0)
                            ),
                            js::num_str(get_count(&carried, k))
                        )
                    })
                    .collect()
            };
            dx.say(&format!(
                "{name}: nothing to fetch for {}: {}",
                ks.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
                parts.join("; ")
            ));
        }
        return (false, None);
    }
    if !enter_supply(dx, mv, sc, cancel).await {
        let inside = dx.crew.ds().gate.inside_at(sc).join(", ");
        dx.say(&format!(
            "{name}: no turn at the supply within 60 s ({inside} at it)"
        ));
        return (false, None);
    }
    let r = supply_trip_in(dx, mv, need, cancel, sc).await;
    dx.crew.ds().gate.delete(&name);
    match r {
        Ok(v) => (v, Some(sc)),
        Err(e) => {
            dx.say(&format!("{name}: supply trip failed: {e}"));
            (false, None)
        }
    }
}

/// The chest a trip goes to, not one of `skip`: the stock index's nearest chest holding what is wanted ([`pure::pick_site`]); a box
/// standing beside a chest is that chest's stock.
fn pick_site(dx: &Dx, wants: &Counts, skip: &[Cell]) -> Option<Cell> {
    let from = super::bot::pos(&dx.io.bot());
    let temp = dx.crew.job().temp_item.clone();
    let depot: Vec<(Cell, Counts)> = lk(&dx.crew.depot)
        .iter()
        .filter_map(|b| {
            let b = lk(b);
            b.holds.clone().map(|h| ((b.x, b.y, b.z), h))
        })
        .collect();
    let ds = dx.crew.ds();
    let sites: Vec<(Cell, Option<&Counts>)> = ds
        .sites
        .iter()
        .map(|s| ((s.x, s.y, s.z), s.holds_all.as_ref()))
        .collect();
    let held = pure::with_depot(&sites, &depot, supply::DEPOT_R);
    let open: Vec<(Cell, Option<&Counts>)> = sites
        .iter()
        .zip(&held)
        .filter(|(s, _)| !skip.contains(&s.0))
        .map(|(s, h)| (s.0, h.as_ref()))
        .collect();
    pure::pick_site(&open, from, wants, temp.as_deref()).map(|i| open[i].0)
}
/// Some chest not in `skip` is known to hold something of `wants`.
fn holds_wanted_at(dx: &Dx, wants: &Counts, skip: &[Cell]) -> bool {
    pick_site(dx, wants, skip).is_some_and(|c| {
        dx.crew.ds().sites.iter().any(|s| {
            (s.x, s.y, s.z) == c
                && s.holds_all
                    .as_ref()
                    .is_some_and(|h| pure::holds_wanted(h, wants))
        })
    })
}
/// The stock index says `it` is in no chest and no depot box (a chest not read yet: unknown, not out).
fn none_left(dx: &Dx, it: &str) -> bool {
    let ds = dx.crew.ds();
    ds.sites.iter().all(|s| {
        s.holds_all
            .as_ref()
            .is_some_and(|h| !(pure::get_count(h, it) > 0.0))
    }) && !lk(&dx.crew.depot).iter().any(|b| {
        lk(b)
            .holds
            .as_ref()
            .is_some_and(|h| pure::get_count(h, it) > 0.0)
    })
}
fn site_of(dx: &Dx, c: Cell) -> supply::Site {
    let ds = dx.crew.ds();
    ds.sites
        .iter()
        .find(|s| (s.x, s.y, s.z) == c)
        .cloned()
        .unwrap_or_default()
}
fn site_back(dx: &Dx, s: &supply::Site) {
    if let Some(x) = dx
        .crew
        .ds()
        .sites
        .iter_mut()
        .find(|x| (x.x, x.y, x.z) == (s.x, s.y, s.z))
    {
        x.holds_all = s.holds_all.clone();
        x.holds_at = s.holds_at;
    }
}

async fn supply_trip_in(
    dx: &Dx,
    mv: &mut Mover<DriveHooks>,
    need: &Counts,
    cancel: &Tok,
    sc: Cell,
) -> Result<bool, String> {
    let name = dx.name.clone();
    let r = goto_near(mv, sc, cancel).await;
    if !r.ok {
        let why = super::work::why_s(&r.why);
        let now = dx.now();
        let edge = match &r.region {
            Some(reg) if now - dx.crew.ds().edge_at > 60000.0 => {
                dx.crew.ds().edge_at = now;
                let cells: HashSet<Cell> = reg.iter().map(|c| (c[0], c[1], c[2])).collect();
                format!("; edge {}", edge_of(mv, &cells))
            }
            _ => String::new(),
        };
        dx.say(&format!(
            "{name}: no way to the materials at {} {} {} ({why}){edge}",
            sc.0, sc.1, sc.2
        ));
        if r.nodes.is_some_and(|n| n <= 2.0) {
            unwedge(dx, mv).await;
            escape(dx, mv, cancel, None).await;
        } else if let (Some(reg), true) = (&r.region, why.contains("no more cells")) {
            let pocket: HashSet<Cell> = reg.iter().map(|c| (c[0], c[1], c[2])).collect();
            let ok = escape(dx, mv, cancel, Some(pocket)).await;
            if ok && dx.crew.job().stage == Stage::Place {
                dx.say(&format!(
                    "{name}: dug out of a closed part of the build; the box is surveyed again"
                ));
                dx.crew.job().stage = Stage::Survey;
            }
        }
        return Ok(false);
    }
    let build = dx.crew.items.clone();
    if !supply::supply_boxes(&dx.hands.pack(), Some(&build)).is_empty() {
        let mut s = site_of(dx, sc);
        let r = supply::put_back(&dx.hands, &mut s, Some(&build)).await;
        site_back(dx, &s);
        r?;
    }
    {
        let mut kr = keep_rubble(dx);
        supply::drop_rubble(&dx.hands, &mut |n, c| kr.keep(n, c), 12.0).await;
    }
    let sn = {
        let mut job = dx.crew.job();
        if job.pit_phase.as_ref().is_some_and(|p| !p.done) {
            Counts::new()
        } else {
            job.sector_needs(&name)
        }
    };
    let mut all = sn;
    for (k, n) in need {
        let cur = pure::get_count(&all, k);
        let cur = if cur.is_nan() || cur == 0.0 { 0.0 } else { cur };
        pure::set_count(&mut all, k, aipcore::jsmath::max(cur, *n));
    }
    let wants = needs_for(dx, &all);
    if dx.hands.free_slots() < 6.0 {
        let kinds = dx.crew.temp_kinds();
        let mut names: Vec<String> = Vec::new();
        for st in dx.hands.pack() {
            if !names.contains(&st.name) {
                names.push(st.name.clone());
            }
        }
        names.retain(|n| {
            dx.crew.builds_with(n)
                && !pure::counts_has(&wants, n)
                && !supply::is_tool(n)
                && !supply::is_shulker(n)
                && !kinds.contains(n)
        });
        let lkk = key(sc.0, sc.1, sc.2);
        let now = dx.now();
        let held = lk(&dx.crew.box_locks)
            .get(&lkk)
            .is_some_and(|h| h.0 != name && h.1 > now);
        if !names.is_empty() && !held {
            lk(&dx.crew.box_locks).insert(lkk.clone(), (name.clone(), now + 30000.0));
            let mut s = site_of(dx, sc);
            let r = supply::deposit(&dx.hands, &mut s, &names).await;
            site_back(dx, &s);
            match r {
                Ok(out) => {
                    {
                        let mut ds = dx.crew.ds();
                        for (k, _) in &out {
                            ds.out_of.delete(k);
                        }
                    }
                    stat_add(&mut dx.crew.job(), "packDeposits", 1.0);
                    dx.say(&format!(
                        "{name}: pack full ({} free after): put {} into the chest first",
                        js::num_str(dx.hands.free_slots()),
                        super::work::head(&pure::counts_str(&out), 160)
                    ));
                }
                Err(e) => dx.say(&format!("{name}: pack full, deposit failed: {e}")),
            }
            let mut l = lk(&dx.crew.box_locks);
            if l.get(&lkk).is_some_and(|h| h.0 == name) {
                l.remove(&lkk);
            }
        } else {
            let log = {
                let mut ds = dx.crew.ds();
                if now - ds.full_log > 60000.0 {
                    ds.full_log = now;
                    true
                } else {
                    false
                }
            };
            if log {
                dx.say(&format!(
                    "{name}: pack full ({} free), nothing it may put back: {}",
                    js::num_str(dx.hands.free_slots()),
                    super::work::head(&pure::counts_str(&dx.hands.carried()), 200)
                ));
            }
        }
    }
    {
        let found: Vec<DepotBox> = {
            let bot = dx.io.bot();
            let depot = lk(&dx.crew.depot);
            let mut out = Vec::new();
            for ddx in -6..=6 {
                for ddy in -3..=3 {
                    for ddz in -6..=6 {
                        let (x, y, z) = (sc.0 + ddx, sc.1 + ddy, sc.2 + ddz);
                        let Some(q) = B::seen(&bot, (x, y, z)) else {
                            continue;
                        };
                        if !supply::is_shulker(&q.name)
                            || depot.iter().any(|d| {
                                let d = lk(d);
                                d.x == x && d.y == y && d.z == z
                            })
                            || out
                                .iter()
                                .any(|d: &DepotBox| d.x == x && d.y == y && d.z == z)
                        {
                            continue;
                        }
                        let f = super::work::VEC
                            .iter()
                            .find(|e| Some(e.0) == q.prop("facing"))
                            .map_or([0, 1, 0], |e| e.1);
                        out.push(DepotBox {
                            x,
                            y,
                            z,
                            fx: Some(f[0]),
                            fy: Some(f[1]),
                            fz: Some(f[2]),
                            facing: None,
                            holds: None,
                        });
                    }
                }
            }
            out
        };
        for b in found {
            dx.say(&format!(
                "supply: a box at {},{},{} the depot list did not hold is the depot's again",
                b.x, b.y, b.z
            ));
            lk(&dx.crew.depot).push(Arc::new(Mutex::new(b)));
            stat_add(&mut dx.crew.job(), "depotFound", 1.0);
        }
    }
    let log = dx.crew.log.clone();
    let cf = dx.cancel_fn(cancel);
    let o = supply::FetchOpts {
        log: &*log,
        depot: dx.crew.depot.clone(),
        locks: dx.crew.box_locks.clone(),
        me: name.clone(),
        cancel: cf,
        build: Some(&build),
    };
    let mut s = site_of(dx, sc);
    // (boxSpot's walks: a second mover of this bot with the same rules: the fetch holds the bot's own mover)
    let mut spot = Spot {
        dx: dx.clone(),
        mv: helper_mover(mv),
        site: sc,
    };
    let res = supply::fetch(&dx.hands, &mut s, &wants, mv, &mut spot, &o).await;
    site_back(dx, &s);
    let mut m2 = spot.mv.mine.clone();
    for (k, v) in &mv.mine {
        m2.entry(*k).or_insert_with(|| v.clone());
    }
    mv.set_mine(m2);
    let res = res?;
    stat_add(&mut dx.crew.job(), "trips", 1.0);
    dx.say(&format!(
        "{name}: supply trip for {}: got {}{}",
        super::work::head(&pure::counts_str(&wants), 160),
        super::work::head(&pure::counts_str(&res.got), 200),
        if res.short.is_empty() {
            String::new()
        } else {
            format!(
                "; short {}",
                super::work::head(&pure::counts_str(&res.short), 200)
            )
        }
    ));
    let now = dx.now();
    // out of stock only when the index says 0 in every chest: absent from this chest is not enough
    let absent: Vec<String> = res
        .absent
        .iter()
        .filter(|k| none_left(dx, k))
        .cloned()
        .collect();
    {
        let mut ds = dx.crew.ds();
        for k in &absent {
            ds.out_of.set(k.clone(), now + 180000.0);
            ds.out_of_ever = true;
        }
        for (k, _) in &res.got {
            ds.out_of.delete(k);
        }
    }
    if !res.short.is_empty() && res.got.is_empty() {
        let shorts: Vec<String> = res.short.iter().take(4).map(|e| e.0.clone()).collect();
        tell(
            dx,
            "supply",
            &format!(
                "came back without {}{}",
                shorts.join(", "),
                if absent.is_empty() {
                    String::new()
                } else {
                    format!(
                        " (none left: {})",
                        absent
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            ),
            false,
        );
    }
    {
        let mut ds = dx.crew.ds();
        for (k, _) in &wants {
            if supply::is_tool(k) && !pure::counts_has(&res.got, k) && absent.contains(k) {
                ds.out_of.set(k.clone(), now + 600000.0);
                ds.out_of_ever = true;
            }
        }
    }
    if res.got.is_empty() {
        let mut job = dx.crew.job();
        let t = job.ms();
        job.record(&name).empty.push(t);
    }
    Ok(!res.got.is_empty())
}

/// A second mover of the bot with the drive's rules (the fetch's box spots walk while the fetch holds the first).
pub fn helper_mover(mv: &Mover<DriveHooks>) -> Mover<DriveHooks> {
    let mut m = Mover::new(mv.io.clone(), mv.hooks.clone());
    m.set_mine(mv.mine.clone());
    m.facts = mv.facts.clone();
    m
}

/// fetch's `spot()`: `boxSpot(job, bot, site, mv)`.
struct Spot {
    dx: Dx,
    mv: Mover<DriveHooks>,
    site: Cell,
}
impl SpotFinder for Spot {
    fn spot<'a>(&'a mut self) -> Step<'a, Option<DepotBox>> {
        Box::pin(async move { box_spot(&self.dx, Some(&mut self.mv), self.site).await })
    }
}

/// `enterSupply(job, name, bot, mv, site, cancel)`: a turn at the supply (SUPPLY_PAR bots at a time, the best record first).
pub async fn enter_supply(dx: &Dx, mv: &mut Mover<DriveHooks>, site: Cell, cancel: &Tok) -> bool {
    let name = dx.name.clone();
    let t0 = dx.now();
    {
        let mut ds = dx.crew.ds();
        ds.gate.wait.set(name.clone(), t0);
        ds.gate.at.insert(name.clone(), site);
    }
    let mut away = false;
    let out = loop {
        if dx.is(cancel) {
            break false;
        }
        let (order, inside) = {
            let mut job = dx.crew.job();
            let ds = dx.crew.ds();
            // the turn is per chest: only the bots waiting for this chest queue behind each other
            let mut ws: Vec<(String, f64, f64)> = ds
                .gate
                .wait
                .iter()
                .filter(|(n, _)| ds.gate.at.get(*n) == Some(&site))
                .map(|(n, t)| (n.clone(), *t, 0.0))
                .collect();
            drop(ds);
            for w in &mut ws {
                w.2 = job.merit(&w.0);
            }
            ws.sort_by(|a, b| {
                let d = b.2 - a.2;
                crate::build::job::js_cmp(if d != 0.0 && !d.is_nan() {
                    d
                } else {
                    a.1 - b.1
                })
            });
            let inside = dx.crew.ds().gate.inside_at(site).len();
            (ws.into_iter().map(|w| w.0).collect::<Vec<_>>(), inside)
        };
        let idx = order
            .iter()
            .position(|n| *n == name)
            .map_or(-1.0, |i| i as f64);
        if idx < super::supply_par() - inside as f64 {
            dx.crew.ds().gate.add(&name);
            break true;
        }
        let now = dx.now();
        if now - t0 > 60000.0 {
            break false;
        }
        dx.crew.ds().progress_at.set(name.clone(), now);
        if !away {
            away = true;
            let (inside, waiting) = {
                let ds = dx.crew.ds();
                (
                    ds.gate.inside_at(site).join(", "),
                    ds.gate
                        .wait
                        .keys()
                        .filter(|n| ds.gate.at.get(*n) == Some(&site))
                        .count(),
                )
            };
            tell(
                dx,
                "wait",
                &format!("a turn at the materials ({inside} there, {waiting} waiting)"),
                false,
            );
            let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, _y: i32, z: i32| {
                let d = js::hypot2(f64::from(x - site.0), f64::from(z - site.2));
                (5.0..=9.0).contains(&d)
            });
            mv.goto(
                [site.0, site.1, site.2],
                GotoOpts {
                    goal: Some(&mut *g),
                    cancel: cancel.c.clone(),
                    max_nodes: 15000.0,
                    tries: 2,
                    ..GotoOpts::default()
                },
            )
            .await;
            continue;
        }
        let crew = crew_now(dx);
        mv.spread(&crew).await;
        dx.sleep(500.0, "wait: a turn at the materials").await;
    };
    {
        let mut ds = dx.crew.ds();
        ds.gate.wait.delete(&name);
        if !out {
            ds.gate.at.remove(&name);
        }
    }
    out
}

/// `crewAt(job, bot)` now.
pub fn crew_now(dx: &Dx) -> Vec<[f64; 3]> {
    let bot = dx.io.bot();
    let job = dx.crew.job();
    B::crew_at(&bot, &|n| job.bots.has(&n.to_string()))
}

/// `boxSpot(job, bot, c, mv)`: a free cell for a shulker box beside the container (reserved for this bot 20 s).
pub async fn box_spot(dx: &Dx, mv: Option<&mut Mover<DriveHooks>>, c: Cell) -> Option<DepotBox> {
    let got = box_spot0(dx, mv, c).await;
    if let Some(g) = &got {
        let now = dx.now();
        dx.crew
            .ds()
            .spot_res
            .set(key(g.x, g.y, g.z), (dx.name.clone(), now + 20000.0));
    }
    got
}

async fn box_spot0(dx: &Dx, mv: Option<&mut Mover<DriveHooks>>, c: Cell) -> Option<DepotBox> {
    let first = pick_one(dx, c, false, None);
    let Some(mv) = mv else { return first };
    if first.is_some() {
        return first;
    }
    for s0 in pick_far(dx, c).into_iter().take(6) {
        let near: Vec<Cell> = view_of(mv, |v| {
            let mut out = Vec::new();
            for (ddx, ddz) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (2, 0),
                (-2, 0),
                (0, 2),
                (0, -2),
            ] {
                for ddy in [0, 1, -1] {
                    let q = (s0.x + ddx, s0.y + ddy, s0.z + ddz);
                    if v.fits(q.0, q.1, q.2)
                        && v.stands(q.0, q.1 - 1, q.2)
                        && !(q.0 == s0.x && q.2 == s0.z)
                    {
                        out.push(q);
                    }
                }
            }
            out
        });
        for q in near.into_iter().take(3) {
            let r = mv
                .goto(
                    [q.0, q.1, q.2],
                    GotoOpts {
                        max_nodes: 8000.0,
                        ..GotoOpts::default()
                    },
                )
                .await;
            if !r.ok {
                continue;
            }
            if let Some(g) = pick_one(dx, c, false, Some((s0.x, s0.y, s0.z))) {
                return Some(g);
            }
        }
    }
    let dig = pick_one(dx, c, true, None);
    let far = pick_far(dx, c).len();
    let me = B::feet(&dx.io.bot());
    let Some(dig) = dig else {
        dx.say(&format!(
            "supply: no depot cell: none free in reach, {far} free up to six away (walked to: none worked), no natural block to dig a niche into; the bot at {},{},{}, the chest at {},{},{}",
            me.0, me.1, me.2, c.0, c.1, c.2
        ));
        return None;
    };
    if !mv.dig([dig.x, dig.y, dig.z], DigTool::Auto).await {
        dx.say(&format!(
            "supply: no depot cell: the niche at {},{},{} did not dig",
            dig.x, dig.y, dig.z
        ));
        return None;
    }
    let got = pick_one(dx, c, false, Some((dig.x, dig.y, dig.z)));
    if got.is_none() {
        dx.say(&format!(
            "supply: no depot cell: the niche at {},{},{} was dug but is not usable",
            dig.x, dig.y, dig.z
        ));
    }
    got
}

fn pick_one(dx: &Dx, c: Cell, digging: bool, only: Option<Cell>) -> Option<DepotBox> {
    match pick_box_spot(dx, c, digging, only, false) {
        Picked::One(o) => o,
        Picked::Far(_) => None,
    }
}
fn pick_far(dx: &Dx, c: Cell) -> Vec<DepotBox> {
    match pick_box_spot(dx, c, false, None, true) {
        Picked::Far(v) => v,
        Picked::One(_) => Vec::new(),
    }
}

/// pickBoxSpot's answer: one cell, or the far list.
pub enum Picked {
    One(Option<DepotBox>),
    Far(Vec<DepotBox>),
}

const FACINGS: [(&str, i32, i32, i32); 5] = [
    ("up", 0, 1, 0),
    ("north", 0, 0, -1),
    ("south", 0, 0, 1),
    ("west", -1, 0, 0),
    ("east", 1, 0, 0),
];

/// `pickBoxSpot(job, bot, c, digging, only, {far})`.
pub fn pick_box_spot(dx: &Dx, c: Cell, digging: bool, only: Option<Cell>, far: bool) -> Picked {
    let (inside, sites, res, depot) = {
        let job = dx.crew.job();
        let t = job.t.clone();
        let ds = dx.crew.ds();
        let sites: Vec<Cell> = ds.sites.iter().map(|s| (s.x, s.y, s.z)).collect();
        let res = ds.spot_res.clone();
        drop(ds);
        let depot: Vec<(Cell, Cell)> = lk(&dx.crew.depot)
            .iter()
            .map(|b| {
                let b = lk(b);
                (
                    (b.x, b.y, b.z),
                    (b.fx.unwrap_or(0), b.fy.unwrap_or(1), b.fz.unwrap_or(0)),
                )
            })
            .collect();
        (
            move |x: i32, y: i32, z: i32| t.inside(x, y, z),
            sites,
            res,
            depot,
        )
    };
    let bot = dx.io.bot();
    let me = B::feet(&bot);
    let p = B::pos(&bot);
    let now = bot.act.at.wall;
    let mine = dx.name.clone();
    let is_box = |x: i32, y: i32, z: i32| depot.iter().any(|q| q.0 == (x, y, z));
    let mut out: Vec<(DepotBox, f64)> = Vec::new();
    let mut memo = ViewMemo::default();
    with_plain_view(&bot, &mut memo, |v| {
        let rmax = if far || only.is_some() { 6 } else { 4 };
        let dys: &[i32] = if far || only.is_some() {
            &[0, 1, -1, 2, -2, 3]
        } else {
            &[0, 1, -1, 2]
        };
        for r in 2i32..=rmax {
            for ddx in -r..=r {
                for ddz in -r..=r {
                    for &ddy in dys {
                        if ddx.abs().max(ddz.abs()) != r {
                            continue;
                        }
                        let s = (c.0 + ddx, c.1 + ddy, c.2 + ddz);
                        if let Some(q) = res.get(&key(s.0, s.1, s.2)) {
                            if q.0 != mine && q.1 > now {
                                continue;
                            }
                        }
                        if inside(s.0, s.1, s.2)
                            || (s.0 == me.0 && s.2 == me.2 && (s.1 == me.1 || s.1 == me.1 + 1))
                        {
                            continue;
                        }
                        if sites
                            .iter()
                            .any(|q| (q.0 - s.0).abs() <= 1 && q.2 == s.2 && q.1 == s.1 - 1)
                        {
                            continue;
                        }
                        if only.is_some_and(|o| o != s) {
                            continue;
                        }
                        if digging {
                            let q = v.name(s.0, s.1, s.2);
                            if !q.as_deref().is_some_and(pure::natural) || sites.contains(&s) {
                                continue;
                            }
                        } else if !v.free(s.0, s.1, s.2) {
                            continue;
                        }
                        let d = js::hypot3(
                            f64::from(s.0) + 0.5 - p[0],
                            f64::from(s.1) + 0.5 - (p[1] + 1.62),
                            f64::from(s.2) + 0.5 - p[2],
                        );
                        if d > 4.0 && !far {
                            continue;
                        }
                        for (facing, fx, fy, fz) in FACINGS {
                            let front = (s.0 + fx, s.1 + fy, s.2 + fz);
                            if !v.free(front.0, front.1, front.2)
                                || is_box(front.0, front.1, front.2)
                            {
                                continue;
                            }
                            if depot.iter().any(|q| {
                                q.0 .0 + q.1 .0 == s.0
                                    && q.0 .1 + q.1 .1 == s.1
                                    && q.0 .2 + q.1 .2 == s.2
                            }) {
                                continue;
                            }
                            if !v.stands(s.0 - fx, s.1 - fy, s.2 - fz)
                                && !(fy == 0
                                    && v.kind(s.0 - fx, s.1 - fy, s.2 - fz)
                                        == aipcore::crew::Kind::Solid)
                            {
                                continue;
                            }
                            out.push((
                                DepotBox {
                                    x: s.0,
                                    y: s.1,
                                    z: s.2,
                                    fx: Some(fx),
                                    fy: Some(fy),
                                    fz: Some(fz),
                                    facing: Some(facing.to_string()),
                                    holds: None,
                                },
                                d + if facing == "up" { 0.0 } else { 0.5 },
                            ));
                        }
                    }
                }
            }
        }
    });
    out.sort_by(|a, b| crate::build::job::js_cmp(a.1 - b.1));
    if far {
        let mut seen: HashSet<Cell> = HashSet::new();
        let mut v = Vec::new();
        for (q, _) in out {
            if seen.insert((q.x, q.y, q.z)) {
                v.push(q);
            }
        }
        return Picked::Far(v);
    }
    let w = place::BotWorld::new(Bw(bot_world(&bot)), &bot.kit.reg);
    if digging {
        for (c2, _) in out {
            if place::clickable(
                &w,
                [c2.x, c2.y, c2.z],
                [me.0, me.1, me.2],
                place::REACH,
                None,
            )
            .is_some()
            {
                return Picked::One(Some(c2));
            }
        }
        return Picked::One(None);
    }
    let name = bot
        .inv
        .inventory
        .items()
        .iter()
        .find(|(_, i)| i.name.ends_with("shulker_box"))
        .map_or("white_shulker_box".to_string(), |(_, i)| i.name.to_string());
    for (c2, _) in out {
        let want = St::new(
            &name,
            vec![("facing".to_string(), c2.facing.clone().unwrap_or_default())],
        );
        let st = [place::Station::at([me.0, me.1, me.2])];
        let o1 = place::WaysOpts::default();
        let o2 = place::WaysOpts {
            sneak_always: true,
            ..place::WaysOpts::default()
        };
        if !place::ways(&w, [c2.x, c2.y, c2.z], &want, &name, &st, &o1).is_empty()
            || !place::ways(&w, [c2.x, c2.y, c2.z], &want, &name, &st, &o2).is_empty()
        {
            return Picked::One(Some(c2));
        }
    }
    Picked::One(None)
}

/// `quarry(job, name, bot, mv, cancel)`: natural ground near the chest dug for temporary blocks (up to 96, 150 s).
pub async fn quarry(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) -> usize {
    let (b, c) = {
        let job = dx.crew.job();
        let c = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z));
        ((job.t.bx, job.t.size), c)
    };
    let c = c.unwrap_or_else(|| B::feet(&dx.io.bot()));
    let ((bx, sz), _) = (b, ());
    let off = move |x: i32, z: i32| {
        x < bx[0] - 3 || x > bx[0] + sz[0] + 2 || z < bx[2] - 3 || z > bx[2] + sz[2] + 2
    };
    let cand: Vec<(Cell, f64)> = view_of(mv, |v| {
        let mut out = Vec::new();
        for ddx in -14..=14 {
            for ddz in -14..=14 {
                for ddy in -3..=1 {
                    let (x, y, z) = (c.0 + ddx, c.1 + ddy, c.2 + ddz);
                    if !off(x, z) || ddx.abs() + ddz.abs() < 4 {
                        continue;
                    }
                    let q = v.name(x, y, z);
                    if !q.as_deref().is_some_and(pure::quarry_block) || !v.free(x, y + 1, z) {
                        continue;
                    }
                    out.push(((x, y, z), js::hypot2(f64::from(ddx), f64::from(ddz))));
                }
            }
        }
        out
    });
    let mut out: Vec<(Cell, f64)> = {
        let bot = dx.io.bot();
        let mut l = B::BotLook::new(&bot);
        cand.into_iter()
            .filter(|(q, _)| !pure::holds_fluid(&mut l, q.0, q.1, q.2))
            .collect()
    };
    out.sort_by(|a, b| crate::build::job::js_cmp(a.1 - b.1));
    let mut got = 0;
    let t0 = dx.now();
    for (q, _) in out {
        if got >= 96 || dx.is(cancel) || dx.now() - t0 > 150000.0 {
            break;
        }
        if super::work::under_crew(dx, q) {
            continue;
        }
        let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
            js::hypot3(
                f64::from(x) + 0.5 - (f64::from(q.0) + 0.5),
                f64::from(y) + 1.62 - (f64::from(q.1) + 0.5),
                f64::from(z) + 0.5 - (f64::from(q.2) + 0.5),
            ) <= 4.0
                && !(x == q.0 && z == q.2)
        });
        let r = mv
            .goto(
                [q.0, q.1, q.2],
                GotoOpts {
                    goal: Some(&mut *g),
                    cancel: cancel.c.clone(),
                    max_nodes: 4000.0,
                    tries: 1,
                    ..GotoOpts::default()
                },
            )
            .await;
        if !r.ok {
            continue;
        }
        if mv.dig([q.0, q.1, q.2], DigTool::Auto).await {
            got += 1;
            mv.goto(
                [q.0, q.1, q.2],
                GotoOpts {
                    max_nodes: 400.0,
                    tries: 1,
                    cancel: cancel.c.clone(),
                    ..GotoOpts::default()
                },
            )
            .await;
        }
    }
    dx.sleep(800.0, "other: drive sleep").await;
    dx.say(&format!(
        "{}: dug {got} blocks of natural ground near the chest for temporary blocks (the chest has none)",
        dx.name
    ));
    got
}

/// `bench(job, name, bot, mv, cancel)`: a waiting cell off the box, 6-14 from the chest, away from lava and the others.
pub async fn bench(dx: &Dx, mv: &mut Mover<DriveHooks>, cancel: &Tok) -> bool {
    let (bx, sz, c) = {
        let job = dx.crew.job();
        let c = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z));
        (job.t.bx, job.t.size, c)
    };
    let c = c.unwrap_or_else(|| B::feet(&dx.io.bot()));
    let others = crew_now(dx);
    let off = move |x: i32, z: i32| {
        x < bx[0] - 2 || x > bx[0] + sz[0] + 1 || z < bx[2] - 2 || z > bx[2] + sz[2] + 1
    };
    let base = move |x: i32, y: i32, z: i32, others: &[[f64; 3]]| {
        let d = js::hypot2(f64::from(x - c.0), f64::from(z - c.2));
        (6.0..=14.0).contains(&d)
            && (y - c.1).abs() <= 2
            && off(x, z)
            && others.iter().all(|q| {
                js::hypot2(q[0] - (f64::from(x) + 0.5), q[2] - (f64::from(z) + 0.5)) >= 2.5
            })
    };
    let f = B::feet(&dx.io.bot());
    if base(f.0, f.1, f.2, &others) && !view_of(mv, |v| v.near_lava(f.0, f.1, f.2)) {
        return true;
    }
    let mut memo = ViewMemo::default();
    let o2 = others.clone();
    let mut g = Box::new(move |cx: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
        base(x, y, z, &o2) && !cx.view(&mut memo).near_lava(x, y, z)
    });
    let r = mv
        .goto(
            [c.0, c.1, c.2],
            GotoOpts {
                goal: Some(&mut *g),
                cancel: cancel.c.clone(),
                max_nodes: 12000.0,
                tries: 2,
                max_drop: Some(3.0),
                ..GotoOpts::default()
            },
        )
        .await;
    let now = B::feet(&dx.io.bot());
    dx.say(&format!(
        "{}: to the bench {}",
        dx.name,
        if r.ok {
            format!("at {} {} {}", now.0, now.1, now.2)
        } else {
            format!(
                "failed ({})",
                super::work::head(&super::work::why_s(&r.why), 80)
            )
        }
    ));
    r.ok
}

/// `job.sectorNeeds` etc. read through the job (for run.rs).
pub fn job_of(dx: &Dx) -> std::sync::MutexGuard<'_, BuildJob> {
    dx.crew.job()
}
