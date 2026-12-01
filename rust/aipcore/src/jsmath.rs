//! The results of V8's own numeric functions, bit for bit, so that a Rust port gives the same floats as the JavaScript original (parity tests compare exactly).
//! `Math.hypot` is V8's Kahan-summed scaling (not libm's hypot), `Math.tanh` its fdlibm port (musl's tanh switches branches at another point and can differ in the last
//! bit), `Math.round` rounds halves up, `Math.min`/`Math.max` propagate NaN and order -0 before +0.

/// `Math.hypot(...v)` (V8: src/builtins/math.tq).
pub fn hypot<const N: usize>(v: [f64; N]) -> f64 {
    let mut abs = [0.0; N];
    let (mut max, mut nan) = (0.0f64, false);
    for (a, &x) in abs.iter_mut().zip(&v) {
        if x.is_nan() {
            nan = true;
        } else {
            *a = x.abs();
            if *a > max {
                max = *a;
            }
        }
    }
    if max == f64::INFINITY {
        return max;
    }
    if nan {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut comp) = (0.0f64, 0.0f64);
    for a in abs {
        let n = a / max;
        let summand = n * n - comp;
        let prelim = sum + summand;
        comp = (prelim - sum) - summand;
        sum = prelim;
    }
    sum.sqrt() * max
}

/// `Math.hypot(a, b)`.
#[inline]
pub fn hypot2(a: f64, b: f64) -> f64 {
    hypot([a, b])
}

/// `Math.round`: halves go up (-2.5 -> -2), unlike `f64::round`.
pub fn round(x: f64) -> f64 {
    let r = x.floor();
    if x - r >= 0.5 {
        r + 1.0
    } else {
        r
    }
}

/// `Math.min(a, b)`.
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.max(a, b)`.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_negative() {
            b
        } else {
            a
        }
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Math.max(lo, Math.min(hi, v))`.
pub fn clip(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}

const fn bits(hi: u32, lo: u32) -> f64 {
    f64::from_bits((hi as u64) << 32 | lo as u64)
}
const LN2_HI: f64 = bits(0x3fe6_2e42, 0xfee0_0000);
const LN2_LO: f64 = bits(0x3dea_39ef, 0x3579_3c76);
const INVLN2: f64 = bits(0x3ff7_1547, 0x652b_82fe);
const Q1: f64 = bits(0xbfa1_1111, 0x1111_10f4);
const Q2: f64 = bits(0x3f5a_01a0, 0x19fe_5585);
const Q3: f64 = bits(0xbf14_ce19, 0x9eaa_dbb7);
const Q4: f64 = bits(0x3ed0_cfca, 0x86e6_5239);
const Q5: f64 = bits(0xbe8a_fdb7, 0x6e09_c32d);
const O_THRESHOLD: f64 = bits(0x4086_2e42, 0xfefa_39ef);

fn hi_word(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}
fn with_hi(x: f64, hi: u32) -> f64 {
    f64::from_bits((x.to_bits() & 0xffff_ffff) | (hi as u64) << 32)
}

