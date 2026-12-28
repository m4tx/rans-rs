//! Generic interleaved rANS encoder and decoder.

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::fmt::Debug;
use core::marker::PhantomData;

use crate::buffer::{EncodeBuffer, Encoded};
use crate::error::{DecodeError, EncodeError, SymbolError, validate_frequency_table};
use crate::table::SlotTable;

pub(crate) mod sealed {
    use core::fmt::Debug;

    use crate::buffer::EncodeBuffer;
    use crate::error::{DecodeError, EncodeError, SymbolError};
    use crate::table::Slot;

    pub trait Sealed: Copy + Debug {
        type State: Copy + Eq + Debug;
        type EncSymbol: Copy + Eq + Debug;
        type DecSymbol: Copy + Eq + Debug;

        const INITIAL_STATE: Self::State;
        const MAX_STATE: Self::State;
        const HEADER_BYTES: usize;
        const MAX_RENORM_BYTES: usize;
        const MAX_SCALE_BITS: u32;

        fn new_enc_symbol(
            cum_freq: u32,
            freq: u32,
            scale_bits: u32,
        ) -> Result<Self::EncSymbol, SymbolError>;

        fn state_to_u64(state: Self::State) -> u64;
        fn read_header_state(bytes: &[u8]) -> Result<Self::State, DecodeError>;
        fn write_header_state(state: Self::State, dst: &mut [u8]);

        fn encode_symbol<B: EncodeBuffer>(
            state: Self::State,
            symbol: Self::EncSymbol,
            buf: &mut B,
            pos: &mut usize,
        ) -> Result<Self::State, EncodeError>;

        fn encode_symbol_fast(
            state: Self::State,
            symbol: Self::EncSymbol,
            rem: &mut [u8],
        ) -> (Self::State, &mut [u8]);

        fn get_slot(state: Self::State, scale_bits: u32) -> u32;

        fn advance_step(
            state: Self::State,
            symbol: Self::DecSymbol,
            scale_bits: u32,
        ) -> Result<Self::State, DecodeError>;

        fn renorm_dec(
            state: Self::State,
            data: &[u8],
            pos: &mut usize,
        ) -> Result<Self::State, DecodeError>;
    }

    pub trait TableSealed: Sealed {
        const MAX_TABLE_RENORM_BYTES: usize;

        fn state_slot_index(state: Self::State, mask: usize) -> usize;

        fn decode_table_step(state: Self::State, slot: Slot, scale_bits: u32) -> Self::State;

        fn renorm_table_fast(state: Self::State, scale_bits: u32, rem: &mut &[u8]) -> Self::State;
    }
}

/// rANS codec implementation (`byte`, `word`, or `b64`).
pub trait Codec: sealed::Sealed {}

/// Codec that supports [`SlotTable`] decoding.
pub trait TableCodec: sealed::TableSealed + Codec {}

/// Multi-stream interleaved rANS encoder.
#[derive(Debug, Clone)]
pub struct MultiEncoder<C: Codec, const N: usize, B> {
    states: [C::State; N],
    buf: B,
    pos: usize,
    _codec: PhantomData<C>,
}

#[cfg(feature = "alloc")]
impl<C: Codec, const N: usize> MultiEncoder<C, N, Vec<u8>> {
    /// Creates a `Vec<u8>`-backed encoder with `initial_capacity` bytes
    /// reserved.
    ///
    /// # Panics
    ///
    /// Panics if `N == 0`.
    #[must_use]
    pub fn new(initial_capacity: usize) -> Self {
        Self::with_buffer(Vec::with_capacity(initial_capacity))
    }

    /// Creates a `Vec<u8>`-backed encoder seeded with custom channel states.
    ///
    /// Streams encoded from custom states end at those states rather than `L`,
    /// so verify them with [`MultiDecoder::finish_with_states`] instead of
    /// [`MultiDecoder::finish`].
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::InvalidState`] if any state is outside `[L, b *
    /// L)`.
    ///
    /// # Panics
    ///
    /// Panics if `N == 0`.
    pub fn with_states(
        initial_capacity: usize,
        states: [C::State; N],
    ) -> Result<Self, EncodeError> {
        Self::with_buffer_and_states(Vec::with_capacity(initial_capacity), states)
    }
}

#[cfg(feature = "alloc")]
impl<C: Codec> MultiEncoder<C, 1, Vec<u8>> {
    /// Creates a single-stream `Vec<u8>`-backed encoder seeded with a custom
    /// state.
    ///
    /// Streams encoded from a custom state end at that state rather than `L`,
    /// so verify them with [`MultiDecoder::finish_with_state`] instead of
    /// [`MultiDecoder::finish`].
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::InvalidState`] if `state` is outside `[L, b *
    /// L)`.
    pub fn with_state(initial_capacity: usize, state: C::State) -> Result<Self, EncodeError> {
        Self::with_states(initial_capacity, [state])
    }
}

impl<C: Codec, const N: usize, B: EncodeBuffer> MultiEncoder<C, N, B> {
    /// Creates an encoder writing backwards into `buffer`.
    ///
    /// # Panics
    ///
    /// Panics if `N == 0`.
    #[must_use]
    pub fn with_buffer(mut buffer: B) -> Self {
        const { assert_non_zero_channels::<N>() };
        let pos = buffer.prepare();
        Self {
            states: [C::INITIAL_STATE; N],
            buf: buffer,
            pos,
            _codec: PhantomData,
        }
    }

