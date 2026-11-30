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

    // the world rules over time, on a second pad 10 blocks east: a toss caught by a second bot, water from a bucket, a lever and a piston, crafting
    const E = X + 10;
    await cmd(`fill ${E - 4} ${Y - 1} ${Z - 5} ${E + 6} ${Y} ${Z + 9} minecraft:stone`);                 // a basin: water spreads evenly, no hole within reach
    await cmd(`fill ${E - 3} ${Y} ${Z - 4} ${E + 5} ${Y + 4} ${Z + 8} minecraft:air`);
    await cmd(`tp Chk ${E + 0.5} ${Y} ${Z + 0.5}`);
    const bot2 = mineflayer.createBot({ username: 'Chk2', version: '1.21.1' });
    await once(bot2, 'spawn');
    await cmd(`tp Chk2 ${E + 0.5} ${Y} ${Z + 4.1}`);
    await sleep(1000);
    const other = bot.players.Chk2 && bot.players.Chk2.entity;
    check('the bots see each other (tab list and entity, where it stands)', other && other.position.distanceTo(new Vec3(E + 0.5, Y, Z + 4.1)) < 0.2 && bot2.players.Chk && bot2.players.Chk.entity, { at: other && other.position });
    await cmd('clear Chk'); await cmd('give Chk minecraft:cobblestone 5');
    await sleep(300);
    let collected = null; bot2.on('playerCollect', (who, what) => { if (who === bot2.entity) collected = what && what.id; });
    await bot.look(Math.PI, 0, true);                                                          // facing +z (south), at Chk2
    await sleep(200);                                                                        // the look reaches the server with the next move packet
    await bot.toss(bot.registry.itemsByName.cobblestone.id, null, 5);
    await sleep(1500);                                                                       // 30 ticks: still on the ground (pickup delay 40)
    const early = await cmd('clear Chk2 minecraft:cobblestone 0'), seenEnt = Object.values(bot2.entities).some((e) => e.name === 'item');
    await sleep(1500);
    const late = await cmd('clear Chk2 minecraft:cobblestone 0');
    check('a toss is picked up by another bot after 40 ticks', /No items/.test(early) && seenEnt && /Found 5/.test(late) && collected !== null, { early, seenEnt, late, collected });
    bot2.quit();

    await cmd(`setblock ${E + 3} ${Y} ${Z - 2} minecraft:piston[facing=up]`); await cmd(`setblock ${E + 2} ${Y} ${Z - 2} minecraft:lever[face=floor,facing=east]`);
    await sleep(300);
    await bot.activateBlock(bot.blockAt(new Vec3(E + 2, Y, Z - 2)));
    await sleep(500);
    check('a lever powers a piston that extends', /Test passed/.test(await cmd(`execute if block ${E + 3} ${Y} ${Z - 2} minecraft:piston[extended=true]`)) && bot.blockAt(new Vec3(E + 3, Y + 1, Z - 2)).name === 'piston_head',
        { head: bot.blockAt(new Vec3(E + 3, Y + 1, Z - 2)).name });

    await cmd('give Chk minecraft:water_bucket');
    await sleep(300);
    await bot.equip(bot.registry.itemsByName.water_bucket.id, 'hand');
    await bot.lookAt(new Vec3(E + 0.5, Y, Z + 2.5), true);
    bot.activateItem(); bot.deactivateItem();
    await sleep(2000);                                                                       // 40 ticks: the source and 7 rings of flow at 5 ticks each
    check('water from a bucket spreads', /Test passed/.test(await cmd(`execute if block ${E} ${Y} ${Z + 2} minecraft:water[level=0]`)) && /Test passed/.test(await cmd(`execute if block ${E} ${Y} ${Z + 6} minecraft:water`)) && bot.heldItem && bot.heldItem.name === 'bucket',
        { held: bot.heldItem && bot.heldItem.name, src: await cmd(`execute if block ${E} ${Y} ${Z + 2} minecraft:water[level=0]`), row: [0, 1, 2, 3, 4, 5, 6, 7].map((k) => bot.blockAt(new Vec3(E, Y, Z + k)).name + (bot.blockAt(new Vec3(E, Y, Z + k)).getProperties().level ?? '')).join() });

    await cmd('clear Chk'); await cmd('give Chk minecraft:oak_log 1');
    await sleep(300);
    const planks = bot.registry.itemsByName.oak_planks.id, recipe = bot.recipesFor(planks, null, 1, null)[0];
    let crafted = null;
    try { await bot.craft(recipe, 1, null); crafted = true; } catch (e) { crafted = e.message; }
    await sleep(300);
    check('a crafted plank', crafted === true && /Found 4/.test(await cmd('clear Chk minecraft:oak_planks 0')) && /No items/.test(await cmd('clear Chk minecraft:oak_log 0')), { crafted, recipe: !!recipe });
    await cmd(`tp Chk ${X + 0.5} ${Y} ${Z + 0.5}`);
    await sleep(500);

    // a fall of 10 blocks costs about 7 hearts' worth; death by /kill, the respawn at the bed
    await cmd(`tp Chk ${X + 0.5} ${Y + 10} ${Z + 0.5}`);
    await sleep(2500);
    check('fall damage', bot.health <= 15 && bot.health >= 12, { health: bot.health });                   // 6 damage, then saturated regeneration (FoodData: up to 5/6 a 10 ticks)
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
