#!/usr/bin/env node
// Generator of the protocol table of rust/aipbot (docs/proposed/bot-rust/proto-net.md): reads minecraft-data's protocol.json (the schema
// minecraft-protocol itself compiles) and writes one Rust module with typed packets of every state and direction, their read/write and their
// JSON rendering in minecraft-protocol's object shape (for the parity fixtures and the corpus).
//   node scripts/bot/gen_proto.js <protocol.json> <out.rs> <protocol-number> <label>
// Run in docker (no Node on the VPS), then rustfmt the output; scripts/bot/gen_proto.sh does both.
// The ProtoDef subset used by 1.21.1 is covered; anything else stops the generator with an error (a new version is a new table, not a silent gap).
'use strict'
const fs = require('fs')

const [, , inPath, outPath, protoNum, label] = process.argv
if (!inPath || !outPath || !protoNum) { console.error('usage: gen_proto.js protocol.json out.rs <protocol-number> <label>'); process.exit(2) }
const P = require('./proto_patches')(label, JSON.parse(fs.readFileSync(inPath, 'utf8'))) // corrections where minecraft-data disagrees with the server

// ---------- names ----------
const KW = new Set('as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while abstract become box do final macro override priv typeof unsized virtual yield try gen'.split(' '))
function words (s) { return String(s).replace(/([a-z0-9])([A-Z])/g, '$1 $2').split(/[^A-Za-z0-9]+/).filter(Boolean) }
function camel (s) { const w = words(s).map(x => x[0].toUpperCase() + x.slice(1).toLowerCase()).join(''); return /^[0-9]/.test(w) ? 'N' + w : (w || 'X') }
function snake (s) { let w = words(s).map(x => x.toLowerCase()).join('_'); if (/^[0-9]/.test(w)) w = 'n' + w; if (!w) w = 'x'; return KW.has(w) ? w + '_' : w }
function upper (s) { let w = words(s).map(x => x.toUpperCase()).join('_'); if (!w || /^[0-9]/.test(w)) w = 'V_' + w; return w }
const lit = s => JSON.stringify(String(s))

const GROUPS = []
for (const st of ['handshaking', 'status', 'login', 'configuration', 'play']) {
  for (const dir of ['toClient', 'toServer']) if (P[st] && P[st][dir]) GROUPS.push({ st, dir, mod: st.slice(0, 4) + (dir === 'toClient' ? '_c' : '_s'), types: P[st][dir].types })
}
for (const g of GROUPS) if (g.st === 'handshaking') g.mod = 'hand' + (g.dir === 'toClient' ? '_c' : '_s')

// ---------- type resolution ----------
const PRIM = { u8: 'u8', i8: 'i8', u16: 'u16', i16: 'i16', u32: 'u32', i32: 'i32', u64: 'u64', i64: 'i64', f32: 'f32', f64: 'f64', bool: 'bool', varint: 'i32', varlong: 'i64', UUID: 'u128' }
// A named type gets its own Rust item (and read/write fns) unless it is a plain alias of a primitive/string/buffer.
function isItemDef (def) {
  if (typeof def === 'string') return false
  return ['container', 'bitfield', 'bitflags', 'mapper', 'switch', 'registryEntryHolder', 'registryEntryHolderSet', 'array', 'option', 'entityMetadataLoop', 'topBitSetTerminatedArray'].includes(def[0])
}
// scope: the group (or null for global). Returns {def, named?: {name, scope}} following aliases.
function lookup (name, g) {
  if (g && g.types[name] !== undefined && g.types[name] !== 'native') return { def: g.types[name], scope: g }
  if (P.types[name] !== undefined && P.types[name] !== 'native') return { def: P.types[name], scope: null }
  return null
}
const NAMED = new Map() // key scope.mod|name -> item info
function namedKey (name, scope) { return (scope ? scope.mod : 'types') + '|' + name }
// Normalise a type reference into a node: {k: kind, ...}
function node (t, g) {
  if (typeof t === 'string') {
    if (t === 'void') return { k: 'void' }
    if (PRIM[t]) return { k: 'prim', p: t }
    if (t === 'restBuffer') return { k: 'buffer', rest: true }
    if (t === 'anonymousNbt') return { k: 'nbt' }
    if (t === 'anonOptionalNbt') return { k: 'optnbt' }
    const l = lookup(t, g)
    if (!l) throw new Error('unknown type ' + t)
    if (isItemDef(l.def)) return { k: 'named', name: t, scope: l.scope, def: l.def }
    return node(l.def, l.scope)
  }
  const [k, o] = t
  switch (k) {
    case 'pstring': if (o.countType !== 'varint') throw new Error('pstring countType ' + JSON.stringify(o)); return { k: 'string' }
    case 'buffer':
      if (o.rest) return { k: 'buffer', rest: true }
      if (o.countType) { if (o.countType !== 'varint') throw new Error('buffer countType'); return { k: 'buffer', countType: 'varint' } }
      return { k: 'buffer', count: o.count }
    case 'container': return { k: 'container', fields: o, t }
    case 'switch': return { k: 'switch', o, t }
    case 'array':
      if (o.countType && o.countType !== 'varint') throw new Error('array countType ' + o.countType)
      return { k: 'array', o, t }
    case 'option': return { k: 'option', o, t }
    case 'mapper': return { k: 'mapper', o, t }
    case 'bitfield': return { k: 'bitfield', o, t }
    case 'bitflags': return { k: 'bitflags', o, t }
    case 'registryEntryHolder': return { k: 'holder', o, t }
    case 'registryEntryHolderSet': return { k: 'holderset', o, t }
    case 'entityMetadataLoop': return { k: 'metaloop', o, t }
    case 'topBitSetTerminatedArray': return { k: 'topbit', o, t }
    default: throw new Error('unsupported ProtoDef type ' + k)
  }
}

