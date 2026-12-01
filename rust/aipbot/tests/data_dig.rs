//! Dig time: prismarine-block's `digTime` over a grid (blocks x tools x creative/water/ground flags x enchantments/effects), exact; and
//! src/native/dig.js `destroyJs` against aipcore::dig fed through the native table and its dig indices.

mod data_common;

use aipbot::data::*;
use aipcore::{dig, flags};
use data_common::*;

#[test]
fn dig_time_matches_prismarine_digtime() {
    let fx = fixture_json("data_dig.json.gz");
    let reg = Registry::vanilla();
    type Case = (bool, bool, bool, Vec<(String, i32)>, Vec<(u32, i32)>);
    let cases: Vec<Case> = fx
        .get("cases")
        .unwrap()
        .arr()
        .iter()
        .map(|c| {
            let c = c.arr();
            let ench = c[3]
                .arr()
                .iter()
                .map(|e| {
                    (
                        e.get("name").unwrap().str().to_string(),
                        e.get("lvl").unwrap().i64() as i32,
                    )
                })
                .collect();
            let eff = c[4]
                .arr()
                .iter()
                .map(|e| (e.arr()[0].u32(), e.arr()[1].i64() as i32))
                .collect();
            (c[0].bool(), c[1].bool(), c[2].bool(), ench, eff)
        })
        .collect();
    let (mut n, mut inf, mut zero, mut mismatches) = (0usize, 0usize, 0usize, 0usize);
    for row in fx.get("rows").unwrap().arr() {
        let r = row.arr();
        let block = reg.block_by_name(r[0].str()).unwrap();
        let held = if r[1].is_null() {
            None
        } else {
            Some(r[1].u32())
        };
        let full = r[2].u32() == 1;
        let vals = r[3].arr();
        // which cases the row holds: the first 5 are the flags with no modifiers, then flags x modifiers
        let idxs: Vec<usize> = if full {
            (5..cases.len()).collect()
        } else {
            (0..5).collect()
        };
        assert_eq!(idxs.len(), vals.len());
        for (ci, jv) in idxs.iter().zip(vals) {
            let (creative, in_water, not_on_ground, ench, eff) = &cases[*ci];
            let e: Vec<(&str, i32)> = ench.iter().map(|(n, l)| (n.as_str(), *l)).collect();
            let q = DigQuery {
                held,
                creative: *creative,
                in_water: *in_water,
                not_on_ground: *not_on_ground,
                enchantments: &e,
                effects: eff,
            };
            let got = dig_time(&reg, block, &q);
            let want = jv.f64();
            if !same(got, want) {
                mismatches += 1;
                if mismatches < 10 {
                    eprintln!(
                        "{} held {held:?} case {ci}: rust {got} js {want}",
                        block.name
                    );
                }
            }
            n += 1;
            inf += usize::from(want.is_infinite());
            zero += usize::from(want == 0.0);
        }
    }
    println!("data_dig: {n} digTime values compared ({inf} never, {zero} instant), {mismatches} mismatches");
    assert_eq!(mismatches, 0);
    assert!(n > 100_000);
}

#[test]
fn destroy_through_the_native_table_matches_js() {
    let fx = fixture_json("data_destroy.json.gz");
    let reg = Registry::vanilla();
    let rows = table_rows(&reg);
    let table = rows.table().unwrap();
    // no material or harvest set may have been left unindexed on vanilla
    assert!(
        rows.dig.mats.len() < table::DIG_MAX && rows.dig.sets.len() < table::DIG_MAX,
        "{} materials {} sets",
        rows.dig.mats.len(),
        rows.dig.sets.len()
    );
    let qs = fx.get("q").unwrap().arr();
    let (mut n, mut mismatches) = (0usize, 0usize);
    for row in fx.get("rows").unwrap().arr() {
        let r = row.arr();
        let state = r[0].u32();
        let held = if r[1].is_null() {
            None
        } else {
            Some(r[1].u32())
        };
        let (speed, mask) = rows.dig.tool(&reg, held);
        for (q, want) in qs.iter().zip(r[2].arr()) {
            let q = q.arr();
            let p = dig::Params {
                harvest: mask,
                efficiency: q[0].f64(),
                haste: q[1].f64(),
                fatigue: q[2].f64(),
                scale: (!q[3].is_null()).then(|| q[3].f64()),
                submerged: (!q[4].is_null()).then(|| q[4].f64()),
                eye_in_water: q[5].bool(),
                aqua_affinity: q[6].bool(),
                on_ground: q[7].bool(),
                speed: &speed,
            };
            let got = dig::destroy(&table, state, &p).unwrap();
            let w = want.arr();
            let ok = same(got.progress, w[0].f64())
                && same(got.ticks, w[1].f64())
                && got.correct_tool == w[2].bool()
                && same(got.speed, w[3].f64());
            if !ok {
                mismatches += 1;
                if mismatches < 10 {
                    eprintln!(
                        "state {state} ({}) held {held:?} q {q:?}: rust {got:?} js {w:?}",
                        reg.state_name(state)
                    );
                }
            }
            n += 1;
        }
    }
    println!(
        "data_dig: {n} destroyJs results compared through aipcore::dig, {mismatches} mismatches"
    );
    assert_eq!(mismatches, 0);
    assert!(n > 10_000);
    // the dig bits really come from the Registry's indices
    let stone = reg.block_by_name("stone").unwrap().default_state;
    let mi = ((rows.flags(stone) >> flags::DIG_MAT_SHIFT) & 15) as usize;
    assert_eq!(rows.dig.mats[mi], "mineable/pickaxe");
}
