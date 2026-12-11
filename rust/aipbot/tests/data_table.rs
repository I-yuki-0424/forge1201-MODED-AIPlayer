//! The native per-state table (`data::table_rows`) against the JS table (src/core/table.js `rows` with every contributor registered): flag words, number
//! columns (bit-equal) and collision boxes of every state.

mod data_common;

use aipbot::data::*;
use aipcore::flags;
use data_common::*;

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn f64_at(b: &[u8], i: usize) -> f64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[i..i + 8]);
    f64::from_le_bytes(a)
}

fn name_of(bit: u64) -> String {
    flags::NAMES
        .iter()
        .find(|(_, b)| *b == bit)
        .map_or_else(|| format!("{bit:#x}"), |(n, _)| (*n).to_string())
}

#[test]
fn rows_match_the_js_table() {
    let fx = fixture("data_rows.bin.gz");
    let n = u32_at(&fx, 0) as usize;
    let nboxes = u32_at(&fx, 4) as usize;
    let ints = 8;
    let nums = ints + n * 16;
    let boxes = nums + n * flags::NUMS * 8;
    assert_eq!(fx.len(), boxes + nboxes * 48);

    let reg = Registry::vanilla();
    let t = std::time::Instant::now();
    let rows = table_rows(&reg);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "data_table: table_rows {ms:.1} ms for {n} states ({} boxes shared, JS layout {nboxes})",
        rows.boxes.len() / 6
    );
    assert_eq!(rows.states(), n);
    let (mut flag_bad, mut num_bad, mut box_bad) = (0usize, 0usize, 0usize);
    let mut per_bit = std::collections::BTreeMap::<String, usize>::new();
    let mut checked_boxes = 0usize;
    // b2minea 538ef931: the needs-tool blocks take mineable/pickaxe, which renumbers the material indices (first appearance in state order):
    // DIG_MAT is compared by the material it names, the JS index through vanilla_material(minecraft-data's material); every other bit as is.
    let raw_mat: std::collections::HashMap<u32, String> = fixture_json("data_tables.json.gz")
        .get("blocks")
        .unwrap()
        .arr()
        .iter()
        .map(|b| {
            (
                b.get("id").unwrap().u32(),
                b.get("material").unwrap().str().to_string(),
            )
        })
        .collect();
    let dig_mat = |f: u64| (f >> flags::DIG_MAT_SHIFT & 15) as usize;
    let (mut js_mats, mut js_blocks) = (Vec::<String>::new(), std::collections::HashSet::new());
    for s in 0..n {
        let lo = u32_at(&fx, ints + s * 16);
        let hi = u32_at(&fx, ints + s * 16 + 4);
        let mut want = u64::from(lo) | u64::from(hi) << 32;
        let got = rows.flags(s as u32);
        let b = reg.block_of_state(s as u32).unwrap();
        let raw = &raw_mat[&b.id];
        if js_blocks.insert(b.id) && !js_mats.contains(raw) && js_mats.len() < table::DIG_MAX {
            js_mats.push(raw.clone());
        }
        let js_idx = js_mats
            .iter()
            .position(|m| m == raw)
            .unwrap_or(table::DIG_MAX);
        assert_eq!(
            dig_mat(want),
            js_idx,
            "state {s} ({}): JS material index",
            b.name
        );
        let rust_name = rows.dig.mats.get(dig_mat(got)).unwrap_or(&b.material);
        let js_name = js_mats.get(js_idx).map_or_else(
            || vanilla_material(raw.clone()),
            |m| vanilla_material(m.clone()),
        );
        assert_eq!(*rust_name, js_name, "state {s} ({}): material", b.name);
        let mat_mask = 15u64 << flags::DIG_MAT_SHIFT;
        want = want & !mat_mask | got & mat_mask;
        if got != want {
            flag_bad += 1;
            for b in 0..64 {
                if (got ^ want) >> b & 1 == 1 {
                    *per_bit.entry(name_of(1 << b)).or_default() += 1;
                }
            }
            if flag_bad < 6 {
                eprintln!(
                    "state {s} ({}): flags rust {got:#x} js {want:#x}",
                    reg.state_name(s as u32)
                );
            }
        }
        for c in 0..flags::NUMS {
            let w = f64_at(&fx, nums + (s * flags::NUMS + c) * 8);
            let g = rows.num(s as u32, c);
            if !same(g, w) {
                num_bad += 1;
                if num_bad < 6 {
                    eprintln!(
                        "state {s} ({}): num {c} rust {g} js {w}",
                        reg.state_name(s as u32)
                    );
                }
            }
        }
        let first = u32_at(&fx, ints + s * 16 + 8) as usize;
        let cnt = u32_at(&fx, ints + s * 16 + 12) as usize;
        let got: Vec<Box6> = rows.state_boxes(s as u32).collect();
        let ok = got.len() == cnt
            && got.iter().enumerate().all(|(k, b)| {
                (0..6).all(|j| same(b[j], f64_at(&fx, boxes + ((first + k) * 6 + j) * 8)))
            });
        if !ok {
            box_bad += 1;
            if box_bad < 6 {
                eprintln!(
                    "state {s} ({}): boxes differ ({} vs {cnt})",
                    reg.state_name(s as u32),
                    got.len()
                );
            }
        }
        checked_boxes += cnt;
    }
    println!("data_table: {n} states, {} words, {checked_boxes} boxes compared; flag mismatches {flag_bad} {per_bit:?}, number {num_bad}, boxes {box_bad}", n * (2 + flags::NUMS));
    assert_eq!((flag_bad, num_bad, box_bad), (0, 0, 0));

    // and aipcore accepts it
    let table = rows.table().unwrap();
    assert_eq!(table.len(), n);
    let stone = reg.block_by_name("stone").unwrap().default_state;
    assert!(table.has(stone, flags::FULL_CUBE | flags::W_SOLID));
    assert_eq!(table.shapes(stone), &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]);
}
