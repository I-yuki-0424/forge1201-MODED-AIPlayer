//! src/work/bot/reach.js: getting a bot next to a container it cannot simply walk to (in another layer, farther than a move_to sees). The
//! caller has decided that the container is usable (sites.js); this only brings the bot to it. Results are the JS objects: `None` = go on
//! with the command, `Some(failure)` = `{ok: false, reason, detail}`.

use crate::nav::env::Step;
use crate::nav::go::{GoOpts, Target};
use crate::proto::json::Json;
use crate::skills::runner::j;

/// A container this many levels above or below the bot is not walked to.
pub const REACH_DY: i32 = 12;
/// Farther than this across: a walk in legs first.
pub const FAR: f64 = 40.0;

/// What approach asks of the bot's environment (env.js: `here`, `navOn`, `travel`, `lift`, `reserve`, `release`, `lastNav`).
pub trait ReachEnv: Send {
    fn here(&self) -> [i32; 3];
    fn nav_on(&self) -> bool;
    /// `env.travel(t, o)`; None: the env has no travel
    fn reach_travel<'a>(&'a mut self, t: Target, o: GoOpts) -> Option<Step<'a, Json>>;
    /// `env.lift(cell, {radius, down, up, purpose, why})`; None: the env has no lift
    fn lift<'a>(
        &'a mut self,
        at: [i32; 3],
        radius: i32,
        down: i32,
        up: i32,
        purpose: &'a str,
        why: &'a str,
    ) -> Option<Step<'a, Json>>;
    /// whether the env has a lift (`!env.lift`)
    fn has_lift(&self) -> bool;
    /// `env.reserve(cell)`: a turn at the container before the walk; None: the env has no lines. The step gives None (go on) or the failure.
    fn reserve<'a>(&'a mut self, _c: [i32; 3]) -> Option<Step<'a, Option<Json>>> {
        None
    }
    /// `env.release(cell)`
    fn release(&mut self, _c: [i32; 3]) {}
    /// `env.lastNav = ...`
    fn set_last_nav(&mut self, _v: Option<Json>) {}
}

async fn opt<T>(f: Option<Step<'_, T>>) -> Option<T> {
    match f {
        Some(s) => Some(s.await),
        None => None,
    }
}

fn fatal(r: Option<&str>) -> bool {
    matches!(r, Some("died" | "disconnected" | "cancelled"))
}

fn ok_of(r: &Json) -> bool {
    r.get("ok").bool() == Some(true)
}

/// `{...(d || {}), ...extra}` (a detail that is no object spreads nothing; a string spreads its characters in JS, never one here: details are
/// objects or absent)
fn spread(d: &Json, extra: Vec<(&str, Json)>) -> Json {
    let base = match d {
        Json::Obj(_) => d.clone(),
        _ => j::o(vec![]),
    };
    j::merge(base, j::o(extra))
}

/// `{ok: false, reason, detail}`
fn fail(reason: Json, detail: Json) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", reason),
        ("detail", detail),
    ])
}

/// reach.js `approach(env, chest, {why, strict})`.
pub async fn approach(
    env: &mut dyn ReachEnv,
    chest: [i32; 3],
    why: &str,
    strict: bool,
) -> Option<Json> {
    if let Some(s) = env.reserve(chest) {
        if let Some(q) = s.await {
            let inner = q.get("detail").get("why").str().map_or_else(
                || match q.get("reason") {
                    Json::Str(s) => s.clone(),
                    other => other.to_string(),
                },
                str::to_string,
            );
            let detail = spread(
                q.get("detail"),
                vec![(
                    "why",
                    j::s(&format!("waiting in line for the container: {inner}")),
                )],
            );
            return Some(j::merge(q, j::o(vec![("detail", detail)])));
        }
    }
    let r = walk_to(env, chest, why, strict).await;
    if r.is_some() {
        env.release(chest);
    }
    r
}

