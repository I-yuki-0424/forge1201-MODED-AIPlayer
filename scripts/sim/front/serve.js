'use strict';
const path = require('path');
const { ROOT } = require('./common');

// ---------------- the world side: forgeaip-sim serve (Rust) ----------------
/** The Rust world process: one JSON request per line, answers in order. */
class Serve {
    constructor(args) {
        const bin = process.env.SIM_BIN || path.join(ROOT, 'tools/sim/target/bookworm/release/forgeaip-sim');
        this.proc = require('child_process').spawn(bin, ['serve', ...args], { stdio: ['pipe', 'pipe', 'inherit'] });
        this.wait = new Map(); this.next = 1;
        this.ready = new Promise((ok) => { this.onReady = ok; });
        require('readline').createInterface({ input: this.proc.stdout }).on('line', (l) => {
            const j = JSON.parse(l);
            if (j.ready) { this.info = j; return this.onReady(j); }
            const w = this.wait.get(j.id); if (w) { this.wait.delete(j.id); w(j); }
        });
        this.proc.on('exit', (c) => { if (c) console.error(`[front] serve exited ${c}`); });
    }
    ask(q) { const id = this.next++; return new Promise((ok) => { this.wait.set(id, ok); this.proc.stdin.write(JSON.stringify({ ...q, id }) + '\n'); }); }
    close() { try { this.proc.stdin.end(); } catch (_) { /* gone */ } }
}

module.exports = { Serve };
