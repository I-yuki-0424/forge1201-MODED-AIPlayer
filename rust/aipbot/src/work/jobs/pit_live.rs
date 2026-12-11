//! The live pit env: [`PitEnv`] over the work env of one bot ([`BotEnv`], env.js `botEnv` as the service builds it for a pit worker).
//! The JS pieces the pit calls that are not env methods are here too: moves.js `cleanTemp`, bridge.js `bridgeToward`, pit.js
//! `supportsBody` / `stepOffSupport` (the fall guard's support test with the cell taken away).

use super::pit::{PitBox, PitWorld, C3};
use super::pit_env::{Drop, ExecOpt, PitEnv, Temp};
use crate::experts::pit::policy::Model;
use crate::nav::env::{Env, Step};
use crate::nav::go::{GoOpts, Target};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use crate::work::bot::env::{out_json, res_json, BotEnv};
use crate::work::shared::{read, write};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

impl PitWorld for BotEnv {
    fn kind(&self, x: i32, y: i32, z: i32) -> K {
        BotEnv::kind(self, [x, y, z])
    }
    fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        BotEnv::name(self, [x, y, z])
    }
    fn standable(&self, x: i32, y: i32, z: i32) -> bool {
        let b = self.io.bot();
        let v = crate::skills::world::standable(&mut Wv::of(&b, &self.rules), x, y, z);
        v
    }
}

/// A walk's target from the pit's JSON ({x, y?, z, level?}).
pub fn target_of(t: &Json) -> Target {
    let n = |k: &str| t.get(k).num().map(|v| v as i32);
    Target {
        x: n("x").unwrap_or(0),
        z: n("z").unwrap_or(0),
        y: n("y"),
        level: n("level"),
        surface: t.get("surface").bool() == Some(true),
    }
}
/// go.js options from the pit's JSON ({near, nearY, deadline}; `why` is the walk's label, not an option of the walker).
pub fn go_opts_of(o: &Json) -> GoOpts {
    GoOpts {
        near: o.get("near").num(),
        near_y: o.get("nearY").num(),
        deadline: o.get("deadline").num(),
        ..GoOpts::default()
    }
}

/// moves.js `cleanTemp`'s per-env failure counts (`env.tempFails`), per bot.
fn temp_fails() -> &'static Mutex<HashMap<(String, C3), u32>> {
    static F: OnceLock<Mutex<HashMap<(String, C3), u32>>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(HashMap::new()))
}

impl BotEnv {
    fn view(&self) -> Vec<(C3, f64)> {
        let Some(ws) = self.work.ws.clone() else {
            return Vec::new();
        };
        let pos = self.io.bot().act.body.entity.pos;
        let dim = self.dimension();
        let t = read(&ws.temps);
        t.view_list(&self.me, &dim, Some(pos))
            .into_iter()
            .map(|r| ([r.x, r.y, r.z], r.at))
            .collect()
    }

