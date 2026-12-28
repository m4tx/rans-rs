//! Byte-aligned 32-bit rANS codec.
//!
//! Uses `L = 1 << 23`, 8-bit renorm, and `scale_bits <= 16`. Wire-compatible
//! with `ryg_rans` `rans_byte.h`.

use core::num::NonZeroU32;

use crate::buffer::EncodeBuffer;
use crate::codec::{Codec, TableCodec, build_enc_symbols, sealed};
use crate::error::{
    DecodeError, EncodeError, SymbolError, validate_dec_symbol, validate_enc_symbol,
};
use crate::reciprocal::Reciprocal31;
use crate::table::Slot;

const RANS_BYTE_L: u32 = 1 << 23;
const RENORM_BITS: u32 = 8;
const MAX_RENORM_BYTES: usize = 3;
/// Maximum number of bytes read per renormalization when decoding with a
/// [`SlotTable`](crate::table::SlotTable).
///
/// Since `SlotTable` limits `scale_bits <= 15` and the state starts at
/// `x >= 2^23`, advancing by a symbol leaves `x >= 2^(23 - 15) = 2^8`, so at
/// most two bytes are needed to bring `x` back above `2^23`.
const MAX_TABLE_RENORM_BYTES: usize = 2;

/// Maximum `scale_bits` supported by the byte codec (`1 << 16 = 65536`).
pub const MAX_SCALE_BITS: u32 = 16;

/// Marker type for the byte-aligned rANS codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Byte(());

/// Multi-stream byte-aligned rANS encoder.
pub type MultiEncoder<const N: usize, B> = crate::codec::MultiEncoder<Byte, N, B>;

/// Single-stream byte-aligned rANS encoder.
pub type Encoder<B> = crate::codec::MultiEncoder<Byte, 1, B>;

/// Multi-stream byte-aligned rANS decoder.
pub type MultiDecoder<'a, const N: usize> = crate::codec::MultiDecoder<'a, Byte, N>;

/// Single-stream byte-aligned rANS decoder.
pub type Decoder<'a> = crate::codec::MultiDecoder<'a, Byte, 1>;

/// Precomputed encoder symbol for the byte-aligned codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncSymbol {
    x_max: NonZeroU32,
    rcp: Reciprocal31,
}

impl EncSymbol {
    /// Creates a new encoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `scale_bits` is outside `1..=16`, `freq ==
    /// 0`, or `cum_freq + freq > (1 << scale_bits)`.
    #[inline]
    pub const fn new(cum_freq: u32, freq: u32, scale_bits: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_enc_symbol(cum_freq, freq, scale_bits, MAX_SCALE_BITS) {
            return Err(err);
        }
        let Some(x_max) = NonZeroU32::new(((RANS_BYTE_L >> scale_bits) << RENORM_BITS) * freq)
        else {
            unreachable!();
        };
        let rcp = Reciprocal31::new(cum_freq, freq, scale_bits);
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
        build_enc_symbols::<Byte>(freqs, scale_bits, out)
    }
}

/// Decoder symbol for the byte-aligned codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecSymbol {
    start: u16,
    // stored as freq - 1 so freq = 65536 (at scale_bits = 16) fits in u16
    freq_minus_1: u16,
}

impl DecSymbol {
    /// Creates a new decoder symbol.
    ///
    /// # Errors
    ///
    /// Returns [`SymbolError`] if `freq == 0` or `cum_freq + freq > 65536`.
    #[inline]
    pub const fn new(cum_freq: u32, freq: u32) -> Result<Self, SymbolError> {
        if let Err(err) = validate_dec_symbol(cum_freq, freq, MAX_SCALE_BITS) {
            return Err(err);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "cum_freq <= 65535 and freq - 1 <= 65535"
        )]
        Ok(Self {
            start: cum_freq as u16,
            freq_minus_1: (freq - 1) as u16,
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
        (self.freq_minus_1 as u32) + 1
    }
}

impl sealed::Sealed for Byte {
    type State = u32;
    type EncSymbol = EncSymbol;
    type DecSymbol = DecSymbol;