// ---------- recursion analysis over named types ----------
// edges: all (for depth guards) and inline (for Box: not through Vec-like types)
function refs (t, g, inline, acc) {
  const n = node(t, g)
  switch (n.k) {
    case 'named': acc.add(namedKey(n.name, n.scope)); break
    case 'container': for (const f of n.fields) refs(f.type, g, inline, acc); break
    case 'switch': for (const v of Object.values(n.o.fields)) refs(v, g, inline, acc); if (n.o.default) refs(n.o.default, g, inline, acc); break
    case 'option': refs(n.o, g, inline, acc); break
    case 'array': case 'metaloop': case 'topbit': if (!inline) refs(n.o.type, g, inline, acc); break
    case 'holder': refs(n.o.otherwise.type, g, inline, acc); break
    case 'holderset': refs(n.o.base.type, g, inline, acc); if (!inline) refs(n.o.otherwise.type, g, inline, acc); break
  }
  return acc
}
function namedDefs () {
  const all = []
  for (const [name, def] of Object.entries(P.types)) if (def !== 'native' && isItemDef(def)) all.push({ name, scope: null, def })
  for (const g of GROUPS) for (const [name, def] of Object.entries(g.types)) if (name !== 'packet' && isItemDef(def)) all.push({ name, scope: g, def })
  return all
}
const ALL = namedDefs()
function cyclic (inline) {
  const edges = new Map(ALL.map(d => [namedKey(d.name, d.scope), [...refs(d.def, d.scope, inline, new Set())]]))
  const res = new Set()
  for (const start of edges.keys()) {
    const seen = new Set(); const stack = [...(edges.get(start) || [])]
    while (stack.length) { const x = stack.pop(); if (x === start) { res.add(start); break } if (seen.has(x)) continue; seen.add(x); stack.push(...(edges.get(x) || [])) }
  }
  return res
}
const CYC_INLINE = cyclic(true)
const CYC_ANY = cyclic(false)

// ---------- Rust items ----------
const ITEMS = new Map() // mod -> [rust source strings]
const DEFINED = new Map() // object identity of schema node -> rust type name (anonymous containers etc.)
const USED_NAMES = new Map() // mod -> Set
function modOf (g) { return g ? g.mod : 'types' }
function emit (g, src) { const m = modOf(g); if (!ITEMS.has(m)) ITEMS.set(m, []); ITEMS.get(m).push(src) }
function uniq (g, name) {
  const m = modOf(g); if (!USED_NAMES.has(m)) USED_NAMES.set(m, new Set())
  const s = USED_NAMES.get(m); let n = name; let i = 2
  while (s.has(n)) n = name + i++
  s.add(n); return n
}
function pathOf (n, from) { // rust path of named item n as seen from module `from`
  const m = modOf(n.scope)
  return m === from ? '' : `super::${m}::`
}
// context of the generation: g = group of the unit, mod = module name
function rtype (n, cx, hint) {
  switch (n.k) {
    case 'void': return '()'
    case 'prim': return PRIM[n.p]
    case 'string': return 'String'
    case 'buffer': return 'Vec<u8>'
    case 'nbt': return 'Nbt'
    case 'optnbt': return 'Option<Nbt>'
    case 'named': return pathOf(n, cx.mod) + itemName(n)
    case 'array': case 'metaloop': case 'topbit': return `Vec<${rtype(node(n.o.type, cx.g), cx, hint)}>`
    case 'option': { const inner = node(n.o, cx.g); return `Option<${boxed(inner, cx, hint)}>` }
    default: return defineAnon(n, cx, hint)
  }
}
function needsBox (n) { return n.k === 'named' && CYC_INLINE.has(namedKey(n.name, n.scope)) }
function boxed (n, cx, hint) { const t = rtype(n, cx, hint); return needsBox(n) ? `Box<${t}>` : t }
function itemName (n) {
  const key = namedKey(n.name, n.scope)
  if (!NAMED.has(key)) {
    const info = { name: null, fn: snake(n.name), scope: n.scope, def: n.def, src: n.name, done: false }
    NAMED.set(key, info)
    info.name = uniq(n.scope, camel(n.name.replace(/^packet_/, '')))
    QUEUE.push(info)
  }
  return NAMED.get(key).name
}
const QUEUE = []

// switch analysis: groups of keys by type; option form when exactly one non-void type
function switchShape (n, cx) {
  const o = n.o
  const groups = [] // {tjson, t, keys:[], isDefault}
  const add = (t, key) => {
    const tj = JSON.stringify(t)
    let gr = groups.find(x => x.tjson === tj)
    if (!gr) { gr = { tjson: tj, t, keys: [], isDefault: false }; groups.push(gr) }
    if (key === null) gr.isDefault = true; else gr.keys.push(key)
  }
  for (const [k, v] of Object.entries(o.fields)) add(v, k)
  add(o.default !== undefined ? o.default : 'void', null)
  const isVoid = gr => node(gr.t, cx.g).k === 'void'
  const nonVoid = groups.filter(gr => !isVoid(gr))
  const voidGr = groups.find(isVoid)
  return { groups, nonVoid, voidGr, opt: nonVoid.length <= 1 }
}

