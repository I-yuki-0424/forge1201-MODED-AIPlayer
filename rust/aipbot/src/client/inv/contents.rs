//! Container contents as a goal (src/native/inventory/contents.js): the comparator signal of a container, the fewest items that give a signal,
//! the clicks that turn what an open container holds into a goal with items from the player's own slots (planned on a copy of the menu with the
//! game's rules, so the plan is what the server will compute), and the check of a menu against a goal. `fromBlockEntity` /
//! `blueprintContainers` (reading a blueprint's block entity NBT) belong to the build port and are not here.

use super::item::{empty, same_item_same_components, ItemTable};
use super::native::Menu;

/// One wanted slot of the container part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub slot: i64,
    pub item: String,
    pub count: i64,
    /// components in items.js's canonical form, "" for none
    pub comp: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub item: String,
    pub need: i64,
    /// Some("the slot takes no more") when the slot refused, None when the player has no more of it
    pub why: Option<&'static str>,
}

/// `planClicks`' result.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub clicks: Vec<(i64, i64, i64)>,
    /// the predicted end state
    pub menu: Menu,
    pub missing: Vec<Missing>,
    pub no_room: bool,
}

/// AbstractContainerMenu.getRedstoneSignalFromContainer in f32 as the game computes it (contents.js `signalOf`): `contents` = (item, count).
pub fn signal_of(contents: &[(&str, i64)], size: usize, max_stack_of: impl Fn(&str) -> i64) -> i64 {
    let mut full = 0f32;
    for &(item, count) in contents {
        if count > 0 {
            full += count as f32 / max_stack_of(item).min(99) as f32;
        }
    }
    full /= size as f32;
    (full * 14.0).floor() as i64 + i64::from(full > 0.0)
}

/// contents.js `contentsForSignal`: the fewest items of `item` (stacks of `max_stack`) that give `strength` in a container of `size` slots, laid
/// out from slot 0. Err when the strength is outside 0..15 or cannot be reached with that item.
pub fn contents_for_signal(
    size: usize,
    item: &str,
    max_stack: i64,
    strength: i64,
) -> Result<Vec<Goal>, String> {
    if !(0..=15).contains(&strength) {
        return Err("strength 0..15".into());
    }
    if strength == 0 {
        return Ok(Vec::new());
    }
    let ms = max_stack;
    let total = (size as i64).saturating_mul(ms);
    for n in 1..=total {
        let mut c = Vec::new();
        let mut left = n;
        let mut s = 0;
        while s < size && left > 0 {
            let k = left.min(ms);
            c.push(Goal {
                slot: s as i64,
                item: item.to_string(),
                count: k,
                comp: String::new(),
            });
            left -= k;
            s += 1;
        }
        let rows: Vec<(&str, i64)> = c.iter().map(|g| (g.item.as_str(), g.count)).collect();
        let got = signal_of(&rows, size, |_| max_stack);
        if got == strength {
            return Ok(c);
        }
        if got > strength {
            break;
        }
    }
    Err(format!(
        "{item} cannot give strength {strength} in {size} slots"
    ))
}

fn is_goal(st: Option<&super::Item>, g: &Goal) -> bool {
    st.is_some_and(|s| &*s.name == g.item.as_str() && &*s.comp == g.comp.as_str())
}

