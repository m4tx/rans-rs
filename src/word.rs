//! 16-bit word-aligned 32-bit rANS codec.
//!
//! Uses `L = 1 << 16`, 16-bit little-endian renorm, and `scale_bits <= 15`.
//! Wire-compatible with `ryg_rans` `rans_word_sse41.h` (4-way interleaved,
//! `scale_bits = 12`).

use core::num::NonZeroU32;

use crate::buffer::EncodeBuffer;
use crate::codec::{Codec, TableCodec, build_enc_symbols, sealed};
use crate::error::{
    DecodeError, EncodeError, SymbolError, validate_dec_symbol, validate_enc_symbol,
};
use crate::reciprocal::Reciprocal32;
use crate::table::Slot;

const RANS_WORD_L: u32 = 1 << 16;
const RENORM_BITS: u32 = 16;
const RENORM_BYTES: usize = size_of::<u16>();

/// Maximum `scale_bits` supported by the word codec (`1 << 15 = 32768`).
pub const MAX_SCALE_BITS: u32 = 15;

/// Marker type for the 16-bit word-aligned rANS codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word(());

/// Multi-stream 16-bit word-aligned rANS encoder.
pub type MultiEncoder<const N: usize, B> = crate::codec::MultiEncoder<Word, N, B>;

/// Single-stream 16-bit word-aligned rANS encoder.
pub type Encoder<B> = crate::codec::MultiEncoder<Word, 1, B>;

/// Multi-stream 16-bit word-aligned rANS decoder.
pub type MultiDecoder<'a, const N: usize> = crate::codec::MultiDecoder<'a, Word, N>;

/// Single-stream 16-bit word-aligned rANS decoder.
pub type Decoder<'a> = crate::codec::MultiDecoder<'a, Word, 1>;

/// Precomputed encoder symbol for the 16-bit word-aligned codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncSymbol {
    // stored as x_max - 1 so freq = 1 << scale_bits (x_max = 2^32) fits in u32
    x_max_minus_1: NonZeroU32,
    rcp: Reciprocal32,
}

impl EncSymbol {
    /// Creates a new encoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `scale_bits` is outside `1..=15`, `freq ==
    /// 0`, or `cum_freq + freq > (1 << scale_bits)`.
    #[inline]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "x_max - 1 fits in u32 for scale_bits <= 15"
    )]
    pub const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_enc_symbol(cum_freq, freq, scale_bits, MAX_SCALE_BITS) {
            return Err(err);
        }
        let x_max = (((RANS_WORD_L >> scale_bits) as u64) << RENORM_BITS) * (freq as u64);
        let Some(x_max_minus_1) = NonZeroU32::new((x_max - 1) as u32) else {
            unreachable!();
        };
        let rcp = Reciprocal32::new(cum_freq, freq, scale_bits);
        Ok(Self { x_max_minus_1, rcp })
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
        build_enc_symbols::<Word>(freqs, scale_bits, out)
    }
}

/// Decoder symbol for the 16-bit word-aligned codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecSymbol {
    start: u16,
    freq: u16,
}

impl DecSymbol {
    /// Creates a new decoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `freq == 0` or `cum_freq + freq > 32768`.
    #[inline]
    pub const fn new(cum_freq: u32, freq: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_dec_symbol(cum_freq, freq, MAX_SCALE_BITS) {
            return Err(err);
        }
        #[expect(clippy::cast_possible_truncation, reason = "checked <= 32768 above")]
        Ok(Self {
            start: cum_freq as u16,
            freq: freq as u16,
        })
    }

    /// Returns this symbol's cumulative frequency (range start).
    #[must_use]
    #[inline]
    pub const fn cum_freq(self) -> u32 {
        self.start as u32
    }

    /// Returns this symbol's frequency.
    #[must_use]
    #[inline]
    pub const fn freq(self) -> u32 {
        self.freq as u32
    }
}

impl sealed::Sealed for Word {
    type State = u32;
    type EncSymbol = EncSymbol;
    type DecSymbol = DecSymbol;

