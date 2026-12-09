//! Sounds the server plays for the clients (unit h-sound, docs/proposed/sim-real/unit-h-sound.md): ServerLevel.playSeededSound -> PlayerList.broadcast.
//! A built-in sound goes on the wire as its registry index (sounds.rs; the front end translates the name), so a vanilla client plays the right file.
use super::*;

/// SoundSource.BLOCKS (the ordinal the packet carries).
pub const BLOCKS: i32 = 4;

impl Server {
    /// Level.playSound(except, x, y, z, sound, source, volume, pitch) on the server: ClientboundSoundPacket to every player of this level but `except`
    /// within `volume > 1 ? 16 * volume : 16` blocks (PlayerList.broadcast: squared distance below the squared range). The seed is vanilla's
    /// `threadSafeRandom.nextLong()` (a random no other draw depends on): here a hash of the tick and the position, so a run repeats.
    pub fn play_sound(&mut self, except: Option<usize>, pos: [f64; 3], name: &str, source: i32, volume: f32, pitch: f32) {
        let range = if volume > 1.0 { 16.0 * volume as f64 } else { 16.0 };
        let mut h = (self.s.tick as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for v in pos { h = (h ^ v.to_bits()).wrapping_mul(0xFF51_AFD7_ED55_8CCD); h ^= h >> 32; }
        for pi in 0..self.players.len() {
            if Some(pi) == except { continue; }
            let q = self.players[pi].pos;
            let (dx, dy, dz) = (pos[0] - q[0], pos[1] - q[1], pos[2] - q[2]);
            if dx * dx + dy * dy + dz * dz >= range * range { continue; }
            self.send(pi, "sound_effect", J::o(vec![("sound", J::st(name)), ("soundCategory", J::n(source as f64)), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])),
                ("volume", J::n(volume as f64)), ("pitch", J::n(pitch as f64)), ("seed", J::n((h >> 11) as f64))]));
        }
    }
}
