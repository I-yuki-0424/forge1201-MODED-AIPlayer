//! Registry parity against prismarine (fixtures: scripts/bot/data_fixtures.js): every table entry and every block state id of 1.21.1, field by field,
//! floats bit-equal; then the Registry's own API (state codec, lookups, extension, the server's data).

mod data_common;

use aipbot::data::*;
use data_common::*;

fn keys_within(o: &J, allowed: &[&str], what: &str) {
    for k in o.keys() {
        assert!(
            allowed.contains(&k),
            "{what}: field {k} is new in the data, the generator and Registry do not carry it"
        );
    }
}

fn bits(a: f64, b: f64, what: &str) {
    assert!(same(a, b), "{what}: {a} vs {b}");
}

#[test]
fn tables_match_prismarine_registry() {
    let t = fixture_json("data_tables.json.gz");
    let reg = Registry::vanilla();
    let mut compared = 0usize;

    // blocks
    let blocks = t.get("blocks").unwrap().arr();
    assert_eq!(blocks.len(), reg.block_count());
    for jb in blocks {
        keys_within(
            jb,
            &[
                "id",
                "name",
                "displayName",
                "hardness",
                "resistance",
                "stackSize",
                "diggable",
                "material",
                "transparent",
                "emitLight",
                "filterLight",
                "defaultState",
                "minStateId",
                "maxStateId",
                "states",
                "drops",
                "boundingBox",
                "harvestTools",
            ],
            "block",
        );
        let b = reg.block(jb.get("id").unwrap().u32()).unwrap();
        let w = &b.name;
        assert_eq!(&b.name, jb.get("name").unwrap().str());
        assert_eq!(b.display_name, jb.get("displayName").unwrap().str(), "{w}");
        bits(b.hardness, jb.get("hardness").unwrap().f64(), w);
        bits(b.resistance, jb.get("resistance").unwrap().f64(), w);
        assert_eq!(b.stack_size, jb.get("stackSize").unwrap().u32(), "{w}");
        assert_eq!(b.diggable, jb.get("diggable").unwrap().bool(), "{w}");
        // b2minea 538ef931: the needs-tool blocks take mineable/pickaxe (vanilla), not minecraft-data's incorrect_for_wooden_tool
        let want = vanilla_material(jb.get("material").unwrap().str().to_string());
        assert_eq!(b.material, want, "{w}");
        assert_eq!(b.transparent, jb.get("transparent").unwrap().bool(), "{w}");
        assert_eq!(
            u32::from(b.emit_light),
            jb.get("emitLight").unwrap().u32(),
            "{w}"
        );
        assert_eq!(
            u32::from(b.filter_light),
            jb.get("filterLight").unwrap().u32(),
            "{w}"
        );
        assert_eq!(
            b.default_state,
            jb.get("defaultState").unwrap().u32(),
            "{w}"
        );
        assert_eq!(b.min_state, jb.get("minStateId").unwrap().u32(), "{w}");
        assert_eq!(b.max_state, jb.get("maxStateId").unwrap().u32(), "{w}");
        assert_eq!(
            b.bounding_box.as_str(),
            jb.get("boundingBox").unwrap().str(),
            "{w}"
        );
        assert_eq!(b.drops, jb.get("drops").unwrap().u32s(), "{w}");
        match jb.get("harvestTools") {
            None => assert!(b.harvest_tools.is_none(), "{w}"),
            Some(h) => {
                let mut ids: Vec<u32> = h
                    .obj()
                    .iter()
                    .filter(|(_, v)| v.bool())
                    .map(|(k, _)| k.parse().unwrap())
                    .collect();
                ids.sort_unstable();
                assert_eq!(b.harvest_tools.as_deref(), Some(&ids[..]), "{w}");
            }
        }
        let states = jb.get("states").unwrap().arr();
        assert_eq!(b.props.len(), states.len(), "{w}");
        for (p, js) in b.props.iter().zip(states) {
            keys_within(js, &["name", "type", "num_values", "values"], "property");
            assert_eq!(p.name, js.get("name").unwrap().str());
            assert_eq!(
                p.num_values(),
                js.get("num_values").unwrap().u32(),
                "{w}.{}",
                p.name
            );
            let ty = js.get("type").unwrap().str();
            assert_eq!(
                match p.kind {
                    PropKind::Bool => "bool",
                    PropKind::Enum => "enum",
                    PropKind::Int => "int",
                },
                ty
            );
            match js.get("values") {
                None => assert!(p.values.is_empty()),
                Some(v) => assert_eq!(
                    p.values.iter().map(String::as_str).collect::<Vec<_>>(),
                    v.strs()
                ),
            }
        }
        compared += 1;
    }

    // items
    let items = t.get("items").unwrap().arr();
    assert_eq!(items.len(), reg.item_count());
    for ji in items {
        keys_within(
            ji,
            &[
                "id",
                "name",
                "displayName",
                "stackSize",
                "enchantCategories",
                "maxDurability",
                "repairWith",
            ],
            "item",
        );
        let i = reg.item(ji.get("id").unwrap().u32()).unwrap();
        assert_eq!(i.name, ji.get("name").unwrap().str());
        assert_eq!(i.display_name, ji.get("displayName").unwrap().str());
        assert_eq!(i.stack_size, ji.get("stackSize").unwrap().u32());
        assert_eq!(
            i.max_durability,
            ji.get("maxDurability").map(J::u32),
            "{}",
            i.name
        );
        let strs = |k: &str| {
            ji.get(k)
                .map(|v| v.strs().into_iter().map(str::to_string).collect::<Vec<_>>())
        };
        assert_eq!(
            i.enchant_categories,
            strs("enchantCategories"),
            "{}",
            i.name
        );
        assert_eq!(i.repair_with, strs("repairWith"), "{}", i.name);
        compared += 1;
    }

    // entities
    let ents = t.get("entities").unwrap().arr();
    assert_eq!(ents.len(), reg.entity_count());
    for je in ents {
        keys_within(
            je,
            &[
                "id",
                "internalId",
                "name",
                "displayName",
                "width",
                "height",
                "type",
                "category",
                "metadataKeys",
            ],
            "entity",
        );
        let e = reg.entity(je.get("id").unwrap().u32()).unwrap();
        assert_eq!(e.internal_id, je.get("internalId").unwrap().u32());
        assert_eq!(e.name, je.get("name").unwrap().str());
        assert_eq!(e.display_name, je.get("displayName").unwrap().str());
        bits(e.width, je.get("width").unwrap().f64(), &e.name);
        bits(e.height, je.get("height").unwrap().f64(), &e.name);
        assert_eq!(e.kind, je.get("type").unwrap().str());
        assert_eq!(e.category, je.get("category").unwrap().str());
        assert_eq!(
            e.metadata_keys
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            je.get("metadataKeys").unwrap().strs()
        );
        compared += 1;
    }

    // enchantments
    let ench = t.get("enchantments").unwrap().arr();
    assert_eq!(ench.len(), reg.enchantments().len());
    for (e, je) in reg.enchantments().iter().zip(ench) {
        keys_within(
            je,
            &[
                "id",
                "name",
                "displayName",
                "maxLevel",
                "minCost",
                "maxCost",
                "treasureOnly",
                "curse",
                "exclude",
                "category",
                "weight",
                "tradeable",
                "discoverable",
            ],
            "enchantment",
        );
        assert_eq!(e.id, je.get("id").unwrap().u32());
        assert_eq!(e.name, je.get("name").unwrap().str());
        assert_eq!(e.display_name, je.get("displayName").unwrap().str());
        assert_eq!(e.max_level, je.get("maxLevel").unwrap().u32());
        for (got, k) in [(e.min_cost, "minCost"), (e.max_cost, "maxCost")] {
            bits(got.0, je.get(k).unwrap().get("a").unwrap().f64(), k);
            bits(got.1, je.get(k).unwrap().get("b").unwrap().f64(), k);
        }
        assert_eq!(
            (e.treasure_only, e.curse, e.tradeable, e.discoverable),
            (
                je.get("treasureOnly").unwrap().bool(),
                je.get("curse").unwrap().bool(),
                je.get("tradeable").unwrap().bool(),
                je.get("discoverable").unwrap().bool()
            )
        );
        assert_eq!(
            e.exclude.iter().map(String::as_str).collect::<Vec<_>>(),
            je.get("exclude").unwrap().strs()
        );
        assert_eq!(e.category, je.get("category").unwrap().str());
        assert_eq!(e.weight, je.get("weight").unwrap().u32());
        compared += 1;
    }

    // foods
    let foods = t.get("foods").unwrap().arr();
    assert_eq!(foods.len(), reg.foods().count());
    for jf in foods {
        keys_within(
            jf,
            &[
                "id",
                "name",
                "stackSize",
                "displayName",
                "foodPoints",
                "saturation",
                "effectiveQuality",
                "saturationRatio",
            ],
            "food",
        );
        let f = reg.food(jf.get("id").unwrap().u32()).unwrap();
        assert_eq!(f.name, jf.get("name").unwrap().str());
        assert_eq!(f.stack_size, jf.get("stackSize").unwrap().u32());
        assert_eq!(f.display_name, jf.get("displayName").unwrap().str());
        bits(f.food_points, jf.get("foodPoints").unwrap().f64(), &f.name);
        bits(f.saturation, jf.get("saturation").unwrap().f64(), &f.name);
        bits(
            f.effective_quality,
            jf.get("effectiveQuality").unwrap().f64(),
            &f.name,
        );
        bits(
            f.saturation_ratio,
            jf.get("saturationRatio").unwrap().f64(),
            &f.name,
        );
        compared += 1;
    }

    // effects
    let effects = t.get("effects").unwrap().arr();
    assert_eq!(effects.len(), reg.effects().len());
    for je in effects {
        keys_within(je, &["id", "name", "displayName", "type"], "effect");
        let e = reg.effect(je.get("id").unwrap().u32()).unwrap();
        assert_eq!(
            (e.name.as_str(), e.display_name.as_str(), e.kind.as_str()),
            (
                je.get("name").unwrap().str(),
                je.get("displayName").unwrap().str(),
                je.get("type").unwrap().str()
            )
        );
        compared += 1;
    }

    // biomes
    let biomes = t.get("biomes").unwrap().arr();
    assert_eq!(biomes.len(), reg.biomes().len());
    for jb in biomes {
        keys_within(
            jb,
            &[
                "id",
                "name",
                "category",
                "temperature",
                "has_precipitation",
                "dimension",
                "displayName",
                "color",
            ],
            "biome",
        );
        let b = reg
            .biomes()
            .iter()
            .find(|b| b.id == jb.get("id").unwrap().u32())
            .unwrap();
        assert_eq!(b.name, jb.get("name").unwrap().str());
        assert_eq!(b.category, jb.get("category").unwrap().str());
        bits(b.temperature, jb.get("temperature").unwrap().f64(), &b.name);
        assert_eq!(
            b.has_precipitation,
            jb.get("has_precipitation").unwrap().bool()
        );
        assert_eq!(b.dimension, jb.get("dimension").unwrap().str());
        assert_eq!(b.display_name, jb.get("displayName").unwrap().str());
        assert_eq!(i64::from(b.color), jb.get("color").unwrap().i64());
        compared += 1;
    }

    // attributes
    let attrs = t.get("attributes").unwrap().arr();
    assert_eq!(attrs.len(), reg.attributes().len());
    for ja in attrs {
        keys_within(
            ja,
            &["name", "resource", "min", "max", "default"],
            "attribute",
        );
        let a = reg
            .attribute_by_name(ja.get("name").unwrap().str())
            .unwrap();
        assert_eq!(a.resource, ja.get("resource").unwrap().str());
        bits(a.min, ja.get("min").unwrap().f64(), &a.name);
        bits(a.max, ja.get("max").unwrap().f64(), &a.name);
        bits(a.default, ja.get("default").unwrap().f64(), &a.name);
        assert_eq!(reg.attribute_by_resource(&a.resource).unwrap().name, a.name);
        compared += 1;
    }

    // materials
    let mats = t.get("materials").unwrap().obj();
    assert_eq!(mats.len(), reg.material_names().count());
    for (name, m) in mats {
        let got = reg.material(name).unwrap();
        let want: Vec<(u32, f64)> = m
            .obj()
            .iter()
            .map(|(k, v)| (k.parse().unwrap(), v.f64()))
            .collect();
        assert_eq!(got.len(), want.len(), "{name}");
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(g.0, w.0, "{name}");
            bits(g.1, w.1, name);
        }
        compared += 1;
    }

    // recipes
    let recipes = t.get("recipes").unwrap().obj();
    assert_eq!(recipes.len(), reg.recipes().count());
    for (key, list) in recipes {
        let got = reg.recipes_for(key.parse().unwrap());
        assert_eq!(got.len(), list.arr().len(), "recipes of {key}");
        for (r, jr) in got.iter().zip(list.arr()) {
            keys_within(jr, &["inShape", "ingredients", "result"], "recipe");
            assert_eq!(
                r.result_id,
                jr.get("result").unwrap().get("id").unwrap().u32()
            );
            assert_eq!(
                r.result_count,
                jr.get("result").unwrap().get("count").unwrap().u32()
            );
            match (&r.shape, jr.get("inShape"), jr.get("ingredients")) {
                (RecipeShape::Shaped { rows, cols, cells }, Some(s), None) => {
                    assert_eq!(*rows as usize, s.arr().len());
                    let flat: Vec<i32> = s
                        .arr()
                        .iter()
                        .flat_map(|row| {
                            row.arr()
                                .iter()
                                .map(|c| if c.is_null() { -1 } else { c.i64() as i32 })
                        })
                        .collect();
                    assert_eq!(*cols as usize * *rows as usize, flat.len());
                    assert_eq!(cells, &flat);
                }
                (RecipeShape::Shapeless(v), None, Some(i)) => assert_eq!(
                    v,
                    &i.arr().iter().map(|c| c.i64() as i32).collect::<Vec<_>>()
                ),
                other => panic!("recipe shape mismatch for {key}: {other:?}"),
            }
            compared += 1;
        }
    }

    // name maps agree with prismarine's
    let by = t.get("byName").unwrap();
    for (n, id) in by.get("blocks").unwrap().obj() {
        assert_eq!(reg.block_id(n), Some(id.u32()));
        assert_eq!(reg.block_id(&format!("minecraft:{n}")), Some(id.u32()));
    }
    for (n, id) in by.get("items").unwrap().obj() {
        assert_eq!(reg.item_id(n), Some(id.u32()));
    }
    for (n, id) in by.get("entities").unwrap().obj() {
        assert_eq!(reg.entity_id(n), Some(id.u32()));
    }
    for (n, id) in by.get("effects").unwrap().obj() {
        assert_eq!(reg.effect_by_name(n).map(|e| e.id), Some(id.u32()));
    }
    for (n, id) in by.get("enchantments").unwrap().obj() {
        assert_eq!(reg.enchantment_by_name(n).map(|e| e.id), Some(id.u32()));
    }
    for (n, res) in by.get("attributes").unwrap().obj() {
        assert_eq!(
            reg.attribute_by_name(n).map(|a| a.resource.as_str()),
            Some(res.str())
        );
    }
    assert_eq!(reg.block_id("no_such_block"), None);
    println!("data_registry: {compared} table entries compared");
    assert!(compared > 4000);
}

