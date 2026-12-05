//! Unit W3a: the data-driven parts of PlacedFeature and ConfiguredFeature: IntProvider, FloatProvider, HeightProvider (VerticalAnchor against
//! the WorldGenerationContext), BlockPredicate, RuleTest, BlockStateProvider, every PlacementModifier type of 1.21.1, and the registries of
//! configured and placed features read from data/wg-1.21.1.json (gen_wg.py).
use super::bs::{bs, Dir, S, F_REPL, F_SOLID, F_SOURCE};
use super::region::{Hm, World};
use crate::json::J;
use crate::wg::noise::{clamp, clamped_map, Normal};
use crate::wg::rand::{Legacy, Rng};
use std::collections::HashMap;
use std::sync::Arc;

pub type P = (i32, i32, i32);
pub fn add(p: P, o: P) -> P { (p.0 + o.0, p.1 + o.1, p.2 + o.2) }
pub fn is_obj(j: &J) -> bool { matches!(j, J::Obj(_)) }
pub fn is_arr(j: &J) -> bool { matches!(j, J::Arr(_)) }
fn off_of(j: &J) -> P { if j.is_null() { (0, 0, 0) } else { (j.at(0).i() as i32, j.at(1).i() as i32, j.at(2).i() as i32) } }

// ---------------------------------------------------------------- random helpers

/// Mth.randomBetweenInclusive / RandomSource.nextIntBetweenInclusive.
pub fn between(r: &mut Rng, i: i32, j: i32) -> i32 { r.next_int_b(j - i + 1) + i }
/// Mth.nextInt(random, i, j): i when i >= j.
pub fn mth_next_int(r: &mut Rng, i: i32, j: i32) -> i32 { if i >= j { i } else { r.next_int_b(j - i + 1) + i } }
/// Mth.nextFloat(random, f, g).
pub fn mth_next_float(r: &mut Rng, f: f32, g: f32) -> f32 { if f >= g { f } else { r.next_float() * (g - f) + f } }
/// Util.shuffle (Collections-style from the end, nextInt(i + 1)).
pub fn shuffle<T>(v: &mut [T], r: &mut Rng) { let mut i = v.len(); while i > 1 { let j = r.next_int_b(i as i32) as usize; v.swap(i - 1, j); i -= 1; } }
/// SimpleWeightedRandomList.getRandomValue: nextInt(total), then the weights in order.
pub fn weighted<'a, T>(l: &'a [(T, i32)], total: i32, r: &mut Rng) -> Option<&'a T> {
    if total <= 0 { return None; }
    let mut i = r.next_int_b(total);
    for (v, w) in l { i -= w; if i < 0 { return Some(v); } }
    None
}

// ---------------------------------------------------------------- value providers

