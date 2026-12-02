//! src/work/bot/drops.js `items(bot, near, r)`: dropped items near a point, nearest first (env.js `items`, the pit sweep's pick-up round).

use crate::bot::Bot;

/// A dropped item: (entity id, item name, count, distance).
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub id: i32,
    pub name: String,
    pub count: i32,
    pub dist: f64,
}

/// drops.js `items(bot, near, r = 7)`.
pub fn items(bot: &Bot, near: [f64; 3], r: f64) -> Vec<Drop> {
    let st = &bot.session.state;
    let reg = &bot.kit.reg;
    let mut out = Vec::new();
    for e in st.entities() {
        if e.name(reg) != Some("item") {
            continue;
        }
        let d = aipcore::jsmath::hypot([
            e.position[0] - near[0],
            e.position[1] - near[1],
            e.position[2] - near[2],
        ]);
        if d > r {
            continue;
        }
        if let Some(s) = e.dropped_item(reg) {
            let name = s
                .anon1
                .as_ref()
                .map(|a| bot.inv.items.name(a.item_id).to_string())
                .unwrap_or_default();
            out.push(Drop {
                id: e.id,
                name,
                count: if s.item_count != 0 { s.item_count } else { 1 },
                dist: d,
            });
        }
    }
    out.sort_by(|a, b| {
        a.dist
            .partial_cmp(&b.dist)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}
