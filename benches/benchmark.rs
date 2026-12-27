#![expect(clippy::unwrap_used, reason = "legacy benchmark")]

use std::sync::LazyLock;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use rand::{RngExt, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use rans::b64::B64;
use rans::byte::Byte;
use rans::codec::{Codec, MultiDecoder, MultiEncoder};
use rans::{b64, byte};

const TEST_DATA_LEN: usize = 256;
const SCALE_BITS: u32 = 8;

const SYMBOLS: [(u32, u32); 8] = [
    (0, 3),
    (3, 10),
    (13, 58),
    (71, 34),
    (105, 41),
    (146, 17),
    (163, 55),
    (218, 38),
];

static BYTE_DATA_SINGLE: LazyLock<Vec<u8>> =
    LazyLock::new(|| gen_data_single::<Byte>(&byte_enc_symbols()));
static BYTE_DATA_INTERLEAVED: LazyLock<Vec<u8>> =
    LazyLock::new(|| gen_data_interleaved::<Byte>(&byte_enc_symbols()));
static B64_DATA_SINGLE: LazyLock<Vec<u8>> =
    LazyLock::new(|| gen_data_single::<B64>(&b64_enc_symbols()));
static B64_DATA_INTERLEAVED: LazyLock<Vec<u8>> =
    LazyLock::new(|| gen_data_interleaved::<B64>(&b64_enc_symbols()));

fn byte_encoder_encode_single(c: &mut Criterion) {
    encoder_encode_single::<Byte>(c, "Byte", &byte_enc_symbols());
}

fn b64_encoder_encode_single(c: &mut Criterion) {
    encoder_encode_single::<B64>(c, "64b", &b64_enc_symbols());
}

fn encoder_encode_single<C: Codec>(c: &mut Criterion, name: &str, symbols: &[C::EncSymbol; 8]) {
    let symbol_vals = get_symbols_vals();
    let bench_name = format!("{name} encode {TEST_DATA_LEN}syms");

    c.bench_function(&bench_name, |b| {
        b.iter_batched_ref(
            || MultiEncoder::<C, 1, Vec<u8>>::new(1024),
            |encoder| {
                for &v in &symbol_vals {
                    encoder.put(symbols[v]).unwrap();
                }
            },
            BatchSize::LargeInput,
        );
    });
}

fn byte_encoder_encode_interleaved(c: &mut Criterion) {
    encoder_encode_interleaved::<Byte>(c, "Byte", &byte_enc_symbols());
}

fn b64_encoder_encode_interleaved(c: &mut Criterion) {
    encoder_encode_interleaved::<B64>(c, "64b", &b64_enc_symbols());
}

fn encoder_encode_interleaved<C: Codec>(
    c: &mut Criterion,
    name: &str,
    symbols: &[C::EncSymbol; 8],
) {
    let symbol_vals = get_symbols_vals();
    let bench_name = format!("{name} encode {TEST_DATA_LEN}syms interleaved");

    c.bench_function(&bench_name, |b| {
        b.iter_batched_ref(
            || MultiEncoder::<C, 2, Vec<u8>>::new(1024),
            |encoder| {
                for (i, &v) in symbol_vals.iter().enumerate() {
                    encoder.put_at(i & 1, symbols[v]).unwrap();
                }
            },
            BatchSize::LargeInput,
        );
    });
}

fn byte_enc_symbols() -> [byte::EncSymbol; 8] {
    SYMBOLS.map(|(cum, freq)| byte::EncSymbol::new(cum, freq, SCALE_BITS).unwrap())
}

fn b64_enc_symbols() -> [b64::EncSymbol; 8] {
    SYMBOLS.map(|(cum, freq)| b64::EncSymbol::new(cum, freq, SCALE_BITS).unwrap())
}

fn byte_dec_symbols() -> [byte::DecSymbol; 8] {
    SYMBOLS.map(|(cum, freq)| byte::DecSymbol::new(cum, freq).unwrap())
}

fn b64_dec_symbols() -> [b64::DecSymbol; 8] {
    SYMBOLS.map(|(cum, freq)| b64::DecSymbol::new(cum, freq).unwrap())
}

fn byte_decoder_decode_single(c: &mut Criterion) {
    decoder_decode_single::<Byte>(c, "Byte", &BYTE_DATA_SINGLE, &byte_dec_symbols());
}

fn b64_decoder_decode_single(c: &mut Criterion) {
    decoder_decode_single::<B64>(c, "64b", &B64_DATA_SINGLE, &b64_dec_symbols());
}

fn decoder_decode_single<C: Codec>(
    c: &mut Criterion,
    name: &str,
    data: &[u8],
    symbols: &[C::DecSymbol; 8],
) {
    let mut symbol_vals = get_symbols_vals();
    symbol_vals.reverse();
    let bench_name = format!("{name} decode {TEST_DATA_LEN}syms");

    c.bench_function(&bench_name, |b| {
        b.iter_batched_ref(
            || MultiDecoder::<C, 1>::new(data).unwrap(),
            |decoder| {
                for &v in &symbol_vals {
                    let _ = decoder.get(SCALE_BITS);
                    decoder.advance(symbols[v], SCALE_BITS).unwrap();
                }
            },
            BatchSize::LargeInput,
        );
    });
}

fn byte_decoder_decode_interleaved(c: &mut Criterion) {
    decoder_decode_interleaved::<Byte>(c, "Byte", &BYTE_DATA_INTERLEAVED, &byte_dec_symbols());
}

fn b64_decoder_decode_interleaved(c: &mut Criterion) {
    decoder_decode_interleaved::<B64>(c, "64b", &B64_DATA_INTERLEAVED, &b64_dec_symbols());
}

fn decoder_decode_interleaved<C: Codec>(
    c: &mut Criterion,
    name: &str,
    data: &[u8],
    symbols: &[C::DecSymbol; 8],
) {
    let symbol_vals = get_symbols_vals();
    let pairs = symbol_vals.as_chunks::<2>().0;
    let bench_name = format!("{name} decode {TEST_DATA_LEN}syms interleaved");

    c.bench_function(&bench_name, |b| {
        b.iter_batched_ref(
            || MultiDecoder::<C, 2>::new(data).unwrap(),
            |decoder| decode_interleaved_pairs(decoder, symbols, pairs),
            BatchSize::LargeInput,
        );
    });
}

fn decode_interleaved_pairs<C: Codec>(
    decoder: &mut MultiDecoder<'_, C, 2>,
    symbols: &[C::DecSymbol; 8],
    pairs: &[[usize; 2]],
) {
    for &[s0, s1] in pairs.iter().rev() {
        let _ = decoder.get_at(0, SCALE_BITS);
        let _ = decoder.get_at(1, SCALE_BITS);
        decoder.advance_step_at(0, symbols[s0], SCALE_BITS).unwrap();
        decoder.advance_step_at(1, symbols[s1], SCALE_BITS).unwrap();
        decoder.renorm_all().unwrap();
    }
}

fn get_symbols_vals() -> [usize; TEST_DATA_LEN] {
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(1337);

    let mut data = [0; TEST_DATA_LEN];
    for item in &mut data {
        *item = rng.random_range(0..8);
    }

    data
}

fn gen_data_single<C: Codec>(symbols: &[C::EncSymbol; 8]) -> Vec<u8> {
    let mut encoder = MultiEncoder::<C, 1, Vec<u8>>::new(1024);
    for sym in get_symbols_vals() {
        encoder.put(symbols[sym]).unwrap();
    }

    encoder.finish().unwrap().into_vec()
}

fn gen_data_interleaved<C: Codec>(symbols: &[C::EncSymbol; 8]) -> Vec<u8> {
    let mut encoder = MultiEncoder::<C, 2, Vec<u8>>::new(1024);
    for &[s0, s1] in get_symbols_vals().as_chunks::<2>().0 {
        encoder.put_at(1, symbols[s1]).unwrap();
        encoder.put_at(0, symbols[s0]).unwrap();
    }

    encoder.finish().unwrap().into_vec()
}

criterion_group!(
    benches,
    byte_encoder_encode_single,
    b64_encoder_encode_single,
    byte_encoder_encode_interleaved,
    b64_encoder_encode_interleaved,
    byte_decoder_decode_single,
    b64_decoder_decode_single,
    byte_decoder_decode_interleaved,
    b64_decoder_decode_interleaved,
);
criterion_main!(benches);
