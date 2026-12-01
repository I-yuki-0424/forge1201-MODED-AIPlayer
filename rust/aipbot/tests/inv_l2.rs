//! L2 of `client::inv` on the recorded corpus (docs/proposed/bot-rust/inv.md, corpus format docs/proposed/bot-rust/corpus.md): every FORMAT >= 2
//! connection file is replayed in order through `Inventory`: each inbound play packet the inventory reads goes to `Inventory::packet`, each
//! outbound action is reconstructed from its packet (window_click from window, slot, button, mode; held_item_slot; close_window; the body's
//! Q / F block_dig) and the predicted packet must be byte-equal to the recorded one; at every tick `quickBarSlot`, `held`, the open window and
//! the inventory hash (FNV-1a of the rows' JSON, so the whole `bot.inventory` every tick) must equal the recorded ones, and the rows wherever
//! the recorder wrote them. Reads AIPBOT_CORPUS (scripts/bot/test.sh mounts the corpus at /corpus); skips when absent. INV_L2_RUNS=a,b limits
//! the runs (substring match on the run directory).

use aipbot::client::inv::craft::{Craft, CraftRecipe, Step, Wait};
use aipbot::client::inv::{InvError, Inventory, ItemTable};
use aipbot::data::Registry;
use aipbot::proto::v767::{play_c, play_s, V767};
use aipbot::proto::{Dir, Protocol, State};
use aipbot::rec::corpus::{self, Event, Tick};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A `craft` command of src/skills/commands/gui.js: the recipe chosen at its start as gui.js chooses it, one `bot.craft(recipe, 1, table)` per
/// batch, each started at the batch's first click (for a table craft the screen is open by then) and run by `craft::Craft` with the recorded
/// packets and clock.
struct CraftSession {
    cmd: u64,
    recipe: Option<CraftRecipe>,
    table: bool,
    machine: Option<Craft>,
    queue: VecDeque<play_s::Packet>,
    state: Option<Step>,
}

impl CraftSession {
    fn start(inv: &Inventory, cmd: u64, args: &aipbot::proto::json::Json) -> CraftSession {
        let item = args
            .get("item")
            .str()
            .and_then(|n| inv.items.id(n))
            .unwrap_or(-1);
        let n = args.get("count").int().unwrap_or(1);
        let mut table = false;
        let mut recipe = if args.has("x") {
            None
        } else {
            inv.recipes_for(item, n, false).into_iter().next()
        };
        if recipe.is_none() {
            recipe = inv.recipes_for(item, n, true).into_iter().next();
            table = true;
        }
        CraftSession {
            cmd,
            recipe,
            table,
            machine: None,
            queue: VecDeque::new(),
            state: None,
        }
    }
    fn poll(&mut self, inv: &mut Inventory, t: f64) {
        if let Some(m) = self.machine.as_mut() {
            let mut out = Vec::new();
            let st = m.poll(inv, t, &mut out);
            self.queue.extend(out);
            if matches!(st, Step::Done(_)) {
                self.machine = None;
            }
            self.state = Some(st);
        }
    }
    fn poll_due(&mut self, inv: &mut Inventory, t: f64) {
        if let Some(Step::Waiting(Wait::Slot0 { deadline, .. })) = self.state {
            if t >= deadline {
                self.poll(inv, t);
            }
        }
    }
    /// The craft's next packet for a recorded window_click / close_window (a batch starts at a click when none runs).
    fn next_out(&mut self, inv: &mut Inventory, t: f64, click: bool) -> Option<play_s::Packet> {
        if self.queue.is_empty() && self.machine.is_none() && click {
            let r = self.recipe.as_ref()?;
            let m = if self.table {
                Craft::at_open_table(r, inv)
            } else {
                Craft::new(r, false)
            };
            self.machine = m.ok();
            self.poll(inv, t);
        }
        self.queue.pop_front()
    }
}

/// FORMAT 4: the line numbers of the last inbound packet of each synchronous run (`m`), where an awaiting craft resumes.
fn run_ends(path: &Path) -> Result<std::collections::HashSet<u64>, String> {
    let mut ends = std::collections::HashSet::new();
    let mut rd = corpus::Reader::open(path)?;
    let mut last: Option<(u64, u64)> = None;
    while let Some(ev) = rd.next() {
        if let Event::In(p) | Event::Bad(p) = ev? {
            if let Some(m) = p.batch {
                if let Some((line, lm)) = last {
                    if lm != m {
                        ends.insert(line);
                    }
                }
                last = Some((rd.line_no, m));
            }
        }
    }
    if let Some((line, _)) = last {
        ends.insert(line);
    }
    Ok(ends)
}

