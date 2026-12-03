//! Activity, Schedule, ScheduleBuilder, Timeline, Keyframe (world/entity/schedule) and the four schedules of 1.21.1: EMPTY, SIMPLE,
//! VILLAGER_BABY, VILLAGER_DEFAULT.
use super::java_string_hash;

/// Activity: every activity of 1.21.1 in registry order. Its hashCode is the name's String.hashCode (the HashMap orders of the brain).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Act { Core, Idle, Work, Play, Rest, Meet, Panic, Raid, PreRaid, Hide, Fight, Celebrate, AdmireItem, Avoid, Ride, PlayDead, LongJump, Ram, Tongue, Swim, LaySpawn, Sniff, Investigate, Roar, Emerge, Dig }
const ACT_NAMES: [&str; 26] = ["core", "idle", "work", "play", "rest", "meet", "panic", "raid", "pre_raid", "hide", "fight", "celebrate", "admire_item", "avoid", "ride", "play_dead",
    "long_jump", "ram", "tongue", "swim", "lay_spawn", "sniff", "investigate", "roar", "emerge", "dig"];
impl Act {
    pub fn name(self) -> &'static str { ACT_NAMES[self as usize] }
    /// Activity.hashCode.
    pub fn hash(self) -> i32 { java_string_hash(self.name()) }
}

/// Keyframe.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Keyframe { pub time: i32, pub value: f32 }
/// Timeline: the keyframes sorted by time, one per time (the last added wins: Int2ObjectAVLTreeMap.put).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Timeline { pub keys: Vec<Keyframe> }
impl Timeline {
    /// Timeline.addKeyframe (+ sortAndDeduplicateKeyframes).
    pub fn add(&mut self, time: i32, value: f32) {
        match self.keys.binary_search_by_key(&time, |k| k.time) { Ok(i) => self.keys[i] = Keyframe { time, value }, Err(i) => self.keys.insert(i, Keyframe { time, value }) }
    }
    /// Timeline.getValueAt: the value of the last keyframe at or before `t`; before the first keyframe, the last keyframe's value (the day
    /// wraps). Vanilla caches the last index (previousIndex); the result is the same for any query order.
    pub fn value_at(&self, t: i32) -> f32 {
        if self.keys.is_empty() { return 0.0; }
        let mut f = self.keys[self.keys.len() - 1].value;
        for k in &self.keys { if k.time > t { break; } f = k.value; }
        f
    }
}
/// Schedule: one timeline per activity, in the order of the HashMap<Activity, Timeline> (ties in getActivityAt go to the first).
#[derive(Clone, PartialEq, Debug)]
pub struct Schedule { pub name: &'static str, pub lines: Vec<(Act, Timeline)> }
impl Schedule {
    /// ScheduleBuilder: changeActivityAt for each (time, activity), then build: a timeline for each activity, and for each transition in
    /// order a 0 keyframe on every other timeline and a 1 keyframe on its own.
    pub fn build(name: &'static str, transitions: &[(i32, Act)]) -> Schedule {
        let mut acts: Vec<Act> = vec![];
        for t in transitions { if !acts.contains(&t.1) { acts.push(t.1); } }
        let h: Vec<i32> = acts.iter().map(|a| a.hash()).collect();
        let order = super::java_hash_order(&h);
        let mut lines: Vec<(Act, Timeline)> = order.into_iter().map(|i| (acts[i], Timeline::default())).collect();
        for &(time, a) in transitions { for l in lines.iter_mut() { l.1.add(time, if l.0 == a { 1.0 } else { 0.0 }); } }
        Schedule { name, lines }
    }
    /// Schedule.EMPTY.
    pub fn empty() -> Schedule { Schedule::build("empty", &[(0, Act::Idle)]) }
    /// Schedule.SIMPLE.
    pub fn simple() -> Schedule { Schedule::build("simple", &[(5000, Act::Work), (11000, Act::Rest)]) }
    /// Schedule.VILLAGER_BABY.
    pub fn villager_baby() -> Schedule { Schedule::build("villager_baby", &[(10, Act::Idle), (3000, Act::Play), (6000, Act::Idle), (10000, Act::Play), (12000, Act::Rest)]) }
    /// Schedule.VILLAGER_DEFAULT.
    pub fn villager_default() -> Schedule { Schedule::build("villager_default", &[(10, Act::Idle), (2000, Act::Work), (9000, Act::Meet), (11000, Act::Idle), (12000, Act::Rest)]) }
    /// Schedule.getActivityAt: the activity whose timeline is highest at `t` (Stream.max: a tie keeps the earlier), IDLE without timelines.
    pub fn activity_at(&self, t: i32) -> Act {
        let mut best: Option<(f64, Act)> = None;
        for (a, l) in &self.lines { let v = l.value_at(t) as f64; if best.map_or(true, |b| v > b.0) { best = Some((v, *a)); } }
        best.map_or(Act::Idle, |b| b.1)
    }
}
