//! Compatibility tests against Fabian Giesen's `ryg_rans` reference
//! implementation.

#[path = "../src/test_util.rs"]
mod test_util;

use rans::{SlotTable12, b64, byte, word};
use test_util::xorshift_seq;

const BYTE_SINGLE_64: &[u8] = &[
    230, 85, 8, 1, 2, 5, 133, 45, 108, 157, 146, 147, 8, 124, 5, 204, 19, 9, 143, 113, 1, 214, 110,
    129, 152, 171, 0, 1, 6, 221, 158, 2, 2, 78,
];

const BYTE_INTERLEAVED4_80: &[u8] = &[
    200, 237, 204, 0, 0, 112, 60, 15, 77, 176, 58, 2, 150, 246, 229, 15, 120, 198, 1, 39, 1, 1, 64,
    1, 1, 135, 1, 21, 54, 222, 102, 211, 0, 1, 142, 54, 28, 0, 17, 191, 64, 0, 82, 198, 112, 1,
    220, 0, 224, 76, 208, 1, 125, 157, 133, 0, 241, 50, 207, 244, 224, 0, 5, 238, 40, 184, 0,
];

const BYTE_SCALE16_FREQ1: &[u8] = &[4, 2, 128, 0, 2, 4, 2, 4, 2, 4, 0, 0];

