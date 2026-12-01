//! V8's numeric functions the experts need beyond aipcore::jsmath, bit for bit: `Math.exp` (V8's fdlibm port, base/ieee754.cc `exp`), the
//! softmax draws of the samplers, and `Math.random` as an injectable source (the runtime draws its own; the parity tests feed the recorded draws).

const HALF: [f64; 2] = [0.5, -0.5];
const HUGE: f64 = 1.0e300;
// fdlibm e_exp.c, by bit pattern
const TWOM1000: f64 = f64::from_bits(0x0170_0000_0000_0000);
const O_THRESHOLD: f64 = f64::from_bits(0x4086_2E42_FEFA_39EF);
const U_THRESHOLD: f64 = f64::from_bits(0xC087_4910_D52D_3051);
const LN2_HI: [f64; 2] = [
    f64::from_bits(0x3FE6_2E42_FEE0_0000),
    f64::from_bits(0xBFE6_2E42_FEE0_0000),
];
const LN2_LO: [f64; 2] = [
    f64::from_bits(0x3DEA_39EF_3579_3C76),
    f64::from_bits(0xBDEA_39EF_3579_3C76),
];
const INVLN2: f64 = f64::from_bits(0x3FF7_1547_652B_82FE);
const P1: f64 = f64::from_bits(0x3FC5_5555_5555_553E);
const P2: f64 = f64::from_bits(0xBF66_C16C_16BE_BD93);
const P3: f64 = f64::from_bits(0x3F11_566A_AF25_DE2C);
const P4: f64 = f64::from_bits(0xBEBB_BD41_C5D2_6BF1);
const P5: f64 = f64::from_bits(0x3E66_3769_72BE_A4D0);

fn hi(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}
fn lo(x: f64) -> u32 {
    x.to_bits() as u32
}
fn with_hi(x: f64, h: u32) -> f64 {
    f64::from_bits((u64::from(h) << 32) | u64::from(lo(x)))
}

/// `Math.exp` (fdlibm `__ieee754_exp` as V8 ships it).
pub fn exp(x0: f64) -> f64 {
    let mut x = x0;
    let mut hx = hi(x);
    let xsb = ((hx >> 31) & 1) as usize;
    hx &= 0x7fff_ffff;
    let mut hi_ = 0.0;
    let mut lo_ = 0.0;
    let mut k: i32 = 0;
    if hx >= 0x4086_2E42 {
        if hx >= 0x7ff0_0000 {
            if ((hx & 0xfffff) | lo(x)) != 0 {
                return x + x;
            }
            return if xsb == 0 { x } else { 0.0 };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000;
        }
    }
    if hx > 0x3fd6_2e42 {
        if hx < 0x3FF0_A2B2 {
            // V8's special case (base/ieee754.cc: "the computation below would get the last bit wrong")
            if x == 1.0 {
                return std::f64::consts::E;
            }
            hi_ = x - LN2_HI[xsb];
            lo_ = LN2_LO[xsb];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = (INVLN2 * x + HALF[xsb]) as i32;
            let t = f64::from(k);
            hi_ = x - t * LN2_HI[0];
            lo_ = t * LN2_LO[0];
        }
        x = hi_ - lo_;
    } else if hx < 0x3e30_0000 {
        if HUGE + x > 1.0 {
            return 1.0 + x;
        }
    } else {
        k = 0;
    }
    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return 1.0 - ((x * c) / (c - 2.0) - x);
    }
    let y = 1.0 - ((lo_ - (x * c) / (2.0 - c)) - hi_);
    if k >= -1021 {
        with_hi(y, hi(y).wrapping_add((k << 20) as u32))
    } else {
        with_hi(y, hi(y).wrapping_add(((k + 1000) << 20) as u32)) * TWOM1000
    }
}

/// A source of `Math.random()` draws.
pub trait Rand: Send {
    fn next(&mut self) -> f64;
}

/// Draws from a list (the recorded `rand` values; 0.5 once it runs out).
pub struct Draws(pub std::collections::VecDeque<f64>);
impl Rand for Draws {
    fn next(&mut self) -> f64 {
        self.0.pop_front().unwrap_or(0.5)
    }
}

/// A process-local generator for the runtime (xorshift64*; the JS draws are not reproducible either).
pub struct Xorshift(pub u64);
impl Rand for Xorshift {
    fn next(&mut self) -> f64 {
        let mut x = self.0.max(1);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_known_values() {
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(exp(1.0), std::f64::consts::E);
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
        assert!(exp(f64::NAN).is_nan());
        assert_eq!(exp(1000.0), f64::INFINITY);
        assert_eq!(exp(-1000.0), 0.0);
        // a few values against V8 (node 20: Math.exp)
        assert_eq!(exp(-1.0).to_bits(), 0.36787944117144233f64.to_bits());
        assert_eq!(exp(0.5).to_bits(), 1.6487212707001282f64.to_bits());
        assert_eq!(exp(-745.0).to_bits(), 5e-324f64.to_bits());
    }

    #[test]
    fn draws_run_out_to_a_half() {
        let mut d = Draws(vec![0.25].into());
        assert_eq!(d.next(), 0.25);
        assert_eq!(d.next(), 0.5);
        let mut x = Xorshift(7);
        let v = x.next();
        assert!((0.0..1.0).contains(&v));
    }
}
