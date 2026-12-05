//! Unit W3a: the cave, ice, nether and End features of 1.21.1 (configurations read from `Conf::cfg` when placed).
use super::place::{Registry, P};
use super::region::World;
use crate::json::J;
use crate::wg::rand::Rng;

/// The feature types of unit W3b (trees, huge mushrooms, huge fungi): `features::trees_w3b`.
pub const TREES_W3B: &[&str] = &["minecraft:tree", "minecraft:huge_brown_mushroom", "minecraft:huge_red_mushroom", "minecraft:huge_fungus"];

#[derive(Debug)]
pub enum Cfg2 { Raw }
impl Cfg2 {
    pub fn parse(_r: &mut Registry, kind: &str, _j: &J) -> Option<Cfg2> {
        match kind {
            "minecraft:kelp" | "minecraft:coral_tree" | "minecraft:coral_claw" | "minecraft:coral_mushroom" | "minecraft:freeze_top_layer" => None,
            k if TREES_W3B.contains(&k) => None,
            _ => Some(Cfg2::Raw),
        }
    }
}
pub fn place2(_c: &Cfg2, _kind: &str, _j: &J, _w: &mut World, _r: &mut Rng, _p: P) -> bool { false }
