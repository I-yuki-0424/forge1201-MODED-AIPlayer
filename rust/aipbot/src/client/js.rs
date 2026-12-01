//! The few JavaScript number semantics the client state copies from mineflayer (lib/conversions.js, lib/math.js) and from JS objects
//! (key order), so that every value equals what the JS bot holds, bit for bit.

use std::f64::consts::PI;

const PI_2: f64 = PI * 2.0;
const TO_RAD: f64 = PI / 180.0;
/// 360 / 256 (exact in binary)
const FROM_NOTCH_BYTE: f64 = 360.0 / 256.0;
/// 1 / 8000, as mineflayer computes it once (`FROM_NOTCH_VEL`)
pub const FROM_NOTCH_VEL: f64 = 1.0 / 8000.0;

/// math.js `euclideanMod`: JS `%` is the IEEE remainder of truncated division, as Rust's `%` on f64.
pub fn euclidean_mod(n: f64, d: f64) -> f64 {
    let r = n % d;
    if r < 0.0 {
        r + d
    } else {
        r
    }
}

/// conversions.js `fromNotchianYaw` (degrees -> mineflayer radians)
pub fn from_notchian_yaw(yaw: f64) -> f64 {
    euclidean_mod(PI - TO_RAD * yaw, PI_2)
}

/// conversions.js `fromNotchianPitch`
pub fn from_notchian_pitch(pitch: f64) -> f64 {
    euclidean_mod(TO_RAD * -pitch + PI, PI_2) - PI
}

/// conversions.js `fromNotchianYawByte` (an angle byte as minecraft-protocol reads it: signed)
pub fn yaw_byte(b: i8) -> f64 {
    from_notchian_yaw(b as f64 * FROM_NOTCH_BYTE)
}

/// conversions.js `fromNotchianPitchByte`
pub fn pitch_byte(b: i8) -> f64 {
    from_notchian_pitch(b as f64 * FROM_NOTCH_BYTE)
}

/// `Math.round`: the nearest integer, halves toward +infinity (exact for every double: `x - floor(x)` is exact below 2^52).
pub fn round(x: f64) -> f64 {
    if !x.is_finite() || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    // Math.round(-0.4) is -0
    if r == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        r
    }
}

/// Whether a JS object key that is this string is an "array index" (0 ..= 2^32 - 2 in canonical form): such keys are iterated first, ascending.
pub fn index_key(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>()
        .ok()
        .filter(|&v| v <= 4_294_967_294)
        .map(|v| v as u32)
}

/// The iteration order of a JS object's own keys, given the keys in insertion order: array-index keys ascending, then the rest in
/// insertion order. Returns positions into `keys`.
pub fn key_order<S: AsRef<str>>(keys: &[S]) -> Vec<usize> {
    let mut idx: Vec<(u32, usize)> = Vec::new();
    let mut rest = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        match index_key(k.as_ref()) {
            Some(v) => idx.push((v, i)),
            None => rest.push(i),
        }
    }
    idx.sort_unstable();
    idx.into_iter().map(|(_, i)| i).chain(rest).collect()
}

/// The same order for integer keys (entity ids, effect ids): non-negative ones ascending, negative ones in insertion order.
pub fn int_key_order(keys: &[i32]) -> Vec<usize> {
    let mut pos: Vec<(i32, usize)> = Vec::new();
    let mut neg = Vec::new();
    for (i, &k) in keys.iter().enumerate() {
        if k >= 0 {
            pos.push((k, i));
        } else {
            neg.push(i);
        }
    }
    pos.sort_unstable();
    pos.into_iter().map(|(_, i)| i).chain(neg).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_like_math_round() {
        for (x, r) in [
            (0.5, 1.0),
            (-0.5, -0.0),
            (1.5, 2.0),
            (-1.5, -1.0),
            (2.4999999999999996, 2.0),
            (0.49999999999999994, 0.0),
            (300.0 / 15.0, 20.0),
            (-0.2, -0.0),
        ] {
            let got = round(x);
            assert!(
                got == r && got.is_sign_negative() == r.is_sign_negative(),
                "{x}: {got}"
            );
        }
    }

    #[test]
    fn angles() {
        // values checked against node: require('mineflayer/lib/conversions').fromNotchianYawByte(-128) etc.
        assert_eq!(yaw_byte(0), PI);
        assert_eq!(pitch_byte(0), 0.0);
        assert!(yaw_byte(64) >= 0.0 && yaw_byte(64) < PI_2);
        assert_eq!(euclidean_mod(-1.0, 3.0), 2.0);
    }

    #[test]
    fn js_key_order() {
        assert_eq!(
            key_order(&["b", "10", "a", "2", "01", "4294967295"]),
            [3, 1, 0, 2, 4, 5]
        );
        assert_eq!(int_key_order(&[5, -1, 3, -7, 0]), [4, 2, 0, 1, 3]);
    }
}
