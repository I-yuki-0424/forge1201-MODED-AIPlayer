//! src/rl/controls.js: applies one action of the control-level space to the bot, tick by tick. Everything advances per physics tick; digging
//! is counted in ticks here (not mineflayer's wall-clock dig timer). `use` on a block face is mineflayer's `placeBlock` (look at the face
//! centre, swing, block_place, then wait for the server's block update at the destination, at most 5 s), during which `use` is ignored.

use super::observation::{block_at_cursor, entity_at_cursor, CursorBlock};
use super::spec::{self, Spec};
use crate::act::conv::delta_yaw;
use crate::act::Key;
use crate::bot::Bot;
use crate::proto::json::Json;
use crate::proto::v767::{play_c, play_s, types};
use crate::skills::options::Rules;
use crate::skills::world::Wv;

const DIG_REACH: f64 = 4.5;
const ATTACK_REACH: f64 = 3.0;
const ATTACK_COOLDOWN_TICKS: i32 = 10;
const MOVE_KEYS: [(&str, Key); 7] = [
    ("forward", Key::Forward),
    ("back", Key::Back),
    ("left", Key::Left),
    ("right", Key::Right),
    ("jump", Key::Jump),
    ("sprint", Key::Sprint),
    ("sneak", Key::Sneak),
];
/// controls.js FACE_VEC
fn face_vec(face: i32) -> Option<[i32; 3]> {
    Some(match face {
        0 => [0, -1, 0],
        1 => [0, 1, 0],
        2 => [0, 0, -1],
        3 => [0, 0, 1],
        4 => [-1, 0, 0],
        5 => [1, 0, 0],
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Dig {
    cell: [i32; 3],
    face: i32,
    ticks: i64,
}

/// mineflayer's `placeBlock` in flight.
#[derive(Clone, Debug)]
struct Placing {
    reference: [i32; 3],
    dest: [i32; 3],
    face: [i32; 3],
    cursor: [f64; 3],
    snap: crate::act::body::LastSent,
    look_done: bool,
    sent: bool,
    acked: bool,
    /// the block type at the destination before the latest update (None: not loaded)
    cur_type: Option<u32>,
    deadline: f64,
}

pub struct Controls {
    pub spec: Spec,
    schedule: Vec<Vec<(String, bool)>>,
    dig: Option<Dig>,
    placing: Option<Placing>,
    cooldown: i32,
    activated: bool,
}

fn block_type(bot: &Bot, cell: [i32; 3]) -> Option<u32> {
    let rules = Rules::default();
    let mut w = Wv::of(bot, &rules);
    w.sid(cell[0], cell[1], cell[2])
        .and_then(|s| bot.kit.reg.block_of_state(s))
        .map(|b| b.id)
}

fn dig_packet(status: i32, cell: [i32; 3], face: i32) -> play_s::Packet {
    play_s::Packet::BlockDig(play_s::BlockDig {
        status,
        location: types::Position {
            x: cell[0],
            y: cell[1],
            z: cell[2],
        },
        face: face as i8,
        // controls.js writes no sequence: minecraft-protocol serializes it as 0
        sequence: 0,
    })
}

impl Controls {
    pub fn new(spec: Spec) -> Controls {
        Controls {
            spec,
            schedule: Vec::new(),
            dig: None,
            placing: None,
            cooldown: 0,
            activated: false,
        }
    }

    /// Tick 0 of a step: look, hotbar and the first key state (`validate` first: its error is the JS throw).
    pub fn begin(&mut self, bot: &mut Bot, action: &Json) -> Result<(), String> {
        spec::validate(&self.spec, action)?;
        self.schedule = spec::key_schedule(&self.spec, action);
        if action.has("yaw_delta_deg") || action.has("pitch_delta_deg") {
            // F3-screen signs: yaw_delta_deg > 0 turns right, pitch_delta_deg > 0 looks down (mineflayer's are the opposite)
            let pi = std::f64::consts::PI;
            let dy = (action.get("yaw_delta_deg").num().unwrap_or(0.0) * pi) / 180.0;
            let dp = (action.get("pitch_delta_deg").num().unwrap_or(0.0) * pi) / 180.0;
            let e = bot.act.body.entity;
            let pitch =
                aipcore::jsmath::max(-pi / 2.0, aipcore::jsmath::min(pi / 2.0, e.pitch - dp));
            if dy != 0.0 || dp != 0.0 {
                bot.look(e.yaw - dy, pitch, true);
            }
        }
        if let Some(h) = action.get("hotbar").num() {
            if h > 0.0 {
                bot.select((h - 1.0) as i64);
            }
        }
        self.tick(bot, 0);
        Ok(())
    }

    /// The keys of tick `t` of the current step, set before the physics tick `t` runs.
    pub fn tick(&mut self, bot: &mut Bot, t: usize) {
        let Some(keys) = self.schedule.get(t).cloned() else {
            return;
        };
        let get = |k: &str| keys.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
        for (name, key) in MOVE_KEYS {
            if let Some(v) = get(name) {
                bot.set_control(key, v);
            }
        }
        if let Some(v) = get("attack") {
            self.attack(bot, v);
        }
        if let Some(v) = get("use") {
            self.use_key(bot, v);
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
        }
    }

    /// All keys up and digging cancelled (at reset and when the run ends).
    pub fn release(&mut self, bot: &mut Bot) {
        for (_, k) in MOVE_KEYS {
            bot.set_control(k, false);
        }
        self.cancel_dig(bot);
        if self.activated {
            bot.deactivate_item();
            self.activated = false;
        }
    }

    fn cancel_dig(&mut self, bot: &mut Bot) {
        if let Some(d) = self.dig.take() {
            bot.out.push(dig_packet(1, d.cell, 0));
        }
    }

    fn cursor(bot: &Bot, max: f64) -> Option<CursorBlock> {
        let rules = Rules::default();
        let mut w = Wv::of(bot, &rules);
        block_at_cursor(bot, &mut w, max)
    }

    fn attack(&mut self, bot: &mut Bot, down: bool) {
        if !down {
            return self.cancel_dig(bot);
        }
        let block = Controls::cursor(bot, DIG_REACH);
        let same = matches!((&self.dig, &block), (Some(d), Some(b)) if b.cell == d.cell);
        if self.dig.is_some() && !same {
            self.cancel_dig(bot);
        }
        if let Some(d) = self.dig.as_mut() {
            bot.swing_arm();
            d.ticks -= 1;
            if d.ticks <= 0 {
                self.finish_dig(bot);
            }
            return;
        }
        if let Some(b) = block {
            let reg = &bot.kit.reg;
            let diggable = reg.block_of_state(b.state).is_some_and(|d| d.diggable);
            let p = bot.act.body.entity.pos;
            let c = [
                f64::from(b.cell[0]) + 0.5,
                f64::from(b.cell[1]) + 0.5,
                f64::from(b.cell[2]) + 0.5,
            ];
            let can = diggable && super::observation::dist(c, [p[0], p[1] + 1.65, p[2]]) <= 5.1;
            if can {
                let Some(ms) = bot.dig_time(b.cell).filter(|m| m.is_finite()) else {
                    return;
                };
                bot.out.push(dig_packet(0, b.cell, b.face));
                bot.swing_arm();
                let d = Dig {
                    cell: b.cell,
                    face: b.face,
                    ticks: ((ms / 50.0).ceil() as i64).max(1),
                };
                self.dig = Some(d);
                if d.ticks <= 1 {
                    self.finish_dig(bot);
                }
                return;
            }
        }
        let far = block.is_none_or(|b| {
            super::observation::dist(bot.act.body.entity.pos, b.intersect) > ATTACK_REACH
        });
        let ent = if far {
            let rules = Rules::default();
            let mut w = Wv::of(bot, &rules);
            entity_at_cursor(bot, &mut w, ATTACK_REACH)
        } else {
            None
        };
        if let Some(e) = ent {
            if self.cooldown == 0 {
                bot.attack(e);
                self.cooldown = ATTACK_COOLDOWN_TICKS;
            }
        }
    }

    fn finish_dig(&mut self, bot: &mut Bot) {
        if let Some(d) = self.dig.take() {
            bot.out.push(dig_packet(2, d.cell, d.face));
            // bot._updateBlockState(block.position, 0)
            bot.act.predict(d.cell, 0);
        }
    }

    fn use_key(&mut self, bot: &mut Bot, down: bool) {
        if !down {
            if self.activated {
                bot.deactivate_item();
                self.activated = false;
            }
            return;
        }
        if self.activated || self.placing.is_some() {
            return;
        }
        let held = bot
            .inv
            .quick_bar
            .and_then(|q| bot.inv.inventory.slot(36 + i64::from(q)))
            .map(|i| i.name.to_string());
        let Some(held) = held else { return };
        let block = Controls::cursor(bot, DIG_REACH);
        match block.and_then(|b| face_vec(b.face).map(|f| (b, f))) {
            Some((b, f)) if bot.kit.reg.block_id(&held).is_some() => self.place(bot, b.cell, f),
            _ => {
                bot.activate_item();
                self.activated = true;
            }
        }
    }

    /// mineflayer `placeBlock(referenceBlock, faceVector)`: the look now (not forced), the rest once it was sent ([`Controls::poll`]).
    fn place(&mut self, bot: &mut Bot, reference: [i32; 3], face: [i32; 3]) {
        let cursor = [
            0.5 + f64::from(face[0]) * 0.5,
            0.5 + f64::from(face[1]) * 0.5,
            0.5 + f64::from(face[2]) * 0.5,
        ];
        let dest = [
            reference[0] + face[0],
            reference[1] + face[1],
            reference[2] + face[2],
        ];
        let body = &bot.act.body;
        let p = body.entity.pos;
        let target = [
            f64::from(reference[0]) + cursor[0],
            f64::from(reference[1]) + cursor[1],
            f64::from(reference[2]) + cursor[2],
        ];
        let d = [
            target[0] - p[0],
            target[1] - (p[1] + body.eye_height),
            target[2] - p[2],
        ];
        let yaw = crate::act::jsmath::atan2(-d[0], -d[2]);
        let pitch = crate::act::jsmath::atan2(d[1], (d[0] * d[0] + d[2] * d[2]).sqrt());
        let snap = *bot.act.body.last_sent();
        let changed = bot.look(yaw, pitch, false);
        self.placing = Some(Placing {
            reference,
            dest,
            face,
            cursor,
            snap,
            look_done: !changed,
            sent: false,
            acked: false,
            cur_type: block_type(bot, dest),
            deadline: f64::INFINITY,
        });
        self.poll(bot);
    }

    /// Runs the place in flight on (after every pass): the swing and block_place once the look was sent, the 5 s timeout.
    pub fn poll(&mut self, bot: &mut Bot) {
        let Some(pl) = self.placing.as_mut() else {
            return;
        };
        if !pl.look_done {
            let b = &bot.act.body;
            let sent = b.last_sent_look().0.unwrap_or(0.0);
            if *b.last_sent() != pl.snap && delta_yaw(b.entity.yaw, sent).abs() < 0.001 {
                pl.look_done = true;
            } else {
                return;
            }
        }
        if !pl.sent {
            pl.sent = true;
            pl.deadline = bot.act.at.wall + 5000.0;
            bot.swing_arm();
            let dir = match pl.face {
                [_, y, _] if y < 0 => 0,
                [_, y, _] if y > 0 => 1,
                [_, _, z] if z < 0 => 2,
                [_, _, z] if z > 0 => 3,
                [x, _, _] if x < 0 => 4,
                _ => 5,
            };
            bot.out.push(play_s::Packet::BlockPlace(play_s::BlockPlace {
                hand: 0,
                location: types::Position {
                    x: pl.reference[0],
                    y: pl.reference[1],
                    z: pl.reference[2],
                },
                direction: dir,
                cursor_x: pl.cursor[0] as f32,
                cursor_y: pl.cursor[1] as f32,
                cursor_z: pl.cursor[2] as f32,
                inside_block: false,
                sequence: 0,
            }));
            return;
        }
        if bot.act.at.wall > pl.deadline {
            self.placing = None;
        }
    }

    /// A block update the server sent (in record order): settles the place in flight as mineflayer's checkCondition does.
    pub fn block_update(&mut self, bot: &Bot, cell: [i32; 3]) {
        let Some(pl) = self.placing.as_mut() else {
            return;
        };
        if !pl.sent {
            return;
        }
        if cell == pl.reference {
            pl.acked = true;
        }
        if cell == pl.dest {
            let new = block_type(bot, cell);
            let settled = pl.cur_type.is_none() || new.is_none() || pl.cur_type != new || pl.acked;
            pl.cur_type = new;
            if settled {
                self.placing = None;
            }
        }
    }

    /// The cells a world packet updated (block_change, multi_block_change), for [`Controls::block_update`].
    pub fn updated_cells(p: &play_c::Packet) -> Vec<[i32; 3]> {
        match p {
            play_c::Packet::BlockChange(b) => vec![[b.location.x, b.location.y, b.location.z]],
            play_c::Packet::MultiBlockChange(m) => {
                let c = &m.chunk_coordinates;
                m.records
                    .iter()
                    .map(|&r| {
                        let r = i64::from(r);
                        [
                            c.x * 16 + ((r >> 8) & 15) as i32,
                            c.y * 16 + (r & 15) as i32,
                            c.z * 16 + ((r >> 4) & 15) as i32,
                        ]
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}