    const INITIAL_STATE: u32 = RANS_BYTE_L;
    const MAX_STATE: u32 = (RANS_BYTE_L << RENORM_BITS) - 1;
    const HEADER_BYTES: usize = size_of::<u32>();
    const MAX_RENORM_BYTES: usize = MAX_RENORM_BYTES;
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
        if !(RANS_BYTE_L..=Self::MAX_STATE).contains(&x) {
            return Err(DecodeError::InvalidState {
                state: u64::from(x),
                min: u64::from(RANS_BYTE_L),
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
        let x_max = symbol.x_max.get();
        if x >= x_max {
            if *cursor >= MAX_RENORM_BYTES {
                let mut pos = *cursor;
                let slice = buf.as_mut_slice();
                while x >= x_max {
                    pos -= 1;
                    slice[pos] = x.to_le_bytes()[0];
                    x >>= RENORM_BITS;
                }
                *cursor = pos;
            } else {
                x = renorm_and_reserve(buf, cursor, x, x_max)?;
            }
        }
        Ok(symbol.rcp.encode_step(x))
    }

    #[inline]
    fn encode_symbol_fast(mut x: u32, symbol: EncSymbol, mut rem: &mut [u8]) -> (u32, &mut [u8]) {
        let x_max = symbol.x_max.get();
        if let Some(last) = rem.last_mut() {
            let emit = x >= x_max;
            *last = x.to_le_bytes()[0];
            let len = rem.len();
            let new_len = if emit { len - 1 } else { len };
            rem = rem.split_at_mut(new_len).0;
            x = if emit { x >> RENORM_BITS } else { x };
            // rare 2nd/3rd byte renorm when freq is small or scale_bits > 8
            while x >= x_max
                && let Some(last) = rem.split_off_last_mut()
            {
                *last = x.to_le_bytes()[0];
                x >>= RENORM_BITS;
            }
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
        let start = symbol.cum_freq();
        let freq = symbol.freq();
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
    fn renorm_dec(mut x: u32, data: &[u8], cursor: &mut usize) -> Result<u32, DecodeError> {
        while x < RANS_BYTE_L {
            let Some(&byte) = data.get(*cursor) else {
                return Err(DecodeError::UnexpectedEof);
            };
            x = (x << RENORM_BITS) | u32::from(byte);
            *cursor += 1;
        }
        Ok(x)
    }
}

impl Codec for Byte {}

impl sealed::TableSealed for Byte {
    const MAX_TABLE_RENORM_BYTES: usize = MAX_TABLE_RENORM_BYTES;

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
    fn renorm_table_fast(mut next: u32, scale_bits: u32, rem: &mut &[u8]) -> u32 {
        if let Some(&[b0, b1]) = rem.first_chunk::<MAX_TABLE_RENORM_BYTES>() {
            let need1 = next < RANS_BYTE_L;
            let need2 = scale_bits > RENORM_BITS && next < (RANS_BYTE_L >> RENORM_BITS);
            let s1 = (next << RENORM_BITS) | u32::from(b0);
            next = if need1 { s1 } else { next };
            let mut adv = usize::from(need1);
            if scale_bits > RENORM_BITS {
                let s2 = (next << RENORM_BITS) | u32::from(b1);
                next = if need2 { s2 } else { next };
                adv += usize::from(need2);
            }
            *rem = &rem[adv..];
        }
        next
    }
}

impl TableCodec for Byte {}

/// Renormalizes `x` and reserves the exact byte count needed before `cursor`.
///
/// Used as a fallback when fewer than [`MAX_RENORM_BYTES`] remain so fixed
/// buffers don't fail prematurely.
#[cold]
fn renorm_and_reserve<B: EncodeBuffer>(
    buf: &mut B,
    cursor: &mut usize,
    mut x: u32,
    x_max: u32,
) -> Result<u32, EncodeError> {
    let mut bytes = [0u8; MAX_RENORM_BYTES];
    let mut emit = 0usize;
    while x >= x_max {
        bytes[emit] = x.to_le_bytes()[0];
        x >>= RENORM_BITS;
        emit += 1;
    }
    let pos = buf.reserve_front(*cursor, emit)?;
    let slice = buf.as_mut_slice();
    for (i, &b) in bytes[..emit].iter().enumerate() {
        slice[pos - 1 - i] = b;
    }
    *cursor = pos - emit;
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::assert_table_round_trip;
    use crate::codec::sealed::Sealed;
    use crate::table::SlotTable8;
    use crate::test_util::xorshift_seq;

    #[test]
    fn option_enc_symbol_has_niche() {
        assert_eq!(size_of::<Option<EncSymbol>>(), size_of::<EncSymbol>());
    }

    #[test]
    fn encode_and_decode_empty() {
        let empty = Encoder::with_buffer([0u8; 64]).finish().unwrap();
        assert_eq!(&*empty, &[0, 0, 128, 0]);
        let dec = Decoder::new(&empty).unwrap();
        assert_eq!(dec.get(2).unwrap(), 0);
        dec.finish().unwrap();
    }

    #[test]
    fn encode_and_decode_two_symbols() {
        let s1 = EncSymbol::new(0, 2, 2).unwrap();
        let s2 = EncSymbol::new(2, 2, 2).unwrap();
        let mut enc = Encoder::with_buffer([0u8; 64]);
        enc.put(s1).unwrap();
        enc.put(s2).unwrap();
        let encoded = enc.finish().unwrap();
        assert_eq!(&*encoded, &[2, 0, 0, 2]);

        let mut dec = Decoder::new(&encoded).unwrap();
        let d1 = DecSymbol::new(0, 2).unwrap();
        let d2 = DecSymbol::new(2, 2).unwrap();
        assert!(!dec.is_finished());
        assert_eq!(dec.get(2).unwrap(), 2);
        dec.advance(d2, 2).unwrap();
        assert_eq!(dec.get(2).unwrap(), 0);
        dec.advance(d1, 2).unwrap();
        dec.finish().unwrap();
    }

    #[test]
    fn fixed_buffer_exact_renorm_headroom() {
        let sym = EncSymbol::new(0, 1, 8).unwrap();
        let mut enc = Encoder::with_buffer([0u8; 1]);
        enc.put(sym).unwrap();
        assert_eq!(enc.remaining_capacity(), 0);
        assert_eq!(
            enc.finish().unwrap_err(),
            EncodeError::BufferTooSmall {
                required: 4,
                available: 0,
            }
        );
    }

    #[test]
    fn scale16_full_probability_symbol_round_trips() {
        let enc_sym = EncSymbol::new(0, 65536, 16).unwrap();
        let dec_sym = DecSymbol::new(0, 65536).unwrap();
        assert_eq!(dec_sym.cum_freq(), 0);
        assert_eq!(dec_sym.freq(), 65536);

        let mut enc = Encoder::with_buffer([0u8; 64]);
        for _ in 0..8 {
            enc.put(enc_sym).unwrap();
        }
        let encoded = enc.finish().unwrap();

        let mut dec = Decoder::new(&encoded).unwrap();
        for _ in 0..8 {
            dec.advance(dec_sym, 16).unwrap();
        }
        dec.finish().unwrap();
    }

    #[test]
    fn put_slice_and_decode_slice_round_trip() {
        let freqs = [3u32, 10, 58, 34, 41, 17, 55, 38];
        let mut syms = [None; 8];
        EncSymbol::from_frequencies(&freqs, 8, &mut syms).unwrap();
        let seq = xorshift_seq::<131>(0xfeed_face, 8);
        assert_table_round_trip::<Byte, 4, 256, 131>(&freqs, &syms, &seq);
    }

    #[test]
    fn rejects_header_state_below_l() {
        assert_eq!(
            Decoder::new(&[0, 0, 0, 0]).unwrap_err(),
            DecodeError::InvalidState {
                state: 0,
                min: u64::from(RANS_BYTE_L),
                max: u64::from(Byte::MAX_STATE),
            }
        );
    }

    #[test]
    fn rejects_header_state_above_max() {
        assert_eq!(
            Decoder::new(&[0xff, 0xff, 0xff, 0xff]).unwrap_err(),
            DecodeError::InvalidState {
                state: u64::from(u32::MAX),
                min: u64::from(RANS_BYTE_L),
                max: u64::from(Byte::MAX_STATE),
            }
        );
    }

    #[test]
    fn advance_rejects_symbol_exceeding_scale_bits() {
        let header = Byte::MAX_STATE.to_le_bytes();
        let mut dec = Decoder::new(&header).unwrap();
        let oversized = DecSymbol::new(0, 65536).unwrap();
        assert_eq!(dec.advance(oversized, 8), Err(DecodeError::InvalidSymbol));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn vec_encoder_grows() {
        let sym = EncSymbol::new(0, 1, 8).unwrap();
        let mut enc = Encoder::new(0);
        for _ in 0..100 {
            enc.put(sym).unwrap();
        }
        assert_ne!(enc.finish().unwrap().into_vec(), []);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn vec_encoder_reuses_buffer() {
        let sym = EncSymbol::new(0, 1, 8).unwrap();
        let mut scratch = Vec::with_capacity(256);
        for _ in 0..3 {
            let mut enc = Encoder::with_buffer(&mut scratch);
            enc.put(sym).unwrap();
            assert_ne!(&*enc.finish().unwrap(), &[]);
        }
    }

    #[test]
    fn with_state_validates_bounds() {
        let max = (RANS_BYTE_L << RENORM_BITS) - 1;
        assert_eq!(
            Encoder::with_buffer_and_state([0u8; 16], RANS_BYTE_L - 1).unwrap_err(),
            EncodeError::InvalidState {
                state: u64::from(RANS_BYTE_L - 1),
                min: u64::from(RANS_BYTE_L),
                max: u64::from(max),
            }
        );
        assert_eq!(
            Encoder::with_buffer_and_state([0u8; 16], max + 1).unwrap_err(),
            EncodeError::InvalidState {
                state: u64::from(max) + 1,
                min: u64::from(RANS_BYTE_L),
                max: u64::from(max),
            }
        );
    }

    #[test]
    fn with_state_round_trips_decoder_handoff() {
        let freqs = [100u32, 60, 50, 46];
        let table = SlotTable8::from_frequencies(&freqs).unwrap();
        let mut syms = [None; 4];
        EncSymbol::from_frequencies(&freqs, 8, &mut syms).unwrap();

        let seed_stream = [0x00, 0x00, 0x80, 0x00, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC];
        let mut dec = Decoder::new(&seed_stream).unwrap();
        let mut decoded = [0u8; 64];
        let mut count = 0;
        while !dec.remaining().is_empty() {
            dec.decode_slice(&table, &mut decoded[count..=count])
                .unwrap();
            count += 1;
        }
        let final_state = dec.states()[0];

        let mut enc = Encoder::with_buffer_and_state([0u8; 64], final_state).unwrap();
        assert_eq!(enc.states(), &[final_state]);
        enc.put_slice(&syms, &decoded[..count]).unwrap();
        let reencoded = enc.finish().unwrap();
        assert_eq!(reencoded.as_slice(), &seed_stream);

        let mut verify = Decoder::new(&reencoded).unwrap();
        let mut round_tripped = [0u8; 64];
        verify
            .decode_slice(&table, &mut round_tripped[..count])
            .unwrap();
        assert_eq!(&round_tripped[..count], &decoded[..count]);
        verify.finish_with_state(final_state).unwrap();
    }
}
