//! src/skills/commands/entity.js: pickup (walk over a dropped item), attack (chase a mob, swing when the weapon is charged), and the drop
//! collection after a dig.

use super::item::{count, hold_or_fail, Pick};
use crate::act::inputs::Frame;
use crate::bot::Bot;
use crate::client::inv::Item;
use crate::proto::json::Json;
use crate::skills::geometry::{dist_to_box, entity_box, look_angles, ENTITY_REACH, V3};
use crate::skills::motion::{
    centre, clear_line, crosshair, feet_cell, follow, hdist, Cross, FnGoal, Goal,
};
use crate::skills::runner::{fail, j, r2, Ctx, Reason, R};
use crate::skills::world::K;
use aipcore::jsmath::{hypot2, round};

/// 1.20.1 melee weapons: attack damage, attacks per second (entity.js WEAPON).
const WEAPON: [(&str, f64, f64); 12] = [
    ("wooden_sword", 4.0, 1.6),
    ("golden_sword", 4.0, 1.6),
    ("stone_sword", 5.0, 1.6),
    ("iron_sword", 6.0, 1.6),
    ("diamond_sword", 7.0, 1.6),
    ("netherite_sword", 8.0, 1.6),
    ("wooden_axe", 7.0, 0.8),
    ("golden_axe", 7.0, 1.0),
    ("stone_axe", 9.0, 0.8),
    ("iron_axe", 9.0, 0.9),
    ("diamond_axe", 9.0, 1.0),
    ("netherite_axe", 10.0, 1.0),
];
const HURT_TICKS: f64 = 10.0;

/// entity.js `bestWeapon`: (name, cooldown ticks).
pub fn best_weapon(bot: &Bot) -> (Option<String>, f64) {
    let mut best: (Option<String>, f64, f64) = (None, 1.0, 4.0);
    for (_, i) in bot.inv.inventory.items() {
        if let Some(w) = WEAPON.iter().find(|w| w.0 == &*i.name) {
            if w.1 * w.2 > best.1 * best.2 {
                best = (Some(i.name.to_string()), w.1, w.2);
            }
        }
    }
    let cooldown = aipcore::jsmath::max(HURT_TICKS, (20.0 / best.2).ceil());
    (best.0, cooldown)
}

/// `Vec3.distanceTo` (Math.sqrt of the squares).
pub fn dist3(a: V3, b: V3) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// A dropped item entity as entity.js `dropped(e)` sees it: (id, position, the stack).
#[derive(Clone, Debug)]
pub struct Dropped {
    pub id: i32,
    pub pos: V3,
    pub item: Item,
}

/// The item entities of `bot.entities` (Object.values order) with their stacks.
pub fn dropped_items(bot: &Bot) -> Vec<Dropped> {
    let st = &bot.session.state;
    let reg = &bot.kit.reg;
    st.entities()
        .into_iter()
        .filter_map(|e| {
            let s = e.dropped_item(reg)?;
            let item = Item::from_wire(s, &bot.inv.items)?;
            Some(Dropped {
                id: e.id,
                pos: e.position,
                item,
            })
        })
        .collect()
}

fn entity_pos(bot: &Bot, id: i32) -> Option<V3> {
    bot.session.state.entity(id).map(|e| e.position)
}

/// entity.js `groundUnder`: something solid within 3 cells under the item's cell (an unloaded cell counts).
fn ground_under(cx: &Ctx, p: V3) -> bool {
    cx.world(|w| {
        let (x, y, z) = (
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        );
        for d in 0..=3 {
            let k = w.kind_at(x, y - d, z);
            if k == K::Solid || k == K::Partial || k == K::Unknown {
                return true;
            }
        }
        false
    })
}

fn yaw_to(from: V3, to: V3) -> f64 {
    crate::act::jsmath::atan2(-(to[0] - from[0]), -(to[2] - from[2]))
}