    const INITIAL_STATE: u32 = RANS_WORD_L;
    const MAX_STATE: u32 = u32::MAX;
    const HEADER_BYTES: usize = size_of::<u32>();
    const MAX_RENORM_BYTES: usize = RENORM_BYTES;
    const MAX_SCALE_BITS: u32 = MAX_SCALE_BITS;

    #[inline]
    fn new_enc_symbol(cum_freq: u32, freq: u32, scale_bits: u32) -> Result<EncSymbol, SymbolError> {
        EncSymbol::new(cum_freq, freq, scale_bits)
    }

    #[inline]
    fn state_to_u64(state: u32) -> u64 {
        u64::from(state)
    }

    #[inline]
    fn read_header_state(bytes: &[u8]) -> Result<u32, DecodeError> {
        let x = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if x < RANS_WORD_L {
            return Err(DecodeError::InvalidState {
                state: u64::from(x),
                min: u64::from(RANS_WORD_L),
                max: u64::from(Self::MAX_STATE),
            });
        }
        Ok(x)
    }

    #[inline]
    fn write_header_state(state: u32, dst: &mut [u8]) {
        dst.copy_from_slice(&state.to_le_bytes());
    }

    #[inline]
    fn encode_symbol<B: EncodeBuffer>(
        mut x: u32,
        symbol: EncSymbol,
        buf: &mut B,
        cursor: &mut usize,
    ) -> Result<u32, EncodeError> {
        if x > symbol.x_max_minus_1.get() {
            let pos = buf.reserve_front(*cursor, RENORM_BYTES)?;
            let new_pos = pos - RENORM_BYTES;
            buf.as_mut_slice()[new_pos..pos].copy_from_slice(&x.to_le_bytes()[..RENORM_BYTES]);
            *cursor = new_pos;
            x >>= RENORM_BITS;
        }
        Ok(symbol.rcp.encode_step(x))
    }

    #[inline]
    fn encode_symbol_fast(mut x: u32, symbol: EncSymbol, mut rem: &mut [u8]) -> (u32, &mut [u8]) {
        if let Some(slot) = rem.last_chunk_mut::<RENORM_BYTES>() {
            let emit = x > symbol.x_max_minus_1.get();
            let [b0, b1, ..] = x.to_le_bytes();
            *slot = [b0, b1];
            let len = rem.len();
            let new_len = if emit { len - RENORM_BYTES } else { len };
            rem = rem.split_at_mut(new_len).0;
            x = if emit { x >> RENORM_BITS } else { x };
        }
        (symbol.rcp.encode_step(x), rem)
    }

    #[inline]
    fn get_slot(state: u32, scale_bits: u32) -> u32 {
        state & ((1u32 << scale_bits) - 1)
    }

    #[inline]
    fn advance_step(state: u32, symbol: DecSymbol, scale_bits: u32) -> Result<u32, DecodeError> {
        let scale = 1u32 << scale_bits;
        let start = u32::from(symbol.start);
        let freq = u32::from(symbol.freq);
        if start > scale || freq > scale - start {
            return Err(DecodeError::InvalidSymbol);
        }
        let slot = state & (scale - 1);
        let offset = slot.wrapping_sub(start);
        if offset >= freq {
            return Err(DecodeError::InvalidSymbol);
        }
        Ok(freq * (state >> scale_bits) + offset)
    }

    #[inline]
    fn renorm_dec(x: u32, data: &[u8], pos: &mut usize) -> Result<u32, DecodeError> {
        if x < RANS_WORD_L {
            let Some(chunk) = data.get(*pos..*pos + RENORM_BYTES) else {
                return Err(DecodeError::UnexpectedEof);
            };
            let word = u16::from_le_bytes([chunk[0], chunk[1]]);
            let next = (x << RENORM_BITS) | u32::from(word);
            if next < RANS_WORD_L {
                return Err(DecodeError::InvalidState {
                    state: u64::from(next),
                    min: u64::from(RANS_WORD_L),
                    max: u64::from(Self::MAX_STATE),
                });
            }
            *pos += RENORM_BYTES;
            return Ok(next);
        }
        Ok(x)
    }
}

