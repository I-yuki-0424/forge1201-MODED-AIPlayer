//! The noise generators of world generation (unit W1), net.minecraft.world.level.levelgen.synth: ImprovedNoise, PerlinNoise (the modern
//! positional and the legacy sequential initialisation), NormalNoise, SimplexNoise, PerlinSimplexNoise, BlendedNoise; plus the Mth helpers
//! they use, with Java's float and double arithmetic (Math.min/max with Java's NaN and signed-zero rules).
use super::rand::{Legacy, Rng};

pub fn floor(d: f64) -> i32 { let i = d as i32; if d < i as f64 { i - 1 } else { i } }
pub fn lfloor(d: f64) -> i64 { let l = d as i64; if d < l as f64 { l - 1 } else { l } }
pub fn lerp(d: f64, e: f64, f: f64) -> f64 { e + d * (f - e) }
pub fn lerp_f(f: f32, g: f32, h: f32) -> f32 { g + f * (h - g) }
pub fn lerp2(d: f64, e: f64, f: f64, g: f64, h: f64, i: f64) -> f64 { lerp(e, lerp(d, f, g), lerp(d, h, i)) }
#[allow(clippy::too_many_arguments)]
pub fn lerp3(d: f64, e: f64, f: f64, g: f64, h: f64, i: f64, j: f64, k: f64, l: f64, m: f64, n: f64) -> f64 { lerp(f, lerp2(d, e, g, h, i, j), lerp2(d, e, k, l, m, n)) }
pub fn smoothstep(d: f64) -> f64 { d * d * d * (d * (d * 6.0 - 15.0) + 10.0) }
pub fn clamped_lerp(d: f64, e: f64, f: f64) -> f64 { if f < 0.0 { d } else if f > 1.0 { e } else { lerp(f, d, e) } }
pub fn inverse_lerp(d: f64, e: f64, f: f64) -> f64 { (d - e) / (f - e) }
pub fn clamped_map(d: f64, e: f64, f: f64, g: f64, h: f64) -> f64 { clamped_lerp(g, h, inverse_lerp(d, e, f)) }
pub fn map(d: f64, e: f64, f: f64, g: f64, h: f64) -> f64 { lerp(inverse_lerp(d, e, f), g, h) }
/// Mth.clamp(double): `d < e ? e : Math.min(d, f)`.
pub fn clamp(d: f64, e: f64, f: f64) -> f64 { if d < e { e } else { jmin(d, f) } }
pub fn clamp_f(d: f32, e: f32, f: f32) -> f32 { if d < e { e } else { jmin_f(d, f) } }
/// Math.min(double, double): NaN wins, -0.0 is below 0.0.
pub fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == 0.0 && b == 0.0 { return if a.is_sign_negative() { a } else { b }; }
    if a <= b { a } else { b }
}
pub fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == 0.0 && b == 0.0 { return if a.is_sign_positive() { a } else { b }; }
    if a >= b { a } else { b }
}
pub fn jmin_f(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == 0.0 && b == 0.0 { return if a.is_sign_negative() { a } else { b }; }
    if a <= b { a } else { b }
}
pub fn jmax_f(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == 0.0 && b == 0.0 { return if a.is_sign_positive() { a } else { b }; }
    if a >= b { a } else { b }
}

/// SimplexNoise.GRADIENT.
pub const GRADIENT: [[i32; 3]; 16] = [
    [1, 1, 0], [-1, 1, 0], [1, -1, 0], [-1, -1, 0], [1, 0, 1], [-1, 0, 1], [1, 0, -1], [-1, 0, -1],
    [0, 1, 1], [0, -1, 1], [0, 1, -1], [0, -1, -1], [1, 1, 0], [0, -1, 1], [-1, 1, 0], [0, -1, -1],
];
fn dot(g: &[i32; 3], d: f64, e: f64, f: f64) -> f64 { g[0] as f64 * d + g[1] as f64 * e + g[2] as f64 * f }
/// Unit E2: GRADIENT as doubles (the same products and sums as `dot`, without the int conversions in ImprovedNoise's hot path).
const GRADIENT_F: [[f64; 3]; 16] = {
    let mut t = [[0.0; 3]; 16];
    let mut i = 0;
    while i < 16 { t[i] = [GRADIENT[i][0] as f64, GRADIENT[i][1] as f64, GRADIENT[i][2] as f64]; i += 1; }
    t
};

