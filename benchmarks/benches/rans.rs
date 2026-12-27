//! Throughput and allocation benchmarks for `rans` codecs.

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

mod byte {
    use divan::counter::BytesCount;
    use divan::{Bencher, black_box};
    use rans::byte::{Decoder, Encoder, MultiDecoder, MultiEncoder};
    use rans_benchmarks::{
        SCALE_BITS, byte_dec_symbols, byte_enc_symbols, encode_byte_multi, encode_byte_single,
        slot_table, slot_to_symbol, symbol_sequence,
    };

    #[divan::bench]
    fn encode_1x(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = byte_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = Encoder::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn encode_nx<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = byte_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = MultiEncoder::<N, _>::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench]
    fn decode_1x(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_byte_single(&seq);
        let syms = byte_dec_symbols();
        let lut = slot_to_symbol();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = Decoder::new(black_box(&encoded)).unwrap();
            for dst in &mut out {
                let sym = lut[dec.get(SCALE_BITS).unwrap() as usize];
                dec.advance(syms[usize::from(sym)], SCALE_BITS).unwrap();
                *dst = sym;
            }
            black_box(out[0])
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn decode_nx_table<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_byte_multi::<N>(&seq);
        let table = slot_table();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = MultiDecoder::<N>::new(black_box(&encoded)).unwrap();
            dec.decode_slice(&table, &mut out).unwrap();
            black_box(out[0])
        });
    }
}

mod b64 {
    use divan::counter::BytesCount;
    use divan::{Bencher, black_box};
    use rans::b64::{Decoder, Encoder, MultiDecoder, MultiEncoder};
    use rans_benchmarks::{
        SCALE_BITS, b64_dec_symbols, b64_enc_symbols, encode_b64_multi, encode_b64_single,
        slot_table, slot_to_symbol, symbol_sequence,
    };

    #[divan::bench]
    fn encode_1x(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = b64_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = Encoder::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn encode_nx<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = b64_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = MultiEncoder::<N, _>::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench]
    fn decode_1x(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_b64_single(&seq);
        let syms = b64_dec_symbols();
        let lut = slot_to_symbol();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = Decoder::new(black_box(&encoded)).unwrap();
            for dst in &mut out {
                let sym = lut[dec.get(SCALE_BITS).unwrap() as usize];
                dec.advance(syms[usize::from(sym)], SCALE_BITS).unwrap();
                *dst = sym;
            }
            black_box(out[0])
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn decode_nx_table<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_b64_multi::<N>(&seq);
        let table = slot_table();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = MultiDecoder::<N>::new(black_box(&encoded)).unwrap();
            dec.decode_slice(&table, &mut out).unwrap();
            black_box(out[0])
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn decode_nx<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_b64_multi::<N>(&seq);
        let syms = b64_dec_symbols();
        let lut = slot_to_symbol();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = MultiDecoder::<N>::new(black_box(&encoded)).unwrap();
            for dst_chunk in out.as_chunks_mut::<N>().0 {
                for (ch, dst) in dst_chunk.iter_mut().enumerate() {
                    let sym = lut[dec.get_at(ch, SCALE_BITS).unwrap() as usize];
                    dec.advance_step_at(ch, syms[usize::from(sym)], SCALE_BITS)
                        .unwrap();
                    *dst = sym;
                }
                dec.renorm_all().unwrap();
            }
            black_box(out[0])
        });
    }
}

mod word {
    use divan::counter::BytesCount;
    use divan::{Bencher, black_box};
    use rans::word::{Decoder, Encoder, MultiDecoder, MultiEncoder};
    use rans_benchmarks::{
        encode_word_multi, encode_word_single, slot_table, symbol_sequence, word_enc_symbols,
    };

    #[divan::bench]
    fn encode_1x(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = word_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = Encoder::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench(consts = [2, 4])]
    fn encode_nx<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let syms = word_enc_symbols();
        let mut scratch = vec![0u8; seq.len() + 64];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut enc = MultiEncoder::<N, _>::with_buffer(&mut scratch);
            enc.put_slice(&syms, black_box(&seq)).unwrap();
            black_box(enc.finish().unwrap().len())
        });
    }

    #[divan::bench]
    fn decode_1x_table(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_word_single(&seq);
        let table = slot_table();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = Decoder::new(black_box(&encoded)).unwrap();
            dec.decode_slice(&table, &mut out).unwrap();
            black_box(out[0])
        });
    }

    #[divan::bench(consts = [2, 4, 8])]
    fn decode_nx_table<const N: usize>(bencher: Bencher) {
        let seq = symbol_sequence();
        let encoded = encode_word_multi::<N>(&seq);
        let table = slot_table();
        let mut out = vec![0u8; seq.len()];

        bencher.counter(BytesCount::of_slice(&seq)).bench_local(|| {
            let mut dec = MultiDecoder::<N>::new(black_box(&encoded)).unwrap();
            dec.decode_slice(&table, &mut out).unwrap();
            black_box(out[0])
        });
    }
}

fn main() {
    divan::main();
}
