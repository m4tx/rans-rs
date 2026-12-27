//! Interleaved two-channel round-trip example.

use rans::byte::{DecSymbol, EncSymbol, MultiDecoder, MultiEncoder};
use rans::error::SymbolError;

fn main() -> Result<(), Box<dyn core::error::Error>> {
    const SCALE_BITS: u32 = 6;

    // channel 0: 4 uniform symbols (prob 1/4 = 16/64 each)
    let (enc_ch0, dec_ch0) = uniform_symbols::<4>(16, SCALE_BITS)?;
    // channel 1: 8 uniform symbols (prob 1/8 = 8/64 each)
    let (enc_ch1, dec_ch1) = uniform_symbols::<8>(8, SCALE_BITS)?;

    let pairs = [(0usize, 1usize), (1, 3), (2, 5), (3, 7)];

    let mut encoder = MultiEncoder::<2, _>::with_buffer([0u8; 1024]);
    for &(a, b) in &pairs {
        // encode channels in reverse order so renorm_all() reads 0 then 1
        encoder.put_at(1, enc_ch1[b])?;
        encoder.put_at(0, enc_ch0[a])?;
    }
    let compressed = encoder.finish()?;
    println!(
        "Compressed ({} bytes): {:?}",
        compressed.len(),
        &*compressed
    );

    let mut decoder = MultiDecoder::<2>::new(&compressed)?;
    for &(expected_a, expected_b) in pairs.iter().rev() {
        let cf0 = decoder.get_at(0, SCALE_BITS)?;
        let cf1 = decoder.get_at(1, SCALE_BITS)?;
        let actual_a = usize::try_from(cf0 / 16)?;
        let actual_b = usize::try_from(cf1 / 8)?;
        decoder.advance_step_at(0, dec_ch0[actual_a], SCALE_BITS)?;
        decoder.advance_step_at(1, dec_ch1[actual_b], SCALE_BITS)?;
        decoder.renorm_all()?;
        assert_eq!((actual_a, actual_b), (expected_a, expected_b));
        println!("Decoded: ({actual_a}, {actual_b})");
    }
    decoder.finish()?;

    Ok(())
}

fn uniform_symbols<const N: usize>(
    freq: u32,
    scale_bits: u32,
) -> Result<([EncSymbol; N], [DecSymbol; N]), SymbolError> {
    let mut enc = [EncSymbol::new(0, freq, scale_bits)?; N];
    let mut dec = [DecSymbol::new(0, freq)?; N];
    for (i, (e, d)) in (0u32..).zip(enc.iter_mut().zip(&mut dec)) {
        let cum_freq = i * freq;
        *e = EncSymbol::new(cum_freq, freq, scale_bits)?;
        *d = DecSymbol::new(cum_freq, freq)?;
    }
    Ok((enc, dec))
}