/// ImprovedNoise: the permutation and the offsets.
#[derive(Clone, Debug)]
pub struct Improved { p: [u8; 256], pub xo: f64, pub yo: f64, pub zo: f64 }
impl Improved {
    pub fn new(r: &mut Rng) -> Improved {
        let xo = r.next_double() * 256.0;
        let yo = r.next_double() * 256.0;
        let zo = r.next_double() * 256.0;
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() { *v = i as u8; }
        for i in 0..256 {
            let j = r.next_int_b(256 - i as i32) as usize;
            p.swap(i, i + j);
        }
        Improved { p, xo, yo, zo }
    }
    fn p(&self, i: i32) -> i32 { self.p[(i & 0xFF) as usize] as i32 }
    pub fn noise(&self, d: f64, e: f64, f: f64, g: f64, h: f64) -> f64 {
        let i = d + self.xo;
        let j = e + self.yo;
        let k = f + self.zo;
        let l = floor(i);
        let m = floor(j);
        let n = floor(k);
        let o = i - l as f64;
        let p = j - m as f64;
        let q = k - n as f64;
        let s = if g != 0.0 {
            let r = if h >= 0.0 && h < p { h } else { p };
            floor(r / g + 1.0E-7f32 as f64) as f64 * g
        } else { 0.0 };
        self.sample_and_lerp(l, m, n, o, p - s, q, p)
    }
    #[allow(clippy::too_many_arguments)]
    fn sample_and_lerp(&self, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64, g: f64) -> f64 {
        let l = self.p(i);
        let m = self.p(i.wrapping_add(1));
        let n = self.p(l + j);
        let o = self.p(l + j + 1);
        let p = self.p(m + j);
        let q = self.p(m + j + 1);
        let gd = |x: i32, a: f64, b: f64, c: f64| { let g = &GRADIENT_F[(x & 15) as usize]; g[0] * a + g[1] * b + g[2] * c };
        let h = gd(self.p(n + k), d, e, f);
        let r = gd(self.p(p + k), d - 1.0, e, f);
        let s = gd(self.p(o + k), d, e - 1.0, f);
        let t = gd(self.p(q + k), d - 1.0, e - 1.0, f);
        let u = gd(self.p(n + k + 1), d, e, f - 1.0);
        let v = gd(self.p(p + k + 1), d - 1.0, e, f - 1.0);
        let w = gd(self.p(o + k + 1), d, e - 1.0, f - 1.0);
        let x = gd(self.p(q + k + 1), d - 1.0, e - 1.0, f - 1.0);
        let y = smoothstep(d);
        let z = smoothstep(g);
        let aa = smoothstep(f);
        lerp3(y, z, aa, h, r, s, t, u, v, w, x)
    }
}

/// PerlinNoise.wrap.
pub fn wrap(d: f64) -> f64 { d - lfloor(d / 3.3554432E7 + 0.5) as f64 * 3.3554432E7 }

