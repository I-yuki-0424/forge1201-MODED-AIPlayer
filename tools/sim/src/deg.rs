//! Mth's angle arithmetic as the 1.21.1 bytecode does it (unit DT5, docs/proposed/fabric-engine/unit-DT5.md). The decompiled
//! `x * 180.0F / (float)Math.PI` with a double x is ONE multiplication in the class file (`ldc2_w 57.2957763671875d; dmul`): javac
//! folded the float constant and widened it. A float x multiplies the float constant itself (Mth.RAD_TO_DEG's value); degrees to
//! radians is the float 0.017453292F (Mth.DEG_TO_RAD, serve::mob::DEG). AbstractMinecart.tick alone computes in double (x 180.0 / PI).

/// (float)(180F / (float)Math.PI) = 57.295776F: the factor of the float form.
pub const RAD_TO_DEG: f32 = 180.0f32 / std::f32::consts::PI;
/// The same float widened to double, 57.2957763671875: the factor of the folded double form (1 ulp of f32 from 180.0 / Math.PI).
pub const RAD_TO_DEG_D: f64 = RAD_TO_DEG as f64;

/// `x * 180.0F / (float)Math.PI` with a double x, kept in double.
pub fn to_deg_d(a: f64) -> f64 { a * RAD_TO_DEG_D }
/// `(float)(x * 180.0F / (float)Math.PI)` with a double x.
pub fn to_deg(a: f64) -> f32 { to_deg_d(a) as f32 }
/// Mth.wrapDegrees(double).
pub fn wrap_degrees(d: f64) -> f64 { let mut e = d % 360.0; if e >= 180.0 { e -= 360.0; } if e < -180.0 { e += 360.0; } e }
/// Entity.calculateViewVector(xRot, yRot): float angles, Mth.sin / cos, float products.
pub fn view_vector(pitch: f32, yaw: f32) -> [f64; 3] {
    use crate::jrand::{mth_cos, mth_sin};
    let (h, i) = (pitch * 0.017453292f32, -yaw * 0.017453292f32);
    let (j, k, l, m) = (mth_cos(i), mth_sin(i), mth_cos(h), mth_sin(h));
    [(k * l) as f64, (-m) as f64, (j * l) as f64]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::mob::atan2;

    #[test]
    fn deg_constants_are_the_class_file_ones() {
        assert_eq!(RAD_TO_DEG_D, 57.2957763671875);
        assert_eq!(RAD_TO_DEG.to_bits(), 57.295776f32.to_bits());
        assert_ne!(RAD_TO_DEG_D, 180.0 / std::f64::consts::PI);
        // (float)Math.PI / 180F folded, the same value however the Rust writes it (physics.rs divides in double first)
        assert_eq!((std::f32::consts::PI / 180.0).to_bits(), crate::serve::mob::DEG.to_bits());
        assert_eq!(((std::f32::consts::PI as f64 / 180.0) as f32).to_bits(), 0.017453292f32.to_bits());
    }
    #[test]
    fn deg_folded_product_is_not_the_double_division() {
        // a yaw one right and three ahead of the axis, as MoveControl.tick computes it: (float)(atan2 x K) - 90.0F (the real server's
        // 18.43496 of the differential test, unit DT3)
        let a = atan2(3.0, -1.0);
        assert_eq!(to_deg(a) - 90.0, 18.43496f32);
        assert_eq!((a * 180.0 / std::f32::consts::PI as f64) as f32 - 90.0, 18.434967f32);
        assert_eq!(to_deg_d(a), a * 57.2957763671875);
        assert_eq!(to_deg(-a), -to_deg(a));
        assert_eq!(to_deg(std::f64::consts::FRAC_PI_2), 89.99999f32);       // the float factor is below 180 / PI: not 90
    }
    #[test]
    fn deg_wrap_in_double_before_the_float_cast() {
        assert_eq!(wrap_degrees(270.0), -90.0);
        assert_eq!(wrap_degrees(-180.0), -180.0);
        assert_eq!(wrap_degrees(180.0), -180.0);
        assert_eq!(wrap_degrees(-450.0), -90.0);
    }
    #[test]
    fn deg_view_vector_uses_the_float_angle_and_the_sine_table() {
        let v = view_vector(0.0, 0.0);
        assert_eq!((v[1], v[2]), (0.0, 1.0));
        let v = view_vector(0.0, 90.0);
        assert!((v[0] + 1.0).abs() < 1e-6 && v[2].abs() < 1e-4, "{:?}", v);
        let v = view_vector(90.0, 0.0);
        assert!((v[1] + 1.0).abs() < 1e-6, "{:?}", v);
        // a table entry, not libm's sine of the double angle
        assert_eq!(view_vector(30.0, 0.0)[1], (-crate::jrand::mth_sin(30.0f32 * 0.017453292f32)) as f64);
    }
}
