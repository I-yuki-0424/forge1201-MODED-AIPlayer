//! Unit speed (docs/proposed/sim-real/unit-speed.md): SIM_SRC_HASH, a hash of every file under src/ and data/, keys the generation cache
//! (wg/gcache.rs) so that a cached CARVERS chunk is only reused by the very code and data that made it.
use std::path::Path;

fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, out); } else { out.push(p); }
    }
}

fn main() {
    let mut files = vec![];
    for d in ["src", "data"] { walk(Path::new(d), &mut files); println!("cargo:rerun-if-changed={d}"); }
    files.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: &[u8]| { for &x in b { h ^= x as u64; h = h.wrapping_mul(0x100000001b3); } };
    for f in &files {
        eat(f.to_string_lossy().as_bytes());
        eat(&std::fs::read(f).unwrap_or_default());
    }
    println!("cargo:rustc-env=SIM_SRC_HASH={h:016x}");
}