#[derive(Clone, Debug)]
pub enum IntP { C(i32), U(i32, i32), Biased(i32, i32), Clamped(Box<IntP>, i32, i32), Normal(f32, f32, i32, i32), W(Vec<(IntP, i32)>, i32) }
impl IntP {
    pub fn parse(j: &J) -> IntP {
        if !is_obj(j) { return IntP::C(j.i() as i32); }
        let i = |k: &str| j.get(k).i() as i32;
        match j.get("type").s() {
            "minecraft:constant" => IntP::C(i("value")),
            "minecraft:uniform" => IntP::U(i("min_inclusive"), i("max_inclusive")),
            "minecraft:biased_to_bottom" => IntP::Biased(i("min_inclusive"), i("max_inclusive")),
            "minecraft:clamped" => IntP::Clamped(Box::new(IntP::parse(j.get("source"))), i("min_inclusive"), i("max_inclusive")),
            "minecraft:clamped_normal" => IntP::Normal(j.get("mean").f() as f32, j.get("deviation").f() as f32, i("min_inclusive"), i("max_inclusive")),
            "minecraft:weighted_list" => {
                let l: Vec<(IntP, i32)> = j.get("distribution").arr().iter().map(|e| (IntP::parse(e.get("data")), e.get("weight").i() as i32)).collect();
                let t = l.iter().map(|e| e.1).sum();
                IntP::W(l, t)
            }
            _ => IntP::C(0),
        }
    }
    pub fn sample(&self, r: &mut Rng) -> i32 {
        match self {
            IntP::C(v) => *v,
            IntP::U(a, b) => between(r, *a, *b),
            IntP::Biased(a, b) => { let k = r.next_int_b(b - a + 1) + 1; a + r.next_int_b(k) }
            IntP::Clamped(s, a, b) => s.sample(r).clamp(*a, *b),
            IntP::Normal(m, d, a, b) => crate::wg::noise::clamp_f(m + r.next_gaussian() as f32 * d, *a as f32, *b as f32) as i32,
            IntP::W(l, t) => weighted(l, *t, r).map_or(0, |p| p.sample(r)),
        }
    }
    pub fn min(&self) -> i32 {
        match self { IntP::C(v) => *v, IntP::U(a, _) | IntP::Biased(a, _) | IntP::Normal(_, _, a, _) => *a, IntP::Clamped(s, a, _) => s.min().max(*a),
            IntP::W(l, _) => l.iter().map(|e| e.0.min()).min().unwrap_or(0) }
    }
    pub fn max(&self) -> i32 {
        match self { IntP::C(v) => *v, IntP::U(_, b) | IntP::Biased(_, b) | IntP::Normal(_, _, _, b) => *b, IntP::Clamped(s, _, b) => s.max().min(*b),
            IntP::W(l, _) => l.iter().map(|e| e.0.max()).max().unwrap_or(0) }
    }
}
#[derive(Clone, Debug)]
pub enum FloatP { C(f32), U(f32, f32), Normal(f32, f32, f32, f32), T(f32, f32, f32) }
impl FloatP {
    pub fn parse(j: &J) -> FloatP {
        if !is_obj(j) { return FloatP::C(j.f() as f32); }
        let f = |k: &str| j.get(k).f() as f32;
        match j.get("type").s() {
            "minecraft:uniform" => FloatP::U(f("min_inclusive"), f("max_exclusive")),
            "minecraft:clamped_normal" => FloatP::Normal(f("mean"), f("deviation"), f("min"), f("max")),
            "minecraft:trapezoid" => FloatP::T(f("min"), f("max"), f("plateau")),
            _ => FloatP::C(f("value")),
        }
    }
    pub fn sample(&self, r: &mut Rng) -> f32 {
        match *self {
            FloatP::C(v) => v,
            FloatP::U(a, b) => r.next_float() * (b - a) + a,
            FloatP::Normal(m, d, a, b) => crate::wg::noise::clamp_f(m + r.next_gaussian() as f32 * d, a, b),
            FloatP::T(a, b, p) => { let f = b - a; let g = (f - p) / 2.0; let h = f - g; a + r.next_float() * h + r.next_float() * g }
        }
    }
}

