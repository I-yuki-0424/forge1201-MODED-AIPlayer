//! mineflayer 4.39's crafting (lib/plugins/craft.js, prismarine-recipe 1.3) on the native click, as the JS bot runs it on 1.21.1: `Recipe.find`
//! with its delta and `requiresTable`, `recipesFor` / `recipesAll`, and `bot.craft(recipe, 1, table)` as a step machine, because the JS craft
//! waits between clicks: every click in a crafting grid or on its result waits (src/native/inventory/mineflayer.js `clickWindow`) until the
//! window's slot 0 is updated or 1 s passes, and server packets arrive in between.
//!
//! The craft also writes into mineflayer's window without telling the server (kept, because the bot's code and the corpus see it): before
//! taking the result it puts `new Item(result)` into slot 0 (`grabResult`), and after it empties the grid slots (`updateOutShape`). When the
//! server's own update of slot 0 has already come and gone, the made-up result stays in `bot.inventory` slot 0 until the next update.

use super::item::Item;
use super::{InvError, Inventory};
use crate::data::{RecipeShape, Registry};
use crate::proto::v767::play_s::{CloseWindow, Packet, WindowClick};
use std::collections::HashMap;

/// A prismarine-recipe `Recipe` on 1.21.1 (metadata is always null; no recipe has an outShape).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftRecipe {
    pub result: (i32, i64),
    /// rows of item ids, -1 for an empty cell
    pub in_shape: Option<Vec<Vec<i32>>>,
    pub ingredients: Option<Vec<i32>>,
    /// (item id, count change) per item, as `computeDelta`
    pub delta: Vec<(i32, i64)>,
    pub requires_table: bool,
}

impl CraftRecipe {
    fn new(
        result: (i32, i64),
        in_shape: Option<Vec<Vec<i32>>>,
        ingredients: Option<Vec<i32>>,
    ) -> CraftRecipe {
        let mut delta: Vec<(i32, i64)> = Vec::new();
        let mut add = |id: i32, n: i64| match delta.iter_mut().find(|d| d.0 == id) {
            Some(d) => d.1 += n,
            None => delta.push((id, n)),
        };
        if let Some(s) = &in_shape {
            for row in s {
                for &c in row {
                    if c != -1 {
                        add(c, -1);
                    }
                }
            }
        }
        if let Some(i) = &ingredients {
            for &c in i {
                add(c, -1);
            }
        }
        add(result.0, result.1);
        // computeRequiresTable: every cell of the shape counts (a RecipeItem is truthy even when empty)
        let mut space = 4i64;
        let mut table = false;
        if let Some(s) = &in_shape {
            if s.len() > 2 || s.iter().any(|r| r.len() > 2) {
                table = true;
            }
            space -= s.iter().map(|r| r.len() as i64).sum::<i64>();
        }
        if let Some(i) = &ingredients {
            space -= i.len() as i64;
        }
        CraftRecipe {
            result,
            in_shape,
            ingredients,
            delta,
            requires_table: table || space < 0,
        }
    }
}

/// `Recipe.find(itemType)` for every item: the registry's recipes in file order.
pub fn recipe_table(reg: &Registry) -> HashMap<i32, Vec<CraftRecipe>> {
    let mut m = HashMap::new();
    for (key, list) in reg.recipes() {
        let v = list
            .iter()
            .map(|r| {
                let res = (r.result_id as i32, i64::from(r.result_count.max(1)));
                match &r.shape {
                    RecipeShape::Shaped { rows, cols, cells } => {
                        let shape = (0..*rows as usize)
                            .map(|y| {
                                (0..*cols as usize)
                                    .map(|x| {
                                        cells.get(y * *cols as usize + x).copied().unwrap_or(-1)
                                    })
                                    .collect()
                            })
                            .collect();
                        CraftRecipe::new(res, Some(shape), None)
                    }
                    RecipeShape::Shapeless(i) => CraftRecipe::new(res, None, Some(i.clone())),
                }
            })
            .collect();
        m.insert(key as i32, v);
    }
    m
}

impl Inventory {
    /// `bot.recipesAll(itemType, null, table)`.
    pub fn recipes_all(&self, item: i32, table: bool) -> Vec<CraftRecipe> {
        self.items
            .recipes(item)
            .iter()
            .filter(|r| !r.requires_table || table)
            .cloned()
            .collect()
    }
    /// `bot.recipesFor(itemType, null, minResultCount, table)`: the recipes whose inputs `bot.inventory` holds for enough crafts.
    pub fn recipes_for(&self, item: i32, min_result: i64, table: bool) -> Vec<CraftRecipe> {
        self.items
            .recipes(item)
            .iter()
            .filter(|r| {
                if r.requires_table && !table {
                    return false;
                }
                let crafts = (min_result as f64 / r.result.1 as f64).ceil() as i64;
                r.delta
                    .iter()
                    .all(|&(id, n)| self.inventory.count(id) + n * crafts >= 0)
            })
            .cloned()
            .collect()
    }
}