function defineAnon (n, cx, hint) {
  if (DEFINED.has(n.t)) return DEFINED.get(n.t)
  const g = cx.g
  let name
  switch (n.k) {
    case 'container': {
      name = uniq(g, hint)
      DEFINED.set(n.t, name)
      const fields = []
      for (const [i, f] of n.fields.entries()) {
        const fn = fieldRust(f, i)
        fields.push(`    pub ${fn}: ${rtype(node(f.type, g), cx, hint + camel(f.name || 'anon'))},`)
      }
      emit(g, `#[derive(Clone, Debug, PartialEq, Default)]\npub struct ${name} {\n${fields.join('\n')}\n}`)
      return name
    }
    case 'bitfield': {
      name = uniq(g, hint); DEFINED.set(n.t, name)
      const fs_ = n.o.map(f => `    pub ${snake(f.name)}: i32,`)
      emit(g, `#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]\npub struct ${name} {\n${fs_.join('\n')}\n}`)
      return name
    }
    case 'bitflags': {
      name = uniq(g, hint); DEFINED.set(n.t, name)
      if (!Array.isArray(n.o.flags)) throw new Error('bitflags with non-array flags')
      const consts = n.o.flags.map((f, i) => `    pub const ${upper(f)}: i32 = ${1 << i};\n    pub fn ${snake(f)}(&self) -> bool { self.0 & ${1 << i} == ${1 << i} }`)
      emit(g, `#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]\npub struct ${name}(pub i32);\nimpl ${name} {\n${consts.join('\n')}\n}`)
      return name
    }
    case 'mapper': {
      name = uniq(g, hint); DEFINED.set(n.t, name)
      const ent = Object.entries(n.o.mappings).map(([k, v]) => [hexdec(k), v])
      const seen = new Set()
      const consts = ent.map(([id, v]) => { let c = upper(v); while (seen.has(c)) c += '_'; seen.add(c); return `    pub const ${c}: ${name} = ${name}(${id});` })
      emit(g, `#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]\npub struct ${name}(pub i32);\nimpl ${name} {\n${consts.join('\n')}\n    pub const NAMES: &'static [(i32, &'static str)] = &[${ent.map(([id, v]) => `(${id}, ${lit(v)})`).join(', ')}];\n    pub fn name(&self) -> Option<&'static str> { map_name(self.0, Self::NAMES) }\n}`)
      return name
    }
    case 'switch': {
      const sh = switchShape(n, cx)
      if (sh.opt) {
        if (!sh.nonVoid.length) { DEFINED.set(n.t, '()'); return '()' }
        const inner = node(sh.nonVoid[0].t, g)
        const r = `Option<${boxed(inner, cx, hint)}>`
        DEFINED.set(n.t, r); return r
      }
      name = uniq(g, hint); DEFINED.set(n.t, name)
      const vs = []; const vnames = new Set()
      for (const gr of sh.groups) {
        let vn = gr.isDefault ? 'Default' : camel(gr.keys[0])
        if (node(gr.t, g).k === 'void' && !gr.isDefault) vn = 'Void'
        while (vnames.has(vn)) vn += 'X'
        vnames.add(vn); gr.variant = vn
        const inner = node(gr.t, g)
        vs.push(inner.k === 'void' ? `    ${vn},` : `    ${vn}(${boxed(inner, cx, hint + vn)}),`)
      }
      SWITCH_VARIANTS.set(n.t, sh)
      const dflt = sh.groups.find(gr => node(gr.t, g).k === 'void') || sh.groups[0]
      const dv = node(dflt.t, g).k === 'void' ? `${name}::${dflt.variant}` : `${name}::${dflt.variant}(Default::default())`
      emit(g, `#[derive(Clone, Debug, PartialEq)]\npub enum ${name} {\n${vs.join('\n')}\n}\nimpl Default for ${name} { fn default() -> Self { ${dv} } }`)
      return name
    }
    case 'holder': {
      name = uniq(g, hint); DEFINED.set(n.t, name)
      const inner = node(n.o.otherwise.type, g)
      emit(g, `#[derive(Clone, Debug, PartialEq)]\npub enum ${name} {\n    ${camel(n.o.baseName)}(i32),\n    ${camel(n.o.otherwise.name)}(${boxed(inner, cx, hint + camel(n.o.otherwise.name))}),\n}\nimpl Default for ${name} { fn default() -> Self { ${name}::${camel(n.o.baseName)}(0) } }`)
      return name
    }
    case 'holderset': {
      name = uniq(g, hint); DEFINED.set(n.t, name)
      const b = rtype(node(n.o.base.type, g), cx, hint + camel(n.o.base.name))
      const e = rtype(node(n.o.otherwise.type, g), cx, hint + camel(n.o.otherwise.name))
      emit(g, `#[derive(Clone, Debug, PartialEq)]\npub enum ${name} {\n    ${camel(n.o.base.name)}(${b}),\n    ${camel(n.o.otherwise.name)}(Vec<${e}>),\n}\nimpl Default for ${name} { fn default() -> Self { ${name}::${camel(n.o.otherwise.name)}(Vec::new()) } }`)
      return name
    }
  }
  throw new Error('defineAnon ' + n.k)
}
const SWITCH_VARIANTS = new Map()
function hexdec (k) { return /^0x[0-9a-f]+$/i.test(k) ? parseInt(k.slice(2), 16) : parseInt(k, 10) }
function fieldRust (f, i) { return f.anon ? 'anon' + (i || '') : snake(f.name) }