/// A VerticalAnchor and the WorldGenerationContext (min y, height) it resolves against.
#[derive(Clone, Copy, Debug)]
pub enum Anchor { Abs(i32), Bottom(i32), Top(i32) }
impl Anchor {
    pub fn parse(j: &J) -> Anchor {
        if !j.get("absolute").is_null() { Anchor::Abs(j.get("absolute").i() as i32) }
        else if !j.get("above_bottom").is_null() { Anchor::Bottom(j.get("above_bottom").i() as i32) }
        else { Anchor::Top(j.get("below_top").i() as i32) }
    }
    pub fn resolve(self, ctx: (i32, i32)) -> i32 {
        match self { Anchor::Abs(v) => v, Anchor::Bottom(v) => ctx.0 + v, Anchor::Top(v) => ctx.1 - 1 + ctx.0 - v }
    }
}
#[derive(Clone, Debug)]
pub enum HeightP { C(Anchor), U(Anchor, Anchor), Biased(Anchor, Anchor, i32), VeryBiased(Anchor, Anchor, i32), T(Anchor, Anchor, i32), W(Vec<(HeightP, i32)>, i32) }
impl HeightP {
    pub fn parse(j: &J) -> HeightP {
        let a = |k: &str| Anchor::parse(j.get(k));
        let inner = if j.get("inner").is_null() { 1 } else { j.get("inner").i() as i32 };
        match j.get("type").s() {
            "minecraft:constant" => HeightP::C(Anchor::parse(j.get("value"))),
            "minecraft:uniform" => HeightP::U(a("min_inclusive"), a("max_inclusive")),
            "minecraft:biased_to_bottom" => HeightP::Biased(a("min_inclusive"), a("max_inclusive"), inner),
            "minecraft:very_biased_to_bottom" => HeightP::VeryBiased(a("min_inclusive"), a("max_inclusive"), inner),
            "minecraft:trapezoid" => HeightP::T(a("min_inclusive"), a("max_inclusive"), j.get("plateau").i() as i32),
            "minecraft:weighted_list" => {
                let l: Vec<(HeightP, i32)> = j.get("distribution").arr().iter().map(|e| (HeightP::parse(e.get("data")), e.get("weight").i() as i32)).collect();
                let t = l.iter().map(|e| e.1).sum();
                HeightP::W(l, t)
            }
            _ => HeightP::C(Anchor::parse(j)),
        }
    }
    pub fn sample(&self, r: &mut Rng, ctx: (i32, i32)) -> i32 {
        match self {
            HeightP::C(a) => a.resolve(ctx),
            HeightP::U(a, b) => { let (i, j) = (a.resolve(ctx), b.resolve(ctx)); if i > j { i } else { between(r, i, j) } }
            HeightP::Biased(a, b, inner) => {
                let (i, j) = (a.resolve(ctx), b.resolve(ctx));
                if j - i - inner + 1 <= 0 { i } else { let k = r.next_int_b(j - i - inner + 1); r.next_int_b(k + inner) + i }
            }
            HeightP::VeryBiased(a, b, inner) => {
                let (i, j) = (a.resolve(ctx), b.resolve(ctx));
                if j - i - inner + 1 <= 0 { i } else {
                    let k = mth_next_int(r, i + inner, j);
                    let l = mth_next_int(r, i, k - 1);
                    mth_next_int(r, i, l - 1 + inner)
                }
            }
            HeightP::T(a, b, p) => {
                let (i, j) = (a.resolve(ctx), b.resolve(ctx));
                if i > j { return i; }
                let k = j - i;
                if *p >= k { between(r, i, j) } else { let l = (k - p) / 2; let m = k - l; i + between(r, 0, m) + between(r, 0, l) }
            }
            HeightP::W(l, t) => match weighted(l, *t, r) { Some(h) => h.sample(r, ctx), None => 0 },
        }
    }
}

// ---------------------------------------------------------------- block predicates and rule tests

/// A list of blocks: a block id, a list, or "#tag".
pub fn blocks_of(j: &J) -> Vec<S> {
    let b = bs();
    let one = |s: &str| -> Vec<S> { match s.strip_prefix('#') { Some(t) => b.tag_list(t).to_vec(), None => b.block(s).into_iter().collect() } };
    if is_arr(j) { j.arr().iter().flat_map(|e| one(e.s())).collect() } else { one(j.s()) }
}
pub fn holds(l: &[S], s: S) -> bool { let k = bs().blk(s); l.iter().any(|&x| x == k) }