/// entity.js `pickupEntity`: walk onto the item entity `id` until `name` in the inventory exceeds `before`.
pub async fn pickup_entity(cx: &mut Ctx, id: i32, name: &str, before: i64) -> R<()> {
    let mut close = 0;
    while count(&cx.bot(), name) <= before {
        let ip = entity_pos(&cx.bot(), id);
        let Some(ip) = ip else {
            let nm = name.to_string();
            cx.until_f(
                move |cx| count(&cx.bot(), &nm) > before,
                10.0,
                Reason::TargetLost,
                Frame::default(),
            )
            .await?;
            break;
        };
        let me = cx.me();
        let pos = me.pos;
        let cell = feet_cell(pos);
        let d = hdist(pos, ip);
        let dy = ip[1] - pos[1];
        if d > 0.01 && !ground_under(cx, ip) {
            return fail(
                Reason::TargetLost,
                j::o(vec![
                    ("why", j::s("the item lies over a drop: not chased")),
                    ("item", j::s(name)),
                    (
                        "at",
                        j::arr3([
                            ip[0].floor() as i32,
                            ip[1].floor() as i32,
                            ip[2].floor() as i32,
                        ]),
                    ),
                ]),
            );
        }
        if dy < 1.6
            && dy > -1.5
            && (d < 1.5
                || (d < 8.0 && dy.abs() < 1.0 && cx.world(|w| clear_line(w, pos, ip, cell[1]))))
        {
            if d < 1.5 {
                close += 1;
                if close > 60 {
                    return fail(
                        Reason::Stuck,
                        j::o(vec![
                            ("why", j::s("next to the item for 3 s, not picked up")),
                            ("item", j::s(name)),
                            ("dy", j::n(dy)),
                        ]),
                    );
                }
            }
            let other = !(-0.4..=0.6).contains(&dy);
            let aim = if other {
                [ip[0].floor() + 0.5, 0.0, ip[2].floor() + 0.5]
            } else {
                ip
            };
            let da = hdist(pos, aim);
            cx.tick(Frame {
                forward: da > if other { 0.1 } else { 0.25 },
                yaw: Some(yaw_to(pos, aim)),
                jump: me.collided_h && me.on_ground,
                ..Frame::default()
            })
            .await?;
            continue;
        }
        if cx.atomic {
            return fail(
                Reason::PreconditionFailed,
                j::o(vec![(
                    "unmet",
                    j::a(vec![j::o(vec![
                        ("need", j::s("in_reach")),
                        ("item", j::s(name)),
                        ("dist", j::n(r2(hypot2(d, dy)))),
                    ])]),
                )]),
            );
        }
        let anchor = ip;
        cx.phase(
            "go_to_item",
            vec![
                ("item", j::s(name)),
                ("at", j::a(anchor.iter().map(|v| j::n(round(*v))).collect())),
            ],
        );
        let nm = name.to_string();
        let mut g = Goal::new(
            FnGoal {
                is_goal: Box::new(move |_, c| {
                    hdist(centre(c), anchor) <= 1.0
                        && f64::from(c[1]) <= anchor[1] + 0.5
                        && f64::from(c[1]) >= anchor[1] - 1.5
                }),
                h: Box::new(move |_, c| {
                    aipcore::jsmath::max(0.0, hdist(centre(c), anchor) - 1.0)
                        + 0.5 * (f64::from(c[1]) - anchor[1]).abs()
                }),
            },
            "item",
        );
        g.abort = Some(Box::new(move |cx: &mut Ctx| {
            let b = cx.bot();
            match entity_pos(&b, id) {
                None => true,
                Some(p) => count(&b, &nm) > before || dist3(p, anchor) > 1.0,
            }
        }));
        follow(cx, &mut g).await?;
    }
    Ok(())
}

/// pickup {entity} | {item}
pub async fn pickup(cx: &mut Ctx, a: &Json) -> R<Json> {
    let entity = a.get("entity").int().map(|v| v as i32);
    let item = a.get("item").str().map(str::to_string);
    let found = {
        let b = cx.bot();
        let ds = dropped_items(&b);
        match entity {
            Some(id) => {
                // `bot.entities[entity]`: an entity that is not an item has no stack
                ds.into_iter().find(|d| d.id == id)
            }
            None => {
                let me = b.act.body.entity.pos;
                let mut c: Vec<Dropped> = ds
                    .into_iter()
                    .filter(|d| item.as_deref() == Some(&*d.item.name) && dist3(d.pos, me) < 48.0)
                    .collect();
                c.sort_by(|x, y| {
                    dist3(x.pos, me)
                        .partial_cmp(&dist3(y.pos, me))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                c.into_iter().next()
            }
        }
    };
    let Some(d) = found else {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("entity", entity.map_or(Json::Null, |v| j::i(v.into()))),
                ("item", item.as_deref().map_or(Json::Null, j::s)),
                ("why", j::s("no such dropped item in view")),
            ]),
        );
    };
    let name = d.item.name.to_string();
    let before = count(&cx.bot(), &name);
    cx.phase(
        "pickup",
        vec![
            ("item", j::s(&name)),
            ("count", j::i(d.item.count.into())),
            ("entity", j::i(d.id.into())),
        ],
    );
    pickup_entity(cx, d.id, &name, before).await?;
    let got = count(&cx.bot(), &name) - before;
    Ok(j::o(vec![("item", j::s(&name)), ("got", j::i(got))]))
}

