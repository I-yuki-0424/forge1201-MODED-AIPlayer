'use strict';
// Unit test of the corpus recorder's encoder and file writer (no server); with an argument it also writes the Rust reader's fixture there:
//   docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node scripts/bot/corpus/test_record.js [rust/aipbot/src/rec/fixture.evl.gz]
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const zlib = require('zlib');
const { enc, Sink, FORMAT } = require('./record');

// the encoder: key order, Buffers, BigInts, non-finite numbers, undefined dropped
assert.strictEqual(enc({ b: 1, a: [1.5, -0.25], u: undefined, s: 'x"y' }), '{"b":1,"a":[1.5,-0.25],"s":"x\\"y"}');
assert.strictEqual(enc(Buffer.from([1, 2, 255])), '{"$b":"AQL/"}');
assert.strictEqual(enc(-9007199254740993n), '{"$i":"-9007199254740993"}');
assert.strictEqual(enc([NaN, Infinity]), '[{"$f":"NaN"},{"$f":"Infinity"}]');
assert.strictEqual(enc([-0, 0, -0.5]), '[{"$f":"-0"},0,-0.5]');               // FORMAT 2: negative zero kept
assert.strictEqual(enc(0.1 + 0.2), '0.30000000000000004');            // doubles round-trip exactly
const cyc = { a: 1 }; cyc.self = cyc;
assert.strictEqual(enc(cyc, { n: 1000 }), '{"a":1,"self":{"$cycle":1}}');
assert.throws(() => enc({ s: 'x'.repeat(100) }, { n: 50 }));

// the file: several gzip members, each carrying its size; zlib reads it as one stream; the sizes chain to the end
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-'));
const file = path.join(dir, 'T.evl.gz');
const s = new Sink(file);
const lines = [
    `{"e":"hello","format":${FORMAT},"version":"1.21.1","username":"T","run":"fixture","sha":null,"t0":1764580000000,"conn":1}`,
    '{"e":"in","t":0.5,"s":"login","id":2,"n":"success","b":"AAEC","o":{"uuid":"00000000-0000-0000-0000-000000000001","username":"T","properties":[],"strictErrorHandling":true}}',
    '{"e":"out","t":0.75,"s":"configuration","id":3,"n":"finish_configuration","b":"","o":{}}',
    '{"e":"in","t":1,"s":"play","id":38,"n":"keep_alive","b":"AAAAAAAAACo=","o":{"keepAliveId":{"$i":"42"}}}',
    '{"e":"tick","t":50.25,"k":1,"c":{"forward":true,"back":false,"left":false,"right":false,"jump":false,"sprint":false,"sneak":false},"yaw":2.75,"pitch":-0.5,"now":1234.5,"st":{"pos":[0.5,64,-1.5],"vel":[0,-0.0784000015258789,{"$f":"-0"}],"onGround":true,"isInWater":false,"isInLava":false,"isCollidedHorizontally":false,"isCollidedVertically":true,"health":20,"food":20,"saturation":5,"quickBarSlot":0,"held":["stone",64],"inv":"0badc0de","win":null,"effects":[]},"rows":[[36,"stone",64]],"g":null}',
    '{"e":"cmd","t":60,"id":1,"layer":"execute","d":0,"k":1,"name":"walk","args":{"x":1,"y":64,"z":2},"opts":{}}',
    '{"e":"res","t":70,"id":1,"k":3,"r":{"ok":true,"reason":null,"ticks":2}}',
    '{"e":"rand","t":71,"v":[0.25,0.5]}',
    '{"e":"in","t":72,"s":"play","id":99,"n":"unicode \\"q\\" \\u00e9","b":"","o":{"text":"\\u3042\\ud83d\\ude00"}}',
];
for (const l of lines) s.line(JSON.parse(l).e, l);
s.submit();                                                     // first member
for (let i = 0; i < 2000; i++) s.line('tick', lines[4].replace('"k":1', `"k":${i + 2}`));
s.close();                                                      // second member (synchronous)
const buf = fs.readFileSync(file);
const text = zlib.gunzipSync(buf).toString();
const got = text.trim().split('\n');
assert.strictEqual(got.length, lines.length + 2000);
assert.deepStrictEqual(got.slice(0, lines.length), lines);
let p = 0, members = 0;
while (p < buf.length) {
    assert.strictEqual(buf[p], 0x1f); assert.strictEqual(buf[p + 3] & 4, 4);
    assert.strictEqual(String.fromCharCode(buf[p + 12], buf[p + 13]), 'AB');
    p += buf.readUInt32LE(p + 16); members++;
}
assert.strictEqual(p, buf.length);
assert.ok(members >= 2, `members ${members}`);
if (process.argv[2]) { fs.copyFileSync(file, process.argv[2]); console.log(`fixture ${process.argv[2]}: ${buf.length} bytes, ${members} members, ${got.length} lines`); }
fs.rmSync(dir, { recursive: true, force: true });
console.log('test_record: ok');