#[test]
fn every_state_matches_prismarine_block() {
    let fx = fixture_json("data_states.json.gz");
    let reg = Registry::vanilla();
    let max = fx.get("maxState").unwrap().u32();
    assert_eq!(reg.state_count(), max + 1);
    let mut n = 0usize;
    let mut boxes = 0usize;
    for row in fx.get("rows").unwrap().arr() {
        let r = row.arr();
        let s = r[0].u32();
        if r.len() == 1 {
            // a state id past the end: prismarine gives a nameless block
            assert!(reg.block_of_state(s).is_none(), "state {s}");
            assert_eq!(reg.state_name(s), "");
            assert!(reg.shapes(s).is_none() && reg.state_properties(s).is_none());
            continue;
        }
        let b = reg.block_of_state(s).unwrap_or_else(|| panic!("state {s}"));
        assert_eq!(b.name, r[1].str(), "state {s}");
        assert_eq!(reg.state_name(s), b.name);
        // properties as prismarine's getProperties (booleans as booleans, the rest strings). prismarine fills the object from the last property to the
        // first, so its key order is reversed against the declaration order the Registry keeps: compared by name, and the order checked on its own.
        let props = reg.state_properties(s).unwrap();
        let want = r[2].arr();
        assert_eq!(props.len(), want.len(), "state {s} {}", b.name);
        let rev: Vec<&str> = props.iter().rev().map(|(k, _)| *k).collect();
        assert_eq!(
            rev,
            want.iter().map(|w| w.arr()[0].str()).collect::<Vec<_>>(),
            "state {s} property order"
        );
        for (k, v) in props.iter() {
            let w = want.iter().find(|w| w.arr()[0].str() == *k).unwrap().arr();
            match (&w[1], v) {
                (J::Bool(x), PropValue::Bool(y)) => assert_eq!(x, y, "state {s} {k}"),
                (J::Str(x), PropValue::Str(y)) => assert_eq!(x, y, "state {s} {k}"),
                other => panic!("state {s} {k}: {other:?}"),
            }
            assert_eq!(reg.state_property(s, k), Some(*v));
        }
        // the codec round trip
        let texts: Vec<(&str, &str)> = props.iter().map(|(k, v)| (*k, v.text())).collect();
        assert_eq!(
            reg.state_from_properties(b.id, &texts).unwrap(),
            s,
            "state {s} {}",
            b.name
        );
        // block fields as prismarine-block's Block copies them
        bits(b.hardness, r[3].f64(), &b.name);
        assert_eq!(b.diggable, r[4].bool());
        match &r[5] {
            J::Null => assert!(b.harvest_tools.is_none()),
            h => {
                let mut ids = h.u32s();
                ids.sort_unstable();
                assert_eq!(b.harvest_tools.as_deref(), Some(&ids[..]), "{}", b.name);
            }
        }
        // b2minea 538ef931: the needs-tool blocks take mineable/pickaxe (vanilla), not minecraft-data's incorrect_for_wooden_tool
        assert_eq!(b.material, vanilla_material(r[6].str().to_string()));
        assert_eq!(b.transparent, r[7].bool());
        assert_eq!(b.bounding_box.as_str(), r[8].str());
        match (&r[9], reg.shapes(s)) {
            (J::Null, got) => assert!(got.is_none(), "state {s}"),
            (J::Arr(want), Some(got)) => {
                assert_eq!(want.len(), got.len(), "state {s} {}", b.name);
                for (w, g) in want.iter().zip(got) {
                    assert_eq!(w.arr().len(), 6);
                    for (gv, wv) in g.iter().zip(w.arr()) {
                        bits(*gv, wv.f64(), &format!("state {s} {} box", b.name));
                    }
                    boxes += 1;
                }
            }
            other => panic!("state {s} shapes: {other:?}"),
        }
        assert_eq!(b.id, r[10].u32());
        assert_eq!(s - b.min_state, r[11].u32(), "metadata");
        n += 1;
    }
    println!("data_registry: {n} states, {boxes} boxes compared");
    assert_eq!(n, 26684);
}