/// PerlinNoise.
#[derive(Clone, Debug)]
pub struct Perlin { levels: Vec<Option<Improved>>, amps: Vec<f64>, lowest_freq_value: f64, lowest_freq_input: f64, max_value: f64 }
impl Perlin {
    /// PerlinNoise.makeAmplitudes over a sorted octave set.
    fn make_amplitudes(octaves: &[i32]) -> (i32, Vec<f64>) {
        let mut s: Vec<i32> = octaves.to_vec();
        s.sort();
        s.dedup();
        let i = -s[0];
        let j = s[s.len() - 1];
        let k = (i + j + 1).max(1) as usize;
        let mut v = vec![0.0; k];
        for l in s { v[(l + i) as usize] = 1.0; }
        (-i, v)
    }
    /// createLegacyForBlendedNoise(random, octaves).
    pub fn legacy_for_blended(r: &mut Rng, octaves: &[i32]) -> Perlin { let (f, a) = Perlin::make_amplitudes(octaves); Perlin::new(r, f, a, false) }
    /// new PerlinNoise(random, (firstOctave, amplitudes), modern).
    pub fn new(r: &mut Rng, first: i32, amps: Vec<f64>, modern: bool) -> Perlin {
        let i = amps.len();
        let j = -first;
        let mut levels: Vec<Option<Improved>> = vec![None; i];
        if modern {
            let pf = r.fork_positional();
            for (k, lv) in levels.iter_mut().enumerate() {
                if amps[k] != 0.0 {
                    let l = first + k as i32;
                    *lv = Some(Improved::new(&mut pf.from_hash_of(&format!("octave_{l}"))));
                }
            }
        } else {
            let first_noise = Improved::new(r);
            if j >= 0 && (j as usize) < i && amps[j as usize] != 0.0 { levels[j as usize] = Some(first_noise); }
            let mut kx = j - 1;
            while kx >= 0 {
                if (kx as usize) < i {
                    if amps[kx as usize] != 0.0 { levels[kx as usize] = Some(Improved::new(r)); } else { r.consume(262); }
                } else { r.consume(262); }
                kx -= 1;
            }
        }
        let lowest_freq_input = 2f64.powf(-j as f64);
        let lowest_freq_value = 2f64.powf((i - 1) as f64) / (2f64.powf(i as f64) - 1.0);
        let mut p = Perlin { levels, amps, lowest_freq_value, lowest_freq_input, max_value: 0.0 };
        p.max_value = p.edge_value(2.0);
        p
    }
    pub fn get_value(&self, d: f64, e: f64, f: f64) -> f64 {
        let mut i = 0.0;
        let mut j = self.lowest_freq_input;
        let mut k = self.lowest_freq_value;
        for (l, lv) in self.levels.iter().enumerate() {
            if let Some(n) = lv {
                let m = n.noise(wrap(d * j), wrap(e * j), wrap(f * j), 0.0 * j, 0.0 * j);
                i += self.amps[l] * m * k;
            }
            j *= 2.0;
            k /= 2.0;
        }
        i
    }
    pub fn max_broken_value(&self, d: f64) -> f64 { self.edge_value(d + 2.0) }
    fn edge_value(&self, d: f64) -> f64 {
        let mut e = 0.0;
        let mut f = self.lowest_freq_value;
        for (i, lv) in self.levels.iter().enumerate() {
            if lv.is_some() { e += self.amps[i] * d * f; }
            f /= 2.0;
        }
        e
    }
    /// getOctaveNoise(i): counted from the highest frequency.
    pub fn octave(&self, i: usize) -> Option<&Improved> { let n = self.levels.len(); if i < n { self.levels[n - 1 - i].as_ref() } else { None } }
}

/// NormalNoise.
#[derive(Clone, Debug)]
pub struct Normal { value_factor: f64, first: Perlin, second: Perlin, pub max_value: f64 }
impl Normal {
    pub fn new(r: &mut Rng, first_octave: i32, amps: &[f64], modern: bool) -> Normal {
        let first = Perlin::new(r, first_octave, amps.to_vec(), modern);
        let second = Perlin::new(r, first_octave, amps.to_vec(), modern);
        let (mut j, mut k) = (i32::MAX, i32::MIN);
        for (l, &d) in amps.iter().enumerate() { if d != 0.0 { j = j.min(l as i32); k = k.max(l as i32); } }
        let value_factor = 0.16666666666666666 / (0.1 * (1.0 + 1.0 / (k.wrapping_sub(j).wrapping_add(1)) as f64));
        let max_value = (first.max_value + second.max_value) * value_factor;
        Normal { value_factor, first, second, max_value }
    }
    pub fn get_value(&self, d: f64, e: f64, f: f64) -> f64 {
        let g = d * 1.0181268882175227;
        let h = e * 1.0181268882175227;
        let i = f * 1.0181268882175227;
        (self.first.get_value(d, e, f) + self.second.get_value(g, h, i)) * self.value_factor
    }
}

