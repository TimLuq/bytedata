use crate::{ByteData, ByteQueue};

use super::LinkedIter;

/// An iterator over the bytes of a [`ByteQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct ByteIter<'a, 'b> {
    inner: LinkedIter<'a, 'b>,
    chunk: Option<&'b ByteData<'a>>,
    offset: usize,
    len: usize,
}

impl<'a, 'b> ByteIter<'a, 'b> {
    #[inline]
    pub(super) fn new(queue: &'b ByteQueue<'a>) -> Self {
        Self {
            inner: queue.chunks(),
            chunk: None,
            offset: 0,
            len: queue.len(),
        }
    }

    /// Skip the next `n` bytes.
    #[inline]
    #[must_use]
    pub const fn skip(mut self, n: usize) -> Self {
        match self.offset.checked_add(n) {
            Some(new_offset) => self.offset = new_offset,
            None => self.offset = self.len,
        }
        if self.offset >= self.len {
            self.chunk = None;
            self.offset = 0;
            self.len = 0;
        }
        self
    }

    /// Skip the next `n` bytes.
    #[inline]
    pub(crate) fn skip_mut(&mut self, n: usize) -> &mut Self {
        match self.offset.checked_add(n) {
            Some(new_offset) => self.offset = new_offset,
            None => self.offset = self.len,
        }
        if self.offset >= self.len {
            self.chunk = None;
            self.offset = 0;
            self.len = 0;
        }
        self
    }

    /// Limit the iterator to at most `n` bytes.
    #[inline]
    #[must_use]
    pub const fn take(mut self, n: usize) -> Self {
        if self.len() > n {
            self.len = n + self.offset;
        }
        self
    }

    /// Get the number of bytes remaining in the iterator.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len - self.offset
    }

    /// Get the number of bytes remaining in the iterator.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the next complete UTF-8 character from the iterator.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the bytes in the iterator form valid UTF-8 sequences.
    pub(super) unsafe fn next_char(&mut self) -> Option<(char, u32)> {
        if self.offset >= self.len {
            return None;
        }
        loop {
            let old_len = self.chunk.map(ByteData::len).unwrap_or_default();
            if old_len > self.offset {
                break;
            }
            self.chunk = Some(self.inner.next()?);
            self.offset -= old_len;
            self.len -= old_len;
        }

        let chunk = self.chunk?;
        let (ch, ln) = crate::const_utf8_char_next(&chunk.as_slice()[self.offset..]);
        debug_assert!(ln != 0, "UTF-8 contract broken");
        self.offset += ln as usize;
        // SAFETY: `ch` is a valid Unicode code point, guaranteed by the caller
        Some((unsafe { core::char::from_u32_unchecked(ch) }, ln))
    }
}

#[allow(
    single_use_lifetimes,
    clippy::needless_lifetimes,
    clippy::elidable_lifetime_names
)]
impl<'a, 'b> Iterator for ByteIter<'a, 'b> {
    type Item = u8;

    #[allow(clippy::missing_inline_in_public_items)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.offset >= self.len {
            return None;
        }
        loop {
            let old_len = self.chunk.map(ByteData::len).unwrap_or_default();
            if old_len > self.offset {
                break;
            }
            self.chunk = Some(self.inner.next()?);
            self.offset -= old_len;
            self.len -= old_len;
        }

        let chunk = self.chunk?;
        let byte = chunk[self.offset];
        self.offset += 1;
        Some(byte)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }

    #[inline]
    fn last(mut self) -> Option<Self::Item> {
        let len = self.len();
        if len == 0 {
            return None;
        }
        self.skip_mut(len - 1).next()
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.skip_mut(n).next()
    }
}

#[allow(
    single_use_lifetimes,
    clippy::needless_lifetimes,
    clippy::elidable_lifetime_names
)]
impl<'a, 'b> core::iter::ExactSizeIterator for ByteIter<'a, 'b> {
    #[inline]
    fn len(&self) -> usize {
        self.len()
    }
}

