#!/usr/bin/env node
// Codec parity fixtures for rust/aipbot (docs/proposed/bot-rust/proto-net.md): for every packet of every state and direction of a version,
// representative objects drawn from the protocol schema (random values within the schema plus "min" (empty/zero/absent) and "max" (max
// varints, long strings, nested components) variants), serialized with minecraft-protocol's own compiled serializer and parsed back.
// A fixture is kept when parse(serialize(x)) serializes to the same bytes: then {bytes, parsed object} is a fixed point of the JS codec,
// and Rust must decode the bytes to the object and encode the object to the bytes.
//   node scripts/bot/codec_fixtures.js <version> <out.jsonl.gz> [seed] [per-packet]
// Output lines: {"s": state, "d": "toClient"|"toServer", "n": packet name, "b": base64 of id+body, "o": params in the JSON shape of
// rust/aipbot/src/proto/json.rs (64-bit integers as decimal strings, buffers as base64)}. Node in docker (no Node on the VPS):
//   scripts/bot/codec_fixtures.sh
'use strict'
// protodef allocates packet buffers with allocUnsafe; registryEntryHolder's writer skips one byte (expects 0): make that byte 0
Buffer.allocUnsafe = Buffer.alloc
const fs = require('fs')
const zlib = require('zlib')
const mcData = require('minecraft-data')
const { ProtoDefCompiler } = require('protodef').Compiler
const nbt = require('prismarine-nbt')

const [, , version = '1.21.1', outPath = 'codec.jsonl.gz', seedArg = '1', perArg = '8'] = process.argv
const data = mcData(version)
const P = require('./proto_patches')(version, data.protocol) // the same corrected schema as the Rust table
const PER = Number(perArg)

// ---------- deterministic random ----------
let seed = Number(seedArg) >>> 0
function rnd () { seed = (seed + 0x6D2B79F5) >>> 0; let t = seed; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296 }
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1)) // inclusive
const pick = a => a[Math.floor(rnd() * a.length)]
const chance = p => rnd() < p

// ---------- protocol compilation (as minecraft-protocol's createProtocol) ----------
const protos = {}
function proto (state, dir) {
  const k = state + dir
  if (!protos[k]) {
    const c = new ProtoDefCompiler()
    c.addTypes(require('minecraft-protocol/src/datatypes/compiler-minecraft'))
    c.addProtocol(P, [state, dir])
    nbt.addTypesToCompiler('big', c)
    protos[k] = c.compileProtoDefSync()
  }
  return protos[k]
}

// ---------- schema walk ----------
function lookup (name, g) {
  if (g[name] !== undefined && g[name] !== 'native') return g[name]
  if (P.types[name] !== undefined && P.types[name] !== 'native') return P.types[name]
  return null
}
const NATIVE = new Set(['varint', 'varlong', 'optvarint', 'u8', 'i8', 'u16', 'i16', 'u32', 'i32', 'u64', 'i64', 'f32', 'f64', 'bool', 'UUID', 'void', 'restBuffer', 'anonymousNbt', 'anonOptionalNbt', 'pstring', 'buffer'])