/// What a running craft waits for before its next step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// the clicked window's `updateSlot:0` (window serial and its count at the click) or `deadline` (ms on the caller's clock)
    Slot0 {
        serial: u64,
        seen: u64,
        deadline: f64,
    },
    /// the crafting table's screen (the caller activates the block; mineflayer's `windowOpen`)
    Open { seen: u64 },
    /// `setWindowItems:<id>` after the closing sync click
    Items { id: i32, seen: u64 },
}

/// The state of a craft after a step.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Waiting(Wait),
    Done(Result<(), String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    /// a grid cell to fill with one item
    Place {
        item: i32,
        dest: i64,
    },
    PutMaterials,
    Grab,
    AfterResult,
    End,
}

/// `bot.craft(recipe, 1, table)`.
#[derive(Clone, Debug)]
pub struct Craft {
    recipe: CraftRecipe,
    table: bool,
    /// the window the craft holds: its serial (0 = bot.inventory)
    window: Option<u64>,
    grid: i64,
    tasks: Vec<Task>,
    pc: usize,
    original_source: Option<i64>,
    pending: Option<Wait>,
    done: Option<Result<(), String>>,
}

impl Craft {
    /// Errs as mineflayer does when the recipe needs a table and none is given.
    pub fn new(recipe: &CraftRecipe, table: bool) -> Result<Craft, String> {
        if recipe.requires_table && !table {
            return Err("Recipe requires craftingTable, but one was not supplied".into());
        }
        let (w, h) = if table { (3i64, 3i64) } else { (2, 2) };
        let slot = |x: i64, y: i64| 1 + x + w * y;
        let mut tasks = Vec::new();
        if let Some(s) = &recipe.in_shape {
            for (y, row) in s.iter().enumerate() {
                for (x, &c) in row.iter().enumerate() {
                    if c != -1 {
                        tasks.push(Task::Place {
                            item: c,
                            dest: slot(x as i64, y as i64),
                        });
                    }
                }
            }
        }
        if let Some(ing) = &recipe.ingredients {
            // unusedRecipeSlots(), taken from the end
            let mut free: Vec<i64> = Vec::new();
            match &recipe.in_shape {
                Some(s) => {
                    let mut y = 0;
                    while y < s.len() {
                        let row = &s[y];
                        let mut x = 0;
                        while x < row.len() {
                            if row[x] == -1 {
                                free.push(slot(x as i64, y as i64));
                            }
                            x += 1;
                        }
                        while (x as i64) < w {
                            free.push(slot(x as i64, y as i64));
                            x += 1;
                        }
                        y += 1;
                    }
                    while (y as i64) < h {
                        for x in 0..w {
                            free.push(slot(x, y as i64));
                        }
                        y += 1;
                    }
                }
                None => {
                    for y in 0..h {
                        for x in 0..w {
                            free.push(slot(x, y));
                        }
                    }
                }
            }
            for &c in ing {
                // extraSlots.pop(): undefined when the grid has no free slot left (clickWindow(undefined) is not modelled: an error here)
                let dest = free.pop().unwrap_or(i64::MIN);
                tasks.push(Task::Place { item: c, dest });
            }
        }
        tasks.extend([Task::PutMaterials, Task::Grab, Task::AfterResult, Task::End]);
        Ok(Craft {
            recipe: recipe.clone(),
            table,
            window: if table { None } else { Some(0) },
            grid: w * h,
            tasks,
            pc: 0,
            original_source: None,
            pending: if table {
                Some(Wait::Open { seen: u64::MAX })
            } else {
                None
            },
            done: None,
        })
    }

    /// A table craft whose screen is already open (`windowOpen` has come): it starts clicking at the first poll.
    pub fn at_open_table(recipe: &CraftRecipe, inv: &Inventory) -> Result<Craft, String> {
        let mut c = Craft::new(recipe, true)?;
        c.pending = Some(Wait::Open {
            seen: inv.window_opens.wrapping_sub(1),
        });
        Ok(c)
    }

    pub fn result(&self) -> Option<&Result<(), String>> {
        self.done.as_ref()
    }