    /// moves.js `cleanTemp(env)`: what is still standing of this bot's temporary blocks within a few steps, six a call, three tries a block.
    pub async fn clean_temp_view(&mut self) -> u32 {
        let list = self.view();
        if list.is_empty() {
            return 0;
        }
        let (mut n, mut tried) = (0, 0);
        let f = self.feet();
        let dim = self.dimension();
        for (c, at) in list {
            let kind = BotEnv::kind(self, c);
            if kind == K::Unknown {
                continue;
            }
            let k = (self.me.clone(), c);
            if kind != K::Solid {
                if self.now() - at < 5000.0 {
                    continue;
                }
                if let Some(ws) = &self.work.ws {
                    write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
                }
                continue;
            }
            if c[0] == f[0] && c[2] == f[2] && c[1] == f[1] - 1 {
                continue;
            }
            let fails = temp_fails()
                .lock()
                .map(|m| m.get(&k).copied().unwrap_or(0))
                .unwrap_or(0);
            if aipcore::jsmath::hypot([f64::from(c[0] - f[0]), f64::from(c[2] - f[2])]) > 6.0
                || (c[1] - f[1]).abs() > 6
                || tried >= 6
                || fails >= 3
            {
                continue;
            }
            tried += 1;
            let a = j::o(vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
            ]);
            let m = self.exec_o("mine", a, false, None, None).await;
            let after = BotEnv::kind(self, c);
            if let Ok(mut fm) = temp_fails().lock() {
                if m.ok || (after != K::Solid && after != K::Unknown) {
                    if let Some(ws) = &self.work.ws {
                        write(&ws.temps).remove(&dim, (c[0], c[1], c[2]));
                    }
                    fm.remove(&k);
                    n += 1;
                } else {
                    *fm.entry(k).or_insert(0) += 1;
                }
            }
        }
        n
    }

    /// bridge.js `bridgeToward(env, S, {road})`.
    pub async fn bridge_toward_cell(&mut self, s: [i32; 2], road: bool) -> Json {
        let from = self.feet();
        let plan = {
            let b = self.io.bot();
            let mut w = Wv::of(&b, &self.rules);
            crate::work::bot::abyss::plan_toward(&mut |x, y, z| w.kind_at(x, y, z), from, s, 40)
        };
        let plan = match plan {
            Ok(p) => p,
            Err(no) => return res_json(false, Some(no.reason), no.detail),
        };
        let mut placed = 0usize;
        for seg in &plan.segments {
            if self.unit.is_set() {
                return res_json(
                    false,
                    Some("cancelled"),
                    j::o(vec![("placed", j::i(placed as i64))]),
                );
            }
            let cells = j::a(
                seg.cells
                    .iter()
                    .map(|c| j::o(vec![("x", j::i(c[0].into())), ("z", j::i(c[1].into()))]))
                    .collect(),
            );
            let a = j::o(vec![
                ("y", j::i(from[1].into())),
                ("cells", cells),
                ("road", j::b(road)),
            ]);
            let r = self.run_o("bridge", a).await;
            placed += r.detail.get("placed").items().len();
            if !r.ok {
                let d = j::merge(
                    if matches!(r.detail, Json::Obj(_)) {
                        r.detail.clone()
                    } else {
                        j::o(vec![])
                    },
                    j::o(vec![
                        ("stage", j::s("bridge")),
                        ("placed", j::i(placed as i64)),
                    ]),
                );
                return res_json(false, r.reason.map(|x| x.as_str()), d);
            }
        }
        j::o(vec![
            ("ok", j::b(true)),
            ("placed", j::i(placed as i64)),
            ("landed", j::b(plan.landed)),
            ("stop", j::s(plan.stop)),
            ("at", j::cell(self.feet())),
        ])
    }

    /// pit.js `supportsBody(env, c)`: the body is held now (the fall guard's test) and is not with `c` gone.
    /// B2 (unit b2mineb): a gravity block (sand, gravel ...) resting on `c` falls when `c` goes, so the whole falling column over `c`
    /// counts as gone: a bot on gravel over a cave is held by the gravel only while the cell under the gravel stands.
    pub fn supports_body_at(&self, c: C3) -> bool {
        let b = self.io.bot();
        let p = b.act.body.entity.pos;
        let Some(world) = b.session.world() else {
            return false;
        };
        let reg = &b.kit.reg;
        let mut real = b.act.overlay.over(world.snapshot_for(b.session.bot));
        let cells = falling_column(reg, &mut real, c, (p[1] + 1e-3).floor() as i32 - 1);
        let top = cells.last().map_or(c[1], |q| q[1]);
        if f64::from(c[1]) > (p[1] + 1e-3).floor() - 1.0 || f64::from(top) < p[1].floor() - 4.0 {
            return false;
        }
        let now = crate::act::fallguard::held(reg, &mut real, p[0], p[1], p[2], 3.0);
        if !now {
            if crate::bot::fall_trace() {
                eprintln!("[fall-trace] supports {c:?} pos {p:?} not held now");
            }
            return false;
        }
        let mut gone = Without {
            w: b.act.overlay.over(world.snapshot_for(b.session.bot)),
            cells,
        };
        let r = !crate::act::fallguard::held(reg, &mut gone, p[0], p[1], p[2], 3.0);
        if crate::bot::fall_trace() {
            let mut col = Vec::new();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for dy in 1..=5 {
                        let q = [c[0] + dx, (p[1] + 1e-3).floor() as i32 - dy, c[2] + dz];
                        if let Some(s) = aipcore::world::World::state(&mut real, q[0], q[1], q[2]) {
                            if s != 0 {
                                col.push(format!(
                                    "{},{},{}:{}",
                                    q[0],
                                    q[1],
                                    q[2],
                                    reg.state_name(s)
                                ));
                            }
                        }
                    }
                }
            }
            eprintln!(
                "[fall-trace] supports {c:?} pos {p:?} ground {} -> {r} solid near {}",
                b.act.body.entity.on_ground,
                col.join(" ")
            );
        }
        r
    }

    /// pit.js `stepOffSupport(env, c)`.
    pub async fn step_off_support_at(&mut self, c: C3) -> bool {
        let f = self.feet();
        let mut cand: Vec<(C3, f64)> = Vec::new();
        {
            let b = self.io.bot();
            let Some(world) = b.session.world() else {
                return false;
            };
            let reg = &b.kit.reg;
            let mut w = Wv::of(&b, &self.rules);
            let cells = {
                let mut real = b.act.overlay.over(world.snapshot_for(b.session.bot));
                falling_column(reg, &mut real, c, f[1] + 1)
            };
            let mut gone = Without {
                w: b.act.overlay.over(world.snapshot_for(b.session.bot)),
                cells,
            };
            for dx in -2..=2 {
                for dz in -2..=2 {
                    for dy in [0, 1, -1] {
                        let (x, y, z) = (f[0] + dx, f[1] + dy, f[2] + dz);
                        if (x == c[0] && z == c[2])
                            || !crate::skills::world::standable(&mut w, x, y, z)
                        {
                            continue;
                        }
                        if !crate::act::fallguard::held(
                            reg,
                            &mut gone,
                            f64::from(x) + 0.5,
                            f64::from(y),
                            f64::from(z) + 0.5,
                            3.0,
                        ) {
                            continue;
                        }
                        let d = aipcore::jsmath::hypot([
                            f64::from(x) + 0.5 - (f64::from(c[0]) + 0.5),
                            f64::from(y) + 1.62 - (f64::from(c[1]) + 0.5),
                            f64::from(z) + 0.5 - (f64::from(c[2]) + 0.5),
                        ]);
                        if d > 4.3 {
                            continue;
                        }
                        cand.push((
                            [x, y, z],
                            aipcore::jsmath::hypot([f64::from(dx), f64::from(dz)])
                                + f64::from(dy.abs()),
                        ));
                    }
                }
            }
        }
        cand.sort_by(|a, b| super::pit::js_cmp(a.1 - b.1));
        for (t, _) in cand.into_iter().take(3) {
            let m = self
                .exec_o("move_to", j::cell(t), false, Some(200), None)
                .await;
            if m.ok && !self.supports_body_at(c) {
                return true;
            }
        }
        false
    }
}

