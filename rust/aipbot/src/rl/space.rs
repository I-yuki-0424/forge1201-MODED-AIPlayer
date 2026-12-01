//! src/rl/skill_space.js: the skill-level action space and observation of RL v2 (one RL step = one action-layer command on a target the bot
//! can perceive). Each step lists up to K concrete candidates built only from client-side state; the policy answers with an index.
//!
//! The experts (src/experts/space.js) extend it: they call [`SkillSpace::candidates`] (and read [`SkillSpace::last_nodes`], `feat`), add
//! their own move, set [`SkillSpace::cands`] and then [`SkillSpace::encode`] (JS: `ExpertSpace` overrides `candidates`, which `observe`
//! calls). [`vocab`] is the vocabulary both use.

use super::js::{self, clip1, r4, Json};
use super::observation::{category_of, dist};
use crate::bot::Bot;
use crate::client::inv::Item;
use crate::data::Registry;
use crate::skills::commands::block::{best_tool, tunnel_cells, tunnel_problem};
use crate::skills::commands::gui::fuel_value;
use crate::skills::geometry::{raycast, view_dir, EYE};
use crate::skills::motion::ReachGoal;
use crate::skills::options::Rules;
use crate::skills::planner::{reachable, PlanGoal};
use crate::skills::world::{
    find_states, is_interactive, kind_of_state, standable, state_name, Wv, K as Kind,
};
use std::collections::HashMap;

pub const K: usize = 64;
/// Command kinds the policy can choose; 0 = padding.
pub const CMDS: [&str; 13] = [
    "pad", "move_to", "mine", "attack", "pickup", "craft", "smelt", "place", "activate", "equip",
    "eat", "wait", "tunnel",
];
fn quota(cmd: &str) -> usize {
    match cmd {
        "move_to" => 12,
        "mine" => 11,
        "attack" => 4,
        "pickup" => 2,
        "craft" => 6,
        "smelt" => 6,
        "place" => 8,
        "activate" => 2,
        "equip" => 2,
        "eat" => 4,
        "wait" => 1,
        "tunnel" => 12,
        _ => 0,
    }
}
const REACH_NODES: f64 = 1500.0;
const REACH_RADIUS: i32 = 18;
/// eye to block centre, a little inside the client's 4.5
const BLOCK_REACH: f64 = 4.1;
pub const WAIT_TICKS: i64 = 40;
pub const CAND_F: usize = 8;
const GRID_R: i32 = 4;
const GRID_Y0: i32 = -2;
const GRID_Y1: i32 = 2;
pub const GRID_N: usize = ((2 * GRID_R + 1) * (2 * GRID_R + 1) * (GRID_Y1 - GRID_Y0 + 1)) as usize;
pub const INV_N: usize = 36;
pub const ENT_N: usize = 8;
const ENT_R: f64 = 16.0;
pub const ENT_F: usize = 5;
pub const SELF_N: usize = 20;
const APPROACH_MIN: f64 = 5.5;
const APPROACH_N: usize = 6;
pub const VIEW_W: usize = 16;
pub const VIEW_H: usize = 8;
pub const VIEW_R: f64 = 24.0;
pub const VIEW_N: usize = VIEW_W * VIEW_H;
pub const CLOCK_N: usize = 3;
const SMELTABLE: [&str; 36] = [
    "raw_iron",
    "raw_gold",
    "raw_copper",
    "iron_ore",
    "gold_ore",
    "copper_ore",
    "deepslate_iron_ore",
    "deepslate_gold_ore",
    "sand",
    "red_sand",
    "cobblestone",
    "cobbled_deepslate",
    "clay_ball",
    "netherrack",
    "ancient_debris",
    "beef",
    "porkchop",
    "chicken",
    "mutton",
    "rabbit",
    "cod",
    "salmon",
    "potato",
    "kelp",
    "cactus",
    "oak_log",
    "spruce_log",
    "birch_log",
    "jungle_log",
    "acacia_log",
    "dark_oak_log",
    "mangrove_log",
    "cherry_log",
    "wet_sponge",
    "create:raw_zinc",
    "create:crushed_raw_iron",
];
const IRON_FAMILY: [&str; 5] = [
    "iron_ingot",
    "iron_nugget",
    "iron_block",
    "raw_iron",
    "raw_iron_block",
];
const IRON_PAID: [&str; 2] = ["iron_pickaxe", "iron_sword"];

/// skill_space.js REASON_LIST: 'ok' then the runner's REASONS in their key order.
pub fn reason_list() -> Vec<&'static str> {
    let mut v = vec!["ok"];
    v.extend(crate::skills::runner::REASONS.iter().map(|r| r.1));
    v
}

fn smeltable(n: &str) -> bool {
    SMELTABLE.contains(&n)
}
fn place_first(n: &str) -> i32 {
    match n {
        "crafting_table" => 0,
        "furnace" => 1,
        _ => 2,
    }
}
/// /^(crafting_table|furnace|chest|torch|.*_bed|cobblestone|cobbled_deepslate|dirt|.*_planks|netherrack|stone|sand|gravel|oak_log|spruce_log|birch_log)$/
fn placeable(n: &str) -> bool {
    matches!(
        n,
        "crafting_table"
            | "furnace"
            | "chest"
            | "torch"
            | "cobblestone"
            | "cobbled_deepslate"
            | "dirt"
            | "netherrack"
            | "stone"
            | "sand"
            | "gravel"
            | "oak_log"
            | "spruce_log"
            | "birch_log"
    ) || n.ends_with("_bed")
        || n.ends_with("_planks")
}
/// /_(helmet|chestplate|leggings|boots)$/ and ARMOR_DEST
fn armor_dest(n: &str) -> Option<&'static str> {
    for (suf, dest) in [
        ("_helmet", "head"),
        ("_chestplate", "chest"),
        ("_leggings", "legs"),
        ("_boots", "feet"),
    ] {
        if n.ends_with(suf) {
            return Some(dest);
        }
    }
    None
}
/// skill_space.js ACTIVATE: interactive, not a container or station
fn activatable(n: &str) -> bool {
    is_interactive(n)
        && ![
            "chest",
            "barrel",
            "crafting_table",
            "furnace",
            "smoker",
            "shulker",
        ]
        .iter()
        .any(|s| n.contains(s))
}
fn is_furnace(n: &str) -> bool {
    matches!(n, "furnace" | "smoker" | "blast_furnace")
}

