//! src/experts/move3/view.js: the world as the policy knows it. The bot's world view (skills::world `kindAt`) turned into the simulator's
//! cell codes, with the temporary-block registry telling the bot's own movement blocks (OWN: may be taken away) from other bots' (OTHER:
//! never stood on, never broken) and from blocks that stay (ROCK). Cells are cached for one decision.

use super::rules::View;
use super::spec::*;
use crate::nav::env::{Env, TempList};
use crate::skills::options::{dim_of, is_box, MineBox};
use crate::skills::world::{Wv, K};
use std::collections::HashMap;
use std::sync::Arc;

/// view.js OWN_KINDS: movement blocks (the placer takes them away again)
pub fn own_kind(k: &str) -> bool {
    matches!(k, "pillar" | "scaffold" | "bridge" | "reflex")
}
/// view.js NEVER
pub fn never(n: &str) -> bool {
    matches!(
        n,
        "bedrock"
            | "barrier"
            | "end_portal_frame"
            | "end_portal"
            | "nether_portal"
            | "end_gateway"
            | "command_block"
            | "structure_block"
            | "jigsaw"
            | "reinforced_deepslate"
    )
}

/// One decision's view (view.js `makeView(env)`): what it knows of the bot and the cells it read; [`MView::live`] reads the world.
pub struct MView {
    pub bots: Vec<[i32; 3]>,
    pub within: Option<MineBox>,
    cache: HashMap<(i32, i32, i32), u8>,
    temps: Option<Arc<dyn TempList>>,
    dim: String,
    me: Option<String>,
    /// `env.bot` is set (fixtures are asked only then)
    has_bot: bool,
}

/// An [`MView`] reading the bot's world through one `Wv` (held for one synchronous piece of the decision).
pub struct Live<'s, 'w, 'a> {
    pub v: &'s mut MView,
    pub w: &'w mut Wv<'a>,
}

impl MView {
    pub fn of(env: &dyn Env) -> MView {
        let (me, dim) = {
            let b = env.io().bot();
            (
                b.session.state.username.clone(),
                dim_of(b.session.state.game.dimension.as_deref()),
            )
        };
        let bots = env
            .spots()
            .into_iter()
            .filter(|s| s.name != me)
            .map(|s| {
                [
                    s.pos[0].floor() as i32,
                    s.pos[1].floor() as i32,
                    s.pos[2].floor() as i32,
                ]
            })
            .collect();
        MView {
            bots,
            within: env.within(),
            cache: HashMap::new(),
            temps: env.temps(),
            dim,
            me: Some(me),
            has_bot: true,
        }
    }

    /// A view without a bot (tests): no registry, no fixtures.
    pub fn bare(bots: Vec<[i32; 3]>, within: Option<MineBox>) -> MView {
        MView {
            bots,
            within,
            cache: HashMap::new(),
            temps: None,
            dim: "overworld".into(),
            me: None,
            has_bot: false,
        }
    }

    pub fn live<'s, 'w, 'a>(&'s mut self, w: &'w mut Wv<'a>) -> Live<'s, 'w, 'a> {
        Live { v: self, w }
    }

    fn raw(&self, w: &mut Wv, x: i32, y: i32, z: i32) -> u8 {
        match w.kind_at(x, y, z) {
            K::Air | K::Climb => AIR,
            K::Water | K::Liquid => WATER,
            K::Danger => LAVA,
            K::Partial => PART,
            K::Solid => {
                if let Some(rec) = self
                    .temps
                    .as_ref()
                    .and_then(|t| t.get(&self.dim, [x, y, z]))
                {
                    let mine = rec.by.is_some() && rec.by == self.me;
                    return if mine && own_kind(&rec.kind) {
                        OWN
                    } else if rec.by.as_deref().is_some_and(|b| !b.is_empty())
                        && rec.by != self.me
                        && own_kind(&rec.kind)
                    {
                        OTHER
                    } else {
                        ROCK
                    };
                }
                let n = w.name_at(x, y, z).unwrap_or("");
                let n = n.strip_prefix("minecraft:").unwrap_or(n);
                if never(n) || (self.has_bot && is_box(n)) {
                    ROCK
                } else {
                    SOLID
                }
            }
            K::Unknown => ROCK,
        }
    }
}

impl View for Live<'_, '_, '_> {
    fn code(&mut self, x: i32, y: i32, z: i32) -> u8 {
        if let Some(c) = self.v.cache.get(&(x, y, z)) {
            return *c;
        }
        let c = self.v.raw(self.w, x, y, z);
        self.v.cache.insert((x, y, z), c);
        c
    }
    fn in_box(&self, x: i32, y: i32, z: i32) -> bool {
        self.v.within.is_some_and(|b| {
            x >= b.x0 && x <= b.x1 && z >= b.z0 && z <= b.z1 && y <= b.top && y >= b.bottom
        })
    }
    fn bots(&self) -> &[[i32; 3]] {
        &self.v.bots
    }
}
