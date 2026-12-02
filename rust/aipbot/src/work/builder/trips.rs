//! src/work/builder/supply.js, the parts that drive a bot: `restock` (one visit per container, `take_many`, nearest first, the crew's memory
//! of what each container held), `giveBack` (what the crew waits for back into a chest), `tempWish` (the temporary blocks a builder takes
//! along); and the pack as [`Pack`] for the pure parts ([`super::supply`]).
//!
//! Not ported: the shulker-box unpacking of `restock` (`UNPACK`, `unpack`, `boxSpot`): off by default in the JS (the console's setting
//! `unpackBoxes`, experimental); the host refuses that setting for build jobs (the console unpacks boxes into barrels instead).

use super::cells::{cget, chas, cset, Counts};
use super::job::{lk, Core};
use super::run::{ok_of, reason_of, travel, view};
use super::supply::{self, Pack, WishOpts};
use super::P3;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::bot::env::BotEnv;
use crate::work::bot::script::ScriptEnv;
use crate::work::jobs::pit_env::{cut, Obj};

pub use super::supply::remaining;

/// The pack's 36 slots (mineflayer `inventory.slots[inventoryStart..inventoryEnd]`) as (name, count).
fn slots_of(env: &BotEnv) -> Vec<Option<(String, f64)>> {
    let b = env.io.bot();
    let inv = &b.inv.inventory;
    (inv.inventory_start..inv.inventory_end)
        .map(|i| {
            inv.slots
                .get(i)
                .and_then(|s| s.as_ref())
                .map(|it| (it.name.to_string(), f64::from(it.count)))
        })
        .collect()
}

/// Runs `f` over the bot's pack.
fn with_pack<R>(env: &BotEnv, f: impl FnOnce(&Pack) -> R) -> R {
    let owned = slots_of(env);
    let b = env.io.bot();
    let reg = b.kit.reg.clone();
    drop(b);
    let stack = move |it: &str| {
        reg.item_by_name(it)
            .map_or(0.0, |d| f64::from(d.stack_size))
    };
    let pack = Pack {
        slots: owned
            .iter()
            .map(|s| s.as_ref().map(|(n, c)| (n.as_str(), *c)))
            .collect(),
        stack: &stack,
    };
    f(&pack)
}

/// `tempWish(bot)`: (item, n) when the pack holds fewer than 24 usable temporary blocks and none was asked for in five minutes.
pub fn temp_wish(core: &Core, env: &BotEnv) -> Option<(String, f64)> {
    let now = env.now();
    {
        let t = lk(&core.temp_try);
        if let Some(&at) = t.get(&env.me) {
            if at != 0.0 && now - at < 300000.0 {
                return None;
            }
        }
    }
    let n: f64 = {
        let b = env.io.bot();
        let held = env.pack.free_held(&b);
        let v = |n: &str| crate::work::values::value_of(n, &[]);
        held.iter()
            .filter(|(name, _)| {
                env.pack
                    .temp_blocks
                    .is_temp(name, Some(&b.kit.reg), Some(&v))
            })
            .map(|(_, c)| *c)
            .sum()
    };
    if n >= 24.0 {
        return None;
    }
    lk(&core.temp_try).insert(env.me.clone(), now);
    Some((
        env.pack.temp_blocks.preferred().to_string(),
        crate::work::tempblocks::RESERVE,
    ))
}

/// `batch(bot, plan, u, env.w, unitNeed)` over the bot's pack and world.
pub fn batch_for(core: &Core, env: &BotEnv, u: usize, unit_need: &Counts) -> Counts {
    with_pack(env, |pack| {
        view(env, |w| {
            supply::batch(Some(pack), &core.plan, u, w, unit_need)
        })
    })
}

/// `restock`'s options (`trigger`, `soft`, and wishes' `reserve`, `maxStacks`, `share`, `topup`; `makeRoom`).
#[derive(Clone, Debug)]
pub struct RestockOpts {
    pub trigger: Option<Counts>,
    pub soft: Vec<String>,
    pub topup: bool,
    pub reserve: f64,
    pub max_stacks: f64,
    pub share: f64,
    pub make_room: bool,
}
impl Default for RestockOpts {
    fn default() -> Self {
        let w = WishOpts::default();
        RestockOpts {
            trigger: None,
            soft: Vec::new(),
            topup: w.topup,
            reserve: w.reserve,
            max_stacks: w.max_stacks,
            share: w.share,
            make_room: true,
        }
    }
}

fn items_json(v: &[(String, f64)]) -> Json {
    j::a(
        v.iter()
            .map(|(it, n)| j::o(vec![("item", j::s(it)), ("count", j::n(*n))]))
            .collect(),
    )
}
fn at_json(items: Json, c: P3) -> Json {
    j::o(vec![
        ("items", items),
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
    ])
}
fn fatal3(r: &str) -> bool {
    matches!(r, "cancelled" | "died" | "disconnected")
}
fn moved_sum(d: &Json) -> f64 {
    if !ok_of(d) {
        return 0.0;
    }
    d.get("detail")
        .get("done")
        .items()
        .iter()
        .map(|g| g.get("moved").num().unwrap_or(0.0))
        .sum()
}