    /// Creates an encoder writing backwards into `buffer`, seeded with custom
    /// channel states.
    ///
    /// Streams encoded from custom states end at those states rather than `L`,
    /// so verify them with [`MultiDecoder::finish_with_states`] instead of
    /// [`MultiDecoder::finish`].
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::InvalidState`] if any state is outside `[L, b *
    /// L)`.
    ///
    /// # Panics
    ///
    /// Panics if `N == 0`.
    pub fn with_buffer_and_states(
        mut buffer: B,
        states: [C::State; N],
    ) -> Result<Self, EncodeError> {
        const { assert_non_zero_channels::<N>() };
        let min = C::state_to_u64(C::INITIAL_STATE);
        let max = C::state_to_u64(C::MAX_STATE);
        for state in states {
            let value = C::state_to_u64(state);
            if value < min || value > max {
                return Err(EncodeError::InvalidState {
                    state: value,
                    min,
                    max,
                });
            }
        }
        let pos = buffer.prepare();
        Ok(Self {
            states,
            buf: buffer,
            pos,
            _codec: PhantomData,
        })
    }

    /// Returns the raw internal encoder states.
    #[must_use]
    #[inline]
    pub fn states(&self) -> &[C::State; N] {
        &self.states
    }

    /// Encodes `symbol` into `channel`. Symbols are decoded in reverse (LIFO)
    /// order.
    ///
    /// On error, the encoder contents are unspecified; discard it.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError`] if `channel >= N` or the buffer is full.
    #[inline]
    pub fn put_at(&mut self, channel: usize, symbol: C::EncSymbol) -> Result<(), EncodeError> {
        let Some(state) = self.states.get_mut(channel) else {
            return Err(EncodeError::ChannelOutOfBounds {
                channel,
                channels: N,
            });
        };
        *state = C::encode_symbol(*state, symbol, &mut self.buf, &mut self.pos)?;
        Ok(())
    }

    /// Encodes one symbol into each channel (`0..N`).
    ///
    /// On error, the encoder contents are unspecified; discard it.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::BufferTooSmall`] if the buffer is full.
    #[inline]
    pub fn put_all(&mut self, symbols: &[C::EncSymbol; N]) -> Result<(), EncodeError> {
        for (channel, &symbol) in symbols.iter().enumerate() {
            self.put_at(channel, symbol)?;
        }
        Ok(())
    }

    /// Encodes `input` in reverse across all `N` channels so
    /// [`MultiDecoder::decode_slice`] reconstructs it in forward order.
    ///
    /// Each call aligns `input[0]` with channel 0, so split calls only at
    /// multiples of `N`. On error, the encoder contents are unspecified;
    /// discard it.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError`] if an input byte has no entry in `symbols` or
    /// the buffer is full.
    #[inline]
    pub fn put_slice(
        &mut self,
        symbols: &[Option<C::EncSymbol>],
        input: &[u8],
    ) -> Result<(), EncodeError> {
        let (mut chunks, remainder) = input.as_chunks::<N>();
        self.put_chunk_slow(symbols, remainder)?;

        let min_headroom = C::MAX_RENORM_BYTES * N;
        while !chunks.is_empty() {
            if self.pos >= min_headroom {
                self.put_chunks_fast(symbols, &mut chunks)?;
            } else if let Some((last, head)) = chunks.split_last() {
                self.put_chunk_slow(symbols, last)?;
                chunks = head;
            }
        }

        Ok(())
    }

    /// Flushes all channels and returns the encoded data.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::BufferTooSmall`] if the buffer cannot fit the
    /// header.
    #[inline]
    pub fn finish(mut self) -> Result<Encoded<B>, EncodeError> {
        let header_len = N * C::HEADER_BYTES;
        let pos = self.buf.reserve_front(self.pos, header_len)?;
        let new_pos = pos - header_len;
        let slice = self.buf.as_mut_slice();
        for (ch, &state) in self.states.iter().enumerate() {
            let offset = new_pos + ch * C::HEADER_BYTES;
            C::write_header_state(state, &mut slice[offset..offset + C::HEADER_BYTES]);
        }
        Ok(Encoded::new(self.buf, new_pos))
    }

    /// Returns the number of free bytes left before the write cursor.
    #[must_use]
    #[inline]
    pub fn remaining_capacity(&self) -> usize {
        self.pos
    }

    /// Encodes full chunks in reverse using the fast path.
    ///
    /// Skips buffer reserve checks while a full chunk of renorm bytes fits.
    #[inline]
    fn put_chunks_fast(
        &mut self,
        symbols: &[Option<C::EncSymbol>],
        chunks: &mut &[[u8; N]],
    ) -> Result<(), EncodeError> {
        let min_headroom = C::MAX_RENORM_BYTES * N;
        let mut states = self.states;
        let mut rem = &mut self.buf.as_mut_slice()[..self.pos];

        while rem.len() >= min_headroom
            && let Some((chunk, head)) = chunks.split_last()
        {
            for ch in (0..N).rev() {
                let Ok(sym) = lookup_enc_symbol::<C>(symbols, chunk[ch]) else {
                    self.states = states;
                    self.pos = rem.len();
                    return Err(EncodeError::InvalidSymbol { symbol: chunk[ch] });
                };
                (states[ch], rem) = C::encode_symbol_fast(states[ch], sym, rem);
            }
            *chunks = head;
        }

        self.states = states;
        self.pos = rem.len();
        Ok(())
    }

    /// Encodes a chunk in reverse using the slow path.
    ///
    /// Goes through `put_at` to handle buffer growth and capacity errors.
    #[inline]
    fn put_chunk_slow(
        &mut self,
        symbols: &[Option<C::EncSymbol>],
        chunk: &[u8],
    ) -> Result<(), EncodeError> {
        for (ch, &b) in chunk.iter().enumerate().rev() {
            let sym = lookup_enc_symbol::<C>(symbols, b)?;
            self.put_at(ch, sym)?;
        }
        Ok(())
    }
}

impl<C: Codec, B: EncodeBuffer> MultiEncoder<C, 1, B> {
    /// Creates a single-stream encoder writing backwards into `buffer`, seeded
    /// with a custom state.
    ///
    /// Streams encoded from a custom state end at that state rather than `L`,
    /// so verify them with [`MultiDecoder::finish_with_state`] instead of
    /// [`MultiDecoder::finish`].
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::InvalidState`] if `state` is outside `[L, b *
    /// L)`.
    pub fn with_buffer_and_state(buffer: B, state: C::State) -> Result<Self, EncodeError> {
        Self::with_buffer_and_states(buffer, [state])
    }

    /// Encodes `symbol` into the stream.
    ///
    /// On error, the encoder contents are unspecified; discard it.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::BufferTooSmall`] if the buffer is full.
    #[inline]
    pub fn put(&mut self, symbol: C::EncSymbol) -> Result<(), EncodeError> {
        self.put_at(0, symbol)
    }
}

/// Multi-stream interleaved rANS decoder.
#[derive(Debug, Clone)]
pub struct MultiDecoder<'a, C: Codec, const N: usize> {
    states: [C::State; N],
    data: &'a [u8],
    pos: usize,
    _codec: PhantomData<C>,
}

impl<'a, C: Codec, const N: usize> MultiDecoder<'a, C, N> {
    /// Creates a decoder initialized from `data`.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `data` is truncated or has an invalid initial
    /// state.
    ///
    /// # Panics
    ///
    /// Panics if `N == 0`.
    pub fn new(data: &'a [u8]) -> Result<Self, DecodeError> {
        const { assert_non_zero_channels::<N>() };

        let header_len = N
            .checked_mul(C::HEADER_BYTES)
            .ok_or(DecodeError::UnexpectedEof)?;
        if data.len() < header_len {
            return Err(DecodeError::UnexpectedEof);
        }

        let mut states = [C::INITIAL_STATE; N];
        let mut pos = 0;
        for state in &mut states {
            *state = C::read_header_state(&data[pos..pos + C::HEADER_BYTES])?;
            pos += C::HEADER_BYTES;
        }

        Ok(Self {
            states,
            data,
            pos,
            _codec: PhantomData,
        })
    }