/// skill_space.js `vocab(mcData, table)`: stable name -> index tables (index 0 = none); items of the registry (and of a mod table), entities.
#[derive(Clone, Debug, PartialEq)]
pub struct Vocab {
    pub items: Vec<String>,
    pub entities: Vec<String>,
}

pub fn vocab(reg: &Registry, mod_items: Option<&[String]>) -> Vocab {
    let mut items: Vec<String> = reg.items().map(|i| i.name.clone()).collect();
    if let Some(t) = mod_items {
        items.extend(
            t.iter()
                .map(|n| n.strip_prefix("minecraft:").unwrap_or(n).to_string()),
        );
    }
    items.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    items.dedup();
    let mut entities: Vec<String> = reg.entities().map(|e| e.name.clone()).collect();
    entities.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    entities.dedup();
    let none = || vec!["none".to_string()];
    Vocab {
        items: none().into_iter().chain(items).collect(),
        entities: none().into_iter().chain(entities).collect(),
    }
}

fn field(name: &str, shape: &[usize], dtype: &str) -> Json {
    js::obj(vec![
        ("name", js::s(name)),
        (
            "shape",
            Json::Arr(shape.iter().map(|&n| js::int(n as i64)).collect()),
        ),
        ("dtype", js::s(dtype)),
    ])
}

/// skill_space.js `obsSpec(nEntities)` (`progress_dim`: crafter_reward.js PROGRESS_DIM).
pub fn obs_spec(n_entities: usize, progress_dim: usize) -> Result<Json, String> {
    if n_entities < 1 {
        return Err("obsSpec(nEntities): entity vocabulary size required".into());
    }
    Ok(js::obj(vec![(
        "fields",
        Json::Arr(vec![
            field("grid", &[GRID_N], "int"),
            field("self", &[SELF_N], "float"),
            field("inv_item", &[INV_N], "int"),
            field("inv_count", &[INV_N], "float"),
            field("ent_type", &[ENT_N], "int"),
            field("ent_feat", &[ENT_N, ENT_F], "float"),
            field("progress", &[progress_dim], "float"),
            field("view_cat", &[VIEW_N], "int"),
            field("view_item", &[VIEW_N], "int"),
            field("view_dist", &[VIEW_N], "float"),
            field("killed", &[n_entities], "float"),
            field("clock", &[CLOCK_N], "float"),
            field("cand_cmd", &[K], "int"),
            field("cand_item", &[K], "int"),
            field("cand_ent", &[K], "int"),
            field("cand_feat", &[K, CAND_F], "float"),
            field("cand_mask", &[K], "bool"),
            field("last_reason", &[], "int"),
            field("dt_ticks", &[], "float"),
        ]),
    )]))
}

/// skill_space.js `actionSpec()`: one select over the K candidates.
pub fn action_spec() -> super::spec::Spec {
    super::spec::Spec {
        name: "skills_v1".into(),
        version: 1,
        ticks_per_step: 1,
        components: vec![super::spec::Component::Select {
            name: "candidate".into(),
            n: K as i64,
        }],
        rules: vec![],
    }
}

/// One candidate: the command, its arguments (JS key order), the item / entity vocabulary indices and the features.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub cmd: &'static str,
    pub args: Json,
    pub item: i64,
    pub ent: i64,
    pub feat: [f64; CAND_F],
}

impl Cand {
    pub fn to_json(&self) -> Json {
        js::obj(vec![
            ("cmd", js::s(self.cmd)),
            ("args", self.args.clone()),
            ("item", js::int(self.item)),
            ("ent", js::int(self.ent)),
            ("feat", js::nums(&self.feat)),
        ])
    }
}

/// The last command's result as the observation shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Last {
    pub reason: String,
    pub ticks: f64,
}

/// `{frac, step, tod}` (run_skill_env.js `clock`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Clock {
    pub frac: f64,
    pub step: f64,
    pub tod: f64,
}

fn cell_args(c: [i32; 3]) -> Vec<(&'static str, Json)> {
    vec![
        ("x", js::int(i64::from(c[0]))),
        ("y", js::int(i64::from(c[1]))),
        ("z", js::int(i64::from(c[2]))),
    ]
}

fn is_night(bot: &Bot) -> bool {
    bot.session.state.time.is_some_and(|t| {
        let d = t.time_of_day();
        (12542.0..23460.0).contains(&d)
    })
}

/// skill_space.js `isMob`
fn is_mob(name: Option<&str>, ty: Option<&str>) -> bool {
    let t = ty.unwrap_or("");
    t != "player"
        && name != Some("item")
        && [
            "mob",
            "hostile",
            "animal",
            "passive",
            "water_creature",
            "ambient",
        ]
        .iter()
        .any(|k| t.contains(k))
}

/// The view's first hits (skill_space.js `view` and the approach scan share the rays).
struct Hit {
    cell: [i32; 3],
    t: f64,
}

/// skill_space.js `SkillSpace`.
#[derive(Clone, Debug)]
pub struct SkillSpace {
    pub voc: Vocab,
    item_ix: HashMap<String, i64>,
    ent_ix: HashMap<String, i64>,
    /// the candidates of the last `observe` / set by the caller before `encode`
    pub cands: Vec<Cand>,
    /// the walker's reachable cells of the last `candidates` call (experts add moves toward targets beyond the view)
    pub last_nodes: Vec<[i32; 3]>,
    /// observation category per state (the JS `catCache`)
    cat_cache: HashMap<u32, i64>,
}

