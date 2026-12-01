//! src/native/physics/mth.js: the 65536-entry sine table of Mth.sin / Mth.cos, Java's float rounding, and the JS number semantics the tick relies on.

use std::sync::OnceLock;

/// Math.fround.
#[inline]
pub fn f(v: f64) -> f64 {
    v as f32 as f64
}

/// The table (built once), also for the agreement test with JS.
pub fn sin_table() -> &'static [f32] {
    static SIN: OnceLock<Vec<f32>> = OnceLock::new();
    SIN.get_or_init(|| {
        (0..65536)
            .map(|i| ((i as f64 * std::f64::consts::PI * 2.0) / 65536.0).sin() as f32)
            .collect()
    })
}

const D_TABLE: f64 = 10430.378350470453;
const F_TABLE: f64 = 10430.378f32 as f64;
const F_QUARTER: f64 = 16384.0;

/// The residue of a truncated value modulo 65536 (JS `mask16`, and `toInt(v) & 65535`: ToInt32 wraps, so only the residue matters).
#[inline]
fn mask16(t: f64) -> usize {
    if !t.is_finite() {
        return 0;
    }
    (((t % 65536.0) + 65536.0) % 65536.0) as usize
}

#[inline]
pub fn sin(v: f64, dbl: bool) -> f64 {
    let i = if dbl {
        mask16((v * D_TABLE).trunc())
    } else {
        mask16(f(f(v) * F_TABLE).trunc())
    };
    sin_table()[i] as f64
}

#[inline]
pub fn cos(v: f64, dbl: bool) -> f64 {
    let i = if dbl {
        mask16((v * D_TABLE + 16384.0).trunc())
    } else {
        mask16(f(f(f(v) * F_TABLE) + F_QUARTER).trunc())
    };
    sin_table()[i] as f64
}

/// (float)Math.PI / 180.0F
pub const DEG: f64 = (std::f64::consts::PI as f32 / 180.0f32) as f64;

/// Math.max: NaN wins, +0 over -0.
#[inline]
pub fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else if b > a || a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Math.min: NaN wins, -0 over +0.
#[inline]
pub fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (b >= a && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// Math.sign.
#[inline]
pub fn jsign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// `v < lo ? lo : v > hi ? hi : v`
#[inline]
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Math.floor of a coordinate as a cell index.
#[inline]
pub fn fl(v: f64) -> i32 {
    v.floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_and_index() {
        assert_eq!(sin(0.0, false), 0.0);
        assert_eq!(cos(0.0, false), 1.0);
        let want =
            f(((f(f(1.234) * F_TABLE).trunc()) * std::f64::consts::PI * 2.0 / 65536.0).sin());
        assert_eq!(sin(1.234, false), want);
        assert!((sin(-1.0, true) - (-1.0f64).sin()).abs() < 1e-4);
        assert_eq!(jmax(0.0, -0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(jmax(-0.0, 0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(jmin(0.0, -0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(jmin(-0.0, 0.0).to_bits(), (-0.0f64).to_bits());
        assert!(jmax(f64::NAN, 1.0).is_nan());
    }
}