#[derive(Clone, Debug)]
pub enum Pred {
    True, Blocks(P, Vec<S>), Tag(P, String), Fluids(P, u8), Solid(P), Replaceable(P), Survive(P, S), Sturdy(P, Dir), Inside(P),
    All(Vec<Pred>), Any(Vec<Pred>), Not(Box<Pred>),
}
impl Pred {
    pub fn parse(j: &J) -> Pred {
        let o = off_of(j.get("offset"));
        match j.get("type").s() {
            "minecraft:matching_blocks" => Pred::Blocks(o, blocks_of(j.get("blocks"))),
            "minecraft:matching_block_tag" => Pred::Tag(o, j.get("tag").s().to_string()),
            "minecraft:matching_fluids" => {
                let names: Vec<String> = if is_arr(j.get("fluids")) { j.get("fluids").arr().iter().map(|e| e.s().to_string()).collect() } else { vec![j.get("fluids").s().to_string()] };
                let mut m = 0u8;
                for n in names { m |= match n.as_str() { "minecraft:water" => 1, "minecraft:flowing_water" => 2, "minecraft:lava" => 4, "minecraft:flowing_lava" => 8, "minecraft:empty" => 16, _ => 0 }; }
                Pred::Fluids(o, m)
            }
            "minecraft:solid" => Pred::Solid(o),
            "minecraft:replaceable" => Pred::Replaceable(o),
            "minecraft:would_survive" => Pred::Survive(o, bs().parse(j.get("state"))),
            "minecraft:has_sturdy_face" => Pred::Sturdy(o, Dir::from_name(j.get("direction").s()).unwrap_or(Dir::Up)),
            "minecraft:inside_world_bounds" => Pred::Inside(o),
            "minecraft:all_of" => Pred::All(j.get("predicates").arr().iter().map(Pred::parse).collect()),
            "minecraft:any_of" => Pred::Any(j.get("predicates").arr().iter().map(Pred::parse).collect()),
            "minecraft:not" => Pred::Not(Box::new(Pred::parse(j.get("predicate")))),
            _ => Pred::True,
        }
    }
    pub fn test(&self, w: &mut World, p: P) -> bool {
        let b = bs();
        match self {
            Pred::True => true,
            Pred::Blocks(o, l) => holds(l, w.get(add(p, *o))),
            Pred::Tag(o, t) => b.tag(w.get(add(p, *o)), t),
            Pred::Fluids(o, m) => fluid_is(w.get(add(p, *o)), *m),
            Pred::Solid(o) => b.has(w.get(add(p, *o)), F_SOLID),
            Pred::Replaceable(o) => b.has(w.get(add(p, *o)), F_REPL),
            Pred::Survive(o, s) => super::survive::can_survive(w, *s, add(p, *o)),
            Pred::Sturdy(o, d) => b.sturdy(w.get(add(p, *o)), *d),
            Pred::Inside(o) => !w.outside(p.1 + o.1),
            Pred::All(l) => l.iter().all(|q| q.test(w, p)),
            Pred::Any(l) => l.iter().any(|q| q.test(w, p)),
            Pred::Not(q) => !q.test(w, p),
        }
    }
}
/// FluidState.is(fluids) with the mask of Pred::Fluids (1 water, 2 flowing water, 4 lava, 8 flowing lava, 16 empty).
pub fn fluid_is(s: S, m: u8) -> bool {
    let b = bs();
    let k = if b.water(s) { if b.has(s, F_SOURCE) { 1 } else { 2 } } else if b.lava(s) { if b.has(s, F_SOURCE) { 4 } else { 8 } } else { 16 };
    m & k != 0
}

#[derive(Clone, Debug)]
pub enum Rule { True, Block(S), State(S), Tag(String), RandomBlock(S, f32), RandomState(S, f32) }
impl Rule {
    pub fn parse(j: &J) -> Rule {
        let b = bs();
        match j.get("predicate_type").s() {
            "minecraft:block_match" => Rule::Block(b.id(j.get("block").s())),
            "minecraft:blockstate_match" => Rule::State(b.parse(j.get("block_state"))),
            "minecraft:tag_match" => Rule::Tag(j.get("tag").s().to_string()),
            "minecraft:random_block_match" => Rule::RandomBlock(b.id(j.get("block").s()), j.get("probability").f() as f32),
            "minecraft:random_blockstate_match" => Rule::RandomState(b.parse(j.get("block_state")), j.get("probability").f() as f32),
            _ => Rule::True,
        }
    }
    pub fn test(&self, s: S, r: &mut Rng) -> bool {
        let b = bs();
        match self {
            Rule::True => true,
            Rule::Block(x) => b.is(s, *x),
            Rule::State(x) => s == *x,
            Rule::Tag(t) => b.tag(s, t),
            Rule::RandomBlock(x, p) => b.is(s, *x) && r.next_float() < *p,
            Rule::RandomState(x, p) => s == *x && r.next_float() < *p,
        }
    }
}

// ---------------------------------------------------------------- block state providers

#[derive(Debug)]
pub struct NoiseP { noise: Normal, scale: f32 }
impl NoiseP {
    fn parse(j: &J) -> NoiseP {
        let n = j.get("noise");
        let amps: Vec<f64> = n.get("amplitudes").arr().iter().map(|a| a.f()).collect();
        // NormalNoise.create(new WorldgenRandom(new LegacyRandomSource(seed)), parameters): the modern initialisation
        NoiseP { noise: Normal::new(&mut Rng::L(Legacy::new(j.get("seed").i())), n.get("firstOctave").i() as i32, &amps, true), scale: j.get("scale").f() as f32 }
    }
    fn value(&self, p: P, d: f64) -> f64 { self.noise.get_value(p.0 as f64 * d, p.1 as f64 * d, p.2 as f64 * d) }
}
fn state_list(j: &J) -> Vec<S> { j.arr().iter().map(|e| bs().parse(e)).collect() }
fn noise_pick(l: &[S], d: f64) -> S { let e = clamp((1.0 + d) / 2.0, 0.0, 0.9999); l.get((e * l.len() as f64) as usize).copied().unwrap_or(bs().air) }

