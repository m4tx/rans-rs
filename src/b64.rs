//! 64-bit rANS codec.
//!
//! Uses `L = 1 << 31`, 32-bit little-endian renorm, and `scale_bits <= 31`.
//! Wire-compatible with `ryg_rans` `rans64.h` on little-endian targets.

use core::num::NonZeroU64;

use crate::buffer::EncodeBuffer;
use crate::codec::{Codec, TableCodec, build_enc_symbols, sealed};
use crate::error::{
    DecodeError, EncodeError, SymbolError, validate_dec_symbol, validate_enc_symbol,
};
use crate::reciprocal::Reciprocal63;
use crate::table::Slot;

const RANS64_L: u64 = 1 << 31;
const RENORM_BITS: u32 = 32;
const RENORM_BYTES: usize = size_of::<u32>();

/// Maximum `scale_bits` supported by the 64-bit codec (`1 << 31`).
pub const MAX_SCALE_BITS: u32 = 31;

/// Marker type for the 64-bit rANS codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct B64(());

/// Multi-stream 64-bit rANS encoder.
pub type MultiEncoder<const N: usize, B> = crate::codec::MultiEncoder<B64, N, B>;

/// Single-stream 64-bit rANS encoder.
pub type Encoder<B> = crate::codec::MultiEncoder<B64, 1, B>;

/// Multi-stream 64-bit rANS decoder.
pub type MultiDecoder<'a, const N: usize> = crate::codec::MultiDecoder<'a, B64, N>;

/// Single-stream 64-bit rANS decoder.
pub type Decoder<'a> = crate::codec::MultiDecoder<'a, B64, 1>;

/// Precomputed encoder symbol for the 64-bit codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncSymbol {
    x_max: NonZeroU64,
    rcp: Reciprocal63,
}

impl EncSymbol {
    /// Creates a new encoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `scale_bits` is outside `1..=31`, `freq ==
    /// 0`, or `cum_freq + freq > (1 << scale_bits)`.
    #[inline]
    pub const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_enc_symbol(cum_freq, freq, scale_bits, MAX_SCALE_BITS) {
            return Err(err);
        }
        let Some(x_max) =
            NonZeroU64::new(((RANS64_L >> scale_bits) << RENORM_BITS) * (freq as u64))
        else {
            unreachable!();
        };
        let rcp = Reciprocal63::new(cum_freq, freq, scale_bits);
        Ok(Self { x_max, rcp })
    }

    /// Populates `out` from normalized frequencies summing to `1 <<
    /// scale_bits`. Zero-frequency entries become `None`.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `scale_bits` is out of range, slice lengths
    /// differ, or frequencies do not sum to `1 << scale_bits`.
    pub fn from_frequencies(
        freqs: &[u32],
        scale_bits: u32,
        out: &mut [Option<Self>],
    ) -> Result<(), SymbolError> {
        build_enc_symbols::<B64>(freqs, scale_bits, out)
    }
}

/// Decoder symbol for the 64-bit codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecSymbol {
    start: u32,
    freq: u32,
}

impl DecSymbol {
    /// Creates a new decoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `freq == 0` or `cum_freq + freq > (1 << 31)`.
    #[inline]
    pub const fn new(cum_freq: u32, freq: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_dec_symbol(cum_freq, freq, MAX_SCALE_BITS) {
            return Err(err);
        }
        Ok(Self {
            start: cum_freq,
            freq,
        })
    }

    /// Returns this symbol's cumulative frequency (range start).
    #[must_use]
    #[inline]
    pub const fn cum_freq(self) -> u32 {
        self.start
    }

    /// Returns this symbol's frequency.
    #[must_use]
    #[inline]
    pub const fn freq(self) -> u32 {
        self.freq
    }
}

impl sealed::Sealed for B64 {
    type State = u64;
    type EncSymbol = EncSymbol;
    type DecSymbol = DecSymbol;

    const INITIAL_STATE: u64 = RANS64_L;
    const MAX_STATE: u64 = (RANS64_L << RENORM_BITS) - 1;
    const HEADER_BYTES: usize = size_of::<u64>();
    const MAX_RENORM_BYTES: usize = RENORM_BYTES;
    const MAX_SCALE_BITS: u32 = MAX_SCALE_BITS;

    #[inline]
    fn new_enc_symbol(cum_freq: u32, freq: u32, scale_bits: u32) -> Result<EncSymbol, SymbolError> {
        EncSymbol::new(cum_freq, freq, scale_bits)
    }

