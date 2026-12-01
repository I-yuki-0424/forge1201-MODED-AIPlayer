'use strict';
// The recorder's overhead, measured (docs/proposed/bot-rust/corpus.md): loaded with `node --require` in front of a harness run, with or without the recorder,
// it prints the process's CPU time (user + system, every thread: the recorder's compression runs on the thread pool) and the wall time at exit:
//   scripts/t26/run.sh N place_a.js NODE_ARGS="--require=./scripts/bot/corpus/cpu.js [--require=./scripts/bot/corpus/record.js]"
const h0 = process.hrtime.bigint();
process.on('exit', () => {
    const u = process.cpuUsage(), m = process.memoryUsage();
    console.log(`[cpu] cpuMs=${Math.round((u.user + u.system) / 1000)} wallMs=${Number((process.hrtime.bigint() - h0) / 1000000n)} rssMB=${Math.round(m.rss / 1048576)}`);
});
