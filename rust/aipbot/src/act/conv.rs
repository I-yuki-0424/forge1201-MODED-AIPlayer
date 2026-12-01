//! mineflayer's angle conversions (lib/conversions.js, lib/math.js), in the same operation order so the doubles agree.

use std::f64::consts::PI;

const PI_2: f64 = PI * 2.0;
const TO_RAD: f64 = PI / 180.0;
const TO_DEG: f64 = 1.0 / TO_RAD;
const FROM_NOTCH_VEL: f64 = 1.0 / 8000.0;

/// `math.euclideanMod`
pub fn euclidean_mod(n: f64, d: f64) -> f64 {
    let r = n % d;
    if r < 0.0 {
        r + d
    } else {
        r
    }
}
/// `math.clamp(min, x, max)` = Math.max(min, Math.min(x, max))
pub fn clamp(min: f64, x: f64, max: f64) -> f64 {
    aipcore::jsmath::max(min, aipcore::jsmath::min(x, max))
}
pub fn to_radians(deg: f64) -> f64 {
    TO_RAD * deg
}
pub fn to_degrees(rad: f64) -> f64 {
    TO_DEG * rad
}
/// mineflayer yaw (radians) -> the game's (degrees)
pub fn to_notchian_yaw(yaw: f64) -> f64 {
    to_degrees(PI - yaw)
}
pub fn to_notchian_pitch(pitch: f64) -> f64 {
    to_degrees(-pitch)
}
pub fn from_notchian_yaw(yaw: f64) -> f64 {
    euclidean_mod(PI - to_radians(yaw), PI_2)
}
pub fn from_notchian_pitch(pitch: f64) -> f64 {
    euclidean_mod(to_radians(-pitch) + PI, PI_2) - PI
}
/// entity_velocity units (1/8000 block per tick) -> blocks per tick
pub fn from_notch_velocity(v: f64) -> f64 {
    v * FROM_NOTCH_VEL
}
/// physics.js `deltaYaw`
pub fn delta_yaw(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % PI_2;
    if d < -PI {
        d += PI_2;
    } else if d > PI {
        d -= PI_2;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_the_js_conversions() {
        // node 20 with mineflayer 4.39's lib/conversions.js
        assert_eq!(from_notchian_yaw(0.0), PI);
        assert_eq!(to_notchian_yaw(PI), 0.0);
        assert_eq!(from_notchian_pitch(0.15), -0.0026179938779913314);
        assert_eq!(delta_yaw(0.1, 2.0 * PI), 0.09999999999999964);
        assert_eq!(from_notchian_yaw(-37.5), 3.796091123087667);
        assert_eq!(to_notchian_yaw(1.234), 109.29700808085641);
        assert_eq!(from_notchian_pitch(91.25), -1.5926129424448257);
        assert_eq!(0.05 * 3.0, 0.15000000000000002);
        assert_eq!(euclidean_mod(-1.0, 3.0), 2.0);
        assert_eq!(clamp(-0.15, 0.2, 0.15), 0.15);
    }
}