// ---------- scope (ProtoDef getField) ----------
// A scope per container: name -> {v: rust expr of the local, n: node, member?: {kind:'bitfield'|'bitflags', ...}}
function getField (path, scopes) {
  const segs = path.split('/')
  let i = scopes.length - 1
  while (segs.length) {
    const s = segs.shift()
    if (s === '..') { i--; continue }
    if (i < 0) throw new Error('field path out of scope ' + path)
    const e = scopes[i][s]
    if (!e) throw new Error('unknown field ' + s + ' in ' + path + ' scope ' + Object.keys(scopes[i]))
    if (!segs.length) return e
    if (segs.length !== 1) throw new Error('deep path ' + path)
    const m = segs[0]
    const nn = e.n.k === 'named' ? node(e.n.def, e.n.scope) : e.n
    if (nn.k === 'bitfield') {
      const sub = nn.o.find(x => x.name === m); if (!sub) throw new Error('no bitfield member ' + m)
      return { v: `${e.v}.${snake(m)}`, n: { k: 'int' } }
    }
    if (nn.k === 'bitflags') {
      const idx = nn.o.flags.indexOf(m); if (idx < 0) throw new Error('no flag ' + m)
      return { v: `(${e.v}.0 & ${1 << idx} == ${1 << idx})`, n: { k: 'prim', p: 'bool' } }
    }
    throw new Error('member access on ' + nn.k)
  }
  throw new Error('empty path')
}
// condition: compare field e with switch key k (ProtoDef: `switch (value) { case K }` with numeric/bool keys converted, strict equality)
function cond (e0, keys, cx) {
  // an option (or an option-shaped switch) compares by its value; undefined matches no case
  let n = e0.n.k === 'named' ? node(e0.n.def, e0.n.scope) : e0.n
  let layers = 0
  for (;;) {
    if (n.k === 'option') { n = node(n.o, cx.g); layers++; continue }
    if (n.k === 'switch') { const sh = switchShape(n, cx); if (!sh.opt || !sh.nonVoid.length) throw new Error('compare on switch'); n = node(sh.nonVoid[0].t, cx.g); layers++; continue }
    break
  }
  if (layers) {
    const c = cond({ v: 'x', n }, keys, cx)
    return c === 'false' ? 'false' : `matches!(${e0.v}${'.flatten()'.repeat(layers - 1)}, Some(x) if ${c})`
  }
  const e = e0
  const parts = []
  for (const k of keys) {
    const isNum = !isNaN(k) && k !== ''
    const isBool = k === 'true' || k === 'false'
    if (n.k === 'prim' && n.p === 'bool') { if (isBool) parts.push(k === 'true' ? `${e.v}` : `!${e.v}`) } else if (n.k === 'prim' || n.k === 'int') {
      if (n.p === 'UUID' || n.p === 'f32' || n.p === 'f64') throw new Error('compare on ' + n.p)
      if (isNum) parts.push(`${e.v} as i64 == ${Number(k)}`)
    } else if (n.k === 'mapper') {
      const ent = Object.entries(n.o.mappings).map(([a, b]) => [hexdec(a), b])
      const hit = ent.find(([, b]) => b === k)
      if (hit) parts.push(`${e.v}.0 == ${hit[0]}`)
      else if (isNum && !ent.some(([a]) => a === Number(k))) parts.push(`${e.v}.0 == ${Number(k)}`)
    } else if (n.k === 'string') {
      if (!isNum && !isBool) parts.push(`${e.v} == ${lit(k)}`)
    } else throw new Error('compare on ' + n.k)
  }
  return parts.length ? parts.map(p => `(${p})`).join(' || ') : 'false'
}

let VAR = 0
const fresh = p => `${p}${VAR++}`

// ---------- read ----------
function rd (n, cx, sc, hint) {
  switch (n.k) {
    case 'void': return '()'
    case 'prim': return `r.${n.p === 'UUID' ? 'uuid' : n.p}()?`
    case 'string': return 'r.string()?'
    case 'buffer':
      if (n.rest) return 'r.rest().to_vec()'
      if (n.countType) return 'r.bytes_varint()?.to_vec()'
      if (typeof n.count === 'number') return `r.bytes(${n.count})?.to_vec()`
      return `r.bytes(count_of(${getField(n.count, sc).v} as i64)?)?.to_vec()`
    case 'nbt': return 'r.nbt()?'
    case 'optnbt': return 'r.opt_nbt()?'
    case 'named': return `${pathOf(n, cx.mod)}rd_${NAMEDinfo(n).fn}(r)?`
    case 'array': {
      const el = node(n.o.type, cx.g)
      const cnt = n.o.countType ? 'r.count()?' : typeof n.o.count === 'number' ? `${n.o.count}` : `count_of(${getField(n.o.count, sc).v} as i64)?`
      const c = fresh('n')
      if (el.k === 'prim' && (el.p === 'u8')) return `{ let ${c} = ${cnt}; r.bytes(${c})?.to_vec() }`
      if (el.k === 'prim' && (el.p === 'i8')) return `{ let ${c} = ${cnt}; r.bytes(${c})?.iter().map(|b| *b as i8).collect() }`
      return `{ let ${c} = ${cnt}; r.vec(${c}, |r| Ok(${rd(el, cx, sc, hint)}))? }`
    }
    case 'metaloop': return `r.until_u8(${n.o.endVal}, |r| Ok(${rd(node(n.o.type, cx.g), cx, sc, hint)}))?`
    case 'topbit': return `r.top_bit_vec(|r| Ok(${rd(node(n.o.type, cx.g), cx, sc, hint)}))?`
    case 'option': {
      const inner = node(n.o, cx.g)
      const e = rd(inner, cx, sc, hint)
      return `if r.bool()? { Some(${needsBox(inner) ? `Box::new(${e})` : e}) } else { None }`
    }
    case 'mapper': { const T = rtype(n, cx, hint); const u = node(n.o.type, cx.g); return `${T}(${rd(u, cx, sc, hint)} as i32)` }
    case 'bitflags': { const T = rtype(n, cx, hint); const u = node(n.o.type, cx.g); return `${T}(${rd(u, cx, sc, hint)} as i32)` }
    case 'bitfield': {
      const T = rtype(n, cx, hint)
      const total = n.o.reduce((a, f) => a + f.size, 0); const bytes = Math.ceil(total / 8)
      const b = fresh('b'); let off = 0
      const fs_ = n.o.map(f => { const s = `${snake(f.name)}: bits(${b}, ${bytes * 8}, ${off}, ${f.size}, ${f.signed})`; off += f.size; return s })
      return `{ let ${b} = r.uint(${bytes})?; ${T} { ${fs_.join(', ')} } }`
    }
    case 'holder': {
      const T = rtype(n, cx, hint); const inner = node(n.o.otherwise.type, cx.g); const x = fresh('h')
      const e = rd(inner, cx, sc, hint)
      return `{ let ${x} = r.varint()?; if ${x} != 0 { ${T}::${camel(n.o.baseName)}(${x}.wrapping_sub(1)) } else { ${T}::${camel(n.o.otherwise.name)}(${needsBox(inner) ? `Box::new(${e})` : e}) } }`
    }
    case 'holderset': {
      const T = rtype(n, cx, hint); const x = fresh('h')
      return `{ let ${x} = r.varint()?; if ${x} == 0 { ${T}::${camel(n.o.base.name)}(${rd(node(n.o.base.type, cx.g), cx, sc, hint)}) } else { let ${x}n = count_of(${x} as i64 - 1)?; ${T}::${camel(n.o.otherwise.name)}(r.vec(${x}n, |r| Ok(${rd(node(n.o.otherwise.type, cx.g), cx, sc, hint)}))?) } }`
    }
    case 'switch': return rdSwitch(n, cx, sc, hint, rd)
    case 'container': return rdContainer(n, cx, sc, hint)
  }
  throw new Error('rd ' + n.k)
}
// generic over the source: read (rd) and from-JSON (fj) share the switch and container logic; src.fn(n, cx, sc, hint) gives an expression
function rdSwitch (n, cx, sc, hint, f, jexpr) {
  const T = rtype(n, cx, hint)
  const e = getField(n.o.compareTo, sc)
  const sh = switchShape(n, cx)
  const call = (t, h) => jexpr !== undefined ? f(node(t, cx.g), cx, sc, h, jexpr) : f(node(t, cx.g), cx, sc, h)
  if (sh.opt) {
    if (!sh.nonVoid.length) return '()'
    const gr = sh.nonVoid[0]; const inner = node(gr.t, cx.g)
    let c
    if (gr.isDefault) { const voidKeys = sh.voidGr ? sh.voidGr.keys : []; c = voidKeys.length ? `!(${cond(e, voidKeys, cx)})` : 'true' } else c = cond(e, gr.keys, cx)
    const v = call(gr.t, hint)
    return `if ${c} { Some(${needsBox(inner) ? `Box::new(${v})` : v}) } else { None }`
  }
  const sv = SWITCH_VARIANTS.get(n.t)
  let code = ''; let dflt = null
  for (const gr of sv.groups) {
    const inner = node(gr.t, cx.g)
    const v = inner.k === 'void' ? `${T}::${gr.variant}` : `${T}::${gr.variant}(${needsBox(inner) ? `Box::new(${call(gr.t, hint + gr.variant)})` : call(gr.t, hint + gr.variant)})`
    if (gr.isDefault) dflt = v
    if (gr.keys.length) code += `if ${cond(e, gr.keys, cx)} { ${v} } else `
  }
  return `{ ${code}{ ${dflt} } }`
}
function rdContainer (n, cx, sc, hint, jexpr) {
  const T = rtype(n, cx, hint)
  const scope = {}; const sc2 = [...sc, scope]
  const lets = []; const inits = []
  const jo = jexpr !== undefined ? fresh('jo') : null
  if (jo) lets.push(`let ${jo}: &Json = ${jexpr};`)
  for (const [i, f] of n.fields.entries()) {
    const fn = fieldRust(f, i)
    const v = fresh('v_')
    const fnode = node(f.type, cx.g)
    const h = hint + camel(f.name || 'anon')
    let expr
    if (jo) {
      if (f.anon) expr = fj(fnode, cx, sc2, h, jo)
      else expr = fj(fnode, cx, sc2, h, `${jo}.get(${lit(f.name)})`)
    } else expr = rd(fnode, cx, sc2, h)
    lets.push(`let ${v} = ${expr};`)
    inits.push(`${fn}: ${v}`)
    if (f.anon) {
      if (fnode.k === 'bitfield') for (const m of fnode.o) scope[m.name] = { v: `${v}.${snake(m.name)}`, n: { k: 'int' } }
      else if (fnode.k === 'container') throw new Error('anonymous container (inline) not supported')
    } else scope[f.name] = { v, n: fnode }
  }
  return `{ ${lets.join(' ')} ${T} { ${inits.join(', ')} } }`
}

