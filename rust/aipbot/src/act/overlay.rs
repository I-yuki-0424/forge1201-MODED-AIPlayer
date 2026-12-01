//! The bot's own predictions over the shared world: mineflayer writes a few cells into its world before the server says so (`bot.dig`'s finish
//! sets the dug cell to air, `_updateBlockState(pos, 0)`), and its physics and planners read them until the server's next update of that cell.
//! The shared store is never written by a prediction (BOT-RUST-v1 section 3); each bot keeps its own [`Overlay`], read in front of its
//! snapshot ([`Overlay::over`]). The client clears a cell when this bot's connection receives any update of it (block_change,
//! multi_block_change, a chunk of the column, an unload): [`Overlay::server_cell`], [`Overlay::server_column`].

use aipcore::world::World;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    cells: Vec<([i32; 3], u32)>,
}

impl Overlay {
    /// The bot predicts `state` at `cell` (the last prediction of a cell wins).
    pub fn predict(&mut self, cell: [i32; 3], state: u32) {
        self.cells.retain(|c| c.0 != cell);
        self.cells.push((cell, state));
    }
    /// The server updated `cell` on this bot's connection: its prediction is gone.
    pub fn server_cell(&mut self, cell: [i32; 3]) {
        self.cells.retain(|c| c.0 != cell);
    }
    /// A chunk of column (cx, cz) arrived or the column was unloaded on this bot's connection.
    pub fn server_column(&mut self, cx: i32, cz: i32) {
        self.cells
            .retain(|c| (c.0[0] >> 4, c.0[2] >> 4) != (cx, cz));
    }
    pub fn clear(&mut self) {
        self.cells.clear();
    }
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
    pub fn get(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.cells.iter().find(|c| c.0 == [x, y, z]).map(|c| c.1)
    }
    /// The world as the bot sees it: its predictions in front of `inner` (a prediction in a column the bot does not hold reads as not loaded,
    /// as mineflayer's world ignores a write there).
    pub fn over<'a, W: World>(&'a self, inner: W) -> View<'a, W> {
        View { o: self, inner }
    }
}

pub struct View<'a, W: World> {
    o: &'a Overlay,
    pub inner: W,
}

impl<W: World> World for View<'_, W> {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let base = self.inner.state(x, y, z);
        if self.o.cells.is_empty() || base.is_none() {
            return base;
        }
        self.o.get(x, y, z).or(base)
    }
}
