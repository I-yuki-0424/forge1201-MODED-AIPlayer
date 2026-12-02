//! The job's view of a bot of the crew ([`JobBot`]): world.js `seen`, move.js `feet` and `View` (with the bot's mover rules), place.js
//! `botWorld` / `ways` / `clickable`, recover.js `getBack` (the crew's through the pool's members and their snapshots), survey.js `survey`.
//! It borrows the bot the drive holds (the job is locked by the caller: everything it needs of the crew is copied in before).

use super::bot as B;
use super::hooks::{crew_mask, Bw, Mk};
use super::{lk, Crew};
use crate::bot::Bot;
use crate::build::facts::{BotFacts, CrewRules, JobFacts, MoverFacts};
use crate::build::job::{JobBot, OBlock, Over, Stance, StanceView, SurveyOut, VKind};
use crate::build::ledger::Cell;
use crate::build::mover::bot_world;
use crate::build::mover::plan::{Kinds, LavaCache, MView, ViewMemo};
use crate::build::place::{self, Blk};
use crate::build::recover::Back;
use crate::build::state::St;
use crate::build::target::Target;
use crate::build::task::{RegSeen, Task};
use crate::skills::planner::table_rc;
use aipcore::crew::Kind as CK;
use aipcore::world::NoRules;
use std::collections::{HashMap, HashSet};

/// One bot as a claim, a survey or a report of the job reads it.
pub struct DBot<'a> {
    pub bot: &'a Bot,
    pub name: &'a str,
    pub crew: &'a Crew,
    /// `job.bots`' names (crewAt), copied before the job was borrowed
    pub members: Vec<String>,
    /// the pool's members in join order (None: no pool), copied before the job was locked
    pub pool_names: Option<Vec<String>>,
    pub mover: &'a MoverFacts,
    pub mine: &'a HashSet<Cell>,
    /// the log of a survey that threw (JS: the throw left the drive)
    pub errors: Vec<String>,
}

fn over_map(over: &Over) -> HashMap<(i32, i32, i32), Option<Blk>> {
    over.iter()
        .map(|(c, b)| {
            (
                *c,
                Some(place::Block::new(
                    &b.name,
                    b.props.clone(),
                    b.shapes.clone(),
                )),
            )
        })
        .collect()
}

impl<'a> DBot<'a> {
    fn world(&self, over: &Over) -> place::BotWorld<'a, Bw<'a>> {
        place::BotWorld::with_over(Bw(bot_world(self.bot)), &self.bot.kit.reg, over_map(over))
    }
}

