//! src/work/bot/enddump.js: the dump at the end of a finished pit or structure. Everything but tools and containers goes to the tagged Ender
//! chest of the colour combination (default white / white / white), most valuable first, then to the chest the upkeep would use; what fits
//! nowhere stays in the pack. A pit's bot leaves the pit first (exit.js).

use super::env::{out_json, BotEnv};
use super::janitor::is_container;
use super::script::ScriptEnv;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::jobs::pit::PitBox;
use crate::work::sites::{From, Site, Sites};
use crate::work::values::{is_tool, value_of};
use crate::work::world::enderstorage::{key_of, Frequency};

/// enddump.js `kept(name)`: tools and containers stay with the bot.
pub fn kept(n: &str) -> bool {
    is_tool(n) || is_container(n)
}

/// DEFAULT_FREQ
pub fn default_freq() -> Frequency {
    Frequency {
        left: "white".into(),
        middle: "white".into(),
        right: "white".into(),
        owner: None,
    }
}

/// enddump.js `dumpSite(sites, from, freq)`: the nearest usable tagged Ender chest of the colours (its link resolved).
pub fn dump_site(sites: &Sites, from: Option<&From>, freq: &Frequency) -> Option<Site> {
    let want = key_of(freq, "item");
    let mut c: Vec<&Site> = sites
        .list()
        .into_iter()
        .filter(|s| {
            s.ender.as_ref().is_some_and(|e| key_of(e, "item") == want) && sites.reachable(s, from)
        })
        .collect();
    if let Some(f) = from {
        let d = |s: &Site| aipcore::jsmath::hypot([f64::from(s.x) - f.x, f64::from(s.z) - f.z]);
        c.sort_by(|a, b| crate::work::jobs::pit::js_cmp(d(a) - d(b)));
    }
    c.first().map(|s| sites.end(s))
}

/// enddump.js `planDump(items, policy)`: [(name, count)], most valuable first.
pub fn plan_dump(items: &[(String, f64)], policy: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut m: Vec<(String, f64)> = Vec::new();
    for (n, c) in items {
        if *c > 0.0 && !kept(n) {
            match m.iter_mut().find(|e| e.0 == *n) {
                Some(e) => e.1 += c,
                None => m.push((n.clone(), *c)),
            }
        }
    }
    m.sort_by(|a, b| {
        crate::work::jobs::pit::js_cmp(value_of(&b.0, policy) - value_of(&a.0, policy))
            .then_with(|| crate::work::jobs::pit::js_cmp(b.1 - a.1))
            .then_with(|| crate::work::js::locale_cmp(&a.0, &b.0))
    });
    m
}

const BOT_GONE: [&str; 3] = ["died", "disconnected", "cancelled"];

