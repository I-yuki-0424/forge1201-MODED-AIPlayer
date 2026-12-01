//! The wasm boundary shared by every module (wasm32 only). Conventions, so that modules stay independent:
//!
//! * A module's own exports live in its own file under `#[cfg(target_arch = "wasm32")] mod wasm { ... }`, named `<module>_<verb>`
//!   (`crew_plan`, `menu_click`): no module edits this file to add an export.
//! * Inputs: JS writes numbers into memory from [`alloc`] (`f64` / `i32` / `u32` arrays, little-endian) and passes pointer and count.
//! * Outputs: a module writes its result into the shared out buffer ([`put_out`]); JS reads `out_ptr` / `out_len` (f64 elements) right after the call.
//! * Status: an export returns an `i32`, >= 0 on success; < 0 is an error whose text JS reads with `err_ptr` / `err_len`.
//! * Long-lived state (a search that yields to the event loop between slices, a menu) is a handle from a module's [`Slots`].
//! * World reads: [`HostWorld`] (`host_state`), per-search callbacks: [`HostRules`] (`host_rule`), the clock: [`now_ms`].

use crate::table::Table;
use crate::world::{Rules, World};
use std::cell::RefCell;

#[link(wasm_import_module = "env")]
extern "C" {
    /// The state id at a cell of world `wid`, or -1 when its chunk is not loaded.
    fn host_state(wid: u32, x: i32, y: i32, z: i32) -> i32;
    /// Rule `kind` of callback context `ctx` at a cell (see world::Rules).
    fn host_rule(ctx: u32, kind: u32, x: i32, y: i32, z: i32) -> f64;
    /// Date.now() in ms.
    fn host_now() -> f64;
}

thread_local! {
    static OUT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    static ERR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static TABLES: RefCell<Slots<std::sync::Arc<Table>>> = RefCell::new(Slots::default());
}

/// Handles: a slot vector; 0 is never a handle.
pub struct Slots<T> {
    v: Vec<Option<T>>,
}
impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots { v: vec![None] }
    }
}
impl<T> Slots<T> {
    pub fn put(&mut self, t: T) -> u32 {
        if let Some(i) = self.v.iter().skip(1).position(|s| s.is_none()) {
            self.v[i + 1] = Some(t);
            return (i + 1) as u32;
        }
        self.v.push(Some(t));
        (self.v.len() - 1) as u32
    }
    pub fn get(&self, h: u32) -> Option<&T> {
        self.v.get(h as usize).and_then(|s| s.as_ref())
    }
    pub fn get_mut(&mut self, h: u32) -> Option<&mut T> {
        self.v.get_mut(h as usize).and_then(|s| s.as_mut())
    }
    pub fn take(&mut self, h: u32) -> Option<T> {
        if h == 0 {
            return None;
        }
        self.v.get_mut(h as usize).and_then(|s| s.take())
    }
}

/// Replace the out buffer's contents.
pub fn put_out(v: &[f64]) {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        o.extend_from_slice(v);
    });
}
/// Fill the out buffer in place (no copy of a temporary).
pub fn with_out<R>(f: impl FnOnce(&mut Vec<f64>) -> R) -> R {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        f(&mut o)
    })
}
/// Record an error text and return `code` (< 0).
pub fn fail(code: i32, msg: &str) -> i32 {
    ERR.with(|e| {
        let mut e = e.borrow_mut();
        e.clear();
        e.extend_from_slice(msg.as_bytes());
    });
    code
}

/// # Safety
/// `p` must come from [`alloc`] (or be the out buffer) and hold `n` elements.
pub unsafe fn slice<'a, T>(p: *const T, n: usize) -> &'a [T] {
    if n == 0 || p.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(p, n)
    }
}

pub fn now_ms() -> f64 {
    unsafe { host_now() }
}

/// The table behind a handle from `table_load`.
pub fn table(h: u32) -> Option<std::sync::Arc<Table>> {
    TABLES.with(|t| t.borrow().get(h).cloned())
}