// ---------- from JSON ----------
function fj (n, cx, sc, hint, j) {
  switch (n.k) {
    case 'void': return '()'
    case 'prim': return `${j}.${n.p === 'UUID' ? 'uuid' : 'j_' + n.p}()?`
    case 'string': return `${j}.string()?`
    case 'buffer': return `${j}.bytes()?`
    case 'nbt': return `Nbt::from_json(${j})?`
    case 'optnbt': return `if ${j}.absent() { None } else { Some(Nbt::from_json(${j})?) }`
    case 'named': return `${pathOf(n, cx.mod)}fj_${NAMEDinfo(n).fn}(${j})?`
    case 'array': case 'metaloop': case 'topbit': {
      const el = node(n.o.type, cx.g)
      if (n.k === 'array' && el.k === 'prim' && el.p === 'u8') return `${j}.arr()?.iter().map(|e| e.j_u8()).collect::<Res<Vec<u8>>>()?`
      return `${j}.arr()?.iter().map(|e| Ok(${fj(el, cx, sc, hint, 'e')})).collect::<Res<Vec<_>>>()?`
    }
    case 'option': {
      const inner = node(n.o, cx.g); const e = fj(inner, cx, sc, hint, j)
      return `if ${j}.absent() { None } else { Some(${needsBox(inner) ? `Box::new(${e})` : e}) }`
    }
    case 'mapper': { const T = rtype(n, cx, hint); return `${T}(${j}.mapped(${T}::NAMES)?)` }
    case 'bitflags': {
      const T = rtype(n, cx, hint)
      return `${T}(${j}.flags(&[${n.o.flags.map(lit).join(', ')}])?)`
    }
    case 'bitfield': {
      const T = rtype(n, cx, hint)
      return `${T} { ${n.o.map(f => `${snake(f.name)}: ${j}.get(${lit(f.name)}).j_i32()?`).join(', ')} }`
    }
    case 'holder': {
      const T = rtype(n, cx, hint); const inner = node(n.o.otherwise.type, cx.g)
      const e = fj(inner, cx, sc, hint, `${j}.get(${lit(n.o.otherwise.name)})`)
      return `if !${j}.get(${lit(n.o.baseName)}).absent() { ${T}::${camel(n.o.baseName)}(${j}.get(${lit(n.o.baseName)}).j_i32()?) } else { ${T}::${camel(n.o.otherwise.name)}(${needsBox(inner) ? `Box::new(${e})` : e}) }`
    }
    case 'holderset': {
      const T = rtype(n, cx, hint)
      const be = fj(node(n.o.base.type, cx.g), cx, sc, hint, `${j}.get(${lit(n.o.base.name)})`)
      const oe = fj(node(n.o.otherwise.type, cx.g), cx, sc, hint, 'e')
      return `if !${j}.get(${lit(n.o.base.name)}).absent() { ${T}::${camel(n.o.base.name)}(${be}) } else { ${T}::${camel(n.o.otherwise.name)}(${j}.get(${lit(n.o.otherwise.name)}).arr()?.iter().map(|e| Ok(${oe})).collect::<Res<Vec<_>>>()?) }`
    }
    case 'switch': return rdSwitch(n, cx, sc, hint, fj, j)
    case 'container': return rdContainer(n, cx, sc, hint, j)
  }
  throw new Error('fj ' + n.k)
}

