'use strict';
// Entry point of the one console (`node src/work/hub.js`; docker/tw/console.yaml). The code is in hub/: main.js (environment), server.js (the page, the proxy to each world's console).
const { createHub } = require('./hub/server');
const { main } = require('./hub/main');

if (require.main === module) main().catch((e) => { console.error(e); process.exit(1); });

module.exports = { createHub };