    /// Returns the unread tail of the input slice.
    #[must_use]
    #[inline]
    pub fn remaining(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    /// Returns the raw internal decoder states.
    #[must_use]
    #[inline]
    pub fn states(&self) -> &[C::State; N] {
        &self.states
    }

    /// Returns `true` if all input bytes were consumed and every channel
    /// returned to `L`.
    #[must_use]
    #[inline]
    pub fn is_finished(&self) -> bool {
        self.is_finished_with_states(&[C::INITIAL_STATE; N])
    }

    /// Returns `true` if all input bytes were consumed and every channel
    /// matches `expected`.
    #[must_use]
    #[inline]
    pub fn is_finished_with_states(&self, expected: &[C::State; N]) -> bool {
        self.pos == self.data.len() && self.states == *expected
    }

    /// Checks that all input bytes were consumed and every channel returned
    /// to `L`.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::TrailingData`] or [`DecodeError::InvalidState`]
    /// if the stream did not end cleanly.
    #[inline]
    pub fn finish(self) -> Result<(), DecodeError> {
        self.finish_with_states(&[C::INITIAL_STATE; N])
    }

    /// Checks that all input bytes were consumed and every channel returned
    /// to `expected`.
    ///
    /// Use this for streams encoded with [`MultiEncoder::with_states`] or
    /// [`MultiEncoder::with_buffer_and_states`].
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::TrailingData`] or [`DecodeError::InvalidState`]
    /// if the stream did not end cleanly.
    #[inline]
    pub fn finish_with_states(self, expected: &[C::State; N]) -> Result<(), DecodeError> {
        let remaining = self.data.len() - self.pos;
        if remaining > 0 {
            return Err(DecodeError::TrailingData { remaining });
        }
        for (&state, &target) in self.states.iter().zip(expected) {
            if state != target {
                let target_u64 = C::state_to_u64(target);
                return Err(DecodeError::InvalidState {
                    state: C::state_to_u64(state),
                    min: target_u64,
                    max: target_u64,
                });
            }
        }
        Ok(())
    }

    /// Returns the current slot (cumulative frequency) on `channel`.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `channel >= N` or `scale_bits` is out of
    /// range.
    #[inline]
    pub fn get_at(&self, channel: usize, scale_bits: u32) -> Result<u32, DecodeError> {
        let state = self.state_at(channel)?;
        check_scale_bits::<C>(scale_bits)?;
        Ok(C::get_slot(state, scale_bits))
    }

    /// Advances `channel` past `symbol` and renormalizes it.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if arguments are invalid, `symbol` does not
    /// match the current slot, or input is truncated/corrupt.
    #[inline]
    pub fn advance_at(
        &mut self,
        channel: usize,
        symbol: C::DecSymbol,
        scale_bits: u32,
    ) -> Result<(), DecodeError> {
        self.advance_step_at(channel, symbol, scale_bits)?;
        self.renorm_at(channel)
    }

    /// Advances `channel` past `symbol` without renormalizing.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `channel >= N`, `scale_bits` is out of range,
    /// or `symbol` does not match the current slot.
    #[inline]
    pub fn advance_step_at(
        &mut self,
        channel: usize,
        symbol: C::DecSymbol,
        scale_bits: u32,
    ) -> Result<(), DecodeError> {
        let state = self.state_at_mut(channel)?;
        check_scale_bits::<C>(scale_bits)?;
        *state = C::advance_step(*state, symbol, scale_bits)?;
        Ok(())
    }

    /// Renormalizes `channel` from the input stream.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `channel >= N` or input is truncated/corrupt.
    #[inline]
    pub fn renorm_at(&mut self, channel: usize) -> Result<(), DecodeError> {
        let data = self.data;
        let Some(state) = self.states.get_mut(channel) else {
            return Err(DecodeError::ChannelOutOfBounds {
                channel,
                channels: N,
            });
        };
        *state = C::renorm_dec(*state, data, &mut self.pos)?;
        Ok(())
    }

    /// Renormalizes all channels (`0..N`) from the input stream.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if input is truncated or corrupt.
    #[inline]
    pub fn renorm_all(&mut self) -> Result<(), DecodeError> {
        for channel in 0..N {
            self.renorm_at(channel)?;
        }
        Ok(())
    }

    #[inline]
    fn state_at(&self, channel: usize) -> Result<C::State, DecodeError> {
        self.states
            .get(channel)
            .copied()
            .ok_or(DecodeError::ChannelOutOfBounds {
                channel,
                channels: N,
            })
    }

    #[inline]
    fn state_at_mut(&mut self, channel: usize) -> Result<&mut C::State, DecodeError> {
        self.states
            .get_mut(channel)
            .ok_or(DecodeError::ChannelOutOfBounds {
                channel,
                channels: N,
            })
    }
}

impl<C: TableCodec, const N: usize> MultiDecoder<'_, C, N> {
    /// Decodes `out.len()` symbols across all `N` channels in round-robin order
    /// using `table`.
    ///
    /// Each call starts at channel 0, so split calls only at multiples of `N`.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if input is truncated or corrupt.
    #[inline]
    pub fn decode_slice<const M: usize>(
        &mut self,
        table: &SlotTable<M>,
        out: &mut [u8],
    ) -> Result<(), DecodeError> {
        let (chunks, remainder) = out.as_chunks_mut::<N>();
        let done = self.decode_chunks_fast(table, chunks);

        for chunk in &mut chunks[done..] {
            for (ch, dst) in chunk.iter_mut().enumerate() {
                *dst = self.decode_one_table(table, ch);
            }
            self.renorm_all()?;
        }

        for (ch, dst) in remainder.iter_mut().enumerate() {
            *dst = self.decode_one_table(table, ch);
            self.renorm_at(ch)?;
        }

        Ok(())
    }

    /// Decodes full chunks using the fast path and returns how many were
    /// processed.
    ///
    /// Skips EOF checks while enough input remains for a full chunk.
    #[inline]
    fn decode_chunks_fast<const M: usize>(
        &mut self,
        table: &SlotTable<M>,
        chunks: &mut [[u8; N]],
    ) -> usize {
        let slots = table.slots();
        let syms = table.symbols();
        let mask = SlotTable::<M>::MASK as usize;
        let scale_bits = SlotTable::<M>::SCALE_BITS;
        let data = self.data;
        let min_tail = C::MAX_TABLE_RENORM_BYTES * N;

        let mut states = self.states;
        let mut rem = &data[self.pos..];
        let mut chunk_idx = 0;

        while chunk_idx < chunks.len() && rem.len() >= min_tail {
            let chunk = &mut chunks[chunk_idx];
            for ch in 0..N {
                let x = states[ch];
                let slot_idx = C::state_slot_index(x, mask);
                chunk[ch] = syms[slot_idx];
                states[ch] = C::decode_table_step(x, slots[slot_idx], scale_bits);
            }
            for state in &mut states {
                *state = C::renorm_table_fast(*state, scale_bits, &mut rem);
            }
            chunk_idx += 1;
        }

        self.states = states;
        self.pos = data.len() - rem.len();
        chunk_idx
    }

    #[inline]
    fn decode_one_table<const M: usize>(&mut self, table: &SlotTable<M>, ch: usize) -> u8 {
        let mask = SlotTable::<M>::MASK as usize;
        let scale_bits = SlotTable::<M>::SCALE_BITS;
        let x = self.states[ch];
        let (sym, slot) = table.lookup(C::state_slot_index(x, mask));
        self.states[ch] = C::decode_table_step(x, slot, scale_bits);
        sym
    }
}

impl<C: Codec> MultiDecoder<'_, C, 1> {
    /// Returns the current slot (cumulative frequency).
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::InvalidScaleBits`] if `scale_bits` is out of
    /// range.
    #[inline]
    pub fn get(&self, scale_bits: u32) -> Result<u32, DecodeError> {
        self.get_at(0, scale_bits)
    }

