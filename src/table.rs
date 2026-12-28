//! Decode lookup table and frequency normalization.

use crate::error::SymbolError;

const MAX_TABLE_SCALE_BITS: u32 = 15;
const MAX_NORM_SCALE_BITS: u32 = 31;

/// Metadata for a single slot in a [`SlotTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Slot {
    /// Frequency of the symbol covering this slot.
    pub freq: u16,
    /// Offset of this slot within the symbol's range (`slot - start`).
    pub bias: u16,
}

/// Decode lookup table mapping each slot in `0..M` to a byte symbol (`u8`).
///
/// `M` must be a power of two in `2..=32768`. Because symbols are stored as
/// `u8`, tables hold at most 256 distinct symbols.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotTable<const M: usize> {
    slots: [Slot; M],
    symbols: [u8; M],
}

/// 8-bit scale (`M = 256`) slot table.
pub type SlotTable8 = SlotTable<256>;

/// 12-bit scale (`M = 4096`) slot table.
pub type SlotTable12 = SlotTable<4096>;

impl<const M: usize> Default for SlotTable<M> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<const M: usize> SlotTable<M> {
    /// Probability scale resolution (`log2(M)`).
    pub const SCALE_BITS: u32 = {
        Self::assert_valid_size();
        M.trailing_zeros()
    };

    /// Bitmask `M - 1` for extracting a slot index from a rANS state.
    pub const MASK: u32 = (1u32 << Self::SCALE_BITS) - 1;

    /// Creates a zeroed table for in-place initialization with
    /// [`Self::init_from_frequencies`].
    #[must_use]
    pub const fn empty() -> Self {
        const { Self::assert_valid_size() };
        Self {
            slots: [Slot { freq: 0, bias: 0 }; M],
            symbols: [0; M],
        }
    }

    /// Populates `self` in place from symbol frequencies summing to `M`.
    /// Zero-frequency entries are skipped.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `freqs.len() > 256` or the sum is not `M`.
    pub fn init_from_frequencies(&mut self, freqs: &[u32]) -> Result<(), SymbolError> {
        let expected = 1u32 << Self::SCALE_BITS;

        if freqs.len() > 256 {
            return Err(SymbolError::AlphabetTooLarge {
                len: freqs.len(),
                max: 256,
            });
        }

        let sum: u64 = freqs.iter().map(|&f| u64::from(f)).sum();
        if sum != u64::from(expected) {
            return Err(SymbolError::FrequencySumMismatch { sum, expected });
        }

        let mut start = 0usize;
        for (symbol, &freq) in (0u8..=u8::MAX).zip(freqs) {
            let Ok(freq_u16) = u16::try_from(freq) else {
                unreachable!("freq <= M <= 32768");
            };

            for offset in 0..freq_u16 {
                let slot_idx = start + usize::from(offset);
                self.slots[slot_idx] = Slot {
                    freq: freq_u16,
                    bias: offset,
                };
                self.symbols[slot_idx] = symbol;
            }
            start += usize::from(freq_u16);
        }

        Ok(())
    }

    /// Builds a decode table from symbol frequencies summing to `M`.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `freqs.len() > 256` or the sum is not `M`.
    pub fn from_frequencies(freqs: &[u32]) -> Result<Self, SymbolError> {
        let mut table = Self::empty();
        table.init_from_frequencies(freqs)?;
        Ok(table)
    }

    /// Returns the slot metadata array.
    #[must_use]
    #[inline]
    pub const fn slots(&self) -> &[Slot; M] {
        &self.slots
    }

    /// Returns the slot-to-symbol lookup array.
    #[must_use]
    #[inline]
    pub const fn symbols(&self) -> &[u8; M] {
        &self.symbols
    }

    /// Looks up `(symbol, slot)` for `slot_index` in `0..M`.
    #[must_use]
    #[inline]
    pub const fn lookup(&self, slot_index: usize) -> (u8, Slot) {
        (self.symbols[slot_index], self.slots[slot_index])
    }

    const fn assert_valid_size() {
        assert!(
            M >= 2 && M.is_power_of_two() && M <= (1 << MAX_TABLE_SCALE_BITS),
            "SlotTable size M must be a power of two in 2..=32768"
        );
    }
}