impl Codec for Word {}

impl sealed::TableSealed for Word {
    const MAX_TABLE_RENORM_BYTES: usize = RENORM_BYTES;

    #[inline]
    fn state_slot_index(state: u32, mask: usize) -> usize {
        let [b0, b1, ..] = state.to_le_bytes();
        usize::from(u16::from_le_bytes([b0, b1])) & mask
    }

    #[inline]
    fn decode_table_step(state: u32, slot: Slot, scale_bits: u32) -> u32 {
        u32::from(slot.freq) * (state >> scale_bits) + u32::from(slot.bias)
    }

    #[inline]
    fn renorm_table_fast(mut next: u32, _scale_bits: u32, rem: &mut &[u8]) -> u32 {
        if let Some(&bytes) = rem.first_chunk::<RENORM_BYTES>() {
            let word = u16::from_le_bytes(bytes);
            let need = next < RANS_WORD_L;
            let refilled = (next << RENORM_BITS) | u32::from(word);
            next = if need { refilled } else { next };
            *rem = &rem[usize::from(need) * RENORM_BYTES..];
        }
        next
    }
}

impl TableCodec for Word {}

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
        assert_eq!(&*empty, &[0, 0, 1, 0]);
        Decoder::new(&empty).unwrap().finish().unwrap();
    }

    #[test]
    fn probability_one_emits_no_renorm() {
        let sym = EncSymbol::new(0, 1 << 15, 15).unwrap();
        let mut enc = Encoder::with_buffer([0u8; 64]);
        for _ in 0..32 {
            enc.put(sym).unwrap();
        }
        assert_eq!(&*enc.finish().unwrap(), &[0, 0, 1, 0]);
    }

    #[test]
    fn round_trip_single_with_table() {
        let freqs = [1u32, 15, 240, 512, 1024, 900, 800, 604];
        let mut syms = [None; 8];
        EncSymbol::from_frequencies(&freqs, 12, &mut syms).unwrap();
        let seq = xorshift_seq::<131>(0xfeed_face, 8);
        assert_table_round_trip::<Word, 1, 4096, 131>(&freqs, &syms, &seq);
    }

    #[test]
    fn round_trip_interleaved_with_table() {
        let freqs = [1u32, 15, 240, 512, 1024, 900, 800, 604];
        let mut syms = [None; 8];
        EncSymbol::from_frequencies(&freqs, 12, &mut syms).unwrap();
        let seq = xorshift_seq::<131>(0xfeed_face, 8);
        assert_table_round_trip::<Word, 4, 4096, 131>(&freqs, &syms, &seq);
    }

    #[test]
    fn rejects_header_state_below_l() {
        assert_eq!(
            Decoder::new(&[0, 0, 0, 0]).unwrap_err(),
            DecodeError::InvalidState {
                state: 0,
                min: u64::from(RANS_WORD_L),
                max: u64::from(Word::MAX_STATE),
            }
        );
    }

    #[test]
    fn advance_rejects_symbol_exceeding_scale_bits() {
        let mut dec = Decoder::new(&[0xff; 4]).unwrap();
        let oversized = DecSymbol::new(0, 32768).unwrap();
        assert_eq!(dec.advance(oversized, 1), Err(DecodeError::InvalidSymbol));
    }
    #[test]
    fn with_state_validates_bounds() {
        assert_eq!(
            Encoder::with_buffer_and_state([0u8; 16], RANS_WORD_L - 1).unwrap_err(),
            EncodeError::InvalidState {
                state: u64::from(RANS_WORD_L - 1),
                min: u64::from(RANS_WORD_L),
                max: u64::from(u32::MAX),
            }
        );
        let enc = Encoder::with_buffer_and_state([0u8; 16], u32::MAX).unwrap();
        assert_eq!(enc.states(), &[u32::MAX]);
    }
}