impl<'a> JobBot for DBot<'a> {
    type Way = place::Way;
    type Click = place::Clickable;
    fn username(&self) -> String {
        self.name.to_string()
    }
    fn seen(&mut self, x: i32, y: i32, z: i32) -> Option<St> {
        B::seen(self.bot, (x, y, z))
    }
    fn feet(&mut self) -> Cell {
        B::feet(self.bot)
    }
    fn block(&mut self, over: &Over, x: i32, y: i32, z: i32) -> Option<OBlock> {
        if let Some(b) = over.get(&(x, y, z)) {
            return Some(b.clone());
        }
        let s = bot_world(self.bot).state(x, y, z)?;
        let b = place::block_of_state(&self.bot.kit.reg, s);
        Some(OBlock {
            name: b.name.clone(),
            props: b.props.clone(),
            shapes: b.shapes.clone(),
        })
    }
    fn way(
        &mut self,
        over: &Over,
        tk: &Task,
        want: &St,
        item: &str,
        f: Stance,
        no_under: bool,
    ) -> Option<place::Way> {
        let w = self.world(over);
        let o = place::WaysOpts {
            max: 1,
            no_under,
            ..place::WaysOpts::default()
        };
        let st = place::Station {
            x: f.x,
            y: f.y,
            z: f.z,
            lean: f.lean,
        };
        place::ways(&w, tk.cell(), want, item, &[st], &o)
            .into_iter()
            .next()
    }
    fn clickable(
        &mut self,
        over: &Over,
        at: Cell,
        f: Stance,
        up_only: bool,
    ) -> Option<place::Clickable> {
        let w = self.world(over);
        let faces: &[&'static str] = &["up"];
        place::clickable(
            &w,
            [at.0, at.1, at.2],
            [f.x, f.y, f.z],
            place::REACH,
            up_only.then_some(faces),
        )
    }
    fn get_back(&mut self, block: &str, item: &str) -> Result<(), String> {
        let items: Vec<crate::client::inv::Item> = self
            .bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i.clone())
            .collect();
        match self
            .crew
            .recover
            .get_back(&self.bot.kit.reg, &items, block, item)
        {
            Back::Ok(_) => Ok(()),
            Back::No(w) => Err(w),
        }
    }
    fn crew_get_back(&mut self, block: &str, item: &str) -> Vec<String> {
        let names = match &self.pool_names {
            Some(n) => n.clone(),
            None => vec![self.name.to_string()],
        };
        let mut out = Vec::new();
        for n in names {
            let ok = if n == self.name {
                B::has_entity(self.bot) && self.get_back(block, item).is_ok()
            } else {
                let snaps = lk(&self.crew.snaps);
                snaps.get(&n).is_some_and(|s| {
                    s.entity
                        && matches!(
                            self.crew
                                .recover
                                .get_back(&self.bot.kit.reg, &s.items, block, item),
                            Back::Ok(_)
                        )
                })
            };
            if ok {
                out.push(n);
            }
        }
        out
    }
    fn survey(&mut self, t: &Target) -> SurveyOut {
        let mut seen = RegSeen {
            world: Bw(bot_world(self.bot)),
            reg: &self.bot.kit.reg,
        };
        let mut lit = HashSet::new();
        match crate::build::survey::survey(t, &mut seen, &mut lit) {
            Ok(s) => SurveyOut {
                tasks: s.tasks,
                unknown: s.unknown,
                right: s.right,
                dynamic: s.dynamic,
                have: s.have,
                phased: s.phased,
                kept: s.kept,
            },
            Err(e) => {
                self.errors.push(e);
                SurveyOut::default()
            }
        }
    }
    fn view<'b>(&'b mut self, f: &'b JobFacts) -> Box<dyn StanceView + 'b> {
        let members = self.members.clone();
        let crew = B::crew_at(self.bot, &|n| members.iter().any(|m| m == n));
        Box::new(SView {
            bot: self.bot,
            f,
            name: self.name,
            crew,
            items: B::items(self.bot),
            pack: crate::build::mover::pack_of(self.bot),
            mover: self.mover,
            mine: self.mine,
            lava: LavaCache::default(),
            memo: ViewMemo::default(),
            now: self.bot.act.at.wall,
        })
    }
}

/// The claim's View: one memo for the whole claim.
pub struct SView<'b> {
    bot: &'b Bot,
    f: &'b JobFacts,
    name: &'b str,
    crew: Vec<[f64; 3]>,
    items: Vec<(String, f64)>,
    pack: Vec<(String, i32)>,
    mover: &'b MoverFacts,
    mine: &'b HashSet<Cell>,
    lava: LavaCache,
    memo: ViewMemo,
    now: f64,
}
impl SView<'_> {
    fn with<T>(&mut self, g: impl FnOnce(&mut MView<'_>) -> T) -> T {
        let bot = self.bot;
        let w = Bw(bot_world(bot));
        let mut r = CrewRules::new(
            self.f,
            BotFacts {
                name: self.name,
                pos: B::pos(bot),
                crew: &self.crew,
                items: &self.items,
                mine: self.mine,
                now: self.now,
            },
            self.mover,
            &bot.kit.reg,
            w,
            NoRules,
        );
        let mk = Mk(bot);
        let t = table_rc(bot);
        let mask = crew_mask();
        let mut k = Kinds {
            job: &mut r,
            mk: &mk,
            reg: &bot.kit.reg,
            t: t.clone(),
            mask,
            tools: &self.pack,
            lava: &mut self.lava,
            now: self.now,
            goal: None,
        };
        let mut v = MView::new(&mut k, &mk, &bot.kit.reg, t, mask, &mut self.memo);
        g(&mut v)
    }
}
impl StanceView for SView<'_> {
    fn kind(&mut self, x: i32, y: i32, z: i32) -> VKind {
        match self.with(|v| v.kind(x, y, z)) {
            CK::Free => VKind::Free,
            CK::Solid => VKind::Solid,
            CK::Avoid => VKind::Avoid,
            CK::Water => VKind::Water,
            CK::Unknown | CK::Other => VKind::Unknown,
        }
    }
    fn stands(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.stands(x, y, z))
    }
    fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.placeable(x, y, z))
    }
    fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.near_lava(x, y, z))
    }
    fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.diggable(x, y, z))
    }
    fn raw_name(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        self.with(|v| v.name(x, y, z))
    }
}
