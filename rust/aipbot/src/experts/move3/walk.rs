//! src/experts/move3/walk.js: the learned walk. The policy decides one cell-level action at a time and the action layer's commands carry it
//! out (`move_to` one cell, the work layer's bridge / pillar / descend moves, a blind `mine`). Everything the policy sees comes from the bot's
//! world view (view.rs); success is judged from where the bot stands. Same call and result shape as the chunk router.

use super::policy::{act, Model};
use super::rules::{self, Kind, Res, State, View};
use super::spec::*;
use super::view::MView;
use crate::experts::jsx::Rand;
use crate::nav::env::{exec, run_move, Env, ExecO, R};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use aipcore::jsmath::{hypot, round};
use std::collections::HashMap;

/// farther targets are not this policy's business (the grid it was trained on is 40 x 32 x 40)
pub const MAX_ACROSS: f64 = 48.0;
pub const MAX_LEVELS: f64 = 30.0;

fn fatal(r: &str) -> bool {
    matches!(r, "died" | "disconnected" | "cancelled" | "wrong_dimension")
}

/// A walk's target {x, z, y?, level?}.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct To {
    pub x: i32,
    pub z: i32,
    pub y: Option<i32>,
    pub level: Option<i32>,
}

/// walk.js `levelOf(w, to, here)`: the arrival level when the caller gave none (the standable cell of the column nearest the bot's level).
pub fn level_of(w: &mut Wv, to: To, here: [i32; 3]) -> Option<i32> {
    if let Some(y) = to.y {
        return Some(y);
    }
    if let Some(l) = to.level {
        return Some(l);
    }
    struct Codes<'w, 'a>(&'w mut Wv<'a>);
    impl View for Codes<'_, '_> {
        fn code(&mut self, x: i32, y: i32, z: i32) -> u8 {
            match self.0.kind_at(x, y, z) {
                K::Air | K::Climb => AIR,
                K::Solid => SOLID,
                _ => ROCK,
            }
        }
        fn in_box(&self, _: i32, _: i32, _: i32) -> bool {
            false
        }
        fn bots(&self) -> &[[i32; 3]] {
            &[]
        }
    }
    let mut v = Codes(w);
    let mut ys = Vec::new();
    let mut y = here[1] + 24;
    while y >= here[1] - 24 {
        if rules::standable(&mut v, to.x, y, to.z) {
            ys.push(y);
        }
        y -= 1;
    }
    ys.sort_by_key(|y| (y - here[1]).abs());
    ys.first().copied()
}

/// walk.js `supportCell(env, view)`: the feet cell, unless it has no floor while the body rests on ground; then the standable cell the
/// body overlaps most.
pub fn support_cell(view: &mut dyn View, here: [i32; 3], pos: Option<[f64; 3]>) -> [i32; 3] {
    let Some(p) = pos else { return here };
    if rules::standable(view, here[0], here[1], here[2]) {
        return here;
    }
    let h = 0.3;
    let mut xs = vec![(p[0] - h).floor() as i32];
    let x2 = (p[0] + h).floor() as i32;
    if !xs.contains(&x2) {
        xs.push(x2);
    }
    let mut zs = vec![(p[2] - h).floor() as i32];
    let z2 = (p[2] + h).floor() as i32;
    if !zs.contains(&z2) {
        zs.push(z2);
    }
    let mut best: Option<([i32; 3], f64)> = None;
    for &x in &xs {
        for &z in &zs {
            if !rules::standable(view, x, here[1], z) {
                continue;
            }
            let (xf, zf) = (f64::from(x), f64::from(z));
            let ov = (f64::min(p[0] + h, xf + 1.0) - f64::max(p[0] - h, xf))
                * (f64::min(p[2] + h, zf + 1.0) - f64::max(p[2] - h, zf));
            if best.is_none_or(|b| ov > b.1) {
                best = Some(([x, here[1], z], ov));
            }
        }
    }
    best.map_or(here, |b| b.0)
}

