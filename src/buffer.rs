//! Output buffer trait and finalized stream wrapper for rANS encoders.
//!
//! Encoders write backwards from the end of a buffer toward index 0.
//! [`EncodeBuffer`] lets you back an encoder with a fixed `[u8; N]`, `&mut
//! [u8]`, growable `Vec<u8>` (with the `alloc` feature), or a custom buffer
//! type.

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::ops::Deref;

use crate::error::EncodeError;

/// Backing byte buffer for a backward-writing rANS encoder.
///
/// Bytes already emitted live in `as_slice()[pos..]`.
pub trait EncodeBuffer {
    /// Returns the full backing byte slice.
    fn as_slice(&self) -> &[u8];

    /// Returns the full backing byte slice mutably.
    fn as_mut_slice(&mut self) -> &mut [u8];

    /// Prepares the buffer for a new encoding pass and returns the initial
    /// write cursor (by default `self.as_slice().len()`).
    #[inline]
    fn prepare(&mut self) -> usize {
        self.as_slice().len()
    }

    /// Ensures at least `additional` free bytes are available before `pos`,
    /// returning the updated cursor.
    ///
    /// Growable buffers should shift `as_slice()[pos..]` to the new end of the
    /// buffer and return the shifted cursor. Fixed buffers should return
    /// [`EncodeError::BufferTooSmall`] when `pos < additional`.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::BufferTooSmall`] if the buffer cannot provide
    /// `additional` bytes before `pos`.
    fn reserve_front(&mut self, pos: usize, additional: usize) -> Result<usize, EncodeError>;
}

/// Finalized rANS-encoded bitstream backed by buffer `B`.
///
/// Dereferences to `&[u8]` covering only the valid encoded tail of `B`.
#[derive(Debug, Clone)]
pub struct Encoded<B> {
    buf: B,
    start: usize,
}

impl<B: EncodeBuffer> Encoded<B> {
    #[allow(dead_code)]
    #[inline]
    pub(crate) const fn new(buf: B, start: usize) -> Self {
        Self { buf, start }
    }

    /// Returns the encoded bytes.
    #[must_use]
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf.as_slice()[self.start..]
    }

    /// Returns the underlying buffer and the start offset of the encoded data.
    #[must_use]
    #[inline]
    pub fn into_parts(self) -> (B, usize) {
        (self.buf, self.start)
    }
}

impl<B: EncodeBuffer> Deref for Encoded<B> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl<B: EncodeBuffer> AsRef<[u8]> for Encoded<B> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl Encoded<Vec<u8>> {
    /// Moves the encoded bytes to the front of the `Vec<u8>` in place and
    /// returns it.
    #[must_use]
    pub fn into_vec(mut self) -> Vec<u8> {
        let len = self.buf.len() - self.start;
        if self.start > 0 {
            self.buf.copy_within(self.start.., 0);
        }
        self.buf.truncate(len);
        self.buf
    }
}

impl<B: EncodeBuffer + ?Sized> EncodeBuffer for &mut B {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        (**self).as_slice()
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [u8] {
        (**self).as_mut_slice()
    }

    #[inline]
    fn prepare(&mut self) -> usize {
        (**self).prepare()
    }

    #[inline]
    fn reserve_front(&mut self, pos: usize, additional: usize) -> Result<usize, EncodeError> {
        (**self).reserve_front(pos, additional)
    }
}

impl EncodeBuffer for [u8] {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        self
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [u8] {
        self
    }

    #[inline]
    fn reserve_front(&mut self, pos: usize, additional: usize) -> Result<usize, EncodeError> {
        if pos < additional {
            return Err(EncodeError::BufferTooSmall {
                required: additional,
                available: pos,
            });
        }
        Ok(pos)
    }
}

impl<const N: usize> EncodeBuffer for [u8; N] {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        self.as_slice()
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [u8] {
        self.as_mut_slice()
    }

    #[inline]
    fn reserve_front(&mut self, pos: usize, additional: usize) -> Result<usize, EncodeError> {
        self.as_mut_slice().reserve_front(pos, additional)
    }
}

#[cfg(feature = "alloc")]
impl EncodeBuffer for Vec<u8> {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        self
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [u8] {
        self
    }

    #[inline]
    fn prepare(&mut self) -> usize {
        let cap = self.capacity();
        if self.len() < cap {
            self.resize(cap, 0);
        }
        self.len()
    }

    #[inline]
    fn reserve_front(&mut self, pos: usize, additional: usize) -> Result<usize, EncodeError> {
        if pos >= additional {
            return Ok(pos);
        }
        Ok(grow_vec_front(self, pos, additional))
    }
}

#[cfg(feature = "alloc")]
#[cold]
fn grow_vec_front(buf: &mut Vec<u8>, pos: usize, additional: usize) -> usize {
    let old_len = buf.len();
    let written = old_len.saturating_sub(pos);
    let min_len = written.saturating_add(additional);
    let new_len = old_len.saturating_mul(2).max(min_len).max(64);
    let new_pos = new_len - written;

    buf.resize(new_len, 0);
    if written > 0 {
        buf.copy_within(pos..old_len, new_pos);
    }
    new_pos
}

#[cfg(test)]
mod tests {
    use super::{EncodeBuffer, Encoded};
    use crate::error::EncodeError;

    #[test]
    fn fixed_array_buffer_and_encoded_view() {
        let mut buf = [0u8; 8];
        let mut pos = buf.prepare();

        pos = buf.reserve_front(pos, 4).unwrap();
        pos -= 4;
        buf[pos..pos + 4].copy_from_slice(&[1, 2, 3, 4]);

        assert_eq!(
            buf.reserve_front(pos, 5),
            Err(EncodeError::BufferTooSmall {
                required: 5,
                available: 4,
            })
        );
        assert_eq!(buf.reserve_front(pos, 4), Ok(4));

        let encoded = Encoded::new(buf, pos);
        assert_eq!(&*encoded, &[1, 2, 3, 4]);
        assert_eq!(encoded.as_ref(), &[1, 2, 3, 4]);
        let (raw, start) = encoded.into_parts();
        assert_eq!(&raw[start..], &[1, 2, 3, 4]);
    }

    #[test]
    fn mutable_slice_buffer() {
        let mut raw = [0u8; 6];
        let slice: &mut [u8] = &mut raw;
        let pos = slice.reserve_front(6, 6).unwrap();
        assert_eq!(pos, 6);
        assert_eq!(
            slice.reserve_front(2, 3),
            Err(EncodeError::BufferTooSmall {
                required: 3,
                available: 2,
            })
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn vec_buffer_prepare_grow_and_into_vec() {
        let mut buf = Vec::with_capacity(16);
        let mut pos = buf.prepare();
        assert!(pos >= 16);

        pos = buf.reserve_front(pos, 3).unwrap();
        pos -= 3;
        buf[pos..pos + 3].copy_from_slice(&[10, 20, 30]);
        assert_eq!(&buf[pos..], &[10, 20, 30]);

        let remaining = pos;
        pos = buf.reserve_front(pos, remaining + 4).unwrap();
        pos -= 4;
        buf[pos..pos + 4].copy_from_slice(&[1, 2, 3, 4]);

        let encoded = Encoded::new(buf, pos);
        let vec = encoded.into_vec();
        assert_eq!(&vec[..4], &[1, 2, 3, 4]);
        assert_eq!(&vec[vec.len() - 3..], &[10, 20, 30]);
    }
}