fn ev_t(e: &Event) -> Option<f64> {
    match e {
        Event::In(p) | Event::Out(p) => Some(p.t),
        Event::Tick(t) => Some(t.t),
        Event::Cmd(c) => Some(c.t),
        Event::Res(r) => Some(r.t),
        Event::Other { obj, .. } => obj.get("t").float(),
        _ => None,
    }
}

/// The set_slot events with window 255 / 254 (the game's -1 / -2) in recordings made before windows.js read them (TASK-20261201-087): replayed with
/// the old reading (dropped). Every such event of the corpus at the time of the fix is listed; one in a later recording is read the new way.
const PRE_FIX_UNSIGNED: &[&str] = &[
    "corpus-1201-2038-ironfarm/Bd8a.evl.gz:324050",
    "corpus-1201-2044-place_c/Fm7a.evl.gz:49697",
];

/// `<run dir>/<file>` of a corpus file.
fn event_file(p: &Path) -> String {
    let f = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
    let d = p
        .parent()
        .and_then(|x| x.file_name())
        .and_then(|x| x.to_str())
        .unwrap_or("");
    format!("{d}/{f}")
}

#[derive(Default, Debug, Clone)]
struct Tally {
    /// FORMAT 4: crafts resumed at the recorded read boundaries (else inferred)
    recorded_boundaries: bool,
    unsigned: Vec<String>,
    crafts: u64,
    craft_packets: u64,
    ticks: u64,
    rows: u64,
    tick_bad: u64,
    clicks: u64,
    click_bad: u64,
    unmodelled: u64,
    syncs: u64,
    selects: u64,
    echoes: u64,
    select_bad: u64,
    closes: u64,
    close_bad: u64,
    keys: u64,
    cursor_255: u64,
    with_components: u64,
    in_seen: u64,
    decode_err: u64,
    first: Option<String>,
}

fn fnv(s: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for c in s.encode_utf16() {
        h ^= u32::from(c);
        h = h.wrapping_mul(0x01000193);
    }
    format!("{h:08x}")
}

fn js_str(s: &str, o: &mut String) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
}

fn rows_json(inv: &Inventory) -> String {
    let mut o = String::from("[");
    for (k, (i, n, c)) in inv.rows().into_iter().enumerate() {
        if k > 0 {
            o.push(',');
        }
        o.push_str(&format!("[{i},"));
        js_str(n, &mut o);
        o.push_str(&format!(",{c}]"));
    }
    o.push(']');
    o
}

struct Ctx {
    recent: VecDeque<String>,
}
impl Ctx {
    fn note(&mut self, s: String) {
        if self.recent.len() >= 14 {
            self.recent.pop_front();
        }
        self.recent.push_back(s);
    }
    fn dump(&self) -> String {
        self.recent.iter().map(|s| format!("    {s}\n")).collect()
    }
}

fn short(s: &str) -> String {
    if s.len() > 400 {
        format!(
            "{}…",
            &s[..s.char_indices().nth(400).map_or(s.len(), |x| x.0)]
        )
    } else {
        s.to_string()
    }
}

fn enc(p: &play_s::Packet) -> Vec<u8> {
    let mut w = Vec::new();
    p.write(&mut w);
    w
}

