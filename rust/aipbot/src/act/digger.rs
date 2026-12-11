//! mineflayer's `bot.dig` (lib/plugins/digging.js of mineflayer 4.39) as the work layer calls it (`bot.dig(block, true)`: the 'auto' face, a
//! forced look at the block's centre): start packet and swing, a swing every 350 ms and the finish after the dig time, both on the WALL
//! clock (mineflayer's setInterval / setTimeout, which src/transport/time_scale.js does not scale), the finish predicting air in the bot's
//! own world, the early end when the server clears the cell, `stopDigging`. The callers (src/build/move.js, the reflexes, force.js) await it;
//! here [`Digger::poll`] fires the timers and returns how the dig ended.

use super::body::{Body, Out};
use super::inputs::swing_arm;
use crate::proto::v767::{play_s, types};

const SWING_MS: f64 = 350.0;

/// How a dig ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// the finish timer: the finish packet was sent and air predicted at the cell
    Finished,
    /// the server cleared the cell first (no finish packet)
    Cleared,
    /// stopDigging (a new dig, the caller, death): the cancel packet was sent
    Aborted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Active {
    pos: [i32; 3],
    face: i32,
    /// wall ms of the finish timer
    due: f64,
    /// wall ms of the next swing
    swing: f64,
}

/// One bot's digging plugin state.
#[derive(Clone, Debug, Default)]
pub struct Digger {
    active: Option<Active>,
    /// `bot.lastDigTime` (performance.now() of the last finish or stop)
    pub last_dig_time: Option<f64>,
    /// B2 (unit b2mineb, diagnostics): the cell of the last dig that ended with the block gone (finish packet or the server's air)
    pub last_dug: Option<[i32; 3]>,
}

/// mineflayer `bot.lookAt(point, force)`: from the eye at `bot.entity.eyeHeight`.
pub fn look_at(body: &mut Body, point: [f64; 3], force: bool) -> bool {
    let p = body.entity.pos;
    let (dx, dy, dz) = (
        point[0] - p[0],
        point[1] - (p[1] + body.eye_height),
        point[2] - p[2],
    );
    let yaw = super::jsmath::atan2(-dx, -dz);
    let ground = (dx * dx + dz * dz).sqrt();
    let pitch = super::jsmath::atan2(dy, ground);
    body.look(yaw, pitch, force)
}

fn dig_packet(status: i32, pos: [i32; 3], face: i32) -> Out {
    if crate::bot::fall_trace() {
        eprintln!("[fall-trace] dig status {status} at {pos:?} face {face}");
    }
    Out::BlockDig(play_s::BlockDig {
        status,
        location: types::Position {
            x: pos[0],
            y: pos[1],
            z: pos[2],
        },
        face: face as i8,
        sequence: 0,
    })
}

impl Digger {
    pub fn new() -> Digger {
        Digger::default()
    }
    /// `bot.targetDigBlock`
    pub fn target(&self) -> Option<[i32; 3]> {
        self.active.map(|a| a.pos)
    }
    /// The wall time of the next timer (swing or finish), if digging.
    pub fn next_due(&self) -> Option<f64> {
        self.active.map(|a| a.swing.min(a.due))
    }

    /// `bot.dig(block, forceLook)` with the 'auto' face: `wait_ms` is `bot.digTime(block)` (the caller refuses Infinity, as mineflayer
    /// throws). Looks at the block's centre, stops a dig in progress, sends the start, swings, arms the timers at `wall`.
    pub fn start(
        &mut self,
        body: &mut Body,
        pos: [i32; 3],
        wait_ms: f64,
        force_look: bool,
        wall: f64,
        out: &mut Vec<Out>,
    ) -> Option<Done> {
        let face = 1;
        look_at(
            body,
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.5,
                pos[2] as f64 + 0.5,
            ],
            force_look,
        );
        let stopped = self
            .active
            .is_some()
            .then(|| self.stop(wall, out))
            .flatten();
        out.push(dig_packet(0, pos, face));
        self.active = Some(Active {
            pos,
            face,
            due: wall + wait_ms,
            swing: wall + SWING_MS,
        });
        out.push(swing_arm());
        stopped
    }

    /// The timers due at `wall`, in the order node runs them (earlier first; at equal times the swing interval, armed first, goes first).
    /// A finish sends its packet and returns the cell to predict as air (`_updateBlockState(pos, 0)`).
    pub fn poll(&mut self, wall: f64, out: &mut Vec<Out>) -> Option<(Done, [i32; 3])> {
        loop {
            let a = self.active?;
            if a.swing <= a.due && a.swing <= wall {
                out.push(swing_arm());
                self.active = Some(Active {
                    swing: a.swing + SWING_MS,
                    ..a
                });
                continue;
            }
            if a.due <= wall {
                return Some((Done::Finished, self.finish(wall, out)));
            }
            return None;
        }
    }

    /// The finish timer now, whatever the clock (a replay that knows when it fired). Returns the cell to predict as air.
    pub fn finish(&mut self, wall: f64, out: &mut Vec<Out>) -> [i32; 3] {
        match self.active.take() {
            Some(a) => {
                out.push(dig_packet(2, a.pos, a.face));
                self.last_dig_time = Some(wall);
                self.last_dug = Some(a.pos);
                a.pos
            }
            None => [0; 3],
        }
    }

    /// One swing of the interval now (a replay that knows when it fired).
    pub fn swing(&mut self, out: &mut Vec<Out>) {
        if let Some(a) = self.active {
            out.push(swing_arm());
            self.active = Some(Active {
                swing: a.swing + SWING_MS,
                ..a
            });
        }
    }

    /// The bot's world changed at `pos` (mineflayer's `blockUpdate:<pos>`): air (state 0) there ends the dig without a finish packet.
    pub fn block_update(&mut self, pos: [i32; 3], state: u32, wall: f64) -> Option<Done> {
        match self.active {
            Some(a) if a.pos == pos && state == 0 => {
                self.active = None;
                self.last_dig_time = Some(wall);
                self.last_dug = Some(pos);
                Some(Done::Cleared)
            }
            _ => None,
        }
    }

    /// `bot.stopDigging()`: the cancel packet with the dig's face (mineflayer's "odd vanilla cancellation face").
    pub fn stop(&mut self, wall: f64, out: &mut Vec<Out>) -> Option<Done> {
        let a = self.active.take()?;
        out.push(dig_packet(1, a.pos, a.face));
        self.last_dig_time = Some(wall);
        Some(Done::Aborted)
    }
}