/// SimplexNoise.
#[derive(Clone, Debug)]
pub struct Simplex { p: [i32; 256], pub xo: f64, pub yo: f64, pub zo: f64 }
const SQRT_3: f64 = 1.7320508075688772;
impl Simplex {
    pub fn new(r: &mut Rng) -> Simplex {
        let xo = r.next_double() * 256.0;
        let yo = r.next_double() * 256.0;
        let zo = r.next_double() * 256.0;
        let mut p = [0i32; 256];
        for (i, v) in p.iter_mut().enumerate() { *v = i as i32; }
        for i in 0..256 { let j = r.next_int_b(256 - i as i32) as usize; p.swap(i, i + j); }
        Simplex { p, xo, yo, zo }
    }
    fn p(&self, i: i32) -> i32 { self.p[(i & 0xFF) as usize] }
    fn corner(i: i32, d: f64, e: f64, f: f64, g: f64) -> f64 {
        let mut h = g - d * d - e * e - f * f;
        if h < 0.0 { 0.0 } else { h *= h; h * h * dot(&GRADIENT[i as usize], d, e, f) }
    }
    pub fn get_value_2d(&self, d: f64, e: f64) -> f64 {
        let f2 = 0.5 * (SQRT_3 - 1.0);
        let g2 = (3.0 - SQRT_3) / 6.0;
        let f = (d + e) * f2;
        let i = floor(d + f);
        let j = floor(e + f);
        let g = (i.wrapping_add(j)) as f64 * g2;
        let h = i as f64 - g;
        let k = j as f64 - g;
        let l = d - h;
        let m = e - k;
        let (n, o) = if l > m { (1, 0) } else { (0, 1) };
        let p = l - n as f64 + g2;
        let q = m - o as f64 + g2;
        let r = l - 1.0 + 2.0 * g2;
        let s = m - 1.0 + 2.0 * g2;
        let t = i & 0xFF;
        let u = j & 0xFF;
        let v = self.p(t + self.p(u)) % 12;
        let w = self.p(t + n + self.p(u + o)) % 12;
        let x = self.p(t + 1 + self.p(u + 1)) % 12;
        let y = Simplex::corner(v, l, m, 0.0, 0.5);
        let z = Simplex::corner(w, p, q, 0.0, 0.5);
        let aa = Simplex::corner(x, r, s, 0.0, 0.5);
        70.0 * (y + z + aa)
    }
    pub fn get_value_3d(&self, d: f64, e: f64, f: f64) -> f64 {
        let h = (d + e + f) * 0.3333333333333333;
        let i = floor(d + h);
        let j = floor(e + h);
        let k = floor(f + h);
        let m = (i.wrapping_add(j).wrapping_add(k)) as f64 * 0.16666666666666666;
        let n = i as f64 - m;
        let o = j as f64 - m;
        let p = k as f64 - m;
        let q = d - n;
        let r = e - o;
        let s = f - p;
        let (t, u, v, w, x, y) = if q >= r {
            if r >= s { (1, 0, 0, 1, 1, 0) } else if q >= s { (1, 0, 0, 1, 0, 1) } else { (0, 0, 1, 1, 0, 1) }
        } else if r < s { (0, 0, 1, 0, 1, 1) } else if q < s { (0, 1, 0, 0, 1, 1) } else { (0, 1, 0, 1, 1, 0) };
        let z = q - t as f64 + 0.16666666666666666;
        let aa = r - u as f64 + 0.16666666666666666;
        let ab = s - v as f64 + 0.16666666666666666;
        let ac = q - w as f64 + 0.3333333333333333;
        let ad = r - x as f64 + 0.3333333333333333;
        let ae = s - y as f64 + 0.3333333333333333;
        let af = q - 1.0 + 0.5;
        let ag = r - 1.0 + 0.5;
        let ah = s - 1.0 + 0.5;
        let ai = i & 0xFF;
        let aj = j & 0xFF;
        let ak = k & 0xFF;
        let al = self.p(ai + self.p(aj + self.p(ak))) % 12;
        let am = self.p(ai + t + self.p(aj + u + self.p(ak + v))) % 12;
        let an = self.p(ai + w + self.p(aj + x + self.p(ak + y))) % 12;
        let ao = self.p(ai + 1 + self.p(aj + 1 + self.p(ak + 1))) % 12;
        let ap = Simplex::corner(al, q, r, s, 0.6);
        let aq = Simplex::corner(am, z, aa, ab, 0.6);
        let ar = Simplex::corner(an, ac, ad, ae, 0.6);
        let as_ = Simplex::corner(ao, af, ag, ah, 0.6);
        32.0 * (ap + aq + ar + as_)
    }
}