    /// Advances past `symbol` and renormalizes the decoder.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `scale_bits` is out of range, `symbol` does
    /// not match the current slot, or input is truncated/corrupt.
    #[inline]
    pub fn advance(&mut self, symbol: C::DecSymbol, scale_bits: u32) -> Result<(), DecodeError> {
        self.advance_at(0, symbol, scale_bits)
    }

    /// Advances past `symbol` without renormalizing.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if `scale_bits` is out of range or `symbol` does
    /// not match the current slot.
    #[inline]
    pub fn advance_step(
        &mut self,
        symbol: C::DecSymbol,
        scale_bits: u32,
    ) -> Result<(), DecodeError> {
        self.advance_step_at(0, symbol, scale_bits)
    }

    /// Renormalizes the decoder from the input stream.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if input is truncated or corrupt.
    #[inline]
    pub fn renorm(&mut self) -> Result<(), DecodeError> {
        self.renorm_at(0)
    }

    /// Returns `true` if all input bytes were consumed and the state matches
    /// `expected`.
    #[must_use]
    #[inline]
    pub fn is_finished_with_state(&self, expected: C::State) -> bool {
        self.is_finished_with_states(&[expected])
    }

    /// Checks that all input bytes were consumed and the state returned to
    /// `expected`.
    ///
    /// Use this for streams encoded with [`MultiEncoder::with_state`] or
    /// [`MultiEncoder::with_buffer_and_state`].
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::TrailingData`] or [`DecodeError::InvalidState`]
    /// if the stream did not end cleanly.
    #[inline]
    pub fn finish_with_state(self, expected: C::State) -> Result<(), DecodeError> {
        self.finish_with_states(&[expected])
    }
}

const fn assert_non_zero_channels<const N: usize>() {
    assert!(N > 0, "number of interleaved channels must be at least 1");
}

#[inline]
fn lookup_enc_symbol<C: Codec>(
    symbols: &[Option<C::EncSymbol>],
    byte: u8,
) -> Result<C::EncSymbol, EncodeError> {
    symbols
        .get(usize::from(byte))
        .copied()
        .flatten()
        .ok_or(EncodeError::InvalidSymbol { symbol: byte })
}

#[inline]
fn check_scale_bits<C: Codec>(scale_bits: u32) -> Result<(), DecodeError> {
    if scale_bits == 0 || scale_bits > C::MAX_SCALE_BITS {
        return Err(DecodeError::InvalidScaleBits {
            scale_bits,
            max: C::MAX_SCALE_BITS,
        });
    }
    Ok(())
}

pub(crate) fn build_enc_symbols<C: Codec>(
    freqs: &[u32],
    scale_bits: u32,
    out: &mut [Option<C::EncSymbol>],
) -> Result<(), SymbolError> {
    validate_frequency_table(freqs, scale_bits, C::MAX_SCALE_BITS, out.len())?;

    let mut start = 0u32;
    for (&freq, dst) in freqs.iter().zip(out.iter_mut()) {
        if freq == 0 {
            *dst = None;
        } else {
            *dst = Some(C::new_enc_symbol(start, freq, scale_bits)?);
            start += freq;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn assert_table_round_trip<
    C: TableCodec,
    const N: usize,
    const M: usize,
    const LEN: usize,
>(
    freqs: &[u32],
    syms: &[Option<C::EncSymbol>],
    seq: &[u8; LEN],
) {
    let table = SlotTable::<M>::from_frequencies(freqs).unwrap();
    let mut enc = MultiEncoder::<C, N, _>::with_buffer([0u8; 512]);
    enc.put_slice(syms, seq).unwrap();
    let encoded = enc.finish().unwrap();

    let mut dec = MultiDecoder::<C, N>::new(&encoded).unwrap();
    let mut out = [0u8; LEN];
    dec.decode_slice(&table, &mut out).unwrap();
    assert_eq!(out, *seq);
    dec.finish().unwrap();
}

#[cfg(test)]
mod tests {
    use super::{Codec, MultiDecoder, MultiEncoder, TableCodec, build_enc_symbols, sealed};
    use crate::buffer::{EncodeBuffer, Encoded};
    use crate::error::{DecodeError, EncodeError, SymbolError};
    use crate::table::{Slot, SlotTable8};

    #[test]
    fn put_and_decode_slice_fast_slow_and_remainder() {
        let freqs = [64, 64, 64, 64];
        let mut syms = [None; 4];
        build_enc_symbols::<MockCodec>(&freqs, 8, &mut syms).unwrap();
        let table = SlotTable8::from_frequencies(&freqs).unwrap();

        // 11 bytes = 2 full 4-byte chunks + 3 remainder bytes
        let input = [0u8, 1, 2, 3, 3, 2, 1, 0, 2, 0, 3];
        // exact fit (8-byte header + 11 renorm bytes) exercises both fast and
        // slow paths
        let mut enc = MultiEncoder::<MockCodec, 4, _>::with_buffer([0u8; 19]);
        enc.put_slice(&syms, &input).unwrap();
        assert_eq!(enc.remaining_capacity(), 8);
        let encoded = enc.finish().unwrap();

        let mut dec = MultiDecoder::<MockCodec, 4>::new(&encoded).unwrap();
        let mut out = [0u8; 11];
        dec.decode_slice(&table, &mut out).unwrap();
        assert_eq!(out, input);
        assert!(dec.is_finished());
        dec.finish().unwrap();
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn put_slice_grows_vec() {
        let freqs = [64, 64, 64, 64];
        let mut syms = [None; 4];
        build_enc_symbols::<MockCodec>(&freqs, 8, &mut syms).unwrap();
        let table = SlotTable8::from_frequencies(&freqs).unwrap();

        let input = [0u8, 3, 1, 2, 2, 1, 3, 0, 1, 2, 3, 0, 3];
        let mut enc = MultiEncoder::<MockCodec, 4, _>::new(2);
        enc.put_slice(&syms, &input).unwrap();
        let encoded = enc.finish().unwrap();

        let mut dec = MultiDecoder::<MockCodec, 4>::new(&encoded).unwrap();
        let mut out = [0u8; 13];
        dec.decode_slice(&table, &mut out).unwrap();
        assert_eq!(out, input);
        dec.finish().unwrap();
    }

    #[test]
    fn put_at_rejects_out_of_bounds_channel() {
        let sym = MockSymbol { start: 0, freq: 64 };
        let mut enc = MultiEncoder::<MockCodec, 2, _>::with_buffer([0u8; 8]);
        assert_eq!(
            enc.put_at(2, sym),
            Err(EncodeError::ChannelOutOfBounds {
                channel: 2,
                channels: 2,
            })
        );
    }

    #[test]
    fn put_slice_rejects_invalid_symbol_in_remainder() {
        let syms = [Some(MockSymbol { start: 0, freq: 64 }), None];
        let mut enc = MultiEncoder::<MockCodec, 2, _>::with_buffer([0u8; 8]);
        assert_eq!(
            enc.put_slice(&syms, &[0, 0, 1]),
            Err(EncodeError::InvalidSymbol { symbol: 1 })
        );
    }

    #[test]
    fn put_slice_rejects_invalid_symbol_in_fast_path() {
        let syms = [Some(MockSymbol { start: 0, freq: 64 }), None];
        let mut enc = MultiEncoder::<MockCodec, 2, _>::with_buffer([0u8; 8]);
        assert_eq!(
            enc.put_slice(&syms, &[1, 0]),
            Err(EncodeError::InvalidSymbol { symbol: 1 })
        );
    }

    #[test]
    fn finish_rejects_buffer_too_small_for_header() {
        let enc = MultiEncoder::<MockCodec, 1, _>::with_buffer([0u8; 1]);
        assert_eq!(
            enc.finish().unwrap_err(),
            EncodeError::BufferTooSmall {
                required: 2,
                available: 1,
            }
        );
    }

    #[test]
    fn decoder_new_rejects_truncated_header() {
        assert_eq!(
            MultiDecoder::<MockCodec, 2>::new(&[1, 0, 1]).unwrap_err(),
            DecodeError::UnexpectedEof
        );
    }

    #[test]
    fn decoder_new_rejects_invalid_initial_state() {
        assert_eq!(
            MultiDecoder::<MockCodec, 1>::new(&[0, 0]).unwrap_err(),
            DecodeError::InvalidState {
                state: 0,
                min: 1,
                max: 256,
            }
        );
    }

    #[test]
    fn decoder_get_at_rejects_out_of_bounds_channel() {
        let encoded = encode_one_symbol();
        let dec = MultiDecoder::<MockCodec, 1>::new(&encoded).unwrap();
        assert_eq!(
            dec.get_at(1, 8),
            Err(DecodeError::ChannelOutOfBounds {
                channel: 1,
                channels: 1,
            })
        );
    }

    #[test]
    fn decoder_get_rejects_zero_scale_bits() {
        let encoded = encode_one_symbol();
        let dec = MultiDecoder::<MockCodec, 1>::new(&encoded).unwrap();
        assert_eq!(
            dec.get(0),
            Err(DecodeError::InvalidScaleBits {
                scale_bits: 0,
                max: 8,
            })
        );
    }

    #[test]
    fn decoder_get_rejects_too_large_scale_bits() {
        let encoded = encode_one_symbol();
        let dec = MultiDecoder::<MockCodec, 1>::new(&encoded).unwrap();
        assert_eq!(
            dec.get(9),
            Err(DecodeError::InvalidScaleBits {
                scale_bits: 9,
                max: 8,
            })
        );
    }

    #[test]
    fn decoder_advance_step_rejects_mismatched_symbol() {
        let encoded = encode_one_symbol();
        let mut dec = MultiDecoder::<MockCodec, 1>::new(&encoded).unwrap();
        assert_eq!(
            dec.advance_step(
                MockSymbol {
                    start: 64,
                    freq: 64,
                },
                8
            ),
            Err(DecodeError::InvalidSymbol)
        );
    }

    #[test]
    fn decoder_finish_rejects_trailing_data() {
        let encoded = encode_one_symbol();
        let dec = MultiDecoder::<MockCodec, 1>::new(&encoded).unwrap();
        assert!(!dec.is_finished());
        assert_eq!(
            dec.finish(),
            Err(DecodeError::TrailingData { remaining: 1 })
        );
    }

    #[test]
    fn decoder_finish_rejects_non_initial_state() {
        let dec = MultiDecoder::<MockCodec, 1>::new(&[2, 0]).unwrap();
        assert_eq!(
            dec.finish(),
            Err(DecodeError::InvalidState {
                state: 2,
                min: 1,
                max: 1,
            })
        );
    }

    #[test]
    fn decoder_finish_with_state_verifies_custom_seed() {
        let dec = MultiDecoder::<MockCodec, 1>::new(&[42, 0]).unwrap();
        assert!(dec.is_finished_with_state(42));
        assert!(!dec.is_finished_with_state(7));
        dec.finish_with_state(42).unwrap();

        let dec = MultiDecoder::<MockCodec, 1>::new(&[42, 0]).unwrap();
        assert_eq!(
            dec.finish_with_state(7),
            Err(DecodeError::InvalidState {
                state: 42,
                min: 7,
                max: 7,
            })
        );
    }

    #[test]
    fn build_enc_symbols_builds_cumulative_starts_and_skips_zeros() {
        let mut out = [None; 4];
        build_enc_symbols::<MockCodec>(&[0, 64, 0, 192], 8, &mut out).unwrap();
        assert_eq!(
            out,
            [
                None,
                Some(MockSymbol { start: 0, freq: 64 }),
                None,
                Some(MockSymbol {
                    start: 64,
                    freq: 192
                }),
            ]
        );
    }

    #[test]
    fn build_enc_symbols_rejects_length_mismatch() {
        let mut short = [None; 2];
        assert_eq!(
            build_enc_symbols::<MockCodec>(&[64, 64, 128], 8, &mut short),
            Err(SymbolError::LengthMismatch {
                input: 3,
                output: 2,
            })
        );
    }

    fn encode_one_symbol() -> Encoded<[u8; 8]> {
        let mut enc = MultiEncoder::<MockCodec, 1, _>::with_buffer([0u8; 8]);
        enc.put(MockSymbol { start: 0, freq: 64 }).unwrap();
        enc.finish().unwrap()
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MockCodec;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MockSymbol {
        start: u16,
        freq: u16,
    }

    impl sealed::Sealed for MockCodec {
        type State = u16;
        type EncSymbol = MockSymbol;
        type DecSymbol = MockSymbol;

        const INITIAL_STATE: u16 = 1;
        const MAX_STATE: u16 = 256;
        const HEADER_BYTES: usize = 2;
        const MAX_RENORM_BYTES: usize = 1;
        const MAX_SCALE_BITS: u32 = 8;

        fn new_enc_symbol(
            cum_freq: u32,
            freq: u32,
            _scale_bits: u32,
        ) -> Result<MockSymbol, SymbolError> {
            Ok(MockSymbol {
                start: u16::try_from(cum_freq).unwrap(),
                freq: u16::try_from(freq).unwrap(),
            })
        }

        fn state_to_u64(state: u16) -> u64 {
            u64::from(state)
        }

        fn read_header_state(bytes: &[u8]) -> Result<u16, DecodeError> {
            let x = u16::from_le_bytes([bytes[0], bytes[1]]);
            if !(Self::INITIAL_STATE..=Self::MAX_STATE).contains(&x) {
                return Err(DecodeError::InvalidState {
                    state: u64::from(x),
                    min: u64::from(Self::INITIAL_STATE),
                    max: u64::from(Self::MAX_STATE),
                });
            }
            Ok(x)
        }

        fn write_header_state(state: u16, dst: &mut [u8]) {
            dst.copy_from_slice(&state.to_le_bytes());
        }

        fn encode_symbol<B: EncodeBuffer>(
            state: u16,
            symbol: MockSymbol,
            buf: &mut B,
            pos: &mut usize,
        ) -> Result<u16, EncodeError> {
            let cur = buf.reserve_front(*pos, 1)?;
            buf.as_mut_slice()[cur - 1] = u8::try_from(state - 1).unwrap();
            *pos = cur - 1;
            Ok(1 + symbol.start)
        }

        fn encode_symbol_fast(state: u16, symbol: MockSymbol, rem: &mut [u8]) -> (u16, &mut [u8]) {
            let (head, last) = rem.split_at_mut(rem.len() - 1);
            last[0] = u8::try_from(state - 1).unwrap();
            (1 + symbol.start, head)
        }

        fn get_slot(state: u16, scale_bits: u32) -> u32 {
            u32::from(state - 1) & ((1u32 << scale_bits) - 1)
        }

        fn advance_step(
            state: u16,
            symbol: MockSymbol,
            scale_bits: u32,
        ) -> Result<u16, DecodeError> {
            let slot = Self::get_slot(state, scale_bits);
            let offset = slot.wrapping_sub(u32::from(symbol.start));
            if offset >= u32::from(symbol.freq) {
                return Err(DecodeError::InvalidSymbol);
            }
            Ok(0)
        }

        fn renorm_dec(state: u16, data: &[u8], pos: &mut usize) -> Result<u16, DecodeError> {
            if state == 0 {
                let Some(&b) = data.get(*pos) else {
                    return Err(DecodeError::UnexpectedEof);
                };
                *pos += 1;
                return Ok(1 + u16::from(b));
            }
            Ok(state)
        }
    }

    impl Codec for MockCodec {}

    impl sealed::TableSealed for MockCodec {
        const MAX_TABLE_RENORM_BYTES: usize = 1;

        fn state_slot_index(state: u16, mask: usize) -> usize {
            usize::from(state - 1) & mask
        }

        fn decode_table_step(_state: u16, _slot: Slot, _scale_bits: u32) -> u16 {
            0
        }

        fn renorm_table_fast(_state: u16, _scale_bits: u32, rem: &mut &[u8]) -> u16 {
            let (&b, rest) = rem.split_first().unwrap();
            *rem = rest;
            1 + u16::from(b)
        }
    }

    impl TableCodec for MockCodec {}
}