/// A world with some cells taken away (air).
pub(crate) struct Without<W> {
    pub(crate) w: W,
    pub(crate) cells: Vec<C3>,
}
impl<W: aipcore::world::World> aipcore::world::World for Without<W> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self.cells.contains(&[x, y, z]) {
            return Some(0);
        }
        self.w.state(x, y, z)
    }
}

/// B2 (unit b2mineb): `c` and the gravity blocks stacked on it up to `y_max` (they fall when `c` is mined), bottom first.
pub(crate) fn falling_column<W: aipcore::world::World + ?Sized>(
    reg: &crate::data::Registry,
    w: &mut W,
    c: C3,
    y_max: i32,
) -> Vec<C3> {
    let mut out = vec![c];
    let mut y = c[1] + 1;
    while y <= y_max {
        let Some(s) = w.state(c[0], y, c[2]) else {
            break;
        };
        if !crate::data::rules::is_falling(reg.state_name(s)) {
            break;
        }
        out.push([c[0], y, c[2]]);
        y += 1;
    }
    out
}

impl PitEnv for BotEnv {
    fn here(&self) -> C3 {
        self.feet()
    }
    fn now(&self) -> f64 {
        BotEnv::now(self)
    }
    fn me(&self) -> Option<String> {
        Some(self.me.clone())
    }
    fn dim(&self) -> String {
        self.dimension()
    }
    fn cancelled(&self) -> bool {
        self.unit.is_set()
    }
    fn wrong_dim(&self) -> bool {
        self.wrong_dimension()
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecOpt) -> Step<'a, Json> {
        Box::pin(async move {
            // env.js `exec`: an instruction the router serves goes through `envObj.command(name, args, o)`, whose chain ends at
            // `o.deadline` and whose travel carries it (router.js `deps.deadline`)
            if let Some(d) = o.deadline.filter(|d| *d != 0.0) {
                if !o.raw
                    && self.work.settings.stack_jobs
                    && crate::stack::router::ROUTED.contains(&name)
                {
                    let mut dl = Deadline {
                        env: self,
                        deadline: d,
                    };
                    return out_json(&crate::stack::router::run(&mut dl, name, &args).await);
                }
            }
            let ticks = o.max_ticks.or_else(|| {
                o.deadline.map(|d| {
                    let t = crate::skills::runner::js_round((d - BotEnv::now(self)) / 50.0);
                    t.max(40.0) as u64
                })
            });
            out_json(&self.exec_o(name, args, o.raw, ticks, None).await)
        })
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Json> {
        Box::pin(async move { out_json(&self.run_o(name, args).await) })
    }
    fn nav<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        Box::pin(async move { self.nav_go(target_of(&t), go_opts_of(&o)).await })
    }
    fn travel<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        Box::pin(async move { BotEnv::travel(self, target_of(&t), go_opts_of(&o)).await })
    }
    fn lift<'a>(&'a mut self, c: C3, o: Json) -> Step<'a, Json> {
        Box::pin(async move {
            let n = |k: &str, d: i32| o.get(k).num().map_or(d, |v| v as i32);
            let (radius, down, up) = (n("radius", 5), n("down", 0), n("up", 2));
            self.lift_to(c, radius, down, up, "job", "").await
        })
    }
    fn rejoin<'a>(&'a mut self, c: C3) -> Step<'a, Json> {
        Box::pin(async move { BotEnv::rejoin(self, Some(c), "back to the job").await })
    }
    fn bridge_toward<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        Box::pin(async move {
            let s = [
                t.get("x").num().unwrap_or(0.0) as i32,
                t.get("z").num().unwrap_or(0.0) as i32,
            ];
            self.bridge_toward_cell(s, o.get("road").bool() == Some(true))
                .await
        })
    }
    fn gap_on(&mut self, s: C3) -> Option<([i32; 2], bool)> {
        let here = self.feet();
        let min_y = Env::min_y(self);
        let b = self.io.bot();
        let mut w = Wv::of(&b, &self.rules);
        crate::work::bot::abyss::gap_on(
            &mut |x, y, z| w.kind_at(x, y, z),
            here,
            [s[0], s[2]],
            min_y,
        )
    }
    fn launch_cells(&mut self, s: C3) -> Vec<C3> {
        let here = self.feet();
        let min_y = Env::min_y(self);
        let b = self.io.bot();
        let mut w = Wv::of(&b, &self.rules);
        crate::work::bot::abyss::launch_cells(
            &mut |x, y, z| w.kind_at(x, y, z),
            here,
            [s[0], s[2]],
            min_y,
            12,
            4,
        )
    }
    fn profile(&self) -> Option<(bool, i32)> {
        BotEnv::profile(self).map(|p| (p.void_below == Some(true), p.min_y))
    }
    fn items<'a>(&'a mut self, near: [f64; 3], r: f64) -> Step<'a, Vec<Drop>> {
        let list = crate::work::bot::drops::items(&self.io.bot(), near, r)
            .into_iter()
            .map(|d| Drop {
                id: j::i(d.id.into()),
                name: d.name,
            })
            .collect();
        Box::pin(async move { list })
    }
    fn have(&self, item: &str) -> f64 {
        self.have_n(item)
    }
    fn reserved(&self, item: &str) -> f64 {
        self.pack.reserved_of(item)
    }
    fn temp_item(&mut self, n: u32) -> Option<String> {
        Env::temp_item(self, n)
    }
    fn temp_only(&self) -> bool {
        !self.pack.temp_blocks.only().is_empty()
    }
    fn recover<'a>(&'a mut self, level: i32, failure: &'a Json) -> Step<'a, ()> {
        Box::pin(async move { BotEnv::recover(self, level, failure.get("reason").str()).await })
    }
    fn pause<'a>(&'a mut self, ticks: u32) -> Step<'a, ()> {
        Box::pin(async move { self.sleep_ms(f64::from(ticks) * 50.0).await })
    }
    fn crowded(&self) -> bool {
        BotEnv::crowded(self)
    }
    fn step_aside<'a>(&'a mut self) -> Step<'a, ()> {
        Box::pin(async move {
            let _ = BotEnv::step_aside(self).await;
        })
    }
    fn within(&self) -> Option<PitBox> {
        self.within.as_ref().and_then(|b| PitBox::of(b).ok())
    }
    fn temp_size(&self) -> usize {
        self.view().len()
    }
    fn temp_has(&self, c: C3) -> bool {
        self.view().iter().any(|v| v.0 == c)
    }
    fn temp_set(&mut self, c: C3) {
        if let Some(ws) = self.work.ws.clone() {
            let dim = self.dimension();
            write(&ws.temps).view_set(&self.me, &dim, c[0], c[1], c[2], None);
        }
    }
    fn has_temps(&self) -> bool {
        self.work.ws.is_some()
    }
    fn temp_kind(&self, dim: &str, c: C3) -> Option<String> {
        let ws = self.work.ws.as_ref()?;
        let t = read(&ws.temps);
        t.get(dim, (c[0], c[1], c[2])).map(|r| r.kind.to_string())
    }
    fn temps_list(&self) -> Vec<(String, Temp)> {
        let Some(ws) = &self.work.ws else {
            return Vec::new();
        };
        read(&ws.temps)
            .list(|_| true)
            .into_iter()
            .map(|r| {
                (
                    r.dim.to_string(),
                    Temp {
                        cell: [r.x, r.y, r.z],
                        kind: r.kind.to_string(),
                    },
                )
            })
            .collect()
    }
    fn temps_remove(&mut self, dim: &str, c: C3) {
        if let Some(ws) = &self.work.ws {
            write(&ws.temps).remove(dim, (c[0], c[1], c[2]));
        }
    }
    fn others(&self) -> Vec<[f64; 3]> {
        BotEnv::others(self).into_iter().map(|s| s.pos).collect()
    }
    fn supports_body(&self, c: C3) -> bool {
        self.supports_body_at(c)
    }
    fn step_off_support<'a>(&'a mut self, c: C3) -> Step<'a, bool> {
        Box::pin(async move { self.step_off_support_at(c).await })
    }
    fn clean_temp<'a>(&'a mut self) -> Step<'a, ()> {
        Box::pin(async move {
            let _ = self.clean_temp_view().await;
        })
    }
    fn pit_model(&self) -> Option<Arc<Model>> {
        crate::experts::Models::shared().pit()
    }
}

