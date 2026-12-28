//! Fuzz target verifying that decoding arbitrary untrusted bytes never panics.

#![no_main]

use libfuzzer_sys::fuzz_target;
use rans::{SlotTable, b64, byte, word};

const SCALE_BITS: u32 = 4;

fuzz_target!(|data: &[u8]| {
    let table = SlotTable::<16>::from_frequencies(&[4, 4, 4, 4]).unwrap();

    if let Ok(mut dec) = byte::MultiDecoder::<4>::new(data) {
        let mut out = [0u8; 64];
        let _ = dec.decode_slice(&table, &mut out);
        let _ = dec.finish();
    }

    let b64_syms = [
        b64::DecSymbol::new(0, 4).unwrap(),
        b64::DecSymbol::new(4, 4).unwrap(),
        b64::DecSymbol::new(8, 4).unwrap(),
        b64::DecSymbol::new(12, 4).unwrap(),
    ];

    if let Ok(mut dec) = b64::MultiDecoder::<2>::new(data) {
        for _ in 0..32 {
            for ch in 0..2 {
                let Ok(cf) = dec.get_at(ch, SCALE_BITS) else {
                    return;
                };
                let idx = (cf / 4) as usize;
                if dec.advance_step_at(ch, b64_syms[idx], SCALE_BITS).is_err() {
                    return;
                }
            }
            if dec.renorm_all().is_err() {
                break;
            }
        }
        let _ = dec.finish();
    }

    if let Ok(mut dec) = word::MultiDecoder::<4>::new(data) {
        let mut out = [0u8; 64];
        let _ = dec.decode_slice(&table, &mut out);
        let _ = dec.finish();
    }

    // Exercise DecSymbol / scale_bits mismatches against untrusted streams.
    if let Some((&sb_raw, rest)) = data.split_first() {
        let sb = u32::from(sb_raw % 15) + 1;
        if let Ok(mut dec) = byte::Decoder::new(rest) {
            let sym = byte::DecSymbol::new(0, 65536).unwrap();
            let _ = dec.advance(sym, sb);
        }
        if let Ok(mut dec) = word::Decoder::new(rest) {
            let sym = word::DecSymbol::new(0, 32768).unwrap();
            let _ = dec.advance(sym, sb);
        }
        if let Ok(mut dec) = b64::Decoder::new(rest) {
            let sym = b64::DecSymbol::new(0, 1 << 31).unwrap();
            let _ = dec.advance(sym, sb);
        }
    }
});