#[derive(Debug)]
pub enum Prov {
    Simple(S), Weighted(Vec<(S, i32)>, i32), RandInt(Box<Prov>, String, IntP), Rotated(S),
    Noise(NoiseP, Vec<S>),
    Threshold { n: NoiseP, threshold: f32, high_chance: f32, default: S, low: Vec<S>, high: Vec<S> },
    Dual { n: NoiseP, slow: Normal, slow_scale: f32, variety: (i32, i32), states: Vec<S> },
    RuleBased(Vec<(Pred, Prov)>, Box<Prov>),
}
impl Prov {
    pub fn parse(j: &J) -> Prov {
        let b = bs();
        if !j.get("fallback").is_null() {
            // RuleBasedBlockStateProvider (its own codec, no type)
            return Prov::RuleBased(j.get("rules").arr().iter().map(|r| (Pred::parse(r.get("if_true")), Prov::parse(r.get("then")))).collect(), Box::new(Prov::parse(j.get("fallback"))));
        }
        match j.get("type").s() {
            "minecraft:simple_state_provider" => Prov::Simple(b.parse(j.get("state"))),
            "minecraft:weighted_state_provider" => {
                let l: Vec<(S, i32)> = j.get("entries").arr().iter().map(|e| (b.parse(e.get("data")), e.get("weight").i() as i32)).collect();
                let t = l.iter().map(|e| e.1).sum();
                Prov::Weighted(l, t)
            }
            "minecraft:randomized_int_state_provider" => Prov::RandInt(Box::new(Prov::parse(j.get("source"))), j.get("property").s().to_string(), IntP::parse(j.get("values"))),
            "minecraft:rotated_block_provider" => Prov::Rotated(b.parse(j.get("state"))),
            "minecraft:noise_provider" => Prov::Noise(NoiseP::parse(j), state_list(j.get("states"))),
            "minecraft:noise_threshold_provider" => Prov::Threshold { n: NoiseP::parse(j), threshold: j.get("threshold").f() as f32,
                high_chance: j.get("high_chance").f() as f32, default: b.parse(j.get("default_state")), low: state_list(j.get("low_states")), high: state_list(j.get("high_states")) },
            "minecraft:dual_noise_provider" => {
                let sn = j.get("slow_noise");
                let amps: Vec<f64> = sn.get("amplitudes").arr().iter().map(|a| a.f()).collect();
                let v = j.get("variety");
                let variety = if is_arr(v) { (v.at(0).i() as i32, v.at(1).i() as i32) } else { (v.i() as i32, v.i() as i32) };
                Prov::Dual { n: NoiseP::parse(j), slow: Normal::new(&mut Rng::L(Legacy::new(j.get("seed").i())), sn.get("firstOctave").i() as i32, &amps, true),
                    slow_scale: j.get("slow_scale").f() as f32, variety, states: state_list(j.get("states")) }
            }
            _ => Prov::Simple(b.air),
        }
    }
    /// BlockStateProvider.getState(random, pos) (RuleBasedBlockStateProvider reads the level).
    pub fn get(&self, w: &mut World, r: &mut Rng, p: P) -> S {
        let b = bs();
        match self {
            Prov::Simple(s) => *s,
            Prov::Weighted(l, t) => weighted(l, *t, r).copied().unwrap_or(b.air),
            Prov::RandInt(src, prop, v) => { let s = src.get(w, r, p); if b.has_prop(s, prop) { b.set_int(s, prop, v.sample(r)) } else { s } }
            Prov::Rotated(s) => {
                // Direction.Axis.getRandom: Util.getRandom(VALUES = x, y, z)
                let a = ["x", "y", "z"][r.next_int_b(3) as usize];
                b.set(*s, "axis", a)
            }
            Prov::Noise(n, l) => noise_pick(l, n.value(p, n.scale as f64)),
            Prov::Threshold { n, threshold, high_chance, default, low, high } => {
                let d = n.value(p, n.scale as f64);
                if d < *threshold as f64 { low[r.next_int_b(low.len() as i32) as usize] }
                else if r.next_float() < *high_chance { high[r.next_int_b(high.len() as i32) as usize] } else { *default }
            }
            Prov::Dual { n, slow, slow_scale, variety, states } => {
                let sv = |q: P| slow.get_value((q.0 as f32 * slow_scale) as f64, (q.1 as f32 * slow_scale) as f64, (q.2 as f32 * slow_scale) as f64);
                let i = clamped_map(sv(p), -1.0, 1.0, variety.0 as f64, (variety.1 + 1) as f64) as i32;
                let mut l = Vec::with_capacity(i.max(0) as usize);
                for j in 0..i { l.push(noise_pick(states, sv((p.0 + j * 54545, p.1, p.2 + j * 34234)))); }
                noise_pick(&l, n.value(p, n.scale as f64))
            }
            Prov::RuleBased(rules, fb) => {
                for (c, then) in rules { if c.test(w, p) { return then.get(w, r, p); } }
                fb.get(w, r, p)
            }
        }
    }
}

