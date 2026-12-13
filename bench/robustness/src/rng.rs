//! A small deterministic random number generator.
//!
//! The corpus must be the same on every platform and every run, so it uses
//! its own generator instead of a crate whose output may change between
//! versions.

use glam::{DMat3, DQuat, DVec3, DVec4};

/// Smallest squared norm a rejection sample may have: shorter samples are
/// drawn again so that normalising them stays well conditioned. A sampling
/// bound, not a geometric tolerance.
const MIN_SAMPLE_NORM2: f64 = 1.0 / 64.0;

/// `SplitMix64` (Steele, Lea and Flood, "Fast splittable pseudorandom number
/// generators", OOPSLA 2014).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// A generator started from `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`, with 53 random bits.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a 53-bit integer converts to f64 exactly"
    )]
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    /// Uniform in `0..n`; the modulo bias is far below what the corpus can
    /// notice.
    pub fn below(&mut self, n: u32) -> u32 {
        u32::try_from(self.next_u64() % u64::from(n)).unwrap_or(0)
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// A multiple of 1/4 mm from `lo` to `hi` quarters inclusive. Sums and
    /// halves of such values are exact in `f64`, which keeps coplanar faces
    /// exactly coplanar.
    pub fn quarters(&mut self, lo: u32, hi: u32) -> f64 {
        f64::from(lo + self.below(hi - lo + 1)) / 4.0
    }

    /// A uniformly distributed rotation, from a unit quaternion drawn by
    /// rejection from the 4-ball.
    pub fn rotation(&mut self) -> DMat3 {
        loop {
            let q = DVec4::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            let norm2 = q.length_squared();
            if (MIN_SAMPLE_NORM2..=1.0).contains(&norm2) {
                return DMat3::from_quat(DQuat::from_vec4(q / norm2.sqrt()));
            }
        }
    }

    /// A uniformly distributed unit vector, drawn by rejection from the ball.
    pub fn direction(&mut self) -> DVec3 {
        loop {
            let v = DVec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            let norm2 = v.length_squared();
            if (MIN_SAMPLE_NORM2..=1.0).contains(&norm2) {
                return v / norm2.sqrt();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sequence_is_fixed() {
        // Reference values of SplitMix64 from seed 0.
        let mut rng = Rng::new(0);
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    }
}