// ---------- write (v: expression of type &T) ----------
function wr (n, cx, v, hint) {
  switch (n.k) {
    case 'void': return ''
    case 'prim': return `w.${n.p === 'UUID' ? 'uuid' : 'w_' + n.p}(*${v});`
    case 'string': return `w.w_string(${v});`
    case 'buffer': return n.countType ? `w.w_bytes_varint(${v});` : `w.extend_from_slice(${v});`
    case 'nbt': return `${v}.write(w);`
    case 'optnbt': return `match ${v} { Some(x) => x.write(w), None => w.push(0) }`
    case 'named': return `${pathOf(n, cx.mod)}wr_${NAMEDinfo(n).fn}(w, ${v});`
    case 'array': {
      const el = node(n.o.type, cx.g)
      const pre = n.o.countType ? `w.w_varint(${v}.len() as i32);` : ''
      if (el.k === 'prim' && el.p === 'u8') return `${pre} w.extend_from_slice(${v});`
      if (el.k === 'prim' && el.p === 'i8') return `${pre} w.extend(${v}.iter().map(|b| *b as u8));`
      const e = fresh('e')
      return `${pre} for ${e} in ${v}.iter() { ${wr(el, cx, e, hint)} }`
    }
    case 'metaloop': { const e = fresh('e'); return `for ${e} in ${v}.iter() { ${wr(node(n.o.type, cx.g), cx, e, hint)} } w.push(${n.o.endVal});` }
    case 'topbit': { const e = fresh('e'); const i = fresh('i'); const s = fresh('s'); return `for (${i}, ${e}) in ${v}.iter().enumerate() { let ${s} = w.len(); ${wr(node(n.o.type, cx.g), cx, e, hint)} if ${i} + 1 != ${v}.len() { if let Some(b) = w.get_mut(${s}) { *b |= 0x80; } } }` }
    case 'option': { const x = fresh('x'); return `match ${v} { Some(${x}) => { w.push(1); ${wr(node(n.o, cx.g), cx, x, hint)} } None => w.push(0) }` }
    case 'mapper': case 'bitflags': {
      const u = node(n.o.type, cx.g)
      return `w.w_${u.p}(${v}.0 as ${PRIM[u.p]});`
    }
    case 'bitfield': {
      const total = n.o.reduce((a, f) => a + f.size, 0); const bytes = Math.ceil(total / 8)
      let off = 0
      const parts = n.o.map(f => { const s = `put_bits(${bytes * 8}, ${off}, ${f.size}, ${v}.${snake(f.name)})`; off += f.size; return s })
      return `w.w_uint(${bytes}, ${parts.join(' | ')});`
    }
    case 'holder': {
      const T = rtype(n, cx, hint); const x = fresh('x')
      return `match ${v} { ${T}::${camel(n.o.baseName)}(${x}) => w.w_varint(${x}.wrapping_add(1)), ${T}::${camel(n.o.otherwise.name)}(${x}) => { w.push(0); ${wr(node(n.o.otherwise.type, cx.g), cx, x, hint)} } }`
    }
    case 'holderset': {
      const T = rtype(n, cx, hint); const x = fresh('x'); const e = fresh('e')
      return `match ${v} { ${T}::${camel(n.o.base.name)}(${x}) => { w.w_varint(0); ${wr(node(n.o.base.type, cx.g), cx, x, hint)} } ${T}::${camel(n.o.otherwise.name)}(${x}) => { w.w_varint(${x}.len() as i32 + 1); for ${e} in ${x}.iter() { ${wr(node(n.o.otherwise.type, cx.g), cx, e, hint)} } } }`
    }
    case 'switch': {
      const sh = switchShape(n, cx)
      if (sh.opt) {
        if (!sh.nonVoid.length) return ''
        const x = fresh('x')
        return `if let Some(${x}) = ${v} { ${wr(node(sh.nonVoid[0].t, cx.g), cx, x, hint)} }`
      }
      const T = rtype(n, cx, hint); const sv = SWITCH_VARIANTS.get(n.t)
      const arms = sv.groups.map(gr => { const inner = node(gr.t, cx.g); if (inner.k === 'void') return `${T}::${gr.variant} => {}`; const x = fresh('x'); return `${T}::${gr.variant}(${x}) => { ${wr(inner, cx, x, hint + gr.variant)} }` })
      return `match ${v} { ${arms.join(' ')} }`
    }
    case 'container': {
      rtype(n, cx, hint)
      const c = fresh('c')
      return `{ let ${c} = ${v}; ` + n.fields.map((f, i) => wr(node(f.type, cx.g), cx, `(&${c}.${fieldRust(f, i)})`, hint + camel(f.name || 'anon'))).join(' ') + ' }'
    }
  }
  throw new Error('wr ' + n.k)
}