const STR_POOL = ['', 'a', 'minecraft:stone', 'hello world', 'Ünïcödé ✓ 日本語', '😀 emoji', 'x'.repeat(300), '{"text":"json"}']
function genString (mode) {
  if (mode === 'min') return ''
  if (mode === 'max') return 'ü' + 'long string '.repeat(400) + '😀'
  if (chance(0.15)) { let s = ''; const n = ri(0, 40); for (let i = 0; i < n; i++) s += String.fromCharCode(ri(32, 0x2fff)); return s.replace(/[\ud800-\udfff]/g, 'x') }
  return pick(STR_POOL)
}
function genInt (bits, signed, mode) {
  if (mode === 'min') return 0
  const lo = signed ? -(2 ** (bits - 1)) : 0; const hi = signed ? 2 ** (bits - 1) - 1 : 2 ** bits - 1
  if (mode === 'max') return hi
  if (chance(0.2)) return pick([lo, hi, 0, signed ? -1 : 1])
  if (chance(0.5)) return ri(0, Math.min(hi, 100))
  return ri(lo, hi)
}
function genVarint (mode) {
  if (mode === 'min') return 0
  if (mode === 'max') return 2147483647
  if (chance(0.15)) return pick([0, 1, -1, 127, 128, 2147483647, -2147483648, 25565])
  if (chance(0.6)) return ri(0, 300)
  return ri(-2147483648, 2147483647)
}
function genBig (signed, mode) {
  if (mode === 'min') return 0n
  if (mode === 'max') return signed ? 9223372036854775807n : 18446744073709551615n
  const r = (BigInt(ri(0, 0xffffffff)) << 32n) | BigInt(ri(0, 0xffffffff))
  if (chance(0.3)) return BigInt(ri(0, 1000))
  return signed ? BigInt.asIntN(64, r) : r
}
function genF32 (mode) { if (mode !== 'rand') return mode === 'max' ? 3.4028234663852886e38 : 0; return Math.fround(pick([0, 1.5, -0.25, rnd() * 2000 - 1000, 1e-7, -123456.789])) }
function genF64 (mode) { if (mode !== 'rand') return mode === 'max' ? 1.7976931348623157e308 : 0; return pick([0, 0.5, -1e-9, rnd() * 6e7 - 3e7, 123.456, 2 ** 53]) }
function genUuid () { let h = ''; for (let i = 0; i < 32; i++) h += '0123456789abcdef'[ri(0, 15)]; return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}` }
function genBytes (mode, n) { if (mode === 'min') return Buffer.alloc(n === undefined ? 0 : n); const len = n === undefined ? (mode === 'max' ? 3000 : ri(0, 24)) : n; const b = Buffer.alloc(len); for (let i = 0; i < len; i++) b[i] = ri(0, 255); return b }

// NBT values in prismarine-nbt's shape
const NBT_TYPES = ['byte', 'short', 'int', 'long', 'float', 'double', 'byteArray', 'string', 'list', 'compound', 'intArray', 'longArray']
function nbtPayload (t, depth, mode) {
  switch (t) {
    case 'byte': return genInt(8, true, mode)
    case 'short': return genInt(16, true, mode)
    case 'int': return genInt(32, true, mode)
    case 'long': return genBig(true, mode)
    case 'float': return genF32(mode)
    case 'double': return genF64(mode)
    case 'byteArray': return Array.from({ length: ri(0, 5) }, () => genInt(8, true, 'rand'))
    case 'string': return genString(mode === 'max' ? 'rand' : mode)
    case 'intArray': return Array.from({ length: ri(0, 5) }, () => genInt(32, true, 'rand'))
    case 'longArray': return Array.from({ length: ri(0, 3) }, () => genBig(true, 'rand'))
    case 'list': {
      const et = depth > 3 ? pick(['int', 'string']) : pick(NBT_TYPES)
      const n = mode === 'min' ? 0 : ri(0, 3)
      return { type: n === 0 && chance(0.5) ? 'end' : et, value: n === 0 ? [] : Array.from({ length: n }, () => nbtPayload(et, depth + 1, 'rand')) }
    }
    case 'compound': {
      const o = {}
      const n = mode === 'min' ? 0 : ri(0, depth > 3 ? 1 : 4)
      for (let i = 0; i < n; i++) { const tt = depth > 3 ? pick(['int', 'string']) : pick(NBT_TYPES); o[pick(['text', 'color', 'extra', 'Damage', 'id', 'k' + i, 'name_' + i])] = { type: tt, value: nbtPayload(tt, depth + 1, 'rand') } }
      return o
    }
  }
  throw new Error('nbt ' + t)
}
function genNbt (mode) {
  if (mode === 'min') return { type: 'string', value: '' }
  if (mode === 'max') {
    // a nested text component
    let c = { text: { type: 'string', value: 'deep' } }
    for (let i = 0; i < 12; i++) c = { text: { type: 'string', value: 'lvl' + i }, color: { type: 'string', value: 'red' }, bold: { type: 'byte', value: 1 }, extra: { type: 'list', value: { type: 'compound', value: [c] } } }
    return { type: 'compound', value: c }
  }
  const r = rnd()
  if (r < 0.3) return { type: 'string', value: genString('rand') }
  if (r < 0.5) return { type: 'compound', value: { text: { type: 'string', value: genString('rand') }, color: { type: 'string', value: 'gold' }, italic: { type: 'byte', value: 0 } } }
  return { type: 'compound', value: nbtPayload('compound', 0, 'rand') }
}

// scope helpers (ProtoDef getField over the generated objects)
function getField (path, stack) {
  const segs = path.split('/'); let i = stack.length - 1
  while (segs[0] === '..') { segs.shift(); i-- }
  let v = stack[i] ? stack[i][segs[0]] : undefined
  for (const s of segs.slice(1)) v = v == null ? undefined : v[s]
  return v
}
function caseKey (k) { if (k === 'true') return true; if (k === 'false') return false; if (!isNaN(k)) return Number(k); return k }

// fields of a container that siblings use as a count or a switch key: generated small / from the switch keys
function containerHints (fields, g) {
  const counts = new Set(); const keys = new Map()
  const scan = (t) => {
    if (typeof t === 'string' || !Array.isArray(t)) return
    const [k, o] = t
    if ((k === 'array' || k === 'buffer') && typeof o.count === 'string') counts.add(o.count)
    if (k === 'array') scan(o.type)
    if (k === 'switch' && typeof o.compareTo === 'string') {
      const top = o.compareTo.split('/')[0]
      if (top !== '..' && !o.compareTo.includes('/')) { if (!keys.has(top)) keys.set(top, []); keys.get(top).push(...Object.keys(o.fields)) }
    }
  }
  for (const f of fields) { scan(f.type); if (f.anon && Array.isArray(f.type) && f.type[0] === 'switch') for (const v of Object.values(f.type[1].fields)) if (Array.isArray(v) && v[0] === 'container') for (const ff of v[1]) scan(ff.type); if (f.anon && Array.isArray(f.type) && f.type[0] === 'switch' && Array.isArray(f.type[1].default) && f.type[1].default[0] === 'container') for (const ff of f.type[1].default[1]) scan(ff.type) }
  return { counts, keys }
}

function gen (t, g, stack, mode, depth, hint) {
  if (depth > 9) mode = 'min'
  if (typeof t === 'string') {
    switch (t) {
      case 'void': return undefined
      case 'varint': case 'optvarint': return hint && hint.small ? ri(0, mode === 'min' ? 0 : 3) : genVarint(mode)
      case 'varlong': return mode === 'max' ? 2147483647 : ri(0, mode === 'min' ? 0 : 2147483647) // minecraft-protocol reads varlong with 32-bit arithmetic
      case 'u8': return genInt(8, false, mode)
      case 'i8': return genInt(8, true, mode)
      case 'u16': return genInt(16, false, mode)
      case 'i16': return genInt(16, true, mode)
      case 'u32': return genInt(32, false, mode)
      case 'i32': return genInt(32, true, mode)
      case 'u64': return genBig(false, mode)
      case 'i64': return genBig(true, mode)
      case 'f32': return genF32(mode)
      case 'f64': return genF64(mode)
      case 'bool': return mode === 'min' ? false : mode === 'max' ? true : chance(0.5)
      case 'UUID': return mode === 'min' ? '00000000-0000-0000-0000-000000000000' : genUuid()
      case 'restBuffer': return genBytes(mode)
      case 'anonymousNbt': return genNbt(mode)
      case 'anonOptionalNbt': return mode === 'min' || chance(0.3) ? undefined : genNbt(mode)
    }
    const d = lookup(t, g)
    if (d === null) throw new Error('unknown type ' + t)
    return gen(d, g, stack, mode, depth + 1, hint)
  }
  const [k, o] = t
  switch (k) {
    case 'pstring': return genString(mode)
    case 'buffer': return genBytes(mode, typeof o.count === 'number' ? o.count : typeof o.count === 'string' ? getField(o.count, stack) : undefined)
    case 'option': return mode === 'min' || (mode === 'rand' && chance(0.4)) ? undefined : gen(o, g, stack, mode, depth + 1)
    case 'mapper': {
      const ent = Object.entries(o.mappings)
      if (hint && hint.keys && chance(0.8)) { const key = pick(hint.keys); if (ent.some(([, v]) => v === key)) return key }
      if (mode === 'rand' && chance(0.05)) return 9999 // an id outside the mapping stays a number
      return mode === 'min' ? ent[0][1] : mode === 'max' ? ent[ent.length - 1][1] : pick(ent)[1]
    }
    case 'bitfield': {
      const v = {}
      for (const f of o) v[f.name] = mode === 'min' ? 0 : f.signed ? ri(-(2 ** (f.size - 1)), 2 ** (f.size - 1) - 1) : ri(0, 2 ** f.size - 1)
      return v
    }
    case 'bitflags': {
      const v = { _value: mode === 'min' ? 0 : ri(0, (1 << o.flags.length) - 1) }
      o.flags.forEach((f, i) => { v[f] = (v._value & (1 << i)) !== 0 })
      return v
    }
    case 'array': {
      let n
      if (typeof o.count === 'number') n = o.count
      else if (typeof o.count === 'string') n = getField(o.count, stack)
      else n = mode === 'min' ? 0 : mode === 'max' ? ri(3, 6) : ri(0, 3)
      if (typeof n !== 'number' || n < 0 || n > 50) n = 0
      return Array.from({ length: n }, () => gen(o.type, g, stack, mode === 'max' && depth > 4 ? 'rand' : mode, depth + 1))
    }
    case 'entityMetadataLoop': {
      const n = mode === 'min' ? 0 : ri(1, 4)
      return Array.from({ length: n }, () => { const e = gen(o.type, g, stack, mode === 'max' ? 'rand' : mode, depth + 1); if (e && e.key === o.endVal) e.key = 0; return e })
    }
    case 'topBitSetTerminatedArray': {
      const n = ri(1, 3)
      return Array.from({ length: n }, () => { const e = gen(o.type, g, stack, mode === 'max' ? 'rand' : mode, depth + 1); const f = Object.keys(e)[0]; if (typeof e[f] === 'number') e[f] = Math.abs(e[f]) & 0x7f; return e })
    }
    case 'registryEntryHolder':
      if (mode === 'min' || chance(0.5)) return { [o.baseName]: ri(0, 50) }
      return { [o.otherwise.name]: gen(o.otherwise.type, g, stack, mode, depth + 1) }
    case 'registryEntryHolderSet':
      if (chance(0.5)) return { [o.base.name]: gen(o.base.type, g, stack, mode, depth + 1) }
      return { [o.otherwise.name]: Array.from({ length: mode === 'min' ? 0 : ri(0, 3) }, () => gen(o.otherwise.type, g, stack, 'rand', depth + 1)) }
    case 'switch': {
      const v = getField(o.compareTo, stack)
      for (const key of Object.keys(o.fields)) if (caseKey(key) === v) return gen(o.fields[key], g, stack, mode, depth + 1)
      return o.default === undefined ? undefined : gen(o.default, g, stack, mode, depth + 1)
    }
    case 'container': {
      const obj = {}
      const st = [...stack, obj]
      const h = containerHints(o, g)
      for (const f of o) {
        if (f.anon) {
          const r = gen(f.type, g, st, mode, depth + 1)
          if (r && typeof r === 'object') Object.assign(obj, r)
          continue
        }
        const hint = h.counts.has(f.name) ? { small: true } : h.keys.has(f.name) ? { keys: h.keys.get(f.name) } : null
        let v
        if (hint && hint.keys && chance(0.85)) {
          // drive the sibling switches into their branches
          const ft = typeof f.type === 'string' ? (lookup(f.type, g) || f.type) : f.type
          const key = pick(hint.keys)
          if (Array.isArray(ft) && ft[0] === 'mapper') v = gen(ft, g, st, mode, depth + 1, hint)
          else if (ft === 'bool') v = key === 'true'
          else if (!isNaN(key)) v = Number(key)
          else v = gen(f.type, g, st, mode, depth + 1, hint)
        } else v = gen(f.type, g, st, mode, depth + 1, hint)
        obj[f.name] = v
      }
      return obj
    }
  }
  throw new Error('gen ' + k)
}

// ---------- JSON normalisation (BigInt / SignedBigInt -> decimal string, Buffer -> base64, undefined dropped) ----------
function norm (v) {
  if (v === undefined || v === null) return undefined
  if (typeof v === 'bigint') return v.toString()
  if (Buffer.isBuffer(v)) return v.toString('base64')
  if (Array.isArray(v)) {
    if (typeof v.valueOf() === 'bigint') return v.valueOf().toString()
    return v.map(x => { const n = norm(x); return n === undefined ? null : n })
  }
  if (typeof v === 'object') { const o = {}; for (const [k, x] of Object.entries(v)) { const n = norm(x); if (n !== undefined) o[k] = n } return o }
  if (typeof v === 'number' && !Number.isFinite(v)) throw new Error('non-finite')
  return v
}

// ---------- main ----------
const heavy = /Slot|Particle|entityMetadata|command_node|SlotComponent|declare_recipes|trade_list|advancements|ingredient/
const lines = []
const stats = { tried: 0, kept: 0, perPacket: {}, unstable: {} }
for (const state of ['handshaking', 'status', 'login', 'configuration', 'play']) {
  for (const dir of ['toClient', 'toServer']) {
    const g = P[state][dir].types
    const pr = proto(state, dir)
    const mapping = g.packet[1][0].type[1].mappings
    const sw = g.packet[1][1].type[1].fields
    for (const name of Object.values(mapping)) {
      const tname = sw[name]
      const tdef = tname === 'void' ? 'void' : JSON.stringify(lookup(tname, g)) + JSON.stringify(g[tname])
      const isHeavy = heavy.test(tdef) || /set_slot|window_items|set_creative_slot|entity_equipment|world_particles|entity_metadata/.test(name)
      const want = isHeavy ? PER * 8 : PER
      const modes = ['min', 'max', ...Array(want).fill('rand')]
      let kept = 0; let attempts = 0
      const seen = new Set()
      for (const mode of modes) {
        for (let tries = 0; tries < 6; tries++) {
          attempts++
          stats.tried++
          let params
          try { params = tname === 'void' ? undefined : gen(tname, g, [], mode, 0) } catch (e) { throw new Error(`${state}.${dir}.${name}: ${e.stack}`) }
          let buf, parsed, buf2
          try {
            buf = pr.createPacketBuffer('packet', { name, params })
            parsed = pr.parsePacketBuffer('packet', Buffer.from(buf))
            if (parsed.metadata.size !== buf.length) throw new Error('size')
            buf2 = pr.createPacketBuffer('packet', parsed.data)
          } catch (e) { stats.unstable[name] = (stats.unstable[name] || 0) + 1; continue }
          if (!buf.equals(buf2)) { stats.unstable[name] = (stats.unstable[name] || 0) + 1; continue }
          // parse again from the original bytes: the object must not depend on the first parse (topBitSet mutates its input)
          const parsed2 = pr.parsePacketBuffer('packet', Buffer.from(buf))
          const o = norm(parsed2.data.params)
          const key = buf.toString('base64')
          if (seen.has(key)) break
          seen.add(key)
          lines.push(JSON.stringify({ s: state, d: dir, n: name, b: key, o: o === undefined ? null : o }))
          kept++
          break
        }
      }
      stats.kept += kept
      stats.perPacket[`${state}.${dir}.${name}`] = kept
      void attempts
    }
  }
}
fs.writeFileSync(outPath, zlib.gzipSync(Buffer.from(lines.join('\n') + '\n'), { level: 9 }))
const zero = Object.entries(stats.perPacket).filter(([, n]) => n === 0).map(([k]) => k)
console.error(JSON.stringify({ version, fixtures: lines.length, packets: Object.keys(stats.perPacket).length, tried: stats.tried, withoutFixture: zero, unstable: stats.unstable }))
