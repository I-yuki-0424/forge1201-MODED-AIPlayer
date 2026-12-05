//! The learned classifier's input (CIRCUIT-CLASSES-v1 section 6): a blueprint or the samples of a label as normalised cells, so the stand-in
//! rules stay here in Rust and the classifier (Python, `circuits_ml/`) only learns. A cell is `[x, y, z, token, filled slots, state, also]`: the token is
//! the stand-in kind a block fits (`any_opaque`, `any_transparent`, `any_slab[type=..,waterlogged=..]`) or the bare name with its decided
//! properties sorted by key; filled slots count the item stacks of a block entity (a sorter's hopper holds its filter); state is the full
//! block state as a command takes it (to place a unit for review); also lists the stand-in kinds a block fits besides being itself (a
//! shared block, `wild::shared`: an observer is also the solid block of the unit next to it).

use super::matcher::partial;
use super::sample::Sample;
use super::wild::{self, Wild};
use crate::build::state as S;
use crate::proto::json::Json;
use crate::work::jobs::blueprint::Blueprint;

/// The token of a block state.
pub fn token(name: &str, props: &[(String, String)]) -> String {
    let n = S::bare(name);
    let mut p: Vec<(String, String)> = S::decided_props(n, props);
    let kind = wild::wild_of(n).or_else(|| {
        if wild::shared(n, props) {
            return None;
        }
        [Wild::Opaque, Wild::Transparent, Wild::Slab]
            .into_iter()
            .find(|&w| wild::fits(w, n, props, props, !partial(n)))
    });
    let base = match kind {
        Some(Wild::Slab) => {
            p.retain(|(k, _)| k == "type" || k == "waterlogged");
            "any_slab"
        }
        Some(w) => return w.name().to_string(),
        None => n,
    };
    if p.is_empty() {
        return base.to_string();
    }
    p.sort();
    let kv: Vec<String> = p.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{base}[{}]", kv.join(","))
}

/// The cells of a blueprint (positions relative to its 0,0,0).
pub fn cells(bp: &Blueprint) -> Json {
    let n = |v: i32| Json::Num(f64::from(v));
    Json::Arr(
        bp.blocks
            .iter()
            .map(|b| {
                let p = &bp.palette[b.s as usize];
                let slots = b
                    .nbt
                    .as_ref()
                    .map_or(0, |e| super::sample::items_of(e).len());
                Json::Arr(vec![
                    n(b.x),
                    n(b.y),
                    n(b.z),
                    Json::Str(token(&p.name, &p.props)),
                    Json::Num(slots as f64),
                    Json::Str(S::str_of(&p.name, &p.props)),
                    Json::Arr(if wild::shared(&p.name, &p.props) {
                        vec![Json::Str(Wild::Opaque.name().to_string())]
                    } else {
                        Vec::new()
                    }),
                ])
            })
            .collect(),
    )
}

/// One JSON line per sample: label, chunk, cells.
pub fn sample_line(s: &Sample) -> Json {
    Json::Obj(vec![
        ("label".into(), Json::Str(s.label.clone())),
        (
            "chunk".into(),
            Json::Arr(vec![
                Json::Num(f64::from(s.chunk.0)),
                Json::Num(f64::from(s.chunk.1)),
            ]),
        ),
        ("cells".into(), cells(&s.bp)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(kv: &[(&str, &str)]) -> Vec<(String, String)> {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn tokens_name_the_kind_a_block_fits() {
        assert_eq!(token("minecraft:mud_bricks", &[]), "any_opaque");
        assert_eq!(token("white_concrete", &[]), "any_opaque");
        assert_eq!(token("white_stained_glass", &[]), "any_transparent");
        assert_eq!(token("crying_obsidian", &[]), "crying_obsidian");
        let o = p(&[("facing", "north"), ("powered", "false")]);
        assert_eq!(token("observer", &o), "observer[facing=north]");
        let slab = p(&[("type", "top"), ("waterlogged", "false")]);
        assert_eq!(
            token("smooth_stone_slab", &slab),
            "any_slab[type=top,waterlogged=false]"
        );
        let h = p(&[("facing", "down"), ("enabled", "true")]);
        assert_eq!(token("hopper", &h), "hopper[facing=down]");
    }
}
