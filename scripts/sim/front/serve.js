'use strict';
// The game server process: forgeaip-sim serve (Rust, tools/sim/src/serve/). One JSON request per line, answers in order. `ask` waits for the
// answer of its request; `post` sends a request without an id (serve answers it only when there is something to deliver). Every answer, waited for
// or not, goes to `onAnswer` first (the packet adapter delivers its block changes and packets), in the order serve wrote them.
const path = require('path');
const { ROOT } = require('./common');

class Serve {
    constructor(args, onAnswer) {
        const bin = process.env.SIM_BIN || path.join(ROOT, 'tools/sim/target/bookworm/release/forgeaip-sim');
        this.proc = require('child_process').spawn(bin, ['serve', ...args], { stdio: ['pipe', 'pipe', 'inherit'] });
        this.wait = new Map(); this.next = 1; this.onAnswer = onAnswer;
        this.ready = new Promise((ok) => { this.onReady = ok; });
        require('readline').createInterface({ input: this.proc.stdout }).on('line', (l) => {
            const j = JSON.parse(l);
            if (j.ready) { this.info = j; return this.onReady(j); }
            if (j.error) console.error(`[front] serve: ${j.error}`);
            try { this.onAnswer(j); } catch (e) { console.error('[front] deliver', e && e.stack); }
            const w = j.id !== null && j.id !== undefined ? this.wait.get(j.id) : null;
            if (w) { this.wait.delete(j.id); w(j); }
        });
        this.proc.on('exit', (c) => { if (c) console.error(`[front] serve exited ${c}`); });
    }
    ask(q) { const id = this.next++; return new Promise((ok) => { this.wait.set(id, ok); this.proc.stdin.write(JSON.stringify({ ...q, id }) + '\n'); }); }
    post(q) { this.proc.stdin.write(JSON.stringify(q) + '\n'); }
    close() { try { this.proc.stdin.end(); } catch (_) { /* gone */ } }
}

module.exports = { Serve };
