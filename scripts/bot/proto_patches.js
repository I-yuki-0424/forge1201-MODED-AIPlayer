// Corrections to minecraft-data's protocol.json where it disagrees with the real server (docs/proposed/bot-rust/proto-net.md, "Schema patches").
// Applied by scripts/bot/gen_proto.js (the Rust table) and scripts/bot/codec_fixtures.js (the JS codec that makes the fixtures), so both sides
// encode the same corrected schema. Each patch names the evidence; a patch that no longer matches stops the generator.
'use strict'

const PATCHES = {
  // 1.21.1 (minecraft-data 3.119.0): declare_recipes' recipe-type mapper still lists crafting_special_banneraddpattern, which 1.20.5 removed from
  // the recipe serializer registry; every later id is one too high. Evidence: the corpus (scripts/bot/corpus, 2026-12-01): minecraft-protocol
  // fails on every declare_recipes ("Missing characters in string"); with the entry removed all 1290 recipes of a Fabric 1.21.1 server decode,
  // 0 bytes left (rust/aipbot tests, corpus_l1).
  '1.21.1': [
    function recipeTypes (P) {
      const pk = P.play.toClient.types.packet_declare_recipes
      const rec = pk[1][0].type[1].type[1]
      const typeField = rec.find(f => f.name === 'type')
      const dataField = rec.find(f => f.name === 'data')
      const m = typeField.type[1].mappings
      if (m['11'] !== 'minecraft:crafting_special_banneraddpattern' || m['23'] !== 'minecraft:crafting_decorated_pot') throw new Error('patch recipeTypes: mapping changed, re-check it')
      const names = Object.keys(m).sort((a, b) => Number(a) - Number(b)).map(k => m[k]).filter(n => n !== 'minecraft:crafting_special_banneraddpattern')
      typeField.type[1].mappings = Object.fromEntries(names.map((n, i) => [String(i), n]))
      delete dataField.type[1].fields['minecraft:crafting_special_banneraddpattern']
    }
  ]
}

module.exports = function patch (version, P) {
  for (const f of PATCHES[version] || []) f(P)
  return P
}
