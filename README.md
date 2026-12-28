rans-rs
=======

[![Rust Build Status](https://github.com/m4tx/rans-rs/workflows/Rust%20CI/badge.svg)](https://github.com/m4tx/rans-rs/actions/workflows/rust.yml)
[![crates.io](https://img.shields.io/crates/v/rans.svg)](https://crates.io/crates/rans)
[![Documentation](https://docs.rs/rans/badge.svg)](https://docs.rs/rans)
[![MIT licensed](https://img.shields.io/github/license/m4tx/rans-rs)](https://github.com/m4tx/rans-rs/blob/master/LICENSE)
[![codecov](https://codecov.io/gh/m4tx/rans-rs/branch/master/graph/badge.svg)](https://codecov.io/gh/m4tx/rans-rs)

Pure-Rust, `#![no_std]`, `#![forbid(unsafe_code)]` Ranged Asymmetric Numeral
Systems (rANS) encoder and decoder with no runtime dependencies.

ANS is a family of modern entropy coding methods introduced by Jarek Duda from
Jagiellonian University. It serves as an alternative to arithmetic and Huffman
coding, combining the performance and compression ratio of both. Many recent
compression algorithms, such as Facebook’s Zstandard, Apple’s LZFSE, or JPEG XL,
use ANS under the hood.

Works without an allocator by encoding into `[u8; N]`, `&mut [u8]`, or custom
[`EncodeBuffer`](https://docs.rs/rans/latest/rans/buffer/trait.EncodeBuffer.html)
types. Bitstreams are wire-compatible with
[ryg_rans](https://github.com/rygorous/ryg_rans).

## Codecs

| Module | State | Renorm | Max `scale_bits` | Notes |
| --- | --- | --- | --- | --- |
| `byte` | `u32` | 8-bit | 16 | Compact, endian-neutral byte stream, `SlotTable` decode |
| `word` | `u32` | 16-bit LE | 15 | Single-step renorm, fastest `SlotTable` decode |
| `b64` | `u64` | 32-bit LE | 31 | High precision, alignment-safe, `SlotTable` decode (`<= 15`) |

## Usage

```sh
cargo add rans
cargo add rans --no-default-features  # no_std without alloc
```

## Examples

### Byte-aligned rANS

```rust
use rans::byte;

const SCALE_BITS: u32 = 2;

// Encode two symbols
let mut encoder = byte::Encoder::new(1024);
let symbol1 = byte::EncSymbol::new(0, 2, SCALE_BITS)?;
let symbol2 = byte::EncSymbol::new(2, 2, SCALE_BITS)?;

encoder.put(symbol1)?;
encoder.put(symbol2)?;
let data = encoder.finish()?;

// Decode the encoded data
let mut decoder = byte::Decoder::new(&data)?;
let symbol1 = byte::DecSymbol::new(0, 2)?;
let symbol2 = byte::DecSymbol::new(2, 2)?;

// Please note that the data is being decoded in reverse
assert_eq!(decoder.get(SCALE_BITS)?, 2); // Decoder returns cumulative frequency
decoder.advance(symbol2, SCALE_BITS)?;
assert_eq!(decoder.get(SCALE_BITS)?, 0);
decoder.advance(symbol1, SCALE_BITS)?;
decoder.finish()?;
Ok::<(), Box<dyn core::error::Error>>(())
```

### 4-way interleaved 16-bit word rANS

```rust
use rans::{SlotTable8, normalize_frequencies, word};

let counts = [10u64, 30, 50, 10];
let mut freqs = [0u32; 4];
normalize_frequencies(&counts, 8, &mut freqs)?;

let mut syms = [None; 4];
word::EncSymbol::from_frequencies(&freqs, 8, &mut syms)?;
let table = SlotTable8::from_frequencies(&freqs)?;

let input = [0u8, 1, 2, 3, 3, 2, 1, 0];
let mut encoder = word::MultiEncoder::<4, _>::with_buffer([0u8; 128]);
encoder.put_slice(&syms, &input)?;
let encoded = encoder.finish()?;

let mut decoder = word::MultiDecoder::<4>::new(&encoded)?;
let mut output = [0u8; 8];
decoder.decode_slice(&table, &mut output)?;
decoder.finish()?;
assert_eq!(output, input);
Ok::<(), Box<dyn core::error::Error>>(())
```

## Benchmarks

Single-core median throughput on a 1 MiB skewed 8-symbol stream (`benchmarks/`,
measured with `divan` on AMD Ryzen 9 7950X, 0 allocations in hot loops):

| Codec | Lanes | Encode | Decode (`SlotTable`) |
| --- | --- | --- | --- |
| `byte` | 1× | ~530 MB/s | ~400 MB/s |
| `byte` | 4× | ~791 MB/s | ~1.04 GB/s |
| `word` | 1× | ~516 MB/s | ~399 MB/s |
| `word` | 4× | ~850 MB/s | ~1.06 GB/s |
| `word` | 8× | n/a | ~1.25 GB/s |
| `b64` | 1× | ~488 MB/s | ~391 MB/s |
| `b64` | 4× | ~782 MB/s | ~1.08 GB/s |

Run locally with:

```sh
cargo bench --manifest-path benchmarks/Cargo.toml
```

## License

The project is licensed under the [MIT license](LICENSE).

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the project by you shall be licensed as MIT, without any
additional terms or conditions.

## Developing
### `pre-commit`
We encourage contributors to use predefined [`pre-commit`](https://pre-commit.com/)
hooks --- to install them in your local repo, make sure you have `pre-commit`
installed and run
```shell
pre-commit install
```