/// Scales `counts` into frequencies in `out` summing to `1 << scale_bits`.
///
/// 0 count always produces a 0 frequency. Any non-zero count always produces a
/// frequency of at least 1. Leftover units from rounding go to the symbols
/// where they save the most bits.
///
/// Intended for alphabets of up to a few thousand symbols (leftover
/// distribution takes O(n²) time in the number of non-zero symbols).
///
/// # Errors
///
/// Returns [`SymbolError`] if `scale_bits` is outside `1..=31`, `counts` and
/// `out` have different lengths, all counts are zero, or there are more
/// non-zero symbols than `1 << scale_bits`.
pub fn normalize_frequencies(
    counts: &[u64],
    scale_bits: u32,
    out: &mut [u32],
) -> Result<(), SymbolError> {
    if scale_bits == 0 || scale_bits > MAX_NORM_SCALE_BITS {
        return Err(SymbolError::ScaleBitsOutOfRange {
            scale_bits,
            max: MAX_NORM_SCALE_BITS,
        });
    }
    if counts.len() != out.len() {
        return Err(SymbolError::LengthMismatch {
            input: counts.len(),
            output: out.len(),
        });
    }

    let scale = 1u32 << scale_bits;
    let mut total = 0u128;
    let mut non_zero = 0usize;
    for &c in counts {
        if c > 0 {
            total += u128::from(c);
            non_zero += 1;
        }
    }

    if non_zero == 0 {
        return Err(SymbolError::ZeroFrequency);
    }
    let Some(non_zero_u32) = u32::try_from(non_zero).ok().filter(|&n| n <= scale) else {
        return Err(SymbolError::AlphabetTooLarge {
            len: non_zero,
            max: scale as usize,
        });
    };

    let remaining = u128::from(scale - non_zero_u32);
    let mut sum = 0u32;

    for (&c, dst) in counts.iter().zip(out.iter_mut()) {
        if c == 0 {
            *dst = 0;
        } else {
            let Ok(share) = u32::try_from((u128::from(c) * remaining) / total) else {
                unreachable!("share <= remaining < 2^31");
            };
            let freq = 1 + share;
            *dst = freq;
            sum += freq;
        }
    }

    // assign remaining units to whichever symbol maximizes c_i / (2 * f_i + 1)
    while sum < scale {
        let mut best_idx = 0usize;
        let mut best_count = 0u128;
        let mut best_denom = 1u128;

        for (i, (&c, &f)) in counts.iter().zip(out.iter()).enumerate() {
            if c == 0 {
                continue;
            }
            let c128 = u128::from(c);
            let denom = 2 * u128::from(f) + 1;
            if best_count == 0 || c128 * best_denom > best_count * denom {
                best_idx = i;
                best_count = c128;
                best_denom = denom;
            }
        }

        out[best_idx] += 1;
        sum += 1;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_table() {
        let freqs = [1, 15, 240, 512, 1024, 900, 800, 604];
        let table = SlotTable12::from_frequencies(&freqs).unwrap();
        assert_eq!(table.lookup(0), (0, Slot { freq: 1, bias: 0 }));
        assert_eq!(table.lookup(1), (1, Slot { freq: 15, bias: 0 }));
        assert_eq!(table.lookup(15), (1, Slot { freq: 15, bias: 14 }));
        assert_eq!(
            table.lookup(4095),
            (
                7,
                Slot {
                    freq: 604,
                    bias: 603
                }
            )
        );
    }

    #[test]
    fn rejects_invalid_tables() {
        assert_eq!(
            SlotTable8::from_frequencies(&[100, 100]),
            Err(SymbolError::FrequencySumMismatch {
                sum: 200,
                expected: 256,
            })
        );
        assert_eq!(
            SlotTable8::from_frequencies(&[200, 100]),
            Err(SymbolError::FrequencySumMismatch {
                sum: 300,
                expected: 256,
            })
        );
        let too_many = [1u32; 257];
        assert_eq!(
            SlotTable12::from_frequencies(&too_many),
            Err(SymbolError::AlphabetTooLarge { len: 257, max: 256 })
        );
    }

    #[test]
    fn normalize_preserves_zero_and_non_zero_and_exact_sum() {
        let counts = [0u64, 1, 1, 1_000_000, 0, 500_000, 250_000, 3];
        let mut out = [0u32; 8];
        normalize_frequencies(&counts, 12, &mut out).unwrap();

        assert_eq!(out.iter().sum::<u32>(), 4096);
        for (&c, &f) in counts.iter().zip(&out) {
            if c == 0 {
                assert_eq!(f, 0);
            } else {
                assert!(f >= 1);
            }
        }
        assert!(out[3] > out[5] && out[5] > out[6] && out[6] > out[7]);
    }

    #[test]
    fn normalize_handles_huge_u64_counts_and_single_symbol() {
        let counts = [u64::MAX, u64::MAX / 2, 1];
        let mut out = [0u32; 3];
        normalize_frequencies(&counts, 15, &mut out).unwrap();
        assert_eq!(out.iter().sum::<u32>(), 1 << 15);
        assert!(out[2] >= 1);

        let single = [0u64, 42, 0];
        let mut single_out = [0u32; 3];
        normalize_frequencies(&single, 8, &mut single_out).unwrap();
        assert_eq!(single_out, [0, 256, 0]);
    }

    #[test]
    fn normalize_rejects_invalid_inputs() {
        let mut out = [0u32; 4];
        assert_eq!(
            normalize_frequencies(&[1, 2, 3, 4], 0, &mut out),
            Err(SymbolError::ScaleBitsOutOfRange {
                scale_bits: 0,
                max: 31,
            })
        );
        assert_eq!(
            normalize_frequencies(&[1, 2, 3], 8, &mut out),
            Err(SymbolError::LengthMismatch {
                input: 3,
                output: 4,
            })
        );
        assert_eq!(
            normalize_frequencies(&[0, 0, 0, 0], 8, &mut out),
            Err(SymbolError::ZeroFrequency)
        );
        assert_eq!(
            normalize_frequencies(&[1, 1, 1, 1], 1, &mut out),
            Err(SymbolError::AlphabetTooLarge { len: 4, max: 2 })
        );
    }
}
