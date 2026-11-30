'use strict';
// Shared constants of the packet front end (scripts/sim/front.js): the version, the clock speed, the registry of the version.
const path = require('path');

const ROOT = path.join(__dirname, '..', '..', '..');
const VERSION = process.env.MC_VERSION && /^\d+\.\d+/.test(process.env.MC_VERSION) ? process.env.MC_VERSION : '1.21.1';
const SPEED = Math.max(1, Math.min(50, Number(process.env.SIM_SPEED || 20)));
const registry = require('prismarine-registry')(VERSION);
const Chunk = require('prismarine-chunk')(registry);
const Block = require('prismarine-block')(registry);
const Item = require('prismarine-item')(registry);
const Vec3 = require('vec3');
const stats = { packetsIn: 0, packetsOut: 0, digs: 0, places: 0, refused: 0, rcon: 0 };
const key = (cx, cz) => `${cx},${cz}`;
const nameOf = (s) => (registry.blocksByStateId[s] ? registry.blocksByStateId[s].name : 'air');

module.exports = { ROOT, VERSION, SPEED, registry, Chunk, Block, Item, Vec3, stats, key, nameOf };