/// The bot's world in JS, or a mirror of it when the id has `mirror::BIT`.
#[derive(Clone, Copy)]
pub struct HostWorld(pub u32);
impl World for HostWorld {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        // a mirror's id (mirror.rs): read it in Rust; a missing or busy mirror falls through to host_state, which JS answers from the bot
        if self.0 & crate::mirror::BIT != 0 {
            if let Some(v) = crate::mirror::read(self.0, x, y, z) {
                return v;
            }
        }
        let s = unsafe { host_state(self.0, x, y, z) };
        if s < 0 {
            None
        } else {
            Some(s as u32)
        }
    }
}

/// The callbacks of one JS context.
#[derive(Clone, Copy)]
pub struct HostRules(pub u32);
impl Rules for HostRules {
    #[inline]
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64 {
        unsafe { host_rule(self.0, kind, x, y, z) }
    }
}

// ---- exports

#[no_mangle]
pub extern "C" fn abi_version() -> u32 {
    crate::ABI
}

/// `n` bytes, 8-aligned, for JS to write an input into. Freed with [`dealloc`] and the same `n`.
#[no_mangle]
pub extern "C" fn alloc(n: usize) -> *mut u8 {
    let n8 = n.div_ceil(8).max(1);
    let mut v: Vec<u64> = Vec::with_capacity(n8);
    let p = v.as_mut_ptr() as *mut u8;
    std::mem::forget(v);
    p
}

/// # Safety
/// `p` and `n` as from [`alloc`].
#[no_mangle]
pub unsafe extern "C" fn dealloc(p: *mut u8, n: usize) {
    if !p.is_null() {
        drop(Vec::from_raw_parts(p as *mut u64, 0, n.div_ceil(8).max(1)));
    }
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const f64 {
    OUT.with(|o| o.borrow().as_ptr())
}
#[no_mangle]
pub extern "C" fn out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}
#[no_mangle]
pub extern "C" fn err_ptr() -> *const u8 {
    ERR.with(|e| e.borrow().as_ptr())
}
#[no_mangle]
pub extern "C" fn err_len() -> usize {
    ERR.with(|e| e.borrow().len())
}

/// A table from JS buffers (table.rs `Table::load`): returns its handle (> 0) or an error.
///
/// # Safety
/// Pointers from [`alloc`] holding the given element counts.
#[no_mangle]
pub unsafe extern "C" fn table_load(
    ints: *const u32,
    n_ints: usize,
    nums: *const f64,
    n_nums: usize,
    boxes: *const f64,
    n_boxes: usize,
) -> i32 {
    match Table::load(
        slice(ints, n_ints),
        slice(nums, n_nums),
        slice(boxes, n_boxes),
    ) {
        Ok(t) => TABLES.with(|s| s.borrow_mut().put(std::sync::Arc::new(t))) as i32,
        Err(e) => fail(-1, e),
    }
}

#[no_mangle]
pub extern "C" fn table_drop(h: u32) {
    TABLES.with(|s| s.borrow_mut().take(h));
}

/// Flags and number column of one state (lo word, hi word in the out buffer, then the NUMS numbers): the loader's self-check.
#[no_mangle]
pub extern "C" fn table_row(h: u32, s: u32) -> i32 {
    match table(h) {
        Some(t) => {
            let f = t.flags(s);
            with_out(|o| {
                o.push((f & 0xffff_ffff) as f64);
                o.push((f >> 32) as f64);
                for c in 0..crate::flags::NUMS {
                    o.push(t.num(s, c));
                }
                o.push(t.shapes(s).len() as f64);
            });
            0
        }
        None => fail(-1, "table: no such handle"),
    }
}

/// Read one cell through the host world and the table (the loader's self-check of the import wiring): state id or -1.
#[no_mangle]
pub extern "C" fn world_probe(wid: u32, x: i32, y: i32, z: i32) -> i32 {
    HostWorld(wid)
        .state(x, y, z)
        .map(|s| s as i32)
        .unwrap_or(-1)
}