    #[inline]
    fn state_to_u64(state: u64) -> u64 {
        state
    }

    #[inline]
    fn read_header_state(bytes: &[u8]) -> Result<u64, DecodeError> {
        let x = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        if !(RANS64_L..=Self::MAX_STATE).contains(&x) {
            return Err(DecodeError::InvalidState {
                state: x,
                min: RANS64_L,
                max: Self::MAX_STATE,
            });
        }
        Ok(x)
    }

    #[inline]
    fn write_header_state(state: u64, dst: &mut [u8]) {
        dst.copy_from_slice(&state.to_le_bytes());
    }

    #[inline]
    fn encode_symbol<B: EncodeBuffer>(
        mut x: u64,
        symbol: EncSymbol,
        buf: &mut B,
        cursor: &mut usize,
    ) -> Result<u64, EncodeError> {
        if x >= symbol.x_max.get() {
            let pos = buf.reserve_front(*cursor, RENORM_BYTES)?;
            let new_pos = pos - RENORM_BYTES;
            buf.as_mut_slice()[new_pos..pos].copy_from_slice(&x.to_le_bytes()[..RENORM_BYTES]);
            *cursor = new_pos;
            x >>= RENORM_BITS;
        }
        Ok(symbol.rcp.encode_step(x))
    }

    #[inline]
    fn encode_symbol_fast(mut x: u64, symbol: EncSymbol, mut rem: &mut [u8]) -> (u64, &mut [u8]) {
        if let Some(slot) = rem.last_chunk_mut::<RENORM_BYTES>() {
            let emit = x >= symbol.x_max.get();
            let [b0, b1, b2, b3, ..] = x.to_le_bytes();
            *slot = [b0, b1, b2, b3];
            let len = rem.len();
            let new_len = if emit { len - RENORM_BYTES } else { len };
            rem = rem.split_at_mut(new_len).0;
            x = if emit { x >> RENORM_BITS } else { x };
        }
        (symbol.rcp.encode_step(x), rem)
    }

    #[inline]
    fn get_slot(state: u64, scale_bits: u32) -> u32 {
        let [b0, b1, b2, b3, ..] = state.to_le_bytes();
        u32::from_le_bytes([b0, b1, b2, b3]) & ((1u32 << scale_bits) - 1)
    }

    #[inline]
    fn advance_step(state: u64, symbol: DecSymbol, scale_bits: u32) -> Result<u64, DecodeError> {
        let scale = 1u32 << scale_bits;
        if symbol.start > scale || symbol.freq > scale - symbol.start {
            return Err(DecodeError::InvalidSymbol);
        }
        let slot = Self::get_slot(state, scale_bits);
        let offset = slot.wrapping_sub(symbol.start);
        if offset >= symbol.freq {
            return Err(DecodeError::InvalidSymbol);
        }
        Ok(u64::from(symbol.freq) * (state >> scale_bits) + u64::from(offset))
    }

    #[inline]
    fn renorm_dec(x: u64, data: &[u8], pos: &mut usize) -> Result<u64, DecodeError> {
        if x < RANS64_L {
            let Some(chunk) = data.get(*pos..*pos + RENORM_BYTES) else {
                return Err(DecodeError::UnexpectedEof);
            };
            let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let next = (x << RENORM_BITS) | u64::from(word);
            if next < RANS64_L {
                return Err(DecodeError::InvalidState {
                    state: next,
                    min: RANS64_L,
                    max: Self::MAX_STATE,
                });
            }
            *pos += RENORM_BYTES;
            return Ok(next);
        }
        Ok(x)
    }
}

impl Codec for B64 {}

impl sealed::TableSealed for B64 {
    const MAX_TABLE_RENORM_BYTES: usize = RENORM_BYTES;

    #[inline]
    fn state_slot_index(state: u64, mask: usize) -> usize {
        let [b0, b1, ..] = state.to_le_bytes();
        usize::from(u16::from_le_bytes([b0, b1])) & mask
    }

    #[inline]
    fn decode_table_step(state: u64, slot: Slot, scale_bits: u32) -> u64 {
        u64::from(slot.freq) * (state >> scale_bits) + u64::from(slot.bias)
    }

