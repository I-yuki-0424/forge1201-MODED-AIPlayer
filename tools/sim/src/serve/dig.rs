//! Digging as ServerPlayerGameMode counts it.
use crate::data::Data;

/// One tick's destroy progress of block `bid` with `tool` held ("" = the hand) and its Efficiency level (Block.getDestroyProgress before the ground and
/// water factors): speed / hardness / 30 when the tool harvests it, / 100 when not (a pickaxe-only block by hand breaks, slowly, and drops nothing);
/// the tool's speed only on the blocks it is for, Efficiency (level^2 + 1) only on top of a speed above 1. None for an unbreakable block.
pub fn break_progress(d: &Data, bid: u16, tool: &str, eff: i32) -> Option<(f64, bool)> {
    let b = d.block(bid);
    if !b.diggable || b.hard < 0.0 { return None; }
    if b.hard == 0.0 { return Some((f64::INFINITY, true)); }
    let harvest = match &b.harvest { None => true, Some(list) => !tool.is_empty() && list.iter().any(|x| x == tool) };
    let mut speed = if tool.is_empty() { 1.0 } else { b.mult.iter().find(|m| m.0 == tool).map(|m| m.1).unwrap_or(1.0) };
    if speed > 1.0 && eff > 0 { speed += (eff * eff + 1) as f64; }
    Some((speed / b.hard / if harvest { 30.0 } else { 100.0 }, harvest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    fn d() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
    /// Destroy progress as the server counts it: stone by hand breaks (7.5 s, no drop), with a wooden pickaxe in 1.15 s and drops; Efficiency only on
    /// the right tool; short grass at once; bedrock never.
    #[test]
    fn destroy_progress_follows_the_server() {
        let d = d();
        let (hand, h0) = break_progress(&d, d.bid("stone"), "", 0).unwrap();
        assert!(!h0 && ((1.0 / hand).ceil() as i64) == 150);
        let (pick, h1) = break_progress(&d, d.bid("stone"), "wooden_pickaxe", 0).unwrap();
        assert!(h1 && ((1.0 / pick).ceil() as i64) == 23);
        let (e5, _) = break_progress(&d, d.bid("stone"), "wooden_pickaxe", 5).unwrap();
        assert!(e5 > pick * 10.0);
        assert_eq!(break_progress(&d, d.bid("dirt"), "wooden_pickaxe", 5).unwrap().0, break_progress(&d, d.bid("dirt"), "", 0).unwrap().0);
        assert!(break_progress(&d, d.bid("short_grass"), "", 0).unwrap().0 >= 1.0);
        assert!(break_progress(&d, d.bid("bedrock"), "", 0).is_none());
    }
}