fn check_tick(inv: &Inventory, t: &Tick) -> Option<String> {
    let qb = inv.quick_bar.map(i64::from);
    if qb != t.st.quick_bar_slot {
        return Some(format!(
            "quickBarSlot {:?} != recorded {:?}",
            qb, t.st.quick_bar_slot
        ));
    }
    let held = inv.held().map(|h| (h.name.to_string(), i64::from(h.count)));
    if held != t.st.held {
        return Some(format!("held {:?} != recorded {:?}", held, t.st.held));
    }
    let win = inv.window();
    let rw = t.st.win.as_ref().map(|(id, ty)| {
        (
            id.int().unwrap_or(i64::MIN),
            ty.str().unwrap_or("?").to_string(),
        )
    });
    if win.map(|(i, k)| (i64::from(i), k.to_string())) != rw {
        return Some(format!("window {:?} != recorded {:?}", win, rw));
    }
    if let Some(rows) = &t.rows {
        let mine: Vec<(i64, String, i64)> = inv
            .rows()
            .into_iter()
            .map(|(i, n, c)| (i, n.to_string(), c))
            .collect();
        if &mine != rows {
            return Some(format!(
                "rows\n      mine     {:?}\n      recorded {:?}",
                mine, rows
            ));
        }
    }
    let h = fnv(&rows_json(inv));
    if h != t.st.inv {
        return Some(format!(
            "inventory hash {h} != recorded {} (rows {})",
            t.st.inv,
            rows_json(inv)
        ));
    }
    None
}

