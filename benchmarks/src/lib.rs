//! Shared deterministic fixtures for `rans` benchmarks.

use rans::{SlotTable8, b64, byte, word};

/// Number of symbols encoded/decoded per benchmark iteration (1 MiB, large
/// enough to avoid CPU branch-predictor memorization across iterations).
pub const DATA_LEN: usize = 1_048_576;

const SCRATCH_HEADROOM: usize = 64;

/// Probability scale (`1 << 8 = 256`) used by the 8-symbol skewed fixture.
pub const SCALE_BITS: u32 = 8;

/// Skewed 8-symbol cumulative frequency table summing to `256`.
pub const STARTS: [u32; 8] = [0, 3, 13, 71, 105, 146, 163, 218];

/// Skewed 8-symbol frequencies summing to `256`.
pub const FREQS: [u32; 8] = [3, 10, 58, 34, 41, 17, 55, 38];

/// Deterministic symbol indices drawn with a xorshift32 PRNG.
#[must_use]
pub fn symbol_sequence() -> Vec<u8> {
    let mut x = 0x1234_5678u32;
    let mut seq = Vec::with_capacity(DATA_LEN);
    for _ in 0..DATA_LEN {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        seq.push(x.to_le_bytes()[0] & 7);
    }
    seq
}

/// Lookup table mapping each slot in `0..256` to its symbol index `0..8`.
#[must_use]
pub fn slot_to_symbol() -> [u8; 256] {
    let mut table = [0u8; 256];
    for (sym, (&start, &freq)) in (0u8..).zip(STARTS.iter().zip(&FREQS)) {
        let start = start as usize;
        let end = start + freq as usize;
        table[start..end].fill(sym);
    }
    table
}

/// Precomputed slot lookup table for the 8-symbol fixture.
#[must_use]
pub fn slot_table() -> SlotTable8 {
    SlotTable8::from_frequencies(&FREQS).unwrap()
}

/// Precomputed byte-codec encoder symbols.
#[must_use]
pub fn byte_enc_symbols() -> [Option<byte::EncSymbol>; 8] {
    let mut syms = [None; 8];
    byte::EncSymbol::from_frequencies(&FREQS, SCALE_BITS, &mut syms).unwrap();
    syms
}

/// Precomputed byte-codec decoder symbols.
#[must_use]
pub fn byte_dec_symbols() -> [byte::DecSymbol; 8] {
    core::array::from_fn(|i| byte::DecSymbol::new(STARTS[i], FREQS[i]).unwrap())
}

/// Precomputed 64-bit-codec encoder symbols.
#[must_use]
pub fn b64_enc_symbols() -> [Option<b64::EncSymbol>; 8] {
    let mut syms = [None; 8];
    b64::EncSymbol::from_frequencies(&FREQS, SCALE_BITS, &mut syms).unwrap();
    syms
}

/// Precomputed 64-bit-codec decoder symbols.
#[must_use]
pub fn b64_dec_symbols() -> [b64::DecSymbol; 8] {
    core::array::from_fn(|i| b64::DecSymbol::new(STARTS[i], FREQS[i]).unwrap())
}

/// Precomputed 16-bit word-codec encoder symbols.
#[must_use]
pub fn word_enc_symbols() -> [Option<word::EncSymbol>; 8] {
    let mut syms = [None; 8];
    word::EncSymbol::from_frequencies(&FREQS, SCALE_BITS, &mut syms).unwrap();
    syms
}

/// Encodes `seq` as a single-stream byte rANS buffer.
#[must_use]
pub fn encode_byte_single(seq: &[u8]) -> Vec<u8> {
    let syms = byte_enc_symbols();
    let mut enc = byte::Encoder::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

/// Encodes `seq` as an `N`-way interleaved byte rANS buffer.
#[must_use]
pub fn encode_byte_multi<const N: usize>(seq: &[u8]) -> Vec<u8> {
    let syms = byte_enc_symbols();
    let mut enc = byte::MultiEncoder::<N, _>::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

/// Encodes `seq` as a single-stream 64-bit rANS buffer.
#[must_use]
pub fn encode_b64_single(seq: &[u8]) -> Vec<u8> {
    let syms = b64_enc_symbols();
    let mut enc = b64::Encoder::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

/// Encodes `seq` as an `N`-way interleaved 64-bit rANS buffer.
#[must_use]
pub fn encode_b64_multi<const N: usize>(seq: &[u8]) -> Vec<u8> {
    let syms = b64_enc_symbols();
    let mut enc = b64::MultiEncoder::<N, _>::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

/// Encodes `seq` as a single-stream 16-bit word rANS buffer.
#[must_use]
pub fn encode_word_single(seq: &[u8]) -> Vec<u8> {
    let syms = word_enc_symbols();
    let mut enc = word::Encoder::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

/// Encodes `seq` as an `N`-way interleaved 16-bit word rANS buffer.
#[must_use]
pub fn encode_word_multi<const N: usize>(seq: &[u8]) -> Vec<u8> {
    let syms = word_enc_symbols();
    let mut enc = word::MultiEncoder::<N, _>::new(seq.len() + SCRATCH_HEADROOM);
    enc.put_slice(&syms, seq).unwrap();
    enc.finish().unwrap().into_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_round_trip() {
        let seq = symbol_sequence();
        let table = slot_table();
        let mut out = vec![0u8; seq.len()];

        let encoded_byte = encode_byte_multi::<4>(&seq);
        let mut dec_byte = byte::MultiDecoder::<4>::new(&encoded_byte).unwrap();
        dec_byte.decode_slice(&table, &mut out).unwrap();
        assert_eq!(out, seq);
        dec_byte.finish().unwrap();

        let encoded_word = encode_word_multi::<4>(&seq);
        let mut dec_word = word::MultiDecoder::<4>::new(&encoded_word).unwrap();
        dec_word.decode_slice(&table, &mut out).unwrap();
        assert_eq!(out, seq);
        dec_word.finish().unwrap();

        let encoded_b64 = encode_b64_multi::<4>(&seq);
        let mut dec_b64_tbl = b64::MultiDecoder::<4>::new(&encoded_b64).unwrap();
        dec_b64_tbl.decode_slice(&table, &mut out).unwrap();
        assert_eq!(out, seq);
        dec_b64_tbl.finish().unwrap();

        let lut = slot_to_symbol();
        let dec_syms = b64_dec_symbols();
        let mut dec_b64 = b64::MultiDecoder::<4>::new(&encoded_b64).unwrap();
        for chunk in seq.as_chunks::<4>().0 {
            for (ch, &expected) in chunk.iter().enumerate() {
                let sym = lut[dec_b64.get_at(ch, SCALE_BITS).unwrap() as usize];
                assert_eq!(sym, expected);
                dec_b64
                    .advance_step_at(ch, dec_syms[usize::from(sym)], SCALE_BITS)
                    .unwrap();
            }
            dec_b64.renorm_all().unwrap();
        }
        dec_b64.finish().unwrap();
    }
}