#[test]
fn state_codec_and_lookups() {
    let reg = Registry::vanilla();
    let stairs = reg.block_by_name("minecraft:oak_stairs").unwrap();
    assert_eq!(stairs.default_state, 2885);
    let s = reg
        .state_from_properties(
            stairs.id,
            &[
                ("facing", "south"),
                ("half", "bottom"),
                ("shape", "straight"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();
    assert_eq!(
        reg.state_property(s, "facing"),
        Some(PropValue::Str("south"))
    );
    assert_eq!(
        reg.state_property(s, "waterlogged"),
        Some(PropValue::Bool(false))
    );
    assert_eq!(reg.state_property(s, "nope"), None);
    // a property left out takes its first value (prismarine's fromProperties), the default state is separate
    let first = reg.state_from_properties(stairs.id, &[]).unwrap();
    assert_eq!(first, stairs.min_state);
    assert!(reg
        .state_from_properties(stairs.id, &[("facing", "up")])
        .is_err());
    assert!(reg
        .state_from_properties(stairs.id, &[("zzz", "up")])
        .is_err());
    // states are looked up through blocks, whatever their ids: the stone block by name
    let stone = reg.block_by_name("stone").unwrap();
    assert_eq!(reg.block_of_state(stone.min_state).unwrap().name, "stone");
    assert_eq!(
        reg.shapes(stone.default_state).unwrap(),
        &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]][..]
    );
    assert_eq!(
        reg.shapes(reg.block_by_name("air").unwrap().default_state)
            .unwrap()
            .len(),
        0
    );
    // harvest rule
    let pick = reg.item_id("iron_pickaxe").unwrap();
    assert!(
        reg.can_harvest(stone, Some(pick))
            && !reg.can_harvest(stone, None)
            && !reg.can_harvest(stone, Some(0))
    );
    assert!(reg.can_harvest(reg.block_by_name("dirt").unwrap(), None));
    // the biome and attribute lookups the client needs
    assert_eq!(reg.biome_name(0), Some("badlands"));
    assert_eq!(
        reg.attribute_by_resource("minecraft:generic.movement_speed")
            .unwrap()
            .name,
        "movementSpeed"
    );
    assert_eq!(reg.entity_by_name("player").unwrap().id, 128);
    assert_eq!(reg.version(), "1.21.1");
}

#[test]
fn vanilla_is_cheap() {
    let t = std::time::Instant::now();
    let reg = Registry::vanilla();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Registry::vanilla() {ms:.1} ms, {} blocks, {} states, {} shapes, {} items",
        reg.block_count(),
        reg.state_count(),
        reg.shape_count(),
        reg.item_count()
    );
    assert!(ms < 500.0);
}