/// PerlinSimplexNoise (used by the surface rules and the biome temperature noise; ported here with the other noises).
#[derive(Clone, Debug)]
pub struct PerlinSimplex { levels: Vec<Option<Simplex>>, highest_freq_value: f64, highest_freq_input: f64 }
impl PerlinSimplex {
    pub fn new(r: &mut Rng, octaves: &[i32]) -> PerlinSimplex {
        let mut s: Vec<i32> = octaves.to_vec();
        s.sort();
        s.dedup();
        let has = |o: i32| s.binary_search(&o).is_ok();
        let i = -s[0];
        let j = s[s.len() - 1];
        let k = (i + j + 1).max(1);
        let simplex = Simplex::new(r);
        let l = j;
        let mut levels: Vec<Option<Simplex>> = vec![None; k as usize];
        let first = if j >= 0 && j < k && has(0) { Some(simplex.clone()) } else { None };
        if let Some(f) = first { levels[j as usize] = Some(f); }
        for m in (j + 1)..k {
            if m >= 0 && has(l - m) { levels[m as usize] = Some(Simplex::new(r)); } else { r.consume(262); }
        }
        if j > 0 {
            let n = (simplex.get_value_3d(simplex.xo, simplex.yo, simplex.zo) * 9.223372E18f32 as f64) as i64;
            let mut r2 = Rng::L(Legacy::new(n));
            let mut o = l - 1;
            while o >= 0 {
                if o < k && has(l - o) { levels[o as usize] = Some(Simplex::new(&mut r2)); } else { r2.consume(262); }
                o -= 1;
            }
        }
        PerlinSimplex { levels, highest_freq_input: 2f64.powf(j as f64), highest_freq_value: 1.0 / (2f64.powf(k as f64) - 1.0) }
    }
    pub fn get_value(&self, d: f64, e: f64, bl: bool) -> f64 {
        let mut f = 0.0;
        let mut g = self.highest_freq_input;
        let mut h = self.highest_freq_value;
        for lv in &self.levels {
            if let Some(s) = lv { f += s.get_value_2d(d * g + if bl { s.xo } else { 0.0 }, e * g + if bl { s.yo } else { 0.0 }) * h; }
            g /= 2.0;
            h *= 2.0;
        }
        f
    }
}

/// BlendedNoise (old_blended_noise).
#[derive(Clone, Debug)]
pub struct Blended {
    min_limit: Perlin, max_limit: Perlin, main: Perlin,
    xz_multiplier: f64, y_multiplier: f64, xz_factor: f64, y_factor: f64, smear: f64, pub max_value: f64,
}
impl Blended {
    pub fn new(r: &mut Rng, xz_scale: f64, y_scale: f64, xz_factor: f64, y_factor: f64, smear: f64) -> Blended {
        let o15: Vec<i32> = (-15..=0).collect();
        let o7: Vec<i32> = (-7..=0).collect();
        let min_limit = Perlin::legacy_for_blended(r, &o15);
        let max_limit = Perlin::legacy_for_blended(r, &o15);
        let main = Perlin::legacy_for_blended(r, &o7);
        let xz_multiplier = 684.412 * xz_scale;
        let y_multiplier = 684.412 * y_scale;
        let max_value = min_limit.max_broken_value(y_multiplier);
        Blended { min_limit, max_limit, main, xz_multiplier, y_multiplier, xz_factor, y_factor, smear, max_value }
    }
    pub fn compute(&self, x: i32, y: i32, z: i32) -> f64 {
        let d = x as f64 * self.xz_multiplier;
        let e = y as f64 * self.y_multiplier;
        let f = z as f64 * self.xz_multiplier;
        let g = d / self.xz_factor;
        let h = e / self.y_factor;
        let i = f / self.xz_factor;
        let j = self.y_multiplier * self.smear;
        let k = j / self.y_factor;
        let mut l = 0.0;
        let mut m = 0.0;
        let mut n = 0.0;
        let mut o = 1.0;
        for p in 0..8 {
            if let Some(nz) = self.main.octave(p) { n += nz.noise(wrap(g * o), wrap(h * o), wrap(i * o), k * o, h * o) / o; }
            o /= 2.0;
        }
        let q = (n / 10.0 + 1.0) / 2.0;
        let bl2 = q >= 1.0;
        let bl3 = q <= 0.0;
        o = 1.0;
        for r in 0..16 {
            let s = wrap(d * o);
            let t = wrap(e * o);
            let u = wrap(f * o);
            let v = j * o;
            if !bl2 { if let Some(nz) = self.min_limit.octave(r) { l += nz.noise(s, t, u, v, e * o) / o; } }
            if !bl3 { if let Some(nz) = self.max_limit.octave(r) { m += nz.noise(s, t, u, v, e * o) / o; } }
            o /= 2.0;
        }
        clamped_lerp(l / 512.0, m / 512.0, q) / 128.0
    }
}