/// walk.js `rescueCell(view, here, tgt)`: the nearest standable cell within 8 blocks, a little toward the target.
pub fn rescue_cell(view: &mut dyn View, here: [i32; 3], tgt: [i32; 3]) -> Option<[i32; 3]> {
    let mut best: Option<([i32; 3], f64)> = None;
    let bots = view.bots().to_vec();
    for dx in -8..=8 {
        for dz in -8..=8 {
            for dy in -4..=3 {
                let (x, y, z) = (here[0] + dx, here[1] + dy, here[2] + dz);
                if !rules::standable(view, x, y, z) || bots.iter().any(|b| b[0] == x && b[2] == z) {
                    continue;
                }
                let score = hypot([f64::from(dx), f64::from(dz)])
                    + f64::from(dy.abs())
                    + 0.15 * hypot([f64::from(x - tgt[0]), f64::from(z - tgt[2])]);
                if best.is_none_or(|b| score < b.1) {
                    best = Some(([x, y, z], score));
                }
            }
        }
    }
    best.map(|b| b.0)
}

/// walk.js `recenter(env, c)`: walk the body to the middle of its own cell (forward with the look toward it), up to ~1 s.
pub async fn recenter(env: &mut dyn Env, c: [i32; 3]) {
    for _ in 0..14 {
        if env.cancel().is_set() {
            break;
        }
        let p = env.io().bot().act.body.entity.pos;
        let (dx, dz) = (f64::from(c[0]) + 0.5 - p[0], f64::from(c[2]) + 0.5 - p[2]);
        let d = hypot([dx, dz]);
        if d < 0.18 {
            break;
        }
        {
            let mut b = env.io().bot();
            b.look(crate::act::jsmath::atan2(-dx, -dz), 0.0, true);
        }
        env.set_control(crate::act::Key::Forward, true);
        env.sleep((d * 160.0).clamp(40.0, 120.0)).await;
        env.set_control(crate::act::Key::Forward, false);
        env.sleep(60.0).await;
    }
}

fn feet_of(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        (p[1] + 1e-3).floor() as i32,
        p[2].floor() as i32,
    ]
}

/// walk.js `perform(env, a, r, here)`.
pub async fn perform(env: &mut dyn Env, r: &Res, here: [i32; 3]) -> R {
    let ticks = |n: u64| ExecO {
        max_ticks: Some(n),
        cancel: None,
    };
    match r.kind {
        Kind::Move => exec(env, "move_to", j::cell(r.pos), ticks(160)).await,
        Kind::Place => {
            let f = feet_of(env.io().bot().act.body.entity.pos);
            let mut chain = Vec::new();
            if f[0] != here[0] || f[2] != here[2] {
                if (f[0] - here[0]).abs() + (f[2] - here[2]).abs() != 1 {
                    let m = exec(env, "move_to", j::cell(here), ticks(120)).await;
                    if !m.ok {
                        return m;
                    }
                } else {
                    chain.push(xz(here[0], here[2]));
                }
            }
            let cell = r.cell.unwrap_or(r.pos);
            chain.push(xz(cell[0], cell[2]));
            let args = j::o(vec![
                ("y", j::i(here[1].into())),
                ("cells", j::a(chain)),
                ("keep", j::b(true)),
            ]);
            run_move(env, "bridge", args).await
        }
        Kind::Pillar => {
            recenter(env, here).await;
            run_move(env, "pillar", j::o(vec![("levels", j::i(1))])).await
        }
        Kind::Descend => {
            recenter(env, here).await;
            run_move(env, "descend", j::o(vec![("levels", j::i(1))])).await
        }
        Kind::Dig => {
            let c = r.cell.unwrap_or(r.pos);
            if c[0] == here[0] && c[2] == here[2] && c[1] < here[1] {
                recenter(env, here).await;
            }
            let args = j::o(vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
                ("blind", j::b(true)),
            ]);
            exec(env, "mine", args, ExecO::default()).await
        }
        Kind::Wait => {
            env.sleep(250.0).await;
            R::ok()
        }
    }
}