// ---------------------------------------------------------------- placement modifiers

#[derive(Debug)]
pub enum Modifier {
    Count(IntP), CountOnEveryLayer(IntP), Rarity(i32), InSquare, Biome, Height(HeightP), Heightmap(Hm), SurfaceRelative(Hm, i32, i32),
    WaterDepth(i32), Filter(Pred), Scan { dir: Dir, target: Pred, allowed: Pred, steps: i32 }, Offset(IntP, IntP), NoiseCount(i32, f64, f64),
    NoiseThreshold(f64, i32, i32), Fixed(Vec<P>), CarvingMask(bool),
}
impl Modifier {
    pub fn parse(j: &J) -> Modifier {
        match j.get("type").s() {
            "minecraft:count" => Modifier::Count(IntP::parse(j.get("count"))),
            "minecraft:count_on_every_layer" => Modifier::CountOnEveryLayer(IntP::parse(j.get("count"))),
            "minecraft:rarity_filter" => Modifier::Rarity(j.get("chance").i() as i32),
            "minecraft:in_square" => Modifier::InSquare,
            "minecraft:biome" => Modifier::Biome,
            "minecraft:height_range" => Modifier::Height(HeightP::parse(j.get("height"))),
            "minecraft:heightmap" => Modifier::Heightmap(Hm::parse(j.get("heightmap").s()).unwrap_or(Hm::MotionBlocking)),
            "minecraft:surface_relative_threshold_filter" => Modifier::SurfaceRelative(Hm::parse(j.get("heightmap").s()).unwrap_or(Hm::MotionBlocking),
                if j.get("min_inclusive").is_null() { i32::MIN } else { j.get("min_inclusive").i() as i32 },
                if j.get("max_inclusive").is_null() { i32::MAX } else { j.get("max_inclusive").i() as i32 }),
            "minecraft:surface_water_depth_filter" => Modifier::WaterDepth(j.get("max_water_depth").i() as i32),
            "minecraft:block_predicate_filter" => Modifier::Filter(Pred::parse(j.get("predicate"))),
            "minecraft:environment_scan" => Modifier::Scan { dir: Dir::from_name(j.get("direction_of_search").s()).unwrap_or(Dir::Down),
                target: Pred::parse(j.get("target_condition")),
                allowed: if j.get("allowed_search_condition").is_null() { Pred::True } else { Pred::parse(j.get("allowed_search_condition")) },
                steps: j.get("max_steps").i() as i32 },
            "minecraft:random_offset" => Modifier::Offset(IntP::parse(j.get("xz_spread")), IntP::parse(j.get("y_spread"))),
            "minecraft:noise_based_count" => Modifier::NoiseCount(j.get("noise_to_count_ratio").i() as i32, j.get("noise_factor").f(),
                if j.get("noise_offset").is_null() { 0.0 } else { j.get("noise_offset").f() }),
            "minecraft:noise_threshold_count" => Modifier::NoiseThreshold(j.get("noise_level").f(), j.get("below_noise").i() as i32, j.get("above_noise").i() as i32),
            "minecraft:fixed_placement" => Modifier::Fixed(j.get("positions").arr().iter().map(off_of).collect()),
            "minecraft:carving_mask" => Modifier::CarvingMask(j.get("step").s() == "liquid"),
            _ => Modifier::Filter(Pred::True),
        }
    }
    /// PlacementModifier.getPositions (every type computes its positions when called, as the streams do).
    pub fn positions(&self, c: &mut PCtx, w: &mut World, r: &mut Rng, p: P) -> Vec<P> {
        let keep = |b: bool| if b { vec![p] } else { vec![] };
        match self {
            Modifier::Count(n) => { let k = n.sample(r); vec![p; k.max(0) as usize] }
            Modifier::CountOnEveryLayer(n) => {
                let mut out = vec![];
                let mut i = 0;
                loop {
                    let mut bl = false;
                    let mut j = 0;
                    while j < n.sample(r) {
                        let k = r.next_int_b(16) + p.0;
                        let l = r.next_int_b(16) + p.2;
                        let m = w.height(Hm::MotionBlocking, k, l);
                        let nn = on_ground_y(w, k, m, l, i);
                        if nn != i32::MAX { out.push((k, nn, l)); bl = true; }
                        j += 1;
                    }
                    i += 1;
                    if !bl { break; }
                }
                out
            }
            Modifier::Rarity(n) => keep(r.next_float() < 1.0f32 / *n as f32),
            Modifier::InSquare => { let i = r.next_int_b(16) + p.0; let j = r.next_int_b(16) + p.2; vec![(i, p.1, j)] }
            Modifier::Biome => {
                let bi = w.biome(p.0, p.1, p.2);
                keep(c.top.as_ref().map_or(false, |id| super::biome_has(bi, id)))
            }
            Modifier::Height(h) => vec![(p.0, h.sample(r, c.ctx), p.2)],
            Modifier::Heightmap(t) => { let k = w.height(*t, p.0, p.2); if k > w.min_y() { vec![(p.0, k, p.2)] } else { vec![] } }
            Modifier::SurfaceRelative(t, a, b) => {
                let l = w.height(*t, p.0, p.2) as i64;
                keep(l + *a as i64 <= p.1 as i64 && p.1 as i64 <= l + *b as i64)
            }
            Modifier::WaterDepth(d) => { let i = w.height(Hm::OceanFloor, p.0, p.2); let j = w.height(Hm::WorldSurface, p.0, p.2); keep(j - i <= *d) }
            Modifier::Filter(pr) => keep(pr.test(w, p)),
            Modifier::Scan { dir, target, allowed, steps } => {
                let mut q = p;
                if !allowed.test(w, q) { return vec![]; }
                for _ in 0..*steps {
                    if target.test(w, q) { return vec![q]; }
                    q = super::bs::rel(q, *dir);
                    if w.outside(q.1) { return vec![]; }
                    if !allowed.test(w, q) { break; }
                }
                keep_at(target.test(w, q), q)
            }
            Modifier::Offset(xz, y) => { let i = p.0 + xz.sample(r); let j = p.1 + y.sample(r); let k = p.2 + xz.sample(r); vec![(i, j, k)] }
            Modifier::NoiseCount(ratio, factor, offset) => {
                let d = crate::wg::surface::biome_info_noise(p.0 as f64 / factor, p.2 as f64 / factor);
                let k = ((d + offset) * *ratio as f64).ceil() as i32;
                vec![p; k.max(0) as usize]
            }
            Modifier::NoiseThreshold(level, below, above) => {
                let d = crate::wg::surface::biome_info_noise(p.0 as f64 / 200.0, p.2 as f64 / 200.0);
                let k = if d < *level { *below } else { *above };
                vec![p; k.max(0) as usize]
            }
            Modifier::Fixed(l) => {
                let (i, j) = (p.0 >> 4, p.2 >> 4);
                l.iter().copied().filter(|q| q.0 >> 4 == i && q.2 >> 4 == j).collect()
            }
            // ChunkGenerator.applyCarvers runs only GenerationStep.Carving.AIR: the LIQUID mask stays empty (vanilla)
            Modifier::CarvingMask(true) => vec![],
            Modifier::CarvingMask(false) => {
                // CarvingMask.stream(chunkPos): every set bit, index x | z << 4 | (y - minY) << 8
                let (cx, cz) = (p.0 >> 4, p.2 >> 4);
                match w.chunks.get(&(cx, cz)) {
                    Some(ch) => ch.carving.iter().enumerate().filter(|e| *e.1).map(|(i, _)| {
                        let i = i as i32; ((cx << 4) + (i & 15), ch.min_y + (i >> 8), (cz << 4) + ((i >> 4) & 15))
                    }).collect(),
                    None => vec![],
                }
            }
        }
    }
}
fn keep_at(b: bool, q: P) -> Vec<P> { if b { vec![q] } else { vec![] } }
/// CountOnEveryLayerPlacement.findOnGroundYPosition.
fn on_ground_y(w: &World, i: i32, j: i32, k: i32, l: i32) -> i32 {
    let b = bs();
    let empty = |s: S| b.air(s) || b.is(s, b.water) || b.is(s, b.lava);
    let bedrock = b.id("bedrock");
    let mut m = 0;
    let mut s = w.get((i, j, k));
    let mut n = j;
    while n >= w.min_y() + 1 {
        let s2 = w.get((i, n - 1, k));
        if !empty(s2) && empty(s) && !b.is(s2, bedrock) {
            if m == l { return n - 1 + 1; }
            m += 1;
        }
        s = s2;
        n -= 1;
    }
    i32::MAX
}