/// `perturb`: 0 none; negative controls: 1 drops the 5th set_slot, 2 drops the 2nd open_window, 3 does not send the 3rd click's prediction into
/// the state (clicks it on a copy), 4 sets the quick bar to slot 8 after the 50th tick.
fn replay(path: &Path, items: Arc<ItemTable>, perturb: u8) -> Result<Option<Tally>, String> {
    let mut n_set_slot = 0u64;
    let mut n_open = 0u64;
    let mut inv = Inventory::with_table(items);
    let mut tl = Tally::default();
    let mut ctx = Ctx {
        recent: VecDeque::new(),
    };
    let mut echo: Option<Vec<u8>> = None;
    let mut craft: Option<CraftSession> = None;
    let first_err = |tl: &mut Tally, ctx: &Ctx, line: u64, msg: String| {
        if tl.first.is_none() {
            tl.first = Some(format!(
                "line {line}: {msg}\n  context (oldest first):\n{}",
                ctx.dump()
            ));
        }
    };
    let mut rd = corpus::Reader::open(path)?;
    let mut format = 0;
    let mut ends: Option<std::collections::HashSet<u64>> = None;
    while let Some(ev) = rd.next() {
        let ev = ev?;
        let line = rd.line_no;
        // A craft resumes in a microtask after the handlers of the packet that ended its wait: after every packet of the same synchronous run
        // (socket read or inflate callback). FORMAT 4 records the run (`m`): the craft is polled right after the run's last packet (below).
        // Older files: inferred as the next event that is not an inbound packet (an out, a tick, a frame, a command). And at its 1 s timer.
        let t_ev = ev_t(&ev);
        let run_end = matches!(ev, Event::In(_) | Event::Bad(_))
            && ends.as_ref().is_some_and(|e| e.contains(&line));
        if let (Some(cs), Some(t)) = (craft.as_mut(), t_ev) {
            if matches!(ev, Event::In(_)) || ends.is_some() {
                cs.poll_due(&mut inv, t);
            } else {
                cs.poll(&mut inv, t);
            }
        }
        'ev: {
            match ev {
                Event::Cmd(c) if c.layer == "run" && c.depth == 0 && c.name == "craft" => {
                    tl.crafts += 1;
                    craft = Some(CraftSession::start(&inv, c.id, &c.args));
                }
                Event::Res(r) if craft.as_ref().is_some_and(|cs| cs.cmd == r.id) => {
                    craft = None;
                }
                Event::Hello(h) => {
                    format = h.format;
                    if !(2..=aipbot::rec::corpus::FORMAT).contains(&format) {
                        return Ok(None);
                    }
                    if format >= 4 {
                        ends = Some(run_ends(path)?);
                        tl.recorded_boundaries = true;
                    }
                }
                Event::In(p) if p.state == "play" => {
                    let interesting = matches!(
                        p.name.as_str(),
                        "login"
                            | "respawn"
                            | "open_window"
                            | "close_window"
                            | "window_items"
                            | "set_slot"
                            | "held_item_slot"
                            | "craft_progress_bar"
                    );
                    if !interesting {
                        break 'ev;
                    }
                    tl.in_seen += 1;
                    let pk = match V767::decode(State::Play, Dir::ToClient, p.id, &p.body) {
                        Ok(aipbot::proto::v767::Packet::PlayC(x)) => x,
                        _ => {
                            tl.decode_err += 1;
                            break 'ev;
                        }
                    };
                    ctx.note(format!(
                        "{line} in {} {}",
                        p.name,
                        short(&pk.to_json().to_string())
                    ));
                    match &pk {
                        play_c::Packet::SetSlot(s) => {
                            if s.window_id >= 254 {
                                tl.cursor_255 += 1;
                            }
                            if s.item
                                .anon1
                                .as_ref()
                                .is_some_and(|a| !a.components.is_empty())
                            {
                                tl.with_components += 1;
                            }
                        }
                        play_c::Packet::WindowItems(w) => {
                            tl.with_components += w
                                .items
                                .iter()
                                .filter(|s| {
                                    s.anon1.as_ref().is_some_and(|a| !a.components.is_empty())
                                })
                                .count() as u64;
                        }
                        _ => {}
                    }
                    if matches!(pk, play_c::Packet::SetSlot(_)) {
                        n_set_slot += 1;
                        if perturb == 1 && n_set_slot == 5 {
                            break 'ev;
                        }
                    }
                    if matches!(pk, play_c::Packet::OpenWindow(_)) {
                        n_open += 1;
                        if perturb == 2 && n_open == 2 {
                            break 'ev;
                        }
                    }
                    // window 255 / 254: windows.js reads them as -1 / -2 since TASK-20261201-087; the recordings made before that fix are replayed
                    // with the old reading, for exactly the events listed in PRE_FIX_UNSIGNED (an allow-list, docs/proposed/bot-rust/inv.md section 4)
                    let unsigned = matches!(&pk, play_c::Packet::SetSlot(s) if s.window_id >= 254);
                    if unsigned {
                        let key = format!("{}:{line}", event_file(path));
                        let legacy = PRE_FIX_UNSIGNED.contains(&key.as_str());
                        tl.unsigned.push(format!(
                            "{key}{}",
                            if legacy { " (pre-fix reading)" } else { "" }
                        ));
                        inv.native.legacy_unsigned = legacy;
                    }
                    if let Some(r) = inv.packet(&pk) {
                        echo = Some(enc(&r));
                    }
                    inv.native.legacy_unsigned = false;
                }
                Event::Out(p) if p.state == "play" => {
                    if !matches!(
                        p.name.as_str(),
                        "window_click" | "held_item_slot" | "close_window" | "block_dig"
                    ) {
                        break 'ev;
                    }
                    let Ok(aipbot::proto::v767::Packet::PlayS(pk)) =
                        V767::decode(State::Play, Dir::ToServer, p.id, &p.body)
                    else {
                        tl.decode_err += 1;
                        break 'ev;
                    };
                    ctx.note(format!(
                        "{line} out {} {}",
                        p.name,
                        short(&pk.to_json().to_string())
                    ));
                    if let Some(cs) = craft.as_mut() {
                        if matches!(
                            pk,
                            play_s::Packet::WindowClick(_) | play_s::Packet::CloseWindow(_)
                        ) {
                            match cs.next_out(
                                &mut inv,
                                p.t,
                                matches!(pk, play_s::Packet::WindowClick(_)),
                            ) {
                                Some(m) => {
                                    tl.craft_packets += 1;
                                    if enc(&m) != p.body {
                                        tl.click_bad += 1;
                                        first_err(&mut tl, &ctx, line, format!("craft packet differs\n      mine     {}\n      recorded {}", short(&m.to_json().to_string()), short(&pk.to_json().to_string())));
                                    }
                                    break 'ev;
                                }
                                None if cs.machine.is_some() => {
                                    tl.click_bad += 1;
                                    first_err(
                                        &mut tl,
                                        &ctx,
                                        line,
                                        format!(
                                            "craft: JS sent {} while the craft waits ({:?})",
                                            p.name, cs.state
                                        ),
                                    );
                                }
                                None => {}
                            }
                        }
                    }
                    match &pk {
                        play_s::Packet::WindowClick(c) => {
                            let mine = if c.state_id == -1
                                && c.slot == -999
                                && c.mode == 5
                                && c.mouse_button == 2
                            {
                                tl.syncs += 1;
                                Ok(play_s::Packet::WindowClick(inv.sync()))
                            } else {
                                tl.clicks += 1;
                                if perturb == 3 && tl.clicks == 3 {
                                    let mut copy = inv.clone();
                                    let r = copy.click(c.slot, c.mouse_button, c.mode);
                                    r.map(|r| play_s::Packet::WindowClick(r.packet))
                                } else {
                                    inv.click(c.slot, c.mouse_button, c.mode)
                                        .map(|r| play_s::Packet::WindowClick(r.packet))
                                }
                            };
                            match mine {
                                Ok(m) => {
                                    let b = enc(&m);
                                    if b != p.body {
                                        tl.click_bad += 1;
                                        let mj = m.to_json().to_string();
                                        first_err(&mut tl, &ctx, line, format!("window_click differs\n      mine     {}\n      recorded {}", short(&mj), short(&pk.to_json().to_string())));
                                    }
                                }
                                Err(InvError::Unmodelled { window }) => {
                                    tl.unmodelled += 1;
                                    first_err(&mut tl, &ctx, line, format!("click on window {window}: not modelled by the native client (mineflayer's own click ran)"));
                                }
                                Err(e) => {
                                    first_err(&mut tl, &ctx, line, format!("click failed: {e:?}"))
                                }
                            }
                        }
                        play_s::Packet::HeldItemSlot(h) => {
                            if let Some(e) = echo.take() {
                                tl.echoes += 1;
                                if e != p.body {
                                    tl.select_bad += 1;
                                    first_err(
                                        &mut tl,
                                        &ctx,
                                        line,
                                        "held_item_slot echo differs".into(),
                                    );
                                }
                                break 'ev;
                            }
                            tl.selects += 1;
                            match inv.select(i64::from(h.slot_id)) {
                                Some(m) => {
                                    if enc(&play_s::Packet::HeldItemSlot(m)) != p.body {
                                        tl.select_bad += 1;
                                        first_err(
                                            &mut tl,
                                            &ctx,
                                            line,
                                            "held_item_slot differs".into(),
                                        );
                                    }
                                }
                                None => {
                                    tl.select_bad += 1;
                                    first_err(
                                        &mut tl,
                                        &ctx,
                                        line,
                                        format!(
                                            "held_item_slot {} sent while it was selected",
                                            h.slot_id
                                        ),
                                    );
                                }
                            }
                        }
                        play_s::Packet::CloseWindow(c) => {
                            tl.closes += 1;
                            let x = i32::from(c.window_id);
                            let cur = inv.current.as_ref().map(|w| w.id);
                            let mine = if cur.is_some_and(|i| i as u8 == c.window_id)
                                || (x == 0 && cur.is_none())
                            {
                                Some(inv.close())
                            } else if let Some(p) = inv.close_gone(x) {
                                Some(p)
                            } else {
                                inv.close_native()
                            };
                            match mine {
                                Some(m)
                                    if enc(&play_s::Packet::CloseWindow(m.clone())) == p.body => {}
                                m => {
                                    tl.close_bad += 1;
                                    first_err(
                                        &mut tl,
                                        &ctx,
                                        line,
                                        format!("close_window {x}: mine {m:?}, open {cur:?}"),
                                    );
                                }
                            }
                        }
                        play_s::Packet::BlockDig(d) => match d.status {
                            3 | 4 => {
                                tl.keys += 1;
                                inv.drop_held(d.status == 3);
                            }
                            6 => {
                                tl.keys += 1;
                                inv.swap_hands();
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }
                Event::Tick(t) => {
                    tl.ticks += 1;
                    if perturb == 4 && tl.ticks == 50 {
                        inv.quick_bar = Some(8);
                    }
                    if t.rows.is_some() {
                        tl.rows += 1;
                    }
                    if let Some(e) = check_tick(&inv, &t) {
                        tl.tick_bad += 1;
                        first_err(&mut tl, &ctx, line, format!("tick k={}: {e}", t.k));
                    }
                }
                _ => {}
            }
        }
        // FORMAT 4: the run of packets that met the craft's wait ended with this one (recorded read boundaries)
        if run_end {
            if let (Some(cs), Some(t)) = (craft.as_mut(), t_ev) {
                cs.poll(&mut inv, t);
            }
        }
    }
    let _ = format;
    Ok(Some(tl))
}

#[test]
fn inv_l2_corpus() {
    let Ok(root) = std::env::var("AIPBOT_CORPUS") else {
        eprintln!("AIPBOT_CORPUS not set: skipped");
        return;
    };
    let root = PathBuf::from(root);
    if !root.is_dir() {
        eprintln!("{} absent: skipped", root.display());
        return;
    }
    let only: Vec<String> = std::env::var("INV_L2_RUNS")
        .ok()
        .map(|s| {
            s.split(',')
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut runs: Vec<PathBuf> = std::fs::read_dir(&root)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    runs.sort();
    for r in runs {
        let name = r
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !name.starts_with("corpus-")
            || (!only.is_empty() && !only.iter().any(|o| name.contains(o.as_str())))
        {
            continue;
        }
        if let Ok((bots, _)) = corpus::run_files(&r) {
            files.extend(bots);
        }
    }
    let items = Arc::new(ItemTable::new(&Registry::vanilla()));
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let queue = Arc::new(std::sync::Mutex::new(files.clone()));
    let results = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut hs = Vec::new();
    for _ in 0..threads {
        let (q, res, items) = (queue.clone(), results.clone(), items.clone());
        hs.push(std::thread::spawn(move || loop {
            let next = q.lock().ok().and_then(|mut q| q.pop());
            let Some(f) = next else { break };
            let r = replay(&f, items.clone(), 0);
            if let Ok(mut v) = res.lock() {
                v.push((f, r));
            }
        }));
    }
    for h in hs {
        let _ = h.join();
    }
    let mut res = std::mem::take(&mut *results.lock().expect("results"));
    res.sort_by(|a, b| a.0.cmp(&b.0));
    let mut bad = 0u64;
    let mut sum = Tally::default();
    let mut n = 0;
    for (f, r) in &res {
        let name = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        match r {
            Err(e) => {
                bad += 1;
                eprintln!("{name}: ERROR {e}");
            }
            Ok(None) => {}
            Ok(Some(t)) => {
                n += 1;
                let b = t.tick_bad
                    + t.click_bad
                    + t.unmodelled
                    + t.select_bad
                    + t.close_bad
                    + t.decode_err;
                bad += b;
                eprintln!(
                    "{name}: ticks {} (rows {}) bad {} | crafts {} ({} packets, read boundaries {}) | clicks {} bad {} unmodelled {} syncs {} | selects {} echoes {} bad {} | closes {} bad {} | Q/F {} | set_slot w255 {} | componented {} | in {} undecodable {}",
                    t.ticks, t.rows, t.tick_bad, t.crafts, t.craft_packets, if t.recorded_boundaries { "recorded" } else { "inferred" }, t.clicks, t.click_bad, t.unmodelled, t.syncs, t.selects, t.echoes, t.select_bad, t.closes, t.close_bad, t.keys, t.cursor_255, t.with_components, t.in_seen, t.decode_err
                );
                for u in &t.unsigned {
                    eprintln!("  set_slot window 255/254 at {u}");
                }
                if let Some(fm) = &t.first {
                    eprintln!("  FIRST MISMATCH {fm}");
                }
                sum.ticks += t.ticks;
                sum.clicks += t.clicks;
                sum.selects += t.selects + t.echoes;
                sum.closes += t.closes;
            }
        }
    }
    eprintln!(
        "TOTAL {n} files of FORMAT 2 and later: ticks {}, clicks {}, held_item_slot {}, closes {}; mismatches {bad}",
        sum.ticks, sum.clicks, sum.selects, sum.closes
    );
    assert_eq!(bad, 0, "client::inv L2 mismatches on the corpus");
    // negative controls on the container test: each perturbation must be caught
    if let Some((f, _)) = res
        .iter()
        .find(|(f, r)| f.to_string_lossy().contains("container_b") && matches!(r, Ok(Some(_))))
    {
        for k in 1..=4u8 {
            let t = replay(f, items.clone(), k)
                .ok()
                .flatten()
                .unwrap_or_default();
            let b = t.tick_bad + t.click_bad + t.unmodelled + t.select_bad + t.close_bad;
            eprintln!(
                "negative control {k}: {b} mismatches; first: {}",
                t.first
                    .as_deref()
                    .unwrap_or("-")
                    .lines()
                    .next()
                    .unwrap_or("")
            );
            assert!(b > 0, "negative control {k} not caught");
        }
    }
}