    /// Advance: resolve the pending wait if it is met (or past its deadline) and run until the next wait or the end. Call it at the start, after
    /// every packet the inventory took, and as time passes. `now` is the caller's clock in ms.
    pub fn poll(&mut self, inv: &mut Inventory, now: f64, out: &mut Vec<Packet>) -> Step {
        if let Some(d) = &self.done {
            return Step::Done(d.clone());
        }
        if let Some(w) = self.pending {
            let met = match w {
                Wait::Slot0 {
                    serial,
                    seen,
                    deadline,
                } => {
                    win_by_serial(inv, serial).is_none_or(|x| x.slot0_updates != seen)
                        || now >= deadline
                }
                Wait::Open { seen } => {
                    if seen == u64::MAX {
                        // the caller activates the table now; the screen is open from the next windowOpen on
                        self.pending = Some(Wait::Open {
                            seen: inv.window_opens,
                        });
                        return Step::Waiting(Wait::Open {
                            seen: inv.window_opens,
                        });
                    }
                    inv.window_opens != seen
                }
                Wait::Items { id, seen } => {
                    inv.set_window_items.get(&id).copied().unwrap_or(0) != seen
                }
            };
            if !met {
                return Step::Waiting(w);
            }
            self.pending = None;
            if matches!(w, Wait::Open { .. }) {
                let Some(cur) = inv.current.as_ref() else {
                    return self.finish(
                        inv,
                        out,
                        Err("crafting: the crafting table did not open".into()),
                    );
                };
                if !cur.key().starts_with("minecraft:crafting") {
                    let m = format!(
                        "crafting: non craftingTable used as craftingTable: {}",
                        cur.key()
                    );
                    return self.finish(inv, out, Err(m));
                }
                self.window = Some(cur.serial);
            }
            if matches!(w, Wait::Items { .. }) {
                // syncWindow done: closeWindow(windowCraftingTable)
                if let Some(p) = self.close_table(inv) {
                    out.push(Packet::CloseWindow(p));
                }
                self.done = Some(Ok(()));
                return Step::Done(Ok(()));
            }
        }
        match self.run(inv, now, out) {
            Ok(Some(w)) => {
                self.pending = Some(w);
                Step::Waiting(w)
            }
            Ok(None) => {
                self.done = Some(Ok(()));
                Step::Done(Ok(()))
            }
            Err(e) => self.finish(inv, out, Err(e)),
        }
    }

    fn finish(
        &mut self,
        inv: &mut Inventory,
        out: &mut Vec<Packet>,
        r: Result<(), String>,
    ) -> Step {
        // craft's catch: closeWindow(windowCraftingTable) when it has one, then `throw new Error(err)`
        if self.table && self.window.is_some() {
            if let Some(p) = self.close_table(inv) {
                out.push(Packet::CloseWindow(p));
            }
        }
        let r = r.map_err(|e| {
            if e.starts_with("Error: ") {
                e
            } else {
                format!("Error: {e}")
            }
        });
        self.done = Some(r.clone());
        Step::Done(r)
    }

    fn close_table(&mut self, inv: &mut Inventory) -> Option<CloseWindow> {
        let serial = self.window?;
        if inv.current.as_ref().is_some_and(|c| c.serial == serial) {
            return Some(inv.close());
        }
        let id = inv.gone_by_serial(serial)?;
        inv.close_gone(id)
    }

    /// The craft's window object (`window` in startClicking).
    fn craft_window_id(&self, inv: &Inventory) -> Option<i32> {
        win_by_serial(inv, self.window?).map(|w| w.id)
    }

    /// One click through the native client (mineflayer.js `clickWindow`); returns the wait when it is a grid click.
    fn click(
        &self,
        inv: &mut Inventory,
        slot: i64,
        button: i8,
        mode: i32,
        now: f64,
        out: &mut Vec<Packet>,
    ) -> Result<Option<Wait>, String> {
        let c = inv.click(slot as i16, button, mode).map_err(|e| match e {
            InvError::Unmodelled { window } => {
                format!("click on window {window}: not modelled (mineflayer's own clickWindow)")
            }
            InvError::Failed(m) => m,
        })?;
        out.push(Packet::WindowClick(c.packet));
        if !c.wait_result {
            return Ok(None);
        }
        let w = inv.active();
        Ok(Some(Wait::Slot0 {
            serial: w.serial,
            seen: w.slot0_updates,
            deadline: now + 1000.0,
        }))
    }

