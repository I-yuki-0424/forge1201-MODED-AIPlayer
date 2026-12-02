//! src/work/bot/queue.js: a line for one thing only one bot (or a few) can use at a time (a bed, a chest). Bots take a place in line, are
//! served first come first served, and a bot that holds the front place too long (`hold_ms`) or waits too long (`wait_ms`) is taken out so
//! that the ones behind it never wait for it.
//!
//! The JS line runs on timers (setTimeout for the hold limit and the wait limit, a 500 ms interval for the waiter's cancel). Here the line is
//! a value shared by the bots of a host (`Arc<Gates>`, one lock), and time is an argument: every call says what time it is (the bots' clock,
//! game time in the simulator), and [`Gates::expire`] applies what the timers would have done by then. A waiting bot asks [`Gates::poll`]
//! once per physics tick (work::bot::env), a holder's command checks its ticket at every resume, so a limit is seen within one tick of the
//! moment the JS timer fires (the cancel is seen within a tick instead of within 500 ms).

use crate::skills::runner::Cancel;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// How many bots may use a key at once (`slotsFor(key)`); default one.
pub type SlotsFor = Arc<dyn Fn(&str) -> usize + Send + Sync>;

/// queue.js `Gates` options.
#[derive(Clone)]
pub struct GatesO {
    pub hold_ms: f64,
    pub wait_ms: f64,
    pub slots_for: Option<SlotsFor>,
}

impl Default for GatesO {
    fn default() -> GatesO {
        GatesO {
            hold_ms: 45000.0,
            wait_ms: 240000.0,
            slots_for: None,
        }
    }
}

/// What a ticket's holder and the line share (queue.js `ticket`).
#[derive(Debug)]
pub struct TicketState {
    pub id: u64,
    pub who: String,
    pub key: String,
    evicted: AtomicBool,
    left: AtomicBool,
}

impl TicketState {
    pub fn evicted(&self) -> bool {
        self.evicted.load(Ordering::SeqCst)
    }
    pub fn left(&self) -> bool {
        self.left.load(Ordering::SeqCst)
    }
}

/// A place in line that came to the front (queue.js's resolved ticket).
#[derive(Clone)]
pub struct Ticket {
    pub st: Arc<TicketState>,
    gates: Arc<Gates>,
    cancel: Option<Cancel>,
}

impl Ticket {
    /// `ticket.cancelled`: the caller's cancel or the turn ran out.
    pub fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(Cancel::is_set) || self.st.evicted()
    }
    pub fn evicted(&self) -> bool {
        self.st.evicted()
    }
    pub fn left(&self) -> bool {
        self.st.left()
    }
    /// `ticket.leave()` (idempotent; an evicted ticket leaving late changes nothing).
    pub fn leave(&self, now: f64) {
        self.gates.leave(&self.st, now);
    }
    /// `ticket.renew()`: a visit of several commands renews the hold limit after each.
    pub fn renew(&self, now: f64) {
        self.gates.renew(&self.st, now);
    }
}

struct Holder {
    st: Arc<TicketState>,
    until: f64,
    hold_ms: f64,
    cancel: Option<Cancel>,
}

struct Waiter {
    st: Arc<TicketState>,
    deadline: f64,
    wait_ms: f64,
    hold_ms: f64,
    cancel: Option<Cancel>,
}

struct Gate {
    slots: usize,
    holders: Vec<Holder>,
    line: Vec<Waiter>,
}

/// How a waiter's turn stands.
#[derive(Clone)]
pub enum Turn {
    /// still in line (its place: 0 = the front)
    Waiting(usize),
    /// served: the ticket
    Served(Ticket),
    /// `waited N s in line for KEY` (reason timeout)
    Timeout(String),
    /// `cancelled in line`
    Cancelled,
}