/// `restock(env, plan, need, opt)`: the containers nearest first (those known to hold what is lacking before the rest), one `take_many`
/// each, until nothing of `trigger` is short. `{ok, trips, took, ...}` or `{ok: false, reason: 'missing_item', detail: {item, short, ...}}`.
pub async fn restock(core: &Core, env: &mut BotEnv, need: &Counts, opt: RestockOpts) -> Json {
    let trig = opt.trigger.clone().unwrap_or_else(|| need.clone());
    let lacking = |env: &BotEnv| -> Vec<(String, f64)> {
        trig.iter()
            .filter(|(it, n)| env.have_n(it) < *n)
            .cloned()
            .collect()
    };
    let first = lacking(env);
    if first.is_empty() {
        return j::o(vec![("ok", j::b(true)), ("trips", j::i(0))]);
    }
    if env.sites.is_none() {
        return j::o(vec![
            ("ok", j::b(false)),
            ("reason", j::s("missing_item")),
            (
                "detail",
                j::o(vec![
                    ("item", j::s(&first[0].0)),
                    ("why", j::s("this environment has no list of containers")),
                ]),
            ),
        ]);
    }
    let mut log = Obj::new(vec![("trips", j::i(0)), ("took", j::o(vec![]))]);
    let mut took: Counts = Vec::new();
    let mut tries: Vec<Json> = Vec::new();
    let mut tried: Vec<P3> = Vec::new();
    let wo = WishOpts {
        reserve: opt.reserve,
        max_stacks: opt.max_stacks,
        share: opt.share,
        topup: opt.topup,
    };
    let mut round = 0;
    while round < 40 && !lacking(env).is_empty() {
        round += 1;
        let lack: Vec<String> = lacking(env).into_iter().map(|e| e.0).collect();
        let mut known: Vec<P3> = Vec::new();
        {
            let s = lk(&core.sup);
            for it in &lack {
                if let Some(set) = s.mem.get(it) {
                    for k in set {
                        if !known.contains(k) {
                            known.push(*k);
                        }
                    }
                }
            }
        }
        let pos = env.pos();
        let all: Vec<crate::work::sites::Site> = env
            .sites
            .as_ref()
            .map(|s| s.sources(pos.as_ref(), Some("materials")))
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !tried.contains(&[s.x, s.y, s.z]))
            .collect();
        for s in &all {
            if let Some(l) = &s.label {
                let words: Vec<&str> = l.split_whitespace().collect();
                if lack.iter().any(|it| words.contains(&it.as_str())) {
                    let k = [s.x, s.y, s.z];
                    if !known.contains(&k) {
                        known.push(k);
                    }
                }
            }
        }
        let mut chests: Vec<&crate::work::sites::Site> = all
            .iter()
            .filter(|s| known.contains(&[s.x, s.y, s.z]))
            .collect();
        chests.extend(all.iter().filter(|s| !known.contains(&[s.x, s.y, s.z])));
        let Some(c) = chests.first() else { break };
        let cp = [c.x, c.y, c.z];
        tried.push(cp);
        if env.cancel.is_set() {
            return j::o(vec![("ok", j::b(false)), ("reason", j::s("cancelled"))]);
        }
        let items = {
            let left = view(env, |w| remaining(&core.plan, w));
            with_pack(env, |p| supply::wishes(p, need, &left, wo))
        };
        let mut t = travel(env, cp, 2.0, 16, 3, 3000.0, Some(60000.0), false).await;
        if !ok_of(&t) && matches!(reason_of(&t), "stuck" | "unreachable") {
            t = travel(env, cp, 2.0, 24, 3, 3000.0, Some(60000.0), true).await;
            log.set("dug", j::b(true));
        }
        if !ok_of(&t) {
            let d = t.get("detail");
            let why = if crate::rl::run_env::truthy(d.get("why")) {
                d.get("why").clone()
            } else {
                d.get("nav").clone()
            };
            let mut lt = vec![("reason", t.get("reason").clone())];
            if !why.absent() {
                lt.push(("why", why));
            }
            log.set("lastTravel", j::o(lt));
            if fatal3(reason_of(&t)) {
                return t;
            }
            continue;
        }
        // room first: what the pack holds beyond this run goes back into the chest when the free slots do not hold what is to be taken
        if opt.make_room {
            let (extra, want, empty) = with_pack(env, |p| {
                let want_c: Counts = items.clone();
                (
                    supply::surplus(p, &core.plan, need),
                    supply::slots_of(p, &want_c),
                    p.empty_slots() as f64,
                )
            });
            if !extra.is_empty() && empty < want + 3.0 {
                let d = env
                    .run_o("deposit_many", at_json(items_json(&extra), cp))
                    .await
                    .to_json();
                let dep = log.num("deposited") + moved_sum_done(&d);
                log.set("deposited", j::n(dep));
                if !ok_of(&d) && fatal3(reason_of(&d)) {
                    return d;
                }
            }
        }
        let r = env
            .run_o("take_many", at_json(items_json(&items), cp))
            .await
            .to_json();
        log.add("trips", 1.0);
        if ok_of(&r) {
            let got = r.get("detail").get("got").items();
            let mut s = lk(&core.sup);
            for g in got.iter() {
                let it = g.get("item").str().unwrap_or("").to_string();
                let m = g.get("moved").num().unwrap_or(0.0);
                let prev = cget(&took, &it);
                cset(&mut took, &it, prev + m);
                if m > 0.0 {
                    s.mem.entry(it).or_default().insert(cp);
                }
            }
        }
        if tries.len() < 14 {
            let msg = if ok_of(&r) {
                let got: Vec<String> = r
                    .get("detail")
                    .get("got")
                    .items()
                    .iter()
                    .map(|g| {
                        format!(
                            "{} {}",
                            g.get("item").str().unwrap_or(""),
                            crate::work::js::num_str(g.get("moved").num().unwrap_or(0.0))
                        )
                    })
                    .collect();
                format!("ok got {}", got.join(","))
            } else {
                let d = r.get("detail");
                let w = if crate::rl::run_env::truthy(d.get("why")) {
                    d.get("why").str().unwrap_or("").to_string()
                } else {
                    d.get("error").str().unwrap_or("").to_string()
                };
                format!("{} {}", reason_of(&r), cut(&w, 80))
            };
            tries.push(j::s(&format!(
                "take_many chest {},{},{}: {msg}",
                cp[0], cp[1], cp[2]
            )));
            log.set("tries", j::a(tries.clone()));
        }
        if known.contains(&cp) {
            let mut s = lk(&core.sup);
            for it in &lack {
                if cget(&took, it) <= 0.0 {
                    if let Some(set) = s.mem.get_mut(it) {
                        set.remove(&cp);
                    }
                }
            }
        }
        log.set(
            "took",
            Json::Obj(took.iter().map(|(k, v)| (k.clone(), j::n(*v))).collect()),
        );
        if !ok_of(&r) {
            let d = r.get("detail");
            let mut lt = vec![("reason", r.get("reason").clone())];
            if !d.get("why").absent() {
                lt.push(("why", d.get("why").clone()));
            }
            if crate::rl::run_env::truthy(d.get("error")) {
                let e = match d.get("error") {
                    Json::Str(s) => s.clone(),
                    v => v.to_string(),
                };
                lt.push(("error", j::s(&cut(&e, 600))));
            }
            log.set("lastTake", j::o(lt));
            if fatal3(reason_of(&r)) {
                return r;
            }
        }
    }
    let hard: Vec<(String, f64)> = lacking(env)
        .into_iter()
        .filter(|(it, _)| !opt.soft.contains(it))
        .collect();
    if hard.is_empty() {
        return j::merge(j::o(vec![("ok", j::b(true))]), log.json());
    }
    {
        // the crew is told: whoever holds more of it than its unit needs gives it back (giveBack)
        let now = env.now();
        let mut s = lk(&core.sup);
        for (it, _) in &hard {
            cset(&mut s.wanted, it, now);
        }
    }
    let short = Json::Obj(
        hard.iter()
            .map(|(it, n)| (it.clone(), j::n(n - env.have_n(it))))
            .collect(),
    );
    let d = j::merge(
        j::o(vec![("item", j::s(&hard[0].0)), ("short", short)]),
        log.json(),
    );
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", j::s("missing_item")),
        ("detail", d),
    ])
}

