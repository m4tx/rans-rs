//! Fixed-point reciprocal division helpers for rANS encoding.
//!
//! Precomputing a reciprocal per symbol replaces integer division `x / freq`
//! with a widening multiply and shift (Alverson's method, matching `ryg_rans`).

#![cfg_attr(not(test), expect(dead_code, reason = "used by codec modules"))]
#![expect(
    clippy::cast_possible_truncation,
    reason = "fixed-point reciprocal math narrows proven-in-range values"
)]

/// Reciprocal for 31-bit states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reciprocal31 {
    rcp_freq: u32,
    bias: u32,
    rcp_shift: u16,
    cmpl_freq: u16,
}

impl Reciprocal31 {
    #[inline]
    #[must_use]
    pub(crate) const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Self {
        let scale = 1u32 << scale_bits;
        let (rcp_freq, bias, rcp_shift) = if freq < 2 {
            // 2^32 doesn't fit in u32, so use u32::MAX; that makes q = x - 1
            // (for x >= 1), so add scale - 1 to bias to make up for it.
            (u32::MAX, cum_freq + scale - 1, 32)
        } else {
            let shift = ceil_log2(freq);
            let rcp_freq = (1u64 << (shift + 31)).div_ceil(freq as u64) as u32;
            (rcp_freq, cum_freq, (shift - 1 + 32) as u16)
        };

        Self {
            rcp_freq,
            bias,
            rcp_shift,
            cmpl_freq: (scale - freq) as u16,
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn encode_step(self, x: u32) -> u32 {
        debug_assert!(x >= 1 && x < (1 << 31));
        let q = ((x as u64 * self.rcp_freq as u64) >> self.rcp_shift) as u32;
        x + self.bias + q * (self.cmpl_freq as u32)
    }
}

/// Reciprocal for 63-bit states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reciprocal63 {
    rcp_freq: u64,
    rcp_shift: u32,
    bias: u32,
    cmpl_freq: u32,
}

impl Reciprocal63 {
    #[inline]
    #[must_use]
    pub(crate) const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Self {
        let scale = 1u32 << scale_bits;
        let (rcp_freq, bias, rcp_shift) = if freq < 2 {
            (u64::MAX, cum_freq + scale - 1, 0)
        } else {
            let shift = ceil_log2(freq);
            let rcp_freq = (1u128 << (shift + 63)).div_ceil(freq as u128) as u64;
            (rcp_freq, cum_freq, shift - 1)
        };

        Self {
            rcp_freq,
            rcp_shift,
            bias,
            cmpl_freq: scale - freq,
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn encode_step(self, x: u64) -> u64 {
        debug_assert!(x >= 1 && x < (1 << 63));
        let q = (((x as u128 * self.rcp_freq as u128) >> 64) as u64) >> self.rcp_shift;
        x + (self.bias as u64) + q * (self.cmpl_freq as u64)
    }
}

/// Reciprocal for 32-bit word-rANS states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reciprocal32 {
    rcp_freq: u64,
    bias: u16,
    cmpl_freq: u16,
    rcp_shift: u8,
}

impl Reciprocal32 {
    #[inline]
    #[must_use]
    pub(crate) const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Self {
        let scale = 1u32 << scale_bits;
        let shift = ceil_log2(freq);

        Self {
            rcp_freq: (1u64 << (32 + shift)).div_ceil(freq as u64),
            bias: cum_freq as u16,
            cmpl_freq: (scale - freq) as u16,
            rcp_shift: (32 + shift) as u8,
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn encode_step(self, x: u32) -> u32 {
        debug_assert!((x as u64).checked_mul(self.rcp_freq).is_some());
        let q = ((x as u64 * self.rcp_freq) >> self.rcp_shift) as u32;
        x + (self.bias as u32) + q * (self.cmpl_freq as u32)
    }
}

#[inline]
const fn ceil_log2(freq: u32) -> u32 {
    freq.next_power_of_two().trailing_zeros()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reciprocal31_matches_exact_division() {
        assert_matches_exact_division(
            &[1, 4, 8, 12, 16],
            |sb, freq| u64::from(((1u32 << 23) >> sb << 8) * freq),
            Reciprocal31::new,
            |rcp, x| u64::from(rcp.encode_step(u32::try_from(x).unwrap())),
        );
    }

    #[test]
    fn reciprocal63_matches_exact_division() {
        assert_matches_exact_division(
            &[1, 8, 16, 24, 31],
            |sb, freq| (((1u64 << 31) >> sb) << 32) * u64::from(freq),
            Reciprocal63::new,
            Reciprocal63::encode_step,
        );
    }

    #[test]
    fn reciprocal32_matches_exact_division() {
        assert_matches_exact_division(
            &[1, 4, 8, 12, 15],
            |sb, freq| (1u64 << (32 - sb)) * u64::from(freq),
            Reciprocal32::new,
            |rcp, x| u64::from(rcp.encode_step(u32::try_from(x).unwrap())),
        );
    }

    fn assert_matches_exact_division<R: Copy>(
        scale_bits_list: &[u32],
        x_max_exclusive: impl Fn(u32, u32) -> u64,
        make: impl Fn(u32, u32, u32) -> R,
        step: impl Fn(R, u64) -> u64,
    ) {
        for &scale_bits in scale_bits_list {
            let scale = 1u32 << scale_bits;
            let freqs = [1, 2, 3, 5, 13, scale / 2, scale.saturating_sub(1), scale];
            for freq in freqs {
                if freq == 0 || freq > scale {
                    continue;
                }
                let start = scale - freq;
                let rcp = make(start, freq, scale_bits);
                let x_max = x_max_exclusive(scale_bits, freq);
                let test_xs = [
                    1u64,
                    u64::from(freq),
                    u64::from(freq) + 1,
                    x_max / 2,
                    x_max.saturating_sub(2),
                    x_max.saturating_sub(1),
                ];
                for x in test_xs {
                    if x == 0 || x >= x_max {
                        continue;
                    }
                    let expected = ((x / u64::from(freq)) << scale_bits)
                        + (x % u64::from(freq))
                        + u64::from(start);
                    assert_eq!(
                        step(rcp, x),
                        expected,
                        "scale_bits={scale_bits}, freq={freq}, x={x}"
                    );
                }
            }
        }
    }
}
