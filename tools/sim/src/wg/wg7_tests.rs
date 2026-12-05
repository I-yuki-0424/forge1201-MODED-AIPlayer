//! Unit W7 tests: the whole FEATURES stage (units W3a, W3b, W4, W5, W7) against every oracle set under SIM_WG_ORACLE, with nothing masked
//! but the cells proven non-deterministic in vanilla (docs/proposed/fabric-engine/unit-W7.md): `ORACLE wg-all <set> <exact cells>/<cells>
//! (<chunks exact>/<chunks>)` per set and a total line. Details: W7_VERBOSE=1 (most frequent differences, per chunk counts, the structure
//! a differing cell lies in), W7_DEBUG=<set>:<cx>,<cz> (its differing cells), W7_ONLY=<set>[,<set>...] (only those sets).
use super::feature::bs::bs;
use super::feature::Decorator;
use super::structure::place::Placer;
use super::WorldGen;
use crate::json::{self, J};
use std::collections::BTreeMap;

fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }

/// Every oracle set: a directory below the root holding done.json (the set's name is its path below the root), sorted.
fn sets(root: &str) -> Vec<String> {
    fn walk(root: &str, rel: &str, out: &mut Vec<String>) {
        let d = if rel.is_empty() { root.to_string() } else { format!("{root}/{rel}") };
        if std::path::Path::new(&format!("{d}/done.json")).exists() { out.push(rel.to_string()); return; }
        let Ok(rd) = std::fs::read_dir(&d) else { return };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        for n in names { walk(root, &if rel.is_empty() { n } else { format!("{rel}/{n}") }, out); }
    }
    let mut v = vec![];
    walk(root, "", &mut v);
    v
}

/// Cells proven non-deterministic in vanilla (unit-W7.md, "Non-determinism"): (set, x, y, z). Empty while no set shows one.
const NONDET: &[(&str, i32, i32, i32)] = &[];

pub struct SetResult { pub line: String, pub exact: u64, pub cells: u64, pub chunks_exact: u64, pub chunks: u64 }

/// Decorates a set's chunks in its recorded featuresOrder with every structure (own beard, own starts) and compares every cell of every
/// requested chunk with the oracle's FEATURES dump.
fn set_oracle(root: &str, name: &str) -> Option<SetResult> {
    let dir = format!("{root}/{name}");
    let done = read(&format!("{dir}/done.json"))?;
    let seed: i64 = done.get("seed").s().parse().ok()?;
    let dim = done.get("dimension").s().to_string();
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, &dim, None).unwrap_or_else(|e| panic!("{name}: {e}"));
    let t0 = std::time::Instant::now();
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    let pl = Placer::new(&g);
    let order: Vec<(i32, i32)> = done.get("featuresOrder").arr().iter().map(|c| (c.at(0).i() as i32, c.at(1).i() as i32)).collect();
    for &(cx, cz) in &order { for dx in -1..=1 { for dz in -1..=1 {
        let k = (cx + dx, cz + dz);
        if !d.beards.contains_key(&k) { d.beards.insert(k, pl.st.beard(k.0, k.1)); }
    } } }
    d.structures = Some(pl);
    for &(cx, cz) in &order { d.decorate(cx, cz); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / order.len().max(1) as f64;
    let pl = d.structures.as_ref()?;
    let b = bs();
    let verbose = std::env::var("W7_VERBOSE").is_ok();
    let dbg = std::env::var("W7_DEBUG").unwrap_or_default();
    let (mut exact, mut cells, mut chunks_exact, mut chunks) = (0u64, 0u64, 0u64, 0u64);
    let mut pairs: BTreeMap<(String, String, String), u64> = BTreeMap::new();
    let mut per_chunk = vec![];
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/features/{cx}_{cz}.json")) else { continue };
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { continue };
        chunks += 1;
        let refs = pl.st.references(cx, cz);
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let secs = o.get("sections").arr();
        let mut bad = 0u64;
        let show = dbg == format!("{name}:{cx},{cz}");
        for (si, sec) in secs.iter().enumerate() { for i in 0..4096i32 {
            let (x, y, z) = ((cx << 4) + (i & 15), min_y + si as i32 * 16 + (i >> 8), (cz << 4) + ((i >> 4) & 15));
            if NONDET.iter().any(|&(s, a, b2, c2)| s == name && (a, b2, c2) == (x, y, z)) { continue; }
            let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize).copied().unwrap_or("?");
            cells += 1;
            let got = b.to_str(ch.get(x, y, z));
            if got == want { exact += 1; continue; }
            bad += 1;
            let inside = refs.iter().find(|s| s.pieces.iter().any(|p| super::structure::pieces::inside(&p.bb, (x, y, z))))
                .map_or("-".to_string(), |s| s.id.trim_start_matches("minecraft:").to_string());
            if show { println!("  DIFF {name} {x} {y} {z} want {want} got {got} in {inside}"); }
            *pairs.entry((inside, want.to_string(), got)).or_default() += 1;
        } }
        if bad == 0 { chunks_exact += 1; } else { per_chunk.push(format!("{cx},{cz}:{bad}")); }
    }
    if verbose {
        let mut v: Vec<_> = pairs.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for ((s, want, got), k) in v.iter().take(30) { println!("  {name} [{s}] want {want} got {got}: {k}"); }
        println!("  {name} chunks with differences: {}", per_chunk.join(" "));
        println!("  {name} {ms:.1} ms per decorated chunk ({dim})");
    }
    let line = format!("ORACLE wg-all {name} {exact}/{cells} ({chunks_exact}/{chunks})");
    Some(SetResult { line, exact, cells, chunks_exact, chunks })
}

#[test]
fn wg7_oracle_all_sets() {
    use std::io::Write;
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SKIP wg-all: SIM_WG_ORACLE unset"); return };
    let only: Vec<String> = std::env::var("W7_ONLY").map(|v| v.split(',').map(|s| s.to_string()).collect()).unwrap_or_default();
    let mut lines = vec![];
    let (mut e, mut c, mut ce, mut cn) = (0, 0, 0, 0);
    for s in sets(&root) {
        if !only.is_empty() && !only.contains(&s) { continue; }
        if let Some(r) = set_oracle(&root, &s) {
            e += r.exact; c += r.cells; ce += r.chunks_exact; cn += r.chunks;
            lines.push(r.line);
        }
    }
    if lines.is_empty() { println!("SKIP wg-all: no oracle set under {root}"); return; }
    lines.push(format!("ORACLE wg-all total {e}/{c} ({ce}/{cn}) {:.4} %", e as f64 * 100.0 / c.max(1) as f64));
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
}
