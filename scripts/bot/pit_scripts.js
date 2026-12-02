'use strict';
// The work service's built-in scripts (src/work/bot/script.js BUILT_IN: replace-tool, make-room, stock-tools, replace-sword / -axe / -shovel) as the
// JSON the Rust host's pit workers run (rust/aipbot/src/work/jobs/pit_scripts.json, read with include_str!). The JS objects are the source: run this
// after any change of them, then scripts/bot/test.sh (host::service::pit's test compares the file with what the Rust validator makes of it).
//   docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node scripts/bot/pit_scripts.js
const fs = require('fs');
const path = require('path');
const S = require('../../src/work/bot/script');

const out = {};
for (const [name, sc] of S.BUILT_IN) out[name] = sc;
const file = path.join(__dirname, '../../rust/aipbot/src/work/jobs/pit_scripts.json');
fs.writeFileSync(file, JSON.stringify(out, null, 1) + '\n');
console.log(`${Object.keys(out).length} scripts -> ${path.relative(process.cwd(), file)}: ${Object.keys(out).join(', ')}`);
