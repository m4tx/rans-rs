//! Error types for the `rans` crate.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

/// Error returned when building symbols, slot tables, or normalized
/// frequencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SymbolError {
    /// `scale_bits` was zero or larger than the codec supports.
    ScaleBitsOutOfRange {
        /// Provided `scale_bits`.
        scale_bits: u32,
        /// Maximum supported `scale_bits`.
        max: u32,
    },
    /// A symbol frequency was zero, or all input counts were zero.
    ZeroFrequency,
    /// `cum_freq + freq` exceeded `1 << scale_bits`.
    RangeOverflow {
        /// Symbol start (cumulative frequency).
        cum_freq: u32,
        /// Symbol frequency.
        freq: u32,
        /// Total scale (`1 << scale_bits`).
        scale: u32,
    },
    /// More symbols were provided than the table or scale can hold.
    AlphabetTooLarge {
        /// Number of symbols provided.
        len: usize,
        /// Maximum allowed.
        max: usize,
    },
    /// Frequencies did not sum to the required scale.
    FrequencySumMismatch {
        /// Actual sum.
        sum: u64,
        /// Expected sum.
        expected: u32,
    },
    /// Input and output slices had different lengths.
    LengthMismatch {
        /// Input slice length.
        input: usize,
        /// Output slice length.
        output: usize,
    },
}

impl Display for SymbolError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScaleBitsOutOfRange { scale_bits, max } => {
                write!(f, "scale_bits {scale_bits} is out of range 1..={max}")
            }
            Self::ZeroFrequency => f.write_str("symbol frequency must be non-zero"),
            Self::RangeOverflow {
                cum_freq,
                freq,
                scale,
            } => write!(
                f,
                "symbol range {cum_freq}..+{freq} exceeds total scale {scale}"
            ),
            Self::AlphabetTooLarge { len, max } => {
                write!(f, "alphabet of {len} symbols exceeds maximum of {max}")
            }
            Self::FrequencySumMismatch { sum, expected } => {
                write!(
                    f,
                    "frequency sum {sum} does not equal expected scale {expected}"
                )
            }
            Self::LengthMismatch { input, output } => {
                write!(
                    f,
                    "input slice length ({input}) does not match output slice length ({output})"
                )
            }
        }
    }
}

impl Error for SymbolError {}

/// Error returned while encoding or finalizing a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EncodeError {
    /// Output buffer ran out of space.
    BufferTooSmall {
        /// Additional bytes needed.
        required: usize,
        /// Free bytes available.
        available: usize,
    },
    /// Channel index was out of bounds.
    ChannelOutOfBounds {
        /// Requested channel index.
        channel: usize,
        /// Total number of channels.
        channels: usize,
    },
    /// Input contained a symbol with zero frequency or outside the table.
    InvalidSymbol {
        /// Symbol value that could not be encoded.
        symbol: u8,
    },
    /// Initial encoder state was outside the valid range `[L, b * L)`.
    InvalidState {
        /// Provided state value.
        state: u64,
        /// Minimum valid state (`L`).
        min: u64,
        /// Maximum valid state (`b * L - 1`).
        max: u64,
    },
}

impl Display for EncodeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::BufferTooSmall {
                required,
                available,
            } => write!(
                f,
                "output buffer too small: need {required} more bytes, only {available} available"
            ),
            Self::ChannelOutOfBounds { channel, channels } => {
                write!(f, "channel {channel} out of bounds for {channels} channels")
            }
            Self::InvalidSymbol { symbol } => {
                write!(f, "symbol {symbol} has zero frequency or is out of range")
            }
            Self::InvalidState { state, min, max } => {
                write!(f, "encoder state {state} out of range {min}..={max}")
            }
        }
    }
}

impl Error for EncodeError {}

/// Error returned while initializing, advancing, or finishing a decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeError {
    /// Input ended before enough bytes could be read.
    UnexpectedEof,
    /// Decoder state was outside the valid range `[L, b * L)` (or did not
    /// finish at the expected state), indicating corrupt input or a mismatched
    /// model.
    InvalidState {
        /// Observed state value.
        state: u64,
        /// Minimum valid or expected state.
        min: u64,
        /// Maximum valid or expected state.
        max: u64,
    },
    /// `scale_bits` was zero or larger than the codec supports.
    InvalidScaleBits {
        /// Provided `scale_bits`.
        scale_bits: u32,
        /// Maximum supported `scale_bits`.
        max: u32,
    },
    /// Channel index was out of bounds.
    ChannelOutOfBounds {
        /// Requested channel index.
        channel: usize,
        /// Total number of channels.
        channels: usize,
    },
    /// Provided symbol did not cover the current decoded slot.
    InvalidSymbol,
    /// Unread bytes remained when finishing the decoder.
    TrailingData {
        /// Number of unread bytes left.
        remaining: usize,
    },
}

