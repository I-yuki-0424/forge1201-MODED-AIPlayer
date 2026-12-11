//! Where local data lives (owner 2026-12-12: the code runs from any checkout with cargo only, no host paths). One root for cached worlds,
//! the corpus, the generation oracle and caches: AIP_DATA, else `$XDG_DATA_HOME/aip`, else `~/.local/share/aip`, else `<repo>/.data`.
//! Layout under it (the same as on the VPS, where AIP_DATA is the old data folder): `sim/worlds/<seed>/`, `corpus/`, `wg/oracle/`,
//! `t26/out/simrec/capture-1.21.1.jsonl`. scripts/env.sh resolves the same root for the scripts.
use std::path::PathBuf;

/// The data root (see the module doc); it need not exist.
pub fn data_root() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = env("AIP_DATA") { return d; }
    if let Some(x) = env("XDG_DATA_HOME") { return x.join("aip"); }
    if let Some(h) = env("HOME") { return h.join(".local/share/aip"); }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.data"))
}

/// A fixture path: the environment variable `var` when set, else `rel` under [`data_root`].
pub fn fixture(var: &str, rel: &str) -> String {
    std::env::var(var).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| data_root().join(rel).to_string_lossy().into_owned())
}