/// reach.js `walkTo(env, chest, {why, strict})`.
pub async fn walk_to(
    env: &mut dyn ReachEnv,
    chest: [i32; 3],
    why: &str,
    strict: bool,
) -> Option<Json> {
    let h = env.here();
    let d = aipcore::jsmath::hypot2(f64::from(chest[0] - h[0]), f64::from(chest[2] - h[2]));
    if env.nav_on() && (d > 6.0 || (chest[1] - h[1]).abs() > 3) {
        let t = Target {
            x: chest[0],
            y: Some(chest[1]),
            z: chest[2],
            level: None,
            surface: false,
        };
        let o = GoOpts {
            near: Some(3.0),
            near_y: Some(3.0),
            ..GoOpts::default()
        };
        if let Some(t) = opt(env.reach_travel(t, o)).await {
            env.set_last_nav(if ok_of(&t) {
                None
            } else {
                Some(j::o(vec![
                    ("reason", t.get("reason").clone()),
                    ("detail", t.get("detail").clone()),
                ]))
            });
            if ok_of(&t) {
                return None;
            }
            if fatal(t.get("reason").str()) {
                let r = t.get("reason").str().unwrap_or("");
                return Some(fail(
                    t.get("reason").clone(),
                    spread(
                        t.get("detail"),
                        vec![
                            (
                                "why",
                                j::s(&format!("the walk to the container failed ({r})")),
                            ),
                            ("stage", j::s("approach")),
                        ],
                    ),
                ));
            }
        }
    }
    if (chest[1] - h[1]).abs() <= REACH_DY && d <= FAR {
        return None;
    }
    let mut walked = true;
    if d > FAR {
        let t = Target {
            x: chest[0],
            y: None,
            z: chest[2],
            level: None,
            surface: false,
        };
        let o = GoOpts {
            near: Some(24.0),
            ..GoOpts::default()
        };
        if let Some(t) = opt(env.reach_travel(t, o)).await {
            if !ok_of(&t) {
                if fatal(t.get("reason").str()) || !env.has_lift() {
                    let reason = match t.get("reason") {
                        Json::Str(s) if !s.is_empty() => j::s(s),
                        _ => j::s("unreachable"),
                    };
                    let r = js_text(t.get("reason"));
                    return Some(fail(
                        reason,
                        spread(
                            t.get("detail"),
                            vec![
                                (
                                    "why",
                                    j::s(&format!("the walk to the container failed ({r})")),
                                ),
                                ("stage", j::s("approach")),
                            ],
                        ),
                    ));
                }
                walked = false;
            }
        }
    }
    let dy = (chest[1] - env.here()[1]).abs();
    if dy > REACH_DY || !walked {
        let has = env.has_lift();
        let Some(l) = (if has {
            opt(env.lift(chest, 4, 1, 2, "job", why)).await
        } else {
            None
        }) else {
            return if strict {
                Some(fail(
                    j::s("unreachable"),
                    j::o(vec![
                        (
                            "why",
                            j::s(&format!(
                                "the container is {dy} levels away and there is no way to change layer"
                            )),
                        ),
                        ("stage", j::s("approach")),
                    ]),
                ))
            } else {
                None
            };
        };
        if !ok_of(&l) && !fatal(l.get("reason").str()) {
            let t = Target {
                x: chest[0],
                y: None,
                z: chest[2],
                level: Some(chest[1]),
                surface: false,
            };
            let o = GoOpts {
                near: Some(6.0),
                near_y: Some(f64::from(REACH_DY) / 2.0),
                ..GoOpts::default()
            };
            if let Some(r) = opt(env.reach_travel(t, o)).await {
                if ok_of(&r) {
                    return None;
                }
            }
        }
        if !ok_of(&l) {
            let reason = match l.get("reason") {
                Json::Str(s) if !s.is_empty() => j::s(s),
                _ => j::s("unreachable"),
            };
            let r = js_text(l.get("reason"));
            return Some(fail(
                reason,
                spread(
                    l.get("detail"),
                    vec![
                        (
                            "why",
                            j::s(&format!(
                                "could not get to the container ({dy} levels away; {r})"
                            )),
                        ),
                        ("stage", j::s("approach")),
                    ],
                ),
            ));
        }
    }
    None
}