// ---------- to JSON ----------
function tj (n, cx, v, hint) {
  switch (n.k) {
    case 'void': return 'Json::Null'
    case 'prim': return `j_${n.p === 'UUID' ? 'u128' : n.p}(*${v})`
    case 'string': return `Json::Str(${v}.clone())`
    case 'buffer': return `j_buf(${v})`
    case 'nbt': return `${v}.to_json()`
    case 'optnbt': return `match ${v} { Some(x) => x.to_json(), None => Json::Null }`
    case 'named': return `${pathOf(n, cx.mod)}tj_${NAMEDinfo(n).fn}(${v})`
    case 'array': case 'metaloop': case 'topbit': {
      const el = node(n.o.type, cx.g); const e = fresh('e')
      return `Json::Arr(${v}.iter().map(|${e}| ${tj(el, cx, e, hint)}).collect())`
    }
    case 'option': { const x = fresh('x'); return `match ${v} { Some(${x}) => ${tj(node(n.o, cx.g), cx, x, hint)}, None => Json::Null }` }
    case 'mapper': { const T = rtype(n, cx, hint); return `j_mapped(${v}.0, ${T}::NAMES)` }
    case 'bitflags': return `j_flags(${v}.0, &[${n.o.flags.map(lit).join(', ')}])`
    case 'bitfield': return `Json::Obj(vec![${n.o.map(f => `(${lit(f.name)}.into(), j_i32(${v}.${snake(f.name)}))`).join(', ')}])`
    case 'holder': {
      const T = rtype(n, cx, hint); const x = fresh('x')
      return `match ${v} { ${T}::${camel(n.o.baseName)}(${x}) => Json::Obj(vec![(${lit(n.o.baseName)}.into(), j_i32(*${x}))]), ${T}::${camel(n.o.otherwise.name)}(${x}) => Json::Obj(vec![(${lit(n.o.otherwise.name)}.into(), ${tj(node(n.o.otherwise.type, cx.g), cx, x, hint)})]) }`
    }
    case 'holderset': {
      const T = rtype(n, cx, hint); const x = fresh('x'); const e = fresh('e')
      return `match ${v} { ${T}::${camel(n.o.base.name)}(${x}) => Json::Obj(vec![(${lit(n.o.base.name)}.into(), ${tj(node(n.o.base.type, cx.g), cx, x, hint)})]), ${T}::${camel(n.o.otherwise.name)}(${x}) => Json::Obj(vec![(${lit(n.o.otherwise.name)}.into(), Json::Arr(${x}.iter().map(|${e}| ${tj(node(n.o.otherwise.type, cx.g), cx, e, hint)}).collect()))]) }`
    }
    case 'switch': {
      const sh = switchShape(n, cx)
      if (sh.opt) {
        if (!sh.nonVoid.length) return 'Json::Null'
        const x = fresh('x')
        return `match ${v} { Some(${x}) => ${tj(node(sh.nonVoid[0].t, cx.g), cx, x, hint)}, None => Json::Null }`
      }
      const T = rtype(n, cx, hint); const sv = SWITCH_VARIANTS.get(n.t)
      const arms = sv.groups.map(gr => { const inner = node(gr.t, cx.g); if (inner.k === 'void') return `${T}::${gr.variant} => Json::Null,`; const x = fresh('x'); return `${T}::${gr.variant}(${x}) => ${tj(inner, cx, x, hint + gr.variant)},` })
      return `match ${v} { ${arms.join(' ')} }`
    }
    case 'container': {
      rtype(n, cx, hint)
      const o = fresh('o')
      return `{ let mut ${o}: Vec<(String, Json)> = Vec::new(); ${tjInto(n, cx, v, hint, o)} Json::Obj(${o}) }`
    }
  }
  throw new Error('tj ' + n.k)
}
// push the fields of container n (value v: &T) into object o; anonymous members are flattened, absent (void/undefined) members skipped
function tjInto (n, cx, v, hint, o) {
  const c = fresh('c')
  let code = `let ${c} = ${v}; `
  for (const [i, f] of n.fields.entries()) {
    const fnode = node(f.type, cx.g); const fv = `${c}.${fieldRust(f, i)}`; const h = hint + camel(f.name || 'anon')
    if (f.anon) {
      if (fnode.k === 'bitfield') { for (const m of fnode.o) code += `${o}.push((${lit(m.name)}.into(), j_i32(${fv}.${snake(m.name)})));`; continue }
      if (fnode.k !== 'switch') throw new Error('anon ' + fnode.k)
      const sh = switchShape(fnode, cx)
      const inner = gr => node(gr.t, cx.g)
      if (sh.opt) {
        if (!sh.nonVoid.length) continue
        const x = fresh('x'); const nn = inner(sh.nonVoid[0])
        if (nn.k !== 'container') throw new Error('anon switch to non-container')
        code += `if let Some(${x}) = &${fv} { ${tjInto(nn, cx, x, h, o)} }`
      } else {
        const T = rtype(fnode, cx, h); const sv = SWITCH_VARIANTS.get(fnode.t)
        const arms = sv.groups.map(gr => { const nn = inner(gr); if (nn.k === 'void') return `${T}::${gr.variant} => {}`; const x = fresh('x'); return `${T}::${gr.variant}(${x}) => { ${tjInto(nn, cx, x, h + gr.variant, o)} }` })
        code += `match &${fv} { ${arms.join(' ')} }`
      }
      continue
    }
    const x = fresh('j')
    code += `let ${x} = ${tj(fnode, cx, '(&' + fv + ')', h)}; if !${x}.absent() { ${o}.push((${lit(f.name)}.into(), ${x})); }`
  }
  return code
}

function NAMEDinfo (n) { itemName(n); return NAMED.get(namedKey(n.name, n.scope)) }