#[allow(
    single_use_lifetimes,
    clippy::needless_lifetimes,
    clippy::elidable_lifetime_names
)]
impl<'a, 'b> core::iter::FusedIterator for ByteIter<'a, 'b> {}

/// An iterator over the bytes of a [`ByteQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct OwnedByteIter<'a> {
    inner: super::ByteQueue<'a>,
    offset: usize,
}

impl<'a> OwnedByteIter<'a> {
    #[inline]
    #[must_use]
    pub(super) const fn new(queue: ByteQueue<'a>) -> Self {
        Self { inner: queue, offset: 0 }
    }

    /// Skip the next `n` bytes.
    #[inline]
    #[must_use]
    pub fn skip(mut self, n: usize) -> Self {
        self.skip_mut(n);
        self
    }

    /// Skip the next `n` bytes.
    #[inline]
    fn skip_mut(&mut self, n: usize) -> &mut Self {
        let Some(mut n) = n.checked_add(self.offset) else {
            self.offset = 0;
            core::mem::take(&mut self.inner);
            return self;
        };
        while n != 0 && let Some(av) = self.inner.front().map(ByteData::len) {
            if av <= n {
                n -= av;
                core::mem::drop(self.inner.pop_front());
                continue;
            }
            self.offset = n;
            return self;
        }
        self.offset = 0;
        self
    }

    /// Limit the iterator to at most `n` bytes.
    #[inline]
    #[must_use]
    pub fn take(mut self, n: usize) -> Self {
        // `inner` still contains the `offset` bytes at the front, so compare against `inner.len()` with `n + offset`
        let n = n.saturating_add(self.offset);
        while self.inner.len() > n {
            // SAFETY: `pop_back` is only called when `self.inner.len() > n`, and as such the chunk is guaranteed to exist.
            let mut av = unsafe { self.inner.pop_back().unwrap_unchecked() };
            if self.inner.len() >= n {
                continue;
            }

            av.make_sliced(..n - self.inner.len());
            self.inner.push_back(av);
            break;
        }
        self
    }

    /// Get the number of bytes remaining in the iterator.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.inner.len() - self.offset
    }

    /// Get the number of bytes remaining in the iterator.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get the next character from the iterator.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the chunks in the iterator form valid UTF-8 sequences.
    pub(super) unsafe fn next_char(&mut self) -> Option<(char, u32)> {
        let front = loop {
            let front = self.inner.front()?;
            if front.len() > self.offset {
                break front;
            }
            self.offset -= front.len();
            core::mem::drop(self.inner.pop_front());
        };
        let bv = &front.as_slice()[self.offset..];
        let (ch, ln) = crate::const_utf8_char_next(bv);
        debug_assert!(ln != 0, "UTF-8 contract broken");
        self.offset += ln as usize;
        if front.len() == self.offset {
            core::mem::drop(self.inner.pop_front());
            self.offset = 0;
        }
        Some((unsafe { core::char::from_u32_unchecked(ch) }, ln))
    }
}

impl Iterator for OwnedByteIter<'_> {
    type Item = u8;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let front = loop {
            let front = self.inner.front()?;
            if front.len() > self.offset {
                break front;
            }
            self.offset -= front.len();
            core::mem::drop(self.inner.pop_front());
        };
        let bv = front.as_slice()[self.offset];
        self.offset += 1;
        if front.len() == self.offset {
            core::mem::drop(self.inner.pop_front());
            self.offset = 0;
        }
        Some(bv)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }

    #[inline]
    fn last(mut self) -> Option<Self::Item> {
        let av = self.inner.pop_back()?;
        // the offset only applies to the front chunk
        if self.inner.is_empty() && av.len() == self.offset {
            return None;
        }
        let bv = av.as_slice()[av.len() - 1];
        Some(bv)
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.skip_mut(n).next()
    }
}

impl core::iter::ExactSizeIterator for OwnedByteIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.len()
    }
}

impl core::iter::FusedIterator for OwnedByteIter<'_> {}
