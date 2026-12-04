//! EntityCollisionContext (1.21.1): the collision shapes of the blocks that depend on who asks. The static table (`Data` shapes, as
//! `Server::boxes_at` and `fluid::coll` return them) is the shape for CollisionContext.empty() (isAbove = canAscend, not descending): scaffolding's
//! STABLE_SHAPE, nothing for powder snow. For an entity: ScaffoldingBlock.getCollisionShape (stable shape when the entity's bottom is above the
//! cell and it is not descending, UNSTABLE_SHAPE_BOTTOM on a hanging bottom scaffolding the entity stands above the cell below of, else nothing)
//! and PowderSnowBlock.getCollisionShape (fallDistance > 2.5: the 0.9 slab; a powder-snow walker (POWDER_SNOW_WALKABLE_MOBS or leather boots)
//! above the cell and not descending: the full block; else nothing). Every other block keeps its static shape.
use crate::data::Data;
use std::borrow::Cow;

type Bx = [f64; 6];
/// ScaffoldingBlock.UNSTABLE_SHAPE_BOTTOM: Block.box(0, 0, 0, 16, 2, 16).
const UNSTABLE_BOTTOM: [Bx; 1] = [[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]];
const FULL: [Bx; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

/// The entity's side of an EntityCollisionContext: getY, isDescending (isShiftKeyDown), fallDistance and PowderSnowBlock.canEntityWalkOnPowderSnow.
#[derive(Clone, Copy, Debug)]
pub struct Ctx { pub bottom: f64, pub descending: bool, pub fall: f32, pub walks_on_powder: bool }

impl Ctx {
    /// EntityCollisionContext.isAbove(shape, pos, canAscend): entityBottom > pos.y + shape.max(Y) - 1.0E-5F (canAscend is not read).
    fn is_above(&self, max_y: f64, cy: i32) -> bool { self.bottom > cy as f64 + max_y - 1.0e-5f32 as f64 }
    /// BlockState.getCollisionShape(level, pos, this) of the state `id` at height `cy`, given its static shape `stat`.
    pub fn shapes<'a>(&self, d: &Data, id: u16, cy: i32, stat: Cow<'a, [Bx]>) -> Cow<'a, [Bx]> {
        let b = d.block(id);
        match b.name.as_str() {
            "scaffolding" => {
                if self.is_above(1.0, cy) && !self.descending { return stat; }
                let p = |k: &str| b.props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
                if p("distance").map_or(false, |v| v != "0") && p("bottom") == Some("true") && self.is_above(0.0, cy) { Cow::Owned(UNSTABLE_BOTTOM.to_vec()) } else { Cow::Owned(vec![]) }
            }
            "powder_snow" => {
                if self.fall > 2.5 { return Cow::Owned(vec![[0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0]]); }
                if self.walks_on_powder && self.is_above(1.0, cy) && !self.descending { Cow::Owned(FULL.to_vec()) } else { Cow::Owned(vec![]) }
            }
            _ => stat,
        }
    }
    /// Whether the state's shape depends on the context (the blocks above); the callers' skip of shapeless cells must not skip these.
    pub fn dynamic(d: &Data, id: u16) -> bool { matches!(d.block(id).name.as_str(), "scaffolding" | "powder_snow") }
}

impl super::Server {
    /// new EntityCollisionContext(player): its y, sneak (isShiftKeyDown), fallDistance and leather boots in the feet slot (inventory menu slot 8).
    pub(super) fn player_ctx(&self, pi: usize) -> Ctx {
        let p = &self.players[pi];
        Ctx { bottom: p.pos[1], descending: p.sneak, fall: p.fall as f32, walks_on_powder: p.inv.get(8).and_then(|s| s.as_ref()).map_or(false, |i| i.id == "leather_boots") }
    }
    /// The collision boxes of the block at `c` (cell coordinates) for the entity context `ctx`: `boxes_at` through Ctx::shapes.
    pub(super) fn boxes_for(&self, c: [i32; 3], ctx: &Ctx) -> Vec<Bx> {
        let stat = self.boxes_at(c);
        match self.s.blk(c[0], c[1], c[2]) { Some(id) if Ctx::dynamic(&self.d, id) => ctx.shapes(&self.d, id, c[1], Cow::Owned(stat)).into_owned(), _ => stat }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn data() -> std::rc::Rc<Data> { super::super::tests::d() }
    fn ctx(bottom: f64, descending: bool) -> Ctx { Ctx { bottom, descending, fall: 0.0, walks_on_powder: false } }
    fn scaf(d: &Data, dist: &str, bottom: &str) -> u16 { d.state_of("scaffolding", &[("distance".into(), dist.into()), ("bottom".into(), bottom.into()), ("waterlogged".into(), "false".into())]).unwrap_or(0) }
    fn get(c: Ctx, d: &Data, id: u16, cy: i32) -> Vec<Bx> { c.shapes(d, id, cy, Cow::Borrowed(crate::fluid::coll(d, id))).into_owned() }
    /// ScaffoldingBlock.getCollisionShape: the stable shape only for an entity whose feet are above the cell (by 1.0E-5) and not sneaking.
    #[test]
    fn scaffolding_ctx_shape_by_entity_height_and_sneak() {
        let d = data();
        let s = scaf(&d, "0", "false");
        assert!(!get(ctx(11.0, false), &d, s, 10).is_empty(), "standing on top: stable shape");
        assert!(get(ctx(11.0, true), &d, s, 10).is_empty(), "sneaking on top: falls through");
        assert!(get(ctx(10.5, false), &d, s, 10).is_empty(), "inside the cell: no shape");
        assert!(get(ctx(11.0 - 1.0e-5, false), &d, s, 10).is_empty(), "the 1.0E-5F margin");
        assert!(get(ctx(-f64::MAX, false), &d, s, 10).is_empty());
    }
    /// UNSTABLE_SHAPE_BOTTOM: a hanging (distance > 0) bottom scaffolding has a 2-pixel floor for an entity above the cell below, also sneaking.
    #[test]
    fn scaffolding_ctx_unstable_bottom() {
        let d = data();
        let s = scaf(&d, "3", "true");
        assert_eq!(get(ctx(10.0, false), &d, s, 10), UNSTABLE_BOTTOM.to_vec());
        assert_eq!(get(ctx(10.5, true), &d, s, 10), UNSTABLE_BOTTOM.to_vec());
        assert!(get(ctx(9.5, false), &d, s, 10).is_empty(), "below the cell: nothing");
        assert!(get(ctx(10.5, false), &d, scaf(&d, "0", "true"), 10).is_empty(), "distance 0: no floor");
        assert!(get(ctx(10.5, false), &d, scaf(&d, "3", "false"), 10).is_empty(), "not bottom: no floor");
    }
    /// PowderSnowBlock.getCollisionShape: the 0.9 slab for a fall over 2.5, the full block for a walker above it, else nothing.
    #[test]
    fn scaffolding_ctx_powder_snow() {
        let d = data();
        let p = d.bid("powder_snow");
        assert!(get(ctx(11.0, false), &d, p, 10).is_empty());
        assert_eq!(get(Ctx { fall: 3.0, ..ctx(11.0, false) }, &d, p, 10), vec![[0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0]]);
        assert_eq!(get(Ctx { walks_on_powder: true, ..ctx(11.0, false) }, &d, p, 10), FULL.to_vec());
        assert!(get(Ctx { walks_on_powder: true, ..ctx(11.0, true) }, &d, p, 10).is_empty());
    }
}
