//! Fuzz target verifying lossless round-trips over arbitrary symbol
//! distributions and sequences for byte, 64-bit, and word codecs.

#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use rans::{SlotTable12, b64, byte, normalize_frequencies, word};

#[derive(Debug, Arbitrary)]
struct RoundTripInput {
    scale_bits_raw: u8,
    weights: [u8; 8],
    symbols: Vec<u8>,
}

fuzz_target!(|input: RoundTripInput| {
    let scale_bits = 3 + u32::from(input.scale_bits_raw % 13); // 3..=15
    let (starts, freqs) = build_distribution(scale_bits, input.weights);
    let seq: Vec<u8> = input.symbols.iter().take(512).map(|&b| b & 7).collect();

    // byte codec round-trip
    let mut b_enc = [None; 8];
    byte::EncSymbol::from_frequencies(&freqs, scale_bits, &mut b_enc).unwrap();
    let b_dec: [byte::DecSymbol; 8] =
        core::array::from_fn(|i| byte::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let mut enc = byte::Encoder::new(64);
    enc.put_slice(&b_enc, &seq).unwrap();
    let encoded = enc.finish().unwrap();

    let mut dec = byte::Decoder::new(&encoded).unwrap();
    for &expected in &seq {
        let cf = dec.get(scale_bits).unwrap();
        let actual = b_dec
            .iter()
            .position(|s| cf >= s.cum_freq() && cf < s.cum_freq() + s.freq())
            .unwrap();
        assert_eq!(actual, usize::from(expected));
        dec.advance(b_dec[actual], scale_bits).unwrap();
    }
    dec.finish().unwrap();

    // 64-bit codec round-trip
    let mut w_enc = [None; 8];
    b64::EncSymbol::from_frequencies(&freqs, scale_bits, &mut w_enc).unwrap();
    let w_dec: [b64::DecSymbol; 8] =
        core::array::from_fn(|i| b64::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let mut enc64 = b64::Encoder::new(64);
    enc64.put_slice(&w_enc, &seq).unwrap();
    let encoded64 = enc64.finish().unwrap();

    let mut dec64 = b64::Decoder::new(&encoded64).unwrap();
    for &expected in &seq {
        let cf = dec64.get(scale_bits).unwrap();
        let actual = w_dec
            .iter()
            .position(|s| cf >= s.cum_freq() && cf < s.cum_freq() + s.freq())
            .unwrap();
        assert_eq!(actual, usize::from(expected));
        dec64.advance(w_dec[actual], scale_bits).unwrap();
    }
    dec64.finish().unwrap();

    // 16-bit word + byte SlotTable 4-way interleaved round-trips (scale_bits =
    // 12)
    let (_, w12_freqs) = build_distribution(12, input.weights);
    let table = SlotTable12::from_frequencies(&w12_freqs).unwrap();
    let mut decoded = vec![0u8; seq.len()];

    let mut word_enc = [None; 8];
    word::EncSymbol::from_frequencies(&w12_freqs, 12, &mut word_enc).unwrap();
    let mut enc_w = word::MultiEncoder::<4, _>::new(64);
    enc_w.put_slice(&word_enc, &seq).unwrap();
    let data_w = enc_w.finish().unwrap();
    let mut dec_w = word::MultiDecoder::<4>::new(&data_w).unwrap();
    dec_w.decode_slice(&table, &mut decoded).unwrap();
    assert_eq!(decoded, seq);
    dec_w.finish().unwrap();

    let mut byte12_enc = [None; 8];
    byte::EncSymbol::from_frequencies(&w12_freqs, 12, &mut byte12_enc).unwrap();
    let mut enc_b = byte::MultiEncoder::<4, _>::new(64);
    enc_b.put_slice(&byte12_enc, &seq).unwrap();
    let data_b = enc_b.finish().unwrap();
    let mut dec_b = byte::MultiDecoder::<4>::new(&data_b).unwrap();
    dec_b.decode_slice(&table, &mut decoded).unwrap();
    assert_eq!(decoded, seq);
    dec_b.finish().unwrap();
});

fn build_distribution(scale_bits: u32, weights: [u8; 8]) -> ([u32; 8], [u32; 8]) {
    let counts: [u64; 8] = core::array::from_fn(|i| u64::from(weights[i]) + 1);
    let mut freqs = [0u32; 8];
    normalize_frequencies(&counts, &mut freqs, scale_bits).unwrap();

    let mut starts = [0u32; 8];
    let mut acc = 0u32;
    for i in 0..8 {
        starts[i] = acc;
        acc += freqs[i];
    }
    (starts, freqs)
}
