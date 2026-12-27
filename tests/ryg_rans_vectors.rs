//! Compatibility tests against Fabian Giesen's `ryg_rans` reference
//! implementation.

#[path = "../src/test_util.rs"]
mod test_util;

use rans::byte;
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

fn find_symbol(starts: &[u32], freqs: &[u32], cf: u32) -> usize {
    starts
        .iter()
        .zip(freqs)
        .position(|(&start, &freq)| cf >= start && cf < start + freq)
        .unwrap()
}