impl SkillSpace {
    pub fn new(voc: Vocab) -> SkillSpace {
        let item_ix = voc
            .items
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as i64))
            .collect();
        let ent_ix = voc
            .entities
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as i64))
            .collect();
        SkillSpace {
            voc,
            item_ix,
            ent_ix,
            cands: Vec::new(),
            last_nodes: Vec::new(),
            cat_cache: HashMap::new(),
        }
    }

    /// `item(name)`: the vocabulary index (0 = none).
    pub fn item(&self, name: &str) -> i64 {
        let n = name.strip_prefix("minecraft:").unwrap_or(name);
        self.item_ix.get(n).copied().unwrap_or(0)
    }
    /// `ent(name)`
    pub fn ent(&self, name: Option<&str>) -> i64 {
        name.and_then(|n| self.ent_ix.get(n).copied()).unwrap_or(0)
    }

    /// `cat(w, x, y, z)`: the observation category of a cell.
    fn cat(&mut self, w: &mut Wv, x: i32, y: i32, z: i32) -> i64 {
        match w.sid(x, y, z) {
            None => super::observation::CAT_UNLOADED,
            Some(s) => *self
                .cat_cache
                .entry(s)
                .or_insert_with(|| category_of(w.reg, Some(s))),
        }
    }

    /// The first hit of every view ray (VIEW_H rows from the top, VIEW_W columns from the left).
    fn rays(bot: &Bot, w: &mut Wv) -> Vec<Option<Hit>> {
        let e = &bot.act.body.entity;
        let p = e.pos;
        let eye = [p[0], p[1] + EYE, p[2]];
        let fov = (110.0 * std::f64::consts::PI) / 180.0;
        let (p0, p1) = (
            (-60.0 * std::f64::consts::PI) / 180.0,
            (40.0 * std::f64::consts::PI) / 180.0,
        );
        let mut out = Vec::with_capacity(VIEW_N);
        for j in 0..VIEW_H {
            let pitch = p1 - ((j as f64 + 0.5) * (p1 - p0)) / VIEW_H as f64;
            for i in 0..VIEW_W {
                let yaw = e.yaw + fov / 2.0 - ((i as f64 + 0.5) * fov) / VIEW_W as f64;
                let h = raycast(eye, view_dir(yaw, pitch), VIEW_R, &mut |x, y, z| {
                    w.shapes_at(x, y, z)
                });
                out.push(h.map(|h| Hit {
                    cell: h.cell,
                    t: h.t,
                }));
            }
        }
        out
    }

    /// `view(w)`: the semantic first-hit image of the field of view.
    fn view(&mut self, bot: &Bot, w: &mut Wv) -> (Vec<i64>, Vec<i64>, Vec<f64>) {
        let (mut cat, mut item, mut d) = (
            Vec::with_capacity(VIEW_N),
            Vec::with_capacity(VIEW_N),
            Vec::with_capacity(VIEW_N),
        );
        for h in SkillSpace::rays(bot, w) {
            match h {
                None => {
                    cat.push(0);
                    item.push(0);
                    d.push(1.0);
                }
                Some(h) => {
                    let [x, y, z] = h.cell;
                    cat.push(self.cat(w, x, y, z));
                    item.push(self.item(w.name_at(x, y, z).unwrap_or("none")));
                    d.push(r4(h.t / VIEW_R));
                }
            }
        }
        (cat, item, d)
    }

    /// `feat(pos, count, held)`
    pub fn feat(&self, bot: &Bot, pos: Option<[f64; 3]>, count: f64, held: bool) -> [f64; CAND_F] {
        let night = if is_night(bot) { 1.0 } else { 0.0 };
        let held = if held { 1.0 } else { 0.0 };
        let Some(q) = pos else {
            return [0.0, 0.0, 0.0, 0.0, r4(count / 64.0), 1.0, night, held];
        };
        let p = bot.act.body.entity.pos;
        let d = dist(q, p);
        [
            clip1((q[0] - p[0]) / 16.0),
            clip1((q[1] - p[1]) / 16.0),
            clip1((q[2] - p[2]) / 16.0),
            aipcore::jsmath::min(d / 16.0, 1.0),
            r4(count / 64.0),
            if d <= 4.5 { 1.0 } else { 0.0 },
            night,
            held,
        ]
        .map(r4)
    }

    /// `observe(progress, last, killed, clock)`: the candidates (stored in `cands`) and the observation.
    pub fn observe(
        &mut self,
        bot: &Bot,
        rules: &Rules,
        progress: &[f64],
        last: &Last,
        killed: &[(String, f64)],
        clock: Clock,
    ) -> Json {
        self.cands = self.candidates(bot, rules);
        self.encode(bot, rules, progress, last, killed, clock)
    }

    /// The observation over the candidates already in `cands` (`observe` without the candidate search).
    pub fn encode(
        &mut self,
        bot: &Bot,
        rules: &Rules,
        progress: &[f64],
        last: &Last,
        killed: &[(String, f64)],
        clock: Clock,
    ) -> Json {
        let mut w = Wv::of(bot, rules);
        let reg = &bot.kit.reg;
        let st = &bot.session.state;
        let e = &bot.act.body.entity;
        let p = e.pos;
        let (fx, fy, fz) = (
            p[0].floor() as i32,
            (p[1] + 0.2).floor() as i32,
            p[2].floor() as i32,
        );
        let mut grid = Vec::with_capacity(GRID_N);
        for dy in GRID_Y0..=GRID_Y1 {
            for dz in -GRID_R..=GRID_R {
                for dx in -GRID_R..=GRID_R {
                    grid.push(self.cat(&mut w, fx + dx, fy + dy, fz + dz));
                }
            }
        }
        let slot = |i: i64| bot.inv.inventory.slot(i);
        let t = st.time.map_or(0.0, |t| t.time_of_day() / 24000.0);
        let dim = st.game.dimension.clone().unwrap_or_default();
        let armor = [5, 6, 7, 8].iter().filter(|&&s| slot(s).is_some()).count() as f64;
        use crate::act::jsmath::{cos, sin};
        let two_pi_t = 2.0 * std::f64::consts::PI * t;
        let level = st.experience.map_or(0, |x| x.level);
        let level = if level == 0 { 0.0 } else { f64::from(level) };
        let b01 = |v: bool| if v { 1.0 } else { 0.0 };
        let selfv: Vec<f64> = [
            st.health.map_or(f64::NAN, f64::from) / 20.0,
            st.food.map_or(f64::NAN, f64::from) / 20.0,
            st.food_saturation.map_or(0.0, f64::from) / 20.0,
            aipcore::jsmath::min(level, 30.0) / 30.0,
            armor / 4.0,
            st.oxygen_level.unwrap_or(20.0) / 20.0,
            b01(e.on_ground),
            b01(e.in_water),
            b01(e.in_lava),
            b01(st.is_sleeping),
            sin(two_pi_t),
            cos(two_pi_t),
            b01(is_night(bot)),
            b01(st.is_raining),
            b01(dim.contains("overworld")),
            b01(dim.contains("nether")),
            b01(dim.contains("end")),
            clip1(p[1] / 128.0),
            sin(e.yaw),
            cos(e.yaw),
        ]
        .iter()
        .map(|&v| r4(v))
        .collect();
        // the ENT_N nearest entities within ENT_R
        let mut near: Vec<(f64, &crate::client::state::Entity)> = st
            .entities()
            .into_iter()
            .filter(|x| Some(x.id) != st.me)
            .map(|x| (dist(x.position, p), x))
            .filter(|(d, _)| *d <= ENT_R)
            .collect();
        near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let (mut ent_type, mut ent_feat) = (Vec::new(), Vec::new());
        for i in 0..ENT_N {
            match near.get(i) {
                Some((_, x)) => {
                    ent_type.push(js::int(self.ent(x.name(reg))));
                    let d = dist(x.position, p);
                    ent_feat.push(js::nums(
                        &[
                            clip1((x.position[0] - p[0]) / 16.0),
                            clip1((x.position[1] - p[1]) / 16.0),
                            clip1((x.position[2] - p[2]) / 16.0),
                            d / ENT_R,
                            b01(x.type_name(reg) == Some("player")),
                        ]
                        .map(r4),
                    ));
                }
                None => {
                    ent_type.push(js::int(0));
                    ent_feat.push(js::nums(&[0.0; ENT_F]));
                }
            }
        }
        let (vcat, vitem, vdist) = self.view(bot, &mut w);
        let mut kills = vec![0.0; self.voc.entities.len()];
        for (n, k) in killed {
            let i = self.ent(Some(n));
            if i > 0 {
                kills[i as usize] = r4(aipcore::jsmath::min(*k, 64.0) / 8.0);
            }
        }
        let mut inv_item = Vec::with_capacity(INV_N);
        let mut inv_count = Vec::with_capacity(INV_N);
        for i in 9..45 {
            match slot(i) {
                Some(it) => {
                    inv_item.push(js::int(self.item(&it.name)));
                    inv_count.push(js::num(r4(f64::from(it.count) / 64.0)));
                }
                None => {
                    inv_item.push(js::int(0));
                    inv_count.push(js::num(0.0));
                }
            }
        }
        let reasons = reason_list();
        let lr = reasons.iter().position(|r| *r == last.reason).unwrap_or(0);
        let pad_i = |v: Vec<i64>| {
            let mut a: Vec<Json> = v.into_iter().map(js::int).collect();
            a.resize(K, js::int(0));
            Json::Arr(a)
        };
        let mut feats: Vec<Json> = self.cands.iter().map(|c| js::nums(&c.feat)).collect();
        feats.resize(K, js::nums(&[0.0; CAND_F]));
        let mut mask: Vec<Json> = self.cands.iter().map(|_| js::b(true)).collect();
        mask.resize(K, js::b(false));
        let cmd_ix = |c: &str| CMDS.iter().position(|x| *x == c).unwrap_or(0) as i64;
        js::obj(vec![
            ("grid", Json::Arr(grid.into_iter().map(js::int).collect())),
            ("self", js::nums(&selfv)),
            ("inv_item", Json::Arr(inv_item)),
            ("inv_count", Json::Arr(inv_count)),
            ("ent_type", Json::Arr(ent_type)),
            ("ent_feat", Json::Arr(ent_feat)),
            (
                "progress",
                js::nums(&progress.iter().map(|&v| r4(v)).collect::<Vec<_>>()),
            ),
            (
                "view_cat",
                Json::Arr(vcat.into_iter().map(js::int).collect()),
            ),
            (
                "view_item",
                Json::Arr(vitem.into_iter().map(js::int).collect()),
            ),
            ("view_dist", js::nums(&vdist)),
            ("killed", js::nums(&kills)),
            (
                "clock",
                js::nums(&[
                    r4(aipcore::jsmath::min(
                        aipcore::jsmath::max(clock.frac, 0.0),
                        1.0,
                    )),
                    r4(js::log1p(clock.step) / 10.0),
                    r4(clock.tod),
                ]),
            ),
            (
                "cand_cmd",
                pad_i(self.cands.iter().map(|c| cmd_ix(c.cmd)).collect()),
            ),
            (
                "cand_item",
                pad_i(self.cands.iter().map(|c| c.item).collect()),
            ),
            (
                "cand_ent",
                pad_i(self.cands.iter().map(|c| c.ent).collect()),
            ),
            ("cand_feat", Json::Arr(feats)),
            ("cand_mask", Json::Arr(mask)),
            ("last_reason", js::int(lr as i64)),
            ("dt_ticks", js::num(last.ticks)),
        ])
    }

    /// `candidates()`: up to K candidates; always contains `wait`.
    pub fn candidates(&mut self, bot: &Bot, rules: &Rules) -> Vec<Cand> {
        let reg: &Registry = &bot.kit.reg;
        let st = &bot.session.state;
        let p = bot.act.body.entity.pos;
        let mut w = Wv::of(bot, rules);
        let (fx, fy, fz) = (
            p[0].floor() as i32,
            (p[1] + 0.2).floor() as i32,
            p[2].floor() as i32,
        );
        let here = [fx, fy, fz];
        let mut parts: Vec<(&'static str, Vec<Cand>)> = Vec::new();
        let inv: Vec<&Item> = bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i)
            .collect();
        let loaded = bot.session.world().is_some();

        // where the walker can stand from here, and from where a block is in reach
        let reach = if loaded {
            Some(reachable(bot, rules, here, REACH_NODES, REACH_RADIUS))
        } else {
            None
        };
        let nodes: Vec<[i32; 3]> = reach.as_ref().map_or(Vec::new(), |r| {
            r.cells.iter().map(|c| [c.0, c.1, c.2]).collect()
        });
        self.last_nodes = nodes.clone();
        let can_stand = |c: [i32; 3]| reach.as_ref().is_none_or(|r| r.has(c));
        let in_reach = |x: i32, y: i32, z: i32| {
            reach.is_none()
                || nodes.iter().any(|&[a, b, c]| {
                    let (dx, dy, dz) = (
                        f64::from(a - x),
                        f64::from(b) + EYE - f64::from(y) - 0.5,
                        f64::from(c - z),
                    );
                    dx * dx + dy * dy + dz * dz <= BLOCK_REACH * BLOCK_REACH
                })
        };
        let near_nodes: Vec<[i32; 3]> = if reach.is_some() {
            nodes
                .iter()
                .copied()
                .filter(|&[a, b, c]| {
                    (a - fx).abs() <= 10 && (c - fz).abs() <= 10 && (b - fy).abs() <= 8
                })
                .collect()
        } else {
            Vec::new()
        };
        let near_node = |q: [f64; 3], r: f64| {
            reach.is_none()
                || nodes.iter().any(|&[a, b, c]| {
                    aipcore::jsmath::hypot2(f64::from(a) + 0.5 - q[0], f64::from(c) + 0.5 - q[2])
                        <= r
                        && (f64::from(b) - q[1]).abs() <= 1.5
                })
        };

        // move_to: 8 headings x near (6) + 4 headings far (16)
        let dirs: [(f64, f64); 8] = [
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (-1.0, 1.0),
            (-1.0, 0.0),
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
        ];
        let mut moves = Vec::new();
        for (d, idx) in [
            (6.0, vec![0, 1, 2, 3, 4, 5, 6, 7]),
            (16.0, vec![0, 2, 4, 6]),
        ] {
            for i in idx {
                let (ux, uz) = dirs[i];
                let h = aipcore::jsmath::hypot2(ux, uz);
                let x = fx + aipcore::jsmath::round((ux * d) / h) as i32;
                let z = fz + aipcore::jsmath::round((uz * d) / h) as i32;
                for dy in [0, 1, -1, 2, -2, 3, -3, 4, -4] {
                    if standable(&mut w, x, fy + dy, z) && can_stand([x, fy + dy, z]) {
                        moves.push(Cand {
                            cmd: "move_to",
                            args: js::obj(cell_args([x, fy + dy, z])),
                            item: 0,
                            ent: 0,
                            feat: self.feat(
                                bot,
                                Some([f64::from(x) + 0.5, f64::from(fy + dy), f64::from(z) + 0.5]),
                                0.0,
                                false,
                            ),
                        });
                        break;
                    }
                }
            }
        }
        parts.push(("move_to", moves));

        // approach: the nearest SEEN block of each type beyond the mine range, rarest first, as a move_to beside it
        {
            struct Seen {
                n: u32,
                t: f64,
                c: [i32; 3],
            }
            let mut seen: Vec<(String, Seen)> = Vec::new();
            for h in SkillSpace::rays(bot, &mut w).into_iter().flatten() {
                let [x, y, z] = h.cell;
                let name = w.name_at(x, y, z).unwrap_or("");
                if name.is_empty() || matches!(name, "air" | "cave_air" | "void_air" | "bedrock") {
                    continue;
                }
                let i = match seen.iter().position(|(n, _)| n == name) {
                    Some(i) => i,
                    None => {
                        seen.push((
                            name.to_string(),
                            Seen {
                                n: 0,
                                t: f64::INFINITY,
                                c: [0; 3],
                            },
                        ));
                        seen.len() - 1
                    }
                };
                let rec = &mut seen[i].1;
                rec.n += 1;
                if h.t < rec.t {
                    rec.t = h.t;
                    rec.c = h.cell;
                }
            }
            let mut list: Vec<&(String, Seen)> =
                seen.iter().filter(|(_, r)| r.t > APPROACH_MIN).collect();
            list.sort_by(|a, b| {
                let dn = f64::from(a.1.n) - f64::from(b.1.n);
                let k = if dn != 0.0 { dn } else { a.1.t - b.1.t };
                k.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut approach = Vec::new();
            for (name, r) in list {
                if approach.len() >= APPROACH_N {
                    break;
                }
                let mut best: Option<([i32; 3], i32)> = None;
                for dz in -3..=3 {
                    for dx in -3..=3 {
                        for dy in [0, 1, -1, 2, -2] {
                            let (x, y, z) = (r.c[0] + dx, r.c[1] + dy, r.c[2] + dz);
                            if !standable(&mut w, x, y, z) || !can_stand([x, y, z]) {
                                continue;
                            }
                            let d = dx * dx + dz * dz + dy * dy;
                            if best.is_none_or(|b| d < b.1) {
                                best = Some(([x, y, z], d));
                            }
                        }
                    }
                }
                if let Some((c, _)) = best {
                    approach.push(Cand {
                        cmd: "move_to",
                        args: js::obj(cell_args(c)),
                        item: self.item(name),
                        ent: 0,
                        feat: self.feat(
                            bot,
                            Some([
                                f64::from(r.c[0]) + 0.5,
                                f64::from(r.c[1]) + 0.5,
                                f64::from(r.c[2]) + 0.5,
                            ]),
                            0.0,
                            false,
                        ),
                    });
                }
            }
            parts.push(("move_to", approach));
        }

        // mine: per block type the nearest exposed harvestable block within 5 in reach of a node, and the nearest at head height or above
        {
            struct Pick {
                d: f64,
                pos: [i32; 3],
            }
            let mut best: Vec<(String, Pick)> = Vec::new();
            let mut up: Vec<(String, Pick)> = Vec::new();
            let mut harvest: HashMap<u32, bool> = HashMap::new();
            for dy in -3..=4 {
                for dz in -5..=5 {
                    for dx in -5..=5 {
                        if dx == 0 && dz == 0 && dy < 0 {
                            continue;
                        }
                        let (x, y, z) = (fx + dx, fy + dy, fz + dz);
                        let Some(s) = w.sid(x, y, z) else { continue };
                        let name = state_name(reg, s);
                        let diggable = reg.block_of_state(s).is_some_and(|b| b.diggable);
                        if name == "bedrock" || !diggable {
                            continue;
                        }
                        let k = kind_of_state(w.table, s, w.no_vines);
                        if k != Kind::Solid && k != Kind::Partial {
                            continue;
                        }
                        if ![
                            (1, 0, 0),
                            (-1, 0, 0),
                            (0, 1, 0),
                            (0, -1, 0),
                            (0, 0, 1),
                            (0, 0, -1),
                        ]
                        .iter()
                        .any(|&(a, c, e)| w.kind_at(x + a, y + c, z + e) == Kind::Air)
                        {
                            continue;
                        }
                        let ok = *harvest
                            .entry(s)
                            .or_insert_with(|| best_tool(bot, rules, s, false).is_some());
                        if !ok {
                            continue;
                        }
                        let d = f64::from(dx * dx + dy * dy + dz * dz);
                        let cur = best.iter().position(|(n, _)| n == name);
                        let cur_up = up.iter().position(|(n, _)| n == name);
                        let cur_d = cur.map(|i| best[i].1.d);
                        let up_d = cur_up.map(|i| up[i].1.d);
                        if cur_d.is_some_and(|c| c <= d) && (dy < 1 || up_d.is_some_and(|u| u <= d))
                        {
                            continue;
                        }
                        if !minable(&mut w, &near_nodes, reach.is_some(), [x, y, z]) {
                            continue;
                        }
                        if cur_d.is_none_or(|c| c > d) {
                            match cur {
                                Some(i) => best[i].1 = Pick { d, pos: [x, y, z] },
                                None => best.push((name.to_string(), Pick { d, pos: [x, y, z] })),
                            }
                        }
                        if dy >= 1 && up_d.is_none_or(|u| u > d) {
                            match cur_up {
                                Some(i) => up[i].1 = Pick { d, pos: [x, y, z] },
                                None => up.push((name.to_string(), Pick { d, pos: [x, y, z] })),
                            }
                        }
                    }
                }
            }
            let mut mines: Vec<(String, f64, [i32; 3])> =
                best.iter().map(|(n, v)| (n.clone(), v.d, v.pos)).collect();
            for (name, v) in &up {
                let b = best.iter().find(|(n, _)| n == name).map(|(_, b)| b.pos);
                if b != Some(v.pos) {
                    mines.push((name.clone(), v.d + 0.5, v.pos));
                }
            }
            mines.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            let list = mines
                .into_iter()
                .map(|(name, _, pos)| Cand {
                    cmd: "mine",
                    args: js::obj(cell_args(pos)),
                    item: self.item(&name),
                    ent: 0,
                    feat: self.feat(
                        bot,
                        Some([
                            f64::from(pos[0]) + 0.5,
                            f64::from(pos[1]) + 0.5,
                            f64::from(pos[2]) + 0.5,
                        ]),
                        0.0,
                        false,
                    ),
                })
                .collect();
            parts.push(("mine", list));
        }

        // tunnel: the neighbouring column level, one down or one up, when there is something harvestable to dig, a floor, no fluid behind
        if standable(&mut w, fx, fy, fz) {
            let mut tunnels = Vec::new();
            for dir in ["north", "south", "west", "east"] {
                for dy in [-1, 0, 1] {
                    if tunnel_problem(&mut w, here, dir, dy).is_some() {
                        continue;
                    }
                    let (to, clear, _) = tunnel_cells(here, dir, dy);
                    let all = clear.iter().all(|c| {
                        let k = w.kind_at(c[0], c[1], c[2]);
                        if k == Kind::Air || k == Kind::Climb {
                            return true;
                        }
                        match w.sid(c[0], c[1], c[2]) {
                            Some(s) => {
                                reg.block_of_state(s).is_some_and(|b| b.diggable)
                                    && best_tool(bot, rules, s, false).is_some()
                            }
                            None => false,
                        }
                    });
                    if !all {
                        continue;
                    }
                    let first = clear
                        .iter()
                        .copied()
                        .find(|c| !matches!(w.kind_at(c[0], c[1], c[2]), Kind::Air | Kind::Climb));
                    let item =
                        first.map_or(0, |c| self.item(w.name_at(c[0], c[1], c[2]).unwrap_or("")));
                    tunnels.push(Cand {
                        cmd: "tunnel",
                        args: js::obj(vec![("dir", js::s(dir)), ("dy", js::int(i64::from(dy)))]),
                        item,
                        ent: 0,
                        feat: self.feat(
                            bot,
                            Some([
                                f64::from(to[0]) + 0.5,
                                f64::from(to[1]),
                                f64::from(to[2]) + 0.5,
                            ]),
                            0.0,
                            false,
                        ),
                    });
                }
            }
            parts.push(("tunnel", tunnels));
        }

        // attack: nearest mob of each type within 16 the walker can get near; pickup: dropped stacks within 12 likewise
        let mut ents: Vec<(f64, &crate::client::state::Entity)> = st
            .entities()
            .into_iter()
            .filter(|x| Some(x.id) != st.me)
            .map(|x| (dist(x.position, p), x))
            .collect();
        ents.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut seen: Vec<&str> = Vec::new();
        let mut atk = Vec::new();
        for (d, x) in &ents {
            let name = x.name(reg);
            if *d > 16.0
                || !is_mob(name, x.type_name(reg))
                || name.is_some_and(|n| seen.contains(&n))
                || (name.is_none() && seen.contains(&"\u{0}undefined"))
                || !near_node(x.position, 2.5)
            {
                continue;
            }
            seen.push(name.unwrap_or("\u{0}undefined"));
            atk.push(Cand {
                cmd: "attack",
                args: js::obj(vec![("entity", js::int(i64::from(x.id)))]),
                item: 0,
                ent: self.ent(name),
                feat: self.feat(bot, Some(x.position), 0.0, false),
            });
        }
        parts.push(("attack", atk));
        let mut picks = Vec::new();
        for (d, x) in &ents {
            if !(*d <= 12.0 && x.name(reg) == Some("item") && near_node(x.position, 1.0)) {
                continue;
            }
            let it = x
                .dropped_item(reg)
                .and_then(|s| Item::from_wire(s, &bot.inv.items));
            picks.push(Cand {
                cmd: "pickup",
                args: js::obj(vec![("entity", js::int(i64::from(x.id)))]),
                item: it.as_ref().map_or(0, |i| self.item(&i.name)),
                ent: self.ent(Some("item")),
                feat: self.feat(
                    bot,
                    Some(x.position),
                    it.as_ref().map_or(0.0, |i| f64::from(i.count)),
                    false,
                ),
            });
        }
        parts.push(("pickup", picks));

        // stations the bot can get to: the nearest crafting table / furnace within 16 in reach of a node
        let station = |w: &mut Wv, pred: fn(&str) -> bool| -> Option<[i32; 3]> {
            find_states(
                w,
                p,
                16,
                &mut |reg: &Registry, s: u32| pred(state_name(reg, s)),
                8,
                8,
            )
            .into_iter()
            .find(|c| in_reach(c.x, c.y, c.z))
            .map(|c| [c.x, c.y, c.z])
        };
        let table = station(&mut w, |n| n == "crafting_table");

        // craft: results craftable now (2x2, or 3x3 at that table)
        let crafts: Vec<Cand> = self
            .craftable(bot, table.is_some())
            .into_iter()
            .map(|name| {
                let mut args = vec![("item", js::s(&name)), ("count", js::int(1))];
                if let (Some(t), true) = (table, self.needs_table(bot, &name)) {
                    args.extend(cell_args(t));
                }
                Cand {
                    cmd: "craft",
                    args: js::obj(args),
                    item: self.item(&name),
                    ent: 0,
                    feat: self.feat(bot, None, 1.0, false),
                }
            })
            .collect();
        parts.push(("craft", crafts));

        // smelt: furnace-book inputs held, when a reachable furnace is near and some other fuel is held
        let furnace = if inv.iter().any(|i| smeltable(&i.name)) {
            station(&mut w, is_furnace)
        } else {
            None
        };
        if let Some(f) = furnace {
            let mut list: Vec<&Item> = Vec::new();
            for i in &inv {
                if smeltable(&i.name)
                    && inv
                        .iter()
                        .any(|j| j.name != i.name && fuel_value(&j.name) > 0.0)
                    && !list.iter().any(|j| j.name == i.name)
                {
                    list.push(i);
                }
            }
            list.sort_by_key(|i| if i.name.starts_with("raw_") { 0 } else { 1 });
            let c: Vec<Cand> = list
                .into_iter()
                .map(|i| {
                    let mut args = vec![("item", js::s(&i.name)), ("count", js::int(1))];
                    args.extend(cell_args(f));
                    Cand {
                        cmd: "smelt",
                        args: js::obj(args),
                        item: self.item(&i.name),
                        ent: 0,
                        feat: self.feat(
                            bot,
                            Some([f64::from(f[0]), f64::from(f[1]), f64::from(f[2])]),
                            f64::from(i.count),
                            false,
                        ),
                    }
                })
                .collect();
            parts.push(("smelt", c));
        }

        // place: each placeable item held, in the nearest free supported cell next to the bot
        let mut spots: Vec<[i32; 3]> = Vec::new();
        for (dx, dz) in [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ] {
            let (x, z) = (fx + dx, fz + dz);
            if w.kind_at(x, fy, z) == Kind::Air && w.kind_at(x, fy - 1, z) == Kind::Solid {
                spots.push([x, fy, z]);
            }
        }
        let mut places = Vec::new();
        if let Some(&s0) = spots.first() {
            let mut list: Vec<&Item> = Vec::new();
            for i in &inv {
                if placeable(&i.name) && !list.iter().any(|j| j.name == i.name) {
                    list.push(i);
                }
            }
            list.sort_by_key(|i| place_first(&i.name));
            for i in list {
                let mut args = cell_args(s0);
                args.push(("item", js::s(&i.name)));
                places.push(Cand {
                    cmd: "place",
                    args: js::obj(args),
                    item: self.item(&i.name),
                    ent: 0,
                    feat: self.feat(
                        bot,
                        Some([
                            f64::from(s0[0]) + 0.5,
                            f64::from(s0[1]),
                            f64::from(s0[2]) + 0.5,
                        ]),
                        f64::from(i.count),
                        false,
                    ),
                });
            }
        }
        parts.push(("place", places));

        // activate: nearest beds and other interactive blocks within 8 in reach of a node (a bed at night = sleep)
        let mut acts: Vec<([i32; 3], &str)> = find_states(
            &mut w,
            p,
            8,
            &mut |reg: &Registry, s: u32| activatable(state_name(reg, s)),
            8,
            8,
        )
        .into_iter()
        .filter(|c| in_reach(c.x, c.y, c.z))
        .take(4)
        .map(|c| ([c.x, c.y, c.z], state_name(reg, c.sid)))
        .collect();
        acts.sort_by_key(|(_, n)| if n.ends_with("_bed") { 0 } else { 1 });
        parts.push((
            "activate",
            acts.into_iter()
                .map(|(c, n)| Cand {
                    cmd: "activate",
                    args: js::obj(cell_args(c)),
                    item: self.item(n),
                    ent: 0,
                    feat: self.feat(
                        bot,
                        Some([
                            f64::from(c[0]) + 0.5,
                            f64::from(c[1]) + 0.5,
                            f64::from(c[2]) + 0.5,
                        ]),
                        0.0,
                        false,
                    ),
                })
                .collect(),
        ));

        // equip: armour pieces held but not worn; eat: foods held when not full
        parts.push((
            "equip",
            inv.iter()
                .filter_map(|i| armor_dest(&i.name).map(|d| (i, d)))
                .map(|(i, dest)| Cand {
                    cmd: "equip",
                    args: js::obj(vec![("item", js::s(&i.name)), ("dest", js::s(dest))]),
                    item: self.item(&i.name),
                    ent: 0,
                    feat: self.feat(bot, None, f64::from(i.count), false),
                })
                .collect(),
        ));
        if st.food.is_some_and(|f| f < 20) {
            let mut list: Vec<&Item> = Vec::new();
            for i in &inv {
                let food = reg.item_id(&i.name).and_then(|id| reg.food(id)).is_some();
                if food && !list.iter().any(|j| j.name == i.name) {
                    list.push(i);
                }
            }
            parts.push((
                "eat",
                list.into_iter()
                    .map(|i| Cand {
                        cmd: "eat",
                        args: js::obj(vec![("item", js::s(&i.name))]),
                        item: self.item(&i.name),
                        ent: 0,
                        feat: self.feat(bot, None, f64::from(i.count), false),
                    })
                    .collect(),
            ));
        }
        let used = 1 + parts
            .iter()
            .map(|(cmd, list)| {
                if *cmd == "craft" {
                    0
                } else {
                    list.len().min(quota(cmd))
                }
            })
            .sum::<usize>();
        let slots = |cmd: &str| {
            if cmd == "craft" {
                quota("craft").max(K.saturating_sub(used))
            } else {
                quota(cmd)
            }
        };
        let mut out = Vec::new();
        for (cmd, list) in parts {
            out.extend(list.into_iter().take(slots(cmd)));
        }
        out.push(Cand {
            cmd: "wait",
            args: js::obj(vec![("ticks", js::int(WAIT_TICKS))]),
            item: 0,
            ent: 0,
            feat: self.feat(bot, None, 0.0, false),
        });
        out.truncate(K);
        out
    }

    /// `ironSink(id)`: a craft that burns iron without a progress entry (only iron_pickaxe and iron_sword are offered).
    fn iron_sink(reg: &Registry, id: u32) -> bool {
        let Some(name) = reg.item(id).map(|i| i.name.as_str()) else {
            return false;
        };
        if IRON_PAID.contains(&name) {
            return false;
        }
        reg.recipes_for(id).iter().any(|r| {
            let cells: Vec<i32> = match &r.shape {
                crate::data::RecipeShape::Shaped { cells, .. } => cells.clone(),
                crate::data::RecipeShape::Shapeless(v) => v.clone(),
            };
            cells.iter().any(|&i| {
                u32::try_from(i)
                    .ok()
                    .and_then(|i| reg.item(i))
                    .is_some_and(|it| IRON_FAMILY.contains(&it.name.as_str()))
            })
        })
    }

    /// `needsTable(name)`: no 2x2 recipe for it can be made from the inventory now.
    pub fn needs_table(&self, bot: &Bot, name: &str) -> bool {
        match bot.kit.reg.item_id(name) {
            Some(id) => bot.inv.recipes_for(id as i32, 1, false).is_empty(),
            None => false,
        }
    }

    /// `craftable(table)`: names of items craftable from the inventory now (with a reachable table, the 3x3 recipes too); results not held
    /// first, then `localeCompare` order.
    pub fn craftable(&self, bot: &Bot, table: bool) -> Vec<String> {
        let reg = &bot.kit.reg;
        let mut ids: Vec<u32> = reg.recipes().map(|(id, _)| id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut out: Vec<String> = Vec::new();
        for id in ids {
            if !bot.inv.recipes_for(id as i32, 1, table).is_empty()
                && !SkillSpace::iron_sink(reg, id)
            {
                if let Some(it) = reg.item(id) {
                    out.push(it.name.clone());
                }
            }
        }
        let held: Vec<String> = bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i.name.to_string())
            .collect();
        let h = |n: &str| held.iter().any(|x| x == n) as i32;
        out.sort_by(|a, b| h(a).cmp(&h(b)).then_with(|| js::locale_cmp(a, b)));
        out
    }
}

/// skill_space.js `minable(x, y, z)`: the mine command's own goal holds at some reachable node near the bot (within reach and an aim point
/// visible from that node's eye), never from the cell right above the block.
fn minable(w: &mut Wv, near_nodes: &[[i32; 3]], reach: bool, c: [i32; 3]) -> bool {
    if !reach {
        return true;
    }
    let [x, y, z] = c;
    let mut g = ReachGoal {
        cell: c,
        reach: crate::skills::geometry::BLOCK_REACH - 0.4,
        face: None,
        ok: Box::new(move |q: [i32; 3]| !(q[0] == x && q[2] == z && q[1] == y + 1)),
    };
    near_nodes.iter().any(|&[a, b, cc]| {
        aipcore::jsmath::hypot([
            f64::from(a) + 0.5 - f64::from(x) - 0.5,
            f64::from(b) + EYE - f64::from(y) - 0.5,
            f64::from(cc) + 0.5 - f64::from(z) - 0.5,
        ]) <= 5.0
            && g.is_goal(w, [a, b, cc])
    })
}

/// run_skill_env.js `describe(bot, c)`: what a candidate is about, in words (the live board; never sent to the policy).
pub fn describe(bot: &Bot, c: &Cand) -> String {
    let a = &c.args;
    let rules = Rules::default();
    let mut w = Wv::of(bot, &rules);
    let reg = &bot.kit.reg;
    let num = |k: &str| a.get(k).num().map_or("undefined".to_string(), js::number);
    let at = |w: &mut Wv, x: f64, y: f64, z: f64| -> String {
        w.sid(x.floor() as i32, y.floor() as i32, z.floor() as i32)
            .map_or("?".into(), |s| state_name(reg, s).to_string())
    };
    let p = bot.act.body.entity.pos;
    let d =
        |x: f64, y: f64, z: f64| js::number(aipcore::jsmath::round(dist([x + 0.5, y, z + 0.5], p)));
    let (x, y, z) = (
        a.get("x").num().unwrap_or(f64::NAN),
        a.get("y").num().unwrap_or(f64::NAN),
        a.get("z").num().unwrap_or(f64::NAN),
    );
    let ent = |id: f64| -> String {
        let st = &bot.session.state;
        match st.entity(id as i32) {
            Some(e) => match (
                e.name(reg),
                e.dropped_item(reg)
                    .and_then(|s| Item::from_wire(s, &bot.inv.items)),
            ) {
                (Some("item"), Some(it)) => format!("item {}", it.name),
                (n, _) => n.map_or("undefined".into(), str::to_string),
            },
            None => format!("#{}", js::number(id)),
        }
    };
    match c.cmd {
        "move_to" => format!("({} {} {}) {} m", num("x"), num("y"), num("z"), d(x, y, z)),
        "mine" | "activate" => format!(
            "{} ({} {} {}) {} m",
            at(&mut w, x, y, z),
            num("x"),
            num("y"),
            num("z"),
            d(x, y, z)
        ),
        "attack" | "pickup" => ent(a.get("entity").num().unwrap_or(f64::NAN)),
        "place" => format!(
            "{} ({} {} {})",
            a.get("item").str().unwrap_or("undefined"),
            num("x"),
            num("y"),
            num("z")
        ),
        "wait" => format!("{} ticks", num("ticks")),
        "tunnel" => {
            let dy = a.get("dy").num().unwrap_or(0.0);
            format!(
                "{} {}",
                a.get("dir").str().unwrap_or("undefined"),
                if dy < 0.0 {
                    "down"
                } else if dy > 0.0 {
                    "up"
                } else {
                    "level"
                }
            )
        }
        _ => match a.get("item").str() {
            Some(it) if !it.is_empty() => match a.get("count").num() {
                Some(n) if n != 0.0 => format!("{it} x{}", js::number(n)),
                _ => it.to_string(),
            },
            _ => String::new(),
        },
    }
}

/// The candidate a policy's `candidate` value selects (`space.cands[act.action && act.action.candidate]`: a number or a canonical index
/// string indexes the array; anything else is no candidate).
pub fn select<'a>(cands: &'a [Cand], action: &Json) -> Option<&'a Cand> {
    // `0 && x` is 0: an action that is the number 0 selects the first candidate
    if matches!(action, Json::Num(x) if *x == 0.0) {
        return cands.first();
    }
    let v = action.get("candidate");
    let i = match v {
        Json::Num(x) if x.fract() == 0.0 && *x >= 0.0 => Some(*x as usize),
        Json::Str(s)
            if !s.is_empty()
                && s.bytes().all(|c| c.is_ascii_digit())
                && (s == "0" || !s.starts_with('0')) =>
        {
            s.parse::<usize>().ok()
        }
        _ => None,
    };
    i.and_then(|i| cands.get(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_lists() {
        assert_eq!(GRID_N, 405);
        assert_eq!(reason_list().len(), 19);
        assert_eq!(reason_list()[0], "ok");
        assert!(placeable("oak_planks") && placeable("red_bed") && !placeable("diamond"));
        assert_eq!(armor_dest("iron_chestplate"), Some("chest"));
        assert!(activatable("oak_door") && !activatable("chest") && !activatable("crafting_table"));
        // skills_v1 action spec: one select over K candidates; hash equals DPOD ActionSpec.spec_hash() (tests/test_rl_v2_pure.js)
        assert_eq!(
            action_spec().hash(),
            "18d6d5c401a4c695c1f6b4229c2dec4da1413917680db86934d170ef5fde87ed"
        );
    }
}