/// contents.js `planClicks(menu, goal, {exact})`.
pub fn plan_clicks(menu: &Menu, goal: &[Goal], exact: bool, t: &ItemTable) -> Plan {
    let mut m = menu.clone();
    let n = m.n;
    let inv0 = m.inv_start;
    let inv_end = inv0 + 36;
    let mut clicks = Vec::new();
    let mut missing = Vec::new();
    let mut no_room = false;
    let click = |m: &mut Menu, clicks: &mut Vec<(i64, i64, i64)>, s: i64, b: i64, md: i64| {
        let _ = m.click(s, b, md, t);
        clicks.push((s, b, md));
    };
    // Map semantics: a later entry for the same slot wins
    let want = |i: usize| goal.iter().rev().find(|g| g.slot == i as i64);
    let max = |s: &super::Item| t.max_stack(&s.name);
    let stow = |m: &mut Menu, clicks: &mut Vec<(i64, i64, i64)>, no_room: &mut bool| {
        for _ in 0..40 {
            if empty(m.carried.as_ref()) {
                return;
            }
            let mut at = None;
            for i in inv0..inv_end {
                let s = m.slots[i].as_ref();
                if s.is_some_and(|s| {
                    same_item_same_components(Some(s), m.carried.as_ref())
                        && i64::from(s.count) < max(s)
                }) {
                    at = Some(i);
                    break;
                }
            }
            if at.is_none() {
                at = (inv0..inv_end).find(|&i| empty(m.slots[i].as_ref()));
            }
            let Some(at) = at else {
                *no_room = true;
                return;
            };
            click(m, clicks, at as i64, 0, 0);
        }
    };
    if !empty(m.carried.as_ref()) {
        stow(&mut m, &mut clicks, &mut no_room);
    }
    for i in 0..n {
        let g = want(i);
        let Some(cur) = m.slots[i].clone().filter(|c| c.count > 0) else {
            continue;
        };
        if (g.is_none() && exact) || g.is_some_and(|g| !is_goal(Some(&cur), g)) {
            click(&mut m, &mut clicks, i as i64, 0, 1);
            if !empty(m.slots[i].as_ref()) {
                no_room = true;
                return Plan {
                    clicks,
                    menu: m,
                    missing,
                    no_room,
                };
            }
        } else if let Some(g) = g.filter(|g| i64::from(cur.count) > g.count) {
            click(&mut m, &mut clicks, i as i64, 0, 0);
            for _ in 0..g.count.max(0) {
                click(&mut m, &mut clicks, i as i64, 1, 0);
            }
            stow(&mut m, &mut clicks, &mut no_room);
            if no_room {
                return Plan {
                    clicks,
                    menu: m,
                    missing,
                    no_room,
                };
            }
        }
    }
    for g in goal {
        if g.slot < 0 || g.slot >= n as i64 {
            continue;
        }
        let gs = g.slot as usize;
        let have = |m: &Menu| {
            if is_goal(m.slots[gs].as_ref(), g) {
                m.slots[gs].as_ref().map_or(0, |s| i64::from(s.count))
            } else {
                0
            }
        };
        let mut need = g.count - have(&m);
        for _ in 0..200 {
            if need <= 0 {
                break;
            }
            let srcs: Vec<usize> = (inv0..inv_end)
                .filter(|&i| is_goal(m.slots[i].as_ref(), g))
                .collect();
            if srcs.is_empty() {
                missing.push(Missing {
                    item: g.item.clone(),
                    need,
                    why: None,
                });
                break;
            }
            let cnt = |i: usize| m.slots[i].as_ref().map_or(0, |s| i64::from(s.count));
            // largest stack not above the need (stable sort, as V8's), else the smallest larger one
            let mut whole: Vec<usize> = srcs.iter().copied().filter(|&i| cnt(i) <= need).collect();
            whole.sort_by_key(|&a| std::cmp::Reverse(cnt(a)));
            let whole = whole.first().copied();
            let src = match whole {
                Some(w) => w,
                None => {
                    let mut s = srcs.clone();
                    s.sort_by_key(|&i| cnt(i));
                    s[0]
                }
            };
            click(&mut m, &mut clicks, src as i64, 0, 0);
            if whole.is_some() {
                click(&mut m, &mut clicks, g.slot, 0, 0);
            } else {
                for _ in 0..need {
                    click(&mut m, &mut clicks, g.slot, 1, 0);
                }
            }
            if !empty(m.carried.as_ref()) {
                click(&mut m, &mut clicks, src as i64, 0, 0);
            }
            if !empty(m.carried.as_ref()) {
                stow(&mut m, &mut clicks, &mut no_room);
            }
            let now = have(&m);
            if g.count - now >= need {
                missing.push(Missing {
                    item: g.item.clone(),
                    need,
                    why: Some("the slot takes no more"),
                });
                break;
            }
            need = g.count - now;
        }
    }
    Plan {
        clicks,
        menu: m,
        missing,
        no_room,
    }
}

/// One differing slot of `compare`: (slot, wanted (item, count), held (item, count, comp)).
pub type Diff = (i64, Option<(String, i64)>, Option<(String, i64, String)>);

/// contents.js `compare(menu, goal, {exact})`: [] when the container part holds the goal (and, with `exact`, nothing else).
pub fn compare(menu: &Menu, goal: &[Goal], exact: bool) -> Vec<Diff> {
    let mut out = Vec::new();
    for i in 0..menu.n {
        let g = goal.iter().rev().find(|g| g.slot == i as i64);
        let have = menu.slots[i]
            .as_ref()
            .filter(|s| s.count > 0)
            .map(|s| (s.name.to_string(), i64::from(s.count), s.comp.to_string()));
        match g {
            Some(g) => {
                let ok = have
                    .as_ref()
                    .is_some_and(|h| h.0 == g.item && h.1 == g.count && h.2 == g.comp);
                if !ok {
                    out.push((i as i64, Some((g.item.clone(), g.count)), have));
                }
            }
            None => {
                if exact && have.is_some() {
                    out.push((i as i64, None, have));
                }
            }
        }
    }
    out
}