    #[inline]
    fn renorm_table_fast(mut next: u64, _scale_bits: u32, rem: &mut &[u8]) -> u64 {
        if let Some(&bytes) = rem.first_chunk::<RENORM_BYTES>() {
            let word = u32::from_le_bytes(bytes);
            let need = next < RANS64_L;
            let refilled = (next << RENORM_BITS) | u64::from(word);
            next = if need { refilled } else { next };
            *rem = &rem[usize::from(need) * RENORM_BYTES..];
        }
        next
    }
}

impl TableCodec for B64 {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::assert_table_round_trip;
    use crate::codec::sealed::Sealed;
    use crate::test_util::xorshift_seq;

    #[test]
    fn option_enc_symbol_has_niche() {
        assert_eq!(size_of::<Option<EncSymbol>>(), size_of::<EncSymbol>());
    }

    #[test]
    fn encode_and_decode_empty() {
        let empty = Encoder::with_buffer([0u8; 64]).finish().unwrap();
        assert_eq!(&*empty, &[0, 0, 0, 128, 0, 0, 0, 0]);
        Decoder::new(&empty).unwrap().finish().unwrap();
    }

    #[test]
    fn encode_and_decode_unaligned_buffer() {
        let s1 = EncSymbol::new(0, 2, 2).unwrap();
        let s2 = EncSymbol::new(2, 2, 2).unwrap();
        let mut enc = Encoder::with_buffer([0u8; 64]);
        enc.put(s1).unwrap();
        enc.put(s2).unwrap();
        let encoded = enc.finish().unwrap();
        assert_eq!(&*encoded, &[2, 0, 0, 0, 2, 0, 0, 0]);

        let mut padded = [0xffu8; 9];
        padded[1..].copy_from_slice(&encoded);
        let mut dec = Decoder::new(&padded[1..]).unwrap();
        let d1 = DecSymbol::new(0, 2).unwrap();
        let d2 = DecSymbol::new(2, 2).unwrap();
        assert_eq!(dec.get(2).unwrap(), 2);
        dec.advance(d2, 2).unwrap();
        assert_eq!(dec.get(2).unwrap(), 0);
        dec.advance(d1, 2).unwrap();
        dec.finish().unwrap();
    }

    #[test]
    fn put_slice_and_decode_slice_round_trip() {
        let freqs = [3u32, 10, 58, 34, 41, 17, 55, 38];
        let mut syms = [None; 8];
        EncSymbol::from_frequencies(&freqs, 8, &mut syms).unwrap();
        let seq = xorshift_seq::<131>(0xfeed_face, 8);
        assert_table_round_trip::<B64, 4, 256, 131>(&freqs, &syms, &seq);
    }

    #[test]
    fn enc_symbol_rejects_scale_bits_over_31() {
        assert_eq!(
            EncSymbol::new(0, 1, 32),
            Err(SymbolError::ScaleBitsOutOfRange {
                scale_bits: 32,
                max: 31,
            })
        );
    }

    #[test]
    fn rejects_header_state_below_l() {
        assert_eq!(
            Decoder::new(&[0; 8]).unwrap_err(),
            DecodeError::InvalidState {
                state: 0,
                min: RANS64_L,
                max: B64::MAX_STATE,
            }
        );
    }

    #[test]
    fn rejects_header_state_above_max() {
        assert_eq!(
            Decoder::new(&[0xff; 8]).unwrap_err(),
            DecodeError::InvalidState {
                state: u64::MAX,
                min: RANS64_L,
                max: B64::MAX_STATE,
            }
        );
    }

    #[test]
    fn advance_rejects_symbol_exceeding_scale_bits() {
        let header = B64::MAX_STATE.to_le_bytes();
        let mut dec = Decoder::new(&header).unwrap();
        let oversized = DecSymbol::new(0, 1 << 31).unwrap();
        assert_eq!(dec.advance(oversized, 1), Err(DecodeError::InvalidSymbol));
    }

    #[test]
    fn with_state_validates_bounds() {
        let max = (1u64 << 63) - 1;
        assert_eq!(
            Encoder::with_buffer_and_state([0u8; 16], RANS64_L - 1).unwrap_err(),
            EncodeError::InvalidState {
                state: RANS64_L - 1,
                min: RANS64_L,
                max,
            }
        );
        assert_eq!(
            Encoder::with_buffer_and_state([0u8; 16], max + 1).unwrap_err(),
            EncodeError::InvalidState {
                state: max + 1,
                min: RANS64_L,
                max,
            }
        );
        let enc = Encoder::with_buffer_and_state([0u8; 16], max).unwrap();
        assert_eq!(enc.states(), &[max]);
    }
}
