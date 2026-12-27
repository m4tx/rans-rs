//! Ranged Asymmetric Numeral Systems (rANS) encoder and decoder.
//!
//! ANS is a family of modern entropy coding methods introduced by Jarek Duda
//! from Jagiellonian University. It serves as an alternative to arithmetic and
//! Huffman coding, combining the performance and compression ratio of both.
//! Many recent compression algorithms, such as Facebook’s Zstandard, Apple’s
//! LZFSE, or JPEG XL, use ANS under the hood.
//!
//! # Types of encoders/decoders in this crate
//! * [`byte`] has a byte-aligned rANS encoder/decoder.
//! * [`word`] emits 16-bit little-endian words (`scale_bits <= 15`) with
//!   single-step renormalization and [`SlotTable`] decoding.
//! * [`b64`] is a 64-bit version that emits entire 32-bit words at a time. It
//!   might be faster than the byte-aligned variant on 64-bit architectures, and
//!   also makes for a very precise arithmetic coder (i.e. it gets quite close
//!   to entropy). The output bitstream is always little-endian (matching
//!   `ryg_rans` on little-endian hosts).
//!
//! See the [ryg_rans](https://github.com/rygorous/ryg_rans) repository for more details.
//!
//! # Features
//! * `alloc` (default): `Vec<u8>` buffer support (`::new(cap)` and
//!   `Encoded::into_vec`).
//!
//! # See also
//! * [rANS on Wikipedia](https://en.wikipedia.org/wiki/Asymmetric_numeral_systems#Range_variants_(rANS)_and_streaming)
//!
//! # Examples
//! ```
//! use rans::byte;
//!
//! const SCALE_BITS: u32 = 2;
//!
//! // Encode two symbols
//! let mut encoder = byte::Encoder::with_buffer([0u8; 64]);
//! let symbol1 = byte::EncSymbol::new(0, 2, SCALE_BITS)?;
//! let symbol2 = byte::EncSymbol::new(2, 2, SCALE_BITS)?;
//!
//! encoder.put(symbol1)?;
//! encoder.put(symbol2)?;
//! let data = encoder.finish()?;
//!
//! // Decode the encoded data
//! let mut decoder = byte::Decoder::new(&data)?;
//! let symbol1 = byte::DecSymbol::new(0, 2)?;
//! let symbol2 = byte::DecSymbol::new(2, 2)?;
//!
//! // Please note that the data is being decoded in reverse
//! assert_eq!(decoder.get(SCALE_BITS)?, 2); // Decoder returns cumulative frequency
//! decoder.advance(symbol2, SCALE_BITS)?;
//! assert_eq!(decoder.get(SCALE_BITS)?, 0);
//! decoder.advance(symbol1, SCALE_BITS)?;
//! decoder.finish()?;
//! # Ok::<(), Box<dyn core::error::Error>>(())
//! ```

#![cfg_attr(not(test), no_std)]
#![warn(missing_docs, rustdoc::missing_crate_level_docs)]
#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]

pub use buffer::Encoded;
pub use codec::{MultiDecoder, MultiEncoder};
pub use table::{Slot, SlotTable, SlotTable8, SlotTable12, normalize_frequencies};

pub mod b64;
pub mod buffer;
pub mod byte;
pub mod codec;
pub mod error;
mod reciprocal;
pub mod table;
#[cfg(test)]
mod test_util;
pub mod word;

// test the Rust code in README.md
#[cfg(all(doctest, feature = "alloc"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