#[test]
fn byte_single_64_matches_ryg_rans() {
    let starts = [0u32, 3, 13, 71, 105, 146, 163, 218];
    let freqs = [3u32, 10, 58, 34, 41, 17, 55, 38];
    let enc_syms: [byte::EncSymbol; 8] =
        core::array::from_fn(|i| byte::EncSymbol::new(starts[i], freqs[i], 8).unwrap());
    let dec_syms: [byte::DecSymbol; 8] =
        core::array::from_fn(|i| byte::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let seq = xorshift_seq::<64>(0x1234_5678, 8);
    let mut enc = byte::Encoder::with_buffer([0u8; 1024]);
    for &idx in &seq {
        enc.put(enc_syms[usize::from(idx)]).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, BYTE_SINGLE_64);

    let mut dec = byte::Decoder::new(&encoded).unwrap();
    for &expected in seq.iter().rev() {
        let actual = find_symbol(&starts, &freqs, dec.get(8).unwrap());
        assert_eq!(actual, usize::from(expected));
        dec.advance(dec_syms[actual], 8).unwrap();
    }
    dec.finish().unwrap();
}

#[test]
fn byte_interleaved4_matches_ryg_rans() {
    let starts = [0u32, 1, 2, 102, 1102, 3000];
    let freqs = [1u32, 1, 100, 1000, 1898, 1096];
    let enc_syms: [byte::EncSymbol; 6] =
        core::array::from_fn(|i| byte::EncSymbol::new(starts[i], freqs[i], 12).unwrap());
    let dec_syms: [byte::DecSymbol; 6] =
        core::array::from_fn(|i| byte::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let seq = xorshift_seq::<80>(0xdead_beef, 6);
    let mut enc = byte::MultiEncoder::<4, _>::with_buffer([0u8; 1024]);
    for (i, &sym) in seq.iter().enumerate() {
        enc.put_at(i & 3, enc_syms[usize::from(sym)]).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, BYTE_INTERLEAVED4_80);

    let mut dec = byte::MultiDecoder::<4>::new(&encoded).unwrap();
    for (i, &expected) in seq.iter().enumerate().rev() {
        let ch = i & 3;
        let actual = find_symbol(&starts, &freqs, dec.get_at(ch, 12).unwrap());
        assert_eq!(actual, usize::from(expected));
        dec.advance_at(ch, dec_syms[actual], 12).unwrap();
    }
    dec.finish().unwrap();
}

#[test]
fn byte_scale16_freq1_matches_ryg_rans() {
    let s0 = byte::EncSymbol::new(0, 1, 16).unwrap();
    let s1 = byte::EncSymbol::new(1, 65535, 16).unwrap();
    let d0 = byte::DecSymbol::new(0, 1).unwrap();
    let d1 = byte::DecSymbol::new(1, 65535).unwrap();

    let mut enc = byte::Encoder::with_buffer([0u8; 1024]);
    for i in 0..20 {
        enc.put(if i % 5 == 0 { s0 } else { s1 }).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, BYTE_SCALE16_FREQ1);

    let mut dec = byte::Decoder::new(&encoded).unwrap();
    for i in (0..20).rev() {
        let cf = dec.get(16).unwrap();
        if i % 5 == 0 {
            assert_eq!(cf, 0);
            dec.advance(d0, 16).unwrap();
        } else {
            assert!(cf >= 1);
            dec.advance(d1, 16).unwrap();
        }
    }
    dec.finish().unwrap();
}

const B64_SINGLE_64: &[u8] = &[
    232, 222, 71, 48, 86, 8, 1, 0, 135, 11, 47, 75, 157, 135, 118, 177, 7, 236, 130, 215, 141, 175,
    117, 120, 139, 97, 38, 61, 1, 0, 199, 189, 150, 24, 69, 8,
];

const B64_INTERLEAVED4_SCALE24: &[u8] = &[
    1, 0, 0, 1, 0, 0, 246, 0, 0, 0, 0, 200, 13, 0, 0, 0, 130, 175, 6, 178, 13, 0, 0, 0, 213, 17, 2,
    30, 1, 0, 0, 0, 15, 6, 29, 97, 0, 0, 0, 67, 0, 0, 0, 77, 204, 177, 14, 32, 1, 0, 0, 17, 185,
    202, 236, 219, 196, 79, 122, 161, 1, 0, 0, 190, 109, 244, 129, 81, 1, 0, 0, 151, 96, 253, 239,
    114, 3, 230, 9, 40, 241, 61, 7, 58, 210, 241, 226, 200, 195, 10, 13, 109, 253, 149, 175, 61, 0,
    0, 0, 195, 1, 0, 0, 199, 1, 0, 0, 71, 139, 172, 128, 164, 79, 255, 219, 68, 0, 0, 0, 214, 0, 0,
    0, 123, 46, 85, 152, 181, 0, 0, 0, 180, 2, 108, 5, 208, 0, 0, 0, 0,
];

const B64_SCALE31_FREQ1: &[u8] = &[
    3, 0, 0, 48, 0, 0, 0, 8, 6, 0, 0, 224, 8, 0, 0, 64, 9, 0, 0, 128,
];

#[test]
fn b64_single_64_matches_ryg_rans() {
    let starts = [0u32, 3, 13, 71, 105, 146, 163, 218];
    let freqs = [3u32, 10, 58, 34, 41, 17, 55, 38];
    let enc_syms: [b64::EncSymbol; 8] =
        core::array::from_fn(|i| b64::EncSymbol::new(starts[i], freqs[i], 8).unwrap());
    let dec_syms: [b64::DecSymbol; 8] =
        core::array::from_fn(|i| b64::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let seq = xorshift_seq::<64>(0x1234_5678, 8);
    let mut enc = b64::Encoder::with_buffer([0u8; 1024]);
    for &idx in &seq {
        enc.put(enc_syms[usize::from(idx)]).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, B64_SINGLE_64);

    let mut dec = b64::Decoder::new(&encoded).unwrap();
    for &expected in seq.iter().rev() {
        let actual = find_symbol(&starts, &freqs, dec.get(8).unwrap());
        assert_eq!(actual, usize::from(expected));
        dec.advance(dec_syms[actual], 8).unwrap();
    }
    dec.finish().unwrap();
}

#[test]
fn b64_interleaved4_scale24_matches_ryg_rans() {
    let scale = 1u32 << 24;
    let starts = [0u32, 1, 2, 1_000_002];
    let freqs = [1u32, 1, 1_000_000, scale - 1_000_002];
    let enc_syms: [b64::EncSymbol; 4] =
        core::array::from_fn(|i| b64::EncSymbol::new(starts[i], freqs[i], 24).unwrap());
    let dec_syms: [b64::DecSymbol; 4] =
        core::array::from_fn(|i| b64::DecSymbol::new(starts[i], freqs[i]).unwrap());

    let seq = xorshift_seq::<80>(0xdead_beef, 4);
    let mut enc = b64::MultiEncoder::<4, _>::with_buffer([0u8; 1024]);
    for (i, &sym) in seq.iter().enumerate() {
        enc.put_at(i & 3, enc_syms[usize::from(sym)]).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, B64_INTERLEAVED4_SCALE24);

    let mut dec = b64::MultiDecoder::<4>::new(&encoded).unwrap();
    for (i, &expected) in seq.iter().enumerate().rev() {
        let ch = i & 3;
        let actual = find_symbol(&starts, &freqs, dec.get_at(ch, 24).unwrap());
        assert_eq!(actual, usize::from(expected));
        dec.advance_at(ch, dec_syms[actual], 24).unwrap();
    }
    dec.finish().unwrap();
}

#[test]
fn b64_scale31_freq1_matches_ryg_rans() {
    let scale = 1u32 << 31;
    let s0 = b64::EncSymbol::new(0, 1, 31).unwrap();
    let s1 = b64::EncSymbol::new(1, scale - 1, 31).unwrap();
    let d0 = b64::DecSymbol::new(0, 1).unwrap();
    let d1 = b64::DecSymbol::new(1, scale - 1).unwrap();

    let mut enc = b64::Encoder::with_buffer([0u8; 1024]);
    for i in 0..16 {
        enc.put(if i % 4 == 0 { s0 } else { s1 }).unwrap();
    }
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, B64_SCALE31_FREQ1);

    let mut dec = b64::Decoder::new(&encoded).unwrap();
    for i in (0..16).rev() {
        let cf = dec.get(31).unwrap();
        if i % 4 == 0 {
            assert_eq!(cf, 0);
            dec.advance(d0, 31).unwrap();
        } else {
            assert!(cf >= 1);
            dec.advance(d1, 31).unwrap();
        }
    }
    dec.finish().unwrap();
}

const WORD_INTERLEAVED4_128: &[u8] = &[
    35, 103, 3, 0, 12, 114, 4, 0, 152, 86, 11, 0, 0, 0, 80, 0, 0, 128, 212, 201, 1, 0, 0, 192, 9,
    160, 36, 176, 13, 195, 0, 131, 207, 42, 5, 240, 54, 96, 108, 117, 144, 16, 235, 92, 0, 16, 20,
    199, 48, 255, 0, 16, 4, 0, 0, 144, 219, 157, 126, 57, 29, 1, 32, 160, 29, 153, 120, 189, 82,
    169, 0, 224, 0, 176, 0, 144, 139, 112, 140, 91, 0, 208, 24, 15, 192, 126, 9, 128, 2, 16,
];

#[test]
fn word_interleaved4_128_matches_ryg_rans() {
    let freqs = [1u32, 15, 240, 512, 1024, 900, 800, 604];
    let mut syms = [None; 8];
    word::EncSymbol::from_frequencies(&freqs, 12, &mut syms).unwrap();
    let table = SlotTable12::from_frequencies(&freqs).unwrap();
    let seq = xorshift_seq::<128>(0x1234_5678, 8);

    let mut enc = word::MultiEncoder::<4, _>::with_buffer([0u8; 1024]);
    enc.put_slice(&syms, &seq).unwrap();
    let encoded = enc.finish().unwrap();
    assert_eq!(&*encoded, WORD_INTERLEAVED4_128);

    let mut dec = word::MultiDecoder::<4>::new(&encoded).unwrap();
    let mut out = [0u8; 128];
    dec.decode_slice(&table, &mut out).unwrap();
    assert_eq!(out, seq);
    dec.finish().unwrap();
}

fn find_symbol(starts: &[u32], freqs: &[u32], cf: u32) -> usize {
    starts
        .iter()
        .zip(freqs)
        .position(|(&start, &freq)| cf >= start && cf < start + freq)
        .unwrap()
}