/// entity.js `collectDrops`: after a dig, wait for the drop and pick it up.
pub async fn collect_drops(cx: &mut Ctx, cell: [i32; 3], name: &str, before: i64) -> R<()> {
    let mid = [
        f64::from(cell[0]) + 0.5,
        f64::from(cell[1]) + 0.5,
        f64::from(cell[2]) + 0.5,
    ];
    let near = move |b: &Bot, name: &str| -> Vec<Dropped> {
        let me = b.act.body.entity.pos;
        let mut v: Vec<Dropped> = dropped_items(b)
            .into_iter()
            .filter(|d| &*d.item.name == name && dist3(d.pos, mid) < 4.0)
            .collect();
        v.sort_by(|x, y| {
            dist3(x.pos, me)
                .partial_cmp(&dist3(y.pos, me))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        v
    };
    cx.phase("collect_drop", vec![("item", j::s(name))]);
    let nm = name.to_string();
    cx.until_f(
        move |cx| {
            let b = cx.bot();
            count(&b, &nm) > before || !near(&b, &nm).is_empty()
        },
        30.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    let nm = name.to_string();
    let _ = cx
        .until_f(
            move |cx| {
                let p = {
                    let b = cx.bot();
                    if count(&b, &nm) > before {
                        return true;
                    }
                    match near(&b, &nm).first() {
                        None => return true,
                        Some(e) => e.pos,
                    }
                };
                let k = cx.world(|w| {
                    w.kind_at(
                        p[0].floor() as i32,
                        (p[1] - 0.05).floor() as i32,
                        p[2].floor() as i32,
                    )
                });
                k != K::Air && k != K::Climb
            },
            40.0,
            Reason::NotConfirmed,
            Frame::default(),
        )
        .await;
    let mut i = 0;
    while i < 3 && count(&cx.bot(), name) <= before {
        let e = near(&cx.bot(), name).first().map(|d| d.id);
        match e {
            None => cx.idle(5).await?,
            Some(id) => pickup_entity(cx, id, name, before).await?,
        }
        i += 1;
    }
    if count(&cx.bot(), name) <= before {
        return fail(
            Reason::NotConfirmed,
            j::o(vec![
                ("why", j::s("drop not picked up")),
                ("item", j::s(name)),
            ]),
        );
    }
    Ok(())
}

/// attack {entity}. The JS ends on mineflayer's 'entityDead' (entity_status 3), which the Rust client does not report yet (skills.md,
/// open issues): until it does, a kill is seen only when the entity is gone, and that reads as `target_lost`.
pub async fn attack(cx: &mut Ctx, a: &Json) -> R<Json> {
    let entity = a.get("entity").int().unwrap_or(-1) as i32;
    let first = {
        let b = cx.bot();
        let st = &b.session.state;
        st.entity(entity).map(|e| {
            (
                Some(e.id) == st.me,
                e.name(&b.kit.reg).map(str::to_string),
                e.type_name(&b.kit.reg).map(str::to_string),
            )
        })
    };
    let bad = match &first {
        None => true,
        Some((me, name, ty)) => {
            *me || name.as_deref() == Some("item")
                || matches!(ty.as_deref(), Some("player" | "object"))
        }
    };
    let fname = first.as_ref().and_then(|f| f.1.clone());
    if bad {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("entity", j::i(entity.into())),
                ("name", fname.as_deref().map_or(Json::Null, j::s)),
            ]),
        );
    }
    let dead = |_: &Ctx| false;
    let (weapon, cooldown) = best_weapon(&cx.bot());
    if let Some(w) = &weapon {
        hold_or_fail(cx, w, Pick::Any, "tool_held").await?;
    }
    cx.phase(
        "fight",
        vec![
            ("target", fname.as_deref().map_or(Json::Null, j::s)),
            ("weapon", weapon.as_deref().map_or(Json::Null, j::s)),
            ("cooldown", j::n(cooldown)),
        ],
    );
    let mut last: i64 = -1000;
    let mut swings = 0;
    loop {
        if dead(cx) {
            return Ok(j::o(vec![
                ("target", fname.as_deref().map_or(Json::Null, j::s)),
                ("weapon", weapon.as_deref().map_or(Json::Null, j::s)),
                ("swings", j::i(swings)),
            ]));
        }
        let ent = {
            let b = cx.bot();
            b.session
                .state
                .entity(entity)
                .map(|e| (e.position, e.width, e.height))
        };
        let Some((ep, ew, eh)) = ent else {
            cx.until_f(
                move |cx| dead(cx),
                5.0,
                Reason::TargetLost,
                Frame::default(),
            )
            .await?;
            continue;
        };
        let ew = if ew != 0.0 { ew } else { 0.6 };
        let eh18 = if eh != 0.0 { eh } else { 1.8 };
        let me = cx.me();
        let (eye, pos) = (me.eye, me.pos);
        let d = dist_to_box(eye, entity_box(ep, ew, eh18));
        let (yaw, pitch) = look_angles(eye, [ep[0], ep[1] + eh18 * 0.5, ep[2]]);
        if d <= ENTITY_REACH - 0.2 {
            let on = matches!(crosshair(cx), Some(Cross::Entity { id, .. }) if id == entity);
            let swing = on && cx.t as i64 - last >= cooldown as i64;
            if swing {
                last = cx.t as i64;
                swings += 1;
            }
            cx.tick(Frame {
                yaw: Some(yaw),
                pitch: Some(pitch),
                attack: swing,
                forward: d > 1.8,
                ..Frame::default()
            })
            .await?;
            continue;
        }
        if cx.atomic {
            return fail(
                Reason::PreconditionFailed,
                j::o(vec![(
                    "unmet",
                    j::a(vec![j::o(vec![
                        ("need", j::s("in_reach")),
                        ("dist", j::n(r2(d))),
                        ("max", j::n(ENTITY_REACH - 0.2)),
                    ])]),
                )]),
            );
        }
        let cell = feet_cell(pos);
        if hdist(pos, ep) < 10.0
            && (ep[1] - pos[1]).abs() < 1.2
            && cx.world(|w| clear_line(w, pos, ep, cell[1]))
        {
            let fed = me.food.is_some_and(|f| f > 6);
            cx.tick(Frame {
                yaw: Some(yaw),
                pitch: Some(pitch),
                forward: true,
                sprint: d > 4.0 && fed,
                jump: me.collided_h && me.on_ground,
                ..Frame::default()
            })
            .await?;
            continue;
        }
        let anchor = ep;
        cx.phase(
            "chase",
            vec![("at", j::a(anchor.iter().map(|v| j::n(round(*v))).collect()))],
        );
        let mut g = Goal::new(
            FnGoal {
                is_goal: Box::new(move |_, c| {
                    hdist(centre(c), anchor) <= 2.0
                        && (c[1] - (anchor[1] + 1e-6).floor() as i32).abs() <= 1
                }),
                h: Box::new(move |_, c| {
                    aipcore::jsmath::max(0.0, hdist(centre(c), anchor) - 2.0)
                        + 0.5 * (f64::from(c[1]) - anchor[1]).abs()
                }),
            },
            "chase",
        );
        g.abort = Some(Box::new(move |cx: &mut Ctx| {
            let eye = cx.me().eye;
            let b = cx.bot();
            match entity_pos(&b, entity) {
                None => true,
                Some(p) => {
                    dist3(p, anchor) > 1.5
                        || dist_to_box(eye, entity_box(p, ew, eh18)) <= ENTITY_REACH - 0.2
                }
            }
        }));
        follow(cx, &mut g).await?;
        cx.phase("fight", vec![]);
    }
}