#[derive(Default)]
struct Inner {
    gates: HashMap<String, Gate>,
    /// waiters that left the line by timeout or cancel, until they poll (id -> message, None = cancelled)
    dropped: HashMap<u64, Option<String>>,
    /// served tickets not yet handed to their waiter
    served: HashMap<u64, Arc<TicketState>>,
    /// the order the gates were opened in (queue.js's Map keeps insertion order: `busy()` lists in it)
    order: Vec<String>,
}

/// queue.js `Gates`.
pub struct Gates {
    pub o: GatesO,
    inner: Mutex<Inner>,
    seq: AtomicU64,
}

/// A place in line before it is served.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub key: String,
}

/// One line of `busy()`.
#[derive(Clone, Debug, PartialEq)]
pub struct Busy {
    pub key: String,
    pub line: Vec<String>,
    pub serving: usize,
    pub slots: usize,
}

impl Gates {
    pub fn new(o: GatesO) -> Arc<Gates> {
        Arc::new(Gates {
            o,
            inner: Mutex::new(Inner::default()),
            seq: AtomicU64::new(0),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `gates.enter(key, who, {cancel, holdMs, waitMs})`: a place in line; [`Gates::poll`] says when it is served. The front place is given
    /// at once when there is room (as the JS `_next` inside `enter`).
    pub fn enter(
        &self,
        key: &str,
        who: &str,
        cancel: Option<Cancel>,
        hold_ms: Option<f64>,
        wait_ms: Option<f64>,
        now: f64,
    ) -> Entry {
        let id = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let mut g = self.lock();
        self.expire_in(&mut g, now);
        if !g.gates.contains_key(key) {
            let slots = self.o.slots_for.as_ref().map_or(1, |f| f(key)).max(1);
            g.gates.insert(
                key.to_string(),
                Gate {
                    slots,
                    holders: Vec::new(),
                    line: Vec::new(),
                },
            );
            g.order.push(key.to_string());
        }
        let (hold_ms, wait_ms) = (
            hold_ms.unwrap_or(self.o.hold_ms),
            wait_ms.unwrap_or(self.o.wait_ms),
        );
        let st = Arc::new(TicketState {
            id,
            who: who.to_string(),
            key: key.to_string(),
            evicted: AtomicBool::new(false),
            left: AtomicBool::new(false),
        });
        if let Some(gate) = g.gates.get_mut(key) {
            gate.line.push(Waiter {
                st,
                deadline: now + wait_ms,
                wait_ms,
                hold_ms,
                cancel,
            });
        }
        Self::next(&mut g, key, now);
        Entry {
            id,
            key: key.to_string(),
        }
    }

    /// Where the entry stands now (the timers applied first).
    pub fn poll(self: &Arc<Self>, e: &Entry, now: f64) -> Turn {
        let mut g = self.lock();
        self.expire_in(&mut g, now);
        if let Some(st) = g.served.remove(&e.id) {
            let cancel = g
                .gates
                .get(&e.key)
                .and_then(|gt| gt.holders.iter().find(|h| h.st.id == e.id))
                .and_then(|h| h.cancel.clone());
            drop(g);
            return Turn::Served(Ticket {
                st,
                gates: self.clone(),
                cancel,
            });
        }
        if let Some(m) = g.dropped.remove(&e.id) {
            return match m {
                Some(msg) => Turn::Timeout(msg),
                None => Turn::Cancelled,
            };
        }
        let place = g.gates.get(&e.key).and_then(|gt| {
            let h = gt.holders.len();
            gt.line.iter().position(|w| w.st.id == e.id).map(|i| h + i)
        });
        Turn::Waiting(place.unwrap_or(0))
    }

    /// What the JS timers would have done by `now`: holders past their hold limit are evicted (their ticket says so; the next is served),
    /// waiters past their wait limit or with their cancel set leave the line.
    pub fn expire(&self, now: f64) {
        let mut g = self.lock();
        self.expire_in(&mut g, now);
    }

    fn expire_in(&self, g: &mut Inner, now: f64) {
        let keys: Vec<String> = g.order.clone();
        for k in keys {
            // evictions and drops in the order the timers would fire: earliest first
            while let Some(gate) = g.gates.get_mut(&k) {
                let mut best: Option<(f64, bool, usize)> = None;
                for (i, h) in gate.holders.iter().enumerate() {
                    if h.until <= now && best.is_none_or(|b| h.until < b.0) {
                        best = Some((h.until, true, i));
                    }
                }
                for (i, w) in gate.line.iter().enumerate() {
                    let c = w.cancel.as_ref().is_some_and(Cancel::is_set);
                    let t = if c { f64::NEG_INFINITY } else { w.deadline };
                    if (c || w.deadline <= now) && best.is_none_or(|b| t < b.0) {
                        best = Some((t, false, i));
                    }
                }
                let Some((at, holder, i)) = best else {
                    break;
                };
                // the moment the timer fired (a cancel is seen at its poll: now)
                let at = if at.is_finite() { at } else { now };
                if holder {
                    let h = gate.holders.remove(i);
                    h.st.evicted.store(true, Ordering::SeqCst);
                    h.st.left.store(true, Ordering::SeqCst);
                } else {
                    let w = gate.line.remove(i);
                    let msg = if w.cancel.as_ref().is_some_and(Cancel::is_set) {
                        None
                    } else {
                        Some(format!(
                            "waited {} s in line for {k}",
                            js_round(w.wait_ms / 1000.0)
                        ))
                    };
                    g.dropped.insert(w.st.id, msg);
                }
                Self::next(g, &k, at);
            }
        }
        Self::idle(g);
    }

    fn next(g: &mut Inner, key: &str, now: f64) {
        let mut served = Vec::new();
        if let Some(gate) = g.gates.get_mut(key) {
            while gate.holders.len() < gate.slots && !gate.line.is_empty() {
                let w = gate.line.remove(0);
                gate.holders.push(Holder {
                    st: w.st.clone(),
                    until: now + w.hold_ms,
                    hold_ms: w.hold_ms,
                    cancel: w.cancel,
                });
                served.push(w.st);
            }
        }
        for st in served {
            g.served.insert(st.id, st);
        }
    }

    fn idle(g: &mut Inner) {
        let empty: Vec<String> = g
            .gates
            .iter()
            .filter(|(_, gt)| gt.holders.is_empty() && gt.line.is_empty())
            .map(|(k, _)| k.clone())
            .collect();
        for k in empty {
            g.gates.remove(&k);
            g.order.retain(|o| *o != k);
        }
    }

    fn leave(&self, st: &Arc<TicketState>, now: f64) {
        if st.left.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut g = self.lock();
        if let Some(gate) = g.gates.get_mut(&st.key) {
            gate.holders.retain(|h| h.st.id != st.id);
        }
        // a ticket served but never picked up by its waiter is given back too
        g.served.remove(&st.id);
        Self::next(&mut g, &st.key.clone(), now);
        self.expire_in(&mut g, now);
    }

    fn renew(&self, st: &Arc<TicketState>, now: f64) {
        if st.left() || st.evicted() {
            return;
        }
        let mut g = self.lock();
        if let Some(h) = g
            .gates
            .get_mut(&st.key)
            .and_then(|gt| gt.holders.iter_mut().find(|h| h.st.id == st.id))
        {
            h.until = now + h.hold_ms;
        }
    }

    /// Leaves the line without being served (a waiter that gives up).
    pub fn abandon(&self, e: &Entry, now: f64) {
        let mut g = self.lock();
        if let Some(gate) = g.gates.get_mut(&e.key) {
            gate.line.retain(|w| w.st.id != e.id);
        }
        g.dropped.remove(&e.id);
        if let Some(st) = g.served.remove(&e.id) {
            st.left.store(true, Ordering::SeqCst);
            if let Some(gate) = g.gates.get_mut(&e.key) {
                gate.holders.retain(|h| h.st.id != e.id);
            }
        }
        Self::next(&mut g, &e.key, now);
        self.expire_in(&mut g, now);
    }

    /// `gate.snapshot()`: who is in line, front first (the holders, then the waiters).
    pub fn snapshot(&self, key: &str) -> Vec<String> {
        let g = self.lock();
        g.gates.get(key).map_or_else(Vec::new, |gt| {
            gt.holders
                .iter()
                .map(|h| h.st.who.clone())
                .chain(gt.line.iter().map(|w| w.st.who.clone()))
                .collect()
        })
    }
    /// `gate.holder.who`
    pub fn holder(&self, key: &str) -> Option<String> {
        let g = self.lock();
        g.gates
            .get(key)
            .and_then(|gt| gt.holders.first().map(|h| h.st.who.clone()))
    }
    /// `gates.gates.size`
    pub fn size(&self) -> usize {
        self.lock().gates.len()
    }
    /// `busy()`: the lines with someone in them, in the order they were opened.
    pub fn busy(&self) -> Vec<Busy> {
        let g = self.lock();
        g.order
            .iter()
            .filter_map(|k| {
                let gt = g.gates.get(k)?;
                let line: Vec<String> = gt
                    .holders
                    .iter()
                    .map(|h| h.st.who.clone())
                    .chain(gt.line.iter().map(|w| w.st.who.clone()))
                    .collect();
                (!line.is_empty()).then(|| Busy {
                    key: k.clone(),
                    line,
                    serving: gt.holders.len(),
                    slots: gt.slots,
                })
            })
            .collect()
    }
}

/// `Math.round(x)` (half up).
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// queue.js `byName`: `localeCompare(..., 'en', {numeric: true})` over bot names (digit runs by value): Work2 before Work10.
pub fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    fn runs(s: &str) -> Vec<(bool, &str)> {
        let mut v = Vec::new();
        let mut start = 0;
        let bytes = s.as_bytes();
        for i in 1..=bytes.len() {
            if i == bytes.len() || bytes[i].is_ascii_digit() != bytes[start].is_ascii_digit() {
                v.push((bytes[start].is_ascii_digit(), &s[start..i]));
                start = i;
            }
        }
        v
    }
    let (ra, rb) = (runs(a), runs(b));
    for (x, y) in ra.iter().zip(rb.iter()) {
        let o = match (x.0, y.0) {
            (true, true) => {
                let (p, q) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
                p.len().cmp(&q.len()).then(p.cmp(q))
            }
            _ => crate::work::js::locale_cmp(x.1, y.1),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ra.len().cmp(&rb.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served(g: &Arc<Gates>, e: &Entry, now: f64) -> Ticket {
        match g.poll(e, now) {
            Turn::Served(t) => t,
            _ => panic!("not served"),
        }
    }

    #[test]
    fn first_come_first_served_one_at_a_time() {
        // test_work_queue_pure.js 'queue: first come first served ...'
        let g = Gates::new(GatesO {
            hold_ms: 5000.0,
            wait_ms: 5000.0,
            slots_for: None,
        });
        let mut now = 0.0;
        let es: Vec<Entry> = ["Work1", "Work2", "Work3", "Work4"]
            .iter()
            .map(|w| g.enter("bed:1,1,1", w, None, None, None, now))
            .collect();
        let mut order = Vec::new();
        for _ in 0..4 {
            let mut held = Vec::new();
            for e in &es {
                if let Turn::Served(t) = g.poll(e, now) {
                    held.push(t);
                }
            }
            assert_eq!(held.len(), 1, "one at a time");
            order.push(held[0].st.who.clone());
            now += 15.0;
            held[0].leave(now);
        }
        assert_eq!(order, ["Work1", "Work2", "Work3", "Work4"]);
        assert_eq!(g.size(), 0, "an idle line is forgotten");
        let g2 = Gates::new(GatesO {
            hold_ms: 5000.0,
            wait_ms: 5000.0,
            slots_for: None,
        });
        let a = g2.enter("k", "A", None, None, None, 0.0);
        let t1 = served(&g2, &a, 0.0);
        let b = g2.enter("k", "B", None, None, None, 0.0);
        let c = g2.enter("k", "C", None, None, None, 0.0);
        assert_eq!(g2.snapshot("k"), ["A", "B", "C"]);
        assert!(matches!(g2.poll(&c, 0.0), Turn::Waiting(2)));
        assert_eq!(g2.busy()[0].line.len(), 3);
        t1.leave(1.0);
        let t2 = served(&g2, &b, 1.0);
        assert_eq!(g2.holder("k").as_deref(), Some("B"));
        t2.leave(2.0);
        served(&g2, &c, 2.0).leave(3.0);
        assert_eq!(g2.size(), 0);
    }

    #[test]
    fn eviction_timeout_and_cancel() {
        let g = Gates::new(GatesO {
            hold_ms: 60.0,
            wait_ms: 5000.0,
            slots_for: None,
        });
        let s = g.enter("k", "Slow", None, None, None, 0.0);
        let t1 = served(&g, &s, 0.0);
        let n = g.enter("k", "Next", None, None, None, 0.0);
        assert!(!t1.cancelled());
        assert!(matches!(g.poll(&n, 59.0), Turn::Waiting(1)));
        let t2 = served(&g, &n, 60.0);
        assert!(
            t1.evicted() && t1.cancelled(),
            "the command under the ticket is told to stop"
        );
        assert_eq!(g.holder("k").as_deref(), Some("Next"));
        t1.leave(61.0);
        assert_eq!(
            g.holder("k").as_deref(),
            Some("Next"),
            "the evicted bot leaving late does not release the next one"
        );
        t2.leave(62.0);
        let g2 = Gates::new(GatesO {
            hold_ms: 5000.0,
            wait_ms: 80.0,
            slots_for: None,
        });
        let a = g2.enter("k", "A", None, None, None, 0.0);
        let h = served(&g2, &a, 0.0);
        let b = g2.enter("k", "B", None, None, None, 0.0);
        match g2.poll(&b, 80.0) {
            Turn::Timeout(m) => assert_eq!(m, "waited 0 s in line for k"),
            _ => panic!("no timeout"),
        }
        h.leave(81.0);
        let g3 = Gates::new(GatesO {
            hold_ms: 5000.0,
            wait_ms: 5000.0,
            slots_for: None,
        });
        let cancel = Cancel::default();
        let a = g3.enter("k", "A", None, None, None, 0.0);
        let h3 = served(&g3, &a, 0.0);
        let w = g3.enter("k", "B", Some(cancel.clone()), None, None, 0.0);
        cancel.cancel();
        assert!(matches!(g3.poll(&w, 20.0), Turn::Cancelled));
        assert_eq!(g3.snapshot("k"), ["A"]);
        h3.leave(21.0);
    }

    #[test]
    fn slots_renew_and_by_name() {
        let g = Gates::new(GatesO {
            hold_ms: 100.0,
            wait_ms: 5000.0,
            slots_for: Some(Arc::new(|k: &str| if k.starts_with("box") { 3 } else { 1 })),
        });
        let es: Vec<Entry> = (0..4)
            .map(|i| g.enter("box:1,2,3", &format!("W{i}"), None, None, None, 0.0))
            .collect();
        let ts: Vec<Ticket> = es[..3].iter().map(|e| served(&g, e, 0.0)).collect();
        assert!(matches!(g.poll(&es[3], 0.0), Turn::Waiting(3)));
        assert_eq!(g.busy()[0].serving, 3);
        ts[0].renew(90.0);
        g.expire(100.0);
        assert!(!ts[0].evicted() && ts[1].evicted() && ts[2].evicted());
        let t3 = served(&g, &es[3], 100.0);
        ts[0].leave(101.0);
        t3.leave(101.0);
        assert_eq!(g.size(), 0);
        let mut v = vec!["Work10", "Work2", "Work1", "Work20", "Work3"];
        v.sort_by(|a, b| by_name(a, b));
        assert_eq!(v, ["Work1", "Work2", "Work3", "Work10", "Work20"]);
    }
}
