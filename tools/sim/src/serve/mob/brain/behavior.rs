//! BehaviorControl and its kinds (world/entity/ai/behavior): Behavior (entry conditions, the duration drawn from the level's random,
//! tryStart / tickOrStop / doStop), OneShot with the declarative BehaviorBuilder, GateBehavior (OrderPolicy ORDERED / SHUFFLED, RunningPolicy
//! RUN_ONE / TRY_ALL) over a ShufflingList, RunOne and DoNothing.
//!
//! BehaviorBuilder in Rust: a `BehaviorBuilder.create(instance -> instance.group(present(A), absent(B), registered(C)).apply(...))` is a
//! `Trigger` whose `trigger` first checks `br.cond(&[(A, Present), (B, Absent), (C, Registered)])` (the group's order; the first failed
//! condition ends it, as the TriggerWithResult chain returns null) and then runs the lambda's body, reading and writing the memories
//! through the brain (MemoryAccessor.set / setOrErase / setWithExpiry / erase are Brain.put / set / put_expiry / erase).
use super::{Brain, Mem, MemSt, Mob, Server};
use crate::jrand::JRandom;
use std::fmt::Debug;

/// Behavior.Status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status { Stopped, Running }

/// The abstract methods of Behavior a behaviour implements (each defaults to Behavior's own).
pub trait Task: Debug + TaskClone {
    fn name(&self) -> &'static str;
    /// Behavior.checkExtraStartConditions.
    fn extra(&mut self, _srv: &mut Server, _m: &mut Mob, _br: &mut Brain) -> bool { true }
    /// Behavior.start.
    fn start(&mut self, _srv: &mut Server, _m: &mut Mob, _br: &mut Brain, _t: i64) {}
    /// Behavior.tick.
    fn tick(&mut self, _srv: &mut Server, _m: &mut Mob, _br: &mut Brain, _t: i64) {}
    /// Behavior.stop.
    fn stop(&mut self, _srv: &mut Server, _m: &mut Mob, _br: &mut Brain, _t: i64) {}
    /// Behavior.canStillUse.
    fn still(&mut self, _srv: &mut Server, _m: &mut Mob, _br: &mut Brain, _t: i64) -> bool { false }
    /// Behavior.timedOut.
    fn timed_out(&mut self, end: i64, t: i64) -> bool { t > end }
}
/// The lambda of a OneShot (Trigger.trigger).
pub trait Trigger: Debug + TriggerClone {
    fn name(&self) -> &'static str;
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool;
}
pub trait TaskClone { fn clone_box(&self) -> Box<dyn Task>; }
impl<T: Task + Clone + 'static> TaskClone for T { fn clone_box(&self) -> Box<dyn Task> { Box::new(self.clone()) } }
impl Clone for Box<dyn Task> { fn clone(&self) -> Self { self.clone_box() } }
pub trait TriggerClone { fn clone_box(&self) -> Box<dyn Trigger>; }
impl<T: Trigger + Clone + 'static> TriggerClone for T { fn clone_box(&self) -> Box<dyn Trigger> { Box::new(self.clone()) } }
impl Clone for Box<dyn Trigger> { fn clone(&self) -> Self { self.clone_box() } }

