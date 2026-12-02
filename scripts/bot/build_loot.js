'use strict';
// minecraft-data 1.21.1 `blockLoot` as the compact table rust/aipbot/src/build/recover.rs includes (src/build/recover.js reads it through bot.registry.blockLoot;
// data::Registry already holds each block's harvestTools and drops). One line per loot entry, in minecraft-data's key order:
//   block item,dropChance,silkTouch,noSilkTouch;item,...      (dropChance empty when absent, the flags 1 when truthy)
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/build_loot.js
const fs = require('fs');
const path = require('path');
const md = require('minecraft-data')('1.21.1');
const OUT = path.resolve(__dirname, '..', '..', 'rust/aipbot/src/build/loot.txt');
const lines = ['# minecraft-data ' + require('minecraft-data/package.json').version + ' pc 1.21.1 blockLoot (scripts/bot/build_loot.js): block item,dropChance,silkTouch,noSilkTouch;...'];
for (const [block, e] of Object.entries(md.blockLoot)) {
    const drops = (e.drops || []).map((d) => {
        for (const s of [block, String(d.item)]) if (/[ ,;\n]/.test(s)) throw new Error(`a name the table cannot hold: ${s}`);
        return [d.item, d.dropChance === undefined ? '' : String(d.dropChance), d.silkTouch ? 1 : 0, d.noSilkTouch ? 1 : 0].join(',');
    });
    lines.push(`${block} ${drops.join(';')}`);
}
fs.writeFileSync(OUT, lines.join('\n') + '\n');
console.log(`${OUT}: ${lines.length - 1} blocks`);