fn xz(x: i32, z: i32) -> Json {
    j::o(vec![("x", j::i(x.into())), ("z", j::i(z.into()))])
}

/// walk3's options.
#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    pub near: Option<f64>,
    pub near_y: Option<f64>,
    pub max_decisions: Option<f64>,
    pub temperature: Option<f64>,
    /// false: do not refuse far targets
    pub refuse: Option<bool>,
}

/// walk.js `walk3(env, to, o)`: {ok: true, decisions, walked, move3} or {ok: false, reason, detail, move3}. `rnd`: Math.random (the
/// sampled choices with a temperature).
pub async fn walk3(
    env: &mut dyn Env,
    to: To,
    o: Opts,
    model: Option<&Model>,
    rnd: &mut dyn Rand,
) -> Json {
    let Some(model) = model else {
        return fail(
            "refused",
            j::o(vec![(
                "why",
                j::s("no move3 policy file (models/experts/move3.json)"),
            )]),
        );
    };
    let mut info = Info(vec![
        ("decisions".into(), j::n(0.0)),
        ("fails".into(), j::n(0.0)),
        ("tool".into(), j::n(0.0)),
        ("ms".into(), j::n(0.0)),
        (
            "model".into(),
            j::s(model.name.as_deref().unwrap_or("move3")),
        ),
    ]);
    let start = env.here();
    let ty = {
        let io = env.io().clone();
        let rules = env.rules().clone();
        let b = io.bot();
        let v = level_of(&mut Wv::of(&b, &rules), to, start);
        v
    };
    let Some(ty) = ty else {
        return info.out(fail("refused", j::o(vec![("why", j::s("no cell to stand on in the target column within 24 levels of the bot (the chunk may not be loaded): the chunk router decides"))])));
    };
    if o.refuse != Some(false)
        && (hypot([f64::from(to.x - start[0]), f64::from(to.z - start[2])]) > MAX_ACROSS
            || f64::from((ty - start[1]).abs()) > MAX_LEVELS)
    {
        return info.out(fail(
            "refused",
            j::o(vec![(
                "why",
                j::s("farther than 48 blocks across or 30 levels: the chunk router's walk"),
            )]),
        ));
    }
    let near = o.near.unwrap_or(2.0);
    let near_y = o.near_y.unwrap_or(if to.level.is_some() && to.y.is_none() {
        8.0
    } else {
        1.0
    });
    let tgt = [to.x, ty, to.z];
    let max_dec = o.max_decisions.filter(|m| *m != 0.0).unwrap_or(HORIZON);
    let mut st = State {
        pos: start,
        tgt,
        near,
        near_y,
        pack: env.pack_count(),
        hp: Some(read_hp(env)),
        t: 0.0,
        since: 0.0,
        last: WAIT as i64,
        visits: HashMap::from([((start[0], start[2]), 1.0)]),
    };
    let mut best = rules::dist3(start, tgt);
    let mut fails_row = 0u32;
    let mut planned = 0.0;
    let temp = o.temperature.unwrap_or_else(|| env.move3_temperature());
    // action@cell -> the decision until which it is left out; times chosen
    let mut tabu: HashMap<String, f64> = HashMap::new();
    let mut loops: HashMap<String, u32> = HashMap::new();
    let mut idle_n = 0u32;
    let min_y = env.min_y();
    while st.t < max_dec {
        if env.cancel().is_set() {
            return info.out(j::o(vec![
                ("ok", j::b(false)),
                ("reason", j::s("cancelled")),
            ]));
        }
        if env.wrong_dim() {
            return info.out(fail(
                "wrong_dimension",
                j::o(vec![(
                    "why",
                    j::s("the bot is not in the dimension of the target"),
                )]),
            ));
        }
        let mut view = MView::of(env);
        let pos = env.io().bot().act.body.entity.pos;
        let h0 = env.here();
        let here = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let mut w = Wv::of(&b, &rules);
            let v = support_cell(&mut view.live(&mut w), h0, Some(pos));
            v
        };
        st.pos = here;
        if rules::arrived(here, tgt, near, near_y) {
            let walked = round(hypot([
                f64::from(here[0] - start[0]),
                f64::from(here[2] - start[2]),
            ]));
            return info.out(j::o(vec![
                ("ok", j::b(true)),
                ("decisions", j::n(st.t)),
                ("walked", j::n(walked)),
            ]));
        }
        let t0 = env.now();
        st.pack = env.pack_count();
        st.hp = Some(read_hp(env));
        let (res, mut mask, rescue) = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let mut w = Wv::of(&b, &rules);
            let mut lv = view.live(&mut w);
            let res = rules::results(&mut lv, &st, min_y);
            let mask = res.map(|r| r.valid);
            let rescue = rescue_cell(&mut lv, here, tgt);
            (res, mask, rescue)
        };
        let mut ban = [false; NA];
        for (a, b) in ban.iter_mut().enumerate() {
            let k = format!("{a}@{},{},{}", here[0], here[1], here[2]);
            if tabu.get(&k).is_some_and(|until| *until > st.t) {
                *b = true;
            }
        }
        // a dig down only for a drop of three blocks or less (here, not in rules.rs: that is the simulator's contract)
        if mask[DIGDOWN] && here[1] - res[DIGDOWN].pos[1] > 3 {
            mask[DIGDOWN] = false;
        }
        if mask.iter().enumerate().all(|(i, m)| !m || i == WAIT) {
            idle_n += 1;
        } else {
            idle_n = 0;
        }
        let (on_ground, in_water) = {
            let b = env.io().bot();
            (b.act.body.entity.on_ground, b.act.body.entity.in_water)
        };
        if idle_n >= 2 && (on_ground || in_water) {
            if let Some(q) = rescue {
                info.add("rescues", 1.0);
                idle_n = 0;
                let rr = exec(
                    env,
                    "move_to",
                    j::cell(q),
                    ExecO {
                        max_ticks: Some(300),
                        cancel: None,
                    },
                )
                .await;
                st.t += 1.0;
                if !rr.ok {
                    info.add("fails", 1.0);
                    fails_row += 1;
                    if fatal(rr.reason()) {
                        let d = j::merge(obj(&rr.detail), j::o(vec![("action", j::s("rescue"))]));
                        return info.out(fail(rr.reason(), d));
                    }
                } else {
                    fails_row = 0;
                }
                continue;
            }
        }
        let x = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let mut w = Wv::of(&b, &rules);
            let v = super::obs::observe(&mut view.live(&mut w), &st);
            v
        };
        let mut a = act(model, &x, &mask, &ban, temp, rnd).0;
        if a >= 0 && a as usize != WAIT {
            let lk = format!("{a}@{},{},{}", here[0], here[1], here[2]);
            let n = loops.get(&lk).copied().unwrap_or(0) + 1;
            loops.insert(lk.clone(), n);
            if n >= 3 {
                tabu.insert(lk.clone(), st.t + 10.0);
                loops.insert(lk, 0);
                ban[a as usize] = true;
                info.add("loops", 1.0);
                a = act(model, &x, &mask, &ban, temp, rnd).0;
            }
        }
        if a < 0 {
            a = WAIT as i32;
        }
        planned += env.now() - t0;
        info.add("decisions", 1.0);
        let t1 = env.now();
        let row = res[a as usize];
        let mut r = perform(env, &row, here).await;
        info.add("tool", env.now() - t1);
        st.t += 1.0;
        st.last = i64::from(a);
        let after = env.here();
        let k = (after[0], after[2]);
        let v = f64::min(st.visits.get(&k).copied().unwrap_or(0.0) + 1.0, 100.0);
        st.visits.insert(k, v);
        let d = rules::dist3(after, tgt);
        if d < best - 0.5 {
            best = d;
            st.since = 0.0;
        } else {
            st.since += 1.0;
        }
        // a reflex took the body for a moment (its command ends 'cancelled'): not the caller's cancel
        if !r.ok && r.reason() == "cancelled" && !env.cancel().is_set() && env.rules().preempted() {
            let mut i = 0;
            while i < 100 && env.rules().preempted() {
                env.sleep(100.0).await;
                i += 1;
            }
            r.reason = Some("preempted".into());
        }
        // the physics did not tick for 3 s while the bot is still in the game: not a disconnect (bot.md: the host owns this timer)
        if !r.ok
            && r.reason() == "disconnected"
            && r.detail
                .get("why")
                .str()
                .is_some_and(|w| w.contains("physics tick"))
        {
            let mut i = 0;
            while i < 50 && !env.io().bot().is_closed() && env.now() - t1 <= 12000.0 {
                env.sleep(250.0).await;
                i += 1;
            }
            if !env.io().bot().is_closed() {
                r.reason = Some("stalled".into());
            }
        }
        if !r.ok {
            info.add("fails", 1.0);
            fails_row += 1;
            if fatal(r.reason()) {
                let d = j::merge(
                    obj(&r.detail),
                    j::o(vec![("action", j::s(ACTIONS[a as usize]))]),
                );
                return info.out(fail(r.reason(), d));
            }
            tabu.insert(
                format!("{a}@{},{},{}", here[0], here[1], here[2]),
                st.t + 4.0,
            );
            if fails_row >= 8 {
                let d = j::merge(
                    obj(&r.detail),
                    j::o(vec![
                        ("why", j::s("8 actions in a row failed")),
                        ("action", j::s(ACTIONS[a as usize])),
                        ("at", j::cell(after)),
                    ]),
                );
                let reason = if r.reason().is_empty() {
                    "stuck"
                } else {
                    r.reason()
                };
                return info.out(fail(reason, d));
            }
        } else {
            fails_row = 0;
        }
        if st.since >= 60.0 {
            return info.out(fail(
                "stuck",
                j::o(vec![
                    ("why", j::s("60 decisions without getting closer")),
                    ("at", j::cell(after)),
                    ("remaining", j::n(round(d))),
                ]),
            ));
        }
    }
    info.set("ms", planned);
    let at = env.here();
    let why = format!("more than {} decisions", crate::nav::go::num_text(max_dec));
    info.out(fail(
        "timeout",
        j::o(vec![
            ("why", j::s(&why)),
            ("at", j::cell(at)),
            ("remaining", j::n(round(rules::dist3(at, tgt)))),
        ]),
    ))
}

fn read_hp(env: &dyn Env) -> f64 {
    env.io()
        .bot()
        .session
        .state
        .health
        .map(f64::from)
        .filter(|h| h.is_finite())
        .unwrap_or(MAX_HP)
}

/// `{...(r.detail || {})}`
fn obj(d: &Json) -> Json {
    match d {
        Json::Obj(_) => d.clone(),
        _ => j::o(vec![]),
    }
}

fn fail(reason: &str, detail: Json) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s(reason)),
        ("detail", detail),
    ])
}

/// walk3's `info` (decisions, fails, tool, ms, model, then rescues / loops as they are first counted).
struct Info(Vec<(String, Json)>);
impl Info {
    fn add(&mut self, k: &str, v: f64) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = j::n(e.1.num().unwrap_or(0.0) + v),
            None => self.0.push((k.to_string(), j::n(0.0 + v))),
        }
    }
    fn set(&mut self, k: &str, v: f64) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = j::n(v),
            None => self.0.push((k.to_string(), j::n(v))),
        }
    }
    /// `out(r)`: `{...r, move3: info}`
    fn out(&self, r: Json) -> Json {
        j::merge(r, j::o(vec![("move3", Json::Obj(self.0.clone()))]))
    }
}
