'use strict';
// The recorder's encoder on recorded packets (docs/proposed/bot-rust/corpus.md section 4): reads the first N `in`/`out` objects of a corpus file back into
// JS values (Buffers, BigInts, -0 restored) and times the encoder, so a faster one can be checked for the same output.
//   docker run --rm --network none -v "$PWD":/w -v /mnt/data/forgeaip-play/corpus:/corpus:ro -w /w node:20-slim node scripts/bot/corpus/bench_enc.js /corpus/<run>/<bot>.evl.gz [N]
const fs = require('fs');
const zlib = require('zlib');
const { enc } = require('./record');

const revive = (k, v) => {
    if (v && typeof v === 'object' && !Array.isArray(v)) {
        const ks = Object.keys(v);
        if (ks.length === 1 && ks[0] === '$b') return Buffer.from(v.$b, 'base64');
        if (ks.length === 1 && ks[0] === '$i') return BigInt(v.$i);
        if (ks.length === 1 && ks[0] === '$f') return Number(v.$f);
    }
    return v;
};
const file = process.argv[2], N = Number(process.argv[3] || 200000);
const lines = zlib.gunzipSync(fs.readFileSync(file)).toString().split('\n');
const objs = [];
for (const l of lines) {
    if (objs.length >= N) break;
    if (!l.startsWith('{"e":"in"') && !l.startsWith('{"e":"out"')) continue;
    objs.push(JSON.parse(l, revive).o);
}
const bytes = objs.reduce((a, o) => a + enc(o).length, 0);
for (let r = 0; r < 3; r++) {
    const t0 = process.hrtime.bigint();
    let n = 0;
    for (const o of objs) n += enc(o).length;
    const ms = Number(process.hrtime.bigint() - t0) / 1e6;
    console.log(`enc: ${objs.length} objects, ${(n / 1e6).toFixed(1)} MB in ${ms.toFixed(0)} ms (${(objs.length / ms).toFixed(0)} objects/ms)`);
}
void bytes;

// the candidate: native JSON.stringify with Buffer/BigInt toJSON swapped in for the call and a replacer for -0 and non-finite numbers
const NEG0 = { $f: '-0' };
const rep = (k, v) => (typeof v === 'number' ? (v === 0 ? (1 / v < 0 ? NEG0 : v) : Number.isFinite(v) ? v : { $f: String(v) }) : v);
function encFast(o) {
    const bj = Buffer.prototype.toJSON, ij = BigInt.prototype.toJSON;
    Buffer.prototype.toJSON = function () { return { $b: this.toString('base64') }; };
    BigInt.prototype.toJSON = function () { return { $i: this.toString() }; };
    try { return JSON.stringify(o, rep); } finally { Buffer.prototype.toJSON = bj; if (ij === undefined) delete BigInt.prototype.toJSON; else BigInt.prototype.toJSON = ij; }
}
let diff = 0;
for (const o of objs) if (encFast(o) !== enc(o)) { if (diff++ < 3) console.log('differs:', enc(o).slice(0, 200), '\n   fast:', encFast(o).slice(0, 200)); }
console.log(`encFast differs on ${diff} of ${objs.length}`);
for (let r = 0; r < 3; r++) {
    const t0 = process.hrtime.bigint();
    let n = 0;
    for (const o of objs) n += encFast(o).length;
    const ms = Number(process.hrtime.bigint() - t0) / 1e6;
    console.log(`encFast: ${(n / 1e6).toFixed(1)} MB in ${ms.toFixed(0)} ms (${(objs.length / ms).toFixed(0)} objects/ms)`);
}