#[test]
fn extension_by_ids_not_by_code() {
    // a registry source later appends blocks, items and entities through the same API; nothing refers to vanilla ids
    let mut reg = Registry::vanilla();
    let base = reg.state_count();
    let nb = reg.block_count() as u32;
    let slab = reg.add_shape(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]);
    let def = BlockDef {
        id: nb,
        name: "create:test_casing".into(),
        display_name: "Casing".into(),
        hardness: 2.0,
        resistance: 3.0,
        stack_size: 64,
        diggable: true,
        material: "mineable/pickaxe".into(),
        transparent: false,
        emit_light: 0,
        filter_light: 15,
        min_state: base,
        max_state: base + 3,
        default_state: base,
        bounding_box: BoundingBox::Block,
        props: vec![
            Property {
                name: "lit".into(),
                kind: PropKind::Bool,
                values: vec![],
            },
            Property {
                name: "axis".into(),
                kind: PropKind::Enum,
                values: vec!["x".into(), "z".into()],
            },
        ],
        harvest_tools: None,
        drops: vec![],
    };
    reg.add_block(def.clone(), BlockShapes::Same(slab)).unwrap();
    assert_eq!(reg.block_id("create:test_casing"), Some(nb));
    assert_eq!(reg.state_count(), base + 4);
    let s = reg
        .state_from_properties(nb, &[("lit", "false"), ("axis", "z")])
        .unwrap();
    assert_eq!(s, base + 3);
    assert_eq!(
        reg.state_properties(s).unwrap(),
        vec![
            ("lit", PropValue::Bool(false)),
            ("axis", PropValue::Str("z"))
        ]
    );
    assert_eq!(
        reg.shapes(s).unwrap(),
        &[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]][..]
    );
    // the same id, name or states again are refused
    assert!(reg.add_block(def.clone(), BlockShapes::Unknown).is_err());
    let mut other = def.clone();
    other.id += 1;
    other.name = "create:other".into();
    assert!(
        reg.add_block(other.clone(), BlockShapes::Unknown).is_err(),
        "overlapping states"
    );
    other.min_state = base + 4;
    other.max_state = base + 7;
    other.default_state = base + 4;
    assert!(
        reg.add_block(other.clone(), BlockShapes::PerState(vec![0, 0]))
            .is_err(),
        "wrong shape count"
    );
    assert!(
        reg.add_block(other.clone(), BlockShapes::Same(9_999_999))
            .is_err(),
        "unknown shape"
    );
    reg.add_block(other, BlockShapes::Unknown).unwrap();
    assert!(reg.shapes(base + 5).is_none());
    // a property list that does not make the state count is refused
    let mut bad = def;
    bad.id += 5;
    bad.name = "create:bad".into();
    bad.min_state = base + 100;
    bad.max_state = base + 101;
    bad.default_state = base + 100;
    assert!(reg.add_block(bad, BlockShapes::Unknown).is_err());
    // items and entities
    let ni = reg.item_count() as u32;
    let item = ItemDef {
        id: ni,
        name: "create:wrench".into(),
        display_name: "Wrench".into(),
        stack_size: 1,
        max_durability: Some(10),
        enchant_categories: None,
        repair_with: None,
    };
    reg.add_item(item.clone()).unwrap();
    assert_eq!(reg.item_id("create:wrench"), Some(ni));
    assert!(reg.add_item(item).is_err());
    let ne = reg.entity_count() as u32;
    reg.add_entity(EntityDef {
        id: ne,
        internal_id: ne,
        name: "create:seat".into(),
        display_name: "Seat".into(),
        width: 0.5,
        height: 0.5,
        kind: "other".into(),
        category: "UNKNOWN".into(),
        metadata_keys: vec![],
    })
    .unwrap();
    assert_eq!(reg.entity(ne).unwrap().name, "create:seat");
    // vanilla is untouched
    assert_eq!(reg.block_id("stone"), Some(1));
}