impl Display for DecodeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of rANS input stream"),
            Self::InvalidState { state, min, max } if min == max => {
                write!(f, "invalid rANS state {state:#x} (expected {min:#x})")
            }
            Self::InvalidState { state, min, max } => {
                write!(
                    f,
                    "invalid rANS state {state:#x} (valid range {min:#x}..={max:#x})"
                )
            }
            Self::InvalidScaleBits { scale_bits, max } => {
                write!(f, "scale_bits {scale_bits} is out of range 1..={max}")
            }
            Self::ChannelOutOfBounds { channel, channels } => {
                write!(f, "channel {channel} out of bounds for {channels} channels")
            }
            Self::InvalidSymbol => {
                f.write_str("decoded cumulative frequency does not fall within symbol range")
            }
            Self::TrailingData { remaining } => {
                write!(
                    f,
                    "{remaining} unread trailing byte(s) left in rANS input stream"
                )
            }
        }
    }
}

impl Error for DecodeError {}

#[inline]
pub(crate) const fn validate_enc_symbol(
    cum_freq: u32,
    freq: u32,
    scale_bits: u32,
    max_scale_bits: u32,
) -> Result<(), SymbolError> {
    if scale_bits == 0 || scale_bits > max_scale_bits {
        return Err(SymbolError::ScaleBitsOutOfRange {
            scale_bits,
            max: max_scale_bits,
        });
    }
    if freq == 0 {
        return Err(SymbolError::ZeroFrequency);
    }
    let scale = 1u32 << scale_bits;
    if cum_freq > scale || freq > scale - cum_freq {
        return Err(SymbolError::RangeOverflow {
            cum_freq,
            freq,
            scale,
        });
    }
    Ok(())
}

#[inline]
pub(crate) const fn validate_dec_symbol(
    cum_freq: u32,
    freq: u32,
    max_scale_bits: u32,
) -> Result<(), SymbolError> {
    if freq == 0 {
        return Err(SymbolError::ZeroFrequency);
    }
    let scale = 1u32 << max_scale_bits;
    if cum_freq > scale || freq > scale - cum_freq {
        return Err(SymbolError::RangeOverflow {
            cum_freq,
            freq,
            scale,
        });
    }
    Ok(())
}

pub(crate) fn validate_frequency_table(
    freqs: &[u32],
    scale_bits: u32,
    max_scale_bits: u32,
    out_len: usize,
) -> Result<(), SymbolError> {
    if scale_bits == 0 || scale_bits > max_scale_bits {
        return Err(SymbolError::ScaleBitsOutOfRange {
            scale_bits,
            max: max_scale_bits,
        });
    }
    if freqs.len() != out_len {
        return Err(SymbolError::LengthMismatch {
            input: freqs.len(),
            output: out_len,
        });
    }
    let expected = 1u32 << scale_bits;
    let sum: u64 = freqs.iter().map(|&f| u64::from(f)).sum();
    if sum != u64::from(expected) {
        return Err(SymbolError::FrequencySumMismatch { sum, expected });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_messages_are_non_empty() {
        let errors: [&dyn Error; 16] = [
            &SymbolError::ScaleBitsOutOfRange {
                scale_bits: 0,
                max: 16,
            },
            &SymbolError::ZeroFrequency,
            &SymbolError::RangeOverflow {
                cum_freq: 10,
                freq: 10,
                scale: 16,
            },
            &SymbolError::AlphabetTooLarge { len: 300, max: 256 },
            &SymbolError::FrequencySumMismatch {
                sum: 100,
                expected: 256,
            },
            &SymbolError::LengthMismatch {
                input: 4,
                output: 8,
            },
            &EncodeError::BufferTooSmall {
                required: 4,
                available: 2,
            },
            &EncodeError::ChannelOutOfBounds {
                channel: 2,
                channels: 2,
            },
            &EncodeError::InvalidSymbol { symbol: 42 },
            &EncodeError::InvalidState {
                state: 0,
                min: 1,
                max: 100,
            },
            &DecodeError::UnexpectedEof,
            &DecodeError::InvalidState {
                state: 0,
                min: 1,
                max: 100,
            },
            &DecodeError::InvalidScaleBits {
                scale_bits: 32,
                max: 16,
            },
            &DecodeError::ChannelOutOfBounds {
                channel: 2,
                channels: 2,
            },
            &DecodeError::InvalidSymbol,
            &DecodeError::TrailingData { remaining: 3 },
        ];

        for err in errors {
            assert_ne!(err.to_string(), "");
        }
    }
}