/// Behavior: its state around a Task.
#[derive(Clone, Debug)]
pub struct Beh { pub status: Status, pub entry: Vec<(Mem, MemSt)>, pub min: i32, pub max: i32, pub end: i64, pub task: Box<dyn Task> }
/// OneShot: its status around a Trigger.
#[derive(Clone, Debug)]
pub struct Shot { pub status: Status, pub trig: Box<dyn Trigger> }
/// DoNothing.
#[derive(Clone, Debug)]
pub struct Nothing { pub status: Status, pub min: i32, pub max: i32, pub end: i64 }
/// GateBehavior.OrderPolicy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order { Ordered, Shuffled }
/// GateBehavior.RunningPolicy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Running { RunOne, TryAll }
/// GateBehavior.
#[derive(Clone, Debug)]
pub struct Gate { pub status: Status, pub entry: Vec<(Mem, MemSt)>, pub exit_erased: Vec<Mem>, pub order: Order, pub running: Running, pub list: Shuffling<Ctl>, pub name: &'static str }

/// ShufflingList: weighted entries and the list's own random (RandomSource.create(): seeded from the clock in vanilla, here from the
/// level's shuffle counter when the list is made, Ents::shuffle_rng: the DT mod seeds the real lists the same way, mixin ShufflingSeed).
#[derive(Clone, Debug)]
pub struct Shuffling<T> { pub entries: Vec<(T, i32, f64)>, pub rng: JRandom }
impl<T> Shuffling<T> {
    pub fn new(rng: JRandom) -> Shuffling<T> { Shuffling { entries: vec![], rng } }
    /// ShufflingList.add.
    pub fn add(&mut self, v: T, weight: i32) { self.entries.push((v, weight, 0.0)); }
    /// ShufflingList.shuffle: each entry draws nextFloat in list order and gets -f^(1/weight) (WeightedEntry.setRandom: 1.0F / weight in
    /// float), then the list is sorted ascending by it (List.sort: stable; Double.compare).
    pub fn shuffle(&mut self) {
        for e in self.entries.iter_mut() { let f = self.rng.next_float(); e.2 = -(f as f64).powf((1.0f32 / e.1 as f32) as f64); }
        self.entries.sort_by(|a, b| a.2.total_cmp(&b.2));
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> { self.entries.iter().map(|e| &e.0) }
}

/// BehaviorControl.
#[derive(Clone, Debug)]
pub enum Ctl { Beh(Beh), Shot(Shot), Gate(Gate), Nothing(Nothing) }

impl Ctl {
    /// new Behavior(entryCondition, minDuration, maxDuration) around a task (Behavior(map) has 60, 60).
    pub fn beh(entry: Vec<(Mem, MemSt)>, min: i32, max: i32, task: impl Task + 'static) -> Ctl { Ctl::Beh(Beh { status: Status::Stopped, entry, min, max, end: 0, task: Box::new(task) }) }
    /// A OneShot (BehaviorBuilder.create) around a trigger.
    pub fn shot(t: impl Trigger + 'static) -> Ctl { Ctl::Shot(Shot { status: Status::Stopped, trig: Box::new(t) }) }
    /// new DoNothing(min, max).
    pub fn nothing(min: i32, max: i32) -> Ctl { Ctl::Nothing(Nothing { status: Status::Stopped, min, max, end: 0 }) }
    /// new GateBehavior(entryCondition, exitErasedMemories, orderPolicy, runningPolicy, list): its ShufflingList's random is made now.
    pub fn gate(srv: &mut Server, entry: Vec<(Mem, MemSt)>, exit_erased: Vec<Mem>, order: Order, running: Running, list: Vec<(Ctl, i32)>) -> Ctl {
        let mut l = Shuffling::new(srv.ents.shuffle_rng());
        for (c, w) in list { l.add(c, w); }
        Ctl::Gate(Gate { status: Status::Stopped, entry, exit_erased, order, running, list: l, name: "GateBehavior" })
    }
    /// new RunOne(entryCondition, list): SHUFFLED, RUN_ONE, nothing erased on exit.
    pub fn run_one(srv: &mut Server, entry: Vec<(Mem, MemSt)>, list: Vec<(Ctl, i32)>) -> Ctl {
        let mut c = Ctl::gate(srv, entry, vec![], Order::Shuffled, Running::RunOne, list);
        if let Ctl::Gate(g) = &mut c { g.name = "RunOne"; }
        c
    }
    /// A stand-in while the real behaviour is taken out of the brain.
    pub fn placeholder() -> Ctl { Ctl::nothing(0, 0) }
    pub fn status(&self) -> Status { match self { Ctl::Beh(b) => b.status, Ctl::Shot(s) => s.status, Ctl::Gate(g) => g.status, Ctl::Nothing(n) => n.status } }
    /// BehaviorControl.debugString.
    pub fn name(&self) -> String {
        match self { Ctl::Beh(b) => b.task.name().to_string(), Ctl::Shot(s) => format!("OneShot[{}]", s.trig.name()), Ctl::Gate(g) => g.name.to_string(), Ctl::Nothing(_) => "DoNothing".to_string() }
    }
    /// BehaviorControl.tryStart.
    pub fn try_start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        match self {
            // Behavior.tryStart: the entry conditions, checkExtraStartConditions, the duration from the level's random, start
            Ctl::Beh(b) => {
                if !br.cond(&b.entry) || !b.task.extra(srv, m, br) { return false; }
                b.status = Status::Running;
                let i = b.min.wrapping_add(srv.s.rt.random.next_int_b(b.max.wrapping_add(1).wrapping_sub(b.min)));
                b.end = t + i as i64;
                b.task.start(srv, m, br, t);
                true
            }
            Ctl::Shot(s) => { if s.trig.trigger(srv, m, br, t) { s.status = Status::Running; true } else { false } }
            Ctl::Nothing(n) => { n.status = Status::Running; let i = n.min + srv.s.rt.random.next_int_b(n.max + 1 - n.min); n.end = t + i as i64; true }
            // GateBehavior.tryStart: running even when no member starts
            Ctl::Gate(g) => {
                if !br.cond(&g.entry) { return false; }
                g.status = Status::Running;
                if g.order == Order::Shuffled { g.list.shuffle(); }
                for e in g.list.entries.iter_mut() {
                    if e.0.status() != Status::Stopped { continue; }
                    let ok = e.0.try_start(srv, m, br, t);
                    if ok && g.running == Running::RunOne { break; }
                }
                true
            }
        }
    }
    /// BehaviorControl.tickOrStop.
    pub fn tick_or_stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        match self {
            Ctl::Beh(b) => {
                let end = b.end;
                if !b.task.timed_out(end, t) && b.task.still(srv, m, br, t) { b.task.tick(srv, m, br, t); } else { self.do_stop(srv, m, br, t); }
            }
            Ctl::Shot(_) => self.do_stop(srv, m, br, t),
            Ctl::Nothing(n) => { if t > n.end { n.status = Status::Stopped; } }
            Ctl::Gate(g) => {
                for e in g.list.entries.iter_mut() { if e.0.status() == Status::Running { e.0.tick_or_stop(srv, m, br, t); } }
                if g.list.iter().all(|c| c.status() != Status::Running) { self.do_stop(srv, m, br, t); }
            }
        }
    }
    /// BehaviorControl.doStop.
    pub fn do_stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        match self {
            Ctl::Beh(b) => { b.status = Status::Stopped; b.task.stop(srv, m, br, t); }
            Ctl::Shot(s) => s.status = Status::Stopped,
            Ctl::Nothing(n) => n.status = Status::Stopped,
            Ctl::Gate(g) => {
                g.status = Status::Stopped;
                for e in g.list.entries.iter_mut() { if e.0.status() == Status::Running { e.0.do_stop(srv, m, br, t); } }
                for &mm in &g.exit_erased { br.erase(mm); }
            }
        }
    }
}