#[test]
fn server_data_dimension_biome_tags() {
    fn net_nbt(min_y: i32, height: i32) -> Vec<u8> {
        let mut b = vec![10u8];
        for (k, v) in [("min_y", min_y), ("height", height)] {
            b.push(3);
            b.extend((k.len() as u16).to_be_bytes());
            b.extend(k.as_bytes());
            b.extend(v.to_be_bytes());
        }
        b.push(0);
        b
    }
    let mut reg = Registry::vanilla();
    assert!(reg.dimension_type(0).is_none() && reg.dynamic("dimension_type").is_none());
    reg.apply_registry_data(&RegistryData {
        registry: "minecraft:dimension_type".into(),
        entries: vec![
            ("minecraft:overworld".into(), Some(net_nbt(-64, 384))),
            ("minecraft:the_nether".into(), Some(net_nbt(0, 256))),
            ("minecraft:keys_only".into(), None),
        ],
    });
    reg.apply_registry_data(&RegistryData {
        registry: "minecraft:worldgen/biome".into(),
        entries: vec![
            ("minecraft:the_void".into(), None),
            ("minecraft:plains".into(), None),
        ],
    });
    let ow = reg.dimension_type_by_name("minecraft:overworld").unwrap();
    assert_eq!((ow.min_y, ow.height), (-64, 384));
    assert_eq!(reg.dimension_type(1).unwrap().height, 256);
    assert!(reg.dimension_type(2).is_none() && reg.dimension_type(3).is_none());
    // the server's biome numbering replaces minecraft-data's
    assert_eq!(reg.biome_name(1), Some("plains"));
    assert_eq!(
        reg.dynamic("worldgen/biome").unwrap().index_of("plains"),
        Some(1)
    );
    let pick = reg.block_id("stone").unwrap();
    reg.apply_tags(&[TagSet {
        registry: "minecraft:block".into(),
        tags: vec![("minecraft:mineable/pickaxe".into(), vec![pick, 3])],
    }]);
    assert!(
        reg.tags().contains("block", "mineable/pickaxe", pick)
            && !reg.tags().contains("block", "mineable/axe", pick)
    );
}
