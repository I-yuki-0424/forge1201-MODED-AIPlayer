'use strict';
// Smoke check of the front end's game server (TASK-20261130-085) through a plain mineflayer bot: what the bot code relies on, one check each, graded
// by RCON. Test code; no Minecraft server: run it on the front end with a world (TRACE=<run> or REGIONS=<dir>) and SIM_SPAWN in that world.
//   node --require ./scripts/sim/front.js scripts/sim/front_check.js   (env as scripts/sim/front.js: TRACE|REGIONS, SIM_SPAWN, CAPTURE)
const mineflayer = require('mineflayer');
const Vec3 = require('vec3');
const { once } = require('events');
const { Rcon } = require('../../src/rl/rcon');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const check = (name, ok, detail) => { results.push([name, !!ok]); console.log(`[front_check] ${ok ? 'ok  ' : 'FAIL'} ${name}${detail ? ' ' + JSON.stringify(detail).slice(0, 300) : ''}`); };

(async () => {
    const r = await new Rcon({}).connect();
    const cmd = (c) => r.command(c);
    const bot = mineflayer.createBot({ username: 'Chk', version: '1.21.1' });
    await once(bot, 'spawn');
    await sleep(500);
    const p = bot.entity.position.floored(), X = p.x, Y = p.y, Z = p.z;
    await cmd(`fill ${X - 4} ${Y - 1} ${Z - 4} ${X + 4} ${Y - 1} ${Z + 4} minecraft:stone`);
    await cmd(`fill ${X - 4} ${Y} ${Z - 4} ${X + 4} ${Y + 4} ${Z + 4} minecraft:air`);
    await sleep(300);
    const t0 = bot.time.age;

    // a bed: the respawn point with the message the build code waits for (src/build/drive.js)
    await cmd(`setblock ${X + 2} ${Y} ${Z} minecraft:red_bed[facing=east,part=foot]`); await cmd(`setblock ${X + 3} ${Y} ${Z} minecraft:red_bed[facing=east,part=head]`);
    await sleep(300);
    let said = null; const hear = (m) => { const t = String(m.translate || (m.json && m.json.translate) || ''); if (/set_spawn/.test(t)) said = m.toString(); };
    bot.on('message', hear);
    await bot.activateBlock(bot.blockAt(new Vec3(X + 2, Y, Z)));
    await sleep(500);
    bot.removeListener('message', hear);
    check('bed sets the spawn and says so', said && /: 3$|: \d+$/.test(await cmd('data get entity Chk SpawnX')), { said, spawn: await cmd('data get entity Chk SpawnX') });

    // a chest: opened with a block in hand (nothing placed), withdrawn from, the server's Items after
    await cmd(`setblock ${X} ${Y} ${Z + 2} minecraft:chest[facing=north]`);
    await cmd(`item replace block ${X} ${Y} ${Z + 2} container.3 with minecraft:torch 20`);
    await cmd('give Chk minecraft:pumpkin 5');
    await sleep(300);
    const chest = await bot.openContainer(bot.blockAt(new Vec3(X, Y, Z + 2)));
    const seen = chest.containerItems().map((i) => `${i.name}x${i.count}`);
    await chest.withdraw(bot.registry.itemsByName.torch.id, null, 12);
    chest.close();
    await sleep(300);
    check('chest opens with a block in hand, withdraw moves the items', seen.join() === 'torchx20' && /count: 8/.test(await cmd(`data get block ${X} ${Y} ${Z + 2} Items`)) && /Found 12/.test(await cmd('clear Chk minecraft:torch 0')) && /Test passed/.test(await cmd(`execute if block ${X} ${Y + 1} ${Z + 2} minecraft:air`)), { seen });

    // a shulker box: dug, it comes into the pack with its contents
    await cmd(`setblock ${X - 2} ${Y} ${Z} minecraft:blue_shulker_box`);
    await cmd(`item replace block ${X - 2} ${Y} ${Z} container.0 with minecraft:cobblestone 33`);
    await cmd('item replace entity Chk weapon.mainhand with minecraft:diamond_pickaxe');
    await sleep(300);
    await bot.dig(bot.blockAt(new Vec3(X - 2, Y, Z)), true);
    await sleep(500);
    const box = bot.inventory.items().find((i) => i.name === 'blue_shulker_box');
    const inside = box && box.componentMap && box.componentMap.get('container');
    check('a dug shulker box keeps its contents', inside && inside.data.contents[0] && inside.data.contents[0].itemCount === 33, { box: box && box.name });

    // right clicks: a repeater's delay, a trapdoor
    await cmd(`setblock ${X} ${Y} ${Z - 2} minecraft:repeater`); await cmd(`setblock ${X + 1} ${Y} ${Z - 2} minecraft:oak_trapdoor`);
    await sleep(300);
    bot.setQuickBarSlot(5);
    await bot.activateBlock(bot.blockAt(new Vec3(X, Y, Z - 2))); await bot.activateBlock(bot.blockAt(new Vec3(X + 1, Y, Z - 2)));
    await sleep(300);
    check('right clicks toggle', /Test passed/.test(await cmd(`execute if block ${X} ${Y} ${Z - 2} minecraft:repeater[delay=2]`)) && /Test passed/.test(await cmd(`execute if block ${X + 1} ${Y} ${Z - 2} minecraft:oak_trapdoor[open=true]`)));

    // a fall of 10 blocks costs about 7 hearts' worth; death by /kill, the respawn at the bed
    await cmd(`tp Chk ${X + 0.5} ${Y + 10} ${Z + 0.5}`);
    await sleep(2500);
    check('fall damage', bot.health <= 14 && bot.health >= 12, { health: bot.health });
    const died = once(bot, 'death');
    await cmd('kill Chk');
    await died;
    await once(bot, 'spawn');
    await sleep(500);
    const at = bot.entity.position;
    check('death and respawn by the bed, full health, empty pack', bot.health === 20 && Math.abs(at.x - (X + 3)) < 3 && bot.inventory.items().length === 0, { at, health: bot.health });
    check('game time comes with update_time', bot.time.age > t0, { t0, now: bot.time.age });

    const bad = results.filter((x) => !x[1]).length;
    console.log(`[front_check] ${results.length - bad}/${results.length} ok`);
    process.exit(bad ? 1 : 0);
})().catch((e) => { console.error('[front_check] crashed', e && e.stack); process.exit(2); });