    /// Run tasks until a wait or the end.
    fn run(
        &mut self,
        inv: &mut Inventory,
        now: f64,
        out: &mut Vec<Packet>,
    ) -> Result<Option<Wait>, String> {
        while self.pc < self.tasks.len() {
            let task = self.tasks[self.pc];
            self.pc += 1;
            let serial = self.window.unwrap_or(0);
            match task {
                Task::Place { item, dest } => {
                    let win = win_by_serial(inv, serial).ok_or("the crafting window is gone")?;
                    if !win.selected.as_ref().is_some_and(|s| s.id == item) {
                        // window.findInventoryItem(id): the first stack of the type in the inventory range
                        let src = win
                            .find_item_range(
                                win.inventory_start as i64,
                                win.inventory_end as i64,
                                item,
                                false,
                                &inv.items,
                                false,
                            )
                            .ok_or("missing ingredient")? as i64;
                        if self.original_source.is_none() {
                            self.original_source = Some(src);
                        }
                        if let Some(w) = self.click(inv, src, 0, 0, now, out)? {
                            return Ok(Some(w));
                        }
                    }
                    if dest == i64::MIN {
                        return Err("clickWindow(undefined)".into());
                    }
                    if let Some(w) = self.click(inv, dest, 1, 0, now, out)? {
                        return Ok(Some(w));
                    }
                }
                Task::PutMaterials => {
                    let win = win_by_serial(inv, serial).ok_or("the crafting window is gone")?;
                    let (s, e) = (win.inventory_start as i64, win.inventory_end as i64);
                    self.put_selected(inv, s, e, self.original_source, out)?;
                }
                Task::Grab => {
                    let win =
                        win_by_serial_mut(inv, serial).ok_or("the crafting window is gone")?;
                    if win.selected.is_some() {
                        return Err("AssertionError: selectedItem is not null".into());
                    }
                    let it = Item::new(
                        self.recipe.result.0,
                        self.recipe.result.1 as i32,
                        &inv.items.clone(),
                    );
                    let win =
                        win_by_serial_mut(inv, serial).ok_or("the crafting window is gone")?;
                    win.update_slot(0, Some(it));
                    // putAway(0): slot 0 is the result slot, so: click it, then put the cursor away
                    if let Some(w) = self.click(inv, 0, 0, 0, now, out)? {
                        return Ok(Some(w));
                    }
                }
                Task::AfterResult => {
                    let a = inv.active();
                    let (s, e) = (a.inventory_start as i64, a.inventory_end as i64);
                    // the rest of putAway(0): putSelectedItemRange on the active window
                    inv.put_selected_item_range(s, e, super::ops::Win::Active, None, out)
                        .map_err(err)?;
                    // updateOutShape: no outShape on 1.21.1: the grid slots of the craft's window emptied, nothing sent
                    let grid = self.grid;
                    if let Some(win) = win_by_serial_mut(inv, serial) {
                        for i in 1..=grid {
                            win.update_slot(i, None);
                        }
                    }
                }
                Task::End => {
                    if self.table {
                        let Some(id) = self.craft_window_id(inv) else {
                            return Ok(None);
                        };
                        // mineflayer's syncWindow on the craft's window: its own cursor, its own id
                        let win =
                            win_by_serial(inv, serial).ok_or("the crafting window is gone")?;
                        let p = WindowClick {
                            window_id: id as u8,
                            state_id: -1,
                            slot: -999,
                            mouse_button: 2,
                            mode: 5,
                            changed_slots: Vec::new(),
                            cursor_item: super::item::wire_of(win.selected.as_ref()),
                        };
                        out.push(Packet::WindowClick(p));
                        return Ok(Some(Wait::Items {
                            id,
                            seen: inv.set_window_items.get(&id).copied().unwrap_or(0),
                        }));
                    }
                }
            }
        }
        Ok(None)
    }

    /// putSelectedItemRange on the craft's window (the clicks go to the active one, as in JS).
    fn put_selected(
        &self,
        inv: &mut Inventory,
        start: i64,
        end: i64,
        slot: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), String> {
        let w = if self.window == Some(0) {
            super::ops::Win::Inventory
        } else {
            super::ops::Win::Active
        };
        inv.put_selected_item_range(start, end, w, slot, out)
            .map_err(err)
    }
}

fn err(e: InvError) -> String {
    match e {
        InvError::Unmodelled { window } => {
            format!("click on window {window}: not modelled (mineflayer's own clickWindow)")
        }
        InvError::Failed(m) => m,
    }
}

fn win_by_serial(inv: &Inventory, serial: u64) -> Option<&super::Window> {
    if serial == 0 {
        return Some(&inv.inventory);
    }
    inv.current
        .as_ref()
        .filter(|c| c.serial == serial)
        .or_else(|| inv.gone_window(serial))
}
fn win_by_serial_mut(inv: &mut Inventory, serial: u64) -> Option<&mut super::Window> {
    if serial == 0 {
        return Some(&mut inv.inventory);
    }
    if inv.current.as_ref().is_some_and(|c| c.serial == serial) {
        return inv.current.as_mut();
    }
    inv.gone_window_mut(serial)
}