// ---------- named items ----------
function genNamed (info) {
  const g = info.scope; const cx = { g, mod: modOf(g) }
  const n = node(info.def, g)
  const hint = info.name
  let T
  if (['container', 'bitfield', 'bitflags', 'mapper', 'switch', 'holder', 'holderset'].includes(n.k)) {
    // the item's own type takes the item's name (reserved by itemName)
    if (!DEFINED.has(n.t)) {
      USED_NAMES.get(modOf(g)).delete(info.name)
      T = defineAnon(n, cx, info.name)
      if (T !== info.name) throw new Error('name clash for ' + info.name + ' -> ' + T)
    } else T = DEFINED.get(n.t)
  } else {
    T = rtype(n, cx, hint + 'Entry')
    emit(g, `pub type ${info.name} = ${T};`)
    T = info.name
  }
  const guard = CYC_ANY.has(namedKey(info.src, g))
  const body = rd(n, cx, [], hint)
  emit(g, `pub fn rd_${info.fn}(r: &mut Reader) -> Res<${T}> { ${guard ? 'r.enter()?; ' : ''}let v = ${body}; ${guard ? 'r.leave(); ' : ''}Ok(v) }`)
  emit(g, `pub fn wr_${info.fn}(w: &mut Vec<u8>, v: &${T}) { ${wr(n, cx, 'v', hint)} }`)
  emit(g, `pub fn tj_${info.fn}(v: &${T}) -> Json { ${tj(n, cx, 'v', hint)} }`)
  emit(g, `pub fn fj_${info.fn}(j: &Json) -> Res<${T}> { ${guard ? 'let _d = json_depth()?; ' : ''}Ok(${fj(n, cx, [], hint, 'j')}) }`)
}

// ---------- packets ----------
const GROUP_SRC = []
for (const g of GROUPS) {
  const pk = g.types.packet
  const mapping = pk[1][0].type[1].mappings
  const sw = pk[1][1].type[1].fields
  const ents = Object.entries(mapping).map(([k, v]) => [hexdec(k), v])
  const vs = []; const dec = []; const ids = []; const names = []; const enc = []; const tjs = []; const fjs = []
  for (const [id, name] of ents) {
    const tname = sw[name]
    const V = camel(name)
    if (tname === undefined || tname === 'void') {
      vs.push(`    ${V},`)
      dec.push(`${id} => Packet::${V},`); ids.push(`Packet::${V} => ${id},`); names.push(`Packet::${V} => ${lit(name)},`)
      enc.push(`Packet::${V} => {}`); tjs.push(`Packet::${V} => Json::Null,`); fjs.push(`${lit(name)} => Packet::${V},`)
      continue
    }
    const n = node(tname, g)
    if (n.k !== 'named') throw new Error('packet type not named ' + tname)
    const info = NAMEDinfo(n)
    const path = pathOf(n, g.mod)
    vs.push(`    ${V}(${path}${info.name}),`)
    dec.push(`${id} => Packet::${V}(${path}rd_${info.fn}(&mut r)?),`)
    ids.push(`Packet::${V}(_) => ${id},`); names.push(`Packet::${V}(_) => ${lit(name)},`)
    enc.push(`Packet::${V}(p) => ${path}wr_${info.fn}(w, p),`)
    tjs.push(`Packet::${V}(p) => ${path}tj_${info.fn}(p),`)
    fjs.push(`${lit(name)} => Packet::${V}(${path}fj_${info.fn}(j)?),`)
  }
  GROUP_SRC.push({ g, src: `
#[derive(Clone, Debug, PartialEq)]
pub enum Packet {
${vs.join('\n')}
    /// An id outside the table: kept as its body bytes.
    Raw { id: i32, body: Vec<u8> },
}
impl Packet {
    pub const NAMES: &'static [(i32, &'static str)] = &[${ents.map(([id, v]) => `(${id}, ${lit(v)})`).join(', ')}];
    /// Decodes one packet body (after the id). A known id must consume the body exactly.
    pub fn decode(id: i32, body: &[u8]) -> Res<Packet> {
        let mut r = Reader::new(body);
        let p = match id { ${dec.join(' ')} _ => return Ok(Packet::Raw { id, body: body.to_vec() }) };
        r.finish()?;
        Ok(p)
    }
    pub fn id(&self) -> i32 { match self { ${ids.join(' ')} Packet::Raw { id, .. } => *id } }
    pub fn name(&self) -> &'static str { match self { ${names.join(' ')} Packet::Raw { .. } => "raw" } }
    /// Writes the body (without the id).
    pub fn write(&self, w: &mut Vec<u8>) { match self { ${enc.join(' ')} Packet::Raw { body, .. } => w.extend_from_slice(body) } }
    /// The params object of minecraft-protocol (Null for none).
    pub fn to_json(&self) -> Json { match self { ${tjs.join(' ')} Packet::Raw { .. } => Json::Null } }
    pub fn from_json(name: &str, j: &Json) -> Res<Packet> { Ok(match name { ${fjs.join(' ')} _ => return Err(Error::new(format!("unknown packet {name}"))) }) }
}` })
}
// generate queued named items (transitively)
for (let i = 0; i < QUEUE.length; i++) genNamed(QUEUE[i])

// ---------- output ----------
const mods = ['types', ...GROUPS.map(g => g.mod)]
let out = `// GENERATED by scripts/bot/gen_proto.js from minecraft-data ${label} protocol.json: do not edit.
// Protocol ${protoNum}. Types: module \`types\`; packets: one module per state and direction (\`<state>_c\` to the client, \`<state>_s\` to the server).
use super::super::codec::*;
use super::super::json::*;
use super::super::nbt::Nbt;
pub const PROTOCOL: i32 = ${protoNum};
pub const LABEL: &str = ${lit(label)};
`
for (const m of mods) {
  const g = GROUPS.find(x => x.mod === m)
  const items = ITEMS.get(m) || []
  const gs = GROUP_SRC.find(x => x.g.mod === m)
  out += `\npub mod ${m} {\n#![allow(unused_variables, unused_mut, unreachable_code, unused_imports, clippy::all)]\nuse super::super::super::codec::*;\nuse super::super::super::json::*;\nuse super::super::super::nbt::Nbt;\n${g ? `/// ${g.st} ${g.dir}\n` : ''}${items.join('\n')}\n${gs ? gs.src : ''}\n}\n`
}
fs.writeFileSync(outPath, out)
console.error(`wrote ${outPath}: ${out.length} bytes, ${QUEUE.length} named items, ${[...ITEMS.values()].reduce((a, x) => a + x.length, 0)} items`)