/// enddump.js `endDump(env, {sites, policy, freq, box})`: {ok, dumped: [{item, count, to}], left: [{item, count, reason}], reason?}.
pub async fn end_dump(
    env: &mut BotEnv,
    sites: Option<&Sites>,
    policy: &[(String, f64)],
    freq: &Frequency,
    b: Option<&PitBox>,
) -> Json {
    let dump = plan_dump(&ScriptEnv::inv(env).items, policy);
    let res = |ok: bool,
               dumped: Vec<Json>,
               left: Vec<Json>,
               reason: Option<&str>,
               detail: Option<Json>| {
        let mut v = vec![("ok", j::b(ok))];
        if let Some(r) = reason {
            v.push(("reason", j::s(r)));
        }
        if let Some(d) = detail {
            v.push(("detail", d));
        }
        v.push(("dumped", j::a(dumped)));
        v.push(("left", j::a(left)));
        j::o(v)
    };
    if dump.is_empty() {
        return res(true, vec![], vec![], None, None);
    }
    let left_of = |env: &BotEnv, list: &[(String, f64)], reason: &str| -> Vec<Json> {
        list.iter()
            .map(|(n, _)| {
                j::o(vec![
                    ("item", j::s(n)),
                    ("count", j::n(env.have_n(n))),
                    ("reason", j::s(reason)),
                ])
            })
            .collect()
    };
    let Some(sites) = sites else {
        let l = left_of(env, &dump, "invalid_target");
        return res(
            false,
            vec![],
            l,
            Some("invalid_target"),
            Some(j::o(vec![("why", j::s("no sites"))])),
        );
    };
    let from = ScriptEnv::pos(env);
    let primary = dump_site(sites, from.as_ref(), freq);
    if primary.is_none()
        && !dump
            .iter()
            .any(|(n, _)| !sites.stores_for(n, from.as_ref(), policy).is_empty())
    {
        let l = left_of(env, &dump, "no_site");
        let why = format!(
            "no tagged storage within {} chunks",
            crate::skills::runner::js_round(sites.reach / 16.0)
        );
        return res(
            false,
            vec![],
            l,
            Some("invalid_target"),
            Some(j::o(vec![("why", j::s(&why))])),
        );
    }
    if let Some(b) = b {
        if super::exit::in_pit(env, b, env.feet()) {
            let _ = super::exit::leave_pit(env, b, 40).await;
        }
    }
    let opened = match &primary {
        Some(p) => match env.visit_begin([p.x, p.y, p.z]).await {
            Ok(o) => o,
            Err(f) => {
                let r = f.reason.map_or("timeout", |r| r.as_str()).to_string();
                let l = left_of(env, &dump, &r);
                return res(false, vec![], l, Some(&r), Some(f.detail));
            }
        },
        None => false,
    };
    let mut dumped: Vec<Json> = Vec::new();
    let mut stay: Vec<Json> = Vec::new();
    let mut gone: Option<Json> = None;
    'items: for (k, (name, _)) in dump.iter().enumerate() {
        let pos = ScriptEnv::pos(env);
        let mut cands: Vec<Site> = primary.iter().cloned().collect();
        cands.extend(sites.stores_for(name, pos.as_ref(), policy));
        let mut uniq: Vec<Site> = Vec::new();
        for s in cands {
            if !uniq.iter().any(|t| t.x == s.x && t.y == s.y && t.z == s.z) {
                uniq.push(s);
            }
        }
        let mut last: Option<Json> = None;
        for site in &uniq {
            let n = env.have_n(name).min(2304.0);
            if n < 1.0 {
                break;
            }
            if let Some(a) =
                super::reach::approach(env, [site.x, site.y, site.z], "end-of-job dump", true).await
            {
                if BOT_GONE.contains(&a.get("reason").str().unwrap_or("")) {
                    let r = a.get("reason").str().unwrap_or("").to_string();
                    let rest: Vec<(String, f64)> = dump
                        .iter()
                        .enumerate()
                        .filter(|(i, d)| {
                            *i != k
                                && !dumped
                                    .iter()
                                    .any(|x| x.get("item").str() == Some(d.0.as_str()))
                        })
                        .map(|(_, d)| d.clone())
                        .collect();
                    gone = Some(res(
                        false,
                        dumped.clone(),
                        left_of(env, &rest, &r),
                        Some(&r),
                        None,
                    ));
                    break 'items;
                }
                last = Some(a);
                continue;
            }
            let before = env.have_n(name);
            let args = j::o(vec![
                ("item", j::s(name)),
                ("count", j::n(n)),
                ("x", j::i(site.x.into())),
                ("y", j::i(site.y.into())),
                ("z", j::i(site.z.into())),
            ]);
            let r = out_json(&env.exec_o("deposit", args, false, None, None).await);
            let moved = before - env.have_n(name);
            if moved > 0.0 {
                dumped.push(j::o(vec![
                    ("item", j::s(name)),
                    ("count", j::n(moved)),
                    ("to", j::s(&site.name)),
                ]));
            }
            if r.get("ok").bool() == Some(true) {
                last = None;
                break;
            }
            let reason = r.get("reason").str().unwrap_or("").to_string();
            last = Some(r);
            if BOT_GONE.contains(&reason.as_str()) {
                gone = Some(res(
                    false,
                    dumped.clone(),
                    left_of(env, &[(name.clone(), 0.0)], &reason),
                    Some(&reason),
                    None,
                ));
                break 'items;
            }
        }
        let rest = env.have_n(name);
        if rest > 0.0 {
            let reason = last
                .as_ref()
                .and_then(|l| l.get("reason").str())
                .unwrap_or("no_site")
                .to_string();
            stay.push(j::o(vec![
                ("item", j::s(name)),
                ("count", j::n(rest)),
                ("reason", j::s(&reason)),
            ]));
        }
    }
    if opened {
        if let Some(p) = &primary {
            env.visit_end([p.x, p.y, p.z]);
        }
    }
    if let Some(g) = gone {
        return g;
    }
    let reason = stay
        .first()
        .and_then(|s| s.get("reason").str())
        .map(str::to_string);
    res(stay.is_empty(), dumped, stay, reason.as_deref(), None)
}