/// `${v}` of a JS value (undefined for an absent one).
fn js_text(v: &Json) -> String {
    match v {
        Json::Str(s) => s.clone(),
        Json::Null if v.absent() => "undefined".into(),
        other if other.absent() => "undefined".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        let mut f = Box::pin(f);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                return v;
            }
        }
    }

    struct Fake {
        here: [i32; 3],
        travel: Option<Json>,
        lift: Option<Json>,
        reserve: Option<Option<Json>>,
        calls: Vec<String>,
    }
    impl ReachEnv for Fake {
        fn here(&self) -> [i32; 3] {
            self.here
        }
        fn nav_on(&self) -> bool {
            true
        }
        fn reach_travel<'a>(&'a mut self, t: Target, o: GoOpts) -> Option<Step<'a, Json>> {
            self.calls
                .push(format!("travel {} {:?} {} {:?}", t.x, t.y, t.z, o.near));
            let r = self.travel.clone()?;
            Some(Box::pin(async move { r }))
        }
        fn lift<'a>(
            &'a mut self,
            _at: [i32; 3],
            _radius: i32,
            _down: i32,
            _up: i32,
            purpose: &'a str,
            _why: &'a str,
        ) -> Option<Step<'a, Json>> {
            let _ = purpose;
            self.calls.push("lift".into());
            let r = self.lift.clone()?;
            Some(Box::pin(async move { r }))
        }
        fn has_lift(&self) -> bool {
            self.lift.is_some()
        }
        fn reserve<'a>(&'a mut self, _c: [i32; 3]) -> Option<Step<'a, Option<Json>>> {
            self.calls.push("reserve".into());
            let r = self.reserve.clone()?;
            Some(Box::pin(async move { r }))
        }
        fn release(&mut self, _c: [i32; 3]) {
            self.calls.push("release".into());
        }
    }

    #[test]
    fn approach_reserves_and_releases_like_the_js() {
        // test_work_queue_pure.js: approach asks for a turn and gives it back when the walk fails
        let unreach = Json::parse(r#"{"ok":false,"reason":"unreachable"}"#).unwrap();
        let mut f = Fake {
            here: [0, 1, 0],
            travel: Some(unreach),
            lift: None,
            reserve: Some(None),
            calls: vec![],
        };
        let far = block_on(approach(&mut f, [500, 1, 0], "to a container", true)).unwrap();
        assert_eq!(far.get("ok").bool(), Some(false));
        assert_eq!(
            f.calls,
            [
                "reserve",
                "travel 500 Some(1) 0 Some(3.0)",
                "travel 500 None 0 Some(24.0)",
                "release"
            ]
        );
        let mut q = Fake {
            here: [0, 1, 0],
            travel: None,
            lift: None,
            reserve: Some(Some(
                Json::parse(r#"{"ok":false,"reason":"timeout","detail":{"why":"waited 180 s"}}"#)
                    .unwrap(),
            )),
            calls: vec![],
        };
        let r = block_on(approach(&mut q, [5, 1, 0], "x", true)).unwrap();
        assert_eq!(r.get("reason").str(), Some("timeout"));
        assert_eq!(
            r.get("detail").get("why").str(),
            Some("waiting in line for the container: waited 180 s")
        );
        // near: nothing to do
        let mut n = Fake {
            here: [0, 1, 0],
            travel: None,
            lift: None,
            reserve: None,
            calls: vec![],
        };
        assert!(block_on(approach(&mut n, [3, 1, 0], "x", true)).is_none());
        // another layer, no lift: strict fails, loose goes on
        n.here = [0, 30, 0];
        let r = block_on(approach(&mut n, [3, 1, 0], "x", true)).unwrap();
        assert_eq!(
            r.get("detail").get("why").str(),
            Some("the container is 29 levels away and there is no way to change layer")
        );
        assert!(block_on(approach(&mut n, [3, 1, 0], "x", false)).is_none());
    }
}