/// The work env as the router's dependencies with the caller's deadline (env.js `command(name, args, {deadline})`).
struct Deadline<'e> {
    env: &'e mut BotEnv,
    deadline: f64,
}

impl crate::stack::router::Deps for Deadline<'_> {
    fn io(&self) -> &Arc<crate::skills::exec::Io> {
        crate::stack::router::Deps::io(&*self.env)
    }
    fn rules(&self) -> &Arc<crate::skills::Rules> {
        crate::stack::router::Deps::rules(&*self.env)
    }
    fn here(&self) -> [i32; 3] {
        crate::stack::router::Deps::here(&*self.env)
    }
    fn exec<'a>(
        &'a mut self,
        name: &'a str,
        args: Json,
        atomic: bool,
    ) -> Step<'a, crate::skills::runner::Outcome> {
        Box::pin(async move {
            let t0 = BotEnv::now(self.env);
            let a = args.to_string();
            let r = crate::stack::router::Deps::exec(&mut *self.env, name, args, atomic).await;
            slow(self.env, "exec", name, &a, t0, &r);
            r
        })
    }
    fn travel<'a>(
        &'a mut self,
        to: crate::stack::router::Travel,
    ) -> Step<'a, crate::skills::runner::Outcome> {
        Box::pin(async move {
            let t0 = BotEnv::now(self.env);
            let a = format!("{to:?}");
            let r = crate::stack::router::Deps::travel(&mut *self.env, to).await;
            slow(self.env, "travel", "", &a, t0, &r);
            r
        })
    }
    fn escape<'a>(
        &'a mut self,
        target: Option<[i32; 3]>,
    ) -> Option<Step<'a, crate::skills::runner::Outcome>> {
        let t0 = BotEnv::now(self.env);
        let f = crate::stack::router::Deps::escape(&mut *self.env, target)?;
        Some(Box::pin(async move {
            let r = f.await;
            if std::env::var_os("AIPBOT_DEBUG_NOTES").is_some() {
                println!("[host] escape {target:?}: {} ms", r.ms);
            }
            let _ = t0;
            r
        }))
    }
    fn obtain<'a>(
        &'a mut self,
        item: &'a str,
        count: i64,
    ) -> Option<Step<'a, crate::skills::runner::Outcome>> {
        crate::stack::router::Deps::obtain(&mut *self.env, item, count)
    }
    fn night<'a>(&'a mut self) -> Option<Step<'a, Option<(f64, bool)>>> {
        crate::stack::router::Deps::night(&mut *self.env)
    }
    fn cancelled(&self) -> bool {
        crate::stack::router::Deps::cancelled(&*self.env)
    }
    fn deadline(&self) -> Option<f64> {
        Some(self.deadline)
    }
    fn clock(&self) -> f64 {
        crate::stack::router::Deps::clock(&*self.env)
    }
    fn unmet(&mut self, name: &str, args: &Json) -> Option<Vec<Json>> {
        crate::stack::router::Deps::unmet(&mut *self.env, name, args)
    }
}

/// AIPBOT_DEBUG_NOTES: a router step of a pit cell that took more than 30 s, on stdout (a diagnostic of the host only).
fn slow(
    env: &BotEnv,
    what: &str,
    name: &str,
    args: &str,
    t0: f64,
    r: &crate::skills::runner::Outcome,
) {
    let ms = BotEnv::now(env) - t0;
    if ms > 30000.0 && std::env::var_os("AIPBOT_DEBUG_NOTES").is_some() {
        println!(
            "[host] slow {what} {name} {} {} ms: ok {} {:?} {}",
            args.chars().take(200).collect::<String>(),
            ms,
            r.ok,
            r.reason,
            r.detail.to_string().chars().take(1500).collect::<String>()
        );
    }
}
