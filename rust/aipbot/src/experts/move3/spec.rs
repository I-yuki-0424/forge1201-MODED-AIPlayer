//! src/experts/move3/spec.js: the contract with the trainer (rl3/): cell codes, observation layout, actions. Changing a number means retraining.

/// Cell codes (spec.CODE).
pub const AIR: u8 = 0;
pub const SOLID: u8 = 1;
pub const WATER: u8 = 2;
pub const LAVA: u8 = 3;
pub const OWN: u8 = 4;
pub const OTHER: u8 = 5;
pub const ROCK: u8 = 6;
pub const PART: u8 = 7;

/// N E S W as [dx, dz]
pub const DIRS: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];
pub const ACTIONS: [&str; 19] = [
    "walk_n", "walk_e", "walk_s", "walk_w", "bridge_n", "bridge_e", "bridge_s", "bridge_w",
    "dig_n", "dig_e", "dig_s", "dig_w", "pillar", "descend", "dig_up", "dig_down", "unlay", "wait",
    "sidestep",
];
pub const WALK: usize = 0;
pub const BRIDGE: usize = 4;
pub const DIG: usize = 8;
pub const PILLAR: usize = 12;
pub const DESCEND: usize = 13;
pub const DIGUP: usize = 14;
pub const DIGDOWN: usize = 15;
pub const UNLAY: usize = 16;
pub const WAIT: usize = 17;
pub const SIDESTEP: usize = 18;
pub const NA: usize = ACTIONS.len();
pub const PR: [i32; 3] = [4, 3, 4];
pub const PATCH: [usize; 3] = [9, 7, 9];
pub const NCH: usize = 5;
pub const RAY_DIRS: [[i32; 2]; 8] = [
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
];
pub const RAY_LEN: i32 = 12;
pub const NVEC: usize = 48;
pub const HORIZON: f64 = 240.0;
pub const MAX_HP: f64 = 20.0;
pub const PACK_CAP: f64 = 64.0;
pub const MAX_BOTS: usize = 6;
pub const OBS_PATCH: usize = NCH * PATCH[0] * PATCH[1] * PATCH[2];
pub const OBS_VIS: usize = PATCH[0] * PATCH[2];
pub const OBS_DIM: usize = OBS_PATCH + OBS_VIS + NVEC;