/// fdlibm `expm1` as in V8 (src/base/ieee754.cc).
pub fn expm1(mut x: f64) -> f64 {
    let hx0 = hi_word(x);
    let xsb = hx0 & 0x8000_0000 != 0;
    let hx = hx0 & 0x7fff_ffff;
    if hx >= 0x4043_687A {
        if hx >= 0x4086_2E42 {
            if hx >= 0x7ff0_0000 {
                let low = x.to_bits() as u32;
                if (hx & 0xfffff) | low != 0 {
                    return x + x;
                }
                return if xsb { -1.0 } else { x };
            }
            if x > O_THRESHOLD {
                return f64::INFINITY;
            }
        }
        if xsb && x + 1.0e-300 < 0.0 {
            return 1.0e-300 - 1.0;
        }
    }
    let (k, c): (i32, f64);
    if hx > 0x3FD6_2E42 {
        let (hi, lo);
        if hx < 0x3FF0_A2B2 {
            if x == 1.0 {
                return 1.718_281_828_459_045;
            }
            if !xsb {
                hi = x - LN2_HI;
                lo = LN2_LO;
                k = 1;
            } else {
                hi = x + LN2_HI;
                lo = -LN2_LO;
                k = -1;
            }
        } else {
            k = (INVLN2 * x + if !xsb { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            hi = x - t * LN2_HI;
            lo = t * LN2_LO;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x3C90_0000 {
        let t = 1.0e300 + x;
        return x - (t - (1.0e300 + x));
    } else {
        k = 0;
        c = 0.0;
    }
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = 1.0 + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));
    if k == 0 {
        return x - (x * e - hxs);
    }
    let twopk = f64::from_bits(((0x3FF00000i64 + ((k as i64) << 20)) as u64) << 32);
    e = x * (e - c) - c;
    e -= hxs;
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        return if x < -0.25 {
            -2.0 * (e - (x + 0.5))
        } else {
            1.0 + 2.0 * (x - e)
        };
    }
    if k <= -2 || k > 56 {
        let mut y0 = 1.0 - (e - x);
        if k == 1024 {
            y0 = y0 * 2.0 * f64::from_bits(0x7fe0_0000_0000_0000);
        } else {
            y0 *= twopk;
        }
        return y0 - 1.0;
    }
    if k < 20 {
        let t = with_hi(1.0, 0x3FF0_0000 - (0x20_0000 >> k));
        (t - (e - x)) * twopk
    } else {
        let t = with_hi(1.0, ((0x3FF - k) as u32) << 20);
        (x - (e + t) + 1.0) * twopk
    }
}

/// `Math.tanh` (V8's fdlibm port).
pub fn tanh(x: f64) -> f64 {
    let jx = hi_word(x);
    let ix = jx & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        return if jx >> 31 == 0 {
            1.0 / x + 1.0
        } else {
            1.0 / x - 1.0
        };
    }
    let z;
    if ix < 0x4036_0000 {
        if ix < 0x3E30_0000 && 1.0e300 + x > 1.0 {
            return x;
        }
        if ix >= 0x3FF0_0000 {
            let t = expm1(2.0 * x.abs());
            z = 1.0 - 2.0 / (t + 2.0);
        } else {
            let t = expm1(-2.0 * x.abs());
            z = -t / (t + 2.0);
        }
    } else {
        z = 1.0 - 1.0e-300;
    }
    if jx >> 31 == 0 {
        z
    } else {
        -z
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounding_and_clamps_follow_js() {
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(0.499_999_999_999_999_94), 0.0);
        assert!(clip(f64::NAN, 0.0, 1.0).is_nan());
        assert!(clip(-0.0, 0.0, 1.0).is_sign_positive());
        assert!(min(0.0, -0.0).is_sign_negative());
    }
    #[test]
    fn hypot_is_exact_on_pythagorean_triples() {
        assert_eq!(hypot([3.0, 4.0]), 5.0);
        assert_eq!(hypot([0.0, 0.0]), 0.0);
        assert_eq!(hypot([2.0, 3.0, 6.0]), 7.0);
        assert!(hypot([f64::NAN, 1.0]).is_nan());
        assert_eq!(hypot([f64::NAN, f64::INFINITY]), f64::INFINITY);
    }
    #[test]
    fn tanh_is_odd_and_bounded() {
        for i in -400..400 {
            let x = i as f64 * 0.037;
            let (a, b) = (tanh(x), tanh(-x));
            assert_eq!(a, -b);
            assert!(a.abs() <= 1.0);
            assert!((a - x.tanh()).abs() < 1e-15, "{x}");
        }
        assert_eq!(tanh(0.0), 0.0);
        assert_eq!(tanh(50.0), 1.0);
    }
}