/// `d.ok && d.detail && d.detail.done ? sum(moved) : 0`
fn moved_sum_done(d: &Json) -> f64 {
    moved_sum(d)
}

/// `giveBack(env, plan, unitNeed)`: items posted on `plan.wanted` in the last two minutes that the pack holds beyond `unit_need` go into
/// the nearest chest. Returns how many were given.
pub async fn give_back(core: &Core, env: &mut BotEnv, unit_need: &Counts) -> f64 {
    if env.sites.is_none() {
        return 0.0;
    }
    let now = env.now();
    let mut give: Vec<(String, f64)> = Vec::new();
    {
        let mut s = lk(&core.sup);
        let mut keep = Vec::new();
        for (it, t) in s.wanted.drain(..) {
            if now - t > 120000.0 {
                continue;
            }
            let extra = env.have_n(&it) - cget(unit_need, &it);
            if extra > 0.0 {
                give.push((it.clone(), extra));
            }
            keep.push((it, t));
        }
        s.wanted = keep;
    }
    if give.is_empty() {
        return 0.0;
    }
    let pos = env.pos();
    let c = env
        .sites
        .as_ref()
        .and_then(|s| s.sources(pos.as_ref(), None).into_iter().next());
    let Some(c) = c else { return 0.0 };
    let cp = [c.x, c.y, c.z];
    let t = travel(env, cp, 2.0, 16, 3, 3000.0, Some(60000.0), false).await;
    if !ok_of(&t) {
        return 0.0;
    }
    let d = env
        .run_o("deposit_many", at_json(items_json(&give), cp))
        .await
        .to_json();
    moved_sum(&d)
}

/// What `restock` needs to know of the plan's materials (`chas`): kept for the pure parts' callers.
pub fn is_material(core: &Core, it: &str) -> bool {
    chas(&core.plan.materials, it)
}