/// PlacementContext: the top feature for the biome filter and the WorldGenerationContext (min y, height).
pub struct PCtx { pub top: Option<String>, pub ctx: (i32, i32) }

// ---------------------------------------------------------------- registries

/// A ConfiguredFeature: the feature type and its configuration (parsed by the feature, see features.rs).
#[derive(Debug)]
pub struct Conf { pub kind: String, pub cfg: J, pub parsed: super::features::Cfg }
/// A PlacedFeature: its configured feature and modifiers; `id` for registered ones (the biome filter's topFeature).
#[derive(Debug)]
pub struct Placed { pub id: Option<String>, pub feature: Arc<Conf>, pub mods: Vec<Modifier> }

pub struct Registry { pub configured: HashMap<String, Arc<Conf>>, pub placed: HashMap<String, Arc<Placed>> }
pub fn registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let d = crate::wg::data();
        let mut r = Registry { configured: HashMap::new(), placed: HashMap::new() };
        let ids: Vec<String> = d.get("configured").obj().iter().map(|e| e.0.clone()).collect();
        for id in ids { conf_by_id(&mut r, &id); }
        let ids: Vec<String> = d.get("placed").obj().iter().map(|e| e.0.clone()).collect();
        for id in ids { placed_by_id(&mut r, &id); }
        r
    })
}
fn conf_by_id(r: &mut Registry, id: &str) -> Option<Arc<Conf>> {
    if let Some(c) = r.configured.get(id) { return Some(c.clone()); }
    let j = crate::wg::data().get("configured").get(id);
    if j.is_null() { return None; }
    let c = parse_conf(r, j);
    r.configured.insert(id.to_string(), c.clone());
    Some(c)
}
fn placed_by_id(r: &mut Registry, id: &str) -> Option<Arc<Placed>> {
    if let Some(c) = r.placed.get(id) { return Some(c.clone()); }
    let j = crate::wg::data().get("placed").get(id);
    if j.is_null() { return None; }
    let mut p = parse_placed(r, j);
    p.id = Some(id.to_string());
    let p = Arc::new(p);
    r.placed.insert(id.to_string(), p.clone());
    Some(p)
}
/// A Holder<ConfiguredFeature>: an id or an inline feature.
pub fn conf_ref(r: &mut Registry, j: &J) -> Arc<Conf> {
    if is_obj(j) { parse_conf(r, j) } else { conf_by_id(r, j.s()).unwrap_or_else(|| Arc::new(Conf { kind: "minecraft:no_op".into(), cfg: J::Null, parsed: super::features::Cfg::None })) }
}
/// A Holder<PlacedFeature>: an id or an inline placed feature.
pub fn placed_ref(r: &mut Registry, j: &J) -> Arc<Placed> {
    if is_obj(j) { Arc::new(parse_placed(r, j)) } else {
        placed_by_id(r, j.s()).unwrap_or_else(|| Arc::new(Placed { id: None, feature: conf_ref(r, &J::Null), mods: vec![] }))
    }
}
fn parse_conf(r: &mut Registry, j: &J) -> Arc<Conf> {
    let kind = j.get("type").s().to_string();
    let parsed = super::features::Cfg::parse(r, &kind, j.get("config"));
    Arc::new(Conf { kind, cfg: j.get("config").clone(), parsed })
}
fn parse_placed(r: &mut Registry, j: &J) -> Placed {
    Placed { id: None, feature: conf_ref(r, j.get("feature")), mods: j.get("placement").arr().iter().map(Modifier::parse).collect() }
}
